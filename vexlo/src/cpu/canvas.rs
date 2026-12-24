//! A picture in memory, and drawing overlay sprites into it.

use crate::overlay::{Image, Sprite};

/// Pixels as `0xAARRGGBB` with colour already multiplied by alpha, row by row from the top. That is what a
/// see-through window wants; for an opaque one alpha is 255 everywhere and the colours are just colours.
#[derive(Clone, Debug, PartialEq)]
pub struct Canvas {
    width: u32,
    height: u32,
    pub pixels: Vec<u32>,
}

fn unit(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

/// `a * b / 255`, rounded.
fn mul(a: u32, b: u32) -> u32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

/// Put straight-alpha `r g b a` (each 0..=255) over a premultiplied pixel.
#[inline]
pub(super) fn over(dst: &mut u32, r: u32, g: u32, b: u32, a: u32) {
    if a == 0 {
        return;
    }
    if a >= 255 {
        *dst = 0xFF00_0000 | r << 16 | g << 8 | b;
        return;
    }
    let d = *dst;
    let k = 255 - a;
    let na = a + mul(d >> 24, k);
    let nr = mul(r, a) + mul(d >> 16 & 255, k);
    let ng = mul(g, a) + mul(d >> 8 & 255, k);
    let nb = mul(b, a) + mul(d & 255, k);
    *dst = na.min(255) << 24 | nr.min(255) << 16 | ng.min(255) << 8 | nb.min(255);
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Canvas {
        Canvas { width, height, pixels: vec![0; width as usize * height as usize] }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixel at `(x, y)` as `[r, g, b, a]`, premultiplied.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let p = self.pixels[(y * self.width + x) as usize];
        [(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]
    }

    /// The whole picture as RGBA bytes with straight (not premultiplied) alpha, for saving to a file.
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for &p in &self.pixels {
            let a = p >> 24;
            let un = |c: u32| if a == 0 { 0 } else { ((c * 255 + a / 2) / a).min(255) as u8 };
            out.extend_from_slice(&[un(p >> 16 & 255), un(p >> 8 & 255), un(p & 255), a as u8]);
        }
        out
    }

    /// Fill a rectangle given in whole pixels (clipped to the picture), replacing what was there.
    pub(super) fn set_rect(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, argb: u32) {
        let (x0, x1) = (x0.clamp(0, self.width as i64) as usize, x1.clamp(0, self.width as i64) as usize);
        let (y0, y1) = (y0.clamp(0, self.height as i64), y1.clamp(0, self.height as i64));
        if x0 >= x1 {
            return;
        }
        for y in y0..y1 {
            let row = y as usize * self.width as usize;
            self.pixels[row + x0..row + x1].fill(argb);
        }
    }

    /// Blend one straight-alpha colour over a rectangle of whole pixels.
    pub(super) fn blend_rect(&mut self, x0: i64, y0: i64, x1: i64, y1: i64, rgb: [u8; 3], a: u8) {
        let (x0, x1) = (x0.clamp(0, self.width as i64), x1.clamp(0, self.width as i64));
        let (y0, y1) = (y0.clamp(0, self.height as i64), y1.clamp(0, self.height as i64));
        for y in y0..y1 {
            for x in x0..x1 {
                over(&mut self.pixels[(y * self.width as i64 + x) as usize], rgb[0] as u32, rgb[1] as u32, rgb[2] as u32, a as u32);
            }
        }
    }

    /// Draw one overlay sprite, as the GPU overlay shader does: the image (bilinear, clamped at its edges) times
    /// the tint, cut to a rounded rectangle or ring with one pixel of anti-aliasing, blended over.
    pub fn sprite(&mut self, s: &Sprite, image: &Image) {
        let [rx, ry, rw, rh] = s.rect;
        if !(rw > 0.0 && rh > 0.0) || image.width == 0 || image.height == 0 {
            return;
        }
        // a pixel is drawn when its centre is inside the rectangle
        let x0 = ((rx - 0.5).ceil().max(0.0)) as u32;
        let y0 = ((ry - 0.5).ceil().max(0.0)) as u32;
        let x1 = ((rx + rw - 0.5).ceil().max(0.0) as u32).min(self.width);
        let y1 = ((ry + rh - 0.5).ceil().max(0.0) as u32).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let tint = s.tint.map(unit);
        let (iw, ih) = (image.width as usize, image.height as usize);
        let rgba = &image.rgba;
        if rgba.len() < iw * ih * 4 {
            return;
        }
        let single = iw == 1 && ih == 1;
        let du = s.uv[2] / rw * iw as f32;
        let dv = s.uv[3] / rh * ih as f32;
        let hs = (rw * 0.5, rh * 0.5);
        let radius = s.radius.min(hs.0.min(hs.1));
        for y in y0..y1 {
            let ly = y as f32 + 0.5 - ry;
            // texel coordinates, with texel centres on whole numbers
            let ty = s.uv[1] * ih as f32 + ly * dv - 0.5;
            let row = y as usize * self.width as usize;
            for x in x0..x1 {
                let lx = x as f32 + 0.5 - rx;
                let c: [u32; 4] = if single {
                    [rgba[0] as u32, rgba[1] as u32, rgba[2] as u32, rgba[3] as u32]
                } else {
                    let tx = s.uv[0] * iw as f32 + lx * du - 0.5;
                    let (fx, fy) = (tx - tx.floor(), ty - ty.floor());
                    let ax = (tx.floor().max(0.0) as usize).min(iw - 1);
                    let bx = ((tx.floor() + 1.0).max(0.0) as usize).min(iw - 1);
                    let ay = (ty.floor().max(0.0) as usize).min(ih - 1);
                    let by = ((ty.floor() + 1.0).max(0.0) as usize).min(ih - 1);
                    let (wx, wy) = ((fx * 256.0) as u32, (fy * 256.0) as u32);
                    let at = |x: usize, y: usize, k: usize| rgba[(y * iw + x) * 4 + k] as u32;
                    std::array::from_fn(|k| {
                        let top = at(ax, ay, k) * (256 - wx) + at(bx, ay, k) * wx;
                        let bottom = at(ax, by, k) * (256 - wx) + at(bx, by, k) * wx;
                        (top * (256 - wy) + bottom * wy + 32768) >> 16
                    })
                };
                let mut a = mul(c[3], tint[3]);
                if radius > 0.0 {
                    let q = ((lx - hs.0).abs() - hs.0 + radius, (ly - hs.1).abs() - hs.1 + radius);
                    let d = q.0.max(0.0).hypot(q.1.max(0.0)) + q.0.max(q.1).min(0.0) - radius;
                    let mut cov = (0.5 - d).clamp(0.0, 1.0);
                    if s.ring > 0.0 {
                        cov -= (0.5 - (d + s.ring)).clamp(0.0, 1.0);
                    }
                    a = (a as f32 * cov + 0.5) as u32;
                }
                if a != 0 {
                    over(&mut self.pixels[row + x as usize], mul(c[0], tint[0]), mul(c[1], tint[1]), mul(c[2], tint[2]), a);
                }
            }
        }
    }
}
