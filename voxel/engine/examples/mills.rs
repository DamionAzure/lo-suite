//! A windmill and a watermill, each driving a millstone through gears.
//!
//!     cargo run --release -p voxel-engine --example mills -- /some/folder
//!
//! Writes wind-000.ppm ... (the gale turns the sails; a brake goes on near the end) and mill-000.ppm ... (falling water
//! turns the wheel; the water is shut off near the end).
use std::f32::consts::TAU;
use voxel_engine::ground::Ground;
use voxel_engine::math::Vec3;
use voxel_engine::physics::{Body, Physics};
use voxel_engine::render::{Canvas, Iso, Scene};
use voxel_engine::shaft::Vane;
use voxel_engine::water::Water;
use voxel_engine::world::{Cell, Voxels};

const CAMERA: Iso = Iso { origin: (150.0, 112.0), step: (4.0, 2.0), rise: 4.0 };
const DT: f32 = 1.0 / 60.0;
const X: Cell = (1, 0, 0);
const Y: Cell = (0, 1, 0);
const Z: Cell = (0, 0, 1);

/// Material: 1 wood, 2 dark wood, 3 iron, 4 stone, 5 sailcloth.
fn color(c: Cell, m: u8) -> [u8; 3] {
    let grain = ((c.0 * 3 + c.1 * 5 + c.2 * 7).rem_euclid(4) == 0) as u8 * 14;
    match m {
        2 => [108 - grain, 70 - grain, 42],
        3 => [78 - grain, 82 - grain, 96 - grain],
        4 => [152 - grain, 150 - grain, 154 - grain],
        5 => [226 - grain, 216 - grain, 190 - grain],
        _ => [160 - grain, 112 - grain, 64],
    }
}

fn plus(a: Cell, b: Cell, k: i32) -> Cell { (a.0 + b.0 * k, a.1 + b.1 * k, a.2 + b.2 * k) }

/// A straight run of voxels from `from`, `long` of them along `way`.
fn rod(v: &mut Voxels, from: Cell, way: Cell, long: i32, material: u8) {
    for k in 0..long {
        v.insert(plus(from, way, k), material);
    }
}

/// A toothed wheel in the plane of `u` and `w`: rim, teeth and four spokes.
fn cog(v: &mut Voxels, centre: Cell, (u, w): (Cell, Cell), radius: f32, teeth: u32) {
    let reach = radius as i32 + 2;
    for i in -reach..=reach {
        for j in -reach..=reach {
            let d = (i as f32).hypot(j as f32);
            let tooth = ((j as f32).atan2(i as f32) / TAU + 1.0) * teeth as f32;
            let material = if (radius - 1.0..=radius + 0.3).contains(&d) {
                2
            } else if d > radius && d <= radius + 1.1 && tooth.fract() < 0.5 {
                3
            } else if d < radius && (i == 0 || j == 0) {
                1
            } else {
                continue;
            };
            v.insert(plus(plus(centre, u, i), w, j), material);
        }
    }
}

fn middle(c: Cell) -> Vec3 { [c.0 as f32 + 0.5, c.1 as f32 + 0.5, c.2 as f32 + 0.5] }

/// Adds `voxels` (given in world cells) as a body on a shaft through the middle of cell `hub` along `axis`.
fn mounted(world: &mut Physics, voxels: Voxels, hub: Cell, axis: Cell) -> usize {
    let id = world.add(Body::at(voxels, [0.0; 3], false));
    world.mount(id, middle(hub), [axis.0 as f32, axis.1 as f32, axis.2 as f32]);
    id
}

fn new_world() -> Physics {
    let mut floor = Voxels::new();
    for x in -4..40 {
        for z in -4..32 {
            floor.insert((x, -1, z), 4);
        }
    }
    let mut world = Physics::new(floor);
    world.gravity = [0.0, -39.24, 0.0]; // voxels of 25 cm
    world
}

