//! The backend on a scratch folder, driven over HTTP the way Claude Code drives it. The home folder
//! is invented and claude is a small stand-in script, so nothing real is read, written or run.
#![cfg(unix)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use mochi_backend::{Backend, Item, Limit, Message, Places, Recent, Shown};
use serde_json::{Value, json};

const SESSION: &str = "11111111-2222-4333-8444-555555555555";
const JOB: &str = "88bda10c-0000-4000-8000-000000000000";

/// Answers `get_usage` as claude does; asked anything else, it says a short title.
const CLAUDE: &str = r#"#!/bin/sh
case "$*" in
*stream-json*)
  while read -r line; do
    case "$line" in *get_usage*)
      echo '{"type":"system"}'
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"usage","response":{"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":14,"resets_at":"2026-11-11T19:04:59.9+00:00"},"seven_day":null,"model_scoped":[{"display_name":"Fable","utilization":71,"resets_at":null},{"display_name":"Opus","utilization":null}]}}}}' ;;
    esac
  done ;;
*) echo '"gift scaling."' ;;
esac
"#;

struct Garden {
    root: PathBuf,
    backend: Option<Backend>,
    heard: Receiver<Message>,
}

impl Garden {
    fn new(name: &str) -> Garden {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("mochi-drive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let claude_home = root.join("home/.claude");
        std::fs::create_dir_all(claude_home.join("projects/-code-pond")).unwrap();
        std::fs::create_dir_all(claude_home.join("sessions")).unwrap();
        // left over from an earlier update
        std::fs::create_dir_all(root.join("data/update/1")).unwrap();
        let claude = root.join("claude");
        std::fs::write(&claude, CLAUDE).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (tx, heard) = channel();
        let places = Places { data: root.join("data"), home: root.join("home"), shell: None, claude: Some(claude) };
        let backend = Backend::start_in(places, move |m| drop(tx.send(m))).unwrap();
        Garden { root, backend: Some(backend), heard }
    }

    fn backend(&self) -> &Backend {
        self.backend.as_ref().unwrap()
    }

    /// What `npm run ship` reads.
    fn app(&self) -> Value {
        read_json(&self.root.join("data/app.json"))
    }

    fn port(&self) -> u16 {
        self.app()["port"].as_u64().unwrap() as u16
    }

    fn post(&self, path: &str, body: &Value) -> (u16, String) {
        post(self.port(), path, body)
    }

    fn transcript(&self, session: &str) -> PathBuf {
        self.root.join("home/.claude/projects/-code-pond").join(format!("{session}.jsonl"))
    }

    /// The first message `pick` wants, passing over the others.
    fn hear<T>(&self, pick: impl Fn(&Message) -> Option<T>) -> T {
        self.hear_within(Duration::from_secs(5), pick)
    }

    fn hear_within<T>(&self, time: Duration, pick: impl Fn(&Message) -> Option<T>) -> T {
        let until = Instant::now() + time;
        loop {
            let m = self.heard.recv_timeout(until.saturating_duration_since(Instant::now())).expect("the message never came");
            if let Some(t) = pick(&m) {
                return t;
            }
        }
    }
}

impl Drop for Garden {
    fn drop(&mut self) {
        self.backend = None;
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn post(port: u16, path: &str, body: &Value) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.to_string();
    write!(s, "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut answer = String::new();
    s.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    (head.split(' ').nth(1).unwrap().parse().unwrap(), body.to_string())
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn append(path: &Path, line: &Value) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    writeln!(f, "{line}").unwrap();
}

fn reply(id: &str, tokens: u64) -> Value {
    json!({ "type": "assistant", "message": { "id": id, "model": "claude-opus-5-5", "usage": { "input_tokens": tokens, "cache_read_input_tokens": 999, "output_tokens": 0 } } })
}

#[test]
fn a_session_is_started_fresh_or_resumed() {
    let g = Garden::new("start");
    let fresh = g.backend().start_session("tab1", Some(SESSION), None).unwrap();
    // nothing to resume: a new session, in the home folder
    assert_ne!(fresh.session_id, SESSION);
    assert_eq!(fresh.cwd, g.root.join("home"));
    assert_eq!(fresh.program, g.root.join("claude"));
    let settings = g.root.join("data/hooks/tab1.json");
    let mcp = g.root.join("data/hooks/tab1.mcp.json");
    assert_eq!(fresh.args, ["--session-id", &fresh.session_id, "--settings", settings.to_str().unwrap(), "--mcp-config", mcp.to_str().unwrap()]);
    assert!(fresh.env.contains(&("TERM".into(), "xterm-256color".into())));
    assert!(fresh.env_remove.contains(&"NO_COLOR".into()));
    let settings = read_json(&settings);
    let url = format!("http://127.0.0.1:{}/hook/tab1", g.port());
    assert_eq!(settings["hooks"].as_object().unwrap().len(), 10);
    assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0], json!({ "type": "http", "url": url, "timeout": 5 }));
    assert_eq!(settings["permissions"]["allow"], json!(["mcp__garden"]));
    assert_eq!(read_json(&mcp)["mcpServers"]["garden"]["url"], format!("http://127.0.0.1:{}/mcp/tab1", g.port()));

