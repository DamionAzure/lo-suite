//! Frame-time benchmark of the real game: `cargo run --release -p cstlo-ring --example bench`
//! Plays into wave 1, then renders a camera that circles the dais (so walls, sprites, enemies and
//! the HUD are all in view), at a few resolutions.
use cstlo::{game::Game, input::Input, math::Vec2, render::Framebuffer};
use std::time::Instant;

fn warmed_up_game() -> Game {
    let mut g = Game::new(cstlo_ring::world::world()).unwrap();
    for _ in 0..(5 * 60) {
        g.step(1.0 / 60.0, &Input::default());
    }
    g
}

fn time(label: &str, g: &mut Game, w: usize, h: usize) {
    let mut fb = Framebuffer::new(w, h);
    let frame = |g: &mut Game, fb: &mut Framebuffer, f: usize| {
        let a = f as f64 * 0.1;
        g.set_view(Vec2::new(22.5 + 4.0 * (a * 0.5).cos(), 22.5 + 4.0 * (a * 0.5).sin()), (a * 57.3) % 360.0);
        g.render(fb);
    };
    for f in 0..20 {
        frame(g, &mut fb, f);
    }
    let frames = 150;
    let t = Instant::now();
    for f in 0..frames {
        frame(g, &mut fb, f);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!("{label:<28} {w:>4}x{h:<4} {ms:>7.2} ms  ({:>6.0} fps)", 1000.0 / ms);
}

fn main() {
    use cstlo::quality::Quality;
    let variants: [(&str, Option<Quality>); 4] = [
        ("ember ring (default)", None),
        ("  1 thread", Some(Quality::new().threads(1))),
        ("  1 thread, no cull/lod", Some(Quality::new().threads(1).cull(false).lod(false))),
        ("  high (4x AA)", Some(Quality::high())),
    ];
    for (name, q) in variants {
        for (w, h) in [(480, 270), (960, 540)] {
            let mut g = warmed_up_game();
            if let Some(q) = q.clone() {
                g.set_quality(q);
            }
            time(name, &mut g, w, h);
        }
    }
}
