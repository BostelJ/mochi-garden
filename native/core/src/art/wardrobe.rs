//! The wardrobe: things a session can dress its mochi in, hand-pixelled to read on a 13 px mochi.
//! Everything is placed relative to the top-left of the mochi's sprite. Asleep the sprite is flatter
//! and drawn 3 px lower; still pass where the awake one would be.

use std::rc::Rc;

use super::{Kept, inked, mirrored, owned};
use crate::raster::{Ink, Raster, rgb};
use crate::sprites::{FLAVOURS, MOCHI, OUTLINE, Pose};

pub static WEAR_COLOURS: &[(&str, Ink)] = &[
    ("red", rgb(0xe0665c)),
    ("orange", rgb(0xf08a3c)),
    ("yellow", rgb(0xf2c14e)),
    ("green", rgb(0x7fb04f)),
    ("mint", rgb(0x8fd6b4)),
    ("teal", rgb(0x4fa3a5)),
    ("sky", rgb(0x9fd3f2)),
    ("blue", rgb(0x6f9be0)),
    ("navy", rgb(0x3f5a8a)),
    ("purple", rgb(0x9a6bc9)),
    ("lilac", rgb(0xc3a6e6)),
    ("pink", rgb(0xf29ac2)),
    ("white", rgb(0xf6f1e4)),
    ("cream", rgb(0xefe6cf)),
    ("grey", rgb(0x9a9a9a)),
    ("black", rgb(0x3d4045)),
    ("brown", rgb(0x8a5228)),
    ("tan", rgb(0xd39556)),
    ("gold", rgb(0xe9b949)),
];

/// One thing is worn in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Head,
    Neck,
    Face,
    Back,
}

pub struct Wear {
    pub name: &'static str,
    pub slot: Slot,
    /// its colour unless another is asked for; None: it only comes in one
    pub dflt: Option<&'static str>,
    pub desc: &'static str,
    idle: Place,
    back: Like,
    sleep: Like,
}

/// A grid and where its top-left goes. Letters: 'C' its colour, 'c' darker, 'L' lighter.
struct Place {
    dx: i32,
    dy: i32,
    rows: &'static [&'static str],
    /// drawn without its outline, which is added all round
    inked: bool,
}

impl Place {
    fn width(&self) -> i32 {
        self.rows[0].len() as i32 + if self.inked { 2 } else { 0 }
    }
}

/// How it looks in another pose.
enum Like {
    /// as from the front: mirrored from behind, lowered onto a sleeper
    Idle,
    /// not seen
    Never,
    Own(Place),
}

const fn as_is(dx: i32, dy: i32, rows: &'static [&'static str]) -> Place {
    Place { dx, dy, rows, inked: false }
}

const fn inked_at(dx: i32, dy: i32, rows: &'static [&'static str]) -> Place {
    Place { dx, dy, rows, inked: true }
}

