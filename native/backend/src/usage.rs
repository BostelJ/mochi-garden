//! The account's usage beyond what each tab's status line carries, and a record of every day's tokens.
//!
//! - Live limits: every few minutes a headless `claude` answers a `get_usage` control request (no
//!   model call, no tokens): the plan's limits as the server sends them right now, including
//!   per-model weekly windows such as Fable's, which the status line leaves out. Claude Code also
//!   keeps whether the account holds an unused limit reset in ~/.claude.json
//!   (unusedLimitResetStatusCache, re-checked at most every three days); that goes along as `reset`.
//!   Told as `Message::UsageLive`.
//! - Days: every transcript under ~/.claude/projects is tallied per UTC hour and model family and
//!   remembered in usage-days.json in the data folder, so the record outlives Claude Code deleting
//!   old transcripts. Told as `Message::Days`; the window draws the calendar in local days.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Shared;
use crate::message::{Hours, Limit, Limits, Live, Message, ModelLimit, Reset};

const LIVE_EVERY: Duration = Duration::from_secs(180);
const DAYS_EVERY: Duration = Duration::from_secs(300);

pub fn start(app: Arc<Shared>) {
    let a = app.clone();
    std::thread::spawn(move || {
        let mut wait = Duration::from_secs(4);
        while a.rest(wait) {
            if let Some(v) = live(&a) {
                *a.live.lock().unwrap() = Some(v.clone());
                a.tell(Message::UsageLive(v));
            }
            wait = LIVE_EVERY;
        }
    });
    std::thread::spawn(move || {
        if !app.rest(Duration::from_secs(8)) {
            return;
        }
        let dir = &app.places.data;
        let file = dir.join("usage-days.json");
        let projects = app.places.home.join(".claude").join("projects");
        let mut days: Days = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        loop {
            let changed = days.refresh(&projects, || app.running());
            if !app.running() {
                return;
            }
            if changed {
                let tmp = dir.join("usage-days.json.tmp");
                if std::fs::write(&tmp, serde_json::to_string(&days).unwrap_or_default()).is_ok() {
                    let _ = std::fs::rename(&tmp, &file);
                }
            }
            let hours = days.hours();
            *app.hours.lock().unwrap() = Some(hours.clone());
            app.tell(Message::Days(hours));
            if !app.rest(DAYS_EVERY) {
                return;
            }
        }
    });
}

/// "97% left"
pub fn left(limit: Limit) -> String {
    format!("{:.0}% left", (100.0 - limit.used).max(0.0))
}

/// The per-model weekly windows for a tab's status line: " · fable 3% left".
pub fn models_line(app: &Shared) -> String {
    let live = app.live.lock().unwrap();
    let models = live.as_ref().and_then(|v| v.models.as_deref()).unwrap_or_default();
    models.iter().map(|m| format!(" · {} {}", m.name.to_lowercase(), left(m.limit))).collect()
}

fn live(app: &Shared) -> Option<Live> {
    let answer = ask_usage(app)?;
    if answer["rate_limits_available"] == false {
        return None;
    }
    let r = &answer["rate_limits"];
    let limit = |w: &Value| Some(Limit { used: w["utilization"].as_f64()?, resets_at: w["resets_at"].as_str().and_then(iso_secs) });
    let models = r["model_scoped"].as_array().map(|all| {
        let named = |m: &Value| Some(ModelLimit { name: m["display_name"].as_str().filter(|n| !n.is_empty())?.to_string(), limit: limit(m)? });
        all.iter().filter_map(named).collect()
    });
    Some(Live { limits: Limits { five_hour: limit(&r["five_hour"]), seven_day: limit(&r["seven_day"]) }, models, reset: unused_reset(&app.places.home) })
}

