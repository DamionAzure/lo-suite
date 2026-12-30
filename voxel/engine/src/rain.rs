//! Rain. Drops fall, slant with the wind and stop at whatever is in the way, so a roof keeps what is under it dry.
//! Where they land they put out fire and keep things from catching, soak a [`crate::ground::Ground`], and, if you
//! ask, gather as [`crate::water`]. In the rain smoke washes away sooner and a flintlock in the open often fails.
use crate::math::{Vec3, add, len, scale, sub};
use crate::matter::noise;
use crate::physics::Physics;
use crate::render::{Canvas, Iso};
use crate::world::Cell;

/// How fast rain falls, voxels per second.
const FALL: f32 = 45.0;
/// How much of the wind's speed a falling drop takes up.
const SLANT: f32 = 0.6;
/// Water stops gathering at this many drops, to keep the frame rate.
const MOST_WATER: usize = 4000;

#[derive(Clone, Copy, Debug)]
pub struct Raindrop {
    pub pos: Vec3,
    pub vel: Vec3,
}

#[derive(Clone, Debug, Default)]
pub struct Rain {
    /// Drops a second on each square voxel. 0.3 is a drizzle and 2 a downpour.
    pub rate: f32,
    /// The patch of ground it falls on, as `[x, z]` corners.
    pub min: [f32; 2],
    pub max: [f32; 2],
    /// The height it falls from: higher than anything that should get wet.
    pub height: f32,
    /// The share of drops landing on static blocks that turn into water, from 0 to 1. It needs [`Physics::water`].
    pub pools: f32,
    pub drops: Vec<Raindrop>,
    /// Where drops landed on static blocks during the last step.
    pub landed: Vec<Vec3>,
    /// Where drops have just burst, and how long ago.
    splashes: Vec<(Vec3, f32)>,
    due: f32,
    fallen: i32,
    gathered: f32,
}

impl Rain {
    pub fn new(rate: f32, min: [f32; 2], max: [f32; 2], height: f32) -> Self { Rain { rate, min, max, height, ..Rain::default() } }
}

fn cell_of(p: Vec3) -> Cell { (p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32) }

impl Physics {
    fn rain_velocity(&self) -> Vec3 {
        let wind = self.wind_now();
        [wind[0] * SLANT, -FALL, wind[2] * SLANT]
    }

    /// The body whose voxel is at `p`, if one is.
    fn body_at(&self, p: Vec3) -> Option<(usize, Cell)> {
        self.bodies.iter().enumerate().find_map(|(i, b)| {
            if b.voxels.is_empty() || len(sub(p, b.pos)) > b.reach() {
                return None;
            }
            let c = cell_of(b.to_local(p, &b.axes()));
            b.voxels.contains_key(&c).then_some((i, c))
        })
    }

    /// Whether rain reaches `p`: nothing static or solid stands between it and the sky, the way the rain is slanting.
    pub fn open_sky(&self, p: Vec3) -> bool {
        let vel = self.rain_velocity();
        let up = scale(vel, -1.0 / len(vel));
        (2..=80).all(|k| {
            let q = add(p, scale(up, k as f32 * 0.5));
            !self.statics.contains_key(&cell_of(q)) && self.body_at(q).is_none()
        })
    }

    pub(crate) fn step_rain(&mut self, dt: f32) {
        let Some(mut rain) = self.rain.take() else { return };
        let vel = self.rain_velocity();
        rain.landed.clear();
        for s in &mut rain.splashes {
            s.1 += dt;
        }
        rain.splashes.retain(|s| s.1 < 0.12);

        // Start upwind, so that slanting rain still covers the whole patch.
        let drift = scale([vel[0], 0.0, vel[2]], rain.height / FALL);
        let (wide, deep) = (rain.max[0] - rain.min[0], rain.max[1] - rain.min[1]);
        rain.due += rain.rate * wide * deep * dt;
        while rain.due >= 1.0 {
            rain.due -= 1.0;
            rain.fallen = rain.fallen.wrapping_add(1);
            let r = |s| noise(rain.fallen, rain.fallen / 977, s);
            let pos = [rain.min[0] + r(31) * wide - drift[0], rain.height - r(33) * FALL * dt, rain.min[1] + r(32) * deep - drift[2]];
            rain.drops.push(Raindrop { pos, vel });
        }

        let mut drops = std::mem::take(&mut rain.drops);
        drops.retain_mut(|d| {
            let n = (len(d.vel) * dt / 0.45).ceil().max(1.0) as usize;
            let h = dt / n as f32;
            for _ in 0..n {
                let was = d.pos;
                d.pos = add(d.pos, scale(d.vel, h));
                let c = cell_of(d.pos);
                if self.water.as_ref().and_then(|w| w.surface(c.0, c.2)).is_some_and(|level| d.pos[1] < level) {
                    rain.splashes.push((was, 0.0));
                    return false;
                }
                if self.statics.contains_key(&c) {
                    rain.splashes.push((was, 0.0));
                    rain.landed.push(d.pos);
                    self.rained_on(None, c);
                    if rain.pools > 0.0
                        && let Some(water) = &mut self.water
                        && water.drops.len() < MOST_WATER
                    {
                        rain.gathered += rain.pools;
                        if rain.gathered >= 1.0 {
                            rain.gathered -= 1.0;
                            water.pour([was[0], (c.1 + 1) as f32 + 0.3, was[2]], [0.0; 3]);
                        }
                    }
                    return false;
                }
                if let Some((body, cell)) = self.body_at(d.pos) {
                    rain.splashes.push((was, 0.0));
                    self.rained_on(Some(body), cell);
                    return false;
                }
            }
            d.pos[1] > -32.0
        });
        rain.drops = drops;
        self.rain = Some(rain);
    }

