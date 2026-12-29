//! What opens over the window: the [+] menu, a mochi's card, naming a session, a helper's
//! conversation, what's new, and the questions. Each has a file of its own.

pub mod card;
pub mod harvest;
pub mod helper;
pub mod menu;
pub mod modal;
pub mod news;
pub mod rename;

use mochi_core::raster::{Raster, rgb};
use rune::tok::TextStyle;
use rune::{Cx, El, ImageFilter, Key, KeyEvent, Pixels, PointerEvent, Spring, SpringPair, Transition, Tx, el, text};

use crate::app::App;
use crate::term::FG;
use crate::ui::{FONT, c, say};

/// The green of the button that Enter presses.
const YES: u32 = 0x8fc78f;

/// What's open right now.
#[derive(Default)]
pub struct Dialogs {
    pub menu: Option<menu::Menu>,
    pub card: Option<card::Card>,
    pub rename: Option<rename::Rename>,
    pub helper: Option<helper::Helper>,
    pub news: Option<news::News>,
    pub modal: Option<modal::Modal>,
    /// the window is tucked away, so there's nobody to ask
    pub away: bool,
    folders: menu::Folders,
    log: helper::Log,
    /// replies typed from a card, each waiting for its Enter: when, and in which tab
    enters: Vec<(f64, String)>,
    harvest_at: f64,
}

impl Dialogs {
    /// Something covers the terminal, so what you type isn't for it.
    pub fn hold_keys(&self) -> bool {
        self.menu.is_some() || self.helper.is_some() || self.news.is_some() || self.modal.is_some()
    }
}

/// Once, when the app is up.
pub fn begin(s: &mut App) {
    // so the menu's first opening has its folders already
    menu::refresh(s);
    news::after_update(s);
}

/// The window is asked to close, or the app to quit: true when it may at once. With sessions open
/// you're asked first.
pub fn may_leave(s: &mut App, tx: &mut Tx) -> bool {
    if s.dialogs.away || modal::open_sessions(s).0 == 0 {
        return true;
    }
    s.dialogs.menu = None;
    s.dialogs.modal = Some(modal::Modal::Leaving);
    tx.blur();
    false
}

/// Before each frame, once the garden has moved. True when something here looks different.
pub fn poll(s: &mut App, now: f64, ms: f64, tx: &mut Tx) -> bool {
    let mut changed = menu::poll(s) | helper::poll(s, now, tx) | card::poll(s, now, tx) | news::poll(s, now, tx);
    if now >= s.dialogs.harvest_at && s.dialogs.modal.is_none() {
        // the first look waits for the account's numbers, which say when the week ends
        let first = s.dialogs.harvest_at == 0.0;
        s.dialogs.harvest_at = now + if first { 5.0 } else { 30.0 };
        changed |= !first && harvest::check(s, now, ms);
    }
    changed
}

/// Everything open, back to front.
pub fn view(s: &App, w: f32, h: f32, cx: &mut Cx<App>) -> Vec<El> {
    [card::view(s), menu::view(s, cx), news::view(s, w, h), modal::view(s, w, h)].into_iter().flatten().collect()
}

/// A key, while something is open: true when it was for that.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.dialogs.modal.is_some() {
        return modal::key(s, ev, tx);
    }
    if s.dialogs.news.is_some() {
        if matches!(ev.key, Key::Escape | Key::Enter) {
            s.dialogs.news = None;
        }
        return true;
    }
    if s.dialogs.menu.is_some() {
        return menu::key(s, ev, tx);
    }
    if ev.key == Key::Escape && s.dialogs.card.take().is_some() {
        return true;
    }
    s.dialogs.helper.is_some() && helper::key(s, ev, tx)
}

/// A [+] button: the menu opens under it, and stays lit while it's open.
pub fn plus(s: &App, label: &str, key: &'static str) -> El {
    let lit = s.dialogs.menu.as_ref().is_some_and(|m| m.button == key);
    el().key(key).px(3.0).py(1.0).role("button").label(label).help("New Claude Code session (Cmd+T)").hover_fill(c(0x222222)).fill(c(0x26221e).alpha(if lit { 1.0 } else { 0.0 }))
        .child(say(label, 13.0, if lit { 0xfff6ea } else { FG }))
        .on_press(move |s: &mut App, tx: &mut Tx| menu::toggle(s, Some(key), tx))
}

/// An answer to press, the first one green.
fn answer(label: &str, size: f32, first: bool, f: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    el().key(format!("answer-{label}")).px(4.0).py(2.0).role("button").label(label).hover_fill(c(0x222222)).child(say(format!("[ {label} ]"), size, if first { YES } else { FG })).on_press(f)
}

/// Text that wraps, with its lines `line` apart.
fn para(s: impl Into<String>, size: f32, weight: f32, hex: u32, line: f32) -> El {
    text(s.into()).font(TextStyle { family: FONT, line_height: line, ..TextStyle::new(size, weight) }).color(c(hex)).wrap_anywhere()
}

/// Small letters set wide, for headings.
fn spaced(s: impl Into<String>, size: f32, weight: f32, hex: u32, tracking: f32) -> El {
    text(s.into()).font(TextStyle { family: FONT, tracking, ..TextStyle::new(size, weight) }).color(c(hex))
}

/// A stitched line.
fn stitches() -> El {
    thread_local!(static DASH: Pixels = {
        let mut r = Raster::new(6, 1);
        r.fill(0, 0, 3, 1, rgb(0x332c25));
        Pixels::from_rgba(6, 1, r.px)
    });
    DASH.with(|d| el().h(1.0).grow(1.0).pixels_tile(d, [6.0, 1.0]).image_filter(ImageFilter::Nearest))
}

/// In from `y` points away and a little faded, out at once.
fn drop_in(y: f32, scale: f32, spring: Spring) -> Transition {
    Transition::asymmetric(Transition::offset(0.0, y).combined(Transition::scale(scale)), Transition::none()).springs(SpringPair::new(spring, Spring::NONE))
}

/// A press that landed off the element it was reported to.
fn outside(e: &PointerEvent) -> bool {
    e.x < 0.0 || e.y < 0.0 || e.x > e.w || e.y > e.h
}

/// The dark behind a question: nothing under it can be pressed or scrolled.
fn behind(w: f32, h: f32) -> El {
    el().absolute(0.0, 0.0).size(w, h).center().fill(c(0x000000).alpha(0.53)).transition(drop_in(0.0, 1.0, Spring::new(0.15, 0.0))).on_wheel(|_: &mut App, _, _: &mut Tx| true)
}

#[cfg(test)]
mod tests;
