//! The endless overworld, the ECS and the other generators, without a window:
//! `cargo run --release -p cstlo-prism --example overworld -- out_dir [seed]`
//!
//! 1. Walks a `Walker` east across three instances and back, printing each crossing (Overworld 0, 1, 2, then
//!    back to 1 and 0), with a few ECS wisps that belong to the instance they were made in.
//! 2. Writes PPM pictures: the first three overworlds, a maze, a dungeon and a voxel hill.
use cstlo::render::Framebuffer;
use cstlo_prism::ecs::*;
use cstlo_prism::procgen::*;
use cstlo_prism::*;
use std::io::Write;

fn save(dir: &str, name: &str, s: &Scene, r: &mut Renderer) {
    let (w, h) = (480, 270);
    let mut fb = Framebuffer::new(w, h);
    r.render(s, &mut fb);
    let mut f = std::fs::File::create(format!("{dir}/{name}.ppm")).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for y in 0..h {
        for x in 0..w {
            let c = fb.get(x, y);
            f.write_all(&[c.0, c.1, c.2]).unwrap();
        }
    }
    println!("wrote {dir}/{name}.ppm");
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let seed: u32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(2024);
    let mut r = Renderer { supersample: 2, ..Default::default() };

    // ---- walk across the world, with ECS wisps bound to instances
    let mut ow = Overworld::new(OverworldConfig::new(seed));
    let mut world = World::new();
    let mut schedule = Schedule::new();
    schedule.add("move", movement_system).add("expire", lifetime_system);

    // The scene is rebuilt for each instance, so its node indices change: wisps are despawned and made again
    // (same places every time) whenever the instance changes. `InInstance` records where each one lives.
    let populate = |ow: &Overworld, world: &mut World, id: usize| -> Scene {
        let doomed: Vec<Entity> = world.iter::<InInstance>().map(|(e, _)| e).collect();
        doomed.into_iter().for_each(|e| {
            world.despawn(e);
        });
        let mut scene = ow.scene(id);
        let mesh = scene.add_mesh(Mesh::sphere(0.25, 8, 6));
        let mat = scene.add_material(Material::glow(1.0, 0.9, 0.4));
        for k in 0..4 {
            let (x, z) = (-20.0 + k as f32 * 13.0, 8.0 + k as f32 * 3.0);
            let node = scene.add_node(Node::new("wisp", mesh, mat));
            let y = ow.instances[id].terrain.height_at(x, z) + 1.5;
            world.build().with(Position(v3(x, y, z))).with(Velocity(v3(0.0, 0.2, 0.0))).with(Lifetime(600.0)).with(SceneNode(node)).with(InInstance(id)).id();
        }
        scene
    };
    let mut scene = populate(&ow, &mut world, 0);
    let mut col = scene.collision_grid();

    let mut body = Walker::new(ow.spawn_point());
    let mut log = vec![];
    let dt = 1.0 / 120.0;
    // a tiny wanderer: head east, then west; if something blocks the way, sidestep for a moment
    let (mut check_pos, mut detour_until, mut detour_sign) = (body.pos, 0.0f32, 1.0f32);
    for step in 0..60_000 {
        let t = step as f32 * dt;
        if step % 60 == 0 {
            if (body.pos - check_pos).len() < 1.2 {
                detour_until = t + 1.5;
                detour_sign = -detour_sign;
            }
            check_pos = body.pos;
        }
        let heading = if log.len() < 2 { Vec3::X } else if log.len() < 4 { -Vec3::X } else { Vec3::ZERO };
        let wish = if t < detour_until { (heading * 0.4 + Vec3::Z * detour_sign).norm() } else { heading };
        body.step(&col, dt, wish, t < detour_until && step % 90 == 0);
        schedule.run(&mut world, dt);
        if let Some(c) = ow.step_edges(body.pos) {
            body.pos = c.pos;
            log.push((t, c));
            scene = populate(&ow, &mut world, c.to);
            col = scene.collision_grid();
        }
        if log.len() >= 4 {
            break;
        }
    }
    for (t, c) in &log {
        println!("t={t:5.1}s  Overworld {} -> Overworld {}  {}  arrive at ({:.1}, {:.1}, {:.1})", c.from, c.to, if c.discovered { "NEW  " } else { "known" }, c.pos.x, c.pos.y, c.pos.z);
    }
    println!("instances discovered: {}, entities alive: {}", ow.instances.len(), world.len());
    sync_scene(&mut world, &mut scene);

    // ---- pictures
    let mut ow = Overworld::new(OverworldConfig::new(seed));
    ow.instance_at((1, 0));
    ow.instance_at((2, 0));
    // high vantage points, looking over the trees: at the village if the instance has one, else across the middle
    for id in 0..3 {
        let mut s = ow.scene(id);
        let inst = &ow.instances[id];
        let (look, from) = match &inst.village {
            Some(v) => (v3(v.centre.0, v.ground + 1.0, v.centre.1), v3(v.centre.0 - 38.0, v.ground + 20.0, v.centre.1 + 30.0)),
            None => (v3(0.0, 2.0, 0.0), v3(-45.0, 24.0, 40.0)),
        };
        s.camera.pos = from;
        s.camera.look_at(look);
        s.camera.far = 400.0;
        save(&dir, &format!("overworld{id}"), &s, &mut r);
    }

    let m = maze(10, 8, seed);
    let mut s = tiles_scene(&m, 3.0, 3.0);
    s.camera.yaw = std::f32::consts::FRAC_PI_2 * 3.0;
    save(&dir, "maze", &s, &mut r);

    let d = dungeon(70, 50, seed, 50);
    let mut s = tiles_scene(&d.grid, 2.0, 3.2);
    let (cx, cz) = d.rooms[0].centre();
    let (px, pz) = tile_centre(&d.grid, 2.0, cx, cz);
    s.camera.pos = v3(px, 1.6, pz);
    s.camera.yaw = 0.8;
    save(&dir, "dungeon", &s, &mut r);

    let cols = voxel_columns(64, 64, seed, 24);
    let mut s = Scene::default();
    s.sky = Sky { zenith: [0.2, 0.42, 0.85], horizon: [0.75, 0.85, 0.95], ground: [0.3, 0.3, 0.3], sun: v3(-0.5, 0.45, -0.4) };
    s.ambient = [0.45, 0.48, 0.55];
    s.lights.push(Light::Directional { dir: v3(0.5, -0.6, 0.4), color: [1.0, 0.93, 0.8] });
    let mi = s.add_mesh(voxel_mesh(&cols, 1.0));
    let mat = s.add_material(Material::color(1.0, 1.0, 1.0));
    s.add_node(Node::new("voxels", mi, mat).solid());
    s.camera.pos = v3(-48.0, 52.0, 48.0);
    s.camera.look_at(v3(0.0, 4.0, 0.0));
    save(&dir, "voxel", &s, &mut r);

    // ---- a 3D block world: from above, and from inside a cave
    let vw = VoxelWorld::generate((4, 2, 4), 1.0, seed);
    let mut s = vw.scene();
    s.camera.pos = v3(-34.0, 46.0, 44.0);
    s.camera.look_at(v3(0.0, 8.0, 0.0));
    s.camera.far = 300.0;
    save(&dir, "voxel3d", &s, &mut r);
    let (sx, sy, sz) = vw.size();
    let mut cave = None;
    'find: for y in 4..sy - 4 {
        for z in 4..sz - 4 {
            for x in 4..sx - 4 {
                let open = |dx: i32, dz: i32| !vw.get(x + dx, y, z + dz).solid() && !vw.get(x + dx, y + 1, z + dz).solid();
                if open(0, 0) && open(1, 0) && open(2, 0) && open(3, 0) && vw.get(x, y - 1, z).solid() && vw.get(x, y + 3, z).solid() {
                    cave = Some((x, y, z));
                    break 'find;
                }
            }
        }
    }
    if let Some((x, y, z)) = cave {
        let mut s = vw.scene();
        s.camera.pos = vw.block_origin(x, y, z) + v3(0.5, 1.5, 0.5);
        s.camera.yaw = -std::f32::consts::FRAC_PI_2;
        println!("cave at block ({x}, {y}, {z})");
        save(&dir, "voxel3d_cave", &s, &mut r);
    } else {
        println!("no cave tall enough to stand in was found");
    }
}
