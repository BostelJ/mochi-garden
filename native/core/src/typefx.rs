//! Typing effects: the terminal as a typewriter on fire. Each letter you type strikes the page
//! white-hot, throws sparks, and cools through orange into the one the terminal drew. The quicker
//! your rhythm the harder it strikes, the wider it glows and the longer it burns; Enter sends the
//! line up in embers.
//!
//! Nothing is guessed: a letter only strikes once the terminal has really shown it left of the
//! caret, so menus, permission prompts and pastes stay still. Letters that arrive together strike
//! one after another, as keys do. Positions are in effect pixels, `PX` points each, from the
//! terminal's first cell.

use std::f64::consts::PI;

use crate::raster::{Ink, Raster, rgb};
use crate::rng::Rng;

/// Points per effect pixel.
pub const PX: f64 = 2.0;
/// A key not shown after this long was never going to be.
const PENDING: f64 = 0.5;
/// How long a letter takes to come down on the page.
const STRIKE: f64 = 0.11;
/// Letters that arrive together strike this far apart, the last of them no later than `LATEST`.
const APART: f64 = 0.028;
const LATEST: f64 = 0.12;
/// How long a letter stays hot, and how much longer at full speed.
const COOL: f64 = 0.75;
const COOL_MORE: f64 = 0.55;
const MAX_BITS: usize = 420;
const MAX_LINE: usize = 160;
const GRAVITY: f64 = 210.0;
/// Seconds between keys: at `SLOW` there is no rhythm yet, at `QUICK` you're flying.
const SLOW: f64 = 0.32;
const QUICK: f64 = 0.1;

/// What the terminal shows around its caret.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub col: usize,
    pub row: usize,
    /// the row up to the caret
    pub left: String,
    /// is the character left of the caret two cells wide?
    pub wide: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Type,
    Delete,
    Send,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    Key,
    Space,
    /// the line wrapped: a typewriter's bell
    Bell,
    Send,
}

/// A letter still hot from being typed, for the window to draw in the terminal's own font.
#[derive(Clone, Debug, PartialEq)]
pub struct Letter {
    pub ch: char,
    pub col: usize,
    pub row: usize,
    /// cells it covers
    pub cells: usize,
    /// when it strikes; until then the page is bare
    pub at: f64,
    /// how fast you were going, 0 to 1
    pub flow: f64,
    struck: bool,
}

/// Fire by its heat: 1 is white-hot, 0 is out.
pub fn fire(heat: f64) -> Ink {
    const RAMP: [(f64, [f64; 3]); 6] = [
        (0.0, [96.0, 24.0, 12.0]),
        (0.2, [196.0, 52.0, 16.0]),
        (0.45, [255.0, 112.0, 20.0]),
        (0.7, [255.0, 168.0, 48.0]),
        (0.88, [255.0, 220.0, 130.0]),
        (1.0, [255.0, 250.0, 226.0]),
    ];
    let heat = heat.clamp(0.0, 1.0);
    let i = RAMP.iter().rposition(|(at, _)| *at <= heat).unwrap_or(0).min(RAMP.len() - 2);
    let ((from, a), (to, b)) = (RAMP[i], RAMP[i + 1]);
    let k = (heat - from) / (to - from);
    let [r, g, b] = std::array::from_fn(|c| (a[c] + (b[c] - a[c]) * k).round() as u32);
    rgb(r << 16 | g << 8 | b)
}

