//! The buildable pieces: the catalogue each session can build from, and their hand-pixelled art.
//! Ground pieces fill their tiles; objects stand with their base on the bottom row of their tiles
//! and may reach upward (and overhang a few px sideways: the lantern's lamp, the arch).

use std::f64::consts::PI;
use std::rc::Rc;
use std::sync::LazyLock;

use super::{Kept, Pal, SHADOW, accent, foliage, inked, look, mirrored, owned, picture, round};
use crate::raster::{Ink, Raster, hash, rgb};
use crate::sprites::{FLAVOURS, OUTLINE, flavour};

const T: i32 = 16;

pub struct Def {
    pub name: &'static str,
    /// in coins
    pub cost: u32,
    /// lies flat (true) or stands on its tiles
    pub ground: bool,
    /// in tiles
    pub size: (i32, i32),
    /// the first is what you get without asking
    pub variants: &'static [&'static str],
    /// shows a short text of the session's own
    pub text: bool,
    /// how many px the art can reach above its tiles
    pub above: i32,
    pub desc: &'static str,
    art: fn(&mut Raster, i32, i32, &Opts),
}

const PLAIN: Def = Def { name: "", cost: 0, ground: false, size: (1, 1), variants: &[], text: false, above: 0, desc: "", art: rock };

#[rustfmt::skip]
pub static PIECES: &[Def] = &[
    Def { name: "soil", cost: 80, ground: true, desc: "tilled soil bed; token seeds grow crops in it", art: soil, ..PLAIN },
    Def { name: "path", cost: 40, ground: true, desc: "gravel path with stepping stones", art: path, ..PLAIN },
    Def { name: "cobble", cost: 80, ground: true, desc: "cobblestone paving", art: cobble, ..PLAIN },
    Def { name: "water", cost: 120, ground: true, desc: "pond water; neighbouring tiles join into one pond", art: water, ..PLAIN },
    Def { name: "flowers", cost: 80, ground: true, variants: &["pink", "white", "purple", "yellow", "blue", "red", "mixed"], desc: "a dense flower bed", art: flowers, ..PLAIN },
    Def { name: "clover", cost: 40, ground: true, desc: "a lush patch of clover", art: clover, ..PLAIN },
    Def { name: "bush", cost: 120, ground: false, variants: &["green", "berry", "flowering"], desc: "a round leafy bush", art: bush, ..PLAIN },
    Def { name: "tree", cost: 320, ground: false, variants: &["oak", "pine", "blossom", "fruit"], above: 13, desc: "a tree", art: tree, ..PLAIN },
    Def { name: "rock", cost: 40, ground: false, variants: &["small", "mossy"], desc: "a rock", art: rock, ..PLAIN },
    Def { name: "mushrooms", cost: 40, ground: false, variants: &["red", "brown"], desc: "a little cluster of mushrooms", art: mushrooms, ..PLAIN },
    Def { name: "fence", cost: 40, ground: false, desc: "post-and-rail fence; joins up with neighbouring fence tiles", art: fence, ..PLAIN },
    Def { name: "lantern", cost: 200, ground: false, above: 16, desc: "a lantern on a post", art: lantern, ..PLAIN },
    Def { name: "bench", cost: 200, ground: false, size: (2, 1), desc: "a wooden garden bench (2 tiles wide)", art: bench, ..PLAIN },
    Def { name: "sign", cost: 120, ground: false, text: true, desc: "a wooden sign that shows a short text", art: sign, ..PLAIN },
    Def { name: "birdhouse", cost: 200, ground: false, above: 8, desc: "a birdhouse on a pole", art: birdhouse, ..PLAIN },
    Def { name: "scarecrow", cost: 200, ground: false, above: 9, desc: "a friendly scarecrow", art: scarecrow, ..PLAIN },
    Def { name: "beehive", cost: 240, ground: false, above: 5, desc: "a straw beehive with bees buzzing about", art: beehive, ..PLAIN },
    Def { name: "arch", cost: 320, ground: false, above: 14, desc: "a rose arch", art: arch, ..PLAIN },
    Def { name: "shed", cost: 1000, ground: false, size: (2, 2), variants: &["terracotta", "matcha", "strawberry", "ube", "mango", "soda", "vanilla", "sesame"], above: 6, desc: "a tiny garden shed (2x2 tiles); variant = roof colour", art: shed, ..PLAIN },
    Def { name: "pumpkin", cost: 80, ground: false, desc: "a big decorative pumpkin", art: pumpkin, ..PLAIN },
    Def { name: "well", cost: 480, ground: false, above: 7, desc: "a little stone well", art: well, ..PLAIN },
    Def { name: "campfire", cost: 160, ground: false, above: 4, desc: "a crackling campfire", art: campfire, ..PLAIN },
    Def { name: "windchime", cost: 120, ground: false, above: 7, desc: "a wind chime hanging from a little post", art: windchime, ..PLAIN },
];

pub fn def(name: &str) -> Option<&'static Def> {
    PIECES.iter().find(|d| d.name == name)
}

/// Which of the eight tiles around hold the same piece.
#[derive(Clone, Copy, Debug, Default)]
pub struct Near {
    pub n: bool,
    pub s: bool,
    pub w: bool,
    pub e: bool,
    pub nw: bool,
    pub ne: bool,
    pub sw: bool,
    pub se: bool,
}

impl Near {
    fn bits(self) -> u32 {
        [self.n, self.s, self.w, self.e, self.nw, self.ne, self.sw, self.se].iter().rev().fold(0, |b, on| b << 1 | *on as u32)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Opts<'a> {
    pub variant: Option<&'a str>,
    /// 0 to 1, always the same for the same place: which way round it stands, when it sways
    pub seed: f64,
    /// seconds
    pub t: f64,
    /// how far it has been built: 1 is finished
    pub build: f64,
    pub near: Near,
}

impl Default for Opts<'_> {
    fn default() -> Self {
        Opts { variant: None, seed: 0.0, t: 0.0, build: 1.0, near: Near::default() }
    }
}

impl Opts<'_> {
    fn flip(&self) -> bool {
        self.seed > 0.5
    }

    /// Ground tiles come in four slightly different ones.
    fn kind(&self) -> i64 {
        (self.seed * 4.0).floor() as i64
    }
}

/// Draw a piece whose top-left tile is at world px (x, y). An unknown name draws nothing.
pub fn draw(r: &mut Raster, name: &str, x: i32, y: i32, o: &Opts) {
    let Some(def) = def(name) else { return };
    if o.build >= 1.0 {
        (def.art)(r, x, y, o);
    } else if def.ground {
        ground_going_down(r, def, x, y, o);
    } else {
        object_going_up(r, def, x, y, o);
    }
}

/// The middle of a sign's board, in world px: where its text goes.
pub fn text_anchor(name: &str, x: i32, y: i32) -> (i32, i32) {
    match name {
        "sign" => (x + 8, y + 5),
        _ => (x + def(name).map_or(1, |d| d.size.0) * T / 2, y),
    }
}

/// A finished piece on its own, for menus and cards.
pub fn icon(name: &str, variant: Option<&str>) -> Option<Raster> {
    let def = def(name)?;
    let mut r = Raster::new(def.size.0 * T + 16, def.size.1 * T + def.above + 4);
    let variant = variant.or(def.variants.first().copied());
    (def.art)(&mut r, 8, def.above + 2, &Opts { variant, seed: 0.3, ..Opts::default() });
    Some(r)
}

