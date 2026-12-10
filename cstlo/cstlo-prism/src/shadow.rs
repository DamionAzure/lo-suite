//! Shadows: a depth map of the scene as each light sees it, looked up when a pixel is lit.
//!
//! * **Directional lights** (the sun) get one orthographic map fitted to the part of the view nearer than
//!   `ShadowSettings::distance`, snapped to whole texels so edges do not crawl when the camera moves.
//! * **Point lights** (torches) get a cube map of six 90-degree views; only the `point_lights` nearest to the camera
//!   cast shadows, since each costs six extra passes over the scene.
//!
//! Edges are softened by averaging a 3x3 block of comparisons, and surfaces are nudged along their normal before the
//! lookup so flat floors do not shadow themselves. Things that do not cast shadows: see-through and unlit/emissive
//! materials (a torch's flame must not hide its own light), billboard sprites, and nodes with `casts_shadow` off.

use crate::math::*;
use crate::scene::*;

#[derive(Clone, Copy, Debug)]
pub struct ShadowSettings {
    pub enabled: bool,
    /// Side of the sun's shadow map in texels.
    pub sun_size: usize,
    /// How far from the camera the sun's shadow reaches, in metres (the map is fitted to this much of the view).
    pub distance: f32,
    /// How many point lights, nearest to the camera first, cast shadows.
    pub point_lights: usize,
    /// Side of each face of a point light's cube map in texels.
    pub point_size: usize,
}

impl Default for ShadowSettings {
    fn default() -> Self {
        ShadowSettings { enabled: false, sun_size: 1024, distance: 60.0, point_lights: 2, point_size: 256 }
    }
}

impl ShadowSettings {
    pub fn on() -> ShadowSettings {
        ShadowSettings { enabled: true, ..Default::default() }
    }
}

pub(crate) struct Sun {
    right: Vec3,
    up: Vec3,
    dir: Vec3,
    u0: f32,
    v0: f32,
    texel: f32,
    n: usize,
    depth: Vec<f32>,
}

pub(crate) struct Cube {
    pos: Vec3,
    n: usize,
    faces: Vec<Vec<f32>>,
}

pub(crate) enum Source {
    Sun(Sun),
    Cube(Cube),
}

/// One optional shadow map per light of the scene, in the same order as `Scene::lights`.
pub(crate) struct Shadows {
    pub sources: Vec<Option<Source>>,
}

const NEAR: f32 = 0.05;

/// (forward, right, up) of the six cube faces.
const FACES: [(Vec3, Vec3, Vec3); 6] = [
    (Vec3 { x: 1.0, y: 0.0, z: 0.0 }, Vec3 { x: 0.0, y: 0.0, z: -1.0 }, Vec3 { x: 0.0, y: 1.0, z: 0.0 }),
    (Vec3 { x: -1.0, y: 0.0, z: 0.0 }, Vec3 { x: 0.0, y: 0.0, z: 1.0 }, Vec3 { x: 0.0, y: 1.0, z: 0.0 }),
    (Vec3 { x: 0.0, y: 1.0, z: 0.0 }, Vec3 { x: 1.0, y: 0.0, z: 0.0 }, Vec3 { x: 0.0, y: 0.0, z: -1.0 }),
    (Vec3 { x: 0.0, y: -1.0, z: 0.0 }, Vec3 { x: 1.0, y: 0.0, z: 0.0 }, Vec3 { x: 0.0, y: 0.0, z: 1.0 }),
    (Vec3 { x: 0.0, y: 0.0, z: 1.0 }, Vec3 { x: 1.0, y: 0.0, z: 0.0 }, Vec3 { x: 0.0, y: 1.0, z: 0.0 }),
    (Vec3 { x: 0.0, y: 0.0, z: -1.0 }, Vec3 { x: -1.0, y: 0.0, z: 0.0 }, Vec3 { x: 0.0, y: 1.0, z: 0.0 }),
];

