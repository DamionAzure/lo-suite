//! Tiny 3D vector and aircraft-attitude maths. Axes: x east, y north, z up.

use std::ops::{Add, Mul, Neg, Sub};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const UP: Vec3 = Vec3::new(0.0, 0.0, 1.0);

impl Vec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Vec3 { x, y, z }
    }
    pub fn dot(self, o: Vec3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    /// Unit vector (or `self` if it is the zero vector).
    pub fn norm(self) -> Vec3 {
        let l = self.len();
        if l < 1e-12 { self } else { self * (1.0 / l) }
    }
    pub fn lerp(self, o: Vec3, t: f64) -> Vec3 {
        self + (o - self) * t
    }
    /// Rotate around the unit `axis` by `angle` radians (right-hand rule).
    pub fn rotate(self, axis: Vec3, angle: f64) -> Vec3 {
        let (s, c) = angle.sin_cos();
        self * c + axis.cross(self) * s + axis * (axis.dot(self) * (1.0 - c))
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f64> for Vec3 {
    type Output = Vec3;
    fn mul(self, k: f64) -> Vec3 {
        Vec3::new(self.x * k, self.y * k, self.z * k)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        self * -1.0
    }
}

/// Which way an aircraft points: its nose (`fwd`) and the top of its cockpit (`up`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attitude {
    pub fwd: Vec3,
    pub up: Vec3,
}

impl Attitude {
    /// Level flight heading `yaw` radians clockwise from north.
    pub fn level(heading: f64) -> Self {
        Attitude { fwd: Vec3::new(heading.sin(), heading.cos(), 0.0), up: UP }
    }

    pub fn right(&self) -> Vec3 {
        self.fwd.cross(self.up)
    }

    /// Nose up (positive) or down, about the wing axis.
    pub fn pitch(&mut self, a: f64) {
        let r = self.right();
        self.fwd = self.fwd.rotate(r, a);
        self.up = self.up.rotate(r, a);
    }

    /// Bank right (positive: right wing down) or left, about the nose.
    pub fn roll(&mut self, a: f64) {
        let f = self.fwd;
        self.up = self.up.rotate(f, a);
    }

    /// Turn right (positive) or left, about the aircraft's own vertical axis.
    pub fn yaw(&mut self, a: f64) {
        let u = self.up;
        self.fwd = self.fwd.rotate(u, -a);
    }

    /// Turn right (positive) or left about the *world* vertical axis (a banked turn).
    pub fn turn(&mut self, a: f64) {
        self.fwd = self.fwd.rotate(UP, -a);
        self.up = self.up.rotate(UP, -a);
    }

    /// Bank angle in radians: positive when the right wing is low.
    pub fn bank(&self) -> f64 {
        (-self.right().z).atan2(self.up.z)
    }

    /// Nose elevation above the horizon in radians.
    pub fn elevation(&self) -> f64 {
        self.fwd.z.clamp(-1.0, 1.0).asin()
    }

    /// Compass heading in radians (0 = north, pi/2 = east).
    pub fn heading(&self) -> f64 {
        self.fwd.x.atan2(self.fwd.y)
    }

    /// Re-orthogonalise after many small rotations.
    pub fn fix(&mut self) {
        self.fwd = self.fwd.norm();
        let r = self.fwd.cross(self.up).norm();
        self.up = r.cross(self.fwd).norm();
    }

    /// Rotate so the nose points at unit `dir`, turning by at most `max` radians.
    /// Returns the angle that remained to turn.
    pub fn steer_towards(&mut self, dir: Vec3, max: f64) -> f64 {
        let ang = self.fwd.dot(dir).clamp(-1.0, 1.0).acos();
        let axis = self.fwd.cross(dir);
        if ang < 1e-9 || axis.len() < 1e-9 {
            return ang;
        }
        let a = ang.min(max);
        let axis = axis.norm();
        self.fwd = self.fwd.rotate(axis, a);
        self.up = self.up.rotate(axis, a);
        self.fix();
        ang - a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn level_flight_north_has_east_on_the_right() {
        let a = Attitude::level(0.0);
        assert!(close(a.right().x, 1.0) && close(a.right().y, 0.0));
    }

    #[test]
    fn positive_pitch_raises_the_nose_roll_lowers_the_right_wing_yaw_turns_right() {
        let mut a = Attitude::level(0.0);
        a.pitch(0.3);
        assert!(a.fwd.z > 0.29 && close(a.elevation(), 0.3));
        let mut a = Attitude::level(0.0);
        a.roll(0.5);
        assert!(a.right().z < -0.4 && close(a.bank(), 0.5), "right wing low: {:?} {}", a.right(), a.bank());
        let mut a = Attitude::level(0.0);
        a.yaw(0.4);
        assert!(a.fwd.x > 0.3, "north turning to east: {:?}", a.fwd);
        assert!(close(a.heading(), 0.4));
    }

    #[test]
    fn steering_converges_and_stays_orthonormal() {
        let mut a = Attitude::level(0.0);
        let want = Vec3::new(1.0, 1.0, 0.5).norm();
        for _ in 0..200 {
            a.steer_towards(want, 0.05);
        }
        assert!(a.fwd.dot(want) > 0.9999, "{:?}", a.fwd);
        assert!(close(a.fwd.dot(a.up), 0.0) && close(a.up.len(), 1.0));
    }
}
