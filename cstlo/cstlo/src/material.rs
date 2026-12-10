//! Procedural surface materials. No image files: every texture is generated in code
//! the first time a level is loaded ("baked" into a 64×64 pixel grid).

use crate::color::Rgb;

/// Texture size in pixels (power of two so wrapping is a cheap `& 63`).
pub const TEX: usize = 64;

/// What a wall, floor or ceiling is made of. Use these in level files.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Material {
    Brick,
    Stone,
    Wood,
    Metal,
    Marble,
    Checker,
    /// A single colour with a touch of grain, e.g. `Material::Flat(Rgb(40, 40, 60))`.
    Flat(Rgb),
}

/// A baked 64×64 texture.
pub struct Texture {
    px: Vec<Rgb>,
    /// Half-size, quarter-size, ... down to 4x4 (each a 2x2 box filter of the one above).
    mips: Vec<Vec<Rgb>>,
}

/// How many mip levels below the full-size texture exist (32, 16, 8, 4).
pub const MIP_LEVELS: usize = 4;

/// Which mip level suits a surface where one screen pixel covers `texels_per_pixel` texels
/// of the full-size texture: 1 texel -> level 0, 2 -> 1, 4 -> 2 and so on.
#[inline]
pub fn mip_for(texels_per_pixel: f64) -> usize {
    if texels_per_pixel < 1.5 {
        0
    } else if texels_per_pixel < 3.0 {
        1
    } else if texels_per_pixel < 6.0 {
        2
    } else if texels_per_pixel < 12.0 {
        3
    } else {
        4
    }
}

impl Texture {
    /// Sample with `u`, `v` in 0..1 (nearest neighbour, wraps around).
    pub fn sample(&self, u: f64, v: f64) -> Rgb {
        let x = (u * TEX as f64) as usize & (TEX - 1);
        let y = (v * TEX as f64) as usize & (TEX - 1);
        self.px[y * TEX + x]
    }

    /// Like [`sample`](Self::sample) but from mip `level` (0 = full size, see [`mip_for`]).
    #[inline]
    pub fn sample_mip(&self, u: f64, v: f64, level: usize) -> Rgb {
        if level == 0 {
            return self.sample(u, v);
        }
        let size = TEX >> level;
        let x = (u * size as f64) as usize & (size - 1);
        let y = (v * size as f64) as usize & (size - 1);
        self.mips[level - 1][y * size + x]
    }
}

fn build_mips(px: &[Rgb]) -> Vec<Vec<Rgb>> {
    let mut mips: Vec<Vec<Rgb>> = Vec::new();
    let mut size = TEX;
    for _ in 0..MIP_LEVELS {
        let src: &[Rgb] = mips.last().map_or(px, |m| m.as_slice());
        let half = size / 2;
        let mut out = Vec::with_capacity(half * half);
        for y in 0..half {
            for x in 0..half {
                let p = [src[(2 * y) * size + 2 * x], src[(2 * y) * size + 2 * x + 1], src[(2 * y + 1) * size + 2 * x], src[(2 * y + 1) * size + 2 * x + 1]];
                let avg = |f: fn(&Rgb) -> u8| ((p.iter().map(|c| f(c) as u32).sum::<u32>() + 2) / 4) as u8;
                out.push(Rgb(avg(|c| c.0), avg(|c| c.1), avg(|c| c.2)));
            }
        }
        mips.push(out);
        size = half;
    }
    mips
}

impl Material {
    pub fn bake(self) -> Texture {
        let mut px = Vec::with_capacity(TEX * TEX);
        for y in 0..TEX as u32 {
            for x in 0..TEX as u32 {
                px.push(self.pixel(x, y));
            }
        }
        let mips = build_mips(&px);
        Texture { px, mips }
    }