/// World-space triangles of everything that casts shadows.
pub(crate) fn casters(scene: &Scene) -> Vec<[Vec3; 3]> {
    let mut out = vec![];
    for (ni, node) in scene.nodes.iter().enumerate() {
        if !node.casts_shadow || node.billboard || !scene.is_visible(ni) || node.mesh >= scene.meshes.len() || node.material >= scene.materials.len() {
            continue;
        }
        let m = &scene.materials[node.material];
        if m.alpha < 0.999 || m.unlit || m.emissive.iter().sum::<f32>() > 0.01 {
            continue;
        }
        let mesh = &scene.meshes[node.mesh];
        let model = scene.world_matrix(ni);
        let wp: Vec<Vec3> = mesh.vertices.iter().map(|v| model.point(v.pos)).collect();
        for t in mesh.indices.chunks_exact(3) {
            out.push([wp[t[0] as usize], wp[t[1] as usize], wp[t[2] as usize]]);
        }
    }
    out
}

/// Draw one triangle into a depth map keeping the nearest value. `persp`: the depths are distances along a view
/// axis (1/d is what varies linearly on screen); otherwise they vary linearly themselves.
fn fill(map: &mut [f32], n: usize, p: [(f32, f32); 3], d: [f32; 3], persp: bool) {
    let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
    if area.abs() < 1e-12 || !area.is_finite() {
        return;
    }
    let (minx, maxx) = (p[0].0.min(p[1].0).min(p[2].0), p[0].0.max(p[1].0).max(p[2].0));
    let (miny, maxy) = (p[0].1.min(p[1].1).min(p[2].1), p[0].1.max(p[1].1).max(p[2].1));
    let (x0, x1) = (((minx - 0.5).ceil().max(0.0)) as i64, ((maxx - 0.5).floor().min(n as f32 - 1.0)) as i64);
    let (y0, y1) = (((miny - 0.5).ceil().max(0.0)) as i64, ((maxy - 0.5).floor().min(n as f32 - 1.0)) as i64);
    if x0 > x1 || y0 > y1 {
        return;
    }
    let inv = 1.0 / area;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = ((p[1].0 - px) * (p[2].1 - py) - (p[2].0 - px) * (p[1].1 - py)) * inv;
            let w1 = ((p[2].0 - px) * (p[0].1 - py) - (p[0].0 - px) * (p[2].1 - py)) * inv;
            let w2 = 1.0 - w0 - w1;
            // a hair of tolerance so shared edges leave no cracks for light to leak through
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let z = if persp { 1.0 / (w0 / d[0] + w1 / d[1] + w2 / d[2]) } else { w0 * d[0] + w1 * d[1] + w2 * d[2] };
            let i = y as usize * n + x as usize;
            if z < map[i] {
                map[i] = z;
            }
        }
    }
}

fn render_sun(tris: &[[Vec3; 3]], right: Vec3, up: Vec3, dir: Vec3, u0: f32, v0: f32, texel: f32, n: usize) -> Vec<f32> {
    let mut depth = vec![f32::INFINITY; n * n];
    for t in tris {
        let pr = |p: Vec3| ((p.dot(right) - u0) / texel, (p.dot(up) - v0) / texel);
        fill(&mut depth, n, [pr(t[0]), pr(t[1]), pr(t[2])], [t[0].dot(dir), t[1].dot(dir), t[2].dot(dir)], false);
    }
    depth
}

fn render_face(tris: &[[Vec3; 3]], pos: Vec3, range: f32, face: usize, n: usize) -> Vec<f32> {
    let (f, r, u) = FACES[face];
    let mut depth = vec![f32::INFINITY; n * n];
    for t in tris {
        // too far from the light to matter
        let lo = t[0].min(t[1]).min(t[2]);
        let hi = t[0].max(t[1]).max(t[2]);
        let near = v3(pos.x.clamp(lo.x, hi.x), pos.y.clamp(lo.y, hi.y), pos.z.clamp(lo.z, hi.z));
        if (near - pos).len() > range {
            continue;
        }
        let mut poly: Vec<[f32; 3]> = t.iter().map(|p| {
            let v = *p - pos;
            [v.dot(r), v.dot(u), v.dot(f)]
        }).collect();
        if poly.iter().all(|c| c[2] < NEAR) || poly.iter().all(|c| c[0] > c[2]) || poly.iter().all(|c| c[0] < -c[2]) || poly.iter().all(|c| c[1] > c[2]) || poly.iter().all(|c| c[1] < -c[2]) {
            continue;
        }
        // clip against the near plane
        let mut out = Vec::with_capacity(4);
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (ina, inb) = (a[2] >= NEAR, b[2] >= NEAR);
            if ina {
                out.push(a);
            }
            if ina != inb {
                let k = (NEAR - a[2]) / (b[2] - a[2]);
                out.push([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, NEAR]);
            }
        }
        poly = out;
        if poly.len() < 3 {
            continue;
        }
        let nf = n as f32;
        let pr: Vec<((f32, f32), f32)> = poly.iter().map(|c| (((c[0] / c[2] * 0.5 + 0.5) * nf, (0.5 - c[1] / c[2] * 0.5) * nf), c[2])).collect();
        for i in 1..pr.len() - 1 {
            fill(&mut depth, n, [pr[0].0, pr[i].0, pr[i + 1].0], [pr[0].1, pr[i].1, pr[i + 1].1], true);
        }
    }
    depth
}

