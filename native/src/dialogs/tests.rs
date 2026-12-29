//! The dialogs' rules, and the dialogs themselves pressed and typed into with no window.

use chrono::{Local, TimeZone};
use mochi_backend::{Entry, Hook, Item};
use mochi_core::plot::{Activity, Bubble, Plot, Saved, Week};
use mochi_core::usage::Usage;
use mochi_core::words::Recent;
use rune::{Env, Mods, QuitReason, Runtime};
use serde_json::{Value, json};

use super::helper::{Said, lines_of};
use super::menu::Row;
use super::*;
use crate::sessions::Pending;
use crate::term::{Size, Terminal};

const MS: f64 = 1.8e12;

fn tell(s: &mut App, tab: &str, event: &str, raw: Value) {
    let h = Hook { tab: tab.into(), event: event.into(), raw, ..Hook::default() };
    s.s.hear(mochi_backend::Message::ClaudeHook(h), 1.0, MS);
}

/// Two sessions in a garden, the second one in front.
fn garden() -> App {
    let mut s = App::staged(Saved::default());
    for cwd in ["/c/skyline", "/c/unboxing"] {
        s.open(None, Some(cwd.into()));
        let tab = s.s.active.clone().unwrap();
        tell(&mut s, &tab, "UserPromptSubmit", json!({"prompt": "Fix the login"}));
        tell(&mut s, &tab, "Stop", json!({"last_assistant_message": "Done."}));
    }
    s
}

