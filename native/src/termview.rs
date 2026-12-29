//! The terminal as it's drawn: its text, the caret, and the typing effects over it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use alacritty_terminal::vte::ansi::CursorShape;
use mochi_core::typefx::{GHOST, Ghost, PX};
use rune::shape::Shape;
use rune::text::{Span, advance};
use rune::tok::TextStyle;
use rune::{Cursor, El, GridRow, ImageFilter, PointerButton, PointerEvent, Tx, WheelEvent, col, el, grid, text};

use crate::app::App;
use crate::pane::CORNER;
use crate::sessions::Tab;
use crate::term::{self, BG, FG, Link, Run, Size};
use crate::ui::{CELL, DIM, FONT, button, c, ink, say};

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
        return area.child(col().w_full().h_full().center().gap(8.0).child(say("no sessions yet", 13.0, FG)).child(say("start a session to plant your first seed", 13.0, DIM)).child(button("[ + new session ]", true, "New Claude Code session (Cmd+T)", |s| s.open(None, None))));
    };
    thread_local!(static ROWS: RefCell<Rows> = RefCell::default());
    let rows = ROWS.with(|r| r.borrow_mut().update(t, &s.pane.link));
    let mut screen = el().absolute(CORNER.0, CORNER.1).size(iw, ih).child(grid(t.term.size.cols as u16, CELL.0, CELL.1, rows)).children(caret(s, t));
    if let Some(at) = s.stepped {
        let (cw, ch) = (s.canvas.w as f32 * PX as f32, s.canvas.h as f32 * PX as f32);
        screen = screen.child(el().key("typefx").absolute(0.0, 0.0).size(cw, ch).pixels(&s.layer).image_filter(ImageFilter::Nearest));
        screen = screen.children(t.fx.ghosts.iter().map(|g| draw_ghost(g, at)));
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

/// A letter you just typed, large and pale, shrinking into the one the terminal drew.
fn draw_ghost(g: &Ghost, now: f64) -> El {
    let k = ((now - g.born) / GHOST).clamp(0.0, 1.0);
    let settled = 1.0 - (1.0 - k).powi(3);
    el().absolute(g.col as f32 * CELL.0, g.row as f32 * CELL.1).size(CELL.0, CELL.1).scale((g.scale + (1.0 - g.scale) * settled) as f32).opacity((1.0 - settled) as f32).child(text(g.ch.to_string()).font(style(true, false)).color(ink(g.ink)))
}