enum Job {
    Sun { light: usize, right: Vec3, up: Vec3, dir: Vec3, u0: f32, v0: f32, texel: f32 },
    Face { light: usize, pos: Vec3, range: f32, face: usize },
}

/// Render the shadow maps the scene asks for. `None` when shadows are off or nothing can cast or receive them.
pub(crate) fn build(scene: &Scene, aspect: f32) -> Option<Shadows> {
    let cfg = scene.shadows;
    if !cfg.enabled || scene.lights.is_empty() {
        return None;
    }
    let tris = casters(scene);
    if tris.is_empty() {
        return None;
    }
    let cam = &scene.camera;
    let sun_n = cfg.sun_size.clamp(16, 4096);
    let pt_n = cfg.point_size.clamp(16, 2048);
    let mut jobs = vec![];
    // the nearest few point lights
    let mut points: Vec<(usize, f32)> = scene.lights.iter().enumerate().filter_map(|(i, l)| match l {
        Light::Point { pos, .. } => Some((i, (*pos - cam.pos).len())),
        _ => None,
    }).collect();
    points.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
    points.truncate(cfg.point_lights);
    for (li, light) in scene.lights.iter().enumerate() {
        match *light {
            Light::Directional { dir, .. } if dir.len2() > 1e-12 => {
                let d = dir.norm();
                let helper = if d.y.abs() > 0.95 { Vec3::X } else { Vec3::Y };
                let right = helper.cross(d).norm();
                let up = d.cross(right);
                // fit the map to the camera and the far corners of the part of the view that gets shadows
                let dist = cfg.distance.min(cam.far).max(1.0);
                let mut pts = vec![cam.pos];
                for (u, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    pts.push(cam.pos + cam.ray(u, v, aspect) * dist);
                }
                let (mut ulo, mut uhi, mut vlo, mut vhi) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
                for p in &pts {
                    let (u, v) = (p.dot(right), p.dot(up));
                    ulo = ulo.min(u);
                    uhi = uhi.max(u);
                    vlo = vlo.min(v);
                    vhi = vhi.max(v);
                }
                let extent = ((uhi - ulo).max(vhi - vlo) * 1.02).max(1.0);
                let texel = extent / sun_n as f32;
                let (cu, cv) = ((ulo + uhi) * 0.5, (vlo + vhi) * 0.5);
                // snap to whole texels: the map's grid then stays put as the camera moves
                let u0 = ((cu - extent * 0.5) / texel).floor() * texel;
                let v0 = ((cv - extent * 0.5) / texel).floor() * texel;
                jobs.push(Job::Sun { light: li, right, up, dir: d, u0, v0, texel });
            }
            Light::Point { pos, range, .. } if points.iter().any(|(i, _)| *i == li) => {
                for face in 0..6 {
                    jobs.push(Job::Face { light: li, pos, range, face });
                }
            }
            _ => {}
        }
    }
    if jobs.is_empty() {
        return None;
    }
    let tris = &tris;
    let results: Vec<(usize, Option<usize>, Vec<f32>)> = std::thread::scope(|s| {
        let handles: Vec<_> = jobs.iter().map(|job| {
            s.spawn(move || match *job {
                Job::Sun { light, right, up, dir, u0, v0, texel } => (light, None, render_sun(tris, right, up, dir, u0, v0, texel, sun_n)),
                Job::Face { light, pos, range, face } => (light, Some(face), render_face(tris, pos, range, face, pt_n)),
            })
        }).collect();
        handles.into_iter().map(|h| h.join().expect("shadow pass panicked")).collect()
    });
    let mut sources: Vec<Option<Source>> = scene.lights.iter().map(|_| None).collect();
    for job in &jobs {
        if let Job::Sun { light, right, up, dir, u0, v0, texel } = *job {
            sources[light] = Some(Source::Sun(Sun { right, up, dir, u0, v0, texel, n: sun_n, depth: vec![] }));
        } else if let Job::Face { light, pos, .. } = *job {
            if !matches!(sources[light], Some(Source::Cube(_))) {
                sources[light] = Some(Source::Cube(Cube { pos, n: pt_n, faces: vec![vec![]; 6] }));
            }
        }
    }
    for (light, face, depth) in results {
        match (&mut sources[light], face) {
            (Some(Source::Sun(s)), None) => s.depth = depth,
            (Some(Source::Cube(c)), Some(f)) => c.faces[f] = depth,
            _ => {}
        }
    }
    Some(Shadows { sources })
}

