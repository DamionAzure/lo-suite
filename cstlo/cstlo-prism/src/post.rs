//! Screen-space effects that run on the finished picture: ambient occlusion and bloom.
//!
//! Both work on the linear colour buffer and (for occlusion) the depth buffer the rasterizer already has, so they
//! need nothing from the scene. They are off by default (`Renderer::post`), and each costs a fraction of a frame.
//!
//! * `Ssao` darkens creases and contact points: where a corner, a step or the foot of a wall shuts out the sky.
//!   For each pixel it looks at a ring of neighbours, rebuilds their 3D positions from depth, and counts how many
//!   rise above the surface's tangent plane within `radius` metres. A flat floor therefore stays untouched even at
//!   a grazing angle, which a plain "is the neighbour nearer?" test gets wrong.
//! * `Bloom` lets very bright things glow: it keeps what is above `threshold`, blurs it at two scales, and adds it
//!   back. Lamps, flames, glowing materials and sun glints are the usual sources.
use crate::math::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ssao {
    /// How far (metres) a neighbour can be and still shade the pixel.
    pub radius: f32,
    /// 0 = no effect, 1 = fully shut-in corners go black.
    pub strength: f32,
    /// Neighbours looked at per pixel (8 to 16 is plenty).
    pub samples: usize,
}

