//! Window rendering: any rectangle of a virtual frame must equal that rectangle of a full render.

use cstlo::level::{Facing, Level, Room};
use cstlo::material::Material;
use cstlo::math::Vec2;
use cstlo::prelude::*;
use cstlo::raster::TriRenderer;
use cstlo::render::{Framebuffer, Rasterizer, Renderer, View, Window};
use cstlo::sprite::{Sprite, SpriteKind};
use cstlo::world::Lighting;

fn scene() -> Level {
    Level::new("w", 30, 14)
        .room(Room::new("West", 1, 1, 12, 12).walls(Material::Brick).floor(Material::Checker))
        .room(Room::new("East", 15, 1, 12, 12).walls(Material::Metal).floor(Material::Stone))
        .room(Room::new("Pillar", 5, 5, 2, 3).walls(Material::Marble))
        .sliding_door(13, 6)
        .door(14, 6)
        .sprite(SpriteKind::Barrel, 9, 4)
        .sprite(SpriteKind::Barrel, 9, 9)
        .sprite(SpriteKind::Barrel, 20, 6)
        .spawn(3.5, 6.5, Facing::East)
}

fn view(yaw: f64, pitch: f64) -> View {
    View { pos: Vec2::new(3.5, 6.5), z: 0.5, yaw, pitch, fov_deg: 66.0 }
}

fn windows(w: usize, h: usize) -> Vec<Window> {
    vec![
        (0, 0, 16, 16),
        (w - 16, 0, 16, 16),
        (0, h - 16, 16, 16),
        (w - 16, h - 16, 16, 16),
        (w / 2 - 8, h / 2 - 8, 16, 16),
        (w / 2 - 33, h / 2 + 3, 40, 7),
        (7, 3, 1, h - 6),
        (0, 0, w, 5),
    ]
}

fn check(mut r: Box<dyn Rasterizer>, label: &str, level: &Level, v: &View, doors: &[f64]) {
    let (w, h) = (192, 108);
    let sprites: Vec<&Sprite> = level.sprites().iter().collect();
    let mut full = Framebuffer::new(w, h);
    r.render(&mut full, level, v, &sprites, doors);
    let wins = windows(w, h);
    let mut seen = 0;
    r.render_windows(level, v, &sprites, doors, (w, h), &wins, &mut |win, px| {
        let (x0, y0, ww, wh) = win;
        assert_eq!(px.len(), ww * wh);
        for y in 0..wh {
            for x in 0..ww {
                assert_eq!(px[y * ww + x], full.get(x0 + x, y0 + y), "{label}: window {win:?} at ({x},{y})");
            }
        }
        seen += 1;
    });
    assert_eq!(seen, wins.len(), "{label}: every window delivered, in order");
}

fn both(q: Quality) -> [(&'static str, Box<dyn Rasterizer>); 2] {
    let l = scene();
    [
        ("raycast", Box::new(Renderer::new(&l, Lighting::new()).with_quality(&q))),
        ("triangles", Box::new(TriRenderer::new(&l, Lighting::new()).with_quality(&q))),
    ]
}

#[test]
fn a_window_equals_the_same_rectangle_of_a_full_render() {
    let l = scene();
    // Culling off so both sides draw exactly the same set of things; threads 1 and 4 must agree.
    for threads in [1, 4] {
        for (name, r) in both(Quality::new().cull(false).threads(threads)) {
            for doors in [vec![0.0], vec![1.0]] {
                for (yaw, pitch) in [(0.0, 0.0), (0.4, 0.0), (-0.3, -0.15), (1.2, 0.1)] {
                    check(
                        match name {
                            "raycast" => Box::new(Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(false).threads(threads))),
                            _ => Box::new(TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(false).threads(threads))),
                        },
                        &format!("{name} t{threads} yaw {yaw} pitch {pitch} doors {doors:?}"),
                        &l,
                        &view(yaw, pitch),
                        &doors,
                    );
                }
            }
            drop(r);
        }
    }
}

#[test]
fn windows_with_culling_on_still_match_the_full_render_closely() {
    // With culling on the full render may skip a sprite a window (which has no visible-tile record) would
    // keep: both draw it where it can be seen, so the pictures agree.
    let l = scene();
    for (name, mut r) in both(Quality::new().threads(2)) {
        let v = view(0.2, 0.0);
        let sprites: Vec<&Sprite> = l.sprites().iter().collect();
        let (w, h) = (192, 108);
        let mut full = Framebuffer::new(w, h);
        r.render(&mut full, &l, &v, &sprites, &[1.0]);
        let mut differ = 0;
        let mut total = 0;
        r.render_windows(&l, &v, &sprites, &[1.0], (w, h), &windows(w, h), &mut |(x0, y0, ww, wh), px| {
            for y in 0..wh {
                for x in 0..ww {
                    total += 1;
                    differ += (px[y * ww + x] != full.get(x0 + x, y0 + y)) as usize;
                }
            }
        });
        assert!(differ * 200 <= total, "{name}: {differ} of {total} differ");
    }
}

#[test]
fn the_default_implementation_is_correct_too() {
    // A rasterizer that only knows how to render a whole frame still gets windows, by cutting one up.
    struct Plain(Renderer);
    impl Rasterizer for Plain {
        fn name(&self) -> &'static str {
            "plain"
        }
        fn render(&mut self, fb: &mut Framebuffer, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64]) {
            Rasterizer::render(&mut self.0, fb, level, view, sprites, doors);
        }
        fn sprite_rect(&self, _: &View, _: &Sprite, _: f64, _: usize, _: usize) -> Option<(f64, f64, f64, f64, f64)> {
            None
        }
    }
    let l = scene();
    check(Box::new(Plain(Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(false)))), "plain", &l, &view(0.1, 0.0), &[1.0]);
}
