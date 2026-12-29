//! The mochi's desk and typewriter: a honey-wood desk with a drawer, a potted plant, a heart mug and
//! a cream typewriter. While a session works its mochi types here: keys press, the carriage slides
//! along the line, the paper fills, and at the end of a line there's a ding and the carriage
//! returns. A full page flutters away.

use super::round;
use crate::raster::{Ink, Raster, rgb};
use crate::sprites::{OUTLINE, PLANK, prop};

pub const W: i32 = 40;
pub const H: i32 = 30;
const LINE_CHARS: u32 = 11;
const PAGE_LINES: u32 = 5;
/// Seconds the carriage takes to return.
const RETURN: f64 = 0.25;
/// Seconds a page flies for.
const FLIGHT: f64 = 2.2;

const WOOD: [u32; 3] = [0xd39556, 0xb5733a, 0x8a5228];
const BRASS: u32 = 0xf2c14e;
const LEAF: u32 = 0x7fb04f;
const LEAF_DARK: u32 = 0x4f7a34;
const LEAF_LIGHT: u32 = 0xa3d977;
const POT: u32 = 0xc0623a;
const POT_LIGHT: u32 = 0xd9825a;
const HEART: u32 = 0xe0665c;
const KEY: u32 = 0x3d4045;
const PAPER: Ink = rgb(0xfbf8f0);
const TYPED: Ink = rgb(0x8a8478);

#[derive(Clone, Debug, PartialEq)]
pub struct Typewriter {
    col: u32,
    line: u32,
    /// the key struck last, and when
    key: usize,
    key_at: f64,
    /// how far along the next keystroke is
    due: f64,
    ding_at: f64,
    /// finished pages in the air
    pages: Vec<Page>,
}

#[derive(Clone, Debug, PartialEq)]
struct Page {
    x: i32,
    y: i32,
    since: f64,
    /// to the left or the right
    drift: f64,
}

impl Default for Typewriter {
    fn default() -> Self {
        Typewriter { col: 0, line: 0, key: 0, key_at: -1.0, due: 0.0, ding_at: -1.0, pages: Vec::new() }
    }
}

/// What there was to hear in a step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub key: bool,
    pub bell: bool,
}

impl Typewriter {
    /// When a key was last struck: the mochi leans into it.
    pub fn key_at(&self) -> f64 {
        self.key_at
    }

    /// Move on by `dt` seconds to time `t`, typing if its mochi is, faster the harder it works
    /// (`effort`). (x, y) is the desk's bottom-left; `chance` gives random numbers from 0 to 1.
    pub fn update(&mut self, typing: Option<f64>, x: i32, y: i32, dt: f64, t: f64, mut chance: impl FnMut() -> f64) -> Heard {
        let mut heard = Heard::default();
        if let Some(effort) = typing {
            self.due += (5.0 + (effort * 0.7).min(12.0)) * dt;
            while self.due >= 1.0 {
                self.due -= 1.0;
                if t - self.ding_at < RETURN {
                    continue;
                }
                self.col += 1;
                self.key = (chance() * 11.0) as usize;
                self.key_at = t;
                heard.key = true;
                if self.col < LINE_CHARS {
                    continue;
                }
                self.col = 0;
                self.ding_at = t;
                heard.bell = true;
                self.line += 1;
                if self.line == PAGE_LINES {
                    self.line = 0;
                    let drift = if chance() < 0.5 { -1.0 } else { 1.0 };
                    self.pages.push(Page { x: x + 18, y: y - H - 6, since: t, drift });
                }
            }
        }
        self.pages.retain(|p| t - p.since < FLIGHT);
        heard
    }
}

