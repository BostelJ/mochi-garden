//! The pixel canvas everything in the garden is drawn on: a block of RGBA pixels with the few
//! operations the art needs (fill a rectangle, copy a sprite, build one from a grid of letters).
//! One art pixel is one pixel here; the window scales it up without smoothing.

/// 0xrrggbbaa
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ink(pub u32);

/// An opaque colour from 0xrrggbb.
pub const fn rgb(hex: u32) -> Ink {
    Ink(hex << 8 | 0xff)
}

impl Ink {
    /// The same colour, see-through: `a` from 0 to 1.
    pub fn alpha(self, a: f32) -> Ink {
        Ink(self.0 & 0xffffff00 | (a.clamp(0.0, 1.0) * 255.0).round() as u32)
    }

    fn channels(self) -> [u8; 4] {
        self.0.to_be_bytes()
    }

    /// Towards white (`by` > 0) or black (`by` < 0), as a fraction of the way.
    pub fn shade(self, by: f64) -> Ink {
        let [r, g, b, a] = self.channels();
        let ch = |v: u8| {
            let v = v as f64;
            (v + if by < 0.0 { v * by } else { (255.0 - v) * by } + 0.5).floor().clamp(0.0, 255.0) as u8
        };
        Ink(u32::from_be_bytes([ch(r), ch(g), ch(b), a]))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub w: i32,
    pub h: i32,
    /// RGBA, straight alpha, row by row
    pub px: Vec<u8>,
    /// The place its top left stands for: a view of a bigger world is drawn on in the world's own
    /// coordinates, and what falls outside is left out.
    pub origin: (i32, i32),
}

impl Raster {
    pub fn new(w: i32, h: i32) -> Raster {
        Raster { w, h, px: vec![0; (w * h * 4) as usize], origin: (0, 0) }
    }

    /// A sprite from rows of letters: `ink` says each letter's colour (None: see-through).
    pub fn grid<R: AsRef<str>>(rows: &[R], ink: impl Fn(char) -> Option<Ink>) -> Raster {
        let mut out = Raster::new(rows[0].as_ref().chars().count() as i32, rows.len() as i32);
        for (y, row) in rows.iter().enumerate() {
            for (x, ch) in row.as_ref().chars().enumerate() {
                if let Some(c) = ink(ch) {
                    out.fill(x as i32, y as i32, 1, 1, c);
                }
            }
        }
        out
    }

    pub fn clear(&mut self) {
        self.px.fill(0);
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, ink: Ink) {
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        let (x0, x1) = (x.max(0), (x + w).min(self.w));
        let (y0, y1) = (y.max(0), (y + h).min(self.h));
        if x0 >= x1 {
            return;
        }
        let c = ink.channels();
        for y in y0..y1 {
            let row = ((y * self.w + x0) * 4) as usize..((y * self.w + x1) * 4) as usize;
            for p in self.px[row].as_chunks_mut::<4>().0 {
                over(p, c);
            }
        }
    }

    /// Copy a picture with nothing see-through in it, whole rows at a time (the meadow).
    pub fn copy(&mut self, src: &Raster, x: i32, y: i32) {
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        let (x0, x1) = (x.max(0), (x + src.w).min(self.w));
        for to in y.max(0)..(y + src.h).min(self.h) {
            if x0 < x1 {
                let (d, s) = (((to * self.w + x0) * 4) as usize, (((to - y) * src.w + x0 - x) * 4) as usize);
                let n = ((x1 - x0) * 4) as usize;
                self.px[d..d + n].copy_from_slice(&src.px[s..s + n]);
            }
        }
    }

    pub fn blit(&mut self, src: &Raster, x: i32, y: i32) {
        self.blit_part(src, (0, 0, src.w, src.h), x, y, 1.0);
    }