#[rustfmt::skip]
pub static WEAR: &[Wear] = &[
    Wear {
        name: "beanie",
        slot: Slot::Head,
        dflt: Some("red"),
        desc: "a knitted beanie",
        idle: as_is(0, -4, &[".....ooo.....", "....oCCCo....", "..ooCCCCCoo..", ".oCCCCCCCCCo.", "ocCcCcCcCcCco", "ooooooooooooo"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "strawhat",
        slot: Slot::Head,
        dflt: Some("red"),
        desc: "a straw hat (colour = its band)",
        idle: as_is(0, -4, &["....ooooo....", "...onnnnno...", "..onnnnnnno..", "..oCCCCCCCo..", "onnnnnnnnnnno", "ooooooooooooo"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "bow",
        slot: Slot::Head,
        dflt: Some("pink"),
        desc: "a ribbon bow",
        idle: inked_at(6, -2, &["LC.Cc", "CCcCc", "Cc.cc"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "flowercrown",
        slot: Slot::Head,
        dflt: Some("pink"),
        desc: "a crown of little flowers",
        idle: inked_at(1, -2, &[".C..x..C.", "CyCxyxCyC", "GCGgxgGCG"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "cap",
        slot: Slot::Head,
        dflt: Some("blue"),
        desc: "a baseball cap",
        idle: inked_at(-1, -3, &["..LLCCCc.....", ".LCCCCCCc....", ".CCCCCCCCc...", ".cccccccccccc"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "tophat",
        slot: Slot::Head,
        dflt: Some("black"),
        desc: "a tall top hat with a band",
        idle: inked_at(0, -5, &["..LCCCCCc..", "..LCCCCCc..", "..LCCCCCc..", "..rrrrrrr..", "..LCCCCCc..", "LCCCCCCCCCc"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "wizardhat",
        slot: Slot::Head,
        dflt: Some("purple"),
        desc: "a pointy wizard hat with stars",
        idle: inked_at(0, -7, &["........Cc.", ".......LCc.", "......LCc..", ".....LCCc..", "....LCyCCc.", "...LCCCCCc.", "...LCCCyCc.", "LLCCCCCCCCc"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "crown",
        slot: Slot::Head,
        dflt: None,
        desc: "a golden crown",
        idle: inked_at(1, -3, &["V...V...V", "yy.yyy.yy", "yyyyyyyyy", "YrYYbYYrY"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "headphones",
        slot: Slot::Head,
        dflt: Some("mint"),
        desc: "headphones",
        idle: inked_at(-2, -2, &[".....ccccc.....", "...cc.....cc...", "..c.........c..", ".c...........c.", "LC...........CL", "LC...........CC", "CC...........Cc", "cc...........cc"]),
        back: Like::Idle,
        sleep: Like::Own(inked_at(-2, 1, &["....ccccccc....", "..cc.......cc..", ".c...........c.", "LC...........CL", "CC...........Cc", "cc...........cc"])),
    },
    Wear {
        name: "sprout",
        slot: Slot::Head,
        dflt: None,
        desc: "a little leaf sprout growing on top",
        idle: inked_at(3, -4, &["HG.GG", ".GgG.", "..g.."]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "partyhat",
        slot: Slot::Head,
        dflt: Some("blue"),
        desc: "a party hat with confetti dots",
        idle: inked_at(2, -7, &["...x...", "...C...", "..LCy..", "..yCC..", ".LCyCc.", ".yCCCy.", "LCyCyCc"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "catears",
        slot: Slot::Head,
        dflt: Some("black"),
        desc: "cat ears",
        idle: inked_at(0, -2, &["..C.....C..", ".CpC...CpC.", ".CCC...CCC."]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "beret",
        slot: Slot::Head,
        dflt: Some("red"),
        desc: "a floppy beret",
        idle: inked_at(0, -3, &["......c....", "..LCCCCCc..", "LCCCCCCCCCc", "..ccccccc.."]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "buckethat",
        slot: Slot::Head,
        dflt: Some("yellow"),
        desc: "a bucket hat",
        idle: inked_at(0, -3, &["...LCCCc...", "..LCCCCCc..", "..ccccccc..", ".LCCCCCCCc.", "LCCCCCCCCCc"]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "chefhat",
        slot: Slot::Head,
        dflt: None,
        desc: "a puffy chef's hat",
        idle: inked_at(1, -6, &[".xx.xxx..", "xxxxxxxxx", "xxxxxxxxW", ".xWxxxxW.", ".xxxxxxW.", ".xxxxxxW.", ".WWWWWWW."]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "halo",
        slot: Slot::Head,
        dflt: None,
        desc: "a floating golden halo",
        idle: as_is(1, -7, &["...hhhhh...", ".hh.....hh.", "Jy.......yJ", ".JY.....YJ.", "...YYYYY..."]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "scarf",
        slot: Slot::Neck,
        dflt: Some("yellow"),
        desc: "a striped scarf",
        idle: as_is(0, 7, &[".ooooooooooo.", "ocCcCcCcCcCco", ".oooooooocCo.", "........oco.."]),
        back: Like::Idle,
        sleep: Like::Own(as_is(0, 8, &[".ooooooooooo.", "ocCcCcCcCcCco", ".oooooooocCo.", "........oco.."])),
    },
    Wear {
        name: "bowtie",
        slot: Slot::Neck,
        dflt: Some("navy"),
        desc: "a bow tie",
        idle: inked_at(3, 7, &["LC.Cc", "CCcCc", "Cc.cc"]),
        back: Like::Never,
        sleep: Like::Idle,
    },
    Wear {
        name: "bandana",
        slot: Slot::Neck,
        dflt: Some("blue"),
        desc: "a spotted bandana",
        idle: inked_at(0, 6, &["CCCCCCCCCCC", "...LCxCCCc.", ".....CCxc..", "......Cc..."]),
        back: Like::Own(inked_at(1, 6, &["CCCCCCCCC", "...cCc...", "...c.c..."])),
        sleep: Like::Idle,
    },
    Wear {
        name: "bell",
        slot: Slot::Neck,
        dflt: Some("red"),
        desc: "a collar with a gold bell (colour = collar)",
        idle: inked_at(0, 6, &["CCCCCCCCCCC", "....Vyy....", "....yyY...."]),
        back: Like::Own(inked_at(0, 6, &["CCCCCCCCCCC"])),
        sleep: Like::Idle,
    },
    Wear {
        name: "lei",
        slot: Slot::Neck,
        dflt: None,
        desc: "a flower lei",
        idle: inked_at(0, 6, &["Pp.......pP", ".xpyP.Pypx.", "...PpxpP..."]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
    Wear {
        name: "glasses",
        slot: Slot::Face,
        dflt: Some("black"),
        desc: "round glasses",
        idle: as_is(2, 3, &[".CC...CC.", "C..CCC..C", "C..C.C..C", ".CC...CC."]),
        back: Like::Never,
        sleep: Like::Never,
    },
    Wear {
        name: "sunglasses",
        slot: Slot::Face,
        dflt: None,
        desc: "cool sunglasses",
        idle: as_is(2, 3, &["ooooooooo", "oEeo.oEeo", "oeeo.oeeo", ".oo...oo."]),
        back: Like::Never,
        sleep: Like::Never,
    },
    Wear {
        name: "monocle",
        slot: Slot::Face,
        dflt: None,
        desc: "a gold monocle",
        idle: as_is(7, 3, &[".yy..", "y..y.", "y..y.", ".yyY.", "....Y", "....Y"]),
        back: Like::Never,
        sleep: Like::Never,
    },
    Wear {
        name: "freckles",
        slot: Slot::Face,
        dflt: None,
        desc: "freckles",
        idle: as_is(2, 7, &["f.f...f.f", ".f.....f."]),
        back: Like::Never,
        sleep: Like::Own(as_is(2, 8, &["f.f...f.f", ".f.....f."])),
    },
    Wear {
        name: "mustache",
        slot: Slot::Face,
        dflt: None,
        desc: "a fine mustache",
        idle: as_is(2, 6, &["M.......M", "MmMM.MMmM", ".MMM.MMM."]),
        back: Like::Never,
        sleep: Like::Own(as_is(2, 7, &["M.......M", "MmMM.MMmM", ".MMM.MMM."])),
    },
    Wear {
        name: "cape",
        slot: Slot::Back,
        dflt: Some("red"),
        desc: "a little cape",
        idle: inked_at(-2, 2, &["..CCCCCCCCCCC..", ".CCCCCCCCCCCCC.", ".CCCCCCCCCCCCC.", "LCCCCCCCCCCCCCc", "LCCCCCCCCCCCCCc", "LCCC.......CCCc", "LCC.........CCc", "cc...........cc"]),
        back: Like::Own(inked_at(-2, 1, &["....ccccccc....", "...LCCCCCCCc...", "..LCCCCCCCCCc..", "..LCCcCCCcCCc..", ".LCCCcCCCcCCCc.", ".LCCCcCCCcCCCc.", "LCCCCcCCCcCCCCc", "LCCCcCCCCCcCCCc", "CCCCcCCCCCcCCCc", "ccccccccccccccc"])),
        sleep: Like::Own(inked_at(-3, 7, &["..CCCCCCCCCCCCC..", ".CCCCCCCCCCCCCCC.", "cCCCCCCCCCCCCCCCc", ".ccccccccccccccc."])),
    },
    Wear {
        name: "backpack",
        slot: Slot::Back,
        dflt: Some("orange"),
        desc: "a backpack",
        idle: inked_at(9, 1, &[".LCCc", "LCCCc", "cccyc", "LCCCc", "LCCCc", ".ccc."]),
        back: Like::Own(inked_at(1, 2, &[".LCCCCCc.", "LCCCCCCCc", "LCCCCCCCc", "ccccycccc", "LCCCCCCCc", "LCcccccCc", "LCcCCCcCc", ".ccccccc."])),
        sleep: Like::Own(inked_at(12, 3, &[".LCCCc.", "LCCCCCc", "cccyccc", "LCCCCCc", "LCcccCc", ".ccccc."])),
    },
    Wear {
        name: "wings",
        slot: Slot::Back,
        dflt: None,
        desc: "little fairy wings",
        idle: inked_at(-4, 0, &["www.............www", "wvww...........wwvw", ".wvww.........wwvw.", "..wvw.........wvw..", ".wwvw.........wvww.", "..ww...........ww.."]),
        back: Like::Own(inked_at(-1, 1, &["www.......www", "wvww.....wwvw", ".wvww...wwvw.", "..wvw...wvw..", ".wwvw...wvww.", "..ww.....ww.."])),
        sleep: Like::Idle,
    },
    Wear {
        name: "leaf",
        slot: Slot::Back,
        dflt: None,
        desc: "a big leaf held up like an umbrella",
        idle: inked_at(-1, -7, &["....HHGGG....", "..HHGGGGGGg..", ".HGGGGgGGGGg.", "HGGGgGGGgGGGg", "gggg.ggg.gggg", ".........g...", ".........g...", ".........g...", ".........g...", ".........g..."]),
        back: Like::Idle,
        sleep: Like::Idle,
    },
];

pub fn wear(name: &str) -> Option<&'static Wear> {
    WEAR.iter().find(|w| w.name == name)
}

/// The slots drawn under the mochi and over it, in order. From behind, a back item covers the body.
pub fn order(pose: Pose) -> (&'static [Slot], &'static [Slot]) {
    match pose {
        Pose::Back => (&[], &[Slot::Neck, Slot::Back, Slot::Head]),
        _ => (&[Slot::Back], &[Slot::Neck, Slot::Face, Slot::Head]),
    }
}

/// A colour by name, by flavour or as #rrggbb.
pub fn colour(name: &str) -> Option<Ink> {
    if let Some(hex) = name.strip_prefix('#') {
        let ok = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
        return ok.then(|| u32::from_str_radix(hex, 16).ok()).flatten().map(rgb);
    }
    let named = WEAR_COLOURS.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    named.or_else(|| FLAVOURS.iter().find(|f| f.name == name).map(|f| f.body))
}

fn fixed(ch: char) -> Option<Ink> {
    Some(rgb(match ch {
        'o' => return Some(OUTLINE),
        // halo glow
        'h' => 0xfff6c2,
        'J' | 'V' => 0xf8dc84,
        // gold
        'y' => 0xf2c14e,
        'Y' => 0xc9962e,
        // straw
        'n' => 0xe9c46a,
        // white
        'x' => 0xffffff,
        'W' => 0xd9d0bd,
        // pink
        'p' => 0xf29ac2,
        'P' => 0xfbd6e3,
        // red band
        'r' => 0xc0533f,
        // leaf
        'G' => 0x7fb04f,
        'g' => 0x5f8f3e,
        'H' => 0xa3d977,
        // dark lens
        'e' => 0x3d4045,
        'E' => 0x8a9099,
        // mustache
        'M' => 0x5a3a22,
        'm' => 0x7a5232,
        // freckle
        'f' => 0xa65a3a,
        // wing
        'w' => 0xeef8fc,
        'v' => 0xb9dff0,
        // jewel
        'b' => 0x7fa7e8,
        _ => return None,
    }))
}

impl Wear {
    /// Its grid for a pose, whether that is mirrored, and where it goes; None if it doesn't show.
    fn placed(&'static self, pose: Pose) -> Option<(&'static Place, bool, i32, i32)> {
        let own = |p: &'static Place| Some((p, false, p.dx, p.dy));
        let front = &self.idle;
        match (pose, &self.back, &self.sleep) {
            (Pose::Idle, ..) => own(front),
            (Pose::Back, Like::Never, _) | (Pose::Sleep, _, Like::Never) => None,
            (Pose::Back, Like::Own(p), _) | (Pose::Sleep, _, Like::Own(p)) => own(p),
            (Pose::Back, Like::Idle, _) => Some((front, true, MOCHI[0].len() as i32 - front.dx - front.width(), front.dy)),
            (Pose::Sleep, _, Like::Idle) => Some((front, false, front.dx, front.dy + if self.slot == Slot::Neck { 1 } else { 3 })),
        }
    }

    fn sprite(&'static self, pose: Pose, wanted: Option<&str>) -> Option<(Rc<Raster>, i32, i32)> {
        let main = wanted.and_then(colour).or(self.dflt.and_then(colour)).unwrap_or(rgb(0xe0665c));
        let (place, mirror, dx, dy) = self.placed(pose)?;
        let ink = |ch| match ch {
            'C' => Some(main),
            'c' => Some(main.shade(-0.25)),
            'L' => Some(main.shade(0.3)),
            _ => fixed(ch),
        };
        let make = || {
            let rows = if place.inked { inked(place.rows) } else { owned(place.rows) };
            Raster::grid(&if mirror { mirrored(&rows) } else { rows }, ink)
        };
        Some((MADE.with(|m| m.get((self.name, pose, main.0), make)), dx, dy))
    }
}

thread_local! {
    static MADE: Kept<(&'static str, Pose, u32)> = Kept::default();
}

/// Draw a worn item on a mochi whose awake sprite's top-left is at (x, y). A colour that isn't one
/// gives its own, and an unknown item draws nothing.
pub fn draw(r: &mut Raster, item: &str, colour: Option<&str>, x: i32, y: i32, pose: Pose) {
    if let Some((c, dx, dy)) = wear(item).and_then(|w| w.sprite(pose, colour)) {
        r.blit(&c, x + dx, y + dy);
    }
}

/// The item on its own, seen from the front, for menus.
pub fn icon(item: &str, colour: Option<&str>) -> Option<Rc<Raster>> {
    Some(wear(item)?.sprite(Pose::Idle, colour)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::art::golden::Check;

    #[test]
    fn every_wearable_matches_the_browser_version() {
        let mut check = Check::default();
        let mut all = WEAR.iter();
        let slot = |s: &Slot| format!("{s:?}").to_lowercase();
        for line in include_str!("../../golden/wardrobe.txt").lines() {
            let (name, rest) = line.split_once(' ').unwrap();
            let p: Vec<&str> = name.split(':').collect();
            match p[0] {
                "wear" => {
                    let pose = match p[3] {
                        "idle" => Pose::Idle,
                        "back" => Pose::Back,
                        _ => Pose::Sleep,
                    };
                    let colour = Some(p[2]).filter(|c| !c.is_empty());
                    check.picture(line, 40, 40, |r| draw(r, p[1], colour, 12, 14, pose));
                }
                "icon" => {
                    let mine = icon(p[1], Some("teal")).unwrap();
                    assert_eq!(format!("{}:{}", mine.w, mine.h), p[2..].join(":"), "{line}");
                    check.picture(line, mine.w, mine.h, |r| r.blit(&mine, 0, 0));
                }
                "def" => {
                    let w = all.next().unwrap();
                    let mine = format!("def:{} {} {} {} {}", w.name, slot(&w.slot), w.dflt.is_some(), w.dflt.unwrap_or("-"), w.desc);
                    assert_eq!(mine, line);
                }
                "colours" => {
                    let mine: Vec<String> = WEAR_COLOURS.iter().map(|(n, c)| format!("{n}={:06x}", c.0 >> 8)).collect();
                    assert_eq!(mine.join(" "), rest);
                }
                _ => {
                    let list = |s: &[Slot]| s.iter().map(slot).collect::<Vec<_>>().join(",");
                    let mine = [Pose::Idle, Pose::Back].map(order).map(|(under, over)| format!("{}/{}", list(under), list(over)));
                    assert_eq!(mine.join(" "), rest);
                }
            }
        }
        assert!(all.next().is_none());
        check.done(621);
    }

    #[test]
    fn only_whole_hex_colours_count() {
        assert_eq!(colour("#12ab9f"), Some(rgb(0x12ab9f)));
        assert_eq!([colour("#12ab9"), colour("#+12345"), colour("#"), colour("plaid")], [None; 4]);
    }
}