/// The desk with its typewriter, its bottom-left at (x, y). Until `build` reaches 1 it goes up from
/// the floor, planks beside it.
pub fn draw(r: &mut Raster, x: i32, y: i32, build: f64, tw: &Typewriter, t: f64) {
    let top = y - H;
    if build < 1.0 {
        let rows = (build * H as f64).ceil() as i32;
        let mut desk = Raster::new(W, H);
        draw_body(&mut desk, 0, 0);
        r.blit_part(&desk, (0, H - rows, W, rows), x, y - rows, 1.0);
        let plank = prop(PLANK);
        r.blit(&plank, x + 30, y - 3);
        if build < 0.5 {
            r.blit(&plank, x + 31, y - 6);
        }
        return;
    }
    draw_body(r, x, top);
    draw_typewriter(r, tw, x + 12, top + 5, t);
    for p in &tw.pages {
        let k = (t - p.since) / FLIGHT;
        let x = round(p.x as f64 + p.drift * k * 18.0 + (k * 9.0).sin() * 3.0);
        let y = round(p.y as f64 - k * 26.0);
        let fade = ((1.0 - k) as f32 * 255.0).floor() / 255.0; // cut down to a whole step, as a canvas does
        r.fill(x, y, 6, if (k * 12.0).sin() > 0.0 { 7 } else { 5 }, PAPER.alpha(fade));
        r.fill(x + 1, y + 1, 4, 1, TYPED.alpha(fade));
        r.fill(x + 1, y + 3, 3, 1, TYPED.alpha(fade));
    }
}

fn px(r: &mut Raster, x: i32, y: i32, w: i32, h: i32, hex: u32) {
    r.fill(x, y, w, h, rgb(hex));
}

fn ink(r: &mut Raster, x: i32, y: i32, w: i32, h: i32) {
    r.fill(x, y, w, h, OUTLINE);
}

/// A rectangle with its four corner pixels cut.
fn rounded(r: &mut Raster, x: i32, y: i32, w: i32, h: i32, c: Ink) {
    r.fill(x + 1, y, w - 2, h, c);
    r.fill(x, y + 1, w, h - 2, c);
}

/// The desk without its typewriter, its top-left at (x, y).
fn draw_body(r: &mut Raster, x: i32, y: i32) {
    // legs
    for x in [x + 3, x + 33] {
        ink(r, x, y + 22, 4, 8);
        px(r, x + 1, y + 22, 2, 7, WOOD[1]);
        px(r, x + 1, y + 22, 1, 7, WOOD[0]);
    }
    // body with the drawer
    ink(r, x + 1, y + 15, 38, 9);
    px(r, x + 2, y + 15, 36, 7, WOOD[1]);
    px(r, x + 2, y + 21, 36, 1, WOOD[2]);
    ink(r, x + 11, y + 16, 18, 5);
    px(r, x + 12, y + 17, 16, 3, WOOD[0]);
    px(r, x + 12, y + 19, 16, 1, WOOD[1]);
    px(r, x + 19, y + 18, 2, 1, BRASS);
    // top slab, overhanging the body, with a shine on the wood
    ink(r, x, y + 11, W, 5);
    px(r, x + 1, y + 12, W - 2, 2, WOOD[0]);
    px(r, x + 1, y + 14, W - 2, 1, WOOD[1]);
    px(r, x + 4, y + 12, 9, 1, 0xe3ab70);
    // potted plant, back left: a bushy little cluster over the pot
    ink(r, x + 3, y + 6, 7, 6);
    px(r, x + 4, y + 8, 5, 2, POT);
    px(r, x + 4, y + 10, 5, 1, 0x8f4526);
    const LEAVES: [&str; 7] = ["....H....", "..G.GH.G.", ".GHGgGGG.", "GGgGGGgHG", ".gGGgGGg.", "..gGGGg..", "...ggg..."];
    let leaves = Raster::grid(&LEAVES, |ch| match ch {
        'G' => Some(rgb(LEAF)),
        'g' => Some(rgb(LEAF_DARK)),
        'H' => Some(rgb(LEAF_LIGHT)),
        _ => None,
    });
    r.blit(&leaves, x + 1, y - 1);
    ink(r, x + 3, y + 6, 7, 1); // pot rim over the stems
    px(r, x + 4, y + 7, 5, 1, POT_LIGHT);
    // heart mug, back right
    ink(r, x + 30, y + 6, 7, 6);
    px(r, x + 31, y + 7, 5, 4, 0xf6f1e4);
    px(r, x + 31, y + 10, 5, 1, 0xd9d0bd);
    px(r, x + 31, y + 7, 5, 1, 0x8a5228);
    ink(r, x + 37, y + 7, 2, 1);
    ink(r, x + 38, y + 8, 1, 2);
    ink(r, x + 37, y + 10, 2, 1);
    px(r, x + 32, y + 8, 1, 1, HEART);
    px(r, x + 34, y + 8, 1, 1, HEART);
    px(r, x + 32, y + 9, 3, 1, HEART);
}

