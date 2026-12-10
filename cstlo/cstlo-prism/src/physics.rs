//! Rays and collision: ray-triangle hits for picking and line of sight, and a walking controller that slides a
//! sphere-based body along solid meshes (floors, walls, ramps).
use crate::math::*;
use crate::scene::Scene;

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub node: usize,
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Möller-Trumbore. Returns the distance along `dir` (a unit vector) if the ray hits the triangle front or back.
pub fn ray_triangle(o: Vec3, d: Vec3, tri: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (tri[1] - tri[0], tri[2] - tri[0]);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - tri[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 1e-5).then_some(t)
}

/// The closest point on a triangle to `p` (Ericson, Real-Time Collision Detection).
pub fn closest_on_triangle(p: Vec3, tri: &[Vec3; 3]) -> Vec3 {
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// A solid triangle in world space.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [Vec3; 3],
    pub node: usize,
}

/// A spatial index over solid triangles: a hash grid of cells, each listing the triangles that touch it, so a
/// query for a small box looks at a handful of triangles instead of all of them. Very large triangles (a big
/// floor) go in a short list that is always checked.
///
/// The index can be changed in place: `replace_node` swaps the triangles of one node for new ones, touching only
/// the cells those triangles occupy, so editing a small part of a big world does not rebuild the world's index.
#[derive(Clone, Debug, Default)]
pub struct TriGrid {
    pub tris: Vec<Tri>,
    cell: f32,
    cells: std::collections::HashMap<[i32; 3], Vec<u32>>,
    big: Vec<u32>,
    /// Slots of `tris` that were vacated by `replace_node` and wait to be reused.
    free: Vec<u32>,
    by_node: std::collections::HashMap<usize, Vec<u32>>,
}

/// A vacated slot: a point-sized triangle far away, owned by no node. Nothing reaches it, since it is in no cell.
const DEAD: Tri = Tri { p: [Vec3 { x: 1e9, y: 1e9, z: 1e9 }; 3], node: usize::MAX };

impl TriGrid {
    pub fn new(tris: Vec<Tri>) -> TriGrid {
        let ext = |t: &Tri| {
            let (lo, hi) = tri_box(t);
            (hi - lo).x.max((hi - lo).y).max((hi - lo).z)
        };
        let small: Vec<f32> = tris.iter().map(ext).filter(|e| *e < 64.0).collect();
        let avg = if small.is_empty() { 4.0 } else { small.iter().sum::<f32>() / small.len() as f32 };
        let cell = (avg * 1.5).clamp(1.0, 16.0);
        let mut g = TriGrid { tris, cell, ..Default::default() };
        for n in 0..g.tris.len() {
            let t = g.tris[n];
            g.link(n as u32, &t);
            g.by_node.entry(t.node).or_default().push(n as u32);
        }
        g
    }

    /// The cell range a triangle covers, or `None` if it is so large it lives in the `big` list.
    fn span(&self, t: &Tri) -> Option<([i32; 3], [i32; 3])> {
        let (lo, hi) = tri_box(t);
        let (a, b) = (self.index(lo), self.index(hi));
        let count: i64 = (0..3).map(|k| (b[k] - a[k] + 1) as i64).product();
        (count <= 4096).then_some((a, b))
    }

