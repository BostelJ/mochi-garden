//! The garden's picture: everything in view, drawn in world pixels, back to front, then lit. The
//! window scales it up and writes the signs over it.

use std::f64::consts::PI;

use crate::art::pieces::{self, Near, Opts};
use crate::art::{crops, desk, meadow, town, wardrobe};
use crate::land::{self, Here, Tile};
use crate::life::{self, Kind, Out, SeedState, World, night};
use crate::plot::{Activity, Bubble, Piece, Plot, WORLD_COLS, WORLD_ROWS};
use crate::raster::{Ink, Raster, hash, rgb};
use crate::sprites::{BUBBLE_ASK, BUBBLE_BANG, OUTLINE, PLANK, Pose, ZZZ, mini, mochi, prop};
use crate::tools;

const WHITE: Ink = rgb(0xffffff);
const SHADOW: Ink = rgb(0x283214);

/// Light over the garden, by how much of the 5-hour window is left: a cool early morning, midday,
/// golden hour, dusk, twilight, night.
const LIGHT: [(f64, [f64; 3]); 7] = [
    (1.0, [236.0, 242.0, 255.0]),
    (0.8, [255.0; 3]),
    (0.5, [255.0; 3]),
    (0.3, [255.0, 218.0, 170.0]),
    (0.15, [236.0, 168.0, 172.0]),
    (0.06, [120.0, 118.0, 176.0]),
    (0.0, [74.0, 82.0, 140.0]),
];
/// How strong the sun's warm side is.
const SUN: [(f64, [f64; 1]); 5] = [(1.0, [0.16]), (0.6, [0.06]), (0.3, [0.22]), (0.12, [0.16]), (0.1, [0.0])];

#[derive(Default)]
pub struct Scene {
    /// the meadow as it was last drawn, and the step of the season it was drawn for
    grass: Option<(i32, Raster)>,
    /// what's in view, one pixel per art pixel; its origin is its place in the world
    pub frame: Option<Raster>,
    sun: Sun,
}

/// The sun's glow over the view, kept until the light or the view moves on.
#[derive(Default)]
struct Sun {
    /// what it was worked out for
    seen: [f64; 7],
    glow: Vec<[u8; 4]>,
}

