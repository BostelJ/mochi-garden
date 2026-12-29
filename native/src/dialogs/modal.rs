//! The small dialogs in the app's own plain style: a question before leaving, and the week's harvest.

use mochi_core::plot::Activity;
use mochi_core::sprites::{Pose, mochi};
use rune::{El, Key, KeyEvent, Tx, col, el, row};

use super::{answer, behind, para, spaced};
use crate::app::App;
use crate::dialogs::harvest::Harvest;
use crate::term::FG;
use crate::ui::{art, c, plot_of};

pub enum Modal {
    /// close the window, or quit, with sessions open?
    Leaving,
    Harvest(Harvest),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    Tray,
    Quit,
    Cancel,
    Lovely,
}

impl Modal {
    /// Its buttons: Enter presses the first, Esc the last.
    fn choices(&self) -> &'static [(Choice, &'static str)] {
        match self {
            Modal::Leaving => &[(Choice::Tray, "keep running in tray"), (Choice::Quit, "quit"), (Choice::Cancel, "cancel")],
            Modal::Harvest(_) => &[(Choice::Lovely, "lovely")],
        }
    }
}

/// How many sessions are open, and how many of those are still working.
pub fn open_sessions(s: &App) -> (usize, usize) {
    let live = || s.s.tabs.iter().filter_map(|t| plot_of(s, t)).filter(|p| p.live);
    (live().count(), live().filter(|p| p.activity == Activity::Working).count())
}

pub fn leaving_line(open: usize, working: usize) -> String {
    format!("{open} session{} open{}.", if open == 1 { "" } else { "s" }, if working > 0 { format!(", {working} still working") } else { String::new() })
}

fn choose(s: &mut App, choice: Choice, tx: &mut Tx) {
    s.dialogs.modal = None;
    match choice {
        Choice::Quit => tx.quit(),
        Choice::Tray => {
            tx.cancel_quit();
            // the app keeps running without its window
            tx.close_window();
        }
        Choice::Cancel => tx.cancel_quit(),
        Choice::Lovely => {}
    }
}

/// Enter's answer is the first button, Esc's (`no`) the last.
fn press(s: &mut App, no: bool, tx: &mut Tx) {
    let choices = s.dialogs.modal.as_ref().map_or(&[][..], Modal::choices);
    if let Some((choice, _)) = if no { choices.last() } else { choices.first() } {
        choose(s, *choice, tx);
    }
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if matches!(ev.key, Key::Enter | Key::Escape) {
        press(s, ev.key == Key::Escape, tx);
    }
    true
}

pub fn view(s: &App, w: f32, h: f32) -> Option<El> {
    let m = s.dialogs.modal.as_ref()?;
    let line = |t: String| para(t, 13.0, 400.0, 0xb8b8b8, 19.0).mb(6.0);
    let (title, lines) = match m {
        Modal::Leaving => {
            let (open, working) = open_sessions(s);
            ("close mochi garden?", vec![line(leaving_line(open, working)), line("Keeping the garden in the tray lets your sessions carry on. Quitting ends them, and they come back the next time you open the garden.".into())])
        }
        Modal::Harvest(week) => {
            let mut lines: Vec<El> = week.lines.iter().cloned().map(line).collect();
            if let Some((flavour, words)) = &week.best {
                lines.push(row().gap(6.0).items_center().mb(6.0).child(el().w(26.0).child(art(&format!("best:{flavour}"), || (*mochi(flavour, Pose::Idle)).clone(), 2.0)))
                    .child(para(words, 13.0, 400.0, 0xb8b8b8, 19.0).w(420.0 - 38.0 - 32.0)));
            }
            ("the week's harvest", lines)
        }
    };
    let choices = m.choices().iter().enumerate().map(|(i, (choice, label))| {
        let choice = *choice;
        answer(label, 13.0, i == 0, move |s, tx| choose(s, choice, tx))
    });
    let card = col().key("modal").role("dialog").label(title).w(420.0).px(19.0).py(17.0).fill(c(0x141414)).border(1.0, c(0x3a3a3a)).modal_tx(false, |s: &mut App, tx| press(s, true, tx))
        .child(spaced(title, 13.0, 700.0, FG, 0.52).mb(10.0)).children(lines)
        .child(row().w_full().justify_end().gap(10.0).mt(14.0).children(choices));
    Some(behind(w, h).key("modal-back").child(card))
}
