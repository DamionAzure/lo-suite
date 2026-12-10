//! Render a scene file to a picture: `cargo run --release -p cstlo-prism --example render_scene -- scene.prs out.ppm`
//! Options through the environment: `T=seconds` (water and animation time), `DEBUG=1` (gizmos: boxes, lights, axes),
//! `NO_SHADOWS=1`, `W=640 H=360`.
use cstlo::render::Framebuffer;
use cstlo_prism::*;
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: render_scene scene.prs out.ppm");
        std::process::exit(2);
    }
    let mut l = scenefile::load(std::path::Path::new(&a[1])).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let env = |k: &str| std::env::var(k).ok();
    let t: f32 = env("T").and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let (w, h): (usize, usize) = (env("W").and_then(|v| v.parse().ok()).unwrap_or(640), env("H").and_then(|v| v.parse().ok()).unwrap_or(360));
    if env("NO_SHADOWS").is_some() {
        l.scene.shadows.enabled = false;
    }
    l.scene.animate_water(t);
    for an in &mut l.animators {
        an.update(&mut l.scene, t);
    }
    let mut fb = Framebuffer::new(w, h);
    let mut r = Renderer { supersample: 2, ..Default::default() };
    let t0 = std::time::Instant::now();
    if env("DEBUG").is_some() {
        let mut g = Gizmos::new();
        g.all_bounds(&l.scene, false);
        g.lights(&l.scene);
        g.axes(&Mat4::IDENTITY, 1.5);
        r.render_with_gizmos(&l.scene, &mut fb, &g);
    } else {
        r.render(&l.scene, &mut fb);
    }
    println!("{} nodes, {} lights, {w}x{h} (2x supersampled) in {:.0} ms", l.scene.nodes.len(), l.scene.lights.len(), t0.elapsed().as_secs_f64() * 1000.0);
    let mut f = std::fs::File::create(&a[2]).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for y in 0..h {
        for x in 0..w {
            let c = fb.get(x, y);
            f.write_all(&[c.0, c.1, c.2]).unwrap();
        }
    }
}