/// "2026-12-29T21:00:00.5+00:00" as seconds since 1970, to the nearest second.
fn iso_secs(iso: &str) -> Option<u64> {
    let num = |s: &str, from: usize, to: usize| s.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (num(iso, 0, 4)?, num(iso, 5, 7)?, num(iso, 8, 10)?);
    let time = num(iso, 11, 13)? * 3600 + num(iso, 14, 16)? * 60 + num(iso, 17, 19)?;
    let rest = iso.get(19..)?;
    let (fraction, zone) = rest.split_at(rest.find(['Z', '+', '-']).unwrap_or(rest.len()));
    let half = fraction.as_bytes().get(1).is_some_and(|c| *c >= b'5') as i64;
    let ahead = || Some(num(zone, 1, 3)? * 3600 + num(zone, 4, 6)? * 60);
    let ahead = match zone.chars().next() {
        Some('+') => ahead()?,
        Some('-') => -ahead()?,
        _ => 0,
    };
    // days since 1970, counting years from March so a leap day comes last
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    (days * 86_400 + time + half - ahead).try_into().ok()
}

/// One `get_usage` answer from a headless claude: print mode taking control requests on stdin,
/// with no settings (so no hooks or plugins), no MCP servers and no transcript.
fn ask_usage(app: &Shared) -> Option<Value> {
    let args = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", ""];
    let mut cmd = app.headless(&args, &app.places.data);
    cmd.stdin(Stdio::piped());
    let mut child = cmd.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    // Read on a thread of its own, so a claude that never answers can be given up on.
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if v["type"] == "control_response" && v["response"]["request_id"] == "usage" {
                let _ = tx.send(v["response"].clone());
                return;
            }
        }
    });
    let ask = concat!(
        r#"{"type":"control_request","request_id":"init","request":{"subtype":"initialize"}}"#,
        "\n",
        r#"{"type":"control_request","request_id":"usage","request":{"subtype":"get_usage","skip_behaviors":true}}"#,
        "\n"
    );
    let _ = stdin.write_all(ask.as_bytes());
    let _ = stdin.flush();
    let asked = Instant::now();
    let got = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => break Some(answer),
            Err(RecvTimeoutError::Timeout) if app.running() && asked.elapsed() < Duration::from_secs(30) => {}
            Err(_) => break None,
        }
    };
    // Closing its input ends a print-mode session; one still running a moment later is stopped.
    drop(stdin);
    for _ in 0..30 {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
    let r = got?;
    (r["subtype"] == "success").then(|| r["response"].clone())
}

/// Whether the account holds an unused limit reset, as Claude Code last checked (it only stores
/// yes or no, not how many). The window decides whether the check is still fresh enough to show.
fn unused_reset(home: &Path) -> Option<Reset> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(home.join(".claude.json")).ok()?).ok()?;
    let c = &v["unusedLimitResetStatusCache"];
    let ms = |k: &str| c[k].as_f64().unwrap_or(0.0) as u64;
    c.is_object().then(|| Reset { held: c["holdsUnusedReset"] == true, checked_at: ms("checkedAt"), valid_until: ms("validUntil") })
}

// The day record ------------------------------------------------------------------------------

/// Every transcript's tally, kept after the transcript itself is deleted.
#[derive(Serialize, Deserialize, Default)]
struct Days {
    files: BTreeMap<String, Tally>,
}

/// One transcript: how far it has been read and its tokens per UTC hour ("2026-11-11T19") and
/// model family. tokens = input + cache writes + output, like the garden's own count (hooks::Scan).
#[derive(Serialize, Deserialize, Default)]
struct Tally {
    read: u64,
    hours: Hours,
    /// The last few message ids counted: a message's lines repeat back to back while it streams,
    /// each with its usage so far, so a repeat replaces what was counted for it.
    #[serde(default)]
    recent: Vec<(String, String, String, u64)>,
}

impl Days {
    /// Read whatever the transcripts gained since last time, file by file while `go` says so. True
    /// if anything changed.
    fn refresh(&mut self, projects: &Path, go: impl Fn() -> bool) -> bool {
        let mut changed = false;
        for path in transcripts(projects).into_iter().take_while(|_| go()) {
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let key = path.to_string_lossy().into_owned();
            let t = self.files.entry(key).or_default();
            if meta.len() < t.read {
                *t = Tally::default(); // rewritten: read it again from the start
            }
            if meta.len() > t.read {
                changed |= t.read_from(&path);
            }
        }
        changed
    }

