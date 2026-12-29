//! Mochi Garden without a browser. For now: one terminal in a window, to prove Rune can carry it.
//!   cargo run -- -- <program> [args]         runs the program (your shell if none is given)
//!   MOCHI_REPLAY=<file> cargo run -- --snap out.png     draws a recorded screen, with no window

mod sessions;
mod term;

use std::cell::Cell;
use std::path::PathBuf;

use mochi_core::raster::Raster;
use mochi_core::typefx::{GHOST, Ghost, PX, TypeFx};
use portable_pty::CommandBuilder;
use rune::tok::{Family, TextStyle};
use rune::{AppSpec, Color, Cx, El, ImageFilter, Key, KeyEvent, Pixels, Tx, Waker, WheelEvent, el, text};
use term::{BG, FG, Held, Press, Run, Size, Terminal};

const FONT: Family = Family::Named("'Cascadia Mono', Consolas, 'SF Mono', Menlo");
const FONT_SIZE: f32 = 13.0;
/// A cell in points: Menlo's own advance at 13, and the line height the browser version used.
const CELL: (f32, f32) = (7.826, 15.0);
const PAD: (f32, f32) = (10.0, 6.0);

struct State {
    term: Terminal,
    /// the size the window has room for, noted while drawing and applied before the next frame
    room: Cell<Size>,
    wheel: f32,
    fx: TypeFx,
    /// the typing effects' picture, laid over the terminal
    layer: Pixels,
    canvas: Raster,
    /// when the effects last moved on, while they are moving
    stepped: Option<f64>,
}

fn replay() -> Option<Vec<u8>> {
    std::env::var_os("MOCHI_REPLAY").and_then(|f| std::fs::read(f).ok())
}

fn init() -> State {
    let size = Size { cols: 100, rows: 40 };
    let mut term = Terminal::blank(size);
    if let Some(bytes) = replay() {
        term.feed(&bytes);
    }
    let fx = TypeFx::new("matcha", (CELL.0 as f64, CELL.1 as f64), 1);
    State { term, room: Cell::new(size), wheel: 0.0, fx, layer: Pixels::new(), canvas: Raster::new(1, 1), stepped: None }
}

fn setup(s: &mut State, waker: Waker) {
    if replay().is_some() {
        return;
    }
    // everything before a -- is for Rune's own tools
    let mut args = std::env::args().skip_while(|a| a != "--").skip(1);
    let program = args.next().or_else(|| std::env::var("SHELL").ok()).unwrap_or_else(|| "/bin/sh".into());
    let mut cmd = CommandBuilder::new(program);
    cmd.args(args);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    match Terminal::spawn(s.term.size, cmd, &cwd, move || waker()) {
        Ok(t) => s.term = t,
        Err(e) => s.term.feed(format!("\x1b[31mCould not start: {e}\x1b[0m").as_bytes()),
    }
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let room = s.room.get();
    let resized = room != s.term.size && s.term.running();
    if resized {
        s.term.resize(room);
        s.fx.reset();
    }
    let fresh = s.term.pump();
    if fresh && let Some(look) = s.term.look() {
        s.fx.shown(&look, now);
    }
    move_effects(s, now, tx) || fresh || resized
}

/// Move the typing effects on and draw them; asks for the next frame only while they are moving.
fn move_effects(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if !s.fx.busy() && s.stepped.is_none() {
        return false;
    }
    let dt = s.stepped.map_or(0.0, |t| (now - t).clamp(0.0, 0.05));
    let popping = !s.fx.ghosts.is_empty();
    s.fx.step(dt, now);
    s.stepped = s.fx.busy().then_some(now);
    let (w, h) = ((s.term.size.cols as f64 * CELL.0 as f64 / PX).ceil() as i32, (s.term.size.rows as f64 * CELL.1 as f64 / PX).ceil() as i32);
    if (s.canvas.w, s.canvas.h) != (w, h) {
        s.canvas = Raster::new(w, h);
    }
    s.canvas.clear();
    s.fx.draw(&mut s.canvas, now);
    s.layer.set(w as u32, h as u32, s.canvas.px.clone());
    if s.stepped.is_some() {
        tx.wake_at(now + 1.0 / 60.0);
    }
    popping // the letters are drawn by `view`; everything else is only the picture above
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let press = match &ev.key {
        Key::Text(t) if !ev.mods.cmd || ev.mods.ctrl => Press::Text(t.clone()),
        Key::Command(c) if ev.mods.ctrl => Press::Text(c.to_string()),
        Key::Enter => Press::Enter,
        Key::Backspace => Press::Backspace,
        Key::Delete => Press::Delete,
        Key::Tab => Press::Tab,
        Key::Escape => Press::Escape,
        Key::Up => Press::Up,
        Key::Down => Press::Down,
        Key::Left => Press::Left,
        Key::Right => Press::Right,
        Key::Home => Press::Home,
        Key::End => Press::End,
        Key::PageUp => Press::PageUp,
        Key::PageDown => Press::PageDown,
        _ => return false,
    };
    let held = Held { shift: ev.mods.shift, ctrl: ev.mods.ctrl, alt: ev.mods.alt };
    let bytes = term::encode(&press, held, s.term.mode());
    if let Ok(typed) = std::str::from_utf8(&bytes) {
        s.fx.input(typed, s.term.look().as_ref(), tx.clock());
        tx.request_poll();
    }
    s.term.send(bytes);
    true
}

