//! The app outside its window: sounds, the tray icon, and the mochis that peek up over the Dock.

use mochi_core::{life, typefx};

use crate::sessions::Chime;

#[derive(Default)]
pub struct Desktop {}

impl Desktop {
    /// What there was to hear since the last frame.
    pub fn play(&mut self, _garden: &[life::Sound], _chimes: &[Chime], _typing: &[typefx::Sound]) {}
}
