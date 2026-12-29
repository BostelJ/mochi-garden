//! A picture of everything in src/art, to look over: cargo run --example sheet, then open
//! target/sheet.png.

use std::fs::File;

use mochi_core::art::{crops, desk, meadow, pieces, town, wardrobe};
use mochi_core::raster::{Raster, hash};
use mochi_core::sprites::{FLAVOURS, Pose, mochi};
use pieces::{Near, Opts};

const SCALE: usize = 4;

/// Everything in rows of cells on a meadow, moving down as it fills.
struct Sheet {
    r: Raster,
    x: i32,
    y: i32,
    tall: i32,
}

impl Sheet {
    /// The top-left of the next cell of this size.
    fn cell(&mut self, w: i32, h: i32) -> (i32, i32) {
        if self.x + w > self.r.w {
            self.row();
        }
        let at = (self.x, self.y);
        self.x += w + 4;
        self.tall = self.tall.max(h);
        at
    }

    fn row(&mut self) {
        (self.x, self.y, self.tall) = (4, self.y + self.tall + 5, 0);
    }
}

fn main() {
    let mut s = Sheet { r: meadow::grass(30, 50, &meadow::season(0.85)), x: 4, y: 4, tall: 0 };

    // every piece in every variant, then going up
    for d in pieces::PIECES {
        let plain = [None];
        let variants: Vec<Option<&str>> = d.variants.iter().map(|v| Some(*v)).collect();
        for v in if variants.is_empty() { &plain[..] } else { &variants } {
            let icon = pieces::icon(d.name, *v).unwrap();
            let (x, y) = s.cell(icon.w, icon.h);
            s.r.blit(&icon, x, y);
        }
    }
    s.row();
    for d in pieces::PIECES {
        for build in [0.2, 0.5, 0.8] {
            let (x, y) = s.cell(d.size.0 * 16 + 8, d.size.1 * 16 + d.above);
            let o = Opts { variant: d.variants.first().copied(), seed: 0.3, build, ..Opts::default() };
            pieces::draw(&mut s.r, d.name, x, y + d.above, &o);
        }
    }
    s.row();

    // patches of ground and a run of fence, joined up
    for name in ["soil", "path", "cobble", "water", "flowers", "clover", "fence"] {
        const PATCH: [&str; 4] = ["###.", "####", "##.#", ".###"];
        let on = |x: i32, y: i32| (0..4).contains(&x) && (0..4).contains(&y) && PATCH[y as usize].as_bytes()[x as usize] == b'#';
        let (cx, cy) = s.cell(64, 68);
        for (x, y) in (0..16).map(|i| (i % 4, i / 4)).filter(|(x, y)| on(*x, *y)) {
            let near = Near {
                n: on(x, y - 1),
                s: on(x, y + 1),
                w: on(x - 1, y),
                e: on(x + 1, y),
                nw: on(x - 1, y - 1),
                ne: on(x + 1, y - 1),
                sw: on(x - 1, y + 1),
                se: on(x + 1, y + 1),
            };
            let o = Opts { variant: Some("mixed"), seed: hash(x as i64, y as i64, 77), near, ..Opts::default() };
            pieces::draw(&mut s.r, name, cx + x * 16, cy + y * 16, &o);
        }
    }
    s.row();

    // every wearable from the front, from behind and asleep
    for (i, w) in wardrobe::WEAR.iter().enumerate() {
        let f = FLAVOURS[i % FLAVOURS.len()].name;
        for pose in [Pose::Idle, Pose::Back, Pose::Sleep] {
            let (x, y) = s.cell(16, 20);
            let (x, y) = (x + 2, y + 8);
            let (under, over) = wardrobe::order(pose);
            if under.contains(&w.slot) {
                wardrobe::draw(&mut s.r, w.name, None, x, y, pose);
            }
            s.r.blit(&mochi(f, pose), x, y + if pose == Pose::Sleep { 3 } else { 0 });
            if over.contains(&w.slot) {
                wardrobe::draw(&mut s.r, w.name, None, x, y, pose);
            }
        }
    }
    s.row();

    // the square, before and after
    for total in [town::STATUE, town::STALL] {
        let (x, y) = s.cell(150, 116);
        let at = (x / 16 + 1, y / 16 + 2);
        town::draw_ground(&mut s.r, at, total);
        let mut items = town::items(at, total);
        items.sort_by_key(|i| i.y);
        for i in items {
            i.draw(&mut s.r, 1.2);
        }
        town::draw_lights(&mut s.r, at, total, 1.2);
    }

    // the desk going up, and in use
    let mut tw = desk::Typewriter::default();
    for build in [0.2, 0.5, 0.8, 1.0] {
        let (x, y) = s.cell(44, 50);
        desk::draw(&mut s.r, x, y + 50, build, &tw, 0.0);
    }
    for steps in [60, 240, 180] {
        let (x, y) = s.cell(44, 50);
        let from = tw.key_at().max(0.0);
        let mut t = from;
        for i in 0..steps {
            t = from + i as f64 / 30.0;
            tw.update(Some(12.0), x, y + 50, 1.0 / 30.0, t, || 0.6);
        }
        desk::draw(&mut s.r, x, y + 50, 1.0, &tw, t);
    }
    s.row();

    // every crop as it grows, and wildflowers
    for kind in crops::KINDS.iter().chain(&["gold", "crystal"]) {
        for seeds in crops::STAGES {
            let (x, y) = s.cell(16, 24);
            pieces::draw(&mut s.r, "soil", x, y + 8, &Opts::default());
            crops::draw(&mut s.r, x, y + 8, kind, seeds, None, 0.0);
        }
    }
    for seeds in [6, 14, 30] {
        let (x, y) = s.cell(16, 24);
        crops::draw_wild(&mut s.r, x, y + 8, seeds, x, y);
    }
    s.row();

    // the meadow through the year
    for week in [1.0, 0.62, 0.36, 0.14, 0.0] {
        let (x, y) = s.cell(90, 32);
        s.r.blit_part(&meadow::grass(6, 2, &meadow::season(week)), (0, 0, 90, 32), x, y, 1.0);
    }
    s.row();
    assert!(s.y <= s.r.h, "the sheet is too short: {} of {}", s.y, s.r.h);
    save(&s.r, s.y as usize);
}

fn save(r: &Raster, rows: usize) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/target/sheet.png");
    let w = r.w as usize;
    let mut big = Vec::with_capacity(w * rows * 4 * SCALE * SCALE);
    for line in r.px.chunks(w * 4).take(rows) {
        let wide: Vec<u8> = line.as_chunks::<4>().0.iter().flat_map(|p| [*p; SCALE]).flatten().collect();
        (0..SCALE).for_each(|_| big.extend(&wide));
    }
    let mut out = png::Encoder::new(File::create(path).unwrap(), (w * SCALE) as u32, (rows * SCALE) as u32);
    out.set_color(png::ColorType::Rgba);
    out.write_header().unwrap().write_image_data(&big).unwrap();
    println!("{path}");
}
