//! Liquid as particles. Each drop falls, squeezes its neighbours apart (double density relaxation, Clavet et al.
//! 2005), runs round static voxels and bodies, and is drawn as a particle. Bodies float on the level the drops make.
use crate::math::{Vec3, add, dot, len, mul, scale, sub};
use crate::physics::{Body, penetration};
use crate::render::{Canvas, Iso};
use crate::world::Voxels;
use std::collections::HashMap;

/// How far a drop reaches its neighbours, in voxels.
const REACH: f32 = 1.2;
/// The crowding a drop is content with, and how hard it pushes when more or less crowded.
const REST: f32 = 2.6;
const STIFF: f32 = 600.0;
const NEAR_STIFF: f32 = 800.0;
const SUBSTEP: f32 = 1.0 / 120.0;
const FASTEST: f32 = 30.0;
/// The mass of one drop, counting a voxel of wood as 1: water is 1.6 and there are about 4.6 drops to a voxel.
const DROP_MASS: f32 = 0.35;
/// The fastest the wind drags the surface along, as a share of its own speed.
const DRIFT: f32 = 0.12;
/// How far sideways a body looks for open water round it, in columns.
const AROUND: i32 = 3;

#[derive(Clone, Copy, Debug)]
pub struct Drop {
    pub pos: Vec3,
    pub vel: Vec3,
}

/// All the liquid in a world. Put it in [`crate::physics::Physics::water`] and it is stepped with everything else.
#[derive(Clone, Debug, Default)]
pub struct Water {
    pub drops: Vec<Drop>,
    /// For each column: the height of the water and how fast it is moving.
    columns: HashMap<(i32, i32), (f32, Vec3)>,
    /// Seconds the water has been moving, to roll the waves along.
    clock: f32,
}

fn cell(p: Vec3, size: f32) -> (i32, i32, i32) {
    ((p[0] / size).floor() as i32, (p[1] / size).floor() as i32, (p[2] / size).floor() as i32)
}

impl Water {
    pub fn new() -> Self { Self::default() }

    /// Adds one drop: call it every frame for a spring or a spout.
    pub fn pour(&mut self, pos: Vec3, vel: Vec3) { self.drops.push(Drop { pos, vel }); }

    /// Fills a box with still water.
    pub fn fill(&mut self, min: Vec3, max: Vec3) {
        let gap = 0.6;
        let count = |k: usize| ((max[k] - min[k]) / gap).floor() as i32;
        for x in 0..count(0) {
            for y in 0..count(1) {
                for z in 0..count(2) {
                    // A tiny stagger, so that the drops do not stand in perfect columns.
                    let nudge = 0.03 * ((x * 7 + y * 3 + z * 5) % 5 - 2) as f32;
                    let at = [x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5];
                    self.pour(add(add(min, scale(at, gap)), [nudge, 0.0, -nudge]), [0.0; 3]);
                }
            }
        }
    }

    /// Whether there is water standing in this column, and how high it comes.
    pub fn surface(&self, x: i32, z: i32) -> Option<f32> { self.columns.get(&(x, z)).map(|c| c.0) }

    /// Every column with water in it, and how high it stands.
    pub(crate) fn levels(&self) -> impl Iterator<Item = ((i32, i32), f32)> + '_ { self.columns.iter().map(|(&at, c)| (at, c.0)) }

    /// How deep `p` is under the water: the pressure on it, as a depth in voxels. 0 out of the water.
    pub fn pressure(&self, p: Vec3) -> f32 { self.surface(p[0].floor() as i32, p[2].floor() as i32).map_or(0.0, |level| (level - p[1]).max(0.0)) }

    /// The water level and flow that something at `p` feels. A floating body pushes the drops out from under itself,
    /// so this looks at the columns round it too, but not through a wall.
    pub fn level(&self, p: Vec3, statics: &Voxels) -> Option<(f32, Vec3)> {
        let (cx, _, cz) = cell(p, 1.0);
        let mut best = self.columns.get(&(cx, cz)).copied();
        for dx in -AROUND..=AROUND {
            for dz in -AROUND..=AROUND {
                if best.is_some_and(|b| b.0 >= p[1] + 0.5) {
                    return best;
                }
                let Some(&found) = self.columns.get(&(cx + dx, cz + dz)) else { continue };
                if best.is_some_and(|b| b.0 >= found.0) {
                    continue;
                }
                let steps = dx.abs().max(dz.abs());
                let walled = (1..=steps).any(|s| {
                    let t = s as f32 / steps as f32;
                    let q = [p[0] + dx as f32 * t, p[1], p[2] + dz as f32 * t];
                    statics.contains_key(&cell(q, 1.0))
                });
                if !walled {
                    best = Some(found);
                }
            }
        }
        best
    }

    pub fn step(&mut self, dt: f32, gravity: Vec3, wind: Vec3, statics: &Voxels, bodies: &mut [Body]) {
        let n = (dt / SUBSTEP - 0.01).ceil().max(1.0) as usize;
        for _ in 0..n {
            self.substep(dt / n as f32, gravity, wind, statics, bodies);
        }
        self.drops.retain(|d| d.pos[1] > -32.0);
        self.survey();
    }

