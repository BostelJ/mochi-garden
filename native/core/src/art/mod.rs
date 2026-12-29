//! What stands, grows and is worn in the garden. Every picture here is drawn exactly as the
//! browser version drew it (ui/*.js); tools/golden.mjs writes down what that was.

pub mod crops;
pub mod desk;
pub mod meadow;
pub mod pieces;
pub mod town;
pub mod wardrobe;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use crate::raster::{Ink, Raster, rgb};

/// The soft shadow things cast on the ground.
const SHADOW: Ink = Ink(0x28321440);

/// JavaScript's Math.round: halves go up, also below zero.
fn round(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

/// Pictures that are made once and kept.
struct Kept<K>(RefCell<HashMap<K, Rc<Raster>>>);

impl<K> Default for Kept<K> {
    fn default() -> Self {
        Kept(RefCell::default())
    }
}

impl<K: Eq + Hash> Kept<K> {
    fn get(&self, key: K, make: impl FnOnce() -> Raster) -> Rc<Raster> {
        if let Some(r) = self.0.borrow().get(&key) {
            return r.clone();
        }
        let r = Rc::new(make());
        self.0.borrow_mut().insert(key, r.clone());
        r
    }
}

/// Colours for some letters of a grid.
type Pal = [(char, u32)];

fn look(pal: &Pal, ch: char) -> Option<Ink> {
    pal.iter().find(|(c, _)| *c == ch).map(|(_, hex)| rgb(*hex))
}

fn owned(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|r| r.to_string()).collect()
}

/// Pad a grid of fills by a pixel and outline it: every empty pixel touching the shape is inked.
fn inked(rows: &[impl AsRef<str>]) -> Vec<String> {
    let (w, h) = (rows[0].as_ref().len() as i32, rows.len() as i32);
    let at = |x: i32, y: i32| {
        if x < 0 || y < 0 || x >= w || y >= h { b'.' } else { rows[y as usize].as_ref().as_bytes()[x as usize] }
    };
    let row = |y| {
        (-1..=w).map(move |x| match at(x, y) {
            b'.' if [at(x - 1, y), at(x + 1, y), at(x, y - 1), at(x, y + 1)].iter().any(|c| !b".o".contains(c)) => 'o',
            c => c as char,
        })
    };
    (-1..=h).map(|y| row(y).collect()).collect()
}

/// Foliage from overlapping round clumps (centre and radius), listed back to front: each is lit from
/// the top-left and shaded where a nearer one overlaps it. `behind` shows where there are no leaves.
fn foliage(w: i32, h: i32, clumps: &[(f64, f64, f64)], behind: &[String]) -> Vec<String> {
    let own = |x: i32, y: i32| {
        clumps.iter().rposition(|&(cx, cy, r)| {
            let (dx, dy) = (x as f64 + 0.5 - cx, y as f64 + 0.5 - cy);
            dx * dx + dy * dy <= r * r
        })
    };
    let leaf = |x: i32, y: i32| {
        let Some(k) = own(x, y) else {
            return behind.get(y as usize).map_or('.', |r| r.as_bytes()[x as usize] as char);
        };
        let (cx, cy, r) = clumps[k];
        let (nx, ny) = ((x as f64 + 0.5 - cx) / r, (y as f64 + 0.5 - cy) / r);
        let lit = -(nx * 0.55 + ny * 0.85);
        match own(x, y + 1) {
            // in the shadow of a nearer clump
            Some(under) if under > k => if lit > 0.2 { 'g' } else { 'k' },
            // the underside
            None if own(x, y + 2).is_none() && ny > 0.4 => 'k',
            _ if lit > 0.5 => 'H',
            _ if lit < -0.35 => 'g',
            _ => 'G',
        }
    };
    (0..h).map(|y| (0..w).map(|x| leaf(x, y)).collect()).collect()
}

/// Swap the leaves at some places for an accent: berries, fruit, flowers.
fn accent(rows: Vec<String>, at: &[(usize, usize)]) -> Vec<String> {
    let swap = |x, y, c| if at.contains(&(x, y)) && "HGgk".contains(c) { 'x' } else { c };
    rows.iter().enumerate().map(|(y, r)| r.chars().enumerate().map(|(x, c)| swap(x, y, c)).collect()).collect()
}

fn mirrored(rows: &[impl AsRef<str>]) -> Vec<String> {
    rows.iter().map(|r| r.as_ref().chars().rev().collect()).collect()
}

/// One of the pictures extracted from the concept sheets (ui/art).
fn picture(png: &[u8]) -> Raster {
    let mut from = png::Decoder::new(std::io::Cursor::new(png)).read_info().expect("a PNG");
    let mut r = Raster::new(from.info().width as i32, from.info().height as i32);
    from.next_frame(&mut r.px).expect("8-bit RGBA");
    r
}

#[cfg(test)]
mod golden {
    use crate::raster::{Raster, rgb};

    /// Compares pictures with the ones `shot` in tools/golden.mjs wrote down.
    #[derive(Default)]
    pub struct Check {
        exact: usize,
        close: usize,
        wrong: Vec<String>,
    }

    impl Check {
        /// `line` is "name hash soft"; `draw` draws the same picture.
        pub fn picture(&mut self, line: &str, w: i32, h: i32, draw: impl Fn(&mut Raster)) {
            let p: Vec<&str> = line.split(' ').collect();
            // solid colours count as see-through too where something see-through was laid over them
            let (hash, washed) = p[1].strip_suffix('~').map_or((p[1], false), |h| (h, true));
            let (mut clear, mut grass) = (Raster::new(w, h), Raster::new(w, h));
            grass.fill(0, 0, w, h, rgb(0x94bb5c));
            draw(&mut clear);
            draw(&mut grass);
            let mut soft: Vec<[u8; 3]> = Vec::new();
            let mut sum = 0u32;
            for (c, g) in clear.px.as_chunks::<4>().0.iter().zip(grass.px.as_chunks::<4>().0) {
                let v = match c[3] {
                    0 => 0,
                    255 if !washed => u32::from_be_bytes([255, c[0], c[1], c[2]]),
                    _ => {
                        soft.push([g[0], g[1], g[2]]);
                        1
                    }
                };
                sum = (sum ^ v).wrapping_mul(0x9e3779b1);
                sum ^= sum >> 15;
            }
            let theirs: Vec<[u8; 3]> = p[2].split(',').filter(|s| *s != "-").flat_map(|run| {
                let (c, n) = run.split_once('*').unwrap();
                let [_, r, g, b] = u32::from_str_radix(c, 16).unwrap().to_be_bytes();
                vec![[r, g, b]; n.parse().unwrap()]
            }).collect();
            // see-through colours may be one off, as a canvas keeps them multiplied by their alpha
            let near = |(a, b): (&[u8; 3], &[u8; 3])| (0..3).all(|i| a[i].abs_diff(b[i]) <= 1);
            if format!("{sum:x}") != hash || soft.len() != theirs.len() || !soft.iter().zip(&theirs).all(near) {
                self.wrong.push(p[0].into());
            } else if soft == theirs {
                self.exact += 1;
            } else {
                self.close += 1;
            }
        }

        /// Fails by naming the pictures that differ, or when some went missing.
        pub fn done(self, pictures: usize) {
            let n = self.wrong.len();
            assert!(n == 0, "{n} pictures are drawn differently: {:#?}", &self.wrong[..n.min(20)]);
            println!("{} exact, {} within one per channel where see-through", self.exact, self.close);
            assert_eq!(self.exact + self.close, pictures);
        }
    }
}
