//! Little drawing helpers on a [`Framebuffer`]: everything is bounds-checked and clipped.
use cstlo::{color::Rgb, render::Framebuffer};

#[inline]
pub fn px(fb: &mut Framebuffer, x: i32, y: i32, c: Rgb) {
    if x >= 0 && y >= 0 && (x as usize) < fb.width() && (y as usize) < fb.height() {
        fb.set(x as usize, y as usize, c);
    }
}

#[inline]
pub fn blend(fb: &mut Framebuffer, x: i32, y: i32, c: Rgb, a: f32) {
    if x >= 0 && y >= 0 && (x as usize) < fb.width() && (y as usize) < fb.height() {
        let o = fb.get(x as usize, y as usize);
        fb.set(x as usize, y as usize, o.lerp(c, a));
    }
}

pub fn rect(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
    for j in y..y + h {
        for i in x..x + w {
            px(fb, i, j, c);
        }
    }
}

pub fn rect_a(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, c: Rgb, a: f32) {
    for j in y..y + h {
        for i in x..x + w {
            blend(fb, i, j, c, a);
        }
    }
}

pub fn vgrad(fb: &mut Framebuffer, x: i32, y: i32, w: i32, h: i32, top: Rgb, bot: Rgb) {
    for j in 0..h {
        let c = top.lerp(bot, j as f32 / (h - 1).max(1) as f32);
        for i in 0..w {
            px(fb, x + i, y + j, c);
        }
    }
}

/// Filled ellipse; `a` is the opacity.
pub fn ellipse(fb: &mut Framebuffer, cx: f32, cy: f32, rx: f32, ry: f32, c: Rgb, a: f32) {
    let (x0, x1) = ((cx - rx).floor() as i32, (cx + rx).ceil() as i32);
    let (y0, y1) = ((cy - ry).floor() as i32, (cy + ry).ceil() as i32);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
            if dx * dx + dy * dy <= 1.0 {
                if a >= 1.0 {
                    px(fb, x, y, c)
                } else {
                    blend(fb, x, y, c, a)
                }
            }
        }
    }
}

pub fn disc(fb: &mut Framebuffer, cx: f32, cy: f32, r: f32, c: Rgb) {
    ellipse(fb, cx, cy, r, r, c, 1.0)
}

/// A straight line of the given thickness.
pub fn line(fb: &mut Framebuffer, a: (f32, f32), b: (f32, f32), th: f32, c: Rgb) {
    let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) * 2.0).ceil().max(1.0) as i32;
    for i in 0..=n {
        let t = i as f32 / n as f32;
        disc(fb, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, th * 0.5, c);
    }
}

pub fn hash(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(0x9E37_79B1) ^ (iy as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Smooth value noise in 0..1.
pub fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - ix as f32, y - iy as f32);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash(ix, iy, seed) * (1.0 - sx) + hash(ix + 1, iy, seed) * sx;
    let b = hash(ix, iy + 1, seed) * (1.0 - sx) + hash(ix + 1, iy + 1, seed) * sx;
    a * (1.0 - sy) + b * sy
}

pub fn shade(c: Rgb, f: f32) -> Rgb {
    c.scale(f)
}

/// Tint towards a colour (used for warm light and cool shadow).
pub fn tint(c: Rgb, t: Rgb, a: f32) -> Rgb {
    c.lerp(t, a)
}

/// The same-size-pixels-everywhere "soft vignette" painters use to pull the eye to the middle.
pub fn vignette(fb: &mut Framebuffer, strength: f32) {
    let (w, h) = (fb.width() as f32, fb.height() as f32);
    for y in 0..fb.height() {
        for x in 0..fb.width() {
            let (dx, dy) = ((x as f32 / w - 0.5) * 2.0, (y as f32 / h - 0.5) * 2.0);
            let d = (dx * dx * 0.8 + dy * dy).min(2.0);
            let f = 1.0 - strength * (d - 0.35).max(0.0) * 0.55;
            let c = fb.get(x, y).scale(f.clamp(0.0, 1.0));
            fb.set(x, y, c);
        }
    }
}