    fn substep(&mut self, h: f32, gravity: Vec3, wind: Vec3, statics: &Voxels, bodies: &mut [Body]) {
        let before: Vec<Vec3> = self.drops.iter().map(|d| d.pos).collect();
        for d in &mut self.drops {
            d.vel = add(d.vel, scale(gravity, h));
            d.pos = add(d.pos, scale(d.vel, h));
        }
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
        for (i, d) in self.drops.iter().enumerate() {
            grid.entry(cell(d.pos, REACH)).or_default().push(i);
        }
        let mut near: Vec<(usize, f32, Vec3)> = Vec::new();
        let mut lonely = vec![false; self.drops.len()];
        let mut skin = vec![false; self.drops.len()];
        self.clock += h;
        for i in 0..self.drops.len() {
            let at = self.drops[i].pos;
            let c = cell(at, REACH);
            near.clear();
            let (mut density, mut close) = (0.0, 0.0);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        for &j in grid.get(&(c.0 + dx, c.1 + dy, c.2 + dz)).into_iter().flatten() {
                            let away = sub(self.drops[j].pos, at);
                            let r = len(away);
                            if j == i || r >= REACH || r < 1e-5 {
                                continue;
                            }
                            let q = 1.0 - r / REACH;
                            density += q * q;
                            close += q * q * q;
                            near.push((j, q, scale(away, 1.0 / r)));
                        }
                    }
                }
            }
            lonely[i] = density < 0.4;
            skin[i] = density < 1.8;
            // Mostly pushing, with a little pull to hold a stream together.
            let push = STIFF * (density - REST).max(-0.4);
            let near_push = NEAR_STIFF * close;
            let mut own = [0.0; 3];
            for &(j, q, dir) in &near {
                let d = scale(dir, h * h * (push * q + near_push * q * q) * 0.5);
                self.drops[j].pos = add(self.drops[j].pos, d);
                own = sub(own, d);
            }
            self.drops[i].pos = add(self.drops[i].pos, own);
        }
        let solid = |p: Vec3| statics.contains_key(&cell(p, 1.0));
        let windy = len([wind[0], 0.0, wind[2]]);
        let along = if windy > 1e-3 { [wind[0] / windy, 0.0, wind[2] / windy] } else { [0.0; 3] };
        for (i, d) in self.drops.iter_mut().enumerate() {
            for b in bodies.iter_mut() {
                if b.voxels.is_empty() || len(sub(d.pos, b.pos)) > b.reach() {
                    continue;
                }
                let axes = b.axes();
                if let Some((n, depth)) = penetration(&b.voxels, b.to_local(d.pos, &axes)) {
                    let out = scale(mul(&axes, n), depth.min(FASTEST * h));
                    // A wheel on a shaft feels the drops it turns aside: their weight and their blows. (Loose
                    // bodies ride on the water level instead.)
                    if b.shaft.is_some() {
                        b.push(d.pos, scale(out, -DROP_MASS / h));
                    }
                    d.pos = add(d.pos, out);
                }
            }
            // No drop moves further in one substep than the fastest speed allows, so none can jump a wall.
            let step = sub(d.pos, before[i]);
            let far = len(step);
            if far > FASTEST * h {
                d.pos = add(before[i], scale(step, FASTEST * h / far));
            }
            // Then walk there one axis at a time, stopping short of anything solid.
            if !solid(before[i]) {
                let mut at = before[i];
                for k in 0..3 {
                    let mut next = at;
                    next[k] = d.pos[k];
                    if !solid(next) {
                        at = next;
                    }
                }
                d.pos = at;
            } else if let Some((n, depth)) = penetration(statics, d.pos) {
                d.pos = add(d.pos, scale(n, depth));
            }
            d.vel = scale(sub(d.pos, before[i]), 1.0 / h);
            let speed = dot(d.vel, d.vel).sqrt();
            if speed > FASTEST {
                d.vel = scale(d.vel, FASTEST / speed);
            }
            // Spray on its own is carried off by the wind.
            if lonely[i] {
                d.vel = add(d.vel, scale(sub(wind, d.vel), (0.6 * h).min(1.0)));
            } else if skin[i] && windy > 0.0 && !(1..=4).any(|k| solid(sub(d.pos, scale(along, k as f32)))) {
                // Wind drags the surface along, harder in some places than others, and that raises waves. A wall
                // close upwind leaves a calm behind it.
                let ripple = 1.0 + 0.9 * (dot(d.pos, along) * 0.9 - self.clock * 7.0).sin();
                // Water only ever drifts at a fraction of the wind's speed, however shallow it is.
                let past = (DRIFT * windy - dot(d.vel, along)).max(0.0);
                d.vel = add(d.vel, scale(along, (past * ripple).min(12.0) * h));
            }
        }
    }

    /// Works out how high the water stands in each column: from the lowest drop up to the first real gap.
    fn survey(&mut self) {
        let mut found: HashMap<(i32, i32), Vec<(f32, Vec3)>> = HashMap::new();
        for d in &self.drops {
            let c = cell(d.pos, 1.0);
            found.entry((c.0, c.2)).or_default().push((d.pos[1], d.vel));
        }
        self.columns = found
            .into_iter()
            .map(|(at, mut drops)| {
                drops.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (mut top, mut flow, mut n) = (drops[0].0, [0.0; 3], 0.0);
                for (y, vel) in drops {
                    if y - top > REACH {
                        break;
                    }
                    top = y;
                    flow = add(flow, vel);
                    n += 1.0;
                }
                (at, (top + 0.3, scale(flow, 1.0 / n)))
            })
            .collect();
    }

    /// Draws every drop as a particle over a finished picture, hidden where something nearer is in the way. Fast
    /// drops foam white.
    pub fn draw(&self, iso: &Iso, canvas: &mut Canvas) {
        let mut order: Vec<&Drop> = self.drops.iter().collect();
        order.sort_by(|a, b| (a.pos[0] + a.pos[1] + a.pos[2]).total_cmp(&(b.pos[0] + b.pos[1] + b.pos[2])));
        for d in order {
            let foam = ((len(d.vel) - 9.0) / 14.0).clamp(0.0, 0.75);
            let shade = ((d.pos[1] * 0.4).clamp(0.0, 1.0) * 30.0) as u8;
            let color = [50 + shade, 120 + shade, 205 + shade].map(|c| c as f32 + (240.0 - c as f32) * foam);
            let depth = d.pos[0] + d.pos[1] + d.pos[2] + 0.4;
            canvas.speck(iso.dot(d.pos), depth, color.map(|c| c as u8), 0.75);
        }
    }
}

