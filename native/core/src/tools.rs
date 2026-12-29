//! The garden tools a session can use, if it ever wants to. `look` shows it its garden as a text
//! map; `build` queues pieces for its mochi to build; `remove` takes them out again; `dress`,
//! `name` and `harvest` are the mochi's own business. Each answers in words, for the session.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::art::pieces::{PIECES, def};
use crate::art::wardrobe::{self, Slot, WEAR, WEAR_COLOURS, wear};
use crate::land::{self, REACH, SQUARE_H, SQUARE_W, Taken, crop_stage, in_world, pick_crop};
use crate::plot::{COIN_TOKENS, Crop, Gift, Piece, Plot, Spot, WORLD_COLS, WORLD_ROWS, Worn};
use crate::rng::Rng;
use crate::sprites::flavour;

const MAX_ITEMS: usize = 40;
pub const SLOTS: [&str; 4] = ["head", "neck", "face", "back"];

/// What a tool says back, and whether it failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    pub error: bool,
}

fn no(text: impl Into<String>) -> Answer {
    Answer { text: text.into(), error: true }
}
fn yes(text: String) -> Answer {
    Answer { text, error: false }
}

/// What the mochi is to do about it, beyond the words.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    /// a twirl, to show the new clothes
    Twirl,
    Eat(String),
    /// carry this crop to that plot
    Carry { to: String, kind: String },
}

pub struct Garden<'a> {
    pub plots: &'a mut Vec<Plot>,
    pub square: Option<Spot>,
    pub rng: &'a mut Rng,
}

pub fn an(word: &str) -> String {
    format!("{} {word}", if word.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" })
}

/// 1234567 as "1,234,567".
fn commas(n: i64) -> String {
    let digits = n.abs().to_string();
    let parts: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    format!("{}{}", if n < 0 { "-" } else { "" }, parts.join(","))
}

fn s(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// A number the way a session may write it: 4, 4.0 or "4". `shown` is how to say it back.
fn number(v: &Value) -> Option<i32> {
    let n = v.as_f64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok()))?;
    n.is_finite().then(|| (n + 0.5).floor() as i32)
}
fn shown(v: &Value) -> String {
    match v {
        Value::Null => "undefined".into(),
        Value::String(t) => t.clone(),
        v => v.to_string(),
    }
}
fn word(v: &Value) -> String {
    if v.is_null() { String::new() } else { shown(v).to_lowercase().trim().into() }
}

pub fn crop_name(k: &str) -> &str {
    match k {
        "gold" => "golden pumpkin",
        "crystal" => "crystal flower",
        k => k,
    }
}

fn taste(k: &str) -> &'static str {
    match k {
        "turnip" => "crisp and a little peppery",
        "carrot" => "crunchy and sweet",
        "cabbage" => "leafy and fresh",
        "strawberry" => "sweet and juicy",
        "pumpkin" => "soft, warm and very filling",
        "sunflower" => "a mouthful of seeds",
        "wheat" => "chewy, like bread that skipped a step",
        "gold" => "tastes like a lucky streak",
        "crystal" => "cool and fizzy, like sparkling water",
        _ => "delicious",
    }
}

pub fn mochi_name(p: &Plot) -> String {
    match (&p.name, &p.title) {
        (Some(n), _) => n.clone(),
        (None, Some(t)) => format!("the \"{t}\" mochi"),
        _ => "a new mochi".into(),
    }
}

/// What a mochi wears: its own choice once it has dressed, else what its age has earned it.
pub fn outfit_of(p: &Plot) -> std::collections::BTreeMap<String, Worn> {
    if let Some(o) = &p.outfit {
        return o.clone();
    }
    let mut out = std::collections::BTreeMap::new();
    if p.tokens >= 600e3 {
        out.insert("neck".into(), Worn { i: "scarf".into(), c: Some("#e9c46a".into()) });
    }
    if p.tokens >= 1.5e6 {
        let hat = if p.tokens >= 4e6 { "strawhat" } else { "beanie" };
        out.insert("head".into(), Worn { i: hat.into(), c: Some(format!("#{:06x}", flavour(&p.flavour).body.shade(-0.35).0 >> 8)) });
    }
    out
}

