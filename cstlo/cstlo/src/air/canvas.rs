//! A small z-buffered software canvas: flat triangles, billboard discs, HUD primitives.

use super::vec3::Vec3;
use crate::color::Rgb;
use crate::render::Framebuffer;

pub const NEAR: f64 = 0.6;

/// Pinhole camera with a roll-capable basis.
#[derive(Clone, Copy, Debug)]
pub struct Cam {
    pub pos: Vec3,
    pub fwd: Vec3,
    pub up: Vec3,
    pub right: Vec3,
    /// Focal length in pixels.
    pub f: f64,
    pub cx: f64,
    pub cy: f64,
}

impl Cam {
    pub fn new(pos: Vec3, fwd: Vec3, up: Vec3, fov_deg: f64, w: i32, h: i32) -> Cam {
        let right = fwd.cross(up).norm();
        let up = right.cross(fwd).norm();
        let f = (w as f64 * 0.5) / (fov_deg.to_radians() * 0.5).tan();
        Cam { pos, fwd: fwd.norm(), up, right, f, cx: w as f64 * 0.5, cy: h as f64 * 0.5 }
    }
    /// Camera space: x right, y up, z forward.
    pub fn to_cam(&self, p: Vec3) -> Vec3 {
        let r = p - self.pos;
        Vec3::new(r.dot(self.right), r.dot(self.up), r.dot(self.fwd))
    }
    pub fn project(&self, c: Vec3) -> (f64, f64) {
        (self.cx + c.x / c.z * self.f, self.cy - c.y / c.z * self.f)
    }
    /// Screen position of a world point, if it is in front of the camera.
    pub fn screen(&self, p: Vec3) -> Option<(f64, f64, f64)> {
        let c = self.to_cam(p);
        (c.z > NEAR).then(|| {
            let (x, y) = self.project(c);
            (x, y, c.z)
        })
    }
}

pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t) as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// One vertex of a GPU scene: a world-space point with its final (lit and fogged) colour. A triangle vertex has
/// `r == 0`; a disc is two triangles of camera-facing corners (`uv` -1..1) around `pos` with world radius `r`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneVertex {
    pub pos: [f32; 3],
    pub r: f32,
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

/// The 3D scene as a list of coloured triangles, for drawing on the GPU instead of rasterizing on the CPU.
#[derive(Clone, Debug, Default)]
pub struct SceneGeom {
    /// Solid triangles (depth tested and depth writing).
    pub opaque: Vec<SceneVertex>,
    /// Translucent discs (smoke, flashes, sparks): depth tested, blended, not depth writing.
    pub glass: Vec<SceneVertex>,
}

pub struct Canvas<'a> {
    pub fb: &'a mut Framebuffer,
    pub z: &'a mut [f32],
    pub w: i32,
    pub h: i32,
    /// When set, `tri` and `disc` record into this instead of drawing (see [`Canvas::recording`]).
    pub rec: Option<&'a mut SceneGeom>,
}

impl<'a> Canvas<'a> {
    pub fn new(fb: &'a mut Framebuffer, z: &'a mut [f32]) -> Self {
        let (w, h) = (fb.width() as i32, fb.height() as i32);
        Canvas { fb, z, w, h, rec: None }
    }

    /// A canvas that records triangles and discs into `geom` instead of drawing them; the scene code is the same.
    /// (It still needs a framebuffer and depth buffer to hold: a 1x1 pair will do.)
    pub fn recording(fb: &'a mut Framebuffer, z: &'a mut [f32], geom: &'a mut SceneGeom) -> Self {
        let mut c = Canvas::new(fb, z);
        c.rec = Some(geom);
        c
    }

