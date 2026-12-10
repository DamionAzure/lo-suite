//! Tests for the performance / quality features: threading, culling, supersampling, fog, mipmaps,
//! the fixed physics step and the frame-time governor.

use cstlo::level::{Facing, Level, Room};
use cstlo::material::{mip_for, Material, TEX};
use cstlo::math::Vec2;
use cstlo::game::Game;
use cstlo::input::Input;
use cstlo::prelude::*;
use cstlo::quality::{Governor, Tier};
use cstlo::raster::TriRenderer;
use cstlo::render::{Framebuffer, Rasterizer, Renderer, View};
use cstlo::sprite::{Sprite, SpriteKind};
use cstlo::world::Lighting;

/// Two rooms joined by a door, with barrels in both. The east room is hidden behind the shut door.
fn two_rooms() -> Level {
    Level::new("t", 30, 12)
        .room(Room::new("West", 1, 1, 12, 10).walls(Material::Brick).floor(Material::Stone))
        .room(Room::new("East", 15, 1, 12, 10).walls(Material::Metal).floor(Material::Checker))
        .sliding_door(13, 5)
        .door(14, 5)
        .sprite(SpriteKind::Barrel, 8, 4)
        .sprite(SpriteKind::Barrel, 8, 7)
        .sprite(SpriteKind::Barrel, 20, 4)
        .sprite(SpriteKind::Barrel, 22, 7)
        .sprite(SpriteKind::Barrel, 24, 3)
        .spawn(3.5, 5.5, Facing::East)
}

fn view(yaw: f64, pitch: f64) -> View {
    View { pos: Vec2::new(3.5, 5.5), z: 0.5, yaw, pitch, fov_deg: 66.0 }
}

fn draw(r: &mut dyn Rasterizer, l: &Level, v: &View, doors: &[f64], w: usize, h: usize) -> Framebuffer {
    let sprites: Vec<&Sprite> = l.sprites().iter().collect();
    let mut fb = Framebuffer::new(w, h);
    r.render(&mut fb, l, v, &sprites, doors);
    fb
}

fn same(a: &Framebuffer, b: &Framebuffer) -> bool {
    a.pixels() == b.pixels()
}

/// Pixels that differ. Culling a triangle scene can flip a handful of pixels along polygon seams
/// (a depth tie resolves by which neighbouring quads were submitted), never more.
fn differing(a: &Framebuffer, b: &Framebuffer) -> usize {
    a.pixels().iter().zip(b.pixels()).filter(|(p, q)| p != q).count()
}

// ------------------------------------------------------------------------------ threading

#[test]
fn the_raycaster_draws_the_same_picture_on_any_number_of_threads() {
    let l = two_rooms();
    let doors = vec![1.0; 1];
    let v = view(0.3, 0.0);
    let one = draw(&mut Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().threads(1)), &l, &v, &doors, 200, 120);
    for t in [2, 3, 7, 16] {
        let many = draw(&mut Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().threads(t)), &l, &v, &doors, 200, 120);
        assert!(same(&one, &many), "{t} threads");
    }
}

#[test]
fn the_triangle_renderer_draws_the_same_picture_on_any_number_of_threads() {
    let l = two_rooms();
    let doors = vec![1.0; 1];
    let v = view(0.3, -0.2);
    let one = draw(&mut TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().threads(1)), &l, &v, &doors, 200, 120);
    for t in [2, 5, 16] {
        let many = draw(&mut TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().threads(t)), &l, &v, &doors, 200, 120);
        assert!(same(&one, &many), "{t} threads");
    }
}

// ------------------------------------------------------------------------------ see-not

#[test]
fn culling_never_changes_the_picture() {
    let l = two_rooms();
    for doors in [vec![0.0; 1], vec![1.0; 1]] {
        for yaw in [0.0, 0.5, 1.6, 3.2, 4.7] {
            let v = view(yaw, 0.0);
            let on = draw(&mut Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(true)), &l, &v, &doors, 160, 100);
            let off = draw(&mut Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(false)), &l, &v, &doors, 160, 100);
            assert!(same(&on, &off), "raycast, yaw {yaw}, doors {:?}", doors);
            let on = draw(&mut TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(true)), &l, &v, &doors, 160, 100);
            let off = draw(&mut TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(false)), &l, &v, &doors, 160, 100);
            let n = differing(&on, &off);
            assert!(n * 1000 <= 160 * 100, "triangles, yaw {yaw}, doors {:?}: {n} pixels differ", doors);
        }
    }
}