    fn link(&mut self, n: u32, t: &Tri) {
        let Some((a, b)) = self.span(t) else {
            self.big.push(n);
            return;
        };
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    self.cells.entry([x, y, z]).or_default().push(n);
                }
            }
        }
    }

    fn unlink(&mut self, n: u32, t: &Tri) {
        let Some((a, b)) = self.span(t) else {
            self.big.retain(|&i| i != n);
            return;
        };
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    if let Some(v) = self.cells.get_mut(&[x, y, z]) {
                        v.retain(|&i| i != n);
                        if v.is_empty() {
                            self.cells.remove(&[x, y, z]);
                        }
                    }
                }
            }
        }
    }

    /// Replace everything the index holds for `node` with `new` (which may be empty, to remove the node). Cost is
    /// proportional to the old and new triangles of that node, not to the size of the index.
    pub fn replace_node(&mut self, node: usize, new: Vec<Tri>) {
        for n in self.by_node.remove(&node).unwrap_or_default() {
            let old = self.tris[n as usize];
            self.unlink(n, &old);
            self.tris[n as usize] = DEAD;
            self.free.push(n);
        }
        let mut mine = Vec::with_capacity(new.len());
        for t in new {
            let n = match self.free.pop() {
                Some(n) => {
                    self.tris[n as usize] = t;
                    n
                }
                None => {
                    self.tris.push(t);
                    self.tris.len() as u32 - 1
                }
            };
            self.link(n, &t);
            mine.push(n);
        }
        if !mine.is_empty() {
            self.by_node.insert(node, mine);
        }
    }

    /// Bring the index up to date with one node of `scene` (after its mesh, position or visibility changed).
    pub fn refresh_node(&mut self, scene: &Scene, node: usize) {
        self.replace_node(node, scene.node_triangles(node));
    }

    fn index(&self, p: Vec3) -> [i32; 3] {
        [(p.x / self.cell).floor() as i32, (p.y / self.cell).floor() as i32, (p.z / self.cell).floor() as i32]
    }

    /// Triangle slots, including vacated ones (see `live`).
    pub fn len(&self) -> usize {
        self.tris.len()
    }

    /// Triangles actually in the index.
    pub fn live(&self) -> usize {
        self.tris.len() - self.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.live() == 0
    }

    /// Append (without duplicates) the numbers of the triangles that might touch the box `lo..hi` to `out`.
    pub fn query(&self, lo: Vec3, hi: Vec3, out: &mut Vec<u32>) {
        let start = out.len();
        let (a, b) = (self.index(lo), self.index(hi));
        let count: i64 = (0..3).map(|k| (b[k] - a[k] + 1).max(0) as i64).product();
        if count > 20_000 {
            // a huge box: it is cheaper to test everything
            out.extend((0..self.tris.len() as u32).filter(|&i| self.tris[i as usize].node != usize::MAX));
            return;
        }
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    if let Some(v) = self.cells.get(&[x, y, z]) {
                        out.extend_from_slice(v);
                    }
                }
            }
        }
        out.extend_from_slice(&self.big);
        out[start..].sort_unstable();
        let mut w = start;
        for r in start..out.len() {
            if r == start || out[r] != out[r - 1] {
                out[w] = out[r];
                w += 1;
            }
        }
        out.truncate(w);
    }
}

fn tri_box(t: &Tri) -> (Vec3, Vec3) {
    let p = &t.p;
    (
        v3(p[0].x.min(p[1].x).min(p[2].x), p[0].y.min(p[1].y).min(p[2].y), p[0].z.min(p[1].z).min(p[2].z)),
        v3(p[0].x.max(p[1].x).max(p[2].x), p[0].y.max(p[1].y).max(p[2].y), p[0].z.max(p[1].z).max(p[2].z)),
    )
}

impl Scene {
    /// The collision index of every solid, visible node (build it once and reuse it; rebuild when solids move).
    pub fn collision_grid(&self) -> TriGrid {
        TriGrid::new(self.solid_triangles())
    }

    /// World-space triangles of every solid, visible node.
    pub fn solid_triangles(&self) -> Vec<Tri> {
        (0..self.nodes.len()).flat_map(|i| self.node_triangles(i)).collect()
    }

    /// World-space triangles of one node if it is solid and visible (none otherwise).
    pub fn node_triangles(&self, i: usize) -> Vec<Tri> {
        let Some(n) = self.nodes.get(i) else { return vec![] };
        if !n.solid || !self.is_visible(i) || n.mesh >= self.meshes.len() {
            return vec![];
        }
        let m = self.world_matrix(i);
        let mesh = &self.meshes[n.mesh];
        (0..mesh.triangle_count())
            .map(|t| {
                let [a, b, c] = mesh.tri(t);
                Tri { p: [m.point(a), m.point(b), m.point(c)], node: i }
            })
            .collect()
    }

    /// The nearest solid surface along a ray, up to `max` away.
    pub fn raycast(&self, ray: Ray, max: f32) -> Option<Hit> {
        self.raycast_in(&self.solid_triangles(), ray, max)
    }

    pub fn raycast_in(&self, tris: &[Tri], ray: Ray, max: f32) -> Option<Hit> {
        let d = ray.dir.norm();
        let mut best: Option<Hit> = None;
        for t in tris {
            if let Some(h) = ray_triangle(ray.origin, d, &t.p) {
                if h <= max && best.map_or(true, |b| h < b.t) {
                    let n = (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).norm();
                    let n = if n.dot(d) > 0.0 { -n } else { n };
                    best = Some(Hit { node: t.node, t: h, point: ray.origin + d * h, normal: n });
                }
            }
        }
        best
    }

    /// Which node is under a screen position (`x`, `y` in 0..1 from the top left)?
    pub fn pick(&self, x: f32, y: f32, aspect: f32, max: f32) -> Option<Hit> {
        self.raycast(Ray { origin: self.camera.pos, dir: self.camera.ray(x, y, aspect) }, max)
    }
}