    append(&g.transcript(SESSION), &reply("m1", 5));
    let again = g.backend().start_session("tab2", Some(SESSION), Some(&g.root)).unwrap();
    assert_eq!(again.args[..2], ["--resume", SESSION]);
    assert_eq!((again.session_id.as_str(), &again.cwd), (SESSION, &g.root));
}

#[test]
fn a_hook_arrives_with_its_transcripts_tokens_and_the_rest_follow_by_themselves() {
    let g = Garden::new("hook");
    let path = g.transcript(SESSION);
    append(&path, &json!({ "type": "ai-title", "aiTitle": "Build a pond" }));
    append(&path, &reply("m1", 100));
    let hook = |event: &str| json!({ "hook_event_name": event, "session_id": SESSION, "transcript_path": path, "tool_name": "Edit" });
    let heard = || g.hear(|m| if let Message::ClaudeHook(h) = m { Some(h.clone()) } else { None });

    assert_eq!(g.post("/hook/tab1", &hook("PostToolUse")), (200, "{}".into()));
    let h = heard();
    assert_eq!((h.tab.as_str(), h.event.as_str(), h.session_id.as_deref()), ("tab1", "PostToolUse", Some(SESSION)));
    assert_eq!((h.tokens, h.delta, h.first, h.free), (Some(100), 100, true, false));
    assert_eq!((h.title.as_deref(), h.model.as_deref()), (Some("Build a pond"), Some("claude-opus-5-5")));
    assert_eq!(h.raw, hook("PostToolUse"));
    assert!(std::fs::read_to_string(g.root.join("data/hooks.log")).unwrap().starts_with("tab1 {"));

    // tokens written between hooks
    append(&path, &reply("m2", 20));
    let t = g.hear(|m| if let Message::Tokens(t) = m { Some(t.clone()) } else { None });
    assert_eq!((t.tab.as_str(), t.tokens, t.delta), ("tab1", 120, 20));

    // real work was done, so the stop becomes a free moment, unless that is switched off
    g.backend().set_free_time(false);
    assert_eq!(g.post("/hook/tab1", &hook("Stop")).1, "{}");
    g.backend().set_free_time(true);
    g.post("/hook/tab1", &hook("PostToolUse"));
    let answer: Value = serde_json::from_str(&g.post("/hook/tab1", &hook("Stop")).1).unwrap();
    assert_eq!(answer["decision"], "block");
    g.post("/hook/tab1", &hook("PreToolUse"));
    assert_eq!([heard().free, heard().free, heard().free, heard().free], [false, false, false, true]);

    // a finished subagent brings its own transcript's tokens
    let agent = path.with_extension("").join("subagents/agent-a1.jsonl");
    std::fs::create_dir_all(agent.parent().unwrap()).unwrap();
    append(&agent, &json!({ "type": "user", "message": { "content": "Dig" } }));
    append(&agent, &reply("a", 7));
    g.post("/hook/tab1", &json!({ "hook_event_name": "SubagentStop", "session_id": SESSION, "agent_transcript_path": agent }));
    let h = heard();
    assert_eq!((h.agent_tokens, h.tokens), (Some(7), None));
    let log = g.backend().agent_log(SESSION, "a1", 0).unwrap();
    assert_eq!(log.entries[0].items, [Item::Text("Dig".into())]);
    assert_eq!(g.backend().agent_log(SESSION, "../a1", 0), None);

    // a closed tab's transcript isn't read any more
    g.backend().end_session("tab1");
    std::thread::sleep(Duration::from_millis(500));
    append(&path, &reply("m3", 1));
    std::thread::sleep(Duration::from_millis(900));
    assert!(!g.heard.try_iter().any(|m| matches!(m, Message::Tokens(_))));
    assert!(g.backend().watch_session("tab1", SESSION, None));
    g.hear(|m| matches!(m, Message::Tokens(t) if t.tokens == 121).then_some(()));
    assert!(!g.backend().watch_session("tab1", JOB, Some("/no/such/transcript")));
}

#[test]
fn a_status_line_is_answered_by_the_command_in_the_settings() {
    let g = Garden::new("status");
    g.backend().start_session("tab1", None, None).unwrap();
    let command = read_json(&g.root.join("data/hooks/tab1.json"))["statusLine"]["command"].as_str().unwrap().to_string();
    let run = |body: Value| {
        let mut c = Command::new("/bin/sh").args(["-c", &command]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(body.to_string().as_bytes()).unwrap();
        String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap()
    };
    let limits = json!({ "five_hour": { "used_percentage": 40.4, "resets_at": 1800000000 }, "seven_day": { "used_percentage": 3, "resets_at": 1800500000 } });
    assert_eq!(run(json!({ "session_id": SESSION, "transcript_path": "/t.jsonl", "rate_limits": limits })), "5h 60% left · week 97% left");
    let shown = g.hear(|m| if let Message::StatusSession(s) = m { Some(s.clone()) } else { None });
    assert_eq!(shown, Shown { tab: "tab1".into(), session_id: SESSION.into(), transcript: Some("/t.jsonl".into()) });
    let (tab, limits) = g.hear(|m| if let Message::Usage { tab, limits } = m { Some((tab.clone(), *limits)) } else { None });
    assert_eq!(tab, "tab1");
    assert_eq!(limits.five_hour, Some(Limit { used: 40.4, resets_at: Some(1_800_000_000) }));
    // a plan with no 5-hour limit, and no limits known yet
    assert_eq!(run(json!({ "rate_limits": { "seven_day": { "used_percentage": 50 } } })), "week 50% left");
    assert_eq!(run(json!({ "session_id": SESSION })), "");
}

#[test]
fn a_session_uses_its_garden_tools() {
    let g = Garden::new("mcp");
    let port = g.port();
    let ask = |method: &str, params: Value| {
        let (code, body) = post(port, "/mcp/tab1", &json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }));
        assert_eq!(code, 200);
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["id"], 7);
        v
    };
    let hello = &ask("initialize", json!({ "protocolVersion": "2025-03-26" }))["result"];
    assert_eq!((&hello["protocolVersion"], &hello["serverInfo"]["name"]), (&json!("2025-03-26"), &json!("mochi-garden")));
    assert!(hello["instructions"].as_str().unwrap().contains("a mochi with a desk"));
    assert_eq!(g.post("/mcp/tab1", &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })), (202, String::new()));
    let tools = ask("tools/list", json!({}));
    let names: Vec<&str> = tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["look", "build", "dress", "harvest", "name", "remove"]);
    assert_eq!(ask("resources/list", json!({}))["error"]["code"], -32601);

    let call = |text: &'static str, error: bool| {
        std::thread::scope(|s| {
            let answer = s.spawn(|| ask("tools/call", json!({ "name": "name", "arguments": { "name": "Pip" } })));
            let c = g.hear(|m| if let Message::GardenCall(c) = m { Some(c.clone()) } else { None });
            assert_eq!((c.tab.as_str(), c.name.as_str(), &c.args), ("tab1", "name", &json!({ "name": "Pip" })));
            g.backend().garden_reply(c.id, text.into(), error);
            answer.join().unwrap()["result"].clone()
        })
    };
    assert_eq!(call("You are Pip now.", false), json!({ "content": [{ "type": "text", "text": "You are Pip now." }], "isError": false }));
    assert_eq!(call("That name is taken.", true)["isError"], true);
    // nobody answers
    assert_eq!(ask("tools/call", json!({ "name": "look" }))["result"]["isError"], true);
}

