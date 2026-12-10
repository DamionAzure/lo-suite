//! Drawing the sky, sea, land, aircraft and effects.

use super::canvas::{mix, Cam, Canvas, SceneGeom};
use super::game::{AirGame, FxKind, Kind};
use super::vec3::Vec3;
use crate::air::terrain::Terrain;
use crate::color::Rgb;
use crate::render::Framebuffer;

pub const FAR: f64 = 1500.0;

/// Colours and constants of the sky and sea, for a renderer that shades them itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyParams {
    pub haze: [f32; 3],
    pub sky_top: [f32; 3],
    pub sea_deep: [f32; 3],
    pub sea_light: [f32; 3],
    pub far: f32,
    pub sun: [f32; 3],
    pub time: f32,
}
pub const HAZE: Rgb = Rgb(176, 205, 228);
const SKY_TOP: Rgb = Rgb(52, 110, 196);
const SEA_DEEP: Rgb = Rgb(20, 78, 128);
const SEA_LIGHT: Rgb = Rgb(44, 120, 170);
const CELL: f64 = 30.0;
const RADIUS: i32 = 50;

fn sun() -> Vec3 {
    Vec3::new(0.45, 0.35, 0.82).norm()
}

pub struct Tri {
    pub(super) v: [Vec3; 3],
    pub(super) c: Rgb,
}

/// Low-poly fighter in local axes (x right, y nose, z up).
pub fn plane_mesh(body: Rgb, wing: Rgb, accent: Rgb) -> Vec<Tri> {
    let v = Vec3::new;
    let canopy = Rgb(150, 205, 235);
    let (nose, tail) = (v(0.0, 6.0, 0.0), v(0.0, -5.5, 0.3));
    let (top, bot, l, r) = (v(0.0, 1.5, 0.9), v(0.0, 1.5, -0.7), v(-0.85, 1.5, 0.0), v(0.85, 1.5, 0.0));
    let mut t = vec![];
    for (a, b) in [(top, r), (r, bot), (bot, l), (l, top)] {
        t.push(Tri { v: [nose, a, b], c: body });
        t.push(Tri { v: [tail, b, a], c: accent });
    }
    t.push(Tri { v: [v(0.0, 3.6, 0.35), v(-0.5, 1.4, 0.75), v(0.5, 1.4, 0.75)], c: canopy });
    t.push(Tri { v: [v(0.5, 1.4, 0.75), v(-0.5, 1.4, 0.75), v(0.0, -0.4, 1.0)], c: canopy });
    for s in [-1.0, 1.0] {
        t.push(Tri { v: [v(0.8 * s, 2.2, 0.0), v(5.4 * s, -2.4, 0.25), v(0.8 * s, -2.2, 0.0)], c: wing });
        t.push(Tri { v: [v(5.4 * s, -2.4, 0.25), v(5.8 * s, -3.4, 0.25), v(4.6 * s, -2.9, 0.25)], c: accent });
        t.push(Tri { v: [v(0.3 * s, -4.2, 0.3), v(2.9 * s, -5.9, 0.35), v(0.3 * s, -5.4, 0.3)], c: wing });
    }
    t.push(Tri { v: [v(0.0, -3.0, 0.5), v(0.0, -5.9, 2.9), v(0.0, -5.2, 0.5)], c: accent });
    t
}

/// The Sky Ship: a 220 m flying-wing airship with a long hull, swept wings, twin fins, a bridge dome and
/// eight gun turrets (in local axes: x right, y nose, z up). An original design.
pub fn sky_ship_mesh() -> Vec<Tri> {
    let v = Vec3::new;
    let (hull, belly, wing, accent, glass, glow) =
        (Rgb(86, 92, 108), Rgb(58, 62, 76), Rgb(64, 70, 92), Rgb(200, 52, 52), Rgb(150, 205, 235), Rgb(255, 170, 70));
    let mut t = vec![];
    // cross-sections along the hull: (y, half width, top, bottom)
    let rings = [(70.0, 14.0, 12.0, -10.0), (0.0, 26.0, 19.0, -14.0), (-70.0, 21.0, 15.0, -10.0)];
    let ring = |y: f64, w: f64, top: f64, bot: f64| [v(0.0, y, top), v(w, y, 0.0), v(0.0, y, bot), v(-w, y, 0.0)];
    let (nose, tail) = (v(0.0, 110.0, 0.0), v(0.0, -110.0, 1.0));
    let first = ring(rings[0].0, rings[0].1, rings[0].2, rings[0].3);
    for k in 0..4 {
        let (a, b) = (first[k], first[(k + 1) % 4]);
        t.push(Tri { v: [nose, a, b], c: if k < 2 { hull } else { belly } });
    }
    for pair in rings.windows(2) {
        let (a, b) = (ring(pair[0].0, pair[0].1, pair[0].2, pair[0].3), ring(pair[1].0, pair[1].1, pair[1].2, pair[1].3));
        for k in 0..4 {
            let c = if k < 2 { hull } else { belly };
            t.push(Tri { v: [a[k], a[(k + 1) % 4], b[k]], c });
            t.push(Tri { v: [a[(k + 1) % 4], b[(k + 1) % 4], b[k]], c });
        }
    }
    let last = ring(rings[2].0, rings[2].1, rings[2].2, rings[2].3);
    for k in 0..4 {
        t.push(Tri { v: [tail, last[(k + 1) % 4], last[k]], c: if k < 2 { accent } else { belly } });
    }
    // bridge dome
    t.push(Tri { v: [v(0.0, 60.0, 17.0), v(-9.0, 36.0, 19.0), v(9.0, 36.0, 19.0)], c: glass });
    t.push(Tri { v: [v(9.0, 36.0, 19.0), v(-9.0, 36.0, 19.0), v(0.0, 22.0, 22.0)], c: glass });
    for s in [-1.0, 1.0] {
        // swept wings with a red leading edge stripe, and a winglet
        t.push(Tri { v: [v(22.0 * s, 45.0, 0.0), v(98.0 * s, -72.0, -2.0), v(22.0 * s, -78.0, 0.0)], c: wing });
        t.push(Tri { v: [v(22.0 * s, 45.0, 0.5), v(60.0 * s, -8.0, 0.5), v(30.0 * s, -8.0, 0.5)], c: accent });
        t.push(Tri { v: [v(98.0 * s, -72.0, -2.0), v(102.0 * s, -84.0, 14.0), v(92.0 * s, -80.0, -2.0)], c: accent });
        // tail fins
        t.push(Tri { v: [v(15.0 * s, -55.0, 12.0), v(15.0 * s, -104.0, 42.0), v(15.0 * s, -104.0, 11.0)], c: hull });
        // engine glow
        for e in [20.0, 42.0] {
            t.push(Tri { v: [v((e - 5.0) * s, -80.0, -3.0), v((e + 5.0) * s, -80.0, -3.0), v(e * s, -92.0, -3.0)], c: glow });
        }
    }
    // eight turrets: small raised blocks on the hull
    for (x, y, z) in [(-24.0, 70.0, 9.0), (24.0, 70.0, 9.0), (-30.0, 10.0, 10.0), (30.0, 10.0, 10.0), (-26.0, -50.0, 9.0), (26.0, -50.0, 9.0), (0.0, 100.0, 5.0), (0.0, -90.0, 12.0)] {
        t.push(Tri { v: [v(x - 4.0, y - 4.0, z), v(x + 4.0, y - 4.0, z), v(x, y + 5.0, z + 5.0)], c: accent });
        t.push(Tri { v: [v(x + 4.0, y - 4.0, z), v(x - 4.0, y - 4.0, z), v(x, y - 4.0, z - 4.0)], c: belly });
    }
    t
}

