//! Typing effects: the terminal comes alive under your own typing. Each letter you type pops in
//! the session's flavour, grass and flowers sprout along the line beneath it, and a tiny mochi
//! hops along on the caret. Typing in a steady flow brings more of everything; Enter blows the
//! flowers off the line; a pause and it all sinks back into the ground.
//!
//! Nothing is guessed: a letter only pops once the terminal has really shown it left of the caret,
//! so menus, permission prompts and pastes stay still. Positions are in effect pixels, `PX` points
//! each, from the terminal's first cell.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use crate::raster::{Ink, Raster, rgb};
use crate::rng::Rng;
use crate::sprites::{FLAVOURS, flavour, mini};

/// Points per effect pixel.
pub const PX: f64 = 2.0;
/// A key not shown after this long was never going to be.
const PENDING: f64 = 0.5;
/// Seconds without a key before the line sinks back.
const IDLE: f64 = 1.6;
/// How long a popping letter takes to settle.
pub const GHOST: f64 = 0.21;
const MAX_BITS: usize = 220;
const GRAVITY: f64 = 190.0;
/// Flow is how much of a rhythm you're in, 0 to 1: each letter adds this, each second takes `FLOW_FADE`.
const FLOW_KEY: f64 = 0.045;
const FLOW_FADE: f64 = 0.3;

/// What the terminal shows around its caret.
#[derive(Clone, Debug, Default)]
pub struct Look {
    pub col: usize,
    pub row: usize,
    /// the row up to the caret
    pub left: String,
    /// what the row above says over the caret
    pub above: String,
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

/// A letter popping, for the window to draw in the terminal's own font.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    pub ch: char,
    pub col: usize,
    pub row: usize,
    pub born: f64,
    /// how large it starts, shrinking to 1
    pub scale: f64,
    pub ink: Ink,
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
    ink: Ink,
    floats: bool,
}

struct Sprout {
    x: f64,
    w: i32,
    base: i32,
    born: f64,
    seed: f64,
    flower: Option<Ink>,
}

struct Rider {
    at: (f64, f64),
    to: (f64, f64),
    hop: f64,
    up: f64,
    leap: Option<f64>,
}

pub struct TypeFx {
    pub flavour: String,
    /// a cell's size, in effect pixels
    pub cell: (f64, f64),
    pub ghosts: Vec<Ghost>,
    /// what to play since last asked
    pub sounds: Vec<Sound>,
    pending: String,
    pending_at: f64,
    typed: u32,
    flow: f64,
    last_key: f64,
    seen: Option<(usize, usize)>,
    bits: Vec<Bit>,
    sprouts: BTreeMap<usize, Sprout>,
    rider: Option<Rider>,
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

/// The little mochi stands on blank space or a box line, never on words.
fn clear(above: &str) -> bool {
    above.chars().all(|c| c.is_whitespace() || ('\u{2500}'..='\u{257f}').contains(&c))
}

impl TypeFx {
    pub fn new(flavour: &str, cell_points: (f64, f64), seed: u64) -> TypeFx {
        TypeFx {
            flavour: flavour.into(),
            cell: (cell_points.0 / PX, cell_points.1 / PX),
            ghosts: vec![],
            sounds: vec![],
            pending: String::new(),
            pending_at: 0.0,
            typed: 0,
            flow: 0.0,
            last_key: -1e9,
            seen: None,
            bits: vec![],
            sprouts: BTreeMap::new(),
            rider: None,
            rng: Rng::new(seed),
        }
    }

    /// Everything stops at once (the terminal was resized, or the effects turned off).
    pub fn reset(&mut self) {
        self.bits.clear();
        self.sprouts.clear();
        self.ghosts.clear();
        self.pending.clear();
        self.rider = None;
        self.seen = None;
        self.typed = 0;
    }

