//! Water waves: a sum of travelling sine waves that moves the surface mesh, tilts its normals (so sun glints
//! dance), and gives bodies and the camera the true height of the surface at any point.
//!
//! Heights and slopes are plain functions of `(x, z, time)`, so the rendered surface, a swimming `Walker` and the
//! underwater tint all agree on where the surface is.

use crate::math::*;
use crate::mesh::Mesh;
use crate::scene::{Material, Node, Scene};

/// One travelling wave.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    /// Direction it travels along the water (x, z); need not be normalised.
    pub dir: [f32; 2],
    /// Crest to crest, in metres.
    pub length: f32,
    /// Half the crest-to-trough height, in metres.
    pub amplitude: f32,
    /// How fast the crests travel, in metres per second.
    pub speed: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Waves {
    pub waves: Vec<Wave>,
}

impl Waves {
    /// A gentle swell with ripples on top, about 20 cm high.
    pub fn calm() -> Waves {
        Waves {
            waves: vec![
                Wave { dir: [1.0, 0.3], length: 22.0, amplitude: 0.10, speed: 2.4 },
                Wave { dir: [0.6, 1.0], length: 11.0, amplitude: 0.06, speed: 1.8 },
                Wave { dir: [-0.4, 1.0], length: 6.5, amplitude: 0.035, speed: 1.4 },
                Wave { dir: [1.0, -0.8], length: 4.0, amplitude: 0.02, speed: 1.1 },
            ],
        }
    }

    /// Bigger, choppier seas: about a metre from trough to crest.
    pub fn rough() -> Waves {
        let mut w = Waves::calm();
        for (i, wave) in w.waves.iter_mut().enumerate() {
            wave.amplitude *= 4.0 + i as f32 * 0.3;
            wave.speed *= 1.4;
        }
        w
    }

    fn each(&self) -> impl Iterator<Item = (f32, f32, f32, f32, f32)> + '_ {
        // (amplitude, k, omega, dir x, dir z) with the direction normalised
        self.waves.iter().filter(|w| w.length > 1e-3).map(|w| {
            let l = (w.dir[0] * w.dir[0] + w.dir[1] * w.dir[1]).sqrt().max(1e-6);
            let k = std::f32::consts::TAU / w.length;
            (w.amplitude, k, k * w.speed, w.dir[0] / l, w.dir[1] / l)
        })
    }

    /// Height of the surface above its resting level at ground position `(x, z)` and time `t` seconds.
    pub fn height(&self, x: f32, z: f32, t: f32) -> f32 {
        self.each().map(|(a, k, om, dx, dz)| a * (k * (dx * x + dz * z) - om * t).sin()).sum()
    }

    /// Rate of change of the height along x and z.
    pub fn slope(&self, x: f32, z: f32, t: f32) -> (f32, f32) {
        let mut s = (0.0, 0.0);
        for (a, k, om, dx, dz) in self.each() {
            let c = a * k * (k * (dx * x + dz * z) - om * t).cos();
            s.0 += c * dx;
            s.1 += c * dz;
        }
        s
    }

    /// The surface normal (unit, pointing up).
    pub fn normal(&self, x: f32, z: f32, t: f32) -> Vec3 {
        let (sx, sz) = self.slope(x, z, t);
        v3(-sx, 1.0, -sz).norm()
    }

    /// The highest the surface can ever rise.
    pub fn max_height(&self) -> f32 {
        self.waves.iter().map(|w| w.amplitude.abs()).sum()
    }
}

impl Scene {
    /// A lake like `add_water` whose surface moves: call `animate_water(t)` every frame. `grid` is how many quads
    /// the sheet has along each side (more is smoother but slower; keep a quad under a third of the shortest
    /// wavelength). Pass the level to `Walker::water` and let `Walker::sync_water` copy the waves.
    pub fn add_water_waves(&mut self, level: f32, size: f32, tint: [f32; 3], alpha: f32, waves: Waves, grid: usize) -> usize {
        let mesh = self.add_mesh(Mesh::plane(size, size, grid.max(1), grid.max(1)));
        let mat = self.add_material(Material::water(tint[0], tint[1], tint[2], alpha));
        self.water_level = Some(level);
        self.waves = Some(waves);
        let node = self.add_node(Node::new("water", mesh, mat).at(v3(0.0, level, 0.0)));
        self.water_node = Some(node);
        self.animate_water(0.0);
        node
    }

    /// Move the water surface to time `t` seconds. Does nothing if the water has no waves.
    pub fn animate_water(&mut self, t: f32) {
        self.wave_time = t;
        let (Some(waves), Some(ni)) = (&self.waves, self.water_node) else { return };
        let Some(node) = self.nodes.get(ni) else { return };
        let (ox, oz, mi) = (node.pos.x, node.pos.z, node.mesh);
        let Some(mesh) = self.meshes.get_mut(mi) else { return };
        for v in &mut mesh.vertices {
            let (x, z) = (v.pos.x + ox, v.pos.z + oz);
            v.pos.y = waves.height(x, z, t);
            v.normal = waves.normal(x, z, t);
        }
    }

