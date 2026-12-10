//! Uneven ground: a heightmap that becomes a mesh, with an exact `height_at` for placing things and generators
//! for rolling hills.
//!
//! Heights sit on a regular grid (`cols` by `rows` points, `cell` metres apart, centred on `origin`). Each grid
//! square is two triangles split along the same diagonal in the mesh and in `height_at`, so the height you query
//! is exactly the surface you walk on.
use crate::math::*;
use crate::mesh::{Mesh, Vertex};

#[derive(Clone, Debug)]
pub struct Terrain {
    pub cols: usize,
    pub rows: usize,
    pub cell: f32,
    /// World x and z of grid point (0, 0).
    pub origin: (f32, f32),
    /// `cols * rows` heights, row after row (row = z direction).
    pub heights: Vec<f32>,
}

fn hash2(ix: i32, iz: i32, seed: u32) -> f32 {
    let mut h = (ix as u32).wrapping_mul(374_761_393) ^ (iz as u32).wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFF_FFFF) as f32 / 16_777_215.0
}

/// Smooth value noise in 0..1.
pub fn value_noise(x: f32, z: f32, seed: u32) -> f32 {
    let (ix, iz) = (x.floor(), z.floor());
    let (fx, fz) = (x - ix, z - iz);
    let (ix, iz) = (ix as i32, iz as i32);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (s(fx), s(fz));
    let a = hash2(ix, iz, seed);
    let b = hash2(ix + 1, iz, seed);
    let c = hash2(ix, iz + 1, seed);
    let d = hash2(ix + 1, iz + 1, seed);
    (a + (b - a) * u) + ((c + (d - c) * u) - (a + (b - a) * u)) * v
}

