//! Steam. A [`Boiler`] is heated by whatever fire is really burning under it, boils its water, and builds pressure.
//! Opening the throttle sends a jet out of the nozzle that pushes what it meets: put a paddle wheel on a shaft in the
//! way and you have a steam wheel. A safety valve lets off what the boiler cannot hold; without one, it bursts.
use crate::math::{Vec3, add, cross, dot, len, scale, sub};
use crate::matter::noise;
use crate::physics::Physics;
use crate::world::Cell;

/// How near a flame must be to the firebox to heat the boiler.
const HEARTH: f32 = 5.0;
/// How far the jet reaches.
const REACH: f32 = 10.0;

#[derive(Clone, Debug)]
pub struct Boiler {
    /// The middle of the fire under it.
    pub firebox: Vec3,
    /// The body that is the boiler's shell, which breaks up if it bursts.
    pub shell: Option<usize>,
    /// Water left to boil, in the same units as pressure: each unit of steam uses one.
    pub water: f32,
    /// Degrees C.
    pub temp: f32,
    /// Atmospheres above the air outside.
    pub pressure: f32,
    /// The pressure it bursts at.
    pub strength: f32,
    /// The pressure the safety valve opens at, if it has one that works.
    pub valve: Option<f32>,
    /// How far the throttle is open, 0 to 1.
    pub throttle: f32,
    pub nozzle: Vec3,
    /// Which way the jet goes.
    pub aim: Vec3,
    /// How hard the jet pushes for each atmosphere behind it.
    pub thrust: f32,
    /// Whether the safety valve is blowing.
    pub venting: bool,
    pub burst: bool,
    clock: f32,
    puffs: i32,
}

impl Boiler {
    /// A full, cold boiler with a safety valve.
    pub fn new(firebox: Vec3, nozzle: Vec3, aim: Vec3) -> Self {
        let aim = scale(aim, 1.0 / len(aim).max(1e-6));
        Boiler { firebox, shell: None, water: 60.0, temp: 20.0, pressure: 0.0, strength: 10.0, valve: Some(6.0), throttle: 0.0, nozzle, aim, thrust: 350.0, venting: false, burst: false, clock: 0.0, puffs: 0 }
    }
}

impl Physics {
    pub(crate) fn step_steam(&mut self, dt: f32) {
        let mut boilers = std::mem::take(&mut self.boilers);
        for b in &mut boilers {
            if b.burst {
                continue;
            }
            let fire = self.flames().filter(|&f| len(sub(f, b.firebox)) < HEARTH).count().min(12) as f32;
            let boiling = b.temp >= 100.0 && b.water > 0.0;
            // The fire warms it; the air outside cools it.
            b.temp = (b.temp + (fire * 9.0 - (b.temp - 20.0) * 0.05) * dt).clamp(20.0, if b.water > 0.0 { 100.0 } else { 400.0 });
            if boiling {
                let made = (0.09 * fire * dt).min(b.water);
                b.water -= made;
                b.pressure += made;
            }
            // Cold steam turns back to water.
            b.pressure -= b.pressure * if b.temp < 100.0 { 0.15 * dt } else { 0.01 * dt };
            if let Some(opens) = b.valve {
                b.venting = b.pressure > opens || (b.venting && b.pressure > opens * 0.85);
                if b.venting {
                    b.pressure -= b.pressure * 0.5 * dt;
                }
            } else {
                b.venting = false;
            }
            let open = b.throttle.clamp(0.0, 1.0);
            b.pressure = (b.pressure - b.pressure * 0.12 * open * dt).max(0.0);

            b.clock += dt;
            let puff = b.clock >= 0.05;
            if puff {
                b.clock = 0.0;
                b.puffs += 1;
            }
            if open > 0.0 && b.pressure > 0.2 {
                self.jet(b, open * b.pressure, dt);
                if puff {
                    let speed = 10.0 + 5.0 * b.pressure;
                    for n in 0..3 {
                        let r = |s| noise(b.puffs, 10 + n, s) - 0.5;
                        self.puff(b.nozzle, add(scale(b.aim, speed * (0.5 + 0.25 * n as f32)), [r(71) * 5.0, r(72) * 5.0, r(73) * 5.0]), 0.55, 0.6 + 0.1 * b.pressure, 250);
                    }
                }
            }
            if b.venting && puff {
                let r = |s| noise(b.puffs, 1, s) - 0.5;
                let top = add(b.firebox, [0.0, 7.0, 0.0]);
                let at = b.shell.and_then(|i| self.bodies.get(i)).map_or(top, |s| add(s.pos, [0.0, 4.0, 0.0]));
                self.puff(at, [r(74) * 6.0, 16.0, r(75) * 6.0], 0.7, 1.4, 244);
            }
            if b.pressure > b.strength {
                self.burst_boiler(b);
            }
        }
        boilers.append(&mut self.boilers);
        self.boilers = boilers;
    }