/// JavaScript's rounding, which the art was made with: halves go up.
fn px(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

fn lately(at: Option<f64>, t: f64, secs: f64) -> bool {
    at.is_some_and(|at| t - at < secs)
}

/// Between stops sorted from high to low.
fn between<const N: usize>(stops: &[(f64, [f64; N])], v: f64) -> [f64; N] {
    for s in stops.windows(2) {
        let ((a, from), (b, to)) = (s[0], s[1]);
        if v <= a && v >= b {
            let k = (a - v) / (a - b);
            return std::array::from_fn(|i| from[i] + (to[i] - from[i]) * k);
        }
    }
    if v > stops[0].0 { stops[0].1 } else { stops[stops.len() - 1].1 }
}

impl Scene {
    pub fn draw(&mut self, w: &World, t: f64, ms: f64) {
        let v = w.viewed();
        let size = (v.w.ceil() as i32 + 3, v.h.ceil() as i32 + 3);
        let mut f = self.frame.take().filter(|f| (f.w, f.h) == size).unwrap_or_else(|| Raster::new(size.0, size.1));
        f.origin = (v.x.floor() as i32 - 1, v.y.floor() as i32 - 1);
        // past the edge of the world it's plain grass
        f.fill(f.origin.0, f.origin.1, size.0, size.1, rgb(0xa7c274));
        // the meadow is redrawn as the season moves on, in small steps so it shifts gradually
        let week = w.usage.week_left(ms / 1000.0);
        let step = px(week * 25.0);
        let grass = match self.grass.take() {
            Some(g) if g.0 == step => g.1,
            _ => meadow::grass(WORLD_COLS, WORLD_ROWS, &meadow::season(week)),
        };
        f.copy(&grass, 0, 0);
        self.grass = Some((step, grass));

        let total = w.total() as u64;
        let square = w.square.map(|s| (s.x, s.y));
        if let Some(at) = square {
            town::draw_ground(&mut f, at, total);
        }
        let here: Vec<&Plot> = w.plots.iter().filter(|p| !p.away).collect();
        here.iter().for_each(|p| ground(&mut f, p, t));
        for m in here.iter().filter_map(|p| p.life.m.as_ref()) {
            m.prints.iter().for_each(|&(x, y, _)| f.fill(px(x), px(y), 2, 1, rgb(0x503c28).alpha(0.35)));
        }
        seeds_on_the_ground(&mut f, w, t);
        standing(&mut f, w, &here, total, t);
        if let Some(at) = square {
            town::draw_lights(&mut f, at, total, t);
        }
        here.iter().for_each(|p| helpers(&mut f, p, t));
        w.dust.iter().for_each(|d| f.fill(px(d.x), px(d.y), 1, 1, d.ink));
        seeds_in_the_air(&mut f, w, t);
        weather(&mut f, w, t);
        light(&mut f, &mut self.sun, w, &here, total, t, ms);
        self.frame = Some(f);
    }
}

/// A piece's drawing options: its place gives it its own look, and its neighbours its edges.
fn opts<'a>(p: &Plot, land: &std::collections::BTreeMap<Tile, Here>, pc: &'a Piece, t: f64) -> Opts<'a> {
    let ground = land::is_ground(&pc.k);
    let same = |dx: i32, dy: i32| {
        let here = land.get(&(pc.x + dx, pc.y + dy));
        here.and_then(|h| if ground { h.ground } else { h.object }).is_some_and(|i| p.pieces[i].k == pc.k)
    };
    let near = Near { n: same(0, -1), s: same(0, 1), w: same(-1, 0), e: same(1, 0), nw: same(-1, -1), ne: same(1, -1), sw: same(-1, 1), se: same(1, 1) };
    let at = |v: Option<i32>, d: i32| (v.unwrap_or(0) + d) as i64;
    Opts { variant: pc.v.as_deref(), seed: hash(at(p.x, pc.x), at(p.y, pc.y), 77), t, build: pc.b, near }
}

/// Wildflowers, the ground pieces, and the crops on the soil.
fn ground(f: &mut Raster, p: &Plot, t: f64) {
    let Some((px0, py0)) = p.x.zip(p.y) else { return };
    let land = land::land(&p.pieces);
    for (at, n) in &p.wild {
        let Some((x, y)) = at.split_once(',').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))) else { continue };
        if land.get(&(x, y)).is_none_or(|h| h.ground.is_none() && !h.desk) {
            crops::draw_wild(f, (px0 + x) * 16, (py0 + y) * 16, (*n).max(0) as u32, px0 + x, py0 + y);
        }
    }
    let on_ground = || p.pieces.iter().filter(|pc| land::is_ground(&pc.k)).map(|pc| (pc, (px0 + pc.x) * 16, (py0 + pc.y) * 16));
    let growing = |pc: &Piece| pc.crop.clone().filter(|_| pc.k == "soil" && pc.b >= 1.0);
    for (pc, x, y) in on_ground() {
        pieces::draw(f, &pc.k, x, y, &opts(p, &land, pc, t));
        // freshly watered by a seed: darker for a moment
        if let Some(wet) = growing(pc).and_then(|c| c.wet).filter(|wet| t - wet < 1.2) {
            f.fill(x + 1, y + 1, 14, 14, rgb(0x281a10).alpha((0.28 * (1.0 - (t - wet) / 1.2)) as f32));
        }
    }
    for (pc, x, y) in on_ground() {
        if let Some(c) = growing(pc) {
            crops::draw(f, x, y, &c.k, c.w.max(0) as u32, c.grew, t);
        }
    }
}

