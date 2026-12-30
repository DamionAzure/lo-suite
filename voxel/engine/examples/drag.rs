//! A felled tree is spiked, roped and dragged off by a player, past a rock. On grass it tears out a track; in snow it
//! ploughs a path.
//!
//!     cargo run --release -p voxel-engine --example drag -- /some/folder
//!
//! Writes grass-000.ppm ... and snow-000.ppm ... (one picture every tenth of a second) into the folder.
use voxel_engine::ground::Ground;
use voxel_engine::math::{Vec3, add, len, scale, sub};
use voxel_engine::physics::{Body, Physics, Rope};
use voxel_engine::render::{Canvas, Iso, Scene};
use voxel_engine::world::Voxels;

const CAMERA: Iso = Iso { origin: (150.0, 34.0), step: (4.0, 2.0), rise: 4.0 };
const DT: f32 = 1.0 / 60.0;
/// The walk, as points on the ground (x, z), in voxels of 25 cm.
const WALK: [(f32, f32); 3] = [(38.0, 14.0), (47.0, 22.0), (52.0, 34.0)];

fn tree() -> Voxels {
    let mut v = Voxels::new();
    // Trunk, lying along x.
    for x in 4..20 {
        for y in 0..3 {
            for z in 0..3 {
                v.insert((x, y, z), 1);
            }
        }
    }
    // The crown at the far end.
    for x in 0..5 {
        for y in 0..4 {
            for z in -2..5 {
                if (x + y * 2 + z * 3) % 5 != 0 {
                    v.insert((x, y, z), 2);
                }
            }
        }
    }
    v
}

fn bark(c: (i32, i32, i32), m: u8) -> [u8; 3] {
    let grain = if (c.0 * 3 + c.1 * 5 + c.2 * 7).rem_euclid(4) == 0 { 14 } else { 0 };
    match m {
        2 => [52, 112 - grain, 52],
        3 => [130, 130, 138],
        _ => [128 - grain, 88 - grain, 52],
    }
}

fn run(folder: &str, name: &str, snow: f32) {
    let mut floor = Voxels::new();
    for x in -8..72 {
        for z in -8..48 {
            floor.insert((x, -1, z), 1);
        }
    }
    // A rock that the crown swings into.
    for x in 33..36 {
        for z in 21..24 {
            for y in 0..2 {
                floor.insert((x, y, z), 3);
            }
        }
    }
    let rock: Vec<_> = floor.iter().filter(|&(c, _)| c.1 >= 0).map(|(&c, _)| c).collect();

    let mut world = Physics::new(floor);
    // Voxels are 25 cm, so gravity is four times as many voxels per second squared.
    world.gravity = [0.0, -39.24, 0.0];
    let log = world.add(Body::at(tree(), [6.0, 0.0, 12.0], false));
    let mut ground = Ground::new((0, 0), (62, 38), snow);

    // Drive the spike into the top of the trunk near its front end, and tie the rope to it.
    let spike = (18, 2, 1);
    let start = world.spike_point(&Rope::new(log, spike, [0.0; 3], 0.0)).expect("no voxel to spike");
    let mut player: Vec3 = [start[0] + 6.0, 0.0, start[2]];
    let hand = |p: Vec3| add(p, [0.0, 4.0, 0.0]);
    world.ropes.push(Rope::new(log, spike, hand(player), 6.0));

    let mut next = 0;
    let (mut frame, mut hardest) = (0, 0.0f32);
    for tick in 0..540 {
        // Half a second to settle, then walk; wait when the rope is stretched (the load is stuck or heavy).
        if tick > 30 && next < WALK.len() {
            let to = [WALK[next].0 - player[0], 0.0, WALK[next].1 - player[2]];
            let far = len(to);
            let stretch = world.spike_point(&world.ropes[0]).map_or(0.0, |p| len(sub(hand(player), p)) - 6.0);
            if far < 0.3 {
                next += 1;
            } else if stretch < 1.5 {
                player = add(player, scale(to, (7.0 * DT).min(far) / far));
            }
        }
        world.ropes[0].end = hand(player);
        world.step(DT);
        ground.update(&mut world, DT);
        hardest = hardest.max(world.ropes[0].tension);
        if tick % 6 != 0 {
            continue;
        }

        let mut scene = Scene::new();
        ground.draw(&mut scene);
        for &c in &rock {
            scene.add_cell([c.0 as f32, c.1 as f32, c.2 as f32], [140, 140, 146], None);
        }
        world.draw(&mut scene, bark);
        let tip = world.spike_point(&world.ropes[0]).expect("spike lost");
        for y in 0..2 {
            scene.add_cell([tip[0] - 0.5, tip[1] + 0.5 + y as f32, tip[2] - 0.5], [190, 196, 206], None);
        }
        for y in 0..7 {
            let color = if y > 4 { [224, 168, 128] } else if y > 1 { [184, 64, 56] } else { [52, 62, 92] };
            for x in 0..2 {
                for z in 0..2 {
                    let at = [player[0] + x as f32 - 1.0, y as f32, player[2] + z as f32 - 1.0];
                    scene.add_cell(at, color, None);
                }
            }
        }
        let mut canvas = Canvas::new(420, 260);
        canvas.clear([18, 22, 30]);
        scene.draw(&CAMERA, &mut canvas);
        let dot = |p: Vec3| {
            let (x, y) = CAMERA.project(sub(p, [0.5; 3]));
            (x + 4, y + 4)
        };
        canvas.line(dot(add(tip, [0.0, 2.0, 0.0])), dot(add(hand(player), [0.0, 0.5, 0.0])), [214, 184, 120]);
        ground.draw_debris(&CAMERA, &mut canvas);
        std::fs::write(format!("{folder}/{name}-{frame:03}.ppm"), canvas.to_ppm()).expect("could not write a picture");
        frame += 1;
    }
    let bare = (0..62).flat_map(|x| (0..38).map(move |z| (x, z))).filter(|&(x, z)| ground.column(x, z).is_some_and(|c| c.bare)).count();
    println!("{name}: {frame} pictures, hardest pull {hardest:.0}, bare columns {bare}, player at {player:?}, log at {:?}", world.bodies[log].pos);
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    run(&folder, "grass", 0.0);
    run(&folder, "snow", 1.6);
}
