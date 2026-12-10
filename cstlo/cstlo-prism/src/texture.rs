//! Textures: RGBA images you can sample with wrap-around coordinates.
use cstlo::art::SpriteArt;

#[derive(Clone, Debug)]
pub struct Texture {
    pub w: usize,
    pub h: usize,
    /// `w * h * 4` bytes, row 0 at the top (v = 0).
    pub rgba: Vec<u8>,
    /// Smooth between texels instead of picking the nearest one.
    pub bilinear: bool,
    /// Half-size copies (level 1, 2, ...) used for distant surfaces: (width, height, rgba).
    mips: Vec<(usize, usize, Vec<u8>)>,
}

impl Texture {
    pub fn new(w: usize, h: usize, rgba: Vec<u8>) -> Texture {
        assert_eq!(rgba.len(), w * h * 4, "texture data does not match its size");
        let mips = build_mips(w, h, &rgba);
        Texture { w, h, rgba, bilinear: false, mips }
    }

    /// A texture from PNG or JPEG file contents (told apart by their first bytes).
    pub fn from_image(bytes: &[u8]) -> Result<Texture, String> {
        let (w, h, rgba) = if bytes.starts_with(&[0xFF, 0xD8]) { cstlo::jpeg::decode(bytes)? } else { cstlo::png::decode(bytes)? };
        Ok(Texture::new(w, h, rgba))
    }

    /// The same as `from_image` (kept for older callers).
    pub fn from_png(bytes: &[u8]) -> Result<Texture, String> {
        Texture::from_image(bytes)
    }

    /// Turn this picture into a normal map, treating brightness as height (bright = raised): bricks with dark
    /// mortar become bricks with grooves. `strength` scales the bumps (about 1 to 4). Wraps around the edges, so
    /// tiling textures stay seamless.
    pub fn bump_to_normal(&self, strength: f32) -> Texture {
        let lum = |x: i64, y: i64| {
            let (x, y) = (x.rem_euclid(self.w as i64) as usize, y.rem_euclid(self.h as i64) as usize);
            let i = (y * self.w + x) * 4;
            (self.rgba[i] as f32 + self.rgba[i + 1] as f32 + self.rgba[i + 2] as f32) / (3.0 * 255.0)
        };
        let mut out = Vec::with_capacity(self.w * self.h * 4);
        for y in 0..self.h as i64 {
            for x in 0..self.w as i64 {
                let dx = (lum(x + 1, y) - lum(x - 1, y)) * 0.5 * strength;
                let up = (lum(x, y - 1) - lum(x, y + 1)) * 0.5 * strength; // up on the image is decreasing y
                let len = (dx * dx + up * up + 1.0).sqrt();
                let enc = |v: f32| ((v / len * 0.5 + 0.5) * 255.0 + 0.5) as u8;
                out.extend_from_slice(&[enc(-dx), enc(-up), enc(1.0), 255]);
            }
        }
        let mut t = Texture::new(self.w, self.h, out);
        t.bilinear = true;
        t
    }

    /// One frame of a pixel-art picture (a `.cspr`, Aseprite or Chickxel sprite) as a texture.
    pub fn from_art(art: &SpriteArt, frame: usize) -> Texture {
        let f = &art.frames[frame.min(art.frames.len() - 1)];
        let mut rgba = Vec::with_capacity(art.w * art.h * 4);
        for p in &f.px {
            match p {
                Some(i) => {
                    let c = art.palette[*i as usize];
                    rgba.extend_from_slice(&[c.0, c.1, c.2, 255]);
                }
                None => rgba.extend_from_slice(&[0, 0, 0, 0]),
            }
        }
        Texture::new(art.w, art.h, rgba)
    }

