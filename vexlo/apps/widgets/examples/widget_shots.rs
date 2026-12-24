//! Draws each widget headlessly (a small CPU copy of what the GPU shader does with the overlay's sprites) on top
//! of a pretend desktop and writes one picture: `cargo run --release -p widgets-vexlo --example widget_shots -- out.ppm`
use ratatui::{Terminal, backend::TestBackend};
use std::io::Write;
use vexlo::{
    app::{App, render_frame},
    demo::REGULAR,
    overlay::Shared,
    settings::Settings,
};
use widgets_vexlo::{
    WidgetApp,
    clock::{ClockBody, Now},
    meters::{CpuTimes, MetersBody, Reading, Source},
    music::MusicBody,
    timer::TimerBody,
};

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

fn blend(dst: &mut [f32; 3], src: [f32; 3], a: f32) {
    for k in 0..3 {
        dst[k] = dst[k] * (1.0 - a) + src[k] * a;
    }
}

/// Coverage of a rounded rectangle at pixel centre (px, py): the same signed distance the shader uses.
fn coverage(rect: [f32; 4], radius: f32, ring: f32, px: f32, py: f32) -> f32 {
    let (hx, hy) = (rect[2] * 0.5, rect[3] * 0.5);
    let r = radius.min(hx).min(hy);
    let (qx, qy) = ((px - rect[0] - hx).abs() - (hx - r), (py - rect[1] - hy).abs() - (hy - r));
    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
    let mut cov = (0.5 - d).clamp(0.0, 1.0);
    if ring > 0.0 {
        cov -= (0.5 - (d + ring)).clamp(0.0, 1.0);
    }
    cov
}

fn draw(c: &mut Canvas, shared: &Shared, ox: usize, oy: usize, size: (usize, usize)) {
    for s in shared.sprites() {
        let img = shared.image(s.image).expect("image");
        let [x0, y0, w, h] = s.rect;
        for y in (y0.floor().max(0.0) as usize)..((y0 + h).ceil() as usize).min(size.1) {
            for x in (x0.floor().max(0.0) as usize)..((x0 + w).ceil() as usize).min(size.0) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let mut a = s.tint[3];
                if s.radius > 0.0 || s.ring > 0.0 {
                    a *= coverage(s.rect, s.radius, s.ring, fx, fy);
                }
                let (u, v) = (((fx - x0) / w).clamp(0.0, 0.999), ((fy - y0) / h).clamp(0.0, 0.999));
                let (iu, iv) = (((s.uv[0] + u * s.uv[2]) * img.width as f32) as usize, ((s.uv[1] + v * s.uv[3]) * img.height as f32) as usize);
                let p = &img.rgba[(iv * img.width as usize + iu) * 4..][..4];
                a *= p[3] as f32 / 255.0;
                if a > 0.0 {
                    let col = [p[0] as f32 / 255.0 * s.tint[0], p[1] as f32 / 255.0 * s.tint[1], p[2] as f32 / 255.0 * s.tint[2]];
                    blend(&mut c.px[(oy + y) * c.w + ox + x], col, a);
                }
            }
        }
    }
}