/// As a real run begins, with no backend behind it.
fn ready(s: &mut App, waker: rune::Waker) {
    s.waker = Some(waker);
    begin(s);
}
fn run(s: App) -> Runtime<App> {
    let mut rt = crate::window(Some(ready)).with_state(s).headless_runtime((1500.0, 900.0), Env::new(true, 1.0));
    wait(&mut rt, 30);
    // the mochis walk to their plots, and the view follows
    let place = |rt: &Runtime<App>| (0..rt.state.s.tabs.len()).map(|t| mochi_at(rt, t)).collect::<Vec<_>>();
    for _ in 0..60 {
        let was = place(&rt);
        wait(&mut rt, 15);
        if place(&rt) == was {
            break;
        }
    }
    rt
}
fn wait(rt: &mut Runtime<App>, frames: usize) {
    for _ in 0..frames {
        rt.frame(1.0 / 60.0);
    }
}
fn press(rt: &mut Runtime<App>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    wait(rt, 20);
}
fn click(rt: &mut Runtime<App>, x: f32, y: f32) {
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    wait(rt, 20);
}
fn click_on(rt: &mut Runtime<App>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key} on screen"));
    click(rt, x, y);
}
fn shows(rt: &Runtime<App>, words: &str) -> bool {
    rt.elements().iter().any(|e| !e.exiting && e.text.as_deref().is_some_and(|t| t.contains(words)))
}
fn mochi_at(rt: &Runtime<App>, tab: usize) -> (f32, f32) {
    let w = &rt.state.s.world;
    let m = w.plots[rt.state.s.plot(tab).unwrap()].life.m.as_ref().unwrap();
    (((m.x + 6.0 - w.cam.x) * w.cam.zoom) as f32, ((m.y + 5.0 - w.cam.y) * w.cam.zoom) as f32)
}
/// A program that writes down the keys it gets, in place of claude.
fn listener() -> Terminal {
    let mut cmd = portable_pty::CommandBuilder::new("/bin/sh");
    cmd.args(["-c", "stty raw -echo; printf ready; exec cat -v"]);
    Terminal::spawn(Size { cols: 80, rows: 24 }, cmd, std::path::Path::new("/"), || {}).unwrap()
}
fn screen(rt: &Runtime<App>, tab: usize) -> String {
    rt.state.s.tabs[tab].term.runs().iter().fold(String::new(), |line, r| format!("{line:w$}{}", r.text, w = r.col)).trim_end().into()
}
fn heard(rt: &mut Runtime<App>, tab: usize, want: &str) {
    for _ in 0..200 {
        wait(rt, 1);
        if screen(rt, tab) == want {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(screen(rt, tab), want, "what the program heard");
}

// What can be pressed ---------------------------------------------------------------------------

#[test]
fn whatever_can_be_pressed_turns_the_pointer_into_a_hand() {
    let mut rt = run(garden());
    let over = |rt: &mut Runtime<App>, (x, y): (f32, f32)| { rt.pointer_move(x, y); wait(rt, 2); rt.cursor() };
    let at = rt.find("new-panel").unwrap();
    assert_eq!(over(&mut rt, at), rune::Cursor::Pointer);
    // in the garden it's a hand over a mochi and its plot, not over the grass around them
    let at = mochi_at(&rt, 0);
    assert_eq!(over(&mut rt, at), rune::Cursor::Pointer);
    assert_eq!(over(&mut rt, (3.0, 890.0)), rune::Cursor::Default);
    let mut path = garden();
    path.prefs.terminal_only = true;
    let mut rt = run(path);
    let row = format!("node-{}", rt.state.s.tabs[0].id);
    for key in ["new-path", &row] {
        let at = rt.find(key).unwrap();
        assert_eq!(over(&mut rt, at), rune::Cursor::Pointer, "{key}");
    }
    assert_eq!(over(&mut rt, (700.0, 300.0)), rune::Cursor::Text);
}

#[test]
fn the_windows_own_buttons_have_their_corner_to_themselves() {
    let mut s = garden();
    s.prefs.terminal_only = true;
    let mut rt = run(s);
    // the last one ends 74 points in; in full screen they're gone
    for (lights, y) in [(74.0, crate::ui::LIGHTS / 2.0), (0.0, 22.0)] {
        rt.set_titlebar_inset(lights);
        wait(&mut rt, 5);
        let under: Vec<_> = rt.elements().iter().filter_map(|e| Some((e.text.clone()?, e.rect))).filter(|(_, r)| r[0] < lights && r[1] < crate::ui::LIGHTS).collect();
        assert!(under.is_empty(), "{under:?}");
        assert!((rt.find("new-path").unwrap().1 - y).abs() < 2.0);
        assert!(shows(&rt, "mochi garden"));
    }
}

// The menu ------------------------------------------------------------------------------------

fn folder(path: &str, at: f64) -> Recent {
    Recent { path: path.into(), at }
}

#[test]
fn the_menu_offers_a_new_session_a_folder_and_the_seven_latest() {
    let heard: Vec<Recent> = (0..9).map(|i| folder(&format!("/c/game-{i}"), 100.0 - i as f64)).collect();
    let rows = menu::rows(&heard, &[folder("/c/picked", 500.0), folder("/c/game-3/", 400.0)]);
    assert_eq!((rows.len(), &rows[..2]), (9, &[Row::New, Row::Open][..]));
    let paths: Vec<&str> = rows.iter().filter_map(|r| if let Row::Recent(r) = r { Some(r.path.as_str()) } else { None }).collect();
    assert_eq!(paths[..4], ["/c/picked", "/c/game-3", "/c/game-0", "/c/game-1"]);
    assert_eq!(menu::rows(&[], &[]).len(), 2);
}

#[test]
fn the_menus_keys_go_round() {
    for (at, key, shift, want) in [(0, Key::Down, false, Some(1)), (3, Key::Down, false, Some(0)), (0, Key::Up, false, Some(3)), (3, Key::Tab, false, Some(0)), (0, Key::Tab, true, Some(3)), (2, Key::Home, false, Some(0)), (1, Key::End, false, Some(3)), (1, Key::Left, false, None)] {
        assert_eq!(menu::step(at, 4, &key, shift), want, "{key:?} from {at}");
    }
}

#[test]
fn a_folder_from_the_menu_starts_a_session_there() {
    let mut s = garden();
    s.prefs.picked = vec![folder("/c/orchard", 5.0), folder("/c/lantern", 4.0)];
    let mut rt = run(s);
    click_on(&mut rt, "new-panel");
    assert!(shows(&rt, "open folder…") && shows(&rt, "lantern"));
    // its own button closes it again, and so does a click anywhere else
    click_on(&mut rt, "new-panel");
    assert!(rt.state.dialogs.menu.is_none());
    click_on(&mut rt, "new-panel");
    click(&mut rt, 1300.0, 700.0);
    assert!(rt.state.dialogs.menu.is_none() && rt.state.s.tabs.len() == 2);
    rt.key(KeyEvent { key: Key::Command('t'), mods: Mods { cmd: true, logo: true, ..Mods::default() } });
    wait(&mut rt, 20);
    press(&mut rt, Key::End);
    press(&mut rt, Key::Enter);
    let last = rt.state.s.plot(2).unwrap();
    assert_eq!((rt.state.dialogs.menu.is_none(), rt.state.s.world.plots[last].cwd.as_deref()), (true, Some("/c/lantern")));
}

#[test]
fn a_picked_folder_is_remembered() {
    let mut s = garden();
    menu::start_in(&mut s, "/c/new-game".into());
    menu::start_in(&mut s, "/c/other".into());
    menu::start_in(&mut s, "/c/new-game".into());
    let mut paths: Vec<&str> = s.prefs.picked.iter().map(|r| r.path.as_str()).collect();
    paths.sort();
    assert_eq!((paths, s.s.tabs.len()), (vec!["/c/new-game", "/c/other"], 5));
}

// Cards ---------------------------------------------------------------------------------------

#[test]
fn a_card_asks_what_the_session_does() {
    let mut p = Plot { live: true, ..Plot::default() };
    let may = Pending::Permission { tool: "Bash".into(), detail: "npm run deploy".into() };
    assert_eq!(card::ask(&p, Some(&may)), card::Ask::Allow { tool: "Bash", detail: "npm run deploy" });
    let many = Pending::Question { text: "Which?".into(), options: (0..9).map(|i| i.to_string()).collect() };
    assert!(matches!(card::ask(&p, Some(&many)), card::Ask::Choose { options, .. } if options.len() == 6));
    assert_eq!(card::ask(&p, None), card::Ask::Reply("reply:"));
    p.activity = Activity::Working;
    assert_eq!(card::ask(&p, None), card::Ask::Reply("working… (your reply will queue)"));
    p.bubble = Some(Bubble::Done);
    assert_eq!(card::ask(&p, None), card::Ask::Reply("done. reply to keep it going:"));
    p.live = false;
    assert_eq!(card::ask(&p, None), card::Ask::Asleep);
    assert_eq!((card::pick(0), card::pick(2)), ("\r".into(), "\x1b[B\x1b[B\r".into()));
}

#[test]
fn a_mochis_card_answers_for_its_session() {
    let mut s = garden();
    s.s.tabs[0].term = listener();
    let tab = s.s.tabs[0].id.clone();
    tell(&mut s, &tab, "PreToolUse", json!({"tool_name": "AskUserQuestion", "tool_input": {"questions": [{"question": "Which one?", "options": [{"label": "red"}, {"label": "blue"}]}]}}));
    let mut rt = run(s);
    heard(&mut rt, 0, "ready");
    let (x, y) = mochi_at(&rt, 0);
    click(&mut rt, x, y);
    assert_eq!(rt.state.s.active.as_ref(), Some(&tab));
    assert!(shows(&rt, "Which one?"));
    click_on(&mut rt, "answer-blue");
    heard(&mut rt, 0, "ready^[[B^M");
    assert!(rt.state.dialogs.card.is_none() && rt.state.s.tabs[0].news.pending.is_none());

    tell(&mut rt.state, &tab, "PermissionRequest", json!({"tool_name": "Bash", "tool_input": {"command": "npm run deploy"}}));
    let (x, y) = mochi_at(&rt, 0);
    click(&mut rt, x, y);
    assert!(shows(&rt, "wants to use Bash") && shows(&rt, "npm run deploy"));
    click_on(&mut rt, "answer-deny");
    heard(&mut rt, 0, "ready^[[B^M^[");
}

#[test]
fn a_reply_is_typed_then_sent_a_beat_later() {
    let mut s = garden();
    s.s.tabs[1].term = listener();
    let mut rt = run(s);
    heard(&mut rt, 1, "ready");
    let (x, y) = mochi_at(&rt, 1);
    click(&mut rt, x, y);
    "ship it".chars().for_each(|ch| rt.key(KeyEvent { key: Key::Text(ch.to_string()), mods: Mods::default() }));
    wait(&mut rt, 2);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    wait(&mut rt, 2);
    assert!(rt.state.dialogs.card.is_none() && rt.state.dialogs.enters.len() == 1, "the Enter waits");
    heard(&mut rt, 1, "readyship it^M");
    // and the keyboard is the terminal's again
    press(&mut rt, Key::Text("y".into()));
    heard(&mut rt, 1, "readyship it^My");
}

#[test]
fn a_card_closes_on_esc_and_on_a_click_elsewhere() {
    let mut rt = run(garden());
    for close in [|rt: &mut Runtime<App>| press(rt, Key::Escape), |rt: &mut Runtime<App>| click(rt, 1300.0, 700.0)] {
        let (x, y) = mochi_at(&rt, 1);
        click(&mut rt, x, y);
        assert!(rt.state.dialogs.card.is_some());
        click_on(&mut rt, "card-reply");
        assert!(rt.state.dialogs.card.is_some(), "a click inside keeps it");
        close(&mut rt);
        assert!(rt.state.dialogs.card.is_none() && !rt.has_focus());
    }
}

// Names ---------------------------------------------------------------------------------------

#[test]
fn a_name_is_tidied_and_an_empty_one_is_automatic() {
    assert_eq!(rename::tidy("  Gift   sizes "), Some("Gift sizes".into()));
    assert_eq!(rename::tidy("   "), None);
    assert_eq!(rename::tidy(&"x".repeat(60)).unwrap().len(), 40);
}

#[test]
fn a_right_click_on_the_path_names_a_session() {
    let mut s = garden();
    s.prefs.terminal_only = true;
    let row = format!("node-{}", s.s.tabs[0].id);
    let mut rt = run(s);
    let named = |rt: &Runtime<App>| rt.state.s.world.plots[rt.state.s.plot(0).unwrap()].custom_title.clone();
    let rename = |rt: &mut Runtime<App>, typed: Option<&str>, end: Key| {
        let (x, y) = rt.find(&row).unwrap();
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        wait(rt, 20);
        match typed {
            // the old name is selected, so typing replaces it
            Some(t) => t.chars().for_each(|ch| rt.key(KeyEvent { key: Key::Text(ch.to_string()), mods: Mods::default() })),
            None => rt.key(KeyEvent { key: Key::Backspace, mods: Mods::default() }),
        }
        wait(rt, 5);
        press(rt, end);
    };
    rename(&mut rt, Some("Login"), Key::Enter);
    assert_eq!(named(&rt).as_deref(), Some("Login"));
    rename(&mut rt, Some("Other"), Key::Escape);
    assert_eq!(named(&rt).as_deref(), Some("Login"));
    rename(&mut rt, None, Key::Enter);
    assert_eq!((named(&rt), rt.state.dialogs.rename.is_none(), rt.has_focus()), (None, true, false));
}

// A helper's conversation ---------------------------------------------------------------------

fn from(user: bool, items: Vec<Item>) -> Entry {
    Entry { user, items }
}
fn result(text: &str, lines: usize, error: bool) -> Item {
    Item::Result { text: text.into(), lines, error }
}
fn conversation() -> Vec<Entry> {
    vec![
        from(true, vec![Item::Text("Find which chart library the app uses.".into())]),
        from(true, vec![Item::Text("<system-reminder>not for showing</system-reminder>".into())]),
        from(false, vec![Item::Text("Looking at package.json.".into()), Item::Tool { name: "Read".into(), input: Some(json!({"file_path": "/app/package.json"})) }]),
        from(true, vec![result("{\n  \"name\": \"app\",\n  \"deps\": 1\n}", 40, false)]),
        from(false, vec![Item::Tool { name: "mcp__garden__build".into(), input: Some(json!({})) }]),
        from(true, vec![result("no coins", 1, true)]),
    ]
}

#[test]
fn a_helpers_conversation_reads_as_lines() {
    let lines = lines_of(&conversation(), None);
    assert_eq!(lines.iter().map(|l| l.0).collect::<Vec<_>>(), [Said::Prompt, Said::Say, Said::Tool, Said::Result, Said::Tool, Said::Error]);
    assert_eq!((lines[2].1.as_str(), lines[4].1.as_str()), ("Read(/app/package.json)", "garden: build()"));
    assert_eq!(lines[3].1, "{\n  \"name\": \"app\",\n  \"deps\": 1\n… +37 lines");
    assert_eq!(lines_of(&[from(false, vec![Item::Tool { name: "Write".into(), input: None }]), from(true, vec![result("", 0, false)])], None), [(Said::Tool, "Write()".into()), (Said::Result, "(nothing)".into())]);
}

#[test]
fn its_report_reads_as_a_report_without_the_receipt() {
    let (report, receipt) = (from(false, vec![Item::Report("Chart.js 4.".into())]), from(true, vec![result("{\"success\":true}", 1, false)]));
    assert_eq!(lines_of(&[report, receipt.clone()], Some(Said::Say)), [(Said::Report, "Chart.js 4.".into())]);
    assert_eq!(lines_of(&[receipt], Some(Said::Report)), vec![], "even when it's read later");
}

#[test]
fn a_long_brief_is_cut_to_its_first_lines() {
    let brief = from(true, vec![Item::Text((0..30).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n"))]);
    assert!(lines_of(std::slice::from_ref(&brief), None)[0].1.ends_with("line 7\n… +22 lines"));
    assert!(lines_of(&[brief], Some(Said::Say))[0].1.ends_with("line 29"), "only the brief");
}

#[test]
fn a_helper_takes_the_terminals_place_until_esc_or_another_session() {
    let mut s = garden();
    s.prefs.terminal_only = true;
    let mut rt = run(s);
    let tab = rt.state.s.tabs[0].id.clone();
    tell(&mut rt.state, &tab, "PreToolUse", json!({"tool_name": "Agent", "tool_input": {"description": "find the library"}}));
    tell(&mut rt.state, &tab, "SubagentStart", json!({"agent_id": "h1", "agent_type": "Explore"}));
    rt.invalidate();
    wait(&mut rt, 5);
    click_on(&mut rt, "helper-h1");
    assert_eq!(rt.state.s.active.as_ref(), Some(&tab));
    assert!(shows(&rt, "reading its conversation…") && shows(&rt, "a helper of Fix the login · read-only"));
    let log = mochi_backend::AgentLog { entries: conversation(), next: 900 };
    rt.state.dialogs.log.tell("h1", 0, log.clone());
    rt.state.dialogs.log.tell("h1", 0, log); // a second answer to the same question
    wait(&mut rt, 20);
    assert!(shows(&rt, "Looking at package.json."));
    assert_eq!(rt.elements().iter().filter(|e| e.text.as_deref() == Some("Looking at package.json.")).count(), 1);
    press(&mut rt, Key::Text("x".into()));
    assert!(rt.state.dialogs.helper.is_some(), "typing does nothing here");
    press(&mut rt, Key::Escape);
    assert!(rt.state.dialogs.helper.is_none());
    click_on(&mut rt, "helper-h1");
    let other = format!("node-{}", rt.state.s.tabs[1].id);
    click_on(&mut rt, &other);
    assert!(rt.state.dialogs.helper.is_none());
}

/// The real backend, on a home folder of its own: what its threads read arrives here.
#[test]
fn folders_and_a_live_conversation_are_read_from_disk() {
    use std::io::Write;
    let root = std::env::temp_dir().join(format!("mochi-dialogs-{}", std::process::id()));
    let (home, here) = (root.join("home"), env!("CARGO_MANIFEST_DIR"));
    let agents = home.join(".claude/projects/-c-skyline/s1/subagents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(home.join(".claude/history.jsonl"), json!({"display": "a", "timestamp": 1000, "project": here}).to_string() + "\n").unwrap();
    let places = mochi_backend::Places { data: root.join("data"), home, shell: None, claude: Some("/usr/bin/true".into()) };
    let mut s = App::staged(Saved::default());
    s.s.open(None, None, Size { cols: 80, rows: 24 }, MS);
    s.s.world.plots[0].session_id = Some("s1".into());
    s.backend = Some(std::sync::Arc::new(mochi_backend::Backend::start_in(places, |_| {}).unwrap()));
    s.waker = Some(std::sync::Arc::new(|| {}));
    let until = |s: &mut App, done: &dyn Fn(&App) -> bool| {
        for i in 0..300 {
            menu::poll(s);
            helper::poll(s, i as f64, &mut Tx::default());
            if done(s) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("it never arrived");
    };
    menu::toggle(&mut s, None, &mut Tx::default());
    until(&mut s, &|s| s.dialogs.menu.as_ref().unwrap().rows.last() == Some(&Row::Recent(folder(here, 1000.0))));

    let tab = s.s.tabs[0].id.clone();
    helper::open(&mut s, &tab, "h1", "find art", &mut Tx::default());
    until(&mut s, &|s| s.dialogs.helper.as_ref().unwrap().missing);
    let mut file = std::fs::File::create(agents.join("agent-h1.jsonl")).unwrap();
    for (said, words) in [("user", "Find the art."), ("assistant", "Looking.")] {
        writeln!(file, "{}", json!({"type": said, "message": {"content": [{"type": "text", "text": words}]}})).unwrap();
        until(&mut s, &|s| s.dialogs.helper.as_ref().unwrap().lines.last().is_some_and(|l| l.1 == words));
    }
    assert_eq!(s.dialogs.helper.as_ref().unwrap().lines.len(), 2);
    drop(s);
    let _ = std::fs::remove_dir_all(&root);
}

// What's new ----------------------------------------------------------------------------------

#[test]
fn versions_compare_by_number() {
    assert!(news::version("0.1.10") > news::version("0.1.9") && news::version("1.0") > news::version("0.9.9"));
    let since = |seen, now| news::changes_since(seen, now).iter().map(|c| c.version).collect::<Vec<_>>();
    assert_eq!(since("0.1.10", "0.1.12"), ["0.1.12"]);
    assert_eq!(since("0.1.8", "0.1.12"), ["0.1.12", "0.1.9"]);
    assert_eq!(since("0.1.12", "0.1.12"), [""; 0]);
}

#[test]
fn whats_new_shows_once_after_an_update_and_never_on_a_first_run() {
    let mut first = run(garden());
    let now = env!("CARGO_PKG_VERSION");
    assert!(first.state.dialogs.news.is_none());
    assert_eq!(first.state.prefs.seen_version.as_deref(), Some(now));
    news::after_update(&mut first.state);
    assert!(first.state.dialogs.news.is_none());

    let mut s = garden();
    s.prefs.seen_version = Some("0.1.12".into());
    let mut rt = run(s);
    assert!(shows(&rt, "your garden grew") || shows(&rt, "YOUR GARDEN GREW"));
    assert!(shows(&rt, "start a session right where you work") && shows(&rt, "a calmer, prettier sidebar"));
    press(&mut rt, Key::Enter);
    assert!(rt.state.dialogs.news.is_none());
    assert_eq!(rt.state.prefs.seen_version.as_deref(), Some(now));
}

// Leaving -------------------------------------------------------------------------------------

#[test]
fn leaving_asks_only_with_sessions_open() {
    use modal::leaving_line;
    assert_eq!((leaving_line(1, 0), leaving_line(3, 2)), ("1 session open.".into(), "3 sessions open, 2 still working.".into()));
    let mut rt = run(garden());
    rt.request_close();
    wait(&mut rt, 20);
    assert!(shows(&rt, "2 sessions open."));
    press(&mut rt, Key::Escape);
    assert!(rt.state.dialogs.modal.is_none() && rt.take_shell_request().is_none());
    // Cmd+Q asks as well, but not a shutdown
    assert_eq!(rt.request_quit(QuitReason::User), rune::QuitResponse::Defer);
    wait(&mut rt, 20);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    wait(&mut rt, 1);
    assert!(rt.take_shell_request().is_some(), "Enter closes the window and keeps the app in the tray");
    assert_eq!(rt.request_quit(QuitReason::SessionEnd), rune::QuitResponse::Quit);

    let mut empty = App::staged(Saved::default());
    assert!(may_leave(&mut empty, &mut Tx::default()));
}

// The harvest ---------------------------------------------------------------------------------

#[test]
fn a_week_is_named_after_its_limit_or_its_monday() {
    let at = Local.with_ymd_and_hms(2026, 12, 31, 15, 0, 0).unwrap(); // a Thursday
    let monday = Local.with_ymd_and_hms(2026, 12, 28, 0, 0, 0).unwrap().with_timezone(&chrono::Utc);
    let mut u = Usage::default();
    assert_eq!(harvest::week_key(&u, at), format!("c{}", monday.format("%Y-%m-%d")));
    let now = at.timestamp() as f64;
    u.report(None, Some((40.0, Some(now + 7000.0))), "a", now, 0.0);
    assert_eq!(harvest::week_key(&u, at), format!("r{:.0}", ((now + 7000.0) / 3600.0).round()));
}

#[test]
fn a_new_week_starts_a_new_tally() {
    let tally = |key: &str, tokens: f64| Some(Week { key: key.into(), tokens, ..Week::default() });
    let mut w = tally("c2026-12-21", 5000.0);
    assert_eq!(harvest::turn(&mut w, "c2026-12-21".into()), None);
    assert_eq!(harvest::turn(&mut w, "r499800".into()), None, "the limit's numbers arrived: the same week");
    assert_eq!(w, tally("r499800", 5000.0));
    assert_eq!(harvest::turn(&mut w, "r499968".into()), tally("r499800", 5000.0));
    assert_eq!(w, tally("r499968", 0.0));
    assert_eq!(harvest::turn(&mut w, "r500136".into()), None, "nothing grew");
    let mut none = None;
    assert_eq!(harvest::turn(&mut none, "c2026-12-21".into()), None);
    assert_eq!(none, tally("c2026-12-21", 0.0));
}

#[test]
fn the_harvest_names_its_hardest_worker() {
    let plots = [Plot { id: "a".into(), flavour: "matcha".into(), title: Some("Login".into()), ..Plot::default() }, Plot { id: "b".into(), name: Some("Pip".into()), flavour: "soda".into(), ..Plot::default() }];
    let w = Week { key: "c1".into(), tokens: 12_000.0, ripe: 1, per: [("a".into(), 2000.0), ("b".into(), 10_000.0)].into(), sessions: vec!["a".into(), "b".into()] };
    let h = harvest::told(&w, &plots);
    assert_eq!(h.lines, ["12k tokens grown", "2 sessions tended", "1 crop ripened"]);
    assert_eq!(h.best, Some(("soda".into(), "hardest worker: Pip (10k tokens)".into())));
    assert_eq!(harvest::told(&Week::default(), &plots).best, None);
}

#[test]
fn the_week_turning_over_throws_a_party() {
    let mut s = garden();
    s.s.world.week = Some(Week { key: "c2020-01-06".into(), tokens: 4000.0, ..Week::default() });
    let mut rt = run(s);
    wait(&mut rt, 60 * 6);
    assert!(shows(&rt, "the week's harvest") && shows(&rt, "4.0k tokens grown"));
    let w = &rt.state.s.world;
    assert!(w.party_at.is_some() && w.party_at == w.usage.spring_at);
    click_on(&mut rt, "answer-lovely");
    assert!(rt.state.dialogs.modal.is_none());
}

// Pictures ------------------------------------------------------------------------------------

/// Every dialog over the staged garden, to look at:
///   MOCHI_STAGE=<garden.json> MOCHI_PICTURES=<folder> cargo test pictures -- --ignored
#[test]
#[ignore = "draws pictures to look at"]
fn pictures() {
    let dir = std::path::PathBuf::from(std::env::var_os("MOCHI_PICTURES").expect("MOCHI_PICTURES"));
    let scene = |name: &str, path: bool, script: Value, set: &dyn Fn(&mut App)| {
        let mut s = crate::init();
        s.prefs.terminal_only = path;
        set(&mut s);
        let steps = dir.join("steps.json");
        std::fs::write(&steps, script.to_string()).unwrap();
        let out = dir.join(format!("{name}.png"));
        let args = ["--script", steps.to_str().unwrap(), "--snap", out.to_str().unwrap(), "--at", "3", "--size", "1500x900", "--scale", "2"];
        crate::window(Some(ready)).with_state(s).args(args.map(String::from)).try_run().unwrap();
    };
    let tab = |s: &App, i: usize| s.s.tabs[i].id.clone();
    let now = crate::app::wall_ms();
    let folders = |s: &mut App| s.prefs.picked = ["skyline", "unboxing", "orchard", "lantern", "pebble", "a-very-long-project-name-indeed", "kite", "harbor"].iter().enumerate().map(|(i, n)| folder(&format!("/Users/you/code/{n}"), now - 4e6 * (i * i) as f64)).collect();
    let mark = json!([{"t": 0.5, "type": "tap", "key": "new-path"}, {"t": 0.8, "type": "key", "name": "Down"}, {"t": 0.9, "type": "key", "name": "Down"}]);
    scene("menu-path", true, mark, &folders);
    scene("menu-garden", false, json!([{"t": 0.5, "type": "tap", "key": "new-panel"}]), &folders);
    scene("menu-empty", false, json!([{"t": 0.5, "type": "key", "name": "t", "cmd": true}]), &|s| {
        folders(s);
        s.s.tabs.clear();
        s.s.active = None;
    });
    let card = |s: &mut App, i: usize| {
        let plot = s.s.tabs[i].plot.clone();
        s.s.select(&tab(s, i));
        s.dialogs.card = Some(card::Card::over(&plot));
    };
    scene("card-allow", false, json!([]), &|s| {
        s.s.tabs[1].news.pending = Some(Pending::Permission { tool: "Bash".into(), detail: "npm run deploy -- --place production --notes \"A menu on [+]\"".into() });
        card(s, 1);
    });
    scene("card-choose", false, json!([]), &|s| {
        s.s.tabs[1].news.pending = Some(Pending::Question { text: "Which crate should open first?".into(), options: ["The snow one", "The gold one", "Let players pick"].map(String::from).to_vec() });
        card(s, 1);
    });
    scene("card-reply", false, json!([{"t": 0.5, "type": "tap", "key": "card-reply"}, {"t": 0.8, "type": "type", "text": "looks good, ship it"}]), &|s| card(s, 0));
    scene("rename", true, json!([{"t": 0.5, "type": "secondary-click", "x": 130, "y": 95}]), &|_| {});
    let helpers = |s: &mut App| {
        let t = tab(s, 0);
        s.s.select(&t);
        s.s.world.update(0.0, 0.0, now); // its mochi has to be there to send them out
        for (id, what) in [("h1", "Find the chart library"), ("h2", "Check the crate odds")] {
            tell(s, &t, "PreToolUse", json!({"tool_name": "Agent", "tool_input": {"description": what}}));
            tell(s, &t, "SubagentStart", json!({"agent_id": id}));
        }
        tell(s, &t, "SubagentStop", json!({"agent_id": "h2"}));
        s.dialogs.helper = Some(helper::Helper::of(&t, "h1", "Find the chart library"));
        let mut entries = conversation();
        entries.extend([from(false, vec![Item::Report("It uses Chart.js 4.\n\n- loaded in app/charts.ts\n- one bundle, no plugins".into())])]);
        s.dialogs.log.tell("h1", 0, mochi_backend::AgentLog { entries, next: 900 });
    };
    scene("helper", true, json!([]), &helpers);
    scene("news", false, json!([]), &|s| s.prefs.seen_version = Some("0.1.13".into()));
    scene("news-many", false, json!([]), &|s| s.prefs.seen_version = Some("0.1.9".into()));
    scene("news-end", false, json!([{"t": 1.0, "type": "wheel", "key": "news", "dy": -4000}]), &|s| s.prefs.seen_version = Some("0.1.9".into()));
    scene("leaving", false, json!([{"t": 0.5, "close_request": true}]), &|_| {});
    scene("harvest", false, json!([]), &|s| {
        let mut week = s.s.world.week.clone().unwrap();
        week.per.retain(|id, _| s.s.world.find(id).is_some());
        harvest::show(s, &week, 2.0);
    });
}
