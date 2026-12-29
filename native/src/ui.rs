//! What the window looks like: plain terminal-dark chrome, with all the colour in the garden.

use std::cell::RefCell;
use std::collections::HashMap;

use mochi_core::calendar;
use mochi_core::life::{Out, Season, season};
use mochi_core::plot::{Bubble, Plot};
use mochi_core::raster::{Ink, Raster, rgb};
use mochi_core::sprites::{FLAVOURS, OUTLINE, Pose, flavour, mini, mochi};
use mochi_core::typefx::{GHOST, Ghost, PX};
use mochi_core::usage::{Span, Window};
use mochi_core::words::{ago, model_label, project_flavour, project_name, short_count, short_path, tokens};
use rune::tok::{Family, TextStyle};
use rune::{Color, Cx, El, ImageFilter, Pixels, PointerEvent, ScrollSpec, Tx, WheelEvent, col, el, row, text};

use crate::app::{App, wall_ms};
use crate::sessions::{Pending, Tab};
use crate::term::{self, BG, FG, Run, Size};

pub const FONT: Family = Family::Named("'Cascadia Mono', Consolas, 'SF Mono', Menlo");
/// A cell in points: Menlo's own advance at 13, and the line height the browser version used.
pub const CELL: (f32, f32) = (7.826, 15.0);
/// A letter's width as a share of its size, for sizing signs to their text.
const ADVANCE: f32 = 0.602;
const LINE: u32 = 0x2a2a2a;
const DIM: u32 = 0x7a7a7a;
const CREAM: u32 = 0xfff6e2;
/// The header's height: its title, and two rows of switches.
const TOP: f32 = 76.0;
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn c(hex: u32) -> Color {
    Color::srgb(hex)
}
fn ink(i: Ink) -> Color {
    Color::srgb(i.0 >> 8)
}

fn say(s: impl Into<String>, size: f32, hex: u32) -> El {
    styled(s, size, 400.0, hex)
}
fn bold(s: impl Into<String>, size: f32, hex: u32) -> El {
    styled(s, size, 700.0, hex)
}
fn styled(s: impl Into<String>, size: f32, weight: f32, hex: u32) -> El {
    text(s.into()).font(TextStyle { family: FONT, ..TextStyle::new(size, weight) }).color(c(hex))
}

/// A picture made of pixels, `scale` points to each. Every picture is handed to the GPU once.
fn art(key: &str, make: impl FnOnce() -> Raster, scale: f32) -> El {
    thread_local!(static KEPT: RefCell<HashMap<String, Pixels>> = RefCell::default());
    let p = KEPT.with_borrow_mut(|k| {
        k.entry(key.into()).or_insert_with(|| {
            let r = make();
            Pixels::from_rgba(r.w as u32, r.h as u32, r.px)
        }).clone()
    });
    let (w, h) = p.size();
    el().size(w as f32 * scale, h as f32 * scale).pixels(&p).image_filter(ImageFilter::Nearest)
}

fn face(p: &Plot, scale: f32) -> El {
    let pose = if !p.live || p.activity == mochi_core::plot::Activity::Sleep { Pose::Sleep } else { Pose::Idle };
    art(&format!("{}:{pose:?}", p.flavour), || (*mochi(&p.flavour, pose)).clone(), scale)
}

/// How a session is doing: what its light, its word and its line in the list go by.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Working,
    Asking,
    Done,
    Idle,
    Ended,
}

fn state(p: &Plot) -> State {
    match p.bubble {
        _ if !p.live => State::Ended,
        Some(Bubble::Ask) => State::Asking,
        Some(Bubble::Done) => State::Done,
        None if App::working(p) => State::Working,
        None => State::Idle,
    }
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let (w, h) = cx.window_size();
    let scale = cx.env().scale as f32;
    let root = row().w_full().h_full().fill(c(BG));
    if s.prefs.terminal_only {
        let side = if w < 700.0 { 64.0 } else { 284.0 };
        return root.child(path(s, side, h)).child(panel(s, w - side, h, true));
    }
    let side = (w * 0.3).clamp(380.0, 640.0);
    s.garden_room.set((w - side, h, scale));
    root.child(garden(s, w - side, h)).child(panel(s, side, h, false))
}

// The garden ----------------------------------------------------------------------------------

