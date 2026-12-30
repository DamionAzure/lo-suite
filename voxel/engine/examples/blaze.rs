//! Fire, wind and pressure. Writes fire-*.ppm (a fire arrow sets the grass alight and the wind takes it into a
//! thatched hut) and flood-*.ppm (a reservoir fills, its jet reaches further as it deepens, the earth bank bursts
//! and the flood puts the fires out below).
//!
//! `cargo run --release -p voxel-engine --example blaze -- out`
mod common;
use common::*;
use voxel_engine::{ground::Ground, shot::Shot, water::Water};

fn fire(folder: &str) {
    let mut world = world(40, 28);
    let mut ground = Ground::new((0, 0), (40, 28), 0.0);

    // A hut: plank walls with a door and a thatched roof.
    let mut hut = block(20..32, 0..6, 8..19, WOOD);
    hut.retain(|&(x, y, z), _| (x == 20 || x == 31 || z == 8 || z == 18) && !(z == 18 && (24..28).contains(&x) && y < 4));
    for (k, inset) in (0..5).enumerate() {
        hut.extend(block(20..32, 6 + k as i32..7 + k as i32, 8 + inset..19 - inset, THATCH));
    }
    add(&mut world, hut, true);
    add(&mut world, block(8..11, 0..3, 16..19, THATCH), false); // a hay bale

    world.wind = [28.0, 0.0, 0.0];
    world.gust = 0.4;
    for tick in 0..1500 {
        if tick == 20 {
            let mut arrow = Shot::arrow([1.0, 7.0, 13.0], [24.0, 2.0, 0.0]);
            arrow.alight = true;
            world.shoot(arrow);
        }
        world.step(DT);
        ground.update(&mut world, DT);
        if tick % 15 == 0 {
            picture(&world, &ground, folder, "fire", tick / 15);
        }
        if tick % 300 == 299 {
            let voxels: usize = world.bodies.iter().map(|b| b.voxels.len()).sum();
            println!("fire at {tick}: {} flames, {voxels} voxels left", world.flames().count());
        }
    }
}

fn flood(folder: &str) {
    let mut world = world(40, 28);
    let mut ground = Ground::new((0, 0), (40, 28), 0.0);
    // A stone reservoir with an earth bank on its low side, and a small outlet in the near wall.
    world.statics.extend(block(2..15, 0..9, 6..7, STONE));
    world.statics.extend(block(2..15, 0..4, 17..18, STONE));
    world.statics.extend(block(2..3, 0..9, 7..17, STONE));
    world.statics.extend(block(14..15, 0..8, 7..17, EARTH));
    world.statics.extend(block(2..15, 4..9, 17..18, STONE));
    world.statics.remove(&(12, 0, 17));
    // Wood burning below the bank.
    for (x, z) in [(22, 9), (24, 15), (29, 12)] {
        let id = add(&mut world, block(x..x + 3, 0..3, z..z + 3, WOOD), false);
        for k in 0..3 {
            world.ignite(Some(id), (x + k, 2, z + 1));
        }
    }
    let mut water = Water::new();
    water.fill([3.0, 0.0, 7.0], [14.0, 2.5, 17.0]);
    world.water = Some(water);
    world.wind = [-30.0, 0.0, 0.0];

    let mut burst = None;
    let banked = |world: &voxel_engine::physics::Physics| world.statics.values().filter(|&&m| m == EARTH).count();
    let whole = banked(&world);
    for tick in 0..780 {
        if let Some(water) = &mut world.water {
            if burst.is_none() {
                for k in 0..6 {
                    let spread = ((tick * 7 + k * 13) % 17) as f32 / 17.0;
                    water.pour([4.0 + spread, 9.5, 8.5 + k as f32 * 1.3], [3.0, 0.0, 0.0]);
                }
            }
            water.drops.retain(|d| d.pos[0] < 42.0 && d.pos[2] < 30.0 && d.pos[2] > -2.0);
        }
        world.step(DT);
        ground.update(&mut world, DT);
        if burst.is_none() && banked(&world) < whole {
            burst = Some(tick);
        }
        if tick % 6 == 0 {
            picture(&world, &ground, folder, "flood", tick / 6);
        }
    }
    println!("flood: bank burst at tick {burst:?}, {} flames left", world.flames().count());
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    fire(&folder);
    flood(&folder);
}
