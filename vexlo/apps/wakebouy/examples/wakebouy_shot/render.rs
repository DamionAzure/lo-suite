// ---- CPU renderer shared by the screenshot examples: cell grid via ab_glyph, overlay sprites via the same maths as the shader ----
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use ratatui::{buffer::Buffer, style::{Color, Modifier}};
use vexlo::{demo::{BOLD, REGULAR}, overlay::Shared};

pub struct Canvas { pub w: usize, pub h: usize, pub px: Vec<[f32; 3]> }

fn blend(dst: &mut [f32; 3], src: [f32; 3], a: f32) {
    for k in 0..3 { dst[k] = dst[k] * (1.0 - a) + src[k] * a; }
}
fn rgb(c: Color, default: [f32; 3]) -> [f32; 3] {
    let f = |r: u8, g: u8, b: u8| [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
    match c {
        Color::Rgb(r, g, b) => f(r, g, b),
        Color::Black => f(0, 0, 0),
        Color::White => f(255, 255, 255),
        Color::Red => f(205, 49, 49),
        Color::Green => f(13, 188, 121),
        Color::Yellow => f(229, 229, 16),
        Color::Cyan => f(17, 168, 205),
        Color::DarkGray => f(102, 102, 102),
        _ => default,
    }
}
fn coverage(rect: [f32; 4], radius: f32, ring: f32, px: f32, py: f32) -> f32 {
    let (hx, hy) = (rect[2] * 0.5, rect[3] * 0.5);
    let r = radius.min(hx).min(hy);
    let (qx, qy) = ((px - rect[0] - hx).abs() - (hx - r), (py - rect[1] - hy).abs() - (hy - r));
    let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
    let mut cov = (0.5 - d).clamp(0.0, 1.0);
    if ring > 0.0 { cov -= (0.5 - (d + ring)).clamp(0.0, 1.0); }
    cov
}

pub fn render(buf: &Buffer, shared: &Shared, cell: (f32, f32), font_px: f32, bg: Color, fg: Color) -> Canvas {
    let (cw, ch) = cell;
    let (w, h) = ((buf.area.width as f32 * cw).ceil() as usize, (buf.area.height as f32 * ch).ceil() as usize);
    let (dbg, dfg) = (rgb(bg, [0.0; 3]), rgb(fg, [1.0; 3]));
    let mut c = Canvas { w, h, px: vec![dbg; w * h] };
    let (reg, bold) = (FontRef::try_from_slice(REGULAR).unwrap(), FontRef::try_from_slice(BOLD).unwrap());
    let scale = PxScale::from(font_px);
    for row in 0..buf.area.height {
        for col in 0..buf.area.width {
            let cellv = &buf[(col, row)];
            let (mut fgc, mut bgc) = (rgb(cellv.fg, dfg), rgb(cellv.bg, dbg));
            if cellv.modifier.contains(Modifier::REVERSED) { std::mem::swap(&mut fgc, &mut bgc); }
            let (x0, y0) = ((col as f32 * cw) as usize, (row as f32 * ch) as usize);
            for y in y0..((row as f32 + 1.0) * ch) as usize { for x in x0..((col as f32 + 1.0) * cw) as usize { if x < w && y < h { c.px[y * w + x] = bgc; } } }
            let sym = cellv.symbol();
            if let Some(chr) = sym.chars().next().filter(|c| *c != ' ') {
                let f: &FontRef = if cellv.modifier.contains(Modifier::BOLD) { &bold } else { &reg };
                let sf = f.as_scaled(scale);
                let g = f.glyph_id(chr).with_scale_and_position(scale, ab_glyph::point(col as f32 * cw, row as f32 * ch + sf.ascent() + (ch - (sf.ascent() - sf.descent())) / 2.0));
                if let Some(o) = f.outline_glyph(g) {
                    let b = o.px_bounds();
                    o.draw(|gx, gy, cov| {
                        let (x, y) = (b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32);
                        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h { blend(&mut c.px[y as usize * w + x as usize], fgc, cov); }
                    });
                }
            }
        }
    }
    for s in shared.sprites() {
        let img = shared.image(s.image).expect("image");
        let [x0, y0, sw, sh] = s.rect;
        for y in (y0.floor().max(0.0) as usize)..((y0 + sh).ceil() as usize).min(h) {
            for x in (x0.floor().max(0.0) as usize)..((x0 + sw).ceil() as usize).min(w) {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let mut a = s.tint[3];
                if s.radius > 0.0 || s.ring > 0.0 { a *= coverage(s.rect, s.radius, s.ring, fx, fy); }
                let (u, v) = (((fx - x0) / sw).clamp(0.0, 0.999), ((fy - y0) / sh).clamp(0.0, 0.999));
                let (iu, iv) = (((s.uv[0] + u * s.uv[2]) * img.width as f32) as usize, ((s.uv[1] + v * s.uv[3]) * img.height as f32) as usize);
                let p = &img.rgba[(iv * img.width as usize + iu) * 4..][..4];
                a *= p[3] as f32 / 255.0;
                if a > 0.0 { blend(&mut c.px[y * w + x], [p[0] as f32 / 255.0 * s.tint[0], p[1] as f32 / 255.0 * s.tint[1], p[2] as f32 / 255.0 * s.tint[2]], a); }
            }
        }
    }
    c
}

pub fn write_ppm(c: &Canvas, path: &str) {
    use std::io::Write;
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{} {}\n255\n", c.w, c.h).unwrap();
    for p in &c.px { f.write_all(&[(p[0] * 255.0) as u8, (p[1] * 255.0) as u8, (p[2] * 255.0) as u8]).unwrap(); }
}