fn garden(s: &App, w: f32, h: f32) -> El {
    let cam = s.s.world.cam;
    let z = cam.zoom as f32;
    // world pixels to points in the view
    let at = |x: f64, y: f64| ((x - cam.x) as f32 * z, (y - cam.y) as f32 * z);
    let mut g = el().key("garden").size(w, h).fill(c(0xa6c172)).clip_x().clip_y()
        .on_pointer_move_local(|s: &mut App, e: PointerEvent, tx: &mut Tx| { s.pointer = (e.x, e.y); tx.live_only() })
        .on_press(|s: &mut App| s.pick());
    if let Some(f) = &s.scene.frame {
        let (x, y) = at(f.origin.0 as f64, f.origin.1 as f64);
        g = g.child(el().absolute(x, y).size(f.w as f32 * z, f.h as f32 * z).pixels(&s.garden).image_filter(ImageFilter::Nearest));
    }
    g = g.child(mist().absolute(0.0, 0.0).size(w, h));
    for p in s.s.world.plots.iter().filter(|p| !p.away) {
        let Some((px, py)) = p.x.zip(p.y) else { continue };
        for pc in p.pieces.iter().filter(|pc| pc.b >= 1.0) {
            if let Some(t) = pc.txt.as_ref().filter(|_| mochi_core::art::pieces::def(&pc.k).is_some_and(|d| d.text)) {
                let a = mochi_core::art::pieces::text_anchor(&pc.k, (px + pc.x) * 16, (py + pc.y) * 16);
                g = g.child(board(t, at(a.0 as f64, a.1 as f64), z));
            }
        }
        g = g.child(sign(p, at((px + 3) as f64 * 16.0 + 1.0, py as f64 * 16.0 + 1.0), z));
        // one helper's task always shows
        if let [h] = &p.life.helpers.iter().filter(|h| h.state == Out::Working).collect::<Vec<_>>()[..] {
            let size = (3.0 * z).max(9.0);
            let label = cut(&h.label, 18);
            let (x, y) = at(h.x + 3.5, h.y + 8.0);
            let wide = label.chars().count() as f32 * size * ADVANCE;
            g = g.child(el().absolute(x - wide / 2.0 - 3.0, y).px(3.0).radius(3.0).fill(c(0x3a2218).alpha(0.85)).child(say(label, size, 0xfff7e0)));
        }
    }
    if let Some(sq) = s.s.world.square {
        g = g.child(town_sign(s, at(sq.x as f64 * 16.0 + 29.0, sq.y as f64 * 16.0 - 6.0), z));
    }
    g
}

/// A pale haze round the edges of the view, smooth where the garden is not.
fn mist() -> El {
    thread_local!(static MIST: Pixels = {
        let n = 64;
        let mut px = Vec::with_capacity(n * n * 4);
        for i in 0..n * n {
            let at = |v: usize| (v as f32 + 0.5) / n as f32 - 0.5;
            let d = at(i % n).hypot(at(i / n));
            let k = ((d - 0.41) / 0.34).clamp(0.0, 1.0) * 0.75;
            px.extend([244, 241, 226, (k * 255.0) as u8]);
        }
        Pixels::from_rgba(n as u32, n as u32, px)
    });
    MIST.with(|m| el().pixels(m).image_filter(ImageFilter::Linear))
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.into() } else { format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>().trim_end()) }
}

/// A sign a session wrote: a little card on its board, so long texts stay readable.
fn board(t: &str, (x, y): (f32, f32), z: f32) -> El {
    let size = (2.6 * z).max(7.0);
    let t = cut(t, (52.0 * z / (size * ADVANCE)) as usize);
    let w = t.chars().count() as f32 * size * ADVANCE + 2.0 * z;
    el().absolute(x - w / 2.0, y - size * 0.7).size(w, size * 1.4).center().fill(c(CREAM).alpha(0.92)).child(bold(t, size, 0x3a2218))
}

