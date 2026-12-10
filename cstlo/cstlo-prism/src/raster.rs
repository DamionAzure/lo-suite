//! The renderer: transform, clip, rasterize with perspective-correct interpolation and a depth buffer, shade.
//!
//! Pipeline per frame: every visible node's triangles go through model-view-projection into clip space; each
//! triangle is clipped against the near and far planes (a clipped triangle becomes a fan), divided by w, mapped
//! to the screen, culled when it faces away, and collected. The screen is cut into horizontal bands, one per
//! thread; each band rasterizes the triangles that touch it with edge functions, interpolates world position,
//! normal, UV and colour with 1/w so textures do not swim, depth-tests, then lights the pixel (ambient, directional
//! and point lights, optional highlights, emissive, fog). The sky is painted first from each pixel's view ray.

use crate::math::*;
use crate::scene::*;
use cstlo::{color::Rgb, render::Framebuffer};

#[derive(Clone, Debug)]
pub struct Renderer {
    /// Worker threads (bands of the screen); 0 = as many as the machine has (at most 8).
    pub threads: usize,
    /// Render at this many times the size in each direction and average down (1 = off).
    pub supersample: usize,
    /// Screen-space effects (ambient occlusion, bloom); all off by default. See `post`.
    pub post: crate::post::PostSettings,
    /// What the last frame did, for tuning and tests.
    pub stats: Stats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub nodes_drawn: usize,
    pub nodes_culled: usize,
    pub triangles_in: usize,
    pub triangles_drawn: usize,
    pub triangles_backface: usize,
    pub triangles_clipped: usize,
}

impl Default for Renderer {
    fn default() -> Self {
        Renderer { threads: 0, supersample: 1, post: Default::default(), stats: Stats::default() }
    }
}

#[derive(Clone, Copy)]
struct Vert {
    c: [f32; 4],
    wp: Vec3,
    n: Vec3,
    uv: [f32; 2],
    col: [f32; 3],
    tan: Vec3,
    tw: f32,
}

fn lerp_vert(a: &Vert, b: &Vert, t: f32) -> Vert {
    let l = |x: f32, y: f32| x + (y - x) * t;
    Vert {
        c: [l(a.c[0], b.c[0]), l(a.c[1], b.c[1]), l(a.c[2], b.c[2]), l(a.c[3], b.c[3])],
        wp: a.wp.lerp(b.wp, t),
        n: a.n.lerp(b.n, t),
        uv: [l(a.uv[0], b.uv[0]), l(a.uv[1], b.uv[1])],
        col: [l(a.col[0], b.col[0]), l(a.col[1], b.col[1]), l(a.col[2], b.col[2])],
        tan: a.tan.lerp(b.tan, t),
        tw: a.tw,
    }
}

/// Keep the part of a polygon where `dist >= 0` (Sutherland-Hodgman against one plane).
fn clip(poly: &[Vert], dist: impl Fn(&Vert) -> f32) -> Vec<Vert> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let (a, b) = (&poly[i], &poly[(i + 1) % poly.len()]);
        let (da, db) = (dist(a), dist(b));
        if da >= 0.0 {
            out.push(*a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(lerp_vert(a, b, da / (da - db)));
        }
    }
    out
}

/// A triangle on the screen, ready to fill. Attributes are stored divided by w.
struct ScreenTri {
    x: [f32; 3],
    y: [f32; 3],
    z: [f32; 3],
    iw: [f32; 3],
    wp: [Vec3; 3],
    n: [Vec3; 3],
    uv: [[f32; 2]; 3],
    col: [[f32; 3]; 3],
    tan: [Vec3; 3],
    tw: f32,
    mat: usize,
    /// See-through: drawn after the solid triangles, far to near, without writing depth.
    blend: bool,
    depth_key: f32,
    /// Pixel bounds (inclusive).
    bb: (i32, i32, i32, i32),
    inv_area: f32,
    back: bool,
    /// d(w0,w1)/dx and d(w0,w1)/dy (constant over the triangle).
    grad: [[f32; 2]; 2],
}

struct Lighting<'a> {
    ambient: [f32; 3],
    lights: &'a [Light],
    fog: Option<Fog>,
    cam: Vec3,
    sky: Sky,
    shadows: Option<&'a crate::shadow::Shadows>,
}

impl Renderer {
    pub fn render(&mut self, scene: &Scene, fb: &mut Framebuffer) {
        self.render_inner(scene, fb, None);
    }

    /// Render, then draw debug lines over the picture (see `Gizmos`).
    pub fn render_with_gizmos(&mut self, scene: &Scene, fb: &mut Framebuffer, gizmos: &crate::gizmos::Gizmos) {
        self.render_inner(scene, fb, Some(gizmos));
    }