/// Pretend readings, so the picture does not depend on this machine.
struct Demo(u64);
impl Source for Demo {
    fn read(&mut self) -> Reading {
        self.0 += 1;
        let n = self.0;
        Reading {
            cpu: None,
            mem_kb: Some((16_384_000, 6_300_000)),
            load: Some([1.42, 0.98, 0.77]),
            uptime: Some(3.0 * 86400.0 + 5.0 * 3600.0),
            cores: [35, 80, 55, 92, 20, 45, 70, 30].iter().map(|busy| CpuTimes { total: n * 100, idle: n * (100 - busy) }).collect(),
            net: Some((n * 2_400_000, n * 180_000)),
            disk: Some((512_000_000_000, 188_000_000_000)),
            battery: Some((76, true)),
        }
    }
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "widgets.ppm".into());
    let now = || Now { year: 2026, month: 12, day: 14, hour: 9, minute: 41, second: 27 };
    let mut clock = ClockBody::default();
    clock.local_offset = || 0;
    let mut timer = TimerBody::default();
    timer.pomo.left = 17.0 * 60.0 + 42.0;
    timer.pomo.running = true;
    timer.pomo.done = 2;
    let mut meters = MetersBody::new(Box::new(Demo(0)));
    // pretend history, then one real-looking CPU figure
    for i in 0..60 {
        meters.history.push(0.2 + 0.25 * ((i as f32 * 0.35).sin() * 0.5 + 0.5) + if i > 40 { 0.25 } else { 0.0 });
    }
    meters.cpu = Some(0.62);
    let music = cstlo_audio::Music::from_engine(cstlo_audio::Engine::with_builtin(8000));
    let player = MusicBody::new(music.clone());
    // settings as if the alarm and second zone were switched on and two sessions had been finished today
    let saved = |pairs: &[(&str, String)]| {
        let mut s = Settings::in_memory();
        for (k, v) in pairs {
            s.set(k, v);
        }
        s
    };
    let day = widgets_vexlo::timer::day_number(2026, 12, 14);
    let mut apps: Vec<WidgetApp> = vec![
        WidgetApp::new(Box::new(clock), 1.0, saved(&[("expanded", "true".into()), ("alarm_on", "true".into()), ("show_zone", "true".into()), ("zone", "540".into())]), None),
        WidgetApp::new(Box::new(timer), 1.0, saved(&[("history", format!("{day}:2:50"))]), None),
        WidgetApp::new(Box::new(meters), 1.0, Settings::in_memory(), None),
        WidgetApp::new(Box::new(player), 1.0, Settings::in_memory(), None),
    ];
    let sizes: Vec<(usize, usize)> = apps.iter().map(|a| a.window_style().size.map(|s| (s.0 as usize, s.1 as usize)).unwrap()).collect();
    let (gap, pad) = (30usize, 40usize);
    let w = sizes.iter().map(|s| s.0).sum::<usize>() + gap * (sizes.len() - 1) + pad * 2;
    let h = sizes.iter().map(|s| s.1).max().unwrap() + pad * 2;
    let mut canvas = Canvas { w, h, px: vec![[0.0; 3]; w * h] };
    for y in 0..h {
        for x in 0..w {
            // a pretend desktop with a window and some lines of text behind the widgets
            let t = y as f32 / h as f32;
            let mut c = [0.16 + 0.2 * t, 0.28 + 0.25 * t, 0.5 + 0.22 * t];
            if x > 10 && x < w - 10 && y > 10 && y < h - 10 {
                c = if y < 30 { [0.24, 0.24, 0.28] } else { [0.92, 0.92, 0.94] };
                if y > 50 && (y / 12) % 2 == 0 && x > 20 && x < w - 20 {
                    c = [0.74, 0.75, 0.8];
                }
            }
            canvas.px[y * w + x] = c;
        }
    }
    let mut x = pad;
    for (app, size) in apps.iter_mut().zip(&sizes) {
        app.now_source = now;
        app.tick(1.0);
        app.tick(1.0);
        if app.window_style().size == Some((260, 226)) {
            // press play, let the real engine run, and feed the level meter from it
            app.event(vexlo::input::UiEvent::Click(widgets_vexlo::frame::BODY_ID + 1));
            for _ in 0..70 {
                music.with(|e| e.render(&mut vec![0.0; 2 * 800]));
                app.tick(0.06);
            }
        }
        let shared = Shared::new();
        let mut term = Terminal::new(TestBackend::new(40, 20)).unwrap();
        render_frame(app, &mut term, &shared, (12.0, 20.0), REGULAR, 0.0).unwrap();
        draw(&mut canvas, &shared, x, pad, *size);
        x += size.0 + gap;
    }
    let mut f = std::fs::File::create(&out).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for c in canvas.px {
        f.write_all(&[(c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8]).unwrap();
    }
    println!("wrote {out}");
}