/// A garden's sign is the seed packet it grew from, in its mochi's flavour, on a stake: a cream
/// zigzag fold on top, the title, then a cream band with its tokens and streak.
fn sign(p: &Plot, (x, y): (f32, f32), z: f32) -> El {
    let (big, small) = ((4.0 * z).max(9.0), (3.4 * z).max(8.0));
    let fits = |px: f32, size: f32| ((px / (size * ADVANCE)) as usize).max(2);
    let max = 49.0 * z; // never far past the plot
    let named = (p.title.is_some() || p.custom_title.is_some()).then(|| App::title(&Plot { name: None, ..p.clone() }));
    let title = cut(p.name.as_deref().or(named.as_deref()).unwrap_or(if p.built { "session" } else { "..." }), fits(max, big));
    let mut sub = if p.tokens > 0.0 { tokens(p.tokens) } else { String::new() };
    if let (Some(_), Some(n)) = (&p.name, &named) {
        // a mochi with a name has it in big letters, and what it's working on below
        let room = fits(max * 1.3, small).saturating_sub(sub.chars().count() + 3);
        sub = if sub.is_empty() { cut(n, room) } else { format!("{} · {sub}", cut(n, room)) };
    }
    let streak = p.active_streak(wall_ms());
    let streak = if streak >= 3 { format!("x{streak}") } else { String::new() };
    let wide = |s: &str, size: f32| s.chars().count() as f32 * size * ADVANCE;
    let w = wide(&title, big).max(wide(&sub, small) + if streak.is_empty() { 0.0 } else { wide(&streak, small) + 6.0 * z }) + 8.0 * z;
    let banded = !sub.is_empty() || !streak.is_empty();
    let (top, band) = (3.6 * z + big * 1.15, small * 1.1 + 0.8 * z);
    let h = top + if banded { band + z } else { 0.6 * z };
    let f = flavour(&p.flavour);
    let part = |x: f32, y: f32, w: f32, h: f32, i: Color| el().absolute(x, y).size(w, h).fill(i);
    let dark = ink(OUTLINE);
    let [r, g, b, _] = f.body.0.to_be_bytes().map(|v| v as f32 / 255.0);
    let mut e = el().absolute(x.round(), (y - h).round()).size(w, h)
        .child(part(w / 2.0 - 1.5 * z, h - 2.0 * z, 3.0 * z, 7.0 * z, dark))
        .child(part(w / 2.0 - 0.5 * z, h - 2.0 * z, z, 6.0 * z, c(0xc48d55)))
        // its outline, with the corner pixels knocked out
        .child(part(0.0, -z, w, h + 2.0 * z, dark))
        .child(part(-z, 0.0, w + 2.0 * z, h, dark))
        .child(part(0.0, 0.0, w, h, ink(f.body)))
        .child(part(w - z, 0.0, z, h, ink(f.shade)))
        .child(part(0.0, 0.0, w, 2.0 * z, c(CREAM)))
        .children((0..(w / z / 2.0).ceil() as i32).map(|i| part(i as f32 * 2.0 * z, 2.0 * z, z.min(w - i as f32 * 2.0 * z), z, c(CREAM))));
    if banded {
        e = e.child(part(z, top, w - 2.0 * z, band, c(CREAM)));
    }
    // dark ink on light flavours, cream on the rest
    let on = if 0.299 * r + 0.587 * g + 0.114 * b > 0.72 { 0x3a2218 } else { 0xfffaf0 };
    e.child(el().absolute(3.0 * z, 3.2 * z).child(bold(title, big, on)))
        .child(row().absolute(3.0 * z, top + 0.2 * z).gap(2.0 * z).child(say(sub, small, 0x5a3a20)).child(bold(streak, small, 0xb8381f)))
}

fn town_sign(s: &App, (x, y): (f32, f32), z: f32) -> El {
    let (big, small) = ((3.4 * z).max(8.0), (3.0 * z).max(8.0));
    let n = s.s.world.plots.iter().filter(|p| !p.away && p.x.is_some()).count();
    let line = format!("{} · {n} mochis", tokens(s.s.world.total()));
    let w = line.chars().count() as f32 * small * ADVANCE + 6.0 * z;
    let h = (big + small) * 1.25 + 2.0 * z;
    col().absolute((x - w / 2.0).round(), (y + 8.0 * z - h).round()).size(w, h).px(3.0 * z).py(z).fill(ink(OUTLINE).alpha(0.85)).child(bold("mochi town", big, 0xfff7e0)).child(say(line, small, 0xe9d8b4))
}

// Beside it -----------------------------------------------------------------------------------

fn button(label: impl Into<String>, on: bool, tip: &str, f: impl Fn(&mut App) + 'static) -> El {
    let label = label.into();
    el().px(3.0).py(1.0).role("button").label(label.clone()).help(tip).hover_fill(c(0x222222)).child(say(label, 13.0, if on { FG } else { DIM })).on_press(move |s: &mut App| f(s))
}

fn panel(s: &App, w: f32, h: f32, full: bool) -> El {
    let mut p = col().size(w, h).border(if full { 0.0 } else { 1.0 }, c(LINE));
    let mut left = h;
    if full {
        p = p.child(term_bar(s, w));
        left -= 40.0;
    } else {
        let o = &s.prefs;
        let tools = row().flex_wrap().justify_end().gap(2.0).w_full()
            .child(button("[ quality ]", o.quality, "Smooth: the garden at your display's full refresh rate", |s| s.change(|p| p.quality = !p.quality)))
            .child(button("[ free time ]", o.free_time, "When a session finishes a piece of work, it gets a free moment to do as it likes", |s| s.change(|p| p.free_time = !p.free_time)))
            .child(button("[ typing ]", o.typing, "Letters pop and a little garden grows under the line as you type", |s| s.change(|p| p.typing = !p.typing)))
            .child(button("[ + new ]", true, "New Claude Code session (Cmd+T)", |s| s.open(None, None)))
            .child(button("[ terminal only ]", true, "Fill the window with the terminal (Cmd+Shift+Enter)", |s| s.change(|p| p.terminal_only = true)));
        let head = col().w_full().h(TOP).px(14.0).py(8.0).gap(2.0).child(say(format!("SESSIONS ({})", s.s.tabs.len()), 13.0, FG)).child(tools);
        let list = (s.s.tabs.len() as f32 * 35.0).min(h * 0.4);
        p = p.child(head).child(rule(w)).child(usage(s, w, true)).child(rule(w)).child(col().size(w, list).scroll(ScrollSpec::default()).children(s.s.tabs.iter().map(|t| list_row(s, t, w)))).child(rule(w));
        left -= TOP + 30.0 + list + 3.0;
    }
    p.child(terminal(s, w, left))
}

