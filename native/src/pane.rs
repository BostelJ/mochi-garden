//! The hands on the terminal: selecting, clicking and scrolling with the mouse, links, copying,
//! typing through an input method, and the caret's blink.

use std::time::Duration;

use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::CursorShape;
use rune::{Drag, Ime, Live, Mods, Phase, PointerButton, PointerEvent, Tx, WheelEvent};

use crate::app::App;
use crate::mouse::{Act, Button, report};
use crate::term::{self, Held, Link, Press, Terminal};
use crate::ui::CELL;

/// Where the first cell is in the terminal's box, in points.
pub const CORNER: (f32, f32) = (10.0, 6.0);
/// How far (points) the mouse may travel between press and release and still be a click.
const CLICK_SLOP: f32 = 4.0;
/// The caret is lit this long, then dark as long (s).
const BLINK: f64 = 0.5;
/// A drag past the edge scrolls this often (s).
const SCROLL_EVERY: f64 = 0.05;

pub struct Pane {
    /// the pointer, in columns and rows, while it's over the terminal
    at: Option<(f32, f32)>,
    /// the link under it
    pub link: Option<Link>,
    /// the button a program was told is down: it hears the rest of that press too
    held: Option<Button>,
    /// the last cell a program was told of
    told: Option<(usize, usize)>,
    scroll_at: f64,
    /// part of a line the wheel has turned
    wheel: f32,
    /// what an input method is composing, shown at the caret until it's done
    pub composing: String,
    /// the caret's light: it changes with nothing else drawn again
    pub lit: Live<f32>,
    /// where the caret stood, and since when
    stood: ((usize, usize), f64),
    /// the screen the link was looked up on
    seen: (String, u64),
}

impl Default for Pane {
    fn default() -> Pane {
        Pane { at: None, link: None, held: None, told: None, scroll_at: 0.0, wheel: 0.0, composing: String::new(), lit: Live::new(1.0), stood: ((0, 0), 0.0), seen: (String::new(), 0) }
    }
}

fn cells(x: f32, y: f32) -> (f32, f32) {
    ((x - CORNER.0) / CELL.0, (y - CORNER.1) / CELL.1)
}

fn held(m: Mods) -> Held {
    Held { shift: m.shift, ctrl: m.ctrl, alt: m.alt }
}

/// The nearest cell of the screen, for a program.
fn nearest(t: &Terminal, at: (f32, f32)) -> (usize, usize) {
    ((at.0.max(0.0) as usize).min(t.size.cols - 1), (at.1.max(0.0) as usize).min(t.size.rows - 1))
}

impl Pane {
    /// Look again for a link under the pointer. True if that changed.
    fn look(&mut self, t: &Terminal) -> bool {
        let link = self.at.filter(|at| at.0 >= 0.0 && at.1 >= 0.0).and_then(|at| t.link_at(at.0 as usize, at.1 as usize));
        std::mem::replace(&mut self.link, link) != self.link
    }

    /// A press and what follows it, with the pointer at `at`: for the program if it listens to the
    /// mouse (Shift keeps it for the terminal), else for the selection.
    fn down(&mut self, t: &mut Terminal, button: Button, at: (f32, f32), clicks: u32, held: Held) {
        let cell = nearest(t, at);
        self.held = None;
        if let Some(said) = report(button, Act::Press, cell, held, t.mode()).filter(|_| !held.shift) {
            (self.held, self.told) = (Some(button), Some(cell));
            t.deselect();
            t.send(said);
        } else if button == Button::Left && !(held.shift && t.extend(at)) {
            t.select(at, clicks, held.alt);
        }
    }

    /// The pointer moved with the button down. True if it's past the edge, and more will scroll in.
    fn drag(&mut self, t: &mut Terminal, button: Button, at: (f32, f32), held: Held, now: f64) -> bool {
        if let Some(button) = self.held {
            let cell = nearest(t, at);
            if self.told.replace(cell) != Some(cell) && let Some(said) = report(button, Act::Move, cell, held, t.mode()) {
                t.send(said);
            }
            return false;
        }
        if button != Button::Left {
            return false;
        }
        // above the top is back in time; the further out, the faster
        let past = if at.1 < 0.0 { -at.1 } else { (t.size.rows as f32 - at.1).min(0.0) };
        if past != 0.0 && now >= self.scroll_at {
            t.scroll((past.abs().ceil().min(15.0) * past.signum()) as i32);
            self.scroll_at = now + SCROLL_EVERY;
        }
        t.extend(at);
        past != 0.0
    }

