//! The garden's sounds: which play when, the notes they're made of, and the thread that plays them.
//! No audio files: every sound is a few short tones and knocks.

use std::f64::consts::PI;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mochi_core::raster::hash;
use mochi_core::rng::Rng;
use mochi_core::{life, typefx};
use rune::{AudioOutput, AudioOutputError, AudioOutputSpec, AudioOutputState, SampleFormat};
use serde::{Deserialize, Serialize};

use crate::sessions::Chime;

/// What [ sound ] is set to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// only the ding when a session finishes
    Some,
    #[default]
    All,
    Mute,
}

impl Mode {
    pub fn next(self) -> Mode {
        match self {
            Mode::Some => Mode::All,
            Mode::All => Mode::Mute,
            Mode::Mute => Mode::Some,
        }
    }

    /// Its button's label and tip.
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Mode::Some => ("[ sound: some ]", "Only the ding when a session finishes. Click for all."),
            Mode::All => ("[ sound: all ]", "Everything: seed pops, typing, chimes. Click to mute."),
            Mode::Mute => ("[ sound: mute ]", "Muted. Click for just the ding when a session finishes."),
        }
    }
}

// Notes -------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Sine,
    Triangle,
    Square,
    /// no pitch: a knock, duller the lower its `freq`
    Noise,
}

/// One tone: it starts `at` seconds from now, swells for a moment and fades out over `dur`, and
/// its pitch slides to `slide` times where it began.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    freq: f64,
    at: f64,
    gain: f64,
    dur: f64,
    shape: Shape,
    slide: f64,
}

/// How long a note takes to swell (s), so it doesn't click; a knock is all click.
const SWELL: f64 = 0.005;
const KNOCK: f64 = 0.0006;
/// As good as silent.
const SILENT: f64 = 0.0001;
/// Overtones above this can't be heard, and would come back as false notes.
const HIGHEST: f64 = 20_000.0;

fn note(freq: f64, gain: f64, dur: f64, shape: Shape) -> Note {
    Note { freq, at: 0.0, gain, dur, shape, slide: 1.0 }
}

impl Note {
    fn at(self, at: f64) -> Note {
        Note { at, ..self }
    }
    fn slide(self, slide: f64) -> Note {
        Note { slide, ..self }
    }

    /// The sound itself, `t` seconds after it was asked for.
    fn sample(&self, t: f64) -> f64 {
        let t = t - self.at;
        if !(0.0..self.dur).contains(&t) {
            return 0.0;
        }
        let swell = if self.shape == Shape::Noise { KNOCK } else { SWELL };
        let loud = if t < swell { self.gain * t / swell } else { self.gain * (SILENT / self.gain).powf((t - swell) / (self.dur - swell)) };
        if self.shape == Shape::Noise {
            // a new value `freq` times a second, and a straight line between them
            let (at, k) = ((t * self.freq).floor() as i64, (t * self.freq).fract());
            let value = |i: i64| hash(i, self.freq as i64, 5) * 2.0 - 1.0;
            return loud * (value(at) * (1.0 - k) + value(at + 1) * k);
        }
        // the pitch slides for the first 60% of the note, then stays
        let (sliding, rate) = (t.min(self.dur * 0.6), self.slide.ln() / (self.dur * 0.6));
        let cycles = if rate == 0.0 { self.freq * t } else { self.freq * (((rate * sliding).exp() - 1.0) / rate + self.slide * (t - sliding)) };
        loud * self.shape.wave(cycles.fract() * 2.0 * PI, self.freq * self.slide.max(1.0))
    }
}

impl Shape {
    /// The wave at `phase`, from the overtones of `freq` that can be heard.
    fn wave(self, phase: f64, freq: f64) -> f64 {
        let odd = || (0..).map(|i| 2 * i + 1).take_while(|k| *k as f64 * freq < HIGHEST);
        match self {
            // made in `sample`: it has no pitch
            Shape::Noise => 0.0,
            Shape::Sine => phase.sin(),
            Shape::Triangle => 8.0 / (PI * PI) * odd().map(|k| if k % 4 == 1 { 1.0 } else { -1.0 } * (phase * k as f64).sin() / (k * k) as f64).sum::<f64>(),
            // a browser makes the square's ripples reach 1, not its flat top: hence not 4 / PI
            Shape::Square => 1.08 * odd().map(|k| (phase * k as f64).sin() / k as f64).sum::<f64>(),
        }
    }
}

