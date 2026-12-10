//! Adaptive supersampling through the real game: contrast vs geometry selection, equivalence with
//! uniform supersampling, bounded memory at the heaviest level, surface ids from both rasterizers.

use cstlo::game::Game;
use cstlo::level::{Facing, Level, Room};
use cstlo::material::Material;
use cstlo::prelude::*;
use cstlo::quality::AaEdges;
use cstlo::render::{surface, Framebuffer, Rasterizer, Renderer, View};
use cstlo::raster::TriRenderer;
use cstlo::math::Vec2;
use cstlo::sprite::{Sprite, SpriteKind};
use cstlo::world::Lighting;

fn scene() -> Level {
    // A checkerboard floor (lots of texture contrast), brick walls, marble pillars, barrels.
    let mut l = Level::new("AA", 40, 16)
        .room(Room::new("Hall", 1, 1, 38, 14).walls(Material::Brick).floor(Material::Checker))
        .spawn(3.5, 8.5, Facing::East);
    for i in 0..5 {
        let x = 8 + i * 6;
        l = l.block(x, 4, Material::Marble).block(x, 12, Material::Marble).sprite(SpriteKind::Barrel, x, 8);
    }
    l
}

fn game(rast: RasterizerKind, q: Quality) -> Game {
    let mut w = World::new("A").level(scene()).rasterizer(rast).quality(q.threads(1));
    if rast == RasterizerKind::Triangles {
        w = w.camera(CameraMode::ThirdPerson { distance: 3.0, height: 1.3 });
    }
    Game::new(w).unwrap()
}

fn frame(g: &mut Game, w: usize, h: usize) -> Framebuffer {
    let mut fb = Framebuffer::new(w, h);
    g.render(&mut fb);
    fb
}

fn mean_err(a: &Framebuffer, b: &Framebuffer) -> f64 {
    a.pixels().iter().zip(b.pixels()).map(|(p, q)| ((p.0 as i32 - q.0 as i32).abs() + (p.1 as i32 - q.1 as i32).abs() + (p.2 as i32 - q.2 as i32).abs()) as f64).sum::<f64>() / a.pixels().len() as f64
}

const RASTERS: [RasterizerKind; 2] = [RasterizerKind::Raycast, RasterizerKind::Triangles];

#[test]
fn contrast_selection_matches_uniform_supersampling_closely() {
    for rast in RASTERS {
        for aa in [Aa::X4, Aa::X16] {
            let mut uniform = game(rast, Quality::new().aa(aa).adaptive_aa(false));
            let mut adaptive = game(rast, Quality::new().aa(aa).adaptive_aa(true).aa_edges(AaEdges::Contrast).aa_threshold(8));
            let (u, a) = (frame(&mut uniform, 120, 68), frame(&mut adaptive, 120, 68));
            let e = mean_err(&u, &a);
            assert!(e < 1.0, "{rast:?} {aa:?}: mean error {e}");
            let s = adaptive.render_stats();
            assert!(s.aa_tiles_refined > 0 && s.aa_tiles_refined <= s.aa_tiles_total);
        }
    }
}

#[test]
fn geometry_selection_refines_far_fewer_tiles_than_contrast_on_a_textured_scene() {
    for rast in RASTERS {
        let tiles = |edges| {
            let mut g = game(rast, Quality::new().aa(Aa::X16).aa_edges(edges));
            frame(&mut g, 160, 90);
            let s = g.render_stats();
            (s.aa_tiles_refined, s.aa_tiles_total)
        };
        let (contrast, total) = tiles(AaEdges::Contrast);
        let (geometry, total2) = tiles(AaEdges::Geometry);
        assert_eq!(total, total2);
        assert!(geometry * 2 < contrast, "{rast:?}: geometry {geometry} vs contrast {contrast} of {total}");
        assert!(geometry * 2 < total, "{rast:?}: under half the frame needs refining ({geometry} of {total})");
    }
}

#[test]
fn geometry_selection_leaves_unrefined_tiles_exactly_as_the_plain_frame_and_smooths_the_edges() {
    for rast in RASTERS {
        let mut plain = game(rast, Quality::new().aa(Aa::Off));
        let mut geo = game(rast, Quality::new().aa(Aa::X16).aa_edges(AaEdges::Geometry));
        let (p, a) = (frame(&mut plain, 160, 90), frame(&mut geo, 160, 90));
        let (mut same, mut changed) = (0, 0);
        for (x, y) in (0..90).flat_map(|y| (0..160).map(move |x| (x, y))) {
            if p.get(x, y) == a.get(x, y) { same += 1 } else { changed += 1 }
        }
        // Most pixels (surface interiors, texture and all) are untouched; the polygon edges changed.
        assert!(same > changed * 2, "{rast:?}: {same} untouched, {changed} changed");
        assert!(changed > 50, "{rast:?}: but the edges were smoothed ({changed})");
    }
}