/// A first-person body: a vertical stack of spheres that slides along solid surfaces, falls, jumps and walks up
/// slopes. `pos` is at the feet.
#[derive(Clone, Debug)]
pub struct Walker {
    pub pos: Vec3,
    pub vel: Vec3,
    pub radius: f32,
    pub height: f32,
    pub on_ground: bool,
    pub gravity: f32,
    pub speed: f32,
    pub jump: f32,
    /// Steepest slope (in degrees from flat) that counts as ground.
    pub max_slope: f32,
    /// The tallest ledge or stair riser that is stepped up without jumping (0 turns it off).
    pub step_height: f32,
    /// Height of the water surface, if the world has water: below it you wade, then float and swim.
    pub water: Option<f32>,
    /// Waves on that water, and the time they are at (see `sync_water`); without them the surface is flat.
    pub waves: Option<crate::water::Waves>,
    pub wave_time: f32,
    /// Whether the body is deep enough in water to be swimming (set by `step`).
    pub in_water: bool,
}

impl Walker {
    pub fn new(pos: Vec3) -> Walker {
        Walker { pos, vel: Vec3::ZERO, radius: 0.35, height: 1.75, on_ground: false, gravity: 22.0, speed: 5.0, jump: 7.5, max_slope: 50.0, step_height: 0.5, water: None, waves: None, wave_time: 0.0, in_water: false }
    }

    /// Height of the water surface right where the body stands (waves included), if there is water.
    pub fn surface(&self) -> Option<f32> {
        let level = self.water?;
        Some(level + self.waves.as_ref().map_or(0.0, |w| w.height(self.pos.x, self.pos.z, self.wave_time)))
    }

    /// Take the water level, waves and wave time from a scene (call each frame after `Scene::animate_water`).
    pub fn sync_water(&mut self, scene: &crate::scene::Scene) {
        self.water = scene.water_level;
        self.waves.clone_from(&scene.waves);
        self.wave_time = scene.wave_time;
    }

    pub fn eye(&self) -> Vec3 {
        self.pos + v3(0.0, self.height - 0.15, 0.0)
    }

    /// The three spheres (centre, radius) the body collides with, bottom to top.
    pub fn collision_spheres(&self) -> [(Vec3, f32); 3] {
        self.spheres().map(|h| (self.pos + v3(0.0, h, 0.0), self.radius))
    }

    fn spheres(&self) -> [f32; 3] {
        [self.radius, self.height * 0.5, self.height - self.radius]
    }

    /// Is the body at `pos` inside any solid surface?
    fn overlaps(&self, world: &TriGrid, pos: Vec3, near: &mut Vec<u32>) -> bool {
        let r = v3(self.radius, self.radius, self.radius);
        for h in self.spheres() {
            let c = pos + v3(0.0, h, 0.0);
            near.clear();
            world.query(c - r, c + r, near);
            for &ti in near.iter() {
                let q = closest_on_triangle(c, &world.tris[ti as usize].p);
                if (c - q).len() < self.radius - 1e-3 {
                    return true;
                }
            }
        }
        false
    }

    /// Distance straight down from the feet sphere's centre to the nearest surface within `reach`, and its normal.
    fn ground_below(&self, world: &TriGrid, pos: Vec3, reach: f32, near: &mut Vec<u32>) -> Option<(f32, Vec3)> {
        let o = pos + v3(0.0, self.radius, 0.0);
        near.clear();
        world.query(v3(o.x - 0.01, o.y - reach, o.z - 0.01), v3(o.x + 0.01, o.y, o.z + 0.01), near);
        let mut best: Option<(f32, Vec3)> = None;
        for &ti in near.iter() {
            let t = &world.tris[ti as usize];
            if let Some(d) = ray_triangle(o, -Vec3::Y, &t.p) {
                if d <= reach && best.map_or(true, |b| d < b.0) {
                    best = Some((d, (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).norm()));
                }
            }
        }
        best
    }