// Which play --------------------------------------------------------------------------------------

/// Pentatonic, so any run of pops sounds pleasant; each flavour has its own key.
const POPS: [f64; 6] = [523.25, 587.33, 659.25, 783.99, 880.0, 1046.5];
const KEYS: [f64; 8] = [1.0, 1.122, 0.891, 1.26, 0.794, 1.059, 0.944, 1.189];

/// The same sound isn't made again this soon (s): a fountain of seeds is a patter, not a buzz.
const POP_GAP: f64 = 0.038;
const BLOOM_GAP: f64 = 0.3;
const CLACK_GAP: f64 = 0.055;
const CLICK_GAP: f64 = 0.045;

/// Decides what's heard.
pub struct Sounds {
    popped: f64,
    bloomed: f64,
    clacked: f64,
    clicked: f64,
    rng: Rng,
}

impl Default for Sounds {
    fn default() -> Sounds {
        Sounds { popped: -1.0, bloomed: -1.0, clacked: -1.0, clicked: -1.0, rng: Rng::new(7) }
    }
}

/// Is it time for this one again? If so, it is noted as made.
fn ready(last: &mut f64, now: f64, gap: f64) -> bool {
    let ready = now - *last >= gap;
    if ready {
        *last = now;
    }
    ready
}

/// A run of the same tone up a few notes.
fn run(notes: &[f64], step: f64, gain: f64, dur: f64, shape: Shape) -> Vec<Note> {
    notes.iter().enumerate().map(|(i, f)| note(*f, gain, dur, shape).at(i as f64 * step)).collect()
}

impl Sounds {
    /// `seen`: the window is up, so what happens in the garden can be heard.
    pub fn garden(&mut self, mode: Mode, seen: bool, s: life::Sound, now: f64) -> Vec<Note> {
        use life::Sound::*;
        use Shape::*;
        if mode != Mode::All || !seen && !matches!(s, Streak(_) | Gift) {
            return vec![];
        }
        match s {
            Seed { flavour, high, effort } if ready(&mut self.popped, now, POP_GAP) => {
                let f = self.rng.pick(&POPS) * KEYS[flavour] * if high { 2.0 } else { 1.0 };
                vec![note(f, 0.03 / (1.0 + effort / 12.0), 0.09, Triangle).slide(0.82)]
            }
            Bloom if ready(&mut self.bloomed, now, BLOOM_GAP) => vec![note(1567.98, 0.025, 0.25, Sine), note(2093.0, 0.02, 0.3, Sine).at(0.06)],
            Key if ready(&mut self.clacked, now, CLACK_GAP) => vec![note(1500.0 + self.rng.next() * 600.0, 0.012, 0.025, Square).slide(0.5)],
            Seed { .. } | Bloom | Key => vec![],
            Bell => vec![note(2637.0, 0.028, 0.6, Sine)],
            Streak(level) => run(&[523.25, 659.25, 783.99, 1046.5, 1318.5][..(2 + level as usize).min(5)], 0.07, 0.045, 0.3, Triangle),
            Dig { wood: true } => vec![note(520.0, 0.035, 0.07, Square).slide(0.6)],
            Dig { wood: false } => vec![note(160.0 + self.rng.next() * 40.0, 0.035, 0.07, Triangle).slide(0.6)],
            Gift => run(&DING, 0.11, 0.07, 0.35, Sine),
            Throw => vec![note(440.0, 0.04, 0.18, Triangle).slide(2.2)],
            Merge => vec![note(1046.5, 0.04, 0.2, Triangle).slide(0.6), note(1568.0, 0.035, 0.3, Sine).at(0.08)],
        }
    }

    pub fn chime(&self, mode: Mode, c: Chime) -> Vec<Note> {
        match (c, mode) {
            (Chime::Done, Mode::Some | Mode::All) => run(&DING, 0.11, 0.07, 0.35, Shape::Sine),
            (Chime::Ask, Mode::All) => run(&[987.8, 783.99, 987.8], 0.11, 0.07, 0.35, Shape::Sine),
            (Chime::Harvest, Mode::All) => run(&[523.25, 659.25, 783.99, 1046.5, 1318.5, 1568.0], 0.09, 0.045, 0.4, Shape::Triangle),
            _ => vec![],
        }
    }

