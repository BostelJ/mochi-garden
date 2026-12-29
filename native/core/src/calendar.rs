//! A small activity calendar, like GitHub's: one square per day for the last weeks, a column a
//! week (Sunday on top), greener the more tokens that day used. The record is kept per UTC hour
//! and model family; here the hours become your local days.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveDateTime, TimeZone};

pub const WEEKS: u64 = 20;

/// Tokens by model family.
pub type Split = BTreeMap<String, f64>;

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub date: NaiveDate,
    pub future: bool,
    pub today: bool,
    /// how green: 0 for nothing, then 1 to 4
    pub level: u8,
    pub total: f64,
    /// by family, the most used first
    pub split: Vec<(String, f64)>,
}

/// "2026-11-11T19" (UTC) hours summed into the local days they fall in.
pub fn local_days<Z: TimeZone>(hours: &BTreeMap<String, Split>, zone: &Z) -> BTreeMap<NaiveDate, Split> {
    let mut days: BTreeMap<NaiveDate, Split> = BTreeMap::new();
    for (hour, split) in hours {
        let Ok(utc) = NaiveDateTime::parse_from_str(&format!("{hour}:00"), "%Y-%m-%dT%H:%M") else { continue };
        let day = days.entry(zone.from_utc_datetime(&utc).date_naive()).or_default();
        for (family, n) in split {
            *day.entry(family.clone()).or_default() += n;
        }
    }
    days
}

/// The squares, oldest first: whole weeks, the last one holding today.
pub fn days<Z: TimeZone>(hours: &BTreeMap<String, Split>, now: &DateTime<Z>) -> Vec<Day> {
    let by_day = local_days(hours, &now.timezone());
    let today = now.date_naive();
    let start = today - Days::new(today.weekday().num_days_from_sunday() as u64 + 7 * (WEEKS - 1));
    let mut out: Vec<Day> = (0..WEEKS * 7)
        .map(|i| {
            let date = start + Days::new(i);
            let mut split: Vec<_> = by_day.get(&date).into_iter().flatten().filter(|(_, n)| **n > 0.0).map(|(f, n)| (f.clone(), *n)).collect();
            split.sort_by(|a, b| b.1.total_cmp(&a.1));
            Day { date, future: date > today, today: date == today, level: 0, total: split.iter().map(|s| s.1).sum(), split }
        })
        .collect();
    let cuts = quartiles(out.iter().map(|d| d.total));
    for d in &mut out {
        d.level = level(d.total, cuts);
    }
    out
}

/// Where the busy days split into quarters.
fn quartiles(totals: impl Iterator<Item = f64>) -> Option<[f64; 3]> {
    let mut busy: Vec<f64> = totals.filter(|n| *n > 0.0).collect();
    busy.sort_by(f64::total_cmp);
    let at = |k: f64| busy[((busy.len() as f64 * k) as usize).min(busy.len() - 1)];
    (!busy.is_empty()).then(|| [at(0.25), at(0.5), at(0.75)])
}

fn level(n: f64, cuts: Option<[f64; 3]>) -> u8 {
    if n <= 0.0 { 0 } else { 1 + cuts.map_or(0, |c| c.iter().filter(|c| n > **c).count() as u8) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, Weekday};

    fn record(hours: &[(&str, &str, f64)]) -> BTreeMap<String, Split> {
        let mut out: BTreeMap<String, Split> = BTreeMap::new();
        for (h, family, n) in hours {
            out.entry(h.to_string()).or_default().insert(family.to_string(), *n);
        }
        out
    }

    #[test]
    fn hours_land_in_the_local_day_they_fall_in() {
        let west = FixedOffset::west_opt(6 * 3600).unwrap();
        let days = local_days(&record(&[("2026-11-12T05", "fable", 10.0), ("2026-11-12T05", "opus", 5.0), ("2026-11-12T07", "fable", 1.0), ("junk", "opus", 9.0)]), &west);
        let on = |d| &days[&NaiveDate::from_ymd_opt(2026, 11, d).unwrap()];
        assert_eq!((on(11)["fable"], on(11)["opus"], on(12)["fable"]), (10.0, 5.0, 1.0));
        assert_eq!(days.len(), 2);
    }

    #[test]
    fn the_grid_is_whole_weeks_ending_in_this_one() {
        let zone = FixedOffset::east_opt(0).unwrap();
        let now = zone.with_ymd_and_hms(2026, 11, 11, 12, 0, 0).unwrap(); // a Wednesday
        let grid = days(&record(&[("2026-11-11T09", "opus", 7.0)]), &now);
        assert_eq!((grid.len(), grid[0].date.weekday()), (140, Weekday::Sun));
        let today = grid.iter().position(|d| d.today).unwrap();
        assert_eq!((today, grid[today].total, grid[today].level), (140 - 7 + 3, 7.0, 1));
        assert!(grid.iter().enumerate().all(|(i, d)| d.future == (i > today)));
    }

    #[test]
    fn greens_go_by_quarters_of_the_days_that_had_anything() {
        let cuts = quartiles([0.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0].into_iter());
        assert_eq!([0.0, 1.0, 8.0].map(|n| level(n, cuts)), [0, 1, 4]);
        assert_eq!(quartiles([0.0].into_iter()), None);
    }
}
