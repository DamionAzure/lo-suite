//! A pinned tree whose base is notched on the side its crown hangs over. Unpinned, it tips over under gravity, and the GPU draws it.
//!
//! cargo run --release -p voxel-engine --features gpu --example topple -- /some/folder/topple
//! Writes topple-0.ppm (standing), topple-1.ppm (mid-fall) and topple-2.ppm (after landing).
use voxel_engine::gpu::GpuRenderer;
use voxel_engine::physics::{Body, Physics};
use voxel_engine::render::{Iso, Scene};
use voxel_engine::world::Voxels;

const W: usize = 420;
const H: usize = 260;
const CAMERA: Iso = Iso { origin: (190.0, 110.0), step: (4.0, 2.0), rise: 4.0 };
const BG: [u8; 3] = [18, 22, 30];

fn main() {
    let prefix = std::env::args().nth(1).unwrap_or_else(|| "topple".into());
    let renderer = GpuRenderer::new().expect("no GPU adapter found");

    let mut floor = Voxels::new();
    for x in -12..14 {
        for z in -8..10 {
            floor.insert((x, -1, z), 1);
        }
    }
    // A 2 x 10 x 2 trunk with its base on the +x side gone.
    let mut column = Voxels::new();
    for x in 0..2 {
        for y in 0..10 {
            for z in 0..2 {
                column.insert((x, y, z), if y > 7 { 2 } else { 1 });
            }
        }
    }
    column.retain(|&(x, y, _), _| !(y == 0 && x == 1));
    // A crown hanging out on the cut side is what pulls it over.
    for x in 2..5 {
        for y in 8..10 {
            for z in 0..2 {
                column.insert((x, y, z), 2);
            }
        }
    }

    let mut world = Physics::new(floor.clone());
    let id = world.add(Body::at(column, [0.0, 0.0, 0.0], true));

    let save = |world: &Physics, name: &str| {
        let mut scene = Scene::new();
        scene.add_voxels(u32::MAX, &floor, |c| [c.0 as f32, c.1 as f32, c.2 as f32], |_, _| [60, 110, 50]);
        world.draw(&mut scene, |_, m| if m == 2 { [70, 150, 70] } else { [150, 110, 70] });
        let canvas = renderer.render(&scene, &CAMERA, BG, W, H);
        std::fs::write(format!("{name}.ppm"), canvas.to_ppm()).expect("could not write the picture");
    };

    world.step(0.5);
    save(&world, &format!("{prefix}-0"));

    world.bodies[id].set_anchored(false);
    world.step(1.6);
    save(&world, &format!("{prefix}-1"));

    world.step(5.0);
    save(&world, &format!("{prefix}-2"));

    let b = &world.bodies[id];
    println!("centre of mass now at {:?}, tilted {:.0} degrees", b.pos, b.axes()[1][1].acos().to_degrees());
}