    pub fn typing(&mut self, mode: Mode, s: typefx::Sound, now: f64) -> Vec<Note> {
        use typefx::Sound::*;
        if mode != Mode::All {
            return vec![];
        }
        match s {
            // a typewriter: the snap of the type on paper, and the body of the machine under it
            Key if ready(&mut self.clicked, now, CLICK_GAP) => {
                let by = 0.88 + self.rng.next() * 0.24;
                vec![note(9000.0 * by, 0.045, 0.016, Shape::Noise), note(2300.0 * by, 0.03, 0.03, Shape::Noise), note(230.0 * by, 0.035, 0.045, Shape::Triangle).slide(0.6)]
            }
            Space if ready(&mut self.clicked, now, CLICK_GAP) => vec![note(1500.0, 0.03, 0.03, Shape::Noise), note(140.0, 0.045, 0.06, Shape::Triangle).slide(0.6)],
            Key | Space => vec![],
            Bell => vec![note(2637.0, 0.016, 0.4, Shape::Sine)],
            // the carriage runs back over its teeth and stops
            Send => (0..7).map(|i| note(5200.0 - i as f64 * 260.0, 0.02, 0.012, Shape::Noise).at(i as f64 * 0.017)).chain([note(1800.0, 0.045, 0.04, Shape::Noise).at(0.125), note(120.0, 0.05, 0.08, Shape::Triangle).slide(0.6).at(0.125)]).collect(),
        }
    }
}

const DING: [f64; 2] = [880.0, 1318.5];

// Playing them ------------------------------------------------------------------------------------

/// The notes sounding right now, each with the frame it was asked for at.
#[derive(Default)]
struct Mix(Vec<(Option<u64>, Note)>);

impl Mix {
    fn add(&mut self, notes: Vec<Note>) {
        self.0.extend(notes.into_iter().map(|n| (None, n)));
    }

    /// The next stretch of sound, starting at `frame`, the same on every channel.
    fn fill(&mut self, out: &mut [f32], frame: u64, rate: u32, channels: usize) {
        self.0.iter_mut().for_each(|(from, _)| { from.get_or_insert(frame); });
        let since = |from: Option<u64>, frame: u64| frame.saturating_sub(from.unwrap_or(frame)) as f64 / rate as f64;
        for (i, s) in out.chunks_mut(channels).enumerate() {
            let sum: f64 = self.0.iter().map(|(from, n)| n.sample(since(*from, frame + i as u64))).sum();
            s.fill(sum.clamp(-1.0, 1.0) as f32);
        }
        let end = frame + (out.len() / channels) as u64;
        self.0.retain(|(from, n)| since(*from, end) < n.at + n.dur);
    }
}

/// With nothing to play for this long, the audio device is let go.
const REST: Duration = Duration::from_secs(10);

/// Plays notes on a thread of its own: opening the device can take a moment.
pub struct Speaker(Sender<Vec<Note>>);

impl Speaker {
    pub fn new() -> Speaker {
        let (to, notes) = channel();
        std::thread::spawn(move || {
            // asleep, with no device open, until there's something to play
            while let Ok(first) = notes.recv() {
                if let Err(e) = play(first, &notes, REST, AudioOutput::open) {
                    eprintln!("mochi garden: no sound: {e}");
                    std::thread::sleep(REST); // no device: don't ask again for every seed
                    while notes.try_recv().is_ok() {}
                }
            }
        });
        Speaker(to)
    }

    pub fn play(&self, notes: Vec<Note>) {
        let _ = self.0.send(notes);
    }
}