    fn pixel(self, x: u32, y: u32) -> Rgb {
        match self {
            Material::Brick => brick(x, y),
            Material::Stone => stone(x, y),
            Material::Wood => wood(x, y),
            Material::Metal => metal(x, y),
            Material::Marble => marble(x, y),
            Material::Checker => checker(x, y),
            Material::Flat(c) => c.scale(0.96 + 0.08 * noise(x, y, 1)),
        }
    }
}

// ---- tiny deterministic hash noise (no rand dependency, same result every run) ----

fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h = x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

/// Pseudo-random value in 0..1 for a given pixel/cell.
fn noise(x: u32, y: u32, seed: u32) -> f32 {
    (hash(x, y, seed) & 0xFFFF) as f32 / 65535.0
}

fn brick(x: u32, y: u32) -> Rgb {
    let row = y / 16;
    let off = if row % 2 == 1 { 16 } else { 0 };
    let bx = (x + off) % 32;
    let by = y % 16;
    if by < 2 || bx < 2 {
        return Rgb(172, 166, 156).scale(0.85 + 0.15 * noise(x, y, 3));
    }
    let per_brick = 0.78 + 0.44 * noise((x + off) / 32, row, 7);
    let grain = 0.92 + 0.16 * noise(x, y, 9);
    Rgb(160, 62, 44).scale(per_brick * grain)
}

fn stone(x: u32, y: u32) -> Rgb {
    let bx = x % 32;
    let by = y % 32;
    if bx < 1 || by < 1 {
        return Rgb(52, 52, 58);
    }
    let per_block = 0.78 + 0.36 * noise(x / 32, y / 32, 11);
    let grain = 0.88 + 0.24 * noise(x / 2, y / 2, 13);
    let bevel = if bx < 3 || by < 3 {
        0.86
    } else if bx > 29 || by > 29 {
        1.1
    } else {
        1.0
    };
    Rgb(118, 120, 128).scale(per_block * grain * bevel)
}

fn wood(x: u32, y: u32) -> Rgb {
    let plank = x / 16;
    if x % 16 == 0 {
        return Rgb(38, 24, 14);
    }
    let wave = (y as f32 * 0.35 + plank as f32 * 5.3 + noise(plank, 0, 5) * 6.0).sin() * 0.5 + 0.5;
    let per_plank = 0.8 + 0.3 * noise(plank, 1, 17);
    Rgb(128, 86, 48).scale(per_plank * (0.82 + 0.3 * wave) * (0.95 + 0.1 * noise(x, y, 19)))
}

fn metal(x: u32, y: u32) -> Rgb {
    let bx = x % 32;
    let by = y % 32;
    if bx < 2 || by < 2 {
        Rgb(28, 32, 40)
    } else if matches!(bx, 4 | 5 | 26 | 27) && matches!(by, 4 | 5 | 26 | 27) {
        Rgb(150, 160, 175)
    } else if (14..18).contains(&by) {
        Rgb(70, 150, 190).scale(0.9 + 0.2 * noise(x, y, 2))
    } else {
        Rgb(78, 88, 104).scale(0.9 + 0.2 * noise(x, y, 21))
    }
}

fn marble(x: u32, y: u32) -> Rgb {
    if x % 32 == 0 || y % 32 == 0 {
        return Rgb(92, 92, 98);
    }
    let base = if (x / 32 + y / 32) % 2 == 0 {
        Rgb(208, 206, 202)
    } else {
        Rgb(184, 186, 194)
    };
    let vein = (x as f32 * 0.18 + y as f32 * 0.11 + noise(x / 8, y / 8, 23) * 5.0).sin().abs();
    let v = if vein < 0.08 { 0.7 } else { 1.0 };
    base.scale(v * (0.95 + 0.1 * noise(x, y, 29)))
}

fn checker(x: u32, y: u32) -> Rgb {
    let dark = (x / 16 + y / 16) % 2 == 0;
    let base = if dark { Rgb(38, 38, 46) } else { Rgb(172, 160, 138) };
    base.scale(0.94 + 0.12 * noise(x, y, 31))
}
