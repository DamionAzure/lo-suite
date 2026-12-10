//! Procedural terrain: smooth value noise, land above a flat sea at z = 0.

use crate::color::Rgb;

#[derive(Clone, Copy, Debug)]
pub struct Terrain {
    pub seed: u32,
}

fn hash(ix: i32, iy: i32, seed: u32) -> f64 {
    let mut h = (ix as u32).wrapping_mul(0x9E37_79B1)
        ^ (iy as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h as f64 / u32::MAX as f64
}

fn noise(x: f64, y: f64, seed: u32) -> f64 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let (ix, iy) = (ix as i32, iy as i32);
    let a = hash(ix, iy, seed);
    let b = hash(ix + 1, iy, seed);
    let c = hash(ix, iy + 1, seed);
    let d = hash(ix + 1, iy + 1, seed);
    let top = a + (b - a) * sx;
    let bot = c + (d - c) * sx;
    top + (bot - top) * sy
}

impl Terrain {
    pub fn new(seed: u32) -> Self {
        Terrain { seed }
    }

    /// Ground height at (x, y); 0 means sea.
    pub fn height(&self, x: f64, y: f64) -> f64 {
        let mut n = 0.0;
        let mut amp = 0.5;
        let mut f = 1.0 / 520.0;
        for o in 0..4 {
            n += amp * noise(x * f, y * f, self.seed.wrapping_add(o * 101));
            amp *= 0.5;
            f *= 2.0;
        }
        ((n / 0.9375 - 0.47) * 190.0).max(0.0)
    }

    /// Base colour for ground at average height `h` (before lighting and fog).
    pub fn color(h: f64, jitter: f64) -> Rgb {
        let (r, g, b) = if h < 1.6 {
            (214.0, 196.0, 140.0)
        } else if h < 24.0 {
            let t = (h - 1.6) / 22.4;
            (64.0 + 50.0 * t, 128.0 + 12.0 * t, 58.0 + 10.0 * t)
        } else if h < 42.0 {
            let t = (h - 24.0) / 18.0;
            (114.0 + 8.0 * t, 140.0 - 28.0 * t, 68.0 + 36.0 * t)
        } else {
            (236.0, 238.0, 246.0)
        };
        let k = 1.0 + jitter;
        Rgb((r * k).min(255.0) as u8, (g * k).min(255.0) as u8, (b * k).min(255.0) as u8)
    }

    /// Cheap per-cell brightness wobble so flat areas still look faceted.
    pub fn jitter(&self, ix: i32, iy: i32, tri: u32) -> f64 {
        (hash(ix, iy, self.seed ^ (tri * 7919)) - 0.5) * 0.12
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_with_sea_and_land() {
        let t = Terrain::new(7);
        assert_eq!(t.height(123.0, -456.0), t.height(123.0, -456.0));
        let (mut land, mut sea, mut max) = (0, 0, 0.0f64);
        for i in -40..40 {
            for j in -40..40 {
                let h = t.height(i as f64 * 97.0, j as f64 * 97.0);
                if h > 0.0 { land += 1 } else { sea += 1 }
                max = max.max(h);
            }
        }
        assert!(land > 600 && sea > 600, "land {land} sea {sea}");
        assert!(max > 25.0 && max < 130.0, "max {max}");
    }

    #[test]
    fn continuous() {
        let t = Terrain::new(3);
        assert!((t.height(10.0, 10.0) - t.height(10.2, 10.0)).abs() < 3.0);
    }
}
