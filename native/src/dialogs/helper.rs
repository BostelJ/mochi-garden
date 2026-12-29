//! A helper's conversation. Clicking a subagent on the garden path shows what it's been doing,
//! read-only, in the terminal's place: its brief, what it said, the tools it used and what came
//! back, following along live from its transcript.

use std::sync::mpsc::{Receiver, Sender, channel};

use mochi_backend::{AgentLog, Entry, Item};
use mochi_core::life::Out;
use mochi_core::plot::Plot;
use mochi_core::sprites::mini;
use mochi_core::words::describe_tool;
use rune::{El, Key, KeyEvent, MaintainVisibleContentPosition, ScrollSpec, Tx, col, el, memo};

use super::{para, spaced};
use crate::app::App;
use crate::term::{BG, FG};
use crate::ui::{DIM, art, button, c, say};

/// Its transcript is read again this often (s).
const EVERY: f64 = 0.7;
/// This close to the end (points) still counts as being there.
const NEAR_END: f32 = 40.0;
/// How far an arrow key scrolls.
const STEP: f64 = 40.0;
/// Lines of the brief, and of what a tool gave back, before they're cut.
const BRIEF: usize = 8;
const OUTPUT: usize = 3;

pub struct Helper {
    tab: String,
    pub id: String,
    label: String,
    pub lines: Vec<(Said, String)>,
    /// where to read on from
    next: u64,
    /// not written down yet
    pub missing: bool,
    asking: bool,
    ask_at: f64,
}

/// What a thread read: for which helper, from where, and what there was.
type Read = (String, u64, Option<AgentLog>);
pub struct Log(Sender<Read>, Receiver<Read>);

impl Default for Log {
    fn default() -> Log {
        let (tell, hear) = channel();
        Log(tell, hear)
    }
}

#[cfg(test)]
impl Log {
    /// As if a thread had read it.
    pub fn tell(&self, id: &str, from: u64, log: AgentLog) {
        self.0.send((id.into(), from, Some(log))).unwrap();
    }
}

/// A line of the conversation.
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub enum Said {
    Prompt,
    Say,
    Tool,
    Result,
    Error,
    Report,
}

/// `text`'s first lines and how many more there were, of `total`.
fn first_lines(lines: &[&str], total: usize) -> String {
    let more = total.saturating_sub(lines.len());
    lines.join("\n") + &if more > 0 { format!("\n… +{more} lines") } else { String::new() }
}

/// A transcript's messages as lines to show. `before`: the last line already shown; with none, a
/// plain user message is the helper's brief.
pub fn lines_of(entries: &[Entry], before: Option<Said>) -> Vec<(Said, String)> {
    let mut out: Vec<(Said, String)> = Vec::new();
    for e in entries {
        for item in &e.items {
            let last = out.last().map(|l| l.0).or(before);
            out.push(match item {
                Item::Text(t) if t.trim().is_empty() || e.user && t.starts_with('<') => continue,
                Item::Text(t) => (if e.user { Said::Prompt } else { Said::Say }, t.trim().into()),
                Item::Tool { name, input } => {
                    let what: String = input.as_ref().map(describe_tool).unwrap_or_default().chars().take(120).collect();
                    let name = name.strip_prefix("mcp__").and_then(|n| n.split_once("__")).map_or(name.clone(), |(server, tool)| format!("{server}: {tool}"));
                    (Said::Tool, format!("{name}({what})"))
                }
                // the receipt for a report it handed back
                Item::Result { .. } if last == Some(Said::Report) => continue,
                Item::Result { text, lines, error } => {
                    let shown: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).take(OUTPUT).collect();
                    (if *error { Said::Error } else { Said::Result }, if shown.is_empty() { "(nothing)".into() } else { first_lines(&shown, *lines) })
                }
                Item::Report(t) => (Said::Report, if t.trim().is_empty() { "(handed back)" } else { t.trim() }.into()),
            });
        }
    }
    // its brief can run long: the first few lines are enough to say what it was sent to do
    if let (None, Some((Said::Prompt, brief))) = (before, out.first_mut()) {
        let lines: Vec<&str> = brief.lines().collect();
        if lines.len() > BRIEF {
            *brief = first_lines(&lines[..BRIEF], lines.len());
        }
    }
    out
}

impl Helper {
    pub fn of(tab: &str, id: &str, label: &str) -> Helper {
        Helper { tab: tab.into(), id: id.into(), label: label.into(), lines: vec![], next: 0, missing: false, asking: false, ask_at: 0.0 }
    }
}

pub fn open(s: &mut App, tab: &str, id: &str, label: &str, tx: &mut Tx) {
    s.select(tab);
    s.dialogs.helper = Some(Helper::of(tab, id, label));
    tx.request_poll();
}

