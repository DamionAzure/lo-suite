//! A steam works: a wood fire under an iron boiler, a jet of steam on a paddle wheel, and gears. Writes
//! works-*.ppm (the throttle opens, the wheel turns, then a bucket of water goes on the fire) and burst-*.ppm (the
//! safety valve is tied down and the throttle left shut).
//!
//!     cargo run --release -p voxel-engine --example steam -- /some/folder
mod common;
use common::*;
use std::f32::consts::TAU;
use voxel_engine::{ground::Ground, matter::Stuff, physics::Body, steam::Boiler, water::Water, world::Voxels};

const LOG: u8 = 20;

/// A toothed wheel in the x-y plane at depth `z`.
fn cog(v: &mut Voxels, (cx, cy, z): (i32, i32, i32), radius: f32, teeth: u32) {
    let reach = radius as i32 + 2;
    for i in -reach..=reach {
        for j in -reach..=reach {
            let d = (i as f32).hypot(j as f32);
            let tooth = ((j as f32).atan2(i as f32) / TAU + 1.0) * teeth as f32;
            let material = if (radius - 1.0..=radius + 0.3).contains(&d) {
                DARK
            } else if d > radius && d <= radius + 1.1 && tooth.fract() < 0.5 {
                IRON
            } else if d < radius && (i == 0 || j == 0) {
                WOOD
            } else {
                continue;
            };
            v.insert((cx + i, cy + j, z), material);
        }
    }
}

/// Eight spokes with a broad paddle on the end of each.
fn paddle_wheel(v: &mut Voxels, (cx, cy, z): (i32, i32, i32)) {
    for blade in 0..8 {
        let (sin, cos) = (blade as f32 / 8.0 * TAU).sin_cos();
        for k in 1..=14 {
            let r = k as f32 * 0.5;
            let at = |z| (cx + (cos * r).round() as i32, cy + (sin * r).round() as i32, z);
            if r >= 5.0 {
                for wide in -1..=1 {
                    v.insert(at(z + wide), if blade % 4 == 0 { RED } else { WOOD });
                }
            } else {
                v.insert(at(z), DARK);
            }
        }
    }
}

fn scene(folder: &str, name: &str, burst: bool) {
    let mut world = world(38, 28);
    world.materials.insert(LOG, Stuff { burns: 60.0, ..Stuff::WOOD });
    world.water = Some(Water::new());
    let ground = Ground::new((-4, -4), (42, 32), 0.0);
    // The brick hearth, open at the front.
    for y in 0..3 {
        for x in 6..14 {
            world.statics.insert((x, y, 8), STONE);
        }
        for z in 8..16 {
            world.statics.insert((6, y, z), STONE);
            world.statics.insert((13, y, z), STONE);
        }
    }
    let logs = add(&mut world, block(8..12, 0..2, 10..14, LOG), true);
    for x in 8..12 {
        for z in 10..14 {
            world.ignite(Some(logs), (x, 0, z));
        }
    }
    // The boiler: a hollow iron box with a chimney.
    let mut shell = block(6..14, 3..9, 8..16, IRON);
    for c in block(7..13, 4..8, 9..15, IRON).keys() {
        shell.remove(c);
    }
    shell.extend(block(7..9, 9..13, 9..11, DARK));
    let shell = add(&mut world, shell, true);
    for x in 14..16 {
        world.statics.insert((x, 5, 11), IRON);
    }
    let mut boiler = Boiler::new([10.0, 1.0, 12.0], [16.2, 5.5, 11.5], [1.0, 0.0, 0.0]);
    boiler.shell = Some(shell);
    if burst {
        boiler.valve = None;
    }
    world.boilers.push(boiler);

    // The wheel and its big cog turn on one shaft; the little cog is driven off it.
    let mut wheel = Voxels::new();
    paddle_wheel(&mut wheel, (23, 10, 11));
    cog(&mut wheel, (23, 10, 1), 4.0, 12);
    for z in 1..=11 {
        wheel.insert((23, 10, z), IRON);
    }
    let wheel = world.add(Body::at(wheel, [0.0; 3], false));
    world.mount(wheel, [23.5, 10.5, 11.5], [0.0, 0.0, 1.0]);
    let mut pinion = Voxels::new();
    cog(&mut pinion, (30, 10, 1), 2.0, 7);
    pinion.insert((30, 10, 1), IRON);
    let pinion = world.add(Body::at(pinion, [0.0; 3], false));
    world.mount(pinion, [30.5, 10.5, 1.5], [0.0, 0.0, 1.0]);
    world.gear(wheel, pinion, -12.0 / 7.0);
    world.bodies[pinion].shaft.as_mut().unwrap().drag = 400.0;
    for y in 0..11 {
        world.statics.insert((23, y, -1), DARK);
        world.statics.insert((30, y, -1), DARK);
    }

    for tick in 0..if burst { 900 } else { 1320 } {
        if !burst {
            if tick == 300 {
                world.boilers[0].throttle = 1.0;
            }
            // The bucket.
            if (900..990).contains(&tick) {
                let water = world.water.as_mut().unwrap();
                for k in 0..4 {
                    water.pour([8.4 + k as f32 * 1.05, 2.7, 15.2], [0.0, 2.0, -5.0 - ((tick + k * 2) % 6) as f32 * 2.2]);
                }
            }
        }
        world.step(DT);
        if tick % 6 == 0 {
            let mut picture = canvas(&world, &ground, dress, shade);
            gauge(&mut picture, &world.boilers[0]);
            save(&picture, folder, name, tick / 6);
        }
        if tick % 180 == 179 {
            let b = &world.boilers[0];
            let turning = world.bodies[wheel].shaft.as_ref().map_or(0.0, |s| s.speed);
            println!("{name} t{}: {:.1} atm, {:.0} water, {} flames, wheel {turning:.1} rad/s{}", tick + 1, b.pressure, b.water, world.flames().count(), if b.burst { ", BURST" } else { "" });
        }
    }
}

/// A pressure gauge in the corner: the white tick is where the safety valve opens.
fn gauge(canvas: &mut voxel_engine::render::Canvas, boiler: &Boiler) {
    let bar = |canvas: &mut voxel_engine::render::Canvas, high: i32, color| {
        for x in [12, 14, 16] {
            canvas.line((x, 72), (x, 72 - high), color);
        }
    };
    bar(canvas, 60, [52, 56, 68]);
    let full = (boiler.pressure / boiler.strength).min(1.0);
    if full > 0.02 {
        bar(canvas, (full * 60.0) as i32, [(90.0 + 165.0 * full) as u8, (210.0 - 150.0 * full) as u8, 70]);
    }
    if let Some(valve) = boiler.valve {
        let y = 72 - (valve / boiler.strength * 60.0) as i32;
        canvas.line((9, y), (20, y), [235, 238, 245]);
    }
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    scene(&folder, "works", false);
    scene(&folder, "burst", true);
}
