//! After an update, one card saying what's new since the version you last opened: a little parade of
//! mochis over the grass, then each big change with its picture, then the small ones. A first run
//! shows nothing: there's no "before" to compare with.
//!
//! Add a new version's entry to CHANGES before releasing it (RELEASING.md); keep each line short.

use mochi_core::sprites::{FLAVOURS, Pose, mochi};
use rune::tok::TextStyle;
use rune::{El, Image, ImageCache, ScrollSpec, Spring, Tx, col, el, row, text};

use super::{answer, behind, drop_in, para, spaced};
use crate::app::App;
use crate::sessions::Chime;
use crate::ui::{FONT, State, art, bold, c, grass, light, say};

/// The width of the card, and of the pictures beside its words.
const WIDE: f32 = 620.0;
const SHOT: f32 = 230.0;
/// How many versions fit in one card.
const MOST: usize = 3;
/// The parade's hop, one height after another, each for this long (s).
const HOP: [f32; 8] = [0.0, -3.0, -3.0, -4.0, -4.0, -1.0, 0.0, 0.0];
const BEAT: f64 = 0.08;

pub struct News {
    changes: Vec<&'static Change>,
    /// each feature's picture, decoded on a thread and drawn once it's ready
    pictures: Vec<(&'static str, Image)>,
    beat: i64,
}

pub struct Change {
    pub version: &'static str,
    headline: &'static str,
    features: &'static [Feature],
    small: &'static [(&'static str, &'static str)],
}

struct Feature {
    title: &'static str,
    text: &'static str,
    shot: Option<Shot>,
    /// the lights and what they mean, live
    lights: bool,
    /// a name before, and after
    renamed: Option<(&'static str, &'static str)>,
}

/// A picture: its file and its size in pixels.
struct Shot(&'static [u8], f32, f32);

const PLAIN: Feature = Feature { title: "", text: "", shot: None, lights: false, renamed: None };

/// What changed in each version, newest first.
static CHANGES: &[Change] = &[
    Change {
        version: "0.1.15",
        headline: "your typing is on fire",
        features: &[Feature {
            title: "Letters that burn",
            text: "Each letter you type in the terminal strikes the page white-hot, throws sparks and cools through orange. The faster you type, the wider it glows. Enter sends the line up in embers. [ typing ] turns it off.",
            ..PLAIN
        }],
        small: &[("Typewriter sounds", "with [ sound: all ], keys clack and Enter runs the carriage back")],
    },
    Change {
        version: "0.1.14",
        headline: "start a session right where you work",
        features: &[Feature {
            title: "A menu on [+]",
            text: "The [+] buttons and Cmd+T now ask where to start: a plain new session, any folder you choose, or one of the folders you worked in lately, newest first. Arrow keys and Enter pick one.",
            shot: Some(Shot(include_bytes!("../../../ui/art/news/0.1.14-newmenu.png"), 600.0, 419.0)),
            ..PLAIN
        }],
        small: &[],
    },
    Change {
        version: "0.1.13",
        headline: "a calmer, prettier sidebar",
        features: &[
            Feature {
                title: "A fresh sidebar",
                text: "Sessions hang from curling vines, the one you have open sits on a soft tile in its mochi's colour, and a working session's leaf rustles. A folded project shows one small light per session.",
                shot: Some(Shot(include_bytes!("../../../ui/art/news/0.1.13-sidebar.png"), 600.0, 975.0)),
                ..PLAIN
            },
            Feature { title: "Model and effort", text: "Under each session, quietly: the model it runs on and its effort level as five little bars.", ..PLAIN },
        ],
        small: &[],
    },
    // 0.1.10's changes too (0.1.11 was never published): they came out before this card existed
    Change {
        version: "0.1.12",
        headline: "see how every session is doing at a glance",
        features: &[
            Feature {
                title: "A light for each session",
                text: "Green while it (or its helpers) work, a shaking orange ! when it needs you, a gold ! when it finished and you haven't looked yet, red when it is all done. A reply that ends by asking you something counts as needing you.",
                shot: Some(Shot(include_bytes!("../../../ui/art/news/0.1.10-lights.png"), 567.0, 835.0)),
                lights: true,
                ..PLAIN
            },
            Feature {
                title: "Short names, or your own",
                text: "Long titles are boiled down to a few words. Right-click any session to name it yourself.",
                shot: Some(Shot(include_bytes!("../../../ui/art/news/0.1.10-rename.png"), 567.0, 236.0)),
                renamed: Some(("Steal a city gift scaling experiment", "Gift size tuning")),
                ..PLAIN
            },
        ],
        small: &[
            ("What's new", "a card like this one after each update"),
            ("Links", "a plain click opens a link in your browser; a drag still selects"),
            ("Updates", "wait while a session's helpers are still out"),
        ],
    },
    Change {
        version: "0.1.9",
        headline: "usage that holds still, and a calendar of your days",
        features: &[],
        small: &[
            ("Usage bars", "hold still with several sessions open"),
            ("Fable's bar", "Fable's weekly allowance under the week"),
            ("Reset ready", "a mark while you're holding an unused limit reset"),
            ("Calendar", "a square a day under the grass, greener the more you used"),
        ],
    },
];

/// "1.2.3" as numbers, to compare.
pub fn version(v: &str) -> [u32; 3] {
    let mut parts = v.split('.').map(|p| p.parse().unwrap_or(0));
    std::array::from_fn(|_| parts.next().unwrap_or(0))
}

/// The entries newer than `seen`, up to and including `now`, newest first.
pub fn changes_since(seen: &str, now: &str) -> Vec<&'static Change> {
    CHANGES.iter().filter(|c| version(c.version) > version(seen) && version(c.version) <= version(now)).collect()
}

/// Show what's new since the version that last ran, once. MOCHI_WHATSNEW=<version> shows the changes
/// since that one, for a look, and remembers nothing.
pub fn after_update(s: &mut App) {
    let now = env!("CARGO_PKG_VERSION");
    let forced = mochi_backend::dev_env().whatsnew;
    let seen = forced.clone().or_else(|| s.prefs.seen_version.clone());
    if forced.is_none() && seen.as_deref() != Some(now) {
        s.change(|p| p.seen_version = Some(now.into()));
    }
    if let Some(seen) = seen {
        show(s, &seen, now);
    }
}

pub fn show(s: &mut App, seen: &str, now: &str) {
    let changes: Vec<_> = changes_since(seen, now).into_iter().take(MOST).collect();
    let Some(wake) = s.waker.clone().filter(|_| !changes.is_empty()) else { return };
    let cache = ImageCache::new(wake);
    let pictures = changes.iter().flat_map(|c| c.features).filter_map(|f| Some((f.title, cache.load(f.shot.as_ref()?.0)))).collect();
    s.dialogs.news = Some(News { changes, pictures, beat: 0 });
    s.s.chimes.push(Chime::Harvest);
}

/// The parade hops on.
pub fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let Some(n) = &mut s.dialogs.news else { return false };
    let beat = (now / BEAT) as i64;
    tx.wake_at((beat + 1) as f64 * BEAT);
    std::mem::replace(&mut n.beat, beat) != beat
}

