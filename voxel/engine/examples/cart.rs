//! A horse cart: one rigid bed with three trees on it, two wheels that turn on hinges, drawn by its shafts past a steep bank.
//! The horse is not a physics body: the game walks it, and the cart is pinned to it.
//!
//!     cargo run --release -p voxel-engine --example cart -- /some/folder
//!
//! Writes roped-000.ppm ... (the load lashed down) and loose-000.ppm ... (the same ride without ropes) into the folder.
use voxel_engine::ground::Ground;
use voxel_engine::math::{Vec3, add, len, mul, scale, sub};
use voxel_engine::physics::{Body, Joint, Physics};
use voxel_engine::render::{Canvas, Iso, Scene};
use voxel_engine::world::Voxels;

const CAMERA: Iso = Iso { origin: (170.0, 30.0), step: (4.0, 2.0), rise: 4.0 };
const DT: f32 = 1.0 / 60.0;
const WALK: [(f32, f32); 3] = [(46.0, 12.0), (58.0, 19.0), (62.0, 36.0)];
/// Voxels per second, and radians per second.
const PACE: f32 = 7.0;
const TURN: f32 = 0.8;
/// How high the bank gets, in voxels.
const BANK: i32 = 8;

/// Cell, material: 1 wood, 2 dark wood, 3 iron, 4 crate, 5 spoke.
fn color(c: (i32, i32, i32), m: u8) -> [u8; 3] {
    match m {
        2 => [98, 66, 40],
        3 => [70, 72, 82],
        4 => if (c.0 * 3 + c.2 * 5).rem_euclid(4) == 0 { [128, 88, 52] } else { [142, 100, 58] },
        5 => [222, 184, 116],
        6 => [52, 112 - (c.0 + c.2).rem_euclid(3) as u8 * 10, 52],
        _ => [146, 102, 60],
    }
}

/// A 14 by 8 bed with low sides and two shafts out of the front (+x), one each side of the horse.
fn bed() -> Voxels {
    let mut v = Voxels::new();
    for x in 0..14 {
        for z in 0..8 {
            v.insert((x, 0, z), 1);
            if z == 0 || z == 7 || x == 0 || x == 13 {
                v.insert((x, 1, z), 2);
                v.insert((x, 2, z), 2);
            }
        }
    }
    for x in 14..24 {
        v.insert((x, 0, 1), 2);
        v.insert((x, 0, 6), 2);
    }
    v
}

/// An iron rim, four spokes and a hub, so that you can see it turn.
fn wheel() -> Voxels {
    let mut v = Voxels::new();
    for x in -3..=3i32 {
        for y in -3..=3i32 {
            let d = x * x + y * y;
            if d > 10 {
                continue;
            }
            if d >= 7 {
                v.insert((x, y, 0), 3);
            } else if x == 0 || y == 0 {
                v.insert((x, y, 0), if d == 0 { 3 } else { 5 });
            }
        }
    }
    v
}

/// A standing horse facing +x, three voxels wide, as (cell, colour). The cell (0, 0, 0) is on the ground below the
/// middle of its back, and z = 0 is its middle.
fn horse() -> Vec<((i32, i32, i32), [u8; 3])> {
    const COAT: [u8; 3] = [150, 92, 52];
    const HAIR: [u8; 3] = [52, 34, 26];
    const HOOF: [u8; 3] = [36, 30, 30];
    let mut out = Vec::new();
    let mut block = |x: std::ops::Range<i32>, y: std::ops::Range<i32>, z: std::ops::RangeInclusive<i32>, color| {
        for i in x {
            for j in y.clone() {
                for k in z.clone() {
                    out.push(((i, j, k), color));
                }
            }
        }
    };
    for x in [-4, 3] {
        for z in [-1, 1] {
            block(x..x + 1, 0..1, z..=z, HOOF);
            block(x..x + 1, 1..3, z..=z, COAT);
        }
    }
    block(-4..4, 3..6, -1..=1, COAT); // body
    block(3..5, 6..8, 0..=0, COAT); // neck
    block(4..7, 8..10, -1..=1, COAT); // head
    block(2..3, 6..8, 0..=0, HAIR); // mane
    block(3..5, 8..10, 0..=0, HAIR);
    block(4..5, 10..11, -1..=-1, HAIR); // ears
    block(4..5, 10..11, 1..=1, HAIR);
    block(-5..-4, 2..6, 0..=0, HAIR); // tail
    out
}

/// A small felled tree, 12 voxels of trunk with a tuft of leaves standing up past its back end.
fn tree() -> Voxels {
    let mut v = Voxels::new();
    for x in 0..12 {
        for y in 0..2 {
            for z in 0..3 {
                v.insert((x, y, z), 4);
            }
        }
    }
    for x in -3..1 {
        for z in 0..3 {
            v.insert((x, 2, z), 6);
        }
    }
    v
}