#[test]
fn a_plain_room_needs_only_its_outlines_refined() {
    // Stone floor, walls and ceiling, no sprites: surfaces meet along a few lines, and that is all that gets refined.
    let level = Level::new("flat", 12, 8).room(Room::new("Box", 1, 1, 10, 6).walls(Material::Stone).floor(Material::Stone)).spawn(2.5, 4.5, Facing::East);
    let mut g = Game::new(World::new("F").level(level).quality(Quality::new().aa(Aa::X64).aa_edges(AaEdges::Geometry).threads(1))).unwrap();
    g.set_view(Vec2::new(2.5, 4.5), 0.0);
    frame(&mut g, 64, 40);
    let s = g.render_stats();
    assert!(s.aa_tiles_refined * 3 < s.aa_tiles_total * 2, "{s:?}");
}

#[test]
fn the_heaviest_level_runs_at_a_size_uniform_supersampling_could_not() {
    // 16x16 samples per pixel on a 320x180 window is a 5120x2880 virtual frame: ~14.7 million pixels, hundreds of
    // megabytes to hold whole. Adaptive only ever holds a few tiles' worth.
    for rast in RASTERS {
        let mut g = game(rast, Quality::new().aa(Aa::X256).aa_edges(AaEdges::Geometry));
        let fb = frame(&mut g, 320, 180);
        let s = g.render_stats();
        assert!(s.aa_tiles_refined > 0 && s.aa_tiles_refined * 2 < s.aa_tiles_total, "{rast:?}: {s:?}");
        assert!(fb.pixels().iter().any(|p| *p != Rgb(0, 0, 0)));
    }
}

#[test]
fn adaptive_results_do_not_depend_on_the_thread_count() {
    for rast in RASTERS {
        let mk = |t| {
            let mut g = Game::new({
                let mut w = World::new("A").level(scene()).rasterizer(rast).quality(Quality::new().aa(Aa::X16).aa_edges(AaEdges::Geometry).threads(t));
                if rast == RasterizerKind::Triangles {
                    w = w.camera(CameraMode::ThirdPerson { distance: 3.0, height: 1.3 });
                }
                w
            })
            .unwrap();
            frame(&mut g, 128, 72)
        };
        let one = mk(1);
        for t in [2, 5] {
            assert_eq!(one.pixels(), mk(t).pixels(), "{rast:?} with {t} threads");
        }
    }
}

#[test]
fn adaptive_is_skipped_when_the_governor_has_dropped_the_resolution() {
    let world = World::new("G").level(scene()).quality(Quality::new().aa(Aa::X16).threads(1)).target_fps(144);
    let mut g = Game::new(world).unwrap();
    for _ in 0..200 {
        g.report_frame_time(0.05); // hopelessly slow
    }
    assert!(g.render_tier().scale < 1.0);
    let fb = frame(&mut g, 80, 45);
    assert_eq!((fb.width(), fb.height()), (80, 45));
    assert_eq!(g.render_stats().aa_tiles_refined, 0, "no refinement at reduced resolution");
}

// ------------------------------------------------------------------------------ surface ids

fn ids_of(r: &mut dyn Rasterizer, l: &Level) -> (usize, usize, Vec<u16>) {
    let sprites: Vec<&Sprite> = l.sprites().iter().collect();
    let mut fb = Framebuffer::new(160, 90);
    let v = View { pos: Vec2::new(3.5, 8.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
    r.render(&mut fb, l, &v, &sprites, &[]);
    let s = r.surface_ids().expect("the built-in rasterizers keep surface ids");
    let mut out = vec![0; s.w * s.h];
    for y in 0..s.h {
        for x in 0..s.w {
            out[y * s.w + x] = s.ids[s.index(x, y)];
        }
    }
    (s.w, s.h, out)
}

#[test]
fn both_rasterizers_label_floor_ceiling_wall_and_sprites() {
    let l = scene();
    let rasters: [Box<dyn Rasterizer>; 2] = [Box::new(Renderer::new(&l, Lighting::new())), Box::new(TriRenderer::new(&l, Lighting::new()))];
    for mut r in rasters {
        let (w, h, ids) = ids_of(r.as_mut(), &l);
        assert_eq!((w, h), (160, 90));
        let kinds: std::collections::HashSet<u16> = ids.iter().map(|id| id >> 12).collect();
        for k in [surface::FLOOR, surface::CEILING, surface::WALL, surface::SPRITE] {
            assert!(kinds.contains(&k), "{}: kind {k} missing from {kinds:?}", r.name());
        }
        // Straight ahead: floor below the horizon, ceiling above, in a straight vertical line.
        assert_eq!(ids[(h - 1) * w + w / 2] >> 12, surface::FLOOR, "{}", r.name());
        assert_eq!(ids[w / 2] >> 12, surface::CEILING, "{}", r.name());
    }
}

#[test]
fn a_surfaces_texture_does_not_change_its_id() {
    // The checker floor alternates dark and light constantly, yet every floor pixel in a row has one id.
    let l = scene();
    let (w, h, ids) = ids_of(&mut Renderer::new(&l, Lighting::new()), &l);
    let row = &ids[(h - 3) * w..][..w];
    let floors: std::collections::HashSet<u16> = row.iter().copied().filter(|id| id >> 12 == surface::FLOOR).collect();
    assert_eq!(floors.len(), 1, "{floors:?}");
}