fn palette(kind: Option<Kind>) -> (Rgb, Rgb, Rgb) {
    match kind {
        None => (Rgb(120, 140, 170), Rgb(96, 112, 140), Rgb(230, 190, 60)),
        Some(Kind::Bandit) => (Rgb(170, 70, 60), Rgb(130, 52, 48), Rgb(60, 60, 66)),
        Some(Kind::Ace) => (Rgb(40, 40, 52), Rgb(66, 40, 110), Rgb(230, 60, 150)),
        Some(Kind::SkyShip) => (Rgb(86, 92, 108), Rgb(64, 70, 92), Rgb(200, 52, 52)),
    }
}

/// Samples (pixels of the big frame) one supersampling band may hold: about 7 MB with its depth buffer.
const AA_BAND_PIXELS: usize = 1 << 20;

/// Output rows in one supersampling band at factor `k` for a frame `w` wide.
pub(super) fn aa_band_rows(w: usize, k: usize) -> usize {
    (AA_BAND_PIXELS / (w.max(1) * k * k)).max(1)
}

/// Which rows of a 1x frame touch a visible edge (a neighbour that differs by more than the adaptive
/// anti-aliasing threshold); the rows of flat sky or sea have none and keep their single sample.
fn edge_rows(fb: &Framebuffer) -> Vec<bool> {
    let (w, h) = (fb.width(), fb.height());
    let diff = |a: Rgb, b: Rgb| (a.0 as i32 - b.0 as i32).abs() + (a.1 as i32 - b.1 as i32).abs() + (a.2 as i32 - b.2 as i32).abs() > crate::adaptive::THRESHOLD;
    let mut rows = vec![false; h];
    for y in 0..h {
        for x in 0..w {
            let c = fb.get(x, y);
            if x + 1 < w && diff(c, fb.get(x + 1, y)) {
                rows[y] = true;
            }
            if y + 1 < h && diff(c, fb.get(x, y + 1)) {
                rows[y] = true;
                rows[y + 1] = true;
            }
        }
    }
    rows
}

fn fog(dist: f64) -> f64 {
    ((dist - 200.0) / (FAR - 200.0)).clamp(0.0, 1.0).powf(1.3)
}


/// How the terrain is turned into triangles. Pictures are alike; the triangle count is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TerrainMesh {
    /// Two lit triangles per cell (the original look, most detail).
    #[default]
    Triangles,
    /// "Single rectangle": one flat-coloured quad per cell.
    Quads,
    /// Greedy fill: neighbouring cells that lie on one surface and share a colour become a single
    /// rectangle (up to 8x8 cells), with a looser tolerance the further away they are.
    Greedy,
}

impl TerrainMesh {
    pub const ALL: [TerrainMesh; 3] = [TerrainMesh::Triangles, TerrainMesh::Quads, TerrainMesh::Greedy];

    pub fn name(self) -> &'static str {
        match self {
            TerrainMesh::Triangles => "triangles",
            TerrainMesh::Quads => "quads",
            TerrainMesh::Greedy => "greedy",
        }
    }

    pub fn parse(s: &str) -> Option<TerrainMesh> {
        match s.trim().to_ascii_lowercase().as_str() {
            "triangles" | "tris" | "tri" | "default" => Some(TerrainMesh::Triangles),
            "quads" | "quad" | "rect" | "rectangle" | "single" | "single-rectangle" => Some(TerrainMesh::Quads),
            "greedy" | "greedy-fill" | "fill" => Some(TerrainMesh::Greedy),
            _ => None,
        }
    }
}

/// Height slack (metres) for merging cells next to the camera, and extra slack per metre of distance.
const GREEDY_TOL: f64 = 0.8;
const GREEDY_TOL_PER_M: f64 = 0.006;
/// Largest merged rectangle, in cells per side.
const GREEDY_MAX: usize = 8;
/// Largest per-channel colour difference between cells that may merge.
const GREEDY_COLOR: i32 = 7;