    /// Is anything still moving? When not, there is nothing to draw and no frame to ask for.
    pub fn busy(&self) -> bool {
        !(self.bits.is_empty() && self.sprouts.is_empty() && self.ghosts.is_empty() && self.rider.is_none())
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
            }
            Some(Input::Delete) => {
                self.pending.clear();
                if let (true, Some(l)) = (self.typed > 0, look) {
                    self.rub_out(l, now);
                }
                self.typed = self.typed.saturating_sub(1);
            }
            Some(Input::Send) => {
                self.pending.clear();
                if std::mem::take(&mut self.typed) > 0 {
                    self.send(now);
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
            self.scatter(0.4);
            self.rider = None;
            self.sounds.push(Sound::Bell);
        }
        self.seen = Some(at);
        let chars: Vec<char> = self.pending.chars().take(n).collect();
        self.pending = self.pending.chars().skip(n).collect();
        let mut col = look.col;
        for (i, ch) in chars.into_iter().rev().enumerate() {
            let cells = if i == 0 && look.wide { 2 } else { 1 };
            let Some(c) = col.checked_sub(cells) else { break };
            col = c;
            self.land(ch, col, look.row, now);
        }
        self.ride(look.col, look.row, &look.above, now);
        self.last_key = now;
    }

    fn land(&mut self, ch: char, col: usize, row: usize, now: f64) {
        self.typed += 1;
        self.flow = (self.flow + FLOW_KEY).min(1.0);
        let f = flavour(&self.flavour);
        let letter = ch != ' ';
        let (x, base) = (col as f64 * self.cell.0, (row + 1) as f64 * self.cell.1);
        if letter {
            // paler than the mochi, which is right beside it
            self.ghosts.push(Ghost { ch, col, row, born: now, scale: 1.4 + self.flow * 0.35, ink: f.body.shade(0.55) });
        }
        // seeds hop out of the letter: one or two, a small fountain in full flow
        let n = if letter { 1 + (self.flow * 3.0 + self.rng.next()) as usize } else { 0 };
        for _ in 0..n {
            let ink = if self.flow > 0.85 && self.rng.chance(0.5) {
                self.any_flavour()
            } else if self.rng.chance(0.45) {
                rgb(0xffd45c)
            } else {
                f.body
            };
            let (vx, vy) = ((self.rng.next() - 0.5) * 46.0, -34.0 - self.rng.next() * 30.0 - self.flow * 16.0);
            let (life, size) = (0.55 + self.rng.next() * 0.3, 1 + self.rng.chance(0.3) as i32);
            self.bit(Bit { x: x + self.cell.0 / 2.0, y: base - 5.0, vx, vy, life, size, ink, ..Bit::still() });
        }
        // and something grows where it landed
        let flower = (letter && self.rng.chance(0.1 + self.flow * 0.3)).then(|| {
            if self.flow > 0.6 { self.any_flavour() } else { *self.rng.pick(&[f.body, rgb(0xfff6d8), rgb(0xf29ac2)]) }
        });
        let seed = self.rng.next();
        self.sprouts.insert(col, Sprout { x, w: (self.cell.0.round() as i32).max(3), base: base.round() as i32, born: now, seed, flower });
        self.sounds.push(if letter { Sound::Key } else { Sound::Space });
    }

    fn any_flavour(&mut self) -> Ink {
        self.rng.pick(&FLAVOURS).body
    }

    /// A letter was deleted: what grew under it goes, in a puff of earth.
    fn rub_out(&mut self, look: &Look, now: f64) {
        self.seen = None;
        let col = look.col.saturating_sub(1);
        let puff = if self.sprouts.remove(&col).is_some() { 4 } else { 2 };
        for _ in 0..puff {
            let ink = *self.rng.pick(&[rgb(0x8b6a4a), rgb(0xa07f5c), rgb(0x6f5238)]);
            let (vx, vy) = ((self.rng.next() - 0.5) * 34.0, -12.0 - self.rng.next() * 16.0);
            let (x, y) = (look.col as f64 * self.cell.0 - 1.0, (look.row + 1) as f64 * self.cell.1 - 2.0);
            self.bit(Bit { x, y, vx, vy, life: 0.3, size: 1, ink, ..Bit::still() });
        }
        self.flow = (self.flow - FLOW_KEY * 2.0).max(0.0);
        self.ride(col, look.row, &look.above, now);
        self.last_key = now;
    }

    /// Enter: a gust runs along the line, every flower goes up in petals, and the mochi leaps after.
    fn send(&mut self, now: f64) {
        self.scatter(1.0);
        if let Some(r) = &mut self.rider {
            r.leap = Some(now);
        }
        self.flow *= 0.5;
        self.last_key = now;
        self.seen = None;
        self.sounds.push(Sound::Send);
    }

