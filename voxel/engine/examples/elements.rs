//! Water, wind, ropes and chains.
//!
//!     cargo run --release -p voxel-engine --example elements -- /some/folder
//!
//! Writes storm-000.ppm ... (a dam opens over snow in a gale) and pull-000.ppm ... (the same stone hauled by a rope,
//! which snaps, and by a chain, which does not).
use voxel_engine::ground::Ground;
use voxel_engine::physics::{Body, Physics, Rope};
use voxel_engine::render::{Canvas, Iso, Scene};
use voxel_engine::water::Water;
use voxel_engine::world::Voxels;

const CAMERA: Iso = Iso { origin: (160.0, 40.0), step: (4.0, 2.0), rise: 4.0 };
const DT: f32 = 1.0 / 60.0;
const SIZE: (i32, i32) = (56, 36);

/// Material: 1 wood, 2 leaves, 3 stone, 4 iron.
fn color(c: (i32, i32, i32), m: u8) -> [u8; 3] {
    let grain = ((c.0 * 3 + c.1 * 5 + c.2 * 7).rem_euclid(4) == 0) as u8 * 14;
    match m {
        2 => [70, 140 - grain, 60],
        3 => [132 - grain, 132 - grain, 140 - grain],
        4 => [74 - grain, 70 - grain, 92 - grain],
        _ => [142 - grain, 96 - grain, 56],
    }
}

fn block(size: (i32, i32, i32), material: u8) -> Voxels {
    let mut v = Voxels::new();
    for x in 0..size.0 {
        for y in 0..size.1 {
            for z in 0..size.2 {
                v.insert((x, y, z), material);
            }
        }
    }
    v
}

fn new_world() -> Physics {
    let mut floor = Voxels::new();
    for x in -8..SIZE.0 + 8 {
        for z in -8..SIZE.1 + 8 {
            floor.insert((x, -1, z), 3);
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
    let mut canvas = Canvas::new(420, 260);
    canvas.clear([18, 22, 30]);
    scene.draw(&CAMERA, &mut canvas);
    if let Some(water) = &world.water {
        water.draw(&CAMERA, &mut canvas);
    }
    ground.draw_debris(&CAMERA, &mut canvas);
    world.draw_ropes(&CAMERA, &mut canvas);
    std::fs::write(format!("{folder}/{name}-{frame:03}.ppm"), canvas.to_ppm()).expect("could not write a picture");
}

fn storm(folder: &str) {
    let mut world = new_world();
    // A tank of stone with a gate in the side facing the field, and a low wall to hide behind.
    let mut gate = Vec::new();
    for x in 0..=11 {
        for z in 4..=22 {
            if x == 0 || x == 11 || z == 4 || z == 22 {
                for y in 0..5 {
                    world.statics.insert((x, y, z), 3);
                    if x == 11 && (10..=16).contains(&z) {
                        gate.push((x, y, z));
                    }
                }
            }
        }
    }
    for x in 34..44 {
        for y in 0..3 {
            world.statics.insert((x, y, 20), 3);
        }
    }
    let mut water = Water::new();
    water.fill([1.0, 0.0, 5.0], [11.0, 4.6, 22.0]);
    world.water = Some(water);

    let logs = [(17.0, 9.0), (20.0, 14.0)].map(|(x, z)| world.add(Body::at(block((2, 2, 7), 1), [x, 0.0, z], false)));
    let iron = world.add(Body::at(block((3, 2, 3), 4), [14.0, 0.0, 12.0], false));
    world.bodies[iron].set_density(12.0);
    // Two heaps of leaves: one in the open and one behind the wall.
    let leaves = [(27.0, 6.0), (30.0, 10.0), (36.0, 22.0), (40.0, 22.0)].map(|(x, z)| {
        let id = world.add(Body::at(block((2, 1, 2), 2), [x, 0.0, z], false));
        world.bodies[id].set_density(0.15);
        id
    });
    // A rope and a chain hung slack between two posts.
    let posts = [26.0, 44.0].map(|x| world.add(Body::at(block((1, 10, 1), 1), [x, 0.0, 2.0], true)));
    world.ropes.push(Rope::new(posts[0], (0, 9, 0), [44.5, 9.5, 2.5], 21.0));
    world.ropes.push(Rope::chain(posts[0], (0, 6, 0), [44.5, 6.5, 2.5], 20.0));
    world.gust = 0.5;

    let mut ground = Ground::new((0, 0), (SIZE.0 as usize, SIZE.1 as usize), 0.8);
    let start: Vec<_> = world.bodies.iter().map(|b| b.pos).collect();
    for tick in 0..480 {
        if tick == 75 {
            for c in &gate {
                world.statics.remove(c);
            }
        }
        if tick == 120 {
            world.wind = [12.0, 0.0, 75.0]; // the gale gets up
        }
        world.step(DT);
        ground.update(&mut world, DT);
        if tick % 6 == 0 {
            picture(&world, &ground, folder, "storm", tick / 6);
        }
    }
    let moved = |i: usize| {
        let (a, b) = (start[i], world.bodies[i].pos);
        ((a[0] - b[0]).hypot(a[2] - b[2]) * 10.0).round() / 10.0
    };
    println!(
        "storm: {} drops, logs moved {:?}, iron {}, open leaves {:?}, sheltered {:?}",
        world.water.as_ref().map_or(0, |w| w.drops.len()),
        logs.map(moved),
        moved(iron),
        [moved(leaves[0]), moved(leaves[1])],
        [moved(leaves[2]), moved(leaves[3])],
    );
}

fn pull(folder: &str) {
    let mut world = new_world();
    let stones = [8.0, 22.0].map(|z| {
        let id = world.add(Body::at(block((4, 3, 4), 3), [8.0, 0.0, z], false));
        world.bodies[id].set_density(3.0);
        id
    });
    let mut rope = Rope::new(stones[0], (3, 1, 2), [20.0, 1.5, 10.5], 12.0);
    rope.strength = 2500.0; // the stone takes about 3400 to drag
    world.ropes.push(rope);
    world.ropes.push(Rope::chain(stones[1], (3, 1, 2), [20.0, 1.5, 24.5], 12.0));

    let mut ground = Ground::new((0, 0), (SIZE.0 as usize, SIZE.1 as usize), 0.0);
    let start = stones.map(|i| world.bodies[i].pos[0]);
    let mut broke = None;
    for tick in 0..480 {
        // Both ends are walked away at the same steady pace.
        let gone = ((tick as f32 - 60.0) * DT * 6.0).clamp(0.0, 30.0);
        for (rope, z) in world.ropes.iter_mut().zip([10.5, 24.5]) {
            rope.end = [20.0 + gone, 3.0, z];
        }
        world.step(DT);
        ground.update(&mut world, DT);
        if world.ropes[0].broken && broke.is_none() {
            broke = Some(tick);
        }
        if tick % 6 != 0 {
            continue;
        }
        picture(&world, &ground, folder, "pull", tick / 6);
    }
    let dragged = [0, 1].map(|k| world.bodies[stones[k]].pos[0] - start[k]);
    println!("pull: rope broke at tick {broke:?}, chain broken {}, stones dragged {dragged:.1?}", world.ropes[1].broken);
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    storm(&folder);
    pull(&folder);
}