fn rule(w: f32) -> El {
    el().size(w, 1.0).fill(c(LINE))
}

fn plot_of<'a>(s: &'a App, t: &Tab) -> Option<&'a Plot> {
    s.s.world.find(&t.plot).map(|i| &s.s.world.plots[i])
}

fn list_row(s: &App, t: &Tab, w: f32) -> El {
    let Some(p) = plot_of(s, t) else { return el() };
    let on = s.s.active.as_ref() == Some(&t.id);
    let out = p.life.helpers.len();
    let (word, hex) = match state(p) {
        State::Asking => ("? needs you".into(), 0x8fc7ff),
        State::Done => ("! done".into(), 0xf0be5a),
        State::Working => (format!("{}{}", if p.built { "working" } else { "building" }, if out > 0 { format!(" +{out}") } else { String::new() }), 0x8fc78f),
        State::Ended => ("ended".into(), DIM),
        State::Idle => ("idle".into(), DIM),
    };
    let (id, end) = (t.id.clone(), t.id.clone());
    row().key(format!("list-{}", t.id)).size(w, 35.0).px(12.0).gap(8.0).items_center().fill(c(if on { 0x1f1f1f } else { BG })).hover_fill(c(0x1a1a1a))
        .child(face(p, 2.0))
        .child(el().grow(1.0).min_w(0.0).child(say(App::title(p), 13.0, FG).truncate()))
        .child(say(word, 12.0, hex))
        .child(button("x", false, "End this session (its garden is kept)", move |s| s.s.close(&end)))
        .on_press(move |s: &mut App| s.s.select(&id))
}

/// Smooth bars of what's left, coloured like the sky they stand for.
fn usage(s: &App, w: f32, across: bool) -> El {
    let (u, now) = (&s.s.world.usage, wall_ms() / 1000.0);
    let bar = |label: String, win: &Window, hex: u32, long: bool| {
        let left = win.left();
        let when = win.resets_at.and_then(|r| chrono::DateTime::from_timestamp(r as i64, 0)).map(|d| d.with_timezone(&chrono::Local).format(if long { "%a %-I%P" } else { "%-I:%M%P" }).to_string()).unwrap_or_default();
        row().gap(7.0).items_center()
            .child(el().w(if across { 0.0 } else { 38.0 }).min_w(label.chars().count() as f32 * 7.3).child(say(label, 12.0, FG)))
            .child(el().size(60.0, 5.0).fill(c(0x2a2a2a)).child(el().size(60.0 * left as f32, 5.0).fill(c(hex))))
            .child(say(format!("{:.0}%", left * 100.0), 12.0, FG))
            .child(say(when, 12.0, DIM))
    };
    let mut out = if across { row().size(w, 30.0).items_center().px(14.0).gap(18.0).clip_x().clip_y() } else { col().w(w).px(14.0).py(8.0).gap(5.0) };
    let (five, week) = (u.current(Span::Five, now), u.current(Span::Week, now));
    let sky = match u.five_left(now) { l if l > 0.35 => 0xf2c14e, l if l > 0.12 => 0xe98a6b, _ => 0x8f8fd6 };
    let field = match season(u.week_left(now)) { Season::Spring => 0xf29ac2, Season::Summer => 0x8db580, Season::Autumn => 0xe0913c, Season::Winter => 0xbfdbe8 };
    match &five {
        Some(w) => out = out.child(bar("5h".into(), w, sky, false)),
        // only the week known: a plan with no 5-hour limit, so no 5-hour bar
        None if week.is_none() => out = out.child(say("5h —", 12.0, DIM)),
        None => {}
    }
    out = match &week {
        Some(w) => out.child(bar("week".into(), w, field, true)),
        None => out.child(say("week —", 12.0, DIM)),
    };
    out = out.children(u.models(now).iter().map(|(n, w)| bar(n.to_lowercase(), w, 0xa58fd6, true)));
    if u.reset_held(now * 1000.0) {
        out = out.child(say("↺ reset ready", 12.0, 0x8fc78f));
    }
    out
}

