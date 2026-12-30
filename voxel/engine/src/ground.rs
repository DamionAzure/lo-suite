//! The soft layer on top of the hard ground: grass that gets torn out to bare dirt, and snow that bodies sink into
//! and plough aside. The hard ground is at height 0 (static voxels at y = -1 in [`crate::physics::Physics`]); this is
//! a grid of one-voxel columns over it. Call [`Ground::update`] after each physics step.
//!
//! Grass wears by how far something heavy is dragged over it: a column's wear grows with sliding distance times the
//! load on it, and past `toughness` the grass comes out. A body resting or landing without sliding leaves it alone.
//! Snow has depth: whatever sits below the snow surface presses it down, and part of it is pushed to the sides.
use std::collections::BTreeSet;

use crate::math::{Vec3, add, len, scale};
use crate::physics::{Body, Physics};
use crate::render::{Canvas, Iso, Scene};

/// Snow never packs thinner than this (voxels), so a path still reads as snow.
const PACKED_SNOW: f32 = 0.25;
/// Most debris clumps kept; the oldest are dropped first.
const MAX_CLUMPS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Column {
    /// Snow depth in voxels; 0 where there is none.
    pub snow: f32,
    /// How much dragging this column has taken.
    pub wear: f32,
    /// The grass is gone.
    pub bare: bool,
    /// Soaked by water (1), drying out to 0. Wet grass tears much more easily.
    pub wet: f32,
    /// How near the grass is to catching (1 is alight), and how many seconds it has left to burn.
    pub heat: f32,
    pub flame: f32,
    /// Burnt to ash.
    pub burnt: bool,
}

/// A torn-up tuft or clod.
#[derive(Clone, Copy, Debug)]
pub struct Clump {
    pub pos: Vec3,
    pub vel: Vec3,
    pub color: [u8; 3],
}

pub struct Ground {
    min: (i32, i32),
    size: (usize, usize),
    columns: Vec<Column>,
    /// Snow depth each column started with, to cap how high ridges pile.
    fresh: f32,
    /// Wear at which grass comes out. Each column varies around it, so torn edges are ragged.
    pub toughness: f32,
    pub debris: Vec<Clump>,
    thrown: u32,
    clock: f32,
    since_fire: f32,
    lean: Vec3,
}

/// How long a tuft of grass burns, and how long beside a flame before it catches, seconds.
const GRASS_BURNS: f32 = 2.0;
const GRASS_CATCHES: f32 = 0.5;

/// A repeatable pseudo-random number in 0..1.
fn noise(a: i32, b: i32, c: u32) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77) ^ c.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    (h % 1000) as f32 / 1000.0
}

impl Ground {
    /// Columns from `min` (x, z) spanning `size`, grassy, under `snow` voxels of snow (0 for none).
    pub fn new(min: (i32, i32), size: (usize, usize), snow: f32) -> Self {
        let columns = vec![Column { snow, wear: 0.0, bare: false, wet: 0.0, heat: 0.0, flame: 0.0, burnt: false }; size.0 * size.1];
        Self { min, size, columns, fresh: snow, toughness: 6.0, debris: Vec::new(), thrown: 0, clock: 0.0, since_fire: 0.0, lean: [0.0; 3] }
    }

    fn index(&self, x: i32, z: i32) -> Option<usize> {
        let (i, k) = (x - self.min.0, z - self.min.1);
        (i >= 0 && k >= 0 && (i as usize) < self.size.0 && (k as usize) < self.size.1).then(|| k as usize * self.size.0 + i as usize)
    }

    pub fn column(&self, x: i32, z: i32) -> Option<&Column> { self.index(x, z).map(|i| &self.columns[i]) }

    /// Whether grass can burn here: it is there, dry and not under snow.
    fn dry(c: &Column) -> bool { !c.bare && !c.burnt && c.snow <= 0.0 && c.wet <= 0.1 }

    /// Sets the grass of a column alight.
    pub fn ignite(&mut self, x: i32, z: i32) {
        if let Some(i) = self.index(x, z) && Self::dry(&self.columns[i]) && self.columns[i].flame <= 0.0 {
            (self.columns[i].heat, self.columns[i].flame) = (1.0, GRASS_BURNS);
        }
    }

