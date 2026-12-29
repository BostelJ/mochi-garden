//! Mochi Garden without a browser. For now: one terminal in a window, to prove Rune can carry it.
//!   cargo run -- <program> [args]            runs the program (your shell if none is given)
//!   MOCHI_REPLAY=<file> cargo run -- --snap out.png     draws a recorded screen, with no window

mod term;

use std::cell::Cell;
use std::path::PathBuf;

use portable_pty::CommandBuilder;
use rune::tok::{Family, TextStyle};
use rune::{AppSpec, Color, Cx, El, Key, KeyEvent, Tx, Waker, WheelEvent, el, text};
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
    State { term, room: Cell::new(size), wheel: 0.0 }
}

fn setup(s: &mut State, waker: Waker) {
    if replay().is_some() {
        return;
    }
    let mut args = std::env::args().skip(1).filter(|a| !a.starts_with("--"));
    let program = args.next().or_else(|| std::env::var("SHELL").ok()).unwrap_or_else(|| "/bin/sh".into());
    let mut cmd = CommandBuilder::new(program);
    cmd.args(args);
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    match Terminal::spawn(s.term.size, cmd, &cwd, move || waker()) {
        Ok(t) => s.term = t,
        Err(e) => s.term.feed(format!("\x1b[31mCould not start: {e}\x1b[0m").as_bytes()),
    }
}

fn poll(s: &mut State, _: f64, _: &mut Tx) -> bool {
    let room = s.room.get();
    let resized = room != s.term.size && s.term.running();
    if resized {
        s.term.resize(room);
    }
    s.term.pump() || resized
}

fn on_key(s: &mut State, ev: &KeyEvent, _: &mut Tx) -> bool {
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
    s.term.send(term::encode(&press, held, s.term.mode()));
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
    let mut t = text(r.text.clone()).font(style).color(if r.dim { ink.alpha(0.5) } else { ink });
    if r.strike {
        t = t.strike(0, r.text.len(), None);
    }
    let mut cell = el().absolute(r.col as f32 * CELL.0, r.row as f32 * CELL.1).size(width, CELL.1).child(t);
    if let Some(bg) = r.bg {
        cell = cell.fill(Color::srgb(bg));
    }
    if r.underline {
        cell = cell.child(el().absolute(0.0, CELL.1 - 2.0).size(width, 1.0).fill(ink));
    }
    cell
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let (w, h) = cx.window_size();
    s.room.set(Size { cols: ((w - PAD.0 * 2.0) / CELL.0) as usize, rows: ((h - PAD.1 * 2.0) / CELL.1) as usize });
    let mut screen = el().absolute(PAD.0, PAD.1).size(w - PAD.0 * 2.0, h - PAD.1 * 2.0).children(s.term.runs().iter().map(draw_run));
    if let Some((col, row)) = s.term.caret() {
        screen = screen.child(el().key("caret").absolute(col as f32 * CELL.0, row as f32 * CELL.1).size(CELL.0, CELL.1).fill(Color::srgb(FG).alpha(0.85)).ime_cursor());
    }
    el().w_full().h_full().fill(Color::srgb(BG)).on_wheel(on_wheel).child(screen)
}

fn main() {
    rune::run(AppSpec::<State> { setup: Some(setup), poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("Mochi Garden (Rust)", (820.0, 620.0), init, view) });
}