thread_local! {
    /// By name and which one of that name (the way it faces, its neighbours).
    static MADE: Kept<(&'static str, u32)> = Kept::default();
}

fn kept(name: &'static str, which: u32, make: impl FnOnce() -> Raster) -> Rc<Raster> {
    MADE.with(|m| m.get((name, which), make))
}

fn base(ch: char) -> Option<Ink> {
    Some(rgb(match ch {
        'o' => return Some(OUTLINE),
        // wood
        'W' => 0xe3ab70,
        'w' => 0xd39556,
        'm' => 0xb5733a,
        'd' => 0x8a5228,
        // leaves
        'H' => 0xa3d977,
        'G' => 0x7fb04f,
        'g' => 0x5f8f3e,
        'k' => 0x466e2c,
        // stone
        'S' => 0xddd7c8,
        's' => 0xb3b1ab,
        'z' => 0x8d8b86,
        'Z' => 0x6b6964,
        // cream
        'c' => 0xf6f1e4,
        'C' => 0xd9d0bd,
        // red
        'r' => 0xe0665c,
        'R' => 0xa83e3a,
        'A' => 0xf08a80,
        // yellow and straw
        'y' => 0xf2c14e,
        'Y' => 0xc9962e,
        'V' => 0xf6d77a,
        // orange
        'n' => 0xf08a3c,
        'N' => 0xc0622a,
        'u' => 0xf6a85c,
        // blue
        'b' => 0x7fa7e8,
        'B' => 0x5f84c4,
        'p' => 0xf29ac2,
        'l' => WATER.deep,
        'x' => 0xffffff,
        _ => return None,
    }))
}

/// A sprite from a grid; `pal` goes before the base colours.
fn spr(name: &'static str, rows: &[&str], pal: &Pal, flip: bool) -> Rc<Raster> {
    grown(name, || owned(rows), pal, flip)
}

/// The same, from a grid that is worked out rather than written down.
fn grown(name: &'static str, rows: impl FnOnce() -> Vec<String>, pal: &Pal, flip: bool) -> Rc<Raster> {
    kept(name, flip as u32, || {
        let rows = if flip { mirrored(&rows()) } else { rows() };
        Raster::grid(&rows, |ch| look(pal, ch).or_else(|| base(ch)))
    })
}

fn px(r: &mut Raster, x: i32, y: i32, w: i32, h: i32, hex: u32) {
    r.fill(x, y, w, h, rgb(hex));
}

fn ink(r: &mut Raster, x: i32, y: i32, w: i32, h: i32) {
    r.fill(x, y, w, h, OUTLINE);
}

fn shadow(r: &mut Raster, x: i32, y: i32, w: i32) {
    r.fill(x + 1, y, w - 2, 1, SHADOW);
    r.fill(x, y - 1, w, 1, SHADOW);
}

/// A sprite standing centred on cx, its bottom row at `base`.
fn stand(r: &mut Raster, c: &Raster, cx: i32, base: i32) {
    r.blit(c, cx - c.w / 2, base - c.h + 1);
}

// Ground ------------------------------------------------------------------------------------------

/// A ground tile, colour by colour (None: the grass shows).
fn tile(name: &'static str, which: u32, colour: impl Fn(i32, i32) -> Option<u32>) -> Rc<Raster> {
    kept(name, which, || {
        let mut c = Raster::new(T, T);
        for y in 0..T {
            for x in 0..T {
                if let Some(hex) = colour(x, y) {
                    px(&mut c, x, y, 1, 1, hex);
                }
            }
        }
        c
    })
}

/// The shape of a patch on a tile: it stays a little in from open sides, with rounded outer corners,
/// notched inner corners and, if rough, a slightly wobbly edge.
struct Patch {
    near: Near,
    /// how far in from an open side: top, bottom, left, right
    inset: (i32, i32, i32, i32),
    /// scatters the wobble
    rough: Option<i64>,
}

impl Patch {
    fn plain(near: Near) -> Patch {
        Patch { near, inset: (1, 1, 1, 1), rough: None }
    }

    fn rough(near: Near, salt: i64) -> Patch {
        Patch { rough: Some(salt), ..Patch::plain(near) }
    }

    /// Is this pixel in it? It may be just outside the tile: a patch goes on into the same piece next
    /// door, looking like our own edge there.
    fn has(&self, x: i32, y: i32) -> bool {
        let nb = self.near;
        let next_door = match ((x >= T) as i32 - (x < 0) as i32, (y >= T) as i32 - (y < 0) as i32) {
            (0, 0) => true,
            (0, -1) => nb.n,
            (0, _) => nb.s,
            (-1, 0) => nb.w,
            (_, 0) => nb.e,
            (-1, -1) => nb.nw,
            (_, -1) => nb.ne,
            (-1, _) => nb.sw,
            _ => nb.se,
        };
        next_door && self.inside(x.clamp(0, T - 1), y.clamp(0, T - 1))
    }

    fn inside(&self, x: i32, y: i32) -> bool {
        const END: i32 = T - 1;
        let nb = self.near;
        let (top, bottom, left, right) = self.inset;
        // how deep the pixel is from each open side
        let (n, s, w, e) = (y - top, END - bottom - y, x - left, END - right - x);
        let edge = self.rough.is_some_and(|salt| hash(x as i64, y as i64, salt) < 0.3) as i32;
        if (!nb.n && n < edge) || (!nb.s && s < edge) || (!nb.w && w < edge) || (!nb.e && e < edge) {
            return false;
        }
        let round = |a: bool, b: bool, da: i32, db: i32| !a && !b && da + db < 2;
        if round(nb.n, nb.w, n, w) || round(nb.n, nb.e, n, e) || round(nb.s, nb.w, s, w) || round(nb.s, nb.e, s, e) {
            return false;
        }
        let notch = |a: bool, b: bool, corner: bool, da: i32, db: i32| a && b && !corner && da < 0 && db < 0;
        !(notch(nb.n, nb.w, nb.nw, n, w) || notch(nb.n, nb.e, nb.ne, n, e) || notch(nb.s, nb.w, nb.sw, s, w) || notch(nb.s, nb.e, nb.se, s, e))
    }

    /// In the patch, with a pixel beside it that isn't.
    fn at_edge(&self, x: i32, y: i32) -> bool {
        !self.has(x, y - 1) || !self.has(x - 1, y) || !self.has(x + 1, y) || !self.has(x, y + 1)
    }
}

struct Soil {
    base: u32,
    furrow: u32,
    ridge: u32,
    edge: u32,
}
const SOIL: Soil = Soil { base: 0x8b6a4a, furrow: 0x6f5238, ridge: 0xa07f5c, edge: 0x5a412c };

fn soil(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let nb = o.near;
    let c = tile("soil", nb.bits(), |x, y| {
        let edge = (y == 0 && !nb.n) || (y == T - 1 && !nb.s) || (x == 0 && !nb.w) || (x == T - 1 && !nb.e);
        Some(match y % 4 {
            _ if edge => SOIL.edge,
            2 => SOIL.ridge,
            3 => SOIL.furrow,
            _ => SOIL.base,
        })
    });
    r.blit(&c, ox, oy);
}

fn path(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let b = o.kind();
    let c = tile("path", o.near.bits() | (b as u32) << 8, |x, y| {
        let m = Patch::rough(o.near, 31 + b);
        if !m.has(x, y) {
            return None;
        }
        if m.at_edge(x, y) {
            return Some(0xa38d64);
        }
        // a flat stepping stone, set a little differently on each tile
        let (ix, iy) = (x - 3 - (b as i32 % 2) * 3, y - 4 - (b as i32 >> 1) * 3);
        let side = ix == 0 || ix == 7;
        if (0..8).contains(&ix) && (0..6).contains(&iy) && !(side && (iy == 0 || iy == 5)) {
            return Some(if iy == 5 || (ix == 7 && iy > 0) || (iy == 4 && side) {
                0x9d9584
            } else if iy == 0 || ix == 0 {
                0xe2ddd0
            } else {
                0xc9c2b0
            });
        }
        Some(match hash(x as i64, y as i64, 77 + b) {
            h if h < 0.12 => 0xc2b089,
            h if h < 0.22 => 0xe7dcbf,
            _ => 0xd8c9a3,
        })
    });
    r.blit(&c, ox, oy);
}

fn cobble(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let b = o.kind();
    let c = tile("cobble", o.near.bits() | (b as u32) << 8, |x, y| {
        let m = Patch::plain(o.near);
        if !m.has(x, y) {
            return None;
        }
        if m.at_edge(x, y) {
            return Some(0x8d8579);
        }
        // offset rows of 3x3 stones with a shadow line under each, like the town square
        let row = y / 4;
        let xx = (x - (row % 2) * 2 + 16) % 16;
        Some(if xx % 4 == 3 {
            0xb9b2a2
        } else if y % 4 == 3 {
            0xa39b8a
        } else {
            match hash((xx / 4) as i64 + b * 5, row as i64, 3) {
                h if h < 0.33 => 0xd3cdbd,
                h if h < 0.66 => 0xc9c2b0,
                _ => 0xddd7c8,
            }
        })
    });
    r.blit(&c, ox, oy);
}

struct Water {
    deep: u32,
    mid: u32,
    lt: u32,
    hi: u32,
}
const WATER: Water = Water { deep: 0x3f7fa6, mid: 0x5b9fc6, lt: 0x8cc7e6, hi: 0xd4f0fb };

fn water(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let m = Patch { near: o.near, inset: (4, 1, 2, 2), rough: None };
    let c = tile("water", o.near.bits(), |x, y| {
        if m.has(x, y) {
            // the bank's shadow on the water
            let shade = !m.has(x, y - 1) || !m.has(x, y - 2) || !m.has(x - 1, y);
            let light = !m.has(x, y + 1) || !m.has(x + 1, y);
            return Some(if shade { WATER.deep } else if light { WATER.lt } else { WATER.mid });
        }
        // the bank: an earth face above the water (we see the far bank's side), ink elsewhere
        if m.has(x, y + 1) {
            return Some(SOIL.furrow);
        }
        if m.has(x, y + 2) {
            return Some(SOIL.base);
        }
        let beside = [(0, 3), (0, -1), (-1, 0), (1, 0), (-1, 1), (1, 1), (-1, -1), (1, -1)];
        beside.iter().any(|(dx, dy)| m.has(x + dx, y + dy)).then_some(OUTLINE.0 >> 8)
    });
    r.blit(&c, ox, oy);
    let s = o.seed;
    // a lily pad on some tiles
    if s > 0.62 {
        let (x, y) = (4 + (s * 37.0) as i32 % 6, 7 + (s * 53.0) as i32 % 4);
        if m.has(x - 1, y) && m.has(x + 4, y + 2) {
            let (x, y) = (ox + x, oy + y);
            px(r, x, y, 4, 2, 0x7fb04f);
            px(r, x + 1, y - 1, 2, 1, 0x7fb04f);
            px(r, x + 2, y, 1, 1, WATER.mid);
            px(r, x, y + 1, 4, 1, 0x5f8f3e);
            if s > 0.85 {
                px(r, x + 1, y - 1, 1, 1, 0xf29ac2);
            }
        }
    }
    // shimmer: a couple of short glints that come and go
    for i in 0..2 {
        let ph = o.t * 0.6 + s * 7.0 + i as f64 * 0.5;
        let k = ph - ph.floor();
        if k > 0.55 {
            continue;
        }
        let at = |salt: i64, room: f64| (hash(ph.floor() as i64, i, salt + (s * 97.0) as i64) * room) as i32;
        let (x, y) = (3 + at(11, 9.0), 5 + at(23, 8.0));
        if m.has(x - 1, y) && m.has(x + 3, y) && m.has(x, y - 2) {
            let (x, w) = if k < 0.12 || k > 0.43 { (x + 1, 1) } else { (x, 3) };
            px(r, ox + x, oy + y, w, 1, if i == 1 { WATER.hi } else { WATER.lt });
        }
    }
}

/// Each flower's petals, its lower petal and its middle.
const FLOWERS: [(&str, [u32; 3]); 6] = [
    ("pink", [0xf29ac2, 0xd9739f, 0xf2c14e]),
    ("white", [0xffffff, 0xd9d0bd, 0xf2c14e]),
    ("purple", [0xb48ad6, 0x8a6cb5, 0xf2c14e]),
    ("yellow", [0xf2c14e, 0xc9962e, 0xa0602c]),
    ("blue", [0x7fa7e8, 0x5f84c4, 0xfbf6e6]),
    ("red", [0xe0665c, 0xa83e3a, 0xf2c14e]),
];
const MIXED: usize = FLOWERS.len();
/// A pixel and the four around it.
const PLUS: [(i32, i32); 5] = [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)];