    /// The button came up, `travel` points from where it went down (None if the press was taken
    /// away). Gives the link this clicked, whoever else heard the click.
    fn up(&mut self, t: &mut Terminal, button: Button, at: (f32, f32), clicks: u32, held: Held, travel: Option<f32>) -> Option<Link> {
        let ours = self.held.is_none();
        let cell = nearest(t, at);
        if let Some(said) = self.held.take().and_then(|b| report(b, Act::Release, cell, held, t.mode())) {
            t.send(said);
        }
        if button != Button::Left || clicks != 1 || held.shift || travel.is_none_or(|d| d > CLICK_SLOP) {
            return None;
        }
        if ours {
            // a shaky click selects nothing, but a Shift-click can still extend from it
            t.select(at, 1, held.alt);
        }
        t.link_at(cell.0, cell.1)
    }

    /// Light or darken the caret, asking only for the moment it next changes.
    fn blink(&mut self, t: &Terminal, focused: bool, now: f64, tx: &mut Tx) {
        let c = t.cursor();
        let on = focused && c.blinks && c.shape != CursorShape::Hidden;
        if !on || self.stood.0 != (c.col, c.row) {
            self.stood = ((c.col, c.row), now);
        }
        let turns = ((now - self.stood.1) / BLINK + 1e-6).floor();
        self.lit.set(if turns % 2.0 == 0.0 { 1.0 } else { 0.0 });
        if on {
            tx.wake_at(self.stood.1 + (turns + 1.0) * BLINK);
        }
    }
}

impl App {
    /// Before each frame. True when something the terminal shows has changed.
    pub fn tend_pane(&mut self, now: f64, tx: &mut Tx) -> bool {
        for t in &mut self.s.tabs {
            t.term.focus(self.s.focused && self.s.active.as_ref() == Some(&t.id));
            if let Some(text) = t.term.copied.take() {
                tx.copy(text);
            }
        }
        let Some(t) = self.s.current() else { return false };
        let (id, version) = (t.id.clone(), t.term.version);
        let new = (&self.pane.seen.0, self.pane.seen.1) != (&id, version);
        self.pane.seen = (id, version);
        let changed = new && self.pane.look(&t.term);
        let focused = self.s.focused;
        if let Some(t) = self.s.current() {
            self.pane.blink(&t.term, focused, now, tx);
        }
        changed
    }

    pub fn pane_drag(&mut self, d: &mut Drag, tx: &mut Tx) {
        let Some(t) = self.s.current() else { return };
        let button = match tx.button() {
            PointerButton::Primary => Button::Left,
            PointerButton::Middle => Button::Middle,
            _ => Button::Right,
        };
        let (at, held) = (cells(d.x, d.y), held(tx.mods()));
        self.pane.at = Some(at);
        match d.phase {
            Phase::Down => self.pane.down(&mut t.term, button, at, d.clicks, held),
            Phase::Move => {
                if self.pane.drag(&mut t.term, button, at, held, tx.clock()) {
                    tx.drag_repeat_after(Duration::from_secs_f64(SCROLL_EVERY));
                }
            }
            Phase::Up => {
                let travel = (!d.cancelled()).then_some(d.dx.hypot(d.dy));
                if let Some(link) = self.pane.up(&mut t.term, button, at, d.clicks, held, travel)
                    && let Err(e) = mochi_backend::open_url(&link.url)
                {
                    eprintln!("mochi garden: {} did not open: {e}", link.url);
                }
            }
        }
    }

