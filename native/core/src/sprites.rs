//! The mochis and the little things around them, from hand-made pixel grids.
//! Letters: '.' empty, 'o' outline, 'b' body, 's' body shade, 'w' white, 'e' eye, 'p' blush.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::raster::{Ink, Raster, rgb};

pub const OUTLINE: Ink = rgb(0x3a2218);
const WHITE: Ink = rgb(0xffffff);

#[derive(Debug, PartialEq)]
pub struct Flavour {
    pub name: &'static str,
    pub body: Ink,
    pub shade: Ink,
    pub blush: Ink,
}

/// Every flavour, in the order they are handed out.
pub const FLAVOURS: [Flavour; 8] = [
    Flavour { name: "terracotta", body: rgb(0xd97757), shade: rgb(0xb85c3e), blush: rgb(0xf49aab) },
    Flavour { name: "matcha", body: rgb(0x8db580), shade: rgb(0x6e9864), blush: rgb(0xf2a3ad) },
    Flavour { name: "strawberry", body: rgb(0xee8fa3), shade: rgb(0xd06f86), blush: rgb(0xe5607e) },
    Flavour { name: "ube", body: rgb(0xa98bd1), shade: rgb(0x8a6cb5), blush: rgb(0xf2a3c4) },
    Flavour { name: "mango", body: rgb(0xf2c14e), shade: rgb(0xd9a43a), blush: rgb(0xf29a8b) },
    Flavour { name: "soda", body: rgb(0x7fb8e8), shade: rgb(0x5f99cc), blush: rgb(0xf3a6bd) },
    Flavour { name: "vanilla", body: rgb(0xf3ebdd), shade: rgb(0xd9cdb8), blush: rgb(0xf4a7b3) },
    Flavour { name: "sesame", body: rgb(0xa19d98), shade: rgb(0x807b76), blush: rgb(0xf0a2ad) },
];

/// A flavour by name; anything unknown is terracotta.
pub fn flavour(name: &str) -> &'static Flavour {
    FLAVOURS.iter().find(|f| f.name == name).unwrap_or(&FLAVOURS[0])
}

pub const MOCHI: &[&str] = &[
    "....ooooo....",
    "..oobbbbboo..",
    ".obbbbbbbbbo.",
    ".obbbbbbbbbo.",
    "obbeebbbeebbo",
    "obbeebbbeebbo",
    "obppbbbbbppbo",
    "obbbbbbbbbbso",
    ".obbbbbbbsso.",
    "..oosssssoo..",
    "....ooooo....",
];

pub const MOCHI_SLEEP: &[&str] = &[
    "...ooooooo...",
    ".oobbbbbbboo.",
    "obbbbbbbbbbbo",
    "obeebbbbbeebo",
    "obppbbbbbppbo",
    "obbbbbbbbbbso",
    ".oossssssssoo",
    "...ooooooo...",
];

pub const MINI: &[&str] = &[
    "..ooo..",
    ".obbbo.",
    "obebebo",
    "opbbbpo",
    "obbbbso",
    ".ossso.",
    "..ooo..",
];

pub const BUBBLE_BANG: &[&str] = &[
    ".ooooooo.",
    "oWWWWWWWo",
    "oWWWoWWWo",
    "oWWWoWWWo",
    "oWWWoWWWo",
    "oWWWWWWWo",
    "oWWWoWWWo",
    ".ooooooo.",
    "..oo.....",
    "..o......",
];

pub const BUBBLE_ASK: &[&str] = &[
    ".ooooooo.",
    "oWWWWWWWo",
    "oWWoooWWo",
    "oWWWWoWWo",
    "oWWWooWWo",
    "oWWWWWWWo",
    "oWWWoWWWo",
    ".ooooooo.",
    "..oo.....",
    "..o......",
];

pub const ZZZ: &[&str] = &[
    "oooo",
    "..o.",
    ".o..",
    "oooo",
];

pub const PLANK: &[&str] = &[
    "oooooooo",
    "olllllld",
    "oooooooo",
];