    /// Push the body out of whatever it overlaps, sliding along walls and standing on ground.
    fn resolve(&mut self, world: &TriGrid, slope_cos: f32, near: &mut Vec<u32>) {
        let r = v3(self.radius, self.radius, self.radius);
        for _ in 0..4 {
            let mut pushed = false;
            for h in self.spheres() {
                let c = self.pos + v3(0.0, h, 0.0);
                near.clear();
                world.query(c - r, c + r, near);
                for &ti in near.iter() {
                    let t = &world.tris[ti as usize];
                    let q = closest_on_triangle(c, &t.p);
                    let d = c - q;
                    let dist = d.len();
                    if dist < self.radius - 1e-5 {
                        let n = if dist > 1e-6 { d / dist } else { (t.p[1] - t.p[0]).cross(t.p[2] - t.p[0]).norm() };
                        let pen = self.radius - dist;
                        if n.y >= slope_cos {
                            // walkable ground lifts you straight up, so standing on a slope does not creep downhill
                            self.pos.y += pen / n.y;
                        } else {
                            self.pos += n * pen;
                        }
                        pushed = true;
                        if n.y >= slope_cos {
                            self.on_ground = true;
                            if self.vel.y < 0.0 {
                                self.vel.y = 0.0;
                            }
                        } else if n.y < -0.5 && self.vel.y > 0.0 {
                            self.vel.y = 0.0; // bumped a ceiling
                        } else {
                            // slide: remove the velocity going into the surface
                            let into = self.vel.dot(n);
                            if into < 0.0 {
                                self.vel -= n * into;
                            }
                        }
                    }
                }
            }
            if !pushed {
                break;
            }
        }
    }

