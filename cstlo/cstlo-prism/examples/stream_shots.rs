//! Pictures of the endless block world streamed in with background threads:
//! `cargo run --release -p cstlo-prism --example stream_shots -- out_dir [seed]`
use cstlo::render::Framebuffer;
use cstlo_prism::*;
use std::io::Write;

fn save(dir: &str, name: &str, s: &Scene, post: PostSettings) {
    let (w, h) = (640, 360);
    let mut fb = Framebuffer::new(w, h);
    Renderer { post, supersample: 2, ..Default::default() }.render(s, &mut fb);
    let mut f = std::fs::File::create(format!("{dir}/{name}.ppm")).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for y in 0..h {
        for x in 0..w {
            let c = fb.get(x, y);
            f.write_all(&[c.0, c.1, c.2]).unwrap();
        }
    }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let seed: u32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(2024);
    let (mut st, mut scene) = Streamer::new(seed, 4, 1.0, 12);
    println!("threads: {}", default_threads());
    let mut grid = scene.collision_grid();
    st.prepare(&mut scene, &mut grid, v3(0.5, 10.0, 0.5));
    scene.camera.far = 300.0;
    let y = |st: &Streamer, x: f32, z: f32| st.world.surface_y(x, z).unwrap_or(20.0);
    let ao = PostSettings { ssao: Some(Ssao::default()), bloom: Some(Bloom::default()) };
    // from a hill-top view
    scene.camera.pos = v3(0.5, y(&st, 0.5, 0.5) + 12.0, 0.5);
    scene.camera.yaw = 0.6;
    scene.camera.pitch = -0.25;
    save(&dir, "a_overlook", &scene, PostSettings::default());
    save(&dir, "b_overlook_ao_bloom", &scene, ao);
    // walk 120 m in the background-streamed world, then look back
    let mut x = 0.5f32;
    while x < 120.0 {
        x += 8.0 / 60.0;
        st.update(&mut scene, &mut grid, v3(x, 10.0, 0.5), 2, 6);
    }
    st.prepare(&mut scene, &mut grid, v3(x, 10.0, 0.5));
    scene.camera.pos = v3(x, y(&st, x, 0.5) + 1.7, 0.5);
    scene.camera.yaw = 0.0;
    scene.camera.pitch = 0.0;
    save(&dir, "c_eye_level", &scene, ao);
    scene.camera.pos = v3(x, y(&st, x, 0.5) + 25.0, 0.5);
    scene.camera.pitch = -0.5;
    save(&dir, "d_after_walk_above", &scene, ao);
}