// The garden path (terminal only) -------------------------------------------------------------

/// A sprout in a little pot, the pot in the project's colour.
const POT: &[&str] = &["..LL...LL..", ".LlLL.LLlL.", "..LLLtLLL..", ".....t.....", ".ooooooooo.", "oBBBBBBBBBo", ".oBBBBBBBo.", ".oBBBBBBso.", "..ossssso..", "...ooooo..."];

fn pot(project: &str) -> El {
    let f = project_flavour(project);
    art(&format!("pot:{}", f.name), || Raster::grid(POT, |ch| Some(match ch {
        'L' => rgb(0x7fb069), 'l' => rgb(0xb6dc8f), 't' => rgb(0x5e8f4a), 's' => f.shade, 'B' => f.body, 'o' => OUTLINE,
        _ => return None,
    })), 2.0)
}

/// The strip of grass along the bottom, with a few flowers in the mochi flavours.
fn grass(w: f32) -> El {
    art("grass", || {
        let mut g = Raster::new(160, 9);
        let mut r: i64 = 7;
        let mut next = move || { r = (r * 1103515245 + 12345) & 0x7fffffff; r as f64 / 0x7fffffff as f64 };
        g.fill(0, 5, 160, 4, rgb(0x4f7a3a));
        g.fill(0, 8, 160, 1, rgb(0x3f6630));
        for x in 0..160 {
            let h = if next() < 0.5 { 1 } else if next() < 0.6 { 2 } else { 3 };
            g.fill(x, 5 - h, 1, h, if next() < 0.5 { rgb(0x6f9e55) } else { rgb(0x5f8f49) });
        }
        let mut x = 4;
        while x < 157 {
            let f = FLAVOURS[(next() * 8.0) as usize].body;
            g.fill(x, 1, 1, 3, f);
            g.fill(x - 1, 2, 3, 1, f);
            g.fill(x, 2, 1, 1, rgb(0xfff3c4));
            x += 9 + (next() * 14.0) as i32;
        }
        g
    }, 2.0).size(w, 18.0)
}

/// Mixed towards `b` by `k`, for tiles tinted with a mochi's colour.
fn mix(a: u32, b: u32, k: f32) -> u32 {
    let ch = |s: u32| (((a >> s & 255) as f32 * (1.0 - k) + (b >> s & 255) as f32 * k) as u32) << s;
    ch(16) | ch(8) | ch(0)
}

fn light(st: State) -> El {
    let dot = |hex: u32, glow: f32| el().size(9.0, 9.0).radius(4.5).fill(c(hex)).shadow(0.0, 6.0, c(hex).alpha(glow));
    match st {
        State::Working => dot(0x6fd46f, 0.55),
        State::Asking => bold("!", 14.0, 0xff9d2e),
        State::Done => bold("!", 14.0, 0xf0be5a),
        State::Idle => dot(0xd65a4f, 0.33),
        State::Ended => dot(0xd65a4f, 0.0).opacity(0.55),
    }
}

fn path(s: &App, w: f32, h: f32) -> El {
    let narrow = w < 100.0;
    let mut head = row().w(w).h(44.0).px(10.0).gap(6.0).items_center().child(art("logo", || (*mochi("terracotta", Pose::Idle)).clone(), 2.0));
    if !narrow {
        head = head.child(say("mochi garden", 13.0, 0xefe6da)).child(el().px(6.0).radius(8.0).fill(c(0x25201c)).child(say(s.s.tabs.len().to_string(), 11.0, 0x8a7f72))).child(el().grow(1.0))
            .child(button("[+]", true, "New Claude Code session (Cmd+T)", |s| s.open(None, None)))
            .child(button("[garden]", true, "Back to the garden (Cmd+Shift+Enter)", |s| s.change(|p| p.terminal_only = false)));
    }
    // the open tabs by project, in the order each project first appears
    let mut groups: Vec<(String, Vec<(&Tab, &Plot)>)> = Vec::new();
    for (t, p) in s.s.tabs.iter().filter_map(|t| Some((t, plot_of(s, t)?))) {
        let key = p.cwd.clone().unwrap_or_default();
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push((t, p)),
            None => groups.push((key, vec![(t, p)])),
        }
    }
    let mut list = col().w(w).grow(1.0).min_h(0.0).px(8.0).py(6.0).gap(12.0).scroll(ScrollSpec::default());
    if groups.is_empty() && !narrow {
        list = list.child(say("no sessions yet: [+] plants one", 12.0, DIM));
    }
    for (cwd, tabs) in &groups {
        list = list.child(project(s, cwd, tabs, w - 16.0, narrow));
    }
    let mut side = col().size(w, h).fill(c(0x171513)).child(head).child(list).child(grass(w));
    if !narrow {
        side = side.child(days(s, w)).child(usage(s, w, false));
    }
    side
}