impl Letter {
    /// 1 as it strikes, 0 when it's cold.
    pub fn heat(&self, now: f64) -> f64 {
        (1.0 - (now - self.at) / (COOL + COOL_MORE * self.flow)).clamp(0.0, 1.0)
    }
    /// Not yet settled on the page: the terminal's own letter must not show under it.
    pub fn landing(&self, now: f64) -> bool {
        now < self.at + STRIKE
    }
    /// Its size: it comes down large, squashes a little as it hits, and springs back to 1. None
    /// before it strikes.
    pub fn scale(&self, now: f64) -> Option<f64> {
        let k = (now - self.at) / STRIKE;
        let from = 1.55 + self.flow * 0.6;
        match k {
            _ if k < 0.0 => None,
            _ if k < 0.6 => Some(from - (from - 0.88) * (k / 0.6).powi(2)),
            _ if k < 1.0 => Some(0.88 + 0.12 * (k - 0.6) / 0.4),
            _ => Some(1.0),
        }
    }
    /// The light it throws: how wide (points), and how bright. A flash, then a slow glow.
    pub fn glow(&self, now: f64) -> (f64, f64) {
        let t = now - self.at;
        if t < 0.0 {
            return (0.0, 0.0);
        }
        let (flash, ember) = ((-t / 0.09).exp(), self.heat(now).powi(2));
        (34.0 + self.flow * 22.0 + flash * (20.0 + self.flow * 26.0), flash * (0.6 + self.flow * 0.25) + ember * (0.16 + self.flow * 0.14))
    }
}

struct Bit {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    age: f64,
    life: f64,
    /// seconds before it sets off
    wait: f64,
    phase: f64,
    size: i32,
    /// how hot it starts; smoke has none
    heat: f64,
    /// an ember drifts up; a spark falls
    ember: bool,
}

pub struct TypeFx {
    /// a cell's size, in effect pixels
    pub cell: (f64, f64),
    pub letters: Vec<Letter>,
    /// what to play since last asked
    pub sounds: Vec<Sound>,
    pending: String,
    pending_at: f64,
    /// where the letters of this line are
    line: Vec<(usize, usize)>,
    typed: u32,
    flow: f64,
    last_key: f64,
    /// when the last letter strikes
    last_strike: f64,
    seen: Option<(usize, usize)>,
    bits: Vec<Bit>,
    rng: Rng,
}

/// What a chunk of terminal input is: a letter to watch for, a delete, a send, or none of ours
/// (arrow keys, mouse reports, a paste).
pub fn kind(data: &str) -> Option<Input> {
    match data {
        "\r" => Some(Input::Send),
        "\x7f" | "\x08" => Some(Input::Delete),
        _ => (!data.is_empty() && data.chars().count() <= 4 && !data.chars().any(char::is_control)).then_some(Input::Type),
    }
}

/// How many of the letters in `pending` the terminal has shown: the longest start of it that the
/// text left of the caret ends with.
pub fn landed(pending: &str, left: &str) -> usize {
    let ends: Vec<usize> = pending.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
    ends.iter().rposition(|&end| left.ends_with(&pending[..end])).map_or(0, |i| i + 1)
}

impl TypeFx {
    pub fn new(cell_points: (f64, f64), seed: u64) -> TypeFx {
        TypeFx {
            cell: (cell_points.0 / PX, cell_points.1 / PX),
            letters: vec![],
            sounds: vec![],
            pending: String::new(),
            pending_at: 0.0,
            line: vec![],
            typed: 0,
            flow: 0.0,
            last_key: -1e9,
            last_strike: -1e9,
            seen: None,
            bits: vec![],
            rng: Rng::new(seed),
        }
    }

    /// Everything stops at once (the terminal was resized, or the effects turned off).
    pub fn reset(&mut self) {
        self.bits.clear();
        self.letters.clear();
        self.line.clear();
        self.pending.clear();
        self.seen = None;
        self.typed = 0;
    }

    /// Is anything still moving? When not, there is nothing to draw and no frame to ask for.
    pub fn busy(&self) -> bool {
        !(self.bits.is_empty() && self.letters.is_empty())
    }

