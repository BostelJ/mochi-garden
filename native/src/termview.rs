//! The terminal as it's drawn: its text, the caret, and the typing effects over it.

use mochi_core::typefx::{GHOST, Ghost, PX};
use rune::tok::TextStyle;
use rune::{El, ImageFilter, Tx, WheelEvent, col, el, text};

use crate::app::App;
use crate::term::{self, BG, FG, Run, Size};
use crate::ui::{CELL, DIM, FONT, button, c, ink, say};

pub fn view(s: &App, w: f32, h: f32) -> El {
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
