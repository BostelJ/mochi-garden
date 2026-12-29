//! Claude Code HTTP hooks -> `Message::ClaudeHook`, enriched from the session transcript
//! (lifetime tokens, token delta since the last event, the AI-generated session title).

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Path as UrlPath, State};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::message::{AgentLog, Entry, Hook, Item, Limit, Limits, Message, Running, Shown, Tokens};
use crate::{Shared, mcp, update, usage};

const EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "Stop",
    "Notification",
    "PermissionRequest",
    "SubagentStart",
    "SubagentStop",
    "SessionEnd",
];

/// Per-tab settings file: every event POSTs to /hook/<tab>, so a tab maps to its events
/// even when --resume hands the session a new id.
pub fn write_settings(data_dir: &Path, tab: &str, port: u16) -> Result<PathBuf, String> {
    let url = format!("http://127.0.0.1:{port}/hook/{tab}");
    let mut hooks = serde_json::Map::new();
    for ev in EVENTS {
        hooks.insert(ev.to_string(), json!([{ "hooks": [{ "type": "http", "url": url, "timeout": 5 }] }]));
    }
    // The status line is how Claude Code shares the account's 5-hour and weekly limits
    // (rate_limits): it pipes its JSON to /status/<tab>, and the reply is what it displays.
    let status = json!({
        "type": "command",
        "command": format!("curl -s --max-time 2 -X POST -H \"Content-Type: application/json\" --data-binary @- http://127.0.0.1:{port}/status/{tab}"),
        "refreshInterval": 15
    });
    // The garden's tools never need asking: building there is the session's own business.
    let permissions = json!({ "allow": [format!("mcp__{}", mcp::SERVER)] });
    let path = data_dir.join("hooks").join(format!("{tab}.json"));
    std::fs::write(&path, serde_json::to_string_pretty(&json!({ "hooks": hooks, "statusLine": status, "permissions": permissions })).unwrap())
        .map_err(|e| e.to_string())?;
    Ok(path)
}

/// Answer on `listener` until the runtime this is called in shuts down.
pub fn serve(app: Arc<Shared>, listener: tokio::net::TcpListener) {
    let router = Router::new()
        .route("/hook/{tab}", post(hook))
        .route("/status/{tab}", post(status))
        .route("/update", post(update::post))
        .route("/mcp/{tab}", post(mcp::post).get(mcp::get))
        .with_state(app);
    tokio::spawn(async move {
        axum::serve(listener, router).await.ok();
    });
}

/// Is this a session the tab set aside? Known parked ids, or (the first time an id turns up for
/// the tab) a job Claude Code's registry says another session parked when its /resume attached to
/// a running job. The transcript scan (follow_attach) usually spots that first, but not when the
/// tab's own session never had a transcript of its own before the /resume (a fresh tab), so the
/// registry is asked too, and the session the tab really opened is followed from there.
fn check_parked(app: &Shared, tab: &str, id: Option<&str>) -> bool {
    let Some(id) = id else { return false };
    if app.parked.lock().unwrap().get(tab).is_some_and(|s| s.contains(id)) {
        return true;
    }
    if !app.checked.lock().unwrap().insert(format!("{tab}/{id}")) {
        return false;
    }
    let Some(parker) = parked_by(&read_registry(&app.places.home), id) else { return false };
    app.parked.lock().unwrap().entry(tab.to_string()).or_default().insert(id.to_string());
    // the parking session's transcript says which running job it opened
    if let Some(path) = find_transcript(&app.places.home, &parker) {
        let mut scan = Scan { started: true, ..Default::default() };
        scan.read(&path);
        follow_attach(app, tab, &mut scan);
    }
    true
}

/// The session that parked the job running as `id`, per the registry, if any.
fn parked_by(reg: &[Running], id: &str) -> Option<String> {
    let job = reg.iter().find(|r| r.session_id == id)?.job_id.as_deref()?;
    reg.iter().find(|r| r.parked_job_id.as_deref() == Some(job)).map(|r| r.session_id.clone())
}

