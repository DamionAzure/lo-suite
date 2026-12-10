//! Quality and performance settings: anti-aliasing, fog, level of detail, culling and the
//! frame-time governor that keeps the game at 60 or 144 fps.
//!
//! ```
//! use cstlo::prelude::*;
//! let world = World::new("Demo")
//!     .quality(Quality::new().aa(Aa::X4).lod(true))     // 4 samples per pixel + mipmapped textures
//!     .lighting(Lighting::new().fog(Fog::exp2(Rgb(120, 130, 150), 0.07)))
//!     .target_fps(144);                                  // adaptive: drops AA / resolution if frames run long
//! ```

use crate::color::Rgb;
use crate::world::Lighting;

// ------------------------------------------------------------------------------------- fog

/// How fog thickens with distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FogMode {
    /// None before `start`, solid fog from `end`.
    Linear { start: f64, end: f64 },
    /// `1 - e^(-density * d)`.
    Exp { density: f64 },
    /// `1 - e^(-(density * d)^2)`: clear nearby, then closes in quickly (the classic look).
    Exp2 { density: f64 },
}

/// Distance fog: surfaces blend toward `color` the further away they are. Geometry that is
/// completely lost in fog is not drawn at all, so fog is also an optimisation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    pub color: Rgb,
    pub mode: FogMode,
}

/// Fog amount at which geometry is considered fully fogged (and skipped).
const OPAQUE: f64 = 0.995;

impl Fog {
    pub fn linear(color: Rgb, start: f64, end: f64) -> Fog {
        let start = start.max(0.0);
        Fog { color, mode: FogMode::Linear { start, end: end.max(start + 0.01) } }
    }

    pub fn exp(color: Rgb, density: f64) -> Fog {
        Fog { color, mode: FogMode::Exp { density: density.max(1e-4) } }
    }

    pub fn exp2(color: Rgb, density: f64) -> Fog {
        Fog { color, mode: FogMode::Exp2 { density: density.max(1e-4) } }
    }

    /// 0 = no fog, 1 = solid fog.
    pub fn amount(&self, d: f64) -> f32 {
        let a = match self.mode {
            FogMode::Linear { start, end } => (d - start) / (end - start),
            FogMode::Exp { density } => 1.0 - (-density * d).exp(),
            FogMode::Exp2 { density } => 1.0 - (-(density * d) * (density * d)).exp(),
        };
        a.clamp(0.0, 1.0) as f32
    }

    /// The distance past which nothing can be seen through the fog.
    pub fn opaque_distance(&self) -> f64 {
        let k = -(1.0 - OPAQUE).ln();
        match self.mode {
            FogMode::Linear { end, .. } => end,
            FogMode::Exp { density } => k / density,
            FogMode::Exp2 { density } => k.sqrt() / density,
        }
    }
}

// ------------------------------------------------------------------------------ light table

/// Resolution of the light table: entries per world unit.
const LUT_RES: f64 = 32.0;

/// [`Lighting`] (distance shading) plus fog, precomputed into a table so a pixel costs one
/// lookup instead of a division and an `exp`.
#[derive(Clone, Debug)]
pub struct LightTable {
    shade: Vec<f32>,
    fog: Vec<f32>,
    fog_color: Option<Rgb>,
    far: f64,
}

impl LightTable {
    /// `max_distance` is the furthest anything in the level can be from the camera.
    pub fn new(lighting: &Lighting, max_distance: f64) -> LightTable {
        let far = lighting.fog.map_or(f64::INFINITY, |f| f.opaque_distance());
        let n = (max_distance.min(far + 1.0).max(4.0) * LUT_RES) as usize + 2;
        let mut shade = Vec::with_capacity(n);
        let mut fog = Vec::with_capacity(n);
        for i in 0..n {
            let d = i as f64 / LUT_RES;
            shade.push(lighting.shade(d));
            fog.push(lighting.fog.map_or(0.0, |f| f.amount(d)));
        }
        LightTable { shade, fog, fog_color: lighting.fog.map(|f| f.color), far }
    }