#[test]
fn a_build_is_taken_only_with_the_right_token() {
    let g = Garden::new("update");
    assert!(!g.root.join("data/update").exists(), "an earlier update's build is cleared");
    let app = g.app();
    assert_eq!(app["pid"], std::process::id());
    assert!(app["install"].is_string());
    let build = g.root.join("data/update/2/Mochi Garden.app");
    std::fs::create_dir_all(&build).unwrap();
    let hand_over = |token: &str, path: &Path| g.post("/update", &json!({ "token": token, "path": path })).0;
    assert_eq!(hand_over("guess", &build), 403);
    let token = app["token"].as_str().unwrap();
    assert_eq!(hand_over(token, &g.root.join("nothing")), 400);
    // neither left anything to install
    assert_eq!(g.backend().apply_update(false).unwrap_err(), "no update waiting");
    assert!(!g.heard.try_iter().any(|m| matches!(m, Message::UpdateReady { .. })));
    assert_eq!(hand_over(token, &build), 200);
    assert_eq!(g.hear(|m| if let Message::UpdateReady { version } = m { Some(version.clone()) } else { None }), None);
}

#[test]
fn the_garden_is_saved_and_loaded() {
    let g = Garden::new("save");
    assert_eq!(g.backend().load_garden(), "{}");
    let json = r#"{"version":2,"plots":[{"title":"é"}]}"#;
    g.backend().save_garden(json).unwrap();
    g.backend().save_garden(json).unwrap();
    assert_eq!(g.backend().load_garden(), json);
    assert!(!g.root.join("data/garden.json.tmp").exists());
}