    /// Every hour's tokens by family, summed over all transcripts.
    fn hours(&self) -> Hours {
        let mut all = Hours::new();
        for t in self.files.values() {
            for (hour, fams) in &t.hours {
                let h = all.entry(hour.clone()).or_default();
                for (fam, n) in fams {
                    *h.entry(fam.clone()).or_default() += n;
                }
            }
        }
        all
    }
}

impl Tally {
    fn read_from(&mut self, path: &Path) -> bool {
        let Ok(mut f) = std::fs::File::open(path) else { return false };
        if f.seek(SeekFrom::Start(self.read)).is_err() {
            return false;
        }
        let mut r = BufReader::with_capacity(1 << 16, &mut f);
        let mut line = Vec::new();
        let mut changed = false;
        loop {
            line.clear();
            let Ok(n) = r.read_until(b'\n', &mut line) else { break };
            // only whole lines: one still being written is read next time
            if n == 0 || line.last() != Some(&b'\n') {
                break;
            }
            self.read += n as u64;
            changed |= self.count(&line);
        }
        changed
    }

    fn count(&mut self, line: &[u8]) -> bool {
        // Most of a transcript is tool output: skip anything that can't be a reply before parsing.
        let Ok(text) = std::str::from_utf8(line) else { return false };
        if !text.contains("\"assistant\"") || !text.contains("\"usage\"") {
            return false;
        }
        let Ok(e) = serde_json::from_str::<Value>(text) else { return false };
        if e["type"] != "assistant" {
            return false;
        }
        let m = &e["message"];
        let model = m["model"].as_str().unwrap_or("");
        let id = m["id"].as_str().unwrap_or("");
        let ts = e["timestamp"].as_str().unwrap_or("");
        if model.starts_with('<') || id.is_empty() || ts.len() < 13 {
            return false;
        }
        let u = &m["usage"];
        let n: u64 = ["input_tokens", "cache_creation_input_tokens", "output_tokens"].iter().map(|k| u[*k].as_u64().unwrap_or(0)).sum();
        let hour = ts[..13].to_string();
        let fam = family(model).to_string();
        if let Some(i) = self.recent.iter().position(|r| r.0 == id) {
            let (_, h, f, before) = self.recent.remove(i);
            if let Some(v) = self.hours.get_mut(&h).and_then(|x| x.get_mut(&f)) {
                *v = v.saturating_sub(before);
            }
        }
        *self.hours.entry(hour.clone()).or_default().entry(fam.clone()).or_default() += n;
        self.recent.push((id.to_string(), hour, fam, n));
        if self.recent.len() > 8 {
            self.recent.remove(0);
        }
        true
    }
}

fn family(model: &str) -> &'static str {
    ["fable", "mythos", "opus", "sonnet", "haiku"].into_iter().find(|f| model.contains(f)).unwrap_or("other")
}

