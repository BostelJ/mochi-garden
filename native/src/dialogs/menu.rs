//! The [+] menu: where a new session starts. A plain one (in the home folder), a folder picked from
//! the system's own dialog, or one of the folders worked in lately: every folder a Claude Code
//! prompt was sent from, newest first, plus the ones picked here.

use std::sync::mpsc::{Receiver, Sender, channel};

use mochi_core::raster::Raster;
use mochi_core::sprites::{OUTLINE, Pose, flavour, mochi};
use mochi_core::words::{Recent, ago, merge_recent, parent_path, project_name, short_path};
use rune::{Align, Cx, El, FileDialogOptions, Key, KeyEvent, PointerEvent, Side, Spring, Tx, col, el, row};

use super::{drop_in, outside, say, spaced, stitches};
use crate::app::{App, wall_ms};
use crate::ui::{art, bold, c, pot};

/// How many recent folders the menu shows, and how many picked ones are remembered.
const RECENT_MAX: usize = 7;
const PICKED_MAX: usize = 20;

pub struct Menu {
    pub rows: Vec<Row>,
    at: usize,
    /// the [+] it hangs from
    pub button: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    New,
    Open,
    Recent(Recent),
}

/// What Claude Code's history last said, so the menu opens with its rows in place.
pub struct Folders {
    heard: Vec<Recent>,
    news: (Sender<Vec<Recent>>, Receiver<Vec<Recent>>),
}

impl Default for Folders {
    fn default() -> Folders {
        Folders { heard: vec![], news: channel() }
    }
}

pub fn rows(heard: &[Recent], picked: &[Recent]) -> Vec<Row> {
    let recent = merge_recent(&[heard, picked]).into_iter().take(RECENT_MAX).map(Row::Recent);
    [Row::New, Row::Open].into_iter().chain(recent).collect()
}

/// Where a key moves the mark among `n` rows; None for a key that doesn't move it.
pub fn step(at: usize, n: usize, key: &Key, shift: bool) -> Option<usize> {
    Some(match key {
        Key::Tab if shift => (at + n - 1) % n,
        Key::Down | Key::Tab => (at + 1) % n,
        Key::Up => (at + n - 1) % n,
        Key::Home => 0,
        Key::End => n - 1,
        _ => return None,
    })
}

/// Read the history again, on a thread: it's a big file.
pub fn refresh(s: &App) {
    let (Some(b), Some(wake)) = (s.backend.clone(), s.waker.clone()) else { return };
    let to = s.dialogs.folders.news.0.clone();
    std::thread::spawn(move || {
        let _ = to.send(b.recent_projects().into_iter().map(|r| Recent { path: r.path, at: r.at as f64 }).collect());
        wake();
    });
}

pub fn poll(s: &mut App) -> bool {
    let Some(heard) = s.dialogs.folders.news.1.try_iter().last().filter(|l| *l != s.dialogs.folders.heard) else { return false };
    if let Some(m) = &mut s.dialogs.menu {
        m.rows = rows(&heard, &s.prefs.picked);
        m.at = m.at.min(m.rows.len() - 1);
    }
    s.dialogs.folders.heard = heard;
    true
}

pub fn toggle(s: &mut App, button: Option<&'static str>, tx: &mut Tx) {
    if s.dialogs.menu.take().is_some() {
        return;
    }
    super::rename::finish(s, true);
    s.dialogs.card = None;
    tx.blur();
    // from the keyboard: the [+] that is on screen
    let button = button.unwrap_or(if s.prefs.terminal_only { "new-path" } else if s.s.tabs.is_empty() { "new-empty" } else { "new-panel" });
    s.dialogs.menu = Some(Menu { rows: rows(&s.dialogs.folders.heard, &s.prefs.picked), at: 0, button });
    // what it opens with is the last answer; the folders may have moved on since
    refresh(s);
}

fn choose(s: &mut App, i: usize, tx: &mut Tx) {
    match s.dialogs.menu.take().and_then(|m| m.rows.into_iter().nth(i)) {
        Some(Row::New) => s.open(None, None),
        Some(Row::Recent(r)) => s.open(None, Some(r.path)),
        Some(Row::Open) => tx.open_folder(FileDialogOptions { title: "Start a session in a folder".into(), ..Default::default() }, |s: &mut App, picked, _| {
            if let Ok(Some(dir)) = picked {
                start_in(s, dir.to_string_lossy().into_owned());
            }
        }),
        None => {}
    }
}

/// A folder nobody has sent a prompt from yet is in nobody's history, so it's remembered here.
pub fn start_in(s: &mut App, path: String) {
    let picked = merge_recent(&[&[Recent { path: path.clone(), at: wall_ms() }], &s.prefs.picked]);
    s.change(|p| p.picked = picked.into_iter().take(PICKED_MAX).collect());
    s.open(None, Some(path));
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(m) = &mut s.dialogs.menu else { return false };
    if ev.mods.cmd || ev.mods.ctrl {
        // one of the app's own: Cmd+T closes the menu itself
        if !ev.is_command('t') {
            s.dialogs.menu = None;
        }
        return false;
    }
    if let Some(at) = step(m.at, m.rows.len(), &ev.key, ev.mods.shift) {
        m.at = at;
    } else if ev.key == Key::Escape {
        s.dialogs.menu = None;
    } else if ev.key == Key::Enter {
        let at = m.at;
        choose(s, at, tx);
    }
    true
}