/// A merged block of terrain cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub i: usize,
    pub j: usize,
    pub w: usize,
    pub h: usize,
    pub col: Rgb,
}

/// A rectangle as two triangles (the split alternates with the cell so facets do not lean one way).
fn quad(cv: &mut Canvas, cam: &Cam, a: Vec3, b: Vec3, c: Vec3, d: Vec3, diag: bool, col: Rgb) {
    if diag {
        cv.tri(cam, a, b, d, col);
        cv.tri(cam, a, d, c, col);
    } else {
        cv.tri(cam, a, b, c, col);
        cv.tri(cam, b, d, c, col);
    }
}

/// Greedy rectangle merge over an `(n-1)x(n-1)` grid of cells (`n` height samples per side).
/// `cells[j*(n-1)+i]` is the cell's colour, or `None` if it is not drawn. A block grows right and
/// then down while every height sample inside stays within `tol` of the block's corner surface and
/// every cell colour stays within `GREEDY_COLOR` of the first. Single cells come out as 1x1 blocks.
pub(super) fn greedy_rects(n: usize, hs: &[f64], cells: &[Option<Rgb>], tol: &dyn Fn(usize, usize) -> f64, max: usize) -> Vec<Rect> {
    let m = n - 1;
    let mut seen = vec![false; m * m];
    let mut out = Vec::new();
    let close = |a: Rgb, b: Rgb| {
        (a.0 as i32 - b.0 as i32).abs() <= GREEDY_COLOR
            && (a.1 as i32 - b.1 as i32).abs() <= GREEDY_COLOR
            && (a.2 as i32 - b.2 as i32).abs() <= GREEDY_COLOR
    };
    // can the block (i, j, w, h) be one rectangle?
    let fits = |i: usize, j: usize, w: usize, h: usize, seen: &[bool]| -> bool {
        let first = match cells[j * m + i] {
            Some(c) => c,
            None => return false,
        };
        for cj in j..j + h {
            for ci in i..i + w {
                match cells[cj * m + ci] {
                    Some(c) if !seen[cj * m + ci] && close(first, c) => {}
                    _ => return false,
                }
            }
        }
        let z = |x: usize, y: usize| hs[y * n + x];
        let (z00, z10, z01, z11) = (z(i, j), z(i + w, j), z(i, j + h), z(i + w, j + h));
        let tl = tol(i, j);
        for b in 0..=h {
            for a in 0..=w {
                let (u, v) = (a as f64 / w as f64, b as f64 / h as f64);
                let e = z00 * (1.0 - u) * (1.0 - v) + z10 * u * (1.0 - v) + z01 * (1.0 - u) * v + z11 * u * v;
                if (z(i + a, j + b) - e).abs() > tl {
                    return false;
                }
            }
        }
        true
    };
    for j in 0..m {
        for i in 0..m {
            if seen[j * m + i] || cells[j * m + i].is_none() {
                continue;
            }
            let (mut w, mut h) = (1, 1);
            while w < max && i + w < m && fits(i, j, w + 1, 1, &seen) {
                w += 1;
            }
            while h < max && j + h < m && fits(i, j, w, h + 1, &seen) {
                h += 1;
            }
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            for cj in j..j + h {
                for ci in i..i + w {
                    seen[cj * m + ci] = true;
                    let c = cells[cj * m + ci].unwrap();
                    r += c.0 as u32;
                    g += c.1 as u32;
                    b += c.2 as u32;
                }
            }
            let k = (w * h) as u32;
            out.push(Rect { i, j, w, h, col: Rgb((r / k) as u8, (g / k) as u8, (b / k) as u8) });
        }
    }
    out
}

impl AirGame {
    pub fn camera(&self, w: i32, h: i32) -> Cam {
        Cam::new(self.cam_pos, self.cam_fwd, self.cam_up, self.world.fov, w, h)
    }

    pub fn render(&mut self, fb: &mut Framebuffer) {
        self.render_aa(fb, 1);
    }

    /// Render with `k`x`k` supersampling, then draw the HUD crisp on top at the real resolution. `k = 1` is
    /// plain rendering.
    ///
    /// The frame is drawn once at one sample per pixel. Supersampling then only costs what it needs to: the
    /// picture is redone at `k`x`k` samples in horizontal *bands*, each small enough to keep memory flat (about
    /// 8 MB however high `k` is: a whole 16x16 frame would be hundreds of megabytes), and bands with no visible
    /// edge in them (open sky, empty sea) are skipped when [`aa_adaptive`](Self::aa_adaptive) is on. Where a
    /// band is redone the result is exactly what drawing the whole frame at `k`x would give.
    pub fn render_aa(&mut self, fb: &mut Framebuffer, k: usize) {
        let (w, h) = (fb.width(), fb.height());
        self.render_scene(fb, k);
        let mut z = std::mem::take(&mut self.zbuf);
        z.clear();
        z.resize(w * h, 0.0);
        let cam = self.camera(w as i32, h as i32);
        {
            let mut cv = Canvas::new(fb, &mut z);
            self.draw_hud(&mut cv, &cam);
        }
        self.zbuf = z;
    }

    /// Like [`render_aa`](Self::render_aa) but without the HUD: the picture of the world alone.
    pub fn render_scene(&mut self, fb: &mut Framebuffer, k: usize) {
        self.draw_scene(fb);
        if k > 1 {
            self.supersample(fb, k.min(16));
        }
    }