    /// Pushes whatever the steam jet meets, along a few lines spread about its aim.
    fn jet(&mut self, b: &Boiler, strength: f32, dt: f32) {
        let side = cross(b.aim, if b.aim[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] });
        let side = scale(side, 1.0 / len(side).max(1e-6));
        let up = cross(side, b.aim);
        // Steam from a higher pressure comes out faster, and nothing it pushes can go faster than it.
        let speed = 18.0 * strength.sqrt();
        for spread in [[0.0, 0.0], [0.6, 0.0], [-0.6, 0.0], [0.0, 0.6], [0.0, -0.6]] {
            let off = add(scale(side, spread[0]), scale(up, spread[1]));
            for k in 1..(REACH * 2.0) as usize {
                let p = add(add(b.nozzle, scale(b.aim, k as f32 * 0.5)), off);
                let c: Cell = (p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32);
                if self.statics.contains_key(&c) {
                    break;
                }
                let hit = self.bodies.iter().position(|body| {
                    let local = body.to_local(p, &body.axes());
                    !body.voxels.is_empty() && len(sub(p, body.pos)) <= body.reach() && body.voxels.contains_key(&(local[0].floor() as i32, local[1].floor() as i32, local[2].floor() as i32))
                });
                let Some(i) = hit else { continue };
                let body = &mut self.bodies[i];
                if !body.anchored || body.shaft.is_some() {
                    let slip = (speed - dot(body.velocity_at(p), b.aim)).max(0.0);
                    let most = slip / body.inverse_mass_along(p, b.aim).max(1e-9);
                    body.push(p, scale(b.aim, (b.thrust * strength / 5.0 * (slip / speed) * dt).min(most)));
                }
                break;
            }
        }
    }

    /// The shell splits along its middle, and everything held in it comes out at once.
    fn burst_boiler(&mut self, b: &mut Boiler) {
        b.burst = true;
        let middle = b.shell.and_then(|i| self.bodies.get(i)).map_or(add(b.firebox, [0.0, 4.0, 0.0]), |s| s.pos);
        if let Some(shell) = b.shell.filter(|&i| i < self.bodies.len()) {
            let body = &self.bodies[shell];
            let axes = body.axes();
            let seam: Vec<Cell> = body
                .voxels
                .keys()
                .copied()
                .filter(|&c| {
                    let w = body.to_world([c.0 as f32 + 0.5, c.1 as f32 + 0.5, c.2 as f32 + 0.5], &axes);
                    let d = sub(w, middle);
                    d[0].abs() < 0.6 || d[2].abs() < 0.6 || d[1].abs() < 0.6
                })
                .collect();
            for id in self.cut(shell, &seam) {
                let piece = &mut self.bodies[id];
                if piece.voxels.is_empty() {
                    continue;
                }
                piece.set_anchored(false);
                let away = sub(piece.pos, middle);
                let out = scale(away, 1.0 / len(away).max(1.0));
                piece.vel = add(scale(out, 3.0 * b.pressure), [0.0, 2.5 * b.pressure, 0.0]);
                piece.ang = [out[2] * 4.0, 1.0, -out[0] * 4.0];
            }
        }
        self.blast(middle, 3.0 + b.pressure.sqrt(), 40.0 * b.pressure);
        for k in 0..60 {
            let r = |s| noise(k, 2, s) - 0.5;
            self.puff(add(middle, [r(76) * 5.0, r(77) * 4.0, r(78) * 5.0]), [r(79) * 40.0, r(80) * 30.0 + 8.0, r(81) * 40.0], 1.0, 2.5, 244);
        }
        if let Some(water) = &mut self.water {
            for k in 0..(b.water.min(60.0) * 4.0) as i32 {
                let r = |s| noise(k, 3, s) - 0.5;
                water.pour(add(middle, [r(82) * 4.0, r(83) * 3.0, r(84) * 4.0]), [r(85) * 24.0, r(86) * 14.0 + 5.0, r(87) * 24.0]);
            }
        }
        (b.water, b.pressure, b.venting) = (0.0, 0.0, false);
    }

    /// The hiss of steam where water meets fire.
    pub(crate) fn hiss(&mut self, at: Vec3, seed: i32) {
        let r = |s| noise(seed, (self.time * 60.0) as i32, s) - 0.5;
        let vel = [r(88) * 5.0, 5.0, r(89) * 5.0];
        self.puff(add(at, [0.0, 0.6, 0.0]), vel, 0.6, 1.6, 240);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matter::Stuff;
    use crate::physics::Body;
    use crate::water::Water;
    use crate::world::Voxels;

    fn block(x: std::ops::Range<i32>, y: std::ops::Range<i32>, z: std::ops::Range<i32>) -> Voxels {
        let mut v = Voxels::new();
        for i in x {
            for j in y.clone() {
                for k in z.clone() {
                    v.insert((i, j, k), 1);
                }
            }
        }
        v
    }

    /// A boiler on a fire, its nozzle pointing along +x.
    fn works(lit: bool) -> (Physics, usize) {
        let mut world = Physics::new(Voxels::new());
        world.gravity = [0.0; 3];
        world.materials.insert(1, Stuff { burns: 500.0, ..Stuff::WOOD });
        let logs = world.add(Body::at(block(0..4, 0..1, 0..3), [0.0; 3], true));
        if lit {
            for x in 0..4 {
                for z in 0..3 {
                    world.ignite(Some(logs), (x, 0, z));
                }
            }
        }
        world.boilers.push(Boiler::new([2.0, 0.5, 1.5], [6.0, 4.5, 1.5], [1.0, 0.0, 0.0]));
        (world, logs)
    }

    fn run(world: &mut Physics, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            world.step(1.0 / 60.0);
        }
    }

    #[test]
    fn only_a_lit_boiler_builds_pressure_and_the_valve_holds_it() {
        let (mut cold, _) = works(false);
        run(&mut cold, 10.0);
        assert_eq!(cold.boilers[0].pressure, 0.0);
        let (mut hot, _) = works(true);
        run(&mut hot, 40.0);
        let b = &hot.boilers[0];
        assert!(b.pressure > 4.0 && b.pressure < 7.0 && !b.burst, "{}", b.pressure);
        assert!(b.water < 60.0);
    }

    #[test]
    fn the_jet_turns_a_wheel_on_a_shaft() {
        let (mut world, _) = works(true);
        // A paddle below a shaft that runs along z.
        let wheel = world.add(Body::at(block(8..9, 4..9, 0..3), [0.0; 3], false));
        world.mount(wheel, [8.5, 8.5, 1.5], [0.0, 0.0, 1.0]);
        run(&mut world, 15.0);
        world.boilers[0].throttle = 1.0;
        run(&mut world, 0.5);
        let angle = world.bodies[wheel].shaft.as_ref().unwrap().angle;
        assert!(angle > 0.3, "turned {angle}");
    }

    #[test]
    fn with_no_valve_it_bursts_and_throws_its_shell_apart() {
        let (mut world, _) = works(true);
        let shell = world.add(Body::at(block(-1..6, 6..11, -1..5), [0.0; 3], true));
        world.boilers[0].shell = Some(shell);
        world.boilers[0].valve = None;
        run(&mut world, 40.0);
        assert!(world.boilers[0].burst);
        let flying = world.bodies.iter().filter(|b| !b.anchored && !b.voxels.is_empty()).count();
        assert!(flying >= 4, "{flying} pieces");
    }

    #[test]
    fn water_on_a_fire_makes_steam() {
        let (mut world, logs) = works(true);
        let mut water = Water::new();
        water.fill([0.0, 1.0, 0.0], [4.0, 2.0, 3.0]);
        world.water = Some(water);
        run(&mut world, 0.3);
        assert!(!world.is_burning(Some(logs), (1, 0, 1)));
        assert!(!world.smoke.is_empty() && world.smoke.iter().all(|p| p.shade >= 235));
    }
}
