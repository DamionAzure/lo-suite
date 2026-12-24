//! A [`SceneFrame`] drawn on the CPU: the same camera, sky, sea, triangles and discs as the GPU scene shader.

use crate::{
    overlay::Image,
    scene3d::{SceneFrame, SceneVertex},
};

/// More supersampling than this per axis costs more CPU than it is worth.
const MAX_SUPERSAMPLE: u32 = 2;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The sky or sea seen through output pixel position `(px, py)`.
fn background(f: &SceneFrame, px: f32, py: f32) -> [f32; 3] {
    let s = &f.sky;
    let ny = (f.center.1 - py) / f.focal;
    let nx = (px - f.center.0) / f.focal;
    let ray: [f32; 3] = std::array::from_fn(|i| f.fwd[i] + f.up[i] * ny + f.right[i] * nx);
    let len = dot(ray, ray).sqrt();
    if ray[2] >= 0.0 {
        let idx = (ray[2] / len * 255.0).min(255.0).floor();
        let t = (idx / 255.0 * 2.6).min(1.0).powf(0.8);
        let col = mix(s.haze, s.sky_top, t);
        let g = dot(ray, s.sun) / len;
        if g > 0.9 {
            return mix(col, [1.0, 250.0 / 255.0, 220.0 / 255.0], ((g - 0.9) * 10.0).powi(2).min(1.0));
        }
        return col;
    }
    let tt = f.eye[2].max(0.0) / -ray[2];
    let dist = tt * len;
    if dist >= s.far {
        return s.haze;
    }
    let (hx, hy) = (f.eye[0] + ray[0] * tt, f.eye[1] + ray[1] * tt);
    let mut wave = 0.0;
    if dist < 500.0 {
        wave = ((hx * 0.06 + s.time * 0.8).sin() + (hy * 0.09 - s.time * 0.6).sin() + (hx * 0.021 + hy * 0.017).sin()) * 0.33;
    }
    let base = mix(s.sea_deep, s.sea_light, 0.5 + wave * 0.5);
    let fi = (dist / s.far * 255.0).floor();
    mix(base, s.haze, (fi / 255.0).powf(0.7))
}