    /// Redo the bands of `fb` (already drawn at 1x) that need it at `k`x`k` samples per pixel. Bands are
    /// independent, so they are shared out over [`aa_threads`](Self::aa_threads) threads (each with its own
    /// ~7 MB band buffer).
    fn supersample(&mut self, fb: &mut Framebuffer, k: usize) {
        let (w, h) = (fb.width(), fb.height());
        let need = if self.aa_adaptive { edge_rows(fb) } else { vec![true; h] };
        let bh = aa_band_rows(w, k);
        let bands: Vec<usize> = (0..h).step_by(bh).filter(|&y0| need[y0..(y0 + bh).min(h)].iter().any(|&b| b)).collect();
        if bands.is_empty() {
            return;
        }
        let threads = if self.aa_threads == 0 { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) } else { self.aa_threads }.clamp(1, bands.len());
        let whole = self.camera((w * k) as i32, (h * k) as i32);
        let mut big = self.aa_fb.take().filter(|b| b.width() == w * k && b.height() == bh * k).unwrap_or_else(|| Framebuffer::new(w * k, bh * k));
        let mut z = std::mem::take(&mut self.zbuf);
        let this: &AirGame = self;
        let draw = |mine: Vec<usize>, big: &mut Framebuffer, z: &mut Vec<f32>| -> Vec<(usize, Vec<Rgb>)> {
            mine.into_iter().map(|y0| (y0, this.draw_band(big, z, &whole, y0, (y0 + bh).min(h), k))).collect()
        };
        let mut done: Vec<(usize, Vec<Rgb>)> = vec![];
        if threads == 1 {
            done = draw(bands, &mut big, &mut z);
        } else {
            let mut lists: Vec<Vec<usize>> = vec![vec![]; threads];
            for (i, b) in bands.into_iter().enumerate() {
                lists[i % threads].push(b);
            }
            std::thread::scope(|sc| {
                let hs: Vec<_> = lists
                    .into_iter()
                    .map(|mine| {
                        let draw = &draw;
                        sc.spawn(move || draw(mine, &mut Framebuffer::new(w * k, bh * k), &mut vec![]))
                    })
                    .collect();
                for t in hs {
                    done.extend(t.join().expect("aa band thread"));
                }
            });
        }
        self.zbuf = z;
        self.aa_fb = Some(big);
        for (y0, px) in done {
            for (i, c) in px.into_iter().enumerate() {
                fb.set(i % w, y0 + i / w, c);
            }
        }
    }

    /// Draw output rows `y0..y1` at `k`x`k` samples into `big` and return them averaged down.
    fn draw_band(&self, big: &mut Framebuffer, z: &mut Vec<f32>, whole: &Cam, y0: usize, y1: usize, k: usize) -> Vec<Rgb> {
        let w = big.width() / k;
        // the same camera, looking at the rows y0.. of the big frame (rows past the bottom are drawn and dropped)
        let mut cam = *whole;
        cam.cy -= (y0 * k) as f64;
        z.clear();
        z.resize(big.width() * big.height(), 0.0);
        sky_and_sea(big, &cam, self.time);
        {
            let mut cv = Canvas::new(big, z);
            self.draw_land(&mut cv, &cam);
            self.draw_ground(&mut cv, &cam);
            self.draw_planes(&mut cv, &cam);
            self.draw_effects(&mut cv, &cam);
        }
        let n = (k * k) as u32;
        let mut out = Vec::with_capacity((y1 - y0) * w);
        for y in 0..y1 - y0 {
            for x in 0..w {
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for sy in 0..k {
                    for sx in 0..k {
                        let c = big.get(x * k + sx, y * k + sy);
                        r += c.0 as u32;
                        g += c.1 as u32;
                        b += c.2 as u32;
                    }
                }
                out.push(Rgb((r / n) as u8, (g / n) as u8, (b / n) as u8));
            }
        }
        out
    }

    /// The scene as triangles for the GPU: everything `draw_scene` draws except the sky and sea (which the GPU
    /// shades per pixel from [`SkyParams`]), recorded in world space with final colours.
    pub fn scene_geometry(&mut self, w: i32, h: i32) -> (Cam, SceneGeom) {
        let cam = self.camera(w, h);
        self.update_heights(&cam);
        let mut geom = SceneGeom::default();
        let mut fb = Framebuffer::new(1, 1);
        let mut z = [0.0f32];
        {
            let mut cv = Canvas::recording(&mut fb, &mut z, &mut geom);
            self.draw_land(&mut cv, &cam);
            self.draw_ground(&mut cv, &cam);
            self.draw_planes(&mut cv, &cam);
            self.draw_effects(&mut cv, &cam);
        }
        (cam, geom)
    }

    /// The HUD alone as straight-alpha RGBA8 (`w` x `h`), for drawing over a GPU-rendered scene. It is drawn twice,
    /// over black and over white, and the transparency (translucent panels included) is recovered from the pair.
    pub fn hud_rgba(&mut self, w: usize, h: usize) -> Vec<u8> {
        let cam = self.camera(w as i32, h as i32);
        let mut layers = [Framebuffer::new(w, h), Framebuffer::new(w, h)];
        layers[1].fill(Rgb(255, 255, 255));
        let mut z = vec![0.0f32; w * h];
        for fb in layers.iter_mut() {
            let mut cv = Canvas::new(fb, &mut z);
            self.draw_hud(&mut cv, &cam);
        }
        let mut out = Vec::with_capacity(w * h * 4);
        for (b, wh) in layers[0].pixels().iter().zip(layers[1].pixels()) {
            // over black the pixel is a*c, over white it is a*c + (1-a)*255
            let d = (wh.0 as i32 - b.0 as i32 + wh.1 as i32 - b.1 as i32 + wh.2 as i32 - b.2 as i32) as f32 / (3.0 * 255.0);
            let a = (1.0 - d).clamp(0.0, 1.0);
            if a < 0.004 {
                out.extend([0, 0, 0, 0]);
            } else {
                let un = |v: u8| ((v as f32 / a).round()).clamp(0.0, 255.0) as u8;
                out.extend([un(b.0), un(b.1), un(b.2), (a * 255.0).round() as u8]);
            }
        }
        out
    }

    /// The sky and sea the GPU shades per pixel (the same maths as the CPU's `sky_and_sea`).
    pub fn sky_params(&self) -> SkyParams {
        let c = |c: Rgb| [c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0];
        let s = sun();
        SkyParams { haze: c(HAZE), sky_top: c(SKY_TOP), sea_deep: c(SEA_DEEP), sea_light: c(SEA_LIGHT), far: FAR as f32, sun: [s.x as f32, s.y as f32, s.z as f32], time: self.time as f32 }
    }

    /// Sky, sea, land, aircraft and effects (everything but the HUD) into `fb`.
    fn draw_scene(&mut self, fb: &mut Framebuffer) {
        let (w, h) = (fb.width() as i32, fb.height() as i32);
        let mut z = std::mem::take(&mut self.zbuf);
        z.clear();
        z.resize((w * h) as usize, 0.0);
        let cam = self.camera(w, h);
        self.update_heights(&cam);
        sky_and_sea(fb, &cam, self.time);
        {
            let mut cv = Canvas::new(fb, &mut z);
            self.draw_land(&mut cv, &cam);
            self.draw_ground(&mut cv, &cam);
            self.draw_planes(&mut cv, &cam);
            self.draw_effects(&mut cv, &cam);
        }
        self.zbuf = z;
    }

    /// Heights of the grid around the camera. Grid cells keep their absolute coordinates, so when
    /// the camera crosses a cell only the newly exposed rows/columns are sampled.
    fn update_heights(&mut self, cam: &Cam) {
        let (bx, by) = ((cam.pos.x / CELL).floor() as i32, (cam.pos.y / CELL).floor() as i32);
        let n = (2 * RADIUS + 1) as usize;
        let (ox, oy) = (bx - RADIUS, by - RADIUS);
        let (px, py, old) = std::mem::take(&mut self.hcache);
        let mut hs = vec![f64::NAN; n * n];
        if px != i32::MAX && old.len() == n * n {
            let (dx, dy) = (ox - px, oy - py);
            for j in 0..n as i32 {
                for i in 0..n as i32 {
                    let (si, sj) = (i + dx, j + dy);
                    if (0..n as i32).contains(&si) && (0..n as i32).contains(&sj) {
                        hs[(j * n as i32 + i) as usize] = old[(sj * n as i32 + si) as usize];
                    }
                }
            }
        }
        for j in 0..n {
            for i in 0..n {
                if hs[j * n + i].is_nan() {
                    hs[j * n + i] = self.terrain.height((ox + i as i32) as f64 * CELL, (oy + j as i32) as f64 * CELL);
                }
            }
        }
        self.hcache = (ox, oy, hs);
    }

    fn draw_land(&self, cv: &mut Canvas, cam: &Cam) {
        let t = &self.terrain;
        let (bx, by) = ((cam.pos.x / CELL).floor() as i32, (cam.pos.y / CELL).floor() as i32);
        let n = (2 * RADIUS + 1) as usize;
        let m = n - 1;
        let hs = &self.hcache.2;
        let l = sun();
        let mode = self.mesh;
        // Per cell: the colour of one flat quad (Quads, Greedy) or None when the cell is not drawn.
        let mut flat: Vec<Option<Rgb>> = Vec::new();
        if mode == TerrainMesh::Greedy {
            flat = vec![None; m * m];
        }
        for j in 0..m {
            for i in 0..m {
                let h = [hs[j * n + i], hs[j * n + i + 1], hs[(j + 1) * n + i], hs[(j + 1) * n + i + 1]];
                if h.iter().all(|v| *v <= 0.0) {
                    continue;
                }
                let (gx, gy) = (bx + i as i32 - RADIUS, by + j as i32 - RADIUS);
                let (x0, y0) = (gx as f64 * CELL, gy as f64 * CELL);
                let c = Vec3::new(x0 + CELL * 0.5, y0 + CELL * 0.5, 0.0);
                let rel = c - cam.pos;
                let d = rel.len();
                if d > FAR + CELL * 2.0 || (rel.dot(cam.fwd) < -CELL * 2.0) {
                    continue;
                }
                let p = |ix: usize, iy: usize| {
                    Vec3::new(x0 + ix as f64 * CELL, y0 + iy as f64 * CELL, hs[(j + iy) * n + i + ix])
                };
                let (a, b, cc, dd) = (p(0, 0), p(1, 0), p(0, 1), p(1, 1));
                let f = fog(d);
                // alternate the diagonal so facets do not all lean one way
                let diag = (gx + gy) & 1 == 0;
                if mode != TerrainMesh::Triangles {
                    // one colour for the whole cell: the plane through its corners, lit once
                    let nrm = (dd - a).cross(cc - b).norm();
                    let nrm = if nrm.z < 0.0 { -nrm } else { nrm };
                    let lit = 0.5 + 0.5 * nrm.dot(l).max(0.0);
                    let avg = (a.z + b.z + cc.z + dd.z) / 4.0;
                    let base = Terrain::color(avg, t.jitter(gx, gy, 0));
                    let col = mix(base.scale(lit as f32), HAZE, f);
                    if mode == TerrainMesh::Greedy {
                        flat[j * m + i] = Some(col);
                    } else {
                        quad(cv, cam, a, b, cc, dd, diag, col);
                    }
                    continue;
                }
                let tris = if diag { [(a, b, dd), (a, dd, cc)] } else { [(a, b, cc), (b, dd, cc)] };
                for (k, (p0, p1, p2)) in tris.iter().enumerate() {
                    let nrm = (*p1 - *p0).cross(*p2 - *p0).norm();
                    let nrm = if nrm.z < 0.0 { -nrm } else { nrm };
                    let lit = 0.5 + 0.5 * nrm.dot(l).max(0.0);
                    let avg = (p0.z + p1.z + p2.z) / 3.0;
                    let base = Terrain::color(avg, t.jitter(gx, gy, k as u32));
                    cv.tri(cam, *p0, *p1, *p2, mix(base.scale(lit as f32), HAZE, f));
                }
            }
        }
        if mode != TerrainMesh::Greedy {
            return;
        }
        let (ox, oy) = (bx - RADIUS, by - RADIUS);
        let tol = |i: usize, j: usize| {
            let (cx, cy) = ((ox + i as i32) as f64 * CELL, (oy + j as i32) as f64 * CELL);
            let d = ((cx - cam.pos.x).powi(2) + (cy - cam.pos.y).powi(2)).sqrt();
            GREEDY_TOL + d * GREEDY_TOL_PER_M
        };
        for r in greedy_rects(n, hs, &flat, &tol, GREEDY_MAX) {
            let (x0, y0) = ((ox + r.i as i32) as f64 * CELL, (oy + r.j as i32) as f64 * CELL);
            let p = |ix: usize, iy: usize| {
                Vec3::new(x0 + (ix * r.w) as f64 * CELL, y0 + (iy * r.h) as f64 * CELL, hs[(r.j + iy * r.h) * n + r.i + ix * r.w])
            };
            quad(cv, cam, p(0, 0), p(1, 0), p(0, 1), p(1, 1), (ox + r.i as i32 + oy + r.j as i32) & 1 == 0, r.col);
        }
    }

    pub(super) fn draw_mesh(&self, cv: &mut Canvas, cam: &Cam, mesh: &[Tri], pos: Vec3, att: &super::vec3::Attitude, scale: f64) {
        let (r, f, u) = (att.right(), att.fwd, att.up);
        let tf = |q: Vec3| pos + r * (q.x * scale) + f * (q.y * scale) + u * (q.z * scale);
        let fg = fog((pos - cam.pos).len());
        let l = sun();
        for t in mesh {
            let (a, b, c) = (tf(t.v[0]), tf(t.v[1]), tf(t.v[2]));
            let n = (b - a).cross(c - a).norm();
            let lit = 0.45 + 0.55 * n.dot(l).abs();
            cv.tri(cam, a, b, c, mix(t.c.scale(lit as f32), HAZE, fg));
        }
    }

    fn draw_planes(&self, cv: &mut Canvas, cam: &Cam) {
        if !self.cockpit && !self.is_dead() {
            let (b, w, a) = palette(None);
            self.draw_mesh(cv, cam, &plane_mesh(b, w, a), self.player.pos, &self.player.att, 1.0);
        }
        for w in &self.wingmen {
            if w.role == super::game::WingRole::Hunter {
                self.draw_mesh(cv, cam, &plane_mesh(Rgb(30, 30, 40), Rgb(200, 170, 50), Rgb(255, 210, 60)), w.pos, &w.att, 1.2);
            } else if w.role == super::game::WingRole::Bomber {
                // a fat, slow heavy: the stock airframe scaled up
                self.draw_mesh(cv, cam, &plane_mesh(Rgb(150, 150, 160), Rgb(118, 120, 132), Rgb(255, 120, 40)), w.pos, &w.att, 2.4);
            } else if w.role == super::game::WingRole::Guard {
                self.draw_mesh(cv, cam, &plane_mesh(Rgb(70, 110, 200), Rgb(50, 80, 160), Rgb(235, 240, 255)), w.pos, &w.att, 1.0);
            } else if w.role == super::game::WingRole::Cas {
                self.draw_mesh(cv, cam, &plane_mesh(Rgb(104, 118, 74), Rgb(84, 98, 60), Rgb(255, 176, 40)), w.pos, &w.att, 1.2);
            } else {
                self.draw_mesh(cv, cam, &plane_mesh(Rgb(60, 170, 190), Rgb(40, 120, 150), Rgb(245, 245, 250)), w.pos, &w.att, 1.0);
            }
        }
        for e in &self.enemies {
            if e.kind == Kind::SkyShip {
                self.draw_mesh(cv, cam, &sky_ship_mesh(), e.pos, &e.att, 1.0);
                continue;
            }
            let (b, w, a) = palette(Some(e.kind));
            let s = if e.kind == Kind::Ace { 1.2 } else { 1.0 };
            self.draw_mesh(cv, cam, &plane_mesh(b, w, a), e.pos, &e.att, s);
        }
    }

    fn draw_effects(&self, cv: &mut Canvas, cam: &Cam) {
        if let Some((a, b, left)) = self.beam {
            // the railgun shot: a white-hot line with a blue halo, fading out
            let fade = (left / 0.8).clamp(0.0, 1.0);
            let len = (b - a).len();
            let n = ((len / 5.0) as usize).clamp(8, 400);
            for k in 0..=n {
                let p = a.lerp(b, k as f64 / n as f64);
                cv.disc(cam, p, 3.2, Rgb(90, 150, 255), 0.5 * fade);
                cv.disc(cam, p, 1.4, Rgb(240, 250, 255), 0.95 * fade);
            }
        }
        for b in &self.bullets {
            let col = if b.friendly { Rgb(255, 238, 120) } else { Rgb(255, 110, 90) };
            for k in 0..3 {
                cv.disc(cam, b.pos - b.vel * (0.006 * k as f64), 0.55, col, 1.0 - k as f64 * 0.25);
            }
        }
        for m in &self.missiles {
            cv.disc(cam, m.pos, 0.9, Rgb(255, 255, 255), 1.0);
            cv.disc(cam, m.pos - m.fwd * 1.6, 1.2, Rgb(255, 170, 60), 0.9);
        }
        for f in &self.fx {
            let t = f.age / f.life;
            match f.kind {
                FxKind::Boom => {
                    let r = f.size * (0.35 + 0.9 * t.sqrt());
                    cv.disc(cam, f.pos, r, Rgb(255, 90, 30), 0.85 * (1.0 - t));
                    cv.disc(cam, f.pos, r * 0.6, Rgb(255, 210, 90), 0.9 * (1.0 - t));
                    cv.disc(cam, f.pos, r * 0.25, Rgb(255, 255, 230), 1.0 - t);
                }
                FxKind::Spark => cv.disc(cam, f.pos, f.size * (1.0 - t * 0.6), Rgb(255, 215, 110), 1.0 - t),
                FxKind::Smoke => cv.disc(cam, f.pos, f.size * (0.6 + t), Rgb(86, 86, 92), 0.55 * (1.0 - t)),
            }
        }
    }
}