    fn render_inner(&mut self, scene: &Scene, fb: &mut Framebuffer, gizmos: Option<&crate::gizmos::Gizmos>) {
        let (ow, oh) = (fb.width(), fb.height());
        let k = self.supersample.clamp(1, 4);
        let (w, h) = (ow * k, oh * k);
        let aspect = ow as f32 / oh as f32;
        let tris = self.build(scene, w, h, aspect);
        // solid triangles first, then the see-through ones from far to near so they blend in the right order
        let (mut tris, mut clear): (Vec<ScreenTri>, Vec<ScreenTri>) = tris.into_iter().partition(|t| !t.blend);
        clear.sort_by(|a, b| b.depth_key.partial_cmp(&a.depth_key).unwrap_or(std::cmp::Ordering::Equal));
        tris.append(&mut clear);
        let mut colour = vec![[0f32; 3]; w * h];
        let mut depth = vec![f32::INFINITY; w * h];
        let threads = if self.threads == 0 { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) } else { self.threads }.clamp(1, h);
        let shadows = crate::shadow::build(scene, aspect);
        let mut light = Lighting { ambient: scene.ambient, lights: &scene.lights, fog: scene.fog, cam: scene.camera.pos, sky: scene.sky, shadows: shadows.as_ref() };
        if scene.water_surface(scene.camera.pos.x, scene.camera.pos.z).is_some_and(|l| scene.camera.pos.y < l) {
            // under the surface everything fades to a murky blue-green within a few metres
            let murk = [0.04, 0.22, 0.3];
            light.fog = Some(Fog { color: murk, start: 0.5, end: 24.0 });
            light.sky = Sky { zenith: murk, horizon: murk, ground: murk, sun: Vec3::ZERO };
        }
        let band = h.div_ceil(threads);
        let cam = scene.camera;
        std::thread::scope(|s| {
            let mut c_rest: &mut [[f32; 3]] = &mut colour;
            let mut d_rest: &mut [f32] = &mut depth;
            for t in 0..threads {
                let (y0, y1) = (t * band, ((t + 1) * band).min(h));
                if y0 >= y1 {
                    break;
                }
                let (c, cr) = c_rest.split_at_mut((y1 - y0) * w);
                let (d, dr) = d_rest.split_at_mut((y1 - y0) * w);
                c_rest = cr;
                d_rest = dr;
                let (tris, light) = (&tris, &light);
                s.spawn(move || fill_band(scene, &cam, tris, light, c, d, w, h, y0, y1, aspect));
            }
        });
        if let Some(s) = &self.post.ssao {
            crate::post::apply_ssao(&mut colour, &depth, w, h, cam.fov, cam.near, cam.far, s, threads);
        }
        if let Some(b) = &self.post.bloom {
            crate::post::apply_bloom(&mut colour, w, h, b);
        }
        if let Some(g) = gizmos {
            let vp = scene.camera.projection(aspect) * scene.camera.view();
            draw_gizmos(&mut colour, &depth, w, h, k, &vp, g);
        }
        // average down and write
        for y in 0..oh {
            for x in 0..ow {
                let mut acc = [0f32; 3];
                for sy in 0..k {
                    for sx in 0..k {
                        let p = colour[(y * k + sy) * w + x * k + sx];
                        for c in 0..3 {
                            acc[c] += p[c];
                        }
                    }
                }
                let n = (k * k) as f32;
                let to8 = |v: f32| ((v / n).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
                fb.set(x, y, Rgb(to8(acc[0]), to8(acc[1]), to8(acc[2])));
            }
        }
    }

    fn build(&mut self, scene: &Scene, w: usize, h: usize, aspect: f32) -> Vec<ScreenTri> {
        let cam = &scene.camera;
        let (view, proj) = (cam.view(), cam.projection(aspect));
        let vp = proj * view;
        let fwd = cam.forward();
        let half_v = (cam.fov * 0.5).tan();
        let half_h = half_v * aspect;
        let mut stats = Stats::default();
        let mut out = Vec::new();
        for (ni, node) in scene.nodes.iter().enumerate() {
            if !scene.is_visible(ni) || node.mesh >= scene.meshes.len() || node.material >= scene.materials.len() {
                continue;
            }
            let mesh = &scene.meshes[node.mesh];
            let model = scene.world_matrix(ni);
            // cull whole nodes by a bounding sphere against the view cone's sides, near and far
            let (lo, hi) = mesh.bounds();
            let centre = model.point((lo + hi) * 0.5);
            let s = node.scale.x.abs().max(node.scale.y.abs()).max(node.scale.z.abs());
            let radius = (hi - lo).len() * 0.5 * s.max(1e-6) * parent_scale(scene, ni);
            let rel = view.point(centre);
            let depth = -rel.z;
            if depth + radius < cam.near || depth - radius > cam.far || rel.x.abs() - radius * 1.5 > depth * half_h + radius || rel.y.abs() - radius * 1.5 > depth * half_v + radius {
                stats.nodes_culled += 1;
                continue;
            }
            let _ = fwd;
            stats.nodes_drawn += 1;
            let nm = model.normal_matrix();
            let mat = node.material;
            let double = scene.materials[mat].double_sided;
            // transform every vertex once
            let tv: Vec<Vert> = mesh.vertices.iter().map(|v| {
                let wp = model.point(v.pos);
                let c = vp.mul_vec4([wp.x, wp.y, wp.z, 1.0]);
                let tg = v3(v.tangent[0], v.tangent[1], v.tangent[2]);
                let tan = if tg.len2() > 1e-12 { model.dir(tg).norm() } else { Vec3::ZERO };
                Vert { c, wp, n: nm.dir(v.normal).norm(), uv: v.uv, col: v.color, tan, tw: v.tangent[3] }
            }).collect();
            for t in mesh.indices.chunks_exact(3) {
                stats.triangles_in += 1;
                let poly = [tv[t[0] as usize], tv[t[1] as usize], tv[t[2] as usize]];
                // trivially outside one side: skip
                if poly.iter().all(|v| v.c[0] > v.c[3]) || poly.iter().all(|v| v.c[0] < -v.c[3]) || poly.iter().all(|v| v.c[1] > v.c[3]) || poly.iter().all(|v| v.c[1] < -v.c[3]) {
                    continue;
                }
                let needs_clip = poly.iter().any(|v| v.c[2] < -v.c[3] || v.c[2] > v.c[3] || v.c[3] <= 1e-6);
                let polys: Vec<Vert> = if needs_clip {
                    stats.triangles_clipped += 1;
                    let a = clip(&poly, |v| v.c[2] + v.c[3] - 1e-6);
                    if a.len() < 3 {
                        continue;
                    }
                    clip(&a, |v| v.c[3] - v.c[2])
                } else {
                    poly.to_vec()
                };
                if polys.len() < 3 {
                    continue;
                }
                for i in 1..polys.len() - 1 {
                    if let Some(mut tri) = to_screen(&[polys[0], polys[i], polys[i + 1]], w, h, mat, double) {
                        tri.blend = scene.materials[mat].alpha < 0.999;
                        if tri.back && !double {
                            stats.triangles_backface += 1;
                            continue;
                        }
                        stats.triangles_drawn += 1;
                        out.push(tri);
                    }
                }
            }
        }
        self.stats = stats;
        out
    }
}

