//! The peeking mochis: while the garden isn't in front, every open session's mochi peeks up from
//! the bottom of the screen, half hidden: working ones jiggle and shake token seeds out, ones that
//! need you bounce with a "?", finished ones show a "!". Click one to open its session.
//! A session's subagents peek up beside it, a mochi family: each is tossed out of its parent,
//! shakes out small seeds while it uses tools, and hops home when it's done.
//! This is a see-through window of its own that never takes focus and lets clicks through except
//! over a mochi. `t` is its own clock in seconds.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::PI;

use mochi_core::art::wardrobe;
use mochi_core::plot::{Bubble, Worn};
use mochi_core::raster::{Ink, Raster, rgb};
use mochi_core::rng::Rng;
use mochi_core::sprites::{BUBBLE_ASK, BUBBLE_BANG, OUTLINE, Pose, flavour, mini, mochi, prop};
use mochi_core::tools::slot_name;
use rune::{Align, Cursor, Cx, El, ImageFilter, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec, Pixels, PointerEvent, ScreenEdge, Tx, el};

use crate::ui::{c, cut, say};

/// Points per art pixel.
const S: f32 = 3.0;
/// Art pixels per mochi, and per helper beside it.
const PITCH: i32 = 16;
const HELPER_PITCH: i32 = 8;
/// Rows of a mochi showing above the edge (down to its blush), and of a helper.
const SHOW: i32 = 7;
const HELPER_SHOW: i32 = 5;
/// The overlay in art pixels: at least this wide, and high enough for the seeds.
const WIDTH: i32 = 47;
const HEIGHT: i32 = 87;
/// Seconds: a new helper's toss out of its parent, a finished one's hop home.
const THROW: f64 = 0.5;
const HOP: f64 = 0.45;
/// A helper still counts as working this long after its last tool use.
const BUSY: f64 = 25.0;
const MOST_SEEDS: usize = 200;
/// Every repaint of a see-through window costs, so there are never more a second than this.
const FPS: f64 = 30.0;

/// An open session's mochi, as it peeks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Peeker {
    pub tab: String,
    pub flavour: String,
    pub working: bool,
    pub bubble: Option<Bubble>,
    pub outfit: BTreeMap<String, Worn>,
    pub title: String,
    /// its subagents still out: their id and what they do
    pub helpers: Vec<(String, String)>,
}

/// What the overlay goes by; it is told again only when some of this changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct News {
    /// the garden isn't showing the mochis itself, and [ tray ] is on
    pub up: bool,
    pub mochis: Vec<Peeker>,
    /// how far the overlay's right side is from the screen's (points)
    pub inset: f32,
}

/// Something to draw or click: a mochi's place in the row, in art pixels.
struct Slot<'a> {
    m: &'a Peeker,
    x: i32,
    y: i32,
    w: i32,
}

impl Slot<'_> {
    /// Its helpers, lined up to its right.
    fn helpers(&self) -> impl Iterator<Item = (&str, &str, i32, i32)> {
        self.m.helpers.iter().enumerate().map(|(i, (id, label))| (id.as_str(), label.as_str(), self.x + 14 + i as i32 * HELPER_PITCH, HEIGHT - HELPER_SHOW))
    }

    /// Where a click is for this family.
    fn hit(&self) -> (i32, i32, i32, i32) {
        (self.x - 1, self.y - 4, self.w - 1, SHOW + 4)
    }
}

fn family(m: &Peeker) -> i32 {
    PITCH + m.helpers.len() as i32 * HELPER_PITCH
}

/// How wide the overlay is for these mochis, in art pixels.
fn width(mochis: &[Peeker]) -> i32 {
    WIDTH.max(mochis.iter().map(family).sum::<i32>() + 14)
}

/// The same in points.
pub fn points(mochis: &[Peeker]) -> f32 {
    width(mochis) as f32 * S
}

/// When a helper came, last used a tool, and where it was last drawn.
struct Kid {
    born: f64,
    last_work: f64,
    at: Option<(i32, i32)>,
}

/// A helper hopping home.
struct Leaving {
    tab: String,
    id: String,
    flavour: String,
    from: (i32, i32),
    since: f64,
}

struct Seed {
    small: bool,
    x: f64,
    y: f64,
    v: f64,
    sway: f64,
    swing: f64,
    born: f64,
    life: f64,
    ink: Ink,
}

