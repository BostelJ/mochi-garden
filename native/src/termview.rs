//! The terminal as it's drawn: its text, the caret, and the typing effects over it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use alacritty_terminal::vte::ansi::CursorShape;
use mochi_core::typefx::{Letter, PX, fire};
use rune::shape::Shape;
use rune::text::{Span, advance};
use rune::tok::TextStyle;
use rune::{BlendMode, Cursor, El, GridRow, ImageFilter, Pixels, PointerButton, PointerEvent, Tx, WheelEvent, col, el, grid, text};

use crate::app::App;
use crate::dialogs;
use crate::pane::CORNER;
use crate::sessions::Tab;
use crate::term::{self, BG, FG, Link, Run, Size};
use crate::ui::{CELL, DIM, FONT, c, ink, say};

const SELECTED: u32 = 0x3a3a3a;

/// All that a row's picture depends on.
#[derive(PartialEq, Eq, Hash)]
struct Look {
    runs: Vec<Run>,
    selected: Option<Range<usize>>,
    /// the columns of the link under the pointer
    link: Option<Range<usize>>,
}

/// The rows as they were last drawn. A row that still looks the same is handed back as it was,
/// wherever it has scrolled to, so only new ones are laid out.
#[derive(Default)]
pub struct Rows {
    /// the tab, version and link these were made for
    of: (String, u64, Option<Link>),
    shown: Vec<Rc<GridRow>>,
    made: HashMap<Look, Rc<GridRow>>,
}

impl Rows {
    fn update(&mut self, t: &Tab, link: &Option<Link>) -> Vec<Rc<GridRow>> {
        let new = self.shown.is_empty() || (&self.of.0, self.of.1, &self.of.2) != (&t.id, t.term.version, link);
        if new {
            self.of = (t.id.clone(), t.term.version, link.clone());
            let mut looks: Vec<Look> = t.term.selection().into_iter().map(|selected| Look { runs: vec![], selected, link: None }).collect();
            for r in t.term.runs() {
                let row = r.row;
                // the same row further up is still the same row
                looks[row].runs.push(Run { row: 0, ..r });
            }
            for (row, cols) in link.iter().flat_map(|l| &l.cells) {
                // (the screen may have shrunk since the link was found)
                looks.iter_mut().skip(*row).take(1).for_each(|l| l.link = Some(cols.clone()));
            }
            let mut old = std::mem::take(&mut self.made);
            self.shown.clear();
            for look in looks {
                let row = old.remove(&look).or_else(|| self.made.get(&look).cloned()).unwrap_or_else(|| Rc::new(draw_row(&look, t.term.size.cols)));
                self.shown.push(row.clone());
                self.made.insert(look, row);
            }
        }
        self.shown.clone()
    }
}

pub fn view(s: &App, w: f32, h: f32) -> El {
    let (iw, ih) = (w - CORNER.0 - 4.0, h - CORNER.1 - 4.0);
    s.term_room.set(Size { cols: (iw / CELL.0).max(2.0) as usize, rows: (ih / CELL.1).max(1.0) as usize });
    let area = el().key("terminal").size(w, h).clip_x().clip_y().fill(c(BG));
    let Some(t) = s.s.tabs.iter().find(|t| Some(&t.id) == s.s.active.as_ref()) else {
        return area.child(col().w_full().h_full().center().gap(8.0).child(say("no sessions yet", 13.0, FG)).child(say("start a session to plant your first seed", 13.0, DIM)).child(dialogs::plus(s, "[ + new session ]", "new-empty")));
    };
    thread_local!(static ROWS: RefCell<Rows> = RefCell::default());
    let rows = ROWS.with(|r| r.borrow_mut().update(t, &s.pane.link));
    let mut screen = el().absolute(CORNER.0, CORNER.1).size(iw, ih).child(grid(t.term.size.cols as u16, CELL.0, CELL.1, rows)).children(caret(s, t));
    if let Some(at) = s.stepped {
        let (cw, ch) = (s.canvas.w as f32 * PX as f32, s.canvas.h as f32 * PX as f32);
        let sparks = el().key("typefx").absolute(0.0, 0.0).size(cw, ch).pixels(&s.layer).image_filter(ImageFilter::Nearest);
        screen = screen.children(burning(t, at, sparks));
    }
    let pointer = if s.pane.link.is_some() { Cursor::Pointer } else if t.term.listens() { Cursor::Default } else { Cursor::Text };
    // nothing here glides to its place: a caret or a scrollbar is where it is
    area.instant_changes()
        .cursor(pointer)
        .pointer_buttons([PointerButton::Middle, PointerButton::Secondary])
        .on_drag(|s: &mut App, d, tx| s.pane_drag(d, tx))
        .on_secondary_press_local(|s: &mut App, _: PointerEvent, tx: &mut Tx| s.right_click(tx))
        .on_pointer_move_local(|s: &mut App, e, tx| s.pane_hover(e, tx))
        .on_hover_change(|s: &mut App, inside, _: &mut Tx| if !inside { s.pane_left() })
        .on_wheel(|s: &mut App, e: WheelEvent, tx: &mut Tx| { s.scroll(e, tx); true })
        .child(screen)
        .children(scrollbar(t, w, h))
}