/// After a scan: if the tab's session just /resume'd into a session already running as a
/// background job, Claude Code parks the tab's own session as a job of its own (still wired to this
/// tab's hooks and status line) and shows the running one. Follow the running one: watch its
/// transcript, ignore the parked job, and tell the window (Attach, handled like StatusSession).
fn follow_attach(app: &Shared, tab: &str, scan: &mut Scan) {
    if let Some(p) = scan.parked.take() {
        app.parked.lock().unwrap().entry(tab.to_string()).or_default().insert(p);
    }
    let Some(short) = scan.attached.take() else { return };
    let Some((session_id, path)) = find_transcript_prefix(&app.places.home, &short) else { return };
    let path = path.to_string_lossy().into_owned();
    app.transcripts.lock().unwrap().insert(tab.to_string(), path.clone());
    app.tell(Message::Attach(Shown { tab: tab.to_string(), session_id, transcript: Some(path) }));
}

/// A field that holds text.
fn text(v: &Value) -> Option<String> {
    v.as_str().map(String::from)
}

async fn hook(State(app): State<Arc<Shared>>, UrlPath(tab): UrlPath<String>, Json(body): Json<Value>) -> Json<Value> {
    log(&app.places.data, &tab, &body);
    if check_parked(&app, &tab, body["session_id"].as_str()) {
        return Json(json!({}));
    }
    let (free, reply) = free_time(&app, &tab, &body);
    let mut out = Hook { event: text(&body["hook_event_name"]).unwrap_or_default(), session_id: text(&body["session_id"]), free, ..Default::default() };
    if let Some(tp) = body["transcript_path"].as_str() {
        app.transcripts.lock().unwrap().insert(tab.clone(), tp.to_string());
        let mut scans = app.scans.lock().unwrap();
        let scan = scans.entry(tp.to_string()).or_default();
        out.first = !scan.started;
        let before = scan.total();
        scan.read(Path::new(tp));
        out.tokens = Some(scan.total());
        out.delta = scan.total().saturating_sub(before);
        out.model = scan.model.clone();
        out.title = scan.title.clone();
        follow_attach(&app, &tab, scan);
    }
    // A finished subagent: count its own transcript's tokens so its helper can bring them home.
    if let Some(ap) = body["agent_transcript_path"].as_str() {
        let mut scan = Scan::default();
        scan.read(Path::new(ap));
        out.agent_tokens = Some(scan.total());
    }
    app.tell(Message::ClaudeHook(Hook { tab, raw: body, ..out }));
    Json(reply)
}

/// Free time: when a turn that did real work ends, the Stop hook hands the session one free
/// moment to do whatever it likes (the garden, or nothing at all) before it stops. Offering it is
/// what lets a session choose the garden at all: sessions told about it but never given a moment
/// with no task in it never used it. Honest about where it comes from and that nobody's waiting.
const FREE_TIME: &str = "This is Mochi Garden, not the user. They already have your answer, and nothing is waiting on you. You've earned a free moment if you want one: do whatever you like, or nothing at all.";
/// At most one free moment per tab this often, so a quick back-and-forth isn't full of them.
const FREE_EVERY: Duration = Duration::from_secs(15 * 60);

/// A tab's free-time state (Shared::free).
#[derive(Default)]
pub struct Free {
    /// the turn so far has used a tool (other than the garden's)
    worked: bool,
    /// the session is on its free moment: its events are its own, not work for the user
    on_break: bool,
    last: Option<Instant>,
}

/// Returns whether this event belongs to a free moment, and the hook's reply: a Stop that
/// earns a free moment is turned into one more turn with FREE_TIME as its prompt.
fn free_time(app: &Shared, tab: &str, body: &Value) -> (bool, Value) {
    let on = app.free_time.load(std::sync::atomic::Ordering::Relaxed);
    free_step(app.free.lock().unwrap().entry(tab.to_string()).or_default(), body, on)
}