/// Everything that stands, nearer things in front: desks, pieces, mochis, the town.
fn standing(f: &mut Raster, w: &World, here: &[&Plot], total: u64, t: f64) {
    type Draw<'a> = Box<dyn Fn(&mut Raster) + 'a>;
    let mut items: Vec<(f64, Draw)> = Vec::new();
    for p in here {
        if let Some((x, y)) = p.x.zip(p.y) {
            let (dx, dy) = life::desk_at(x, y);
            let build = if p.built { 1.0 } else { p.life.build };
            items.push((((y + 2) * 16 + 9) as f64, Box::new(move |f| desk::draw(f, dx, dy, build, &p.life.typewriter, t))));
        }
    }
    for p in here {
        let Some((x, y)) = p.x.zip(p.y) else { continue };
        let land = std::rc::Rc::new(land::land(&p.pieces));
        for pc in p.pieces.iter().filter(|pc| !land::is_ground(&pc.k)) {
            let h = pieces::def(&pc.k).map_or(1, |d| d.size.1);
            let land = land.clone();
            items.push((((y + pc.y + h) * 16 - 2) as f64, Box::new(move |f| pieces::draw(f, &pc.k, (x + pc.x) * 16, (y + pc.y) * 16, &opts(p, &land, pc, t)))));
        }
    }
    for p in here {
        if let Some(m) = &p.life.m {
            items.push((m.y + 11.0, Box::new(move |f| a_mochi(f, w, p, t))));
        }
    }
    for it in w.square.map(|s| town::items((s.x, s.y), total)).into_iter().flatten() {
        items.push((it.y as f64, Box::new(move |f| it.draw(f, t))));
    }
    items.sort_by(|a, b| a.0.total_cmp(&b.0));
    items.iter().for_each(|(_, draw)| draw(f));
}

fn outfit(f: &mut Raster, p: &Plot, x: i32, y: i32, pose: Pose, over: bool) {
    let worn = tools::outfit_of(p);
    let (under, above) = wardrobe::order(pose);
    for slot in if over { above } else { under } {
        if let Some(o) = worn.get(tools::slot_name(*slot)) {
            wardrobe::draw(f, &o.i, o.c.as_deref(), x, y, pose);
        }
    }
}

