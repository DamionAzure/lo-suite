//! Frame-time benchmark: `cargo run --release -p cstlo --example bench`
//! Prints ms/frame for each rasterizer at a few resolutions, over a camera that spins in place
//! and walks (so culling and every code path get exercised), with the fps budgets for 60 / 144.
use cstlo::level::{Facing, Level, Room};
use cstlo::material::Material;
use cstlo::math::Vec2;
use cstlo::render::{Framebuffer, Rasterizer, Renderer, View};
use cstlo::raster::TriRenderer;
use cstlo::sprite::{Sprite, SpriteKind};
use cstlo::world::Lighting;
use cstlo::quality::Quality;
use std::time::Instant;

fn level() -> Level {
    let mut l = Level::new("bench", 48, 48)
        .room(Room::new("A", 1, 1, 14, 14).walls(Material::Brick).floor(Material::Stone))
        .room(Room::new("B", 17, 1, 14, 14).walls(Material::Metal).floor(Material::Checker))
        .room(Room::new("C", 1, 17, 14, 14).walls(Material::Marble).floor(Material::Wood))
        .room(Room::new("D", 17, 17, 30, 14).walls(Material::Stone).floor(Material::Stone))
        .room(Room::new("E", 33, 1, 14, 14).walls(Material::Brick).floor(Material::Stone))
        .door(15, 7).door(16, 7).door(7, 15).door(7, 16).door(24, 15).door(24, 16).door(40, 15).door(40, 16)
        .spawn(3.5, 3.5, Facing::East);
    for i in 0..40 {
        l = l.sprite(SpriteKind::Barrel, 2 + (i * 7) % 44, 2 + (i * 11) % 44);
    }
    l
}

fn bench(name: &str, r: &mut dyn Rasterizer, l: &Level, w: usize, h: usize, sprites: &[&Sprite]) {
    let mut fb = Framebuffer::new(w, h);
    let doors = vec![1.0; l.doors().len()];
    let frames = 120;
    let t = Instant::now();
    for f in 0..frames {
        let a = f as f64 * 0.12;
        let v = View { pos: Vec2::new(4.5 + (f as f64 * 0.05) % 8.0, 4.5), z: 0.5, yaw: a, pitch: 0.0, fov_deg: 66.0 };
        r.render(&mut fb, l, &v, sprites, &doors);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    println!("{name:<22} {w:>4}x{h:<4} {ms:>7.2} ms  ({:>6.0} fps)  60fps:{}  144fps:{}", 1000.0 / ms, if ms <= 16.6 { "ok " } else { "NO " }, if ms <= 6.94 { "ok" } else { "NO" });
}

fn main() {
    let l = level();
    let sprites: Vec<Sprite> = l.sprites().to_vec();
    let sp: Vec<&Sprite> = sprites.iter().collect();
    let variants: [(&str, Quality); 3] = [
        ("default", Quality::new().threads(1)),
        ("no-lod", Quality::new().threads(1).lod(false)),
        ("no-lod,no-cull", Quality::new().threads(1).lod(false).cull(false)),
    ];
    for (vn, q) in variants {
        println!("--- {vn}");
        for (w, h) in [(480, 270), (960, 540)] {
            let mut a = Renderer::new(&l, Lighting::new()).with_quality(&q);
            bench("raycast", &mut a, &l, w, h, &sp);
        }
        for (w, h) in [(480, 270), (960, 540)] {
            let mut b = TriRenderer::new(&l, Lighting::new()).with_quality(&q);
            bench("triangles", &mut b, &l, w, h, &sp);
        }
    }
}