fn picture(world: &Physics, ground: &Ground, folder: &str, name: &str, frame: usize) {
    let mut scene = Scene::new();
    ground.draw(&mut scene);
    for (&c, &m) in world.statics.iter().filter(|(c, _)| c.1 >= 0) {
        scene.add_cell([c.0 as f32, c.1 as f32, c.2 as f32], color(c, m), None);
    }
    world.draw(&mut scene, color);
    let mut canvas = Canvas::new(290, 240);
    canvas.clear([18, 22, 30]);
    scene.draw(&CAMERA, &mut canvas);
    if let Some(water) = &world.water {
        water.draw(&CAMERA, &mut canvas);
    }
    std::fs::write(format!("{folder}/{name}-{frame:03}.ppm"), canvas.to_ppm()).expect("could not write a picture");
}

fn speed(world: &Physics, id: usize) -> f32 {
    (world.bodies[id].shaft.as_ref().map_or(0.0, |s| s.speed) * 100.0).round() / 100.0
}

fn windmill(folder: &str) {
    let mut world = new_world();
    // An open tower with a beam under each end of the windshaft. Moving parts need a clear gap round them.
    for (x, z) in [(7, 4), (19, 4), (7, 16), (19, 16)] {
        rod(&mut world.statics, (x, 0, z), Y, 15, 2);
    }
    for z in [4, 16] {
        rod(&mut world.statics, (7, 14, z), X, 13, 2);
    }

    // Windshaft: four sails at the front, the brake wheel behind.
    let hub = (13, 16, 18);
    let mut rotor = Voxels::new();
    rod(&mut rotor, (13, 16, 5), Z, 14, 1);
    cog(&mut rotor, (13, 16, 9), (X, Y), 3.6, 16);
    let mut vanes = Vec::new();
    for (dx, dy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
        let (out, side) = ((dx, dy, 0), (-dy, dx, 0));
        rod(&mut rotor, plus(hub, out, 1), out, 9, 1);
        for k in 3..10 {
            rod(&mut rotor, plus(plus(hub, out, k), side, 1), side, 2, 5);
        }
        // Each sail is twisted the same way: its face leans 30 degrees round from the wind.
        for k in [4, 6, 8] {
            let at = middle(plus(plus(hub, out, k), side, 1));
            vanes.push(Vane { at, normal: [side.0 as f32 * 0.5, side.1 as f32 * 0.5, 0.866], area: 6.0 });
        }
    }
    let rotor = mounted(&mut world, rotor, hub, Z);
    world.bodies[rotor].set_density(0.3);
    world.bodies[rotor].vanes = vanes;

    // The upright shaft, and the millstone on its own spindle.
    let mut upright = Voxels::new();
    rod(&mut upright, (13, 2, 11), Y, 11, 1);
    cog(&mut upright, (13, 12, 11), (X, Z), 2.3, 10);
    cog(&mut upright, (13, 2, 11), (X, Z), 3.8, 16);
    let upright = mounted(&mut world, upright, (13, 2, 11), Y);

    let mut stone = Voxels::new();
    cog(&mut stone, (19, 2, 11), (X, Z), 1.2, 6);
    rod(&mut stone, (19, 3, 11), Y, 2, 3);
    for x in -3..=3i32 {
        for z in -3..=3i32 {
            if x * x + z * z <= 10 {
                // A groove across the stone, to see it turn.
                stone.insert((19 + x, 5, 11 + z), if x == 0 { 2 } else { 4 });
            }
        }
    }
    let stone = mounted(&mut world, stone, (19, 2, 11), Y);

    world.gear(rotor, upright, 16.0 / 10.0);
    world.gear(upright, stone, -16.0 / 6.0);
    if let Some(s) = &mut world.bodies[stone].shaft {
        s.drag = 25.0; // grinding
    }
    world.gust = 0.4;

    let ground = Ground::new((0, 0), (30, 24), 0.0);
    for tick in 0..600 {
        if tick == 30 {
            world.wind = [0.0, 0.0, -60.0];
        }
        if tick == 420
            && let Some(s) = &mut world.bodies[rotor].shaft
        {
            s.brake = 6000.0;
        }
        world.step(DT);
        if tick % 6 == 0 {
            picture(&world, &ground, folder, "wind", tick / 6);
        }
        if tick == 419 || tick == 599 {
            println!("windmill at {tick}: sails {} upright {} stone {} rad/s", speed(&world, rotor), speed(&world, upright), speed(&world, stone));
        }
    }
}

