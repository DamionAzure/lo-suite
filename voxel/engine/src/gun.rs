//! Black powder: the smoke and flash of a discharge, and the flintlock that sets it off. Smoke is made of puffs that
//! swell and thin and ride the wind, so a volley leaves a bank that hides the far side until it blows away.
use crate::math::{Vec3, add, len, scale, sub};
use crate::matter::noise;
use crate::physics::Physics;
use crate::render::{Canvas, Iso};

const MAX_PUFFS: usize = 3000;
/// How quickly smoke takes up the speed of the air round it, per second.
const SMOKE_DRAG: f32 = 2.6;
/// Seconds from the pull of a flintlock's trigger to the main charge going off.
const LOCK_TIME: f32 = 0.1;

#[derive(Clone, Copy, Debug)]
pub struct Puff {
    pub pos: Vec3,
    pub vel: Vec3,
    /// Radius in voxels when new; it swells as it ages.
    pub size: f32,
    pub age: f32,
    pub life: f32,
    pub shade: u8,
}

impl Puff {
    pub fn radius(&self) -> f32 { self.size * (1.0 + 0.9 * self.age.sqrt()) }

    /// How much it hides, from 0 to 1.
    pub fn thickness(&self) -> f32 { 0.45 * (1.0 - self.age / self.life).max(0.0) }
}

#[derive(Clone, Copy, Debug)]
pub struct Flash {
    pub pos: Vec3,
    pub dir: Vec3,
    pub size: f32,
    pub age: f32,
}

impl Physics {
    /// A loose puff of smoke or dust.
    pub fn puff(&mut self, pos: Vec3, vel: Vec3, size: f32, life: f32, shade: u8) {
        if self.smoke.len() >= MAX_PUFFS {
            self.smoke.remove(0);
        }
        self.smoke.push(Puff { pos, vel, size, age: 0.0, life, shade });
    }

    /// Powder going off at `muzzle`, pointing `dir`: a tongue of flame and a cloud of smoke. A `charge` of 1 is a
    /// musket and about 10 a cannon. It throws no shot; use [`Physics::fire_from`] for that.
    pub fn discharge(&mut self, muzzle: Vec3, dir: Vec3, charge: f32) {
        let dir = scale(dir, 1.0 / len(dir).max(1e-6));
        let big = charge.max(0.1).powf(0.2);
        let count = (18.0 * charge.max(0.1).powf(0.45)) as i32;
        let seed = (muzzle[0] * 13.0 + muzzle[2] * 29.0 + self.time * 97.0) as i32;
        for k in 0..count {
            let r = |s| noise(seed, k, s) - 0.5;
            let out = noise(seed, k, 4);
            let vel = add(scale(dir, (2.0 + 30.0 * out) * big), [r(1) * 7.0 * big, r(2) * 5.0 * big, r(3) * 7.0 * big]);
            let size = (0.7 + 0.6 * noise(seed, k, 5)) * big;
            let life = (3.0 + 2.5 * noise(seed, k, 6)) * big.sqrt();
            let shade = (135.0 + 100.0 * noise(seed, k, 7)) as u8;
            self.puff(add(muzzle, scale(dir, out)), vel, size, life, shade);
        }
        self.flashes.push(Flash { pos: muzzle, dir, size: big, age: 0.0 });
    }

    pub(crate) fn step_smoke(&mut self, dt: f32) {
        let wind = self.wind_now();
        let take = 1.0 - (-SMOKE_DRAG * dt).exp();
        // Rain washes it out of the air.
        let ageing = dt * (1.0 + 1.3 * self.rain.as_ref().map_or(0.0, |r| r.rate));
        for (k, p) in self.smoke.iter_mut().enumerate() {
            p.age += ageing;
            // Smoke rises a little, and rolls: each puff wanders its own way.
            let wander = |s: f32| (p.age * 2.3 + k as f32 * s).sin() * 1.6;
            let air = add(wind, [wander(1.7), 1.6 + wander(2.9) * 0.5, wander(0.9)]);
            p.vel = add(p.vel, scale(sub(air, p.vel), take));
            let next = add(p.pos, scale(p.vel, dt));
            if self.statics.contains_key(&(next[0].floor() as i32, next[1].floor() as i32, next[2].floor() as i32)) {
                // It cannot go through a wall or the ground; it boils up instead.
                p.vel = [0.0, p.vel[1].abs().max(1.0), 0.0];
            } else {
                p.pos = next;
            }
        }
        self.smoke.retain(|p| p.age < p.life);
        for f in &mut self.flashes {
            f.age += dt;
        }
        self.flashes.retain(|f| f.age < 0.09);
    }

