//! What opens over the window: menus, cards and dialogs.

use rune::{El, KeyEvent, Tx};

use crate::app::App;

/// What's open right now.
#[derive(Default)]
pub struct Dialogs {}

/// Everything open, back to front.
pub fn view(_: &App, _w: f32, _h: f32) -> Vec<El> {
    vec![]
}

/// A key, while something is open: true when it was for that.
pub fn key(_: &mut App, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