fn sky_and_sea(fb: &mut Framebuffer, cam: &Cam, time: f64) {
    let (w, h) = (fb.width(), fb.height());
    let s = sun();
    let inv_f = 1.0 / cam.f;
    // gradients by lookup: no powf per pixel
    let sky: Vec<Rgb> = (0..256).map(|i| mix(HAZE, SKY_TOP, ((i as f64 / 255.0) * 2.6).min(1.0).powf(0.8))).collect();
    let seafog: Vec<f64> = (0..256).map(|i| (i as f64 / 255.0).powf(0.7)).collect();
    for y in 0..h {
        let ny = (cam.cy - (y as f64 + 0.5)) * inv_f;
        let row = cam.fwd + cam.up * ny;
        for x in 0..w {
            let nx = (x as f64 + 0.5 - cam.cx) * inv_f;
            let ray = row + cam.right * nx;
            let len = ray.len();
            let col = if ray.z >= 0.0 {
                let dz = ray.z / len;
                let mut c = sky[(dz * 255.0).min(255.0) as usize];
                let g = ray.dot(s) / len;
                if g > 0.9 {
                    c = mix(c, Rgb(255, 250, 220), ((g - 0.9) * 10.0).powi(2).min(1.0));
                }
                c
            } else {
                let tt = cam.pos.z.max(0.0) / -ray.z;
                let dist = tt * len;
                if dist >= FAR {
                    HAZE
                } else {
                    let hx = cam.pos.x + ray.x * tt;
                    let hy = cam.pos.y + ray.y * tt;
                    // ripples only where they can be seen
                    let wv = if dist < 500.0 {
                        ((hx * 0.06 + time * 0.8).sin() + (hy * 0.09 - time * 0.6).sin() + (hx * 0.021 + hy * 0.017).sin()) * 0.33
                    } else {
                        0.0
                    };
                    let base = mix(SEA_DEEP, SEA_LIGHT, 0.5 + wv * 0.5);
                    mix(base, HAZE, seafog[((dist / FAR) * 255.0) as usize])
                }
            };
            fb.set(x, y, col);
        }
    }
}

