//! What moves in the garden: mochis walking, building and visiting, token seeds flying, helpers
//! coming and going, the weather, and the camera that keeps it all in view. Positions are world
//! pixels (16 to a tile); `t` is the garden's clock in seconds, `ms` the time of day.

use std::f64::consts::PI;

use crate::art::desk::Typewriter;
use crate::land::{self, SQUARE_H, SQUARE_W, Taken, crop_stage, pick_crop};
use crate::plot::{Activity, Bubble, Crop, PLOT_H, PLOT_W, Plot, Spot, WORLD_COLS, WORLD_ROWS, Week};
use crate::raster::{Ink, rgb};
use crate::rng::Rng;
use crate::sprites::{FLAVOURS, flavour};
use crate::tools;
use crate::usage::Usage;

pub const TILE: f64 = 16.0;
const SEED_GRAVITY: f64 = 420.0;
/// Seeds a second while a mochi works, even between token reads.
const SEED_TRICKLE: f64 = 1.2;
/// Above the trickle, one seed per this many tokens, up to so many a second.
const TOKENS_PER_SEED: f64 = 120.0;
const SEED_RATE_MAX: f64 = 40.0;
/// Most seeds alive at once across the garden.
const SEED_CAP: usize = 700;
/// Seconds between an idle mochi's visits, on average.
const VISIT_EVERY: f64 = 45.0;
/// A helper still counts as busy this long after its last tool use...
pub const HELPER_BUSY: f64 = 25.0;
/// ...and goes home by itself after this long with none (its subagent died without a word).
pub const HELPER_STALE: f64 = 45.0 * 60.0;
/// Device pixels per art pixel.
const ZOOM: (f64, f64) = (3.0, 12.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sound {
    /// a seed popping out of a mochi of this flavour (its place in the order), working this hard
    Seed { flavour: usize, high: bool, effort: f64 },
    Bloom,
    Streak(u32),
    Dig { wood: bool },
    Gift,
    Throw,
    Merge,
    /// its typewriter
    Key,
    Bell,
}

/// Where a visiting mochi is off to.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    /// a neighbour's plot, or the town square
    to: Option<String>,
    dx: f64,
    until: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mochi {
    pub x: f64,
    pub y: f64,
    to: (f64, f64),
    pub phase: f64,
    /// footprints: where and when
    pub prints: Vec<(f64, f64, f64)>,
    pub walking: bool,
    last_hop: i64,
    wait: Option<(f64, f64)>,
    visit: Option<Visit>,
    /// building: since when, and how far through the last bounce
    job: Option<(f64, f64)>,
    pub dig_hop: f64,
    pub pop: Option<f64>,
    pub greet_at: Option<f64>,
    pub heart_at: Option<f64>,
    pub dressed_at: Option<f64>,
    pub ate: Option<(f64, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Thrown,
    Working,
    Returning,
}

/// A subagent: a tiny piece of its parent, working beside the plot.
#[derive(Clone, Debug, PartialEq)]
pub struct Helper {
    pub id: String,
    pub label: String,
    pub doing: Option<String>,
    pub state: Out,
    pub x: f64,
    pub y: f64,
    slot: usize,
    to: (f64, f64),
    v: (f64, f64),
    land: f64,
    pub last_work: f64,
    pub popped_at: Option<f64>,
    pub pop: Option<f64>,
    pub phase: f64,
    pub seed: f64,
    acc: f64,
    tokens: f64,
}

/// What a session is doing right now. None of it is kept between launches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Life {
    pub m: Option<Mochi>,
    /// a number of its own, so mochis don't all bob together
    pub seed: f64,
    /// tokens waiting to be paid out as seeds
    pub bank: f64,
    pub burst: f64,
    pub effort: f64,
    acc: f64,
    /// how much of its desk is built, while the first answer is written
    pub build: f64,
    pub helpers: Vec<Helper>,
    /// subagents finished since the last prompt: their id and what they did
    pub done_helpers: Vec<(String, String)>,
    pub pending_agents: Vec<String>,
    /// crops on their way to a neighbour: the plot, and what
    pub errands: Vec<(String, String)>,
    pub typewriter: Typewriter,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SeedState {
    Fly,
    Ground { at: f64 },
    Sink { at: f64 },
}

#[derive(Clone, Debug)]
pub struct Seed {
    pub x: f64,
    pub y: f64,
    v: (f64, f64),
    to: (f64, f64),
    pub ink: Ink,
    /// a hot streak's sparkle trail
    pub trail: Option<Vec<(f64, f64, f64)>>,
    plot: String,
    land: f64,
    rest: f64,
    pub state: SeedState,
}

/// Dust from a mochi at work.
#[derive(Clone, Debug)]
pub struct Dust {
    pub x: f64,
    pub y: f64,
    v: (f64, f64),
    age: f64,
    pub ink: Ink,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Petal,
    Butterfly,
    Leaf,
    Snow,
    Firefly,
}

/// Something in the air.
#[derive(Clone, Debug)]
pub struct Mote {
    pub kind: Kind,
    pub x: f64,
    pub y: f64,
    pub age: f64,
    pub phase: f64,
    pub f: f64,
    v: (f64, f64),
    sway: f64,
    life: f64,
    pub ink: Ink,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The view: `x`, `y` is the world pixel at its top left; `zoom` is points per art pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
}

pub struct World {
    pub plots: Vec<Plot>,
    pub square: Option<Spot>,
    pub week: Option<Week>,
    pub usage: Usage,
    pub seeds: Vec<Seed>,
    pub dust: Vec<Dust>,
    pub motes: Vec<Mote>,
    pub cam: Camera,
    /// the window's garden in points, and its device pixels per point
    pub view: (f64, f64),
    pub scale: f64,
    pub sounds: Vec<Sound>,
    /// something worth saving has changed
    pub dirty: bool,
    pub party_at: Option<f64>,
    /// the plot of the session in front
    pub looking_at: Option<String>,
    pub rng: Rng,
    active: bool,
    cam_moving: bool,
    square_check: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

pub fn season(week_left: f64) -> Season {
    match week_left {
        w if w > 0.7 => Season::Spring,
        w if w > 0.45 => Season::Summer,
        w if w > 0.2 => Season::Autumn,
        _ => Season::Winter,
    }
}

/// 0 by day, up to 1 at the end of the 5-hour window.
pub fn night(five_left: f64) -> f64 {
    ((0.2 - five_left) / 0.2).clamp(0.0, 1.0)
}

/// Where a plot's mochi sits: in front of its desk (asleep, slumped a little lower).
pub fn home(p: &Plot) -> Option<(f64, f64)> {
    let (x, y) = (p.x? as f64 * TILE, p.y? as f64 * TILE);
    Some((x + 18.0, y + if asleep(p) { 37.0 } else { 33.0 }))
}

/// Where a plot's desk stands: its bottom left, in world pixels.
pub fn desk_at(x: i32, y: i32) -> (i32, i32) {
    (x * 16 + 4, y * 16 + 40)
}

/// An open tab whose claude has stopped (not one walking in or packing up).
pub fn asleep(p: &Plot) -> bool {
    !p.live && !matches!(p.activity, Activity::Arriving | Activity::Leaving)
}

pub fn at_home(p: &Plot) -> bool {
    p.life.m.as_ref().zip(home(p)).is_some_and(|(m, h)| !m.walking && (m.x - h.0).hypot(m.y - h.1) < 1.0)
}

fn step_to(from: (f64, f64), to: (f64, f64), step: f64) -> (f64, f64) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let d = dx.hypot(dy);
    if d <= step { to } else { (from.0 + dx / d * step, from.1 + dy / d * step) }
}

/// The throw that leaves `from` and lands on `to` after `time`.
fn arc(from: (f64, f64), to: (f64, f64), time: f64) -> (f64, f64) {
    ((to.0 - from.0) / time, (to.1 - from.1 - 0.5 * SEED_GRAVITY * time * time) / time)
}

impl World {
    pub fn new(plots: Vec<Plot>, square: Option<Spot>, week: Option<Week>, usage: Usage, seed: u64) -> World {
        let mut w = World {
            plots, square, week, usage,
            seeds: vec![], dust: vec![], motes: vec![], sounds: vec![],
            cam: Camera { x: 0.0, y: 0.0, zoom: 5.0 }, view: (1050.0, 900.0), scale: 2.0,
            dirty: false, party_at: None, looking_at: None, rng: Rng::new(seed), active: false, cam_moving: false, square_check: -1e9,
        };
        for i in 0..w.plots.len() {
            w.plots[i].life.seed = w.rng.next() * 6.0;
        }
        w.cam = w.aim();
        w
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.plots.iter().position(|p| p.id == id)
    }

    pub fn total(&self) -> f64 {
        self.plots.iter().map(|p| p.tokens).sum()
    }

    pub fn viewed(&self) -> Rect {
        Rect { x: self.cam.x, y: self.cam.y, w: self.view.0 / self.cam.zoom, h: self.view.1 / self.cam.zoom }
    }

    /// Is anything moving, or about to? Then it's drawn at the full rate.
    pub fn busy(&self, t: f64) -> bool {
        let lately = |at: Option<f64>, s: f64| at.is_some_and(|at| t - at < s);
        self.active || self.cam_moving || !self.seeds.is_empty() || !self.dust.is_empty() || lately(self.party_at, 4.0) || lately(self.usage.sunrise_at, 3.0) || lately(self.usage.spring_at, 6.0)
    }

    /// The first prompt: the session gets a place of its own.
    pub fn settle(&mut self, i: usize) {
        let spot = land::place(&self.plots, self.square, &self.plots[i], &mut self.rng);
        (self.plots[i].x, self.plots[i].y) = (Some(spot.x), Some(spot.y));
    }

    /// Put its mochi in the garden: at home, or walking in from the left edge of the view.
    pub fn enter(&mut self, i: usize, walking_in: bool) {
        let v = self.viewed();
        let at = if walking_in { Some((v.x - 14.0, v.y + v.h * (0.4 + self.rng.next() * 0.2))) } else { home(&self.plots[i]) };
        if let Some((x, y)) = at {
            self.plots[i].life.m = Some(Mochi { x, y, to: (x, y), ..Mochi::default() });
        }
    }

    // The camera ------------------------------------------------------------------------------

    /// Frame every garden with a margin, at the largest whole zoom that fits, so a lone first
    /// mochi fills the view and a big garden eases out to show it all.
    fn aim(&self) -> Camera {
        let (w, h) = (WORLD_COLS as f64 * TILE, WORLD_ROWS as f64 * TILE);
        let mut b: Option<[i32; 4]> = None;
        let mut add = |r: [i32; 4]| b = Some(b.map_or(r, |b| [b[0].min(r[0]), b[1].min(r[1]), b[2].max(r[2]), b[3].max(r[3])]));
        let placed: Vec<(&Plot, i32, i32)> = self.plots.iter().filter(|p| !p.away).filter_map(|p| Some((p, p.x?, p.y?))).collect();
        for (p, x, y) in &placed {
            for (tx, ty) in land::land(&p.pieces).into_keys() {
                add([x + tx, y + ty - 1, x + tx + 1, y + ty + 2]);
            }
            // its sign and tall things stand above, helpers line up below, a named mochi's sign runs wider
            add([*x, y - 1, x + PLOT_W + if p.name.is_some() { 2 } else { 0 }, y + PLOT_H + 1]);
        }
        if let Some(s) = self.square {
            add([s.x, s.y - 1, s.x + SQUARE_W, s.y + SQUARE_H]);
        }
        let [x0, y0, x1, y1] = b.map_or([w / 2.0 - 48.0, h / 2.0 - 32.0, w / 2.0 + 48.0, h / 2.0 + 32.0], |b| b.map(|v| v as f64 * TILE));
        // snug around a lone plot, roomier as the garden grows
        let n = placed.len() as f64;
        let (mx, my) = ((1.5 + (n * 0.5).min(2.5)) * TILE, (1.0 + (n * 0.3).min(1.5)) * TILE);
        let fit = (self.view.0 * self.scale / (x1 - x0 + 2.0 * mx)).min(self.view.1 * self.scale / (y1 - y0 + 2.0 * my));
        // whole device pixels per art pixel, so the art stays crisp on any screen
        let zoom = fit.floor().clamp(ZOOM.0, ZOOM.1) / self.scale;
        let (vw, vh) = (self.view.0 / zoom, self.view.1 / zoom);
        Camera { x: ((x0 + x1) / 2.0 - vw / 2.0).min(w - vw).max(0.0), y: ((y0 + y1) / 2.0 - vh / 2.0).min(h - vh).max(0.0), zoom }
    }

    /// The view changed size: look at the garden afresh, with no easing.
    pub fn resize(&mut self, view: (f64, f64), scale: f64) {
        if (self.view, self.scale) != (view, scale) {
            (self.view, self.scale) = (view, scale);
            self.cam = self.aim();
        }
    }

    fn move_camera(&mut self, dt: f64) {
        let (to, c, (vw, vh)) = (self.aim(), self.cam, self.view);
        let k = 1.0 - (-dt * 2.2).exp();
        // ease the zoom, keeping the centre steady while it changes
        let mid = |c: Camera| (c.x + vw / c.zoom / 2.0, c.y + vh / c.zoom / 2.0);
        let (from, want) = (mid(c), mid(to));
        let mut zoom = c.zoom + (to.zoom - c.zoom) * k;
        if (zoom - to.zoom).abs() < 0.001 {
            zoom = to.zoom;
        }
        let now = (from.0 + (want.0 - from.0) * k, from.1 + (want.1 - from.1) * k);
        self.cam = Camera { x: now.0 - vw / zoom / 2.0, y: now.1 - vh / zoom / 2.0, zoom };
        self.cam_moving = zoom != to.zoom || (want.0 - now.0).abs() + (want.1 - now.1).abs() > 0.05;
    }

    /// Whose mochi or garden is at this point of the view?
    pub fn at(&self, x: f64, y: f64) -> Option<usize> {
        let (x, y) = (self.cam.x + x / self.cam.zoom, self.cam.y + y / self.cam.zoom);
        let here = || self.plots.iter().enumerate().filter(|(_, p)| !p.away);
        let mochi = here().find(|(_, p)| p.life.m.as_ref().is_some_and(|m| (x - m.x - 6.0).abs() < 9.0 && (y - m.y - 5.0).abs() < 9.0));
        let tile = ((x / TILE).floor() as i32, (y / TILE).floor() as i32);
        mochi.or_else(|| here().find(|(_, p)| p.x.zip(p.y).is_some_and(|(px, py)| land::land(&p.pieces).contains_key(&(tile.0 - px, tile.1 - py))))).map(|(i, _)| i)
    }

    // Moving on -------------------------------------------------------------------------------

    pub fn update(&mut self, dt: f64, t: f64, ms: f64) {
        self.move_camera(dt);
        self.active = false;
        if t - self.square_check > 1.0 {
            self.square_check = t;
            self.ensure_square();
        }
        let mut gone = false;
        for i in 0..self.plots.len() {
            if self.plots[i].away {
                continue;
            }
            if self.plots[i].life.m.is_none() {
                self.enter(i, false);
            }
            if self.plots[i].life.m.is_none() {
                continue;
            }
            gone |= self.walk(i, dt, t);
            let p = &mut self.plots[i];
            // the desk goes up while the first answer is being written
            let still = p.life.m.as_ref().is_some_and(|m| !m.walking);
            if p.built {
                p.life.build = 1.0;
            } else if p.x.is_some() && still && p.activity == Activity::Working {
                p.life.build = (p.life.build + dt * 0.06).min(0.9);
            }
            self.type_on(i, dt, t);
            self.pop_seeds(i, dt, t, ms);
            self.move_helpers(i, dt, t, ms);
        }
        if gone {
            self.dirty = true;
        }
        self.move_seeds(dt, t, ms);
        for d in &mut self.dust {
            d.age += dt;
            d.v.1 += 160.0 * dt;
            d.x += d.v.0 * dt;
            d.y += d.v.1 * dt;
        }
        self.dust.retain(|d| d.age < 0.45);
        self.usage.check_resets(ms / 1000.0, t);
        self.weather(dt, t, ms);
    }

    /// Move one mochi. True when it has walked off, its garden packed away.
    fn walk(&mut self, i: usize, dt: f64, t: f64) -> bool {
        let leaving = self.plots[i].activity == Activity::Leaving;
        let placed = self.plots[i].x.is_some();
        let job = if placed && !leaving { self.job(i) } else { None };
        let visit = if placed && !leaving && job.is_none() { self.visit(i, dt, t) } else { None };
        let v = self.viewed();
        let spare = (v.x + v.w * (0.35 + self.rng.next() * 0.3), v.y + v.h * (0.4 + self.rng.next() * 0.2));
        let p = &mut self.plots[i];
        let home = home(p);
        let Some(m) = &mut p.life.m else { return false };
        // Off the left edge when its session has ended; else a job, a visit, or home; before it
        // has a plot, a waiting spot in the middle of the view.
        m.to = if leaving {
            (m.to.0.min(v.x - 16.0), m.y)
        } else {
            job.as_ref().map(|j| j.at()).or(visit).or(home).unwrap_or_else(|| *m.wait.get_or_insert(spare))
        };
        let far = (m.to.0 - m.x).hypot(m.to.1 - m.y);
        if leaving && far <= 0.5 {
            p.away = true;
            p.life.m = None;
            p.activity = Activity::Sleep;
            return true;
        }
        m.walking = far > 0.5;
        if m.walking {
            (m.x, m.y) = step_to((m.x, m.y), m.to, if leaving { 44.0 } else { 26.0 } * dt); // off home briskly
            m.phase += dt * 9.0;
            let hop = (m.phase / PI).floor() as i64;
            if hop != m.last_hop {
                m.last_hop = hop;
                m.prints.push((m.x + 6.0, m.y + 11.0, t));
            }
        }
        m.prints.retain(|f| t - f.2 < 6.0);
        let still = !m.walking;
        self.active |= !still || job.is_some() || matches!(p.activity, Activity::Working | Activity::Arriving) || !p.life.helpers.is_empty();
        match job {
            Some(j) if still => self.work(i, j, dt, t),
            _ => {}
        }
        false
    }

    /// A working mochi at its desk types, faster when it's working hard.
    fn type_on(&mut self, i: usize, dt: f64, t: f64) {
        let p = &self.plots[i];
        let Some((x, y)) = p.x.zip(p.y) else { return };
        let typing = (p.built && p.live && p.activity == Activity::Working && at_home(p)).then_some(p.life.effort);
        let (x, y) = desk_at(x, y);
        let heard = self.plots[i].life.typewriter.update(typing, x, y, dt, t, || self.rng.next());
        if heard.key {
            self.sounds.push(Sound::Key);
        }
        if heard.bell {
            self.sounds.push(Sound::Bell);
        }
    }

    fn job(&mut self, i: usize) -> Option<Job> {
        let p = &self.plots[i];
        if !p.live || !p.built {
            return None;
        }
        // the oldest piece still waiting to be built; it goes even mid-answer
        if let Some((n, pc)) = p.pieces.iter().enumerate().find(|(_, q)| q.b < 1.0) {
            let (w, h) = crate::art::pieces::def(&pc.k).map_or((1, 1), |d| d.size);
            let (x, y) = ((p.x? + pc.x) as f64 * TILE + w as f64 * TILE / 2.0 - 6.0, (p.y? + pc.y + h - 1) as f64 * TILE + 4.0);
            return Some(Job::Build { piece: n, at: (x, y) }); // at the piece's front edge
        }
        let (to, kind) = p.life.errands.first()?.clone();
        let n = self.find(&to);
        if let Some(m) = n.map(|n| &self.plots[n]).filter(|o| !o.away && o.activity != Activity::Leaving).and_then(|o| o.life.m.as_ref()) {
            return Some(Job::Gift { to: n?, kind, at: (m.x + 13.0, m.y + 2.0) });
        }
        // they left the garden: it waits for them with their things
        let from = tools::mochi_name(&self.plots[i]);
        if let Some(n) = n {
            tools::receive(&mut self.plots[n], from, kind);
        }
        self.plots[i].life.errands.remove(0);
        self.dirty = true;
        None
    }

    fn work(&mut self, i: usize, job: Job, dt: f64, t: f64) {
        match job {
            Job::Gift { to, kind, .. } => {
                // handed over: hearts all round
                let from = tools::mochi_name(&self.plots[i]);
                tools::receive(&mut self.plots[to], from, kind);
                self.plots[i].life.errands.remove(0);
                for n in [i, to] {
                    if let Some(m) = &mut self.plots[n].life.m {
                        m.greet_at = Some(t);
                    }
                }
                self.sounds.push(Sound::Gift);
                self.dirty = true;
            }
            Job::Build { piece, .. } => {
                let Plot { pieces, life, .. } = &mut self.plots[i];
                let (pc, Some(m)) = (&mut pieces[piece], &mut life.m) else { return };
                let (since, last) = *m.job.get_or_insert((t, 0.0));
                // bigger things take longer
                pc.b = (pc.b + dt / (0.9 + land::cost(&pc.k) as f64 / 40.0 * 0.3).min(6.0)).min(1.0);
                // a bounce every 0.32 s, throwing up dust as it lands
                let ph = ((t - since) % 0.32) / 0.32;
                m.dig_hop = ((ph * PI).sin() * 3.0).round();
                if ph < last {
                    let ground = land::is_ground(&pc.k);
                    let inks = match pc.k.as_str() {
                        "rock" | "cobble" | "well" | "path" => [rgb(0xc9c2b0), rgb(0x8d8b86)],
                        _ if ground => [rgb(0x6f5238), rgb(0xa07f5c)],
                        _ => [rgb(0xc48d55), rgb(0xa0703f)],
                    };
                    for _ in 0..4 {
                        let r = &mut self.rng;
                        self.dust.push(Dust { x: m.x + 6.0 + (r.next() - 0.5) * 8.0, y: m.y + 10.0, v: ((r.next() - 0.5) * 40.0, -30.0 - r.next() * 30.0), age: 0.0, ink: *r.pick(&inks) });
                    }
                    self.sounds.push(Sound::Dig { wood: !ground });
                }
                m.job = Some((since, ph));
                if pc.b >= 1.0 {
                    if pc.k == "soil" && pc.crop.is_none() {
                        pc.crop = Some(Crop { k: pick_crop(&mut self.rng).into(), w: 0, wet: None, grew: None });
                    }
                    (m.job, m.dig_hop) = (None, 0.0);
                    self.dirty = true;
                }
            }
        }
    }

    /// A mochi with nothing to do now and then wanders off to a neighbour or the town square,
    /// stays a few seconds with little hearts, and heads home. A prompt calls it straight back.
    fn visit(&mut self, i: usize, dt: f64, t: f64) -> Option<(f64, f64)> {
        let p = &self.plots[i];
        let idle = p.live && p.activity == Activity::Idle && p.built;
        let visit = p.life.m.as_ref()?.visit.clone().filter(|_| idle);
        let can_host = |o: &Plot| !o.away && o.x.is_some() && o.life.m.is_some() && o.activity != Activity::Leaving;
        let mut v = match visit {
            Some(v) => v,
            None => {
                let wants = idle && at_home(p) && self.rng.chance(dt / VISIT_EVERY);
                let mut choices: Vec<Option<String>> = self.plots.iter().enumerate().filter(|(n, o)| *n != i && can_host(o)).map(|(_, o)| Some(o.id.clone())).collect();
                choices.extend(self.square.map(|_| None));
                if !wants || choices.is_empty() {
                    self.plots[i].life.m.as_mut()?.visit = None;
                    return None;
                }
                Visit { to: self.rng.pick(&choices).clone(), dx: self.rng.next() * 10.0 - 5.0, until: None }
            }
        };
        let host = v.to.as_ref().and_then(|id| self.find(id)).filter(|n| can_host(&self.plots[*n]));
        let at = match (&v.to, host, self.square) {
            (Some(_), Some(n), _) => self.plots[n].life.m.as_ref().map(|m| (m.x + 13.0 + v.dx * 0.4, m.y + 2.0)),
            (None, _, Some(s)) => Some(((s.x + 3) as f64 * TILE + v.dx * 2.0, (s.y + 2) as f64 * TILE + 4.0)),
            _ => None, // the neighbour packed up and left: head home
        };
        let linger = 5.0 + self.rng.next() * 4.0;
        let m = self.plots[i].life.m.as_mut()?;
        m.visit = None;
        let at = at?;
        if (m.x - at.0).hypot(m.y - at.1) < 1.5 {
            m.heart_at = Some(t);
            if v.until.is_none() {
                v.until = Some(t + linger);
                // the neighbour says hi back
                if let Some(h) = host.and_then(|n| self.plots[n].life.m.as_mut()) {
                    h.greet_at = Some(t);
                }
            }
            if v.until.is_some_and(|u| t > u) {
                return None;
            }
        }
        self.plots[i].life.m.as_mut()?.visit = Some(v);
        Some(at)
    }

    // Token seeds -----------------------------------------------------------------------------

    /// Pay the bank out as seeds: a third of it a second, never slower than 60 tokens a second.
    fn pop_seeds(&mut self, i: usize, dt: f64, t: f64, ms: f64) {
        let p = &mut self.plots[i];
        let level = p.streak_level(ms);
        let (working, live) = (p.live && p.activity == Activity::Working, p.live);
        let l = &mut p.life;
        let placed = p.x.is_some() && l.m.as_ref().is_some_and(|m| !m.walking);
        if !live {
            l.bank = 0.0;
        }
        let mut flow = 0.0;
        if placed && l.bank > 0.0 {
            let pay = l.bank.min((l.bank * dt / 3.0).max(60.0 * dt));
            l.bank -= pay;
            flow = if dt > 0.0 { pay / dt } else { 0.0 };
        }
        // a hot streak pops more seeds per token
        let trickle = if working { SEED_TRICKLE } else { 0.0 };
        let rate = if placed { trickle + (flow * (1.0 + 0.25 * level as f64) / TOKENS_PER_SEED).min(SEED_RATE_MAX) } else { 0.0 };
        l.effort += (rate - l.effort) * (dt * 3.0).min(1.0);
        let burst = if placed { std::mem::take(&mut l.burst) } else { 0.0 };
        l.acc += rate * dt + burst;
        while self.plots[i].life.acc >= 1.0 {
            let l = &mut self.plots[i].life;
            l.acc -= 1.0;
            let from = l.m.as_mut().map(|m| { m.pop = Some(t); (m.x + 6.0, m.y + 1.0) });
            let effort = l.effort;
            if let Some(from) = from {
                self.throw_seed(i, from, t, level);
            }
            let flavour = FLAVOURS.iter().position(|f| f.name == self.plots[i].flavour).unwrap_or(0);
            self.sounds.push(Sound::Seed { flavour, high: level >= 2, effort });
        }
    }

    fn throw_seed(&mut self, i: usize, from: (f64, f64), t: f64, level: u32) {
        if self.seeds.len() >= SEED_CAP {
            return;
        }
        let Some(to) = self.landing(i) else { return };
        let (r, f) = (&mut self.rng, flavour(&self.plots[i].flavour));
        let time = 0.6 + r.next() * 0.35;
        // mostly gold with the mochi's colour; on a streak almost all gold, then every flavour
        let k = r.next();
        let ink = if level >= 3 && k < 0.6 { r.pick(&FLAVOURS).body } else if k < if level >= 1 { 0.8 } else { 0.55 } { rgb(0xffd45c) } else if k < 0.9 { f.body } else { rgb(0xfff6d8) };
        self.seeds.push(Seed { x: from.0, y: from.1, v: arc(from, to, time), to, ink, trail: (level >= 2).then(Vec::new), plot: self.plots[i].id.clone(), land: t + time, rest: 0.35 + r.next() * 0.5, state: SeedState::Fly });
    }

    /// Mostly on soil (that's what it grows), otherwise on or around the garden, never the desk.
    fn landing(&mut self, i: usize) -> Option<(f64, f64)> {
        let (p, r) = (&self.plots[i], &mut self.rng);
        let soil: Vec<(i32, i32)> = p.pieces.iter().filter(|q| q.k == "soil" && q.b >= 1.0).map(|q| (q.x, q.y)).collect();
        let (tx, ty) = if !soil.is_empty() && r.chance(0.7) {
            *r.pick(&soil)
        } else {
            let land = land::land(&p.pieces);
            let tiles: Vec<_> = land.keys().copied().collect();
            let (x, y) = *r.pick(&tiles);
            let near = (x + (r.next() * 3.0) as i32 - 1, y + (r.next() * 3.0) as i32 - 1);
            if land.get(&near).is_some_and(|h| h.desk) { (3 + (r.next() * 2.0) as i32, (r.next() * 3.0) as i32) } else { near }
        };
        Some(((p.x? + tx) as f64 * TILE + 3.0 + r.next() * 9.0, (p.y? + ty) as f64 * TILE + 3.0 + r.next() * 9.0))
    }

    fn move_seeds(&mut self, dt: f64, t: f64, ms: f64) {
        let mut sunk = Vec::new();
        for s in &mut self.seeds {
            match s.state {
                SeedState::Fly => {
                    s.v.1 += SEED_GRAVITY * dt;
                    s.x += s.v.0 * dt;
                    s.y += s.v.1 * dt;
                    if let Some(trail) = &mut s.trail {
                        trail.push(((s.x + 1.0).round(), (s.y + 1.0).round(), t));
                        if trail.len() > 6 {
                            trail.remove(0);
                        }
                    }
                    if t >= s.land {
                        (s.x, s.y) = s.to;
                        s.state = SeedState::Ground { at: t };
                    }
                }
                SeedState::Ground { at } if t - at > 0.15 + s.rest => {
                    s.state = SeedState::Sink { at: t };
                    sunk.push((s.plot.clone(), s.to));
                }
                _ => {}
            }
        }
        self.seeds.retain(|s| !matches!(s.state, SeedState::Sink { at } if t - at >= 0.45));
        for (id, at) in sunk {
            self.absorb(&id, at, t, ms);
        }
    }

    fn absorb(&mut self, id: &str, at: (f64, f64), t: f64, ms: f64) {
        let Some(i) = self.find(id) else { return };
        let p = &mut self.plots[i];
        let hot = p.streak_level(ms) >= 2;
        let Some((px, py)) = p.x.zip(p.y) else { return };
        let tile = ((at.0 / TILE).floor() as i32 - px, (at.1 / TILE).floor() as i32 - py);
        let here = land::land(&p.pieces).get(&tile).copied().unwrap_or_default();
        if here.desk {
            return;
        }
        self.dirty = true;
        let Some(n) = here.ground else {
            // bare grass sprouts wildflowers
            *p.wild.entry(format!("{},{}", tile.0, tile.1)).or_default() += 1;
            return;
        };
        let pc = &mut p.pieces[n];
        if pc.k != "soil" || pc.b < 1.0 {
            return;
        }
        let fresh = pick_crop(&mut self.rng);
        let c = pc.crop.get_or_insert_with(|| Crop { k: fresh.into(), w: 0, wet: None, grew: None });
        let before = crop_stage(c.w);
        c.w += 1;
        c.wet = Some(t);
        let ripe = crop_stage(c.w) == 4;
        if crop_stage(c.w) > before {
            c.grew = Some(t);
            if ripe {
                self.sounds.push(Sound::Bloom);
                if let Some(w) = &mut self.week {
                    w.ripe += 1;
                }
            }
        }
        // a hot streak can turn a ripe crop into something rare
        if ripe && hot && c.k != "gold" && c.k != "crystal" && self.rng.chance(0.02) {
            c.k = if self.rng.chance(0.5) { "gold" } else { "crystal" }.into();
            c.grew = Some(t);
            self.sounds.push(Sound::Bloom);
        }
    }

    // Helpers ---------------------------------------------------------------------------------

    /// A session sent out a subagent: its mochi pinches off a piece of itself and throws it.
    pub fn send_out(&mut self, i: usize, id: &str, kind: Option<&str>, t: f64) {
        let seed = self.rng.next() * 6.0;
        let p = &mut self.plots[i];
        let (Some(px), Some(py), l) = (p.x, p.y, &mut p.life) else { return };
        let Some(m) = &mut l.m else { return };
        if l.helpers.iter().any(|h| h.id == id) {
            return;
        }
        let said = if l.pending_agents.is_empty() { None } else { Some(l.pending_agents.remove(0)) };
        let label = said.or(kind.map(String::from)).unwrap_or_else(|| "helper".into());
        // they line up just below their parent's plot, in the first free place
        let slot = (0..).find(|n| l.helpers.iter().all(|h| h.slot != *n)).unwrap_or(0);
        let to = (px as f64 * TILE + 4.0 + (slot % 8) as f64 * 11.0, (py + PLOT_H) as f64 * TILE + 1.0 + (slot / 8) as f64 * 10.0);
        let from = (m.x + 3.0, m.y - 2.0);
        l.helpers.push(Helper { id: id.into(), label, doing: None, state: Out::Thrown, x: from.0, y: from.1, slot, to, v: arc(from, to, 0.75), land: t + 0.75, last_work: t, popped_at: None, pop: None, phase: 0.0, seed, acc: 0.0, tokens: 0.0 });
        m.pop = Some(t);
        self.sounds.push(Sound::Throw);
    }

    pub fn helper_worked(&mut self, i: usize, id: &str, doing: Option<String>, t: f64) {
        if let Some(h) = self.plots[i].life.helpers.iter_mut().find(|h| h.id == id) {
            (h.last_work, h.doing) = (t, doing.or(h.doing.take()));
        }
    }

    /// Its subagent finished: it heads home with its tokens.
    pub fn helper_done(&mut self, i: usize, id: &str, tokens: f64) {
        let l = &mut self.plots[i].life;
        let Some(h) = l.helpers.iter_mut().find(|h| h.id == id) else {
            return self.add_agent_tokens(i, tokens); // it never showed (the app opened mid-run)
        };
        (h.state, h.tokens) = (Out::Returning, tokens);
        // finished, but its conversation can still be read until the next prompt
        l.done_helpers.retain(|d| d.0 != id);
        l.done_helpers.push((id.into(), h.label.clone()));
        let extra = l.done_helpers.len().saturating_sub(8);
        l.done_helpers.drain(..extra);
    }

    /// Send a helper home if it's still out, keeping any tokens it was already given.
    pub fn helper_ended(&mut self, i: usize, id: &str) {
        if self.plots[i].life.helpers.iter().any(|h| h.id == id && h.state != Out::Returning) {
            self.helper_done(i, id, 0.0);
        }
    }

    /// Subagents' tokens live in their own transcripts, so they're counted beside the main ones.
    fn add_agent_tokens(&mut self, i: usize, n: f64) {
        if n > 0.0 {
            let p = &mut self.plots[i];
            p.agent_tokens = Some(p.agent_tokens.unwrap_or(0.0) + n);
            p.tokens += n;
            p.life.bank += n;
            self.note_week(i, n);
            self.dirty = true;
        }
    }

    pub fn note_week(&mut self, i: usize, n: f64) {
        let id = self.plots[i].id.clone();
        let w = self.week.get_or_insert_default();
        w.tokens += n;
        *w.per.entry(id.clone()).or_default() += n;
        if !w.sessions.contains(&id) {
            w.sessions.push(id);
        }
    }

    fn move_helpers(&mut self, i: usize, dt: f64, t: f64, ms: f64) {
        let (mut stale, mut seeds, mut home) = (Vec::new(), Vec::new(), Vec::new());
        let l = &mut self.plots[i].life;
        for h in &mut l.helpers {
            match h.state {
                Out::Thrown => {
                    h.v.1 += SEED_GRAVITY * dt;
                    h.x += h.v.0 * dt;
                    h.y += h.v.1 * dt;
                    if t >= h.land {
                        ((h.x, h.y), h.state, h.popped_at) = (h.to, Out::Working, Some(t));
                    }
                }
                Out::Working if t - h.last_work > HELPER_STALE => stale.push(h.id.clone()),
                // busy while its subagent uses tools: a little trickle of its own seeds
                Out::Working if t - h.last_work < HELPER_BUSY => {
                    h.acc += dt * 1.5;
                    while h.acc >= 1.0 {
                        h.acc -= 1.0;
                        h.pop = Some(t);
                        seeds.push((h.x + 3.0, h.y));
                    }
                }
                Out::Working => {}
                Out::Returning => {
                    let Some(m) = &mut l.m else { continue };
                    let to = (m.x + 3.0, m.y + 3.0);
                    if (to.0 - h.x).hypot(to.1 - h.y) < 2.0 {
                        m.pop = Some(t);
                        home.push((h.id.clone(), h.tokens));
                    } else {
                        (h.x, h.y) = step_to((h.x, h.y), to, 34.0 * dt);
                        h.phase += dt * 12.0;
                    }
                }
            }
        }
        l.helpers.retain(|h| home.iter().all(|(id, _)| *id != h.id));
        let level = self.plots[i].streak_level(ms);
        seeds.into_iter().for_each(|from| self.throw_seed(i, from, t, level));
        stale.iter().for_each(|id| self.helper_done(i, id, 0.0));
        for (_, tokens) in home {
            self.add_agent_tokens(i, tokens);
            self.sounds.push(Sound::Merge);
        }
    }

    // Town and weather ------------------------------------------------------------------------

    /// The town square appears once there are a couple of gardens (or plenty of tokens), in the
    /// nearest free spot among them.
    fn ensure_square(&mut self) {
        let placed: Vec<(f64, f64)> = self.plots.iter().filter(|p| !p.away).filter_map(|p| Some((p.x? as f64 + 1.5, p.y? as f64 + 1.5))).collect();
        if self.square.is_some() || placed.is_empty() || placed.len() < 2 && self.total() < 300e3 {
            return;
        }
        // two tiles clear of every garden, since they grow
        let taken = Taken::around(&self.plots, None, None, 2);
        let n = placed.len() as f64;
        let (mx, my) = (placed.iter().map(|p| p.0).sum::<f64>() / n, placed.iter().map(|p| p.1).sum::<f64>() / n);
        let clear = |s: &Spot| (0..SQUARE_W * SQUARE_H).all(|i| !taken.at(s.x + i % SQUARE_W, s.y + i / SQUARE_W));
        let far = |s: &Spot| (s.x as f64 + SQUARE_W as f64 / 2.0 - mx).hypot((s.y as f64 + SQUARE_H as f64 / 2.0 - my) * 1.3);
        let spots = (2..WORLD_ROWS - SQUARE_H - 2).flat_map(|y| (2..WORLD_COLS - SQUARE_W - 2).map(move |x| Spot { x, y }));
        self.square = spots.filter(clear).min_by(|a, b| far(a).total_cmp(&far(b)));
        self.dirty |= self.square.is_some();
    }

    /// Petals in spring, the odd butterfly in summer, leaves in autumn, snow in winter, fireflies
    /// at night; a flurry of petals when the week resets.
    fn weather(&mut self, dt: f64, t: f64, ms: f64) {
        let v = self.viewed(); // only where you're looking
        let (season, night) = (season(self.usage.week_left(ms / 1000.0)), night(self.usage.five_left(ms / 1000.0)));
        let flurry = self.usage.spring_at.is_some_and(|at| t - at < 6.0);
        let want = |k: Kind| match (k, season) {
            (Kind::Petal, _) if flurry => 90,
            (Kind::Petal, Season::Spring) => 14,
            (Kind::Butterfly, Season::Summer) if night < 0.5 => 3,
            (Kind::Leaf, Season::Autumn) => 16,
            (Kind::Snow, Season::Winter) => 60,
            (Kind::Firefly, _) => (night * 28.0).round() as usize,
            _ => 0,
        };
        for kind in [Kind::Petal, Kind::Butterfly, Kind::Leaf, Kind::Snow, Kind::Firefly] {
            let have = self.motes.iter().filter(|m| m.kind == kind).count();
            for _ in have..want(kind) {
                let m = mote(kind, v, have == 0 && kind != Kind::Petal, &mut self.rng);
                self.motes.push(m);
            }
        }
        for m in &mut self.motes {
            m.age += dt;
            let turn = m.age * m.f;
            if matches!(m.kind, Kind::Firefly | Kind::Butterfly) {
                m.x += (turn + m.phase).cos() * m.v.0 * dt;
                m.y += (turn * 0.7 + m.phase).sin() * m.v.0 * 0.7 * dt;
            } else {
                m.x += (m.v.0 + (turn + m.phase).sin() * m.sway) * dt;
                m.y += m.v.1 * dt;
            }
        }
        self.motes.retain(|m| m.age < m.life && m.y < v.y + v.h + 6.0 && (m.kind == Kind::Petal || want(m.kind) > 0 || m.age <= 1.0));
    }
}

enum Job {
    Build { piece: usize, at: (f64, f64) },
    Gift { to: usize, kind: String, at: (f64, f64) },
}

impl Job {
    fn at(&self) -> (f64, f64) {
        match self {
            Job::Build { at, .. } | Job::Gift { at, .. } => *at,
        }
    }
}

fn mote(kind: Kind, v: Rect, anywhere: bool, r: &mut Rng) -> Mote {
    let base = Mote { kind, x: v.x + r.next() * v.w, y: v.y + r.next() * v.h, age: 0.0, phase: r.next() * 6.0, f: 1.0 + r.next() * 2.0, v: (0.0, 0.0), sway: 0.0, life: 8.0 + r.next() * 8.0, ink: rgb(0xffffff) };
    let (fall, ink) = match kind {
        Kind::Firefly => return Mote { v: (6.0, 0.0), ..base },
        Kind::Butterfly => return Mote { v: (14.0, 0.0), ..base },
        Kind::Petal => (10.0, *r.pick(&[rgb(0xf6b8cf), rgb(0xfbd6e3)])),
        Kind::Leaf => (13.0, *r.pick(&[rgb(0xd9822b), rgb(0xc0533f), rgb(0xe9b44c)])),
        Kind::Snow => (9.0, rgb(0xffffff)),
    };
    let y = if anywhere { base.y } else { v.y - 4.0 - r.next() * 30.0 };
    Mote { x: v.x + r.next() * (v.w + 40.0) - 20.0, y, v: (if kind == Kind::Leaf { 6.0 } else { 3.0 }, fall * (0.7 + r.next() * 0.6)), sway: if kind == Kind::Snow { 4.0 } else { 10.0 }, life: 40.0, ink, ..base }
}

/// Is it waiting on you, or still at it? (An update holds off while any session is.)
pub fn occupied(p: &Plot) -> bool {
    p.live && (p.activity == Activity::Working || p.bubble == Some(Bubble::Ask) || p.life.helpers.iter().any(|h| h.state != Out::Returning))
}

/// The ids of subagents a prompt says have stopped (completed, failed or killed task notices).
pub fn ended_agents(prompt: &str) -> Vec<String> {
    let tag = |s: &str, name: &str| -> Option<String> { Some(s.split_once(&format!("<{name}>"))?.1.split_once(&format!("</{name}>"))?.0.trim().into()) };
    let notices = prompt.split("<task-notification>").skip(1).filter_map(|s| s.split_once("</task-notification>"));
    notices.filter_map(|(n, _)| Some((tag(n, "task-id")?, tag(n, "status")?))).filter(|(_, status)| status != "running").map(|(id, _)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plot::Piece;

    const MS: f64 = 1.8e12;

    fn plot(id: &str, at: (i32, i32)) -> Plot {
        Plot { id: id.into(), session_id: Some(id.into()), flavour: "ube".into(), x: Some(at.0), y: Some(at.1), built: true, live: true, activity: Activity::Idle, ..Plot::default() }
    }
    fn world(plots: Vec<Plot>) -> World {
        World::new(plots, None, Some(Week::default()), Usage::default(), 11)
    }
    /// Let it run for `secs`, from `t`.
    fn run(w: &mut World, t: f64, secs: f64) -> f64 {
        let steps = (secs * 30.0) as usize;
        (1..=steps).for_each(|n| w.update(1.0 / 30.0, t + n as f64 / 30.0, MS + (t + n as f64 / 30.0) * 1e3));
        t + secs
    }

    #[test]
    fn a_mochi_walks_in_and_sits_down_at_its_desk() {
        let mut w = world(vec![plot("a", (37, 26))]);
        w.enter(0, true);
        assert!(!at_home(&w.plots[0]));
        run(&mut w, 0.0, 20.0);
        assert!(at_home(&w.plots[0]));
    }

    #[test]
    fn a_session_that_ended_walks_off_and_its_garden_is_kept() {
        let mut w = world(vec![plot("a", (37, 26))]);
        run(&mut w, 0.0, 0.5);
        (w.plots[0].live, w.plots[0].activity) = (false, Activity::Leaving);
        run(&mut w, 1.0, 20.0);
        assert!(w.plots[0].away && w.plots[0].x == Some(37) && w.dirty);
    }

    #[test]
    fn a_queued_piece_gets_built_and_soil_gets_a_crop() {
        let mut w = world(vec![plot("a", (37, 26))]);
        w.plots[0].pieces.push(Piece { k: "soil".into(), x: 3, y: 0, v: None, txt: None, crop: None, b: 0.0 });
        run(&mut w, 0.0, 12.0);
        assert!(w.plots[0].pieces[0].b >= 1.0 && w.plots[0].pieces[0].crop.is_some());
        assert!(w.sounds.iter().any(|s| matches!(s, Sound::Dig { wood: false })));
    }

    #[test]
    fn tokens_become_seeds_and_seeds_grow_the_soil() {
        let mut w = world(vec![plot("a", (37, 26))]);
        w.plots[0].pieces.push(Piece { k: "soil".into(), x: 3, y: 0, v: None, txt: None, crop: Some(Crop { k: "wheat".into(), w: 0, wet: None, grew: None }), b: 1.0 });
        w.plots[0].life.bank = 24_000.0;
        run(&mut w, 0.0, 30.0);
        let wild: i64 = w.plots[0].wild.values().sum();
        let grown = w.plots[0].pieces[0].crop.as_ref().unwrap().w;
        assert!(grown > 80 && (150..=210).contains(&(grown + wild)), "{grown} on soil, {wild} on grass");
        assert_eq!(w.plots[0].life.bank, 0.0);
        assert!(w.seeds.is_empty());
    }

    #[test]
    fn a_gift_is_carried_over_or_left_for_someone_who_has_gone() {
        let mut w = world(vec![plot("a", (30, 26)), plot("b", (42, 26)), plot("c", (10, 10))]);
        w.plots[2].away = true;
        w.plots[0].life.errands = vec![("b".into(), "carrot".into()), ("c".into(), "wheat".into())];
        run(&mut w, 0.0, 30.0);
        for n in [1, 2] {
            assert_eq!(w.plots[n].gifts.as_ref().map(Vec::len), Some(1), "plot {n}");
        }
    }

    #[test]
    fn helpers_go_out_come_home_and_bring_their_tokens_once() {
        let mut w = world(vec![plot("a", (37, 26))]);
        run(&mut w, 0.0, 0.1);
        w.plots[0].life.pending_agents.push("check contrast".into());
        w.send_out(0, "dead", Some("Explore"), 0.1);
        w.send_out(0, "done", Some("Explore"), 0.1);
        assert_eq!(w.plots[0].life.helpers.iter().map(|h| h.label.as_str()).collect::<Vec<_>>(), ["check contrast", "Explore"]);
        assert!(occupied(&w.plots[0]));
        let t = run(&mut w, 0.1, 2.0);
        w.helper_done(0, "done", 500.0);
        w.helper_ended(0, "dead");
        w.helper_ended(0, "done"); // its tokens are already on their way
        assert!(!occupied(&w.plots[0]));
        run(&mut w, t, 10.0);
        assert!(w.plots[0].life.helpers.is_empty());
        assert_eq!((w.plots[0].tokens, w.plots[0].agent_tokens), (500.0, Some(500.0)));
    }

    #[test]
    fn a_helper_silent_for_too_long_heads_home_by_itself() {
        let mut w = world(vec![plot("a", (37, 26))]);
        run(&mut w, 0.0, 0.1);
        w.send_out(0, "quiet", None, 0.1);
        w.update(0.016, 2.0, MS);
        w.update(0.016, 60.0, MS);
        assert_eq!(w.plots[0].life.helpers[0].state, Out::Working);
        w.update(0.016, HELPER_STALE + 5.0, MS);
        assert_eq!(w.plots[0].life.helpers[0].state, Out::Returning);
    }

    #[test]
    fn a_task_notice_names_the_agents_that_stopped() {
        let prompt = "<task-notification>\n<task-id>ae1</task-id>\n<status>failed</status>\n</task-notification>\n<task-notification><task-id>abc</task-id><status>completed</status></task-notification><task-notification><task-id>still</task-id><status>running</status></task-notification>";
        assert_eq!(ended_agents(prompt), ["ae1", "abc"]);
        assert!(ended_agents("just a prompt").is_empty());
    }

    #[test]
    fn two_gardens_get_a_town_square_clear_of_both() {
        let mut w = world(vec![plot("a", (30, 26)), plot("b", (42, 26))]);
        run(&mut w, 0.0, 0.2);
        let s = w.square.expect("a square");
        let taken = Taken::around(&w.plots, None, None, 2);
        assert!((0..SQUARE_W * SQUARE_H).all(|i| !taken.at(s.x + i % SQUARE_W, s.y + i / SQUARE_W)));
    }

    #[test]
    fn the_camera_keeps_every_garden_in_view_at_a_whole_zoom() {
        let w = world(vec![plot("a", (10, 10)), plot("b", (40, 30))]);
        let v = w.viewed();
        assert!(v.x <= 160.0 && v.y <= 160.0 && v.x + v.w >= 43.0 * 16.0 && v.y + v.h >= 33.0 * 16.0);
        assert_eq!((w.cam.zoom * w.scale).fract(), 0.0);
        let m = home(&w.plots[1]).unwrap();
        let mut w = w;
        w.enter(1, false);
        assert_eq!(w.at((m.0 + 6.0 - v.x) * w.cam.zoom, (m.1 + 5.0 - v.y) * w.cam.zoom), Some(1));
    }

    #[test]
    fn a_still_garden_asks_for_no_extra_frames() {
        let mut w = world(vec![plot("a", (37, 26))]);
        let t = run(&mut w, 0.0, 5.0);
        w.plots[0].activity = Activity::Sleep;
        w.plots[0].live = false;
        run(&mut w, t, 5.0);
        assert!(!w.busy(t + 5.0));
    }
}