    /// You pressed a key: this is what it sent, and what the terminal showed just then.
    pub fn input(&mut self, data: &str, look: Option<&Look>, now: f64) {
        match kind(data) {
            None => {}
            Some(Input::Type) => {
                if now - self.pending_at > PENDING {
                    self.pending.clear();
                }
                self.pending.push_str(data);
                self.pending_at = now;
                // how close together the keys come is the rhythm, however the screen keeps up
                let quick = ((SLOW - (now - self.last_key)) / (SLOW - QUICK)).clamp(0.0, 1.0);
                self.flow += (quick - self.flow) * 0.22;
                self.last_key = now;
            }
            Some(Input::Delete) => {
                self.pending.clear();
                if let (true, Some(l)) = (self.typed > 0, look) {
                    self.rub_out(l);
                }
                self.typed = self.typed.saturating_sub(1);
            }
            Some(Input::Send) => {
                self.pending.clear();
                if std::mem::take(&mut self.typed) > 0 {
                    self.send();
                }
            }
        }
    }

    /// The terminal has new text on it: has anything we're waiting for shown up?
    pub fn shown(&mut self, look: &Look, now: f64) {
        if self.pending.is_empty() {
            return;
        }
        if now - self.pending_at > PENDING {
            return self.pending.clear();
        }
        let at = (look.col, look.row);
        if self.seen == Some(at) {
            return;
        }
        let n = landed(&self.pending, &look.left);
        if n == 0 {
            return;
        }
        // The line wrapped. (A prompt box that grows upward keeps the caret on its row, so going
        // back left tells too.)
        if let Some((col, row)) = self.seen
            && self.typed > 0
            && (row != look.row || look.col < col)
        {
            self.letters.clear();
            self.line.clear();
            self.sounds.push(Sound::Bell);
        }
        self.seen = Some(at);
        let chars: Vec<char> = self.pending.chars().take(n).collect();
        self.pending = self.pending.chars().skip(n).collect();
        // where each stands, from the caret back
        let (mut col, mut places) = (look.col, vec![]);
        for (i, ch) in chars.into_iter().rev().enumerate() {
            let cells = if i == 0 && look.wide { 2 } else { 1 };
            let Some(c) = col.checked_sub(cells) else { break };
            col = c;
            places.push((ch, col, cells));
        }
        for (ch, col, cells) in places.into_iter().rev() {
            self.land(ch, col, look.row, cells, now);
        }
    }

    fn land(&mut self, ch: char, col: usize, row: usize, cells: usize, now: f64) {
        self.typed += 1;
        if ch == ' ' {
            return self.sounds.push(Sound::Space);
        }
        let at = (self.last_strike + APART).clamp(now, now + LATEST);
        self.last_strike = at;
        self.letters.retain(|l| (l.col, l.row) != (col, row));
        self.letters.push(Letter { ch, col, row, cells, at, flow: self.flow, struck: false });
        if self.line.len() < MAX_LINE {
            self.line.push((col, row));
        }
    }

    /// The hammer hits the page: a fan of sparks, and an ember or two that hang in the air.
    fn burst(&mut self, col: usize, row: usize, cells: usize, flow: f64) {
        let (x, y) = ((col as f64 + cells as f64 / 2.0) * self.cell.0, (row as f64 + 0.62) * self.cell.1);
        for _ in 0..7 + (flow * 9.0 + self.rng.next()) as usize {
            let (angle, speed) = (-PI * (0.08 + 0.84 * self.rng.next()), 34.0 + self.rng.next() * (46.0 + flow * 60.0));
            let (life, size) = (0.22 + self.rng.next() * (0.24 + flow * 0.16), 1 + self.rng.chance(0.3) as i32);
            let heat = 0.8 + self.rng.next() * 0.2;
            self.bit(Bit { x, y, vx: angle.cos() * speed, vy: angle.sin() * speed, life, size, heat, ..Bit::still() });
        }
        for _ in 0..(flow * 2.4 + self.rng.next() * 1.3) as usize {
            self.ember(col, row, 0.0);
        }
    }

