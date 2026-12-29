//! Each mochi's land. A garden has no fixed shape: it's the desk corner plus whatever its session
//! chose to build there. Tiles are counted from the plot's desk corner; the desk is 0-2 across and
//! down. All the gardens stand in one world, with room between them.

use std::collections::{BTreeMap, BTreeSet};

use crate::art::pieces::def;
use crate::plot::{PLOT_H, PLOT_W, Piece, Plot, Spot, WORLD_COLS, WORLD_ROWS};
use crate::rng::Rng;

pub const SQUARE_W: i32 = 8;
pub const SQUARE_H: i32 = 5;
/// Tiles from the garden's edge a new piece may go.
pub const REACH: i32 = 2;

pub type Tile = (i32, i32);

/// What stands on a tile: pieces by their place in the plot's list.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Here {
    pub desk: bool,
    pub ground: Option<usize>,
    pub object: Option<usize>,
}

pub fn is_ground(kind: &str) -> bool {
    def(kind).is_some_and(|d| d.ground)
}

pub fn cost(kind: &str) -> i64 {
    def(kind).map_or(40, |d| d.cost)
}

/// The tiles a piece of this kind would cover at (x, y).
pub fn covers(kind: &str, x: i32, y: i32) -> impl Iterator<Item = Tile> {
    let (w, h) = def(kind).map_or((1, 1), |d| d.size);
    (0..h).flat_map(move |dy| (0..w).map(move |dx| (x + dx, y + dy)))
}

pub fn land(pieces: &[Piece]) -> BTreeMap<Tile, Here> {
    let mut at: BTreeMap<Tile, Here> = (0..9).map(|i| ((i % 3, i / 3), Here { desk: true, ..Here::default() })).collect();
    for (i, p) in pieces.iter().enumerate() {
        for t in covers(&p.k, p.x, p.y) {
            let here = at.entry(t).or_default();
            *(if is_ground(&p.k) { &mut here.ground } else { &mut here.object }) = Some(i);
        }
    }
    at
}

/// Every tile within reach of a garden as it stands.
pub fn reach(land: &BTreeMap<Tile, Here>) -> BTreeSet<Tile> {
    land.keys().flat_map(|&(x, y)| (-REACH..=REACH).flat_map(move |dy| (-REACH..=REACH).map(move |dx| (x + dx, y + dy)))).collect()
}

/// Room for a garden's sign above it and its helpers below.
pub fn in_world(x: i32, y: i32) -> bool {
    x >= 1 && y >= 2 && x <= WORLD_COLS - 2 && y <= WORLD_ROWS - 3
}

/// The world's tiles, marked where something is (or is too near).
pub struct Taken(Vec<bool>);

impl Taken {
    /// Every tile within `gap` of a garden other than `except`, or of the town square.
    pub fn around(plots: &[Plot], square: Option<Spot>, except: Option<&str>, gap: i32) -> Taken {
        let mut t = Taken(vec![false; (WORLD_COLS * WORLD_ROWS) as usize]);
        for p in plots.iter().filter(|p| !p.away && Some(p.id.as_str()) != except) {
            if let Some((px, py)) = p.x.zip(p.y) {
                land(&p.pieces).keys().for_each(|(x, y)| t.mark(px + x, py + y, gap));
            }
        }
        if let Some(s) = square {
            (0..SQUARE_W * SQUARE_H).for_each(|i| t.mark(s.x + i % SQUARE_W, s.y + i / SQUARE_W, gap));
        }
        t
    }

    fn mark(&mut self, x: i32, y: i32, gap: i32) {
        for yy in (y - gap).max(0)..=(y + gap).min(WORLD_ROWS - 1) {
            for xx in (x - gap).max(0)..=(x + gap).min(WORLD_COLS - 1) {
                self.0[(yy * WORLD_COLS + xx) as usize] = true;
            }
        }
    }

    pub fn at(&self, x: i32, y: i32) -> bool {
        (0..WORLD_COLS).contains(&x) && (0..WORLD_ROWS).contains(&y) && self.0[(y * WORLD_COLS + x) as usize]
    }

    /// Would this land fit with its corner at (x, y)?
    fn fits(&self, land: &BTreeMap<Tile, Here>, x: i32, y: i32) -> bool {
        land.keys().all(|(tx, ty)| in_world(x + tx, y + ty) && !self.at(x + tx, y + ty))
    }
}

/// Where a new garden goes: the first in the middle of the world, each next one near the others
/// with room around it to grow, so the garden spreads outward.
pub fn place(plots: &[Plot], square: Option<Spot>, plot: &Plot, rng: &mut Rng) -> Spot {
    let middle = Spot { x: WORLD_COLS / 2 - PLOT_W / 2, y: WORLD_ROWS / 2 - PLOT_H / 2 };
    let mut near: Vec<Spot> = plots.iter().filter(|p| !p.away && p.id != plot.id).filter_map(|p| Some(Spot { x: p.x?, y: p.y? })).collect();
    if near.is_empty() {
        near.extend(square);
    }
    if near.is_empty() {
        return middle;
    }
    let mean = |f: fn(&Spot) -> i32| near.iter().map(|s| f(s) as f64).sum::<f64>() / near.len() as f64;
    let (mx, my) = (mean(|s| s.x), mean(|s| s.y));
    let mine = land(&plot.pieces);
    // room to grow first; when the world is crowded, settle for less
    for gap in [4, 2, 1] {
        let taken = Taken::around(plots, square, Some(&plot.id), gap);
        let mut best: Option<(f64, Spot)> = None;
        for y in 2..WORLD_ROWS - 3 {
            for x in 1..WORLD_COLS - 2 {
                // close to the middle, wider than tall (the view is), with a little chance
                let score = ((x as f64 - mx) * 0.8).hypot((y as f64 - my) * 1.3) + rng.next() * 2.5;
                if best.is_none_or(|b| score < b.0) && taken.fits(&mine, x, y) {
                    best = Some((score, Spot { x, y }));
                }
            }
        }
        if let Some((_, spot)) = best {
            return spot;
        }
    }
    middle
}

/// A garden coming back keeps its old spot, unless something has moved in since.
pub fn still_free(plots: &[Plot], square: Option<Spot>, plot: &Plot) -> bool {
    plot.x.zip(plot.y).is_none_or(|(x, y)| Taken::around(plots, square, Some(&plot.id), 1).fits(&land(&plot.pieces), x, y))
}

/// Seeds a crop needs to be a mound, a sprout, leaves, a bud, and ripe.
pub const CROP_STAGES: [i64; 5] = [0, 5, 16, 36, 66];

pub fn crop_stage(seeds: i64) -> usize {
    CROP_STAGES.iter().rposition(|&s| seeds >= s).unwrap_or(0)
}

pub fn pick_crop(rng: &mut Rng) -> &'static str {
    if rng.chance(0.012) {
        return "crystal";
    }
    let kinds = [("turnip", 18.0), ("carrot", 18.0), ("cabbage", 16.0), ("strawberry", 14.0), ("pumpkin", 10.0), ("sunflower", 10.0), ("wheat", 14.0)];
    let mut r = rng.next() * kinds.iter().map(|k| k.1).sum::<f64>();
    kinds.iter().find(|k| { r -= k.1; r < 0.0 }).map_or("turnip", |k| k.0)
}
