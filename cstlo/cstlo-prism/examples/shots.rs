//! Writes a few PPM pictures of the demo hall: `cargo run --release -p cstlo-prism --example shots -- out_dir`
use cstlo_prism::*;
use cstlo::render::Framebuffer;
use std::io::Write;

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    if std::env::args().nth(2).as_deref() == Some("hills") {
        return hills(&dir);
    }
    let mut s = demo::hall();
    // `NO_SHADOWS=1` switches shadows off, for a side-by-side look
    if std::env::var("NO_SHADOWS").is_ok() {
        s.shadows.enabled = false;
    }
    // `NO_NORMALS=1` switches normal maps off, for a side-by-side look
    if std::env::var("NO_NORMALS").is_ok() {
        s.materials.iter_mut().for_each(|m| m.normal_map = None);
    }
    let mut r = Renderer { supersample: 2, ..Default::default() };
    if let Ok(name) = std::env::var("CLOSEUP") {
        // a pillar and its torch from close by
        s.camera.pos = v3(-2.5, 1.8, -1.0);
        s.camera.look_at(v3(-5.4, 1.9, -3.6));
        let mut fb = Framebuffer::new(640, 360);
        r.render(&s, &mut fb);
        let mut f = std::fs::File::create(format!("{dir}/{name}.ppm")).unwrap();
        write!(f, "P6\n640 360\n255\n").unwrap();
        for y in 0..360 {
            for x in 0..640 {
                let c = fb.get(x, y);
                f.write_all(&[c.0, c.1, c.2]).unwrap();
            }
        }
        return;
    }
    for (i, (pos, yaw, pitch)) in [(v3(0.0, 1.7, 12.0), 0.0, -0.05), (v3(-10.0, 3.0, 8.0), 0.9, -0.15), (v3(14.0, 4.0, 14.0), 0.7, -0.3)].into_iter().enumerate() {
        s.camera.pos = pos;
        s.camera.yaw = yaw;
        s.camera.pitch = pitch;
        demo::animate(&mut s, 1.0 + i as f32);
        let mut fb = Framebuffer::new(480, 270);
        let t0 = std::time::Instant::now();
        r.render(&s, &mut fb);
        println!("prism{i}: {:.0} ms (480x270, 2x supersampled)", t0.elapsed().as_secs_f64() * 1000.0);
        let mut f = std::fs::File::create(format!("{dir}/prism{i}.ppm")).unwrap();
        write!(f, "P6\n480 270\n255\n").unwrap();
        for y in 0..270 { for x in 0..480 { let c = fb.get(x, y); f.write_all(&[c.0, c.1, c.2]).unwrap(); } }
        println!("prism{i}: {:?}", r.stats);
    }
}

fn hills(dir: &str) {
    let (mut s, terrain) = demo::hills();
    if std::env::var("NO_SHADOWS").is_ok() {
        s.shadows.enabled = false;
    }
    let mut r = Renderer { supersample: 2, ..Default::default() };
    let views = [(v3(0.0, 0.0, 0.0), 0.5, -0.1), (v3(-30.0, 0.0, 20.0), -0.9, -0.12), (v3(25.0, 0.0, -25.0), 2.4, -0.05)];
    for (i, (p, yaw, pitch)) in views.into_iter().enumerate() {
        s.camera.pos = v3(p.x, terrain.height_at(p.x, p.z) + 1.7, p.z);
        s.camera.yaw = yaw;
        s.camera.pitch = pitch;
        let mut fb = Framebuffer::new(640, 360);
        let t0 = std::time::Instant::now();
        r.render(&s, &mut fb);
        println!("640x360 with 2x supersampling: {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
        let mut f = std::fs::File::create(format!("{dir}/hills{i}.ppm")).unwrap();
        write!(f, "P6\n640 360\n255\n").unwrap();
        for y in 0..360 {
            for x in 0..640 {
                let c = fb.get(x, y);
                f.write_all(&[c.0, c.1, c.2]).unwrap();
            }
        }
        println!("hills{i}: {:?}", r.stats);
    }
    // the lake: from a hillside above it, and from under the surface
    let level = s.water_level.unwrap();
    let (mut bx, mut bz, mut bh) = (0.0, 0.0, f32::MAX);
    for j in 0..terrain.rows {
        for i in 0..terrain.cols {
            if terrain.get(i, j) < bh {
                (bx, bz) = terrain.world_xz(i, j);
                bh = terrain.get(i, j);
            }
        }
    }
    let shots = [(v3(bx + 28.0, terrain.height_at(bx + 28.0, bz + 28.0).max(level) + 3.0, bz + 28.0), v3(bx, level, bz), "lake"), (v3(bx + 6.0, level - 1.2, bz + 6.0), v3(bx - 10.0, level - 2.0, bz - 10.0), "under")];
    for (pos, target, name) in shots {
        s.camera.pos = pos;
        s.camera.look_at(target);
        let mut fb = Framebuffer::new(640, 360);
        r.render(&s, &mut fb);
        let mut f = std::fs::File::create(format!("{dir}/{name}.ppm")).unwrap();
        write!(f, "P6\n640 360\n255\n").unwrap();
        for y in 0..360 {
            for x in 0..640 {
                let c = fb.get(x, y);
                f.write_all(&[c.0, c.1, c.2]).unwrap();
            }
        }
    }
}
