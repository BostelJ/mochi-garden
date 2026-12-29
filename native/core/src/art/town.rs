//! The town square: a cobbled clearing the gardens share, which grows with the tokens they have all
//! used together. First a notice board, then a well, a mochi statue, string lights, a blossom tree
//! and finally a market stall.

use std::rc::Rc;

use super::pieces::{self, Near, Opts};
use super::{Kept, Pal, SHADOW, accent, foliage, inked, look, owned, round};
use crate::raster::{Ink, Raster, hash, rgb};
use crate::sprites::OUTLINE;

const TILE: i32 = 16;

/// The square's size in tiles.
pub const W: i32 = 8;
pub const H: i32 = 5;

/// Total tokens at which each thing arrives.
pub const WELL: u64 = 1_000_000;
pub const STATUE: u64 = 3_000_000;
pub const LIGHTS: u64 = 7_000_000;
pub const TREE: u64 = 15_000_000;
pub const STALL: u64 = 30_000_000;

/// The cobbles, for a square whose top-left tile is `at`: the same as the buildable piece, with the
/// corners rounded off. Once the blossom tree has grown, a few of its petals lie about.
pub fn draw_ground(r: &mut Raster, at: (i32, i32), total: u64) {
    let inside = |x: i32, y: i32| (0..W).contains(&x) && (0..H).contains(&y) && !((x == 0 || x == W - 1) && (y == 0 || y == H - 1));
    for y in 0..H {
        for x in 0..W {
            if !inside(x, y) {
                continue;
            }
            let near = Near {
                n: inside(x, y - 1),
                s: inside(x, y + 1),
                w: inside(x - 1, y),
                e: inside(x + 1, y),
                nw: inside(x - 1, y - 1),
                ne: inside(x + 1, y - 1),
                sw: inside(x - 1, y + 1),
                se: inside(x + 1, y + 1),
            };
            let (tx, ty) = (at.0 + x, at.1 + y);
            let seed = hash(tx as i64, ty as i64, 7);
            pieces::draw(r, "cobble", tx * TILE, ty * TILE, &Opts { seed, near, ..Opts::default() });
        }
    }
    if total >= TREE {
        for i in 0..14 {
            let x = at.0 * TILE + 82 + (hash(i, 1, 91) * 40.0) as i32;
            let y = at.1 * TILE + 36 + (hash(i, 2, 91) * 22.0) as i32;
            px(r, x, y, if i % 3 == 0 { 2 } else { 1 }, 1, if i % 2 == 1 { PETAL } else { PETAL_LIGHT });
        }
    }
}

/// Draws a thing from its left edge and the row its base stands on, at a time.
type Art = fn(&mut Raster, i32, i32, f64);

/// Something standing in the square.
pub struct Item {
    /// the row its base stands on, for sorting by depth
    pub y: i32,
    x: i32,
    art: Art,
}

impl Item {
    pub fn draw(&self, r: &mut Raster, t: f64) {
        (self.art)(r, self.x, self.y, t);
    }
}

/// What stands in the square by now.
pub fn items(at: (i32, i32), total: u64) -> Vec<Item> {
    let all: [(u64, i32, i32, Art); 7] = [
        (0, 17, 30, board),
        (WELL, 13, 76, well),
        (STATUE, 50, 32, statue),
        (LIGHTS, 2, 13, pole),
        (LIGHTS, 123, 13, pole),
        (TREE, 86, 38, tree),
        (STALL, 84, 77, stall),
    ];
    let here = all.into_iter().filter(|(from, ..)| total >= *from);
    here.map(|(_, x, y, art)| Item { x: at.0 * TILE + x, y: at.1 * TILE + y, art }).collect()
}

/// The string the lights hang on, from one pole's top to the other's: its ends, and how high it is
/// at an x between them (it sags in the middle).
fn string(at: (i32, i32)) -> (i32, i32, impl Fn(i32) -> i32) {
    let (x0, x1, y0) = (at.0 * TILE + 4, at.0 * TILE + 124, at.1 * TILE - 11);
    let (middle, half) = ((x0 + x1) as f64 / 2.0, (x1 - x0) as f64 / 2.0);
    (x0, x1, move |x| {
        let k = (x as f64 - middle) / half;
        y0 + round(8.0 * (1.0 - k * k))
    })
}