    /// A two-colour checkerboard of `cells` by `cells` squares, each `px` pixels.
    pub fn checker(cells: usize, px: usize, a: [u8; 3], b: [u8; 3]) -> Texture {
        let s = cells * px;
        let mut rgba = Vec::with_capacity(s * s * 4);
        for y in 0..s {
            for x in 0..s {
                let c = if (x / px + y / px) % 2 == 0 { a } else { b };
                rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        Texture::new(s, s, rgba)
    }

    /// Bricks with mortar lines; a classic wall texture.
    pub fn bricks(size: usize, brick: [u8; 3], mortar: [u8; 3]) -> Texture {
        let mut rgba = Vec::with_capacity(size * size * 4);
        let (bh, bw) = (size / 8, size / 4);
        for y in 0..size {
            for x in 0..size {
                let row = y / bh;
                let xo = (x + if row % 2 == 1 { bw / 2 } else { 0 }) % size;
                let edge = y % bh < 2 || xo % bw < 2;
                let n = ((x * 7 + y * 13 + row * 31) % 17) as i32 - 8;
                let c = if edge { mortar } else { [0, 1, 2].map(|i| (brick[i] as i32 + n).clamp(0, 255) as u8) };
                rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        Texture::new(size, size, rgba)
    }

    /// Number of mip levels including the full-size one.
    pub fn levels(&self) -> usize {
        self.mips.len() + 1
    }

    fn texel_at(&self, level: usize, x: i64, y: i64) -> [f32; 4] {
        if level == 0 {
            return self.texel(x, y);
        }
        let (w, h, d) = &self.mips[level - 1];
        let (x, y) = (x.rem_euclid(*w as i64) as usize, y.rem_euclid(*h as i64) as usize);
        let i = (y * w + x) * 4;
        [d[i] as f32, d[i + 1] as f32, d[i + 2] as f32, d[i + 3] as f32]
    }

    /// Like `sample`, but for a surface that covers `texels_per_pixel` texels of the full-size image per screen
    /// pixel: above 1 it blends between smaller copies so distant patterns average out instead of shimmering.
    pub fn sample_footprint(&self, u: f32, v: f32, texels_per_pixel: f32) -> [f32; 4] {
        if texels_per_pixel <= 1.0 || self.mips.is_empty() {
            return self.sample(u, v);
        }
        let lod = texels_per_pixel.log2().min(self.mips.len() as f32);
        let l0 = lod.floor() as usize;
        let t = lod - l0 as f32;
        let at = |l: usize| {
            if l == 0 {
                let c = self.sample(u, v);
                return c;
            }
            let (w, h) = (self.mips[l - 1].0 as f32, self.mips[l - 1].1 as f32);
            let c = self.texel_at(l, (u * w).floor() as i64, (v * h).floor() as i64);
            [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, c[3] / 255.0]
        };
        let a = at(l0);
        if t < 1e-3 || l0 >= self.mips.len() {
            return a;
        }
        let b = at(l0 + 1);
        [0, 1, 2, 3].map(|k| a[k] + (b[k] - a[k]) * t)
    }

    /// Whether any texel is see-through (alpha under 250).
    pub fn has_transparency(&self) -> bool {
        self.rgba.chunks_exact(4).any(|p| p[3] < 250)
    }

    /// Smooth or crisp when a file does not say: pictures up to 128 pixels across are almost always pixel art
    /// (tilesets, sprites), which should stay crisp; bigger ones are smoothed.
    pub fn default_smoothing(w: usize, h: usize) -> bool {
        w.max(h) > 128
    }

    fn texel(&self, x: i64, y: i64) -> [f32; 4] {
        let (x, y) = (x.rem_euclid(self.w as i64) as usize, y.rem_euclid(self.h as i64) as usize);
        let i = (y * self.w + x) * 4;
        [self.rgba[i] as f32, self.rgba[i + 1] as f32, self.rgba[i + 2] as f32, self.rgba[i + 3] as f32]
    }

    /// Colour (0..1 per channel) and alpha at `(u, v)`; coordinates repeat outside 0..1.
    pub fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let (fx, fy) = (u * self.w as f32, v * self.h as f32);
        let t = if self.bilinear {
            let (x0, y0) = ((fx - 0.5).floor(), (fy - 0.5).floor());
            let (tx, ty) = (fx - 0.5 - x0, fy - 0.5 - y0);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let (a, b, c, d) = (self.texel(x0, y0), self.texel(x0 + 1, y0), self.texel(x0, y0 + 1), self.texel(x0 + 1, y0 + 1));
            let mut o = [0.0; 4];
            for k in 0..4 {
                o[k] = (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty;
            }
            o
        } else {
            self.texel(fx.floor() as i64, fy.floor() as i64)
        };
        [t[0] / 255.0, t[1] / 255.0, t[2] / 255.0, t[3] / 255.0]
    }
}

fn build_mips(w: usize, h: usize, rgba: &[u8]) -> Vec<(usize, usize, Vec<u8>)> {
    let mut out: Vec<(usize, usize, Vec<u8>)> = vec![];
    let (mut cw, mut ch) = (w, h);
    while cw > 1 || ch > 1 {
        let (nw, nh) = ((cw / 2).max(1), (ch / 2).max(1));
        let src: &[u8] = out.last().map_or(rgba, |m| &m.2);
        let mut d = vec![0u8; nw * nh * 4];
        for y in 0..nh {
            for x in 0..nw {
                for k in 0..4 {
                    let mut sum = 0u32;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (sx, sy) = ((x * 2 + dx).min(cw - 1), (y * 2 + dy).min(ch - 1));
                        sum += src[(sy * cw + sx) * 4 + k] as u32;
                    }
                    d[(y * nw + x) * 4 + k] = ((sum + 2) / 4) as u8;
                }
            }
        }
        out.push((nw, nh, d));
        (cw, ch) = (nw, nh);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bump_picture_becomes_a_normal_map_that_leans_away_from_the_bump() {
        // a bright vertical bar in the middle of a dark 9x9 picture
        let mut px = vec![0u8; 9 * 9 * 4];
        for y in 0..9 {
            for x in 0..9 {
                let v = if (3..6).contains(&x) { 255 } else { 0 };
                px[(y * 9 + x) * 4..(y * 9 + x) * 4 + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let n = Texture::new(9, 9, px).bump_to_normal(2.0);
        let at = |x: usize, y: usize| n.rgba[(y * 9 + x) * 4..(y * 9 + x) * 4 + 3].to_vec();
        assert!(at(2, 4)[0] < 120, "left of the bar leans left: {:?}", at(2, 4));
        assert!(at(6, 4)[0] > 136, "right of the bar leans right: {:?}", at(6, 4));
        assert!((at(0, 4)[0] as i32 - 128).abs() <= 1 && at(0, 4)[2] > 250, "flat ground is straight up: {:?}", at(0, 4));
        assert_eq!(at(4, 4)[0], at(4, 0)[0], "the same all the way up a vertical bar");
    }

    #[test]
    fn far_away_checkers_average_to_grey() {
        let t = Texture::checker(8, 2, [255, 255, 255], [0, 0, 0]);
        assert_eq!(t.levels(), 5);
        let near = t.sample_footprint(0.1, 0.1, 1.0);
        assert!(near[0] == 1.0 || near[0] == 0.0);
        let far = t.sample_footprint(0.1, 0.1, 4.0);
        assert!((far[0] - 0.5).abs() < 0.05, "{far:?}");
        let way = t.sample_footprint(0.3, 0.7, 1000.0);
        assert!((way[0] - 0.5).abs() < 0.05, "{way:?}");
    }

    #[test]
    fn sampling_wraps_and_picks_the_right_texel() {
        let t = Texture::checker(2, 1, [255, 0, 0], [0, 0, 255]);
        assert_eq!(t.sample(0.25, 0.25)[0], 1.0);
        assert_eq!(t.sample(0.75, 0.25)[2], 1.0);
        assert_eq!(t.sample(1.25, 0.25)[0], 1.0, "u repeats");
        assert_eq!(t.sample(-0.25, 0.25)[2], 1.0, "negative u repeats");
    }

    #[test]
    fn bilinear_blends_between_texels() {
        let mut t = Texture::new(2, 1, vec![0, 0, 0, 255, 200, 200, 200, 255]);
        assert_eq!(t.sample(0.5, 0.5)[0], 200.0 / 255.0, "nearest at the seam picks one side");
        t.bilinear = true;
        let mid = t.sample(0.5, 0.5)[0];
        assert!((mid - 100.0 / 255.0).abs() < 0.01, "{mid}");
    }

    #[test]
    fn pixel_art_frames_become_textures_with_see_through_holes() {
        let mut art = SpriteArt::new("t", 2, 2);
        art.frames[0].px[0] = Some(5);
        let t = Texture::from_art(&art, 0);
        assert_eq!(t.sample(0.1, 0.1)[3], 1.0);
        assert_eq!(t.sample(0.9, 0.9)[3], 0.0);
        let png = cstlo::png::encode(2, 1, &[1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(Texture::from_png(&png).unwrap().w, 2);
    }
}
