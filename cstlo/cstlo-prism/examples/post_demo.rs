//! Renders the demo hall and a block world with and without ambient occlusion and bloom, as PPM pictures:
//! `cargo run --release -p cstlo-prism --example post_demo -- out_dir`
use cstlo::render::Framebuffer;
use cstlo_prism::*;
use std::io::Write;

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
    let on = PostSettings { ssao: Some(Ssao::default()), bloom: Some(Bloom::default()) };
    let mut hall = demo::hall();
    hall.camera.pos = v3(-2.5, 1.8, -1.0);
    hall.camera.look_at(v3(-5.4, 1.9, -3.6));
    save(&dir, "hall_off", &hall, PostSettings::default());
    save(&dir, "hall_on", &hall, on);
    let vw = VoxelWorld::generate((8, 4, 8), 1.0, 2024);
    let mut s = vw.scene();
    let y = vw.surface_y(0.5, 0.5);
    s.camera.pos = v3(-10.0, y + 12.0, 14.0);
    s.camera.look_at(v3(0.0, y, 0.0));
    save(&dir, "blocks_off", &s, PostSettings::default());
    save(&dir, "blocks_ao", &s, PostSettings { ssao: Some(Ssao::default()), bloom: None });
}