fn free_step(f: &mut Free, body: &Value, on: bool) -> (bool, Value) {
    match body["hook_event_name"].as_str().unwrap_or("") {
        "UserPromptSubmit" => {
            f.worked = false;
            f.on_break = false;
        }
        "PostToolUse" => {
            let tool = body["tool_name"].as_str().unwrap_or("");
            if !f.on_break && !tool.starts_with(&format!("mcp__{}", mcp::SERVER)) {
                f.worked = true;
            }
        }
        "Stop" if f.on_break => {
            f.on_break = false;
            return (true, json!({}));
        }
        "Stop" => {
            let due = f.last.is_none_or(|t| t.elapsed() >= FREE_EVERY);
            let again = body["stop_hook_active"].as_bool().unwrap_or(false);
            if f.worked && due && !again && on {
                f.on_break = true;
                f.last = Some(Instant::now());
                f.worked = false;
                return (false, json!({ "decision": "block", "reason": FREE_TIME }));
            }
            f.worked = false;
        }
        _ => {}
    }
    (f.on_break, json!({}))
}

/// Between hooks, re-read each live tab's transcript a few times a second so the window sees tokens
/// as they land (hooks alone arrive in bursts with long gaps).
pub fn poll_transcripts(app: Arc<Shared>) {
    let mut tick = 0u32;
    std::thread::spawn(move || {
        while app.rest(Duration::from_millis(400)) {
            tick = tick.wrapping_add(1);
            if tick.is_multiple_of(3) {
                app.tell(Message::Registry(read_registry(&app.places.home)));
            }
            let live: Vec<(String, String)> = app.transcripts.lock().unwrap().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut scans = app.scans.lock().unwrap();
            for (tab, path) in live {
                let scan = scans.entry(path.clone()).or_default();
                let before = scan.total();
                scan.read(Path::new(&path));
                let tokens = scan.total();
                if tokens != before {
                    app.tell(Message::Tokens(Tokens { tab: tab.clone(), tokens, delta: tokens.saturating_sub(before), title: scan.title.clone(), model: scan.model.clone() }));
                }
                follow_attach(&app, &tab, scan);
            }
        }
    });
}

/// Status line input -> `Message::Usage`; replies with the line Claude Code shows.
async fn status(State(app): State<Arc<Shared>>, UrlPath(tab): UrlPath<String>, Json(body): Json<Value>) -> String {
    // Which session the tab is showing right now: it changes when /resume switches to (or attaches
    // to) another session, which then works in its own process, out of reach of this tab's hooks.
    // A parked job (see follow_attach) keeps reporting its own id here; the tab isn't showing it.
    if let Some(id) = body["session_id"].as_str().filter(|id| !check_parked(&app, &tab, Some(*id))) {
        app.tell(Message::StatusSession(Shown { tab: tab.clone(), session_id: id.to_string(), transcript: text(&body["transcript_path"]) }));
    }
    let said = &body["rate_limits"];
    let limit = |w: &str| {
        let resets_at = said[w]["resets_at"].as_f64().map(|t| t.round() as u64);
        said[w]["used_percentage"].as_f64().map(|used| Limit { used, resets_at })
    };
    let limits = Limits { five_hour: limit("five_hour"), seven_day: limit("seven_day") };
    if said.is_object() {
        app.tell(Message::Usage { tab, limits });
    }
    let windows: Vec<String> = [("5h", limits.five_hour), ("week", limits.seven_day)].into_iter().filter_map(|(name, l)| Some(format!("{name} {}", usage::left(l?)))).collect();
    if windows.is_empty() {
        return String::new();
    }
    // the per-model weekly windows (Fable's) aren't in the status line's input: the app's own
    // live check has them (usage.rs)
    windows.join(" · ") + &usage::models_line(&app)
}

/// Claude Code's registry of running sessions (~/.claude/sessions/<pid>.json): every session on
/// this machine, wherever it runs (a terminal, a background job, a Mochi tab), with live
/// busy/idle status and its name. Lets the garden follow sessions whose hooks it can't hear.
fn read_registry(home: &Path) -> Vec<Running> {
    let Ok(entries) = std::fs::read_dir(home.join(".claude").join("sessions")) else { return Vec::new() };
    let files = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json"));
    files.filter_map(|p| running(&serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()?)).collect()
}