    pub(crate) fn draw_rain(&self, iso: &Iso, canvas: &mut Canvas) {
        let Some(rain) = &self.rain else { return };
        for d in &rain.drops {
            let tail = sub(d.pos, scale(d.vel, 0.028));
            canvas.thread(iso.dot(tail), iso.dot(d.pos), d.pos[0] + d.pos[1] + d.pos[2], [168, 196, 236], 0.42);
        }
        for &(at, age) in &rain.splashes {
            let (x, y) = iso.dot(at);
            let out = 1 + (age * 30.0) as i32;
            let depth = at[0] + at[1] + at[2] + 1.0;
            canvas.thread((x - out, y - 1), (x - out + 1, y), depth, [205, 222, 250], 0.7 - age * 4.0);
            canvas.thread((x + out, y - 1), (x + out - 1, y), depth, [205, 222, 250], 0.7 - age * 4.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::Ground;
    use crate::gun::{Flintlock, Pull, Stage};
    use crate::matter::Stuff;
    use crate::physics::Body;
    use crate::water::Water;
    use crate::world::Voxels;

    fn floor() -> Voxels {
        let mut v = Voxels::new();
        for x in 0..16 {
            for z in 0..8 {
                v.insert((x, -1, z), 9);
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
    fn rain_puts_out_a_fire_in_the_open_but_not_one_under_a_roof() {
        let mut statics = floor();
        for x in 8..16 {
            for z in 0..8 {
                statics.insert((x, 6, z), 9);
            }
        }
        let mut world = Physics::new(statics);
        world.gravity = [0.0; 3];
        world.materials.insert(1, Stuff::WOOD);
        let mut log = Voxels::new();
        log.insert((0, 0, 0), 1);
        let open = world.add(Body::at(log.clone(), [3.0, 0.0, 3.0], true));
        let under = world.add(Body::at(log, [12.0, 0.0, 3.0], true));
        world.ignite(Some(open), (0, 0, 0));
        world.ignite(Some(under), (0, 0, 0));
        world.rain = Some(Rain::new(3.0, [0.0, 0.0], [16.0, 8.0], 20.0));
        run(&mut world, 4.0);
        assert!(!world.is_burning(Some(open), (0, 0, 0)), "still alight in the rain");
        assert!(world.is_burning(Some(under), (0, 0, 0)), "the roof did not keep it dry");
        assert!(world.open_sky([3.5, 1.5, 3.5]) && !world.open_sky([12.5, 1.5, 3.5]));
    }

    #[test]
    fn rain_soaks_grass_and_gathers_as_water() {
        let mut world = Physics::new(floor());
        world.water = Some(Water::new());
        let mut rain = Rain::new(2.0, [0.0, 0.0], [16.0, 8.0], 20.0);
        rain.pools = 0.5;
        world.rain = Some(rain);
        let mut ground = Ground::new((0, 0), (16, 8), 0.0);
        for _ in 0..240 {
            world.step(1.0 / 60.0);
            ground.update(&mut world, 1.0 / 60.0);
        }
        assert!(ground.column(8, 4).unwrap().wet > 0.2);
        assert!(world.water.unwrap().drops.len() > 100);
    }

    #[test]
    fn a_flintlock_misfires_far_more_in_the_rain() {
        let fails = |rate: f32| {
            let mut world = Physics::new(Voxels::new());
            world.rain = Some(Rain::new(rate, [0.0, 0.0], [1.0, 1.0], 10.0));
            let mut lock = Flintlock::new(1.0);
            (0..200)
                .filter(|&k| {
                    lock.stage = Stage::Ready;
                    lock.pull(&mut world, [k as f32, 1.0, 0.0]) == Pull::Misfire
                })
                .count()
        };
        assert!(fails(2.0) > fails(0.0) + 80, "dry {} wet {}", fails(0.0), fails(2.0));
    }
}