/// The middle of each bulb in world px, and its colour: for a glow at night.
pub fn bulbs(at: (i32, i32), total: u64) -> Vec<(i32, i32, Ink)> {
    const COLOURS: [u32; 5] = [0xf2c14e, 0xe0665c, 0x7fb8e8, 0x8fd6b4, 0xf29ac2];
    if total < LIGHTS {
        return Vec::new();
    }
    let (x0, x1, height) = string(at);
    (1..11).map(|i| {
        let x = x0 + round(((x1 - x0) * i) as f64 / 11.0);
        (x + 1, height(x) + 3, rgb(COLOURS[i as usize % 5]))
    }).collect()
}

/// The string lights between the two poles, over everything else in the square.
pub fn draw_lights(r: &mut Raster, at: (i32, i32), total: u64, t: f64) {
    if total < LIGHTS {
        return;
    }
    let (x0, x1, height) = string(at);
    let mut before = height(x0);
    for x in x0..=x1 {
        let y = height(x);
        r.fill(x, y.min(before), 1, (y - before).abs() + 1, OUTLINE);
        before = y;
    }
    for (i, (x, y, colour)) in bulbs(at, total).into_iter().enumerate() {
        let lit = (t * 1.7 + i as f64 * 2.1).sin() > -0.7;
        let (x, y) = (x - 2, y - 2);
        r.fill(x + 1, y, 2, 1, OUTLINE);
        r.fill(x, y + 1, 4, 3, OUTLINE);
        r.fill(x + 1, y + 4, 2, 1, OUTLINE);
        r.fill(x + 1, y + 1, 2, 3, if lit { colour } else { colour.shade(-0.35) });
        if lit {
            px(r, x + 1, y + 1, 1, 1, 0xfffbe6);
        }
    }
}

const PETAL: u32 = 0xf6b8cf;
const PETAL_LIGHT: u32 = 0xfbd6e3;

fn base(ch: char) -> Option<Ink> {
    Some(rgb(match ch {
        'o' => return Some(OUTLINE),
        // wood
        'W' => 0xe3ab70,
        'w' => 0xd39556,
        'm' => 0xb5733a,
        'd' => 0x8a5228,
        'D' => 0x6b4a2b,
        // terracotta roof
        'A' => 0xd9825a,
        'B' => 0xc0623a,
        'C' => 0x8f4526,
        // stone, and its blush
        'S' => 0xddd7c8,
        's' => 0xb3b1ab,
        'z' => 0x8d8b86,
        'Z' => 0x6b6964,
        'K' => 0xd4aaa6,
        // water
        'l' => 0x3f7fa6,
        'L' => 0x5b9fc6,
        // paper
        'p' => 0xfbf8f0,
        'P' => 0xd9d0bd,
        'q' => 0x8a8478,
        // red
        'r' => 0xe0665c,
        'R' => 0xa83e3a,
        'e' => 0xf08a80,
        // awning cream
        'c' => 0xfbf6e6,
        // gold and basket
        'y' => 0xf2c14e,
        'Y' => 0xc9962e,
        // orange
        'n' => 0xf08a3c,
        'N' => 0xc0622a,
        'u' => 0xf6a85c,
        // green
        'G' => 0x7fb04f,
        'g' => 0x5f8f3e,
        // pins and notes
        'b' => 0x7fa7e8,
        'i' => 0xf6c6d6,
        'j' => 0xf6e3a1,
        _ => return None,
    }))
}

thread_local! {
    static MADE: Kept<&'static str> = Kept::default();
}

fn spr(name: &'static str, rows: impl FnOnce() -> Vec<String>, pal: &Pal) -> Rc<Raster> {
    MADE.with(|m| m.get(name, || Raster::grid(&rows(), |ch| look(pal, ch).or_else(|| base(ch)))))
}

fn px(r: &mut Raster, x: i32, y: i32, w: i32, h: i32, hex: u32) {
    r.fill(x, y, w, h, rgb(hex));
}

