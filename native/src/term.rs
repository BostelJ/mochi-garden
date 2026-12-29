//! One terminal: a program running in a pseudo-terminal, and the screen it has drawn.
//! alacritty_terminal keeps the screen (it reads the escape codes); a thread reads the program's
//! output and wakes the window; `runs` hands the screen over as stretches of same-looking text.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as Ansi, CursorShape, NamedColor, Processor};
use mochi_core::typefx::Look;
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

pub const FG: u32 = 0xd8d8d8;
pub const BG: u32 = 0x141414;
const SCROLLBACK: usize = 5000;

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
#[derive(Clone, Debug, PartialEq)]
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

struct Program {
    master: Box<dyn MasterPty + Send>,
    /// Keys go to the program from their own thread: one that isn't reading can't hold up the window.
    keys: Sender<Vec<u8>>,
    output: Receiver<Vec<u8>>,
    child: Box<dyn Child + Send + Sync>,
}

pub struct Terminal {
    term: Term<Outbox>,
    parser: Processor,
    outbox: Outbox,
    program: Option<Program>,
    pub size: Size,
    /// its program has finished
    pub ended: bool,
}

impl Terminal {
    /// A screen with nothing running behind it (tests, staged pictures).
    pub fn blank(size: Size) -> Terminal {
        let outbox = Outbox::default();
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        Terminal { term: Term::new(config, &size, outbox.clone()), parser: Processor::new(), outbox, program: None, size, ended: false }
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
        t.program = Some(Program { master: pair.master, keys, output, child });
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
        // questions the program asked the terminal (where's the cursor, what are you) get answers
        let events = std::mem::take(&mut *self.outbox.0.lock().unwrap());
        for e in events {
            if let Event::PtyWrite(answer) = e {
                self.send(answer.into_bytes());
            }
        }
    }

    pub fn send(&self, bytes: Vec<u8>) {
        if let Some(p) = &self.program {
            let _ = p.keys.send(bytes);
        }
    }

    /// Pasted text, marked as a paste when the program asked for that, so its line breaks aren't
    /// taken for Enter (and can't end the paste early themselves).
    pub fn paste(&self, text: &str) {
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        self.send(if self.mode().contains(TermMode::BRACKETED_PASTE) { format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")) } else { text }.into_bytes());
    }

    pub fn resize(&mut self, size: Size) {
        if size == self.size || size.cols < 2 || size.rows < 1 {
            return;
        }
        self.size = size;
        self.term.resize(size);
        if let Some(p) = &self.program {
            let _ = p.master.resize(pty_size(size));
        }
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    /// Scroll back (positive) or forward through what has gone off the top.
    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    /// The caret's column and row, when it's showing.
    pub fn caret(&self) -> Option<(usize, usize)> {
        let c = self.term.renderable_content();
        let row = c.cursor.point.line.0 + c.display_offset as i32;
        (c.cursor.shape != CursorShape::Hidden && (0..self.size.rows as i32).contains(&row)).then_some((c.cursor.point.column.0, row as usize))
    }

    /// What stands around the caret, for the typing effects. None while scrolled back.
    pub fn look(&self) -> Option<Look> {
        let (col, row) = self.caret().filter(|_| self.term.grid().display_offset() == 0)?;
        let cell = |row: usize, col: usize| &self.term.grid()[Line(row as i32)][Column(col)];
        let said = |row: usize, cols: std::ops::Range<usize>| -> String {
            cols.map(|c| cell(row, c)).filter(|c| !c.flags.contains(Flags::WIDE_CHAR_SPACER)).map(|c| c.c).collect()
        };
        let above = if row == 0 { String::new() } else { said(row - 1, col.saturating_sub(2)..(col + 2).min(self.size.cols)) };
        let wide = col > 0 && cell(row, col - 1).flags.contains(Flags::WIDE_CHAR_SPACER);
        Some(Look { col, row, left: said(row, 0..col), above, wide })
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

/// A cell's colour as 0xrrggbb; None for the terminal's own background.
fn colour(c: Ansi, set: &alacritty_terminal::term::color::Colors, bold: bool) -> Option<u32> {
    let indexed = |i: usize| {
        if let Some(rgb) = set[i] {
            return (rgb.r as u32) << 16 | (rgb.g as u32) << 8 | rgb.b as u32;
        }
        match i {
            0..=7 if bold => BASIC[i + 8],
            0..=15 => BASIC[i],
            // the 6x6x6 cube, then 24 greys
            16..=231 => {
                let level = |v: usize| if v == 0 { 0 } else { 55 + 40 * v as u32 };
                let i = i - 16;
                level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
            }
            _ => (8 + 10 * (i as u32 - 232)) * 0x010101,
        }
    };
    match c {
        Ansi::Spec(rgb) => Some((rgb.r as u32) << 16 | (rgb.g as u32) << 8 | rgb.b as u32),
        Ansi::Indexed(i) => Some(indexed(i as usize)),
        Ansi::Named(NamedColor::Background) => None,
        Ansi::Named(n) if (n as usize) < 16 => Some(indexed(n as usize)),
        Ansi::Named(_) => Some(FG),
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
        let l = screen("────────\r\n❯ hi漢").look().unwrap();
        assert_eq!((l.col, l.row, l.left.as_str(), l.above.as_str(), l.wide), (6, 1, "❯ hi漢", "────", true));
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
