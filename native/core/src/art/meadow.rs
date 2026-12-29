//! The meadow everything stands on, in the colours of the season: what is left of the week goes
//! from spring to winter.

use super::round;
use crate::raster::{Ink, Raster, hash, rgb};

const TILE: i32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub base: Ink,
    pub specks: [Ink; 4],
    pub tuft: Ink,
    pub tuft_light: Ink,
}

const fn palette(base: u32, specks: [u32; 4], tuft: u32, tuft_light: u32) -> Palette {
    let [a, b, c, d] = specks;
    Palette { base: rgb(base), specks: [rgb(a), rgb(b), rgb(c), rgb(d)], tuft: rgb(tuft), tuft_light: rgb(tuft_light) }
}

/// The grass at some fractions of the week left; between them it shifts gradually.
const SEASONS: [(f64, Palette); 5] = [
    (1.0, palette(0xa7c274, [0xb2ca80, 0x9cb768, 0xa0bb6c, 0xb0c87e], 0x6f9447, 0x86a957)), // spring
    (0.62, palette(0x94bb5c, [0xa3c86a, 0x88ad52, 0x8cb256, 0x9fc465], 0x5d8a38, 0x78a347)), // summer
    (0.36, palette(0xc0b067, [0xccb96f, 0xb49f57, 0xc7a85a, 0xd0bf78], 0x9a7d3c, 0xb38f45)), // autumn
    (0.14, palette(0xd9e0de, [0xeef2f2, 0xc9d3d2, 0xf6f8f8, 0xbfcac6], 0x9aa9a3, 0xb7c3be)), // winter
    (0.0, palette(0xe4eaea, [0xf4f7f7, 0xd6dede, 0xffffff, 0xcdd6d6], 0xa9b6b1, 0xc3cdc9)),
];

/// The grass with this much of the week left, 1 to 0.
pub fn season(week_left: f64) -> Palette {
    let w = week_left.clamp(0.0, 1.0);
    let i = SEASONS.iter().skip(1).position(|(at, _)| w >= *at).unwrap_or(3);
    let ((from, a), (to, b)) = (SEASONS[i], SEASONS[i + 1]);
    let k = (from - w) / (from - to);
    let mix = |a: Ink, b: Ink| {
        let (a, b) = (a.0.to_be_bytes(), b.0.to_be_bytes());
        Ink(u32::from_be_bytes(std::array::from_fn(|i| round(a[i] as f64 + (b[i] as f64 - a[i] as f64) * k) as u8)))
    };
    Palette {
        base: mix(a.base, b.base),
        specks: std::array::from_fn(|i| mix(a.specks[i], b.specks[i])),
        tuft: mix(a.tuft, b.tuft),
        tuft_light: mix(a.tuft_light, b.tuft_light),
    }
}

/// A whole meadow, `cols` by `rows` tiles: one base colour everywhere (a shade per tile would read as
/// a checkerboard) with specks, and here and there a tuft, a daisy or a pebble.
pub fn grass(cols: i32, rows: i32, pal: &Palette) -> Raster {
    let mut r = Raster::new(cols * TILE, rows * TILE);
    r.fill(0, 0, cols * TILE, rows * TILE, pal.base);
    for ty in 0..rows {
        for tx in 0..cols {
            let pick = |salt: i64, of: f64| (hash(tx as i64, ty as i64, salt) * of) as i32;
            let (ox, oy) = (tx * TILE, ty * TILE);
            for i in 0..18 {
                r.fill(ox + pick(i + 40, 16.0), oy + pick(i + 80, 16.0), 1, 1, pal.specks[pick(i + 1, 4.0) as usize]);
            }
            let (x, y) = (ox + 3 + pick(7, 9.0), oy + 3 + pick(8, 9.0));
            match hash(tx as i64, ty as i64, 999) {
                h if h < 0.13 => {
                    for (dx, dy, tall) in [(0, 2, 2), (2, 1, 3), (4, 2, 2)] {
                        r.fill(x + dx, y + dy, 1, tall, pal.tuft);
                    }
                    r.fill(x + 1, y + 3, 1, 1, pal.tuft_light);
                    r.fill(x + 3, y + 3, 1, 1, pal.tuft_light);
                }
                // a tiny daisy
                h if h < 0.165 => {
                    r.fill(x, y + 1, 3, 1, rgb(0xffffff));
                    r.fill(x + 1, y, 1, 3, rgb(0xffffff));
                    r.fill(x + 1, y + 1, 1, 1, rgb(0xf2c14e));
                }
                // a pebble
                h if h < 0.185 => {
                    r.fill(x, y + 1, 4, 2, rgb(0x8d8b86));
                    r.fill(x + 1, y, 2, 1, rgb(0x8d8b86));
                    r.fill(x + 1, y + 1, 1, 1, rgb(0xb3b1ab));
                }
                _ => {}
            }
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::golden::Check;

    #[test]
    fn the_meadow_matches_the_browser_version() {
        let mut check = Check::default();
        for line in include_str!("../../golden/meadow.txt").lines() {
            let (name, rest) = line.split_once(' ').unwrap();
            let n: Vec<f64> = name.split(':').skip(1).map(|v| v.parse().unwrap()).collect();
            if let [cols, rows, week] = n[..] {
                let mine = grass(cols as i32, rows as i32, &season(week));
                check.picture(line, mine.w, mine.h, |r| r.blit(&mine, 0, 0));
            } else {
                let p = season(n[0]);
                let [a, b, c, d] = p.specks;
                let mine = [p.base, a, b, c, d, p.tuft, p.tuft_light].map(|c| format!("{:06x}", c.0 >> 8));
                assert_eq!(mine.join(" "), rest, "{name}");
            }
        }
        check.done(13);
    }
}