impl Sun {
    /// 1 where the sun reaches `p` (a surface point with normal `n`), 0 in full shadow, between at soft edges.
    pub fn visibility(&self, p: Vec3, n: Vec3) -> f32 {
        let p = p + n * (self.texel * 1.5);
        let (u, v, d) = ((p.dot(self.right) - self.u0) / self.texel, (p.dot(self.up) - self.v0) / self.texel, p.dot(self.dir));
        if u < 1.0 || v < 1.0 || u >= self.n as f32 - 1.0 || v >= self.n as f32 - 1.0 {
            return 1.0;
        }
        let (cx, cy) = (u as usize, v as usize);
        let bias = self.texel * 1.2;
        let mut lit = 0.0;
        for dy in 0..3 {
            for dx in 0..3 {
                if d - bias <= self.depth[(cy + dy - 1) * self.n + cx + dx - 1] {
                    lit += 1.0;
                }
            }
        }
        lit / 9.0
    }
}

impl Cube {
    pub fn visibility(&self, p: Vec3, n: Vec3) -> f32 {
        let dist = (p - self.pos).len();
        let n_f = self.n as f32;
        // a texel at this distance is about this wide; nudge off the surface by a couple of them
        let texel_w = 2.0 * dist / n_f;
        let v = p + n * (texel_w * 1.5 + 0.01) - self.pos;
        let (ax, ay, az) = (v.x.abs(), v.y.abs(), v.z.abs());
        let face = if ax >= ay && ax >= az {
            if v.x >= 0.0 { 0 } else { 1 }
        } else if ay >= az {
            if v.y >= 0.0 { 2 } else { 3 }
        } else if v.z >= 0.0 {
            4
        } else {
            5
        };
        let (f, r, u) = FACES[face];
        let d = v.dot(f);
        if d < NEAR || self.faces[face].is_empty() {
            return 1.0;
        }
        let (su, sv) = ((v.dot(r) / d * 0.5 + 0.5) * n_f, (0.5 - v.dot(u) / d * 0.5) * n_f);
        if su < 1.0 || sv < 1.0 || su >= n_f - 1.0 || sv >= n_f - 1.0 {
            return 1.0;
        }
        let (cx, cy) = (su as usize, sv as usize);
        let bias = texel_w * 1.5 + 0.01;
        let mut lit = 0.0;
        for dy in 0..3 {
            for dx in 0..3 {
                if d - bias <= self.faces[face][(cy + dy - 1) * self.n + cx + dx - 1] {
                    lit += 1.0;
                }
            }
        }
        lit / 9.0
    }
}

