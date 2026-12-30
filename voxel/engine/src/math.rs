//! Small vector, matrix and quaternion helpers. A vector is `[f32; 3]`. A matrix is three columns (`Mat3`), so
//! [`mul`] is each column times the matching component, summed. No dependencies.
pub type Vec3 = [f32; 3];
/// Three columns: `m[k]` is where the k-th unit axis goes.
pub type Mat3 = [Vec3; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
pub fn sub(a: Vec3, b: Vec3) -> Vec3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
pub fn scale(a: Vec3, s: f32) -> Vec3 { [a[0] * s, a[1] * s, a[2] * s] }
pub fn dot(a: Vec3, b: Vec3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
pub fn cross(a: Vec3, b: Vec3) -> Vec3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
pub fn len(a: Vec3) -> f32 { dot(a, a).sqrt() }

/// `m * v`.
pub fn mul(m: &Mat3, v: Vec3) -> Vec3 { add(add(scale(m[0], v[0]), scale(m[1], v[1])), scale(m[2], v[2])) }

/// `transpose(m) * v`. For a rotation this takes world vectors back into the body's frame.
pub fn mul_t(m: &Mat3, v: Vec3) -> Vec3 { [dot(m[0], v), dot(m[1], v), dot(m[2], v)] }

/// Inverse of a 3x3 matrix given by its columns. Returns zeros when the matrix is singular.
pub fn inverse(c: &Mat3) -> Mat3 {
    let a = |i: usize, j: usize| c[j][i];
    let det = a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1))
        - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0))
        + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0));
    if det.abs() < 1e-12 { return [[0.0; 3]; 3]; }
    let r = [
        [a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1), a(0, 2) * a(2, 1) - a(0, 1) * a(2, 2), a(0, 1) * a(1, 2) - a(0, 2) * a(1, 1)],
        [a(1, 2) * a(2, 0) - a(1, 0) * a(2, 2), a(0, 0) * a(2, 2) - a(0, 2) * a(2, 0), a(0, 2) * a(1, 0) - a(0, 0) * a(1, 2)],
        [a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0), a(0, 1) * a(2, 0) - a(0, 0) * a(2, 1), a(0, 0) * a(1, 1) - a(0, 1) * a(1, 0)],
    ];
    // r is the adjugate in row form; the inverse's column j is (r[0][j], r[1][j], r[2][j]) / det.
    let col = |j: usize| scale([r[0][j], r[1][j], r[2][j]], 1.0 / det);
    [col(0), col(1), col(2)]
}

/// A unit quaternion (w + xi + yj + zk) for orientation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub w: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Quat {
    pub const IDENTITY: Quat = Quat { w: 1.0, x: 0.0, y: 0.0, z: 0.0 };

    /// A rotation of `angle` radians about `axis` (which need not be unit length).
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Quat {
        let n = len(axis).max(1e-12);
        let s = (angle * 0.5).sin() / n;
        Quat { w: (angle * 0.5).cos(), x: axis[0] * s, y: axis[1] * s, z: axis[2] * s }
    }

    pub fn mul(self, b: Quat) -> Quat {
        Quat {
            w: self.w * b.w - self.x * b.x - self.y * b.y - self.z * b.z,
            x: self.w * b.x + self.x * b.w + self.y * b.z - self.z * b.y,
            y: self.w * b.y - self.x * b.z + self.y * b.w + self.z * b.x,
            z: self.w * b.z + self.x * b.y - self.y * b.x + self.z * b.w,
        }
    }

    pub fn normalized(self) -> Quat {
        let n = (self.w * self.w + self.x * self.x + self.y * self.y + self.z * self.z).sqrt().max(1e-12);
        Quat { w: self.w / n, x: self.x / n, y: self.y / n, z: self.z / n }
    }

    /// The images of the three unit axes (the rotation matrix's columns).
    pub fn axes(self) -> Mat3 {
        let (w, x, y, z) = (self.w, self.x, self.y, self.z);
        [
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + w * z), 2.0 * (x * z - w * y)],
            [2.0 * (x * y - w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z + w * x)],
            [2.0 * (x * z + w * y), 2.0 * (y * z - w * x), 1.0 - 2.0 * (x * x + y * y)],
        ]
    }

    /// Turns the orientation by angular velocity `omega` (world frame, rad/s) for `dt` seconds.
    pub fn integrate(self, omega: Vec3, dt: f32) -> Quat {
        let spin = Quat { w: 0.0, x: omega[0], y: omega[1], z: omega[2] }.mul(self);
        Quat {
            w: self.w + 0.5 * dt * spin.w,
            x: self.x + 0.5 * dt * spin.x,
            y: self.y + 0.5 * dt * spin.y,
            z: self.z + 0.5 * dt * spin.z,
        }
        .normalized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turn_about_z_maps_x_to_y() {
        let q = Quat::from_axis_angle([0.0, 0.0, 1.0], std::f32::consts::FRAC_PI_2);
        let x_axis = q.axes()[0];
        assert!(len(sub(x_axis, [0.0, 1.0, 0.0])) < 1e-5, "{x_axis:?}");
    }

    #[test]
    fn inverse_undoes_a_symmetric_matrix() {
        let m: Mat3 = [[2.0, 0.5, 0.0], [0.5, 3.0, 0.25], [0.0, 0.25, 1.5]];
        let i = inverse(&m);
        for k in 0..3 {
            let e = [if k == 0 { 1.0 } else { 0.0 }, if k == 1 { 1.0 } else { 0.0 }, if k == 2 { 1.0 } else { 0.0 }];
            let back = mul(&m, mul(&i, e));
            assert!(len(sub(back, e)) < 1e-5, "{back:?}");
        }
    }
}
