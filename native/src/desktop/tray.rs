//! The tray icon: a click on it brings the window forward. The app lives on in it while the
//! window is hidden.

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TraySpec};

use crate::app::{App, IDENTIFIER};

pub const NAME: &str = "Mochi Garden";

pub fn put_up(app: AppHandle<App>) -> Option<Tray> {
    // on a Mac a template, which macOS tints for a light or dark menu bar (tools/icon.mjs draws both)
    let icon = if cfg!(target_os = "macos") {
        TrayIcon::from_png(include_bytes!("../../../src-tauri/icons/tray-mac.png")).map(|i| i.template(true).point_size(21.0, 18.0))
    } else {
        TrayIcon::from_png(include_bytes!("../../../src-tauri/icons/32x32.png"))
    };
    let tray = icon.and_then(|i| Tray::new(TraySpec::new(IDENTIFIER, NAME, i).tooltip(NAME), move |e| match e {
        TrayEvent::Activate { token: Some(t) } => app.activate(t),
        TrayEvent::Activate { token: None } => app.open(),
        _ => {}
    }));
    tray.map_err(|e| eprintln!("mochi garden: no tray icon: {e}")).ok()
}