    /// Move for `dt` seconds. `wish` is the horizontal direction (any length up to 1) in world space.
    pub fn step(&mut self, world: &TriGrid, dt: f32, wish: Vec3, jump: bool) {
        // how deep in water (0 = dry, 1 = fully under) decides wading speed and swimming
        let surface = self.surface();
        let submerged = surface.map_or(0.0, |l| ((l - self.pos.y) / self.height).clamp(0.0, 1.0));
        self.in_water = submerged > 0.5;
        let flat = v3(wish.x, 0.0, wish.z);
        let flat = if flat.len() > 1.0 { flat.norm() } else { flat };
        let accel = if self.on_ground { 60.0 } else if self.in_water { 20.0 } else { 12.0 };
        let target = flat * self.speed * (1.0 - 0.5 * submerged);
        let (dvx, dvz) = (target.x - self.vel.x, target.z - self.vel.z);
        let dv = v3(dvx, 0.0, dvz);
        let k = (accel * dt).min(dv.len());
        self.vel += dv.norm() * k;
        if self.in_water {
            // swimming: weak gravity, drag, and a lift that floats you with your head just above the surface
            let level = surface.unwrap_or(0.0);
            let head_above = self.pos.y + self.height - 0.15 - level;
            self.vel.y -= self.gravity * 0.15 * dt;
            self.vel.y += (0.35 - head_above).clamp(-1.0, 1.0) * 24.0 * dt;
            self.vel.y *= (1.0 - 3.0 * dt).max(0.0);
            if jump {
                self.vel.y = self.vel.y.max(3.5);
                self.on_ground = false;
            }
        } else {
            if jump && self.on_ground {
                self.vel.y = self.jump;
                self.on_ground = false;
            }
            self.vel.y -= self.gravity * dt;
        }
        self.vel.y = self.vel.y.max(-60.0);
        // several small moves keep fast bodies from tunnelling
        let steps = ((self.vel.len() * dt / (self.radius * 0.5)).ceil() as usize).clamp(1, 16);
        let sdt = dt / steps as f32;
        let was_ground = self.on_ground;
        self.on_ground = false;
        let slope_cos = self.max_slope.to_radians().cos();
        let mut near: Vec<u32> = Vec::with_capacity(64);
        for _ in 0..steps {
            let before = self.pos;
            self.pos += self.vel * sdt;
            let speed_before = self.vel;
            self.resolve(world, slope_cos, &mut near);
            // walked into a ledge or stair riser: look at the ground just ahead and, if it is a step we can reach
            // with room above it, rise onto it (just far enough to stand on it)
            let intended = v3(speed_before.x, 0.0, speed_before.z) * sdt;
            if self.step_height > 0.0 && (was_ground || self.on_ground) && speed_before.y <= 0.5 && intended.len() > 1e-5 {
                let dir = intended.norm();
                let got = v3(self.pos.x - before.x, 0.0, self.pos.z - before.z);
                if got.dot(dir) < intended.len() * 0.5 {
                    let ahead = self.pos + dir * (self.radius + 0.1);
                    let probe = v3(ahead.x, before.y + self.step_height, ahead.z);
                    if let Some((d, n)) = self.ground_below(world, probe, self.step_height + self.radius + 0.05, &mut near) {
                        let top = probe.y + self.radius - d;
                        if n.y.abs() >= slope_cos && top > before.y + 0.02 && top <= before.y + self.step_height + 1e-3 {
                            let up = v3(self.pos.x, top, self.pos.z);
                            if !self.overlaps(world, up, &mut near) {
                                self.pos = up;
                                self.on_ground = true;
                                // a step costs no momentum: the wall had cancelled your forward speed
                                self.vel = v3(speed_before.x, self.vel.y.min(0.0), speed_before.z);
                            }
                        }
                    }
                }
            }
        }
        // stick to gentle ground while walking downhill instead of hopping off it
        if was_ground && !self.on_ground && self.vel.y <= 0.0 && !self.in_water {
            if let Some((d, n)) = self.ground_below(world, self.pos, self.radius + 0.25, &mut near) {
                if n.y.abs() >= slope_cos {
                    self.pos.y -= d - self.radius;
                    self.on_ground = true;
                    self.vel.y = 0.0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Mesh;
    use crate::scene::{Material, Node};

    fn world() -> Scene {
        let mut s = Scene::default();
        let mat = s.add_material(Material::default());
        let floor = s.add_mesh(Mesh::plane(40.0, 40.0, 1, 1));
        let wall = s.add_mesh(Mesh::cuboid(10.0, 4.0, 0.5));
        let ramp = s.add_mesh(Mesh::ramp(4.0, 1.5, 6.0));
        s.add_node(Node::new("floor", floor, mat).solid());
        s.add_node(Node::new("wall", wall, mat).at(v3(0.0, 2.0, -5.0)).solid());
        s.add_node(Node::new("ramp", ramp, mat).at(v3(10.0, 0.0, 0.0)).solid());
        s.add_node(Node::new("ghost", wall, mat).at(v3(0.0, 2.0, 5.0)));
        s
    }

    #[test]
    fn rays_hit_the_nearest_solid_thing_and_ignore_non_solid_nodes() {
        let s = world();
        let h = s.raycast(Ray { origin: v3(0.0, 1.0, 0.0), dir: -Vec3::Z }, 50.0).unwrap();
        assert_eq!(s.nodes[h.node].name, "wall");
        assert!((h.t - 4.75).abs() < 1e-4 && (h.normal - Vec3::Z).len() < 1e-4, "{h:?}");
        let h = s.raycast(Ray { origin: v3(0.0, 1.0, 0.0), dir: Vec3::Z }, 50.0);
        assert!(h.is_none(), "the ghost wall is not solid");
        let down = s.raycast(Ray { origin: v3(3.0, 5.0, 3.0), dir: -Vec3::Y }, 50.0).unwrap();
        assert!((down.point.y).abs() < 1e-4 && (down.normal - Vec3::Y).len() < 1e-4);
        assert!(s.raycast(Ray { origin: v3(0.0, 1.0, 0.0), dir: -Vec3::Z }, 3.0).is_none(), "range limit");
    }

    #[test]
    fn the_grid_finds_every_triangle_a_box_touches_and_not_most_others() {
        let t = crate::Terrain::hills(65, 65, 1.0, 2, 5.0, 20.0, 4.0);
        let mut s = Scene::default();
        let mi = s.add_mesh(t.mesh());
        let mat = s.add_material(Material::default());
        s.add_node(Node::new("t", mi, mat).solid());
        let big = s.add_mesh(Mesh::plane(5000.0, 5000.0, 1, 1)); // two enormous triangles
        s.add_node(Node::new("floor", big, mat).at(v3(0.0, -50.0, 0.0)).solid());
        let g = s.collision_grid();
        assert!(g.len() > 8000);
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 16_777_216.0
        };
        let mut total = 0usize;
        for _ in 0..300 {
            let lo = v3(rnd() * 60.0 - 32.0, rnd() * 12.0 - 8.0, rnd() * 60.0 - 32.0);
            let hi = lo + v3(0.2 + rnd(), 0.2 + rnd(), 0.2 + rnd());
            let mut got = vec![];
            g.query(lo, hi, &mut got);
            let mut sorted = got.clone();
            sorted.dedup();
            assert_eq!(sorted.len(), got.len(), "no duplicates");
            for (i, tr) in g.tris.iter().enumerate() {
                let (a, b) = tri_box(tr);
                let touches = a.x <= hi.x && b.x >= lo.x && a.y <= hi.y && b.y >= lo.y && a.z <= hi.z && b.z >= lo.z;
                if touches {
                    assert!(got.contains(&(i as u32)), "triangle {i} touches the box but was not returned");
                }
            }
            total += got.len();
        }
        assert!(total / 300 < 40, "a small box looks at {} of {} triangles on average", total / 300, g.len());
    }

    #[test]
    fn picking_uses_the_camera_ray() {
        let mut s = world();
        s.camera.pos = v3(0.0, 1.5, 0.0);
        let h = s.pick(0.5, 0.5, 1.0, 50.0).unwrap();
        assert_eq!(s.nodes[h.node].name, "wall");
    }

    #[test]
    fn closest_point_covers_face_edge_and_vertex_regions() {
        let t = [v3(0.0, 0.0, 0.0), v3(2.0, 0.0, 0.0), v3(0.0, 0.0, 2.0)];
        assert!((closest_on_triangle(v3(0.5, 3.0, 0.5), &t) - v3(0.5, 0.0, 0.5)).len() < 1e-5);
        assert!((closest_on_triangle(v3(1.0, 1.0, -1.0), &t) - v3(1.0, 0.0, 0.0)).len() < 1e-5);
        assert!((closest_on_triangle(v3(-1.0, 0.0, -1.0), &t) - v3(0.0, 0.0, 0.0)).len() < 1e-5);
        assert!((closest_on_triangle(v3(3.0, 0.0, 3.0), &t) - v3(1.0, 0.0, 1.0)).len() < 1e-5);
    }

    fn run(w: &mut Walker, tris: &TriGrid, secs: f32, wish: Vec3, jump: bool) {
        for i in 0..(secs * 60.0) as usize {
            w.step(tris, 1.0 / 60.0, wish, jump && i == 0);
        }
    }

    #[test]
    fn a_walker_falls_lands_stops_at_walls_and_jumps() {
        let s = world();
        let tris = s.collision_grid();
        let mut w = Walker::new(v3(0.0, 3.0, 0.0));
        run(&mut w, &tris, 1.0, Vec3::ZERO, false);
        assert!(w.on_ground && w.pos.y.abs() < 0.02, "landed: {:?}", w.pos);
        // walk into the wall at z = -4.75; the body's radius keeps it off the surface
        run(&mut w, &tris, 3.0, -Vec3::Z, false);
        assert!(w.pos.z > -4.75 + 0.3 && w.pos.z < -4.75 + 0.45, "{:?}", w.pos);
        // sliding along it still works
        run(&mut w, &tris, 1.0, v3(1.0, 0.0, -1.0), false);
        assert!(w.pos.x > 2.0 && w.pos.z < -4.0);
        // jump
        let y0 = w.pos.y;
        let mut top = y0;
        w.step(&tris, 1.0 / 60.0, Vec3::ZERO, true);
        for _ in 0..40 {
            w.step(&tris, 1.0 / 60.0, Vec3::ZERO, false);
            top = top.max(w.pos.y);
        }
        assert!(top > y0 + 1.0, "jumped {}", top - y0);
        run(&mut w, &tris, 1.5, Vec3::ZERO, false);
        assert!(w.on_ground);
    }

    #[test]
    fn a_walker_climbs_a_gentle_ramp_and_walks_off_the_edge() {
        let s = world();
        let tris = s.collision_grid();
        // the ramp is centred at x = 10: it rises along +z from z = -3 (y 0) to z = 3 (y 1.5)
        let mut w = Walker::new(v3(10.0, 0.05, -6.0));
        run(&mut w, &tris, 0.5, Vec3::ZERO, false);
        run(&mut w, &tris, 1.6, Vec3::Z, false);
        assert!(w.pos.y > 1.0 && w.on_ground, "climbed to {:?}", w.pos);
        // walk straight off the back of the ramp: the body falls back to the floor
        run(&mut w, &tris, 2.5, Vec3::Z, false);
        run(&mut w, &tris, 1.5, Vec3::ZERO, false);
        assert!(w.pos.y < 0.2 && w.on_ground, "{:?}", w.pos);
    }

    fn stairs(rise: f32, count: usize) -> Scene {
        let mut s = Scene::default();
        let mat = s.add_material(Material::default());
        let floor = s.add_mesh(Mesh::plane(60.0, 20.0, 1, 1));
        s.add_node(Node::new("floor", floor, mat).solid());
        for i in 0..count {
            let h = rise * (i + 1) as f32;
            let m = s.add_mesh(Mesh::cuboid(0.8, h, 6.0));
            s.add_node(Node::new("step", m, mat).at(v3(i as f32 * 0.8 + 0.4, h / 2.0, 0.0)).solid());
        }
        s
    }

    #[test]
    fn a_walker_climbs_stairs_but_not_a_wall_and_not_with_stepping_off() {
        // six steps of 0.3 m: walked up without jumping
        let tris = stairs(0.3, 6).collision_grid();
        let mut w = Walker::new(v3(-3.0, 0.0, 0.0));
        run(&mut w, &tris, 0.3, Vec3::ZERO, false);
        run(&mut w, &tris, 1.45, Vec3::X, false);
        assert!(w.on_ground && w.pos.y > 1.4 && w.pos.x > 2.8, "climbed the stairs: {:?}", w.pos);
        // a 0.8 m ledge is too tall to step up: you stop at it (jumping is for that)
        let tris = stairs(0.8, 1).collision_grid();
        let mut w = Walker::new(v3(-3.0, 0.0, 0.0));
        run(&mut w, &tris, 0.3, Vec3::ZERO, false);
        run(&mut w, &tris, 2.0, Vec3::X, false);
        assert!(w.pos.x < -0.3 && w.pos.y < 0.05, "blocked by the ledge: {:?}", w.pos);
        // with stepping turned off even a 0.3 m riser stops you
        let tris = stairs(0.3, 2).collision_grid();
        let mut w = Walker::new(v3(-3.0, 0.0, 0.0));
        w.step_height = 0.0;
        run(&mut w, &tris, 0.3, Vec3::ZERO, false);
        run(&mut w, &tris, 2.0, Vec3::X, false);
        assert!(w.pos.x < 0.0 && w.pos.y < 0.05, "no stepping: {:?}", w.pos);
        // you do not hop up a step while falling past it
        let tris = stairs(0.3, 2).collision_grid();
        let mut w = Walker::new(v3(-1.0, 4.0, 0.0));
        run(&mut w, &tris, 3.0, Vec3::X, false);
        assert!(w.on_ground);
    }

    fn pond(depth: f32) -> Scene {
        let mut s = Scene::default();
        let mat = s.add_material(Material::default());
        let floor = s.add_mesh(Mesh::plane(80.0, 80.0, 1, 1));
        s.add_node(Node::new("bed", floor, mat).at(v3(0.0, -depth, 0.0)).solid());
        s
    }

    #[test]
    fn deep_water_floats_you_slows_you_and_lets_you_swim_up() {
        let tris = pond(4.0).collision_grid();
        let mut w = Walker::new(v3(0.0, 1.0, 0.0));
        w.water = Some(0.0);
        run(&mut w, &tris, 4.0, Vec3::ZERO, false);
        assert!(w.in_water && !w.on_ground, "floating: {:?}", w.pos);
        let head = w.pos.y + w.height - 0.15;
        assert!(head > -0.2 && head < 0.8, "the head bobs near the surface: {head}");
        // swimming is slower than walking
        let (x0, mut dry) = (w.pos.x, Walker::new(v3(0.0, 0.0, 0.0)));
        let dry_tris = pond(0.0).collision_grid();
        run(&mut dry, &dry_tris, 0.3, Vec3::ZERO, false);
        let d0 = dry.pos.x;
        run(&mut dry, &dry_tris, 2.0, Vec3::X, false);
        run(&mut w, &tris, 2.0, Vec3::X, false);
        assert!((w.pos.x - x0) < (dry.pos.x - d0) * 0.85, "swimming {} vs walking {}", w.pos.x - x0, dry.pos.x - d0);
        // holding jump swims upward, and from the bed you can come back up
        let mut w = Walker::new(v3(0.0, -3.9, 0.0));
        w.water = Some(0.0);
        run(&mut w, &tris, 0.5, Vec3::ZERO, false);
        let low = w.pos.y;
        for _ in 0..180 {
            w.step(&tris, 1.0 / 120.0, Vec3::ZERO, true);
        }
        assert!(w.pos.y > low + 1.0, "swam up from {low} to {}", w.pos.y);
    }

    #[test]
    fn a_swimmer_rides_the_waves() {
        let tris = pond(6.0).collision_grid();
        let mut w = Walker::new(v3(0.0, 0.0, 0.0));
        w.water = Some(0.0);
        // one long, big wave travelling along x: the surface rises and falls by +-0.4 m
        w.waves = Some(crate::water::Waves { waves: vec![crate::water::Wave { dir: [1.0, 0.0], length: 40.0, amplitude: 0.4, speed: 4.0 }] });
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        let mut worst = 0.0f32;
        for i in 0..1200 {
            w.wave_time = i as f32 / 120.0;
            w.step(&tris, 1.0 / 120.0, Vec3::ZERO, false);
            if i > 300 {
                let head_above = w.pos.y + w.height - 0.15 - w.surface().unwrap();
                worst = worst.max((head_above - 0.35).abs());
                lo = lo.min(w.pos.y);
                hi = hi.max(w.pos.y);
            }
        }
        assert!(hi - lo > 0.4, "the body rose and fell with the swell: {lo}..{hi}");
        assert!(worst < 0.5, "the head stays near the moving surface (worst error {worst})");
    }

    #[test]
    fn wading_depth_depends_on_the_wave_under_you() {
        let mut w = Walker::new(v3(0.0, -0.5, 0.0));
        w.water = Some(0.0);
        w.waves = Some(crate::water::Waves { waves: vec![crate::water::Wave { dir: [1.0, 0.0], length: 10.0, amplitude: 1.0, speed: 0.0 }] });
        assert!((w.surface().unwrap()).abs() < 1e-6);
        w.pos.x = 2.5; // a crest of a 10 m wave: sin(pi/2)
        assert!((w.surface().unwrap() - 1.0).abs() < 1e-5);
        w.pos.x = 7.5; // a trough
        assert!((w.surface().unwrap() + 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_walker_cannot_pass_through_the_floor_at_high_speed() {
        let s = world();
        let tris = s.collision_grid();
        let mut w = Walker::new(v3(5.0, 30.0, 5.0));
        run(&mut w, &tris, 4.0, Vec3::ZERO, false);
        assert!(w.pos.y > -0.05 && w.on_ground, "{:?}", w.pos);
    }

    fn live_set(g: &TriGrid, lo: Vec3, hi: Vec3) -> Vec<[i32; 9]> {
        let mut got = vec![];
        g.query(lo, hi, &mut got);
        let mut v: Vec<[i32; 9]> = got
            .iter()
            .map(|&i| g.tris[i as usize])
            .filter(|t| t.node != usize::MAX)
            .map(|t| {
                let r = |x: f32| (x * 100.0).round() as i32;
                [r(t.p[0].x), r(t.p[0].y), r(t.p[0].z), r(t.p[1].x), r(t.p[1].y), r(t.p[1].z), r(t.p[2].x), r(t.p[2].y), r(t.p[2].z)]
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn replacing_a_node_in_place_matches_building_the_index_again() {
        let mut s = world();
        let mut g = s.collision_grid();
        // move the wall and swap the ramp for a bigger mesh, then compare with a fresh index over every region
        s.nodes[1].pos = v3(3.0, 2.0, -9.0);
        let bigger = s.add_mesh(Mesh::ramp(6.0, 3.0, 8.0));
        s.nodes[2].mesh = bigger;
        g.refresh_node(&s, 1);
        g.refresh_node(&s, 2);
        let fresh = s.collision_grid();
        for (lo, hi) in [(v3(-20.0, -1.0, -20.0), v3(20.0, 6.0, 20.0)), (v3(0.0, 0.0, -12.0), v3(6.0, 5.0, -6.0)), (v3(8.0, 0.0, -4.0), v3(16.0, 4.0, 4.0)), (v3(-5.0, -1.0, 3.0), v3(5.0, 1.0, 8.0))] {
            assert_eq!(live_set(&g, lo, hi), live_set(&fresh, lo, hi), "region {lo:?}..{hi:?}");
        }
        assert_eq!(g.live(), fresh.len());
    }

    #[test]
    fn vacated_slots_are_reused_and_an_empty_replacement_removes_the_node() {
        let mut s = world();
        let mut g = s.collision_grid();
        let slots = g.len();
        g.replace_node(1, vec![]);
        assert_eq!(g.live(), slots - 12, "a cuboid is 12 triangles");
        assert!(live_set(&g, v3(-6.0, 0.0, -6.0), v3(6.0, 5.0, -4.0)).iter().all(|t| t[1] < 1), "only floor left near the old wall");
        s.nodes[1].pos = v3(0.0, 2.0, -5.0);
        g.refresh_node(&s, 1);
        assert_eq!(g.len(), slots, "the vacated slots took the new triangles");
        assert_eq!(g.live(), slots);
        // walking still works after all that
        let mut w = Walker::new(v3(0.0, 0.5, 0.0));
        for _ in 0..120 {
            w.step(&g, 1.0 / 60.0, Vec3::ZERO, false);
        }
        assert!(w.on_ground && w.pos.y.abs() < 0.05);
        // and a wall that was just removed no longer stops a walker
        g.replace_node(1, vec![]);
        let mut w = Walker::new(v3(0.0, 0.2, -2.0));
        for _ in 0..180 {
            w.step(&g, 1.0 / 60.0, -Vec3::Z, false);
        }
        assert!(w.pos.z < -6.0, "walked through where the wall was: {:?}", w.pos);
    }
}