/// The typewriter (a 16 x 8 body at x, y) with its carriage, roller and paper above.
fn draw_typewriter(r: &mut Raster, tw: &Typewriter, x: i32, y: i32, t: f64) {
    // the carriage slides left as the line fills and snaps back on the ding
    let since = t - tw.ding_at;
    let col = if since < RETURN { LINE_CHARS as f64 * (1.0 - since / RETURN) } else { tw.col as f64 };
    let cx = x - round(col * 0.35);
    // paper in the roller: taller with each finished line, the typed lines as grey ticks
    let line = tw.line as i32;
    let tall = 4 + line * 2;
    let top = y - 3 - tall;
    px(r, cx + 2, top, 12, tall, 0xc9c1ad);
    r.fill(cx + 3, top, 10, tall, PAPER);
    for l in 0..line {
        r.fill(cx + 4, top + 1 + l * 2, 7 - l % 3, 1, TYPED);
    }
    r.fill(cx + 4, top + 1 + line * 2, round(tw.col as f64 / LINE_CHARS as f64 * 7.0), 1, TYPED);
    // roller bar with a knob at each end
    ink(r, cx - 1, y - 3, 18, 3);
    px(r, cx, y - 2, 16, 1, 0x5f6369);
    px(r, cx - 3, y - 3, 2, 3, 0x2b2b2b);
    px(r, cx + 17, y - 3, 2, 3, 0x2b2b2b);
    // body
    rounded(r, x, y, 16, 8, OUTLINE);
    rounded(r, x + 1, y + 1, 14, 6, rgb(0xefe6cf));
    px(r, x + 2, y + 1, 5, 1, 0xfbf6e6);
    px(r, x + 2, y + 6, 12, 1, 0xd4c7a6);
    // two rows of keys, the one just struck down; the space bar sits a row lower, so that they
    // don't read as a face
    for i in 0..11 {
        let (kx, ky) = if i < 6 { (x + 3 + i * 2, y + 2) } else { (x + 4 + (i - 6) * 2, y + 4) };
        if tw.key == i as usize && t - tw.key_at < 0.07 {
            px(r, kx, ky + 1, 1, 1, 0x9a9484);
        } else {
            px(r, kx, ky, 1, 1, KEY);
        }
    }
    px(r, x + 5, y + 6, 6, 1, KEY);
    // the bell
    if since < 0.3 {
        px(r, x + 19, y - 6, 1, 2, BRASS);
        px(r, x + 21, y - 5, 2, 1, BRASS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::golden::Check;

    #[test]
    fn the_desk_matches_the_browser_version() {
        let mut check = Check::default();
        let (x, y) = (20, 72);
        let mut long = Typewriter::default();
        let (mut t, mut drawn, mut bells) = (5.0, 0, 0);
        for line in include_str!("../../golden/desk.txt").lines() {
            let p: Vec<&str> = line.split(' ').next().unwrap().split(':').collect();
            let n = |i: usize| p[i].parse::<f64>().unwrap();
            match p[0] {
                "desk" => check.picture(line, 80, 80, |r| draw(r, x, y, n(1), &Typewriter::default(), 1.0)),
                "type" => {
                    let tw = Typewriter { col: n(1) as u32, line: n(2) as u32, key: n(3) as usize, key_at: n(4), ding_at: n(5), ..Typewriter::default() };
                    check.picture(line, 80, 80, |r| draw(r, x, y, 1.0, &tw, n(6)));
                }
                // one long run, with the same chances as over there
                _ => {
                    let step = n(1) as i32;
                    t += 1.0 / 30.0;
                    let typing = (step % 300 < 260).then_some((step % 7 * 3) as f64);
                    let heard = long.update(typing, x, y, 1.0 / 30.0, t, || {
                        drawn += 1;
                        [0.05, 0.92, 0.41, 0.77, 0.3, 0.68, 0.13][(drawn - 1) % 7]
                    });
                    bells += heard.bell as u32;
                    assert_eq!(heard.key, long.key_at == t);
                    check.picture(line, 80, 80, |r| draw(r, x, y, 1.0, &long, t));
                }
            }
        }
        assert!(bells > 10, "the run is long enough to finish pages: {bells} lines");
        check.done(1129);
    }
}