fn shadow(r: &mut Raster, x: i32, y: i32, w: i32) {
    r.fill(x + 1, y + 1, w - 2, 1, SHADOW);
    r.fill(x, y, w, 1, SHADOW);
}

/// A sprite with its left edge at x and its bottom row on `base`.
fn put(r: &mut Raster, c: &Raster, x: i32, base: i32) {
    r.blit(c, x, base - c.h + 1);
}

/// A grid of letters to draw rectangles on.
struct Grid(Vec<Vec<char>>);

impl Grid {
    fn new(w: usize, h: usize) -> Grid {
        Grid(vec![vec!['.'; w]; h])
    }

    fn of(rows: &[String]) -> Grid {
        Grid(rows.iter().map(|r| r.chars().collect()).collect())
    }

    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, ch: char) {
        for row in &mut self.0[y..y + h] {
            row[x..x + w].fill(ch);
        }
    }

    fn rows(&self) -> Vec<String> {
        self.0.iter().map(|r| r.iter().collect()).collect()
    }
}

/// A notice board under a little tiled roof, notes pinned on it.
fn board(r: &mut Raster, x: i32, base: i32, _: f64) {
    let rows = || {
        let mut g = Grid::new(24, 27);
        // roof
        g.rect(5, 0, 14, 1, 'o');
        g.rect(3, 1, 18, 1, 'o');
        g.rect(5, 1, 14, 1, 'A');
        g.rect(1, 2, 22, 1, 'o');
        g.rect(3, 2, 18, 1, 'B');
        g.rect(4, 2, 4, 1, 'A');
        g.rect(0, 3, 24, 3, 'o');
        g.rect(1, 3, 22, 1, 'B');
        for x in (3..22).step_by(4) {
            g.rect(x, 3, 1, 1, 'C');
        }
        // frame and board
        g.rect(1, 6, 22, 13, 'o');
        g.rect(2, 6, 20, 12, 'w');
        g.rect(2, 6, 1, 12, 'W');
        g.rect(21, 6, 1, 12, 'm');
        g.rect(2, 17, 20, 1, 'm');
        g.rect(3, 7, 18, 10, 'D');
        g.rect(3, 7, 18, 1, 'o');
        // notes: a long one, a yellow one, a pink one, each with a pin
        g.rect(4, 8, 6, 8, 'p');
        g.rect(9, 9, 1, 7, 'P');
        for (y, w) in [(10, 4), (12, 4), (14, 2)] {
            g.rect(5, y, w, 1, 'q');
        }
        g.rect(6, 8, 1, 1, 'r');
        g.rect(11, 9, 6, 5, 'j');
        g.rect(11, 13, 6, 1, 'Y');
        g.rect(12, 11, 4, 1, 'q');
        g.rect(13, 9, 1, 1, 'b');
        g.rect(17, 11, 3, 5, 'i');
        g.rect(17, 15, 3, 1, 'q');
        g.rect(18, 11, 1, 1, 'r');
        g.rect(1, 19, 22, 1, 'o');
        // posts
        for x in [4, 16] {
            g.rect(x, 19, 4, 8, 'o');
            g.rect(x + 1, 19, 1, 7, 'w');
            g.rect(x + 2, 19, 1, 7, 'm');
        }
        g.rows()
    };
    shadow(r, x + 3, base, 18);
    put(r, &spr("board", rows, &[]), x, base);
}

