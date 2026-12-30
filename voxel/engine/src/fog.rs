//! Fog that lies on the ground. It drifts and thins with the wind, gathers over water, and fire burns a clearing in
//! it. It hides things from the eye and, through [`Physics::fog_between`], from your game's soldiers.
use crate::math::{Vec3, len, scale, sub};
use crate::matter::noise;
use crate::physics::Physics;
use crate::render::{Canvas, Iso};

/// The side of one square of the fog's grid, in voxels.
const GRID: f32 = 2.0;

#[derive(Clone, Debug)]
pub struct Fog {
    /// How much one voxel of fog hides. 0.03 is mist and 0.2 is a fog you lose people in.
    pub density: f32,
    /// It lies from the ground up to this height, thinning toward the top.
    pub top: f32,
    pub color: [u8; 3],
    min: [f32; 2],
    max: [f32; 2],
    wide: usize,
    deep: usize,
    /// How thick each square is: 1 is as thick as still air over dry ground makes it.
    cells: Vec<f32>,
    /// How far the wisps have travelled.
    drift: [f32; 2],
}

/// Smooth noise, 0 to 1.
fn wisp(x: f32, z: f32) -> f32 {
    let (i, k) = (x.floor() as i32, z.floor() as i32);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, w) = (ease(x - i as f32), ease(z - k as f32));
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    mix(mix(noise(i, k, 61), noise(i + 1, k, 61), u), mix(noise(i, k + 1, 61), noise(i + 1, k + 1, 61), u), w)
}

impl Fog {
    /// Fog over the patch from `min` to `max` (as `[x, z]`).
    pub fn new(density: f32, min: [f32; 2], max: [f32; 2], top: f32) -> Self {
        let wide = ((max[0] - min[0]) / GRID).ceil().max(1.0) as usize;
        let deep = ((max[1] - min[1]) / GRID).ceil().max(1.0) as usize;
        Fog { density, top, color: [196, 202, 212], min, max, wide, deep, cells: vec![1.0; wide * deep], drift: [0.0; 2] }
    }

    /// The grid's value at a point, blended, or `outside` beyond its edge.
    fn sample(&self, x: f32, z: f32, outside: f32) -> f32 {
        let (gx, gz) = ((x - self.min[0]) / GRID - 0.5, (z - self.min[1]) / GRID - 0.5);
        let (i, k) = (gx.floor(), gz.floor());
        let get = |i: f32, k: f32| {
            if i < 0.0 || k < 0.0 || i >= self.wide as f32 || k >= self.deep as f32 {
                outside
            } else {
                self.cells[k as usize * self.wide + i as usize]
            }
        };
        let (u, w) = (gx - i, gz - k);
        (get(i, k) * (1.0 - u) + get(i + 1.0, k) * u) * (1.0 - w) + (get(i, k + 1.0) * (1.0 - u) + get(i + 1.0, k + 1.0) * u) * w
    }

    /// How much a voxel of air at `p` hides.
    pub fn at(&self, p: Vec3) -> f32 {
        if p[1] >= self.top || p[0] < self.min[0] || p[2] < self.min[1] || p[0] > self.max[0] || p[2] > self.max[1] {
            return 0.0;
        }
        let high = (p[1] / self.top).max(0.0);
        let patch = wisp((p[0] - self.drift[0]) / 6.0, (p[2] - self.drift[1]) / 6.0);
        self.density * self.sample(p[0], p[2], 0.0) * (1.0 - high * high) * (0.25 + 1.5 * patch)
    }
}

impl Physics {
    pub(crate) fn step_fog(&mut self, dt: f32) {
        let Some(mut fog) = self.fog.take() else { return };
        let wind = self.wind_now();
        let speed = len([wind[0], 0.0, wind[2]]);
        // Wind tears it up and mixes dry air into it.
        let settled = 1.0 / (1.0 + speed / 8.0).powi(2);
        fog.drift = [fog.drift[0] + wind[0] * 0.5 * dt, fog.drift[1] + wind[2] * 0.5 * dt];
        let mut next = fog.cells.clone();
        for k in 0..fog.deep {
            for i in 0..fog.wide {
                let (x, z) = (fog.min[0] + (i as f32 + 0.5) * GRID, fog.min[1] + (k as f32 + 0.5) * GRID);
                // Carried by the wind: take what was upwind.
                let come = fog.sample(x - wind[0] * 0.5 * dt, z - wind[2] * 0.5 * dt, settled);
                let over_water = self.water.as_ref().is_some_and(|w| w.surface(x as i32, z as i32).is_some());
                let target = settled * if over_water { 1.8 } else { 1.0 };
                next[k * fog.wide + i] = come + (target - come) * (dt * (0.12 + speed * 0.01)).min(1.0);
            }
        }
        for flame in self.flames().step_by(3) {
            let reach = 6.0;
            let near = |v: f32, from: f32, n: usize| (((v - reach - from) / GRID).max(0.0) as usize)..((((v + reach - from) / GRID) + 1.0).max(0.0) as usize).min(n);
            for k in near(flame[2], fog.min[1], fog.deep) {
                for i in near(flame[0], fog.min[0], fog.wide) {
                    let d = (fog.min[0] + (i as f32 + 0.5) * GRID - flame[0]).hypot(fog.min[1] + (k as f32 + 0.5) * GRID - flame[2]);
                    next[k * fog.wide + i] *= 1.0 - (dt * 0.5 * (1.0 - d / reach).max(0.0)).min(0.5);
                }
            }
        }
        fog.cells = next;
        self.fog = Some(fog);
    }