fn a_mochi(f: &mut Raster, w: &World, p: &Plot, t: f64) {
    let (l, Some(m)) = (&p.life, &p.life.m) else { return };
    let asleep = life::asleep(p);
    let working = p.activity == Activity::Working;
    let (mut x, mut y) = (px(m.x), px(m.y));
    if m.walking {
        y -= px((m.phase.sin().abs()) * 3.0);
    } else if m.dig_hop > 0.0 {
        y -= m.dig_hop as i32; // bouncing on the soil it's digging
    } else if lately(w.party_at, t, 4.0) && !asleep {
        y -= px((t * 9.0 + l.seed).sin().abs() * 4.0); // harvest!
    } else if !asleep {
        if t - l.typewriter.key_at() < 0.06 {
            y += 1; // leans into each keystroke
        } else if !working && (t * 2.0 + l.seed).sin() > 0.6 {
            y -= 1;
        }
        y -= lately(m.pop, t, 0.07) as i32; // hops as each seed pops out
        x += (l.effort > 10.0 && (t * 55.0).sin() > 0.0) as i32; // straining when they really fly
    }
    f.fill(px(m.x) + 2, px(m.y) + 10, 9, 2, SHADOW.alpha(0.25));

    if asleep {
        outfit(f, p, x, y, Pose::Sleep, false);
        f.blit(&mochi(&p.flavour, Pose::Sleep), x, y + 3);
        outfit(f, p, x, y, Pose::Sleep, true);
        f.blit(&prop(ZZZ), x + 11, y - 3 - px((t * 4.0) % 6.0));
        return;
    }
    // typing at the desk it faces the typewriter; done, asking or anywhere else, it faces you
    let mut pose = if p.built && working && p.bubble.is_none() && life::at_home(p) { Pose::Back } else { Pose::Idle };
    if let Some(at) = m.dressed_at.filter(|at| t - at < 0.9) {
        // just dressed: a quick twirl to show it off
        pose = if ((t - at) * 9.0) as i32 % 2 == 1 { Pose::Back } else { Pose::Idle };
        y -= px(((t - at) / 0.9 * PI).sin() * 3.0);
    }
    outfit(f, p, x, y, pose, false);
    f.blit(&mochi(&p.flavour, pose), x, y);
    outfit(f, p, x, y, pose, true);

    if l.effort > 16.0 {
        // a drop of sweat sliding down its side
        let k = px((t * 1.6 + l.seed) % 1.0 * 4.0);
        f.fill(x + 11, y + 1 + k, 1, 2, rgb(0x9fd3f2));
        f.fill(x + 11, y + 1 + k, 1, 1, WHITE);
    }
    if !m.walking && working && !p.built && (t * 10.0).sin() > 0.0 {
        f.blit(&prop(PLANK), x + 11, y + 4); // hammering
    }
    // little hearts over a mochi that's visiting, visited, or enjoying a meal
    let eating = m.ate.as_ref().filter(|(at, _)| t - at < 1.4);
    if (lately(m.heart_at, t, 0.2) || lately(m.greet_at, t, 2.5) || eating.is_some()) && p.bubble.is_none() {
        let k = (t * 0.8 + l.seed) % 1.0;
        let heart = Raster::grid(&[".r.r.", "rrrrr", "rrrrr", ".rrr.", "..r.."], |c| (c == 'r').then_some(rgb(0xe0665c)));
        f.blit_part(&heart, (0, 0, 5, 5), x + 9, y - 6 - px(k * 6.0), (1.0 - k) as f32);
    }
    // carrying a crop to a neighbour, held up over its head
    if let Some(s) = l.errands.first().and_then(|(_, kind)| crops::ripe(kind)) {
        f.blit_part(&s, (0, 4, 16, 18), x - 1, y - 12, 1.0);
    }
    // eating: the crop shrinks in front of it, and crumbs fly
    if let Some((at, kind)) = eating {
        let h = px(18.0 * (1.0 - (t - at) / 1.4));
        if let Some(s) = crops::ripe(kind).filter(|_| h > 0) {
            f.blit_part(&s, (0, 22 - h, 16, h), x - 1, y + 9 - h, 1.0);
        }
        if (t * 30.0).sin() > 0.3 {
            let n = (t * 30.0) as i64;
            f.fill(x + 2 + (hash(n, 1, 5) * 9.0) as i32, y + 7 + (hash(n, 2, 5) * 3.0) as i32, 1, 1, rgb(0xf2d9a6));
        }
    }
    match p.bubble {
        Some(b) => f.blit(&prop(if b == Bubble::Ask { BUBBLE_ASK } else { BUBBLE_BANG }), x + 8, y - 11 - ((t * 4.0).sin() > 0.0) as i32),
        None if w.looking_at.as_deref() == Some(&p.id) => {
            // a small white marker over the session you're looking at
            f.fill(x + 4, y - 6, 5, 1, WHITE);
            f.fill(x + 5, y - 5, 3, 1, WHITE);
            f.fill(x + 6, y - 4, 1, 1, WHITE);
        }
        None => {}
    }
}

fn helpers(f: &mut Raster, p: &Plot, t: f64) {
    let sprite = mini(&p.flavour);
    for h in &p.life.helpers {
        let (x, mut y) = (px(h.x), px(h.y));
        if h.state == Out::Thrown {
            f.blit(&sprite, x, y);
            if (t * 30.0).sin() > 0.0 {
                f.fill(x - 1, y - 1, 1, 1, WHITE);
            }
            continue;
        }
        if h.state == Out::Returning {
            y -= px(h.phase.sin().abs() * 3.0);
        } else {
            y -= match h.popped_at.map(|at| t - at) {
                Some(age) if age < 0.2 => px((age / 0.2 * PI).sin() * 3.0), // pops up on landing
                _ if t - h.last_work < life::HELPER_BUSY => ((t * 9.0 + h.seed).sin() > 0.4) as i32,
                _ => ((t * 2.0 + h.seed).sin() > 0.8) as i32,
            };
            y -= lately(h.pop, t, 0.06) as i32;
        }
        f.fill(px(h.x) + 1, px(h.y) + 6, 5, 1, SHADOW.alpha(0.25));
        f.blit(&sprite, x, y);
    }
}