fn flowers(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let v = match o.variant {
        Some("mixed") => MIXED,
        v => FLOWERS.iter().position(|(name, _)| Some(*name) == v).unwrap_or(0),
    };
    let b = o.kind();
    let c = kept("flowers", o.near.bits() | (b as u32) << 8 | (v as u32) << 10, || {
        let m = Patch::rough(o.near, 51 + b);
        let mut c = tile_of(&m, |x, y| match hash(x as i64, y as i64, 61 + b) {
            _ if !m.has(x, y + 1) => 0x466e2c,
            h if h < 0.25 => 0x4f7a34,
            h if h < 0.4 => 0x6f9e45,
            _ => 0x5f8f3e,
        });
        // flowers on a jittered 3x3 grid: a plus of petals, a centre, a darker lower petal
        for j in 0..3 {
            for i in 0..3 {
                let jitter = |salt| (hash(i, j, salt + b) * 2.0) as i32;
                let (x, y) = (2 + i as i32 * 5 + jitter(70) + j as i32 % 2, 2 + j as i32 * 5 + jitter(80));
                if !m.has(x, y) || !(1..T - 1).contains(&x) || !(1..T - 1).contains(&y) {
                    continue;
                }
                let kind = if v == MIXED { (hash(i + b * 3, j, 90) * MIXED as f64) as usize } else { v };
                let [petal, lower, middle] = FLOWERS[kind].1;
                px(&mut c, x, y - 1, 1, 1, petal);
                px(&mut c, x - 1, y, 3, 1, petal);
                px(&mut c, x, y + 1, 1, 1, lower);
                px(&mut c, x, y, 1, 1, middle);
                if m.has(x, y + 2) {
                    px(&mut c, x, y + 2, 1, 1, 0x466e2c);
                }
            }
        }
        c
    });
    r.blit(&c, ox, oy);
}

