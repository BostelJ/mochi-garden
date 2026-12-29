//! What grows on the soil, and the wildflowers a seed leaves on bare grass.

use std::rc::Rc;
use std::sync::LazyLock;

use super::{Kept, Pal, look, picture, round};
use crate::raster::{Raster, hash, rgb};

const TILE: i32 = 16;

/// The crops on the sheet, a row each. A seed can also turn up "gold" or "crystal".
pub const KINDS: [&str; 7] = ["turnip", "carrot", "cabbage", "strawberry", "pumpkin", "sunflower", "wheat"];

/// Seeds needed for a mound, a sprout, leaves, a bud, a harvest.
pub const STAGES: [u32; 5] = [0, 5, 16, 36, 66];

pub fn stage(seeds: u32) -> usize {
    STAGES.iter().rposition(|need| seeds >= *need).unwrap_or(0)
}

/// The approved crop art: growth stages across, a crop per row, in cells of 16 x 24.
static SHEET: LazyLock<Raster> = LazyLock::new(|| picture(include_bytes!("../../../../ui/art/crops.png")));
const CELL: (i32, i32) = (16, 24);

const CRYSTAL: [&[&str]; 5] = [
    &[".KK.", "kkkk"],
    &["G.G", ".g.", ".g."],
    &["G...G", "GG.GG", ".ggg.", "..g.."],
    &["..c..", ".GcG.", "GGgGG", ".ggg.", "..g.."],
    &["...c...", "..cCc..", ".cCwCc.", "..cCc..", "...c...", "...g...", ".G.g.G.", ".GGgGG.", "...g..."],
];
const CRYSTAL_PAL: &Pal = &[('G', 0x7fb04f), ('g', 0x5f8f3e), ('k', 0x6f5238), ('K', 0xa07f5c), ('c', 0xbdf0fa), ('C', 0x5fb8d8), ('w', 0xf4efe4)];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Cell {
    Sheet(usize, usize),
    Gold,
    Crystal(usize),
}

thread_local! {
    static MADE: Kept<Cell> = Kept::default();
}

fn sprite(cell: Cell) -> Rc<Raster> {
    MADE.with(|m| m.get(cell, || match cell {
        Cell::Sheet(row, stage) => {
            let mut c = Raster::new(CELL.0, CELL.1);
            c.blit_part(&SHEET, (stage as i32 * CELL.0, row as i32 * CELL.1, CELL.0, CELL.1), 0, 0, 1.0);
            c
        }
        // a pumpkin, washed gold
        Cell::Gold => {
            let mut c = Raster::clone(&sprite(Cell::Sheet(4, 4)));
            for y in 0..c.h {
                for x in 0..c.w {
                    if c.px[((y * c.w + x) * 4 + 3) as usize] > 0 {
                        c.fill(x, y, 1, 1, rgb(0xffd650).alpha(0.55));
                    }
                }
            }
            c
        }
        Cell::Crystal(stage) => Raster::grid(CRYSTAL[stage], |ch| look(CRYSTAL_PAL, ch)),
    }))
}

/// A ripe crop on its own (16 x 24), to carry or eat; None for the crystal flower.
pub fn ripe(kind: &str) -> Option<Rc<Raster>> {
    let kind = if kind == "gold" { "pumpkin" } else { kind };
    KINDS.iter().position(|k| *k == kind).map(|row| sprite(Cell::Sheet(row, 4)))
}

fn sparkle(r: &mut Raster, x: i32, y: i32) {
    r.fill(x, y, 1, 1, rgb(0xffffff));
}

/// Draw the crop on the soil tile at (x, y) that `seeds` seeds have fed. `grew`: when it last reached
/// a new stage; it hops and sparkles. An unknown kind is drawn as the crystal flower.
pub fn draw(r: &mut Raster, x: i32, y: i32, kind: &str, seeds: u32, grew: Option<f64>, t: f64) {
    let stage = stage(seeds);
    let since = grew.map_or(f64::INFINITY, |at| t - at);
    let hop = if since < 0.25 { round(((since / 0.25) * std::f64::consts::PI).sin() * 2.0) } else { 0 };
    let glint = stage == 4 && (t * 3.0 + x as f64).sin() > 0.7;
    let row = KINDS.iter().position(|k| *k == if kind == "gold" { "pumpkin" } else { kind });
    if let Some(row) = row {
        let c = sprite(if kind == "gold" && stage == 4 { Cell::Gold } else { Cell::Sheet(row, stage) });
        let y = y + TILE - 23 - hop;
        r.blit(&c, x, y);
        if since < 0.35 {
            sparkle(r, x + 1, y + 6);
            sparkle(r, x + 14, y + 8);
        }
        if kind == "gold" && glint {
            sparkle(r, x + 12, y + 10);
        }
        return;
    }
    let c = sprite(Cell::Crystal(stage));
    // it stands on the tile's lower half
    let (x, y) = (x + (TILE - c.w) / 2, y + TILE - 2 - c.h - hop);
    r.blit(&c, x, y);
    if since < 0.35 {
        sparkle(r, x - 1, y - 1);
        sparkle(r, x + c.w, y + 1);
    }
    if glint {
        sparkle(r, x + c.w - 1, y - 1);
    }
}

/// Wildflowers on the bare grass tile at (x, y), more with each few seeds that fell there.
/// (tx, ty) is that tile in the world: it scatters them.
pub fn draw_wild(r: &mut Raster, x: i32, y: i32, seeds: u32, tx: i32, ty: i32) {
    const COLOURS: [u32; 5] = [0xf29ac2, 0xffffff, 0xb48ad6, 0xf2c14e, 0x7fa7e8];
    if seeds < 6 {
        return;
    }
    for i in 0..(1 + (seeds as i64 - 6) / 4).min(5) {
        let pick = |salt: i64, of: f64| (hash(tx as i64, ty as i64, i + salt) * of) as i32;
        let (x, y) = (x + 2 + pick(3, 11.0), y + 3 + pick(7, 10.0));
        let petal = rgb(COLOURS[pick(11, 5.0) as usize]);
        r.fill(x, y + 1, 1, 2, rgb(0x5f8f3e));
        r.fill(x - 1, y, 3, 1, petal);
        r.fill(x, y - 1, 1, 3, petal);
        r.fill(x, y, 1, 1, rgb(0xf2c14e));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::golden::Check;

    #[test]
    fn every_crop_matches_the_browser_version() {
        let mut check = Check::default();
        for line in include_str!("../../golden/crops.txt").lines() {
            let p: Vec<&str> = line.split(' ').next().unwrap().split(':').collect();
            let n = |i: usize| p[i].parse::<f64>().unwrap();
            if p[0] == "crop" {
                let grew = p[3].parse::<f64>().ok().map(|ago| n(5) - ago);
                check.picture(line, 64, 48, |r| draw(r, n(4) as i32, 24, p[1], n(2) as u32, grew, n(5)));
            } else {
                let (x, y) = (n(2) as i32, n(3) as i32);
                check.picture(line, 64, 48, |r| draw_wild(r, x * 16, y * 16, n(1) as u32, x, y));
            }
        }
        check.done(1288);
    }
}
