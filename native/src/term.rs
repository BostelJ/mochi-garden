//! One terminal: a program running in a pseudo-terminal, and the screen it has drawn.
//! alacritty_terminal keeps the screen (it reads the escape codes); a thread reads the program's
//! output and wakes the window; `runs` hands the screen over as stretches of same-looking text.

use std::io::{Read, Write};
use std::ops::Range;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as Ansi, CursorShape, CursorStyle, NamedColor, Processor, Rgb};
use mochi_core::typefx::Look;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

// (by path, so the benchmark can take this file in alone)
#[path = "links.rs"]
mod links;

pub const FG: u32 = 0xd8d8d8;
pub const BG: u32 = 0x141414;
const SCROLLBACK: usize = 5000;
/// Where a double-click's word ends: xterm's list, so a whole path or address is one word.
const WORD_ENDS: &str = " ()[]{}',\"`\t";
/// How many wrapped rows an address is followed across, each way.
const LINK_ROWS: i32 = 20;
/// A cell in whole points, for programs that ask how large the text area is.
const CELL_POINTS: (u16, u16) = (8, 15);

/// The sixteen basic colours, as xterm.js draws them (what the browser version showed).
const BASIC: [u32; 16] = [
    0x2e3436, 0xcc0000, 0x4e9a06, 0xc4a000, 0x3465a4, 0x75507b, 0x06989a, 0xd3d7cf, //
    0x555753, 0xef2929, 0x8ae234, 0xfce94f, 0x729fcf, 0xad7fa8, 0x34e2e2, 0xeeeeec,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub cols: usize,
    pub rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// What the screen model wants done outside it (answers to the program, the clipboard, the bell).
#[derive(Clone, Default)]
pub struct Outbox(Arc<Mutex<Vec<Event>>>);

impl EventListener for Outbox {
    fn send_event(&self, event: Event) {
        self.0.lock().unwrap().push(event);
    }
}

/// A stretch of one row that looks the same all along.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Run {
    pub col: usize,
    pub row: usize,
    /// cells it covers (a wide character covers two)
    pub cols: usize,
    pub text: String,
    pub fg: u32,
    pub bg: Option<u32>,
    pub bold: bool,
    pub italic: bool,
    pub dim: bool,
    pub underline: bool,
    pub strike: bool,
}

/// The caret: where it is, what it looks like, and the letter it stands on.
pub struct Caret {
    pub col: usize,
    pub row: usize,
    pub cols: usize,
    pub shape: CursorShape,
    pub blinks: bool,
    pub on: String,
}

/// An address on the screen: what it opens, and the columns it covers in each row.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub url: String,
    pub cells: Vec<(usize, Range<usize>)>,
}

struct Program {
    master: Box<dyn MasterPty + Send>,
    output: Receiver<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
}

pub struct Terminal {
    term: Term<Outbox>,
    parser: Processor,
    outbox: Outbox,
    program: Option<Program>,
    /// Keys go to the program from their own thread: one that isn't reading can't hold up the window.
    keys: Option<Sender<Vec<u8>>>,
    pub size: Size,
    /// its program has finished
    pub ended: bool,
    /// goes up with every change to what the screen shows, so nothing is drawn again without one
    pub version: u64,
    /// what the program last put on the clipboard (OSC 52), until someone takes it
    pub copied: Option<String>,
    /// whether the program was last told it has the keyboard, once it has asked to know
    told: Option<bool>,
}

impl Terminal {
    /// A screen with nothing running behind it (tests, staged pictures).
    pub fn blank(size: Size) -> Terminal {
        let outbox = Outbox::default();
        // programs may write the clipboard but never read it, which is alacritty's default
        let config = Config {
            scrolling_history: SCROLLBACK,
            semantic_escape_chars: WORD_ENDS.into(),
            default_cursor_style: CursorStyle { shape: CursorShape::Block, blinking: true },
            ..Config::default()
        };
        Terminal { term: Term::new(config, &size, outbox.clone()), parser: Processor::new(), outbox, program: None, keys: None, size, ended: false, version: 0, copied: None, told: None }
    }