/// A tile's patch, filled in.
fn tile_of(m: &Patch, colour: impl Fn(i32, i32) -> u32) -> Raster {
    let mut c = Raster::new(T, T);
    for y in 0..T {
        for x in 0..T {
            if m.has(x, y) {
                px(&mut c, x, y, 1, 1, colour(x, y));
            }
        }
    }
    c
}

fn clover(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    const LEAF: u32 = 0x4f7a34;
    const BLOOM: u32 = 0xfbf6e6;
    let b = o.kind();
    let c = kept("clover", o.near.bits() | (b as u32) << 8, || {
        let m = Patch::rough(o.near, 41 + b);
        let mut c = tile_of(&m, |x, y| match hash(x as i64, y as i64, 43 + b) {
            h if h < 0.2 || !m.has(x, y + 1) || !m.has(x - 1, y) => 0x6b9443,
            h if h < 0.32 => 0x89b158,
            _ => 0x7aa44d,
        });
        // trefoils: three leaves round a stem pixel
        for (i, (x, y)) in [(3, 3), (10, 2), (7, 6), (13, 6), (3, 9), (10, 10), (6, 13), (13, 13)].into_iter().enumerate() {
            let x = x + (hash(i as i64, b, 47) * 2.0) as i32;
            if PLUS.iter().all(|(dx, dy)| m.has(x + dx, y + dy)) {
                px(&mut c, x - 1, y, 1, 1, 0x6f9e45);
                px(&mut c, x, y - 1, 1, 1, 0xa3d977);
                px(&mut c, x, y, 2, 1, LEAF);
                px(&mut c, x, y + 1, 1, 1, LEAF);
            }
        }
        // a clover bloom or two
        let blooms: &[(i32, i32)] = if b % 2 == 1 { &[(7, 4)] } else { &[(4, 7), (11, 12)] };
        for &(x, y) in blooms {
            if [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2)].iter().all(|(dx, dy)| m.has(x + dx, y + dy)) {
                px(&mut c, x, y, 2, 2, BLOOM);
                px(&mut c, x + 1, y, 1, 1, 0xf29ac2);
                px(&mut c, x, y + 2, 1, 1, LEAF);
            }
        }
        c
    });
    r.blit(&c, ox, oy);
}

// Objects -----------------------------------------------------------------------------------------

fn bush(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    const DOTS: [(usize, usize); 7] = [(2, 2), (6, 1), (8, 4), (4, 4), (6, 6), (1, 5), (8, 2)];
    let leaves = || foliage(10, 7, &[(5.0, 2.7, 2.7), (2.6, 4.2, 2.5), (7.4, 4.2, 2.5), (3.7, 5.3, 2.4), (6.5, 5.4, 2.4)], &[]);
    let dotted = || inked(&accent(leaves(), &DOTS));
    let c = match o.variant {
        Some("berry") => grown("bush-berry", dotted, &[('x', 0xc0533f)], o.flip()),
        Some("flowering") => grown("bush-flowering", dotted, &[('x', 0xfbd6e3)], o.flip()),
        _ => grown("bush", || inked(&leaves()), &[], o.flip()),
    };
    shadow(r, ox + 2, oy + 15, 12);
    stand(r, &c, ox + 8, oy + 14);
}

const TRUNK: &[&str] = &[
    ".oddddo.",
    ".oddddo.",
    ".owmmdo.",
    ".owmmdo.",
    ".owmmdo.",
    ".owmmdo.",
    ".owmmdo.",
    ".owmmdo.",
    ".owmmdo.",
    "owwmmddo",
    "oooooooo",
];
const BARK: [(char, u32); 3] = [('w', 0xa0703f), ('m', 0x8a5f3c), ('d', 0x6b4a2b)];

fn crown(dots: &[(usize, usize)]) -> Vec<String> {
    let clumps = [(7.0, 3.4, 3.4), (3.8, 5.6, 3.0), (10.2, 5.6, 3.0), (7.0, 7.6, 3.6), (2.9, 9.4, 2.8), (11.1, 9.4, 2.8), (5.0, 11.6, 3.1), (9.4, 11.8, 3.1)];
    inked(&accent(foliage(14, 15, &clumps, &[]), dots))
}

/// Stacked tiers, listed bottom first: each upper one's skirt hangs over the one below.
fn pine() -> Vec<String> {
    const TIERS: [(i32, i32, f64); 4] = [(13, 21, 7.0), (8, 15, 5.6), (4, 10, 4.2), (0, 5, 2.6)];
    let half = |y: i32, (top, bottom, w): (i32, i32, f64)| 0.6 + (w - 0.6) * (y - top) as f64 / (bottom - top) as f64;
    let own = |x: i32, y: i32| TIERS.iter().rposition(|&t| y >= t.0 && y <= t.1 && (x as f64 + 0.5 - 7.0).abs() <= half(y, t));
    let leaf = |x: i32, y: i32| {
        let Some(k) = own(x, y) else { return '.' };
        let nx = (x as f64 + 0.5 - 7.0) / half(y, TIERS[k]);
        match own(x, y - 1) {
            Some(over) if over > k => 'k',
            _ if y == TIERS[k].1 => 'g',
            _ if nx < -0.3 => 'H',
            _ if nx > 0.4 => 'g',
            _ => 'G',
        }
    };
    let rows: Vec<String> = (0..22).map(|y| (0..14).map(|x| leaf(x, y)).collect()).collect();
    let mut rows = inked(&rows);
    rows.extend(owned(&["......owdo......", "......owdo......", ".....owmddo.....", ".....oooooo....."]));
    rows
}

struct Tree {
    crown: &'static str,
    /// half grown
    young: &'static str,
    pal: &'static Pal,
    dots: &'static [(usize, usize)],
}
const OAK: Tree = Tree { crown: "oak", young: "young-oak", pal: &[], dots: &[] };
const FRUIT: Tree = Tree { crown: "fruit", young: "young-fruit", pal: &[('x', 0xe0665c)], dots: &[(4, 5), (9, 3), (11, 7), (6, 9), (3, 11), (10, 12), (7, 13)] };
const BLOSSOM: Tree = Tree {
    crown: "blossom",
    young: "young-blossom",
    pal: &[('H', 0xfde4ee), ('G', 0xf6b8cf), ('g', 0xee8fa3), ('k', 0xd97a98)],
    dots: &[(5, 3), (10, 5), (3, 8), (8, 8), (11, 11), (5, 12)],
};
const PINE: Tree = Tree { crown: "pine", young: "young-pine", pal: &[('H', 0x6fa04a), ('G', 0x4f8a3e), ('g', 0x3d6b34), ('k', 0x2f5229)], dots: &[] };

fn tree_kind(variant: Option<&str>) -> Tree {
    match variant {
        Some("pine") => PINE,
        Some("blossom") => BLOSSOM,
        Some("fruit") => FRUIT,
        _ => OAK,
    }
}