fn project(s: &App, cwd: &str, tabs: &[(&Tab, &Plot)], w: f32, narrow: bool) -> El {
    let name = project_name(cwd);
    let shut = s.prefs.folded.iter().any(|f| f == cwd);
    let (fold, here) = (cwd.to_string(), cwd.to_string());
    let mut head = row().w(w).h(26.0).px(6.0).gap(8.0).items_center().radius(8.0).hover_fill(c(0x1e1b18)).help(short_path(cwd)).child(pot(&name))
        .on_press(move |s: &mut App| {
            let fold = fold.clone();
            s.change(move |p| if p.folded.contains(&fold) { p.folded.retain(|f| *f != fold) } else { p.folded.push(fold) });
        });
    if !narrow {
        head = head.child(bold(name, 13.0, 0xe9dfd2));
        if let Some(b) = s.branches.get(cwd).cloned().flatten() {
            head = head.child(el().min_w(0.0).max_w(96.0).child(say(b, 11.0, 0x6f665c).truncate()));
        }
        head = head.child(el().grow(1.0).h(1.0).fill(c(mix(0x2b2621, project_flavour(&project_name(cwd)).body.0 >> 8, 0.2))));
        if shut {
            // folded: its sessions' lights in a row, so you still see who is working or wants you
            head = head.children(tabs.iter().take(8).map(|(_, p)| light(state(p))));
        }
        head = head.child(button("+", false, "New session here", move |s| s.open(None, Some(here.clone()).filter(|c| !c.is_empty())))).child(say(if shut { "▸" } else { "▾" }, 10.0, 0x5d544b));
    }
    let mut out = col().w(w).child(head);
    if !shut {
        for (i, (t, p)) in tabs.iter().enumerate() {
            out = out.child(node(s, t, p, w, i + 1 == tabs.len(), narrow));
        }
    }
    out
}

/// A session hanging off the vine: its mochi's face, its name, its light, and what it's doing.
fn node(s: &App, t: &Tab, p: &Plot, w: f32, last: bool, narrow: bool) -> El {
    let st = state(p);
    let on = s.s.active.as_ref() == Some(&t.id);
    let fl = flavour(&p.flavour).body.0 >> 8;
    let line = match (st, &t.news.pending) {
        (State::Asking, Some(Pending::Question { text, .. })) => Some(text.clone()),
        (State::Asking, Some(Pending::Permission { tool, detail })) => Some(format!("may it {}: {}?", if tool == "Bash" { "run" } else { "use" }, if detail.is_empty() { tool } else { detail })),
        (State::Asking, None) => Some("needs you".into()),
        (State::Working, _) => Some(t.news.doing.clone().unwrap_or_else(|| "thinking…".into())),
        _ => None,
    };
    let model = p.model.as_deref().and_then(model_label);
    let effort = p.effort_level.as_deref().and_then(|e| EFFORTS.iter().position(|x| *x == e));
    let since = ago(wall_ms() - p.last_stop.or(t.news.last_event).unwrap_or(t.started));
    let (id, end) = (t.id.clone(), t.id.clone());
    // hop while working, bounce while asking
    let hop = match st {
        State::Working if (s.now * 1000.0) as i64 % 640 < 160 => -3.0,
        State::Asking if (s.now * 1000.0) as i64 % 900 < 200 => -3.0,
        _ => 0.0,
    };
    let mut words = col().grow(1.0).min_w(0.0);
    if !narrow {
        words = words.child(say(App::title(p), 13.0, if on { 0xfff6ea } else if st == State::Ended { 0x7d7266 } else { 0xcfc6ba }).truncate());
        if let Some(l) = line {
            words = words.child(say(l, 11.0, if st == State::Asking { 0xa9cdee } else { 0x9b8f81 }).truncate());
        }
        if model.is_some() || effort.is_some() {
            let mut spec = row().gap(7.0).items_center();
            if let Some((family, label)) = &model {
                let hex = match family.as_str() { "opus" => 0x8f84a8, "fable" => 0x7a9a93, "sonnet" => 0xa08a72, "haiku" => 0x82977a, _ => 0x6f665c };
                spec = spec.child(say(label.clone(), 10.0, hex).truncate());
            }
            if let Some(e) = effort {
                spec = spec.child(row().gap(1.0).children((0..5).map(|i| el().size(3.0, 6.0).radius(1.0).fill(c(if i <= e { 0x6f665c } else { 0x2e2924 })))));
            }
            words = words.child(spec);
        }
    }
    let tile = if on { mix(0x26211d, fl, 0.1) } else { 0x171513 };
    let mut r = row().key(format!("node-{}", t.id)).w(w - if narrow { 0.0 } else { 30.0 }).px(6.0).py(5.0).gap(8.0).radius(9.0).fill(c(tile)).hover_fill(c(if on { tile } else { 0x1e1b18 })).border(1.0, c(if on { mix(0x39322b, fl, 0.2) } else { tile })).help(format!("{}\n{since}", p.title.clone().unwrap_or_default()))
        .child(el().size(26.0, 22.0).child(face(p, 2.0).absolute(0.0, hop)))
        .child(words);
    if !narrow {
        r = r.child(el().size(16.0, 17.0).center().child(light(st))).child(button("×", false, "End this session (its garden is kept)", move |s| s.s.close(&end)));
    }
    let r = r.on_press(move |s: &mut App| s.s.select(&id));
    if narrow {
        return r;
    }
    // the vine it hangs off, with a leaf, or a flower for the one you're in
    let vine = c(0x4a6a38);
    let leaf = if on { el().absolute(4.0, 15.0).size(6.0, 6.0).radius(3.0).fill(c(fl)).border(1.5, c(0xfff3c4)) } else { el().absolute(5.0, 10.0).size(6.0, 5.0).radius(2.5).fill(c(0x74a85a)) };
    let stem = if last { el().absolute(0.0, 0.0).size(2.0, 18.0) } else { el().pin(Some(0.0), Some(0.0), None, Some(0.0)).w(2.0) };
    let stalk = el().w(12.0).child(stem.fill(vine)).child(el().absolute(0.0, 17.0).size(11.0, 2.0).fill(vine)).child(leaf);
    let mut out = col().w(w - 18.0).child(row().items_stretch().child(stalk).child(r));
    let done = p.life.done_helpers.iter().map(|(_, label)| (label, None));
    let working = p.life.helpers.iter().filter(|h| h.state != Out::Returning).map(|h| (&h.label, Some(h.doing.clone().unwrap_or_else(|| "helping out".into()))));
    for (label, doing) in working.chain(done) {
        let busy = doing.is_some();
        out = out.child(row().px(38.0).py(1.0).gap(7.0).child(art(&format!("mini:{}", p.flavour), || (*mini(&p.flavour)).clone(), 2.0).opacity(if busy { 1.0 } else { 0.75 }))
            .child(col().grow(1.0).min_w(0.0).child(say(label.clone(), 12.0, if busy { 0xb3a99c } else { 0x8f857a }).truncate()).child(say(doing.unwrap_or_else(|| "done".into()), 10.5, 0x7d7266).truncate())));
    }
    el().w(w).px(18.0).child(out)
}

