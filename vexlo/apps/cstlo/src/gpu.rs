//! The flight game drawn by the GPU: turns the game's picture into a [`vexlo::scene3d::SceneFrame`].
//!
//! The CPU renderer in `cstlo` stays as it was (it is what the tests, the AI and low-spec machines use);
//! this is the alternative that uses the graphics card and its video memory.

use cstlo::air::{AirGame, NEAR};
use vexlo::scene3d::{SceneFrame, SceneQuality, SceneVertex, Sky};

fn v(v: cstlo::air::Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// The game as the GPU draws it: camera, sky and sea colours, and the scene's triangles, at `quality`.
pub fn scene_frame(
    game: &mut AirGame,
    w: u32,
    h: u32,
    quality: SceneQuality,
    vram_budget: u64,
) -> SceneFrame {
    let (cam, geom) = game.scene_geometry(w as i32, h as i32);
    let sky = game.sky_params();
    let conv = |list: Vec<cstlo::air::SceneVertex>| -> Vec<SceneVertex> {
        list.into_iter()
            .map(|p| SceneVertex {
                pos: p.pos,
                r: p.r,
                uv: p.uv,
                color: p.color,
            })
            .collect()
    };
    SceneFrame {
        size: (w, h),
        eye: v(cam.pos),
        right: v(cam.right),
        up: v(cam.up),
        fwd: v(cam.fwd),
        focal: cam.f as f32,
        center: (cam.cx as f32, cam.cy as f32),
        near: NEAR as f32,
        sky: Sky {
            haze: sky.haze,
            sky_top: sky.sky_top,
            sea_deep: sky.sea_deep,
            sea_light: sky.sea_light,
            far: sky.far,
            sun: sky.sun,
            time: sky.time,
        },
        opaque: conv(geom.opaque),
        glass: conv(geom.glass),
        quality,
        vram_budget,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo::air::{AirInput, AirWorld};
    use cstlo::render::Framebuffer;
    use vexlo::scene3d::{SceneRenderer, headless_gpu};

    fn busy_game() -> AirGame {
        let mut g = AirGame::new(AirWorld::new("t").wave(1, 6).wave(2, 6));
        for _ in 0..200 {
            g.step(
                1.0 / 60.0,
                &AirInput {
                    fire: true,
                    ..AirInput::default()
                },
            );
        }
        g
    }

    /// (mean absolute error per channel, share of pixels off by more than 40 in some channel)
    fn compare(gpu: &[u8], cpu: &Framebuffer) -> (f64, f64) {
        let (w, h) = (cpu.width(), cpu.height());
        let (mut sum, mut big) = (0u64, 0usize);
        for y in 0..h {
            for x in 0..w {
                let c = cpu.get(x, y);
                let g = &gpu[(y * w + x) * 4..];
                let d = [
                    (c.0 as i32 - g[0] as i32).abs(),
                    (c.1 as i32 - g[1] as i32).abs(),
                    (c.2 as i32 - g[2] as i32).abs(),
                ];
                sum += d.iter().sum::<i32>() as u64;
                if d.iter().any(|&v| v > 40) {
                    big += 1;
                }
            }
        }
        (sum as f64 / (w * h * 3) as f64, big as f64 / (w * h) as f64)
    }

    #[test]
    fn the_gpu_draws_the_same_picture_as_the_cpu() {
        let Some((device, queue, name)) = headless_gpu() else {
            eprintln!("no GPU adapter here: skipping");
            return;
        };
        let (w, h) = (320u32, 180u32);
        let mut g = busy_game();
        let mut cpu = Framebuffer::new(w as usize, h as usize);
        g.render_scene(&mut cpu, 1);
        let frame = scene_frame(&mut g, w, h, SceneQuality::OFF, u64::MAX);
        assert!(
            frame.opaque.len() > 300,
            "the scene has geometry: {}",
            frame.opaque.len()
        );
        let mut r = SceneRenderer::new(&device);
        let gpu = r.render_to_rgba(&queue, &frame);
        assert_eq!(gpu.len(), (w * h * 4) as usize);
        if let Ok(dir) = std::env::var("CSTLO_DUMP") {
            // look at both pictures: PPM files in `dir`
            let mut a = format!("P6\n{w} {h}\n255\n").into_bytes();
            let mut b = a.clone();
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let c = cpu.get(x, y);
                    a.extend([c.0, c.1, c.2]);
                    b.extend(&gpu[(y * w as usize + x) * 4..][..3]);
                }
            }
            std::fs::write(format!("{dir}/cpu.ppm"), a).unwrap();
            std::fs::write(format!("{dir}/gpu.ppm"), b).unwrap();
        }
        let (mae, big) = compare(&gpu, &cpu);
        eprintln!(
            "[{name}] GPU vs CPU at 1x: mean error {mae:.2}/255, {:.2}% of pixels differ a lot",
            big * 100.0
        );
        assert!(mae < 1.5, "mean error {mae} ({name})");
        assert!(
            big < 0.01,
            "{:.2}% of pixels differ a lot ({name})",
            big * 100.0
        );
    }

    #[test]
    fn gpu_anti_aliasing_smooths_edges_and_stays_close_to_the_cpu_supersampled_picture() {
        let Some((device, queue, name)) = headless_gpu() else {
            return;
        };
        let (w, h) = (320u32, 180u32);
        let mut r = SceneRenderer::new(&device);
        let mut prev = f64::MAX;
        for k in [2usize, 4] {
            let mut g = busy_game();
            let mut cpu = Framebuffer::new(w as usize, h as usize);
            g.render_scene(&mut cpu, k);
            let q = SceneQuality::for_factor(k);
            let frame = scene_frame(&mut g, w, h, q, u64::MAX);
            let gpu = r.render_to_rgba(&queue, &frame);
            assert_eq!(r.quality(), Some(q), "[{name}] the requested quality fits");
            let (mae, big) = compare(&gpu, &cpu);
            eprintln!(
                "[{name}] k={k} ({} samples/px, {:.1} MB of video memory): mean error {mae:.2}, {:.2}% far off",
                q.samples(),
                r.vram_bytes() as f64 / 1048576.0,
                big * 100.0
            );
            assert!(
                mae < 1.5 && big < 0.01,
                "k={k}: mean error {mae}, {:.2}% far off",
                big * 100.0
            );
            prev = prev.min(mae);
        }
        assert!(prev < 1.5);
    }

    #[test]
    fn quality_fits_the_budget_and_the_gpu_limits() {
        use vexlo::scene3d::SceneQuality as Q;
        assert_eq!(Q::for_factor(1), Q::OFF);
        assert_eq!(
            Q::for_factor(2),
            Q {
                msaa: 4,
                supersample: 1
            }
        );
        assert_eq!(
            Q::for_factor(16),
            Q {
                msaa: 4,
                supersample: 8
            }
        );
        // 960x540 at x256 would need over a gigabyte: a 512 MB budget lowers the supersampling, not the picture
        let want = Q::for_factor(16);
        assert!(want.bytes(960, 540) > 1 << 30);
        let fit = want.fit(960, 540, 16384, 512 << 20);
        assert!(
            fit.bytes(960, 540) <= 512 << 20 && fit.supersample >= 4,
            "{fit:?}"
        );
        // a small texture limit caps the factor too
        assert!(want.fit(960, 540, 4096, u64::MAX).supersample <= 4);
        assert_eq!(
            Q::OFF.fit(8000, 8000, 8192, 1),
            Q {
                msaa: 1,
                supersample: 1
            }
        );
    }
}