    /// Run a program in it. `wake` is called from another thread whenever there is new output.
    pub fn spawn(size: Size, mut cmd: CommandBuilder, cwd: &Path, wake: impl Fn() + Send + 'static) -> Result<Terminal, String> {
        let pair = native_pty_system().openpty(pty_size(size)).map_err(|e| e.to_string())?;
        cmd.cwd(cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env_remove("NO_COLOR");
        let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let (keys, typed) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for bytes in typed {
                if writer.write_all(&bytes).and_then(|_| writer.flush()).is_err() {
                    break;
                }
            }
        });
        let (out, output) = channel();
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 65536];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || out.send(buf[..n].to_vec()).is_err() {
                    break;
                }
                wake();
            }
            drop(out);
            wake();
        });
        let mut t = Terminal::blank(size);
        t.program = Some(Program { master: pair.master, output, child });
        t.keys = Some(keys);
        Ok(t)
    }

    /// Take in whatever the program has written. True if the screen may have changed.
    pub fn pump(&mut self) -> bool {
        let mut chunks = Vec::new();
        if let Some(p) = &self.program {
            loop {
                match p.output.try_recv() {
                    Ok(c) => chunks.push(c),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.ended = true;
                        break;
                    }
                }
            }
        }
        for c in &chunks {
            self.feed(c);
        }
        !chunks.is_empty()
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.version += 1;
        for answer in self.answers() {
            self.send(answer.into_bytes());
        }
    }

    /// Answers to what the program asked the terminal (where's the cursor, what are your colours).
    fn answers(&mut self) -> Vec<String> {
        let events = std::mem::take(&mut *self.outbox.0.lock().unwrap());
        let mut out = Vec::new();
        for e in events {
            match e {
                Event::PtyWrite(answer) => out.push(answer),
                Event::ColorRequest(i, say) => {
                    let set = self.term.colors();
                    let hex = match i {
                        0..=255 => indexed(i, set),
                        _ => set[i].map_or(if i == NamedColor::Background as usize { BG } else { FG }, hex),
                    };
                    out.push(say(Rgb { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8 }));
                }
                Event::TextAreaSizeRequest(say) => {
                    let Size { cols, rows } = self.size;
                    out.push(say(WindowSize { num_lines: rows as u16, num_cols: cols as u16, cell_width: CELL_POINTS.0, cell_height: CELL_POINTS.1 }));
                }
                Event::ClipboardStore(_, text) => self.copied = Some(text),
                _ => {}
            }
        }
        out
    }

    pub fn send(&self, bytes: Vec<u8>) {
        if let Some(keys) = &self.keys {
            let _ = keys.send(bytes);
        }
    }

    /// What someone typed or pasted: it goes to the program, and the screen comes back to where the
    /// program is writing.
    pub fn type_in(&mut self, bytes: Vec<u8>) {
        self.deselect();
        if self.term.grid().display_offset() > 0 {
            self.term.scroll_display(Scroll::Bottom);
            self.version += 1;
        }
        self.send(bytes);
    }

    /// Tell the program whether it has the keyboard, if it asked to know and that's news.
    pub fn focus(&mut self, on: bool) {
        if !self.mode().contains(TermMode::FOCUS_IN_OUT) {
            self.told = None;
        } else if self.told.replace(on) != Some(on) {
            self.send(if on { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() });
        }
    }

    /// Pasted text, marked as a paste when the program asked for that, so its line breaks aren't
    /// taken for Enter (and can't end the paste early themselves).
    pub fn paste(&mut self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        self.type_in(if self.mode().contains(TermMode::BRACKETED_PASTE) { format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")) } else { text }.into_bytes());
    }

    pub fn resize(&mut self, size: Size) {
        if size == self.size || size.cols < 2 || size.rows < 1 {
            return;
        }
        self.size = size;
        self.term.resize(size);
        self.version += 1;
        if let Some(p) = &self.program {
            let _ = p.master.resize(pty_size(size));
        }
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    /// Has the program asked to hear the mouse?
    pub fn listens(&self) -> bool {
        self.mode().intersects(TermMode::MOUSE_MODE)
    }

    /// Scroll back (positive) or forward through what has gone off the top.
    pub fn scroll(&mut self, lines: i32) {
        let was = self.term.grid().display_offset();
        self.term.scroll_display(Scroll::Delta(lines));
        self.version += (self.term.grid().display_offset() != was) as u64;
    }

    /// Lines scrolled back, and how many there are to scroll through.
    pub fn scrolled(&self) -> (usize, usize) {
        (self.term.grid().display_offset(), self.term.grid().history_size())
    }

    /// The caret's column and row, when it's showing.
    pub fn caret(&self) -> Option<(usize, usize)> {
        let c = self.term.renderable_content();
        let row = c.cursor.point.line.0 + c.display_offset as i32;
        (c.cursor.shape != CursorShape::Hidden && (0..self.size.rows as i32).contains(&row)).then_some((c.cursor.point.column.0, row as usize))
    }

    /// The caret as it's drawn. One the program hides, or that's scrolled out of sight, still has a
    /// place, since that is where an input method composes.
    pub fn cursor(&self) -> Caret {
        let c = self.term.renderable_content().cursor;
        let cell = &self.term.grid()[c.point];
        let mut on = String::from(cell.c);
        on.extend(cell.zerowidth().into_iter().flatten());
        let shown = self.caret();
        let row = (c.point.line.0 + self.term.grid().display_offset() as i32).clamp(0, self.size.rows as i32 - 1);
        Caret {
            col: c.point.column.0,
            row: row as usize,
            cols: 1 + cell.flags.contains(Flags::WIDE_CHAR) as usize,
            shape: if shown.is_some() { c.shape } else { CursorShape::Hidden },
            blinks: self.term.cursor_style().blinking,
            on,
        }
    }

    /// The cell at a place on the screen, given in columns and rows, and which half of it. Places
    /// outside count as the nearest cell.
    fn cell_at(&self, (x, y): (f32, f32)) -> (Point, Side) {
        let Size { cols, rows } = self.size;
        let row = (y.max(0.0) as usize).min(rows - 1);
        let col = (x.max(0.0) as usize).min(cols - 1);
        let side = if x - col as f32 >= 0.5 { Side::Right } else { Side::Left };
        (Point::new(Line(row as i32 - self.term.grid().display_offset() as i32), Column(col)), side)
    }

    /// Start selecting: by letters, words on a double-click, or lines on a triple-click; or a block.
    pub fn select(&mut self, at: (f32, f32), clicks: u32, block: bool) {
        let (point, side) = self.cell_at(at);
        let kind = match clicks {
            _ if block => SelectionType::Block,
            0 | 1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        self.term.selection = Some(Selection::new(kind, point, side));
        self.version += 1;
    }

    /// Move the end of the selection. False when there is none to move.
    pub fn extend(&mut self, at: (f32, f32)) -> bool {
        let (point, side) = self.cell_at(at);
        let Some(s) = &mut self.term.selection else { return false };
        s.update(point, side);
        self.version += 1;
        true
    }

    pub fn deselect(&mut self) {
        self.version += self.term.selection.take().is_some() as u64;
    }

    /// The selected text. A whole line comes without its line break, so pasting it runs nothing.
    pub fn selected(&self) -> Option<String> {
        let text = self.term.selection_to_string()?;
        Some(text.strip_suffix('\n').map(String::from).unwrap_or(text)).filter(|t| !t.is_empty())
    }

    /// The columns selected in each row of the screen.
    pub fn selection(&self) -> Vec<Option<Range<usize>>> {
        let c = self.term.renderable_content();
        let mut out = vec![None; self.size.rows];
        let Some(s) = c.selection else { return out };
        for (row, out) in out.iter_mut().enumerate() {
            let line = Line(row as i32 - c.display_offset as i32);
            if line < s.start.line || line > s.end.line {
                continue;
            }
            let mut from = if s.is_block || line == s.start.line { s.start.column.0 } else { 0 };
            let mut to = if s.is_block || line == s.end.line { s.end.column.0 } else { self.size.cols - 1 };
            // never half of a wide character
            let cells = &self.term.grid()[line];
            from -= (from > 0 && cells[Column(from)].flags.contains(Flags::WIDE_CHAR_SPACER)) as usize;
            to += (to + 1 < self.size.cols && cells[Column(to)].flags.contains(Flags::WIDE_CHAR)) as usize;
            *out = Some(from..to + 1);
        }
        out
    }

    /// The web address at a cell of the screen: one the program marked (OSC 8), or one that can be
    /// read in the text, on across the lines the terminal wrapped.
    pub fn link_at(&self, col: usize, row: usize) -> Option<Link> {
        let grid = self.term.grid();
        let (offset, rows) = (grid.display_offset() as i32, self.size.rows as i32);
        let at = Point::new(Line(row as i32 - offset), Column(col));
        if row >= self.size.rows || col >= self.size.cols {
            return None;
        }
        if let Some(mark) = grid[at].hyperlink() {
            let marked = |row: i32, col: usize| grid[Line(row - offset)][Column(col)].hyperlink().as_ref() == Some(&mark);
            let on = (0..rows).flat_map(|r| (0..self.size.cols).map(move |c| (r, c))).filter(|(r, c)| marked(*r, *c));
            return links::is_web(mark.uri()).then(|| Link { url: mark.uri().into(), cells: spans(on) });
        }
        // the whole line, from where the terminal began wrapping it to where it ends
        let wraps = |line: i32| grid[Line(line)][Column(self.size.cols - 1)].flags.contains(Flags::WRAPLINE);
        let (mut from, mut to) = (at.line.0, at.line.0);
        while from > grid.topmost_line().0 && at.line.0 - from < LINK_ROWS && wraps(from - 1) {
            from -= 1;
        }
        while to < grid.bottommost_line().0 && to - at.line.0 < LINK_ROWS && wraps(to) {
            to += 1;
        }
        let (mut text, mut places) = (Vec::new(), Vec::new());
        for line in from..=to {
            for col in 0..self.size.cols {
                let cell = &grid[Line(line)][Column(col)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                text.push(cell.c);
                places.push((line, col));
            }
        }
        let here = places.iter().rposition(|p| *p <= (at.line.0, col))?;
        let found = links::find(&text).into_iter().find(|r| r.contains(&here))?;
        let on = places[found.clone()].iter().map(|(line, col)| (line + offset, *col)).filter(|(r, _)| (0..rows).contains(r));
        Some(Link { url: text[found].iter().collect(), cells: spans(on) })
    }

    /// What stands around the caret, for the typing effects. None while scrolled back.
    pub fn look(&self) -> Option<Look> {
        let (col, row) = self.caret().filter(|_| self.term.grid().display_offset() == 0)?;
        let cell = |row: usize, col: usize| &self.term.grid()[Line(row as i32)][Column(col)];
        let said = |row: usize, cols: std::ops::Range<usize>| -> String {
            cols.map(|c| cell(row, c)).filter(|c| !c.flags.contains(Flags::WIDE_CHAR_SPACER)).map(|c| c.c).collect()
        };
        let wide = col > 0 && cell(row, col - 1).flags.contains(Flags::WIDE_CHAR_SPACER);
        Some(Look { col, row, left: said(row, 0..col), wide })
    }

    /// The letter in a cell on the screen, and the colour behind it.
    pub fn cell(&self, col: usize, row: usize) -> Option<(char, u32)> {
        if col >= self.size.cols || row >= self.size.rows {
            return None;
        }
        let content = self.term.renderable_content();
        let cell = &self.term.grid()[Line(row as i32 - content.display_offset as i32)][Column(col)];
        let ground = if cell.flags.contains(Flags::INVERSE) { colour(cell.fg, content.colors, false).unwrap_or(FG) } else { colour(cell.bg, content.colors, false).unwrap_or(BG) };
        Some((cell.c, ground))
    }

    /// The screen, row by row, as runs. Blank stretches with no background are left out.
    pub fn runs(&self) -> Vec<Run> {
        let content = self.term.renderable_content();
        let offset = content.display_offset as i32;
        let mut out: Vec<Run> = Vec::new();
        for cell in content.display_iter {
            let flags = cell.flags;
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let (row, col) = ((cell.point.line.0 + offset) as usize, cell.point.column.0);
            let bold = flags.contains(Flags::BOLD);
            let mut fg = colour(cell.fg, content.colors, bold).unwrap_or(FG);
            let mut bg = colour(cell.bg, content.colors, false);
            if flags.contains(Flags::INVERSE) {
                (fg, bg) = (bg.unwrap_or(BG), Some(fg));
            }
            let ch = if flags.contains(Flags::HIDDEN) || cell.c == '\t' { ' ' } else { cell.c };
            let underline = flags.intersects(Flags::ALL_UNDERLINES);
            let strike = flags.contains(Flags::STRIKEOUT);
            if ch == ' ' && bg.is_none() && !underline && !strike {
                continue;
            }
            let wide = flags.contains(Flags::WIDE_CHAR);
            let mut text = String::from(ch);
            text.extend(cell.zerowidth().into_iter().flatten());
            let run = Run { col, row, cols: 1 + wide as usize, text, fg, bg, bold, italic: flags.contains(Flags::ITALIC), dim: flags.contains(Flags::DIM), underline, strike };
            match out.last_mut() {
                Some(last) if last.joins(&run) => {
                    last.text.push_str(&run.text);
                    last.cols += run.cols;
                }
                _ => out.push(run),
            }
        }
        out
    }

    /// Everything sent to the program from here on, for a test to read.
    #[cfg(test)]
    pub fn listen(&mut self) -> Receiver<Vec<u8>> {
        let (keys, heard) = channel();
        self.keys = Some(keys);
        heard
    }

    #[cfg(test)]
    pub fn row_text(&self, row: usize) -> String {
        let mut line = String::new();
        for r in self.runs().iter().filter(|r| r.row == row) {
            while line.chars().count() < r.col {
                line.push(' ');
            }
            line.push_str(&r.text);
        }
        line
    }
}

/// Cells in reading order, gathered into the columns they cover in each row.
fn spans(cells: impl Iterator<Item = (i32, usize)>) -> Vec<(usize, Range<usize>)> {
    let mut out: Vec<(usize, Range<usize>)> = Vec::new();
    for (row, col) in cells {
        match out.last_mut() {
            // (a wide character's second half is not in the list)
            Some((r, cols)) if *r == row as usize && col <= cols.end + 1 => cols.end = col + 1,
            _ => out.push((row as usize, col..col + 1)),
        }
    }
    out
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(p) = &mut self.program {
            let _ = p.child.kill();
        }
    }
}

impl Run {
    /// Does `next` carry straight on from this? Only plain letters and line-drawing are drawn
    /// together: any other character may come from another font with another width, and gets a
    /// place of its own so it can't push the rest of the row along.
    fn joins(&self, next: &Run) -> bool {
        let kind = |s: &str| s.chars().next_back().map_or(0, |c| if c.is_ascii() { 1 } else if ('\u{2500}'..='\u{257f}').contains(&c) { 2 } else if block(c).is_some() { 3 } else { 0 });
        let same = kind(&self.text);
        same != 0
            && same == kind(&next.text)
            && self.row == next.row
            && self.col + self.cols == next.col
            && (self.fg, self.bg, self.bold, self.italic, self.dim, self.underline, self.strike) == (next.fg, next.bg, next.bold, next.italic, next.dim, next.underline, next.strike)
    }
}

fn pty_size(s: Size) -> PtySize {
    PtySize { rows: s.rows as u16, cols: s.cols as u16, pixel_width: 0, pixel_height: 0 }
}

fn hex(c: Rgb) -> u32 {
    (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32
}

/// One of the 256 colours: what the program set it to, or its usual value.
fn indexed(i: usize, set: &Colors) -> u32 {
    set[i].map(hex).unwrap_or_else(|| match i {
        0..=15 => BASIC[i],
        // the 6x6x6 cube, then 24 greys
        16..=231 => {
            let level = |v: usize| if v == 0 { 0 } else { 55 + 40 * v as u32 };
            let i = i - 16;
            level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
        }
        _ => (8 + 10 * (i as u32 - 232)) * 0x010101,
    })
}

/// A cell's colour as 0xrrggbb; None for the terminal's own background.
fn colour(c: Ansi, set: &Colors, bold: bool) -> Option<u32> {
    let named = |i: usize| indexed(if bold && i < 8 && set[i].is_none() { i + 8 } else { i }, set);
    match c {
        Ansi::Spec(rgb) => Some(hex(rgb)),
        Ansi::Indexed(i) => Some(named(i as usize)),
        Ansi::Named(NamedColor::Background) => None,
        Ansi::Named(n) if (n as usize) < 16 => Some(named(n as usize)),
        Ansi::Named(_) => Some(set[NamedColor::Foreground].map_or(FG, hex)),
    }
}

/// Block characters (▀ ▙ █ ░ …) as rectangles, in fractions of a cell: x, y, width, height, and how
/// solid. A font draws them a hair off the grid, which leaves gaps in pictures made of them.
pub fn block(c: char) -> Option<Vec<[f32; 5]>> {
    let n = (c as u32).checked_sub(0x2580).filter(|n| *n < 32)?;
    let whole = |solid: f32| vec![[0.0, 0.0, 1.0, 1.0, solid]];
    Some(match n {
        0 => vec![[0.0, 0.0, 1.0, 0.5, 1.0]],
        // lower eighths up to the full block, then left ones shrinking
        1..=8 => vec![[0.0, 1.0 - n as f32 / 8.0, 1.0, n as f32 / 8.0, 1.0]],
        9..=15 => vec![[0.0, 0.0, (16 - n) as f32 / 8.0, 1.0, 1.0]],
        16 => vec![[0.5, 0.0, 0.5, 1.0, 1.0]],
        17..=19 => whole((n - 16) as f32 / 4.0),
        20 => vec![[0.0, 0.0, 1.0, 0.125, 1.0]],
        21 => vec![[0.875, 0.0, 0.125, 1.0, 1.0]],
        // quarters: upper left 1, upper right 2, lower left 4, lower right 8
        _ => {
            let quarters = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][n as usize - 22];
            let at = [(1, 0.0, 0.0), (2, 0.5, 0.0), (4, 0.0, 0.5), (8, 0.5, 0.5)];
            at.iter().filter(|q| quarters & q.0 != 0).map(|q| [q.1, q.2, 0.5, 0.5, 1.0]).collect()
        }
    })
}

/// A key the terminal understands, whatever window toolkit it came from.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Text(String),
    Enter,
    Backspace,
    Delete,
    Tab,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// What a key sends to the program.
pub fn encode(press: &Press, held: Held, mode: TermMode) -> Vec<u8> {
    let with_alt = |s: &str| if held.alt { format!("\x1b{s}") } else { s.to_string() };
    // arrows and friends: ESC [ A, or ESC O A when the program asked for that, or ESC [ 1 ; mods A
    let mods = 1 + held.shift as u8 + 2 * held.alt as u8 + 4 * held.ctrl as u8;
    let cursor = |c: char| match mods {
        1 if mode.contains(TermMode::APP_CURSOR) => format!("\x1bO{c}"),
        1 => format!("\x1b[{c}"),
        m => format!("\x1b[1;{m}{c}"),
    };
    let tilde = |n: u8| if mods == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{mods}~") };
    match press {
        Press::Text(t) if held.ctrl => {
            let c = t.chars().next().unwrap_or(' ').to_ascii_lowercase();
            let code = match c {
                'a'..='z' => c as u8 - b'a' + 1,
                ' ' | '@' | '2' => 0,
                '[' => 27,
                '\\' => 28,
                ']' => 29,
                '^' | '6' => 30,
                '_' | '-' | '/' => 31,
                _ => return with_alt(t).into_bytes(),
            };
            with_alt(&(code as char).to_string())
        }
        // on a Mac, Option has already made the letter: é, ©, [ on some keyboards
        Press::Text(t) if cfg!(target_os = "macos") => t.clone(),
        Press::Text(t) => with_alt(t),
        // Shift+Enter is a new line in the prompt, not "send": Claude Code's own key for it
        Press::Enter if held.shift => "\x1b\r".into(),
        Press::Enter => with_alt("\r"),
        Press::Backspace if held.ctrl => with_alt("\x08"),
        Press::Backspace => with_alt("\x7f"),
        Press::Tab if held.shift => "\x1b[Z".into(),
        Press::Tab => with_alt("\t"),
        Press::Escape => with_alt("\x1b"),
        Press::Up => cursor('A'),
        Press::Down => cursor('B'),
        // by a word, in the way shells know: Option on a Mac, Alt as if it were Ctrl elsewhere
        Press::Right if mods == 3 => if cfg!(target_os = "macos") { "\x1bf" } else { "\x1b[1;5C" }.into(),
        Press::Left if mods == 3 => if cfg!(target_os = "macos") { "\x1bb" } else { "\x1b[1;5D" }.into(),
        Press::Right => cursor('C'),
        Press::Left => cursor('D'),
        Press::Home => cursor('H'),
        Press::End => cursor('F'),
        Press::Delete => tilde(3),
        Press::PageUp => tilde(5),
        Press::PageDown => tilde(6),
    }
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(text: &str) -> Terminal {
        let mut t = Terminal::blank(Size { cols: 40, rows: 6 });
        t.feed(text.as_bytes());
        t
    }

    #[test]
    fn text_lands_where_the_program_put_it() {
        let t = screen("hello\x1b[3;5Hthere");
        assert_eq!(t.row_text(0), "hello");
        assert_eq!(t.row_text(2), "    there");
        assert_eq!(t.caret(), Some((9, 2)));
    }

    #[test]
    fn a_run_ends_where_the_look_changes() {
        let t = screen("ab\x1b[1;31mcd\x1b[0mef");
        let runs = t.runs();
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["ab", "cd", "ef"]);
        assert_eq!((runs[1].fg, runs[1].bold), (BASIC[9], true));
    }

    #[test]
    fn symbols_get_a_place_of_their_own_so_they_cannot_push_the_row_along() {
        let t = screen("❯ hi ──── 漢x");
        let at: Vec<_> = t.runs().iter().map(|r| (r.col, r.cols, r.text.clone())).collect();
        assert_eq!(at, [(0, 1, "❯".into()), (2, 2, "hi".into()), (5, 4, "────".into()), (10, 2, "漢".into()), (12, 1, "x".into())]);
    }

    #[test]
    fn the_typing_effects_see_what_is_around_the_caret() {
        let t = screen("────────\r\n❯ h\x1b[41mi\x1b[0m漢");
        let l = t.look().unwrap();
        assert_eq!((l.col, l.row, l.left.as_str(), l.wide), (6, 1, "❯ hi漢", true));
        assert_eq!([2, 4].map(|col| t.cell(col, 1).unwrap()), [('h', BG), ('漢', BG)]);
        assert!(t.cell(3, 1).is_some_and(|(ch, ground)| ch == 'i' && ground != BG) && t.cell(999, 1).is_none());
    }

    #[test]
    fn block_characters_cover_the_part_of_the_cell_they_are_named_for() {
        // how much of the cell each covers, by its Unicode name
        let area = |c| block(c).unwrap().iter().map(|b| b[2] * b[3] * b[4]).sum::<f32>();
        for (c, want) in [('▀', 0.5), ('▁', 0.125), ('█', 1.0), ('▉', 0.875), ('▏', 0.125), ('▐', 0.5), ('░', 0.25), ('▓', 0.75), ('▖', 0.25), ('▙', 0.75), ('▚', 0.5), ('▛', 0.75), ('▜', 0.75), ('▝', 0.25), ('▞', 0.5), ('▟', 0.75)] {
            assert_eq!(area(c), want, "{c}");
        }
        assert_eq!(block('▝').unwrap(), [[0.5, 0.0, 0.5, 0.5, 1.0]]);
        assert_eq!((block('─'), block('a')), (None, None));
    }

    #[test]
    fn a_hidden_caret_is_not_drawn() {
        assert_eq!(screen("hi\x1b[?25l").caret(), None);
    }

    #[test]
    fn keys_send_what_claude_code_expects() {
        let none = Held::default();
        let shift = Held { shift: true, ..none };
        let ctrl = Held { ctrl: true, ..none };
        let m = TermMode::NONE;
        assert_eq!(encode(&Press::Text("é".into()), none, m), "é".as_bytes());
        assert_eq!(encode(&Press::Text("c".into()), ctrl, m), [3]);
        assert_eq!(encode(&Press::Enter, none, m), b"\r");
        assert_eq!(encode(&Press::Enter, shift, m), b"\x1b\r");
        assert_eq!(encode(&Press::Tab, shift, m), b"\x1b[Z");
        assert_eq!(encode(&Press::Up, none, m), b"\x1b[A");
        assert_eq!(encode(&Press::Up, none, TermMode::APP_CURSOR), b"\x1bOA");
        assert_eq!(encode(&Press::Left, ctrl, m), b"\x1b[1;5D");
        let alt = Held { alt: true, ..none };
        let mac = cfg!(target_os = "macos");
        assert_eq!(encode(&Press::Left, alt, m), if mac { &b"\x1bb"[..] } else { b"\x1b[1;5D" });
        assert_eq!(encode(&Press::Text("ø".into()), alt, m), if mac { "ø" } else { "\x1bø" }.as_bytes());
    }

    #[test]
    fn a_selection_copies_what_was_dragged_over() {
        let mut t = screen("one two\r\nthree 漢字 four\r\n");
        t.select((4.1, 0.5), 1, false);
        assert_eq!(t.selected(), None);
        t.extend((6.9, 1.5));
        assert_eq!(t.selected().unwrap(), "two\nthree 漢");
        // a wide character is marked whole
        assert_eq!(t.selection()[..3], [Some(4..40), Some(0..8), None]);
        t.deselect();
        assert_eq!((t.selected(), t.selection()), (None, vec![None; 6]));
    }

    #[test]
    fn clicks_select_words_and_lines() {
        let mut t = screen("cat /usr/lib/x.so (now)\r\nnext");
        t.select((8.2, 0.5), 2, false);
        assert_eq!(t.selected().unwrap(), "/usr/lib/x.so");
        t.select((8.2, 0.5), 3, false);
        assert_eq!(t.selected().unwrap(), "cat /usr/lib/x.so (now)");
        t.extend((0.2, 1.5));
        assert_eq!(t.selected().unwrap(), "cat /usr/lib/x.so (now)\nnext");
    }

    #[test]
    fn a_line_the_terminal_wrapped_copies_as_one() {
        let long = "x".repeat(50);
        let mut t = screen(&long);
        t.select((3.0, 1.5), 3, false);
        assert_eq!(t.selected().unwrap(), long);
    }

    #[test]
    fn a_selection_stays_on_its_text_as_more_arrives() {
        let mut t = screen("first\r\nsecond\r\n");
        t.select((0.0, 1.5), 2, false);
        t.feed(b"a\r\nb\r\nc\r\nd\r\ne\r\nf\r\n");
        assert_eq!(t.selected().unwrap(), "second");
        assert_eq!(t.selection(), vec![None; 6]);
        t.scroll(10);
        assert_eq!(t.selection()[1], Some(0..6));
    }

    #[test]
    fn typing_comes_back_to_the_bottom_and_drops_the_selection() {
        let mut t = screen(&"line\r\n".repeat(20));
        let heard = t.listen();
        t.select((0.0, 0.5), 2, false);
        t.scroll(5);
        assert_eq!(t.scrolled(), (5, 15));
        t.type_in(b"a".to_vec());
        assert_eq!((t.scrolled().0, t.selected()), (0, None));
        assert_eq!(heard.try_recv().unwrap(), b"a");
    }

    #[test]
    fn links_are_found_across_wrapped_lines_but_not_across_separate_ones() {
        let long = format!("https://a.dev/{}", "z".repeat(40));
        let t = screen(&format!("see {long} ok\r\nhttps://b.dev\r\n/c"));
        let link = t.link_at(2, 1).unwrap();
        assert_eq!((link.url, link.cells), (long, vec![(0, 4..40), (1, 0..18)]));
        assert_eq!(t.link_at(3, 0), None);
        assert_eq!(t.link_at(0, 2).unwrap().url, "https://b.dev");
        assert_eq!((t.link_at(0, 3), t.link_at(99, 0), t.link_at(0, 99)), (None, None, None));
    }

    #[test]
    fn a_link_scrolled_half_out_of_sight_is_still_whole() {
        let long = format!("https://a.dev/{}", "z".repeat(40));
        let mut t = screen(&format!("{long}\r\n1\r\n2\r\n3\r\n4\r\n"));
        t.feed(b"5");
        let link = t.link_at(0, 0).unwrap();
        assert_eq!((link.url, link.cells), (long, vec![(0, 0..14)]));
    }

    #[test]
    fn a_marked_link_opens_what_it_says_if_that_is_a_web_page() {
        let t = screen("漢 \x1b]8;;https://a.dev/\x1b\\the docs\x1b]8;;\x1b\\ \x1b]8;;file:///etc/hosts\x1b\\hosts\x1b]8;;\x1b\\");
        assert_eq!(t.link_at(5, 0).unwrap(), Link { url: "https://a.dev/".into(), cells: vec![(0, 3..11)] });
        assert_eq!((t.link_at(2, 0), t.link_at(13, 0)), (None, None));
    }

    #[test]
    fn programs_get_answers_about_colours_and_size_but_never_the_clipboard() {
        let mut t = screen("");
        let heard = t.listen();
        let mut ask = |q: &str| {
            t.feed(q.as_bytes());
            heard.try_iter().map(|b| String::from_utf8(b).unwrap()).collect::<String>()
        };
        assert_eq!(ask("\x1b]11;?\x1b\\"), "\x1b]11;rgb:1414/1414/1414\x1b\\");
        assert_eq!(ask("\x1b]10;?\x07"), "\x1b]10;rgb:d8d8/d8d8/d8d8\x07");
        assert_eq!(ask("\x1b]4;1;?\x07"), "\x1b]4;1;rgb:cccc/0000/0000\x07");
        assert_eq!(ask("\x1b]4;1;#010203\x07\x1b]4;1;?\x07"), "\x1b]4;1;rgb:0101/0202/0303\x07");
        assert_eq!(ask("\x1b[14t\x1b[18t"), "\x1b[4;90;320t\x1b[8;6;40t");
        assert_eq!(ask("\x1b]52;c;bW9jaGk=\x07\x1b]52;c;?\x07"), "");
        assert_eq!(t.copied.as_deref(), Some("mochi"));
    }

    #[test]
    fn a_program_hears_about_the_keyboard_only_when_it_asks_and_it_changes() {
        let mut t = screen("");
        let heard = t.listen();
        t.focus(true);
        t.feed(b"\x1b[?1004h");
        [true, true, false, false, true].into_iter().for_each(|on| t.focus(on));
        assert_eq!(heard.try_iter().collect::<Vec<_>>(), [b"\x1b[I", b"\x1b[O", b"\x1b[I"]);
    }

    #[test]
    fn a_real_program_runs_and_answers() {
        let (tx, rx) = channel();
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", "read line; echo \"got $line\""]);
        let mut t = Terminal::spawn(Size { cols: 40, rows: 6 }, cmd, Path::new("/"), move || { let _ = tx.send(()); }).unwrap();
        t.send(b"mochi\r".to_vec());
        for _ in 0..20 {
            let _ = rx.recv_timeout(std::time::Duration::from_millis(250));
            t.pump();
            if t.row_text(1) == "got mochi" {
                return;
            }
        }
        panic!("the program never answered: {:?}", t.row_text(1));
    }
}