/// A square per day for the last weeks, greener the more tokens that day used.
fn days(s: &App, w: f32) -> El {
    let hours = s.days.iter().map(|(h, split)| (h.clone(), split.iter().map(|(f, n)| (f.clone(), *n as f64)).collect())).collect();
    let days = calendar::days(&hours, &chrono::Local::now());
    let size = ((w - 28.0) / calendar::WEEKS as f32).floor();
    let greens = [0x241f1b, 0x2f4a28, 0x47703a, 0x669c4e, 0x93cf6b];
    let square = |d: &calendar::Day| {
        let split = d.split.iter().map(|(f, n)| format!("{f} {}", short_count(*n))).collect::<Vec<_>>().join(" · ");
        let tip = format!("{}: {}\n{split}", d.date.format("%a, %b %-d"), if d.total > 0.0 { format!("{} tokens", short_count(d.total)) } else { "nothing".into() });
        let e = el().size(size - 2.0, size - 2.0).radius(2.0);
        if d.future { e } else { e.fill(c(greens[d.level as usize])).border(if d.today { 1.0 } else { 0.0 }, c(0xfff3c4)).help(tip) }
    };
    let today = days.iter().find(|d| d.today).map_or(0.0, |d| d.total);
    let caption = if s.days.is_empty() { row().child(say("counting your days…", 10.0, 0x7d7266)) } else { row().w(w - 28.0).justify_between().child(say(format!("last {} weeks", calendar::WEEKS), 10.0, 0x7d7266)).child(say(format!("today {}", short_count(today)), 10.0, 0x7d7266)) };
    col().w(w).px(14.0).py(8.0).gap(5.0).fill(c(0x171513)).child(caption).child(row().gap(2.0).children(days.chunks(7).map(|week| col().gap(2.0).children(week.iter().map(square)))))
}

