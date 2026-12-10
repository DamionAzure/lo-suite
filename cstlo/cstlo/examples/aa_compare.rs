//! Adaptive vs uniform supersampling: time, how much of the frame was redrawn, and how far the picture
//! is from the uniform one. `cargo run --release -p cstlo --example aa_compare [W H]`
use cstlo::game::Game;
use cstlo::level::{Facing, Level, Room};
use cstlo::material::Material;
use cstlo::prelude::*;
use cstlo::render::Framebuffer;
use cstlo::sprite::SpriteKind;
use std::time::Instant;

fn scene() -> Level {
    let mut l = Level::new("AA", 64, 16)
        .room(Room::new("Hall", 1, 1, 62, 14).walls(Material::Brick).floor(Material::Checker))
        .spawn(3.5, 8.5, Facing::East);
    for i in 0..9 {
        let x = 8 + i * 6;
        l = l.block(x, 4, Material::Marble).block(x, 12, Material::Marble).sprite(SpriteKind::Barrel, x, 8);
    }
    l
}

fn game(rast: RasterizerKind, aa: Aa, adaptive: bool, threads: usize) -> Game {
    let mut w = World::new("S").level(scene()).rasterizer(rast).quality(Quality::new().aa(aa).adaptive_aa(adaptive).threads(threads));
    if rast == RasterizerKind::Triangles {
        w = w.camera(CameraMode::ThirdPerson { distance: 3.2, height: 1.4 });
    }
    Game::new(w).unwrap()
}

fn main() {
    let a: Vec<usize> = std::env::args().skip(1).filter_map(|s| s.parse().ok()).collect();
    let (w, h) = (a.first().copied().unwrap_or(240), a.get(1).copied().unwrap_or(135));
    println!("{w}x{h} window, 1 thread. error = adaptive vs uniform at the same level (sum of R+G+B differences per pixel)\n");
    println!("{:<10} {:<6} {:>10} {:>10} {:>8} {:>10} {:>9} {:>9}", "renderer", "level", "uniform", "adaptive", "speedup", "tiles", "mean err", ">24 px");
    for (name, rast) in [("raycast", RasterizerKind::Raycast), ("triangles", RasterizerKind::Triangles)] {
        for aa in [Aa::X4, Aa::X16, Aa::X64] {
            let mut fu = Framebuffer::new(w, h);
            let mut fa = Framebuffer::new(w, h);
            let mut gu = game(rast, aa, false, 1);
            let mut ga = game(rast, aa, true, 1);
            // uniform at x64 is huge: render it once, not many times
            let reps = match aa { Aa::X4 => 6, Aa::X16 => 3, _ => 1 };
            let t = Instant::now();
            for _ in 0..reps { gu.render(&mut fu); }
            let tu = t.elapsed().as_secs_f64() * 1000.0 / reps as f64;
            let t = Instant::now();
            for _ in 0..reps { ga.render(&mut fa); }
            let ta = t.elapsed().as_secs_f64() * 1000.0 / reps as f64;
            let (mut sum, mut big) = (0u64, 0usize);
            for (p, q) in fu.pixels().iter().zip(fa.pixels()) {
                let d = (p.0 as i32 - q.0 as i32).abs() + (p.1 as i32 - q.1 as i32).abs() + (p.2 as i32 - q.2 as i32).abs();
                sum += d as u64;
                big += (d > 24) as usize;
            }
            let s = ga.render_stats();
            println!("{:<10} {:<6} {:>8.1}ms {:>8.1}ms {:>7.1}x {:>4}/{:<5} {:>9.3} {:>8.3}%", name, format!("{:?}", aa), tu, ta, tu / ta, s.aa_tiles_refined, s.aa_tiles_total, sum as f64 / (w * h) as f64, 100.0 * big as f64 / (w * h) as f64);
        }
    }
}