    /// A glowing speck that rises off a letter and winks out.
    fn ember(&mut self, col: usize, row: usize, wait: f64) {
        let (x, y) = ((col as f64 + self.rng.next()) * self.cell.0, (row as f64 + 0.3) * self.cell.1);
        let (vx, vy) = ((self.rng.next() - 0.5) * 14.0, -10.0 - self.rng.next() * 22.0);
        let (life, heat) = (0.5 + self.rng.next() * 0.7, 0.55 + self.rng.next() * 0.3);
        self.bit(Bit { x, y, vx, vy, life, wait, heat, ember: true, ..Bit::still() });
    }

    /// A letter was deleted: it goes out in a wisp of smoke.
    fn rub_out(&mut self, look: &Look) {
        self.seen = None;
        let col = look.col.saturating_sub(1);
        self.letters.retain(|l| l.row != look.row || l.col < col);
        self.line.retain(|at| *at != (col, look.row));
        for _ in 0..3 {
            let (x, y) = ((col as f64 + self.rng.next()) * self.cell.0, (look.row as f64 + 0.6) * self.cell.1);
            let (vx, vy) = ((self.rng.next() - 0.5) * 12.0, -10.0 - self.rng.next() * 14.0);
            self.bit(Bit { x, y, vx, vy, life: 0.35, ember: true, ..Bit::still() });
        }
        self.flow *= 0.8;
    }

    /// Enter: the carriage flies back and the line goes up in embers behind it.
    fn send(&mut self) {
        self.letters.clear();
        for (i, (col, row)) in std::mem::take(&mut self.line).into_iter().enumerate() {
            for _ in 0..1 + self.rng.chance(0.6) as usize {
                self.ember(col, row, i as f64 * 0.004);
            }
        }
        self.flow *= 0.5;
        self.seen = None;
        self.sounds.push(Sound::Send);
    }

    fn bit(&mut self, b: Bit) {
        if self.bits.len() < MAX_BITS {
            let phase = self.rng.next() * 6.0;
            self.bits.push(Bit { phase, ..b });
        }
    }

    /// Move on by `dt`. `there` tells whether a letter is still where it was typed: the program may
    /// have moved or replaced it since.
    pub fn step(&mut self, dt: f64, now: f64, there: impl Fn(&Letter) -> bool) {
        if now - self.last_key > SLOW {
            self.flow *= (-dt * 2.2).exp();
        }
        for b in &mut self.bits {
            if b.wait > 0.0 {
                b.wait -= dt;
                continue;
            }
            b.age += dt;
            if b.ember {
                b.vx += (b.age * 8.0 + b.phase).sin() * 46.0 * dt;
                b.vy -= 9.0 * dt;
            } else {
                b.vy += GRAVITY * dt;
                b.vx *= (-dt * 1.8).exp();
            }
            b.x += b.vx * dt;
            b.y += b.vy * dt;
        }
        self.bits.retain(|b| b.age < b.life);
        self.letters.retain(|l| l.heat(now) > 0.0 && there(l));
        let mut hits = vec![];
        for l in self.letters.iter_mut().filter(|l| !l.struck && l.at <= now) {
            l.struck = true;
            hits.push((l.col, l.row, l.cells, l.flow));
        }
        for (col, row, cells, flow) in hits {
            self.burst(col, row, cells, flow);
            self.sounds.push(Sound::Key);
        }
        // at speed the line keeps burning behind you
        let burning: Vec<_> = self.letters.iter().filter(|l| l.struck && l.heat(now) > 0.35).map(|l| (l.col, l.row, l.flow)).collect();
        for (col, row, flow) in burning {
            if self.rng.chance((flow - 0.35).max(0.0) * 5.0 * dt) {
                self.ember(col, row, 0.0);
            }
        }
    }