    pub fn pane_hover(&mut self, e: PointerEvent, tx: &mut Tx) {
        let at = cells(e.x, e.y);
        self.pane.at = Some(at);
        let Some(t) = self.s.current() else { return tx.live_only() };
        let cell = nearest(&t.term, at);
        // with a button down, `pane_drag` tells of the moves
        if !e.pressing && self.pane.told.replace(cell) != Some(cell)
            && let Some(said) = report(Button::None, Act::Move, cell, held(tx.mods()), t.term.mode())
        {
            t.term.send(said);
        }
        if !self.pane.look(&t.term) {
            tx.live_only();
        }
    }

    pub fn pane_left(&mut self) {
        (self.pane.at, self.pane.link) = (None, None);
    }

    /// The wheel is for the program if it listens to the mouse. With no history to scroll (another
    /// screen, like an editor's) it presses the arrow keys instead, as xterm does.
    pub fn scroll(&mut self, e: WheelEvent, tx: &mut Tx) {
        self.pane.wheel += e.unrouted_dy.unwrap_or(e.dy) / CELL.1;
        let lines = self.pane.wheel.trunc();
        self.pane.wheel -= lines;
        let Some(t) = self.s.current().filter(|_| lines != 0.0) else { return tx.live_only() };
        let (mode, up, held) = (t.term.mode(), lines > 0.0, held(e.mods));
        let button = if up { Button::WheelUp } else { Button::WheelDown };
        if let Some(said) = report(button, Act::Press, nearest(&t.term, cells(e.x, e.y)), held, mode).filter(|_| !held.shift) {
            // one for each turn, however far it went, as xterm sends it
            t.term.send(said);
            tx.live_only();
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) && !mode.intersects(TermMode::MOUSE_MODE) {
            let key = term::encode(if up { &Press::Up } else { &Press::Down }, Held::default(), mode);
            t.term.send(key.repeat(lines.abs() as usize));
            tx.live_only();
        } else {
            t.term.scroll(lines as i32);
        }
    }

    pub fn has_selection(&mut self) -> bool {
        self.s.current().is_some_and(|t| t.term.selected().is_some())
    }

    /// Copy the selection and clear it. False when there is none.
    pub fn copy(&mut self, tx: &mut Tx) -> bool {
        let Some((t, text)) = self.s.current().and_then(|t| t.term.selected().map(|s| (t, s))) else { return false };
        t.term.deselect();
        tx.copy(text);
        true
    }

    /// Right-click copies or pastes, like Windows Terminal.
    pub fn right_click(&mut self, tx: &mut Tx) {
        if !self.copy(tx) {
            tx.read_clipboard(|app: &mut App, c, _| app.paste(Some(c.text())));
        }
    }

