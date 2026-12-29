//! The weekly harvest: the garden keeps a tally for the current weekly-limit window. When the week
//! turns over, every mochi hops, spring petals fly, and a little card shows how the week went.

use chrono::{DateTime, Datelike, Days, Local, NaiveTime, Utc};
use mochi_core::plot::{Plot, Week};
use mochi_core::usage::{Span, Usage};
use mochi_core::words::tokens;

use super::modal::Modal;
use crate::app::App;
use crate::sessions::Chime;

/// How the week went, in words.
#[derive(Debug, PartialEq)]
pub struct Harvest {
    pub lines: Vec<String>,
    /// the hardest worker: its flavour, and what to say of it
    pub best: Option<(String, String)>,
}

/// Which week this is: the weekly limit's reset time when known (to the hour), otherwise the
/// calendar week, by its Monday.
pub fn week_key(usage: &Usage, now: DateTime<Local>) -> String {
    let secs = now.timestamp_millis() as f64 / 1000.0;
    if let Some(at) = usage.current(Span::Week, secs).and_then(|w| w.resets_at) {
        return format!("r{:.0}", (at / 3600.0).round());
    }
    let monday = now.date_naive() - Days::new(now.weekday().num_days_from_monday() as u64);
    // named by its day in UTC, as the browser version did
    let start = monday.and_time(NaiveTime::MIN).and_local_timezone(Local).earliest().unwrap_or(now);
    format!("c{}", start.with_timezone(&Utc).format("%Y-%m-%d"))
}

/// The tally of the week that just ended, if it turned over and there's anything to show.
pub fn turn(week: &mut Option<Week>, key: String) -> Option<Week> {
    let w = week.get_or_insert_default();
    if w.key == key {
        return None;
    }
    // Switching between the calendar's weeks and the limit's (the numbers just arrived) is not a
    // new week, and nor is a tally that has no week yet.
    if w.key.get(..1) != key.get(..1) {
        w.key = key;
        return None;
    }
    Some(std::mem::replace(w, Week { key, ..Week::default() })).filter(|w| w.tokens > 0.0)
}

pub fn told(w: &Week, plots: &[Plot]) -> Harvest {
    let many = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let best = w.per.iter().max_by(|a, b| a.1.total_cmp(b.1)).and_then(|(id, n)| Some((plots.iter().find(|p| p.id == *id)?, n)));
    Harvest {
        lines: vec![format!("{} grown", tokens(w.tokens)), format!("{} tended", many(w.sessions.len(), "session")), format!("{} ripened", many(w.ripe as usize, "crop"))],
        best: best.map(|(p, n)| (p.flavour.clone(), format!("hardest worker: {} ({})", p.name.as_ref().or(p.title.as_ref()).map_or("a mochi", |n| n), tokens(*n)))),
    }
}

/// Has the week turned over since the tally started?
pub fn check(s: &mut App, now: f64, ms: f64) -> bool {
    let w = &mut s.s.world;
    let at = DateTime::from_timestamp_millis(ms as i64).unwrap_or_default().with_timezone(&Local);
    let was = w.week.as_ref().map(|w| w.key.clone());
    let over = turn(&mut w.week, week_key(&w.usage, at));
    w.dirty |= was != w.week.as_ref().map(|w| w.key.clone());
    let Some(week) = over else { return false };
    show(s, &week, now);
    true
}

pub fn show(s: &mut App, week: &Week, now: f64) {
    let w = &mut s.s.world;
    (w.party_at, w.usage.spring_at) = (Some(now), Some(now));
    s.dialogs.modal = Some(Modal::Harvest(told(week, &w.plots)));
    s.s.chimes.push(Chime::Harvest);
}
