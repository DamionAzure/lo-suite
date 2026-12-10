//! Physics through the real game: momentum, knockback, separation, ballistic projectiles.

use cstlo::faction::Faction;
use cstlo::game::Game;
use cstlo::input::Input;
use cstlo::level::{EnemyKind, Facing, Level, Room};
use cstlo::math::Vec2;
use cstlo::prelude::*;

const DT: f64 = 1.0 / 120.0;

fn hall_level() -> Level {
    Level::new("t", 30, 12).room(Room::new("Hall", 1, 1, 28, 10)).spawn(2.5, 5.5, Facing::East)
}

fn game(w: World) -> Game {
    Game::new(w.level(hall_level())).unwrap()
}

fn run(g: &mut Game, secs: f64, input: &Input) {
    for _ in 0..(secs / DT).round() as usize {
        g.step(DT, input);
    }
}

fn walk() -> Input {
    Input { forward: true, ..Input::default() }
}

// ------------------------------------------------------------------------------ momentum

#[test]
fn without_momentum_movement_is_instant_as_it_always_was() {
    let mut g = game(World::new("T"));
    let x0 = g.position().x;
    g.step(DT, &walk());
    let speed = (g.position().x - x0) / DT;
    assert!((speed - 3.2).abs() < 0.3, "full speed on the first tick: {speed}");
    assert_eq!(g.velocity(), Vec2::new(0.0, 0.0));
}

#[test]
fn with_momentum_you_accelerate_and_slide_to_a_stop() {
    let mut g = game(World::new("T").physics(Physics::new().momentum(Momentum::new().accel(16.0).friction(8.0))));
    let top = World::new("T").player.move_speed;
    g.step(DT, &walk());
    assert!(g.velocity().x > 0.0 && g.velocity().x < top * 0.1, "just starting: {:?}", g.velocity());
    run(&mut g, 0.6, &walk());
    assert!((g.velocity().x - top).abs() < 1e-9, "full speed after a moment: {:?}", g.velocity());
    // Let go: it keeps going for a bit, then rests.
    let x = g.position().x;
    run(&mut g, 0.1, &Input::default());
    assert!(g.velocity().x > 0.5, "still sliding: {:?}", g.velocity());
    assert!(g.position().x > x + 0.15, "and travelling");
    run(&mut g, 1.0, &Input::default());
    assert_eq!(g.velocity(), Vec2::new(0.0, 0.0));
}

#[test]
fn running_into_a_wall_kills_that_momentum_and_you_slide_along_it() {
    let level = Level::new("t", 12, 12).room(Room::new("Room", 1, 1, 10, 10)).spawn(5.5, 5.5, Facing::East);
    let mut g = Game::new(World::new("T").level(level).physics(Physics::new().momentum(Momentum::heavy().accel(40.0)))).unwrap();
    // Run east into the wall while also strafing south.
    let diag = Input { forward: true, strafe_right: true, ..Input::default() };
    run(&mut g, 4.0, &diag);
    assert!(g.position().x < 11.0, "stopped by the east wall: {:?}", g.position());
    assert!(g.velocity().x.abs() < 1e-9, "no pressure left against the wall: {:?}", g.velocity());
    assert!(g.position().y > 8.0, "and it kept sliding south along it: {:?}", g.position());
}

#[test]
fn momentum_plays_the_same_at_any_frame_rate() {
    let p = Physics::new().momentum(Momentum::new());
    let mut ends = Vec::new();
    for fps in [30.0, 60.0, 144.0] {
        let mut g = game(World::new("T").physics(p));
        for _ in 0..(1.5 * fps) as usize {
            g.step(1.0 / fps, &walk());
        }
        for _ in 0..(1.0 * fps) as usize {
            g.step(1.0 / fps, &Input::default());
        }
        ends.push(g.position().x);
    }
    for e in &ends {
        assert!((e - ends[0]).abs() < 0.08, "{ends:?}");
    }
}