    pub fn put(&mut self, x: i32, y: i32, c: Rgb) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.fb.set(x as usize, y as usize, c);
        }
    }

    pub fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f64) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            let o = self.fb.get(x as usize, y as usize);
            self.fb.set(x as usize, y as usize, mix(o, c, a));
        }
    }

    /// Flat triangle from world-space vertices, near-clipped and depth tested.
    pub fn tri(&mut self, cam: &Cam, a: Vec3, b: Vec3, c: Vec3, col: Rgb) {
        if let Some(g) = self.rec.as_deref_mut() {
            let color = [col.0 as f32 / 255.0, col.1 as f32 / 255.0, col.2 as f32 / 255.0, 1.0];
            for p in [a, b, c] {
                g.opaque.push(SceneVertex { pos: [p.x as f32, p.y as f32, p.z as f32], r: 0.0, uv: [0.0; 2], color });
            }
            return;
        }
        let pts = [cam.to_cam(a), cam.to_cam(b), cam.to_cam(c)];
        if pts.iter().all(|p| p.z < NEAR) {
            return;
        }
        let mut poly = [Vec3::default(); 4];
        let mut n = 0;
        for i in 0..3 {
            let (p, q) = (pts[i], pts[(i + 1) % 3]);
            let (pin, qin) = (p.z >= NEAR, q.z >= NEAR);
            if pin {
                poly[n] = p;
                n += 1;
            }
            if pin != qin {
                let t = (NEAR - p.z) / (q.z - p.z);
                poly[n] = p + (q - p) * t;
                n += 1;
            }
        }
        if n < 3 {
            return;
        }
        let mut s = [(0.0, 0.0, 0.0); 4];
        for k in 0..n {
            let (x, y) = cam.project(poly[k]);
            s[k] = (x, y, 1.0 / poly[k].z);
        }
        for i in 1..n - 1 {
            self.fill([s[0], s[i], s[i + 1]], col);
        }
    }

    /// Scanline span fill; depth (1/z) comes from a plane equation stepped along each span.
    fn fill(&mut self, p: [(f64, f64, f64); 3], col: Rgb) {
        let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
        if area.abs() < 1e-9 {
            return;
        }
        let inv = 1.0 / area;
        let dzdx = ((p[1].2 - p[0].2) * (p[2].1 - p[0].1) - (p[2].2 - p[0].2) * (p[1].1 - p[0].1)) * inv;
        let dzdy = ((p[2].2 - p[0].2) * (p[1].0 - p[0].0) - (p[1].2 - p[0].2) * (p[2].0 - p[0].0)) * inv;
        let mut v = p;
        v.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let ya = ((v[0].1 - 0.5).ceil().max(0.0)) as i32;
        let yb = ((v[2].1 - 0.5).floor().min((self.h - 1) as f64)) as i32;
        let tall = v[2].1 - v[0].1;
        if ya > yb || tall <= 0.0 {
            return;
        }
        for y in ya..=yb {
            let py = y as f64 + 0.5;
            let xa = v[0].0 + (v[2].0 - v[0].0) * (py - v[0].1) / tall;
            let (s0, s1) = if py < v[1].1 { (v[0], v[1]) } else { (v[1], v[2]) };
            let sh = s1.1 - s0.1;
            let xb = if sh > 1e-12 { s0.0 + (s1.0 - s0.0) * ((py - s0.1) / sh) } else { s1.0 };
            let (xl, xr) = if xa < xb { (xa, xb) } else { (xb, xa) };
            let x0 = ((xl - 0.5).ceil().max(0.0)) as i32;
            let x1 = ((xr - 0.5).floor().min((self.w - 1) as f64)) as i32;
            if x0 > x1 {
                continue;
            }
            let mut iz = p[0].2 + dzdx * (x0 as f64 + 0.5 - p[0].0) + dzdy * (py - p[0].1);
            let row = (y * self.w) as usize;
            for x in x0..=x1 {
                let i = row + x as usize;
                if iz as f32 > self.z[i] {
                    self.z[i] = iz as f32;
                    self.fb.set(x as usize, y as usize, col);
                }
                iz += dzdx;
            }
        }
    }

    /// Camera-facing disc of world radius `r`, depth tested but not depth-writing.
    pub fn disc(&mut self, cam: &Cam, p: Vec3, r: f64, col: Rgb, alpha: f64) {
        if let Some(g) = self.rec.as_deref_mut() {
            let color = [col.0 as f32 / 255.0, col.1 as f32 / 255.0, col.2 as f32 / 255.0, alpha.clamp(0.0, 1.0) as f32];
            let v = |u: f32, w: f32| SceneVertex { pos: [p.x as f32, p.y as f32, p.z as f32], r: r as f32, uv: [u, w], color };
            let (a, b, c, d) = (v(-1.0, -1.0), v(1.0, -1.0), v(1.0, 1.0), v(-1.0, 1.0));
            g.glass.extend([a, b, c, a, c, d]);
            return;
        }
        let c = cam.to_cam(p);
        if c.z < NEAR {
            return;
        }
        let (sx, sy) = cam.project(c);
        let pr = (r * cam.f / c.z).max(0.8);
        let iz = (1.0 / c.z) as f32;
        let (x0, x1) = ((sx - pr).floor() as i32, (sx + pr).ceil() as i32);
        let (y0, y1) = ((sy - pr).floor() as i32, (sy + pr).ceil() as i32);
        for y in y0.max(0)..=y1.min(self.h - 1) {
            for x in x0.max(0)..=x1.min(self.w - 1) {
                let (dx, dy) = (x as f64 + 0.5 - sx, y as f64 + 0.5 - sy);
                if dx * dx + dy * dy <= pr * pr && iz >= self.z[(y * self.w + x) as usize] {
                    self.blend(x, y, col, alpha);
                }
            }
        }
    }

    // ---- 2D HUD primitives (no depth) ----

    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb, a: f64) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.blend(xx, yy, c, a);
            }
        }
    }

    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Rgb) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut e) = (x0, y0, dx + dy);
        loop {
            self.put(x, y, c);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * e;
            if e2 >= dy {
                e += dy;
                x += sx;
            }
            if e2 <= dx {
                e += dx;
                y += sy;
            }
        }
    }

    pub fn ring(&mut self, cx: i32, cy: i32, r: i32, c: Rgb) {
        let n = (r * 8).max(16);
        for i in 0..n {
            let a = i as f64 / n as f64 * std::f64::consts::TAU;
            self.put(cx + (a.cos() * r as f64).round() as i32, cy + (a.sin() * r as f64).round() as i32, c);
        }
    }

    pub fn dot(&mut self, cx: i32, cy: i32, r: i32, c: Rgb) {
        for y in -r..=r {
            for x in -r..=r {
                if x * x + y * y <= r * r {
                    self.put(cx + x, cy + y, c);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearer_triangle_wins_and_near_clip_does_not_panic() {
        let mut fb = Framebuffer::new(40, 30);
        let mut z = vec![0.0f32; 40 * 30];
        let cam = Cam::new(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 80.0, 40, 30);
        let mut cv = Canvas::new(&mut fb, &mut z);
        let big = |y: f64| [Vec3::new(-20.0, y, -20.0), Vec3::new(20.0, y, -20.0), Vec3::new(0.0, y, 25.0)];
        let far = big(50.0);
        cv.tri(&cam, far[0], far[1], far[2], Rgb(0, 0, 255));
        let near = big(20.0);
        cv.tri(&cam, near[0], near[1], near[2], Rgb(255, 0, 0));
        // reverse order must give the same winner
        cv.tri(&cam, far[0], far[1], far[2], Rgb(0, 255, 0));
        assert_eq!(cv.fb.get(20, 15), Rgb(255, 0, 0));
        // triangle crossing the camera plane
        cv.tri(&cam, Vec3::new(-5.0, -5.0, 0.0), Vec3::new(5.0, 30.0, 0.0), Vec3::new(0.0, 30.0, 8.0), Rgb(9, 9, 9));
    }

    #[test]
    fn rolled_camera_swaps_axes() {
        let cam = Cam::new(Vec3::default(), Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 90.0, 100, 100);
        // "up" is world east, so an object to the east appears above centre
        let (_, y, _) = cam.screen(Vec3::new(10.0, 50.0, 0.0)).unwrap();
        assert!(y < 50.0);
    }
}