impl Default for Ssao {
    fn default() -> Self {
        Ssao { radius: 1.0, strength: 1.0, samples: 12 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    /// Brightest channel at which things start to glow (1.0 is full white, so by default only things at white-hot
    /// brightness do: glowing materials and over-lit spots). Fades in over the 0.08 below it.
    pub threshold: f32,
    /// How much glow is added back.
    pub strength: f32,
    /// How far the glow spreads, as a fraction of the picture's width.
    pub radius: f32,
}

impl Default for Bloom {
    fn default() -> Self {
        Bloom { threshold: 1.0, strength: 0.7, radius: 0.025 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PostSettings {
    pub ssao: Option<Ssao>,
    pub bloom: Option<Bloom>,
}

/// Distance along the view direction for an NDC depth value (the projection is the OpenGL kind), or infinity for
/// "nothing drawn here".
fn linear_depth(z: f32, near: f32, far: f32) -> f32 {
    if !z.is_finite() {
        return f32::INFINITY;
    }
    2.0 * far * near / ((far + near) - z * (far - near))
}

fn hash01(x: usize, y: usize) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// Darken `colour` where the surface is shut in. `depth` is the rasterizer's NDC depth (infinity = sky).
pub fn apply_ssao(colour: &mut [[f32; 3]], depth: &[f32], w: usize, h: usize, fov: f32, near: f32, far: f32, s: &Ssao, threads: usize) {
    if s.strength <= 0.0 || w < 4 || h < 4 {
        return;
    }
    let lin: Vec<f32> = depth.iter().map(|&z| linear_depth(z, near, far)).collect();
    let tan_half = (fov * 0.5).tan();
    let aspect = w as f32 / h as f32;
    // view-space position of a pixel at a given distance
    let pos = |x: f32, y: f32, d: f32| v3(((x + 0.5) / w as f32 * 2.0 - 1.0) * aspect * tan_half * d, -((y + 0.5) / h as f32 * 2.0 - 1.0) * tan_half * d, -d);
    let focal = h as f32 * 0.5 / tan_half;
    let n = s.samples.clamp(4, 32);
    let golden = 2.399_963_2f32;
    let mut raw = vec![1.0f32; w * h];
    let threads = threads.clamp(1, h);
    let band = h.div_ceil(threads);
    std::thread::scope(|sc| {
        let mut rest: &mut [f32] = &mut raw;
        for t in 0..threads {
            let (y0, y1) = (t * band, ((t + 1) * band).min(h));
            if y0 >= y1 {
                break;
            }
            let (chunk, r) = rest.split_at_mut((y1 - y0) * w);
            rest = r;
            let lin = &lin;
            sc.spawn(move || {
                for y in y0..y1 {
                    for x in 0..w {
                        let d = lin[y * w + x];
                        if !d.is_finite() {
                            continue;
                        }
                        let p = pos(x as f32, y as f32, d);
                        // surface direction from the neighbours that are closest in depth (so edges do not skew it)
                        let at = |dx: i32, dy: i32| -> Option<Vec3> {
                            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                            if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                                return None;
                            }
                            let nd = lin[ny as usize * w + nx as usize];
                            nd.is_finite().then(|| pos(nx as f32, ny as f32, nd))
                        };
                        let pick = |a: Option<Vec3>, b: Option<Vec3>| match (a, b) {
                            (Some(a), Some(b)) => Some(if (a.z - p.z).abs() < (b.z - p.z).abs() { a } else { b }),
                            (a, b) => a.or(b),
                        };
                        let (Some(px), Some(py)) = (pick(at(1, 0), at(-1, 0)), pick(at(0, 1), at(0, -1))) else { continue };
                        let mut nrm = (px - p).cross(py - p);
                        if nrm.len2() < 1e-14 {
                            continue;
                        }
                        nrm = nrm.norm();
                        if nrm.dot(p) > 0.0 {
                            nrm = nrm * -1.0; // face the camera (the origin)
                        }
                        let radius_px = (s.radius * focal / d).clamp(2.0, h as f32 * 0.15);
                        let rot = hash01(x & 3, y & 3) * std::f32::consts::TAU;
                        let mut occ = 0.0f32;
                        for k in 0..n {
                            let a = rot + k as f32 * golden;
                            let rr = radius_px * ((k as f32 + 0.5) / n as f32).sqrt();
                            let (sx, sy) = ((x as f32 + a.cos() * rr).round() as i32, (y as f32 + a.sin() * rr).round() as i32);
                            if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
                                continue;
                            }
                            let sd = lin[sy as usize * w + sx as usize];
                            if !sd.is_finite() {
                                continue;
                            }
                            let to = pos(sx as f32, sy as f32, sd) - p;
                            let dist = to.len();
                            if dist < 1e-4 || dist > s.radius * 1.5 {
                                continue;
                            }
                            let above = to.dot(nrm) / dist;
                            // only things clearly above the tangent plane shade; closer ones count more
                            if above > 0.2 {
                                occ += ((above - 0.2) / 0.8).min(1.0) * (1.0 - dist / (s.radius * 1.5));
                            }
                        }
                        chunk[(y - y0) * w + x] = (1.0 - s.strength * (occ / n as f32 * 3.5).min(1.0)).max(0.0);
                    }
                }
            });
        }
    });
    // the sample ring is rotated in a 4 x 4 pattern; a 4 x 4 blur that ignores neighbours at a different depth smooths it out
    let mut ao = raw.clone();
    for y in 0..h {
        for x in 0..w {
            let d = lin[y * w + x];
            if !d.is_finite() {
                continue;
            }
            let (mut sum, mut cnt) = (0.0, 0.0);
            for dy in -2i32..2 {
                for dx in -2i32..2 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                        continue;
                    }
                    let i = ny as usize * w + nx as usize;
                    if lin[i].is_finite() && (lin[i] - d).abs() < 0.08 * d + 0.05 {
                        sum += raw[i];
                        cnt += 1.0;
                    }
                }
            }
            if cnt > 0.0 {
                ao[y * w + x] = sum / cnt;
            }
        }
    }
    for (c, a) in colour.iter_mut().zip(&ao) {
        for v in c.iter_mut() {
            *v *= a;
        }
    }
}

/// A small float image used by the bloom pyramid.
struct Plane {
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Plane {
    fn down(&self, f: usize) -> Plane {
        let (w, h) = (self.w.div_ceil(f), self.h.div_ceil(f));
        let mut px = vec![[0.0; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0f32; 3];
                let mut n = 0.0;
                for sy in y * f..((y + 1) * f).min(self.h) {
                    for sx in x * f..((x + 1) * f).min(self.w) {
                        let p = self.px[sy * self.w + sx];
                        for c in 0..3 {
                            acc[c] += p[c];
                        }
                        n += 1.0;
                    }
                }
                px[y * w + x] = acc.map(|v| v / n);
            }
        }
        Plane { w, h, px }
    }

    /// Gaussian blur, separable, edges clamped.
    fn blur(&mut self, sigma: f32) {
        if sigma < 0.3 {
            return;
        }
        let r = ((sigma * 3.0).ceil() as i32).clamp(1, 40);
        let mut k: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
        let sum: f32 = k.iter().sum();
        k.iter_mut().for_each(|v| *v /= sum);
        let (w, h) = (self.w as i32, self.h as i32);
        let mut tmp = vec![[0.0f32; 3]; self.px.len()];
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0f32; 3];
                for (i, wt) in k.iter().enumerate() {
                    let sx = (x + i as i32 - r).clamp(0, w - 1);
                    let p = self.px[(y * w + sx) as usize];
                    for c in 0..3 {
                        acc[c] += p[c] * wt;
                    }
                }
                tmp[(y * w + x) as usize] = acc;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0f32; 3];
                for (i, wt) in k.iter().enumerate() {
                    let sy = (y + i as i32 - r).clamp(0, h - 1);
                    let p = tmp[(sy * w + x) as usize];
                    for c in 0..3 {
                        acc[c] += p[c] * wt;
                    }
                }
                self.px[(y * w + x) as usize] = acc;
            }
        }
    }

    /// Bilinear sample at full-image pixel coordinates, for a plane that is `f` times smaller.
    fn sample(&self, x: usize, y: usize, f: usize) -> [f32; 3] {
        let fx = ((x as f32 + 0.5) / f as f32 - 0.5).clamp(0.0, (self.w - 1) as f32);
        let fy = ((y as f32 + 0.5) / f as f32 - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let g = |x: usize, y: usize| self.px[y * self.w + x];
        let mut o = [0.0; 3];
        for c in 0..3 {
            let top = g(x0, y0)[c] * (1.0 - tx) + g(x1, y0)[c] * tx;
            let bot = g(x0, y1)[c] * (1.0 - tx) + g(x1, y1)[c] * tx;
            o[c] = top * (1.0 - ty) + bot * ty;
        }
        o
    }
}