impl Shadows {
    /// How much of light number `light` reaches a surface point (1 = all of it).
    pub fn visibility(&self, light: usize, p: Vec3, n: Vec3) -> f32 {
        match self.sources.get(light) {
            Some(Some(Source::Sun(s))) => s.visibility(p, n),
            Some(Some(Source::Cube(c))) => c.visibility(p, n),
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;

    fn world(light: Light) -> Scene {
        let mut s = Scene::default();
        s.shadows = ShadowSettings { enabled: true, sun_size: 512, point_size: 128, ..Default::default() };
        let floor = s.add_mesh(Mesh::plane(60.0, 60.0, 1, 1));
        let m = s.add_material(Material::color(0.8, 0.8, 0.8));
        s.add_node(Node::new("floor", floor, m));
        s.lights.push(light);
        s.camera.pos = v3(0.0, 8.0, 12.0);
        s.camera.look_at(v3(0.0, 0.0, 0.0));
        s
    }

    fn add_box(s: &mut Scene, centre: Vec3, size: Vec3) {
        let b = s.add_mesh(Mesh::cuboid(size.x, size.y, size.z));
        let m = s.add_material(Material::color(0.5, 0.5, 0.5));
        s.add_node(Node::new("box", b, m).at(centre));
    }

    #[test]
    fn the_sun_shadows_the_ground_behind_a_box_and_not_beside_it() {
        let mut s = world(Light::Directional { dir: v3(1.0, -1.0, 0.0), color: [1.0; 3] });
        add_box(&mut s, v3(0.0, 1.0, 0.0), v3(2.0, 2.0, 2.0));
        let sh = build(&s, 16.0 / 9.0).expect("shadows are on");
        let up = Vec3::Y;
        // the sun travels toward +x and down, so the shadow lies on the +x side of the box
        assert!(sh.visibility(0, v3(2.0, 0.0, 0.0), up) < 0.1, "in the shadow");
        assert!(sh.visibility(0, v3(-3.0, 0.0, 0.0), up) > 0.99, "sunward side");
        assert!(sh.visibility(0, v3(2.0, 0.0, 6.0), up) > 0.99, "beside the shadow");
        assert!(sh.visibility(0, v3(12.0, 0.0, 0.0), up) > 0.99, "past the end of the shadow");
        // the shadow edge is soft: somewhere along the edge the value is strictly between
        let mut between = false;
        for i in 0..400 {
            let z = 0.5 + i as f32 * 0.005;
            let v = sh.visibility(0, v3(2.0, 0.0, z), up);
            between |= v > 0.05 && v < 0.95;
        }
        assert!(between, "a soft edge");
    }

    #[test]
    fn a_plain_floor_does_not_shadow_itself() {
        for light in [Light::Directional { dir: v3(0.6, -0.3, 0.2), color: [1.0; 3] }, Light::Point { pos: v3(2.0, 3.0, 1.0), color: [1.0; 3], range: 30.0 }] {
            let s = world(light);
            let sh = build(&s, 16.0 / 9.0).unwrap();
            let mut worst = 1.0f32;
            for i in 0..30 {
                for j in 0..30 {
                    worst = worst.min(sh.visibility(0, v3(-12.0 + i as f32 * 0.8, 0.0, -10.0 + j as f32 * 0.8), Vec3::Y));
                }
            }
            assert!(worst > 0.99, "acne on a bare floor: {worst}");
        }
    }

    #[test]
    fn a_point_light_is_blocked_in_every_direction() {
        // for each of the six cube faces: a wall between the light and a point behind it
        for axis in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z] {
            let mut s = Scene::default();
            s.shadows = ShadowSettings { enabled: true, point_size: 256, ..Default::default() };
            s.lights.push(Light::Point { pos: Vec3::ZERO, color: [1.0; 3], range: 40.0 });
            // a 4 m square wall facing the light, 3 m away
            let wall = s.add_mesh(Mesh::cuboid(
                if axis.x != 0.0 { 0.2 } else { 4.0 },
                if axis.y != 0.0 { 0.2 } else { 4.0 },
                if axis.z != 0.0 { 0.2 } else { 4.0 },
            ));
            let m = s.add_material(Material::color(0.5, 0.5, 0.5));
            s.add_node(Node::new("wall", wall, m).at(axis * 3.0));
            let sh = build(&s, 1.0).unwrap();
            let sideways = if axis.x != 0.0 { Vec3::Y } else { Vec3::X } * 7.0;
            let behind = sh.visibility(0, axis * 6.0, -axis);
            let beside = sh.visibility(0, axis * 6.0 + sideways, -axis);
            assert!(behind < 0.1, "{axis:?}: behind the wall is dark ({behind})");
            assert!(beside > 0.99, "{axis:?}: past its edge is lit ({beside})");
            // and nearer the light than the wall is lit
            assert!(sh.visibility(0, axis * 1.5, -axis) > 0.99, "{axis:?}: in front of the wall");
        }
    }

    #[test]
    fn only_the_nearest_point_lights_cast_shadows() {
        let mut s = world(Light::Point { pos: v3(0.0, 4.0, 0.0), color: [1.0; 3], range: 30.0 });
        s.lights.push(Light::Point { pos: v3(40.0, 4.0, 0.0), color: [1.0; 3], range: 30.0 });
        s.lights.push(Light::Point { pos: v3(8.0, 4.0, 8.0), color: [1.0; 3], range: 30.0 });
        s.shadows.point_lights = 2;
        add_box(&mut s, v3(0.0, 1.0, 0.0), v3(1.0, 1.0, 1.0));
        let sh = build(&s, 1.0).unwrap();
        let has = |i: usize| sh.sources[i].is_some();
        assert!(has(0) && has(2) && !has(1), "the far light at x=40 is left without a map");
    }

    #[test]
    fn what_should_not_cast_does_not() {
        let mut s = world(Light::Directional { dir: v3(0.0, -1.0, 0.0), color: [1.0; 3] });
        let base = casters(&s).len();
        let q = s.add_mesh(Mesh::cuboid(1.0, 1.0, 1.0));
        let glass = s.add_material(Material::color(1.0, 1.0, 1.0).with_alpha(0.5));
        let flame = s.add_material(Material::glow(1.0, 0.5, 0.1));
        let solid = s.add_material(Material::color(0.5, 0.5, 0.5));
        s.add_node(Node::new("glass", q, glass));
        s.add_node(Node::new("flame", q, flame));
        assert_eq!(casters(&s).len(), base, "see-through and glowing things do not cast");
        let mut sprite = Node::new("sprite", q, solid);
        sprite.billboard = true;
        s.add_node(sprite);
        let mut hidden = Node::new("hidden", q, solid);
        hidden.visible = false;
        s.add_node(hidden);
        s.add_node(Node::new("opt-out", q, solid).no_shadow());
        assert_eq!(casters(&s).len(), base);
        s.add_node(Node::new("rock", q, solid));
        assert_eq!(casters(&s).len(), base + 12, "a plain box adds its 12 triangles");
    }

    #[test]
    fn switched_off_means_no_maps() {
        let mut s = world(Light::Directional { dir: v3(0.0, -1.0, 0.0), color: [1.0; 3] });
        s.shadows.enabled = false;
        assert!(build(&s, 1.0).is_none());
    }

    #[test]
    fn the_sun_map_stays_put_while_the_camera_moves_a_little() {
        // snapping to whole texels: a point's shadow value does not depend on tiny camera moves
        let mut s = world(Light::Directional { dir: v3(1.0, -1.0, 0.3), color: [1.0; 3] });
        add_box(&mut s, v3(0.0, 1.0, 0.0), v3(2.0, 2.0, 2.0));
        let probe = |s: &Scene| build(s, 16.0 / 9.0).unwrap().visibility(0, v3(3.0, 0.0, 0.4), Vec3::Y);
        let a = probe(&s);
        s.camera.pos.x += 0.013;
        let b = probe(&s);
        assert!((a - b).abs() < 0.2, "{a} vs {b}");
    }

    #[test]
    fn shadows_darken_a_rendered_picture_and_never_brighten_it() {
        use crate::raster::Renderer;
        use cstlo::render::Framebuffer;
        let mut s = world(Light::Directional { dir: v3(1.0, -1.0, 0.0), color: [1.0; 3] });
        add_box(&mut s, v3(0.0, 1.0, 0.0), v3(2.0, 2.0, 2.0));
        s.ambient = [0.1; 3];
        let render = |s: &Scene| {
            let mut fb = Framebuffer::new(128, 72);
            Renderer { threads: 1, ..Default::default() }.render(s, &mut fb);
            fb
        };
        let with = render(&s);
        s.shadows.enabled = false;
        let without = render(&s);
        let (mut darker, mut brighter) = (0, 0);
        for y in 0..72 {
            for x in 0..128 {
                let (a, b) = (with.get(x, y), without.get(x, y));
                if (a.0 as i32) < b.0 as i32 - 8 {
                    darker += 1;
                }
                if (a.0 as i32) > b.0 as i32 + 2 {
                    brighter += 1;
                }
            }
        }
        assert!(darker > 40, "the box's shadow shows in the picture ({darker} px)");
        assert_eq!(brighter, 0);
    }
}