/// A round stone wall with water inside, a windlass with a bucket, and a tiled roof.
fn well_rows() -> Vec<String> {
    let mut g = Grid::new(28, 36);
    // roof (a gable seen from the front)
    for y in 0..9 {
        let half = (2 + round(y as f64 * 1.5) as usize).min(14);
        let x = 14 - half;
        g.rect(x, y, half * 2, 1, 'o');
        if y == 0 {
            continue;
        }
        g.rect(x + 1, y, half - 1, 1, if y < 3 { 'A' } else { 'B' });
        g.rect(14, y, half - 1, 1, if y % 3 == 1 { 'C' } else { 'B' });
        if y % 3 == 2 {
            for x in (x + 2..x + half * 2 - 2).step_by(3) {
                g.rect(x, y, 1, 1, 'C');
            }
        }
    }
    g.rect(0, 9, 28, 2, 'o');
    g.rect(1, 9, 26, 1, 'd');
    // posts
    for x in [3, 21] {
        g.rect(x, 10, 4, 13, 'o');
        g.rect(x + 1, 11, 1, 12, 'w');
        g.rect(x + 2, 11, 1, 12, 'm');
    }
    // windlass and crank
    g.rect(7, 12, 14, 3, 'o');
    g.rect(7, 13, 14, 1, 'w');
    g.rect(25, 12, 2, 5, 'o');
    g.rect(25, 13, 1, 3, 'd');
    g.rect(9, 13, 1, 1, 'd');
    g.rect(15, 13, 1, 1, 'd');
    // rope and bucket
    g.rect(14, 15, 1, 3, 'o');
    g.rect(12, 18, 5, 4, 'o');
    g.rect(13, 19, 3, 2, 'm');
    g.rect(13, 19, 1, 1, 'W');
    g.rect(13, 20, 3, 1, 'z');
    // rim and water
    g.rect(1, 22, 26, 1, 'o');
    g.rect(0, 23, 28, 13, 'o');
    g.rect(1, 23, 26, 1, 'S');
    g.rect(1, 24, 3, 2, 'S');
    g.rect(24, 24, 3, 2, 's');
    g.rect(4, 25, 20, 1, 'l');
    g.rect(5, 25, 18, 1, 'L');
    g.rect(1, 26, 26, 1, 'S');
    g.rect(20, 26, 7, 1, 's');
    // the round stone wall: staggered bricks in mortar, lighter on the left, darker round the right
    g.rect(1, 28, 26, 7, 'Z');
    for row in 0..3 {
        let y = 28 + row * 2;
        for brick in -1..6 {
            let from = 1 + brick * 5 + if row % 2 == 1 { 2 } else { 0 };
            let (x, end) = (from.max(1) as usize, (from + 4).clamp(1, 27) as usize);
            let (top, under) = if from < 6 {
                ('S', 's')
            } else if from > 19 {
                ('z', 'Z')
            } else {
                ('s', 'z')
            };
            if x < end {
                g.rect(x, y, end - x, 1, top);
                g.rect(x, y + 1, end - x, 1, under);
            }
        }
    }
    g.rect(0, 35, 1, 1, '.');
    g.rect(27, 35, 1, 1, '.');
    g.rows()
}

fn well(r: &mut Raster, x: i32, base: i32, t: f64) {
    shadow(r, x, base, 28);
    let c = spr("well", well_rows, &[]);
    put(r, &c, x, base);
    // the water glints
    let k = ((t * 1.5) % 11.0) as i32;
    if k < 7 {
        px(r, x + 6 + k * 2, base - c.h + 26, 2, 1, 0x9fd3f2);
    }
}

/// A stone mochi on a pedestal, eyes and blush carved in.
fn statue_rows() -> Vec<String> {
    const TALL: i32 = 15;
    let stone = |x: i32, y: i32| {
        let (nx, ny) = ((x as f64 + 0.5 - 10.0) / 10.0, (y as f64 + 0.5 - 9.0) / 9.0);
        let lit = -(nx * 0.5 + ny * 0.85);
        match () {
            _ if nx * nx + ny * ny > 1.0 => '.',
            _ if y >= TALL - 2 => 'z',
            _ if lit > 0.45 => 'S',
            _ if lit < -0.3 => 'z',
            _ => 's',
        }
    };
    let mut g = Grid((0..TALL).map(|y| (0..20).map(|x| stone(x, y)).collect()).collect());
    // the mochi's face: ink eyes with a catchlight, a soft blush
    for x in [5, 13] {
        g.rect(x, 7, 2, 2, 'o');
        g.rect(x + 1, 7, 1, 1, 'S');
    }
    for x in [3, 15] {
        g.rect(x, 10, 2, 1, 'K');
    }
    g.rect(15, 4, 2, 1, 'G'); // a bit of moss
    let mut rows: Vec<String> = inked(&g.rows()).iter().map(|r| format!("..{r}..")).collect();
    rows.pop();
    // pedestal: a slab, a block with a brass plaque, a wider foot
    let mut p = Grid::new(26, 11);
    p.rect(1, 0, 24, 11, 'o');
    p.rect(2, 1, 22, 1, 'S');
    p.rect(2, 2, 22, 1, 's');
    p.rect(3, 4, 20, 4, 's');
    p.rect(3, 4, 2, 4, 'S');
    p.rect(20, 4, 3, 4, 'z');
    p.rect(9, 5, 8, 2, 'Y');
    p.rect(9, 5, 8, 1, 'y');
    p.rect(0, 8, 26, 3, 'o');
    p.rect(1, 8, 24, 2, 's');
    p.rect(1, 8, 24, 1, 'S');
    rows.extend(p.rows());
    rows
}