fn run(folder: &str, name: &str, roped: bool) {
    let mut floor = Voxels::new();
    for x in -8..80 {
        for z in -8..52 {
            floor.insert((x, -1, z), 1);
        }
    }
    // A stone bank under the near wheel only, climbing to a sharp drop: it tips the cart hard over.
    let bump: Vec<_> = (24..42)
        .flat_map(|x| (16..20).flat_map(move |z| (0..=((x - 24) / 2).min(BANK - 1)).map(move |y| (x, y, z))))
        .collect();
    for &c in &bump {
        floor.insert(c, 3);
    }
    let mut world = Physics::new(floor);
    world.gravity = [0.0, -39.24, 0.0]; // voxels of 25 cm

    let cart = world.add(Body::at(bed(), [4.0, 3.0, 8.0], false));
    // Three trees: two side by side and one on top, their crowns hanging out of the back.
    // The top one sits a voxel further forward, clear of the leaves of the two under it.
    let trees: Vec<usize> = [(5.0, 1.0, 1.0), (5.0, 1.0, 4.0), (6.0, 3.0, 2.5)]
        .map(|(x, y, z)| world.add(Body::at(tree(), [x, 3.0 + y, 8.0 + z], false)))
        .to_vec();
    if roped {
        // Each end of each tree is tied down to the top of the sides of the cart, slanting in toward the middle so
        // that it cannot slide forward or back.
        for (n, &log) in trees.iter().enumerate() {
            let body = &world.bodies[log];
            let corner = body.to_world([0.0; 3], &body.axes());
            for x in [1, 10] {
                for side in [0.0, 8.0] {
                    // The lower two only need their own side.
                    if (n == 0 && side > 0.0) || (n == 1 && side == 0.0) {
                        continue;
                    }
                    world.lash(log, (x, 1, 1), cart, [corner[0] + x as f32 + 0.5 + if x == 1 { 3.0 } else { -3.0 }, 6.0, 8.0 + side]);
                }
            }
        }
    }
    for z in [6.0, 17.0] {
        let mut body = Body::at(wheel(), [10.5, 3.0, z], false);
        body.make_wheel(3.5);
        let centre = body.pos;
        let id = world.add(body);
        world.hinge(cart, id, centre, [0.0, 0.0, 1.0]);
    }
    // The shafts are pinned to the middle of the horse.
    let grip = [22.0, 0.5, 4.0];
    let mut hitch: Vec3 = [26.0, 3.5, 12.0];
    let mut heading = 0.0f32; // 0 faces +x, a quarter turn faces +z
    world.joints.push(Joint { body: cart, at: grip, other: None, anchor: hitch });
    let held = world.joints.len() - 1;

    let local = |world: &Physics, t: usize| world.bodies[cart].to_local(world.bodies[t].pos, &world.bodies[cart].axes());
    let loaded: Vec<Vec3> = trees.iter().map(|&t| local(&world, t)).collect();
    let mut worst = 0.0f32;
    let mut ground = Ground::new((0, 0), (70, 42), 0.0);
    let (mut next, mut frame) = (0, 0);
    let horse = horse();
    for tick in 0..660 {
        if tick > 45 && next < WALK.len() {
            let (dx, dz) = (WALK[next].0 - hitch[0], WALK[next].1 - hitch[2]);
            if dx.hypot(dz) < 2.0 {
                next += 1;
            } else {
                // Turn toward the next point the short way round, a little at a time, and walk where it faces.
                let off = dz.atan2(dx) - heading;
                let off = off.sin().atan2(off.cos());
                heading += off.clamp(-TURN * DT, TURN * DT);
                hitch = add(hitch, scale([heading.cos(), 0.0, heading.sin()], PACE * DT));
            }
        }
        world.joints[held].anchor = hitch;
        world.step(DT);
        ground.update(&mut world, DT);
        for (&t, &was) in trees.iter().zip(&loaded) {
            worst = worst.max(len(sub(local(&world, t), was)));
        }
        if tick % 6 != 0 {
            continue;
        }

        let mut scene = Scene::new();
        ground.draw(&mut scene);
        for &c in &bump {
            scene.add_cell([c.0 as f32, c.1 as f32, c.2 as f32], [140, 140, 146], None);
        }
        world.draw(&mut scene, color);
        let facing = [[heading.cos(), 0.0, heading.sin()], [0.0, 1.0, 0.0], [-heading.sin(), 0.0, heading.cos()]];
        for &((x, y, z), coat) in &horse {
            let center = add([hitch[0], 0.0, hitch[2]], mul(&facing, [x as f32 + 0.5, y as f32 + 0.5, z as f32]));
            scene.add_oriented(center, facing, coat, None);
        }
        let mut canvas = Canvas::new(460, 290);
        canvas.clear([18, 22, 30]);
        scene.draw(&CAMERA, &mut canvas);
        ground.draw_debris(&CAMERA, &mut canvas);
        let dot = |p: Vec3| {
            let (x, y) = CAMERA.project(sub(p, [0.5; 3]));
            (x + 4, y + 4)
        };
        for rope in &world.ropes {
            let tie = world.spike_point(rope).expect("rope lost its voxel");
            canvas.line(dot(add(tie, [0.0, 0.7, 0.0])), dot(world.end_point(rope)), [232, 206, 140]);
        }
        std::fs::write(format!("{folder}/{name}-{frame:03}.ppm"), canvas.to_ppm()).expect("could not write a picture");
        frame += 1;
    }
    // How far each tree has shifted from where it was loaded, measured in the cart's own frame.
    let bed = &world.bodies[cart];
    let now: Vec<Vec3> = trees.iter().map(|&t| bed.to_local(world.bodies[t].pos, &bed.axes())).collect();
    let moved: Vec<f32> = now.iter().zip(&loaded).map(|(&a, &b)| len(sub(a, b))).collect();
    println!("{name}: {frame} pictures, cart at {:?}, trees shifted {moved:.1?}, worst during the trip {worst:.1}", bed.pos);
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    run(&folder, "roped", true);
    run(&folder, "loose", false);
}
