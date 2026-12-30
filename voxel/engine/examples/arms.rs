//! A gun range. Writes guns-*.ppm (a cannon against a plank wall: round shot, grapeshot, then a shell) and
//! bows-*.ppm (arrows into a target, bullets into crates and a stone, and a fire arrow that burns through a rope).
//!
//! `cargo run --release -p voxel-engine --example arms -- out`
mod common;
use common::*;
use voxel_engine::{ground::Ground, physics::Rope, shot::Shot};

fn guns(folder: &str) {
    let mut world = world(40, 28);
    let ground = Ground::new((0, 0), (40, 28), 0.0);

    // A field gun on its two wheels.
    let mut gun = Cannon::new(&mut world, 9, 13, 1);

    let mut planks = block(22..23, 0..9, 5..23, WOOD);
    for (&c, m) in planks.iter_mut() {
        *m = if c.2 % 3 == 0 { DARK } else { WOOD };
    }
    add(&mut world, planks, true);
    // Crates waiting behind the wall.
    for (x, y, z) in [(28, 0, 10), (28, 0, 14), (28, 3, 12), (31, 0, 17), (31, 0, 7)] {
        add(&mut world, block(x..x + 3, y..y + 3, z..z + 3, WOOD), false);
    }

    let (mut time, mut back) = (0.0, 0.0f32);
    for tick in 0..600 {
        match tick {
            30 => gun.fire(&mut world, time, 3.0, Load::Ball),
            170 => gun.fire(&mut world, time, 5.0, Load::Ball),
            310 => gun.fire(&mut world, time, 3.0, Load::Grape),
            450 => gun.fire(&mut world, time, 7.0, Load::Shell),
            _ => {}
        }
        gun.serve(&mut world, time);
        world.step(DT);
        time += DT;
        back = back.max(9.5 - gun.x(&world));
        if tick % 4 == 0 {
            picture(&world, &ground, folder, "guns", tick / 4);
        }
    }
    let voxels: usize = world.bodies.iter().map(|b| b.voxels.len()).sum();
    println!("guns: {} bodies, {voxels} voxels left, gun ran back {back:.1}, ends at x {:.1}, level {:.2}", world.bodies.len(), gun.x(&world), gun.level(&world));
}

fn bows(folder: &str) {
    let mut world = world(40, 28);
    let ground = Ground::new((0, 0), (40, 28), 0.0);

    // A straw target on a post.
    add(&mut world, block(10..12, 0..3, 6..8, DARK), true);
    let target = add(&mut world, block(12..13, 1..9, 3..11, THATCH), true);
    for ((_, y, z), m) in world.bodies[target].voxels.iter_mut() {
        let ring = (*y - 4).abs().max((*z - 6).abs());
        *m = if ring <= 1 { EARTH } else { THATCH };
    }
    world.materials.insert(THATCH, voxel_engine::matter::Stuff { catches: 0.0, ..voxel_engine::matter::Stuff::WOOD });
    // Crates on a stone, for the bullets.
    world.statics.extend(block(8..11, 0..3, 13..16, STONE));
    add(&mut world, block(8..11, 3..6, 13..16, WOOD), false);
    add(&mut world, block(9..11, 6..8, 13..15, WOOD), false);
    // A load hung from a beam, for the fire arrow.
    for z in [18, 25] {
        world.statics.extend(block(15..16, 0..14, z..z + 1, DARK));
    }
    world.statics.extend(block(15..16, 14..15, 18..26, DARK));
    let load = add(&mut world, block(14..17, 5..8, 20..23, WOOD), false);
    world.ropes.push(Rope::new(load, (15, 7, 21), [15.5, 14.0, 21.5], 6.5));

    for tick in 0..660 {
        // Eight arrows, one after another, each aimed a little differently.
        if (20..180).contains(&tick) && tick % 20 == 0 {
            let k = (tick - 20) / 20;
            let (dy, dz) = (((k * 5) % 7) as f32 - 3.0, ((k * 3) % 7) as f32 - 3.0);
            world.shoot(Shot::arrow([37.0, 4.0, 7.0], [-55.0, 8.4 + dy * 0.9, dz * 1.1]));
        }
        if (190..250).contains(&tick) && tick % 8 == 0 {
            let k = ((tick / 8) % 4) as f32;
            world.shoot(Shot::bullet([37.0, 4.0, 14.5], [-170.0, 6.0 + k * 4.0, k - 1.5]));
        }
        if tick == 250 {
            let mut arrow = Shot::arrow([37.0, 5.0, 21.5], [-45.0, 9.8, 0.0]);
            arrow.alight = true;
            world.shoot(arrow);
        }
        world.step(DT);
        if tick % 4 == 0 {
            picture(&world, &ground, folder, "bows", tick / 4);
        }
    }
    let stuck = world.shots.iter().filter(|s| s.stuck.is_some()).count();
    println!("bows: {stuck} arrows stuck, rope {}", world.ropes.first().map_or("gone".into(), |r| format!("broken {}", r.broken)));
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    guns(&folder);
    bows(&folder);
}
