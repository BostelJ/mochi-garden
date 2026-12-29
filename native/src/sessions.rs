//! The open sessions: which tab shows which conversation, and what each mochi makes of the news
//! from Claude Code (its hooks, token counts, the session registry). Nothing here draws.

use std::path::Path;
use std::sync::Arc;

use mochi_backend::{Backend, GardenCall, Hook, Limit, Limits, Live, Message, Running, Shown, Tokens};
use mochi_core::life::{World, ended_agents};
use mochi_core::plot::{Activity, Bubble, Plot, Saved};
use mochi_core::rng::Rng;
use mochi_core::sprites::FLAVOURS;
use mochi_core::tools::{self, Deed};
use mochi_core::typefx::TypeFx;
use mochi_core::usage::{Reading, Reset};
use mochi_core::words::{describe_tool, doing_of, ends_in_question};
use serde_json::Value;

use crate::term::{Size, Terminal};

/// A tab's own hooks have been quiet this long (ms) before the registry may speak for them.
const QUIET: f64 = 15_000.0;

pub struct Tab {
    pub id: String,
    /// the plot of the session it shows
    pub plot: String,
    pub term: Terminal,
    pub fx: TypeFx,
    /// when it opened (ms)
    pub started: f64,
    last_hook: f64,
    /// the first token read of a session just taken on sets its total, without a burst of seeds
    adopting: bool,
    pub news: News,
}

/// What a session is up to, in words, for its line in the list.
#[derive(Default)]
pub struct News {
    pub doing: Option<String>,
    pub pending: Option<Pending>,
    pub last_event: Option<f64>,
}

