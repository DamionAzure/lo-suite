//! Look at a model file without a window: `cargo run --release -p cstlo-prism --example view_model -- model.glb out.ppm [yaw_degrees]`
//! Use `sample` instead of a file for the built-in animated tentacle. For a model with animation, `CLIP=name AT=seconds`
//! poses it (the first clip at 0 s by default).
use cstlo::render::Framebuffer;
use cstlo_prism::*;
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: view_model <model.glb|.gltf|.obj> <out.ppm> [yaw_degrees]");
        std::process::exit(2);
    }
    let loaded = if a[1] == "sample" { Model::from_glb(&demo::sample_tentacle_glb(), None) } else { Model::load(std::path::Path::new(&a[1])) };
    let model = loaded.unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    println!("clips: {:?}", model.clips.iter().map(|c| format!("{} ({:.1}s)", c.name, c.duration)).collect::<Vec<_>>());
    println!("{}: {} parts, {} triangles, {} materials", model.name, model.parts.len(), model.triangle_count(), model.materials.len());
    model.warnings.iter().for_each(|w| println!("note: {w}"));
    let yaw: f32 = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(30.0);
    let mut s = demo::hall();
    s.nodes.retain(|n| n.name == "floor");
    s.lights.truncate(1);
    let (_, mut anim) = s.add_animated_model(&model, v3(0.0, 0.0, 0.0), Some(2.0));
    if anim.clip_count() > 0 {
        let clip = std::env::var("CLIP").ok().and_then(|n| anim.clip_names().iter().position(|c| *c == n)).unwrap_or(0);
        let at: f32 = std::env::var("AT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
        anim.set_pose(&mut s, clip, at);
    }
    let y = yaw.to_radians();
    s.camera.pos = v3(y.sin() * 4.5, 1.6, y.cos() * 4.5);
    s.camera.look_at(v3(0.0, 1.0, 0.0));
    let mut fb = Framebuffer::new(640, 360);
    Renderer { supersample: 2, ..Default::default() }.render(&s, &mut fb);
    let mut f = std::fs::File::create(&a[2]).unwrap();
    write!(f, "P6\n640 360\n255\n").unwrap();
    for y in 0..360 {
        for x in 0..640 {
            let c = fb.get(x, y);
            f.write_all(&[c.0, c.1, c.2]).unwrap();
        }
    }
}