#[cfg(test)]
mod aa_tests {
    use super::*;
    use crate::air::{AirInput, AirWorld};

    fn busy_game() -> AirGame {
        let mut g = AirGame::new(AirWorld::new("t").wave(1, 6).wave(2, 6));
        for _ in 0..200 {
            g.step(1.0 / 60.0, &AirInput { fire: true, ..AirInput::default() });
        }
        g
    }

    /// The whole frame drawn at `k`x in one piece and averaged down: what banding must reproduce.
    fn whole_frame_reference(g: &mut AirGame, w: usize, h: usize, k: usize) -> Framebuffer {
        let mut big = Framebuffer::new(w * k, h * k);
        g.draw_scene(&mut big);
        let mut out = Framebuffer::new(w, h);
        let n = (k * k) as u32;
        for y in 0..h {
            for x in 0..w {
                let (mut r, mut gg, mut b) = (0u32, 0u32, 0u32);
                for sy in 0..k {
                    for sx in 0..k {
                        let c = big.get(x * k + sx, y * k + sy);
                        r += c.0 as u32;
                        gg += c.1 as u32;
                        b += c.2 as u32;
                    }
                }
                out.set(x, y, Rgb((r / n) as u8, (gg / n) as u8, (b / n) as u8));
            }
        }
        out
    }