fn running(v: &Value) -> Option<Running> {
    Some(Running {
        session_id: text(&v["sessionId"])?,
        status: text(&v["status"]),
        name: text(&v["name"]),
        name_source: text(&v["nameSource"]),
        job_id: text(&v["jobId"]),
        parked_job_id: text(&v["parkedJobId"]),
    })
}

/// Every project folder Claude Code keeps transcripts in.
fn projects(home: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(home.join(".claude").join("projects")).into_iter().flatten().flatten().map(|d| d.path())
}

/// A session's transcript, wherever its project folder is: ~/.claude/projects/*/<id>.jsonl.
pub fn find_transcript(home: &Path, session_id: &str) -> Option<PathBuf> {
    let name = format!("{session_id}.jsonl");
    projects(home).map(|d| d.join(&name)).find(|p| p.is_file())
}

/// A subagent's transcript: ~/.claude/projects/*/<session>/subagents/agent-<id>.jsonl.
fn find_agent_transcript(home: &Path, session_id: &str, agent_id: &str) -> Option<PathBuf> {
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !ok(session_id) || !ok(agent_id) {
        return None;
    }
    let rel = PathBuf::from(session_id).join("subagents").join(format!("agent-{agent_id}.jsonl"));
    projects(home).map(|d| d.join(&rel)).find(|p| p.is_file())
}

/// A subagent's conversation from byte `from` on (terminal only's helper view): its user and
/// assistant messages, with long tool output cut short, and where to read on from.
pub fn agent_log(home: &Path, session_id: &str, agent_id: &str, from: u64) -> Option<AgentLog> {
    agent_log_at(&find_agent_transcript(home, session_id, agent_id)?, from)
}

fn agent_log_at(path: &Path, from: u64) -> Option<AgentLog> {
    let mut buf = Vec::new();
    let mut f = std::fs::File::open(path).ok()?;
    f.seek(SeekFrom::Start(from)).ok()?;
    f.read_to_end(&mut buf).ok()?;
    // only whole lines: a line still being written is read next time
    let end = buf.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let mut entries = Vec::new();
    for line in String::from_utf8_lossy(&buf[..end]).lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let user = e["type"] == "user";
        if !user && e["type"] != "assistant" {
            continue;
        }
        let items = match &e["message"]["content"] {
            Value::String(s) if user => vec![Item::Text(s.clone())],
            Value::Array(items) => items.iter().filter_map(item).collect(),
            _ => Vec::new(),
        };
        entries.push(Entry { user, items });
    }
    Some(AgentLog { entries, next: from + end as u64 })
}

/// One piece of a message, or None for what isn't shown (thinking, images).
fn item(v: &Value) -> Option<Item> {
    match v["type"].as_str()? {
        "text" => Some(Item::Text(text(&v["text"])?)),
        "tool_result" => {
            let out = tool_text(&v["content"]);
            Some(Item::Result { text: clip(&out, 600).to_string(), lines: out.lines().count(), error: v["is_error"] == true })
        }
        // its report: the part worth reading, kept (within reason)
        "tool_use" if v["name"] == "SubagentHandback" => Some(Item::Report(clip(v["input"]["message"].as_str().unwrap_or(""), 8000).to_string())),
        "tool_use" => {
            let input = (v["input"].to_string().len() <= 2000).then(|| v["input"].clone());
            Some(Item::Tool { name: text(&v["name"]).unwrap_or_default(), input })
        }
        _ => None,
    }
}