pub struct Peek {
    news: News,
    /// tokens waiting to float up, by tab
    bank: HashMap<String, f64>,
    /// the part of the next seed each tab and helper has ready
    due: HashMap<String, f64>,
    kids: HashMap<String, Kid>,
    leaving: Vec<Leaving>,
    /// what each finished helper brings home
    brings: HashMap<String, f64>,
    /// when each tab last threw or took back a helper
    popped: HashMap<String, f64>,
    /// tabs working hard enough to shake
    shaking: HashSet<String>,
    seeds: Vec<Seed>,
    /// the tab under the pointer, and the helper if it's over one
    over: Option<(String, Option<String>)>,
    rng: Rng,
    pub canvas: Raster,
    picture: Pixels,
    /// the last frame, while anything moves
    last: Option<f64>,
    /// there's something new to draw
    stale: bool,
    pub handle: Option<OverlayHandle<Peek>>,
    /// is the overlay on screen, and how wide and where?
    placed: (bool, i32, f32),
    clicked: Box<dyn Fn(&str)>,
}

impl Peek {
    pub fn new(clicked: impl Fn(&str) + 'static) -> Peek {
        Peek {
            news: News::default(), bank: HashMap::new(), due: HashMap::new(), kids: HashMap::new(), leaving: vec![], brings: HashMap::new(),
            popped: HashMap::new(), shaking: HashSet::new(), seeds: vec![], over: None, rng: Rng::new(11), canvas: Raster::new(WIDTH, HEIGHT), picture: Pixels::new(),
            last: None, stale: false, handle: None, placed: (false, WIDTH, 0.0), clicked: Box::new(clicked),
        }
    }

    /// The window it lives in. It isn't made until the first mochi peeks up.
    pub fn overlay() -> OverlaySpec<Peek> {
        OverlaySpec::new("Mochi Garden mochis", (WIDTH as f32 * S, HEIGHT as f32 * S), view)
            .edge(ScreenEdge::Bottom)
            .align(Align::End)
            .options(OverlayOptions { input: OverlayInput::Regions, ..OverlayOptions::default() })
            .macos_level(3) // over other windows, under the Dock
            .poll(|p: &mut Peek, now, tx| p.poll(now, tx))
    }

    fn shown(&self) -> bool {
        self.news.up && !self.news.mochis.is_empty()
    }

