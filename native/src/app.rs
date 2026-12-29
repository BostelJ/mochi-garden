//! The running app: hears from the backend and the terminals, keeps the garden moving, and turns
//! keys and clicks into what they mean. What it looks like is in `ui`.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mochi_backend::{Backend, Hours, Message};
use mochi_core::life::World;
use mochi_core::plot::{Activity, Bubble, Plot, Saved};
use mochi_core::raster::Raster;
use mochi_core::scene::Scene;
use mochi_core::typefx::PX;
use mochi_core::usage::Usage;
use mochi_core::words::{Recent, project_name};
use rune::{Key, KeyEvent, Pixels, Tx, Waker};
use serde::{Deserialize, Serialize};

use crate::desktop::{Desktop, sound};
use crate::dialogs::{self, Dialogs};
use crate::pane::Pane;
use crate::sessions::Sessions;
use crate::term::{self, Held, Press, Size, Terminal};
use crate::ui::{self, CELL};

/// Its own data folder, apart from the browser version's: the two must never share one while both
/// are in use (they would overwrite each other's garden).
pub const IDENTIFIER: &str = "com.mochigarden.rust";
/// Git branches are read again after this long (s).
const BRANCH_AGE: f64 = 20.0;

/// The switches in the header, remembered across launches.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub terminal_only: bool,
    pub quality: bool,
    pub free_time: bool,
    pub typing: bool,
    pub sound: sound::Mode,
    /// the mochis peeking up while the garden is out of sight
    pub tray: bool,
    /// projects folded shut on the garden path
    pub folded: Vec<String>,
    /// folders picked with "open folder…", newest first
    pub picked: Vec<Recent>,
    /// the version that last ran, for the what's-new card
    pub seen_version: Option<String>,
    pub usage: Usage,
}

impl Default for Prefs {
    fn default() -> Prefs {
        Prefs { terminal_only: false, quality: false, free_time: true, typing: true, sound: sound::Mode::default(), tray: true, folded: vec![], picked: vec![], seen_version: None, usage: Usage::default() }
    }
}

type Launched = (String, Result<(Terminal, String), String>);

pub struct App {
    pub s: Sessions,
    pub scene: Scene,
    pub garden: Pixels,
    pub prefs: Prefs,
    pub days: Hours,
    pub branches: HashMap<String, Option<String>>,
    /// the room there is, noted while drawing and used before the next frame
    pub term_room: Cell<Size>,
    pub pane: Pane,
    pub garden_room: Cell<(f32, f32, f32)>,
    /// the typing effects' picture over the terminal
    pub layer: Pixels,
    pub canvas: Raster,
    pub stepped: Option<f64>,
    pub now: f64,
    /// where the pointer is over the garden, and whether there's something to press there
    pub pointer: (f32, f32),
    pub over: bool,
    pub dialogs: Dialogs,
    pub desktop: Desktop,
    pub backend: Option<Arc<Backend>>,
    news: (Sender<Message>, Receiver<Message>),
    launched: (Sender<Launched>, Receiver<Launched>),
    titled: (Sender<(String, String, Option<String>)>, Receiver<(String, String, Option<String>)>),
    found: (Sender<(String, Option<String>)>, Receiver<(String, Option<String>)>),
    asking: HashSet<String>,
    branch_at: HashMap<String, f64>,
    pub waker: Option<Waker>,
    last_step: Option<f64>,
    next_step: f64,
    save_at: f64,
    cam: (f64, f64, f64),
    beat: (bool, bool),
}

pub fn wall_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs_f64() * 1000.0
}

impl App {
    /// With nothing behind it: no backend, no data folder (tests and staged pictures).
    pub fn staged(saved: Saved) -> App {
        App::with(saved, Prefs::default(), None)
    }

