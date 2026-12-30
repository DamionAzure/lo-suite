//! Rain. Writes storm-*.ppm: fires are burning when a downpour starts. The ones in the open go out and the one under
//! the roof does not, the roof's gutter fills a stone trough until it spills, and the grass turns dark and wet.
//!
//! `cargo run --release -p voxel-engine --example rain -- out`
mod common;
use common::*;
use voxel_engine::{ground::Ground, matter::Stuff, rain::Rain, render::{Canvas, Scene}, water::Water};

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let mut world = world(40, 28);
    let mut ground = Ground::new((0, 0), (40, 28), 0.0);

    // An open shelter: a raised floor, four posts and a plank-and-stone roof.
    world.statics.extend(block(24..35, 0..1, 4..14, STONE));
    for (x, z) in [(24, 4), (34, 4), (24, 13), (34, 13)] {
        world.statics.extend(block(x..x + 1, 1..8, z..z + 1, DARK));
    }
    world.statics.extend(block(23..36, 8..9, 3..15, STONE));
    // The trough under the gutter.
    world.statics.extend(block(25..34, 0..3, 17..18, STONE));
    world.statics.extend(block(25..34, 0..3, 25..26, STONE));
    world.statics.extend(block(25..26, 0..3, 18..25, STONE));
    world.statics.extend(block(33..34, 0..3, 18..25, STONE));
    world.water = Some(Water::new());

    // The campfire is good dry logs, and will burn a long while.
    world.materials.insert(DARK, Stuff { burns: 40.0, ..Stuff::WOOD });
    // Wood alight: two stacks in the open, and one under the roof.
    for (x, y, z) in [(6, 0, 6), (14, 0, 17), (28, 1, 7)] {
        let id = add(&mut world, block(x..x + 4, y..y + 3, z..z + 4, if y == 1 { DARK } else { WOOD }), true);
        for dx in 0..4 {
            for dz in 0..4 {
                world.ignite(Some(id), (x + dx, y + 2, z + dz));
            }
        }
    }
    ground.ignite(8, 14);
    ground.ignite(16, 9);
    world.wind = [18.0, 0.0, 0.0];
    world.gust = 0.5;

    for tick in 0..840 {
        if tick == 150 {
            let mut rain = Rain::new(0.2, [-4.0, -4.0], [44.0, 32.0], 30.0);
            rain.pools = 0.0;
            world.rain = Some(rain);
        }
        // It builds from a few spots to a downpour.
        if let Some(rain) = &mut world.rain {
            rain.rate = (rain.rate + 0.006).min(1.2);
        }
        // What lands on the roof runs off through a spout into the trough.
        let caught = world.rain.iter().flat_map(|r| &r.landed).filter(|p| p[1] > 7.0).count();
        if let Some(water) = &mut world.water {
            for k in 0..caught {
                // Spread along the gutter, so that the drops do not all start on top of one another.
                if water.drops.len() < 900 {
                    let at = tick * 3 + k;
                    water.pour([26.8 + (at % 9) as f32 * 0.62, 7.4 - (at % 4) as f32 * 0.3, 15.3 + (k % 2) as f32 * 0.5], [0.0, -3.0, 7.5]);
                }
            }
            water.drops.retain(|d| d.pos[1] > -8.0);
        }
        world.step(DT);
        ground.update(&mut world, DT);
        if tick % 5 == 0 {
            let mut scene = Scene::new();
            world.draw_statics(&mut scene, |c, m| (c.1 >= 0).then(|| color(c, m)));
            ground.draw(&mut scene);
            world.draw(&mut scene, color);
            let mut canvas = Canvas::new(292, 216);
            let grey = world.rain.as_ref().map_or(0.0, |r| (r.rate / 1.2).min(1.0));
            canvas.clear([18 + (grey * 16.0) as u8, 22 + (grey * 20.0) as u8, 30 + (grey * 26.0) as u8]);
            scene.draw(&CAMERA, &mut canvas);
            if let Some(water) = &world.water {
                water.draw(&CAMERA, &mut canvas);
            }
            world.draw_effects(&CAMERA, &mut canvas, shade);
            ground.draw_debris(&CAMERA, &mut canvas);
            std::fs::write(format!("{folder}/storm-{:03}.ppm", tick / 5), canvas.to_ppm()).expect("could not write a picture");
        }
        if tick % 120 == 119 {
            let drops = world.water.as_ref().map_or(0, |w| w.drops.len());
            println!("t{}: {} flames, {drops} drops of water, wet at (10,10) {:.2}", tick + 1, world.flames().count(), ground.column(10, 10).map_or(0.0, |c| c.wet));
        }
    }
}