    /// Height of the water surface at a ground position right now, if the scene has water.
    pub fn water_surface(&self, x: f32, z: f32) -> Option<f32> {
        let level = self.water_level?;
        Some(level + self.waves.as_ref().map_or(0.0, |w| w.height(x, z, self.wave_time)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn single(dir: [f32; 2], length: f32, amplitude: f32, speed: f32) -> Waves {
        Waves { waves: vec![Wave { dir, length, amplitude, speed }] }
    }

    #[test]
    fn heights_stay_within_the_amplitudes_and_have_both_crests_and_troughs() {
        let w = Waves::calm();
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for i in 0..4000 {
            let h = w.height(i as f32 * 0.37, i as f32 * 0.11, i as f32 * 0.013);
            lo = lo.min(h);
            hi = hi.max(h);
        }
        assert!(hi <= w.max_height() + 1e-5 && lo >= -w.max_height() - 1e-5);
        assert!(hi > 0.1 && lo < -0.1, "a visible swell: {lo}..{hi}");
        assert_eq!(Waves { waves: vec![] }.height(3.0, 4.0, 5.0), 0.0);
    }

    #[test]
    fn crests_travel_along_their_direction_at_their_speed() {
        let w = single([1.0, 0.0], 10.0, 0.5, 2.0);
        // the shape at time t + dt is the shape at t, slid along +x by speed * dt
        for x in [0.0f32, 1.3, 7.7] {
            assert!((w.height(x + 2.0 * 1.5, 3.0, 1.5) - w.height(x, 3.0, 0.0)).abs() < 1e-4);
        }
        // and it does not vary across the direction of travel
        assert!((w.height(2.0, -50.0, 0.7) - w.height(2.0, 90.0, 0.7)).abs() < 1e-5);
        // unnormalised directions mean the same thing
        let a = single([5.0, 0.0], 10.0, 0.5, 2.0);
        assert!((a.height(3.0, 1.0, 0.4) - w.height(3.0, 1.0, 0.4)).abs() < 1e-6);
    }

    #[test]
    fn the_analytic_slope_matches_finite_differences_and_the_normal_leans_downhill() {
        let w = Waves::rough();
        for (x, z, t) in [(1.0, 2.0, 0.3), (-7.5, 4.1, 2.2), (30.0, -12.0, 9.0)] {
            let e = 1e-3;
            let (sx, sz) = w.slope(x, z, t);
            let nx = (w.height(x + e, z, t) - w.height(x - e, z, t)) / (2.0 * e);
            let nz = (w.height(x, z + e, t) - w.height(x, z - e, t)) / (2.0 * e);
            assert!((sx - nx).abs() < 2e-3 && (sz - nz).abs() < 2e-3, "({sx},{sz}) vs ({nx},{nz})");
            let n = w.normal(x, z, t);
            assert!((n.len() - 1.0).abs() < 1e-5 && n.y > 0.0);
            // where the surface rises toward +x the normal tips toward -x
            assert!(n.x * sx <= 1e-6);
        }
    }

    #[test]
    fn animating_the_water_moves_the_mesh_and_its_normals() {
        let mut s = Scene::default();
        let node = s.add_water_waves(-2.0, 100.0, [0.1, 0.3, 0.4], 0.5, Waves::rough(), 40);
        assert_eq!(s.water_level, Some(-2.0));
        let mesh = s.nodes[node].mesh;
        let w = s.waves.clone().unwrap();
        s.animate_water(3.0);
        let mut flat_normals = 0;
        for v in &s.meshes[mesh].vertices {
            assert!((v.pos.y - w.height(v.pos.x, v.pos.z, 3.0)).abs() < 1e-5, "vertex follows the wave function");
            assert!((v.normal.len() - 1.0).abs() < 1e-4);
            if v.normal.y > 0.9999 {
                flat_normals += 1;
            }
        }
        assert!(flat_normals < s.meshes[mesh].vertices.len() / 4, "most normals are tilted");
        let before: Vec<f32> = s.meshes[mesh].vertices.iter().map(|v| v.pos.y).collect();
        s.animate_water(3.5);
        let moved = s.meshes[mesh].vertices.iter().zip(&before).filter(|(v, b)| (v.pos.y - **b).abs() > 1e-3).count();
        assert!(moved > before.len() / 2, "the surface moved with time");
        // the surface query agrees with the mesh and sits around the resting level
        let (x, z) = (5.0, -9.0);
        assert!((s.water_surface(x, z).unwrap() - (-2.0 + w.height(x, z, 3.5))).abs() < 1e-5);
        assert_eq!(Scene::default().water_surface(0.0, 0.0), None);
    }

    #[test]
    fn water_without_waves_stays_flat() {
        let mut s = Scene::default();
        s.add_water(1.0, 50.0, [0.0; 3], 0.5);
        s.animate_water(4.0);
        assert_eq!(s.water_surface(3.0, 3.0), Some(1.0));
    }
}