    fn scatter(&mut self, force: f64) {
        let sprouts = std::mem::take(&mut self.sprouts);
        let from = sprouts.keys().next().copied().unwrap_or(0);
        for (col, s) in sprouts {
            let n = if s.flower.is_some() { 4 } else { self.rng.chance(0.5) as usize };
            for _ in 0..n {
                let (x, vx) = (s.x + self.rng.next() * s.w as f64, 18.0 + self.rng.next() * 46.0 * force);
                let (vy, life) = (-(20.0 + self.rng.next() * 62.0) * force, 0.7 + self.rng.next() * 0.6);
                let (ink, size) = s.flower.map_or((rgb(0x8fbf5f), 1), |f| (f, 2));
                self.bit(Bit { x, y: s.base as f64 - 4.0, vx, vy, life, wait: (col - from) as f64 * 0.006, ink, size, floats: true, ..Bit::still() });
            }
        }
    }

    /// The tiny mochi on the caret: it hops to each new letter, where there's room to stand.
    fn ride(&mut self, col: usize, row: usize, above: &str, now: f64) {
        if row == 0 || self.typed < 3 || !clear(above) {
            self.rider = None;
            return;
        }
        let to = ((col as f64 * self.cell.0 + self.cell.0 / 2.0 - 3.0).round(), (row as f64 * self.cell.1).round() - 6.0);
        match &mut self.rider {
            Some(r) if r.leap.is_none() => (r.to, r.hop) = (to, now),
            r => *r = Some(Rider { at: to, to, hop: now, up: now, leap: None }),
        }
    }

    fn bit(&mut self, b: Bit) {
        if self.bits.len() < MAX_BITS {
            let phase = self.rng.next() * 6.0;
            self.bits.push(Bit { phase, ..b });
        }
    }

    pub fn step(&mut self, dt: f64, now: f64) {
        self.flow = (self.flow - FLOW_FADE * dt).max(0.0);
        for b in &mut self.bits {
            if b.wait > 0.0 {
                b.wait -= dt;
                continue;
            }
            b.age += dt;
            b.vy += GRAVITY * if b.floats { 0.28 } else { 1.0 } * dt;
            if b.floats {
                b.vx += (b.age * 9.0 + b.phase).sin() * 60.0 * dt;
            }
            b.x += b.vx * dt;
            b.y += b.vy * dt;
        }
        self.bits.retain(|b| b.age < b.life);
        self.ghosts.retain(|g| now - g.born < GHOST);
        let idle = now - self.last_key;
        if idle > IDLE + 0.5 {
            self.sprouts.clear();
            self.typed = 0;
        }
        if let Some(r) = &mut self.rider {
            let k = 1.0 - (-dt * 26.0).exp();
            r.at.0 += (r.to.0 - r.at.0) * k;
            r.at.1 += (r.to.1 - r.at.1) * k;
            if r.leap.map_or(idle > IDLE + 0.3, |at| now - at > 0.7) {
                self.rider = None;
            }
        }
    }

    pub fn draw(&self, g: &mut Raster, now: f64) {
        let sink = ((now - self.last_key - IDLE) / 0.4).clamp(0.0, 1.0); // 0 standing, 1 gone
        for s in self.sprouts.values() {
            let up = ((now - s.born) / 0.16).min(1.0) * (1.0 - sink);
            let x = s.x.round() as i32;
            for i in (0..s.w).step_by(2) {
                let tall = ((1.0 + (s.seed * 97.0 + i as f64 * 5.0) % 2.0) * up).round() as i32;
                let ink = if (i + (s.seed * 4.0) as i32) % 4 != 0 { rgb(0x5f8f3e) } else { rgb(0x86b35a) };
                g.fill(x + i, s.base - tall + 1, 1, tall, ink);
            }
            if let (Some(petal), true) = (s.flower, up > 0.5) {
                let (fx, fy) = (x + 1 + ((now * 5.0 + s.seed * 6.0).sin() > 0.6) as i32, s.base - 1);
                g.fill(fx - 1, fy, 3, 1, petal);
                g.fill(fx, fy - 1, 1, 3, petal);
                g.fill(fx, fy, 1, 1, rgb(0xfff3c4));
            }
        }
        for b in self.bits.iter().filter(|b| b.wait <= 0.0) {
            let tall = if b.floats && (b.age * 14.0 + b.phase).sin() > 0.0 { 1 } else { b.size };
            let fade = ((b.life - b.age) / b.life * 2.0).min(1.0);
            g.fill(b.x.round() as i32, b.y.round() as i32, b.size, tall, b.ink.alpha(fade as f32));
        }
        if let Some(r) = &self.rider {
            self.draw_rider(g, r, now);
        }
    }