    fn with(saved: Saved, prefs: Prefs, backend: Option<Arc<Backend>>) -> App {
        let seed = wall_ms() as u64;
        let world = World::new(saved.plots, saved.square, saved.week, prefs.usage.clone(), seed);
        let size = Size { cols: 80, rows: 30 };
        App {
            s: Sessions::new(world, backend.clone(), (CELL.0 as f64, CELL.1 as f64)),
            scene: Scene::default(), garden: Pixels::new(), prefs, days: BTreeMap::new(), branches: HashMap::new(),
            term_room: Cell::new(size), pane: Pane::default(), garden_room: Cell::new((0.0, 0.0, 2.0)),
            layer: Pixels::new(), canvas: Raster::new(1, 1), stepped: None, now: 0.0, pointer: (0.0, 0.0), over: false, dialogs: Dialogs::default(), desktop: Desktop::default(),
            backend, news: channel(), launched: channel(), titled: channel(), found: channel(),
            asking: HashSet::new(), branch_at: HashMap::new(), waker: None,
            last_step: None, next_step: 0.0, save_at: 0.0, cam: (0.0, 0.0, 0.0), beat: (false, false),
        }
    }

    /// Bring up the backend and the sessions that were open last time.
    pub fn start(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        let dir = mochi_backend::data_dir(IDENTIFIER);
        let (tell, news) = channel();
        let wake = waker.clone();
        let to = tell.clone();
        self.news = (tell, news);
        let backend = match Backend::start(dir.clone(), move |m| { let _ = to.send(m); wake() }) {
            Ok(b) => Arc::new(b),
            Err(e) => return eprintln!("mochi garden: {e}"),
        };
        let prefs: Prefs = std::fs::read_to_string(dir.join("prefs.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        // a garden that can't be read is set aside, never written over
        let text = backend.load_garden();
        let saved = Saved::read(&text).unwrap_or_else(|e| {
            eprintln!("mochi garden: garden.json can't be read ({e}); keeping it as garden.unreadable.json");
            let _ = std::fs::write(dir.join("garden.unreadable.json"), &text);
            Saved::default()
        });
        backend.set_free_time(prefs.free_time);
        let open = saved.open.clone();
        let (news, focused) = (std::mem::replace(&mut self.news, channel()), self.s.focused);
        *self = App { news, waker: Some(waker), desktop: std::mem::take(&mut self.desktop), ..App::with(saved, prefs, Some(backend.clone())) };
        self.s.focused = focused;
        self.days = backend.usage_days().unwrap_or_default();
        for id in open {
            self.open(Some(&id), None);
        }
        let env = mochi_backend::dev_env();
        if env.autostart {
            self.open(None, env.cwd);
        }
    }

    /// Open a session in a new tab. Finding its conversation takes a moment, so that happens on a
    /// thread, and the terminal arrives when it's ready.
    pub fn open(&mut self, resume: Option<&str>, cwd: Option<String>) {
        let size = self.term_room.get();
        let tab = self.s.open(resume, cwd, size, wall_ms());
        let Some(p) = self.s.tab(&tab).and_then(|t| self.s.plot(t)).map(|i| &self.s.world.plots[i]) else { return };
        let (session, cwd) = (p.session_id.clone(), p.cwd.clone());
        let (Some(backend), Some(waker)) = (self.backend.clone(), self.waker.clone()) else { return };
        let done = self.launched.0.clone();
        std::thread::spawn(move || {
            let wake = waker.clone();
            let r = Sessions::launch(&backend, &tab, session.as_deref(), cwd.as_deref().map(std::path::Path::new), size, move || wake());
            let _ = done.send((tab, r));
            waker();
        });
    }

    fn arrived(&mut self, (tab, r): Launched) {
        let Some(t) = self.s.tab(&tab) else { return };
        match r {
            Ok((term, session)) => {
                self.s.tabs[t].term = term;
                if let Some(p) = self.s.plot(t).map(|i| &mut self.s.world.plots[i]).filter(|p| p.session_id.as_deref() != Some(&session)) {
                    // a session with nothing to resume starts fresh under a new id
                    if p.session_id.is_some() {
                        p.title = None;
                    }
                    p.session_id = Some(session);
                }
                self.s.world.dirty = true;
            }
            Err(e) => self.s.tabs[t].term.feed(format!("\r\n\x1b[31mCould not start claude: {e}\x1b[0m\r\n").as_bytes()),
        }
    }

    /// Before each frame. True when something the window shows has changed.
    pub fn poll(&mut self, now: f64, tx: &mut Tx) -> bool {
        self.now = now;
        let ms = wall_ms();
        let mut changed = false;
        // first, so a session is known by its own id before its first hook is heard
        while let Ok(l) = self.launched.1.try_recv() {
            self.arrived(l);
            changed = true;
        }
        while let Ok(m) = self.news.1.try_recv() {
            self.desktop.hear(&m);
            match m {
                Message::Days(d) => self.days = d,
                m => self.s.hear(m, now, ms),
            }
            changed = true;
        }
        while let Ok((id, title, short)) = self.titled.1.try_recv() {
            self.asking.remove(&id);
            if let Some(p) = self.s.world.find(&id).map(|i| &mut self.s.world.plots[i]) {
                // even with no answer, so a failing claude isn't asked again and again
                (p.short_title, p.short_from) = (Some(short.unwrap_or_else(|| title.clone())), Some(title));
                self.s.world.dirty = true;
            }
            changed = true;
        }
        while let Ok((cwd, name)) = self.found.1.try_recv() {
            changed |= self.branches.insert(cwd, name.clone()) != Some(name);
        }
        changed |= self.terminals(now, ms);
        changed |= self.typing(now, tx);
        changed |= self.tend_pane(now, tx);
        changed |= self.step(now, ms, tx);
        changed |= dialogs::poll(self, now, ms, tx);
        self.desktop.follow(&self.s, &self.prefs, now);
        if self.desktop.update.due(|| self.s.world.plots.iter().any(mochi_core::life::occupied), now) {
            self.install();
            changed = true;
        }
        self.names();
        self.look_up_branches(now);
        if self.s.world.dirty && now >= self.save_at {
            self.save_at = now + 5.0;
            self.save(true);
        }
        changed
    }

    fn terminals(&mut self, now: f64, ms: f64) -> bool {
        let (room, mut changed, mut over) = (self.term_room.get(), false, Vec::new());
        for t in &mut self.s.tabs {
            let front = self.s.active.as_ref() == Some(&t.id);
            if front && room != t.term.size {
                t.term.resize(room);
                t.fx.reset();
                changed = true;
            }
            let was = t.term.ended;
            if t.term.pump() && front {
                changed = true;
                if let Some(look) = t.term.look().filter(|_| self.prefs.typing) {
                    t.fx.shown(&look, now);
                }
            }
            if t.term.ended && !was {
                // One that died right away keeps its tab open, so what it printed can be read.
                if ms - t.started > 5000.0 { over.push(t.id.clone()) } else { t.term.feed(b"\r\n\x1b[90m[claude exited]\x1b[0m\r\n") }
                changed = true;
            }
        }
        over.iter().for_each(|id| self.s.close(id));
        changed
    }

    /// Move the typing effects on; asks for the next frame only while they are moving.
    fn typing(&mut self, now: f64, tx: &mut Tx) -> bool {
        let last = self.stepped;
        let Some(t) = self.s.current() else {
            self.stepped = None;
            return last.is_some();
        };
        if !t.fx.busy() && last.is_none() {
            return false;
        }
        let burning = !t.fx.letters.is_empty();
        let term = &t.term;
        t.fx.step(last.map_or(0.0, |l| (now - l).clamp(0.0, 0.05)), now, |l| term.cell(l.col, l.row).is_some_and(|(ch, _)| ch == l.ch));
        let busy = t.fx.busy();
        let points = |n: usize, cell: f32| (n as f64 * cell as f64 / PX).ceil() as i32;
        let size = (points(t.term.size.cols, CELL.0), points(t.term.size.rows, CELL.1));
        if (self.canvas.w, self.canvas.h) != size {
            self.canvas = Raster::new(size.0, size.1);
        }
        self.canvas.clear();
        t.fx.draw(&mut self.canvas);
        self.desktop.play(&self.prefs, now, &[], &[], &std::mem::take(&mut t.fx.sounds));
        self.layer.set(size.0 as u32, size.1 as u32, self.canvas.px.clone());
        self.stepped = busy.then_some(now);
        if busy {
            tx.wake_at(now + 1.0 / 60.0);
        }
        burning || last.is_none() || !busy
    }

    /// Move the garden on: 30 times a second while anything moves, 15 when it's only breathing,
    /// or every frame with [ quality ]. Behind the terminal it carries on unseen.
    fn step(&mut self, now: f64, ms: f64, tx: &mut Tx) -> bool {
        if now < self.next_step {
            tx.wake_at(self.next_step);
            return false;
        }
        let dt = self.last_step.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        self.last_step = Some(now);
        let w = &mut self.s.world;
        let (vw, vh, scale) = self.garden_room.get();
        if vw > 0.0 && !self.prefs.terminal_only {
            w.resize((vw as f64, vh as f64), scale as f64);
        }
        w.looking_at = self.s.active.as_ref().and_then(|id| self.s.tabs.iter().find(|t| t.id == *id)).map(|t| t.plot.clone());
        w.update(dt, now, ms);
        self.desktop.play(&self.prefs, now, &std::mem::take(&mut w.sounds), &std::mem::take(&mut self.s.chimes), &[]);
        let busy = w.busy(now);
        self.next_step = now + if self.prefs.quality { 0.0 } else if busy { 1.0 / 30.0 } else { 1.0 / 15.0 };
        tx.wake_at(self.next_step.max(now + 0.001));
        // hidden in the tray it draws for nobody (but the first picture is there when it opens)
        if self.scene.frame.is_some() && !self.desktop.seen() {
            return false;
        }
        if self.prefs.terminal_only {
            // the faces on the garden path hop: drawn again only as they go up or come down
            let moved = std::mem::replace(&mut self.beat, ui::beat(now)) != self.beat;
            return moved && self.s.world.plots.iter().any(|p| p.live && (App::working(p) || p.bubble == Some(Bubble::Ask)));
        }
        self.scene.draw(&self.s.world, now, ms);
        if let Some(f) = &self.scene.frame {
            self.garden.set(f.w as u32, f.h as u32, f.px.clone());
        }
        // the picture updates by itself; the signs over it only move with the camera
        let c = self.s.world.cam;
        std::mem::replace(&mut self.cam, (c.x, c.y, c.zoom)) != self.cam || self.s.world.plots.iter().any(|p| !p.life.helpers.is_empty())
    }

    /// Ask for a short name for each AI title a session gets; one already short stays as it is.
    fn names(&mut self) {
        for i in 0..self.s.tabs.len() {
            let Some(p) = self.s.plot(i).map(|i| &mut self.s.world.plots[i]) else { continue };
            let Some(title) = p.title.clone().filter(|t| p.custom_title.is_none() && p.short_from.as_ref() != Some(t) && !self.asking.contains(&p.id)) else { continue };
            if title.chars().count() <= 22 && title.split_whitespace().count() <= 3 {
                (p.short_title, p.short_from) = (Some(title.clone()), Some(title));
                continue;
            }
            let (Some(b), Some(w)) = (self.backend.clone(), self.waker.clone()) else { continue };
            self.asking.insert(p.id.clone());
            let (id, project, prompt, done) = (p.id.clone(), project_name(p.cwd.as_deref().unwrap_or("")), p.first_prompt.clone(), self.titled.0.clone());
            std::thread::spawn(move || {
                let short = b.short_title(&project, &title, prompt.as_deref());
                let _ = done.send((id, title, short));
                w();
            });
        }
    }

    fn look_up_branches(&mut self, now: f64) {
        let Some(w) = &self.waker else { return };
        for t in 0..self.s.tabs.len() {
            let Some(cwd) = self.s.plot(t).and_then(|i| self.s.world.plots[i].cwd.clone()) else { continue };
            if self.branch_at.get(&cwd).is_some_and(|at| now - at < BRANCH_AGE) {
                continue;
            }
            self.branch_at.insert(cwd.clone(), now);
            let (done, w) = (self.found.0.clone(), w.clone());
            std::thread::spawn(move || {
                let name = mochi_backend::branch_of(std::path::Path::new(&cwd));
                let _ = done.send((cwd, name));
                w();
            });
        }
    }

    /// Write the garden and the switches down; `later`: on a thread, so no frame waits for the disk.
    pub fn save(&mut self, later: bool) {
        self.s.world.dirty = false;
        self.prefs.usage = self.s.world.usage.clone();
        let Some(b) = self.backend.clone() else { return };
        let (saved, prefs) = (self.s.saved(), self.prefs.clone());
        let write = move || {
            if let Err(e) = b.save_garden(&saved.write()) {
                eprintln!("mochi garden: the garden could not be saved: {e}");
            }
            let text = serde_json::to_string_pretty(&prefs).unwrap_or_default();
            let _ = std::fs::write(mochi_backend::data_dir(IDENTIFIER).join("prefs.json"), text);
        };
        if later { drop(std::thread::spawn(write)) } else { write() }
    }

    pub fn change(&mut self, f: impl FnOnce(&mut Prefs)) {
        f(&mut self.prefs);
        if let Some(b) = &self.backend {
            b.set_free_time(self.prefs.free_time);
        }
        if !self.prefs.typing {
            self.s.tabs.iter_mut().for_each(|t| t.fx.reset());
        }
        self.next_step = 0.0;
        self.s.world.dirty = true;
        self.save_at = 0.0;
    }

    /// Someone clicked in the garden: its mochi's session comes to the front, with a card for
    /// acting right there; one that's packed up is resumed.
    /// The pointer moved over the garden: it's a hand over a plot or a mochi.
    pub fn hover(&mut self, at: (f32, f32), tx: &mut Tx) {
        self.pointer = at;
        let over = self.s.world.at(at.0 as f64, at.1 as f64).is_some();
        if std::mem::replace(&mut self.over, over) == over {
            tx.live_only();
        }
    }

    pub fn pick(&mut self, tx: &mut Tx) {
        let (x, y) = self.pointer;
        let Some(p) = self.s.world.at(x as f64, y as f64).map(|i| &self.s.world.plots[i]) else { return };
        let (plot, asleep) = (p.id.clone(), p.session_id.is_some());
        if let Some(tab) = self.s.tabs.iter().find(|t| t.plot == plot).map(|t| t.id.clone()) {
            self.select(&tab);
            dialogs::card::open(self, plot, tx);
        } else if asleep {
            self.open(Some(&plot), None);
        }
    }

    /// Show a session's terminal; a helper's conversation gives way to it.
    pub fn select(&mut self, tab: &str) {
        self.dialogs.helper = None;
        self.s.select(tab);
    }

    /// The app's own keys, which the terminal never sees; then everything else goes to the program.
    pub fn key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        self.desktop.update.typed(tx.clock());
        if dialogs::key(self, ev, tx) {
            return true;
        }
        let m = ev.mods;
        let ids: Vec<String> = self.s.tabs.iter().map(|t| t.id.clone()).collect();
        let mac = cfg!(target_os = "macos");
        if ev.key == Key::Tab && m.ctrl && !ids.is_empty() {
            let at = ids.iter().position(|i| Some(i) == self.s.active.as_ref()).unwrap_or(0);
            let next = (at + if m.shift { ids.len() - 1 } else { 1 }) % ids.len();
            self.select(&ids[next]);
            return true;
        }
        if ev.key == Key::Enter && m.cmd && m.shift {
            self.change(|p| p.terminal_only = !p.terminal_only);
            return true;
        }
        let letter = |c: char| ev.is_command(c) && (mac || m.shift);
        if letter('t') {
            dialogs::menu::toggle(self, None, tx);
        } else if letter('w') {
            if let Some(id) = self.s.active.clone() {
                self.s.close(&id);
            }
        } else if letter('v') {
            tx.read_clipboard(|app: &mut App, c, _| app.paste(Some(c.text())));
        } else if ev.is_command('c') && (mac || m.shift || self.has_selection()) {
            self.copy(tx);
        } else if let Some(n) = ('1'..='9').position(|c| ev.is_command(c)).filter(|_| !m.shift) {
            if let Some(id) = ids.get(n) {
                self.select(id);
            }
        } else {
            return self.send_key(ev, tx);
        }
        true
    }

    pub fn paste(&mut self, text: Option<&str>) {
        if self.dialogs.hold_keys() {
            return;
        }
        let Some(t) = self.s.current() else { return };
        match text.filter(|s| !s.is_empty()) {
            Some(s) => t.term.paste(s),
            // Only a picture there, like a fresh screenshot: Claude Code reads it itself when it
            // gets its own image-paste key (Ctrl+V on a Mac, Alt+V elsewhere).
            None => t.term.type_in(if cfg!(target_os = "macos") { b"\x16".to_vec() } else { b"\x1bv".to_vec() }),
        }
    }

    fn send_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let m = ev.mods;
        let press = match &ev.key {
            Key::Text(t) if !m.cmd || m.ctrl => Press::Text(t.clone()),
            Key::Command(c) if m.ctrl => Press::Text(c.to_string()),
            Key::Enter => Press::Enter,
            Key::Backspace => Press::Backspace,
            Key::Delete => Press::Delete,
            Key::Tab => Press::Tab,
            Key::Escape => Press::Escape,
            Key::Up => Press::Up,
            Key::Down => Press::Down,
            Key::Left => Press::Left,
            Key::Right => Press::Right,
            Key::Home => Press::Home,
            Key::End => Press::End,
            Key::PageUp => Press::PageUp,
            Key::PageDown => Press::PageDown,
            _ => return false,
        };
        let Some(t) = self.s.current() else { return false };
        let bytes = term::encode(&press, Held { shift: m.shift, ctrl: m.ctrl, alt: m.alt }, t.term.mode());
        self.type_in(bytes, tx);
        true
    }