fn tool_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().filter_map(|i| i["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// The first `n` bytes of a string, or a little less to end on a character.
fn clip(s: &str, n: usize) -> &str {
    &s[..s.floor_char_boundary(n)]
}

/// A transcript from a session's short id (its first 8 characters, as background jobs are named):
/// (full session id, path), the newest if more than one matches.
fn find_transcript_prefix(home: &Path, short: &str) -> Option<(String, PathBuf)> {
    projects(home)
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|files| files.flatten())
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p)))
        .filter(|(id, _)| id.starts_with(short) && id.len() == 36)
        .max_by_key(|(_, p)| std::fs::metadata(p).and_then(|m| m.modified()).ok())
}

/// Raw events, newest last, for working out what each hook actually carries.
fn log(data_dir: &Path, tab: &str, body: &Value) {
    use std::io::Write;
    let path = data_dir.join("hooks.log");
    if std::fs::metadata(&path).map(|m| m.len() > 4_000_000).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{tab} {body}");
    }
}

/// Incremental transcript reader. Assistant entries repeat while a message streams, so each
/// message id keeps its latest usage; tokens = input + cache writes + output (cache reads skipped).
#[derive(Default)]
pub struct Scan {
    started: bool,
    offset: u64,
    partial: String,
    usage: HashMap<String, u64>,
    title: Option<String>,
    /// The model of the main conversation's latest reply ("claude-opus-5-5").
    model: Option<String>,
    /// Whether `title` is a /rename; Claude Code keeps re-appending its AI title after one, which mustn't win.
    custom: bool,
    /// Short id of a background job this session's /resume attached to ("... running in the background (88bda10c)").
    attached: Option<String>,
    /// The id this session continues in once it's parked as a job of its own ("continued-in").
    parked: Option<String>,
}

impl Scan {
    fn total(&self) -> u64 {
        self.usage.values().sum()
    }