    fn warm(&mut self, x: i32, z: i32, seconds: f32) {
        let Some(i) = self.index(x, z) else { return };
        let c = &mut self.columns[i];
        if Self::dry(c) && c.flame <= 0.0 {
            c.heat += seconds / GRASS_CATCHES;
            if c.heat >= 1.0 {
                c.flame = GRASS_BURNS;
            }
        }
    }

    /// Fire in the grass: it creeps outward, runs downwind, sets light to what stands in it, and catches from it.
    fn burn(&mut self, world: &mut Physics, dt: f32) {
        // Burning things near the ground light the grass under them.
        let low: Vec<Vec3> = world.flames().filter(|p| p[1] < 1.6).collect();
        for p in low {
            for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                self.warm(p[0].floor() as i32 + dx, p[2].floor() as i32 + dz, dt * 0.5);
            }
        }
        // So does a fire arrow that has landed in it.
        for s in world.shots.iter().filter(|s| s.alight && s.stuck.is_some() && s.pos[1] < 1.0) {
            self.warm(s.pos[0].floor() as i32, s.pos[2].floor() as i32, dt);
        }
        let wind = world.wind_now();
        let windy = len([wind[0], 0.0, wind[2]]);
        let down = if windy > 1e-3 { [wind[0] / windy, 0.0, wind[2] / windy] } else { [0.0; 3] };
        let alight: Vec<usize> = (0..self.columns.len()).filter(|&i| self.columns[i].flame > 0.0).collect();
        let mut warm = Vec::new();
        for i in alight {
            let (x, z) = (self.min.0 + (i % self.size.0) as i32, self.min.1 + (i / self.size.0) as i32);
            let c = &mut self.columns[i];
            c.flame -= dt;
            if c.wet > 0.1 || c.snow > 0.0 {
                (c.flame, c.heat) = (0.0, 0.0);
                continue;
            }
            if c.flame <= 0.0 {
                (c.burnt, c.heat) = (true, 0.0);
                continue;
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let along = dx as f32 * down[0] + dz as f32 * down[2];
                let blown = if along > 0.3 { 1.0 + (windy / 30.0).min(2.0) } else if along < -0.3 { (1.0 - windy / 50.0).max(0.2) } else { 1.0 };
                warm.push((x + dx, z + dz, dt * blown * (0.3 + noise(x + dx, z + dz, 41))));
            }
            if windy > 15.0 {
                // Sparks jump ahead.
                let far = 1.5 + (windy / 40.0).min(1.5);
                warm.push(((x as f32 + 0.5 + down[0] * far).floor() as i32, (z as f32 + 0.5 + down[2] * far).floor() as i32, dt * 0.5));
            }
            for y in [0.5, 1.5] {
                world.heat_at([x as f32 + 0.5, y, z as f32 + 0.5], dt);
            }
        }
        for (x, z, seconds) in warm {
            self.warm(x, z, seconds);
        }
    }

    /// The columns a body covers near the ground, each with the height of its underside there.
    fn footprint(&self, body: &Body) -> Vec<(i32, i32, f32)> {
        let axes = body.axes();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for &c in body.voxels.keys() {
            let p = body.to_world([c.0 as f32 + 0.5, c.1 as f32 + 0.5, c.2 as f32 + 0.5], &axes);
            for k in 0..3 {
                lo[k] = lo[k].min(p[k] - 0.87);
                hi[k] = hi[k].max(p[k] + 0.87);
            }
        }
        let reach = (self.fresh + 2.0).min(hi[1]);
        let mut out = Vec::new();
        if lo[1] > reach {
            return out;
        }
        for x in lo[0].floor() as i32..=hi[0].floor() as i32 {
            for z in lo[2].floor() as i32..=hi[2].floor() as i32 {
                let Some(i) = self.index(x, z) else { continue };
                let top = self.columns[i].snow.max(0.2);
                let mut y = 0.08;
                while y <= top {
                    let q = body.to_local([x as f32 + 0.5, y, z as f32 + 0.5], &axes);
                    if body.voxels.contains_key(&(q[0].floor() as i32, q[1].floor() as i32, q[2].floor() as i32)) {
                        out.push((x, z, y - 0.08));
                        break;
                    }
                    y += 0.2;
                }
            }
        }
        out
    }

    /// Marks the ground under every moving body, and moves the flying clumps.
    pub fn update(&mut self, world: &mut Physics, dt: f32) {
        // Water soaks the ground it stands on and melts the snow there.
        for k in 0..self.size.1 {
            for i in 0..self.size.0 {
                let (x, z) = (self.min.0 + i as i32, self.min.1 + k as i32);
                let under = world.water.as_ref().and_then(|w| w.surface(x, z)).is_some_and(|level| level < 2.5);
                let c = &mut self.columns[k * self.size.0 + i];
                if under {
                    c.wet = 1.0;
                    c.snow = (c.snow - 1.5 * dt).max(0.0);
                } else {
                    c.wet = (c.wet - 0.02 * dt).max(0.0);
                }
            }
        }
        self.clock += dt;
        self.lean = scale(world.wind, 0.02);
        // Rain soaks in where it lands, and eats at snow.
        for &p in world.rain.iter().flat_map(|r| &r.landed) {
            if p[1] < 0.5 && let Some(i) = self.index(p[0].floor() as i32, p[2].floor() as i32) {
                let c = &mut self.columns[i];
                c.wet = (c.wet + 0.07).min(1.0);
                c.snow = (c.snow - 0.015).max(0.0);
            }
        }
        self.since_fire += dt;
        while self.since_fire >= 0.1 {
            self.since_fire -= 0.1;
            self.burn(world, 0.1);
        }
        for bi in 0..world.bodies.len() {
            let body = &world.bodies[bi];
            if body.anchored || body.voxels.is_empty() {
                continue;
            }
            let cover = self.footprint(body);
            if cover.is_empty() {
                continue;
            }
            let under: BTreeSet<(i32, i32)> = cover.iter().map(|&(x, z, _)| (x, z)).collect();
            let load = (body.mass() / cover.len() as f32).clamp(0.5, 8.0);
            let mut pushed = 0.0;
            for &(x, z, h) in &cover {
                let Some(i) = self.index(x, z) else { continue };
                let v = body.velocity_at([x as f32 + 0.5, h, z as f32 + 0.5]);
                let speed = (v[0] * v[0] + v[2] * v[2]).sqrt();
                if self.columns[i].snow > 0.0 {
                    let pressed = h.max(PACKED_SNOW);
                    let removed = self.columns[i].snow - pressed;
                    if removed > 0.05 {
                        self.columns[i].snow = pressed;
                        pushed += removed;
                        self.ridge((x, z), v, removed * 0.6, &under);
                    }
                } else if h <= 0.25 && speed > 0.4 {
                    self.columns[i].wear += speed * dt * load;
                    let soft = if self.columns[i].wet > 0.0 { 0.35 } else { 1.0 };
                    let limit = self.toughness * soft * (0.4 + 1.2 * noise(x, z, 1));
                    if !self.columns[i].bare && self.columns[i].wear > limit {
                        self.columns[i].bare = true;
                        self.tear(x, z, v);
                    }
                }
            }
            if pushed > 0.0 {
                // Ploughing snow costs speed.
                let keep = 1.0 - (pushed / world.bodies[bi].mass().max(1.0)).min(0.15);
                let b = &mut world.bodies[bi];
                b.vel = scale(b.vel, keep);
                b.ang = scale(b.ang, keep);
            }
        }
        let g = world.gravity;
        for c in &mut self.debris {
            if c.pos[1] > 0.0 || c.vel[1] > 0.0 {
                c.vel = add(c.vel, scale(g, dt));
                c.pos = add(c.pos, scale(c.vel, dt));
                if c.pos[1] <= 0.0 {
                    c.pos[1] = 0.0;
                    c.vel = [0.0; 3];
                }
            }
        }
        // A clump is only seen in flight; where it came from stays bare.
        self.debris.retain(|c| c.pos[1] > 0.0 || c.vel[1] > 0.0);
    }

    /// Heaps `amount` of snow on the first column to one side of the motion that the body is not on.
    fn ridge(&mut self, (x, z): (i32, i32), v: Vec3, amount: f32, under: &BTreeSet<(i32, i32)>) {
        let flat = len([v[0], 0.0, v[2]]);
        let across = if flat > 0.1 { (-v[2] / flat, v[0] / flat) } else { (0.0, 1.0) };
        let side = if noise(x, z, 2) < 0.5 { 1.0 } else { -1.0 };
        for step in 1..8 {
            for s in [side, -side] {
                let tx = (x as f32 + 0.5 + across.0 * s * step as f32).floor() as i32;
                let tz = (z as f32 + 0.5 + across.1 * s * step as f32).floor() as i32;
                if under.contains(&(tx, tz)) {
                    continue;
                }
                if let Some(i) = self.index(tx, tz) {
                    let cap = self.fresh + 1.25;
                    self.columns[i].snow = (self.columns[i].snow + amount).min(cap);
                    return;
                }
            }
        }
    }

    /// Throws up a few tufts and clods where the grass came out.
    fn tear(&mut self, x: i32, z: i32, v: Vec3) {
        for k in 0..2 {
            self.thrown = self.thrown.wrapping_add(1);
            let n = self.thrown;
            let color = if k == 0 { [96, 160, 62] } else { [122, 86, 52] };
            let spread = |seed| (noise(x, z, n.wrapping_add(seed)) - 0.5) * 8.0;
            let vel = [v[0] * 0.3 + spread(11), 6.0 + noise(x, z, n) * 8.0, v[2] * 0.3 + spread(23)];
            self.debris.push(Clump { pos: [x as f32 + 0.5, 0.1, z as f32 + 0.5], vel, color });
        }
        if self.debris.len() > MAX_CLUMPS {
            self.debris.drain(..self.debris.len() - MAX_CLUMPS);
        }
    }

    /// The ground as cubes: grass, bare earth sunk a little, or snow at its current depth.
    pub fn draw(&self, scene: &mut Scene) {
        for k in 0..self.size.1 {
            for i in 0..self.size.0 {
                let (x, z) = (self.min.0 + i as i32, self.min.1 + k as i32);
                let c = self.columns[k * self.size.0 + i];
                let speck = noise(x, z, 3);
                let (y, color) = if c.burnt {
                    (-1.1, if speck < 0.15 { [96, 62, 44] } else if speck < 0.5 { [52, 46, 42] } else { [40, 36, 34] })
                } else if c.snow > 0.0 {
                    let color = if c.snow < self.fresh * 0.6 {
                        [176, 192, 220]
                    } else if c.snow > self.fresh + 0.3 {
                        [250, 252, 255]
                    } else {
                        [224, 230, 240]
                    };
                    (c.snow - 1.0, color)
                } else if c.bare {
                    let deep = c.wear > self.toughness * 4.0;
                    let color = if deep { [92, 62, 40] } else if speck < 0.3 { [138, 100, 62] } else { [120, 85, 52] };
                    (if deep { -1.5 } else { -1.25 }, color)
                } else {
                    (-1.0, if speck < 0.25 { [78, 124, 56] } else { [68, 110, 52] })
                };
                // Wet ground is darker: mud where it is bare.
                let color = if c.wet > 0.0 { color.map(|v: u8| (v as f32 * (1.0 - 0.3 * c.wet)) as u8) } else { color };
                scene.add_cell([x as f32, y, z as f32], color, None);
            }
        }
    }

    /// Draws the clumps, and any grass fire, as small specks over a finished picture.
    pub fn draw_debris(&self, iso: &Iso, canvas: &mut Canvas) {
        for c in &self.debris {
            let (x, y) = iso.project(c.pos);
            canvas.line((x + 3, y + 3), (x + 4, y + 3), c.color);
        }
        for (i, c) in self.columns.iter().enumerate().filter(|(_, c)| c.flame > 0.0) {
            let (x, z) = (self.min.0 + (i % self.size.0) as i32, self.min.1 + (i / self.size.0) as i32);
            for k in 0..2 {
                let rise = (self.clock * 2.3 + noise(x, z, 50 + k)).fract();
                let height = rise * 1.6 * (c.flame / GRASS_BURNS).max(0.4);
                let at = add([x as f32 + noise(x, z, 60 + k), height, z as f32 + noise(x, z, 70 + k)], scale(self.lean, height));
                let color = if rise < 0.35 { [255, 222, 86] } else if rise < 0.7 { [252, 140, 28] } else { [196, 64, 22] };
                canvas.speck(iso.dot(at), at[0] + at[1] + at[2] + 0.6, color, 0.95);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Voxels;

    fn world_with_log() -> (Physics, usize) {
        let mut floor = Voxels::new();
        for x in -4..40 {
            for z in -4..16 {
                floor.insert((x, -1, z), 1);
            }
        }
        let mut log = Voxels::new();
        for x in 0..6 {
            for y in 0..2 {
                for z in 0..2 {
                    log.insert((x, y, z), 1);
                }
            }
        }
        let mut world = Physics::new(floor);
        world.gravity = [0.0, -39.24, 0.0];
        let id = world.add(Body::at(log, [2.0, 0.0, 4.0], false));
        (world, id)
    }

    fn run(world: &mut Physics, ground: &mut Ground, log: usize, speed: f32) {
        for _ in 0..60 {
            if speed > 0.0 {
                world.bodies[log].vel[0] = speed;
            }
            world.step(1.0 / 60.0);
            ground.update(world, 1.0 / 60.0);
        }
    }

    #[test]
    fn grass_fire_runs_downwind_and_not_over_snow_or_wet_ground() {
        let mut world = Physics::new(Voxels::new());
        world.wind = [40.0, 0.0, 0.0];
        let mut ground = Ground::new((0, 0), (30, 9), 0.0);
        let mut snow = Ground::new((0, 0), (30, 9), 1.0);
        ground.ignite(8, 4);
        snow.ignite(8, 4);
        for z in 0..9 {
            let i = ground.index(20, z).unwrap();
            ground.columns[i].wet = 1.0;
            let i = ground.index(21, z).unwrap();
            ground.columns[i].bare = true;
            let i = ground.index(19, z).unwrap();
            ground.columns[i].bare = true;
        }
        for _ in 0..600 {
            world.step(1.0 / 60.0);
            ground.update(&mut world, 1.0 / 60.0);
            snow.update(&mut world, 1.0 / 60.0);
        }
        assert!(ground.column(17, 4).unwrap().burnt, "it did not run downwind");
        assert!(!ground.column(25, 4).unwrap().burnt, "it crossed the break");
        assert!(snow.column(9, 4).unwrap().flame <= 0.0 && !snow.column(8, 4).unwrap().burnt);
    }

    #[test]
    fn resting_leaves_grass_but_dragging_tears_it() {
        let (mut world, log) = world_with_log();
        let mut ground = Ground::new((0, 0), (36, 12), 0.0);
        run(&mut world, &mut ground, log, 0.0);
        assert!(ground.columns.iter().all(|c| !c.bare));
        run(&mut world, &mut ground, log, 12.0);
        assert!(ground.column(12, 4).unwrap().bare, "no bare earth where the log passed");
        assert!(!ground.column(12, 10).unwrap().bare, "grass gone where nothing went");
        assert!(!ground.debris.is_empty());
    }

    #[test]
    fn dragging_through_snow_leaves_a_trench_with_ridges() {
        let (mut world, log) = world_with_log();
        let mut ground = Ground::new((0, 0), (36, 12), 1.5);
        run(&mut world, &mut ground, log, 12.0);
        assert!(ground.column(12, 4).unwrap().snow < 0.6, "no trench");
        let beside = (0..12).map(|z| ground.column(12, z).unwrap().snow).fold(0.0f32, f32::max);
        assert!(beside > 1.6, "no snow pushed aside: highest {beside}");
        assert!(ground.column(30, 10).unwrap().snow == 1.5);
    }
}
