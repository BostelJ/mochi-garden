//! Your Claude usage, from Claude Code's status line and the app's own live check. The garden
//! shows it as sky: the 5-hour window is the time of day, the week is the season. A plan with no
//! 5-hour limit has only the week: no 5-hour bar, and the sky stays a calm late morning.
//! Times are seconds since 1970 (`now`), except the moments the sky celebrates, which are on the
//! garden's own clock (`t`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// How much of a limit is used (percent), and when it refills; None when it wasn't said.
pub type Reading = Option<(f64, Option<f64>)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Span {
    Five,
    Week,
}

/// One limit: how much of it is used (percent), and when it refills.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub used: f64,
    pub resets_at: Option<f64>,
    /// its reset time has passed: full again, until the next report
    #[serde(skip)]
    pub lapsed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub name: String,
    pub used: f64,
    pub resets_at: Option<f64>,
}

/// Claude Code's note on whether you hold an unused limit reset (times in ms, as it writes them).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reset {
    pub held: bool,
    pub checked_at: f64,
    pub valid_until: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    five: Option<Window>,
    week: Option<Window>,
    models: Vec<Model>,
    pub reset: Option<Reset>,
    /// when a new 5-hour window, or a new week, was last noticed
    #[serde(skip)]
    pub sunrise_at: Option<f64>,
    #[serde(skip)]
    pub spring_at: Option<f64>,
    /// What each tab's status line said last. A tab's numbers are what its own claude heard on its
    /// last reply, repeated every 15 s, so a tab left alone keeps reporting old ones between the
    /// fresh ones of the tab you're using. Only a change is news.
    #[serde(skip)]
    heard: HashMap<(String, Span), (f64, Option<f64>)>,
    #[serde(skip)]
    lapsed_seen: HashMap<Span, bool>,
}

impl Window {
    fn as_of(&self, now: f64) -> Window {
        match self.resets_at {
            Some(r) if now > r => Window { used: 0.0, resets_at: None, lapsed: true },
            _ => self.clone(),
        }
    }

    /// What's left of it, 0 to 1.
    pub fn left(&self) -> f64 {
        (1.0 - self.used / 100.0).clamp(0.0, 1.0)
    }
}

impl Usage {
    fn slot(&mut self, span: Span) -> &mut Option<Window> {
        match span {
            Span::Five => &mut self.five,
            Span::Week => &mut self.week,
        }
    }

    pub fn current(&self, span: Span, now: f64) -> Option<Window> {
        match span {
            Span::Five => &self.five,
            Span::Week => &self.week,
        }
        .as_ref()
        .map(|w| w.as_of(now))
    }

    /// The per-model weekly windows as of now (Fable's).
    pub fn models(&self, now: f64) -> Vec<(String, Window)> {
        self.models.iter().map(|m| (m.name.clone(), Window { used: m.used, resets_at: m.resets_at, lapsed: false }.as_of(now))).collect()
    }

    /// With no numbers yet it's a calm late-morning spring day (and always late morning on a plan
    /// with no 5-hour limit).
    pub fn five_left(&self, now: f64) -> f64 {
        self.current(Span::Five, now).map_or(0.65, |w| w.left())
    }
    pub fn week_left(&self, now: f64) -> f64 {
        self.current(Span::Week, now).map_or(0.85, |w| w.left())
    }

    /// A status line's numbers, from the tab whose claude said them.
    pub fn report(&mut self, five: Reading, week: Reading, tab: &str, now: f64, t: f64) {
        if week.is_some() && five.is_none() {
            self.five = None;
        }
        for (span, reading) in [(Span::Five, five), (Span::Week, week)] {
            let Some((used, resets)) = reading else { continue };
            let before = self.heard.insert((tab.into(), span), (used, resets));
            if resets.is_some_and(|r| r < now) {
                continue; // a window that's already over
            }
            // A tab's first report may be days old (a new claude starts from a cached copy): it
            // only counts when nothing better is known.
            let known = self.current(span, now).is_some_and(|w| !w.lapsed);
            if known && before.is_none_or(|b| b == (used, resets)) {
                continue;
            }
            self.take(span, used, resets, now, t);
        }
    }

    /// The app's own live check: the server's numbers right now, so they always count. `models`:
    /// each model's own weekly window (its name, how much is used, when it refills).
    pub fn live(&mut self, five: Reading, week: Reading, models: Option<Vec<(String, f64, Option<f64>)>>, reset: Option<Reset>, now: f64, t: f64) {
        if week.is_some() && five.is_none() {
            self.five = None;
        }
        for (span, reading) in [(Span::Five, five), (Span::Week, week)] {
            if let Some((used, resets)) = reading {
                self.take(span, used, resets, now, t);
            }
        }
        if let Some(list) = models {
            self.models = list.into_iter().map(|(name, used, resets_at)| Model { name, used, resets_at }).collect();
        }
        self.reset = reset.or(self.reset.take());
    }

    fn take(&mut self, span: Span, used: f64, resets_at: Option<f64>, now: f64, t: f64) {
        let before = self.current(span, now);
        *self.slot(span) = Some(Window { used, resets_at, lapsed: false });
        // a big jump back up is a new window: celebrate it
        if before.is_some_and(|b| b.used - used > 25.0) {
            self.refill(span, t);
        }
    }

    fn refill(&mut self, span: Span, t: f64) {
        match span {
            Span::Five => self.sunrise_at = Some(t),
            Span::Week => self.spring_at = Some(t),
        }
    }