    /// The distance past which geometry is skipped (infinite without fog).
    pub fn far(&self) -> f64 {
        self.far
    }

    /// What the sky/void looks like: the fog colour, or black.
    pub fn background(&self) -> Rgb {
        self.fog_color.unwrap_or(Rgb::BLACK)
    }

    /// Shade `c` for a surface at distance `d`; `k` is the face's directional brightness.
    #[inline]
    pub fn apply(&self, c: Rgb, d: f64, k: f32) -> Rgb {
        let i = ((d * LUT_RES) as usize).min(self.shade.len() - 1);
        // Fixed-point brightness (256 = 1.0): three integer multiplies instead of float round-trips.
        let f = (self.shade[i] * k * 256.0) as u32;
        let lit = Rgb(((c.0 as u32 * f) >> 8) as u8, ((c.1 as u32 * f) >> 8) as u8, ((c.2 as u32 * f) >> 8) as u8);
        match self.fog_color {
            Some(fc) => {
                let f = self.fog[i];
                if f <= 0.0 { lit } else { lit.lerp(fc, f) }
            }
            None => lit,
        }
    }
}

// ----------------------------------------------------------------------------- quality

/// Anti-aliasing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Aa {
    /// One sample per pixel.
    #[default]
    Off,
    /// 2x2 supersampling: every pixel is drawn four times at sub-pixel offsets and averaged.
    /// Smooth edges and no texture shimmer, at four times the fill cost.
    X4,
    /// 4x4 supersampling: 16 samples per pixel, at sixteen times the fill cost.
    X16,
    /// 8x8 supersampling: 64 samples per pixel. Very heavy; meant for screenshots and fast machines.
    X64,
    /// 16x16 supersampling: 256 samples per pixel. Screenshots and benchmarks only.
    X256,
}

impl Aa {
    /// Every level, lowest first.
    pub const ALL: [Aa; 5] = [Aa::Off, Aa::X4, Aa::X16, Aa::X64, Aa::X256];

    /// How many sub-samples per axis.
    pub fn factor(self) -> usize {
        match self {
            Aa::Off => 1,
            Aa::X4 => 2,
            Aa::X16 => 4,
            Aa::X64 => 8,
            Aa::X256 => 16,
        }
    }

    /// Samples per pixel (`factor()` squared).
    pub fn samples(self) -> usize {
        self.factor() * self.factor()
    }

    /// Parse a command-line / config word: `off`, `x4`, `x16`, `x64`, `x256`, or the grid size
    /// (`2x2`, `4x4`, `8x8`, `16x16`). Plain `4`/`16`/`64`/`256` mean samples per pixel.
    pub fn parse(s: &str) -> Option<Aa> {
        Some(match s.to_ascii_lowercase().as_str() {
            "off" | "none" | "1" | "1x1" => Aa::Off,
            "x4" | "4" | "4x" | "2x2" | "ssaa" => Aa::X4,
            "x16" | "16" | "16x" | "4x4" => Aa::X16,
            "x64" | "64" | "64x" | "8x8" => Aa::X64,
            "x256" | "256" | "256x" | "16x16" => Aa::X256,
            _ => return None,
        })
    }
}

/// What adaptive anti-aliasing treats as an edge worth extra samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AaEdges {
    /// Any visible contrast between neighbouring pixels, texture detail included. The result matches
    /// drawing every pixel at the full rate, but many scenes are mostly texture so little is saved.
    #[default]
    Contrast,
    /// Only polygon edges: where one surface ends and another begins (wall against floor, a corner, a
    /// sprite's outline, a pillar in front of a wall). Texture detail is left alone, so blocky pixel-art
    /// texels stay crisp, and far fewer tiles need the extra samples: the high levels become affordable.
    Geometry,
}