/// The bar above the terminal: which session, where, and how it's doing.
fn term_bar(s: &App, w: f32) -> El {
    let bar = row().size(w, 40.0).px(12.0).gap(10.0).items_center().fill(c(0x171513));
    let Some((t, p)) = s.s.tabs.iter().find(|t| Some(&t.id) == s.s.active.as_ref()).and_then(|t| Some((t, plot_of(s, t)?))) else { return bar };
    let _ = t;
    let cwd = p.cwd.as_deref().unwrap_or("");
    let branch = s.branches.get(cwd).cloned().flatten().map_or(String::new(), |b| format!(" · {b}"));
    let (word, hex) = match state(p) { State::Asking => ("needs you", 0xff9d2e), State::Done => ("done", 0xf0be5a), State::Ended => ("ended", DIM), State::Working => ("working", 0x6fd46f), State::Idle => ("idle", 0x9b8f81) };
    bar.child(face(p, 2.0)).child(col().grow(1.0).min_w(0.0).child(say(App::title(p), 13.0, 0xfff6ea).truncate()).child(say(format!("{}{branch}", short_path(cwd)), 11.0, 0x8a7f72).truncate())).child(say(word, 12.0, hex))
}

// The terminal --------------------------------------------------------------------------------

fn terminal(s: &App, w: f32, h: f32) -> El {
    let (iw, ih) = (w - 14.0, h - 10.0);
    s.term_room.set(Size { cols: (iw / CELL.0).max(2.0) as usize, rows: (ih / CELL.1).max(1.0) as usize });
    let area = el().key("terminal").size(w, h).clip_x().clip_y().fill(c(BG));
    let Some(t) = s.s.tabs.iter().find(|t| Some(&t.id) == s.s.active.as_ref()) else {
        return area.child(col().w_full().h_full().center().gap(8.0).child(say("no sessions yet", 13.0, FG)).child(say("start a session to plant your first seed", 13.0, DIM)).child(button("[ + new session ]", true, "New Claude Code session (Cmd+T)", |s| s.open(None, None))));
    };
    let mut screen = el().absolute(10.0, 6.0).size(iw, ih).children(t.term.runs().iter().map(draw_run));
    if let Some((col, row)) = t.term.caret() {
        screen = screen.child(el().key("caret").absolute(col as f32 * CELL.0, row as f32 * CELL.1).size(CELL.0, CELL.1).fill(c(FG).alpha(if s.s.focused { 0.85 } else { 0.3 })).ime_cursor());
    }
    if let Some(at) = s.stepped {
        let (cw, ch) = (s.canvas.w as f32 * PX as f32, s.canvas.h as f32 * PX as f32);
        screen = screen.child(el().key("typefx").absolute(0.0, 0.0).size(cw, ch).pixels(&s.layer).image_filter(ImageFilter::Nearest));
        screen = screen.children(t.fx.ghosts.iter().map(|g| draw_ghost(g, at)));
    }
    area.on_wheel(|s: &mut App, e: WheelEvent, _: &mut Tx| { s.scroll(e.dy); true }).child(screen)
}

fn draw_run(r: &Run) -> El {
    let ink = if r.dim { c(r.fg).alpha(0.5) } else { c(r.fg) };
    let width = r.cols as f32 * CELL.0;
    let mut cell = el().absolute(r.col as f32 * CELL.0, r.row as f32 * CELL.1).size(width, CELL.1);
    if let Some(bg) = r.bg {
        cell = cell.fill(c(bg));
    }
    if r.text.chars().all(|c| term::block(c).is_some()) {
        for (i, ch) in r.text.chars().enumerate() {
            cell = cell.children(term::block(ch).into_iter().flatten().map(|[x, y, w, h, solid]| {
                el().absolute((i as f32 + x) * CELL.0, y * CELL.1).size(w * CELL.0, h * CELL.1).fill(ink.alpha(ink.a * solid))
            }));
        }
    } else {
        let style = TextStyle { line_height: CELL.1, family: FONT, italic: r.italic, ..TextStyle::new(13.0, if r.bold { 700.0 } else { 400.0 }) };
        let mut t = text(r.text.clone()).font(style).color(ink);
        if r.strike {
            t = t.strike(0, r.text.len(), None);
        }
        cell = cell.child(t);
    }
    if r.underline {
        cell = cell.child(el().absolute(0.0, CELL.1 - 2.0).size(width, 1.0).fill(ink));
    }
    cell
}

/// A letter you just typed, large and pale, shrinking into the one the terminal drew.
fn draw_ghost(g: &Ghost, now: f64) -> El {
    let k = ((now - g.born) / GHOST).clamp(0.0, 1.0);
    let settled = 1.0 - (1.0 - k).powi(3);
    let style = TextStyle { line_height: CELL.1, family: FONT, ..TextStyle::new(13.0, 700.0) };
    el().absolute(g.col as f32 * CELL.0, g.row as f32 * CELL.1).size(CELL.0, CELL.1).scale((g.scale + (1.0 - g.scale) * settled) as f32).opacity((1.0 - settled) as f32).child(text(g.ch.to_string()).font(style).color(ink(g.ink)))
}