pub fn view(s: &App, cx: &mut Cx<App>) -> Option<El> {
    let m = s.dialogs.menu.as_ref()?;
    let on = cx.window_layout(m.button);
    let now = wall_ms();
    let mut list = col();
    for (i, r) in m.rows.iter().enumerate() {
        if i == 2 {
            list = list.child(row().ml(8.0).mr(9.0).mt(7.0).mb(3.0).gap(8.0).items_center().child(spaced("RECENT", 10.0, 400.0, 0x8a7f72, 0.8)).child(stitches()));
        }
        list = list.child(line(r, i, i == m.at, now));
    }
    let hint = |t: &str| say(t, 10.0, 0x7d7266);
    let foot = col().mt(6.0).child(el().h(1.0).fill(c(0x2b2621))).child(row().px(9.0).pt(7.0).pb(3.0).gap(14.0).child(hint("↑↓ choose")).child(hint("enter open")).child(hint("esc close")));
    let menu = col().key("new-menu").role("menu").w(316.0).padding(7.0).radius(12.0).fill(c(0x1b1815)).border(1.0, c(0x3a332c)).shadow(16.0, 44.0, c(0).alpha(0.8))
        .transition(drop_in(-4.0, 1.0, Spring::new(0.13, 0.0)))
        .child(list).child(foot)
        .on_any_press(move |s: &mut App, _, e: PointerEvent, _| {
            // the [+] itself closes the menu with its own click
            let button = on.is_some_and(|[x, y, w, h]| e.window_x >= x && e.window_y >= y && e.window_x <= x + w && e.window_y <= y + h);
            if outside(&e) && !button {
                s.dialogs.menu = None;
            }
        });
    // centred under a button wider than a [+]
    let align = if on.is_some_and(|b| b[2] > 120.0) { Align::Center } else { Align::Start };
    Some(menu.anchored(m.button, Side::Bottom, align, 6.0).anchored_margin(8.0))
}

fn line(r: &Row, i: usize, on: bool, now: f64) -> El {
    let (icon, name, place, age) = match r {
        Row::New => (art("menu-new", || (*mochi("terracotta", Pose::Idle)).clone(), 2.0), "new session".into(), "in ~".into(), String::new()),
        Row::Open => (folder(), "open folder…".into(), String::new(), String::new()),
        Row::Recent(f) => {
            let name = project_name(&f.path);
            (pot(&name), name, parent_path(&f.path), if f.at > 0.0 { ago(now - f.at) } else { String::new() })
        }
    };
    let recent = matches!(r, Row::Recent(_));
    let ink = if on { 0xfff6ea } else if recent { 0xe9dfd2 } else { 0xcfc6ba };
    let words = row().grow(1.0).min_w(0.0).gap(8.0).items_baseline()
        .child((if recent { bold(name, 13.0, ink) } else { say(name, 13.0, ink) }).truncate())
        // the parent folder gives way first
        .child(el().shrink_by(100.0).min_w(0.0).child(say(place, 11.0, 0x6f665c).truncate()));
    let mut e = row().key(format!("menu-{i}")).role("menuitem").min_h(32.0).pl(8.0).pr(10.0).py(5.0).gap(9.0).items_center().radius(8.0)
        .child(el().w(26.0).center().child(icon)).child(words).child(say(age, 11.0, if on { 0x9b8f81 } else { 0x7d7266 }))
        .on_pointer_move_local(move |s: &mut App, _, tx: &mut Tx| match &mut s.dialogs.menu {
            Some(m) if m.at != i => m.at = i,
            _ => tx.live_only(),
        })
        .on_press(move |s: &mut App, tx: &mut Tx| choose(s, i, tx));
    if on {
        e = e.gradient(c(0x27221e), c(0x231f1b)).border(1.0, c(0x39322b));
    }
    if let Row::Recent(f) = r { e.help(short_path(&f.path)) } else { e }
}

const FOLDER: &[&str] = &[".oooo......", "oddddo.....", "odddddoooo.", "oFFFFFFFFFo", "oFFFFFFFFFo", "oFFFFFFFFFo", "oFFFFFFFFso", "oFsssssssso", ".ooooooooo."];

fn folder() -> El {
    let mango = flavour("mango");
    art("folder", || Raster::grid(FOLDER, |ch| match ch {
        'o' => Some(OUTLINE),
        'F' => Some(mango.body),
        'd' | 's' => Some(mango.shade),
        _ => None,
    }), 2.0)
}