/// A corner in camera space (x right, y up, z forward).
#[derive(Clone, Copy)]
struct Corner {
    p: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

fn lerp(a: Corner, b: Corner, t: f32) -> Corner {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Corner { p: std::array::from_fn(|i| l(a.p[i], b.p[i])), uv: std::array::from_fn(|i| l(a.uv[i], b.uv[i])), color: std::array::from_fn(|i| l(a.color[i], b.color[i])) }
}

struct Target {
    w: u32,
    h: u32,
    color: Vec<[f32; 3]>,
    /// 1/z of the nearest solid thing (0 = nothing), so bigger is nearer.
    depth: Vec<f32>,
}

fn corner(f: &SceneFrame, v: &SceneVertex) -> Corner {
    let rel: [f32; 3] = std::array::from_fn(|i| v.pos[i] - f.eye[i]);
    let mut p = [dot(rel, f.right), dot(rel, f.up), dot(rel, f.fwd)];
    if v.r > 0.0 {
        let rr = v.r.max(0.8 * p[2].max(0.0) / f.focal);
        p[0] += v.uv[0] * rr;
        p[1] += v.uv[1] * rr;
    }
    Corner { p, uv: v.uv, color: v.color }
}

/// Cut a triangle to the part in front of the near plane (up to four corners).
fn clip(tri: [Corner; 3], near: f32) -> Vec<Corner> {
    let mut out = Vec::with_capacity(4);
    for i in 0..3 {
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        let (ina, inb) = (a.p[2] >= near, b.p[2] >= near);
        if ina {
            out.push(a);
        }
        if ina != inb {
            out.push(lerp(a, b, (near - a.p[2]) / (b.p[2] - a.p[2])));
        }
    }
    out
}

fn triangle(t: &mut Target, f: &SceneFrame, ss: f32, c: [Corner; 3], disc: bool, solid: bool) {
    // screen position in supersampled pixels, and 1/z
    let s: [[f32; 3]; 3] = std::array::from_fn(|i| {
        let [x, y, z] = c[i].p;
        [(f.center.0 + x * f.focal / z) * ss, (f.center.1 - y * f.focal / z) * ss, 1.0 / z]
    });
    let area = (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[2][0] - s[0][0]) * (s[1][1] - s[0][1]);
    if !(area.abs() > 1e-6) {
        return;
    }
    let span = |k: usize, max: u32| {
        let lo = s[0][k].min(s[1][k]).min(s[2][k]);
        let hi = s[0][k].max(s[1][k]).max(s[2][k]);
        (((lo - 0.5).ceil().max(0.0)) as u32, ((hi - 0.5).floor() + 1.0).clamp(0.0, max as f32) as u32)
    };
    let (x0, x1) = span(0, t.w);
    let (y0, y1) = span(1, t.h);
    for y in y0..y1 {
        let py = y as f32 + 0.5;
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let edge = |a: [f32; 3], b: [f32; 3]| ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) / area;
            let w = [edge(s[1], s[2]), edge(s[2], s[0]), edge(s[0], s[1])];
            if w.iter().any(|v| *v < -1e-5) {
                continue;
            }
            let inv = w[0] * s[0][2] + w[1] * s[1][2] + w[2] * s[2][2];
            let i = (y * t.w + x) as usize;
            if if solid { inv <= t.depth[i] } else { inv < t.depth[i] } {
                continue;
            }
            // perspective-correct weights
            let p: [f32; 3] = std::array::from_fn(|k| w[k] * s[k][2] / inv);
            if disc {
                let u: f32 = (0..3).map(|k| p[k] * c[k].uv[0]).sum();
                let v: f32 = (0..3).map(|k| p[k] * c[k].uv[1]).sum();
                if u * u + v * v > 1.0 {
                    continue;
                }
            }
            let rgba: [f32; 4] = std::array::from_fn(|j| (0..3).map(|k| p[k] * c[k].color[j]).sum::<f32>().clamp(0.0, 1.0));
            if solid {
                t.depth[i] = inv;
                t.color[i] = [rgba[0], rgba[1], rgba[2]];
            } else {
                t.color[i] = mix(t.color[i], [rgba[0], rgba[1], rgba[2]], rgba[3]);
            }
        }
    }
}

/// The finished picture, `frame.size` pixels of opaque RGBA.
pub fn render_scene(frame: &SceneFrame) -> Image {
    let (w, h) = (frame.size.0.clamp(1, 8192), frame.size.1.clamp(1, 8192));
    let ss = frame.quality.supersample.clamp(1, MAX_SUPERSAMPLE);
    let (bw, bh) = (w * ss, h * ss);
    let mut t = Target { w: bw, h: bh, color: Vec::with_capacity((bw * bh) as usize), depth: vec![0.0; (bw * bh) as usize] };
    // the background is smooth: work it out once per output pixel
    let row: Vec<[f32; 3]> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| background(frame, x as f32 + 0.5, y as f32 + 0.5)).collect();
    for y in 0..bh {
        for x in 0..bw {
            t.color.push(row[((y / ss) * w + x / ss) as usize]);
        }
    }
    for (list, solid) in [(&frame.opaque, true), (&frame.glass, false)] {
        for tri in list.chunks_exact(3) {
            let corners = [corner(frame, &tri[0]), corner(frame, &tri[1]), corner(frame, &tri[2])];
            let cut = clip(corners, frame.near.max(1e-4));
            for i in 1..cut.len().saturating_sub(1) {
                triangle(&mut t, frame, ss as f32, [cut[0], cut[i], cut[i + 1]], tri[0].r > 0.0, solid);
            }
        }
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0.0f32; 3];
            for sy in 0..ss {
                for sx in 0..ss {
                    let c = t.color[((y * ss + sy) * bw + x * ss + sx) as usize];
                    sum = std::array::from_fn(|k| sum[k] + c[k]);
                }
            }
            let n = (ss * ss) as f32;
            rgba.extend(sum.map(|v| (v / n * 255.0 + 0.5) as u8));
            rgba.push(255);
        }
    }
    Image { width: w, height: h, rgba }
}