    /// How much fog lies on the straight line from `a` to `b`: 0 is a clear view, above 1 is hard to see through.
    pub fn fog_between(&self, a: Vec3, b: Vec3) -> f32 {
        let Some(fog) = &self.fog else { return 0.0 };
        let along = sub(b, a);
        let long = len(along);
        let n = long.ceil().max(1.0) as usize;
        (0..n).map(|k| fog.at(crate::math::add(a, scale(along, (k as f32 + 0.5) / n as f32))) * long / n as f32).sum()
    }

    /// Lays the fog over a finished picture. Draw flames, smoke and rain after it if they should shine through.
    pub fn draw_fog(&self, iso: &Iso, canvas: &mut Canvas) {
        let Some(fog) = &self.fog else { return };
        // The way from anything toward the eye.
        let eye = [1.0, 2.0 * iso.step.1 / iso.rise, 1.0];
        canvas.veil(fog.color, |sx, sy, depth| {
            // Work back from the pixel and how near it is to the point of the world it shows.
            let across = (sx as f32 - iso.origin.0 - 4.0) / iso.step.0;
            let down = sy as f32 - iso.origin.1 - 4.0 - 0.5 * iso.rise + iso.step.1;
            let y = (depth * iso.step.1 - down) / (iso.step.1 + iso.rise);
            let (x, z) = ((depth - y + across) / 2.0, (depth - y - across) / 2.0);
            let climb = (fog.top - y).max(0.0) / eye[1];
            let step = climb / 5.0;
            let hidden: f32 = (0..5)
                .map(|k| {
                    let t = (k as f32 + 0.5) * step;
                    fog.at([x + eye[0] * t, y + eye[1] * t, z + eye[2] * t]) * step * len(eye)
                })
                .sum();
            1.0 - (-hidden).exp()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matter::Stuff;
    use crate::physics::Body;
    use crate::world::Voxels;

    fn world() -> Physics {
        let mut world = Physics::new(Voxels::new());
        world.gravity = [0.0; 3];
        world.fog = Some(Fog::new(0.1, [0.0, 0.0], [40.0, 20.0], 8.0));
        world
    }

    fn run(world: &mut Physics, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            world.step(1.0 / 60.0);
        }
    }

    #[test]
    fn fog_hides_the_far_side_until_a_wind_clears_it() {
        let mut world = world();
        let (a, b) = ([2.0, 2.0, 10.0], [38.0, 2.0, 10.0]);
        let still = world.fog_between(a, b);
        assert!(still > 1.5, "too thin: {still}");
        assert_eq!(world.fog_between([2.0, 9.0, 10.0], [38.0, 9.0, 10.0]), 0.0);
        world.wind = [30.0, 0.0, 0.0];
        run(&mut world, 5.0);
        let blown = world.fog_between(a, b);
        assert!(blown < still * 0.25, "still {still}, blown {blown}");
    }

    #[test]
    fn a_fire_burns_a_clearing_in_the_fog() {
        let mut world = world();
        world.materials.insert(1, Stuff { burns: 100.0, ..Stuff::WOOD });
        let mut logs = Voxels::new();
        for x in 0..3 {
            for z in 0..3 {
                logs.insert((x, 0, z), 1);
            }
        }
        let fire = world.add(Body::at(logs, [8.0, 0.0, 8.0], true));
        for x in 0..3 {
            for z in 0..3 {
                world.ignite(Some(fire), (x, 0, z));
            }
        }
        run(&mut world, 4.0);
        let near = world.fog_between([9.0, 2.0, 6.0], [9.0, 2.0, 13.0]);
        let far = world.fog_between([30.0, 2.0, 6.0], [30.0, 2.0, 13.0]);
        assert!(near < far * 0.5, "near {near}, far {far}");
    }
}