    /// How much smoke lies on the straight line from `a` to `b`: 0 is a clear view, above 1 is hard to see through.
    pub fn smoke_between(&self, a: Vec3, b: Vec3) -> f32 {
        let along = sub(b, a);
        let long = len(along).max(1e-6);
        let dir = scale(along, 1.0 / long);
        self.smoke
            .iter()
            .filter(|p| {
                let to = sub(p.pos, a);
                let t = crate::math::dot(to, dir).clamp(0.0, long);
                len(sub(to, scale(dir, t))) < p.radius()
            })
            .map(|p| p.thickness() * 0.2)
            .sum()
    }

    pub(crate) fn draw_smoke(&self, iso: &Iso, canvas: &mut Canvas) {
        let depth = |p: Vec3| p[0] + p[1] + p[2];
        let mut order: Vec<&Puff> = self.smoke.iter().collect();
        order.sort_by(|a, b| depth(a.pos).total_cmp(&depth(b.pos)));
        for p in order {
            let s = p.shade;
            let alpha = p.thickness() * (p.age * 25.0).min(1.0);
            canvas.blot(iso.dot(p.pos), p.radius() * 4.0, depth(p.pos) + 2.0 * p.radius(), [s, s, s.saturating_add(6)], alpha);
        }
        for f in &self.flashes {
            let fade = 1.0 - f.age / 0.09;
            let reach = 3.5 * f.size * fade.max(0.3);
            for k in 0..(22.0 * f.size) as i32 {
                let out = noise(k, 3, 21) * reach;
                let wide = out * 0.35 * f.size.min(1.6);
                let jitter = [noise(k, 1, 22) - 0.5, noise(k, 2, 23) - 0.5, noise(k, 4, 24) - 0.5];
                let at = add(f.pos, add(scale(f.dir, out), scale(jitter, wide)));
                let color = if out < reach * 0.35 { [255, 250, 214] } else if out < reach * 0.7 { [255, 208, 70] } else { [240, 120, 28] };
                canvas.speck(iso.dot(at), depth(at) + 3.0, color, 1.0);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    /// Being loaded: seconds still to go.
    Loading(f32),
    Ready,
    /// The pan has flashed and the charge is about to go.
    Sparked(f32),
}

/// What came of pulling the trigger.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    Fired,
    /// The pan flashed and nothing else: damp powder, or the priming blown away.
    Misfire,
    NotReady,
}

/// One flintlock: it takes a while to load, a moment to go off, and sometimes it does not.
#[derive(Clone, Copy, Debug)]
pub struct Flintlock {
    pub stage: Stage,
    /// Seconds to load.
    pub reload: f32,
    pulls: u32,
}

impl Flintlock {
    pub fn new(reload: f32) -> Self { Flintlock { stage: Stage::Ready, reload, pulls: 0 } }

    /// Pulls the trigger. `lock` is where the pan is. Strong wind makes a misfire likelier. When this says
    /// [`Pull::Fired`], the shot goes once [`Flintlock::update`] returns true, a tenth of a second later.
    pub fn pull(&mut self, world: &mut Physics, lock: Vec3) -> Pull {
        if self.stage != Stage::Ready {
            return Pull::NotReady;
        }
        self.pulls += 1;
        let wind = len(world.wind_now());
        for k in 0..3 {
            let drift = [(k as f32 - 1.0) * 2.0, 7.0 + k as f32 * 2.0, 1.5];
            world.puff(lock, drift, 0.25, 0.7, 225);
        }
        world.flashes.push(Flash { pos: lock, dir: [0.0, 1.0, 0.0], size: 0.35, age: 0.0 });
        let luck = noise((lock[0] * 8.0) as i32, (lock[2] * 8.0) as i32, self.pulls * 31 + (world.time * 60.0) as u32);
        // Wet priming will not take.
        let wet = match &world.rain {
            Some(rain) if world.open_sky(lock) => (rain.rate * 0.3).min(0.65),
            _ => 0.0,
        };
        if luck < ((0.04 + wind / 450.0).min(0.45) + wet).min(0.85) {
            // Prime it again.
            self.stage = Stage::Loading(self.reload * 0.4);
            return Pull::Misfire;
        }
        self.stage = Stage::Sparked(LOCK_TIME);
        Pull::Fired
    }

    /// Call every step. True on the step the main charge goes off.
    pub fn update(&mut self, dt: f32) -> bool {
        match self.stage {
            Stage::Sparked(left) if left <= dt => {
                self.stage = Stage::Loading(self.reload);
                true
            }
            Stage::Sparked(left) => {
                self.stage = Stage::Sparked(left - dt);
                false
            }
            Stage::Loading(left) => {
                self.stage = if left <= dt { Stage::Ready } else { Stage::Loading(left - dt) };
                false
            }
            Stage::Ready => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shot::Shot;
    use crate::world::Voxels;

    fn run(world: &mut Physics, seconds: f32) {
        for _ in 0..(seconds * 60.0).round() as usize {
            world.step(1.0 / 60.0);
        }
    }

    #[test]
    fn smoke_hangs_in_still_air_and_blows_away_in_a_wind() {
        let far = |wind: f32| {
            let mut world = Physics::new(Voxels::new());
            world.wind = [0.0, 0.0, wind];
            world.discharge([0.0, 5.0, 0.0], [1.0, 0.0, 0.0], 1.0);
            run(&mut world, 1.0);
            world.smoke.iter().map(|p| p.pos[2]).sum::<f32>() / world.smoke.len() as f32
        };
        assert!(far(0.0).abs() < 3.0);
        assert!(far(80.0) > 40.0);
        let mut world = Physics::new(Voxels::new());
        world.discharge([0.0, 5.0, 0.0], [1.0, 0.0, 0.0], 10.0);
        run(&mut world, 0.5);
        assert!(world.smoke_between([6.0, 5.0, -20.0], [6.0, 5.0, 20.0]) > 0.3, "the cannon smoke hides nothing");
        run(&mut world, 10.0);
        assert!(world.smoke.is_empty());
    }

    #[test]
    fn a_flintlock_goes_off_after_a_moment_and_then_must_be_loaded() {
        let mut world = Physics::new(Voxels::new());
        let mut lock = Flintlock::new(2.0);
        // Try places until the powder catches.
        let mut x = 0.0;
        while lock.pull(&mut world, [x, 1.0, 0.0]) != Pull::Fired {
            x += 1.0;
            lock.stage = Stage::Ready;
        }
        assert!(!lock.update(0.05));
        assert!(lock.update(0.06));
        assert_eq!(lock.pull(&mut world, [x, 1.0, 0.0]), Pull::NotReady);
        lock.update(2.1);
        assert_eq!(lock.stage, Stage::Ready);
    }

    #[test]
    fn a_hit_is_reported() {
        let mut wall = Voxels::new();
        for y in 0..4 {
            wall.insert((8, y, 0), 1);
        }
        let mut world = Physics::new(wall);
        world.gravity = [0.0; 3];
        world.shoot(Shot::musket_ball([0.0, 2.0, 0.5], [150.0, 0.0, 0.0]));
        let mut seen = Vec::new();
        for _ in 0..12 {
            world.step(1.0 / 60.0);
            seen.extend(world.hits.iter().map(|h| h.point[0]));
        }
        assert!(!seen.is_empty() && (seen[0] - 8.0).abs() < 0.5, "{seen:?}");
    }
}