fn tree(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let kind = tree_kind(o.variant);
    let f = o.flip();
    shadow(r, ox + 1, oy + 15, 14);
    if o.variant == Some("pine") {
        let c = grown(kind.crown, pine, &[kind.pal, &BARK].concat(), f);
        r.blit(&c, ox, oy + 15 - c.h);
        return;
    }
    let trunk = spr("trunk", TRUNK, &BARK, false);
    r.blit(&trunk, ox + 4, oy + 15 - trunk.h);
    let c = grown(kind.crown, || crown(kind.dots), kind.pal, f);
    let cy = oy + 15 - trunk.h + 4 - c.h;
    r.blit(&c, ox, cy);
    // now and then a petal or a leaf drifts down
    let k = (o.t * 0.22 + o.seed) % 1.0;
    if k < 0.6 {
        let k = k / 0.6;
        let (from, drift) = if f { (12, -5.0) } else { (3, 5.0) };
        let hex = if o.variant == Some("blossom") { 0xf6b8cf } else { 0x7fb04f };
        px(r, ox + from + round((k * 9.0).sin() * 2.0 + k * drift), cy + 12 + round(k * 10.0), 1, 1, hex);
    }
}

const ROCK_SMALL: &[&str] = &[
    "...oooo...",
    "..oSSssoo.",
    ".oSssssszo",
    "oSssssszzo",
    "ozsszzzzZo",
    ".oZZZZZZo.",
    "..oooooo..",
];
const ROCK_MOSSY: &[&str] = &[
    ".....ooooo....",
    "...ooHGGGHoo..",
    "..oHGGsGGGsGo.",
    ".oSsGssssGsszo",
    "oSsssssszzzzzo",
    "oSssssszzzzgZo",
    "ozzsszzzzZgGZo",
    ".oZZZZZZZZZZo.",
    "..oooooooooo..",
];

fn rock(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let c = match o.variant {
        Some("mossy") => spr("rock-mossy", ROCK_MOSSY, &[], o.flip()),
        _ => spr("rock", ROCK_SMALL, &[], o.flip()),
    };
    shadow(r, ox + 8 - c.w / 2, oy + 15, c.w);
    stand(r, &c, ox + 8, oy + 14);
}

const MUSHROOM_BIG: &[&str] = &[
    "..ooooo..",
    ".oAxAaao.",
    "oAAAaaxao",
    "oaxaaaabo",
    "ooooooooo",
    "..occCo..",
    "..occCo..",
    "..ooooo..",
];
const MUSHROOM_SMALL: &[&str] = &[
    ".ooo.",
    "oAxao",
    "oaabo",
    "ooooo",
    ".oco.",
    ".ooo.",
];

fn mushrooms(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let f = o.flip();
    let ([big, small], pal) = match o.variant {
        Some("brown") => (["mushroom-brown", "mushroom-brown-small"], [('A', 0xe3ab70), ('a', 0xb5733a), ('b', 0x8a5228), ('x', 0xf6f1e4)]),
        _ => (["mushroom-red", "mushroom-red-small"], [('A', 0xf08a80), ('a', 0xe0665c), ('b', 0xa83e3a), ('x', 0xffffff)]),
    };
    let (big, small) = (spr(big, MUSHROOM_BIG, &pal, f), spr(small, MUSHROOM_SMALL, &pal, f));
    shadow(r, ox + 2, oy + 15, 12);
    stand(r, &big, ox + if f { 10 } else { 6 }, oy + 14);
    stand(r, &small, ox + if f { 3 } else { 13 }, oy + 14);
}

/// A post on every tile, with rails to the fence tiles beside it.
fn fence(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    const LIGHT: u32 = 0xf5b062;
    const MID: u32 = 0xc27439;
    const DARK: u32 = 0xa05a2c;
    const TUFT: [u32; 3] = [0x81b852, 0x5f9a44, 0x357236];
    let foot = oy + 14;
    for (on, x) in [(o.near.w, ox), (o.near.e, ox + 10)] {
        if on {
            ink(r, x, oy + 3, 6, 5);
            px(r, x, oy + 4, 6, 1, LIGHT);
            px(r, x, oy + 5, 6, 2, MID);
            ink(r, x, oy + 9, 6, 4);
            px(r, x, oy + 10, 6, 1, LIGHT);
            px(r, x, oy + 11, 6, 1, DARK);
        }
    }
    if o.near.s {
        // a rail running toward the viewer, down to the next post
        ink(r, ox + 6, oy + 6, 4, 16);
        px(r, ox + 7, oy + 6, 1, 16, LIGHT);
        px(r, ox + 8, oy + 6, 1, 16, MID);
    }
    // the post
    ink(r, ox + 5, oy, 6, 15);
    px(r, ox + 6, oy + 1, 4, 13, MID);
    px(r, ox + 6, oy + 1, 1, 13, DARK);
    px(r, ox + 9, oy + 1, 1, 13, DARK);
    px(r, ox + 6, oy + 1, 4, 1, LIGHT);
    px(r, ox + 7, oy + 2, 2, 1, LIGHT);
    px(r, ox + 7, oy + 5, 1, 3, LIGHT);
    // grass tufts at its foot
    px(r, ox + 4, foot - 1, 1, 2, TUFT[1]);
    px(r, ox + 3, foot, 1, 1, TUFT[0]);
    px(r, ox + 11, foot - 1, 1, 2, TUFT[0]);
    px(r, ox + 12, foot, 1, 1, TUFT[2]);
    px(r, ox + 6, foot, 1, 1, TUFT[0]);
    px(r, ox + 9, foot, 1, 1, TUFT[1]);
}

static LANTERN: LazyLock<Raster> = LazyLock::new(|| picture(include_bytes!("../../../../ui/art/lantern_post.png")));

fn lantern(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let (x, y) = (ox - 1, oy + 16 - LANTERN.h);
    r.blit(&LANTERN, x, y);
    // the flame flickers: a pixel brightens or dims now and then
    let f = (o.t * 9.0 + o.seed * 30.0).sin() + (o.t * 23.7).sin();
    if f > 1.1 {
        px(r, x + 18, y + 16, 1, 1, 0xfffbe6);
    } else if f < -1.2 {
        px(r, x + 18, y + 17, 1, 1, 0xf2b84e);
    }
}

const BENCH: &[&str] = &[
    ".oooooooooooooooooooooooooo.",
    ".oWwwwwwwwwwwwwwwwwwwwwwwmo.",
    ".ommmmmmmmmmmmmmmmmmmmmmmdo.",
    ".oooooooooooooooooooooooooo.",
    "..odo..................odo..",
    "oooooooooooooooooooooooooooo",
    "oWwwwwwwwwwwwwwwwwwwwwwwwwwo",
    "owwwwwwwwwwwwwwwwwwwwwwwwwmo",
    "oddddddddddddddddddddddddddo",
    "owwwwwwwwwwwwwwwwwwwwwwwwwmo",
    "ommmmmmmmmmmmmmmmmmmmmmmmmdo",
    "oooooooooooooooooooooooooooo",
    ".odo....................odo.",
    ".odo....................odo.",
    ".ooo....................ooo.",
];

fn bench(r: &mut Raster, ox: i32, oy: i32, _: &Opts) {
    shadow(r, ox + 2, oy + 15, 28);
    stand(r, &spr("bench", BENCH, &[], false), ox + 16, oy + 14);
}

