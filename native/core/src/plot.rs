//! One Claude Code session's place in the garden, and the file all of them are kept in
//! (garden.json, the same one the browser version reads and writes).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::life::Life;

pub const WORLD_COLS: i32 = 80;
pub const WORLD_ROWS: i32 = 56;
/// A garden before anything is built in it, in tiles.
pub const PLOT_W: i32 = 6;
pub const PLOT_H: i32 = 4;
/// Every session starts with some coins and earns one for each `COIN_TOKENS` tokens it uses.
pub const COIN_START: i64 = 250;
pub const COIN_TOKENS: i64 = 100;
/// Reply this soon (ms) after a mochi finishes and its streak grows.
pub const STREAK_GAP: f64 = 8.0 * 60.0 * 1000.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Activity {
    Arriving,
    Working,
    Idle,
    #[default]
    Sleep,
    Leaving,
}

/// What a mochi has to say over its head.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bubble {
    /// finished, and you haven't looked
    Done,
    /// it needs you
    Ask,
}

/// Something built in a garden, at tiles from the plot's corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Piece {
    pub k: String,
    pub x: i32,
    pub y: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub txt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Crop>,
    /// how much of it is built, 0 to 1 (anything half-built when the garden closed is finished)
    #[serde(skip, default = "whole")]
    pub b: f64,
}

fn whole() -> f64 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub k: String,
    /// seeds it has had: its growth
    pub w: i64,
    /// when it was last watered, and last grew a stage
    #[serde(skip)]
    pub wet: Option<f64>,
    #[serde(skip)]
    pub grew: Option<f64>,
}

/// What a mochi wears in one slot: an item and its colour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Worn {
    pub i: String,
    pub c: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gift {
    pub k: String,
    pub from: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Plot {
    pub id: String,
    pub session_id: Option<String>,
    pub flavour: String,
    /// desk corner, in world tiles; none until the session's first prompt
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub title: Option<String>,
    pub tokens: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_tokens: Option<f64>,
    /// its desk is built, after the first answer
    pub built: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<f64>,
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streak: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_stop: Option<f64>,
    /// seeds landed on bare grass, by "x,y": wildflowers
    pub wild: BTreeMap<String, i64>,
    pub spent: i64,
    /// set once `spent` counts coins (older gardens counted materials, 40 coins each)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coins: Option<i64>,
    /// a name the session gave its mochi
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outfit: Option<BTreeMap<String, Worn>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gifts: Option<Vec<Gift>>,
    /// your own name for it, which wins over the automatic one
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
    /// a few words boiled down from `title`, and the title they came from
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_level: Option<String>,
    pub pieces: Vec<Piece>,

    /// packed away: the session ended, and its garden waits for it to be resumed
    #[serde(skip)]
    pub away: bool,
    #[serde(skip)]
    pub live: bool,
    #[serde(skip)]
    pub activity: Activity,
    #[serde(skip)]
    pub bubble: Option<Bubble>,
    /// what it's up to right now
    #[serde(skip)]
    pub life: Life,
}

impl Plot {
    /// The main conversation's tokens; its subagents' are counted on top.
    pub fn main_tokens(&self) -> f64 {
        self.tokens - self.agent_tokens.unwrap_or(0.0)
    }

    pub fn wallet(&mut self) -> i64 {
        if self.coins.is_none() {
            self.spent *= 40;
            self.coins = Some(1);
        }
        COIN_START + self.tokens as i64 / COIN_TOKENS - self.spent
    }

    /// Its streak, while it still counts: working, or finished only a moment ago.
    pub fn active_streak(&self, now_ms: f64) -> u32 {
        let on = self.live && self.activity == Activity::Working || self.last_stop.is_some_and(|s| now_ms - s < STREAK_GAP);
        if on { self.streak.unwrap_or(0) } else { 0 }
    }

    /// 0 none, 1 warm (golden seeds), 2 hot (sparkle trails, a glowing plot), 3 every colour.
    pub fn streak_level(&self, now_ms: f64) -> u32 {
        match self.active_streak(now_ms) {
            8.. => 3,
            5.. => 2,
            3.. => 1,
            _ => 0,
        }
    }

    /// You sent a prompt. The new level, when that just reached one.
    pub fn bump_streak(&mut self, now_ms: f64) -> Option<u32> {
        let before = self.streak_level(now_ms);
        let soon = self.last_stop.is_some_and(|s| now_ms - s < STREAK_GAP);
        self.streak = Some(if soon { self.streak.unwrap_or(0) + 1 } else { 1 });
        let level = self.streak_level(now_ms);
        (level > before).then_some(level)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub x: i32,
    pub y: i32,
}

/// The tally for the current week.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Week {
    pub key: String,
    pub tokens: f64,
    pub ripe: u32,
    pub per: BTreeMap<String, f64>,
    pub sessions: Vec<String>,
}

/// Everything that is kept between launches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub plots: Vec<Plot>,
    /// plots whose sessions were open, to bring back on the next launch
    pub open: Vec<String>,
    pub square: Option<Spot>,
    pub week: Option<Week>,
}