    fn draw_rider(&self, g: &mut Raster, r: &Rider, now: f64) {
        let sprite = mini(&self.flavour);
        let (mut x, mut y) = r.at;
        if let Some(at) = r.leap {
            // off after the message: up, over and away
            let k = (now - at) / 0.7;
            x += k * 34.0;
            y -= (k * PI * 0.8).sin() * 20.0;
            let fade = ((1.0 - k) * 2.0).clamp(0.0, 1.0);
            return g.blit_part(&sprite, (0, 0, 7, 7), x.round() as i32, y.round() as i32, fade as f32);
        }
        let hop = (now - r.hop) / 0.14;
        if hop < 1.0 {
            y -= (hop * PI).sin() * 3.0;
        }
        // it peeks up from behind the line, and goes back down there
        let down = ((now - self.last_key - IDLE) / 0.3).clamp(0.0, 1.0);
        let show = (7.0 * ((now - r.up) / 0.12).min(1.0) * (1.0 - down)).round() as i32;
        g.blit_part(&sprite, (0, 0, 7, show), x.round() as i32, y.round() as i32 + 7 - show, 1.0);
    }
}

impl Bit {
    fn still() -> Bit {
        Bit { x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, age: 0.0, life: 0.0, wait: 0.0, phase: 0.0, size: 1, ink: Ink(0), floats: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(line: &str) -> Look {
        Look { col: line.chars().count(), row: 5, left: line.into(), above: "────".into(), wide: false }
    }

    /// Type `text` a letter at a time, each shown by the terminal a moment later.
    fn typed(text: &str) -> (TypeFx, f64) {
        let mut fx = TypeFx::new("matcha", (7.826, 15.0), 7);
        let (mut line, mut now) = (String::from("❯ "), 10.0);
        for c in text.chars() {
            fx.input(&c.to_string(), Some(&look(&line)), now);
            line.push(c);
            fx.shown(&look(&line), now + 0.01);
            fx.step(0.1, now + 0.1);
            now += 0.1;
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
    fn typing_grows_a_line_and_a_mochi_and_a_pause_clears_it_all() {
        let (mut fx, now) = typed("hello");
        assert_eq!(fx.sprouts.len(), 5);
        assert!(fx.rider.is_some() && fx.busy());
        for i in 0..40 {
            fx.step(0.1, now + i as f64 * 0.1);
        }
        assert!(!fx.busy(), "nothing left to draw, so no more frames");
    }

    #[test]
    fn enter_blows_the_line_away_but_an_empty_enter_does_nothing() {
        let (mut fx, now) = typed("hello");
        fx.sounds.clear();
        fx.input("\r", None, now);
        assert!(fx.sprouts.is_empty() && !fx.bits.is_empty());
        assert_eq!(fx.sounds, [Sound::Send]);
        fx.input("\r", None, now + 0.1);
        assert_eq!(fx.sounds.len(), 1, "answering a menu is not sending a message");
    }

    #[test]
    fn a_line_that_wraps_leaves_no_grass_behind() {
        let (mut fx, now) = typed("hello");
        fx.input("x", None, now);
        fx.shown(&look("  x"), now + 0.01); // same row, back at the left
        assert_eq!(fx.sprouts.keys().copied().collect::<Vec<_>>(), [2]);
        assert!(fx.sounds.contains(&Sound::Bell));
    }

    #[test]
    fn the_mochi_never_stands_on_words() {
        let (mut fx, now) = typed("hello");
        fx.input("x", None, now);
        fx.shown(&Look { above: "fix ".into(), ..look("❯ hellox") }, now + 0.01);
        assert!(fx.rider.is_none());
    }

    #[test]
    fn it_draws_something_and_stays_inside_its_canvas() {
        let (fx, now) = typed("a small garden");
        let mut g = Raster::new(80, 60);
        fx.draw(&mut g, now);
        assert!(g.px.chunks(4).filter(|p| p[3] > 0).count() > 40);
    }
}