/// Layered noise (each layer twice as fine and half as strong) in 0..1.
pub fn fbm(x: f32, z: f32, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves.max(1) {
        sum += value_noise(x * freq, z * freq, seed.wrapping_add(o * 101)) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

impl Terrain {
    /// A flat plane at height 0.
    pub fn flat(cols: usize, rows: usize, cell: f32) -> Terrain {
        let (cols, rows) = (cols.max(2), rows.max(2));
        Terrain { cols, rows, cell, origin: (-(cols as f32 - 1.0) * cell / 2.0, -(rows as f32 - 1.0) * cell / 2.0), heights: vec![0.0; cols * rows] }
    }

    /// Rolling hills: `amplitude` metres up and down, features about `wavelength` metres across, and a level
    /// clearing around the origin (radius `clearing` metres, easing out over twice that) to start in.
    pub fn hills(cols: usize, rows: usize, cell: f32, seed: u32, amplitude: f32, wavelength: f32, clearing: f32) -> Terrain {
        let mut t = Terrain::flat(cols, rows, cell);
        for j in 0..t.rows {
            for i in 0..t.cols {
                let (x, z) = t.world_xz(i, j);
                let n = (fbm(x / wavelength, z / wavelength, seed, 5) - 0.5) * 2.0;
                let d = (x * x + z * z).sqrt();
                let k = ((d - clearing) / clearing.max(1e-3)).clamp(0.0, 1.0);
                let k = k * k * (3.0 - 2.0 * k);
                t.heights[j * t.cols + i] = n * amplitude * k;
            }
        }
        t
    }

    pub fn world_xz(&self, i: usize, j: usize) -> (f32, f32) {
        (self.origin.0 + i as f32 * self.cell, self.origin.1 + j as f32 * self.cell)
    }

    pub fn get(&self, i: usize, j: usize) -> f32 {
        self.heights[j.min(self.rows - 1) * self.cols + i.min(self.cols - 1)]
    }

    pub fn set(&mut self, i: usize, j: usize, h: f32) {
        if i < self.cols && j < self.rows {
            self.heights[j * self.cols + i] = h;
        }
    }

    /// Whether (x, z) lies over the terrain.
    pub fn contains(&self, x: f32, z: f32) -> bool {
        let (fx, fz) = ((x - self.origin.0) / self.cell, (z - self.origin.1) / self.cell);
        fx >= 0.0 && fz >= 0.0 && fx <= (self.cols - 1) as f32 && fz <= (self.rows - 1) as f32
    }

    /// The height of the surface at (x, z), exactly as the mesh has it (clamped to the edge outside).
    pub fn height_at(&self, x: f32, z: f32) -> f32 {
        let fx = ((x - self.origin.0) / self.cell).clamp(0.0, (self.cols - 1) as f32);
        let fz = ((z - self.origin.1) / self.cell).clamp(0.0, (self.rows - 1) as f32);
        let (i, j) = ((fx.floor() as usize).min(self.cols - 2), (fz.floor() as usize).min(self.rows - 2));
        let (u, v) = (fx - i as f32, fz - j as f32);
        let (a, b, c, d) = (self.get(i, j), self.get(i + 1, j), self.get(i, j + 1), self.get(i + 1, j + 1));
        if u + v <= 1.0 { a + (b - a) * u + (c - a) * v } else { d + (c - d) * (1.0 - u) + (b - d) * (1.0 - v) }
    }

    /// The smooth surface direction at a grid point.
    fn grid_normal(&self, i: usize, j: usize) -> Vec3 {
        let (l, r) = (self.get(i.saturating_sub(1), j), self.get(i + 1, j));
        let (u, d) = (self.get(i, j.saturating_sub(1)), self.get(i, j + 1));
        v3(l - r, 2.0 * self.cell, u - d).norm()
    }

    /// The surface direction at (x, z) (the face of the triangle there).
    pub fn normal_at(&self, x: f32, z: f32) -> Vec3 {
        let e = self.cell * 0.5;
        let (hl, hr) = (self.height_at(x - e, z), self.height_at(x + e, z));
        let (hu, hd) = (self.height_at(x, z - e), self.height_at(x, z + e));
        v3(hl - hr, 2.0 * e, hu - hd).norm()
    }

    pub fn min_max(&self) -> (f32, f32) {
        self.heights.iter().fold((f32::MAX, f32::MIN), |(lo, hi), h| (lo.min(*h), hi.max(*h)))
    }

    /// The mesh: smooth normals, and vertex colours of sand low down, grass on gentle ground, rock on steep
    /// ground and snow on the peaks (multiplying the material colour, so use a white material).
    pub fn mesh(&self) -> Mesh {
        let (lo, hi) = self.min_max();
        let range = (hi - lo).max(1e-3);
        let mut m = Mesh::default();
        for j in 0..self.rows {
            for i in 0..self.cols {
                let (x, z) = self.world_xz(i, j);
                let h = self.get(i, j);
                let n = self.grid_normal(i, j);
                let mut v = Vertex::new(v3(x, h, z), n, [x * 0.25, z * 0.25]);
                v.color = terrain_colour((h - lo) / range, 1.0 - n.y, hash2(i as i32, j as i32, 7));
                m.vertices.push(v);
            }
        }
        let at = |i: usize, j: usize| (j * self.cols + i) as u32;
        for j in 0..self.rows - 1 {
            for i in 0..self.cols - 1 {
                let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
                m.indices.extend([a, c, b, b, c, d]);
            }
        }
        m
    }
}

fn terrain_colour(height01: f32, slope: f32, noise: f32) -> [f32; 3] {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t.clamp(0.0, 1.0));
    let sand = [0.78, 0.7, 0.48];
    let grass = mix([0.26, 0.5, 0.18], [0.36, 0.6, 0.22], noise);
    let rock = mix([0.42, 0.4, 0.38], [0.52, 0.5, 0.47], noise);
    let snow = [0.95, 0.96, 1.0];
    let mut c = mix(sand, grass, (height01 - 0.12) / 0.08);
    c = mix(c, snow, (height01 - 0.82) / 0.1);
    mix(c, rock, (slope - 0.12) / 0.15)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Material, Node, Scene};

    #[test]
    fn noise_is_deterministic_smooth_and_in_range() {
        assert_eq!(value_noise(3.3, 4.4, 1), value_noise(3.3, 4.4, 1));
        assert_ne!(value_noise(3.3, 4.4, 1), value_noise(3.3, 4.4, 2));
        let mut prev = fbm(0.0, 0.5, 5, 4);
        for k in 1..500 {
            let v = fbm(k as f32 * 0.01, 0.5, 5, 4);
            assert!((0.0..=1.0).contains(&v));
            assert!((v - prev).abs() < 0.05, "no jumps between close points: {prev} {v}");
            prev = v;
        }
    }

    #[test]
    fn the_mesh_is_a_grid_of_up_facing_triangles_and_height_at_is_the_surface() {
        let t = Terrain::hills(33, 25, 1.5, 3, 6.0, 20.0, 4.0);
        let m = t.mesh();
        assert_eq!(m.triangle_count(), 2 * 32 * 24);
        for i in 0..m.triangle_count() {
            let [a, b, c] = m.tri(i);
            assert!((b - a).cross(c - a).y > 0.0, "triangle {i} faces up");
        }
        // the height query agrees with a ray cast straight down onto the mesh, everywhere
        let mut s = Scene::default();
        let mi = s.add_mesh(m);
        let mat = s.add_material(Material::default());
        s.add_node(Node::new("t", mi, mat).solid());
        let mut x = -20.0;
        while x < 20.0 {
            let mut z = -15.0;
            while z < 15.0 {
                if t.contains(x, z) {
                    let hit = s.raycast(crate::Ray { origin: v3(x, 100.0, z), dir: -Vec3::Y }, 200.0).unwrap();
                    assert!((hit.point.y - t.height_at(x, z)).abs() < 1e-3, "({x}, {z}): ray {} vs height_at {}", hit.point.y, t.height_at(x, z));
                }
                z += 1.37;
            }
            x += 1.13;
        }
    }

    #[test]
    fn hills_have_a_level_clearing_and_real_relief_elsewhere() {
        let t = Terrain::hills(129, 129, 1.0, 9, 10.0, 40.0, 8.0);
        for (x, z) in [(0.0, 0.0), (3.0, -4.0), (-5.0, 2.0)] {
            assert!(t.height_at(x, z).abs() < 1e-3, "flat at the start ({x}, {z})");
        }
        let (lo, hi) = t.min_max();
        assert!(hi - lo > 6.0, "relief {}", hi - lo);
        let n = t.normal_at(0.0, 0.0);
        assert!((n - Vec3::Y).len() < 1e-3);
        assert!(!t.contains(500.0, 0.0) && t.contains(10.0, 10.0));
        // colours: all in range, and steep cells are greyer than gentle ones
        let m = t.mesh();
        assert!(m.vertices.iter().all(|v| v.color.iter().all(|c| (0.0..=1.0).contains(c))));
        let steep = terrain_colour(0.5, 0.5, 0.5);
        let gentle = terrain_colour(0.5, 0.0, 0.5);
        assert!(gentle[1] > gentle[0] + 0.1 && (steep[1] - steep[0]).abs() < 0.05);
    }

    fn world_of(t: &Terrain) -> crate::physics::TriGrid {
        let mut s = Scene::default();
        let mi = s.add_mesh(t.mesh());
        let mat = s.add_material(Material::default());
        s.add_node(Node::new("t", mi, mat).solid());
        s.collision_grid()
    }

    #[test]
    fn a_walker_follows_rolling_hills_without_sinking_or_floating() {
        let t = Terrain::hills(129, 129, 1.0, 4, 8.0, 30.0, 6.0);
        let g = world_of(&t);
        let mut w = crate::Walker::new(v3(0.0, 3.0, 0.0));
        for _ in 0..120 {
            w.step(&g, 1.0 / 120.0, Vec3::ZERO, false);
        }
        assert!(w.on_ground && w.pos.y.abs() < 0.03, "lands on the clearing: {:?}", w.pos);
        let (mut grounded, mut frames, mut y_min, mut y_max) = (0, 0, f32::MAX, f32::MIN);
        let (mut lowest_gap, mut highest_gap) = (f32::MAX, f32::MIN);
        for k in 0..1000 {
            // a long, gently curving walk (about 8 seconds, 40 metres) that leaves the start clearing
            let a = 0.6 + k as f32 * 0.0006;
            w.step(&g, 1.0 / 120.0, v3(a.cos(), 0.0, a.sin()), false);
            let gap = w.pos.y - t.height_at(w.pos.x, w.pos.z);
            lowest_gap = lowest_gap.min(gap);
            highest_gap = highest_gap.max(gap);
            if w.on_ground {
                grounded += 1;
            }
            frames += 1;
            y_min = y_min.min(w.pos.y);
            y_max = y_max.max(w.pos.y);
            assert!(t.contains(w.pos.x, w.pos.z), "stays on the map");
        }
        assert!(lowest_gap > -0.25, "never sinks into the ground: {lowest_gap}");
        assert!(grounded as f32 / frames as f32 > 0.9, "stays on the ground ({grounded}/{frames})");
        assert!(highest_gap < 1.5, "never drifts away from the ground: {highest_gap}");
        assert!(y_max - y_min > 1.5, "actually went over hills: {y_min} to {y_max}");
    }

    #[test]
    fn a_cliff_blocks_and_a_too_steep_slope_slides_you_down() {
        // a 3 metre step at x = 0
        let mut t = Terrain::flat(41, 21, 1.0);
        for j in 0..t.rows {
            for i in 0..t.cols {
                let (x, _) = t.world_xz(i, j);
                t.set(i, j, if x >= 0.0 { 3.0 } else { 0.0 });
            }
        }
        let g = world_of(&t);
        let mut w = crate::Walker::new(v3(-8.0, 0.3, 0.0));
        for _ in 0..1200 {
            w.step(&g, 1.0 / 120.0, v3(1.0, 0.0, 0.0), false);
        }
        assert!(w.pos.x < 0.0 && w.pos.y < 0.5, "stopped at the foot of the cliff: {:?}", w.pos);
        // a long steep slope (about 70 degrees): standing on it, you slide down instead of sticking
        let mut t = Terrain::flat(41, 21, 1.0);
        for j in 0..t.rows {
            for i in 0..t.cols {
                let (x, _) = t.world_xz(i, j);
                t.set(i, j, (x + 20.0) * 2.75);
            }
        }
        let g = world_of(&t);
        let start = v3(0.0, t.height_at(0.0, 0.0) + 0.4, 0.0);
        let mut w = crate::Walker::new(start);
        for _ in 0..360 {
            w.step(&g, 1.0 / 120.0, Vec3::ZERO, false);
        }
        assert!(w.pos.x < -0.5 && !w.on_ground, "slid down the slope: {:?} grounded {}", w.pos, w.on_ground);
        // and a gentle 25 degree slope holds you still
        let mut t = Terrain::flat(41, 21, 1.0);
        for j in 0..t.rows {
            for i in 0..t.cols {
                let (x, _) = t.world_xz(i, j);
                t.set(i, j, (x + 20.0) * 0.466);
            }
        }
        let g = world_of(&t);
        let mut w = crate::Walker::new(v3(0.0, t.height_at(0.0, 0.0) + 0.2, 0.0));
        for _ in 0..240 {
            w.step(&g, 1.0 / 120.0, Vec3::ZERO, false);
        }
        let x_rest = w.pos.x;
        for _ in 0..240 {
            w.step(&g, 1.0 / 120.0, Vec3::ZERO, false);
        }
        assert!(w.on_ground && (w.pos.x - x_rest).abs() < 0.05, "stands still on a gentle slope: {:?}", w.pos);
    }

    #[test]
    fn walking_on_big_terrain_is_cheap() {
        let t = Terrain::hills(257, 257, 1.0, 11, 12.0, 50.0, 6.0);
        let g = world_of(&t);
        assert!(g.len() > 120_000);
        let mut w = crate::Walker::new(v3(0.0, 2.0, 0.0));
        let t0 = std::time::Instant::now();
        for k in 0..600 {
            w.step(&g, 1.0 / 120.0, v3(0.7, 0.0, 0.7 * (k as f32 * 0.01).cos()), false);
        }
        let per_step_ms = t0.elapsed().as_secs_f64() * 1000.0 / 600.0;
        // the test build is unoptimised unless run with --release, so the bound is generous
        let limit = if cfg!(debug_assertions) { 30.0 } else { 0.5 };
        assert!(per_step_ms < limit, "{per_step_ms} ms per physics step on {} triangles", g.len());
    }
}
