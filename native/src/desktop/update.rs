//! A new build is waiting: a bar says so, and it installs itself once the garden is quiet, so a
//! half-written prompt is never lost and no session or subagent is cut off. Open sessions come
//! back after the restart, but a subagent does not.

use rune::{El, col, el, row};

use crate::app::App;
use crate::ui::{button, c, say, LINE};

/// Nobody busy for this long (s)...
const QUIET: f64 = 15.0;
/// ...and no key pressed for this long.
const TYPING: f64 = 20.0;
/// A letter's width in the bar, and the button's (points).
const LETTER: f32 = 7.23;
const BUTTON: f32 = 134.0;

#[derive(Default, PartialEq)]
enum State {
    #[default]
    None,
    /// ready, and its version (a local build has none)
    Ready(Option<String>),
    Installing,
    /// why, and what happens now
    Failed(String),
}

#[derive(Default)]
pub struct Update {
    state: State,
    quiet_since: Option<f64>,
    typed_at: Option<f64>,
}

impl Update {
    pub fn ready(&mut self, version: Option<String>) {
        (self.state, self.quiet_since) = (State::Ready(version), None);
    }

    /// A release that couldn't be fetched is tried again by itself.
    pub fn failed(&mut self, why: &str) {
        self.state = State::Failed(format!("{why} · it'll try again later"));
    }

    pub fn typed(&mut self, now: f64) {
        self.typed_at = Some(now);
    }

    /// Is this the moment to install?
    pub fn due(&mut self, busy: impl FnOnce() -> bool, now: f64) -> bool {
        if !matches!(self.state, State::Ready(_)) {
            return false;
        }
        if self.typed_at.is_some_and(|t| now - t < TYPING) || busy() {
            self.quiet_since = None;
            return false;
        }
        now - *self.quiet_since.get_or_insert(now) >= QUIET
    }

    /// What the bar says, and whether it has its button.
    fn words(&self) -> Option<(String, bool)> {
        Some(match &self.state {
            State::None => return None,
            State::Ready(v) => (format!("{}ready · installs when your mochis are idle", v.as_ref().map_or("update ".into(), |v| format!("v{v} "))), true),
            State::Installing => ("updating…".into(), false),
            State::Failed(why) => (format!("update failed: {why}"), false),
        })
    }

    /// The bar and its height: as many lines as its words need.
    pub fn bar(&self, w: f32) -> Option<(El, f32)> {
        let (text, waiting) = self.words()?;
        let room = w - 28.0 - if waiting { BUTTON } else { 0.0 };
        let lines = (text.chars().count() as f32 / (room / LETTER - 3.0)).ceil(); // (less a bit for whole words)
        let h = 12.0 + 16.0 * lines;
        let line = row().w(w).h(h - 1.0).px(14.0).justify_between().items_center().child(say(text, 12.0, 0x8fc78f).w(room).wrap())
            .children(waiting.then(|| button("[ install now ]", true, "Restart into the new version now", App::install)));
        Some((col().size(w, h).child(line).child(el().size(w, 1.0).fill(c(LINE))), h))
    }
}

impl App {
    /// Save, hand over to the helper that swaps the new build in, and quit.
    pub fn install(&mut self) {
        self.desktop.update.state = State::Installing;
        self.save(false);
        let done = self.backend.as_ref().map_or(Err("nothing is running".into()), |b| b.apply_update(!self.desktop.seen()));
        match done {
            Ok(()) => self.desktop.quit(),
            Err(e) => self.desktop.update.state = State::Failed(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::plot::Saved;

    #[test]
    fn an_update_waits_until_nobody_is_busy_and_nothing_was_typed() {
        let mut u = Update::default();
        assert!(!u.due(|| false, 100.0) && u.words().is_none());
        u.typed(95.0);
        u.ready(None);
        assert!(!u.due(|| false, 100.0), "typed five seconds ago");
        assert!(!u.due(|| false, 115.0) && !u.due(|| false, 129.0));
        assert!(!u.due(|| true, 129.5), "someone started work: the wait begins again");
        assert!(!u.due(|| false, 131.0) && !u.due(|| false, 145.0) && u.due(|| false, 146.0));
        u.typed(146.0);
        assert!(!u.due(|| false, 147.0));
        u.failed("no network");
        assert!(!u.due(|| false, 900.0));
    }

    #[test]
    fn the_bar_says_what_is_going_on() {
        let mut u = Update::default();
        u.ready(Some("0.2.0".into()));
        assert_eq!(u.words().unwrap(), ("v0.2.0 ready · installs when your mochis are idle".into(), true));
        u.ready(None);
        assert_eq!(u.words().unwrap(), ("update ready · installs when your mochis are idle".into(), true));
        u.failed("no network");
        assert_eq!(u.words().unwrap(), ("update failed: no network · it'll try again later".into(), false));
    }

    #[test]
    fn installing_with_nothing_to_install_says_so() {
        let mut a = App::staged(Saved::default());
        a.desktop.update.ready(None);
        a.install();
        assert_eq!(a.desktop.update.words().unwrap(), ("update failed: nothing is running".into(), false));
    }

    /// The window with a build waiting, wide, narrow and with the garden covered, saved in target/
    /// to look at (it needs a GPU): cargo test pictures -- --ignored
    #[test]
    #[ignore]
    fn pictures() {
        for (name, w, covered) in [("wide", 1500.0, false), ("narrow", 900.0, false), ("covered", 1100.0, true)] {
            let mut a = App::staged(Saved::default());
            (0..3).for_each(|_| a.open(None, None));
            a.prefs.terminal_only = covered;
            a.desktop.update.ready(None);
            let file = format!("{}/target/update-{name}.png", env!("CARGO_MANIFEST_DIR"));
            let spec = rune::AppSpec { poll: Some(App::poll), ..rune::AppSpec::new("update", (w, 600.0), || App::staged(Saved::default()), crate::ui::view) };
            rune::App::new(spec).with_state(a).args(["--snap".into(), file.clone()]).try_run().unwrap();
            println!("{file}");
        }
    }
}
