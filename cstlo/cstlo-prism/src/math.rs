//! Vectors, matrices and quaternions. Right-handed, Y up, a camera looks down -Z, angles in radians.
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v3(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3 { x, y, z }
}

impl Vec3 {
    pub const ZERO: Vec3 = v3(0.0, 0.0, 0.0);
    pub const X: Vec3 = v3(1.0, 0.0, 0.0);
    pub const Y: Vec3 = v3(0.0, 1.0, 0.0);
    pub const Z: Vec3 = v3(0.0, 0.0, 1.0);
    pub fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn len2(self) -> f32 {
        self.dot(self)
    }
    pub fn len(self) -> f32 {
        self.len2().sqrt()
    }
    /// Unit length, or zero for a zero vector.
    pub fn norm(self) -> Vec3 {
        let l = self.len();
        if l > 1e-12 { self / l } else { Vec3::ZERO }
    }
    pub fn lerp(self, o: Vec3, t: f32) -> Vec3 {
        self + (o - self) * t
    }
    pub fn min(self, o: Vec3) -> Vec3 {
        v3(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: Vec3) -> Vec3 {
        v3(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn mul_v(self, o: Vec3) -> Vec3 {
        v3(self.x * o.x, self.y * o.y, self.z * o.z)
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, k: f32) -> Vec3 {
        v3(self.x * k, self.y * k, self.z * k)
    }
}
impl Div<f32> for Vec3 {
    type Output = Vec3;
    fn div(self, k: f32) -> Vec3 {
        v3(self.x / k, self.y / k, self.z / k)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        v3(-self.x, -self.y, -self.z)
    }
}
impl AddAssign for Vec3 {
    fn add_assign(&mut self, o: Vec3) {
        *self = *self + o;
    }
}
impl SubAssign for Vec3 {
    fn sub_assign(&mut self, o: Vec3) {
        *self = *self - o;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quat {
    pub const IDENTITY: Quat = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };
    pub fn axis_angle(axis: Vec3, a: f32) -> Quat {
        let (s, c) = (a * 0.5).sin_cos();
        let n = axis.norm();
        Quat { x: n.x * s, y: n.y * s, z: n.z * s, w: c }
    }
    /// Yaw about Y, then pitch about X, then roll about Z (the usual first-person order).
    pub fn euler(yaw: f32, pitch: f32, roll: f32) -> Quat {
        Quat::axis_angle(Vec3::Y, yaw) * Quat::axis_angle(Vec3::X, pitch) * Quat::axis_angle(Vec3::Z, roll)
    }
    pub fn conj(self) -> Quat {
        Quat { x: -self.x, y: -self.y, z: -self.z, w: self.w }
    }
    pub fn norm(self) -> Quat {
        let l = (self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w).sqrt();
        if l < 1e-12 { Quat::IDENTITY } else { Quat { x: self.x / l, y: self.y / l, z: self.z / l, w: self.w / l } }
    }
    pub fn rotate(self, v: Vec3) -> Vec3 {
        let u = v3(self.x, self.y, self.z);
        let t = u.cross(v) * 2.0;
        v + t * self.w + u.cross(t)
    }
    pub fn slerp(self, mut o: Quat, t: f32) -> Quat {
        let mut d = self.x * o.x + self.y * o.y + self.z * o.z + self.w * o.w;
        if d < 0.0 {
            o = Quat { x: -o.x, y: -o.y, z: -o.z, w: -o.w };
            d = -d;
        }
        if d > 0.9995 {
            return Quat { x: self.x + (o.x - self.x) * t, y: self.y + (o.y - self.y) * t, z: self.z + (o.z - self.z) * t, w: self.w + (o.w - self.w) * t }.norm();
        }
        let th = d.acos();
        let (a, b) = (((1.0 - t) * th).sin() / th.sin(), (t * th).sin() / th.sin());
        Quat { x: self.x * a + o.x * b, y: self.y * a + o.y * b, z: self.z * a + o.z * b, w: self.w * a + o.w * b }
    }
}

impl Mul for Quat {
    type Output = Quat;
    fn mul(self, o: Quat) -> Quat {
        Quat {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }
}

/// 4x4 matrix, row-major (`m[row][col]`), for column vectors: `p' = M * p`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    pub m: [[f32; 4]; 4],
}

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };

    pub fn translation(t: Vec3) -> Mat4 {
        let mut r = Mat4::IDENTITY;
        r.m[0][3] = t.x;
        r.m[1][3] = t.y;
        r.m[2][3] = t.z;
        r
    }
    pub fn scaling(s: Vec3) -> Mat4 {
        let mut r = Mat4::IDENTITY;
        r.m[0][0] = s.x;
        r.m[1][1] = s.y;
        r.m[2][2] = s.z;
        r
    }
    pub fn from_quat(q: Quat) -> Mat4 {
        let (x, y, z, w) = (q.x, q.y, q.z, q.w);
        Mat4 {
            m: [
                [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w), 0.0],
                [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w), 0.0],
                [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y), 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }
    /// Translate * rotate * scale.
    pub fn trs(t: Vec3, r: Quat, s: Vec3) -> Mat4 {
        Mat4::translation(t) * Mat4::from_quat(r) * Mat4::scaling(s)
    }
    /// Right-handed perspective with depth -1 (near) to 1 (far).
    pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        let f = 1.0 / (fov_y * 0.5).tan();
        let mut r = Mat4 { m: [[0.0; 4]; 4] };
        r.m[0][0] = f / aspect;
        r.m[1][1] = f;
        r.m[2][2] = (far + near) / (near - far);
        r.m[2][3] = 2.0 * far * near / (near - far);
        r.m[3][2] = -1.0;
        r
    }
    pub fn mul_vec4(&self, v: [f32; 4]) -> [f32; 4] {
        let mut o = [0.0; 4];
        for (r, out) in o.iter_mut().enumerate() {
            *out = self.m[r][0] * v[0] + self.m[r][1] * v[1] + self.m[r][2] * v[2] + self.m[r][3] * v[3];
        }
        o
    }
    pub fn point(&self, p: Vec3) -> Vec3 {
        let o = self.mul_vec4([p.x, p.y, p.z, 1.0]);
        v3(o[0], o[1], o[2])
    }
    pub fn dir(&self, d: Vec3) -> Vec3 {
        let o = self.mul_vec4([d.x, d.y, d.z, 0.0]);
        v3(o[0], o[1], o[2])
    }
    /// The inverse of a general 4x4 matrix (Gauss-Jordan); a matrix that cannot be inverted gives the identity.
    pub fn inverse(&self) -> Mat4 {
        let mut a = self.m;
        let mut inv = Mat4::IDENTITY.m;
        for c in 0..4 {
            let mut piv = c;
            for r in c + 1..4 {
                if a[r][c].abs() > a[piv][c].abs() {
                    piv = r;
                }
            }
            if a[piv][c].abs() < 1e-12 {
                return Mat4::IDENTITY;
            }
            a.swap(c, piv);
            inv.swap(c, piv);
            let d = 1.0 / a[c][c];
            for k in 0..4 {
                a[c][k] *= d;
                inv[c][k] *= d;
            }
            for r in 0..4 {
                if r != c {
                    let f = a[r][c];
                    if f != 0.0 {
                        for k in 0..4 {
                            a[r][k] -= f * a[c][k];
                            inv[r][k] -= f * inv[c][k];
                        }
                    }
                }
            }
        }
        Mat4 { m: inv }
    }
    /// Split a matrix into translation, rotation and scale (shear is dropped; a mirror shows as negative x scale).
    pub fn decompose(&self) -> (Vec3, Quat, Vec3) {
        let m = &self.m;
        let t = v3(m[0][3], m[1][3], m[2][3]);
        let col = |c: usize| v3(m[0][c], m[1][c], m[2][c]);
        let (c0, c1, c2) = (col(0), col(1), col(2));
        let mut sx = c0.len();
        let (sy, sz) = (c1.len(), c2.len());
        if c0.cross(c1).dot(c2) < 0.0 {
            sx = -sx;
        }
        let s = [sx, sy, sz];
        let mut r = [[0.0f32; 3]; 3];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = if s[j].abs() > 1e-12 { m[i][j] / s[j] } else if i == j { 1.0 } else { 0.0 };
            }
        }
        let tr = r[0][0] + r[1][1] + r[2][2];
        let q = if tr > 0.0 {
            let k = (tr + 1.0).sqrt() * 2.0;
            Quat { w: k / 4.0, x: (r[2][1] - r[1][2]) / k, y: (r[0][2] - r[2][0]) / k, z: (r[1][0] - r[0][1]) / k }
        } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
            let k = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
            Quat { w: (r[2][1] - r[1][2]) / k, x: k / 4.0, y: (r[0][1] + r[1][0]) / k, z: (r[0][2] + r[2][0]) / k }
        } else if r[1][1] > r[2][2] {
            let k = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
            Quat { w: (r[0][2] - r[2][0]) / k, x: (r[0][1] + r[1][0]) / k, y: k / 4.0, z: (r[1][2] + r[2][1]) / k }
        } else {
            let k = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
            Quat { w: (r[1][0] - r[0][1]) / k, x: (r[0][2] + r[2][0]) / k, y: (r[1][2] + r[2][1]) / k, z: k / 4.0 }
        };
        (t, q.norm(), v3(s[0], s[1], s[2]))
    }
    pub fn transpose(&self) -> Mat4 {
        let mut r = Mat4 { m: [[0.0; 4]; 4] };
        for i in 0..4 {
            for j in 0..4 {
                r.m[i][j] = self.m[j][i];
            }
        }
        r
    }
    /// Inverse transpose of the upper 3x3, for transforming normals (correct under non-uniform scale).
    pub fn normal_matrix(&self) -> Mat4 {
        let a = &self.m;
        // minor of row i, column j: the 2x2 determinant left when they are struck out
        let minor = |i: usize, j: usize| {
            let rows: Vec<usize> = (0..3).filter(|r| *r != i).collect();
            let cols: Vec<usize> = (0..3).filter(|c| *c != j).collect();
            a[rows[0]][cols[0]] * a[rows[1]][cols[1]] - a[rows[0]][cols[1]] * a[rows[1]][cols[0]]
        };
        let mut cof = [[0.0f32; 3]; 3];
        for (i, row) in cof.iter_mut().enumerate() {
            for (j, c) in row.iter_mut().enumerate() {
                *c = if (i + j) % 2 == 0 { minor(i, j) } else { -minor(i, j) };
            }
        }
        // the cofactor matrix over the determinant is exactly the inverse transpose
        let det = a[0][0] * cof[0][0] + a[0][1] * cof[0][1] + a[0][2] * cof[0][2];
        let k = if det.abs() > 1e-20 { 1.0 / det } else { 1.0 };
        let mut r = Mat4::IDENTITY;
        for i in 0..3 {
            for j in 0..3 {
                r.m[i][j] = cof[i][j] * k;
            }
        }
        r
    }
}