const SIGN: &[&str] = &[
    ".oooooooooooo.",
    "oWWwwwwwwwwwmo",
    "owzwwwwwwwwzmo",
    "owwwwwwwwwwwmo",
    "owwwwwwwwwwwmo",
    "ommmmmmmmmmmdo",
    ".oooooooooooo.",
    ".....omdo.....",
    ".....omdo.....",
    ".....omdo.....",
    ".....omdo.....",
    ".....omdo.....",
    ".....oooo.....",
];

fn sign(r: &mut Raster, ox: i32, oy: i32, _: &Opts) {
    shadow(r, ox + 5, oy + 15, 6);
    stand(r, &spr("sign", SIGN, &[], false), ox + 8, oy + 14);
}

const BIRDHOUSE: &[&str] = &[
    ".....oo.....",
    "....oAro....",
    "...oAArRo...",
    "..oAArrrRo..",
    ".oAArrrrrRo.",
    "oooooooooooo",
    ".oWwwwwwwmo.",
    ".owwwoowwmo.",
    ".owwwoowwmo.",
    ".owwwwdddmo.",
    ".ommmmmmmdo.",
    ".oooooooooo.",
    "....owmo....",
    "....owmo....",
    "....owmo....",
    "....owmo....",
    "....owmo....",
    "....owmo....",
    "....owmo....",
    "....owmo....",
    "....owmo....",
    "...oowmoo...",
    "...oooooo...",
];

fn birdhouse(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    shadow(r, ox + 5, oy + 15, 6);
    stand(r, &spr("birdhouse", BIRDHOUSE, &[], false), ox + 8, oy + 14);
    // now and then a bird peeks out
    if (o.t * 0.7 + o.seed * 20.0).sin() > 0.7 {
        px(r, ox + 7, oy - 1, 2, 2, 0x7fa7e8);
        ink(r, ox + 7, oy - 1, 1, 1);
    }
}

const SCARECROW: &[&str] = &[
    ".....oooooo.....",
    ".....oVyyYo.....",
    ".....oyyyYo.....",
    "....orrrrrRo....",
    "..oVyyyyyyyyYo..",
    "..oooooooooooo..",
    "....occcccCo....",
    "....ococcoCo....",
    "....opcccpCo....",
    "....oooooooo....",
    "ooooobbbbbbBoooo",
    "Vybbbbbbbbbbbbyo",
    "oyBbbbBbbbbbBBYo",
    "ooooobbbybbBoooo",
    "....obbbbbbBo...",
    "....oBBBBBBBo...",
    "....oooooooo....",
    ".......owmo.....",
    ".......owmo.....",
    ".......owmo.....",
    ".......owmo.....",
    ".......owmo.....",
    "......oowmoo....",
    "......oooooo....",
];

fn scarecrow(r: &mut Raster, ox: i32, oy: i32, _: &Opts) {
    shadow(r, ox + 4, oy + 15, 8);
    stand(r, &spr("scarecrow", SCARECROW, &[], false), ox + 8, oy + 14);
}

const HIVE: &[&str] = &[
    "....oooo....",
    "...oVyyYo...",
    "..oVyyyyYo..",
    "..oYYYYYYo..",
    ".oVyyyyyyYo.",
    ".oYYYYYYYYo.",
    "oVyyyyyyyyYo",
    "oVyyyooyyyYo",
    "oYYYYooYYYYo",
    "oooooooooooo",
    ".oWwwwwwwmo.",
    ".oooooooooo.",
    "..odo..odo..",
    "..ooo..ooo..",
];

fn beehive(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    shadow(r, ox + 3, oy + 15, 10);
    stand(r, &spr("hive", HIVE, &[], false), ox + 8, oy + 14);
    // two bees drifting in loops around it
    for i in 0..2 {
        let n = i as f64;
        let a = o.t * (1.1 + n * 0.4) + o.seed * 10.0 + n * 2.5;
        let x = round((ox + 8) as f64 + a.cos() * (7.0 + n) + (a * 2.3).sin() * 1.5);
        let y = round((oy + 1 - i * 2) as f64 + (a * 1.7).sin() * 3.0);
        px(r, x, y, 2, 1, 0xf2c14e);
        ink(r, x + (a.cos() > 0.0) as i32, y, 1, 1);
        if (o.t * 30.0 + n).sin() > 0.0 {
            px(r, x, y - 1, 1, 1, 0xffffff);
        }
    }
}

/// Two posts and an arched top under a leafy climbing rose.
fn rose_arch() -> Vec<String> {
    let wood = |x: i32, y: i32| {
        let d = (x as f64 + 0.5 - 9.0).hypot(y as f64 + 0.5 - 9.0);
        match x {
            1 | 14 if y >= 9 => 'w',
            2 | 15 if y >= 9 => 'm',
            3 | 16 if y >= 9 => 'd',
            _ if y < 9 && (6.0..7.2).contains(&d) => 'd',
            _ if y < 9 && (7.2..8.6).contains(&d) => 'm',
            _ => '.',
        }
    };
    let base: Vec<String> = (0..28).map(|y| (0..18).map(|x| wood(x, y)).collect()).collect();
    let mut clumps = Vec::new();
    for a in 0..=12 {
        let th = PI + (a as f64 / 12.0) * PI;
        clumps.push((9.0 + th.cos() * 7.2, 9.0 + th.sin() * 7.2 + if a % 2 == 1 { 0.6 } else { 0.0 }, 2.5));
    }
    for (y, size) in [(12.0, 2.3), (15.5, 2.2), (19.0, 2.1), (23.0, 1.8)] {
        let odd = y != 12.0;
        clumps.push((2.4 + if odd { 0.4 } else { 0.0 }, y, size));
        clumps.push((15.6 - if odd { 0.3 } else { 0.0 }, y + 1.5, size));
    }
    let mut rows = foliage(18, 28, &clumps, &base);
    // roses: a 2x2 bloom with a light petal
    for (x, y) in [(3, 4), (8, 1), (13, 3), (1, 11), (15, 14), (2, 18), (14, 21)] {
        rows[y].replace_range(x..x + 2, "Ar");
        rows[y + 1].replace_range(x..x + 2, "rR");
    }
    inked(&rows)
}

fn arch(r: &mut Raster, ox: i32, oy: i32, _: &Opts) {
    shadow(r, ox - 1, oy + 15, 6);
    shadow(r, ox + 12, oy + 15, 6);
    stand(r, &grown("arch", rose_arch, &[], false), ox + 8, oy + 15);
}