pub fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let Some(h) = &mut s.dialogs.helper else { return false };
    if s.s.active.as_ref() != Some(&h.tab) {
        s.dialogs.helper = None; // another session came to the front
        return true;
    }
    let mut changed = false;
    for (id, from, log) in s.dialogs.log.1.try_iter() {
        if (&id, from) != (&h.id, h.next) {
            continue; // asked for before this one was opened
        }
        h.asking = false;
        match log {
            Some(log) => {
                h.lines.extend(lines_of(&log.entries, h.lines.last().map(|l| l.0)));
                changed |= h.next != log.next;
                h.next = log.next;
            }
            None => changed |= !std::mem::replace(&mut h.missing, true),
        }
    }
    let (Some(b), Some(wake)) = (s.backend.clone(), s.waker.clone()) else { return changed };
    if h.asking {
        return changed;
    }
    if now < h.ask_at {
        tx.wake_at(h.ask_at);
        return changed;
    }
    let session = s.s.tab(&h.tab).and_then(|t| s.s.plot(t)).and_then(|i| s.s.world.plots[i].session_id.clone());
    let Some(session) = session else { return changed };
    (h.asking, h.ask_at) = (true, now + EVERY);
    let (id, from, to) = (h.id.clone(), h.next, s.dialogs.log.0.clone());
    std::thread::spawn(move || {
        let log = b.agent_log(&session, &id, from);
        let _ = to.send((id, from, log));
        wake();
    });
    changed
}

fn scroller(h: &Helper) -> String {
    format!("log-{}", h.id)
}

/// Esc goes back and the usual keys scroll; the app's own shortcuts still work.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(h) = &s.dialogs.helper else { return false };
    let at = scroller(h);
    match ev.key {
        _ if ev.mods.cmd || ev.mods.ctrl => return false,
        Key::Escape => s.dialogs.helper = None,
        Key::PageUp => tx.scroll_page(at, -1),
        Key::PageDown => tx.scroll_page(at, 1),
        Key::Up => tx.scroll_by_f64(at, None, Some(-STEP)),
        Key::Down => tx.scroll_by_f64(at, None, Some(STEP)),
        Key::Home => tx.scroll_to(at, 0.0, 0.0),
        Key::End => tx.scroll_to_bottom(at),
        _ => {}
    }
    true
}

/// The conversation, in the terminal's place while it's open.
pub fn view(s: &App, w: f32, h: f32) -> Option<El> {
    let v = s.dialogs.helper.as_ref()?;
    let page = col().key(scroller(v)).size(w, h).pl(14.0).pr(16.0).pt(12.0).pb(28.0).fill(c(BG)).scroll(ScrollSpec { stick_bottom: true })
        .maintain_visible_content_position(MaintainVisibleContentPosition::follow_bottom(NEAR_END));
    Some(if v.lines.is_empty() {
        page.child(el().pl(18.0).child(say(if v.missing { "its conversation hasn't been written down yet…" } else { "reading its conversation…" }, 13.0, DIM)))
    } else {
        // built once for each stretch that arrives, not on every frame
        page.children(v.lines.iter().enumerate().map(|(i, l)| memo(format!("{}-{i}", v.id), (l, w as u32), || line(l.0, &l.1))))
    })
}

fn line(said: Said, words: &str) -> El {
    let text = |hex: u32, weight: f32| para(words, 13.0, weight, hex, 19.0);
    let mark = |ch: &str, x: f32, hex: u32| el().absolute(x, 0.0).child(para(ch, 13.0, 400.0, hex, 19.0));
    let e = match said {
        Said::Prompt => el().fill(c(0x262626)).pl(22.0).pr(8.0).py(4.0).child(text(0xe8e8e8, 400.0)).child(mark(">", 8.0, 0x8a8a8a).absolute(8.0, 4.0)),
        Said::Say => el().pl(18.0).child(text(FG, 400.0)).child(mark("⏺", 2.0, 0xe8e8e8)),
        Said::Tool => return el().w_full().pl(18.0).child(text(0xe8e8e8, 700.0)).child(mark("⏺", 2.0, 0x8fc78f)),
        Said::Result => el().pl(36.0).child(text(0x9a9a9a, 400.0)).child(mark("⎿", 18.0, 0x9a9a9a)),
        Said::Error => el().pl(36.0).child(text(0xe08a8a, 400.0)).child(mark("⎿", 18.0, 0xe08a8a)),
        Said::Report => col().ml(4.0).fill(c(0x1a1f19)).pl(16.0).pr(10.0).py(6.0).gap(4.0).border_sides([0.0, 0.0, 0.0, 2.0], c(0x8fc78f)).child(spaced("report", 11.0, 400.0, 0x8fc78f, 0.66)).child(text(0xe3ecdf, 400.0)),
    };
    e.mb(10.0)
}

/// The bar above it: whose helper, how it's doing, and the way back.
pub fn bar(h: &Helper, p: &Plot, bar: El) -> El {
    let out = p.life.helpers.iter().find(|x| x.id == h.id && x.state != Out::Returning);
    let (word, hex) = match out {
        Some(x) => (x.doing.clone().unwrap_or_else(|| "working".into()), 0xa8d8a8),
        None => ("done".into(), 0xf0be5a),
    };
    bar.child(el().w(26.0).center().child(art(&format!("mini:{}", p.flavour), || (*mini(&p.flavour)).clone(), 2.0)))
        .child(col().grow(1.0).min_w(0.0).child(say(h.label.clone(), 13.0, 0xfff6ea).truncate()).child(say(format!("a helper of {} · read-only", p.name.clone().unwrap_or_else(|| App::name(p))), 11.0, 0x8a7f72).truncate()))
        .child(button("[ back ]", true, "Back to the session (Esc)", |s| s.dialogs.helper = None).key("helper-back"))
        .child(el().max_w(320.0).child(say(word, 12.0, hex).truncate()))
}