#[test]
fn resuming_a_running_job_follows_the_job() {
    let g = Garden::new("attach");
    let sessions = g.root.join("home/.claude/sessions");
    // a fresh tab opened JOB, so its own session was set aside as the job "11111111"
    let parker = "99999999-2222-4333-8444-555555555555";
    append(&sessions.join("1.json"), &json!({ "sessionId": SESSION, "jobId": "11111111", "status": "idle", "name": "11111111" }));
    append(&sessions.join("2.json"), &json!({ "sessionId": parker, "parkedJobId": "11111111" }));
    append(&g.transcript(JOB), &reply("m1", 3));
    append(&g.transcript(parker), &json!({ "type": "system", "subtype": "local_command", "content": "Opening \"Pond\", running in the background (88bda10c)" }));
    let reg = g.hear(|m| if let Message::Registry(r) = m { Some(r.clone()) } else { None });
    assert_eq!(reg.iter().find(|r| r.session_id == SESSION).unwrap().status.as_deref(), Some("idle"));

    g.post("/status/tab1", &json!({ "session_id": SESSION }));
    let job = g.transcript(JOB).to_string_lossy().into_owned();
    // the session it set aside is never said to be shown
    let shown = g.hear(|m| match m {
        Message::StatusSession(s) => panic!("{s:?}"),
        Message::Attach(s) => Some(s.clone()),
        _ => None,
    });
    assert_eq!(shown, Shown { tab: "tab1".into(), session_id: JOB.into(), transcript: Some(job) });
    // its hooks are ignored, and the job's transcript is read
    g.post("/hook/tab1", &json!({ "hook_event_name": "Stop", "session_id": SESSION }));
    let tokens = g.hear(|m| match m {
        Message::ClaudeHook(h) => panic!("{h:?}"),
        Message::Tokens(t) => Some(t.tokens),
        _ => None,
    });
    assert_eq!(tokens, 3);
}

#[test]
fn claude_is_asked_for_usage_and_names_and_the_days_are_recorded() {
    let g = Garden::new("usage");
    append(&g.root.join("home/.claude.json"), &json!({ "unusedLimitResetStatusCache": { "holdsUnusedReset": true, "checkedAt": 5, "validUntil": 9 } }));
    let mut line = reply("m1", 30);
    line["timestamp"] = "2026-11-11T19:05:00Z".into();
    append(&g.transcript(SESSION), &line);
    let code = env!("CARGO_MANIFEST_DIR");
    append(&g.root.join("home/.claude/history.jsonl"), &json!({ "project": code, "timestamp": 1000 }));
    append(&g.root.join("home/.claude/history.jsonl"), &json!({ "project": g.root, "timestamp": 2000 }));
    assert_eq!(g.backend().recent_projects(), [Recent { path: code.into(), at: 1000 }]);
    assert_eq!(g.backend().short_title("pond", "Gift scaling", Some("scale the gifts")).as_deref(), Some("Gift scaling"));

    assert_eq!((g.backend().usage_live(), g.backend().usage_days()), (None, None));
    let live = g.hear_within(Duration::from_secs(10), |m| if let Message::UsageLive(l) = m { Some(l.clone()) } else { None });
    assert_eq!(live.limits.five_hour, Some(Limit { used: 14.0, resets_at: Some(1_794_423_900) }));
    assert_eq!(live.limits.seven_day, None);
    let models = live.models.clone().unwrap();
    assert_eq!((models.len(), models[0].name.as_str(), models[0].limit.used), (1, "Fable", 71.0));
    let reset = live.reset.unwrap();
    assert_eq!((reset.held, reset.checked_at, reset.valid_until), (true, 5, 9));
    assert_eq!(g.backend().usage_live(), Some(live));
    // the status line carries the per-model limit from now on
    assert_eq!(g.post("/status/tab1", &json!({ "rate_limits": { "five_hour": { "used_percentage": 1 } } })).1, "5h 99% left · fable 29% left");

    let days = g.hear_within(Duration::from_secs(10), |m| if let Message::Days(d) = m { Some(d.clone()) } else { None });
    assert_eq!(days["2026-11-11T19"]["opus"], 30);
    assert_eq!(g.backend().usage_days(), Some(days));
    assert!(g.root.join("data/usage-days.json").exists());
}

#[test]
fn dropping_it_stops_everything() {
    let mut g = Garden::new("drop");
    let port = g.port();
    g.hear(|m| matches!(m, Message::Registry(_)).then_some(()));
    let asked = Instant::now();
    g.backend = None;
    assert!(asked.elapsed() < Duration::from_millis(500));
    // whatever was told before is still here, then the way to tell is gone
    assert!(g.heard.iter().all(|m| matches!(m, Message::Registry(_))));
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(asked.elapsed() < Duration::from_secs(5), "the server still answers");
        std::thread::sleep(Duration::from_millis(20));
    }
}