impl AaEdges {
    pub fn parse(s: &str) -> Option<AaEdges> {
        match s.to_ascii_lowercase().as_str() {
            "contrast" | "color" | "colour" => Some(AaEdges::Contrast),
            "geometry" | "geo" | "edges" | "polygon" => Some(AaEdges::Geometry),
            _ => None,
        }
    }
}

/// Everything that trades looks for speed. `Quality::new()` keeps the classic look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quality {
    pub aa: Aa,
    /// Mipmapped textures: far surfaces use smaller textures (less shimmer, fewer cache misses).
    pub lod: bool,
    /// Skip everything that cannot be seen: sprites in unseen rooms, quads facing away, quads outside
    /// the view. The picture is the same (the raycaster pixel for pixel; the triangle renderer can flip
    /// a few pixels on polygon seams where depths tie); turn it off only to compare.
    pub cull: bool,
    /// Nothing beyond this many tiles is drawn (fog's own end distance applies too).
    pub draw_distance: f64,
    /// Worker threads for rendering; `0` = one per CPU core (up to 8).
    pub threads: usize,
    /// Units further than this from the player that cannot see them think less often (`0` = off).
    pub sim_distance: f64,
    /// Draw the extra anti-aliasing samples only where there are edges (see [`crate::adaptive`]) instead of
    /// for every pixel. On by default: the picture is the same to within the edge threshold, at a small
    /// fraction of the cost and memory. Turn it off to compare against plain supersampling.
    pub adaptive_aa: bool,
    /// How different neighbouring pixels must be (sum of R, G and B differences) for adaptive anti-aliasing
    /// to redraw that area with more samples. Higher = fewer tiles redrawn (faster, slightly rougher).
    pub aa_threshold: i32,
    /// What counts as an edge for adaptive anti-aliasing: any contrast, or only polygon edges.
    pub aa_edges: AaEdges,
}

impl Quality {
    pub fn new() -> Quality {
        Quality { aa: Aa::Off, lod: true, cull: true, draw_distance: f64::INFINITY, threads: 0, sim_distance: 0.0, adaptive_aa: true, aa_threshold: crate::adaptive::THRESHOLD, aa_edges: AaEdges::Contrast }
    }

    /// Everything on: 4 samples per pixel, mipmaps, culling.
    pub fn high() -> Quality {
        Quality::new().aa(Aa::X4)
    }

    /// Redraw only edge tiles with the extra anti-aliasing samples (the default), or every pixel (`false`).
    pub fn adaptive_aa(mut self, on: bool) -> Self {
        self.adaptive_aa = on;
        self
    }

    /// The contrast an edge needs before adaptive anti-aliasing refines it (see [`aa_threshold`](Self::aa_threshold)).
    pub fn aa_threshold(mut self, t: i32) -> Self {
        self.aa_threshold = t.max(1);
        self
    }

    /// What adaptive anti-aliasing refines: [`AaEdges::Contrast`] (anything) or [`AaEdges::Geometry`] (polygon edges only).
    pub fn aa_edges(mut self, e: AaEdges) -> Self {
        self.aa_edges = e;
        self
    }

    pub fn aa(mut self, aa: Aa) -> Self {
        self.aa = aa;
        self
    }

    pub fn lod(mut self, on: bool) -> Self {
        self.lod = on;
        self
    }

    pub fn cull(mut self, on: bool) -> Self {
        self.cull = on;
        self
    }

    pub fn draw_distance(mut self, tiles: f64) -> Self {
        self.draw_distance = tiles.max(1.0);
        self
    }

    pub fn threads(mut self, n: usize) -> Self {
        self.threads = n;
        self
    }

    pub fn sim_distance(mut self, tiles: f64) -> Self {
        self.sim_distance = tiles.max(0.0);
        self
    }

    /// Worker threads to actually use.
    pub fn thread_count(&self) -> usize {
        if self.threads > 0 {
            self.threads.min(64)
        } else {
            std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
        }
    }
}

impl Default for Quality {
    fn default() -> Self {
        Quality::new()
    }
}

