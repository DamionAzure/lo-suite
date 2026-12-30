//! Shafts, gears and sails. A body on a shaft can only turn about it. Gears tie one shaft's speed to another's, at
//! any angle between them. Vanes are what the wind gets hold of, to turn a shaft.
use crate::math::{Quat, Vec3, add, cross, dot, len, mul, scale, sub};
use crate::physics::{Body, Physics};

/// Holds a body to a line in the world.
#[derive(Clone, Debug)]
pub struct Shaft {
    /// A point the shaft goes through, and its direction.
    pub point: Vec3,
    pub axis: Vec3,
    /// How far it has turned (radians) and how fast it is turning (radians per second), right-handed about `axis`.
    pub angle: f32,
    pub speed: f32,
    /// A load that grows with speed, like a millstone: torque per radian per second.
    pub drag: f32,
    /// A brake: a steady torque against turning.
    pub brake: f32,
    pub(crate) inertia: f32,
    /// Where the body's centre of mass and turn were when the angle was 0.
    pub(crate) offset: Vec3,
    pub(crate) rot0: Quat,
}

/// Two shafts in mesh: `b` turns `ratio` radians for every radian of `a`. With toothed wheels that is the teeth on
/// `a` over the teeth on `b`; a minus sign turns it the other way about its own axis.
#[derive(Clone, Debug)]
pub struct Gear {
    pub a: usize,
    pub b: usize,
    pub ratio: f32,
    start: (f32, f32),
}

/// A patch of sail: it is pushed only square to its face, so one set at an angle to the wind drives its shaft round.
#[derive(Clone, Copy, Debug)]
pub struct Vane {
    /// Where it is, in the body's voxel coordinates.
    pub at: Vec3,
    /// Which way its face looks, in the body's own frame (unit length).
    pub normal: Vec3,
    /// In voxel faces.
    pub area: f32,
}

/// The share of any slip between two gears' teeth that is taken up each substep.
const MESH: f32 = 0.2;

impl Body {
    /// Sets the velocities that go with the shaft's speed.
    pub(crate) fn follow_shaft(&mut self) {
        if let Some(s) = &self.shaft {
            self.ang = scale(s.axis, s.speed);
            self.vel = cross(self.ang, sub(self.pos, s.point));
        }
    }

    /// Turns the body on its shaft for one substep.
    pub(crate) fn turn(&mut self, h: f32) {
        let Some(s) = &mut self.shaft else { return };
        s.angle += s.speed * h;
        let turn = Quat::from_axis_angle(s.axis, s.angle);
        self.pos = add(s.point, mul(&turn.axes(), s.offset));
        self.rot = turn.mul(s.rot0).normalized();
        self.follow_shaft();
    }
}

impl Physics {
    /// Puts a body on a shaft through `point` along `axis`. From now on it can only turn.
    pub fn mount(&mut self, body: usize, point: Vec3, axis: Vec3) {
        let b = &mut self.bodies[body];
        let axis = scale(axis, 1.0 / len(axis).max(1e-6));
        b.shaft = Some(Shaft {
            point,
            axis,
            angle: 0.0,
            speed: 0.0,
            drag: 0.0,
            brake: 0.0,
            inertia: 1.0,
            offset: sub(b.pos, point),
            rot0: b.rot,
        });
        b.refresh();
        b.follow_shaft();
    }

    /// Meshes two mounted bodies: `b` turns `ratio` times for each turn of `a`. See [`Gear`].
    pub fn gear(&mut self, a: usize, b: usize, ratio: f32) {
        let angle = |i: usize| self.bodies[i].shaft.as_ref().map_or(0.0, |s| s.angle);
        let start = (angle(a), angle(b));
        self.gears.push(Gear { a, b, ratio, start });
    }

    /// Takes each shaft's load and brake out of its speed.
    pub(crate) fn brake_shafts(&mut self, h: f32) {
        for body in &mut self.bodies {
            let Some(s) = &mut body.shaft else { continue };
            s.speed /= 1.0 + s.drag * h / s.inertia;
            s.speed -= s.speed.signum() * (s.brake * h / s.inertia).min(s.speed.abs());
            body.follow_shaft();
        }
    }

    pub(crate) fn solve_gears(&mut self, h: f32) {
        for k in 0..self.gears.len() {
            let Gear { a, b, ratio, start } = self.gears[k];
            let shaft = |i: usize| self.bodies.get(i).and_then(|b| b.shaft.as_ref()).map(|s| (s.speed, s.angle, s.inertia));
            let (Some((sa, aa, ia)), Some((sb, ab, ib))) = (shaft(a), shaft(b)) else { continue };
            let slip = (ab - start.1) - ratio * (aa - start.0);
            let impulse = (-slip * MESH / h - (sb - ratio * sa)) / (ratio * ratio / ia + 1.0 / ib);
            for (i, change) in [(a, -ratio * impulse / ia), (b, impulse / ib)] {
                if let Some(s) = &mut self.bodies[i].shaft {
                    s.speed += change;
                }
                self.bodies[i].follow_shaft();
            }
        }
    }

    /// The wind on sails, and the air's resistance to them as they move.
    pub(crate) fn fill_sails(&mut self, h: f32) {
        let wind = self.wind_now();
        for i in 0..self.bodies.len() {
            for k in 0..self.bodies[i].vanes.len() {
                let b = &self.bodies[i];
                let vane = b.vanes[k];
                let p = b.to_world(vane.at, &b.axes());
                let n = mul(&b.axes(), vane.normal);
                let air = if self.sheltered(p, wind) { [0.0; 3] } else { wind };
                let facing = dot(sub(air, b.velocity_at(p)), n);
                // Never more than would bring the sail up to the speed of the air.
                let most = facing.abs() / b.inverse_mass_along(p, n).max(1e-9);
                let push = (self.air * vane.area * facing * facing.abs() * h).clamp(-most, most);
                self.bodies[i].push(p, scale(n, push));
            }
        }
    }
}