impl Mul for Mat4 {
    type Output = Mat4;
    fn mul(self, o: Mat4) -> Mat4 {
        let mut r = Mat4 { m: [[0.0; 4]; 4] };
        for i in 0..4 {
            for j in 0..4 {
                r.m[i][j] = (0..4).map(|k| self.m[i][k] * o.m[k][j]).sum();
            }
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).len() < 1e-4
    }

    #[test]
    fn quaternions_rotate_like_matrices_and_compose() {
        let q = Quat::axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2);
        assert!(close(q.rotate(Vec3::X), v3(0.0, 0.0, -1.0)), "+X turned a quarter about +Y points to -Z");
        let m = Mat4::from_quat(q);
        assert!(close(m.dir(v3(1.0, 2.0, 3.0)), q.rotate(v3(1.0, 2.0, 3.0))));
        let (a, b) = (Quat::axis_angle(Vec3::X, 0.4), Quat::axis_angle(Vec3::Y, -1.1));
        let v = v3(0.3, -0.7, 2.0);
        assert!(close((a * b).rotate(v), a.rotate(b.rotate(v))), "(a*b) applies b first");
        assert!(close(q.conj().rotate(q.rotate(v)), v));
        let s = a.slerp(b, 0.0);
        assert!(close(s.rotate(v), a.rotate(v)));
        assert!(close(a.slerp(b, 1.0).rotate(v), b.rotate(v)));
    }

    #[test]
    fn trs_applies_scale_then_rotation_then_translation() {
        let m = Mat4::trs(v3(10.0, 0.0, 0.0), Quat::axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2), v3(2.0, 1.0, 1.0));
        assert!(close(m.point(v3(1.0, 0.0, 0.0)), v3(10.0, 2.0, 0.0)));
    }

    #[test]
    fn perspective_maps_near_and_far_to_minus_one_and_one() {
        let p = Mat4::perspective(1.0, 1.5, 0.1, 100.0);
        let near = p.mul_vec4([0.0, 0.0, -0.1, 1.0]);
        let far = p.mul_vec4([0.0, 0.0, -100.0, 1.0]);
        assert!((near[2] / near[3] + 1.0).abs() < 1e-4 && (far[2] / far[3] - 1.0).abs() < 1e-3);
    }

    #[test]
    fn the_normal_matrix_keeps_normals_perpendicular_under_non_uniform_scale() {
        let m = Mat4::trs(Vec3::ZERO, Quat::euler(0.7, 0.2, 0.1), v3(3.0, 1.0, 0.5));
        let (t1, t2) = (v3(1.0, 1.0, 0.0), v3(0.0, 1.0, 1.0));
        let n = t1.cross(t2);
        let nn = m.normal_matrix().dir(n);
        assert!(nn.dot(m.dir(t1)).abs() < 1e-3 && nn.dot(m.dir(t2)).abs() < 1e-3);
    }
}