/// Eyes: dark 2x2 with a white catchlight top-right.
const EYES: [(i32, i32, Ink); 8] =
    [(3, 4, OUTLINE), (4, 4, WHITE), (3, 5, OUTLINE), (4, 5, OUTLINE), (8, 4, OUTLINE), (9, 4, WHITE), (8, 5, OUTLINE), (9, 5, OUTLINE)];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pose {
    /// facing you
    Idle,
    /// from behind, typing at its desk
    Back,
    Sleep,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Mochi(&'static str, Pose),
    Mini(&'static str),
    Prop(*const &'static str),
}

thread_local! {
    /// Each picture is made once and kept.
    static MADE: RefCell<HashMap<Key, Rc<Raster>>> = RefCell::default();
}

fn made(key: Key, make: impl FnOnce() -> Raster) -> Rc<Raster> {
    MADE.with_borrow_mut(|m| m.entry(key).or_insert_with(|| Rc::new(make())).clone())
}

pub fn mochi(name: &str, pose: Pose) -> Rc<Raster> {
    let f = flavour(name);
    let ink = |ch: char| match ch {
        'o' | 'e' => Some(OUTLINE),
        'b' => Some(f.body),
        's' => Some(f.shade),
        'p' => Some(f.blush),
        'w' => Some(WHITE),
        _ => None,
    };
    made(Key::Mochi(f.name, pose), || match pose {
        Pose::Sleep => Raster::grid(MOCHI_SLEEP, ink),
        Pose::Back => {
            // no face, a soft highlight on the crown
            let mut r = Raster::grid(MOCHI, |ch| ink(if "ewp".contains(ch) { 'b' } else { ch }));
            r.fill(4, 2, 3, 1, f.body.shade(0.25));
            r.fill(3, 3, 2, 1, f.body.shade(0.25));
            r
        }
        Pose::Idle => {
            let mut r = Raster::grid(MOCHI, |ch| ink(if ch == 'e' { 'b' } else { ch }));
            for (x, y, c) in EYES {
                r.fill(x, y, 1, 1, c);
            }
            r
        }
    })
}

/// A subagent's helper: a tiny piece of its parent.
pub fn mini(name: &str) -> Rc<Raster> {
    let f = flavour(name);
    made(Key::Mini(f.name), || {
        Raster::grid(MINI, |ch| match ch {
            'o' | 'e' => Some(OUTLINE),
            'b' => Some(f.body),
            's' => Some(f.shade),
            'p' => Some(f.blush),
            _ => None,
        })
    })
}

/// One of the small things above (a bubble, the z of a sleeper, a plank).
pub fn prop(rows: &'static [&'static str]) -> Rc<Raster> {
    made(Key::Prop(rows.as_ptr()), || {
        Raster::grid(rows, |ch| {
            Some(match ch {
                'o' => OUTLINE,
                'W' => rgb(0xf6f1e4),
                'd' => rgb(0xa0703f),
                'l' => rgb(0xc48d55),
                _ => return None,
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::hash;

    /// The browser version's own pictures (tools/golden.mjs), pixel for pixel.
    #[test]
    fn every_sprite_matches_the_browser_version() {
        let mut seen = 0;
        for line in include_str!("../golden/sprites.txt").lines() {
            let p: Vec<&str> = line.split(' ').collect();
            let mine = match p[0].split(':').collect::<Vec<_>>()[..] {
                ["mochi", f, "idle"] => mochi(f, Pose::Idle),
                ["mochi", f, "back"] => mochi(f, Pose::Back),
                ["mochi", f, "sleep"] => mochi(f, Pose::Sleep),
                ["mini", f] => mini(f),
                ["prop", "ask"] => prop(BUBBLE_ASK),
                ["prop", "bang"] => prop(BUBBLE_BANG),
                ["prop", "zzz"] => prop(ZZZ),
                ["prop", "plank"] => prop(PLANK),
                _ => panic!("a picture this doesn't know: {}", p[0]),
            };
            let hex: String = mine.px.iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!((mine.w.to_string().as_str(), mine.h.to_string().as_str()), (p[1], p[2]), "{}", p[0]);
            assert!(hex == p[3], "{} is drawn differently", p[0]);
            seen += 1;
        }
        assert_eq!(seen, 36);
    }

    #[test]
    fn scatter_and_shading_match_the_browser_version() {
        for line in include_str!("../golden/numbers.txt").lines() {
            let p: Vec<&str> = line.split(' ').collect();
            let n = |i: usize| p[i].parse::<i64>().unwrap();
            if p[0] == "hash" {
                assert_eq!(hash(n(1), n(2), n(3)), p[4].parse::<f64>().unwrap(), "{line}");
            } else {
                let c = |s: &str| rgb(u32::from_str_radix(s, 16).unwrap());
                assert_eq!(c(p[1]).shade(p[2].parse().unwrap()), c(p[3]), "{line}");
            }
        }
    }
}