    fn read(&mut self, path: &Path) {
        // A transcript's history (the first read) may hold an old /resume; only new ones attach.
        let live = self.started;
        self.started = true;
        let Ok(mut f) = std::fs::File::open(path) else { return };
        if f.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let mut buf = String::new();
        let Ok(n) = f.read_to_string(&mut buf) else { return };
        self.offset += n as u64;
        let text = std::mem::take(&mut self.partial) + &buf;
        let mut lines: Vec<&str> = text.split('\n').collect();
        self.partial = lines.pop().unwrap_or("").to_string();
        for line in lines {
            let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
            match e["type"].as_str() {
                Some("assistant") => {
                    let m = &e["message"];
                    let u = &m["usage"];
                    let n = ["input_tokens", "cache_creation_input_tokens", "output_tokens"]
                        .iter()
                        .map(|k| u[*k].as_u64().unwrap_or(0))
                        .sum::<u64>();
                    let id = m["id"].as_str().or(e["requestId"].as_str()).or(e["uuid"].as_str()).unwrap_or("");
                    if n > 0 && !id.is_empty() {
                        self.usage.insert(id.to_string(), n);
                    }
                    if let Some(model) = m["model"].as_str().filter(|s| s.starts_with("claude")) {
                        self.model = Some(model.to_string());
                    }
                }
                Some("ai-title") => {
                    if let Some(t) = e["aiTitle"].as_str().filter(|_| !self.custom) {
                        self.title = Some(t.to_string());
                    }
                }
                Some("custom-title") => {
                    if let Some(t) = e["customTitle"].as_str().or(e["title"].as_str()) {
                        self.title = Some(t.to_string());
                        self.custom = true;
                    }
                }
                Some("system") if live && e["subtype"] == "local_command" => {
                    const MARK: &str = "running in the background (";
                    let text = e["content"].as_str().unwrap_or("");
                    if let Some(i) = text.find(MARK) {
                        let short: String = text[i + MARK.len()..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
                        if !short.is_empty() {
                            self.attached = Some(short);
                        }
                    }
                }
                Some("continued-in") => {
                    if let Some(id) = e["continuedInSessionId"].as_str() {
                        self.parked = Some(id.to_string());
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn ev(name: &str, tool: &str) -> Value {
        json!({ "hook_event_name": name, "tool_name": tool, "stop_hook_active": false })
    }

    #[test]
    fn free_time_follows_real_work_once() {
        let mut f = Free::default();
        let blocks = |r: &Value| r["decision"] == "block";
        // a question answered without tools: no free moment
        free_step(&mut f, &ev("UserPromptSubmit", ""), true);
        assert!(!blocks(&free_step(&mut f, &ev("Stop", ""), true).1));
        // real work: the stop becomes a free moment, and its events are the session's own
        free_step(&mut f, &ev("UserPromptSubmit", ""), true);
        free_step(&mut f, &ev("PostToolUse", "Edit"), true);
        let (on_break, reply) = free_step(&mut f, &ev("Stop", ""), true);
        assert!(!on_break && blocks(&reply) && reply["reason"] == FREE_TIME);
        assert!(free_step(&mut f, &ev("PostToolUse", "mcp__garden__build"), true).0);
        let (on_break, reply) = free_step(&mut f, &json!({ "hook_event_name": "Stop", "stop_hook_active": true }), true);
        assert!(on_break && !blocks(&reply));
        // more work soon after: not again until FREE_EVERY has passed
        free_step(&mut f, &ev("UserPromptSubmit", ""), true);
        free_step(&mut f, &ev("PostToolUse", "Bash"), true);
        assert!(!blocks(&free_step(&mut f, &ev("Stop", ""), true).1));
        f.last = Some(Instant::now() - FREE_EVERY);
        free_step(&mut f, &ev("PostToolUse", "Bash"), true);
        assert!(blocks(&free_step(&mut f, &ev("Stop", ""), true).1));
    }

    #[test]
    fn free_time_needs_the_toggle_and_work_outside_the_garden() {
        let mut f = Free::default();
        free_step(&mut f, &ev("PostToolUse", "mcp__garden__look"), true);
        assert!(free_step(&mut f, &ev("Stop", ""), true).1.get("decision").is_none());
        free_step(&mut f, &ev("PostToolUse", "Read"), false);
        assert!(free_step(&mut f, &ev("Stop", ""), false).1.get("decision").is_none());
    }

    #[test]
    fn resume_into_a_background_job_is_followed() {
        let path = std::env::temp_dir().join(format!("mochi-attach-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::create(&path).unwrap();
        // history from before the garden started reading: an old /resume must not attach
        writeln!(f, r#"{{"type":"system","subtype":"local_command","content":"<local-command-stdout>Opening \"old\", running in the background (deadbeef)</local-command-stdout>"}}"#).unwrap();
        let mut scan = Scan::default();
        scan.read(&path);
        assert_eq!(scan.attached, None);
        // the real lines a Mochi tab wrote when its user resumed a running session
        writeln!(f, r#"{{"type":"system","subtype":"local_command","content":"<command-name>/resume</command-name>"}}"#).unwrap();
        writeln!(f, r#"{{"type":"system","subtype":"local_command","content":"<local-command-stdout>Opening \"Rename the analytics app\", running in the background (88bda10c)</local-command-stdout>"}}"#).unwrap();
        writeln!(f, r#"{{"type":"continued-in","sessionId":"f9391645-ba68-46a7-851c-c0baad592c62","continuedInSessionId":"6808bef8-f7ab-4b9e-80dc-edc9269449b6"}}"#).unwrap();
        drop(f);
        scan.read(&path);
        assert_eq!(scan.attached.as_deref(), Some("88bda10c"));
        assert_eq!(scan.parked.as_deref(), Some("6808bef8-f7ab-4b9e-80dc-edc9269449b6"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_rename_outlasts_the_ai_title() {
        let path = std::env::temp_dir().join(format!("mochi-title-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::create(&path).unwrap();
        // the real order Claude Code writes them: it re-appends its AI title after every /rename
        writeln!(f, r#"{{"type":"ai-title","aiTitle":"Frogger city game in tradesmarkRBLX"}}"#).unwrap();
        writeln!(f, r#"{{"type":"custom-title","customTitle":"Steal a House"}}"#).unwrap();
        writeln!(f, r#"{{"type":"ai-title","aiTitle":"Frogger city game in tradesmarkRBLX"}}"#).unwrap();
        drop(f);
        let mut scan = Scan::default();
        scan.read(&path);
        assert_eq!(scan.title.as_deref(), Some("Steal a House"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_helpers_conversation_is_read_a_little_at_a_time() {
        let path = std::env::temp_dir().join(format!("mochi-agent-{}.jsonl", std::process::id()));
        let mut f = std::fs::File::create(&path).unwrap();
        writeln!(f, r#"{{"type":"user","message":{{"role":"user","content":"Find the chart library"}}}}"#).unwrap();
        writeln!(f, r#"{{"type":"attachment"}}"#).unwrap();
        let long = "line\n".repeat(500);
        writeln!(f, "{}", json!({"type":"user","message":{"content":[{"type":"tool_result","content":long}]}})).unwrap();
        write!(f, r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"half a li"#).unwrap();
        drop(f);
        let first = agent_log_at(&path, 0).unwrap();
        assert_eq!(first.entries.len(), 2); // the attachment is skipped, the half-written line waits
        assert_eq!(first.entries[0], Entry { user: true, items: vec![Item::Text("Find the chart library".into())] });
        let Item::Result { text, lines: 500, error: false } = &first.entries[1].items[0] else { panic!("{:?}", first.entries[1]) };
        assert!(text.len() <= 600 && long.starts_with(text.as_str()));
        // nothing new until the line is finished
        assert_eq!(agent_log_at(&path, first.next).unwrap(), AgentLog { entries: vec![], next: first.next });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_helpers_tools_and_report_are_kept_and_its_thoughts_are_not() {
        let big = "x".repeat(3000);
        let content = [
            json!({ "type": "thinking", "thinking": "hmm" }),
            json!({ "type": "tool_use", "name": "Bash", "input": { "command": "ls" } }),
            json!({ "type": "tool_use", "name": "Write", "input": { "content": big } }),
            json!({ "type": "tool_use", "name": "SubagentHandback", "input": { "message": "é".repeat(5000) } }),
            json!({ "type": "tool_result", "is_error": true, "content": [{ "type": "text", "text": "no" }, { "type": "image" }, { "type": "text", "text": "such file" }] }),
        ];
        let items: Vec<Item> = content.iter().filter_map(item).collect();
        assert_eq!(items, [
            Item::Tool { name: "Bash".into(), input: Some(json!({ "command": "ls" })) },
            Item::Tool { name: "Write".into(), input: None },
            Item::Report("é".repeat(4000)),
            Item::Result { text: "no\nsuch file".into(), lines: 2, error: true },
        ]);
    }

    #[test]
    fn a_parked_job_is_found_in_the_registry() {
        // the registry when a fresh Mochi tab /resume'd into "Rename the analytics app"
        let reg: Vec<Value> = serde_json::from_str(r#"[
            {"sessionId":"f215e59b-203a-4a8e-a492-b7ef5404b6f0","kind":"bg","name":"f215e59b","jobId":"f215e59b","status":"idle"},
            {"sessionId":"29851d35-56ac-4a6e-9a3f-874e6e782762","kind":"interactive","name":"user-b5","nameSource":"derived","status":"idle","parkedJobId":"f215e59b"},
            {"sessionId":"88bda10c-0000-4000-8000-000000000000","kind":"bg","name":"Rename the analytics app","jobId":"88bda10c","status":"idle"}
        ]"#).unwrap();
        let reg: Vec<Running> = reg.iter().filter_map(running).collect();
        assert_eq!(parked_by(&reg, "f215e59b-203a-4a8e-a492-b7ef5404b6f0").as_deref(), Some("29851d35-56ac-4a6e-9a3f-874e6e782762"));
        assert_eq!(parked_by(&reg, "88bda10c-0000-4000-8000-000000000000"), None);
        assert_eq!(parked_by(&reg, "29851d35-56ac-4a6e-9a3f-874e6e782762"), None);
    }
}