    #[test]
    fn banded_supersampling_is_the_same_picture_as_one_big_frame() {
        let (w, h) = (160, 90);
        for k in [2usize, 11, 16] {
            let mut g = busy_game();
            assert!(aa_band_rows(w, k) < h || k < 11, "k={k} must really use several bands to test banding");
            let want = whole_frame_reference(&mut g, w, h, k);
            g.aa_adaptive = false;
            let mut got = Framebuffer::new(w, h);
            g.draw_scene(&mut got);
            g.supersample(&mut got, k);
            // a band's camera is offset by whole sample rows, so a sample on an exact triangle edge can round the
            // other way: allow a sprinkling of one-sample differences, nothing more
            let mut off = 0;
            for y in 0..h {
                for x in 0..w {
                    let (a, b) = (got.get(x, y), want.get(x, y));
                    let d = (a.0 as i32 - b.0 as i32).abs() + (a.1 as i32 - b.1 as i32).abs() + (a.2 as i32 - b.2 as i32).abs();
                    if d > 0 {
                        off += 1;
                        assert!(d <= 3 * 255 / (k * k).min(255) as i32 + 3, "k={k} pixel ({x},{y}) differs by {d}");
                    }
                }
            }
            assert!(off * 200 < w * h, "k={k}: {off} of {} pixels differ", w * h);
        }
    }

