//! Draws a saved garden to a PNG and times it, for the benchmark:
//!   cargo run --release -p mochi-core --example garden -- <garden.json> <out.png>
//! Five sessions busy the same way as in the browser version's run, 600 frames a round.
use mochi_core::plot::{Activity, Bubble, Saved};
use mochi_core::{life::World, scene::Scene, usage::Usage};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let saved = Saved::read(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let mut plots = saved.plots;
    for (i, p) in plots.iter_mut().enumerate() {
        (p.live, p.activity) = (true, if i % 4 == 0 { Activity::Working } else { Activity::Idle });
        p.bubble = [None, Some(Bubble::Ask), Some(Bubble::Done), None][i % 4];
        p.life.bank = 60000.0;
    }
    let pieces: usize = plots.iter().map(|p| p.pieces.len()).sum();
    let mut w = World::new(plots, saved.square, saved.week, Usage::default(), 4);
    w.resize((1050.0, 900.0), 2.0);
    let (mut scene, mut t) = (Scene::default(), 20.0);
    for round in 0..4 {
        let (frames, from) = (if round == 0 { 120 } else { 600 }, Instant::now());
        for _ in 0..frames {
            t += 1.0 / 30.0;
            w.update(1.0 / 30.0, t, 1.8e12);
            scene.draw(&w, t, 1.8e12);
        }
        if round > 0 {
            println!("garden round {round}: {:.3} ms a frame", from.elapsed().as_secs_f64() * 1e3 / frames as f64);
        }
    }
    let f = scene.frame.unwrap();
    println!("{} gardens, {pieces} pieces, {}x{} px in view, zoom {}", w.plots.len(), f.w, f.h, w.cam.zoom);
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&args[2]).unwrap()), f.w as u32, f.h as u32);
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(&f.px).unwrap();
}