#[test]
fn what_is_behind_a_shut_door_is_not_drawn_and_what_is_visible_through_an_open_one_is() {
    let l = two_rooms();
    let v = view(0.0, 0.0); // facing east, at the door
    for tri in [false, true] {
        let mk = || -> Box<dyn Rasterizer> {
            let q = Quality::new().threads(1);
            if tri { Box::new(TriRenderer::new(&l, Lighting::new()).with_quality(&q)) } else { Box::new(Renderer::new(&l, Lighting::new()).with_quality(&q)) }
        };
        let (mut shut, mut open) = (mk(), mk());
        draw(shut.as_mut(), &l, &v, &[0.0], 160, 100);
        draw(open.as_mut(), &l, &v, &[1.0], 160, 100);
        let (s, o) = (shut.stats(), open.stats());
        assert_eq!(s.sprites_total, 5);
        assert!(s.sprites_drawn <= 2, "tri={tri}: only the west room's barrels can be drawn, got {}", s.sprites_drawn);
        assert!(o.sprites_drawn > s.sprites_drawn, "tri={tri}: opening the door shows the far room");
        assert!(s.tiles_visible < o.tiles_visible, "tri={tri}");
    }
}

#[test]
fn the_triangle_renderer_skips_quads_that_face_away_or_sit_in_unseen_rooms() {
    let l = two_rooms();
    let mut r = TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().threads(1));
    draw(&mut r, &l, &view(0.0, 0.0), &[0.0], 160, 100);
    let s = r.stats();
    assert!(s.quads_drawn * 3 < s.quads_total, "drew {} of {}", s.quads_drawn, s.quads_total);
    let mut all = TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(false));
    draw(&mut all, &l, &view(0.0, 0.0), &[0.0], 160, 100);
    assert!(all.stats().quads_drawn > s.quads_drawn * 2);
}

#[test]
fn a_camera_looking_straight_down_still_sees_every_tile_around_it() {
    // Steep pitch makes the view wrap around the vertical: the visibility fan must cover the full circle.
    let l = two_rooms();
    let v = View { pos: Vec2::new(6.5, 5.5), z: 0.9, yaw: 0.0, pitch: -1.5, fov_deg: 66.0 };
    let on = draw(&mut TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(true)), &l, &v, &[0.0], 160, 100);
    let off = draw(&mut TriRenderer::new(&l, Lighting::new()).with_quality(&Quality::new().cull(false)), &l, &v, &[0.0], 160, 100);
    let n = differing(&on, &off);
    assert!(n * 1000 <= 160 * 100, "{n} pixels differ");
}

// ------------------------------------------------------------------------------ fog + draw distance

