//! Walks a line through the endless block world, timing what streaming costs each frame, and writes two pictures:
//! `cargo run --release -p cstlo-prism --example stream_demo -- out_dir [seed]`
use cstlo::render::Framebuffer;
use cstlo_prism::*;
use std::io::Write;
use std::time::Instant;

fn save(dir: &str, name: &str, s: &Scene, post: PostSettings) {
    let mut fb = Framebuffer::new(480, 270);
    Renderer { post, ..Default::default() }.render(s, &mut fb);
    let mut f = std::fs::File::create(format!("{dir}/{name}.ppm")).unwrap();
    write!(f, "P6\n480 270\n255\n").unwrap();
    for y in 0..270 {
        for x in 0..480 {
            let c = fb.get(x, y);
            f.write_all(&[c.0, c.1, c.2]).unwrap();
        }
    }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let seed: u32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(2024);
    let (mut st, mut scene) = Streamer::new(seed, 4, 1.0, 6);
    let mut grid = scene.collision_grid();
    let t = Instant::now();
    st.prepare(&mut scene, &mut grid, v3(0.5, 10.0, 0.5));
    println!("first view: {} chunks loaded, {} meshed, in {:.0} ms", st.world.loaded_count(), st.node_count(), t.elapsed().as_secs_f64() * 1e3);
    let place = |st: &Streamer, x: f32, z: f32| st.world.surface_y(x, z).unwrap_or(20.0) + 1.7;
    scene.camera.pos = v3(0.5, place(&st, 0.5, 0.5) + 14.0, 0.5);
    scene.camera.yaw = 0.6;
    scene.camera.pitch = -0.3;
    save(&dir, "stream_a", &scene, PostSettings::default());
    // walk 300 m at running speed (8 m/s, 60 frames a second), generating on the main thread and in the background,
    // at the radius above and at a much bigger one
    for (radius, threads) in [(6, 0), (6, default_threads()), (14, 0), (14, default_threads())] {
        let (mut st, mut scene) = Streamer::new(seed, 4, 1.0, radius);
        st.set_threads(threads);
        let mut grid = scene.collision_grid();
        st.prepare(&mut scene, &mut grid, v3(0.5, 10.0, 0.5));
        let (mut worst, mut total, mut frames) = (0.0f64, 0.0f64, 0);
        let mut x = 0.5f32;
        while x < 300.0 {
            x += 8.0 / 60.0;
            let t = Instant::now();
            st.update(&mut scene, &mut grid, v3(x, 10.0, 0.5), 2, 6);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            worst = worst.max(ms);
            total += ms;
            frames += 1;
            // a real frame lasts about 16 ms; the workers get that time
            std::thread::sleep(std::time::Duration::from_micros(if threads > 0 { 1000 } else { 0 }));
        }
        st.prepare(&mut scene, &mut grid, v3(x, 10.0, 0.5));
        println!("radius {radius:2}, {} thread(s): update costs {:.2} ms a frame on average, {:.1} ms worst; {} chunks loaded", threads.max(0), total / frames as f64, worst, st.world.loaded_count());
    }
    let (mut st, mut scene) = Streamer::new(seed, 4, 1.0, 6);
    let mut grid = scene.collision_grid();
    st.prepare(&mut scene, &mut grid, v3(0.5, 10.0, 0.5));
    let x = 300.0;
    st.prepare(&mut scene, &mut grid, v3(x, 10.0, 0.5));
    scene.camera.pos = v3(x, place(&st, x, 0.5) + 14.0, 0.5);
    scene.camera.yaw = 0.6;
    scene.camera.pitch = -0.3;
    save(&dir, "stream_b", &scene, PostSettings { ssao: Some(Ssao::default()), bloom: None });
}