#[test]
fn air_control_limits_steering_in_a_jump() {
    let mk = |air: f64| {
        let mut g = game(World::new("T").physics(Physics::new().momentum(Momentum::new().air_control(air))));
        g.step(DT, &Input { jump: true, ..Input::default() });
        run(&mut g, 0.2, &Input { strafe_right: true, ..Input::default() }); // airborne the whole time
        assert!(!g.on_ground());
        g.velocity().len()
    };
    assert!(mk(1.0) > mk(0.1) * 3.0);
}

// ------------------------------------------------------------------------------ knockback

fn bolt_at(g: &mut Game, from: f64, to_x: f64) {
    let bolt = Projectile::new(ProjectileKind::Bolt, Faction::Origin);
    let _ = to_x;
    g.spawn_projectile(bolt, Vec2::new(from, 5.5), 0.3, Vec2::new(1.0, 0.0));
}

/// Where the unit is 0.3 s after a bolt hits it (the bolt needs 0.28 s to cross the 4 tiles).
fn x_after_a_hit(faction: Faction, knockback: f64) -> f64 {
    let level = hall_level().unit(faction, EnemyKind::Skeleton, 12, 5);
    let mut g = Game::new(World::new("T").level(level).physics(Physics::new().knockback(knockback))).unwrap();
    let alive = g.enemies_alive();
    bolt_at(&mut g, 8.5, 12.5);
    run(&mut g, 0.6, &Input::default());
    assert_eq!(g.enemies_alive(), alive, "it survived the hit (this tests a shove, not a kill)");
    g.hostile_positions()[0].0.x
}

/// How far the shove itself moved it: the same fight with and without knockback (the unit also
/// turns and walks at the player once hit, so only the difference is the shove).
fn shoved_by(faction: Faction) -> f64 {
    x_after_a_hit(faction, 1.0) - x_after_a_hit(faction, 0.0)
}

#[test]
fn a_hit_shoves_a_unit_away_from_the_shooter() {
    // 25 damage on a Skeleton: 0.6 * 5 = 3 tiles/s, drag 7/s, so about 3/7 of a tile in all (0.38 after 0.3 s).
    let d = shoved_by(Faction::Enemy);
    assert!((d - 0.38).abs() < 0.08, "{d}");
}

#[test]
fn heavier_units_are_shoved_less() {
    let light = shoved_by(Faction::Enemy);
    let boss = shoved_by(Faction::Boss);
    assert!(boss > 0.0 && boss < light * 0.35, "a boss (4x the health, so 4x the mass) barely budges: {boss} vs {light}");
}

#[test]
fn a_shove_never_pushes_a_unit_into_a_wall() {
    // A skeleton standing right in front of the east wall, hit from the west.
    let level = hall_level().enemy(EnemyKind::Skeleton, 28, 5);
    let mut g = Game::new(World::new("T").level(level).physics(Physics::new().knockback(3.0))).unwrap();
    bolt_at(&mut g, 24.5, 28.5);
    run(&mut g, 1.0, &Input::default());
    let p = g.hostile_positions();
    if let Some((pos, _)) = p.first() {
        assert!(pos.x < 29.0, "still inside the hall: {pos:?}");
    }
}

fn player_x_after_a_fireball(knockback: f64, fps: f64) -> f64 {
    let mut g = game(World::new("T").physics(Physics::new().knockback(knockback)));
    let fireball = Projectile::new(ProjectileKind::Fireball, Faction::Enemy).splash(0.0, 0);
    g.spawn_projectile(fireball, Vec2::new(7.5, 5.5), 0.3, Vec2::new(-1.0, 0.0));
    for _ in 0..(2.0 * fps) as usize {
        g.step(1.0 / fps, &Input::default());
    }
    assert!(g.health() < 100, "it hit");
    g.position().x
}

#[test]
fn a_hit_shoves_the_player_and_it_wears_off() {
    assert_eq!(player_x_after_a_fireball(0.0, 60.0), 2.5, "no knockback: stays put");
    let x = player_x_after_a_fireball(1.0, 60.0);
    assert!(x < 2.3 && x > 1.3, "pushed west a little: {x}");
}

