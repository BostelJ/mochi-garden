//! Draws a saved garden to a PNG, and times it: cargo run --release --example garden -- <garden.json> <out.png> [five% used] [week% used]
use mochi_core::{life::World, plot::{Activity, Bubble, Saved}, scene::Scene, usage::Usage};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let saved = Saved::read(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let used = |i: usize, or: f64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let mut plots: Vec<_> = saved.plots.into_iter().filter(|p| p.x.is_some() && (!p.away || saved.open.len() < 2)).collect();
    for (i, p) in plots.iter_mut().enumerate() {
        (p.live, p.activity) = (true, if i % 2 == 0 { Activity::Working } else { Activity::Idle });
        p.bubble = [None, Some(Bubble::Done), None, Some(Bubble::Ask)][i % 4];
        p.life.bank = 6000.0;
    }
    let (ms, later) = (1.8e12, 1.8e9 + 9e3);
    let mut usage = Usage::default();
    usage.report(Some((used(3, 35.0), Some(later))), Some((used(4, 15.0), Some(later * 2.0))), "a", 1.8e9, 0.0);
    let mut w = World::new(plots, saved.square, saved.week, usage, 4);
    w.resize((1050.0, 900.0), 2.0);
    let mut scene = Scene::default();
    let steps = 240;
    let (mut moving, mut drawing) = (0.0, 0.0);
    for n in 1..=steps {
        let t = 20.0 + n as f64 / 30.0;
        let a = std::time::Instant::now();
        w.update(1.0 / 30.0, t, ms);
        let b = std::time::Instant::now();
        scene.draw(&w, t, ms);
        moving += (b - a).as_secs_f64();
        drawing += b.elapsed().as_secs_f64();
    }
    let f = scene.frame.unwrap();
    println!("{} gardens, {} pieces, {}x{} px: move {:.3} ms, draw {:.3} ms a frame", w.plots.len(), w.plots.iter().map(|p| p.pieces.len()).sum::<usize>(), f.w, f.h, moving * 1e3 / steps as f64, drawing * 1e3 / steps as f64);
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&args[2]).unwrap()), (f.w * 3) as u32, (f.h * 3) as u32);
    e.set_color(png::ColorType::Rgba);
    let big: Vec<u8> = (0..f.h * 3).flat_map(|y| (0..f.w * 3).flat_map(move |x| [x / 3, y / 3])).collect::<Vec<i32>>().chunks(2).flat_map(|c| { let i = ((c[1] * f.w + c[0]) * 4) as usize; [f.px[i], f.px[i + 1], f.px[i + 2], 255] }).collect();
    e.write_header().unwrap().write_image_data(&big).unwrap();
}