pub fn view(s: &App, w: f32, h: f32) -> Option<El> {
    let n = s.dialogs.news.as_ref()?;
    let mut body = col().w_full().px(21.0).pt(16.0).pb(4.0).shrink().min_h(0.0).scroll(ScrollSpec::default());
    for ch in &n.changes {
        if n.changes.len() > 1 {
            body = body.child(spaced(format!("v{}", ch.version), 11.0, 400.0, 0x8a7f72, 1.1).mt(14.0).mb(2.0));
        }
        body = body.child(bold(ch.headline, 15.0, 0xfff6ea).mb(14.0)).children(ch.features.iter().map(|f| feature(n, f)));
        if !ch.small.is_empty() {
            body = body.child(col().gap(6.0).mt(4.0).mb(10.0).children(ch.small.iter().map(|(what, how)| {
                row().pl(2.0).child(say("• ", 12.0, 0x8fc78f)).child(bold(format!("{what} "), 12.0, 0xfff6ea)).child(el().grow(1.0).min_w(0.0).child(para(*how, 12.0, 400.0, 0xb8ada0, 15.0)))
            })));
        }
    }
    let close = |s: &mut App, _: &mut Tx| s.dialogs.news = None;
    let card = col().key("news").role("dialog").label("what's new").w(WIDE).max_h(h * 0.86).radius(14.0).clip_rounded(14.0).fill(c(0x171513)).border(1.0, c(0x3a332c)).shadow(18.0, 60.0, c(0).alpha(0.67)).modal(true, |s: &mut App| s.dialogs.news = None)
        .transition(drop_in(14.0, 0.96, Spring::new(0.38, 0.3)))
        .child(banner(n.beat)).child(body)
        .child(row().w_full().justify_end().px(20.0).pt(10.0).pb(16.0).child(answer("lovely", 13.0, true, close)));
    Some(behind(w, h).key("news-back").backdrop_blur(2.0).child(card))
}