#[test]
fn player_knockback_is_the_same_at_30_and_144_fps() {
    let (a, b) = (player_x_after_a_fireball(1.0, 30.0), player_x_after_a_fireball(1.0, 144.0));
    assert!((a - b).abs() < 0.06, "{a} vs {b}");
}

#[test]
fn the_players_knockback_stops_at_a_wall() {
    let mut g = Game::new(World::new("T").level(hall_level().spawn(1.6, 5.5, Facing::East)).physics(Physics::new().knockback(5.0))).unwrap();
    let fireball = Projectile::new(ProjectileKind::Fireball, Faction::Enemy).splash(0.0, 0).damage(100);
    g.spawn_projectile(fireball, Vec2::new(5.0, 5.5), 0.3, Vec2::new(-1.0, 0.0));
    run(&mut g, 1.5, &Input::default());
    assert!(g.position().x >= 1.0, "did not go through the wall: {:?}", g.position());
}

// ------------------------------------------------------------------------------ separation

fn spread_of_two_on_one_tile(sep: bool) -> f64 {
    let level = hall_level().enemy(EnemyKind::Skeleton, 10, 5).enemy(EnemyKind::Skeleton, 10, 5);
    let mut g = Game::new(World::new("T").level(level).physics(Physics::new().separation(sep))).unwrap();
    run(&mut g, 0.5, &Input::default());
    let p = g.hostile_positions();
    (p[0].0 - p[1].0).len()
}

#[test]
fn units_on_the_same_spot_are_pushed_apart() {
    assert!(spread_of_two_on_one_tile(false) < 0.01, "stacked without it");
    let d = spread_of_two_on_one_tile(true);
    assert!(d >= 0.43, "apart by about two body widths with it: {d}");
}

#[test]
fn separation_keeps_a_crowd_inside_a_tiny_room() {
    let level = Level::new("t", 8, 8).room(Room::new("Closet", 1, 1, 2, 2)).spawn(1.5, 1.5, Facing::East)
        .enemy(EnemyKind::Skeleton, 2, 2).enemy(EnemyKind::Skeleton, 2, 2).enemy(EnemyKind::Skeleton, 2, 2);
    let mut g = Game::new(World::new("T").level(level).physics(Physics::new().separation(true))).unwrap();
    run(&mut g, 1.0, &Input::default());
    for (p, _) in g.hostile_positions() {
        assert!(p.x > 1.0 && p.x < 3.0 && p.y > 1.0 && p.y < 3.0, "inside the room: {p:?}");
    }
}

// ------------------------------------------------------------------------------ ballistics

fn grenade() -> Projectile {
    Projectile::new(ProjectileKind::Fireball, Faction::Origin).splash(0.0, 0).damage(0).speed(3.0).life(3.0).gravity(9.8).lob(3.0).bounces(2)
}

#[test]
fn a_lobbed_projectile_arcs_bounces_and_then_goes_off() {
    let mut g = game(World::new("T"));
    g.spawn_projectile(grenade(), Vec2::new(4.0, 5.5), 0.5, Vec2::new(1.0, 0.0));
    let (mut zs, mut xs) = (vec![], vec![]);
    for _ in 0..(3.0 / DT) as usize {
        g.step(DT, &Input::default());
        match g.projectile_positions().first() {
            Some(&(p, z)) => {
                zs.push(z);
                xs.push(p.x);
            }
            None => break,
        }
    }
    let peak = zs.iter().cloned().fold(f64::MIN, f64::max);
    assert!(peak > 0.85 && peak < 1.0, "rises to about 0.5 + v²/2g = 0.96: {peak}");
    assert!(zs.iter().all(|&z| z >= -1e-9), "never below the floor");
    // Count bounces: the height turning from falling to rising.
    let bounces = zs.windows(3).filter(|w| w[1] < w[0] && w[1] < w[2]).count();
    assert_eq!(bounces, 2, "bounced twice");
    assert_eq!(g.projectiles_in_flight(), 0, "and went off on the third landing, before its fuse ran out");
    assert!(zs.len() as f64 * DT < 2.5);
    assert!(xs.windows(2).all(|w| w[1] >= w[0]), "travelling steadily east");
}