#[cfg(test)]
mod air_and_pressure {
    use crate::matter::Stuff;
    use crate::physics::Physics;
    use crate::water::Water;
    use crate::world::Voxels;

    /// A trough `long` by 4, with walls `high`.
    fn trough(long: i32, high: i32) -> Voxels {
        let mut v = Voxels::new();
        for x in -1..=long {
            for z in -1..=4 {
                v.insert((x, -1, z), 1);
                if x == -1 || x == long || z == -1 || z == 4 {
                    for y in 0..high {
                        v.insert((x, y, z), 1);
                    }
                }
            }
        }
        v
    }

    fn run(world: &mut Physics, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            world.step(1.0 / 60.0);
        }
    }

    #[test]
    fn wind_piles_water_up_downwind() {
        let mut world = Physics::new(trough(20, 8));
        world.gravity = [0.0, -39.24, 0.0];
        let mut water = Water::new();
        water.fill([0.0; 3], [20.0, 2.5, 4.0]);
        world.water = Some(water);
        world.wind = [60.0, 0.0, 0.0];
        // The wall upwind would keep the wind off a shallow trough, so look past its lee.
        run(&mut world, 3.0);
        let mean = |from: i32| {
            let w = world.water.as_ref().unwrap();
            let count = w.drops.iter().filter(|d| d.pos[0] >= from as f32 && d.pos[0] < from as f32 + 5.0).count();
            count as f32
        };
        println!("upwind {} downwind {}", mean(0), mean(15));
        assert!(mean(15) > mean(0) * 1.3);
    }

    #[test]
    fn deeper_water_squirts_further() {
        let throw = |depth: f32| {
            let mut statics = trough(4, 12);
            for x in -1..40 {
                for z in -1..=4 {
                    statics.insert((x, -12, z), 1);
                }
            }
            for z in 1..3 {
                statics.remove(&(4, 0, z));
            }
            let mut world = Physics::new(statics);
            world.gravity = [0.0, -39.24, 0.0];
            let mut water = Water::new();
            water.fill([0.0; 3], [4.0, depth, 4.0]);
            world.water = Some(water);
            run(&mut world, 0.5);
            let out: Vec<f32> = world.water.unwrap().drops.iter().filter(|d| d.pos[0] > 5.2 && d.pos[1] > -2.0).map(|d| d.vel[0]).collect();
            (out.iter().sum::<f32>() / out.len().max(1) as f32, out.len())
        };
        let (shallow, deep) = (throw(2.0), throw(9.0));
        println!("jet speed and drops: shallow {shallow:?} deep {deep:?}");
        assert!(deep.0 > shallow.0 * 1.2);
    }

    #[test]
    fn a_bank_bursts_when_the_water_is_too_deep() {
        for (depth, bursts) in [(3.0, false), (8.0, true)] {
            let mut world = Physics::new(trough(4, 12));
            world.materials.insert(1, Stuff::EARTH);
            world.gravity = [0.0, -39.24, 0.0];
            let mut water = Water::new();
            water.fill([0.0; 3], [4.0, depth, 4.0]);
            world.water = Some(water);
            let whole = world.statics.len();
            run(&mut world, 1.0);
            assert_eq!(world.statics.len() < whole, bursts, "depth {depth}");
        }
    }
}
