//! Pictures of the hills lake with moving waves: `cargo run --release -p cstlo-prism --example waves -- out_dir [rough]`
use cstlo::render::Framebuffer;
use cstlo_prism::*;
use std::io::Write;

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let (mut s, terrain) = demo::hills();
    if std::env::args().nth(2).as_deref() == Some("rough") {
        s.waves = Some(Waves::rough());
    }
    // look at the lowest point of the land from a little way up the shore
    let (mut low, mut at) = (f32::MAX, (0.0, 0.0));
    for j in 0..terrain.rows {
        for i in 0..terrain.cols {
            let x = terrain.origin.0 + i as f32 * terrain.cell;
            let z = terrain.origin.1 + j as f32 * terrain.cell;
            let h = terrain.height_at(x, z);
            if h < low {
                low = h;
                at = (x, z);
            }
        }
    }
    let level = s.water_level.unwrap();
    s.camera.pos = v3(at.0 + 9.0, level + 3.0, at.1 + 9.0);
    s.camera.look_at(v3(at.0 - 6.0, level, at.1 - 6.0));
    let mut r = Renderer { supersample: 2, ..Default::default() };
    for (i, t) in [0.0f32, 0.9, 1.8].into_iter().enumerate() {
        let t0 = std::time::Instant::now();
        s.animate_water(t);
        let ms_anim = t0.elapsed().as_secs_f64() * 1000.0;
        let mut fb = Framebuffer::new(640, 360);
        let t1 = std::time::Instant::now();
        r.render(&s, &mut fb);
        println!("t={t}: animate {ms_anim:.2} ms, render (2x supersampled) {:.0} ms", t1.elapsed().as_secs_f64() * 1000.0);
        let mut f = std::fs::File::create(format!("{dir}/waves{i}.ppm")).unwrap();
        write!(f, "P6\n640 360\n255\n").unwrap();
        for y in 0..360 {
            for x in 0..640 {
                let c = fb.get(x, y);
                f.write_all(&[c.0, c.1, c.2]).unwrap();
            }
        }
    }
}