fn describe(o: &std::collections::BTreeMap<String, Worn>) -> String {
    let on: Vec<&str> = SLOTS.iter().filter_map(|s| o.get(*s)).map(|w| w.i.as_str()).collect();
    if on.is_empty() { "nothing".into() } else { on.join(", ") }
}

/// "#rrggbb", a colour's name or a flavour's, as "#rrggbb".
fn colour(c: &str) -> Option<String> {
    wardrobe::colour(c).map(|ink| format!("#{:06x}", ink.0 >> 8))
}

/// The slot's name, as sessions say it and the saved garden keeps it.
pub fn slot_name(s: Slot) -> &'static str {
    match s {
        Slot::Head => "head",
        Slot::Neck => "neck",
        Slot::Face => "face",
        Slot::Back => "back",
    }
}

impl Garden<'_> {
    /// Can this kind go at plot tile (x, y)? None when it can, else why not.
    fn why_not(&self, at: usize, kind: &str, x: i32, y: i32, taken: &Taken) -> Option<String> {
        if def(kind).is_none() {
            return Some(format!("there's no piece called \"{kind}\""));
        }
        let p = &self.plots[at];
        let (px, py) = (p.x?, p.y?);
        let land = land::land(&p.pieces);
        let reach = land::reach(&land);
        land::covers(kind, x, y).find_map(|(tx, ty)| {
            let here = land.get(&(tx, ty)).copied().unwrap_or_default();
            let same = if land::is_ground(kind) { here.ground } else { here.object };
            if !in_world(px + tx, py + ty) {
                Some("that is past the edge of the world".into())
            } else if here.desk {
                Some("that is where your desk is".into())
            } else if let Some(i) = same {
                Some(format!("there's already {} there", an(&p.pieces[i].k)))
            } else if taken.at(px + tx, py + ty) {
                Some("that is too close to a neighbour's garden or the town square".into())
            } else if !reach.contains(&(tx, ty)) {
                Some(format!("that is more than {REACH} tiles from your garden (build closer in first, and it can grow outward)"))
            } else {
                None
            }
        })
    }

    pub fn build(&mut self, at: usize, items: &Value) -> Answer {
        let Some(items) = items.as_array().filter(|a| !a.is_empty()) else {
            return no("Nothing to build: give items like [{ \"piece\": \"tree\", \"x\": 4, \"y\": 1 }].");
        };
        if items.len() > MAX_ITEMS {
            return no(format!("That's a lot at once: up to {MAX_ITEMS} pieces per build, please."));
        }
        let taken = Taken::around(self.plots, self.square, Some(&self.plots[at].id), 1);
        let (mut lines, mut built) = (Vec::new(), 0);
        for it in items {
            let kind = word(&it["piece"]);
            let place = format!("{} at ({}, {})", if kind.is_empty() { "?" } else { &kind }, shown(&it["x"]), shown(&it["y"]));
            let Some((x, y)) = number(&it["x"]).zip(number(&it["y"])) else {
                lines.push(format!("- {place}: needs whole-number x and y"));
                continue;
            };
            // reach grows as pieces go down, so a path can be laid outward in one go
            if let Some(why) = self.why_not(at, &kind, x, y, &taken) {
                lines.push(format!("- {place}: not built, {why}"));
                continue;
            }
            let Some(d) = def(&kind) else { continue };
            let p = &mut self.plots[at];
            let (coins, price) = (p.wallet(), d.cost as i64);
            if coins < price {
                lines.push(format!("- {place}: not built, it costs {} coins and your wallet has {}", commas(price), commas(coins)));
                continue;
            }
            let asked = word(&it["variant"]);
            let v = d.variants.iter().find(|v| **v == asked).or(d.variants.first()).copied();
            if let Some(v) = v.filter(|v| !asked.is_empty() && *v != asked) {
                lines.push(format!("  (no \"{asked}\" {kind}; it comes as {}, so it's {v})", d.variants.join(", ")));
            }
            let txt = Some(&it["text"]).filter(|t| d.text && !t.is_null()).map(|t| shown(t).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(24).collect::<String>()).filter(|t| !t.is_empty());
            lines.push(format!("- {place}{}{}: queued", v.map_or(String::new(), |v| format!(" ({v})")), txt.as_ref().map_or(String::new(), |t| format!(" \"{t}\""))));
            p.pieces.push(Piece { k: kind, x, y, v: v.map(String::from), txt, crop: None, b: 0.0 });
            p.spent += price;
            built += 1;
        }
        let head = if built > 0 { format!("Your mochi is off to build {built} piece{}.", s(built)) } else { "Nothing was built.".into() };
        Answer { text: format!("{head}\n{}\nWallet: {} coins.", lines.join("\n"), commas(self.plots[at].wallet())), error: built == 0 }
    }

    pub fn remove(&mut self, at: usize, tiles: &Value) -> Answer {
        let Some(tiles) = tiles.as_array().filter(|a| !a.is_empty()) else {
            return no("Which tiles? Give tiles like [{ \"x\": 4, \"y\": 1 }].");
        };
        let p = &mut self.plots[at];
        p.wallet(); // an old garden's spending is counted in coins before any come back
        let (mut lines, mut back) = (Vec::new(), 0);
        for it in tiles.iter().take(MAX_ITEMS) {
            let tile = number(&it["x"]).zip(number(&it["y"]));
            let here = tile.and_then(|t| land::land(&p.pieces).get(&t).copied()).unwrap_or_default();
            // the thing standing there goes first, then what's underneath
            let (Some(i), Some((x, y))) = (here.object.or(here.ground), tile) else {
                lines.push(format!("- ({}, {}): {}", shown(&it["x"]), shown(&it["y"]), if here.desk { "your desk stays" } else { "nothing there" }));
                continue;
            };
            let gone = p.pieces.remove(i);
            let paid = land::cost(&gone.k);
            let refund = if gone.b >= 1.0 { paid / 2 } else { paid }; // unbuilt: all of it
            p.spent = (p.spent - refund).max(0);
            back += refund;
            lines.push(format!("- ({x}, {y}): {} removed", gone.k));
        }
        yes(format!("{}\n{back} coin{} back in your wallet; it has {}.", lines.join("\n"), s(back as usize), commas(p.wallet())))
    }

    pub fn dress(&mut self, at: usize, put_on: &Value, take_off: &Value) -> (Answer, Option<Deed>) {
        let p = &mut self.plots[at];
        let (mut lines, mut o) = (Vec::new(), outfit_of(p));
        let off: Vec<&Value> = take_off.as_array().map_or_else(|| if take_off.is_null() { vec![] } else { vec![take_off] }, |a| a.iter().collect());
        for what in off {
            let w = word(what);
            if w == "all" || w == "everything" {
                o.clear();
                lines.push("- took everything off".into());
            } else if SLOTS.contains(&w.as_str()) {
                lines.extend(o.remove(&w).map(|was| format!("- took off the {}", was.i)));
            } else if let Some(slot) = o.iter().find(|(_, worn)| worn.i == w).map(|(slot, _)| slot.clone()) {
                o.remove(&slot);
                lines.push(format!("- took off the {w}"));
            } else {
                lines.push(format!("- not wearing \"{}\"", shown(what)));
            }
        }
        for it in put_on.as_array().into_iter().flatten() {
            let item: String = word(&it["item"]).chars().filter(|c| !c.is_whitespace() && *c != '_' && *c != '-').collect();
            let Some(d) = wear(&item) else {
                lines.push(format!("- there's no \"{}\" in the wardrobe", shown(&it["item"])));
                continue;
            };
            let asked = it["colour"].as_str().filter(|c| !c.is_empty());
            let known = asked.and_then(colour);
            let (c, told) = match (d.dflt, asked) {
                (Some(usual), Some(a)) if known.is_none() => (colour(usual), format!(" in {usual} (no colour \"{a}\", so {usual})")),
                (Some(usual), a) => (known.or_else(|| colour(usual)), format!(" in {}", a.unwrap_or(usual))),
                (None, Some(_)) => (None, " (it only comes in one colour)".into()),
                (None, None) => (None, String::new()),
            };
            lines.push(format!("- put on {}{told}", if item.ends_with('s') { item.clone() } else { an(&item) }));
            o.insert(slot_name(d.slot).into(), Worn { i: item, c });
        }
        if lines.is_empty() {
            return (no("Nothing to change: pass wear: [{ \"item\": \"beret\", \"colour\": \"red\" }] or take_off: [\"head\"]."), None);
        }
        let text = format!("{}\nNow wearing: {}.", lines.join("\n"), describe(&o));
        p.outfit = Some(o);
        (yes(text), Some(Deed::Twirl))
    }

    pub fn name(&mut self, at: usize, name: &Value) -> Answer {
        let said: String = if name.is_null() { String::new() } else { shown(name) };
        let clean: String = said.chars().filter(|c| !c.is_control()).collect();
        let n: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(20).collect();
        let before = std::mem::replace(&mut self.plots[at].name, (!n.is_empty()).then(|| n.clone()));
        yes(match (n.is_empty(), before) {
            (false, _) => format!("Your mochi is called {n} now; it's on your garden's sign."),
            (true, Some(was)) => format!("\"{was}\" is off the sign; your mochi is nameless again."),
            (true, None) => "Your mochi has no name (it never had one).".into(),
        })
    }

    /// Eat a ripe crop (or a gift), or send it to a neighbour. `around`: is that plot's mochi
    /// here to be given something?
    pub fn harvest(&mut self, at: usize, args: &Value, t: f64, around: impl Fn(&Plot) -> bool) -> (Answer, Option<Deed>) {
        let fail = |text: String| (no(text), None);
        let then = word(&args["then"]);
        if then != "eat" && then != "gift" {
            return fail("Say what to do with it: then \"eat\" or \"gift\".".into());
        }
        // where it is, found before anything is taken: a gift with nobody to go to stays put
        enum From { Gift(usize), Soil(usize) }
        let p = &self.plots[at];
        let (from, kind) = if !args["gift"].is_null() {
            let gifts = p.gifts.as_deref().unwrap_or(&[]);
            let i = number(&args["gift"]).and_then(|n| usize::try_from(n - 1).ok()).filter(|i| *i < gifts.len());
            let Some(i) = i else {
                let have = if gifts.is_empty() { String::new() } else { format!(" (you have {})", gifts.len()) };
                return fail(format!("You don't have a gift number {}{have}.", shown(&args["gift"])));
            };
            (From::Gift(i), gifts[i].k.clone())
        } else {
            let (x, y) = (shown(&args["x"]), shown(&args["y"]));
            let i = number(&args["x"]).zip(number(&args["y"])).and_then(|tile| land::land(&p.pieces).get(&tile)?.ground);
            let Some((i, crop)) = i.and_then(|i| Some((i, p.pieces[i].crop.as_ref()?))) else {
                return fail(format!("There's no crop at ({x}, {y})."));
            };
            if crop_stage(crop.w) < 4 {
                return fail(format!("The {} at ({x}, {y}) isn't ripe yet.", crop_name(&crop.k)));
            }
            (From::Soil(i), crop.k.clone())
        };
        let to = if then == "gift" {
            let q = word(&args["to"]);
            let low = |t: &Option<String>| t.as_deref().unwrap_or("").to_lowercase();
            let others: Vec<&Plot> = self.plots.iter().filter(|o| o.id != p.id && !o.away && o.x.is_some() && around(o)).collect();
            let exact = others.iter().find(|o| low(&o.name) == q);
            let found = exact.or_else(|| others.iter().find(|o| low(&o.name).contains(&q) || low(&o.title).contains(&q))).filter(|_| !q.is_empty());
            let Some(o) = found else {
                let names: Vec<String> = others.iter().map(|o| mochi_name(o)).collect();
                return fail(if names.is_empty() { "There's nobody in the garden to give it to right now.".into() } else { format!("Give it to whom? Your neighbours: {}.", names.join(", ")) });
            };
            Some((o.id.clone(), mochi_name(o)))
        } else {
            None
        };
        let next = pick_crop(self.rng);
        let p = &mut self.plots[at];
        match from {
            From::Gift(i) => drop(p.gifts.as_mut().map(|g| g.remove(i))),
            // the bed is ready for the next one
            From::Soil(i) => p.pieces[i].crop = Some(Crop { k: next.into(), w: 0, wet: None, grew: Some(t) }),
        }
        match to {
            None => (yes(format!("You ate the {}: {}.", crop_name(&kind), taste(&kind))), Some(Deed::Eat(kind))),
            Some((to, name)) => (yes(format!("Your mochi is carrying the {} over to {name}.", crop_name(&kind))), Some(Deed::Carry { to, kind })),
        }
    }

    pub fn look(&mut self, at: usize) -> String {
        let coins = self.plots[at].wallet();
        let p = &self.plots[at];
        let (Some(px), Some(py)) = (p.x, p.y) else { return String::new() };
        let land = land::land(&p.pieces);
        let (taken, reach) = (Taken::around(self.plots, self.square, Some(&p.id), 1), land::reach(&land));
        // a little of what's beyond the reach too, so neighbours show
        let (xs, ys): (Vec<i32>, Vec<i32>) = reach.iter().copied().unzip();
        let span = |v: &[i32], more: i32, corner: i32, world: i32| ((v.iter().min().unwrap_or(&0) - more).max(-corner), (v.iter().max().unwrap_or(&0) + more).min(world - 1 - corner));
        let ((x0, x1), (y0, y1)) = (span(&xs, 2, px, WORLD_COLS), span(&ys, 1, py, WORLD_ROWS));
        let others: Vec<&Plot> = self.plots.iter().filter(|o| o.id != p.id && !o.away && o.x.is_some()).collect();
        let theirs: BTreeSet<(i32, i32)> = others.iter().filter_map(|o| Some((o, o.x?, o.y?))).flat_map(|(o, ox, oy)| land::land(&o.pieces).into_keys().map(move |(x, y)| (ox + x, oy + y))).collect();
        let cell = |x: i32, y: i32| -> String {
            let here = land.get(&(x, y)).copied().unwrap_or_default();
            let (wx, wy) = (px + x, py + y);
            if here.desk {
                "D".into()
            } else if let Some(i) = here.object.or(here.ground) {
                format!("{}{}", letter(&p.pieces[i].k), if p.pieces[i].b < 1.0 { "*" } else { "" })
            } else if theirs.contains(&(wx, wy)) {
                "#".into()
            } else if self.square.is_some_and(|q| (q.x..q.x + SQUARE_W).contains(&wx) && (q.y..q.y + SQUARE_H).contains(&wy)) {
                "=".into()
            } else if reach.contains(&(x, y)) && !taken.at(wx, wy) && in_world(wx, wy) {
                ".".into()
            } else {
                "~".into()
            }
        };
        let row = |head: String, cells: Vec<String>| format!("{head} {}", cells.iter().map(|c| format!("{c:>3}")).collect::<String>());
        let mut map = vec![row("    ".into(), (x0..=x1).map(|x| x.to_string()).collect())];
        map.extend((y0..=y1).map(|y| row(format!("{y:>4}"), (x0..=x1).map(|x| cell(x, y)).collect())));

        let mut used: Vec<&str> = Vec::new();
        p.pieces.iter().for_each(|pc| if !used.contains(&pc.k.as_str()) { used.push(&pc.k) });
        let mut key = vec!["D your desk (you sit in front of it)".to_string()];
        key.extend(used.iter().map(|k| format!("{} {k}", letter(k))));
        key.extend([". free grass you can build on", "~ grass out of reach for now", "# a neighbour's garden", "= the town square", "* still being built"].map(String::from));

        let soil: Vec<&Piece> = p.pieces.iter().filter(|pc| pc.k == "soil").collect();
        let ripe: Vec<String> = soil.iter().filter_map(|pc| Some((pc, pc.crop.as_ref().filter(|c| crop_stage(c.w) == 4)?))).map(|(pc, c)| format!("{} at ({}, {})", crop_name(&c.k), pc.x, pc.y)).collect();
        let signs: Vec<String> = p.pieces.iter().filter_map(|pc| Some(format!("({}, {}) \"{}\"", pc.x, pc.y, pc.txt.as_ref()?))).collect();
        let gifts: Vec<String> = p.gifts.iter().flatten().enumerate().map(|(i, g)| format!("{}. {} from {}", i + 1, an(crop_name(&g.k)), g.from)).collect();
        let near: Vec<String> = others.iter().map(|o| format!("{} {}", o.name.as_ref().map_or_else(|| mochi_name(o), |n| format!("{n} (\"{}\")", o.title.as_deref().unwrap_or("a new session"))), direction(p, o))).collect();

        let grows = if soil.is_empty() { String::new() } else { format!("; {} soil tile{}, where the token seeds your work throws off grow crops{}", soil.len(), s(soil.len()), if ripe.is_empty() { String::new() } else { format!(" (ripe: {})", ripe.join(", ")) }) };
        let mut out = vec![
            format!("You: a {} mochi{}, wearing {}.", p.flavour, p.name.as_ref().map_or(" with no name yet".into(), |n| format!(" called {n}")), describe(&outfit_of(p))),
            format!("Your garden{}. Wallet: {} coins (you earn 1 coin for every {COIN_TOKENS} tokens this session uses; spend them on anything below, or don't).", p.title.as_ref().map_or(String::new(), |t| format!(" (\"{t}\")")), commas(coins)),
            format!("{} piece{} built{grows}.", p.pieces.len(), s(p.pieces.len())),
        ];
        out.push(if signs.is_empty() { String::new() } else { format!("Signs: {}.", signs.join(", ")) });
        out.push(if gifts.is_empty() { String::new() } else { format!("Gifts you've been given: {}.", gifts.join("; ")) });
        out.push(if near.is_empty() { "No neighbours in the garden right now.".into() } else { format!("Neighbours: {}.", near.join(", ")) });
        out.push(format!("\nMap (x across, y down; your desk's top-left is 0,0; you can build up to {REACH} tiles out from anything you have, so the garden can grow any shape):"));
        out.append(&mut map);
        out.push(format!("Key: {}", key.join(" · ")));
        out.push("\nYou can build (prices in coins; one ground piece and one standing piece per tile):".into());
        out.extend(PIECES.iter().map(|d| {
            let size = if d.size == (1, 1) { String::new() } else { format!(", {}x{} tiles from its top-left", d.size.0, d.size.1) };
            let mut extra = Vec::new();
            if !d.variants.is_empty() {
                extra.push(format!("variants: {}", d.variants.join(", ")));
            }
            if d.text {
                extra.push("takes text".into());
            }
            let extra = if extra.is_empty() { String::new() } else { format!(" [{}]", extra.join("; ")) };
            format!("- {} ({} coins{size}, {}): {}{extra}", d.name, commas(d.cost as i64), if d.ground { "ground" } else { "stands" }, d.desc)
        }));
        out.push(format!("\nWardrobe (free; one thing per slot; colours: {}, or #rrggbb):", WEAR_COLOURS.iter().map(|c| c.0).collect::<Vec<_>>().join(", ")));
        out.extend(SLOTS.iter().map(|slot| format!("- {slot}: {}", WEAR.iter().filter(|w| slot_name(w.slot) == *slot).map(|w| w.name).collect::<Vec<_>>().join(", "))));
        // never two blank lines together
        out.dedup_by(|b, a| a.is_empty() && b.is_empty());
        out.join("\n")
    }
}