/// A seed is a tiny outlined gem with a highlight, so it reads against the grass.
fn gem(f: &mut Raster, x: i32, y: i32, ink: Ink) {
    for (dx, dy, w, h) in [(1, 0, 2, 1), (1, 3, 2, 1), (0, 1, 1, 2), (3, 1, 1, 2)] {
        f.fill(x + dx, y + dy, w, h, OUTLINE);
    }
    f.fill(x + 1, y + 1, 2, 2, ink);
    f.fill(x + 1, y + 1, 1, 1, WHITE);
}

fn seeds_on_the_ground(f: &mut Raster, w: &World, t: f64) {
    for s in &w.seeds {
        let (x, y) = (px(s.x), px(s.y));
        match s.state {
            SeedState::Fly => {}
            SeedState::Ground { at } => {
                let age = t - at;
                let hop = if age < 0.15 { px((age / 0.15 * PI).sin() * 2.0) } else { 0 }; // one little bounce
                f.fill(x + 1, y + 4, 3, 1, OUTLINE.alpha(0.3));
                gem(f, x, y - hop, s.ink);
            }
            // sinking into the soil, only its top half still showing
            SeedState::Sink { at } if (t - at) / 0.45 < 0.45 => {
                f.fill(x + 1, y + 2, 2, 1, OUTLINE);
                f.fill(x, y + 3, 4, 1, OUTLINE);
                f.fill(x + 1, y + 3, 2, 1, s.ink);
            }
            // the twinkle as it's absorbed
            SeedState::Sink { at } => {
                let r = if (t - at) / 0.45 < 0.75 { 2 } else { 1 };
                for (dx, dy) in [(0, 0), (-r, 0), (r, 0), (0, -r), (0, r)] {
                    f.fill(x + 1 + dx, y + 2 + dy, 1, 1, WHITE);
                }
            }
        }
    }
}

fn seeds_in_the_air(f: &mut Raster, w: &World, t: f64) {
    for s in w.seeds.iter().filter(|s| s.state == SeedState::Fly) {
        for (x, y, at) in s.trail.iter().flatten() {
            f.fill(*x as i32, *y as i32, 1, 1, rgb(0xfff6c8).alpha((1.0 - (t - at) / 0.18) as f32));
        }
        gem(f, px(s.x), px(s.y), s.ink);
    }
}

fn weather(f: &mut Raster, w: &World, t: f64) {
    for m in &w.motes {
        let (x, y) = (px(m.x), px(m.y));
        match m.kind {
            Kind::Firefly if (t * 3.0 + m.phase * 3.0).sin() > -0.2 => {
                f.fill(x, y, 1, 1, rgb(0xf6f2a0));
                f.fill(x - 1, y, 3, 1, rgb(0xf6f2a0).alpha(0.35));
                f.fill(x, y - 1, 1, 3, rgb(0xf6f2a0).alpha(0.35));
            }
            Kind::Firefly => {}
            Kind::Butterfly => {
                let wing = if (t * 14.0 + m.phase).sin() > 0.0 { 2 } else { 1 };
                f.fill(x - 1, y, 1, wing, rgb(0xf2c14e));
                f.fill(x + 1, y, 1, wing, rgb(0xf2c14e));
                f.fill(x, y, 1, 2, OUTLINE);
            }
            Kind::Snow => f.fill(x, y, 1, 1, m.ink),
            Kind::Petal | Kind::Leaf => {
                f.fill(x, y, 2, 1, m.ink);
                if (m.age * m.f + m.phase).sin() > 0.0 {
                    f.fill(x + 1, y + 1, 1, 1, m.ink); // tumbling
                }
            }
        }
    }
}

/// Add light: `glow` gives each pixel's strength, 0 to 1, of a colour, inside a rectangle.
fn add(f: &mut Raster, (x0, y0, w, h): (i32, i32, i32, i32), colour: [f64; 3], glow: impl Fn(f64, f64) -> f64) {
    let (ox, oy) = f.origin;
    for y in y0.max(oy)..(y0 + h).min(oy + f.h) {
        for x in x0.max(ox)..(x0 + w).min(ox + f.w) {
            let k = glow(x as f64 + 0.5, y as f64 + 0.5);
            if k <= 0.0 {
                continue;
            }
            let i = (((y - oy) * f.w + x - ox) * 4) as usize;
            for (p, c) in f.px[i..i + 3].iter_mut().zip(colour) {
                *p = (*p as f64 + c * k).min(255.0) as u8;
            }
        }
    }
}