#[test]
fn a_projectile_with_gravity_and_no_bounces_goes_off_where_it_lands() {
    let mut g = game(World::new("T"));
    g.spawn_projectile(grenade().bounces(0).lob(0.0), Vec2::new(4.0, 5.5), 0.5, Vec2::new(1.0, 0.0));
    run(&mut g, 0.6, &Input::default());
    assert_eq!(g.projectiles_in_flight(), 0, "fell 0.5 in about 0.32 s and detonated");
}

#[test]
fn ordinary_projectiles_still_fly_dead_straight() {
    let mut g = game(World::new("T"));
    g.spawn_projectile(Projectile::new(ProjectileKind::Bolt, Faction::Origin), Vec2::new(4.0, 5.5), 0.5, Vec2::new(1.0, 0.0));
    for _ in 0..30 {
        g.step(DT, &Input::default());
        assert_eq!(g.projectile_positions()[0].1, 0.5);
    }
}

#[test]
fn a_bouncing_projectile_reflects_off_a_wall() {
    let mut g = game(World::new("T"));
    // Nearly weightless so it stays up; one bounce to spend.
    let ball = Projectile::new(ProjectileKind::Fireball, Faction::Origin).splash(0.0, 0).damage(0).speed(6.0).life(4.0).gravity(0.5).bounces(1).restitution(0.8);
    g.spawn_projectile(ball, Vec2::new(24.0, 5.5), 0.6, Vec2::new(1.0, 0.0));
    let mut xs = vec![];
    for _ in 0..(1.5 / DT) as usize {
        g.step(DT, &Input::default());
        if let Some(&(p, _)) = g.projectile_positions().first() {
            xs.push(p.x);
        }
    }
    let max = xs.iter().cloned().fold(f64::MIN, f64::max);
    assert!(max > 28.5 && max < 29.1, "reached the east wall: {max}");
    assert!(*xs.last().unwrap() < max - 1.0, "and came back");
}

#[test]
fn a_projectile_with_no_bounces_left_detonates_on_a_wall() {
    let mut g = game(World::new("T"));
    let ball = Projectile::new(ProjectileKind::Fireball, Faction::Origin).splash(0.0, 0).damage(0).speed(6.0).life(4.0).gravity(0.5);
    g.spawn_projectile(ball, Vec2::new(24.0, 5.5), 0.6, Vec2::new(1.0, 0.0));
    run(&mut g, 1.5, &Input::default());
    assert_eq!(g.projectiles_in_flight(), 0);
}

#[test]
fn a_grenade_lobbed_at_a_unit_hurts_it_with_splash() {
    // The skeleton is 10 tiles from the player: out of its aggro range, so it stands still and only the
    // blast (not a direct hit) can reach it.
    let level = hall_level().enemy(EnemyKind::Skeleton, 12, 5);
    let mut g = Game::new(World::new("T").level(level)).unwrap();
    let bomb = Projectile::new(ProjectileKind::Fireball, Faction::Origin).splash(3.0, 200).damage(0).speed(3.0).gravity(9.8).lob(3.0).life(3.0);
    g.spawn_projectile(bomb, Vec2::new(8.0, 5.5), 0.5, Vec2::new(1.0, 0.0));
    run(&mut g, 0.3, &Input::default());
    assert_eq!(g.hostile_health_total(), 80, "still in the air");
    run(&mut g, 2.0, &Input::default());
    assert_eq!(g.projectiles_in_flight(), 0);
    assert_eq!(g.enemies_alive(), 0, "the blast where it landed (about 10 tiles along) killed it");
}