// ---------------------------------------------------------------------------- governor

/// One rung of the quality ladder the [`Governor`] climbs: how the 3D view is rendered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tier {
    pub aa: Aa,
    /// Fraction of the window's resolution the 3D view is drawn at (the HUD stays sharp).
    pub scale: f64,
}

/// Watches frame times and moves between quality tiers so the game keeps its target frame rate:
/// it steps *down* quickly when frames run long and back *up* slowly once there is clear headroom.
#[derive(Clone, Debug)]
pub struct Governor {
    target: f64,
    ladder: Vec<Tier>,
    tier: usize,
    avg_ms: f64,
    calm: u32,
    best: usize,
}

impl Governor {
    /// `target_fps` is the frame rate to hold; `best` is the highest anti-aliasing the player asked for.
    pub fn new(target_fps: u32, best: Aa) -> Governor {
        let mut ladder = Vec::new();
        // Every anti-aliasing level from the one asked for down to (but not including) off.
        for aa in Aa::ALL.iter().rev().filter(|a| **a != Aa::Off && a.factor() <= best.factor()) {
            ladder.push(Tier { aa: *aa, scale: 1.0 });
        }
        ladder.push(Tier { aa: Aa::Off, scale: 1.0 });
        ladder.push(Tier { aa: Aa::Off, scale: 0.75 });
        ladder.push(Tier { aa: Aa::Off, scale: 0.5 });
        Governor { target: target_fps.clamp(10, 360) as f64, ladder, tier: 0, avg_ms: 0.0, calm: 0, best: 0 }
    }

    pub fn target_fps(&self) -> u32 {
        self.target as u32
    }

    /// The tier to render the next frame at.
    pub fn tier(&self) -> Tier {
        self.ladder[self.tier]
    }

    /// Smoothed time the last frames took to render, in milliseconds.
    pub fn average_ms(&self) -> f64 {
        self.avg_ms
    }

    /// Report how long a frame's *render* took (seconds). Returns the tier to use next.
    pub fn record(&mut self, render_secs: f64) -> Tier {
        let ms = render_secs * 1000.0;
        self.avg_ms = if self.avg_ms == 0.0 { ms } else { self.avg_ms * 0.8 + ms * 0.2 };
        // Keep ~15% of the frame for input, game logic and putting the picture on screen.
        let budget = 1000.0 / self.target * 0.85;
        if self.avg_ms > budget && self.tier + 1 < self.ladder.len() {
            self.tier += 1;
            self.calm = 0;
            self.avg_ms = budget * 0.9; // give the new tier a fair look before judging it
        } else if self.tier > self.best {
            // Would the tier above fit? Cost grows roughly with the pixel count it renders.
            let up = self.ladder[self.tier - 1];
            let now = self.ladder[self.tier];
            let (a, b) = ((up.aa.factor() as f64).powi(2) * up.scale * up.scale, (now.aa.factor() as f64).powi(2) * now.scale * now.scale);
            if self.avg_ms * (a / b) < budget * 0.8 {
                self.calm += 1;
                if self.calm >= 90 {
                    self.tier -= 1;
                    self.calm = 0;
                    self.avg_ms *= a / b;
                }
            } else {
                self.calm = 0;
            }
        }
        self.tier()
    }
}

// ------------------------------------------------------------------------------- stats