/// Draw gizmo lines into the (supersampled) colour buffer, hidden by nearer surfaces unless `xray`.
fn draw_gizmos(colour: &mut [[f32; 3]], depth: &[f32], w: usize, h: usize, k: usize, vp: &Mat4, g: &crate::gizmos::Gizmos) {
    for l in &g.lines {
        let (mut a, mut b) = (vp.mul_vec4([l.a.x, l.a.y, l.a.z, 1.0]), vp.mul_vec4([l.b.x, l.b.y, l.b.z, 1.0]));
        // clip against the near plane (z + w >= 0, w > 0)
        let (fa, fb) = (a[2] + a[3] - 1e-4, b[2] + b[3] - 1e-4);
        if fa < 0.0 && fb < 0.0 {
            continue;
        }
        let mix = |p: [f32; 4], q: [f32; 4], t: f32| [0, 1, 2, 3].map(|i| p[i] + (q[i] - p[i]) * t);
        if fa < 0.0 {
            a = mix(a, b, fa / (fa - fb));
        } else if fb < 0.0 {
            b = mix(a, b, fa / (fa - fb));
        }
        if a[3] <= 1e-6 || b[3] <= 1e-6 {
            continue;
        }
        let scr = |c: [f32; 4]| ((c[0] / c[3] * 0.5 + 0.5) * w as f32, (0.5 - c[1] / c[3] * 0.5) * h as f32, c[2] / c[3]);
        let (p, q) = (scr(a), scr(b));
        // clip to the screen (Liang-Barsky) so a line that runs far off screen costs nothing
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        let mut keep = true;
        for (pp, qq) in [(-dx, p.0), (dx, w as f32 - 1.0 - p.0), (-dy, p.1), (dy, h as f32 - 1.0 - p.1)] {
            if pp == 0.0 {
                if qq < 0.0 {
                    keep = false;
                }
            } else {
                let t = qq / pp;
                if pp < 0.0 {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
            }
        }
        if !keep || t0 > t1 {
            continue;
        }
        let steps = ((dx.abs().max(dy.abs()) * (t1 - t0)).ceil() as usize).max(1);
        let col = l.color.map(|c| c * c);
        // thickness: one final pixel
        let th = k.max(1);
        for s in 0..=steps {
            let t = t0 + (t1 - t0) * s as f32 / steps as f32;
            let (x, y, z) = (p.0 + dx * t, p.1 + dy * t, p.2 + (q.2 - p.2) * t);
            if !(-1.0..=1.0).contains(&z) {
                continue;
            }
            for oy in 0..th {
                for ox in 0..th {
                    let (ix, iy) = ((x - th as f32 * 0.5 + 0.5) as i64 + ox as i64, (y - th as f32 * 0.5 + 0.5) as i64 + oy as i64);
                    if ix < 0 || iy < 0 || ix >= w as i64 || iy >= h as i64 {
                        continue;
                    }
                    let i = iy as usize * w + ix as usize;
                    if g.xray || z <= depth[i] + 5e-4 {
                        colour[i] = col;
                    }
                }
            }
        }
    }
}

fn parent_scale(scene: &Scene, mut i: usize) -> f32 {
    let mut k = 1.0;
    let mut guard = 0;
    while let Some(p) = scene.nodes[i].parent {
        if p == i || p >= scene.nodes.len() || guard > 32 {
            break;
        }
        let s = scene.nodes[p].scale;
        k *= s.x.abs().max(s.y.abs()).max(s.z.abs());
        i = p;
        guard += 1;
    }
    k
}

fn to_screen(v: &[Vert; 3], w: usize, h: usize, mat: usize, _double: bool) -> Option<ScreenTri> {
    let mut x = [0.0; 3];
    let mut y = [0.0; 3];
    let mut z = [0.0; 3];
    let mut iw = [0.0; 3];
    for i in 0..3 {
        let iwv = 1.0 / v[i].c[3];
        x[i] = (v[i].c[0] * iwv * 0.5 + 0.5) * w as f32;
        y[i] = (0.5 - v[i].c[1] * iwv * 0.5) * h as f32;
        z[i] = v[i].c[2] * iwv;
        iw[i] = iwv;
    }
    // y points down, so a counter-clockwise (front) triangle has a negative area here
    let area = (x[1] - x[0]) * (y[2] - y[0]) - (x[2] - x[0]) * (y[1] - y[0]);
    if !area.is_finite() || area.abs() < 1e-9 {
        return None;
    }
    let back = area > 0.0;
    let min_x = x[0].min(x[1]).min(x[2]).floor().max(0.0) as i32;
    let max_x = x[0].max(x[1]).max(x[2]).ceil().min(w as f32 - 1.0) as i32;
    let min_y = y[0].min(y[1]).min(y[2]).floor().max(0.0) as i32;
    let max_y = y[0].max(y[1]).max(y[2]).ceil().min(h as f32 - 1.0) as i32;
    if min_x > max_x || min_y > max_y {
        return None;
    }
    Some(ScreenTri {
        x,
        y,
        z,
        iw,
        wp: [v[0].wp, v[1].wp, v[2].wp],
        n: [v[0].n, v[1].n, v[2].n],
        uv: [v[0].uv, v[1].uv, v[2].uv],
        col: [v[0].col, v[1].col, v[2].col],
        tan: [v[0].tan, v[1].tan, v[2].tan],
        tw: v[0].tw,
        mat,
        blend: false,
        depth_key: (z[0] + z[1] + z[2]) / 3.0,
        bb: (min_x, min_y, max_x, max_y),
        inv_area: 1.0 / area,
        back,
        grad: {
            let ia = 1.0 / area;
            [[(y[1] - y[2]) * ia, (y[2] - y[0]) * ia], [(x[2] - x[1]) * ia, (x[0] - x[2]) * ia]]
        },
    })
}

#[allow(clippy::too_many_arguments)]
fn fill_band(scene: &Scene, cam: &Camera, tris: &[ScreenTri], light: &Lighting, colour: &mut [[f32; 3]], depth: &mut [f32], w: usize, h: usize, y0: usize, y1: usize, aspect: f32) {
    // sky
    for y in y0..y1 {
        for x in 0..w {
            let dir = cam.ray((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32, aspect);
            colour[(y - y0) * w + x] = sky_colour(&light.sky, dir);
        }
    }
    for t in tris {
        let (bx0, by0, bx1, by1) = t.bb;
        let (ya, yb) = (by0.max(y0 as i32), by1.min(y1 as i32 - 1));
        if ya > yb {
            continue;
        }
        let mat = &scene.materials[t.mat];
        for y in ya..=yb {
            for x in bx0..=bx1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                // barycentric weights from the edge functions
                let w0 = ((t.x[1] - px) * (t.y[2] - py) - (t.x[2] - px) * (t.y[1] - py)) * t.inv_area;
                let w1 = ((t.x[2] - px) * (t.y[0] - py) - (t.x[0] - px) * (t.y[2] - py)) * t.inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * t.z[0] + w1 * t.z[1] + w2 * t.z[2];
                let i = (y as usize - y0) * w + x as usize;
                if z >= depth[i] || z > 1.0 || z < -1.0 {
                    continue;
                }
                // perspective-correct: interpolate attribute/w and divide by interpolated 1/w
                let (a0, a1, a2) = (w0 * t.iw[0], w1 * t.iw[1], w2 * t.iw[2]);
                let inv = 1.0 / (a0 + a1 + a2);
                let (b0, b1, b2) = (a0 * inv, a1 * inv, a2 * inv);
                let uv = [b0 * t.uv[0][0] + b1 * t.uv[1][0] + b2 * t.uv[2][0], b0 * t.uv[0][1] + b1 * t.uv[1][1] + b2 * t.uv[2][1]];
                let mut base = [mat.color[0] * (b0 * t.col[0][0] + b1 * t.col[1][0] + b2 * t.col[2][0]), mat.color[1] * (b0 * t.col[0][1] + b1 * t.col[1][1] + b2 * t.col[2][1]), mat.color[2] * (b0 * t.col[0][2] + b1 * t.col[1][2] + b2 * t.col[2][2])];
                let mut tex_alpha = 1.0f32;
                // how many texels one pixel covers, from how u/w, v/w and 1/w change across the screen
                let mut d_n = [[0.0f32; 3]; 2]; // [axis][u, v, 1]
                if mat.texture.is_some() || mat.normal_map.is_some() {
                    for ax in 0..2 {
                        let (g0, g1) = (t.grad[ax][0], t.grad[ax][1]);
                        let g = [g0, g1, -g0 - g1];
                        for k in 0..3 {
                            let a = g[k] * t.iw[k];
                            d_n[ax][0] += a * t.uv[k][0];
                            d_n[ax][1] += a * t.uv[k][1];
                            d_n[ax][2] += a;
                        }
                    }
                }
                let footprint = |tw: usize, th: usize| -> f32 {
                    let mut rho = 0.0f32;
                    for dn in &d_n {
                        let du = (dn[0] - uv[0] * dn[2]) * inv * tw as f32;
                        let dv = (dn[1] - uv[1] * dn[2]) * inv * th as f32;
                        rho = rho.max((du * du + dv * dv).sqrt());
                    }
                    rho
                };
                if let Some(tex) = &mat.texture {
                    let s = tex.sample_footprint(uv[0], uv[1], footprint(tex.w, tex.h));
                    if s[3] < mat.alpha_cut {
                        continue;
                    }
                    tex_alpha = s[3];
                    // textures are stored as sRGB-ish bytes: lighting is done in linear
                    for c in 0..3 {
                        base[c] *= s[c] * s[c];
                    }
                } else {
                    for c in &mut base {
                        *c = *c * *c;
                    }
                }
                if !t.blend {
                    depth[i] = z;
                }
                let wp = t.wp[0] * b0 + t.wp[1] * b1 + t.wp[2] * b2;
                let mut n = (t.n[0] * b0 + t.n[1] * b1 + t.n[2] * b2).norm();
                if let (Some(nmap), false) = (&mat.normal_map, mat.unlit) {
                    // bend the surface direction by the normal map, in the frame of tangent, bitangent and normal
                    let tg = t.tan[0] * b0 + t.tan[1] * b1 + t.tan[2] * b2;
                    let tg = tg - n * n.dot(tg);
                    if tg.len2() > 1e-10 {
                        let tg = tg.norm();
                        let bt = n.cross(tg) * t.tw;
                        let s = nmap.sample_footprint(uv[0], uv[1], footprint(nmap.w, nmap.h));
                        let (x, y, z) = ((s[0] * 2.0 - 1.0) * mat.normal_scale, (s[1] * 2.0 - 1.0) * mat.normal_scale, (s[2] * 2.0 - 1.0).max(0.05));
                        n = (tg * x + bt * y + n * z).norm();
                    }
                }
                if t.back {
                    n = -n;
                }
                let mut out = if mat.unlit { base } else { shade(&base, wp, n, mat, light) };
                for c in 0..3 {
                    out[c] += mat.emissive[c];
                }
                if let Some(f) = light.fog {
                    let d = (wp - light.cam).len();
                    let k = ((d - f.start) / (f.end - f.start).max(1e-4)).clamp(0.0, 1.0);
                    let fc = f.color.map(|c| c * c);
                    for c in 0..3 {
                        out[c] += (fc[c] - out[c]) * k;
                    }
                }
                if t.blend {
                    let mut a = mat.alpha * tex_alpha;
                    if mat.fresnel {
                        let view = (light.cam - wp).norm();
                        let f = (1.0 - n.dot(view).abs()).clamp(0.0, 1.0).powi(3);
                        a += (1.0 - a) * f;
                    }
                    let a = a.clamp(0.0, 1.0);
                    for c in 0..3 {
                        colour[i][c] += (out[c] - colour[i][c]) * a;
                    }
                } else {
                    colour[i] = out;
                }
            }
        }
    }
}

fn shade(base: &[f32; 3], wp: Vec3, n: Vec3, mat: &Material, l: &Lighting) -> [f32; 3] {
    let mut diff = l.ambient.map(|a| a * a);
    let mut spec = 0.0f32;
    let view = (l.cam - wp).norm();
    for (li, light) in l.lights.iter().enumerate() {
        let (dir_to, col, atten) = match *light {
            Light::Directional { dir, color } => (-dir.norm(), color, 1.0),
            Light::Point { pos, color, range } => {
                let d = pos - wp;
                let dist = d.len();
                let a = (1.0 - (dist / range.max(1e-4)).powi(2)).clamp(0.0, 1.0);
                (d / dist.max(1e-6), color, a * a)
            }
        };
        let mut lam = n.dot(dir_to).max(0.0) * atten;
        if lam <= 0.0 {
            continue;
        }
        let mut atten = atten;
        if let Some(sh) = l.shadows {
            let vis = sh.visibility(li, wp, n);
            if vis <= 0.0 {
                continue;
            }
            lam *= vis;
            atten *= vis;
        }
        for c in 0..3 {
            diff[c] += col[c] * col[c] * lam;
        }
        if mat.shininess > 0.0 {
            let hv = (dir_to + view).norm();
            spec += n.dot(hv).max(0.0).powf(mat.shininess) * mat.specular * atten * (col[0] + col[1] + col[2]) / 3.0;
        }
    }
    [base[0] * diff[0] + spec, base[1] * diff[1] + spec, base[2] * diff[2] + spec]
}

fn sky_colour(s: &Sky, dir: Vec3) -> [f32; 3] {
    let t = dir.y;
    let c = if t >= 0.0 {
        let k = t.powf(0.6).min(1.0);
        [0, 1, 2].map(|i| s.horizon[i] + (s.zenith[i] - s.horizon[i]) * k)
    } else {
        let k = (-t * 4.0).min(1.0);
        [0, 1, 2].map(|i| s.horizon[i] + (s.ground[i] - s.horizon[i]) * k)
    };
    let mut c = c.map(|v| v * v);
    if s.sun.len2() > 0.0 {
        let g = dir.dot(s.sun.norm()).max(0.0);
        let glow = g.powf(64.0) * 0.8 + g.powf(900.0) * 3.0;
        for v in &mut c {
            *v += glow;
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::texture::Texture;

    fn scene_with(mesh: Mesh, mat: Material) -> Scene {
        let mut s = Scene::default();
        let m = s.add_mesh(mesh);
        let a = s.add_material(mat);
        s.add_node(Node::new("n", m, a));
        s.ambient = [1.0; 3];
        s.camera.pos = v3(0.0, 0.0, 5.0);
        s
    }

    fn render(s: &Scene, w: usize, h: usize, threads: usize) -> (Framebuffer, Stats) {
        let mut fb = Framebuffer::new(w, h);
        let mut r = Renderer { threads, ..Default::default() };
        r.render(s, &mut fb);
        (fb, r.stats)
    }

    fn red_dominant(c: Rgb) -> bool {
        c.0 > 150 && c.1 < 80 && c.2 < 80
    }

    #[test]
    fn a_triangle_in_front_of_the_camera_is_drawn_and_one_behind_is_not() {
        let tri = Mesh { vertices: vec![crate::Vertex::new(v3(-1.0, -1.0, 0.0), Vec3::Z, [0.0, 0.0]), crate::Vertex::new(v3(1.0, -1.0, 0.0), Vec3::Z, [1.0, 0.0]), crate::Vertex::new(v3(0.0, 1.0, 0.0), Vec3::Z, [0.5, 1.0])], indices: vec![0, 1, 2] };
        let mut mat = Material::color(1.0, 0.0, 0.0);
        mat.unlit = true;
        let mut s = scene_with(tri, mat);
        let (fb, st) = render(&s, 64, 48, 1);
        assert!(red_dominant(fb.get(32, 30)), "centre bottom of the triangle: {:?}", fb.get(32, 30));
        assert_eq!(st.triangles_drawn, 1);
        s.camera.pos = v3(0.0, 0.0, -5.0);
        s.camera.yaw = 0.0; // now looking away from it
        let (fb, st) = render(&s, 64, 48, 1);
        assert!(!red_dominant(fb.get(32, 30)));
        assert_eq!(st.triangles_drawn, 0);
    }

    #[test]
    fn faces_pointing_away_are_culled_unless_the_material_is_double_sided() {
        let tri = |flip: bool| {
            let v = |x, y| crate::Vertex::new(v3(x, y, 0.0), Vec3::Z, [0.0, 0.0]);
            Mesh { vertices: vec![v(-1.0, -1.0), v(1.0, -1.0), v(0.0, 1.0)], indices: if flip { vec![0, 2, 1] } else { vec![0, 1, 2] } }
        };
        let mut mat = Material::color(1.0, 0.0, 0.0);
        mat.unlit = true;
        let s = scene_with(tri(true), mat.clone());
        let (fb, st) = render(&s, 64, 48, 1);
        assert!(!red_dominant(fb.get(32, 30)) && st.triangles_backface == 1);
        mat.double_sided = true;
        let s = scene_with(tri(true), mat);
        let (fb, _) = render(&s, 64, 48, 1);
        assert!(red_dominant(fb.get(32, 30)), "double sided shows its back");
    }

    #[test]
    fn nearer_surfaces_cover_farther_ones_whatever_the_draw_order() {
        let mut quad = Mesh::plane(2.0, 2.0, 1, 1).transformed(&Mat4::from_quat(Quat::axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2)));
        quad = quad.transformed(&Mat4::scaling(v3(1.0, 1.0, 1.0)));
        for order in [[0usize, 1], [1, 0]] {
            let mut s = Scene::default();
            let m = s.add_mesh(quad.clone());
            let red = s.add_material(Material { unlit: true, ..Material::color(1.0, 0.0, 0.0) });
            let blue = s.add_material(Material { unlit: true, ..Material::color(0.0, 0.0, 1.0) });
            let mats = [red, blue];
            let zs = [0.0, -3.0]; // red is near, blue is far
            for o in order {
                s.add_node(Node::new("q", m, mats[o]).at(v3(0.0, 0.0, zs[o])));
            }
            s.camera.pos = v3(0.0, 0.0, 4.0);
            let (fb, _) = render(&s, 40, 40, 2);
            assert!(red_dominant(fb.get(20, 20)), "order {order:?}: {:?}", fb.get(20, 20));
        }
    }

    #[test]
    fn a_floor_running_through_the_near_plane_is_clipped_not_dropped() {
        let mut s = scene_with(Mesh::plane(40.0, 40.0, 1, 1), Material { unlit: true, ..Material::color(0.0, 1.0, 0.0) });
        s.camera.pos = v3(0.0, 1.0, 0.0); // standing in the middle of a big floor: every vertex is far but the floor crosses the near plane
        s.camera.pitch = -0.4;
        let (fb, st) = render(&s, 64, 48, 1);
        assert!(st.triangles_clipped >= 1, "{st:?}");
        let lower = fb.get(32, 40);
        assert!(lower.1 > 150 && lower.0 < 60, "the floor fills the lower screen: {lower:?}");
        let upper = fb.get(32, 2);
        assert!(!(upper.1 > 200 && upper.0 < 60), "sky above: {upper:?}");
    }

    #[test]
    fn textures_are_perspective_correct() {
        // a long floor strip with a black/white checker per world metre: along the middle column the rows of
        // texels must get thinner towards the horizon (affine mapping would keep them equal)
        let tex = Texture::checker(2, 4, [255, 255, 255], [0, 0, 0]);
        let mut mat = Material::textured(tex);
        mat.unlit = true;
        let mesh = Mesh::plane(2.0, 60.0, 1, 1).uv_scaled(1.0, 30.0);
        let mut s = scene_with(mesh, mat);
        s.camera.pos = v3(0.0, 1.0, 30.0);
        s.camera.pitch = -0.05;
        let (fb, _) = render(&s, 80, 120, 1);
        let mut runs: Vec<usize> = vec![];
        let (mut last, mut len) = (fb.get(40, 119).0 > 128, 0usize);
        for y in (60..120).rev() {
            let bright = fb.get(40, y).0 > 128;
            if bright == last {
                len += 1;
            } else {
                runs.push(len);
                last = bright;
                len = 1;
            }
        }
        assert!(runs.len() >= 4, "runs {runs:?}");
        assert!(runs[0] > runs[runs.len() - 1] * 2 || runs[0] >= runs[2], "stripes shrink with distance: {runs:?}");
    }

    #[test]
    fn lights_shade_by_angle_and_distance_and_ambient_lifts_the_dark_side() {
        let mut s = scene_with(Mesh::plane(2.0, 2.0, 1, 1), Material::color(1.0, 1.0, 1.0));
        s.camera.pos = v3(0.0, 3.0, 0.0);
        s.camera.pitch = -std::f32::consts::FRAC_PI_2;
        s.ambient = [0.0; 3];
        s.lights.push(Light::Directional { dir: v3(0.0, -1.0, 0.0), color: [1.0; 3] });
        let (lit, _) = render(&s, 32, 32, 1);
        s.lights[0] = Light::Directional { dir: v3(0.0, 1.0, 0.0), color: [1.0; 3] };
        let (dark, _) = render(&s, 32, 32, 1);
        assert!(lit.get(16, 16).0 > 200 && dark.get(16, 16).0 < 10, "{:?} {:?}", lit.get(16, 16), dark.get(16, 16));
        s.ambient = [0.5; 3];
        let (amb, _) = render(&s, 32, 32, 1);
        assert!(amb.get(16, 16).0 > 60);
        s.ambient = [0.0; 3];
        s.lights[0] = Light::Point { pos: v3(0.0, 1.0, 0.0), color: [1.0; 3], range: 4.0 };
        let (near, _) = render(&s, 32, 32, 1);
        s.lights[0] = Light::Point { pos: v3(0.0, 3.5, 0.0), color: [1.0; 3], range: 4.0 };
        let (far, _) = render(&s, 32, 32, 1);
        assert!(near.get(16, 16).0 > far.get(16, 16).0 + 20, "{:?} {:?}", near.get(16, 16), far.get(16, 16));
    }

    #[test]
    fn fog_hides_the_far_and_alpha_cut_makes_holes() {
        let mut s = scene_with(Mesh::plane(40.0, 40.0, 1, 1), Material { unlit: true, ..Material::color(1.0, 0.0, 0.0) });
        s.camera.pos = v3(0.0, 1.0, 20.0);
        s.camera.pitch = -0.3;
        s.fog = Some(Fog { color: [0.0, 0.0, 1.0], start: 1.0, end: 8.0 });
        let (fb, _) = render(&s, 64, 48, 1);
        let (near, far) = (fb.get(32, 47), fb.get(32, 32));
        assert!(near.0 > far.0, "near is redder than far: {near:?} {far:?}");
        let mut art = cstlo::art::SpriteArt::new("t", 2, 2);
        art.frames[0].px = vec![Some(5), None, None, Some(5)];
        let tex = Texture::from_art(&art, 0);
        let mut m = Material::textured(tex);
        m.unlit = true;
        m.double_sided = true;
        let mut s = scene_with(Mesh::plane(2.0, 2.0, 1, 1), m);
        s.camera.pos = v3(0.0, 3.0, 0.0);
        s.camera.pitch = -std::f32::consts::FRAC_PI_2;
        s.sky = Sky { zenith: [0.0; 3], horizon: [0.0; 3], ground: [0.0; 3], sun: Vec3::ZERO };
        let (fb, _) = render(&s, 40, 40, 1);
        // the plane spans about the middle: top-left texel is filled, top-right is a hole showing the black sky
        let (tl, tr) = (fb.get(16, 14), fb.get(24, 14));
        assert!(tl.0 as u32 + tl.1 as u32 + tl.2 as u32 > 60 && tr.0 == 0 && tr.1 == 0 && tr.2 == 0, "{tl:?} {tr:?}");
    }

    #[test]
    fn threads_and_supersampling_do_not_change_the_picture_much() {
        let mut s = crate::demo::hall();
        s.camera.pos = v3(0.0, 1.7, 8.0);
        let (a, _) = render(&s, 96, 54, 1);
        let (b, _) = render(&s, 96, 54, 4);
        assert!(a.pixels() == b.pixels(), "bands are independent, so the picture must be identical");
        let mut fb = Framebuffer::new(96, 54);
        let mut r = Renderer { threads: 2, supersample: 2, ..Default::default() };
        r.render(&s, &mut fb);
        let mut err = 0u64;
        for (p, q) in a.pixels().iter().zip(fb.pixels()) {
            err += (p.0 as i32 - q.0 as i32).unsigned_abs() as u64 + (p.1 as i32 - q.1 as i32).unsigned_abs() as u64 + (p.2 as i32 - q.2 as i32).unsigned_abs() as u64;
        }
        assert!((err as f64 / (96.0 * 54.0 * 3.0)) < 12.0, "mean error {}", err as f64 / (96.0 * 54.0 * 3.0));
    }

    fn layered(order: &[usize]) -> Framebuffer {
        // z = 0 solid blue wall, z = 1 half-see-through red pane, z = 2 half-see-through green pane (nearest)
        let quad = Mesh::plane(4.0, 4.0, 1, 1).transformed(&Mat4::from_quat(Quat::axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2)));
        let mut s = Scene::default();
        let m = s.add_mesh(quad);
        let blue = s.add_material(Material { unlit: true, double_sided: true, ..Material::color(0.0, 0.0, 1.0) });
        let red = s.add_material(Material { unlit: true, double_sided: true, alpha: 0.5, ..Material::color(1.0, 0.0, 0.0) });
        let green = s.add_material(Material { unlit: true, double_sided: true, alpha: 0.5, ..Material::color(0.0, 1.0, 0.0) });
        let parts = [(blue, 0.0), (red, 1.0), (green, 2.0)];
        for &i in order {
            s.add_node(Node::new("q", m, parts[i].0).at(v3(0.0, 0.0, parts[i].1)));
        }
        s.camera.pos = v3(0.0, 0.0, 5.0);
        render(&s, 32, 32, 1).0
    }

    #[test]
    fn see_through_surfaces_blend_with_what_is_behind_them_in_any_draw_order() {
        let a = layered(&[0, 1, 2]);
        let b = layered(&[2, 1, 0]);
        let c = layered(&[1, 2, 0]);
        assert!(a.pixels() == b.pixels() && a.pixels() == c.pixels(), "far-to-near sorting makes the order of nodes irrelevant");
        let p = a.get(16, 16);
        // blue wall, then red at 50%, then green at 50% on top: green and red both show, blue is dimmer
        assert!(p.1 > p.0 && p.0 > 20 && p.2 > 20, "all three layers contribute: {p:?}");
        // alpha 0.5 of pure colours in a gamma-encoded output is not 127: just check it is a real mix
        assert!(p.1 < 250 && p.2 < 250);
    }

    #[test]
    fn solids_in_front_of_glass_stay_solid_and_glass_does_not_hide_solids_behind() {
        let quad = Mesh::plane(2.0, 2.0, 1, 1).transformed(&Mat4::from_quat(Quat::axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2)));
        let mut s = Scene::default();
        let m = s.add_mesh(quad);
        let glass = s.add_material(Material { unlit: true, double_sided: true, alpha: 0.3, ..Material::color(0.0, 1.0, 0.0) });
        let red = s.add_material(Material { unlit: true, double_sided: true, ..Material::color(1.0, 0.0, 0.0) });
        s.add_node(Node::new("glass", m, glass).at(v3(0.0, 0.0, 0.0)));
        s.add_node(Node::new("red behind", m, red).at(v3(-1.5, 0.0, -2.0)).scaled(v3(1.0, 1.0, 1.0)));
        s.add_node(Node::new("red in front", m, red).at(v3(1.5, 0.0, 2.0)));
        s.camera.pos = v3(0.0, 0.0, 6.0);
        let fb = render(&s, 48, 24, 1).0;
        // right half: a solid red pane in front of the glass is plain red
        assert!(red_dominant(fb.get(33, 12)), "{:?}", fb.get(33, 12));
        // a pane behind the glass is still visible, tinted green by the glass over it
        let behind = fb.get(14, 12);
        assert!(behind.0 > 100 && behind.1 > 20, "red seen through green glass: {behind:?}");
    }

    #[test]
    fn glancing_water_is_more_opaque_than_looking_straight_down() {
        let mut s = Scene::default();
        let floor = s.add_mesh(Mesh::plane(200.0, 200.0, 1, 1));
        let sand = s.add_material(Material { unlit: true, ..Material::color(1.0, 0.0, 0.0) });
        s.add_node(Node::new("bed", floor, sand).at(v3(0.0, -2.0, 0.0)));
        s.add_water(0.0, 200.0, [0.0, 0.0, 1.0], 0.4);
        s.ambient = [1.0; 3];
        s.camera.pos = v3(0.0, 1.0, 0.0);
        s.camera.pitch = -1.45; // nearly straight down
        let down = render(&s, 40, 40, 1).0.get(20, 20);
        s.camera.pitch = -0.05; // along the surface
        let along = render(&s, 40, 40, 1).0.get(20, 24);
        assert!(down.0 > down.2, "straight down you see the red bed through the water: {down:?}");
        assert!(along.2 > along.0, "along the surface it reflects: {along:?}");
    }

    #[test]
    fn under_water_the_view_turns_murky_and_blue() {
        let mut s = Scene::default();
        let floor = s.add_mesh(Mesh::plane(200.0, 200.0, 1, 1));
        let sand = s.add_material(Material { unlit: true, ..Material::color(1.0, 0.8, 0.2) });
        s.add_node(Node::new("bed", floor, sand).at(v3(0.0, -30.0, 0.0)));
        s.add_water(0.0, 200.0, [0.0, 0.3, 0.5], 0.5);
        s.camera.pos = v3(0.0, 1.0, 0.0);
        s.camera.pitch = -0.4;
        let above = render(&s, 32, 32, 1).0.get(16, 28);
        s.camera.pos = v3(0.0, -1.0, 0.0);
        let below = render(&s, 32, 32, 1).0.get(16, 28);
        assert!(above.0 > above.2, "the sandy bed is yellow-ish from above: {above:?}");
        assert!(below.2 > below.0 && below.1 > below.0, "from below it is teal: {below:?}");
    }

    #[test]
    fn the_camera_is_under_water_when_a_wave_rises_over_it() {
        let mut s = Scene::default();
        let floor = s.add_mesh(Mesh::plane(200.0, 200.0, 1, 1));
        let sand = s.add_material(Material { unlit: true, ..Material::color(1.0, 0.8, 0.2) });
        s.add_node(Node::new("bed", floor, sand).at(v3(0.0, -30.0, 0.0)));
        // a standing wave (speed 0): at x = 2.5 the surface is 1 m above its level, at x = 7.5 it is 1 m below
        let waves = crate::water::Waves { waves: vec![crate::water::Wave { dir: [1.0, 0.0], length: 10.0, amplitude: 1.0, speed: 0.0 }] };
        s.add_water_waves(0.0, 200.0, [0.0, 0.3, 0.5], 0.5, waves, 4);
        s.camera.pitch = -0.4;
        s.camera.pos = v3(2.5, 0.5, 0.0); // above the resting level but below the crest
        let in_crest = render(&s, 32, 32, 1).0.get(16, 28);
        s.camera.pos = v3(7.5, 0.5, 0.0); // above the trough
        let in_trough = render(&s, 32, 32, 1).0.get(16, 28);
        assert!(in_crest.2 > in_crest.0 && in_crest.1 > in_crest.0, "murky teal under the crest: {in_crest:?}");
        assert!(in_trough.0 > in_trough.2, "the yellow bed above the trough: {in_trough:?}");
    }

    #[test]
    fn gizmo_lines_are_drawn_and_hidden_behind_solids_unless_xray() {
        use crate::gizmos::Gizmos;
        let mut s = scene_with(Mesh::sprite_quad(4.0, 4.0).transformed(&Mat4::translation(v3(0.0, -2.0, -5.0))), Material { unlit: true, ..Material::color(0.0, 0.0, 0.0) });
        s.sky = Sky { zenith: [0.0; 3], horizon: [0.0; 3], ground: [0.0; 3], sun: Vec3::ZERO };
        let mut g = Gizmos::new();
        // a white line across the middle: in front of the wall on the left, a second one behind it on the right
        g.line(v3(-6.0, 0.0, -2.0), v3(-0.5, 0.0, -2.0), [1.0; 3]);
        g.line(v3(0.5, 0.0, -8.0), v3(6.0, 0.0, -8.0), [1.0; 3]);
        let mut fb = Framebuffer::new(64, 64);
        Renderer { threads: 1, ..Default::default() }.render_with_gizmos(&s, &mut fb, &g);
        let bright = |fb: &Framebuffer, x0: usize, x1: usize| (x0..x1).any(|x| (30..34).any(|y| fb.get(x, y).0 > 200));
        assert!(bright(&fb, 2, 28), "the near line shows");
        // the far line is behind the wall where the wall covers it (it spans |x| < 2, 10 m away)
        let wall_cover = (34..40).any(|x| (30..34).any(|y| fb.get(x, y).0 > 200));
        assert!(!wall_cover, "hidden where the wall is in front");
        g.xray = true;
        let mut fb2 = Framebuffer::new(64, 64);
        Renderer { threads: 1, ..Default::default() }.render_with_gizmos(&s, &mut fb2, &g);
        assert!((34..40).any(|x| (30..34).any(|y| fb2.get(x, y).0 > 200)), "x-ray shows it through the wall");
        // a line wholly behind the camera, and one that runs far off screen, cause no trouble
        let mut g = Gizmos::new();
        g.line(v3(0.0, 0.0, 10.0), v3(1.0, 0.0, 20.0), [1.0; 3]);
        g.line(v3(-1.0e6, 0.0, -10.0), v3(1.0e6, 0.0, -10.0), [1.0; 3]);
        g.line(v3(0.0, 0.0, 5.0), v3(0.0, 0.0, -5.0), [1.0; 3]); // crosses the camera's near plane
        Renderer { threads: 1, ..Default::default() }.render_with_gizmos(&s, &mut fb, &g);
    }

    /// A lit wall (sprite quad facing +Z) with a 1x1 normal map of the given surface direction, seen head on.
    fn lit_wall(normal: [f32; 3], light_from: Vec3, scale: f32) -> u8 {
        let enc = |v: f32| ((v * 0.5 + 0.5) * 255.0 + 0.5) as u8;
        let map = Texture::new(1, 1, vec![enc(normal[0]), enc(normal[1]), enc(normal[2]), 255]);
        let mut quad = Mesh::sprite_quad(4.0, 4.0).transformed(&Mat4::translation(v3(0.0, -2.0, 0.0)));
        quad.compute_tangents();
        let mut s = scene_with(quad, Material::color(1.0, 1.0, 1.0).with_normal_map(map, scale));
        s.ambient = [0.0; 3];
        s.lights.push(Light::Directional { dir: -light_from.norm(), color: [1.0; 3] });
        s.camera.pos = v3(0.0, 0.0, 5.0);
        render(&s, 16, 16, 1).0.get(8, 8).0
    }

    #[test]
    fn a_normal_map_tilts_the_lighting_the_way_it_says() {
        let from_right = v3(1.0, 0.0, 1.0);
        let flat = lit_wall([0.0, 0.0, 1.0], from_right, 1.0);
        let tilt_right = lit_wall([0.5, 0.0, 0.866], from_right, 1.0);
        let tilt_left = lit_wall([-0.5, 0.0, 0.866], from_right, 1.0);
        assert!(tilt_right > flat + 15 && flat > tilt_left + 15, "right {tilt_right}, flat {flat}, left {tilt_left}");
        // the map's green channel is up: leaning up catches a light from above
        let from_above = v3(0.0, 1.0, 1.0);
        let flat = lit_wall([0.0, 0.0, 1.0], from_above, 1.0);
        let up = lit_wall([0.0, 0.5, 0.866], from_above, 1.0);
        let down = lit_wall([0.0, -0.5, 0.866], from_above, 1.0);
        assert!(up > flat + 15 && flat > down + 15, "up {up}, flat {flat}, down {down}");
        // strength 0 flattens it again, and a straight-up map changes nothing
        let flat_right = lit_wall([0.0, 0.0, 1.0], from_right, 1.0);
        let off = lit_wall([0.5, 0.0, 0.866], from_right, 0.0);
        assert!((off as i32 - flat_right as i32).abs() <= 2, "scale 0 is flat: {off} vs {flat_right}");
    }

    #[test]
    fn normal_maps_follow_a_turned_and_mirrored_wall() {
        // the same map on a wall turned to face right must still light up when the light comes from the map's right
        let enc = |v: f32| ((v * 0.5 + 0.5) * 255.0 + 0.5) as u8;
        let map = || Texture::new(1, 1, vec![enc(0.5), 128, enc(0.866), 255]);
        let bright = |rot: f32, mirror: bool| {
            let mut quad = Mesh::sprite_quad(4.0, 4.0).transformed(&Mat4::translation(v3(0.0, -2.0, 0.0)));
            quad.compute_tangents();
            if mirror {
                quad = quad.transformed(&Mat4::scaling(v3(-1.0, 1.0, 1.0)));
            }
            let mut s = scene_with(quad, Material::color(1.0, 1.0, 1.0).with_normal_map(map(), 1.0));
            s.nodes[0].rot = Quat::axis_angle(Vec3::Y, rot);
            s.ambient = [0.0; 3];
            // the light comes from the wall's own right (+x of the wall) and front
            let right = Quat::axis_angle(Vec3::Y, rot).rotate(Vec3::X) * if mirror { -1.0 } else { 1.0 };
            let front = Quat::axis_angle(Vec3::Y, rot).rotate(Vec3::Z);
            s.lights.push(Light::Directional { dir: -(right + front).norm(), color: [1.0; 3] });
            s.camera.pos = front * 5.0;
            s.camera.look_at(Vec3::ZERO);
            render(&s, 16, 16, 1).0.get(8, 8).0
        };
        let a = bright(0.0, false);
        let b = bright(1.0, false);
        let c = bright(0.0, true);
        assert!(a > 150 && (a as i32 - b as i32).abs() < 12 && (a as i32 - c as i32).abs() < 12, "{a} {b} {c}");
    }

    #[test]
    fn offscreen_nodes_are_culled() {
        let mut s = scene_with(Mesh::cube(1.0), Material::default());
        let m = 0;
        s.add_node(Node::new("far", m, 0).at(v3(500.0, 0.0, 0.0)));
        s.add_node(Node::new("behind", m, 0).at(v3(0.0, 0.0, 50.0)));
        let (_, st) = render(&s, 32, 32, 1);
        assert_eq!((st.nodes_drawn, st.nodes_culled), (1, 2), "{st:?}");
    }
}