impl Saved {
    pub fn read(text: &str) -> Result<Saved, String> {
        let mut data: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let old_world = data.get("world").is_none();
        let mut plots = Vec::new();
        for p in data["plots"].as_array_mut().into_iter().flatten() {
            migrate(p);
            plots.push(serde_json::from_value::<Plot>(p.take()).map_err(|e| e.to_string())?);
        }
        if old_world {
            centre(&mut plots);
        }
        let open: Vec<String> = serde_json::from_value(data["open"].take()).unwrap_or_default();
        for p in &mut plots {
            p.away = !open.contains(&p.id);
        }
        Ok(Saved { plots, open, square: serde_json::from_value(data["square"].take()).unwrap_or(None), week: serde_json::from_value(data["week"].take()).unwrap_or(None) })
    }

    pub fn write(&self) -> String {
        let kept: Vec<&Plot> = self.plots.iter().filter(|p| p.session_id.is_some() && (p.x.is_some() || p.tokens > 0.0)).collect();
        let data = json!({"version": 2, "world": [WORLD_COLS, WORLD_ROWS], "plots": kept, "open": self.open, "square": self.square, "week": self.week});
        serde_json::to_string_pretty(&data).expect("a garden is always plain data")
    }
}

/// Gardens from before the bigger world: move the plots, as a group, into its middle.
fn centre(plots: &mut [Plot]) {
    let at: Vec<(i32, i32)> = plots.iter().filter_map(|p| p.x.zip(p.y)).collect();
    let span = |v: Vec<i32>, size: i32, world: i32| Some((world as f64 / 2.0 - (v.iter().min()? + v.iter().max()? + size) as f64 / 2.0 + 0.5).floor() as i32);
    let (Some(dx), Some(dy)) = (span(at.iter().map(|a| a.0).collect(), PLOT_W, WORLD_COLS), span(at.iter().map(|a| a.1).collect(), PLOT_H, WORLD_ROWS)) else { return };
    for p in plots {
        (p.x, p.y) = (p.x.map(|x| x + dx), p.y.map(|y| y + dy));
    }
}