/// The banner: every flavour hopping over the grass, and the version.
fn banner(beat: i64) -> El {
    let parade = FLAVOURS.iter().enumerate().map(|(i, f)| {
        let hop = HOP[(beat + i as i64).rem_euclid(HOP.len() as i64) as usize];
        art(&format!("parade:{}", f.name), || (*mochi(f.name, Pose::Idle)).clone(), 3.0).offset(0.0, hop)
    });
    let big = TextStyle { family: FONT, tracking: 1.0, ..TextStyle::new(26.0, 700.0) };
    el().size(WIDE, 118.0).clip_x().clip_y().linear_gradient(std::f32::consts::PI, [(0.0, c(0x2b3d5c)), (0.55, c(0x5c6f8f)), (1.0, c(0xd9a57a))])
        .child(col().absolute(0.0, 14.0).w(WIDE).items_center()
            .child(spaced("YOUR GARDEN GREW", 11.0, 400.0, 0xfff6ea, 2.0).opacity(0.8))
            .child(text(concat!("v", env!("CARGO_PKG_VERSION"))).font(big).color(c(0xfff6ea)).text_shadow(0.0, 2.0, 0.0, c(0).alpha(0.33))))
        .child(row().absolute(0.0, 118.0 - 14.0 - 33.0).w(WIDE).justify_center().gap(14.0).children(parade))
        .child(grass(WIDE).h(22.0).absolute(0.0, 96.0))
}

fn feature(n: &News, f: &Feature) -> El {
    let mut words = col().grow(1.0).min_w(0.0).child(bold(f.title, 13.0, 0xf0be5a).mb(5.0)).child(para(f.text, 12.0, 400.0, 0xb8ada0, 18.0));
    if let Some((before, after)) = f.renamed {
        words = words.child(row().flex_wrap().items_center().gap(6.0).mt(10.0)
            .child(say(before, 12.0, 0x7d7266).strike(0, before.len(), None))
            .child(say("→", 12.0, 0x8fc78f))
            .child(el().px(7.0).py(2.0).radius(6.0).fill(c(0x2b3a26)).border(1.0, c(0x4a6a38)).child(bold(after, 12.0, 0xfff6ea))));
    }
    if f.lights {
        words = words.child(col().gap(2.0).mt(10.0).children([(State::Working, "working"), (State::Asking, "needs you"), (State::Done, "finished, you haven't looked yet"), (State::Idle, "all done")].map(|(st, what)| {
            row().gap(8.0).py(2.0).items_center().child(el().w(15.0).center().child(light(st))).child(say(what, 12.0, 0xcfc6ba))
        })));
    }
    let mut e = row().w_full().gap(16.0).items_center().padding(13.0).mb(12.0).radius(10.0).fill(c(0x1f1b18)).border(1.0, c(0x2e2924)).child(words);
    if let Some((Shot(_, w, h), (_, picture))) = f.shot.as_ref().zip(n.pictures.iter().find(|p| p.0 == f.title)) {
        e = e.child(el().size(SHOT, SHOT * h / w).radius(8.0).fill(c(0x171513)).shadow(6.0, 18.0, c(0).alpha(0.53)).child(el().w_full().h_full().radius(8.0).pixels(picture.pixels())).child(el().absolute(0.0, 0.0).w_full().h_full().radius(8.0).border(1.0, c(0x3a332c))).label(f.title));
    }
    e
}
