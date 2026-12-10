//! Flight needs a window: run `cstlo-air-vexlo` (in the vexlo workspace).
//! Headless: `cstlo-air --shot out.ppm [seconds]` renders a frame.
use cstlo::{air::*, render::Framebuffer};
use cstlo::air::{Attitude, Vec3};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(String::as_str) == Some("--shot") {
        let path = a.get(2).expect("--shot <file.ppm> [seconds]");
        let secs: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(8.0);
        let mut g = AirGame::new(cstlo_air::world::world());
        for _ in 0..(secs / 0.02) as usize {
            g.step(0.02, &AirInput::default());
        }
        let mut fb = Framebuffer::new(480, 270);
        g.render(&mut fb);
        fb.write_ppm(path).expect("write");
    } else if a.get(1).map(String::as_str) == Some("--base") {
        // look at an enemy base from 380 units out
        let path = a.get(2).expect("--base <file.ppm>");
        let mut g = AirGame::new(cstlo_air::world::world().ground_from(1));
        for _ in 0..200 {
            g.step(0.02, &AirInput::default());
        }
        let obj = g.ground.iter().find(|x| x.kind == GroundKind::Radar).cloned().expect("a base was built");
        g.enemies.clear();
        let from = obj.pos + Vec3::new(0.0, 0.0, 0.0);
        let back = Vec3::new(-180.0, -320.0, 90.0);
        g.player.pos = from + back;
        let dir = (obj.centre() - g.player.pos).norm();
        g.player.att = Attitude::level(dir.x.atan2(dir.y));
        g.player.att.pitch(dir.z.asin());
        g.wingmen.clear();
        for _ in 0..60 {
            let (p, a) = (g.player.pos, g.player.att);
            g.step(0.02, &AirInput { missile: false, ..Default::default() });
            g.player.pos = p;
            g.player.att = a;
        }
        let mut fb = Framebuffer::new(480, 270);
        g.render(&mut fb);
        fb.write_ppm(path).expect("write");
    } else if a.get(1).map(String::as_str) == Some("--bench") {
        let mut g = AirGame::new(cstlo_air::world::world());
        for _ in 0..400 {
            g.step(0.02, &AirInput { fire: true, ..Default::default() });
        }
        for (w, h) in [(480, 270), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            g.render(&mut fb);
            let t = std::time::Instant::now();
            let n = 60;
            for _ in 0..n {
                g.render(&mut fb);
            }
            println!("air render {w}x{h}: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
        }
    } else {
        eprintln!("DOGFIGHT needs a window. Run `cargo run -p cstlo-vexlo --bin cstlo-air-vexlo` from the vexlo workspace.");
    }
}