/// The oldest gardens grew a fixed 6x4 farm: its tilled tiles become soil pieces, crops and all.
fn migrate(p: &mut Value) {
    if p.get("pieces").is_some_and(Value::is_array) {
        return;
    }
    let mut farm: Vec<(i32, i32)> = (0..4).flat_map(|y| (3..6).map(move |x| (x, y))).chain((0..3).map(|x| (x, 3))).collect();
    let far = |t: &(i32, i32)| (t.0 as f64 - 2.6).hypot(t.1 as f64 - 1.8);
    farm.sort_by(|a, b| far(a).total_cmp(&far(b)));
    let dug = p["dug"].as_u64().unwrap_or(0) as usize;
    let crop = |i: usize| if p["crops"][i].is_object() { json!({"k": p["crops"][i]["k"], "w": p["crops"][i]["w"]}) } else { json!({"k": "turnip", "w": 0}) };
    let pieces: Vec<Value> = farm.iter().take(dug).enumerate().map(|(i, t)| json!({"k": "soil", "x": t.0, "y": t.1, "crop": crop(i)})).collect();
    let wild: serde_json::Map<String, Value> = p["wild"].as_array().into_iter().flatten().enumerate().filter(|(i, n)| *i >= dug && *i < farm.len() && n.as_i64().unwrap_or(0) > 0).map(|(i, n)| (format!("{},{}", farm[i].0, farm[i].1), n.clone())).collect();
    let earned = COIN_START + p["tokens"].as_f64().unwrap_or(0.0) as i64 / COIN_TOKENS;
    p["spent"] = json!((pieces.len() as i64 * 80).min(earned));
    (p["coins"], p["pieces"], p["wild"]) = (json!(1), Value::Array(pieces), Value::Object(wild));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wallet_starts_with_coins_and_earns_one_per_hundred_tokens() {
        let mut p = Plot { tokens: 100_000.0, spent: 300, coins: Some(1), ..Plot::default() };
        assert_eq!(p.wallet(), 250 + 1000 - 300);
        // older gardens counted materials (40 coins each) and are converted once
        (p.coins, p.spent) = (None, 5);
        assert_eq!((p.wallet(), p.wallet()), (250 + 1000 - 200, 250 + 1000 - 200));
    }

    #[test]
    fn a_streak_grows_with_quick_replies_and_lapses() {
        let mut p = Plot { live: true, ..Plot::default() };
        let mut now = 1e12;
        let levels: Vec<_> = (0..9)
            .map(|_| {
                let up = p.bump_streak(now);
                p.last_stop = Some(now + 1000.0);
                now += 60e3;
                up
            })
            .collect();
        assert_eq!(levels, [None, None, Some(1), None, Some(2), None, None, Some(3), None]);
        assert_eq!(p.active_streak(now + STREAK_GAP), 0);
    }

    #[test]
    fn gardens_from_the_fixed_farm_days_keep_their_soil_and_crops() {
        let s = Saved::read(r#"{"plots":[{"id":"a","sessionId":"s","flavour":"ube","x":2,"y":2,"tokens":5000,"dug":2,"crops":[{"k":"carrot","w":9},null],"wild":[0,0,7]}],"open":["a"]}"#).unwrap();
        let p = &s.plots[0];
        assert_eq!((p.pieces.len(), p.pieces[0].crop.as_ref().unwrap().k.as_str(), p.spent), (2, "carrot", 160));
        assert_eq!(p.wild.values().copied().collect::<Vec<_>>(), [7]);
        assert_eq!((p.x, p.y, p.away), (Some(37), Some(26), false), "moved to the middle of the bigger world");
    }

    #[test]
    fn a_plot_with_no_session_is_not_kept() {
        let s = Saved { plots: vec![Plot { id: "x".into(), tokens: 9.0, ..Plot::default() }], ..Saved::default() };
        assert!(Saved::read(&s.write()).unwrap().plots.is_empty());
    }

    /// Any garden.json, there and back: MOCHI_GARDEN=<file> MOCHI_GARDEN_OUT=<file> cargo test -- --ignored
    #[test]
    #[ignore = "needs a garden file"]
    fn a_real_garden_goes_there_and_back() {
        let var = |k| std::env::var(k).unwrap();
        let saved = Saved::read(&std::fs::read_to_string(var("MOCHI_GARDEN")).unwrap()).unwrap();
        let text = saved.write();
        assert_eq!(Saved::read(&text).unwrap(), saved);
        std::fs::write(var("MOCHI_GARDEN_OUT"), text).unwrap();
    }
}
