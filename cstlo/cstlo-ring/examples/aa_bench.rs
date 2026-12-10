//! Adaptive vs uniform anti-aliasing on the real game: `cargo run --release -p cstlo-ring --example aa_bench`
use cstlo::{game::Game, input::Input, math::Vec2, quality::{Aa, AaEdges, Quality}, render::Framebuffer};
use std::time::Instant;

fn game(aa: Aa, adaptive: bool, edges: AaEdges) -> Game {
    let mut g = Game::new(cstlo_ring::world::world()).unwrap();
    for _ in 0..(5 * 60) {
        g.step(1.0 / 60.0, &Input::default());
    }
    g.set_quality(Quality::new().aa(aa).adaptive_aa(adaptive).aa_edges(edges).threads(1));
    g
}

fn frame(g: &mut Game, fb: &mut Framebuffer, f: usize) {
    let a = f as f64 * 0.1;
    g.set_view(Vec2::new(22.5 + 4.0 * (a * 0.5).cos(), 22.5 + 4.0 * (a * 0.5).sin()), (a * 57.3) % 360.0);
    g.render(fb);
}

fn main() {
    let (w, h) = (320, 180);
    println!("Ember Ring {w}x{h}, 1 thread, camera circling the dais (average of several frames).");
    println!("error = mean |difference| from UNIFORM supersampling at the same level (R+G+B, 0-765)\n");
    println!("{:<6} {:<10} {:>10} {:>10} {:>8} {:>8} {:>9}", "level", "selection", "uniform", "adaptive", "speedup", "tiles", "mean err");
    for aa in [Aa::X4, Aa::X16, Aa::X64] {
        let frames = if aa == Aa::X64 { 3 } else { 10 };
        for (label, edges) in [("contrast", AaEdges::Contrast), ("geometry", AaEdges::Geometry)] {
            let (mut gu, mut ga) = (game(aa, false, edges), game(aa, true, edges));
            let (mut fu, mut fa) = (Framebuffer::new(w, h), Framebuffer::new(w, h));
            let (mut tu, mut ta, mut err, mut refined, mut total) = (0.0, 0.0, 0.0, 0usize, 0usize);
            for f in 0..frames {
                let t = Instant::now();
                frame(&mut gu, &mut fu, f * 3);
                tu += t.elapsed().as_secs_f64();
                let t = Instant::now();
                frame(&mut ga, &mut fa, f * 3);
                ta += t.elapsed().as_secs_f64();
                let s = ga.render_stats();
                refined += s.aa_tiles_refined;
                total += s.aa_tiles_total;
                err += fu.pixels().iter().zip(fa.pixels()).map(|(p, q)| ((p.0 as i32 - q.0 as i32).abs() + (p.1 as i32 - q.1 as i32).abs() + (p.2 as i32 - q.2 as i32).abs()) as f64).sum::<f64>() / (w * h) as f64;
            }
            let n = frames as f64;
            println!("{:<6} {:<10} {:>8.1}ms {:>8.1}ms {:>7.1}x {:>7.0}% {:>9.2}", format!("{aa:?}"), label, tu / n * 1000.0, ta / n * 1000.0, tu / ta, 100.0 * refined as f64 / total as f64, err / n);
        }
    }
}