/// Where the screen is in all there is to scroll through; only while scrolled back.
fn scrollbar(t: &Tab, w: f32, h: f32) -> Option<El> {
    let (back, history) = t.term.scrolled();
    let all = (history + t.term.size.rows) as f32;
    let tall = (h * t.term.size.rows as f32 / all).max(20.0);
    let top = (h - tall) * (1.0 - back as f32 / history.max(1) as f32);
    (back > 0).then(|| el().key("scrollbar").absolute(w - 4.0, top).size(3.0, tall).radius(1.5).fill(c(0x5a5a5a)))
}

/// The caret with the letter it stands on, or in its place what an input method is composing. It
/// stays there unseen while the program hides it, for the input method to know where to write.
fn caret(s: &App, t: &Tab) -> Vec<El> {
    let at = t.term.cursor();
    let (x, y, w) = (at.col as f32 * CELL.0, at.row as f32 * CELL.1, at.cols as f32 * CELL.0);
    let place = el().key("caret").ime_cursor();
    if !s.pane.composing.is_empty() {
        let style = style(false, false);
        let wide = advance(&s.pane.composing, style);
        let x = x.min(t.term.size.cols as f32 * CELL.0 - wide).max(0.0);
        let words = el().key("composing").absolute(x, y).size(wide, CELL.1).fill(c(SELECTED)).child(text(s.pane.composing.clone()).font(style).color(c(FG))).child(el().absolute(0.0, CELL.1 - 2.0).size(wide, 1.0).fill(c(FG)));
        return vec![words, place.absolute(x, y).size(wide, CELL.1)];
    }
    let light = c(FG).alpha(if s.s.focused { 0.85 } else { 0.3 });
    let place = place.live_opacity(&s.pane.lit);
    vec![match at.shape {
        CursorShape::Hidden => place.absolute(x, y).size(w, CELL.1),
        CursorShape::Beam => place.absolute(x, y).size(2.0, CELL.1).fill(light),
        CursorShape::Underline => place.absolute(x, y + CELL.1 - 2.0).size(w, 2.0).fill(light),
        _ if s.s.focused => place.absolute(x, y).size(w, CELL.1).fill(light).child(text(at.on).font(style(false, false)).color(c(BG))),
        _ => place.absolute(x, y).size(w, CELL.1).fill(light),
    }]
}

fn style(bold: bool, italic: bool) -> TextStyle {
    TextStyle { line_height: CELL.1, family: FONT, italic, ..TextStyle::new(13.0, if bold { 700.0 } else { 400.0 }) }
}