/// Plank walls, a door, a window with a flower box, a roof in a flavour.
fn shed(r: &mut Raster, x: i32, y: i32, o: &Opts) {
    let f = flavour(o.variant.unwrap_or(FLAVOURS[0].name));
    let (hi, dark) = (f.body.shade(0.3), f.shade.shade(-0.25));
    shadow(r, x + 2, y + 32, 28);
    // walls
    ink(r, x + 3, y + 14, 26, 18);
    px(r, x + 4, y + 14, 24, 17, 0xd39556);
    for row in 0..6 {
        px(r, x + 4, y + 16 + row * 3, 24, 1, 0xb5733a);
    }
    px(r, x + 4, y + 30, 24, 1, 0x8a5228);
    // door
    ink(r, x + 7, y + 19, 9, 13);
    px(r, x + 8, y + 20, 7, 11, 0x8a5228);
    px(r, x + 8, y + 20, 7, 1, 0xb5733a);
    px(r, x + 11, y + 20, 1, 11, 0x6b4a2b);
    px(r, x + 13, y + 25, 1, 1, 0xf2c14e);
    // stone step
    ink(r, x + 6, y + 31, 11, 2);
    px(r, x + 7, y + 31, 9, 1, 0xb3b1ab);
    // window with a cross frame and a shine
    ink(r, x + 18, y + 18, 8, 7);
    px(r, x + 19, y + 19, 6, 5, 0x9fd3f2);
    ink(r, x + 21, y + 19, 1, 5);
    ink(r, x + 19, y + 21, 6, 1);
    px(r, x + 19, y + 19, 1, 1, 0xffffff);
    px(r, x + 22, y + 22, 1, 1, 0xd4f0fb);
    // flower box
    ink(r, x + 17, y + 25, 10, 3);
    px(r, x + 18, y + 26, 8, 1, 0xb5733a);
    for i in 0..4 {
        px(r, x + 18 + i * 2, y + 24, 1, 1, if i % 2 == 1 { 0xf2c14e } else { 0xf29ac2 });
        px(r, x + 19 + i * 2, y + 24, 1, 1, 0x5f8f3e);
    }
    // roof: a shingled slab overhanging the walls, narrowing to the ridge
    let top = y - 3;
    for row in 0..18 {
        let inset = (3 - row / 2).max(0);
        let (left, w) = (x + inset, 32 - inset * 2);
        ink(r, left, top + row, w, 1);
        let c = match row {
            0 | 17 => continue,
            1 => hi,
            16 => dark,
            _ if row % 4 == 0 => f.shade,
            _ => f.body,
        };
        r.fill(left + 1, top + row, w - 2, 1, c);
        if row % 4 == 2 {
            for i in 0..6 {
                let nudge = if row % 8 == 2 { 0 } else { 2 };
                r.fill(left + 3 + (i * 5 + nudge) % (w - 4), top + row, 1, 2, f.shade);
            }
        }
    }
    r.fill(x + 6, top + 2, 6, 1, hi);
    // chimney
    ink(r, x + 22, top - 3, 5, 6);
    px(r, x + 23, top - 2, 3, 4, 0xb3b1ab);
    px(r, x + 23, top - 2, 3, 1, 0xddd7c8);
}

const PUMPKIN: &[&str] = &[
    "......dGG.....",
    "......dGgG....",
    "..uunnNnnnNn..",
    ".uunnnNnnnnNn.",
    "uunnnNnnnnnNnN",
    "unnnnNnnnnnNnN",
    "unnnnNnnnnnNNN",
    "nnnnnNnnnnnNNN",
    ".NnnnNNnnnNNN.",
    "..NNNNNNNNNN..",
];

fn pumpkin(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    shadow(r, ox + 1, oy + 15, 14);
    stand(r, &grown("pumpkin", || inked(PUMPKIN), &[], o.flip()), ox + 8, oy + 14);
}

const WELL: &[&str] = &[
    "......oooo......",
    "....ooWWwmoo....",
    "..ooWWwwwwmmoo..",
    ".oWWwwwwwwwwmmo.",
    "oddddddddddddddo",
    "oooooooooooooooo",
    "..owo...o...owo.",
    "..owo...o...owo.",
    "..owo..oooo.owo.",
    "..owo..owmo.owo.",
    "..owo..oddo.owo.",
    "..owo..oooo.owo.",
    ".oooooooooooooo.",
    "oSSSSSSSSSSSSSSo",
    "oSsollllllllosSo",
    "ozsSSSSSSSSSSszo",
    "oooooooooooooooo",
    "osSSzsSSzsSSzszo",
    "ozzzzzzzzzzzzzZo",
    "oSszsSSzsSszsSzo",
    "ozzzzzzzzzzzzzZo",
    ".oZZZZZZZZZZZZo.",
    "..oooooooooooo..",
];

fn well(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    shadow(r, ox + 1, oy + 16, 14);
    let c = spr("well", WELL, &[], false);
    let y = oy + 16 - c.h;
    r.blit(&c, ox, y);
    // the water glints
    let k = ((o.t * 2.0 + o.seed * 7.0) % 9.0) as i32;
    if k < 4 {
        px(r, ox + 5 + k * 2, y + 14, 2, 1, 0x9fd3f2);
    }
}

const FIRE_STONES: &[&str] = &[
    "...ooo.ooo....",
    "..oSsoosSso...",
    ".oSzo.....oso.",
    "osszo.....ozzo",
    "oSzo.......oso",
    ".oso.....oSzo.",
    "..oosSsosszoo.",
    "....ooooooo...",
];
const FLAMES: [&[&str]; 3] = [
    &["...o....", "..oyo...", "..oyyo.o", ".oyVyooy", ".onVVyyo", "onyVVyno", "onnyynno", ".oNnnNo."],
    &["....o...", "...oyo..", "o..oyyo.", "yo.oyVyo", "oyyVVyno", "onyVVyno", "onnyynno", ".oNnnNo."],
    &["..o.....", ".oyo..o.", ".oyyooyo", ".oyVyyyo", "onyVVyo.", "onyVVyno", "onnyynno", ".oNnnNo."],
];

fn campfire(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    shadow(r, ox + 1, oy + 15, 14);
    let stones = spr("fire-stones", FIRE_STONES, &[], false);
    let (x, y) = (ox + 1, oy + 15 - stones.h);
    r.blit(&stones, x, y);
    // crossed logs
    ink(r, x + 3, y + 3, 8, 3);
    px(r, x + 4, y + 4, 6, 1, 0x8a5228);
    ink(r, x + 4, y + 2, 2, 4);
    ink(r, x + 8, y + 2, 2, 4);
    px(r, x + 5, y + 3, 1, 1, 0xb5733a);
    px(r, x + 8, y + 3, 1, 1, 0xb5733a);
    let i = (o.t * 7.0 + o.seed * 3.0) as usize % 3;
    r.blit(&spr(["flame-a", "flame-b", "flame-c"][i], FLAMES[i], &[], false), x + 3, y - 4);
    // a spark rising
    let k = (o.t * 0.9 + o.seed) % 1.0;
    if k < 0.7 {
        px(r, x + 6 + round((k * 8.0).sin() * 2.0), y - 5 - round(k * 9.0), 1, 1, if k < 0.35 { 0xf6d77a } else { 0xf08a3c });
    }
}