    /// Notice resets while the app sits open, even with no session reporting.
    pub fn check_resets(&mut self, now: f64, t: f64) {
        for span in [Span::Five, Span::Week] {
            let lapsed = self.current(span, now).is_some_and(|w| w.lapsed);
            if lapsed && self.lapsed_seen.insert(span, true) != Some(true) {
                self.refill(span, t);
            } else if !lapsed {
                self.lapsed_seen.insert(span, false);
            }
        }
    }

    /// Claude Code re-checks the unused reset at most every three days and trusts its answer until
    /// `valid_until`; past either, it's not known any more.
    pub fn reset_held(&self, now_ms: f64) -> bool {
        self.reset.as_ref().is_some_and(|r| r.held && now_ms < r.valid_until && now_ms - r.checked_at < 3.0 * 86400e3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_800_000_000.0;
    const LATER: f64 = NOW + 3600.0;
    const FIVE: Reading = Some((40.0, Some(LATER)));

    fn week(used: f64) -> Reading {
        Some((used, Some(LATER * 2.0)))
    }
    fn used(u: &Usage, span: Span) -> Option<f64> {
        u.current(span, NOW).map(|w| w.used)
    }
    fn held() -> Reset {
        Reset { held: true, checked_at: NOW * 1e3 - 3600e3, valid_until: NOW * 1e3 + 86400e3 }
    }

    #[test]
    fn a_report_of_the_week_alone_means_there_is_no_five_hour_limit() {
        let mut u = Usage::default();
        u.report(FIVE, week(16.0), "a", NOW, 0.0);
        assert_eq!((used(&u, Span::Five), used(&u, Span::Week)), (Some(40.0), Some(16.0)));
        u.report(None, None, "a", NOW, 0.0);
        assert_eq!(used(&u, Span::Five), Some(40.0), "a report with no limits changes nothing");
        u.report(None, week(16.0), "a", NOW, 0.0);
        assert_eq!((used(&u, Span::Five), u.five_left(NOW)), (None, 0.65));
    }

    #[test]
    fn a_tab_repeating_its_old_numbers_does_not_undo_a_fresher_tab() {
        let mut u = Usage::default();
        for (tab, n) in [("idle", 40.0), ("busy", 40.0), ("busy", 50.0)] {
            u.report(None, week(n), tab, NOW, 0.0);
        }
        for _ in 0..4 {
            u.report(None, week(40.0), "idle", NOW, 0.0);
            u.report(None, week(50.0), "busy", NOW, 0.0);
            assert_eq!(used(&u, Span::Week), Some(50.0));
        }
        u.report(None, week(52.0), "idle", NOW, 0.0);
        assert_eq!(used(&u, Span::Week), Some(52.0), "until it hears something new");
        u.report(None, week(12.0), "new", NOW, 0.0);
        assert_eq!(used(&u, Span::Week), Some(52.0), "a first report may be days old");
        u.report(None, Some((90.0, Some(NOW - 60.0))), "busy", NOW, 0.0);
        assert_eq!(used(&u, Span::Week), Some(52.0), "that window has already ended");
    }

    #[test]
    fn the_live_check_always_counts_and_brings_fables_window() {
        let mut u = Usage::default();
        u.report(FIVE, week(16.0), "stale", NOW, 0.0);
        u.live(None, week(50.0), Some(vec![("Fable".into(), 97.0, Some(LATER))]), Some(held()), NOW, 0.0);
        assert_eq!((used(&u, Span::Week), used(&u, Span::Five)), (Some(50.0), None));
        assert_eq!((u.models(NOW)[0].0.as_str(), u.models(NOW)[0].1.used), ("Fable", 97.0));
        u.live(None, None, None, None, NOW, 0.0);
        assert_eq!((used(&u, Span::Week), u.models(NOW).len(), u.reset_held(NOW * 1e3)), (Some(50.0), 1, true), "an empty check changes nothing");
    }

    #[test]
    fn an_unused_reset_shows_only_while_the_check_of_it_is_fresh() {
        let ms = NOW * 1e3;
        let mut u = Usage { reset: Some(held()), ..Usage::default() };
        assert!(u.reset_held(ms) && !u.reset_held(ms + 2.0 * 86400e3));
        u.reset = Some(Reset { checked_at: ms - 4.0 * 86400e3, ..held() });
        assert!(!u.reset_held(ms));
    }

    #[test]
    fn a_new_window_is_celebrated_once() {
        let mut u = Usage::default();
        u.report(FIVE, week(16.0), "a", NOW, 0.0);
        u.check_resets(NOW, 1.0);
        assert_eq!(u.sunrise_at, None);
        u.check_resets(LATER + 1.0, 2.0);
        u.check_resets(LATER + 2.0, 3.0);
        assert_eq!(u.sunrise_at, Some(2.0));
    }

    #[test]
    fn what_the_browser_version_remembered_can_be_read() {
        let u: Usage = serde_json::from_str(r#"{"five":{"used":3,"resetsAt":1800003600},"week":{"used":38,"resetsAt":null},"models":[{"name":"Fable","used":71,"resetsAt":1}],"reset":{"held":false,"checkedAt":1,"validUntil":2}}"#).unwrap();
        assert_eq!((used(&u, Span::Five), u.models.len()), (Some(3.0), 1));
        assert!(serde_json::from_str::<Usage>("{}").is_ok());
    }
}
