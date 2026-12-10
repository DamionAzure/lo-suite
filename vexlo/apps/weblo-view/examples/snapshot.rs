//! `cargo run -p weblo-view --example snapshot -- [page.html] [out.ppm] [width] [height] [scroll_px]`
//!
//! Renders a page to an image on the CPU with the same paint commands the Vexlo window uses, so
//! you can look at a layout without a GPU. (Grid glyphs are placed approximately: the real
//! renderer positions them with ratatui-wgpu.)

use ratatui::{buffer::Buffer, layout::Rect, style::Color};
use vexlo::overlay::Image;
use weblo_view::{
    config_for,
    layout::layout,
    paint::{Cmd, draw_grid, paint},
    text::Fonts,
};

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Canvas {
    fn blend(&mut self, x: i32, y: i32, rgb: [f32; 3], a: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h || a <= 0.0 {
            return;
        }
        let p = &mut self.px[y as usize * self.w + x as usize];
        for i in 0..3 {
            p[i] = p[i] * (1.0 - a) + rgb[i] * a;
        }
    }

    fn fill(&mut self, r: [f32; 4], color: [f32; 4]) {
        for y in r[1] as i32..(r[1] + r[3]) as i32 {
            for x in r[0] as i32..(r[0] + r[2]) as i32 {
                self.blend(x, y, [color[0], color[1], color[2]], color[3]);
            }
        }
    }

    fn image(&mut self, img: &Image, x: f32, y: f32, tint: [f32; 4]) {
        for iy in 0..img.height as i32 {
            for ix in 0..img.width as i32 {
                let a = img.rgba[((iy as u32 * img.width + ix as u32) * 4 + 3) as usize] as f32 / 255.0;
                self.blend(x as i32 + ix, y as i32 + iy, [tint[0], tint[1], tint[2]], a * tint[3]);
            }
        }
    }
}

fn main() {
    let mut a = std::env::args().skip(1);
    let html = match a.next() {
        Some(p) if p != "-" => std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {p}: {e}")),
        _ => include_str!("../pages/demo.html").to_string(),
    };
    let out = a.next().unwrap_or_else(|| "snapshot.ppm".into());
    let w: f32 = a.next().and_then(|v| v.parse().ok()).unwrap_or(800.0);
    let h: f32 = a.next().and_then(|v| v.parse().ok()).unwrap_or(700.0);
    let scroll: f32 = a.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);

    let cfg = config_for(&html);
    let cell = cfg.cell_size();
    let (cols, rows) = ((w / cell.0) as u16, (h / cell.1) as u16);
    let vp = (cols as f32 * cell.0, rows as f32 * cell.1);
    let fonts = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
    let laid = layout(&html, vp, cell, &fonts);
    let cmds = paint(&laid, &fonts, cell, scroll, vp);

    let to_rgb = |c: Color, default: [f32; 3]| match c {
        Color::Rgb(r, g, b) => [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0],
        _ => default,
    };
    let (bg, fg) = (to_rgb(cfg.bg, [1.0; 3]), to_rgb(cfg.fg, [0.0; 3]));
    let mut cv = Canvas { w: vp.0 as usize, h: vp.1 as usize, px: vec![bg; vp.0 as usize * vp.1 as usize] };

    // Vexlo draws the cell grid first, the overlay on top.
    let area = Rect::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(area);
    for c in &cmds {
        if let Cmd::Grid(g) = c {
            draw_grid(&mut buf, area, g);
        }
    }
    for y in 0..rows {
        for x in 0..cols {
            let c = &buf[(x, y)];
            let (px, py) = (x as f32 * cell.0, y as f32 * cell.1);
            if c.bg != Color::Reset {
                let b = to_rgb(c.bg, bg);
                cv.fill([px, py, cell.0, cell.1], [b[0], b[1], b[2], 1.0]);
            }
            if c.symbol() != " " {
                let f = to_rgb(c.fg, fg);
                let img = Image::text(vexlo::demo::REGULAR, c.symbol(), cfg.font_px as f32);
                cv.image(&img, px - 1.0, py - 1.0, [f[0], f[1], f[2], 1.0]);
            }
        }
    }
    for c in &cmds {
        match c {
            Cmd::Rect { rect, color } => cv.fill(*rect, *color),
            Cmd::Text { x, y, text, px, font, color } => {
                let img = Image::text(fonts.data(*font), text, *px);
                cv.image(&img, *x, *y, *color);
            }
            Cmd::Grid(_) | Cmd::Image { .. } | Cmd::Rounded { .. } => {}
        }
    }

    let mut ppm = format!("P6\n{} {}\n255\n", cv.w, cv.h).into_bytes();
    for p in &cv.px {
        ppm.extend(p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    }
    std::fs::write(&out, ppm).expect("write image");
    println!("wrote {out} ({}x{}px, {} commands, document {}px tall)", cv.w, cv.h, cmds.len(), laid.height);
}