    /// The mochis in a row along the bottom, centred, each with its helpers to its right.
    fn slots(&self) -> Vec<Slot<'_>> {
        let all = &self.news.mochis;
        let mut x = (width(all) - all.iter().map(family).sum::<i32>()) / 2 + 1;
        all.iter().map(|m| {
            let s = Slot { m, x, y: HEIGHT - SHOW, w: family(m) };
            x += s.w;
            s
        }).collect()
    }

    // What it hears -------------------------------------------------------------------------------

    /// Take something in, and draw what it changes. For `OverlayHandle::update_if`.
    pub fn hear(&mut self, tx: &mut Tx, f: impl FnOnce(&mut Peek, f64)) -> bool {
        let now = tx.clock();
        f(self, now);
        self.poll(now, tx)
    }

    pub fn tell(&mut self, news: News, t: f64) {
        let before = std::mem::replace(&mut self.news, news);
        self.meet_helpers(&before, t);
        if !self.news.up {
            // gone: nothing left to float up, and nothing under the pointer
            self.bank.clear();
            self.leaving.clear();
            self.over = None;
        }
        let tabs: HashSet<&str> = self.news.mochis.iter().map(|m| m.tab.as_str()).collect();
        self.bank.retain(|tab, _| tabs.contains(tab.as_str()));
        self.popped.retain(|tab, _| tabs.contains(tab.as_str()));
        self.due.retain(|id, _| tabs.contains(id.as_str()) || self.kids.contains_key(id));
        self.stale = true;
    }

    /// New helpers are tossed out of their parent; ones that have dropped off the list hop home,
    /// if their parent is still here to see it.
    fn meet_helpers(&mut self, before: &News, t: f64) {
        let shown = self.shown();
        for m in &before.mochis {
            let parent = self.news.mochis.iter().find(|n| n.tab == m.tab);
            for (id, _) in &m.helpers {
                if self.news.mochis.iter().any(|n| n.helpers.iter().any(|h| h.0 == *id)) {
                    continue;
                }
                let at = self.kids.remove(id).and_then(|k| k.at);
                if let (Some(from), Some(_), true) = (at, parent, shown) {
                    self.leaving.push(Leaving { tab: m.tab.clone(), id: id.clone(), flavour: m.flavour.clone(), from, since: t });
                }
            }
        }
        for m in &self.news.mochis {
            for (id, _) in &m.helpers {
                if !self.kids.contains_key(id) {
                    // one that came while nobody could see it just sits there
                    self.kids.insert(id.clone(), Kid { born: if shown { t } else { -1e9 }, last_work: t, at: None });
                    if shown {
                        self.popped.insert(m.tab.clone(), t);
                    }
                }
            }
        }
    }

    /// New tokens: they float up as seeds over the next few seconds.
    pub fn tokens(&mut self, tab: &str, n: f64) {
        if self.shown() && n > 0.0 {
            *self.bank.entry(tab.into()).or_default() += n;
            self.stale = true;
        }
    }

    pub fn helper_worked(&mut self, id: &str, t: f64) {
        if let Some(k) = self.kids.get_mut(id) {
            k.last_work = t;
            self.stale = true;
        }
    }

    /// What a helper that just finished used, for when it's home.
    pub fn helper_done(&mut self, id: &str, tokens: f64) {
        if self.kids.contains_key(id) || self.leaving.iter().any(|l| l.id == id) {
            self.brings.insert(id.into(), tokens);
        }
    }

    // The pointer ---------------------------------------------------------------------------------

    /// The mochi at a point of the overlay (in points), and its helper if it's over one.
    fn at(&self, x: f32, y: f32) -> Option<(String, Option<String>)> {
        let (x, y) = (x / S, y / S);
        let s = self.slots().into_iter().filter(|_| self.shown()).find(|s| {
            let (hx, hy, w, h) = s.hit();
            x >= hx as f32 && x < (hx + w) as f32 && y >= hy as f32 && y < (hy + h) as f32
        })?;
        let kid = s.helpers().find(|k| x >= k.2 as f32 - 0.5 && x < k.2 as f32 + 7.5).map(|k| k.0.to_string());
        Some((s.m.tab.clone(), kid))
    }

    fn point(&mut self, at: Option<(f32, f32)>) {
        let over = at.and_then(|(x, y)| self.at(x, y));
        self.stale |= over != self.over;
        self.over = over;
    }

    // Every frame ---------------------------------------------------------------------------------

    /// Does anything move? If not, the last frame stays up and no more are asked for.
    pub fn busy(&self, t: f64) -> bool {
        !self.seeds.is_empty() || !self.leaving.is_empty()
            || self.shown()
                && (self.kids.values().any(|k| t - k.born < THROW + 0.2 || t - k.last_work < BUSY)
                    || self.popped.values().any(|at| t - at < 0.12)
                    || self.bank.values().any(|n| *n > 0.0)
                    || self.news.mochis.iter().any(|m| m.working || m.bubble.is_some()))
    }

    fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        if !self.stale && self.last.is_none() {
            return false;
        }
        if let Some(next) = self.last.map(|l| l + 1.0 / FPS).filter(|n| now < n - 0.002) {
            tx.wake_at(next);
            return false;
        }
        self.step(self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1)), now);
        self.draw(now);
        self.picture.set(self.canvas.w as u32, self.canvas.h as u32, self.canvas.px.clone());
        self.place();
        self.stale = false;
        self.last = self.busy(now).then_some(now);
        if self.last.is_some() {
            tx.wake_at(now + 1.0 / FPS);
        }
        true
    }

    /// Show, hide, size and place the window to suit.
    fn place(&mut self) {
        let Some(h) = &self.handle else { return };
        let to = (self.shown() || !self.seeds.is_empty(), self.canvas.w, self.news.inset);
        let was = std::mem::replace(&mut self.placed, to);
        if was.1 != to.1 {
            h.resize((to.1 as f32 * S, HEIGHT as f32 * S));
        }
        if was.2 != to.2 {
            h.set_align(Align::End, to.2);
        }
        match (was.0, to.0) {
            (false, true) => h.show(),
            (true, false) => h.hide(),
            _ => {}
        }
    }

    /// The part of a seed added at `rate` a second: how many whole ones that makes.
    fn whole(&mut self, id: &str, rate: f64, dt: f64) -> usize {
        let a = self.due.entry(id.into()).or_default();
        *a += rate * dt;
        let n = a.floor();
        *a -= n;
        n as usize
    }

    pub fn step(&mut self, dt: f64, t: f64) {
        self.shaking.clear();
        if self.shown() {
            // (each mochi's place, taken first: the seeds need the rest of this)
            let row: Vec<_> = self.slots().iter().map(|s| (s.m.tab.clone(), s.m.working, s.m.flavour.clone(), (s.x, s.y), s.helpers().map(|k| (k.0.to_string(), k.2, k.3)).collect::<Vec<_>>())).collect();
            for (tab, working, flavour, at, helpers) in row {
                let mut flow = 0.0;
                if let Some(b) = self.bank.get_mut(&tab).filter(|b| **b > 0.0 && dt > 0.0) {
                    let pay = b.min((*b * dt / 3.0).max(60.0 * dt));
                    *b -= pay;
                    flow = pay / dt;
                }
                let rate = if working { 0.8 } else { 0.0 } + (flow / 150.0).min(25.0);
                for _ in 0..self.whole(&tab, rate, dt) {
                    let x = at.0 as f64 + 4.0 + self.rng.next() * 4.0;
                    self.seed(false, x, at.1 as f64 - 1.0, &flavour, t);
                }
                if rate > 0.5 {
                    self.shaking.insert(tab);
                }
                // busy helpers trickle out small seeds of their own
                for (id, x, y) in helpers {
                    if self.kids.get(&id).is_none_or(|k| t - k.born < THROW || t - k.last_work >= BUSY) {
                        continue;
                    }
                    for _ in 0..self.whole(&id, 1.5, dt) {
                        let x = x as f64 + 2.0 + self.rng.next() * 2.0;
                        self.seed(true, x, y as f64 - 1.0, &flavour, t);
                    }
                }
            }
        }
        // finished helpers merge back in, bringing their tokens as a burst of seeds
        let (home, still) = std::mem::take(&mut self.leaving).into_iter().partition(|l| t - l.since >= HOP);
        self.leaving = still;
        self.leaving.retain(|l| self.news.mochis.iter().any(|m| m.tab == l.tab));
        for l in home as Vec<Leaving> {
            self.popped.insert(l.tab.clone(), t);
            let n = self.brings.remove(&l.id).unwrap_or(0.0);
            self.tokens(&l.tab, n);
            self.due.remove(&l.id);
        }
        self.seeds.retain(|s| t - s.born < s.life);
        for s in &mut self.seeds {
            s.v *= 1.0 - dt * 0.35;
            s.y += s.v * dt;
        }
    }

    fn seed(&mut self, small: bool, x: f64, y: f64, name: &str, t: f64) {
        if self.seeds.len() >= MOST_SEEDS {
            return;
        }
        let r = &mut self.rng;
        let ink = match r.next() { k if k < 0.55 => rgb(0xffd45c), k if k < 0.9 => flavour(name).body, _ => rgb(0xfff6d8) };
        self.seeds.push(Seed { small, x, y, v: -(38.0 + r.next() * 26.0), sway: r.next() * 6.0, swing: 2.0 + r.next() * 5.0, born: t, life: 1.4 + r.next() * 0.9, ink });
    }

    // The picture ---------------------------------------------------------------------------------

    pub fn draw(&mut self, t: f64) {
        let w = width(&self.news.mochis);
        let mut g = std::mem::replace(&mut self.canvas, Raster::new(0, 0));
        if g.w == w { g.clear() } else { g = Raster::new(w, HEIGHT) }
        for s in &self.seeds {
            let age = t - s.born;
            let x = (s.x + (age * 3.0 + s.sway).sin() * s.swing * age.min(1.0)).round() as i32;
            let see = ((s.life - age) / (s.life * 0.4)).clamp(0.0, 1.0) as f32;
            if s.small { speck(&mut g, x, s.y.round() as i32, s.ink, see) } else { gem(&mut g, x, s.y.round() as i32, s.ink, see) }
        }
        let row = if self.shown() { self.slots() } else { vec![] };
        for l in &self.leaving {
            if let Some(s) = row.iter().find(|s| s.m.tab == l.tab) {
                let (x, y) = toss(l.from, (s.x + 3, s.y + 2), (t - l.since) / HOP, 7.0);
                g.blit(&mini(&l.flavour), x, y);
            }
        }
        row.iter().enumerate().for_each(|(i, s)| self.draw_mochi(&mut g, s, t, i as f64));
        let mut drawn = vec![];
        for s in &row {
            for (j, (id, _, x, y)) in s.helpers().enumerate() {
                if let Some(at) = self.draw_helper(&mut g, s, (id, x, y), t, j as f64) {
                    drawn.push((id.to_string(), at));
                }
            }
        }
        for (id, at) in drawn {
            self.kids.entry(id).and_modify(|k| k.at = Some(at));
        }
        self.canvas = g;
    }

    fn draw_mochi(&self, g: &mut Raster, s: &Slot, t: f64, i: f64) {
        let (m, mut x, mut y) = (s.m, s.x, s.y);
        if self.shaking.contains(&m.tab) && (t * 60.0 + i).sin() > 0.0 {
            x += 1; // shaking the seeds out
        }
        if m.bubble == Some(Bubble::Ask) {
            y -= ((t * 5.0 + i).sin().abs() * 3.0).round() as i32; // it needs you
        }
        y -= self.over.as_ref().is_some_and(|(tab, kid)| *tab == m.tab && kid.is_none()) as i32;
        y -= self.popped.get(&m.tab).is_some_and(|at| t - at < 0.12) as i32;
        let (under, above) = wardrobe::order(Pose::Idle);
        let wear = |g: &mut Raster, slots: &[wardrobe::Slot]| {
            for o in slots.iter().filter_map(|s| m.outfit.get(slot_name(*s))) {
                wardrobe::draw(g, &o.i, o.c.as_deref(), x, y, Pose::Idle);
            }
        };
        wear(g, under);
        g.blit(&mochi(&m.flavour, Pose::Idle), x, y);
        wear(g, above);
        match m.bubble {
            Some(Bubble::Ask) => g.blit(&prop(BUBBLE_ASK), x + 8, y - 11),
            Some(Bubble::Done) => g.blit(&prop(BUBBLE_BANG), x + 8, y - 11 - ((t * 4.0).sin() > 0.0) as i32),
            None => {}
        }
    }

    /// A helper: tossed out in an arc, then peeking up beside its parent, jiggling while it works.
    /// Returns where it was drawn.
    fn draw_helper(&self, g: &mut Raster, s: &Slot, (id, hx, hy): (&str, i32, i32), t: f64, j: f64) -> Option<(i32, i32)> {
        let k = self.kids.get(id)?;
        let (mut x, mut y, age) = (hx, hy, t - k.born);
        if age < THROW {
            (x, y) = toss((s.x + 4, s.y - 2), (hx, hy), age / THROW, 10.0);
        } else if age < THROW + 0.2 {
            y -= (((age - THROW) / 0.2 * PI).sin() * 2.0).round() as i32; // springs up as it lands
        } else if t - k.last_work < BUSY {
            y -= ((t * 9.0 + j * 1.7).sin() > 0.4) as i32;
            x += ((t * 50.0 + j).sin() > 0.6) as i32;
        }
        y -= self.over.as_ref().is_some_and(|(_, kid)| kid.as_deref() == Some(id)) as i32;
        g.blit(&mini(&s.m.flavour), x, y);
        if age < THROW && (t * 30.0).sin() > 0.0 {
            g.fill(x - 1, y - 1, 1, 1, rgb(0xffffff));
        }
        Some((x, y))
    }
}