    /// Copy `part` (x, y, w, h) of a sprite to (x, y), all of it `alpha` see-through.
    pub fn blit_part(&mut self, src: &Raster, part: (i32, i32, i32, i32), x: i32, y: i32, alpha: f32) {
        let (sx, sy, w, h) = part;
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        for j in 0..h {
            let (from, to) = (sy + j, y + j);
            if from < 0 || from >= src.h || to < 0 || to >= self.h {
                continue;
            }
            // the columns that are inside both
            let i0 = 0.max(-sx).max(-x);
            let i1 = w.min(src.w - sx).min(self.w - x);
            if i0 >= i1 {
                return;
            }
            let s = ((from * src.w + sx + i0) * 4) as usize;
            let d = ((to * self.w + x + i0) * 4) as usize;
            let n = ((i1 - i0) * 4) as usize;
            for (d, s) in self.px[d..d + n].as_chunks_mut::<4>().0.iter_mut().zip(src.px[s..s + n].as_chunks::<4>().0) {
                let a = if alpha >= 1.0 { s[3] } else { (s[3] as f32 * alpha.max(0.0)).round() as u8 };
                over(d, [s[0], s[1], s[2], a]);
            }
        }
    }

    #[cfg(test)]
    pub fn at(&self, x: i32, y: i32) -> [u8; 4] {
        let i = ((y * self.w + x) * 4) as usize;
        self.px[i..i + 4].try_into().unwrap()
    }
}

/// Lay a colour over a pixel.
#[inline]
fn over(p: &mut [u8; 4], c: [u8; 4]) {
    match c[3] {
        0 => {}
        255 => *p = c,
        a => {
            let (sa, da) = (a as f32 / 255.0, p[3] as f32 / 255.0);
            let out = sa + da * (1.0 - sa);
            for i in 0..3 {
                p[i] = ((c[i] as f32 * sa + p[i] as f32 * da * (1.0 - sa)) / out).round() as u8;
            }
            p[3] = (out * 255.0).round() as u8;
        }
    }
}

/// A number from 0 to 1 that is always the same for the same place: what scatters the grass.
pub fn hash(x: i64, y: i64, salt: i64) -> f64 {
    let h = (x * 374_761_393 + y * 668_265_263 + salt * 2_246_822_519) as i32;
    let h = (h ^ (h as u32 >> 13) as i32).wrapping_mul(1_274_126_177);
    (h ^ (h as u32 >> 16) as i32) as u32 as f64 / 4_294_967_296.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawing_off_the_edge_is_cut_off_not_wrapped_or_a_crash() {
        let mut r = Raster::new(4, 4);
        r.fill(-2, -2, 3, 3, rgb(0xff0000));
        r.fill(3, 3, 9, 9, rgb(0x00ff00));
        assert_eq!((r.at(0, 0), r.at(1, 0), r.at(3, 3)), ([255, 0, 0, 255], [0; 4], [0, 255, 0, 255]));
        let sprite = Raster::grid(&["ab", "ba"], |c| (c == 'a').then_some(rgb(0x0000ff)));
        r.blit(&sprite, 3, -1);
        r.blit(&sprite, -5, 0);
        r.blit(&sprite, 9, 9);
        assert_eq!(r.at(3, 0), [0; 4]);
    }

    #[test]
    fn a_view_of_a_bigger_world_keeps_only_what_is_in_it() {
        let mut r = Raster { origin: (100, 50), ..Raster::new(4, 4) };
        r.fill(99, 49, 2, 2, rgb(0xff0000));
        r.blit(&Raster::grid(&["a"], |_| Some(rgb(0x0000ff))), 103, 53);
        assert_eq!((r.at(0, 0), r.at(1, 1), r.at(3, 3)), ([255, 0, 0, 255], [0; 4], [0, 0, 255, 255]));
    }

    #[test]
    fn copying_whole_rows_gives_the_same_picture_as_drawing_them() {
        let mut meadow = Raster::new(9, 7);
        (0..63).for_each(|i| meadow.fill(i % 9, i / 9, 1, 1, rgb(0x010203 * i as u32)));
        for origin in [(0, 0), (-2, -3), (4, 5), (20, 0)] {
            let mut a = Raster { origin, ..Raster::new(6, 5) };
            let mut b = a.clone();
            a.blit(&meadow, 0, 0);
            b.copy(&meadow, 0, 0);
            assert!(a == b, "{origin:?}");
        }
    }

    #[test]
    fn see_through_colours_mix() {
        let mut r = Raster::new(1, 1);
        r.fill(0, 0, 1, 1, rgb(0xffffff));
        r.fill(0, 0, 1, 1, rgb(0x000000).alpha(0.5));
        assert_eq!(r.at(0, 0), [127, 127, 127, 255]);
    }
}
