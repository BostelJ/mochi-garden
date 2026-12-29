//! Mochi Garden without a browser.
//!   MOCHI_DATA_DIR=<folder>  a scratch garden: always use it for tests
//!   MOCHI_STAGE=<garden.json> cargo run -- --snap out.png   draws that garden, with nothing running

mod app;
mod desktop;
mod dialogs;
mod mouse;
mod pane;
mod sessions;
mod term;
mod termview;
mod ui;

use app::App;
use mochi_core::plot::{Activity, Bubble, Saved};
use rune::{AppSpec, Chrome, Cx, El, KeyEvent, Tx, Waker};

/// A garden to look at: its open sessions as if they were running, with no program behind them.
fn staged() -> Option<App> {
    let saved = Saved::read(&std::fs::read_to_string(std::env::var_os("MOCHI_STAGE")?).ok()?).ok()?;
    let open = saved.open.clone();
    let mut a = App::staged(saved);
    for (i, id) in open.iter().enumerate() {
        a.open(Some(id), None);
        let p = a.s.world.find(id).map(|i| &mut a.s.world.plots[i]);
        if let Some(p) = p {
            (p.activity, p.bubble) = [(Activity::Working, None), (Activity::Idle, Some(Bubble::Ask)), (Activity::Idle, Some(Bubble::Done)), (Activity::Idle, None)][i % 4];
        }
    }
    a.prefs.terminal_only = std::env::var_os("MOCHI_TERMINAL_ONLY").is_some();
    if let Some(bytes) = std::env::var_os("MOCHI_REPLAY").and_then(|f| std::fs::read(f).ok()) {
        a.s.current().into_iter().for_each(|t| {
            t.term.resize(term::Size { cols: 100, rows: 40 }); // as it was recorded
            t.term.feed(&bytes);
        });
    }
    Some(a)
}

fn init() -> App {
    staged().unwrap_or_else(|| App::staged(Saved::default()))
}

fn setup(a: &mut App, waker: Waker) {
    if std::env::var_os("MOCHI_STAGE").is_some() {
        a.waker = Some(waker);
    } else {
        a.start(waker);
    }
    dialogs::begin(a);
}

fn window(setup: Option<fn(&mut App, Waker)>) -> rune::App<App> {
    let spec = AppSpec::<App> {
        min_size: Some((900.0, 560.0)),
        setup,
        poll: Some(|a: &mut App, now, tx: &mut Tx| a.poll(now, tx)),
        on_key: Some(|a: &mut App, ev: &KeyEvent, tx: &mut Tx| a.key(ev, tx)),
        ..AppSpec::new("Mochi Garden (Rust)", (1500.0, 900.0), init, |a: &App, cx: &mut Cx<App>| -> El { ui::view(a, cx) })
    };
    // the window's own buttons, in the middle of the first line
    let chrome = Chrome { traffic_lights: Some((14.0, (ui::LIGHTS - Chrome::TRAFFIC_LIGHT) / 2.0)), ..Chrome::DEFAULT };
    rune::App::new(spec)
        .chrome(chrome)
        .keep_running()
        .on_focus(|a, on, _| a.focus(on))
        .on_ime(|a, ev, tx| a.ime(ev, tx))
        .on_close_request(|a, tx| a.close_asked(tx))
        .on_quit_request_with_reason(|a, why, tx| a.quit_asked(why, tx))
        .on_quit(|a, _| a.save(false))
}

fn main() {
    let mut app = window(Some(setup));
    if !rune::is_headless() && std::env::var_os("MOCHI_STAGE").is_none() {
        if !desktop::first() {
            return;
        }
        app = desktop::attach(app.on_reopen(|a, _, _| a.reopened()));
    }
    app.run();
}