/// A place `p` of the way along an arc, `high` art pixels at its top.
fn toss(from: (i32, i32), to: (i32, i32), p: f64, high: f64) -> (i32, i32) {
    let p = p.clamp(0.0, 1.0);
    let along = |a: i32, b: i32| a as f64 + (b - a) as f64 * p;
    (along(from.0, to.0).round() as i32, (along(from.1, to.1) - (p * PI).sin() * high).round() as i32)
}

fn speck(g: &mut Raster, x: i32, y: i32, ink: Ink, see: f32) {
    g.fill(x, y, 2, 2, ink.alpha(see));
    g.fill(x, y, 1, 1, rgb(0xffffff).alpha(see));
}

fn gem(g: &mut Raster, x: i32, y: i32, ink: Ink, see: f32) {
    for (dx, dy, w, h) in [(1, 0, 2, 1), (1, 3, 2, 1), (0, 1, 1, 2), (3, 1, 1, 2)] {
        g.fill(x + dx, y + dy, w, h, OUTLINE.alpha(see));
    }
    g.fill(x + 1, y + 1, 2, 2, ink.alpha(see));
    g.fill(x + 1, y + 1, 1, 1, rgb(0xffffff).alpha(see));
}

pub fn view(p: &Peek, _: &mut Cx<Peek>) -> El {
    let (w, h) = (p.canvas.w as f32 * S, HEIGHT as f32 * S);
    let mut out = el().size(w, h).child(el().absolute(0.0, 0.0).size(w, h).pixels(&p.picture).image_filter(ImageFilter::Nearest));
    if !p.shown() {
        return out;
    }
    for s in p.slots() {
        let (x, y, fw, fh) = s.hit();
        let (x, y) = (x as f32 * S, y as f32 * S);
        let tab = s.m.tab.clone();
        out = out.child(el().key(format!("peek-{tab}")).absolute(x, y).size(fw as f32 * S, fh as f32 * S).hit().cursor(Cursor::Pointer).role("button").label(s.m.title.clone())
            .on_pointer_move_local(move |p: &mut Peek, e: PointerEvent, _: &mut Tx| p.point(Some((x + e.x, y + e.y))))
            .on_hover_change(|p: &mut Peek, on, _: &mut Tx| if !on { p.point(None) })
            .on_press(move |p: &mut Peek| (p.clicked)(&tab)));
    }
    match p.label() {
        Some((text, x, y)) => {
            let text = cut(&text, ((w - 18.0) / LETTER) as usize);
            let wide = text.chars().count() as f32 * LETTER + 14.0;
            out.child(el().absolute((x - wide / 2.0).clamp(2.0, (w - wide - 2.0).max(2.0)), y).size(wide, 20.0).center().fill(c(0x141414)).border(1.0, c(0x333333)).child(say(text, 12.0, 0xd8d8d8)))
        }
        None => out,
    }
}

