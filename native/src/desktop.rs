//! The app outside its window: sounds, the tray icon, the mochis that peek up over the Dock, and
//! installing a new build when the garden is quiet.

mod peek;
pub mod sound;
mod tray;
mod update;

use mochi_backend::Message;
use mochi_core::life::Out;
use mochi_core::plot::Activity;
use mochi_core::{life, tools, typefx};
use rune::{AppHandle, CloseResponse, OverlayHandle, QuitReason, QuitResponse, Taskbar, TaskbarProgress, Tray, Tx, WindowHandle};

use crate::app::{App, IDENTIFIER, Prefs};
use crate::dialogs;
use crate::sessions::{Chime, Sessions};
use peek::{News, Peek, Peeker};
use sound::{Sounds, Speaker};
use update::Update;

/// Asking whether a full-screen app is in front is cheap, but not for every frame (s).
const LOOK_EVERY: f64 = 1.0;

/// Without its handles (in tests and staged pictures) it still works everything out, and nothing
/// is heard or shown.
#[derive(Default)]
pub struct Desktop {
    sounds: Sounds,
    speaker: Option<Speaker>,
    app: Option<AppHandle<App>>,
    window: Option<WindowHandle>,
    peek: Option<OverlayHandle<Peek>>,
    tray: Option<Tray>,
    told: News,
    working: bool,
    /// a full-screen app is in front, and when that was last looked at
    covered: (bool, f64),
    pub update: Update,
}

/// Claim the app's one place. False when it already runs: its window has been brought forward
/// instead. A scratch garden is an app of its own.
pub fn first() -> bool {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let id = std::env::var_os("MOCHI_DATA_DIR").map_or(IDENTIFIER.into(), |dir| {
        let mut h = DefaultHasher::new();
        dir.hash(&mut h);
        format!("{IDENTIFIER}.{:08x}", h.finish() as u32)
    });
    rune::single_instance_with(&id, rune::SingleInstanceOptions::new().macos_bundled(true))
}

/// The window the mochis peek up in.
fn overlay(app: &mut rune::App<App>) -> OverlayHandle<Peek> {
    let open = app.handle();
    let peek = app.overlay(Peek::overlay(), Peek::new(move |tab| {
        let tab = tab.to_string();
        open.update(move |a, _| a.select(&tab));
        open.open();
    }));
    let own = peek.clone();
    peek.update(|p, _| p.handle = Some(own));
    peek
}

/// Give a real run its tray icon, its peeking mochis and its voice.
pub fn attach(mut app: rune::App<App>) -> rune::App<App> {
    let (handle, peek) = (app.handle(), overlay(&mut app));
    let mine = handle.clone();
    handle.update(move |a, _| {
        a.desktop.speaker = Some(Speaker::new());
        a.desktop.peek = Some(peek);
        a.desktop.tray = tray::put_up(mine.clone());
        a.desktop.app = Some(mine);
    });
    app = app.on_window(move |w| {
        let w = w.clone();
        handle.update(move |a, _| a.desktop.window = Some(w));
    });
    if std::env::args().any(|a| a == "--hidden") { app.windowless() } else { app }
}

impl App {
    /// The window's close button: with sessions open you're asked whether to keep them going.
    pub fn close_asked(&mut self, tx: &mut Tx) -> CloseResponse {
        if dialogs::may_leave(self, tx) {
            tx.quit();
        }
        CloseResponse::Defer
    }

    /// Cmd+Q asks the same, bringing the window back to ask in. A shutdown doesn't wait for that.
    pub fn quit_asked(&mut self, why: QuitReason, tx: &mut Tx) -> QuitResponse {
        if why != QuitReason::User || dialogs::may_leave(self, tx) {
            return QuitResponse::Quit;
        }
        if !self.desktop.seen() {
            self.reopened();
        }
        QuitResponse::Defer
    }

    /// The Dock icon was clicked, or the app was started a second time.
    pub fn reopened(&mut self) -> bool {
        self.desktop.app.iter().for_each(AppHandle::open);
        self.desktop.app.is_some()
    }
}

