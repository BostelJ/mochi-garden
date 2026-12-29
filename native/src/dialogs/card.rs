//! Acting from the garden: click a mochi and a small card opens beside it. It allows or denies what
//! the session asks for, picks an answer to its question, or sends it a reply. Answers are typed
//! into the session's own terminal, so the two always agree.

use mochi_core::plot::{Activity, Bubble, Plot};
use rune::tok::TextStyle;
use rune::{Align, Cursor, El, Key, KeyEvent, PointerEvent, Side, TextEdit, Tx, col, el, row, text_input};

use super::{answer, outside, para};
use crate::app::App;
use crate::sessions::Pending;
use crate::term::FG;
use crate::ui::{FONT, bold, c};

/// The most answers a card offers; the rest are for the terminal.
const ANSWERS_MAX: usize = 6;
/// Claude Code reads an Enter this much later (s) as "send", not as part of a paste.
const BEAT: f64 = 0.12;

pub struct Card {
    plot: String,
    reply: TextEdit,
    /// where its mochi stands in the window
    at: (f32, f32),
}

#[cfg(test)]
impl Card {
    pub fn over(plot: &str) -> Card {
        Card { plot: plot.into(), reply: TextEdit::new(""), at: (0.0, 0.0) }
    }
}

/// What there is to do about a session.
#[derive(Debug, PartialEq)]
pub enum Ask<'a> {
    Allow { tool: &'a str, detail: &'a str },
    Choose { question: &'a str, options: &'a [String] },
    Reply(&'static str),
    Asleep,
}

pub fn ask<'a>(p: &Plot, pending: Option<&'a Pending>) -> Ask<'a> {
    match pending {
        Some(Pending::Permission { tool, detail }) => Ask::Allow { tool, detail },
        Some(Pending::Question { text, options }) => Ask::Choose { question: text, options: &options[..options.len().min(ANSWERS_MAX)] },
        None if !p.live => Ask::Asleep,
        None if p.bubble == Some(Bubble::Done) => Ask::Reply("done. reply to keep it going:"),
        None if p.activity == Activity::Working => Ask::Reply("working… (your reply will queue)"),
        None => Ask::Reply("reply:"),
    }
}

/// Enter takes the highlighted "Yes" (or first answer), Esc is "No", and Down moves on.
const ALLOW: &str = "\r";
const DENY: &str = "\x1b";
pub fn pick(i: usize) -> String {
    "\x1b[B".repeat(i) + "\r"
}

fn tab_of(s: &App, plot: &str) -> Option<usize> {
    s.s.tabs.iter().position(|t| t.plot == plot)
}

fn place(s: &App, plot: &str) -> Option<(f32, f32)> {
    let (w, p) = (&s.s.world, s.s.world.find(plot)?);
    let m = w.plots[p].life.m.as_ref()?;
    Some((((m.x + 15.0 - w.cam.x) * w.cam.zoom) as f32, ((m.y - 4.0 - w.cam.y) * w.cam.zoom) as f32))
}

pub fn open(s: &mut App, plot: String, tx: &mut Tx) {
    let Some(at) = place(s, &plot) else { return };
    let field = tab_of(s, &plot).zip(s.s.world.find(&plot)).is_some_and(|(t, p)| matches!(ask(&s.s.world.plots[p], s.s.tabs[t].news.pending.as_ref()), Ask::Reply(_)));
    s.dialogs.card = Some(Card { plot, reply: TextEdit::new(""), at });
    if field {
        tx.focus_when_shown("card-reply", false);
    }
}

pub fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let d = &mut s.dialogs;
    let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut d.enters).into_iter().partition(|(at, _)| now >= *at);
    d.enters = later;
    for (_, tab) in due {
        send(s, &tab, "\r");
    }
    s.dialogs.enters.iter().for_each(|(at, _)| tx.wake_at(*at));
    let Some(card) = &s.dialogs.card else { return false };
    let at = place(s, &card.plot).filter(|_| !s.prefs.terminal_only && tab_of(s, &card.plot).is_some());
    match (at, &mut s.dialogs.card) {
        (Some(at), Some(card)) => std::mem::replace(&mut card.at, at) != at,
        _ => {
            s.dialogs.card = None;
            tx.blur();
            true
        }
    }
}