/// A letter's width in the label (points).
const LETTER: f32 = 7.23;

impl Peek {
    /// Whose mochi the pointer is over: its session's name or its helper's task, and where that
    /// goes (its middle and its top, in points).
    fn label(&self) -> Option<(String, f32, f32)> {
        let (tab, kid) = self.over.as_ref()?;
        let row = self.slots();
        let s = row.iter().find(|s| s.m.tab == *tab)?;
        let (text, x, y) = match s.helpers().find(|k| Some(k.0) == kid.as_deref()) {
            Some((_, label, x, y)) => (label, x as f32 + 3.5, y - 12),
            None => (s.m.title.as_str(), s.x as f32 + 6.0, s.y - 16),
        };
        Some((text.into(), x * S, y as f32 * S))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn mochi_of(tab: &str, flavour: &str) -> Peeker {
        Peeker { tab: tab.into(), flavour: flavour.into(), title: format!("{tab} session"), ..Peeker::default() }
    }
    fn news(mochis: Vec<Peeker>) -> News {
        News { up: true, mochis, inset: 0.0 }
    }
    fn peek(mochis: Vec<Peeker>) -> Peek {
        let mut p = Peek::new(|_| {});
        p.tell(news(mochis), 100.0);
        p
    }
    /// Run on at 30 frames a second; the time it is then.
    fn run(p: &mut Peek, from: f64, seconds: f64) -> f64 {
        let n = (seconds * FPS).round() as i32;
        for i in 1..=n {
            let t = from + i as f64 / FPS;
            p.step(1.0 / FPS, t);
            p.draw(t);
        }
        from + n as f64 / FPS
    }
    fn hit(p: &Peek, x: i32, y: i32) -> Option<(String, Option<String>)> {
        p.at((x as f32 + 0.5) * S, (y as f32 + 0.5) * S)
    }

    #[test]
    fn the_row_is_centred_and_grows_with_its_helpers() {
        let mut two = mochi_of("b", "ube");
        two.helpers = vec![("h1".into(), "find art".into()), ("h2".into(), "read docs".into())];
        let p = peek(vec![mochi_of("a", "matcha"), two.clone(), mochi_of("c", "soda")]);
        let slots: Vec<_> = p.slots().iter().map(|s| (s.x, s.y, s.w)).collect();
        // 16 + (16 + 2 * 8) + 16 = 64 wide, with 7 at each side
        assert_eq!((width(&p.news.mochis), slots), (78, vec![(8, 80, 16), (24, 80, 32), (56, 80, 16)]));
        assert_eq!(p.slots()[1].helpers().map(|h| (h.0, h.2, h.3)).collect::<Vec<_>>(), [("h1", 38, 82), ("h2", 46, 82)]);
        assert_eq!((points(&[mochi_of("a", "matcha")]), points(&[])), (141.0, 141.0), "never narrower than a label");
    }

    #[test]
    fn a_click_hits_a_mochi_or_its_helper_and_nothing_else() {
        let mut b = mochi_of("b", "ube");
        b.helpers = vec![("h1".into(), "find art".into())];
        let p = peek(vec![mochi_of("a", "matcha"), b]);
        let (a, h) = ((p.slots()[0].x, p.slots()[0].y), p.slots()[1].helpers().next().map(|h| (h.2, h.3)).unwrap());
        assert_eq!(hit(&p, a.0 + 6, a.1 + 3), Some(("a".into(), None)));
        assert_eq!(hit(&p, h.0 + 3, h.1 + 2), Some(("b".into(), Some("h1".into()))));
        assert_eq!(hit(&p, a.0 + 6, a.1 - 5), None, "above its head");
        assert_eq!(hit(&p, 0, HEIGHT - 1), None, "beside the row");
        let hidden = { let mut p = peek(vec![mochi_of("a", "matcha")]); p.tell(News { up: false, ..news(vec![mochi_of("a", "matcha")]) }, 101.0); p };
        assert_eq!(hit(&hidden, a.0 + 12, a.1 + 3), None);
    }

    #[test]
    fn it_only_draws_while_something_moves() {
        let mut p = peek(vec![mochi_of("a", "matcha")]);
        assert!(!p.busy(100.0), "an idle mochi just sits");
        let look = |f: fn(&mut Peeker)| { let mut m = mochi_of("a", "matcha"); f(&mut m); peek(vec![m]).busy(100.0) };
        assert!(look(|m| m.working = true) && look(|m| m.bubble = Some(Bubble::Ask)) && look(|m| m.bubble = Some(Bubble::Done)));
        p.tokens("a", 900.0);
        let t = run(&mut p, 100.0, 1.0);
        assert!(p.busy(t) && !p.seeds.is_empty());
        let t = run(&mut p, t, 20.0);
        assert!(!p.busy(t) && p.seeds.is_empty() && p.bank["a"] == 0.0);
    }

    #[test]
    fn frames_are_asked_for_thirty_times_a_second_at_most() {
        let mut m = mochi_of("a", "matcha");
        m.working = true;
        for (mochi, frames) in [(m, 28..=31), (mochi_of("a", "matcha"), 1..=1)] {
            let drawn = Rc::new(RefCell::new(0));
            let spec = rune::AppSpec { poll: Some(|(p, n): &mut (Peek, Rc<RefCell<i32>>), now, tx: &mut Tx| {
                let drew = p.poll(now, tx);
                *n.borrow_mut() += drew as i32;
                drew
            }), ..rune::AppSpec::new("peek", (141.0, 261.0), || unreachable!(), |_: &(Peek, Rc<RefCell<i32>>), _: &mut Cx<_>| el()) };
            let mut rt = rune::App::new(spec).with_state((peek(vec![mochi]), drawn.clone())).headless_runtime((141.0, 261.0), rune::Env::default());
            (0..120).for_each(|_| { rt.frame(1.0 / 120.0); });
            assert!(frames.contains(&*drawn.borrow()), "{}", drawn.borrow());
        }
    }

    #[test]
    fn a_working_mochi_shakes_seeds_out_and_a_flood_of_tokens_has_a_limit() {
        let mut m = mochi_of("a", "matcha");
        m.working = true;
        let mut p = peek(vec![m]);
        let t = run(&mut p, 100.0, 5.0);
        assert!(p.shaking.contains("a") && (1..=3).contains(&p.seeds.len()), "{}", p.seeds.len());
        p.tokens("a", 5e6);
        run(&mut p, t, 5.0);
        assert!((30..=60).contains(&p.seeds.len()), "25 a second, each up for about two: {}", p.seeds.len());
        assert!(p.seeds.iter().all(|s| s.y < 80.0));
    }

    #[test]
    fn a_helper_is_tossed_out_works_and_hops_home_with_its_tokens() {
        let with = |ids: &[&str]| { let mut m = mochi_of("a", "matcha"); m.helpers = ids.iter().map(|i| (i.to_string(), "find art".into())).collect(); news(vec![m]) };
        let mut p = peek(vec![mochi_of("a", "matcha")]);
        p.tell(with(&["h1"]), 101.0);
        let from = p.slots()[0].x + 4;
        p.draw(101.0);
        assert_eq!(p.kids["h1"].at, Some((from, 78)), "out of its parent");
        p.draw(101.25);
        assert!(p.kids["h1"].at.unwrap().1 < 72, "in the air");
        let t = run(&mut p, 101.0, 2.0);
        assert!(p.busy(t) && p.seeds.iter().any(|s| s.small), "at work");
        let t = run(&mut p, t, 30.0);
        assert!(!p.busy(t), "quiet since");
        p.helper_done("h1", 3000.0);
        p.tell(with(&[]), t);
        assert_eq!((p.leaving.len(), p.kids.len()), (1, 0));
        let t = run(&mut p, t, 0.6);
        assert!(p.leaving.is_empty() && p.bank["a"] > 0.0 && p.busy(t));
        // one that was already out when the mochis came up isn't thrown again
        let mut late = Peek::new(|_| {});
        late.tell(News { up: false, ..with(&["h1"]) }, 100.0);
        late.tell(with(&["h1"]), 200.0);
        late.draw(200.0);
        assert_eq!(late.kids["h1"].at, late.slots()[0].helpers().next().map(|h| (h.2, h.3)));
        assert!(!late.busy(200.0));
    }

    #[test]
    fn looking_at_the_garden_clears_everything() {
        let mut p = peek(vec![mochi_of("a", "matcha")]);
        p.tokens("a", 5000.0);
        let t = run(&mut p, 100.0, 1.0);
        p.point(Some(((p.slots()[0].x + 5) as f32 * S, 82.0 * S)));
        assert!(p.over.is_some());
        p.tell(News { up: false, ..news(vec![mochi_of("a", "matcha")]) }, t);
        assert!(p.over.is_none() && p.bank.is_empty());
        p.tokens("a", 5000.0);
        assert!(p.bank.is_empty(), "nothing is saved up while the garden shows it");
        let t = run(&mut p, t, 3.0);
        assert!(!p.busy(t) && p.canvas.px.iter().all(|b| *b == 0));
    }

    /// The real window's view, with the pointer over a mochi: its name shows, and a click opens
    /// its session.
    #[test]
    fn pointing_shows_a_name_and_clicking_opens_the_session() {
        let opened = Rc::new(RefCell::new(vec![]));
        let to = opened.clone();
        let mut p = Peek::new(move |tab| to.borrow_mut().push(tab.to_string()));
        p.tell(news(vec![mochi_of("a", "matcha"), mochi_of("b", "ube")]), 0.0);
        let at = ((p.slots()[1].x + 6) as f32 * S, 83.0 * S);
        let spec = rune::AppSpec { poll: Some(|p: &mut Peek, now, tx: &mut Tx| p.poll(now, tx)), ..rune::AppSpec::new("peek", (141.0, 261.0), || Peek::new(|_| {}), view) };
        let mut rt = rune::App::new(spec).with_state(p).headless_runtime((141.0, 261.0), rune::Env::default());
        rt.frame(0.0);
        rt.pointer_move(at.0, at.1);
        rt.frame(0.1);
        rt.frame(0.1);
        assert_eq!(rt.state.label().map(|l| l.0), Some("b session".into()));
        rt.pointer_down(at.0, at.1);
        rt.pointer_up(at.0, at.1);
        rt.frame(0.1);
        assert_eq!(*opened.borrow(), ["b"]);
        rt.pointer_move(5.0, 5.0);
        rt.frame(0.1);
        assert_eq!(rt.state.label(), None);
    }

    /// A family of everything there is to draw, on a dark screen and a light one, saved in target/
    /// to look at (it needs a GPU): cargo test pictures -- --ignored
    #[test]
    #[ignore]
    fn pictures() {
        let worn = |i: &str, c: &str| Worn { i: i.into(), c: Some(c.into()) };
        let mut all: Vec<_> = ["terracotta", "matcha", "strawberry", "ube", "mango", "soda"].iter().map(|f| mochi_of(f, f)).collect();
        all[0].working = true;
        all[0].helpers = vec![("h1".into(), "find the art".into()), ("h2".into(), "read the docs".into())];
        all[0].outfit.insert("neck".into(), worn("scarf", "#e9c46a"));
        all[1].bubble = Some(Bubble::Ask);
        all[1].outfit.insert("head".into(), worn("wizardhat", "purple"));
        all[2].bubble = Some(Bubble::Done);
        all[3].working = true;
        all[3].outfit.insert("head".into(), worn("beanie", "red"));
        all[4].title = "steal a house, and then some more".into();
        let mut before = all.clone();
        before[0].helpers.truncate(1);
        let mut p = peek(before);
        p.tokens("terracotta", 40_000.0);
        p.tokens("ube", 9000.0);
        let mut t = run(&mut p, 100.0, 2.0);
        p.tell(news(all), t);
        for (name, wait, over) in [("toss", 0.25, None), ("row", 1.2, Some(4)), ("kid", 1.0, Some(0))] {
            t = run(&mut p, t, wait);
            let at = over.map(|i| { let s = &p.slots()[i]; ((s.x + if i == 0 { 18 } else { 6 }) as f32 * S, 84.0 * S) });
            p.point(at);
            p.draw(t);
            p.picture.set(p.canvas.w as u32, p.canvas.h as u32, p.canvas.px.clone());
            let (w, h) = (p.canvas.w as f32 * S, HEIGHT as f32 * S);
            let on = |p: &Peek, cx: &mut Cx<Peek>| rune::row().child(el().fill(c(0x1d2733)).child(view(p, cx))).child(el().fill(c(0xdfe6ea)).child(view(p, cx)));
            let file = format!("{}/target/peek-{name}.png", env!("CARGO_MANIFEST_DIR"));
            let still = Peek { picture: p.picture.clone(), canvas: p.canvas.clone(), news: p.news.clone(), over: p.over.clone(), ..Peek::new(|_| {}) };
            rune::App::new(rune::AppSpec::new("peek", (w * 2.0, h), || Peek::new(|_| {}), on)).with_state(still).args(["--snap".into(), file.clone()]).try_run().unwrap();
            println!("{file}");
        }
    }
}