fn draw_row(look: &Look, cols: usize) -> GridRow {
    // Plain letters are one line of text, one byte to a column. Anything else is pinned to its
    // column, since it may come from another font with another width.
    let (mut line, mut spans, mut shape) = (vec![b' '; cols], Vec::new(), Shape::new());
    let colour = |r: &Run| if r.dim { c(r.fg).alpha(0.5) } else { c(r.fg) };
    let bar = |shape: &mut Shape, cols: Range<usize>, y: f32, ink| *shape = std::mem::take(shape).rect([cols.start as f32 * CELL.0, y, cols.len() as f32 * CELL.0, 1.0], ink);
    for r in look.runs.iter().filter(|r| r.text.is_ascii()) {
        line[r.col..r.col + r.cols].copy_from_slice(r.text.as_bytes());
        let mut span = Span::new(r.col, r.col + r.cols).color(colour(r));
        span.italic = r.italic;
        spans.push(if r.bold { span.weight(700.0) } else { span });
    }
    // the font's letters are a hair off the cell's width, which adds up along a row
    let plain = style(false, false);
    let line = String::from_utf8(line).unwrap_or_default();
    let mut row = GridRow::new(line, spans, TextStyle { tracking: CELL.0 - advance("0", plain), ..plain }).color(c(FG));
    for r in &look.runs {
        let (ink, over) = (colour(r), r.col..r.col + r.cols);
        if let Some(bg) = r.bg {
            row = row.fill(over.start as u16, over.end as u16, c(bg));
        }
        if r.text.chars().all(|c| term::block(c).is_some()) {
            for (i, ch) in r.text.chars().enumerate() {
                for [x, y, w, h, solid] in term::block(ch).into_iter().flatten() {
                    shape = shape.rect([((r.col + i) as f32 + x) * CELL.0, y * CELL.1, w * CELL.0, h * CELL.1], ink.alpha(ink.a * solid));
                }
            }
        } else if !r.text.is_ascii() {
            row = row.cell(r.col as u16, r.cols as u16, r.text.clone(), style(r.bold, r.italic), ink);
        }
        if r.underline {
            bar(&mut shape, over.clone(), CELL.1 - 2.0, ink);
        }
        if r.strike {
            bar(&mut shape, over, CELL.1 / 2.0, ink);
        }
    }
    if let Some(cols) = look.link.clone() {
        bar(&mut shape, cols, CELL.1 - 2.0, c(FG));
    }
    if let Some(cols) = &look.selected {
        row = row.fill(cols.start as u16, cols.end as u16, c(SELECTED));
    }
    row.shape(shape)
}