/// Every .jsonl under the projects folder: sessions, and their subagents a few levels down.
fn transcripts(projects: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() && depth < 4 => walk(&p, depth + 1, out),
                Ok(t) if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") => out.push(p),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(projects, 0, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply(id: &str, model: &str, ts: &str, input: u64, output: u64) -> String {
        json!({ "type": "assistant", "timestamp": ts, "message": { "id": id, "model": model, "usage": { "input_tokens": input, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 999, "output_tokens": output } } })
            .to_string()
            + "\n"
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mochi-days-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("proj").join("sess").join("subagents")).unwrap();
        d
    }

    #[test]
    fn hours_add_up_by_family_with_streamed_repeats_counted_once() {
        let d = dir("tally");
        let main = d.join("proj").join("a.jsonl");
        let text = reply("m1", "claude-fable-5-2", "2026-11-11T19:05:00Z", 100, 10)
            + &reply("m1", "claude-fable-5-2", "2026-11-11T19:05:01Z", 100, 50) // the same reply, streamed further
            + r#"{"type":"user","message":{"content":"a tool result mentioning \"assistant\" and \"usage\""}}"#
            + "\n"
            + &reply("m2", "claude-opus-5-5", "2026-11-11T20:00:00Z", 5, 5)
            + &reply("m3", "<synthetic>", "2026-11-11T20:00:00Z", 5, 5);
        std::fs::write(&main, text).unwrap();
        std::fs::write(d.join("proj").join("sess").join("subagents").join("agent-x.jsonl"), reply("s1", "claude-haiku-5-5", "2026-11-11T19:30:00Z", 7, 0)).unwrap();
        let mut days = Days::default();
        assert!(days.refresh(&d, || true));
        let h = days.hours();
        assert_eq!(h["2026-11-11T19"]["fable"], 150);
        assert_eq!(h["2026-11-11T19"]["haiku"], 7);
        assert_eq!(h["2026-11-11T20"]["opus"], 10);
        assert!(!h["2026-11-11T20"].contains_key("other"));
        // nothing new: nothing changes
        assert!(!days.refresh(&d, || true));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_growing_transcript_is_read_on_from_where_it_stopped_and_a_deleted_one_is_remembered() {
        let d = dir("grow");
        let main = d.join("proj").join("a.jsonl");
        // a half-written line is left for next time
        std::fs::write(&main, reply("m1", "claude-opus-5-5", "2026-11-10T08:00:00Z", 10, 0) + "{\"type\":\"assis").unwrap();
        let mut days = Days::default();
        days.refresh(&d, || true);
        assert_eq!(days.hours()["2026-11-10T08"]["opus"], 10);
        let mut f = std::fs::OpenOptions::new().write(true).open(&main).unwrap();
        let head = reply("m1", "claude-opus-5-5", "2026-11-10T08:00:00Z", 10, 0);
        f.set_len(head.len() as u64).unwrap();
        f.seek(SeekFrom::End(0)).unwrap();
        // the reply streams on (same id), then a new one
        f.write_all((reply("m1", "claude-opus-5-5", "2026-11-10T08:00:00Z", 10, 30) + &reply("m2", "claude-opus-5-5", "2026-11-10T09:00:00Z", 1, 1)).as_bytes()).unwrap();
        drop(f);
        days.refresh(&d, || true);
        let h = days.hours();
        assert_eq!(h["2026-11-10T08"]["opus"], 40);
        assert_eq!(h["2026-11-10T09"]["opus"], 2);
        // Claude Code cleans old transcripts up; the record keeps their days
        std::fs::remove_file(&main).unwrap();
        days.refresh(&d, || true);
        assert_eq!(days.hours()["2026-11-10T08"]["opus"], 40);
        // and it survives a save and load
        let again: Days = serde_json::from_str(&serde_json::to_string(&days).unwrap()).unwrap();
        assert_eq!(again.hours()["2026-11-10T09"]["opus"], 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn families() {
        assert_eq!(family("claude-fable-5-2"), "fable");
        assert_eq!(family("claude-opus-5-5"), "opus");
        assert_eq!(family("claude-haiku-4-5-20251001"), "haiku");
        assert_eq!(family("gpt-x"), "other");
    }

    #[test]
    fn times_are_read_whatever_their_zone() {
        assert_eq!(iso_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso_secs("2026-11-11T19:05:00Z"), Some(1_794_423_900));
        assert_eq!(iso_secs("2026-11-11T19:04:59.943648+00:00"), Some(1_794_423_900));
        assert_eq!(iso_secs("2026-11-11T13:05:00-06:00"), Some(1_794_423_900));
        assert_eq!(iso_secs("2024-02-29T12:00:00+05:30"), Some(1_709_188_200));
        assert_eq!(iso_secs("tomorrow"), None);
    }
}