/// The time of day, the sun's warm side, lanterns at night, and a sunrise for a new window.
fn light(f: &mut Raster, kept: &mut Sun, w: &World, here: &[&Plot], total: u64, t: f64, ms: f64) {
    let left = w.usage.five_left(ms / 1000.0);
    let tint = between(&LIGHT, left).map(|c| (c + 0.5).floor() as u32);
    if tint.iter().any(|c| *c < 255) {
        for p in f.px.as_chunks_mut::<4>().0 {
            for (v, c) in p.iter_mut().zip(tint) {
                *v = ((*v as u32 * c + 127) / 255) as u8;
            }
        }
    }
    let v = w.viewed();
    let whole = (f.origin.0, f.origin.1, f.w, f.h);
    let warm = [255.0, 214.0, 140.0];
    let sun = if left > 0.1 { between(&SUN, left)[0] } else { 0.0 };
    if sun > 0.0 {
        // it rises on the left and sets on the right as the window is used
        let (sx, sy, r) = (v.x + v.w * (0.05 + 0.9 * (1.0 - left)), v.y - v.h * 0.2, v.w.max(v.h) * 0.9);
        let seen = [sun, sx, sy, f.origin.0 as f64, f.origin.1 as f64, f.w as f64, f.h as f64];
        if kept.seen != seen {
            kept.seen = seen;
            kept.glow = (0..f.w * f.h)
                .map(|i| {
                    let (x, y) = ((f.origin.0 + i % f.w) as f64 + 0.5, (f.origin.1 + i / f.w) as f64 + 0.5);
                    let k = (sun * (1.0 - (x - sx).hypot(y - sy) / r)).max(0.0);
                    let [r, g, b] = warm.map(|c| (c * k) as u8);
                    [r, g, b, 0]
                })
                .collect();
        }
        for (p, glow) in f.px.as_chunks_mut::<4>().0.iter_mut().zip(&kept.glow) {
            *p = std::array::from_fn(|i| p[i].saturating_add(glow[i]));
        }
    }
    let dark = night(left);
    if dark > 0.0 {
        let mut lamp = |x: f64, y: f64, r: f64, colour: [f64; 3], k: f64| {
            add(f, ((x - r) as i32, (y - r) as i32, 2 * r as i32 + 1, 2 * r as i32 + 1), colour, |px, py| k * (1.0 - (px - x).hypot(py - y) / r));
        };
        for p in here {
            let Some((x, y)) = p.x.zip(p.y) else { continue };
            for pc in p.pieces.iter().filter(|pc| pc.b >= 1.0) {
                // the lantern's lamp hangs high; a campfire burns low
                let high = match pc.k.as_str() { "lantern" => -6, "campfire" => 10, _ => continue };
                let flicker = 0.85 + 0.15 * (t * 7.0 + p.life.seed + pc.x as f64).sin();
                lamp(((x + pc.x) * 16 + 8) as f64, ((y + pc.y) * 16 + high) as f64, 28.0, [255.0, 200.0, 110.0], 0.45 * dark * flicker);
            }
        }
        for (x, y, _) in w.square.map(|s| town::bulbs((s.x, s.y), total)).into_iter().flatten() {
            lamp(x as f64, y as f64, 10.0, [255.0, 210.0, 130.0], 0.35 * dark);
        }
    }
    if let Some(k) = w.usage.sunrise_at.map(|at| (t - at) / 3.0).filter(|k| (0.0..1.0).contains(k)) {
        let mid = v.x + v.w * (k * 1.4 - 0.2);
        add(f, whole, [255.0, 220.0, 150.0], |x, _| 0.35 * (1.0 - k) * (1.0 - (x - mid).abs() / (v.w * 0.3)));
    }
}
