//! Renders the same scene three ways and writes PPM images: `cargo run --release -p cstlo --example showcase -- out_dir`
//!   1. classic (no AA, no fog)   2. 4 samples per pixel + fog   3. triangle renderer, pitched, fog + 4 samples
use cstlo::game::Game;
use cstlo::level::{Facing, Level, Room};
use cstlo::material::Material;
use cstlo::prelude::*;
use cstlo::render::Framebuffer;
use cstlo::sprite::SpriteKind;

fn scene() -> Level {
    let mut l = Level::new("Showcase", 64, 16)
        .room(Room::new("Hall", 1, 1, 62, 14).walls(Material::Brick).floor(Material::Checker))
        .spawn(3.5, 8.5, Facing::East);
    for i in 0..9 {
        let x = 8 + i * 6;
        l = l.block(x, 4, Material::Marble).block(x, 12, Material::Marble).sprite(SpriteKind::Barrel, x, 8);
    }
    l
}

fn world(rast: RasterizerKind, q: Quality, fog: Option<Fog>) -> World {
    let light = fog.map_or(Lighting::new().half_distance(30.0), |f| Lighting::new().half_distance(30.0).fog(f));
    let mut w = World::new("S").level(scene()).rasterizer(rast).quality(q).lighting(light);
    if rast == RasterizerKind::Triangles {
        w = w.camera(CameraMode::ThirdPerson { distance: 3.2, height: 1.4 });
    }
    w
}

fn main() -> std::io::Result<()> {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let fog = Fog::exp2(Rgb(120, 130, 150), 0.055);
    let shots: [(&str, World); 3] = [
        ("1_classic", world(RasterizerKind::Raycast, Quality::new().lod(false), None)),
        ("2_aa_fog", world(RasterizerKind::Raycast, Quality::high(), Some(fog))),
        ("3_tris_aa_fog", world(RasterizerKind::Triangles, Quality::high(), Some(fog))),
    ];
    for (name, w) in shots {
        let mut g = Game::new(w).unwrap();
        g.set_view(cstlo::math::Vec2::new(3.5, 8.5), 0.0);
        let mut fb = Framebuffer::new(480, 270);
        g.render(&mut fb);
        let path = format!("{dir}/{name}.ppm");
        fb.write_ppm(&path)?;
        println!("{path}  {:?}", g.render_stats());
    }
    Ok(())
}