/// Open the device, and play until it has been quiet for `rest`.
fn play(first: Vec<Note>, more: &Receiver<Vec<Note>>, rest: Duration, open: impl Fn(AudioOutputSpec) -> Result<AudioOutput, AudioOutputError>) -> Result<(), AudioOutputError> {
    let mix = Arc::new(Mutex::new(Mix::default()));
    mix.lock().unwrap().add(first);
    let playing = mix.clone();
    let spec = AudioOutputSpec::new(SampleFormat::F32, 48_000, 2).negotiate_format(true).app_name("Mochi Garden").on_render(move |out, at| {
        let channels = at.channels() as usize;
        playing.lock().unwrap().fill(out, at.frame_index(), at.sample_rate(), channels);
        out.len() / channels
    });
    let out = open(spec)?;
    out.play();
    loop {
        match more.recv_timeout(rest) {
            // unplugged: the next note opens whatever there is then
            Ok(_) if matches!(out.state(), AudioOutputState::DeviceLost(_)) => return Ok(()),
            Ok(notes) => mix.lock().unwrap().add(notes),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: life::Sound = life::Sound::Seed { flavour: 0, high: false, effort: 0.0 };
    const GARDEN: [life::Sound; 10] = {
        use life::Sound::*;
        [SEED, Bloom, Streak(1), Dig { wood: true }, Dig { wood: false }, Gift, Throw, Merge, Key, Bell]
    };
    const TYPING: [typefx::Sound; 4] = [typefx::Sound::Key, typefx::Sound::Space, typefx::Sound::Bell, typefx::Sound::Send];

    /// What the notes sound like, as the device would be given it, 10 ms at a time.
    fn render(notes: Vec<Note>) -> Vec<f32> {
        let mut m = Mix::default();
        m.add(notes);
        let mut out = vec![];
        while !m.0.is_empty() {
            let mut some = [0.0; 960];
            m.fill(&mut some, out.len() as u64, 48_000, 2);
            assert!(some.chunks(2).all(|s| s[0] == s[1]));
            out.extend(some.iter().step_by(2));
        }
        out
    }
    fn peak(s: &[f32]) -> f32 {
        s.iter().fold(0.0, |a, b| a.max(b.abs()))
    }
    /// Its pitch, from how often it crosses zero on the way up.
    fn pitch(s: &[f32]) -> f64 {
        s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f64 * 48_000.0 / s.len() as f64
    }

    #[test]
    fn some_keeps_only_the_ding_and_mute_keeps_nothing() {
        for (mode, heard) in [(Mode::Mute, 0), (Mode::Some, 1), (Mode::All, 17)] {
            let mut n = 0;
            for g in GARDEN {
                n += !Sounds::default().garden(mode, true, g, 1.0).is_empty() as usize;
            }
            for c in [Chime::Ask, Chime::Done, Chime::Harvest] {
                n += !Sounds::default().chime(mode, c).is_empty() as usize;
            }
            for s in TYPING {
                n += !Sounds::default().typing(mode, s, 1.0).is_empty() as usize;
            }
            assert_eq!(n, heard, "{mode:?}");
        }
        assert!(!Sounds::default().chime(Mode::Some, Chime::Done).is_empty());
        assert_eq!([Mode::Some, Mode::All, Mode::Mute].map(Mode::next), [Mode::All, Mode::Mute, Mode::Some]);
        assert_eq!(serde_json::to_string(&Mode::Mute).unwrap(), "\"mute\"");
    }

    #[test]
    fn a_hidden_garden_is_quiet_but_a_streak_and_a_gift_still_sound() {
        let heard: Vec<_> = GARDEN.into_iter().filter(|g| !Sounds::default().garden(Mode::All, false, *g, 1.0).is_empty()).collect();
        assert_eq!(heard, [life::Sound::Streak(1), life::Sound::Gift]);
    }

    /// The shortest wait between two that are heard, asking for one every millisecond (ms).
    fn gap(mut ask: impl FnMut(f64) -> Vec<Note>) -> usize {
        let heard: Vec<usize> = (0..1000).filter(|ms| !ask(*ms as f64 / 1000.0).is_empty()).collect();
        heard.windows(2).map(|w| w[1] - w[0]).min().unwrap()
    }

    #[test]
    fn a_fountain_of_seeds_is_a_patter_not_a_buzz() {
        let mut s = Sounds::default();
        assert!((38..=39).contains(&gap(|t| s.garden(Mode::All, true, SEED, t))));
        assert!((300..=301).contains(&gap(|t| s.garden(Mode::All, true, life::Sound::Bloom, t))));
        assert!((55..=56).contains(&gap(|t| s.garden(Mode::All, true, life::Sound::Key, t))));
        // letters and spaces share one limit
        let mut n = 0;
        let mut either = || { n += 1; if n % 2 == 0 { typefx::Sound::Key } else { typefx::Sound::Space } };
        assert!((45..=46).contains(&gap(|t| s.typing(Mode::All, either(), t))));
    }

    #[test]
    fn each_flavour_pops_in_its_own_key_an_octave_up_on_a_hot_streak() {
        let pop = |flavour, high, effort| Sounds::default().garden(Mode::All, true, life::Sound::Seed { flavour, high, effort }, 1.0)[0];
        let base = pop(0, false, 0.0);
        assert!(POPS.contains(&base.freq));
        assert_eq!((pop(3, false, 0.0).freq, pop(0, true, 0.0).freq), (base.freq * 1.26, base.freq * 2.0));
        assert_eq!((base.gain, pop(0, false, 12.0).gain), (0.03, 0.015), "a mochi hard at work pops softer");
        let streak = |level| Sounds::default().garden(Mode::All, true, life::Sound::Streak(level), 1.0).len();
        assert_eq!([1, 2, 3].map(streak), [3, 4, 5]);
    }

    #[test]
    fn a_ding_is_two_clear_notes_that_swell_and_fade() {
        let s = render(Sounds::default().chime(Mode::Some, Chime::Done));
        assert_eq!(s.len(), 22_080, "0.46 s");
        assert!((0.06..0.08).contains(&peak(&s)), "{}", peak(&s));
        assert!((pitch(&s[480..4800]) - 880.0).abs() < 15.0, "{}", pitch(&s[480..4800]));
        assert!((pitch(&s[9600..19_200]) - 1318.5).abs() < 15.0, "{}", pitch(&s[9600..19_200]));
        assert!(s[0] == 0.0 && peak(&s[..24]) < 0.02 && peak(&s[21_600..]) < 0.001);
    }

    #[test]
    fn a_whoop_slides_up_and_a_seed_down() {
        let throw = render(Sounds::default().garden(Mode::All, true, life::Sound::Throw, 1.0));
        assert!(pitch(&throw[..960]) < 560.0 && (pitch(&throw[5760..8160]) - 968.0).abs() < 25.0, "{} {}", pitch(&throw[..960]), pitch(&throw[5760..8160]));
        let seed = render(Sounds::default().garden(Mode::All, true, SEED, 1.0));
        assert!(pitch(&seed[2592..]) < pitch(&seed[..960]));
    }

    #[test]
    fn every_sound_is_smooth_quiet_and_soon_over() {
        let mut all: Vec<_> = GARDEN.iter().map(|g| render(Sounds::default().garden(Mode::All, true, *g, 1.0))).collect();
        all.extend([Chime::Ask, Chime::Harvest].map(|c| render(Sounds::default().chime(Mode::All, c))));
        all.extend(TYPING.map(|s| render(Sounds::default().typing(Mode::All, s, 1.0))));
        for s in &all {
            assert!((0.005..0.12).contains(&peak(s)), "{}", peak(s));
            assert!(s.len() < 48_000 && s[0] == 0.0 && s.last().unwrap().abs() < 0.001);
        }
        // a square and a triangle reach what was asked of them, however few overtones fit
        assert!((0.9..1.1).contains(&(0..100).map(|i| Shape::Square.wave(i as f64 / 50.0 * PI, 520.0)).fold(0.0, f64::max)));
        assert!((0.95..1.01).contains(&(0..100).map(|i| Shape::Triangle.wave(i as f64 / 50.0 * PI, 523.0)).fold(0.0, f64::max)));
    }

    #[test]
    fn the_device_is_let_go_once_it_is_quiet() {
        let (to, notes) = channel();
        let opened = std::cell::Cell::new(0);
        let silent = |spec| { opened.set(opened.get() + 1); AudioOutput::open_silent(spec) };
        to.send(Sounds::default().chime(Mode::All, Chime::Ask)).unwrap();
        let from = std::time::Instant::now();
        play(Sounds::default().chime(Mode::All, Chime::Done), &notes, Duration::from_millis(60), silent).unwrap();
        assert!(from.elapsed() >= Duration::from_millis(60) && notes.try_recv().is_err() && opened.get() == 1);
        let none = play(vec![], &notes, REST, |_| Err(AudioOutputError::Unsupported));
        assert!(none.is_err());
    }
}
