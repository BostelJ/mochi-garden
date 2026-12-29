//! Naming a session: right-click it on the garden path, and the box sits where its name was.

use mochi_core::plot::Plot;
use rune::tok::TextStyle;
use rune::{El, Key, KeyEvent, PointerEvent, TextEdit, Tx, el, text_input};

use super::outside;
use crate::app::App;
use crate::ui::{FONT, c, mix};

const LONGEST: usize = 40;

pub struct Rename {
    plot: String,
    name: TextEdit,
}

pub fn open(s: &mut App, plot: &str, tx: &mut Tx) {
    let Some(p) = s.s.world.find(plot).map(|i| &s.s.world.plots[i]) else { return };
    let mut name = TextEdit::new(App::name(p).chars().take(LONGEST).collect::<String>());
    name.set_selection(0, name.text.len());
    s.dialogs.rename = Some(Rename { plot: plot.into(), name });
    tx.focus_when_shown("rename", false);
}

/// Your own name for a session; an empty one goes back to the automatic one.
pub fn tidy(name: &str) -> Option<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST).collect();
    Some(name.trim().to_string()).filter(|n| !n.is_empty())
}

/// Done with the box: `keep` what it says, or leave the name as it was.
pub fn finish(s: &mut App, keep: bool) {
    let Some(r) = s.dialogs.rename.take() else { return };
    if let Some(p) = s.s.world.find(&r.plot).filter(|_| keep) {
        s.s.world.plots[p].custom_title = tidy(&r.name.text);
        s.s.world.dirty = true;
    }
}

fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !matches!(ev.key, Key::Enter | Key::Escape) {
        return false;
    }
    finish(s, ev.key == Key::Enter);
    tx.blur();
    true
}

/// The box, in the place of the session's name while it's being named. `fl`: its mochi's colour.
pub fn field(s: &App, p: &Plot, fl: u32) -> Option<El> {
    let r = s.dialogs.rename.as_ref().filter(|r| r.plot == p.id)?;
    let style = TextStyle { family: FONT, line_height: 17.0, ..TextStyle::new(13.0, 400.0) };
    let field = text_input(&r.name, style).key("rename").label("name").single_line().max_len(LONGEST).w_full().color(c(0xfff6ea)).caret(c(fl), c(mix(0x14110f, fl, 0.38)))
        .placeholder("name (empty: automatic)", c(0x6f665c))
        .on_edit_opt(|s: &mut App| s.dialogs.rename.as_mut().map(|r| &mut r.name)).on_input_key(key)
        .on_focus_change(|s: &mut App, on, _| if !on { finish(s, true) });
    // just as much room as the name took, so nothing under it moves
    Some(el().h(19.0).ml(-6.0).mr(-6.0).mt(-1.0).mb(-1.75).px(6.0).py(1.0).radius(6.0).fill(c(0x14110f)).border(1.0, c(mix(0x5a4f44, fl, 0.55))).outline(2.0, 0.0, c(fl).alpha(0.18)).child(field)
        .on_any_press(|s: &mut App, _, e: PointerEvent, tx: &mut Tx| if outside(&e) {
            finish(s, true);
            tx.blur();
        }))
}