fn watermill(folder: &str) {
    let mut world = new_world();
    // A trough on a post to bring the water in above the wheel.
    for z in 10..13 {
        rod(&mut world.statics, (2, 19, z), X, 10, 1);
    }
    for (x, z) in [(2, 9), (2, 13)] {
        rod(&mut world.statics, (x, 0, z), Y, 20, 2);
    }
    for z in [9, 13] {
        rod(&mut world.statics, (2, 20, z), X, 10, 2);
    }
    // Bearing posts for the two shafts, at the back.
    for x in [13, 21] {
        rod(&mut world.statics, (x, 0, 3), Y, 9, 2);
    }

    // The wheel: eight paddles on a drum, closed at the back so they hold water; a cog behind.
    let hub = (13, 9, 11);
    let mut wheel = Voxels::new();
    rod(&mut wheel, (13, 9, 4), Z, 9, 1);
    for z in 9..13 {
        for x in -8..=8i32 {
            for y in -8..=8i32 {
                let d = (x as f32).hypot(y as f32);
                let drum = (2.6..=4.0).contains(&d);
                let back = z == 9 && (2.6..=7.2).contains(&d);
                // Eight paddles: how far round from the nearest one, measured in voxels.
                let turn = (y as f32).atan2(x as f32) / (TAU / 8.0);
                let paddle = (3.0..=7.2).contains(&d) && (turn - turn.round()).abs() * (TAU / 8.0) * d < 0.6;
                if back || drum || (z > 9 && paddle) {
                    wheel.insert((13 + x, 9 + y, z), if back && !drum { 2 } else { 1 });
                }
            }
        }
    }
    cog(&mut wheel, (13, 9, 5), (X, Y), 4.6, 20);
    let wheel = mounted(&mut world, wheel, hub, Z);
    world.bodies[wheel].set_density(0.5);

    let mut spindle = Voxels::new();
    rod(&mut spindle, (21, 9, 4), Z, 11, 1);
    cog(&mut spindle, (21, 9, 5), (X, Y), 2.2, 10);
    cog(&mut spindle, (21, 9, 14), (X, Y), 2.8, 8);
    let spindle = mounted(&mut world, spindle, (21, 9, 11), Z);
    world.gear(wheel, spindle, -2.0);
    if let Some(s) = &mut world.bodies[spindle].shaft {
        s.drag = 500.0; // the work it is doing
    }
    world.water = Some(Water::new());

    let ground = Ground::new((0, 0), (30, 24), 0.0);
    let mut most = 0usize;
    for tick in 0..600 {
        if let Some(water) = &mut world.water {
            if tick < 420 {
                for k in 0..6 {
                    let spread = ((tick * 7 + k * 13) % 17) as f32 / 17.0;
                    water.pour([12.0 + spread, 19.4, 10.2 + k as f32 * 0.5], [6.0, 0.0, 0.0]);
                }
            }
            water.drops.retain(|d| d.pos[1] > 0.6); // runs away down the drain
            most = most.max(water.drops.len());
        }
        world.step(DT);
        if tick % 6 == 0 {
            picture(&world, &ground, folder, "mill", tick / 6);
        }
        if tick % 120 == 119 {
            println!("watermill at {tick}: wheel {} spindle {} rad/s", speed(&world, wheel), speed(&world, spindle));
        }
    }
    println!("watermill: at most {most} drops");
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    windmill(&folder);
    watermill(&folder);
}