    /// What an input method composes: shown at the caret, and typed once it's settled.
    pub fn ime(&mut self, e: &Ime, tx: &mut Tx) -> bool {
        self.pane.composing.clear();
        match e {
            Ime::Preedit(text, ..) => self.pane.composing.push_str(text),
            Ime::Commit(text) => self.type_in(text.clone().into_bytes(), tx),
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::Size;

    const NONE: Held = Held { shift: false, ctrl: false, alt: false };
    const SHIFT: Held = Held { shift: true, ..NONE };

    fn screen(text: &str) -> Terminal {
        let mut t = Terminal::blank(Size { cols: 40, rows: 6 });
        t.feed(text.as_bytes());
        t
    }

    /// Press, move and let go. Gives the link that opened.
    fn drag(t: &mut Terminal, from: (f32, f32), to: (f32, f32), held: Held) -> Option<String> {
        let mut p = Pane::default();
        let travel = ((to.0 - from.0) * CELL.0).hypot((to.1 - from.1) * CELL.1);
        p.down(t, Button::Left, from, 1, held);
        p.drag(t, Button::Left, to, held, 0.0);
        p.up(t, Button::Left, to, 1, held, Some(travel)).map(|l| l.url)
    }

    #[test]
    fn a_click_opens_a_link_and_a_drag_across_it_selects() {
        let mut t = screen("https://a.dev/page");
        assert_eq!(drag(&mut t, (5.4, 0.5), (5.8, 0.6), NONE).as_deref(), Some("https://a.dev/page"));
        assert_eq!(t.selected(), None);
        assert_eq!(drag(&mut t, (0.1, 0.5), (4.9, 0.5), NONE), None);
        assert_eq!(t.selected().unwrap(), "https");
        // a second click is for a word, and a press that was taken away is not a click
        let mut p = Pane::default();
        assert_eq!(p.up(&mut t, Button::Left, (5.0, 0.5), 2, NONE, Some(0.0)), None);
        assert_eq!(p.up(&mut t, Button::Left, (5.0, 0.5), 1, NONE, None), None);
    }

    #[test]
    fn a_program_that_listens_hears_the_mouse_and_links_still_open() {
        let mut t = screen("https://a.dev/\x1b[?1002h\x1b[?1006h");
        let heard = t.listen();
        let said = || heard.try_iter().map(|b| String::from_utf8(b).unwrap()).collect::<String>();
        assert_eq!(drag(&mut t, (2.5, 0.5), (2.6, 0.5), NONE).as_deref(), Some("https://a.dev/"));
        assert_eq!(said(), "\x1b[<0;3;1M\x1b[<0;3;1m");
        assert_eq!(drag(&mut t, (2.5, 0.5), (90.0, -3.0), NONE), None);
        assert_eq!(said(), "\x1b[<0;3;1M\x1b[<32;40;1M\x1b[<0;40;1m");
        assert_eq!(t.selected(), None);
        // with Shift it's the terminal's own selection, and the program hears nothing
        drag(&mut t, (0.1, 0.5), (4.9, 0.5), SHIFT);
        assert_eq!((t.selected().as_deref(), said().as_str()), (Some("https"), ""));
    }

    #[test]
    fn a_shift_click_extends_from_the_last_click() {
        let mut t = screen("one two three");
        drag(&mut t, (4.1, 0.5), (4.1, 0.5), NONE);
        drag(&mut t, (6.9, 0.5), (6.9, 0.5), SHIFT);
        assert_eq!(t.selected().unwrap(), "two");
        drag(&mut t, (12.9, 0.5), (12.9, 0.5), SHIFT);
        assert_eq!(t.selected().unwrap(), "two three");
    }

    #[test]
    fn a_drag_past_the_top_scrolls_back_at_a_steady_pace() {
        let mut t = screen(&"line\r\n".repeat(30));
        let mut p = Pane::default();
        p.down(&mut t, Button::Left, (2.1, 3.5), 1, NONE);
        assert!(!p.drag(&mut t, Button::Left, (2.1, 2.5), NONE, 1.0));
        assert!(p.drag(&mut t, Button::Left, (2.1, -0.5), NONE, 1.0));
        assert!(p.drag(&mut t, Button::Left, (2.1, -0.6), NONE, 1.01));
        assert_eq!(t.scrolled().0, 1);
        assert!(p.drag(&mut t, Button::Left, (2.1, -2.5), NONE, 1.06));
        assert_eq!(t.scrolled().0, 4);
        assert_eq!(t.selected().unwrap().lines().count(), 8);
    }

    #[test]
    fn the_caret_blinks_only_with_the_keyboard_and_asks_for_no_more_than_that() {
        let (mut p, mut t) = (Pane::default(), screen("hi"));
        let mut lit = |t: &Terminal, focused, now| {
            p.blink(t, focused, now, &mut Tx::default());
            p.lit.get() == 1.0
        };
        assert_eq!([10.0, 10.4, 10.5, 10.9, 11.0].map(|at| lit(&t, true, at)), [true, true, false, false, true]);
        assert!(lit(&t, false, 11.6));
        // it's lit wherever it has just moved to
        assert!(!lit(&t, true, 12.1));
        t.feed(b"!");
        assert!(lit(&t, true, 12.2));
    }

    /// The whole window, with nothing on the screen but the terminal and a test for a program.
    #[test]
    fn the_window_brings_the_mouse_the_keys_and_the_clipboard_to_the_program() {
        let mut rt = crate::window(None).headless_runtime((1081.0, 652.0), rune::Env::new(true, 1.0));
        let board = rune::clipboard::memory();
        rt.use_clipboard(&board);
        rt.check_live_only(false);
        rt.state = App::staged(mochi_core::plot::Saved::default());
        rt.state.open(None, None);
        rt.state.prefs.terminal_only = true;
        rt.frame(0.0);
        let step = |rt: &mut rune::Runtime<App>, n: usize| (0..n).for_each(|_| { rt.frame(1.0 / 60.0); });
        step(&mut rt, 2);
        let term = &mut rt.state.s.current().unwrap().term;
        term.feed(b"hello world https://a.dev/\r\n");
        let heard = term.listen();
        let said = || heard.try_iter().map(|b| String::from_utf8(b).unwrap()).collect::<String>();
        let at = |col: f32, row: f32| (284.0 + CORNER.0 + col * CELL.0, 40.0 + CORNER.1 + row * CELL.1);
        let click = |rt: &mut rune::Runtime<App>, (x, y): (f32, f32)| {
            rt.pointer_down(x, y);
            rt.frame(1.0 / 60.0);
            rt.pointer_up(x, y);
            rt.frame(1.0 / 60.0);
        };
        let cmd = |c| rune::KeyEvent { key: rune::Key::Command(c), mods: Mods { cmd: true, ctrl: !cfg!(target_os = "macos"), ..Mods::default() } };

        // a double-click selects a word, and copying clears it
        let (x, y) = at(2.5, 0.5);
        rt.pointer_move(x, y);
        click(&mut rt, (x, y));
        click(&mut rt, (x, y));
        assert_eq!(rt.state.s.current().unwrap().term.selected().unwrap(), "hello");
        rt.key(cmd('c'));
        step(&mut rt, 3);
        assert_eq!((board.text().unwrap().as_str(), rt.state.has_selection()), ("hello", false));

        // blinking the caret draws no view again
        rt.window_focus(true);
        step(&mut rt, 2);
        let drawn = rt.stats.commits;
        step(&mut rt, 120);
        assert_eq!(rt.stats.commits, drawn);

        // right-click pastes when nothing is selected
        rt.secondary_down(x, y);
        step(&mut rt, 1);
        rt.secondary_up(x, y);
        step(&mut rt, 5);
        assert_eq!(said(), "hello");

        // a link under the pointer makes it a hand
        assert_eq!(rt.cursor(), rune::Cursor::Text);
        let (lx, ly) = at(15.5, 0.5);
        rt.pointer_move(lx, ly);
        step(&mut rt, 2);
        assert_eq!(rt.cursor(), rune::Cursor::Pointer);

        // an input method's words arrive once they're settled
        rt.ime(Ime::Preedit("に".into(), None, vec![]));
        step(&mut rt, 1);
        assert_eq!((rt.state.pane.composing.as_str(), said().as_str()), ("に", ""));
        rt.ime(Ime::Commit("日".into()));
        step(&mut rt, 1);
        assert_eq!((rt.state.pane.composing.as_str(), said().as_str()), ("", "日"));

        // on another screen the wheel presses arrows, until the program asks for the mouse
        rt.pointer_move(x, y);
        rt.state.s.current().unwrap().term.feed(b"\x1b[?1049h");
        rt.wheel_event(WheelEvent::new(0.0, 31.0).at(x, y));
        step(&mut rt, 2);
        assert_eq!(said(), "\x1b[A\x1b[A");
        rt.state.s.current().unwrap().term.feed(b"\x1b[?1003h\x1b[?1006h");
        rt.wheel_event(WheelEvent::new(0.0, -31.0).at(x, y));
        step(&mut rt, 2);
        assert_eq!(said(), "\x1b[<65;3;1M");
        let (mx, my) = at(4.5, 2.5);
        rt.pointer_move(mx, my);
        step(&mut rt, 1);
        rt.button_down(mx, my, PointerButton::Middle);
        step(&mut rt, 1);
        rt.button_up(mx, my, PointerButton::Middle);
        step(&mut rt, 1);
        assert_eq!(said(), "\x1b[<35;5;3M\x1b[<1;5;3M\x1b[<1;5;3m");
    }
}