fn windchime(r: &mut Raster, ox: i32, oy: i32, o: &Opts) {
    let top = oy - 7;
    shadow(r, ox + 3, oy + 15, 6);
    // a wooden post with an arm and a brace, like the lantern post
    ink(r, ox + 3, top, 4, 22);
    px(r, ox + 4, top + 1, 1, 20, 0xd39556);
    px(r, ox + 5, top + 1, 1, 20, 0xb5733a);
    ink(r, ox + 6, top, 8, 3);
    px(r, ox + 6, top + 1, 7, 1, 0xd39556);
    ink(r, ox + 7, top + 3, 2, 1);
    ink(r, ox + 7, top + 4, 1, 1);
    px(r, ox + 7, top + 3, 1, 1, 0xb5733a);
    // string, a little wooden top, and tubes that swing a pixel apart
    ink(r, ox + 11, top + 3, 1, 2);
    let x = ox + 11 + ((o.t * 1.6 + o.seed * 20.0).sin() > 0.5) as i32;
    ink(r, x - 3, top + 5, 7, 2);
    px(r, x - 2, top + 5, 5, 1, 0xb5733a);
    for (i, len) in [7, 9, 8, 6].into_iter().enumerate() {
        let apart = i > 1 && (o.t * 2.3 + i as f64).sin() > 0.7;
        let tx = x - 3 + i as i32 * 2 + apart as i32;
        px(r, tx, top + 7, 1, len, if i % 2 == 1 { 0xb3b1ab } else { 0xddd7c8 });
        px(r, tx, top + 7 + len, 1, 1, 0x8d8b86);
    }
    // the clapper and its wind-catcher
    ink(r, x, top + 7, 1, 10);
    ink(r, x - 1, top + 17, 3, 3);
    px(r, x, top + 18, 1, 1, 0x7fa7e8);
}

// Construction ------------------------------------------------------------------------------------

const PLANKS: &[&str] = &[
    "oooooooo",
    "oWwwwwmo",
    "oooooooo",
    ".oooooooo",
    ".owwwwmdo",
    ".oooooooo",
];
const STONES: &[&str] = &[
    ".ooo.ooo.",
    "oSsoozsso",
    "oszooZzzo",
    ".ooooooo.",
];
const SAPLING: &[&str] = &[
    ".o.oo.",
    "oHoGGo",
    "oGgGgo",
    ".oggo.",
    "..od..",
    "..od..",
    "..oo..",
];

fn young_tree() -> Vec<String> {
    let mut rows = inked(&foliage(8, 7, &[(4.0, 3.0, 3.0), (2.4, 4.6, 2.3), (5.6, 4.6, 2.3)], &[]));
    rows.last_mut().expect("a crown").replace_range(3..7, "oddo");
    rows.extend(owned(&["...owdo...", "...owdo...", "...owdo...", "...oooo..."]));
    rows
}

/// Marked-out earth, then the finished tile laid over it in a rough diagonal sweep.
fn ground_going_down(r: &mut Raster, def: &Def, ox: i32, oy: i32, o: &Opts) {
    let dark = def.name == "water";
    let earth = tile("earth", o.near.bits() | (dark as u32) << 8, |x, y| {
        let m = Patch::plain(o.near);
        m.has(x, y).then(|| match hash(x as i64, y as i64, 101) {
            _ if m.at_edge(x, y) => SOIL.edge,
            h if h < 0.08 => SOIL.ridge,
            h if h < 0.16 || dark => SOIL.furrow,
            _ => SOIL.base,
        })
    });
    r.blit(&earth, ox, oy);
    let mut done = Raster::new(T, T);
    (def.art)(&mut done, 0, 0, o);
    let salt = 5 + (o.seed * 50.0) as i64;
    for cy in 0..4 {
        for cx in 0..4 {
            let at = (cx + cy) as f64 / 7.0 * 0.8 + hash(cx as i64, cy as i64, salt) * 0.2;
            if at < o.build {
                r.blit_part(&done, (cx * 4, cy * 4, 4, 4), ox + cx * 4, oy + cy * 4, 1.0);
            }
        }
    }
}

/// Things go up from the ground; plants grow.
fn object_going_up(r: &mut Raster, def: &Def, ox: i32, oy: i32, o: &Opts) {
    let b = o.build.max(0.0);
    if ["bush", "tree", "pumpkin", "mushrooms"].contains(&def.name) {
        // a sapling, then a young one, then (when finished) the full plant
        let c = if b < 0.4 {
            spr("sapling", SAPLING, &[], false)
        } else if def.name == "tree" {
            let kind = tree_kind(o.variant);
            grown(kind.young, young_tree, &[kind.pal, &BARK].concat(), false)
        } else {
            grown("tuft", || inked(&foliage(7, 4, &[(3.5, 2.2, 2.2), (1.9, 2.9, 1.7), (5.1, 2.9, 1.7)], &[])), &[], false)
        };
        shadow(r, ox + 8 - c.w / 2, oy + 15, c.w);
        stand(r, &c, ox + 8, oy + 14);
        return;
    }
    // the finished piece on a canvas of its own, its tile at (20, 48), shown from the bottom up
    let mut done = Raster::new(72, 96);
    (def.art)(&mut done, 20, 48, &Opts { t: 0.0, ..*o });
    let top = done.px.as_chunks::<4>().0.iter().position(|p| p[3] > 0).map_or(48, |i| i as i32 / done.w);
    let (right, floor) = (ox + def.size.0 * T, oy + def.size.1 * T);
    let bottom = 48 + def.size.1 * T + 1;
    let rows = (((bottom - top) as f64 * b).ceil() as i32).max(1);
    r.blit_part(&done, (0, bottom - rows, done.w, rows), ox - 20, floor + 1 - rows, 1.0);
    // a little pile of materials beside it, shrinking as it's used up
    let pile = match def.name {
        "rock" | "well" | "campfire" => spr("pile-stones", STONES, &[], false),
        _ => spr("pile-planks", PLANKS, &[], false),
    };
    let show = if b < 0.6 { pile.h } else { (pile.h + 1) / 2 };
    r.blit_part(&pile, (0, pile.h - show, pile.w, show), right - 4, floor - show, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::golden::Check;

    #[test]
    fn every_piece_matches_the_browser_version() {
        let mut check = Check::default();
        let mut defs = PIECES.iter();
        for line in include_str!("../../golden/pieces.txt").lines() {
            let p: Vec<&str> = line.split(' ').next().unwrap().split(':').collect();
            let n = |i: usize| p[i].parse::<f64>().unwrap();
            let variant = p.get(2).copied().filter(|v| !v.is_empty());
            match p[0] {
                "piece" => {
                    let on = |bit: u32| n(6) as u32 >> bit & 1 == 1;
                    let near = Near { n: on(0), s: on(1), w: on(2), e: on(3), nw: on(4), ne: on(5), sw: on(6), se: on(7) };
                    let o = Opts { variant, seed: n(3), t: n(4), build: n(5), near };
                    check.picture(line, 72, 96, |r| draw(r, p[1], 20, 48, &o));
                }
                "icon" => {
                    let mine = icon(p[1], variant).unwrap();
                    assert_eq!((mine.w, mine.h), (n(3) as i32, n(4) as i32), "{line}");
                    check.picture(line, mine.w, mine.h, |r| r.blit(&mine, 0, 0));
                }
                // what the catalogue says about it, in the same order
                _ => {
                    let d = defs.next().unwrap();
                    let (x, y) = text_anchor(d.name, 32, 48);
                    let layer = if d.ground { "ground" } else { "object" };
                    let mine = format!("def:{} {x} {y} {} {layer} {}x{} {} {} {} {}", d.name, d.cost, d.size.0, d.size.1, d.variants.join(","), d.text, d.above, d.desc);
                    assert_eq!(mine, line);
                }
            }
        }
        assert!(defs.next().is_none());
        check.done(7285);
    }
}