#[test]
fn distant_surfaces_dissolve_into_the_fog_colour() {
    let l = Level::new("long", 60, 7).room(Room::new("Hall", 1, 1, 58, 5)).spawn(2.5, 3.5, Facing::East);
    let fog = Rgb(90, 100, 120);
    let v = View { pos: Vec2::new(2.5, 3.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
    for tri in [false, true] {
        let lighting = Lighting::new().fog(Fog::linear(fog, 4.0, 14.0));
        let mut r: Box<dyn Rasterizer> = if tri { Box::new(TriRenderer::new(&l, lighting)) } else { Box::new(Renderer::new(&l, lighting)) };
        let fb = draw(r.as_mut(), &l, &v, &[], 120, 80);
        // The far wall is 56 tiles away: the middle of the screen is pure fog.
        assert_eq!(fb.get(60, 40), fog, "tri={tri}");
        let clear = draw(&mut Renderer::new(&l, Lighting::new()), &l, &v, &[], 120, 80);
        assert_ne!(clear.get(60, 40), fog);
    }
}

#[test]
fn fog_that_hides_everything_beyond_it_skips_that_geometry() {
    let l = Level::new("long", 60, 7).room(Room::new("Hall", 1, 1, 58, 5)).sprite(SpriteKind::Barrel, 40, 3).spawn(2.5, 3.5, Facing::East);
    let v = View { pos: Vec2::new(2.5, 3.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
    let mut fogged = Renderer::new(&l, Lighting::new().fog(Fog::exp2(Rgb(90, 100, 120), 0.2)));
    draw(&mut fogged, &l, &v, &[], 120, 80);
    assert_eq!(fogged.stats().sprites_drawn, 0, "a barrel 37 tiles away is lost in the fog");
    let mut clear = Renderer::new(&l, Lighting::new());
    draw(&mut clear, &l, &v, &[], 120, 80);
    assert_eq!(clear.stats().sprites_drawn, 1);
}

#[test]
fn draw_distance_cuts_the_view_off() {
    let l = Level::new("long", 60, 7).room(Room::new("Hall", 1, 1, 58, 5)).spawn(2.5, 3.5, Facing::East);
    let v = View { pos: Vec2::new(2.5, 3.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
    let mut near = Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().draw_distance(8.0));
    let fb = draw(&mut near, &l, &v, &[], 120, 80);
    assert_eq!(fb.get(60, 40), Rgb::BLACK, "past 8 tiles is empty");
    assert_ne!(fb.get(60, 70), Rgb::BLACK, "the floor underfoot is still there");
}

// ------------------------------------------------------------------------------ rasterization quality

#[test]
fn resolving_four_samples_averages_them() {
    let mut src = Framebuffer::new(4, 2);
    for (x, c) in [(0, Rgb(0, 0, 0)), (1, Rgb(100, 0, 0)), (2, Rgb(200, 200, 200)), (3, Rgb(200, 200, 200))] {
        src.set(x, 0, c);
        src.set(x, 1, if x == 1 { Rgb(0, 0, 0) } else { c });
    }
    let mut dst = Framebuffer::new(2, 1);
    dst.resolve_from(&src, 2);
    assert_eq!(dst.get(0, 0), Rgb(25, 0, 0), "(0 + 100 + 0 + 0) / 4");
    assert_eq!(dst.get(1, 0), Rgb(200, 200, 200));
}

fn game(aa: Aa, rast: RasterizerKind) -> Game {
    // A single tall red wall edge against a pale floor makes plenty of jagged edges.
    let level = Level::new("aa", 14, 14)
        .room(Room::new("Hall", 1, 1, 12, 12).walls(Material::Brick).floor(Material::Checker))
        .room(Room::new("Pillar", 6, 5, 2, 3).walls(Material::Marble))
        .spawn(2.5, 6.5, Facing::East);
    Game::new(World::new("AA").level(level).rasterizer(rast).quality(Quality::new().aa(aa).threads(1))).unwrap()
}

fn distinct(fb: &Framebuffer) -> usize {
    let mut v: Vec<Rgb> = fb.pixels().to_vec();
    v.sort_by_key(|c| (c.0, c.1, c.2));
    v.dedup();
    v.len()
}

#[test]
fn four_samples_per_pixel_smooths_edges_and_keeps_the_window_size() {
    for rast in [RasterizerKind::Raycast, RasterizerKind::Triangles] {
        let (mut off, mut x4) = (game(Aa::Off, rast), game(Aa::X4, rast));
        let (mut a, mut b) = (Framebuffer::new(96, 60), Framebuffer::new(96, 60));
        off.render(&mut a);
        x4.render(&mut b);
        assert_eq!((b.width(), b.height()), (96, 60));
        assert!(!same(&a, &b), "{rast:?}: supersampling changes the picture");
        assert!(distinct(&b) > distinct(&a), "{rast:?}: edges gain in-between colours ({} vs {})", distinct(&b), distinct(&a));
    }
}

#[test]
fn higher_aa_levels_keep_the_window_size_and_add_smoothness() {
    for rast in [RasterizerKind::Raycast, RasterizerKind::Triangles] {
        let mut counts = Vec::new();
        for aa in [Aa::Off, Aa::X4, Aa::X16, Aa::X64, Aa::X256] {
            let mut g = game(aa, rast);
            let mut fb = Framebuffer::new(48, 30);
            g.render(&mut fb);
            assert_eq!((fb.width(), fb.height()), (48, 30), "{rast:?} {aa:?}");
            counts.push(distinct(&fb));
        }
        assert!(counts[2] >= counts[1] && counts[1] > counts[0], "{rast:?}: more samples, no fewer colours: {counts:?}");
    }
}

// ------------------------------------------------------------------------------ level of detail

#[test]
fn mip_levels_are_chosen_by_texel_footprint() {
    assert_eq!(mip_for(0.5), 0);
    assert_eq!(mip_for(1.0), 0);
    assert_eq!(mip_for(2.0), 1);
    assert_eq!(mip_for(4.0), 2);
    assert_eq!(mip_for(8.0), 3);
    assert_eq!(mip_for(100.0), 4);
}

#[test]
fn mip_textures_are_box_averages_of_the_one_above() {
    let t = Material::Checker.bake();
    // A 2x2 block average at the top-left corner of mip 1 equals the mean of its four parents.
    let p = [t.sample(0.0, 0.0), t.sample(1.5 / TEX as f64, 0.0), t.sample(0.0, 1.5 / TEX as f64), t.sample(1.5 / TEX as f64, 1.5 / TEX as f64)];
    let avg = (p.iter().map(|c| c.0 as u32).sum::<u32>() + 2) / 4;
    assert_eq!(t.sample_mip(0.0, 0.0, 1).0 as u32, avg);
    for lvl in 0..=4 {
        let _ = t.sample_mip(0.999, 0.999, lvl); // every level is addressable all the way to the corner
    }
}

#[test]
fn lod_leaves_close_surfaces_alone_and_only_changes_distant_ones() {
    let l = Level::new("long", 60, 7).room(Room::new("Hall", 1, 1, 58, 5).floor(Material::Checker)).spawn(2.5, 3.5, Facing::East);
    let v = View { pos: Vec2::new(2.5, 3.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
    let on = draw(&mut Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().lod(true)), &l, &v, &[], 160, 100);
    let off = draw(&mut Renderer::new(&l, Lighting::new()).with_quality(&Quality::new().lod(false)), &l, &v, &[], 160, 100);
    // The bottom rows (floor right at your feet) are identical...
    for y in 90..100 {
        for x in 0..160 {
            assert_eq!(on.get(x, y), off.get(x, y), "({x},{y})");
        }
    }
    // ...and somewhere out toward the horizon the mipmapped floor differs.
    assert!((52..70).any(|y| (0..160).any(|x| on.get(x, y) != off.get(x, y))));
}

// ------------------------------------------------------------------------------ physics + pacing

fn hall() -> Game {
    let level = Level::new("t", 40, 12).room(Room::new("Hall", 1, 1, 38, 10)).spawn(2.5, 5.5, Facing::East);
    Game::new(World::new("T").level(level)).unwrap()
}

#[test]
fn the_game_plays_the_same_at_30_60_and_144_fps() {
    let walk = Input { forward: true, ..Input::default() };
    let mut ends = Vec::new();
    for fps in [30.0, 60.0, 144.0, 240.0] {
        let mut g = hall();
        for _ in 0..(2.0 * fps) as usize {
            g.step(1.0 / fps, &walk);
        }
        ends.push(g.position().x);
    }
    for e in &ends {
        assert!((e - ends[0]).abs() < 0.08, "walked {ends:?}");
    }
    assert!(ends[0] > 5.0, "and actually moved: {ends:?}");
}

#[test]
fn a_long_hitch_cannot_carry_the_player_through_a_wall() {
    let level = Level::new("t", 12, 8).room(Room::new("Hall", 1, 1, 10, 6)).spawn(9.0, 3.5, Facing::East);
    let mut g = Game::new(World::new("T").level(level)).unwrap();
    let sprint = Input { forward: true, sprint: true, ..Input::default() };
    for _ in 0..30 {
        g.step(0.5, &sprint); // half-second hitches (clamped, then split into small steps)
    }
    let p = g.position();
    assert!(p.x < 11.0 && p.x > 8.0, "stopped at the wall: {p:?}");
}

#[test]
fn a_key_press_on_a_frame_that_runs_no_physics_tick_is_not_lost() {
    let mut g = hall();
    assert!(g.on_ground());
    // 1 ms is far less than a 1/120 s tick: no tick runs, but the jump is remembered.
    g.step(0.001, &Input { jump: true, ..Input::default() });
    for _ in 0..12 {
        g.step(0.001, &Input::default());
    }
    assert!(!g.on_ground(), "the jump took effect on the next tick");
}

#[test]
fn a_one_shot_input_is_applied_once_not_once_per_tick() {
    // A slow frame holds several ticks; a single jump press must not be repeated on each of them
    // (it would re-launch the moment the player landed).
    let mut g = hall();
    g.step(0.08, &Input { jump: true, ..Input::default() }); // 9-10 ticks at once
    let mut landed = false;
    for _ in 0..60 {
        g.step(1.0 / 60.0, &Input::default());
        landed |= g.on_ground();
    }
    assert!(landed && g.on_ground(), "one jump, then back on the ground for good");
}

#[test]
fn the_camera_glides_between_physics_ticks_at_high_frame_rates() {
    let mut g = hall();
    let walk = Input { forward: true, ..Input::default() };
    g.step(1.0 / 144.0, &walk);
    let mut last = g.view().pos.x;
    let mut stalls = 0;
    for _ in 0..60 {
        g.step(1.0 / 144.0, &walk);
        let x = g.view().pos.x;
        assert!(x >= last - 1e-12, "never goes backwards");
        if (x - last).abs() < 1e-9 {
            stalls += 1;
        }
        last = x;
    }
    assert_eq!(stalls, 0, "the view moves on every 144 fps frame even though physics ticks at 120 Hz");
}

#[test]
fn a_teleport_does_not_make_the_camera_slide() {
    let mut g = hall();
    for _ in 0..5 {
        g.step(1.0 / 60.0, &Input { forward: true, ..Input::default() });
    }
    g.set_view(Vec2::new(30.5, 5.5), 0.0);
    assert_eq!(g.view().pos, Vec2::new(30.5, 5.5));
}

// ------------------------------------------------------------------------------ governor

#[test]
fn the_governor_trades_quality_for_frame_rate_and_the_game_keeps_drawing() {
    let level = Level::new("aa", 14, 14).room(Room::new("Hall", 1, 1, 12, 12)).spawn(2.5, 6.5, Facing::East);
    let world = World::new("G").level(level).quality(Quality::high().threads(1)).target_fps(144);
    let mut g = Game::new(world).unwrap();
    assert_eq!(g.fps(), 144);
    assert_eq!(g.render_tier(), Tier { aa: Aa::X4, scale: 1.0 });
    let mut fb = Framebuffer::new(80, 48);
    g.render(&mut fb);
    for _ in 0..60 {
        g.report_frame_time(0.012); // 12 ms: twice what 144 fps allows
    }
    let t = g.render_tier();
    assert!(t.aa == Aa::Off && t.scale < 1.0, "fell to {t:?}");
    g.render(&mut fb); // a reduced-resolution frame is stretched to the window
    assert_eq!((fb.width(), fb.height()), (80, 48));
    assert!(distinct(&fb) > 3, "it drew something");
    g.set_adaptive(false);
    assert_eq!(g.render_tier(), Tier { aa: Aa::X4, scale: 1.0 }, "without the governor the chosen quality applies");
}

#[test]
fn the_governor_never_leaves_its_ladder() {
    let mut g = Governor::new(60, Aa::X4);
    for ms in [30.0, 1.0, 50.0, 0.2, 100.0] {
        for _ in 0..300 {
            let t = g.record(ms / 1000.0);
            assert!(t.scale >= 0.5 && t.scale <= 1.0);
        }
    }
}

// ------------------------------------------------------------------------------ simulation LOD

#[test]
fn far_allies_with_a_slow_think_rate_still_catch_up_with_the_player() {
    let level = Level::new("t", 40, 12).room(Room::new("Hall", 1, 1, 38, 10)).ally(EnemyKind::Spider, 34, 5).spawn(2.5, 5.5, Facing::East);
    let mut g = Game::new(World::new("S").level(level).quality(Quality::new().sim_distance(6.0))).unwrap();
    let start = 34.5;
    for _ in 0..(20.0 * 60.0) as usize {
        g.step(1.0 / 60.0, &Input::default());
    }
    // (An ally follows the player whenever it is more than 3 tiles away, fighting or not.)
    let x = g.ally_positions()[0].0.x;
    assert!(x < start - 10.0, "it walked toward the player: {start} -> {x}");
    // Re-planning its route a third as often barely changes where it has got to.
    let level = Level::new("t", 40, 12).room(Room::new("Hall", 1, 1, 38, 10)).ally(EnemyKind::Spider, 34, 5).spawn(2.5, 5.5, Facing::East);
    let mut full = Game::new(World::new("S").level(level)).unwrap();
    for _ in 0..(20.0 * 60.0) as usize {
        full.step(1.0 / 60.0, &Input::default());
    }
    let fx = full.ally_positions()[0].0.x;
    assert!((x - fx).abs() < 2.0, "slow thinking {x} vs full rate {fx}");
}