    /// Something typed: the effects see it, and the program gets it.
    pub fn type_in(&mut self, bytes: Vec<u8>, tx: &mut Tx) {
        // whatever covers the terminal keeps what you type from it
        if self.dialogs.hold_keys() {
            return;
        }
        let typing = self.prefs.typing;
        let Some(t) = self.s.current() else { return };
        if let (true, Ok(typed)) = (typing, std::str::from_utf8(&bytes)) {
            t.fx.input(typed, t.term.look().as_ref(), tx.clock());
            tx.request_poll();
        }
        t.term.type_in(bytes);
    }

    pub fn focus(&mut self, on: bool) {
        self.s.focused = on;
        if !on {
            self.dialogs.menu = None;
        }
        self.s.look();
    }

    /// The session's name: yours, else the short one for its current title, else the title.
    pub fn name(p: &Plot) -> String {
        let auto = || p.short_title.clone().filter(|_| p.short_from == p.title).or(p.title.clone());
        p.custom_title.clone().or_else(auto).unwrap_or_else(|| "new session".into())
    }

    /// The same with the mochi's own name in front, if it picked one.
    pub fn title(p: &Plot) -> String {
        let name = App::name(p);
        p.name.as_ref().map_or(name.clone(), |n| format!("{n} · {name}"))
    }

    pub fn working(p: &Plot) -> bool {
        p.activity == Activity::Working || !p.life.helpers.is_empty()
    }
}