/// Add a glow around everything brighter than `b.threshold`.
pub fn apply_bloom(colour: &mut [[f32; 3]], w: usize, h: usize, b: &Bloom) {
    if b.strength <= 0.0 || w < 8 || h < 8 {
        return;
    }
    let bright: Vec<[f32; 3]> = colour
        .iter()
        .map(|c| {
            let m = c[0].max(c[1]).max(c[2]);
            let t = ((m - (b.threshold - 0.08)) / 0.08).clamp(0.0, 1.0);
            c.map(|v| v * t * t * (3.0 - 2.0 * t))
        })
        .collect();
    let full = Plane { w, h, px: bright };
    // a tight glow at 1/4 size and a wide one at 1/16
    let mut a = full.down(4);
    a.blur(b.radius * w as f32 / 4.0 * 0.5);
    let mut c = a.down(4);
    c.blur(b.radius * w as f32 / 16.0 * 1.5);
    for y in 0..h {
        for x in 0..w {
            let (g1, g2) = (a.sample(x, y, 4), c.sample(x, y, 16));
            let px = &mut colour[y * w + x];
            for i in 0..3 {
                px[i] += b.strength * (0.6 * g1[i] + 0.8 * g2[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::raster::Renderer;
    use crate::scene::{Light, Material, Node, Scene};
    use cstlo::render::Framebuffer;

    fn shoot(scene: &Scene, post: PostSettings) -> Vec<[u8; 3]> {
        let mut fb = Framebuffer::new(96, 54);
        Renderer { threads: 2, post, ..Default::default() }.render(scene, &mut fb);
        (0..54).flat_map(|y| (0..96).map(move |x| (x, y))).map(|(x, y)| {
            let c = fb.get(x, y);
            [c.0, c.1, c.2]
        }).collect()
    }

    fn lum(p: [u8; 3]) -> f32 {
        0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32
    }

    fn floor_scene() -> Scene {
        let mut s = Scene::default();
        let mat = s.add_material(Material::default());
        let floor = s.add_mesh(Mesh::plane(40.0, 40.0, 1, 1));
        s.add_node(Node::new("floor", floor, mat));
        s.lights.push(Light::Directional { dir: v3(0.3, -1.0, 0.2), color: [1.0, 1.0, 1.0] });
        s.camera.pos = v3(0.0, 1.6, 6.0);
        s.camera.look_at(v3(0.0, 0.0, -2.0));
        s
    }

    fn corner_scene() -> Scene {
        let mut s = floor_scene();
        let mat = s.add_material(Material::default());
        let wall = s.add_mesh(Mesh::cuboid(14.0, 4.0, 0.5));
        s.add_node(Node::new("wall", wall, mat).at(v3(0.0, 2.0, -4.0)));
        s.camera.pos = v3(0.0, 1.2, 0.0);
        s.camera.look_at(v3(0.0, 0.6, -4.0));
        s
    }

    #[test]
    fn nothing_changes_while_post_is_off() {
        let s = corner_scene();
        assert_eq!(shoot(&s, PostSettings::default()), shoot(&s, PostSettings { ssao: None, bloom: None }));
    }

    #[test]
    fn a_flat_floor_is_not_darkened_even_at_a_grazing_angle() {
        let s = floor_scene();
        let off = shoot(&s, PostSettings::default());
        let on = shoot(&s, PostSettings { ssao: Some(Ssao::default()), bloom: None });
        let worst = off.iter().zip(&on).filter(|(a, _)| lum(**a) > 20.0).map(|(a, b)| lum(*b) / lum(*a)).fold(1.0f32, f32::min);
        assert!(worst > 0.93, "false occlusion on a plane: {worst}");
    }

    #[test]
    fn the_foot_of_a_wall_is_darker_and_the_open_floor_is_not() {
        let s = corner_scene();
        let off = shoot(&s, PostSettings::default());
        let on = shoot(&s, PostSettings { ssao: Some(Ssao::default()), bloom: None });
        let ratios: Vec<f32> = off.iter().zip(&on).map(|(a, b)| lum(*b) / lum(*a).max(1.0)).collect();
        assert!(ratios.iter().cloned().fold(1.0f32, f32::min) < 0.85, "the crease shades");
        // the bottom rows are the open floor near the camera
        let near_floor: f32 = (50..54).flat_map(|y| (30..66).map(move |x| (x, y))).map(|(x, y)| ratios[y * 96 + x]).sum::<f32>() / (4.0 * 36.0);
        assert!(near_floor > 0.97, "open floor untouched: {near_floor}");
        // the sky is untouched exactly
        assert_eq!(off[0], on[0]);
    }

    #[test]
    fn ssao_strength_zero_does_nothing_and_more_strength_darkens_more() {
        let s = corner_scene();
        let off = shoot(&s, PostSettings::default());
        let zero = shoot(&s, PostSettings { ssao: Some(Ssao { strength: 0.0, ..Default::default() }), bloom: None });
        assert_eq!(off, zero);
        let total = |v: &Vec<[u8; 3]>| v.iter().map(|p| lum(*p) as f64).sum::<f64>();
        let weak = shoot(&s, PostSettings { ssao: Some(Ssao { strength: 0.3, ..Default::default() }), bloom: None });
        let strong = shoot(&s, PostSettings { ssao: Some(Ssao { strength: 1.0, ..Default::default() }), bloom: None });
        assert!(total(&off) > total(&weak) && total(&weak) > total(&strong));
    }

    fn lamp_scene() -> Scene {
        let mut s = Scene::default();
        s.ambient = [0.02; 3];
        s.sky = crate::scene::Sky { zenith: [0.01; 3], horizon: [0.01; 3], ground: [0.01; 3], sun: Vec3::ZERO };
        let glow = s.add_material(Material::glow(3.0, 2.6, 1.8));
        let cube = s.add_mesh(Mesh::cuboid(1.0, 1.0, 1.0));
        s.add_node(Node::new("lamp", cube, glow).at(v3(0.0, 0.0, -6.0)));
        s.camera.pos = v3(0.0, 0.0, 0.0);
        s
    }

    #[test]
    fn bloom_makes_a_halo_around_a_bright_thing_and_leaves_the_far_dark_alone() {
        let s = lamp_scene();
        let off = shoot(&s, PostSettings::default());
        let on = shoot(&s, PostSettings { ssao: None, bloom: Some(Bloom::default()) });
        let at = |v: &Vec<[u8; 3]>, x: usize, y: usize| lum(v[y * 96 + x]);
        // the lamp is about 15 px wide in the middle; 12 px from its centre is just outside it
        assert!(at(&off, 60, 27) < 10.0, "dark beside the lamp without bloom: {}", at(&off, 60, 27));
        assert!(at(&on, 60, 27) > at(&off, 60, 27) + 15.0, "halo: {} vs {}", at(&on, 60, 27), at(&off, 60, 27));
        assert!(at(&on, 5, 5) < at(&off, 5, 5) + 3.0, "far corner stays dark");
        assert!(at(&on, 48, 27) >= at(&off, 48, 27) - 1.0, "the lamp itself is no dimmer");
    }

    #[test]
    fn nothing_blooms_below_the_threshold() {
        let s = floor_scene();
        let off = shoot(&s, PostSettings::default());
        let on = shoot(&s, PostSettings { ssao: None, bloom: Some(Bloom { threshold: 5.0, ..Default::default() }) });
        assert_eq!(off, on);
    }

    #[test]
    fn blurring_spreads_energy_without_making_or_losing_much() {
        let mut p = Plane { w: 40, h: 40, px: vec![[0.0; 3]; 1600] };
        p.px[20 * 40 + 20] = [100.0, 0.0, 0.0];
        p.blur(3.0);
        let sum: f32 = p.px.iter().map(|c| c[0]).sum();
        assert!((sum - 100.0).abs() < 1.0, "{sum}");
        assert!(p.px[20 * 40 + 20][0] < 10.0 && p.px[20 * 40 + 24][0] > 0.1);
    }

    #[test]
    fn depth_converts_back_to_distance() {
        let proj = Mat4::perspective(1.0, 1.5, 0.1, 100.0);
        for d in [0.5f32, 3.0, 40.0] {
            let c = proj.mul_vec4([0.0, 0.0, -d, 1.0]);
            assert!((linear_depth(c[2] / c[3], 0.1, 100.0) - d).abs() < d * 1e-3);
        }
        assert!(linear_depth(f32::INFINITY, 0.1, 100.0).is_infinite());
    }
}