fn statue(r: &mut Raster, x: i32, base: i32, _: f64) {
    shadow(r, x, base, 26);
    put(r, &spr("statue", statue_rows, &[]), x, base);
}

fn crown_rows() -> Vec<String> {
    const CLUMPS: [(f64, f64, f64); 8] =
        [(15.0, 6.0, 6.0), (8.0, 8.5, 5.5), (22.0, 8.5, 5.5), (15.0, 12.0, 6.5), (5.0, 14.0, 4.6), (25.0, 14.0, 4.6), (10.5, 16.5, 5.0), (19.5, 16.5, 5.0)];
    const DOTS: [(usize, usize); 10] = [(7, 6), (14, 3), (20, 6), (24, 11), (11, 11), (17, 13), (5, 15), (26, 17), (13, 18), (21, 19)];
    inked(&accent(foliage(30, 22, &CLUMPS, &[]), &DOTS))
}

fn tree(r: &mut Raster, x: i32, base: i32, t: f64) {
    const TRUNK: &[&str] = &[
        "oddddo",
        "owmmdo",
        "owmmdo",
        "owmmdo",
        "owmmdo",
        "owmmdo",
        "owmmdo",
        "owmmdo",
    ];
    const FOOT: &[&str] = &[
        "..oowwmmddoo..",
        ".oowwmmmmddoo.",
        ".oooooooooooo.",
    ];
    let trunk = || {
        let mut rows = owned(FOOT);
        rows.splice(0..0, TRUNK.iter().map(|r| format!("....{r}....")));
        rows
    };
    let trunk = spr("trunk", trunk, &[('w', 0xa0703f), ('m', 0x8a5f3c), ('d', 0x6b4a2b)]);
    let crown = spr("crown", crown_rows, &[('H', 0xfde4ee), ('G', PETAL), ('g', 0xee8fa3), ('k', 0xd97a98), ('x', 0xffffff)]);
    shadow(r, x + 6, base, 22);
    put(r, &trunk, x + 9, base);
    r.blit(&crown, x, base - trunk.h + 5 - crown.h);
    // petals drifting down
    for (i, from, hex) in [(0.0, 6, PETAL), (1.0, 22, PETAL_LIGHT)] {
        let k = (t * 0.22 + i * 0.5) % 1.0;
        px(r, x + from + round((k * 9.0 + i).sin() * 2.0 + k * 5.0), base - 22 + round(k * 22.0), 1, 1, hex);
    }
}