/// What a "?" is about.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    Permission { tool: String, detail: String },
    Question { text: String, options: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chime {
    Ask,
    Done,
    /// a little run up the scale: the week's harvest, or an update
    Harvest,
}

pub struct Sessions {
    pub world: World,
    pub tabs: Vec<Tab>,
    pub active: Option<String>,
    /// is the window in front?
    pub focused: bool,
    pub backend: Option<Arc<Backend>>,
    pub chimes: Vec<Chime>,
    pub cell: (f64, f64),
}

fn squeeze(s: &str, n: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect()
}

impl Sessions {
    pub fn new(world: World, backend: Option<Arc<Backend>>, cell: (f64, f64)) -> Sessions {
        Sessions { world, tabs: vec![], active: None, focused: false, backend, chimes: vec![], cell }
    }

    pub fn tab(&self, id: &str) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub fn current(&mut self) -> Option<&mut Tab> {
        let id = self.active.clone()?;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    /// The plot a tab shows.
    pub fn plot(&self, tab: usize) -> Option<usize> {
        self.world.find(&self.tabs[tab].plot)
    }

    pub fn saved(&self) -> Saved {
        let open = |p: &Plot| p.live && p.session_id.is_some() && self.tabs.iter().any(|t| t.plot == p.id);
        let w = &self.world;
        Saved { plots: w.plots.clone(), open: w.plots.iter().filter(|p| open(p)).map(|p| p.id.clone()).collect(), square: w.square, week: w.week.clone() }
    }

    /// A new mochi walking in for a session that has no plot yet.
    fn arrive(&mut self, cwd: Option<String>, ms: f64) -> usize {
        let used: Vec<&str> = self.world.plots.iter().filter(|p| p.live).map(|p| p.flavour.as_str()).collect();
        let free: Vec<&str> = FLAVOURS.iter().map(|f| f.name).filter(|f| !used.contains(f)).collect();
        let all: Vec<&str> = FLAVOURS.iter().map(|f| f.name).collect();
        let flavour = if self.world.plots.is_empty() { "terracotta" } else { *self.world.rng.pick(if free.is_empty() { &all } else { &free }) };
        let mut plot = Plot { id: new_id(&mut self.world.rng), flavour: flavour.into(), cwd, created: Some(ms), coins: Some(1), activity: Activity::Arriving, ..Plot::default() };
        plot.life.seed = self.world.rng.next() * 6.0;
        self.world.plots.push(plot);
        let i = self.world.plots.len() - 1;
        self.world.enter(i, true);
        i
    }

    /// Open a tab: a new session, or (`resume`) one whose garden is packed away. Its program is
    /// started separately, since finding the conversation can take a moment.
    pub fn open(&mut self, resume: Option<&str>, cwd: Option<String>, size: Size, ms: f64) -> String {
        let i = match resume.and_then(|id| self.world.find(id)) {
            Some(i) => {
                self.bring_back(i);
                self.world.plots[i].activity = Activity::Idle;
                i
            }
            None => self.arrive(cwd, ms),
        };
        let p = &mut self.world.plots[i];
        (p.live, p.bubble) = (true, None);
        let (plot, flavour) = (p.id.clone(), p.flavour.clone());
        let id = new_id(&mut self.world.rng);
        let seed = (self.world.rng.next() * 1e9) as u64;
        self.tabs.push(Tab { id: id.clone(), plot, term: Terminal::blank(size), fx: TypeFx::new(&flavour, self.cell, seed), started: ms, last_hook: 0.0, adopting: false, news: News::default() });
        self.select(&id);
        id
    }

    pub fn select(&mut self, id: &str) {
        self.active = Some(id.into());
        self.look();
    }

    /// The "!" clears once you are actually looking at that session.
    pub fn look(&mut self) {
        let shown = self.active.as_deref().and_then(|id| self.tab(id)).and_then(|t| self.plot(t));
        if let Some(p) = shown.map(|i| &mut self.world.plots[i]).filter(|p| self.focused && p.bubble == Some(Bubble::Done)) {
            p.bubble = None;
        }
    }

    pub fn close(&mut self, id: &str) {
        let Some(t) = self.tab(id) else { return };
        if let Some(b) = &self.backend {
            b.end_session(id);
        }
        if let Some(i) = self.plot(t) {
            self.send_away(i);
        }
        self.tabs.remove(t);
        if self.active.as_deref() == Some(id) {
            self.active = self.tabs.last().map(|t| t.id.clone());
            self.look();
        }
        self.world.dirty = true;
    }

    /// The session ended: its mochi packs up and walks off, and its garden is kept. One that never
    /// got a prompt wanders off without planting anything.
    fn send_away(&mut self, i: usize) {
        let p = &mut self.world.plots[i];
        (p.live, p.bubble) = (false, None);
        p.life.helpers.clear();
        p.life.done_helpers.clear();
        if p.x.is_none() {
            self.world.plots.remove(i);
        } else {
            p.activity = Activity::Leaving;
        }
    }

    /// A packed-away session resumed: its mochi walks back to its old spot, or a free one nearby.
    fn bring_back(&mut self, i: usize) {
        if !std::mem::take(&mut self.world.plots[i].away) {
            return;
        }
        if !mochi_core::land::still_free(&self.world.plots, self.world.square, &self.world.plots[i]) {
            self.world.settle(i);
        }
        self.world.enter(i, true);
    }

    /// The tab now shows a different conversation (/resume, /clear, a background job): the one it
    /// showed packs away, and this one's own plot comes back, or a new mochi arrives for it.
    /// `existing`: a conversation with history, whose mochi goes straight to a built desk.
    fn switch(&mut self, t: usize, session: &str, existing: bool, ms: f64) {
        let Some(old) = self.plot(t) else { return };
        if self.world.plots[old].session_id.is_none() {
            self.world.plots[old].session_id = Some(session.into());
            return;
        }
        let taken = |p: &Plot| self.tabs.iter().any(|t| t.plot == p.id);
        let stored = self.world.plots.iter().find(|p| p.session_id.as_deref() == Some(session) && !taken(p)).map(|p| p.id.clone());
        let old_id = self.world.plots[old].id.clone();
        let unplanted = self.world.plots[old].x.is_none();
        let next = match stored {
            Some(id) => {
                self.send_away(old);
                let i = self.world.find(&id).unwrap_or(0);
                self.bring_back(i);
                self.world.plots[i].activity = Activity::Idle;
                i
            }
            None => {
                // nothing planted yet: this mochi takes the new conversation
                let i = if unplanted {
                    old
                } else {
                    let cwd = self.world.plots[old].cwd.clone();
                    self.send_away(old);
                    self.arrive(cwd, ms)
                };
                let p = &mut self.world.plots[i];
                // its own name arrives from the hooks, the registry or its transcript
                (p.title, p.custom_title, p.short_title, p.short_from, p.first_prompt) = Default::default();
                (p.tokens, p.agent_tokens) = (0.0, None);
                if existing {
                    if p.x.is_none() {
                        self.world.settle(i);
                    }
                    let p = &mut self.world.plots[i];
                    p.built = true;
                    if p.activity == Activity::Arriving {
                        p.activity = Activity::Idle;
                    }
                }
                i
            }
        };
        let p = &mut self.world.plots[next];
        (p.session_id, p.live, p.bubble) = (Some(session.into()), true, None);
        let tab = &mut self.tabs[t];
        debug_assert!(unplanted || p.id != old_id);
        tab.plot = p.id.clone();
        tab.fx.flavour = p.flavour.clone();
        tab.adopting = true;
        tab.news = News::default();
    }

    // News from Claude Code -------------------------------------------------------------------

    /// `t` is the garden's clock, `ms` the time of day.
    pub fn hear(&mut self, m: Message, t: f64, ms: f64) {
        match m {
            Message::ClaudeHook(h) => self.hook(h, false, t, ms),
            Message::Tokens(n) => self.tokens(n),
            Message::StatusSession(s) | Message::Attach(s) => self.follow(s, ms),
            Message::Registry(list) => self.registry(&list, t, ms),
            Message::GardenCall(c) => self.garden_call(c, t),
            Message::Usage { tab, limits: Limits { five_hour, seven_day } } => self.world.usage.report(reading(&five_hour), reading(&seven_day), &tab, ms / 1000.0, t),
            Message::UsageLive(Live { limits, models, reset }) => {
                let models = models.map(|m| m.into_iter().map(|m| (m.name, m.limit.used, m.limit.resets_at.map(|r| r as f64))).collect());
                let reset = reset.map(|r| Reset { held: r.held, checked_at: r.checked_at as f64, valid_until: r.valid_until as f64 });
                self.world.usage.live(reading(&limits.five_hour), reading(&limits.seven_day), models, reset, ms / 1000.0, t);
            }
            // the window's own business
            Message::Days(_) | Message::UpdateReady { .. } | Message::UpdateFailed(_) => {}
        }
    }

    /// `stand_in`: the registry speaking for a tab whose hooks can't be heard.
    fn hook(&mut self, h: Hook, stand_in: bool, t: f64, ms: f64) {
        let Some(tab) = self.tab(&h.tab) else { return };
        let raw = &h.raw;
        let said = |k: &str| raw[k].as_str().filter(|s| !s.is_empty());
        let shows = self.plot(tab).and_then(|i| self.world.plots[i].session_id.clone());
        if let Some(s) = h.session_id.as_deref().filter(|s| shows.as_deref() != Some(*s)) {
            self.switch(tab, s, said("source") == Some("resume"), ms);
        }
        let Some(i) = self.plot(tab) else { return };
        let news = &mut self.tabs[tab].news;
        news.last_event = Some(ms);
        if !stand_in {
            self.tabs[tab].last_hook = ms;
        }
        let p = &mut self.world.plots[i];
        if p.cwd.is_none() {
            p.cwd = said("cwd").map(String::from);
        }
        if let Some(title) = h.title.clone() {
            p.title = Some(title);
        } else if p.title.is_none() {
            p.title = said("session_title").map(String::from);
        }
        if h.model.is_some() {
            p.model = h.model.clone();
        }
        let agent = said("agent_id");
        // a helper's own effort doesn't count
        if let (Some(level), None) = (raw["effort"]["level"].as_str(), agent) {
            p.effort_level = Some(level.into());
        }
        self.world.dirty = true;
        let tool = said("tool_name");
        let doing = || doing_of(tool, &raw["tool_input"]);
        // Tool use inside a subagent is its helper's work, not the parent's (which may be done and
        // waiting with a "!"), so it only wakes the helper.
        if let (Some(id), true) = (agent, matches!(h.event.as_str(), "PreToolUse" | "PostToolUse")) {
            let doing = if h.event == "PreToolUse" { doing() } else { "thinking…".into() };
            self.world.helper_worked(i, id, Some(doing), t);
            return self.count(tab, i, &h);
        }
        // A session on its free moment is on its own time: its tools and its stop don't make it
        // look busy, clear its "!", or chime again.
        if h.free {
            return self.count(tab, i, &h);
        }
        self.note_pending(tab, &h);
        let looking = self.focused && self.active.as_deref() == Some(&h.tab);
        let news = &mut self.tabs[tab].news;
        match h.event.as_str() {
            "UserPromptSubmit" => {
                let prompt = raw["prompt"].as_str().unwrap_or("");
                // a helper's hand-back or a background task's notice arrives as a prompt too
                let yours = !prompt.trim_start().starts_with('<');
                news.doing = Some("thinking…".into());
                if self.world.plots[i].x.is_none() {
                    self.world.settle(i);
                }
                let p = &mut self.world.plots[i];
                if !prompt.is_empty() {
                    p.title.get_or_insert_with(|| squeeze(prompt, 40));
                    if yours {
                        p.first_prompt.get_or_insert_with(|| squeeze(prompt, 300));
                    }
                }
                if let Some(level) = p.bump_streak(ms) {
                    p.life.burst = 10.0 + 6.0 * level as f64;
                    self.world.sounds.push(mochi_core::life::Sound::Streak(level));
                }
                let p = &mut self.world.plots[i];
                (p.activity, p.bubble) = (Activity::Working, None);
                if yours {
                    p.life.done_helpers.clear();
                }
                ended_agents(prompt).iter().for_each(|id| self.world.helper_ended(i, id));
            }
            "SubagentStart" => self.world.send_out(i, agent.unwrap_or(""), said("agent_type"), t),
            "SubagentStop" => self.world.helper_done(i, agent.unwrap_or(""), h.agent_tokens.unwrap_or(0) as f64),
            "PreToolUse" => {
                let p = &mut self.world.plots[i];
                if tool == Some("Agent") {
                    let input = &raw["tool_input"];
                    let label = [&input["description"], &input["subagent_type"]].iter().find_map(|v| v.as_str()).unwrap_or("helper");
                    p.life.pending_agents.push(label.into());
                }
                news.doing = Some(doing());
                let asks = tool == Some("AskUserQuestion");
                (p.activity, p.bubble) = (Activity::Working, asks.then_some(Bubble::Ask));
                if asks {
                    self.chimes.push(Chime::Ask);
                }
            }
            "PostToolUse" => {
                let p = &mut self.world.plots[i];
                news.doing = Some("thinking…".into());
                p.activity = Activity::Working;
                p.bubble = p.bubble.filter(|b| *b != Bubble::Ask);
            }
            "PermissionRequest" => self.ask(i),
            "Notification" => {
                let kind = raw["notification_type"].as_str().unwrap_or("").to_lowercase();
                let all = format!("{kind} {}", raw["message"].as_str().unwrap_or("").to_lowercase());
                if !kind.contains("idle") && ["permission", "elicitation", "question", "approve", "input"].iter().any(|w| all.contains(w)) {
                    self.ask(i);
                }
            }
            "Stop" => {
                news.doing = None;
                let p = &mut self.world.plots[i];
                (p.built, p.activity, p.last_stop) = (true, Activity::Idle, Some(ms));
                // a reply that ends by asking you something waits on you, like a question does
                if ends_in_question(raw["last_assistant_message"].as_str().unwrap_or("")) {
                    self.ask(i);
                } else if looking {
                    p.bubble = None;
                } else {
                    p.bubble = Some(Bubble::Done);
                    self.chimes.push(Chime::Done);
                }
            }
            "SessionEnd" => {
                let p = &mut self.world.plots[i];
                (p.activity, p.bubble) = (Activity::Sleep, None);
                p.life.helpers.clear();
            }
            _ => {}
        }
        self.count(tab, i, &h);
    }

    fn ask(&mut self, i: usize) {
        self.world.plots[i].bubble = Some(Bubble::Ask);
        self.chimes.push(Chime::Ask);
    }

    /// Remember what a "?" is about, and forget it when it's answered.
    fn note_pending(&mut self, tab: usize, h: &Hook) {
        let (tool, input) = (h.raw["tool_name"].as_str().unwrap_or(""), &h.raw["tool_input"]);
        let pending = &mut self.tabs[tab].news.pending;
        match h.event.as_str() {
            "PermissionRequest" => *pending = Some(Pending::Permission { tool: tool.into(), detail: describe_tool(input) }),
            "PreToolUse" if tool == "AskUserQuestion" => {
                let all = input["questions"].as_array().map_or(&[][..], |a| a);
                let q = all.first().unwrap_or(&Value::Null);
                // several at once, or several answers to one, are for the terminal
                let simple = all.len() == 1 && q["multiSelect"] != true;
                let options = q["options"].as_array().into_iter().flatten().filter(|_| simple).filter_map(|o| o["label"].as_str().map(String::from)).collect();
                *pending = Some(Pending::Question { text: q["question"].as_str().unwrap_or("it has a question").into(), options });
            }
            "PreToolUse" | "PostToolUse" | "Stop" | "UserPromptSubmit" | "SessionEnd" => *pending = None,
            _ => {}
        }
    }

    fn count(&mut self, tab: usize, i: usize, h: &Hook) {
        if let Some(n) = h.tokens {
            let first = h.first || std::mem::take(&mut self.tabs[tab].adopting);
            self.apply_tokens(i, n as f64, first);
        }
    }

    /// New tokens go into the mochi's bank, paid out as seeds over the next few seconds. The first
    /// read of a transcript (a resumed session's whole history) only sets the total. `total` is
    /// the main conversation's count; its subagents' are added on top.
    fn apply_tokens(&mut self, i: usize, total: f64, first: bool) {
        let p = &mut self.world.plots[i];
        let fresh = total - p.main_tokens();
        if fresh > 0.0 {
            p.tokens += fresh;
            if !first {
                p.life.bank += fresh;
                self.world.note_week(i, fresh);
            }
            self.world.dirty = true;
        }
    }

    fn tokens(&mut self, n: Tokens) {
        let Some((tab, i)) = self.tab(&n.tab).and_then(|t| Some((t, self.plot(t)?))) else { return };
        let first = std::mem::take(&mut self.tabs[tab].adopting);
        self.apply_tokens(i, n.tokens as f64, first);
        let p = &mut self.world.plots[i];
        p.title = n.title.or(p.title.take());
        p.model = n.model.or(p.model.take());
    }

    /// After /resume a tab can be showing a session that does its work in another process, whose
    /// hooks don't reach us. The tab's status line says which one, and its transcript has the rest.
    fn follow(&mut self, s: Shown, ms: f64) {
        let Some(tab) = self.tab(&s.tab) else { return };
        if self.plot(tab).is_none_or(|i| self.world.plots[i].session_id.as_deref() == Some(&s.session_id)) {
            return;
        }
        self.switch(tab, &s.session_id, true, ms);
        if let Some(b) = self.backend.clone() {
            // it may search every project's folder
            std::thread::spawn(move || b.watch_session(&s.tab, &s.session_id, s.transcript.as_deref()));
        }
    }

    fn registry(&mut self, list: &[Running], t: f64, ms: f64) {
        for tab in 0..self.tabs.len() {
            let Some(i) = self.plot(tab) else { continue };
            let p = &mut self.world.plots[i];
            let Some(r) = list.iter().find(|r| p.session_id.as_deref() == Some(&r.session_id)) else { continue };
            // a brand-new background job is "named" after its own id until it gets a real name
            let placeholder = r.name_source.as_deref() == Some("derived") || r.name_source.is_none() && (r.name == r.job_id || r.name.as_deref().is_some_and(|n| r.session_id.starts_with(n)));
            if p.title.is_none() && !placeholder {
                p.title = r.name.clone();
            }
            // only stand in for hooks when this tab's have been quiet for a while
            if ms - self.tabs[tab].last_hook < QUIET || !p.live {
                continue;
            }
            let event = match (r.status.as_deref(), p.activity == Activity::Working) {
                (Some("busy"), false) => "UserPromptSubmit",
                (Some("idle"), true) => "Stop",
                _ => continue,
            };
            let h = Hook { tab: self.tabs[tab].id.clone(), event: event.into(), session_id: None, free: false, tokens: None, delta: 0, first: false, model: None, title: None, agent_tokens: None, raw: Value::Null };
            self.hook(h, true, t, ms);
        }
    }

    /// A session using its garden tools.
    fn garden_call(&mut self, c: GardenCall, t: f64) {
        let a = self.use_tool(&c, t);
        if let Some(b) = &self.backend {
            b.garden_reply(c.id, a.text, a.error);
        }
    }

    fn use_tool(&mut self, c: &GardenCall, t: f64) -> tools::Answer {
        let Some(i) = self.tab(&c.tab).and_then(|tab| self.plot(tab)) else {
            return tools::Answer { text: "This session is not in the garden right now.".into(), error: true };
        };
        if self.world.plots[i].x.is_none() {
            self.world.settle(i);
        }
        let w = &mut self.world;
        let mut g = tools::Garden { plots: &mut w.plots, square: w.square, rng: &mut w.rng };
        let here = |p: &Plot| p.life.m.is_some() && p.activity != Activity::Leaving;
        let (answer, deed) = match c.name.as_str() {
            "look" => (tools::Answer { text: g.look(i), error: false }, None),
            "build" => (g.build(i, &c.args["items"]), None),
            "remove" => (g.remove(i, &c.args["tiles"]), None),
            "dress" => g.dress(i, &c.args["wear"], &c.args["take_off"]),
            "name" => (g.name(i, &c.args["name"]), None),
            "harvest" => g.harvest(i, &c.args, t, here),
            other => (tools::Answer { text: format!("No tool called {other}."), error: true }, None),
        };
        let life = &mut w.plots[i].life;
        match (deed, &mut life.m) {
            (Some(Deed::Twirl), Some(m)) => m.dressed_at = Some(t),
            (Some(Deed::Eat(kind)), Some(m)) => m.ate = Some((t, kind)),
            (Some(Deed::Carry { to, kind }), _) => life.errands.push((to, kind)),
            _ => {}
        }
        w.dirty = true;
        answer
    }

    /// Start a tab's program. Slow (it looks for the conversation), so not on the window's thread.
    pub fn launch(backend: &Backend, tab: &str, resume: Option<&str>, cwd: Option<&Path>, size: Size, wake: impl Fn() + Send + 'static) -> Result<(Terminal, String), String> {
        let l = backend.start_session(tab, resume, cwd)?;
        let mut cmd = portable_pty::CommandBuilder::new(&l.program);
        cmd.args(&l.args);
        l.env_remove.iter().for_each(|k| cmd.env_remove(k));
        l.env.iter().for_each(|(k, v)| cmd.env(k, v));
        Ok((Terminal::spawn(size, cmd, &l.cwd, wake)?, l.session_id))
    }
}

fn reading(l: &Option<Limit>) -> Reading {
    l.as_ref().map(|l| (l.used, l.resets_at.map(|r| r as f64)))
}

/// A random id in the shape the saved garden has always used.
fn new_id(r: &mut Rng) -> String {
    let mut hex = |n: usize| (0..n).map(|_| char::from_digit((r.next() * 16.0) as u32, 16).unwrap_or('0')).collect::<String>();
    format!("{}-{}-4{}-a{}-{}", hex(8), hex(4), hex(3), hex(3), hex(12))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mochi_core::usage::Usage;
    use serde_json::json;

    const MS: f64 = 1.8e12;

    fn garden() -> (Sessions, String) {
        let mut s = Sessions::new(World::new(vec![], None, None, Usage::default(), 3), None, (7.8, 15.0));
        let id = s.open(None, Some("/c/skyline".into()), Size { cols: 80, rows: 24 }, MS);
        (s, id)
    }
    fn hook(tab: &str, event: &str, raw: Value) -> Message {
        let session = raw["session_id"].as_str().unwrap_or("s1").to_string();
        Message::ClaudeHook(Hook { tab: tab.into(), event: event.into(), session_id: Some(session), free: false, tokens: raw["tokens"].as_u64(), delta: 0, first: raw["first"] == true, model: None, title: None, agent_tokens: raw["agent_tokens"].as_u64(), raw })
    }
    fn plot(s: &Sessions, tab: &str) -> Plot {
        s.world.plots[s.plot(s.tab(tab).unwrap()).unwrap()].clone()
    }

    #[test]
    fn a_first_prompt_plants_the_session_and_a_finished_turn_waits_to_be_seen() {
        let (mut s, id) = garden();
        assert_eq!(plot(&s, &id).activity, Activity::Arriving);
        s.hear(hook(&id, "UserPromptSubmit", json!({"prompt": "  fix the\n login  redirect "})), 1.0, MS);
        let p = plot(&s, &id);
        assert_eq!((p.title.as_deref(), p.activity, p.x.is_some(), p.streak), (Some("fix the login redirect"), Activity::Working, true, Some(1)));
        s.hear(hook(&id, "Stop", json!({"last_assistant_message": "Done."})), 2.0, MS);
        assert_eq!((plot(&s, &id).bubble, &s.chimes[..]), (Some(Bubble::Done), &[Chime::Done][..]));
        s.focused = true;
        s.look();
        assert_eq!(plot(&s, &id).bubble, None);
        s.hear(hook(&id, "Stop", json!({"last_assistant_message": "Done."})), 3.0, MS);
        assert_eq!(plot(&s, &id).bubble, None, "you were looking");
    }

    #[test]
    fn a_question_a_permission_and_a_reply_that_asks_all_need_you() {
        let (mut s, id) = garden();
        s.hear(hook(&id, "PermissionRequest", json!({"tool_name": "Bash", "tool_input": {"command": "npm  run deploy"}})), 1.0, MS);
        assert_eq!(plot(&s, &id).bubble, Some(Bubble::Ask));
        assert_eq!(s.tabs[0].news.pending, Some(Pending::Permission { tool: "Bash".into(), detail: "npm run deploy".into() }));
        s.hear(hook(&id, "PostToolUse", json!({"tool_name": "Bash"})), 2.0, MS);
        assert_eq!((plot(&s, &id).bubble, &s.tabs[0].news.pending), (None, &None));
        s.hear(hook(&id, "PreToolUse", json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": [{"question": "Which?", "options": [{"label": "A"}, {"label": "B"}]}]}})), 3.0, MS);
        assert_eq!(s.tabs[0].news.pending, Some(Pending::Question { text: "Which?".into(), options: vec!["A".into(), "B".into()] }));
        s.hear(hook(&id, "Stop", json!({"last_assistant_message": "Built.\n\nShall I ship it?"})), 4.0, MS);
        assert_eq!(plot(&s, &id).bubble, Some(Bubble::Ask));
        s.hear(hook(&id, "UserPromptSubmit", json!({"prompt": "yes"})), 5.0, MS);
        s.hear(hook(&id, "Notification", json!({"notification_type": "idle_prompt", "message": "waiting for your input"})), 6.0, MS);
        assert_eq!(plot(&s, &id).bubble, None, "being idle is not a question");
    }

    #[test]
    fn a_subagents_tools_wake_its_helper_and_leave_its_parent_alone() {
        let (mut s, id) = garden();
        s.hear(hook(&id, "UserPromptSubmit", json!({"prompt": "go"})), 1.0, MS);
        s.hear(hook(&id, "PreToolUse", json!({"tool_name": "Agent", "tool_input": {"description": "find art"}})), 1.0, MS);
        s.hear(hook(&id, "SubagentStart", json!({"agent_id": "h1", "agent_type": "Explore"})), 1.0, MS);
        s.hear(hook(&id, "Stop", json!({"last_assistant_message": "It is on its way."})), 2.0, MS);
        s.hear(hook(&id, "PreToolUse", json!({"agent_id": "h1", "tool_name": "Read", "tool_input": {"file_path": "/a/b.png"}})), 3.0, MS);
        let p = plot(&s, &id);
        assert_eq!((p.activity, p.bubble), (Activity::Idle, Some(Bubble::Done)));
        assert_eq!((p.life.helpers[0].label.as_str(), p.life.helpers[0].doing.as_deref()), ("find art", Some("reading b.png")));
        s.hear(hook(&id, "UserPromptSubmit", json!({"prompt": "<task-notification><task-id>h1</task-id><status>failed</status></task-notification>"})), 4.0, MS);
        let p = plot(&s, &id);
        assert_eq!((p.life.done_helpers.len(), p.first_prompt.as_deref()), (1, Some("go")));
    }

    #[test]
    fn tokens_become_seeds_but_a_resumed_history_does_not() {
        let (mut s, id) = garden();
        s.hear(hook(&id, "UserPromptSubmit", json!({"prompt": "go", "tokens": 5000, "first": true})), 1.0, MS);
        assert_eq!((plot(&s, &id).tokens, plot(&s, &id).life.bank), (5000.0, 0.0));
        s.hear(Message::Tokens(Tokens { tab: id.clone(), tokens: 6200, delta: 1200, title: Some("Login".into()), model: Some("claude-opus-5-6".into()) }), 2.0, MS);
        let p = plot(&s, &id);
        assert_eq!((p.tokens, p.life.bank, p.title.as_deref()), (6200.0, 1200.0, Some("Login")));
        assert_eq!(s.world.week.as_ref().unwrap().tokens, 1200.0);
    }

    #[test]
    fn clearing_packs_the_old_conversation_away_and_resuming_brings_it_back() {
        let (mut s, id) = garden();
        s.hear(hook(&id, "UserPromptSubmit", json!({"prompt": "first"})), 1.0, MS);
        let first = plot(&s, &id);
        s.hear(hook(&id, "SessionStart", json!({"session_id": "s2", "source": "clear"})), 2.0, MS);
        let second = plot(&s, &id);
        assert!(second.id != first.id && second.title.is_none() && second.x.is_none());
        let old = &s.world.plots[s.world.find(&first.id).unwrap()];
        assert_eq!((old.activity, old.live), (Activity::Leaving, false));
        s.hear(hook(&id, "SessionStart", json!({"session_id": "s1", "source": "resume"})), 3.0, MS);
        assert_eq!((plot(&s, &id).id, plot(&s, &id).live), (first.id, true));
        assert!(s.world.find(&second.id).is_none(), "it never planted anything");
    }

    #[test]
    fn the_registry_speaks_for_a_tab_whose_hooks_are_quiet() {
        let (mut s, id) = garden();
        s.hear(Message::StatusSession(Shown { tab: id.clone(), session_id: "s1".into(), transcript: None }), 1.0, MS);
        let list = |status: &str| Message::Registry(vec![Running { session_id: "s1".into(), status: Some(status.into()), name: Some("nightly job".into()), name_source: Some("user".into()), job_id: None, parked_job_id: None }]);
        s.hear(list("busy"), 2.0, MS);
        assert_eq!((plot(&s, &id).activity, plot(&s, &id).title.as_deref()), (Activity::Working, Some("nightly job")));
        s.hear(hook(&id, "PreToolUse", json!({"tool_name": "Read"})), 3.0, MS + 1000.0);
        s.hear(list("idle"), 4.0, MS + 2000.0);
        assert_eq!(plot(&s, &id).activity, Activity::Working, "its own hooks know better");
        s.hear(list("idle"), 5.0, MS + 20_000.0);
        assert_eq!(plot(&s, &id).activity, Activity::Idle);
    }

    #[test]
    fn a_session_can_use_its_garden_and_a_closed_tab_is_told_so() {
        let (mut s, id) = garden();
        let call = |tab: &str, name: &str, args: Value| GardenCall { id: 1, tab: tab.into(), name: name.into(), args };
        let r = s.use_tool(&call(&id, "build", json!({"items": [{"piece": "path", "x": 3, "y": 1}]})), 1.0);
        assert!(!r.error, "{}", r.text);
        assert_eq!(plot(&s, &id).pieces.len(), 1);
        assert!(s.use_tool(&call("gone", "look", json!({})), 1.0).error);
        s.close(&id);
        assert!(s.tabs.is_empty() && s.active.is_none() && s.saved().open.is_empty());
    }
}
