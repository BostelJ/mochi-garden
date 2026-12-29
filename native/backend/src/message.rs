//! What the backend tells the window, and what the window's questions are answered with.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// One of a session's hooks fired.
    ClaudeHook(Hook),
    /// A live transcript gained tokens between hooks.
    Tokens(Tokens),
    /// Which session a tab's status line says it shows.
    StatusSession(Shown),
    /// A tab's /resume opened a session already running in the background: follow that one.
    Attach(Shown),
    /// Every Claude Code session running on this machine, about once a second.
    Registry(Vec<Running>),
    /// A session used one of its garden tools. Answer with `Backend::garden_reply` within 10 seconds.
    GardenCall(GardenCall),
    /// The account's limits as one tab's session last heard them (they may be old).
    Usage { tab: String, limits: Limits },
    /// The account's limits as the server has them now.
    UsageLive(Live),
    /// Every day's tokens.
    Days(Hours),
    /// A new build waits for `Backend::apply_update`. `version` is None for a local build.
    UpdateReady { version: Option<String> },
    /// An update could not be installed, and why.
    UpdateFailed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hook {
    pub tab: String,
    /// "Stop", "PreToolUse"...
    pub event: String,
    pub session_id: Option<String>,
    /// The session is on its free moment: this is its own doing, not work for the user.
    pub free: bool,
    /// The main conversation's tokens so far, when the hook named a transcript.
    pub tokens: Option<u64>,
    /// How many of them are new since the last look.
    pub delta: u64,
    /// The transcript was read for the first time, so `delta` is its whole history.
    pub first: bool,
    pub model: Option<String>,
    pub title: Option<String>,
    /// A finished subagent's own tokens.
    pub agent_tokens: Option<u64>,
    /// The hook as Claude Code sent it.
    pub raw: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    pub tab: String,
    pub tokens: u64,
    pub delta: u64,
    pub title: Option<String>,
    pub model: Option<String>,
}

/// The session a tab is showing.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub tab: String,
    pub session_id: String,
    pub transcript: Option<String>,
}

/// One session in Claude Code's registry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Running {
    pub session_id: String,
    /// "busy" or "idle"
    pub status: Option<String>,
    pub name: Option<String>,
    /// "derived" when the name is only a placeholder
    pub name_source: Option<String>,
    pub job_id: Option<String>,
    /// The job this session set its own conversation aside as, when it attached to another.
    pub parked_job_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GardenCall {
    pub id: u64,
    pub tab: String,
    /// look, build, dress, harvest, name or remove
    pub name: String,
    /// The tool's arguments as the session wrote them: not checked against anything yet.
    pub args: Value,
}

/// How much of one limit is used, and when it refills.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// percent, 0 to 100
    pub used: f64,
    /// seconds since 1970
    pub resets_at: Option<u64>,
}

/// A limit the plan doesn't have, or that wasn't reported, is None.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    pub limits: Limits,
    /// The per-model weekly limits (Fable's); None if the answer left them out.
    pub models: Option<Vec<ModelLimit>>,
    pub reset: Option<Reset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelLimit {
    pub name: String,
    pub limit: Limit,
}

/// Whether the account holds an unused limit reset, as Claude Code last checked (ms since 1970).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reset {
    pub held: bool,
    pub checked_at: u64,
    pub valid_until: u64,
}

/// Tokens by UTC hour ("2026-11-11T19"), then by model family.
pub type Hours = BTreeMap<String, BTreeMap<String, u64>>;

/// How to start a session: everything the terminal needs to run it.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, String)>,
    /// Variables the app may have that the session must not.
    pub env_remove: Vec<String>,
    /// The session's id: the one asked for, or a new one if that has nothing to resume.
    pub session_id: String,
}

/// A stretch of a subagent's conversation.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentLog {
    pub entries: Vec<Entry>,
    /// Where to read on from.
    pub next: u64,
}

/// One message in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// From the user (its brief, tool results), not the subagent.
    pub user: bool,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Text(String),
    /// `input` is None when it's too long to be worth showing.
    Tool { name: String, input: Option<Value> },
    /// The start of a tool's output, and how many lines it had in all.
    Result { text: String, lines: usize, error: bool },
    /// What it handed back at the end.
    Report(String),
}

/// A folder and when a prompt was last sent from it (ms since 1970).
#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub path: String,
    pub at: u64,
}

/// Switches for automated runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevEnv {
    /// Open a session on launch...
    pub autostart: bool,
    /// ...type this into it...
    pub prompt: Option<String>,
    /// ...and start it here.
    pub cwd: Option<String>,
    pub demo: bool,
    pub demo_only: Option<String>,
    pub whatsnew: Option<String>,
}