    /// The sparks. The letters and their glow are the window's to draw.
    pub fn draw(&self, g: &mut Raster) {
        for b in self.bits.iter().filter(|b| b.wait <= 0.0) {
            let left = 1.0 - b.age / b.life;
            let see = (left * 2.5).min(1.0);
            let (x, y) = (b.x.round() as i32, b.y.round() as i32);
            if b.heat == 0.0 {
                g.fill(x, y, b.size, b.size, rgb(0x8a8078).alpha((see * 0.4) as f32));
                continue;
            }
            // an ember flickers as it goes
            let flicker = if b.ember { 0.82 + 0.18 * (b.age * 30.0 + b.phase).sin() } else { 1.0 };
            let ink = fire(b.heat * (0.25 + 0.75 * left) * flicker);
            if !b.ember && left > 0.4 {
                // a fast spark leaves a streak
                g.fill((b.x - b.vx * 0.016).round() as i32, (b.y - b.vy * 0.016).round() as i32, 1, 1, fire(b.heat * left * 0.6).alpha((see * 0.6) as f32));
            }
            g.fill(x, y, b.size, b.size, ink.alpha(see as f32));
        }
    }
}

impl Bit {
    fn still() -> Bit {
        Bit { x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, age: 0.0, life: 0.0, wait: 0.0, phase: 0.0, size: 1, heat: 0.0, ember: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(line: &str) -> Look {
        Look { col: line.chars().count(), row: 5, left: line.into(), wide: false }
    }

    /// Type `text` a letter every `gap` seconds, each shown by the terminal a moment later.
    fn typed(text: &str, gap: f64) -> (TypeFx, f64) {
        let mut fx = TypeFx::new((7.826, 15.0), 7);
        let (mut line, mut now) = (String::from("❯ "), 10.0);
        for c in text.chars() {
            fx.input(&c.to_string(), Some(&look(&line)), now);
            line.push(c);
            fx.shown(&look(&line), now + 0.01);
            fx.step(gap, now + gap, |_| true);
            now += gap;
        }
        (fx, now)
    }

    #[test]
    fn letters_deletes_and_enter_are_ours_and_nothing_else() {
        for (data, want) in [("a", Some(Input::Type)), (" ", Some(Input::Type)), ("é", Some(Input::Type)), ("\r", Some(Input::Send)), ("\x7f", Some(Input::Delete)), ("\x1b[A", None), ("\x1b\r", None), ("\x1b[<0;12;4M", None), ("a whole pasted sentence", None)] {
            assert_eq!(kind(data), want, "{data:?}");
        }
    }

    #[test]
    fn a_letter_lands_only_once_the_terminal_shows_it() {
        assert_eq!(landed("h", "❯ "), 0);
        assert_eq!(landed("h", "❯ h"), 1);
        assert_eq!(landed("hel", "❯ h"), 1);
        assert_eq!(landed("hél", "❯ hél"), 3);
        assert_eq!(landed("1", "  2. No"), 0);
    }

    #[test]
    fn every_letter_burns_and_goes_out() {
        let (mut fx, now) = typed("hi you", 0.1);
        assert_eq!(fx.letters.iter().map(|l| (l.ch, l.col)).collect::<Vec<_>>(), [('h', 2), ('i', 3), ('y', 5), ('o', 6), ('u', 7)]);
        assert_eq!(fx.sounds.iter().filter(|s| **s == Sound::Key).count(), 5);
        for i in 0..40 {
            fx.step(0.1, now + i as f64 * 0.1, |_| true);
        }
        assert!(!fx.busy(), "nothing left to draw, so no more frames");
    }

    #[test]
    fn typing_fast_burns_hotter_and_longer_than_typing_slowly() {
        let last = |gap| { let (fx, _) = typed("the quick brown fox jumps", gap); fx.letters.last().unwrap().clone() };
        let (fast, slow) = (last(0.08), last(0.4));
        assert!(fast.flow > 0.9 && slow.flow == 0.0, "{} {}", fast.flow, slow.flow);
        assert!(fast.glow(fast.at) > slow.glow(slow.at));
        assert!(fast.heat(fast.at + 0.8) > 0.3 && slow.heat(slow.at + 0.8) == 0.0);
    }

    #[test]
    fn letters_that_arrive_together_strike_one_after_another() {
        let mut fx = TypeFx::new((7.826, 15.0), 7);
        "abc".chars().for_each(|c| fx.input(&c.to_string(), None, 10.0));
        fx.shown(&look("❯ abc"), 10.0);
        let at: Vec<f64> = fx.letters.iter().map(|l| l.at - 10.0).collect();
        assert!(at[0] == 0.0 && (at[1] - APART).abs() < 1e-9 && (at[2] - 2.0 * APART).abs() < 1e-9, "{at:?}");
        fx.step(0.0, 10.0, |_| true);
        assert_eq!(fx.sounds, [Sound::Key]);
        assert_eq!((fx.letters[1].scale(10.0), fx.letters[1].landing(10.0)), (None, true));
        fx.step(0.06, 10.06, |_| true);
        assert_eq!(fx.sounds.len(), 3);
        // however many come at once, the last isn't kept waiting
        let many = "abcdefghijklmnop";
        many.chars().for_each(|c| fx.input(&c.to_string(), None, 11.0));
        fx.shown(&look(&format!("❯ {many}")), 11.0);
        assert!(fx.letters.iter().all(|l| l.at <= 11.0 + LATEST));
    }

    #[test]
    fn a_letter_comes_down_large_and_settles_exactly_in_place() {
        let (fx, _) = typed("a", 0.1);
        let l = &fx.letters[0];
        assert!(l.scale(l.at).unwrap() > 1.5 && l.heat(l.at) == 1.0);
        assert_eq!(l.scale(l.at + STRIKE + 0.001), Some(1.0));
        assert!(!l.landing(l.at + STRIKE + 0.001));
        assert_eq!((fire(1.0), fire(0.0)), (rgb(0xfffae2), rgb(0x60180c)));
    }

    #[test]
    fn a_letter_the_program_moved_or_you_deleted_stops_burning() {
        let (mut fx, now) = typed("hello", 0.1);
        fx.input("\x7f", Some(&look("❯ hello")), now);
        assert_eq!(fx.letters.iter().map(|l| l.ch).collect::<String>(), "hell");
        fx.step(0.01, now, |l| l.ch != 'e');
        assert_eq!(fx.letters.iter().map(|l| l.ch).collect::<String>(), "hll");
    }

    #[test]
    fn enter_sends_the_line_up_in_embers_but_an_empty_enter_does_nothing() {
        let (mut fx, now) = typed("hello", 0.1);
        (fx.sounds, fx.bits) = (vec![], vec![]);
        fx.input("\r", None, now);
        assert!(fx.letters.is_empty() && fx.bits.len() >= 5);
        assert_eq!(fx.sounds, [Sound::Send]);
        fx.input("\r", None, now + 0.1);
        assert_eq!(fx.sounds.len(), 1, "answering a menu is not sending a message");
    }

    #[test]
    fn a_line_that_wraps_leaves_no_fire_behind() {
        let (mut fx, now) = typed("hello", 0.1);
        fx.input("x", None, now);
        fx.shown(&look("  x"), now + 0.01); // same row, back at the left
        assert_eq!(fx.letters.iter().map(|l| (l.ch, l.col)).collect::<Vec<_>>(), [('x', 2)]);
        assert!(fx.sounds.contains(&Sound::Bell));
    }

    #[test]
    fn sparks_fly_and_stay_inside_their_canvas() {
        let (fx, _) = typed("a small fire", 0.08);
        let mut g = Raster::new(80, 60);
        fx.draw(&mut g);
        assert!(g.px.chunks(4).filter(|p| p[3] > 0).count() > 20);
    }
}
