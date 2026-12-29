//! Times the terminal on recorded output, for the benchmark:
//!   cargo run --release --example stream -- <file>
#[allow(dead_code)]
#[path = "../src/term.rs"]
mod term;

use std::time::Instant;
use term::{Size, Terminal};

fn main() {
    let bytes = std::fs::read(std::env::args().nth(1).expect("a file")).unwrap();
    let mb = bytes.len() as f64 / 1e6;
    for round in 1..=3 {
        let mut t = Terminal::blank(Size { cols: 100, rows: 40 });
        let from = Instant::now();
        bytes.chunks(16384).for_each(|c| t.feed(c));
        let s = from.elapsed().as_secs_f64();
        println!("terminal round {round}: {:.1} ms a MB, {:.0} MB/s", s * 1e3 / mb, mb / s);
        let from = Instant::now();
        let runs = (0..1000).map(|_| t.runs().len()).sum::<usize>() / 1000;
        println!("  reading the screen for a frame: {:.3} ms, {runs} runs", from.elapsed().as_secs_f64());
    }
}
