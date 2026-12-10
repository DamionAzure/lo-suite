//! An orbit camera for looking at things: it circles a target point at some distance. Drag to orbit, scroll to
//! zoom, middle-drag to pan; `apply` writes the result into a `Camera`.

use crate::math::*;
use crate::scene::Camera;

#[derive(Clone, Copy, Debug)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub min_distance: f32,
    pub max_distance: f32,
}

impl OrbitCamera {
    pub fn new(target: Vec3, distance: f32) -> OrbitCamera {
        OrbitCamera { target, distance, yaw: 0.6, pitch: -0.3, min_distance: 0.2, max_distance: 500.0 }
    }

    /// Turn around the target by `dyaw`/`dpitch` radians (pitch stops short of straight up and down).
    pub fn orbit(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw = (self.yaw + dyaw).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + dpitch).clamp(-1.5, 1.5);
    }

    /// Move closer (`factor` under 1) or farther (over 1).
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(self.min_distance, self.max_distance);
    }

    /// Slide the target sideways and up in the camera's own plane; `dx`, `dy` are fractions of the view width.
    pub fn pan(&mut self, dx: f32, dy: f32, fov: f32) {
        let mut cam = Camera::default();
        cam.yaw = self.yaw;
        cam.pitch = self.pitch;
        let k = 2.0 * self.distance * (fov * 0.5).tan();
        self.target = self.target - cam.right() * (dx * k) + cam.up() * (dy * k);
    }

    /// Aim at the middle of a box from far enough away to see all of it.
    pub fn frame(&mut self, lo: Vec3, hi: Vec3, fov: f32) {
        self.target = (lo + hi) * 0.5;
        let r = ((hi - lo).len() * 0.5).max(0.01);
        self.distance = (r / (fov * 0.5).sin().max(0.05) * 1.1).clamp(self.min_distance, self.max_distance);
    }

    pub fn apply(&self, cam: &mut Camera) {
        cam.yaw = self.yaw;
        cam.pitch = self.pitch;
        cam.pos = self.target - cam.forward() * self.distance;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_camera_looks_at_the_target_from_the_distance() {
        let mut o = OrbitCamera::new(v3(1.0, 2.0, 3.0), 5.0);
        let mut c = Camera::default();
        for (dy, dp) in [(0.0, 0.0), (1.2, 0.4), (-3.0, -0.8)] {
            o.orbit(dy, dp);
            o.apply(&mut c);
            assert!(((c.pos - o.target).len() - 5.0).abs() < 1e-4);
            let to = (o.target - c.pos).norm();
            assert!((to - c.forward()).len() < 1e-4, "looking at the target");
        }
    }

    #[test]
    fn pitch_stops_before_the_pole_and_zoom_stays_in_range() {
        let mut o = OrbitCamera::new(Vec3::ZERO, 5.0);
        o.orbit(0.0, 10.0);
        assert!(o.pitch <= 1.5);
        o.orbit(0.0, -50.0);
        assert!(o.pitch >= -1.5);
        for _ in 0..100 {
            o.zoom(0.5);
        }
        assert_eq!(o.distance, o.min_distance);
        for _ in 0..100 {
            o.zoom(2.0);
        }
        assert_eq!(o.distance, o.max_distance);
        o.orbit(100.0, 0.0);
        assert!((0.0..std::f32::consts::TAU).contains(&o.yaw));
    }

    #[test]
    fn panning_moves_the_target_across_the_view_and_framing_fits_the_box() {
        let mut o = OrbitCamera::new(Vec3::ZERO, 10.0);
        let mut c = Camera::default();
        o.apply(&mut c);
        let right = c.right();
        o.pan(0.1, 0.0, c.fov);
        // dragging right moves the scene right, so the target moves left, by 10% of the view width at the target
        let w = 2.0 * 10.0 * (c.fov * 0.5).tan();
        assert!((o.target.dot(right) + 0.1 * w).abs() < 1e-3, "{:?}", o.target);
        let mut o = OrbitCamera::new(Vec3::ZERO, 1.0);
        o.frame(v3(-1.0, 0.0, -1.0), v3(1.0, 4.0, 1.0), 1.0);
        assert_eq!(o.target, v3(0.0, 2.0, 0.0));
        o.apply(&mut c);
        c.fov = 1.0;
        // all eight corners are in front of the camera and within the view cone
        for x in [-1.0, 1.0] {
            for y in [0.0, 4.0] {
                for z in [-1.0, 1.0] {
                    let rel = c.view().point(v3(x, y, z));
                    assert!(rel.z < 0.0 && (rel.x.abs() / -rel.z) < (c.fov * 0.5).tan() * 1.01 && (rel.y.abs() / -rel.z) < (c.fov * 0.5).tan() * 1.01, "{rel:?}");
                }
            }
        }
    }
}