/// A striped, scalloped awning on posts over a counter of produce.
fn stall_rows() -> Vec<String> {
    let cloth = |x: i32, y: i32| {
        let red = x / 4 % 2 == 0;
        match y {
            6 if x % 4 == 0 || x % 4 == 3 => '.', // scallops
            0 => if red { 'e' } else { 'p' },
            5.. => if red { 'R' } else { 'P' },
            _ => if red { 'r' } else { 'c' },
        }
    };
    let awning: Vec<String> = (0..7).map(|y| (0..36).map(|x| cloth(x, y)).collect()).collect();
    let mut g = Grid::of(&inked(&awning));
    g.0.resize(34, vec!['.'; 38]);
    // back of the stall in shadow, posts
    g.rect(3, 9, 32, 11, 'D');
    g.rect(3, 9, 32, 1, 'o');
    for x in [2, 33] {
        g.rect(x, 8, 3, 13, 'o');
        g.rect(x + 1, 8, 1, 12, 'w');
    }
    // produce: a crate of apples, a big pumpkin, a basket of carrots
    g.rect(5, 12, 9, 8, 'o');
    for x in [6, 8, 10, 12] {
        g.rect(x, 13, 2, 2, 'r');
        g.rect(x, 13, 1, 1, 'e');
        g.rect(x - 1, 13, 1, 2, 'o');
    }
    g.rect(13, 13, 1, 2, 'o');
    g.rect(6, 16, 7, 3, 'm');
    g.rect(6, 17, 7, 1, 'd');
    g.rect(16, 12, 8, 8, 'o');
    g.rect(17, 13, 6, 6, 'n');
    g.rect(17, 13, 2, 4, 'u');
    g.rect(19, 13, 1, 6, 'N');
    g.rect(22, 13, 1, 6, 'N');
    g.rect(16, 12, 1, 1, 'D');
    g.rect(23, 12, 1, 1, 'D');
    g.rect(19, 10, 2, 2, 'o');
    g.rect(19, 10, 1, 2, 'g');
    g.rect(25, 15, 9, 5, 'o');
    g.rect(26, 16, 7, 3, 'Y');
    g.rect(26, 17, 7, 1, 'y');
    for x in [26, 28, 30, 32] {
        g.rect(x, 13, 1, 2, 'n');
        g.rect(x, 12, 1, 1, 'G');
        g.rect(x + 1, 11, 1, 2, 'g');
    }
    // the counter: a top board and a planked front with a little sign
    g.rect(1, 20, 36, 3, 'o');
    g.rect(2, 21, 34, 1, 'W');
    g.rect(2, 23, 34, 9, 'o');
    g.rect(3, 23, 32, 8, 'w');
    for y in [25, 28] {
        g.rect(3, y, 32, 1, 'm');
    }
    g.rect(3, 30, 32, 1, 'd');
    g.rect(14, 24, 10, 5, 'o');
    g.rect(15, 25, 8, 3, 'p');
    g.rect(16, 26, 3, 1, 'q');
    g.rect(20, 26, 2, 1, 'r');
    g.rect(2, 32, 3, 2, 'o');
    g.rect(33, 32, 3, 2, 'o');
    g.rows()
}

fn stall(r: &mut Raster, x: i32, base: i32, _: f64) {
    shadow(r, x + 1, base, 36);
    put(r, &spr("stall", stall_rows, &[]), x, base);
}

/// One of the two poles the string lights hang between.
fn pole(r: &mut Raster, x: i32, base: i32, _: f64) {
    shadow(r, x - 1, base, 5);
    r.fill(x, base - 25, 3, 26, OUTLINE);
    px(r, x + 1, base - 24, 1, 24, 0xd39556);
    r.fill(x - 1, base - 27, 5, 3, OUTLINE);
    px(r, x, base - 26, 3, 1, 0xe3ab70);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::golden::Check;

    #[test]
    fn the_square_matches_the_browser_version() {
        let mut check = Check::default();
        for line in include_str!("../../golden/town.txt").lines() {
            let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
            let p: Vec<&str> = name.split(':').collect();
            let at = (p[1].parse().unwrap(), p[2].parse().unwrap());
            let total = p[3].parse().unwrap();
            match p[0] {
                "square" => check.picture(line, 256, 144, |r| draw_ground(r, at, total)),
                "town" => check.picture(line, 256, 144, |r| {
                    let t = p[4].parse().unwrap();
                    let mut items = items(at, total);
                    items.sort_by_key(|i| i.y);
                    items.iter().for_each(|i| i.draw(r, t));
                    draw_lights(r, at, total, t);
                }),
                _ => {
                    let mine: Vec<String> = bulbs(at, total).iter().map(|(x, y, c)| format!("{x},{y},{:06x}", c.0 >> 8)).collect();
                    assert_eq!(mine.join(" "), rest, "{name}");
                }
            }
        }
        check.done(132);
    }
}