/// A soft round firelight.
fn halo() -> Pixels {
    thread_local!(static HALO: Pixels = {
        let n = 48;
        let mut px = Vec::with_capacity(n * n * 4);
        for i in 0..n * n {
            let at = |v: usize| (v as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let k = (1.0 - at(i % n).hypot(at(i / n))).max(0.0);
            px.extend([255, 122, 28, (k * k * 255.0) as u8]);
        }
        Pixels::from_rgba(n as u32, n as u32, px)
    });
    HALO.with(Clone::clone)
}

/// The letters you just typed, over the ones the terminal drew: the light they throw, a bare page
/// under those still coming down, the sparks, and on top the letters themselves by their heat.
fn burning(t: &Tab, now: f64, sparks: El) -> Vec<El> {
    let letters = &t.fx.letters;
    if letters.is_empty() {
        return vec![sparks];
    }
    let place = |l: &Letter| (l.col as f32 * CELL.0, l.row as f32 * CELL.1, l.cells as f32 * CELL.0);
    let bare = letters.iter().filter(|l| l.landing(now)).filter_map(|l| {
        let ((x, y, w), (_, ground)) = (place(l), t.term.cell(l.col, l.row)?);
        Some(el().absolute(x, y).size(w, CELL.1).fill(c(ground)))
    });
    // light adds up, as light does
    let light = letters.iter().map(|l| {
        let ((x, y, w), (wide, bright)) = (place(l), l.glow(now));
        let r = wide as f32 / 2.0;
        el().absolute(x + w / 2.0 - r, y + CELL.1 / 2.0 - r * 0.8).size(r * 2.0, r * 1.6).pixels(&halo()).image_filter(ImageFilter::Linear).opacity(bright as f32)
    });
    let size = |n: usize, cell: f32| n as f32 * cell;
    let light = el().key("glow").absolute(0.0, 0.0).size(size(t.term.size.cols, CELL.0), size(t.term.size.rows, CELL.1)).blend_mode(BlendMode::PlusLighter).children(light);
    let hot = letters.iter().filter_map(|l| {
        let ((x, y, w), heat, scale) = (place(l), l.heat(now), l.scale(now)?);
        // above the line until it hits, and at the end it fades into the terminal's own
        let above = ((scale - 1.0).max(0.0) * 7.0) as f32;
        Some(el().absolute(x, y - above).size(w, CELL.1).scale(scale as f32).opacity((heat * 4.0).min(1.0) as f32).child(text(l.ch.to_string()).font(style(false, false)).color(ink(fire(heat)))))
    });
    let mut out: Vec<El> = bare.collect();
    out.extend([light, sparks]);
    out.extend(hot);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::plot::Saved;

    const LINE: &str = "make the login page load faster and fix the button";

    /// Types `LINE`, a letter every `GAP` seconds from 0.5 s on, as a program that echoes would show it.
    fn typist(s: &mut App, now: f64, gap: f64) {
        let done = s.s.current().map_or(0, |t| t.term.row_text(3).chars().count().saturating_sub(2));
        let due = (((now - 0.5) / gap).floor() + 1.0).max(0.0) as usize;
        let Some(t) = s.s.current() else { return };
        if now < 0.4 {
            if t.term.row_text(3).is_empty() && t.term.size.rows > 5 {
                t.term.feed("\x1b[2J\x1b[H\x1b[90m● \x1b[0mDone. The tests pass.\r\n\r\n\x1b[90m────────────────────────────────────────────────────────────────────────────────\x1b[0m\r\n❯ ".as_bytes());
            }
            return;
        }
        // (a trailing space isn't seen in the row, so count by the caret)
        let done = t.term.look().map_or(done, |l| l.col.saturating_sub(2));
        for ch in LINE.chars().take(due).skip(done) {
            t.fx.input(&ch.to_string(), t.term.look().as_ref(), now);
            t.term.feed(ch.to_string().as_bytes());
            t.fx.shown(&t.term.look().unwrap(), now);
        }
    }

    /// The typing effects at three speeds, a few frames apart, to look at:
    ///   MOCHI_PICTURES=<folder> cargo test burning_pictures -- --ignored
    #[test]
    #[ignore = "draws pictures to look at"]
    fn burning_pictures() {
        let dir = std::path::PathBuf::from(std::env::var_os("MOCHI_PICTURES").expect("MOCHI_PICTURES"));
        let shoot = |name: &str, at: f64, poll: fn(&mut App, f64, &mut Tx) -> bool| {
            let init = || { let mut s = App::staged(Saved::default()); s.open(None, None); s.s.focused = true; s };
            let spec = rune::AppSpec::<App> { poll: Some(poll), ..rune::AppSpec::new("typing", (700.0, 130.0), init, |s: &App, _: &mut rune::Cx<App>| view(s, 700.0, 130.0)) };
            let out = dir.join(format!("{name}.png"));
            let args = ["--snap", out.to_str().unwrap(), "--at", &at.to_string(), "--size", "700x130", "--scale", "2"].map(String::from);
            rune::App::new(spec).args(args).try_run().unwrap();
        };
        for i in 0..4 {
            let at = 3.02 + i as f64 * 0.034;
            shoot(&format!("fast-{i}"), at, |s, now, tx| { typist(s, now, 0.085); s.poll(now, tx) });
            shoot(&format!("steady-{i}"), at, |s, now, tx| { typist(s, now, 0.18); s.poll(now, tx) });
            shoot(&format!("slow-{i}"), at, |s, now, tx| { typist(s, now, 0.4); s.poll(now, tx) });
        }
    }
}