fn send(s: &mut App, tab: &str, keys: &str) {
    if let Some(t) = s.s.tab(tab) {
        s.s.tabs[t].term.send(keys.as_bytes().to_vec());
    }
}

/// Type an answer into the card's session, and close the card.
fn give(s: &mut App, keys: &str) {
    let Some(t) = s.dialogs.card.take().and_then(|card| tab_of(s, &card.plot)) else { return };
    s.s.tabs[t].news.pending = None;
    if let Some(p) = s.s.plot(t) {
        s.s.world.plots[p].bubble = None;
    }
    let tab = s.s.tabs[t].id.clone();
    send(s, &tab, keys);
}

fn reply(s: &mut App, tx: &mut Tx) {
    let Some(card) = &s.dialogs.card else { return };
    let words = card.reply.text.clone();
    let Some(tab) = tab_of(s, &card.plot).map(|t| s.s.tabs[t].id.clone()).filter(|_| !words.trim().is_empty()) else { return };
    give(s, &words);
    s.dialogs.enters.push((tx.clock() + BEAT, tab));
    tx.wake_at(tx.clock() + BEAT);
    tx.blur();
}

fn field_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Enter => reply(s, tx),
        Key::Escape => {
            s.dialogs.card = None;
            tx.blur();
        }
        _ => return false,
    }
    true
}

pub fn view(s: &App) -> Option<El> {
    let card = s.dialogs.card.as_ref()?;
    let t = tab_of(s, &card.plot)?;
    let p = &s.s.world.plots[s.s.plot(t)?];
    let line = |t: &str| para(t, 12.0, 400.0, 0xb8b8b8, 15.0).mb(6.0);
    let give = |label: &str, first: bool, keys: String| answer(label, 12.0, first, move |s: &mut App, _: &mut Tx| give(s, &keys));
    let mut e = col().key("card").w(260.0).px(13.0).py(11.0).fill(c(0x141414)).border(1.0, c(0x3a3a3a)).shadow(2.0, 0.0, c(0).alpha(0.33)).child(bold(App::title(p), 12.0, FG).truncate().mb(6.0));
    let mut answers = row().flex_wrap().gap(4.0);
    match ask(p, s.s.tabs[t].news.pending.as_ref()) {
        Ask::Allow { tool, detail } => {
            e = e.child(line(&format!("wants to use {tool}")));
            if !detail.is_empty() {
                e = e.child(el().fill(c(0x1e1e1e)).w_full().px(6.0).py(4.0).mb(8.0).child(para(detail, 12.0, 400.0, 0xe9d8b4, 15.0).w_full()));
            }
            answers = answers.child(give("allow", true, ALLOW.into())).child(give("deny", false, DENY.into()));
        }
        Ask::Choose { question, options } => {
            e = e.child(line(question));
            answers = answers.children(options.iter().enumerate().map(|(i, o)| give(o, i == 0, pick(i))));
        }
        Ask::Reply(prompt) => {
            let style = TextStyle { family: FONT, ..TextStyle::new(12.0, 400.0) };
            let field = text_input(&card.reply, style).key("card-reply").label("reply").single_line().w_full().color(c(FG)).placeholder("type a reply, Enter to send", c(0x757575))
                .on_edit_opt(|s: &mut App| s.dialogs.card.as_mut().map(|c| &mut c.reply)).on_input_key(field_key);
            e = e.child(line(prompt)).child(el().w_full().px(7.0).py(6.0).mb(8.0).fill(c(0x1e1e1e)).border(1.0, c(0x555555)).child(field));
        }
        Ask::Asleep => e = e.child(line("asleep. open it to wake the session up.")),
    }
    let tab = s.s.tabs[t].id.clone();
    answers = answers.child(answer("open", 12.0, false, move |s, tx| {
        s.dialogs.card = None;
        tx.blur();
        s.select(&tab);
    }));
    let (x, y) = card.at;
    Some(e.child(answers)
        // the garden under it doesn't hear a press on the card
        .on_press(|_: &mut App| {}).cursor(Cursor::Default)
        .on_any_press(|s: &mut App, _, e: PointerEvent, tx: &mut Tx| if outside(&e) {
            s.dialogs.card = None;
            tx.blur();
        })
        .anchored_rect([x, y, 0.0, 0.0], Side::Right, Align::Center, 0.0).anchored_flip(false).anchored_in("garden").anchored_margin(8.0))
}