fn on_wheel(s: &mut State, ev: WheelEvent, _: &mut Tx) -> bool {
    s.wheel += ev.dy / CELL.1;
    let lines = s.wheel.trunc();
    s.wheel -= lines;
    s.term.scroll(lines as i32);
    true
}

fn draw_run(r: &Run) -> El {
    let style = TextStyle { line_height: CELL.1, family: FONT, italic: r.italic, ..TextStyle::new(FONT_SIZE, if r.bold { 700.0 } else { 400.0 }) };
    let ink = Color::srgb(r.fg);
    let width = r.cols as f32 * CELL.0;
    let ink = if r.dim { ink.alpha(0.5) } else { ink };
    let mut cell = el().absolute(r.col as f32 * CELL.0, r.row as f32 * CELL.1).size(width, CELL.1);
    if r.text.chars().all(|c| term::block(c).is_some()) {
        for (i, c) in r.text.chars().enumerate() {
            cell = cell.children(term::block(c).into_iter().flatten().map(|[x, y, w, h, solid]| {
                el().absolute((i as f32 + x) * CELL.0, y * CELL.1).size(w * CELL.0, h * CELL.1).fill(ink.alpha(ink.a * solid))
            }));
        }
    } else {
        let mut t = text(r.text.clone()).font(style).color(ink);
        if r.strike {
            t = t.strike(0, r.text.len(), None);
        }
        cell = cell.child(t);
    }
    if let Some(bg) = r.bg {
        cell = cell.fill(Color::srgb(bg));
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
    let style = TextStyle { line_height: CELL.1, family: FONT, ..TextStyle::new(FONT_SIZE, 700.0) };
    el().absolute(g.col as f32 * CELL.0, g.row as f32 * CELL.1)
        .size(CELL.0, CELL.1)
        .scale((g.scale + (1.0 - g.scale) * settled) as f32)
        .opacity((1.0 - settled) as f32)
        .child(text(g.ch.to_string()).font(style).color(Color::srgb(g.ink.0 >> 8)))
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let (w, h) = cx.window_size();
    s.room.set(Size { cols: ((w - PAD.0 * 2.0) / CELL.0) as usize, rows: ((h - PAD.1 * 2.0) / CELL.1) as usize });
    let mut screen = el().absolute(PAD.0, PAD.1).size(w - PAD.0 * 2.0, h - PAD.1 * 2.0).children(s.term.runs().iter().map(draw_run));
    if let Some((col, row)) = s.term.caret() {
        screen = screen.child(el().key("caret").absolute(col as f32 * CELL.0, row as f32 * CELL.1).size(CELL.0, CELL.1).fill(Color::srgb(FG).alpha(0.85)).ime_cursor());
    }
    if s.stepped.is_some() {
        let (w, h) = (s.canvas.w as f32 * PX as f32, s.canvas.h as f32 * PX as f32);
        screen = screen.child(el().key("typefx").absolute(0.0, 0.0).size(w, h).pixels(&s.layer).image_filter(ImageFilter::Nearest));
        screen = screen.children(s.fx.ghosts.iter().map(|g| draw_ghost(g, s.stepped.unwrap_or_default())));
    }
    el().w_full().h_full().fill(Color::srgb(BG)).on_wheel(on_wheel).child(screen)
}

fn main() {
    rune::run(AppSpec::<State> { setup: Some(setup), poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("Mochi Garden (Rust)", (820.0, 620.0), init, view) });
}