impl Desktop {
    /// Is the window up, rather than hidden in the tray or minimized?
    pub fn seen(&self) -> bool {
        self.app.as_ref().is_none_or(|a| a.is_visible() && a.is_minimized() != Some(true))
    }

    pub fn quit(&self) {
        self.app.iter().for_each(AppHandle::quit);
    }

    /// What there was to hear since the last frame.
    pub fn play(&mut self, prefs: &Prefs, now: f64, garden: &[life::Sound], chimes: &[Chime], typing: &[typefx::Sound]) {
        let (mode, seen) = (prefs.sound, self.seen());
        let mut notes = vec![];
        garden.iter().for_each(|s| notes.extend(self.sounds.garden(mode, seen, *s, now)));
        chimes.iter().for_each(|c| notes.extend(self.sounds.chime(mode, *c)));
        typing.iter().for_each(|s| notes.extend(self.sounds.typing(mode, *s, now)));
        if let Some(s) = self.speaker.as_ref().filter(|_| !notes.is_empty()) {
            s.play(notes);
        }
    }

    /// News from the backend, for what's outside the window.
    pub fn hear(&mut self, m: &Message) {
        match m {
            Message::UpdateReady { version } => self.update.ready(version.clone()),
            Message::UpdateFailed(e) => self.update.failed(e),
            Message::Tokens(n) => self.tokens(&n.tab, n.delta),
            Message::ClaudeHook(h) => {
                if !h.first {
                    self.tokens(&h.tab, h.delta);
                }
                let (Some(peek), Some(id)) = (&self.peek, h.raw["agent_id"].as_str().map(String::from)) else { return };
                match (h.event.as_str(), h.agent_tokens) {
                    ("PreToolUse" | "PostToolUse", _) => peek.update_if(move |p, tx| p.hear(tx, |p, t| p.helper_worked(&id, t))),
                    ("SubagentStop", Some(n)) => peek.update_if(move |p, tx| p.hear(tx, |p, _| p.helper_done(&id, n as f64))),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn tokens(&self, tab: &str, n: u64) {
        if let Some(peek) = self.peek.as_ref().filter(|_| n > 0) {
            let tab = tab.to_string();
            peek.update_if(move |p, tx| p.hear(tx, |p, _| p.tokens(&tab, n as f64)));
        }
    }

    /// After each frame: pass on what has changed.
    pub fn follow(&mut self, s: &Sessions, prefs: &Prefs, now: f64) {
        if now - self.covered.1 >= LOOK_EVERY {
            self.covered = (self.app.is_some() && full_screen(), now);
        }
        let in_view = s.focused && !prefs.terminal_only && self.seen();
        let mut news = News { up: prefs.tray && !in_view && !self.covered.0, mochis: peekers(s), inset: self.told.inset };
        let working = news.mochis.iter().any(|m| m.working);
        if working != self.working {
            self.working = working;
            self.tray.iter().for_each(|t| t.set_tooltip(if working { "Mochi Garden: mochis working" } else { tray::NAME }));
            // a Mac's Dock icon has no such state
            if cfg!(not(target_os = "macos")) {
                self.window.iter().for_each(|w| w.set_taskbar(Taskbar::new().progress(if working { TaskbarProgress::Busy } else { TaskbarProgress::None })));
            }
        }
        if !s.focused && wants_you(&self.told.mochis, &news.mochis) {
            self.window.iter().for_each(|w| w.flash(true));
        }
        if news == self.told {
            return;
        }
        if let Some(peek) = &self.peek {
            if news.up {
                news.inset = self.inset(peek::points(&news.mochis));
            }
            let told = news.clone();
            peek.update_if(move |p, tx| p.hear(tx, |p, t| p.tell(told, t)));
        }
        self.told = news;
    }

    /// How far from the screen's right side the overlay goes.
    fn inset(&self, w: f32) -> f32 {
        let all = rune::displays();
        let Some(d) = all.iter().find(|d| d.primary).or(all.first()) else { return 0.0 };
        let ((x, y), (aw, ah)) = d.work_area();
        let mac = cfg!(target_os = "macos");
        let bottom = if mac { d.position.1 + d.size.1 as i32 } else { y + ah as i32 };
        let points = |px: i32| (px as f64 / d.scale) as f32;
        let area = (points(x), points(x + aw as i32));
        // the edge an overlay is placed from: a Mac's whole screen, elsewhere without the taskbar
        let edge = if mac { points(d.position.0 + d.size.0 as i32) } else { area.1 };
        let icon = self.tray.as_ref().and_then(Tray::rect).filter(|r| r[1] + r[3] >= bottom - 4 && r[0] > x).map(|r| points(r[0] + r[2] / 2));
        edge - right_side(area, icon, w)
    }
}

/// Where the overlay's right side goes: centred over the tray icon when that is on the taskbar,
/// else in the screen's corner (a Mac's icon is up in the menu bar), and always on the screen.
fn right_side(area: (f32, f32), icon: Option<f32>, w: f32) -> f32 {
    let middle = icon.unwrap_or(area.1 - 60.0);
    (middle - w / 2.0).min(area.1 - w).max(area.0) + w
}

/// Every open session, as the overlay shows it.
fn peekers(s: &Sessions) -> Vec<Peeker> {
    let all = s.tabs.iter().enumerate().filter_map(|(i, t)| Some((t, &s.world.plots[s.plot(i)?])));
    all.filter(|(_, p)| p.live).map(|(t, p)| Peeker {
        tab: t.id.clone(),
        flavour: p.flavour.clone(),
        working: p.activity == Activity::Working,
        bubble: p.bubble,
        outfit: tools::outfit_of(p),
        title: App::title(p),
        helpers: p.life.helpers.iter().filter(|h| h.state != Out::Returning).map(|h| (h.id.clone(), h.label.clone())).collect(),
    }).collect()
}

/// Has a mochi something new to say?
fn wants_you(before: &[Peeker], now: &[Peeker]) -> bool {
    now.iter().any(|m| m.bubble.is_some() && before.iter().find(|b| b.tab == m.tab).and_then(|b| b.bubble) != m.bubble)
}

/// Is a full-screen app in front (a game, a film)? No mochi peeks over that.
#[cfg(target_os = "macos")]
fn full_screen() -> bool {
    /// NSApplicationPresentationFullScreen
    const FULL_SCREEN: usize = 1 << 10;
    let Some(class) = rune_objc::lookup_class(c"NSApplication") else { return false };
    // SAFETY: called on the window's thread, as AppKit asks; the shared application lives as long
    // as the process, and this only reads a number from it.
    let options: usize = unsafe {
        let app: *mut rune_objc::AnyObject = rune_objc::msg_send![class, sharedApplication];
        rune_objc::msg_send![app, currentSystemPresentationOptions]
    };
    options & FULL_SCREEN != 0
}

/// Elsewhere the mochis stand on the taskbar, which goes away with everything on it.
#[cfg(not(target_os = "macos"))]
fn full_screen() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::plot::{Bubble, Saved};

    /// Two open sessions, the window in front.
    fn app() -> App {
        let mut a = App::staged(Saved::default());
        a.open(None, None);
        a.open(None, None);
        a.focus(true);
        a.desktop.follow(&a.s, &a.prefs, 1.0);
        a
    }
    fn up(a: &mut App, f: impl FnOnce(&mut App)) -> bool {
        f(a);
        a.desktop.follow(&a.s, &a.prefs, 2.0);
        a.desktop.told.up
    }

    #[test]
    fn the_mochis_peek_up_only_while_the_garden_is_out_of_sight() {
        let mut a = app();
        assert!(!a.desktop.told.up && a.desktop.told.mochis.len() == 2);
        assert!(up(&mut a, |a| a.focus(false)));
        assert!(!up(&mut a, |a| a.prefs.tray = false));
        assert!(up(&mut a, |a| a.prefs.tray = true));
        assert!(!up(&mut a, |a| a.focus(true)));
        assert!(up(&mut a, |a| a.prefs.terminal_only = true), "in front, but the garden is covered");
        assert!(!up(&mut a, |a| { a.prefs.terminal_only = false; let id = a.s.tabs[0].id.clone(); a.s.close(&id) }));
        assert_eq!(a.desktop.told.mochis.len(), 1, "a closed session's mochi has gone");
    }

    #[test]
    fn a_new_bubble_asks_for_you_once() {
        let mut a = app();
        let before = peekers(&a.s);
        a.s.world.plots[0].bubble = Some(Bubble::Ask);
        let asks = peekers(&a.s);
        assert!(wants_you(&before, &asks) && !wants_you(&asks, &asks) && !wants_you(&asks, &before));
        a.s.world.plots[0].bubble = Some(Bubble::Done);
        assert!(wants_you(&asks, &peekers(&a.s)));
    }

    #[test]
    fn the_row_stands_over_the_tray_icon_or_in_the_corner_and_never_off_the_screen() {
        let screen = (0.0, 1920.0);
        assert_eq!(right_side(screen, None, 141.0), 1920.0, "a Mac: the corner beside the Dock");
        assert_eq!(right_side((0.0, 1850.0), None, 141.0), 1850.0, "clear of a Dock on the right");
        assert_eq!(right_side(screen, Some(1700.0), 200.0), 1800.0, "centred over the icon");
        assert_eq!(right_side(screen, Some(1900.0), 200.0), 1920.0);
        assert_eq!(right_side((100.0, 400.0), Some(120.0), 200.0), 300.0);
        assert_eq!(right_side((0.0, 300.0), None, 900.0), 900.0, "more mochis than fit start at the left");
    }

    #[test]
    fn closing_asks_only_with_sessions_open() {
        let mut a = app();
        let spec = || rune::AppSpec::new("t", (10.0, 10.0), || App::staged(Saved::default()), |_: &App, _: &mut rune::Cx<App>| rune::el());
        let asks = |a: App| {
            let mut answer = None;
            rune::App::new(spec()).with_state(a).headless_runtime((10.0, 10.0), rune::Env::default()).update(|a, tx| answer = Some((a.close_asked(tx), a.dialogs.modal.is_some())));
            answer.unwrap()
        };
        assert_eq!(asks(app()), (CloseResponse::Defer, true));
        a.s.tabs.iter().map(|t| t.id.clone()).collect::<Vec<_>>().iter().for_each(|id| a.s.close(id));
        assert_eq!(asks(a), (CloseResponse::Defer, false), "it quits");
    }

    /// The whole desktop with the window behind and the mochis peeking up in its corner, saved in
    /// target/ to look at (it needs a GPU): cargo test pictures -- --ignored
    #[test]
    #[ignore]
    fn pictures() {
        let target = |f: &str| format!("{}/target/{f}.png", env!("CARGO_MANIFEST_DIR"));
        let sky = rune::Pixels::from_rgba(2880, 1800, [0x5b, 0x7f, 0xa6, 0xff].repeat(2880 * 1800));
        std::fs::write(target("backdrop"), sky.to_png().unwrap()).unwrap();
        let mut a = app();
        a.focus(false);
        (a.s.world.plots[0].activity, a.s.world.plots[1].bubble) = (Activity::Working, Some(Bubble::Ask));
        let spec = rune::AppSpec { poll: Some(App::poll), ..rune::AppSpec::new("desktop", (900.0, 560.0), || App::staged(Saved::default()), crate::ui::view) };
        let mut app = rune::App::new(spec).with_state(a);
        let peek = overlay(&mut app);
        app.handle().update(move |a, _| a.desktop.peek = Some(peek));
        let args = ["--desktop", &target("backdrop"), "--frames", "90", "--snap", &target("desktop")].map(String::from);
        app.args(args).try_run().unwrap();
    }
}
