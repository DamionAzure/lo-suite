//! Triangle meshes and the primitives to start from.
use crate::math::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: Vec3,
    pub normal: Vec3,
    pub uv: [f32; 2],
    /// Multiplies the material colour (white = no tint).
    pub color: [f32; 3],
    /// For normal maps: the direction the texture's U axis runs along the surface (xyz) and the handedness (w, +1
    /// or -1) that gives the texture's "up" as `cross(normal, tangent) * w`. All zero means none (see
    /// `Mesh::compute_tangents`).
    pub tangent: [f32; 4],
}

impl Vertex {
    pub fn new(pos: Vec3, normal: Vec3, uv: [f32; 2]) -> Vertex {
        Vertex { pos, normal, uv, color: [1.0; 3], tangent: [0.0; 4] }
    }
}

/// Counter-clockwise triangles (seen from the front) in an indexed list.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn tri(&self, i: usize) -> [Vec3; 3] {
        let t = &self.indices[i * 3..i * 3 + 3];
        [self.vertices[t[0] as usize].pos, self.vertices[t[1] as usize].pos, self.vertices[t[2] as usize].pos]
    }

    /// Smallest box around every vertex, as `(min, max)`.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut lo = v3(f32::MAX, f32::MAX, f32::MAX);
        let mut hi = v3(f32::MIN, f32::MIN, f32::MIN);
        for v in &self.vertices {
            lo = lo.min(v.pos);
            hi = hi.max(v.pos);
        }
        if self.vertices.is_empty() { (Vec3::ZERO, Vec3::ZERO) } else { (lo, hi) }
    }

    /// Radius of a sphere around the origin that holds the whole mesh.
    pub fn radius(&self) -> f32 {
        self.vertices.iter().map(|v| v.pos.len()).fold(0.0, f32::max)
    }

    pub fn tinted(mut self, c: [f32; 3]) -> Mesh {
        for v in &mut self.vertices {
            v.color = c;
        }
        self
    }

    /// Scale the UVs (tiling a texture over a big surface).
    pub fn uv_scaled(mut self, su: f32, sv: f32) -> Mesh {
        for v in &mut self.vertices {
            v.uv = [v.uv[0] * su, v.uv[1] * sv];
        }
        self
    }

    pub fn transformed(&self, m: &Mat4) -> Mesh {
        let nm = m.normal_matrix();
        let mut out = self.clone();
        // a mirroring transform flips the winding (and the handedness of any tangent frames)
        let det = m.m[0][0] * (m.m[1][1] * m.m[2][2] - m.m[1][2] * m.m[2][1]) - m.m[0][1] * (m.m[1][0] * m.m[2][2] - m.m[1][2] * m.m[2][0]) + m.m[0][2] * (m.m[1][0] * m.m[2][1] - m.m[1][1] * m.m[2][0]);
        for v in &mut out.vertices {
            v.pos = m.point(v.pos);
            v.normal = nm.dir(v.normal).norm();
            let t = v3(v.tangent[0], v.tangent[1], v.tangent[2]);
            if t.len2() > 1e-12 {
                let t = m.dir(t).norm();
                v.tangent = [t.x, t.y, t.z, if det < 0.0 { -v.tangent[3] } else { v.tangent[3] }];
            }
        }
        if det < 0.0 {
            for t in out.indices.chunks_exact_mut(3) {
                t.swap(1, 2);
            }
        }
        out
    }

    /// Whether the vertices carry tangent frames for normal mapping.
    pub fn has_tangents(&self) -> bool {
        !self.vertices.is_empty() && self.vertices.iter().all(|v| v.tangent[0] != 0.0 || v.tangent[1] != 0.0 || v.tangent[2] != 0.0)
    }

    /// Work out the tangent frames a normal map needs from the UV layout: the tangent runs along increasing U, and
    /// the texture's "up" (the direction of decreasing V, since images start at the top) is its bitangent. Needs
    /// normals and UVs. Triangles with a degenerate UV layout contribute nothing.
    pub fn compute_tangents(&mut self) {
        let n = self.vertices.len();
        let (mut tan, mut bit) = (vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]);
        for t in self.indices.chunks_exact(3) {
            let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
            let (va, vb, vc) = (&self.vertices[a], &self.vertices[b], &self.vertices[c]);
            let (e1, e2) = (vb.pos - va.pos, vc.pos - va.pos);
            let (du1, dv1) = (vb.uv[0] - va.uv[0], vb.uv[1] - va.uv[1]);
            let (du2, dv2) = (vc.uv[0] - va.uv[0], vc.uv[1] - va.uv[1]);
            let det = du1 * dv2 - du2 * dv1;
            if det.abs() < 1e-12 {
                continue;
            }
            let r = 1.0 / det;
            let u_dir = (e1 * dv2 - e2 * dv1) * r;
            let up = (e2 * du1 - e1 * du2) * (-r);
            for i in [a, b, c] {
                tan[i] += u_dir;
                bit[i] += up;
            }
        }
        for (i, v) in self.vertices.iter_mut().enumerate() {
            let nrm = v.normal;
            let mut t = tan[i] - nrm * nrm.dot(tan[i]);
            if t.len2() < 1e-12 {
                // no usable UVs here: any direction across the surface will do
                t = if nrm.y.abs() < 0.9 { Vec3::Y.cross(nrm) } else { Vec3::X.cross(nrm) };
            }
            let t = t.norm();
            let w = if nrm.cross(t).dot(bit[i]) < 0.0 { -1.0 } else { 1.0 };
            v.tangent = [t.x, t.y, t.z, w];
        }
    }

    /// Append another mesh (same material).
    pub fn merge(&mut self, o: &Mesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&o.vertices);
        self.indices.extend(o.indices.iter().map(|i| i + base));
    }

    /// Smooth normals: each vertex gets the area-weighted average of the faces that share it.
    pub fn recompute_normals(&mut self) {
        let mut acc = vec![Vec3::ZERO; self.vertices.len()];
        for t in self.indices.chunks_exact(3) {
            let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
            let n = (self.vertices[b].pos - self.vertices[a].pos).cross(self.vertices[c].pos - self.vertices[a].pos);
            acc[a] += n;
            acc[b] += n;
            acc[c] += n;
        }
        for (v, n) in self.vertices.iter_mut().zip(acc) {
            v.normal = n.norm();
        }
    }

    fn quad(&mut self, p: [Vec3; 4], n: Vec3, uv: [[f32; 2]; 4]) {
        let base = self.vertices.len() as u32;
        for i in 0..4 {
            self.vertices.push(Vertex::new(p[i], n, uv[i]));
        }
        self.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// An axis-aligned box centred on the origin, each face with its own 0..1 UVs.
    pub fn cuboid(sx: f32, sy: f32, sz: f32) -> Mesh {
        let (x, y, z) = (sx / 2.0, sy / 2.0, sz / 2.0);
        let mut m = Mesh::default();
        let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        m.quad([v3(-x, -y, z), v3(x, -y, z), v3(x, y, z), v3(-x, y, z)], Vec3::Z, uv);
        m.quad([v3(x, -y, -z), v3(-x, -y, -z), v3(-x, y, -z), v3(x, y, -z)], -Vec3::Z, uv);
        m.quad([v3(x, -y, z), v3(x, -y, -z), v3(x, y, -z), v3(x, y, z)], Vec3::X, uv);
        m.quad([v3(-x, -y, -z), v3(-x, -y, z), v3(-x, y, z), v3(-x, y, -z)], -Vec3::X, uv);
        m.quad([v3(-x, y, z), v3(x, y, z), v3(x, y, -z), v3(-x, y, -z)], Vec3::Y, uv);
        m.quad([v3(-x, -y, -z), v3(x, -y, -z), v3(x, -y, z), v3(-x, -y, z)], -Vec3::Y, uv);
        m
    }

    pub fn cube(s: f32) -> Mesh {
        Mesh::cuboid(s, s, s)
    }

    /// A horizontal plane facing up, `w` by `d`, centred on the origin and cut into `nx` by `nz` cells.
    pub fn plane(w: f32, d: f32, nx: usize, nz: usize) -> Mesh {
        let (nx, nz) = (nx.max(1), nz.max(1));
        let mut m = Mesh::default();
        for j in 0..=nz {
            for i in 0..=nx {
                let (u, v) = (i as f32 / nx as f32, j as f32 / nz as f32);
                m.vertices.push(Vertex::new(v3((u - 0.5) * w, 0.0, (v - 0.5) * d), Vec3::Y, [u, v]));
            }
        }
        for j in 0..nz {
            for i in 0..nx {
                let a = (j * (nx + 1) + i) as u32;
                let (b, c, e) = (a + 1, a + (nx + 1) as u32 + 1, a + (nx + 1) as u32);
                // counter-clockwise seen from above (+Y): a (x-, z-), e (x-, z+), c, b
                m.indices.extend([a, e, c, a, c, b]);
            }
        }
        m
    }

    /// A UV sphere with smooth normals.
    pub fn sphere(r: f32, segments: usize, rings: usize) -> Mesh {
        let (seg, rings) = (segments.max(3), rings.max(2));
        let mut m = Mesh::default();
        for j in 0..=rings {
            let v = j as f32 / rings as f32;
            let phi = v * std::f32::consts::PI;
            for i in 0..=seg {
                let u = i as f32 / seg as f32;
                let th = u * std::f32::consts::TAU;
                let n = v3(phi.sin() * th.cos(), phi.cos(), phi.sin() * th.sin());
                m.vertices.push(Vertex::new(n * r, n, [u, v]));
            }
        }
        for j in 0..rings {
            for i in 0..seg {
                let a = (j * (seg + 1) + i) as u32;
                let (b, c, d) = (a + 1, a + (seg + 1) as u32, a + (seg + 1) as u32 + 1);
                if j != 0 {
                    m.indices.extend([a, b, c]);
                }
                if j != rings - 1 {
                    m.indices.extend([b, d, c]);
                }
            }
        }
        m
    }

    /// A cone standing on y = 0 with its tip at `h` (trees, roofs, spikes), smooth sides and a flat base.
    pub fn cone(r: f32, h: f32, segments: usize) -> Mesh {
        let seg = segments.max(3);
        let mut m = Mesh::default();
        for i in 0..=seg {
            let u = i as f32 / seg as f32;
            let th = u * std::f32::consts::TAU;
            let n = v3(th.cos() * h, r, th.sin() * h).norm();
            m.vertices.push(Vertex::new(v3(th.cos() * r, 0.0, th.sin() * r), n, [u, 1.0]));
            let tip_th = (u + 0.5 / seg as f32) * std::f32::consts::TAU;
            m.vertices.push(Vertex::new(v3(0.0, h, 0.0), v3(tip_th.cos() * h, r, tip_th.sin() * h).norm(), [u, 0.0]));
        }
        for i in 0..seg as u32 {
            let a = i * 2;
            m.indices.extend([a, a + 1, a + 2]);
        }
        let centre = m.vertices.len() as u32;
        m.vertices.push(Vertex::new(Vec3::ZERO, -Vec3::Y, [0.5, 0.5]));
        for i in 0..=seg {
            let th = i as f32 / seg as f32 * std::f32::consts::TAU;
            m.vertices.push(Vertex::new(v3(th.cos() * r, 0.0, th.sin() * r), -Vec3::Y, [0.5 + th.cos() * 0.5, 0.5 + th.sin() * 0.5]));
        }
        for i in 0..seg as u32 {
            m.indices.extend([centre, centre + 1 + i, centre + 2 + i]);
        }
        m
    }

    /// An upright quad facing +Z with its bottom edge centred on the origin (for sprites).
    pub fn sprite_quad(w: f32, h: f32) -> Mesh {
        let mut m = Mesh::default();
        let x = w / 2.0;
        m.quad([v3(-x, 0.0, 0.0), v3(x, 0.0, 0.0), v3(x, h, 0.0), v3(-x, h, 0.0)], Vec3::Z, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
        m
    }

    /// A capped cylinder along Y with smooth sides.
    pub fn cylinder(r: f32, h: f32, segments: usize) -> Mesh {
        let seg = segments.max(3);
        let mut m = Mesh::default();
        for i in 0..=seg {
            let u = i as f32 / seg as f32;
            let th = u * std::f32::consts::TAU;
            let n = v3(th.cos(), 0.0, th.sin());
            m.vertices.push(Vertex::new(v3(n.x * r, -h / 2.0, n.z * r), n, [u, 1.0]));
            m.vertices.push(Vertex::new(v3(n.x * r, h / 2.0, n.z * r), n, [u, 0.0]));
        }
        for i in 0..seg as u32 {
            let a = i * 2;
            // counter-clockwise from outside
            m.indices.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
        }
        for (y, n) in [(h / 2.0, Vec3::Y), (-h / 2.0, -Vec3::Y)] {
            let centre = m.vertices.len() as u32;
            m.vertices.push(Vertex::new(v3(0.0, y, 0.0), n, [0.5, 0.5]));
            for i in 0..=seg {
                let th = i as f32 / seg as f32 * std::f32::consts::TAU;
                m.vertices.push(Vertex::new(v3(th.cos() * r, y, th.sin() * r), n, [0.5 + th.cos() * 0.5, 0.5 + th.sin() * 0.5]));
            }
            for i in 0..seg as u32 {
                let (a, b) = (centre + 1 + i, centre + 2 + i);
                if n.y > 0.0 {
                    m.indices.extend([centre, b, a]);
                } else {
                    m.indices.extend([centre, a, b]);
                }
            }
        }
        m
    }

    /// A wedge ramp: a slope rising along +Z from y = 0 to `h`, width `w`, length `l`, with a back wall and sides.
    pub fn ramp(w: f32, h: f32, l: f32) -> Mesh {
        let (x, z) = (w / 2.0, l / 2.0);
        let mut m = Mesh::default();
        let slope_n = v3(0.0, l, -h).norm();
        m.quad([v3(-x, 0.0, -z), v3(-x, h, z), v3(x, h, z), v3(x, 0.0, -z)], slope_n, [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]]);
        m.quad([v3(-x, 0.0, z), v3(x, 0.0, z), v3(x, h, z), v3(-x, h, z)], Vec3::Z, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
        // sides (triangles)
        for (s, n) in [(x, Vec3::X), (-x, -Vec3::X)] {
            let base = m.vertices.len() as u32;
            for p in [v3(s, 0.0, -z), v3(s, 0.0, z), v3(s, h, z)] {
                m.vertices.push(Vertex::new(p, n, [p.z / l + 0.5, 1.0 - p.y / h.max(1e-6)]));
            }
            if s > 0.0 {
                m.indices.extend([base + 1, base, base + 2]);
            } else {
                m.indices.extend([base, base + 1, base + 2]);
            }
        }
        m.quad([v3(-x, 0.0, -z), v3(x, 0.0, -z), v3(x, 0.0, z), v3(-x, 0.0, z)], -Vec3::Y, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        m
    }

    /// Read a Wavefront OBJ (`v`, `vt`, `vn`, `f` with triangles, quads or n-gons; negative indices; groups ignored).
    /// Missing normals are computed from the faces.
    pub fn from_obj(text: &str) -> Result<Mesh, String> {
        let mut all = Mesh::default();
        for (_, g) in Mesh::obj_groups(text)?.groups {
            all.merge(&g);
        }
        Ok(all)
    }

    /// Like `from_obj`, but keeps the parts separate: one mesh per `usemtl` run, with the material name, plus the
    /// `mtllib` file names the file asks for.
    pub fn obj_groups(text: &str) -> Result<ObjGroups, String> {
        let mut groups: Vec<(Option<String>, Mesh)> = vec![];
        let mut mtllib: Vec<String> = vec![];
        let mut cur_mat: Option<String> = None;
        let (mut ps, mut ts, mut ns): (Vec<Vec3>, Vec<[f32; 2]>, Vec<Vec3>) = (vec![], vec![], vec![]);
        let mut m = Mesh::default();
        let mut cache: std::collections::HashMap<(i64, i64, i64), u32> = Default::default();
        let mut missing_normals = false;
        let num = |s: &str, line: usize| s.parse::<f32>().map_err(|_| format!("line {line}: bad number '{s}'"));
        for (ln, line) in text.lines().enumerate() {
            let ln = ln + 1;
            let mut it = line.split_whitespace();
            match it.next() {
                Some("mtllib") => mtllib.extend(it.map(String::from)),
                Some("usemtl") => {
                    if !m.indices.is_empty() {
                        if missing_normals {
                            m.recompute_normals();
                        }
                        groups.push((cur_mat.take(), std::mem::take(&mut m)));
                        cache.clear();
                        missing_normals = false;
                    }
                    cur_mat = it.next().map(String::from);
                }
                Some("v") => {
                    let c: Vec<&str> = it.take(3).collect();
                    if c.len() < 3 {
                        return Err(format!("line {ln}: a vertex needs x y z"));
                    }
                    ps.push(v3(num(c[0], ln)?, num(c[1], ln)?, num(c[2], ln)?));
                }
                Some("vt") => {
                    let c: Vec<&str> = it.take(2).collect();
                    if c.len() < 2 {
                        return Err(format!("line {ln}: a texture coordinate needs u v"));
                    }
                    ts.push([num(c[0], ln)?, 1.0 - num(c[1], ln)?]);
                }
                Some("vn") => {
                    let c: Vec<&str> = it.take(3).collect();
                    if c.len() < 3 {
                        return Err(format!("line {ln}: a normal needs x y z"));
                    }
                    ns.push(v3(num(c[0], ln)?, num(c[1], ln)?, num(c[2], ln)?).norm());
                }
                Some("f") => {
                    let mut face: Vec<u32> = vec![];
                    for corner in it {
                        let mut parts = corner.split('/');
                        let mut idx = |len: usize| -> Result<i64, String> {
                            match parts.next() {
                                Some(s) if !s.is_empty() => {
                                    let n: i64 = s.parse().map_err(|_| format!("line {ln}: bad index '{s}'"))?;
                                    let r = if n < 0 { len as i64 + n } else { n - 1 };
                                    if r < 0 || r >= len as i64 {
                                        return Err(format!("line {ln}: index {n} is out of range"));
                                    }
                                    Ok(r)
                                }
                                _ => Ok(-1),
                            }
                        };
                        let (p, t, n) = (idx(ps.len())?, idx(ts.len())?, idx(ns.len())?);
                        if p < 0 {
                            return Err(format!("line {ln}: a face corner needs a vertex"));
                        }
                        let id = *cache.entry((p, t, n)).or_insert_with(|| {
                            let normal = if n >= 0 { ns[n as usize] } else { Vec3::ZERO };
                            if n < 0 {
                                missing_normals = true;
                            }
                            m.vertices.push(Vertex::new(ps[p as usize], normal, if t >= 0 { ts[t as usize] } else { [0.0, 0.0] }));
                            (m.vertices.len() - 1) as u32
                        });
                        face.push(id);
                    }
                    if face.len() < 3 {
                        return Err(format!("line {ln}: a face needs at least 3 corners"));
                    }
                    for k in 1..face.len() - 1 {
                        m.indices.extend([face[0], face[k], face[k + 1]]);
                    }
                }
                _ => {}
            }
        }
        if !m.indices.is_empty() {
            if missing_normals {
                m.recompute_normals();
            }
            groups.push((cur_mat, m));
        }
        if groups.is_empty() {
            return Err("no faces".into());
        }
        Ok(ObjGroups { groups, mtllib })
    }
}

/// What `Mesh::obj_groups` reads from an OBJ file.
#[derive(Clone, Debug)]
pub struct ObjGroups {
    pub groups: Vec<(Option<String>, Mesh)>,
    pub mtllib: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outward(m: &Mesh, centre: Vec3) -> bool {
        (0..m.triangle_count()).all(|i| {
            let [a, b, c] = m.tri(i);
            let n = (b - a).cross(c - a);
            n.len2() < 1e-12 || n.dot((a + b + c) / 3.0 - centre) > 0.0
        })
    }

    #[test]
    fn tangents_follow_the_uv_axes_and_survive_a_mirror() {
        let mut q = Mesh::sprite_quad(2.0, 2.0);
        assert!(!q.has_tangents());
        q.compute_tangents();
        assert!(q.has_tangents());
        for v in &q.vertices {
            assert!((v3(v.tangent[0], v.tangent[1], v.tangent[2]) - Vec3::X).len() < 1e-5 && v.tangent[3] == 1.0, "{:?}", v.tangent);
        }
        // mirrored in x: the tangent flips and the handedness with it, so the texture's up (cross(n, t) * w) is still +Y
        let m = q.transformed(&Mat4::scaling(v3(-1.0, 1.0, 1.0)));
        for v in &m.vertices {
            let (n, t) = (v.normal, v3(v.tangent[0], v.tangent[1], v.tangent[2]));
            let up = n.cross(t) * v.tangent[3];
            assert!((t - (-Vec3::X)).len() < 1e-5 && (up - Vec3::Y).len() < 1e-5, "t {t:?} up {up:?}");
        }
        // turned: the frame turns with it
        let r = q.transformed(&Mat4::from_quat(Quat::axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2)));
        let t = r.vertices[0].tangent;
        assert!((v3(t[0], t[1], t[2]) - v3(0.0, 0.0, -1.0)).len() < 1e-5, "{t:?}");
    }

    #[test]
    fn primitives_wind_counter_clockwise_outward() {
        assert!(outward(&Mesh::cube(2.0), Vec3::ZERO));
        assert!(outward(&Mesh::sphere(1.0, 12, 8), Vec3::ZERO));
        assert!(outward(&Mesh::cylinder(1.0, 2.0, 12), Vec3::ZERO));
        assert!(outward(&Mesh::cone(1.0, 2.0, 12), v3(0.0, 0.5, 0.0)), "cone");
        let ramp = Mesh::ramp(2.0, 1.0, 4.0);
        assert!(outward(&ramp, v3(0.0, 0.3, 0.0)), "ramp");
        let p = Mesh::plane(4.0, 4.0, 2, 2);
        assert!((0..p.triangle_count()).all(|i| {
            let [a, b, c] = p.tri(i);
            (b - a).cross(c - a).y > 0.0
        }), "the plane faces up");
        assert_eq!(p.triangle_count(), 8);
    }

    #[test]
    fn stored_normals_agree_with_the_winding() {
        for m in [Mesh::cube(1.0), Mesh::cylinder(1.0, 1.0, 8), Mesh::cone(1.0, 2.0, 8), Mesh::ramp(1.0, 1.0, 2.0)] {
            for t in m.indices.chunks_exact(3) {
                let [a, b, c] = [m.vertices[t[0] as usize], m.vertices[t[1] as usize], m.vertices[t[2] as usize]];
                let n = (b.pos - a.pos).cross(c.pos - a.pos);
                assert!(n.len2() < 1e-12 || n.dot(a.normal) > 0.0, "a stored normal points against its face");
            }
        }
    }

    #[test]
    fn transforms_move_normals_and_a_mirror_keeps_faces_outward() {
        let c = Mesh::cube(2.0).transformed(&Mat4::scaling(v3(-1.0, 1.0, 1.0)));
        assert!(outward(&c, Vec3::ZERO));
        let (lo, hi) = Mesh::cube(2.0).transformed(&Mat4::translation(v3(5.0, 0.0, 0.0))).bounds();
        assert!((lo.x - 4.0).abs() < 1e-5 && (hi.x - 6.0).abs() < 1e-5);
    }

    #[test]
    fn obj_files_load_with_quads_negative_indices_and_missing_normals() {
        let obj = "# a unit quad\nv 0 0 0\nv 1 0 0\nv 1 0 -1\nv 0 0 -1\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3 4/4\nf -4 -3 -2\n";
        let m = Mesh::from_obj(obj).unwrap();
        assert_eq!(m.triangle_count(), 3);
        assert!(m.vertices.iter().all(|v| (v.normal.y - 1.0).abs() < 1e-5), "normals computed: {:?}", m.vertices[0].normal);
        assert!(Mesh::from_obj("v 0 0 0\nf 1 2 3").unwrap_err().contains("out of range"));
        assert!(Mesh::from_obj("v 0 0\n").unwrap_err().contains("x y z"));
        assert!(Mesh::from_obj("").is_err());
    }

    #[test]
    fn merge_offsets_indices() {
        let mut a = Mesh::cube(1.0);
        let n = a.vertices.len();
        a.merge(&Mesh::cube(1.0));
        assert_eq!(a.triangle_count(), 24);
        assert!(a.indices[36..].iter().all(|&i| i as usize >= n));
    }
}