    #[test]
    fn edge_adaptive_bands_only_skip_flat_rows() {
        let (w, h, k) = (160, 90, 16);
        let mut g = busy_game();
        let want = whole_frame_reference(&mut g, w, h, k);
        g.aa_adaptive = true;
        let mut got = Framebuffer::new(w, h);
        g.draw_scene(&mut got);
        let flat = edge_rows(&got);
        g.supersample(&mut got, k);
        assert!(flat.iter().any(|&e| !e), "the sky has rows without edges to skip");
        for y in 0..h {
            for x in 0..w {
                let (a, b) = (got.get(x, y), want.get(x, y));
                let d = (a.0 as i32 - b.0 as i32).abs() + (a.1 as i32 - b.1 as i32).abs() + (a.2 as i32 - b.2 as i32).abs();
                if flat[y] {
                    assert!(d <= crate::adaptive::THRESHOLD, "skipped row {y} differs by {d}");
                } else if d > 0 {
                    assert!(d <= 3 * 255 / (k * k) as i32 + 3, "refined row {y} differs by {d}");
                }
            }
        }
    }

    #[test]
    fn threaded_bands_give_exactly_the_single_threaded_picture() {
        let (w, h, k) = (160, 90, 8);
        let mut g = busy_game();
        let mut one = Framebuffer::new(w, h);
        g.aa_threads = 1;
        g.render_aa(&mut one, k);
        let mut many = Framebuffer::new(w, h);
        g.aa_threads = 4;
        g.render_aa(&mut many, k);
        for y in 0..h {
            for x in 0..w {
                assert_eq!(one.get(x, y), many.get(x, y), "({x},{y})");
            }
        }
    }

    #[test]
    fn supersampling_memory_does_not_grow_with_the_factor() {
        // one band is about 1M samples at any factor, so the big frame stays small
        for k in 2..=16 {
            let rows = aa_band_rows(1280, k);
            assert!(1280 * k * k * rows <= (1 << 20) + 1280 * k * k, "k={k}");
        }
        let mut g = busy_game();
        let mut fb = Framebuffer::new(320, 180);
        g.render_aa(&mut fb, 16);
        let big = g.aa_fb.as_ref().unwrap();
        assert!(big.width() * big.height() <= (1 << 20) + 320 * 256, "{}x{}", big.width(), big.height());
    }
}

#[cfg(test)]
mod mesh_tests {
    use super::*;
    use crate::air::AirWorld;

    fn geom(mode: TerrainMesh) -> (usize, Framebuffer) {
        let mut g = AirGame::new(AirWorld::new("t").wave(1, 6));
        for _ in 0..60 {
            g.step(1.0 / 60.0, &Default::default());
        }
        g.mesh = mode;
        let (_, sg) = g.scene_geometry(320, 200);
        let mut fb = Framebuffer::new(320, 200);
        g.render_scene(&mut fb, 1);
        (sg.opaque.len() / 3, fb)
    }

    fn mean_err(a: &Framebuffer, b: &Framebuffer) -> f64 {
        let mut sum = 0u64;
        for y in 0..200 {
            for x in 0..320 {
                let (p, q) = (a.get(x, y), b.get(x, y));
                sum += (p.0 as i32 - q.0 as i32).unsigned_abs() as u64
                    + (p.1 as i32 - q.1 as i32).unsigned_abs() as u64
                    + (p.2 as i32 - q.2 as i32).unsigned_abs() as u64;
            }
        }
        sum as f64 / (320.0 * 200.0 * 3.0)
    }

    #[test]
    fn modes_parse_and_name() {
        for m in TerrainMesh::ALL {
            assert_eq!(TerrainMesh::parse(m.name()), Some(m));
        }
        assert_eq!(TerrainMesh::parse("Single-Rectangle"), Some(TerrainMesh::Quads));
        assert_eq!(TerrainMesh::parse("greedy-fill"), Some(TerrainMesh::Greedy));
        assert_eq!(TerrainMesh::parse("nope"), None);
    }

    #[test]
    fn greedy_uses_fewer_triangles_and_looks_alike() {
        let (t_tris, t_fb) = geom(TerrainMesh::Triangles);
        let (q_tris, q_fb) = geom(TerrainMesh::Quads);
        let (g_tris, g_fb) = geom(TerrainMesh::Greedy);
        eprintln!("triangles {t_tris}, quads {q_tris}, greedy {g_tris}");
        assert!(g_tris < t_tris, "greedy {g_tris} !< {t_tris}");
        assert!(q_tris <= t_tris);
        assert!(mean_err(&t_fb, &q_fb) < 6.0, "quads differ {}", mean_err(&t_fb, &q_fb));
        assert!(mean_err(&t_fb, &g_fb) < 10.0, "greedy differs {}", mean_err(&t_fb, &g_fb));
    }

    #[test]
    fn greedy_merges_a_flat_grid_into_max_blocks() {
        let n = 17;
        let hs = vec![5.0; n * n];
        let cells = vec![Some(Rgb(100, 120, 80)); (n - 1) * (n - 1)];
        let r = greedy_rects(n, &hs, &cells, &|_, _| 0.1, 8);
        assert_eq!(r.len(), 4);
        assert!(r.iter().all(|r| r.w == 8 && r.h == 8));
    }

    #[test]
    fn greedy_splits_on_height_colour_and_holes() {
        let n = 9;
        let mut hs = vec![5.0; n * n];
        hs[4 * n + 4] = 30.0; // a spike in the middle breaks the surface
        let cells = vec![Some(Rgb(100, 120, 80)); (n - 1) * (n - 1)];
        let r = greedy_rects(n, &hs, &cells, &|_, _| 0.5, 8);
        assert!(r.len() > 1);
        let covered: usize = r.iter().map(|r| r.w * r.h).sum();
        assert_eq!(covered, 64, "every cell is covered exactly once");

        let mut cells = vec![Some(Rgb(100, 120, 80)); 64];
        cells[10] = Some(Rgb(200, 20, 20));
        cells[20] = None;
        let r = greedy_rects(n, &vec![5.0; n * n], &cells, &|_, _| 0.5, 8);
        assert_eq!(r.iter().map(|r| r.w * r.h).sum::<usize>(), 63);
        assert!(r.iter().any(|r| r.w * r.h == 1 && r.col == Rgb(200, 20, 20)));
    }
}