/// What a rasterizer did last frame, for tuning and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderStats {
    pub tiles_visible: usize,
    pub quads_total: usize,
    pub quads_drawn: usize,
    pub sprites_total: usize,
    pub sprites_drawn: usize,
    /// Adaptive anti-aliasing: tiles redrawn with extra samples, and how many tiles the frame has.
    pub aa_tiles_refined: usize,
    pub aa_tiles_total: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_grows_with_distance_and_has_an_opaque_distance() {
        for fog in [Fog::linear(Rgb(1, 2, 3), 5.0, 20.0), Fog::exp(Rgb(1, 2, 3), 0.2), Fog::exp2(Rgb(1, 2, 3), 0.1)] {
            assert!(fog.amount(0.0) < 0.01);
            assert!(fog.amount(3.0) <= fog.amount(10.0));
            assert!(fog.amount(fog.opaque_distance()) >= 0.99, "{:?}", fog);
        }
        assert_eq!(Fog::linear(Rgb(0, 0, 0), 5.0, 20.0).amount(4.0), 0.0);
    }

    #[test]
    fn the_light_table_matches_the_formula_and_blends_to_fog() {
        let fog = Fog::linear(Rgb(100, 100, 100), 2.0, 10.0);
        let l = Lighting::new().fog(fog);
        let t = LightTable::new(&l, 40.0);
        let c = Rgb(200, 50, 20);
        assert_eq!(t.apply(c, 0.0, 1.0), c.scale(l.shade(0.0)));
        assert_eq!(t.apply(c, 12.0, 1.0), Rgb(100, 100, 100), "fully fogged");
        let mid = t.apply(c, 6.0, 1.0);
        assert!(mid.0 < 200 && mid.0 > 100 || mid.0 < 100, "blended: {mid:?}");
        assert_eq!(t.far(), 10.0);
        assert_eq!(LightTable::new(&Lighting::new(), 40.0).far(), f64::INFINITY);
    }

    #[test]
    fn the_governor_drops_quality_fast_and_restores_it_slowly() {
        let mut g = Governor::new(144, Aa::X4);
        assert_eq!(g.tier(), Tier { aa: Aa::X4, scale: 1.0 });
        // 10 ms frames can't hit 144 fps (6.9 ms): it falls through the tiers.
        for _ in 0..40 {
            g.record(0.010);
        }
        assert_ne!(g.tier().aa, Aa::X4, "anti-aliasing was dropped");
        let low = g.tier();
        // Very fast frames for a long time: it climbs back, but not instantly.
        for _ in 0..30 {
            g.record(0.0005);
        }
        assert_eq!(g.tier(), low, "no flapping on a short calm spell");
        for _ in 0..600 {
            g.record(0.0005);
        }
        assert_eq!(g.tier(), Tier { aa: Aa::X4, scale: 1.0 }, "back to full quality");
    }

    #[test]
    fn a_governor_without_aa_never_offers_it() {
        let mut g = Governor::new(60, Aa::Off);
        for _ in 0..500 {
            g.record(0.0001);
        }
        assert_eq!(g.tier(), Tier { aa: Aa::Off, scale: 1.0 });
    }

    #[test]
    fn thread_count_is_sane() {
        assert_eq!(Quality::new().threads(3).thread_count(), 3);
        assert!(Quality::new().thread_count() >= 1);
    }

    #[test]
    fn aa_levels_have_square_sample_counts_and_parse() {
        let f: Vec<usize> = Aa::ALL.iter().map(|a| a.factor()).collect();
        assert_eq!(f, [1, 2, 4, 8, 16]);
        assert_eq!(Aa::X256.samples(), 256);
        for (s, a) in [("off", Aa::Off), ("x4", Aa::X4), ("4x4", Aa::X16), ("X64", Aa::X64), ("16x16", Aa::X256), ("2x2", Aa::X4)] {
            assert_eq!(Aa::parse(s), Some(a), "{s}");
        }
        assert_eq!(Aa::parse("x3"), None);
    }

    #[test]
    fn governor_steps_down_through_every_aa_level() {
        let mut g = Governor::new(60, Aa::X64);
        assert_eq!(g.tier(), Tier { aa: Aa::X64, scale: 1.0 });
        let mut seen = vec![g.tier().aa];
        for _ in 0..40 {
            let t = g.record(1.0); // hopelessly slow frames
            if seen.last() != Some(&t.aa) {
                seen.push(t.aa);
            }
        }
        assert_eq!(seen, [Aa::X64, Aa::X16, Aa::X4, Aa::Off]);
        assert!(g.tier().scale < 1.0);
    }
}
