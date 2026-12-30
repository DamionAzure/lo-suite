//! A misty field with a pond, sentries and a campfire. The fire burns itself a clearing, the fog hangs on over the
//! water, and then a wind gets up and carries it off. Writes fog-*.ppm.
//!
//!     cargo run --release -p voxel-engine --example fog -- /some/folder
mod common;
use common::*;
use voxel_engine::{fog::Fog, ground::Ground, matter::Stuff, water::Water};

const LOG: u8 = 20;

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let mut world = world(44, 30);
    world.materials.insert(LOG, Stuff { burns: 60.0, ..Stuff::WOOD });
    let ground = Ground::new((-4, -4), (48, 34), 0.0);

    // The pond, inside a low stone lip.
    for x in 27..40 {
        for z in 4..17 {
            if x == 27 || x == 39 || z == 4 || z == 16 {
                world.statics.insert((x, 0, z), STONE);
            }
        }
    }
    let mut water = Water::new();
    water.fill([28.0, 0.0, 5.0], [39.0, 0.9, 16.0]);
    world.water = Some(water);

    // Sentries, each a little further off than the last.
    for (x, z) in [(16, 24), (22, 19), (19, 9), (6, 6), (38, 24)] {
        add(&mut world, block(x..x + 2, 0..3, z..z + 2, WHITE), true);
        add(&mut world, block(x..x + 2, 3..6, z..z + 2, RED), true);
        add(&mut world, block(x..x + 2, 6..7, z..z + 2, SKIN), true);
        add(&mut world, block(x..x + 2, 7..9, z..z + 2, BLACK), true);
    }
    let fire = add(&mut world, block(9..13, 0..2, 19..23, LOG), true);
    for x in 9..13 {
        for z in 19..23 {
            world.ignite(Some(fire), (x, 0, z));
        }
    }
    world.fog = Some(Fog::new(0.11, [-4.0, -4.0], [48.0, 34.0], 11.0));

    for tick in 0..960 {
        if tick == 540 {
            (world.wind, world.gust) = ([20.0, 0.0, 6.0], 0.3);
        }
        world.step(DT);
        if tick % 6 == 0 {
            save(&canvas(&world, &ground, dress, shade), &folder, "fog", tick / 6);
        }
        if tick % 180 == 179 {
            let by_fire = world.fog_between([11.0, 4.0, 14.0], [11.0, 4.0, 28.0]);
            let across = world.fog_between([4.0, 4.0, 10.0], [40.0, 4.0, 10.0]);
            println!("t{}: by the fire {by_fire:.2}, across the field {across:.2}", tick + 1);
        }
    }
}