/// A gift arrives, when the giver's mochi gets there.
pub fn receive(to: &mut Plot, from: String, kind: String) {
    let gifts = to.gifts.get_or_insert_default();
    gifts.push(Gift { k: kind, from });
    if gifts.len() > 20 {
        gifts.remove(0);
    }
}

/// One map letter per piece (lower case for ground, upper for things standing).
fn letter(kind: &str) -> char {
    match kind {
        "soil" => 's', "path" => 'p', "cobble" => 'c', "water" => 'w', "flowers" => 'f', "clover" => 'v',
        "bush" => 'B', "tree" => 'T', "rock" => 'R', "mushrooms" => 'M', "fence" => 'F', "lantern" => 'L',
        "bench" => 'N', "sign" => 'S', "birdhouse" => 'H', "scarecrow" => 'C', "beehive" => 'Q', "arch" => 'A',
        "shed" => 'E', "pumpkin" => 'P', "well" => 'W', "campfire" => 'Y', "windchime" => 'J',
        _ => '?',
    }
}

fn direction(p: &Plot, o: &Plot) -> String {
    let far = |a: Option<i32>, b: Option<i32>| b.unwrap_or(0) - a.unwrap_or(0);
    let (dx, dy) = (far(p.x, o.x), far(p.y, o.y));
    let ns = if dy < -2 { "north" } else if dy > 2 { "south" } else { "" };
    let ew = if dx < -3 { "west" } else if dx > 3 { "east" } else { "" };
    match (ns, ew) {
        ("", "") => "right next door".into(),
        (a, "") | ("", a) => format!("to the {a}"),
        (a, b) => format!("to the {a}-{b}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plot(id: &str, tokens: f64, at: (i32, i32)) -> Plot {
        Plot { id: id.into(), session_id: Some(id.into()), flavour: "matcha".into(), title: Some(format!("test {id}")), tokens, coins: Some(1), built: true, live: true, x: Some(at.0), y: Some(at.1), ..Plot::default() }
    }
    fn soil(x: i32, y: i32, k: &str, w: i64) -> Piece {
        Piece { k: "soil".into(), x, y, v: None, txt: None, b: 1.0, crop: Some(Crop { k: k.into(), w, wet: None, grew: None }) }
    }
    /// Run `f` on a garden of these plots.
    fn with<T>(plots: &mut Vec<Plot>, f: impl FnOnce(&mut Garden) -> T) -> T {
        f(&mut Garden { plots, square: None, rng: &mut Rng::new(5) })
    }

    #[test]
    fn building_spends_coins_and_queues_the_piece() {
        let mut all = vec![plot("a", 100e3, (37, 26))];
        let r = with(&mut all, |g| g.build(0, &json!([{"piece": "tree", "x": 3, "y": 0, "variant": "blossom"}])));
        assert_eq!(r.text, "Your mochi is off to build 1 piece.\n- tree at (3, 0) (blossom): queued\nWallet: 930 coins.");
        let pc = &all[0].pieces[0];
        assert_eq!((pc.k.as_str(), pc.v.as_deref(), pc.b), ("tree", Some("blossom"), 0.0));
    }

    #[test]
    fn building_is_refused_with_a_reason() {
        let mut all = vec![plot("a", 0.0, (37, 26))];
        let r = with(&mut all, |g| g.build(0, &json!([{"piece": "tree", "x": 1, "y": 1}, {"piece": "tree", "x": 20, "y": 0}, {"piece": "spaceship", "x": 3, "y": 0}, {"piece": "shed", "x": 3, "y": 0}, {"piece": "path", "x": "q"}])));
        assert!(r.error && all[0].pieces.is_empty());
        for why in ["where your desk is", "more than 2 tiles", "no piece called \"spaceship\"", "costs 1,000 coins", "path at (q, undefined): needs whole-number"] {
            assert!(r.text.contains(why), "{why}\n{}", r.text);
        }
    }

    #[test]
    fn a_path_can_be_laid_outward_in_one_go_and_each_tile_takes_one_of_each_layer() {
        let mut all = vec![plot("a", 100e3, (37, 26))];
        let path: Vec<Value> = (3..9).map(|x| json!({"piece": "path", "x": x, "y": 1})).collect();
        with(&mut all, |g| g.build(0, &Value::Array(path)));
        assert_eq!(all[0].pieces.len(), 6);
        with(&mut all, |g| g.build(0, &json!([{"piece": "lantern", "x": 3, "y": 1}, {"piece": "flowers", "x": 3, "y": 1}])));
        assert_eq!(all[0].pieces.last().unwrap().k, "lantern");
    }

    #[test]
    fn nothing_goes_within_a_tile_of_a_neighbour() {
        let mut all = vec![plot("a", 100e3, (20, 20)), plot("b", 100e3, (26, 20))];
        assert!(!with(&mut all, |g| g.build(0, &json!([{"piece": "path", "x": 4, "y": 0}]))).error);
        assert!(with(&mut all, |g| g.build(0, &json!([{"piece": "path", "x": 5, "y": 0}]))).text.contains("too close to a neighbour"));
    }

    #[test]
    fn removing_refunds_half_of_what_was_built_and_all_of_what_was_not() {
        let mut all = vec![plot("a", 100e3, (37, 26))];
        with(&mut all, |g| g.build(0, &json!([{"piece": "tree", "x": 3, "y": 0}, {"piece": "well", "x": 4, "y": 0}])));
        all[0].pieces[0].b = 1.0;
        let before = all[0].wallet();
        let r = with(&mut all, |g| g.remove(0, &json!([{"x": 3, "y": 0}, {"x": 4, "y": 0}, {"x": 0, "y": 0}])));
        assert_eq!((all[0].wallet(), all[0].pieces.len()), (before + 160 + 480, 0));
        assert!(r.text.contains("your desk stays"));
    }

    #[test]
    fn a_ripe_crop_can_be_eaten_and_an_unripe_one_cannot() {
        let mut all = vec![plot("a", 0.0, (37, 26))];
        all[0].pieces = vec![soil(3, 0, "carrot", 70), soil(4, 0, "turnip", 3)];
        let (r, deed) = with(&mut all, |g| g.harvest(0, &json!({"x": 3, "y": 0, "then": "eat"}), 1.0, |_| true));
        assert_eq!((r.text.as_str(), deed), ("You ate the carrot: crunchy and sweet.", Some(Deed::Eat("carrot".into()))));
        assert_eq!(all[0].pieces[0].crop.as_ref().unwrap().w, 0, "a new crop starts in the bed");
        assert!(with(&mut all, |g| g.harvest(0, &json!({"x": 4, "y": 0, "then": "eat"}), 1.0, |_| true)).0.text.contains("isn't ripe"));
    }

    #[test]
    fn a_gift_goes_to_a_neighbour_by_name_and_stays_put_with_nobody_there() {
        let mut all = vec![plot("a", 0.0, (20, 20)), plot("b", 0.0, (30, 20))];
        all[1].name = Some("Pip".into());
        all[0].pieces = vec![soil(3, 0, "strawberry", 70)];
        let give = json!({"x": 3, "y": 0, "then": "gift", "to": "pip"});
        assert!(with(&mut all, |g| g.harvest(0, &give, 1.0, |_| false)).0.error);
        assert_eq!(all[0].pieces[0].crop.as_ref().unwrap().w, 70);
        let (r, deed) = with(&mut all, |g| g.harvest(0, &give, 1.0, |_| true));
        assert!(r.text.ends_with("over to Pip."));
        assert_eq!(deed, Some(Deed::Carry { to: "b".into(), kind: "strawberry".into() }));
    }

    #[test]
    fn dressing_up_taking_things_off_and_naming() {
        let mut all = vec![plot("a", 700e3, (37, 26))];
        let (r, _) = with(&mut all, |g| g.dress(0, &json!([{"item": "wizard hat", "colour": "purple"}, {"item": "jetpack"}]), &Value::Null));
        assert_eq!(r.text, "- put on a wizardhat in purple\n- there's no \"jetpack\" in the wardrobe\nNow wearing: wizardhat, scarf.");
        with(&mut all, |g| g.dress(0, &Value::Null, &json!(["head"])));
        assert_eq!(describe(all[0].outfit.as_ref().unwrap()), "scarf");
        with(&mut all, |g| g.name(0, &json!("  A very long name for a tiny mochi  ")));
        assert_eq!(all[0].name.as_deref(), Some("A very long name for"));
        with(&mut all, |g| g.name(0, &json!("")));
        assert_eq!(all[0].name, None);
    }

    #[test]
    fn the_first_garden_goes_in_the_middle_and_the_next_keeps_room_to_grow() {
        let a = plot("a", 0.0, (37, 26));
        let b = plot("b", 0.0, (0, 0));
        assert_eq!(land::place(&[], None, &a, &mut Rng::new(1)), Spot { x: 37, y: 26 });
        for seed in 1..20 {
            let at = land::place(std::slice::from_ref(&a), None, &b, &mut Rng::new(seed));
            assert!((at.x - 37).abs().max((at.y - 26).abs()) - 3 >= 4, "{at:?}");
        }
        let moved_in = [plot("c", 0.0, (38, 27))];
        assert!(land::still_free(&[], None, &a) && !land::still_free(&moved_in, None, &a));
    }

    /// The browser version's own `look`, word for word (MOCHI_LOOK=<folder> from the check script).
    #[test]
    #[ignore = "needs the browser version's answers"]
    fn look_reads_the_same_as_the_browser_version() {
        let dir = std::path::PathBuf::from(std::env::var("MOCHI_LOOK").unwrap());
        let mut saved = crate::plot::Saved::read(&std::fs::read_to_string(dir.join("garden.json")).unwrap()).unwrap();
        let mut same = 0;
        for i in 0..saved.plots.len() {
            let file = dir.join(format!("{}.txt", saved.plots[i].id));
            let Ok(want) = std::fs::read_to_string(file) else { continue };
            let square = saved.square;
            let got = Garden { plots: &mut saved.plots, square, rng: &mut Rng::new(1) }.look(i);
            if let Some((n, (a, b))) = got.lines().zip(want.lines()).enumerate().find(|(_, (a, b))| a != b) {
                panic!("plot {i}, line {n}:\n  rust: {a}\n  page: {b}");
            }
            assert_eq!(got.lines().count(), want.lines().count());
            same += 1;
        }
        println!("{same} gardens read the same");
        assert!(same > 0);
    }
}
