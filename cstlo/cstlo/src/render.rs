//! Software renderer: turns a level + camera into a grid of pixels.
//! It knows nothing about terminals; see `terminal.rs` for putting those pixels on screen.

use crate::art::SpriteArt;
use crate::color::Rgb;
use crate::level::{EnemyKind, Level};
use crate::material::{mip_for, Texture, TEX};
use crate::quality::{LightTable, Quality, RenderStats};
use crate::math::Vec2;
use crate::raycast::{self, Side};
use crate::sprite::{Sprite, SpriteKind, SpriteTexture};
use crate::world::Lighting;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

pub struct Framebuffer {
    width: usize,
    height: usize,
    pixels: Vec<Rgb>,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        Framebuffer { width, height, pixels: vec![Rgb::BLACK; width * height] }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        if (width, height) != (self.width, self.height) {
            self.width = width;
            self.height = height;
            self.pixels = vec![Rgb::BLACK; width * height];
        }
    }

    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }
    pub fn get(&self, x: usize, y: usize) -> Rgb {
        self.pixels[y * self.width + x]
    }
    pub fn set(&mut self, x: usize, y: usize, c: Rgb) {
        self.pixels[y * self.width + x] = c;
    }
    /// All pixels, row by row.
    pub fn pixels(&self) -> &[Rgb] {
        &self.pixels
    }
    pub fn pixels_mut(&mut self) -> &mut [Rgb] {
        &mut self.pixels
    }
    pub fn fill(&mut self, c: Rgb) {
        self.pixels.fill(c);
    }

    /// Average each `factor`x`factor` block of `src` into one pixel of `self` (supersampling
    /// resolve). `src` must be exactly `factor` times larger in both directions.
    pub fn resolve_from(&mut self, src: &Framebuffer, factor: usize) {
        debug_assert!(src.width == self.width * factor && src.height == self.height * factor);
        let (w, f) = (self.width, factor);
        let div = (f * f) as u32;
        for y in 0..self.height {
            for x in 0..w {
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for sy in 0..f {
                    let row = &src.pixels[(y * f + sy) * src.width + x * f..][..f];
                    for p in row {
                        r += p.0 as u32;
                        g += p.1 as u32;
                        b += p.2 as u32;
                    }
                }
                self.pixels[y * w + x] = Rgb(((r + div / 2) / div) as u8, ((g + div / 2) / div) as u8, ((b + div / 2) / div) as u8);
            }
        }
    }

    /// Average each `factor`x`factor` block of `src` (a `src_w`-wide window of pixels) into `self`, with the
    /// window's top-left landing at (`dx`, `dy`) here. Parts that fall outside `self` are ignored.
    pub fn resolve_window(&mut self, src: &[Rgb], src_w: usize, factor: usize, dx: usize, dy: usize) {
        let src_h = src.len() / src_w.max(1);
        let div = (factor * factor) as u32;
        for by in 0..src_h / factor {
            for bx in 0..src_w / factor {
                let (x, y) = (dx + bx, dy + by);
                if x >= self.width || y >= self.height {
                    continue;
                }
                let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                for sy in 0..factor {
                    for p in &src[(by * factor + sy) * src_w + bx * factor..][..factor] {
                        r += p.0 as u32;
                        g += p.1 as u32;
                        b += p.2 as u32;
                    }
                }
                self.pixels[y * self.width + x] = Rgb(((r + div / 2) / div) as u8, ((g + div / 2) / div) as u8, ((b + div / 2) / div) as u8);
            }
        }
    }

    /// Stretch `src` (any size) over all of `self`, nearest neighbour: how a reduced-resolution
    /// 3D view fills the window.
    pub fn upscale_from(&mut self, src: &Framebuffer) {
        if src.width == 0 || src.height == 0 {
            return;
        }
        let (w, h) = (self.width, self.height);
        for y in 0..h {
            let sy = (y * src.height / h).min(src.height - 1);
            for x in 0..w {
                let sx = (x * src.width / w).min(src.width - 1);
                self.pixels[y * w + x] = src.pixels[sy * src.width + sx];
            }
        }
    }

    /// Save as a binary PPM (P6) image — handy for headless screenshots and debugging.
    pub fn write_ppm(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
        write!(out, "P6\n{} {}\n255\n", self.width, self.height)?;
        for p in &self.pixels {
            out.write_all(&[p.0, p.1, p.2])?;
        }
        out.flush()
    }
}

/// Where the player's eye is and which way it looks.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub pos: Vec2,
    /// Unit vector the player faces.
    pub dir: Vec2,
    /// Points to the player's right; its length is `tan(fov / 2)`.
    /// A ray through screen column `x` is `dir + plane * camera_x` with `camera_x` in -1..1.
    pub plane: Vec2,
    /// Height of the eye above the ground, in wall units (0.5 = halfway up a standard wall).
    /// Standing on stairs or jumping raises it.
    pub z: f64,
    /// Radians above the horizon. The raycaster fakes it by shifting the horizon (a y-shear).
    pub pitch: f64,
}

impl Camera {
    /// A camera at the standard eye height (0.5).
    pub fn new(pos: Vec2, angle: f64, fov_deg: f64) -> Self {
        let dir = Vec2::from_angle(angle);
        let plane = dir.right() * (fov_deg.to_radians() / 2.0).tan();
        Camera { pos, dir, plane, z: 0.5, pitch: 0.0 }
    }

    /// The same camera tilted by `pitch` radians (positive looks up).
    pub fn tilted(mut self, pitch: f64) -> Self {
        self.pitch = pitch;
        self
    }

    /// The same camera with its eye at height `z`.
    pub fn at_height(mut self, z: f64) -> Self {
        self.z = z;
        self
    }
}

/// Where a sprite lands on a `w`×`h` picture: (left, top, right, bottom, depth), or `None` if it is
/// behind the camera. Uses exactly the maths the renderer draws sprites with; `floor` is the
/// floor height under the sprite.
pub fn sprite_screen_rect(cam: &Camera, sprite: &Sprite, floor: f64, w: usize, h: usize) -> Option<(f64, f64, f64, f64, f64)> {
    let focal = (w as f64 * 0.5) / cam.plane.len();
    let inv_det = 1.0 / (cam.plane.x * cam.dir.y - cam.dir.x * cam.plane.y);
    let rel = sprite.pos - cam.pos;
    let tx = inv_det * (cam.dir.y * rel.x - cam.dir.x * rel.y);
    let ty = inv_det * (-cam.plane.y * rel.x + cam.plane.x * rel.y);
    if ty <= 0.05 {
        return None;
    }
    let (sw, sh) = sprite.kind.size();
    let (sw, sh) = (sw * sprite.scale, sh * sprite.scale);
    let scale = focal / ty;
    let (pw, ph) = (scale * sw, scale * sh);
    let left = w as f64 * 0.5 * (1.0 + tx / ty) - pw * 0.5;
    let base = floor + sprite.kind.elevation() + sprite.lift;
    let horizon = h as f64 * 0.5 + focal * cam.pitch.clamp(-1.2, 1.2).tan();
    let bottom = horizon + (cam.z - base) * scale;
    Some((left, bottom - ph, left + pw, bottom, ty))
}

/// Where the camera is and which way it looks. Both rasterizers draw from this; the raycaster
/// ignores `pitch` (it can only look straight ahead).
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub pos: Vec2,
    /// Height of the eye above the ground, in wall units.
    pub z: f64,
    /// Heading in radians (0 = east, pi/2 = south).
    pub yaw: f64,
    /// Radians above the horizon (negative looks down).
    pub pitch: f64,
    pub fov_deg: f64,
}

impl View {
    /// The raycaster's camera for this view.
    pub fn camera(&self) -> Camera {
        Camera::new(self.pos, self.yaw, self.fov_deg).at_height(self.z).tilted(self.pitch)
    }
}

/// Something that can draw a level. A [`World`](crate::world::World) has exactly one active.
/// A rectangle of a frame: `(x, y, width, height)` in pixels.
pub type Window = (usize, usize, usize, usize);

/// What kind of surface a pixel shows, for finding polygon edges (see [`SurfaceIds`]).
pub mod surface {
    pub const NONE: u16 = 0;
    pub const FLOOR: u16 = 1;
    pub const CEILING: u16 = 2;
    pub const WALL: u16 = 3;
    pub const DOOR: u16 = 4;
    pub const SPRITE: u16 = 5;

    /// Pack a surface: its kind, which way a wall faces (`side`, 0 or 1) and a material or sprite number.
    /// Two neighbouring pixels with the same id are part of one continuous surface: a texture changing
    /// colour across it does not change the id, only a real edge does.
    #[inline]
    pub fn id(kind: u16, side: u16, number: u16) -> u16 {
        (kind << 12) | ((side & 1) << 11) | (number & 0x7ff)
    }
}

/// For every pixel of the last frame: which surface it belongs to and how far away it is. It lets
/// adaptive anti-aliasing find *polygon* edges (a surface ending, a wall in front of another) without
/// mistaking texture detail for them.
pub struct SurfaceIds<'a> {
    pub w: usize,
    pub h: usize,
    pub ids: &'a [u16],
    pub depth: &'a [f32],
    /// `true` if the arrays run down columns (pixel (x, y) at `x * h + y`), `false` for rows (`y * w + x`).
    pub column_major: bool,
}

impl SurfaceIds<'_> {
    #[inline]
    pub fn index(&self, x: usize, y: usize) -> usize {
        if self.column_major { x * self.h + y } else { y * self.w + x }
    }
}

pub trait Rasterizer {
    fn name(&self) -> &'static str;
    /// Draw `level` as seen from `view`. `doors[i]` is how far door `i` has slid open (0..1).
    fn render(&mut self, fb: &mut Framebuffer, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64]);
    /// Where a sprite lands on a `w`x`h` picture: (left, top, right, bottom, depth).
    fn sprite_rect(&self, view: &View, sprite: &Sprite, floor: f64, w: usize, h: usize) -> Option<(f64, f64, f64, f64, f64)>;
    /// Apply mipmap / culling / draw-distance / thread settings.
    fn configure(&mut self, _quality: &Quality) {}
    /// Tell the rasterizer how many seconds of game time have passed, for animated sprite pictures.
    fn set_time(&mut self, _seconds: f64) {}

    /// Surface ids and depths of the frame just drawn, if this rasterizer keeps them (the built-in ones do).
    fn surface_ids(&self) -> Option<SurfaceIds<'_>> {
        None
    }

    /// Draw only some rectangles (`windows`) of a *virtual* frame of size `full`, handing each finished
    /// rectangle (row-major pixels) to `sink`. This is what lets very high anti-aliasing levels run:
    /// only the tiles that need the extra samples are ever drawn at that size, so memory use is one tile,
    /// not one enormous frame. The result must equal the same rectangle of a full `render` at that size.
    ///
    /// The default draws the whole virtual frame and cuts it up (correct, but needs the memory);
    /// the built-in rasterizers override it to draw each window on its own.
    fn render_windows(&mut self, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64], full: (usize, usize), windows: &[Window], sink: &mut dyn FnMut(Window, &[Rgb])) {
        let mut big = Framebuffer::new(full.0, full.1);
        self.render(&mut big, level, view, sprites, doors);
        let mut buf: Vec<Rgb> = Vec::new();
        for &(x, y, w, h) in windows {
            buf.clear();
            for row in y..y + h {
                buf.extend_from_slice(&big.pixels()[row * full.0 + x..][..w]);
            }
            sink((x, y, w, h), &buf);
        }
    }
    /// What the last `render` drew and skipped.
    fn stats(&self) -> RenderStats {
        RenderStats::default()
    }
}

/// Every sprite texture a level may need (its own sprites, any enemy kind, projectiles and effects).
pub fn bake_sprites(level: &Level) -> HashMap<SpriteKind, SpriteTexture> {
    bake_sprites_with(level, &[])
}

/// Like [`bake_sprites`], but any kind listed in `art` is drawn from that picture
/// instead of the built-in procedural art.
pub fn bake_sprites_with(level: &Level, art: &[(SpriteKind, SpriteArt)]) -> HashMap<SpriteKind, SpriteTexture> {
    let mut sprite_tex = bake_builtin_sprites(level);
    for (kind, a) in art {
        sprite_tex.insert(*kind, SpriteTexture::animated(a));
    }
    sprite_tex
}

fn bake_builtin_sprites(level: &Level) -> HashMap<SpriteKind, SpriteTexture> {
    let mut sprite_tex = HashMap::new();
    for s in level.sprites() {
        sprite_tex.entry(s.kind).or_insert_with(|| s.kind.bake());
    }
    // Every enemy kind, since event hooks can spawn enemies the level never declared.
    for kind in [EnemyKind::Skeleton, EnemyKind::Guard, EnemyKind::Wraith, EnemyKind::Spider] {
        let sk = kind.sprite();
        sprite_tex.entry(sk).or_insert_with(|| sk.bake());
    }
    // Projectiles and their effects, pickups scripts may drop, and the player's own figure.
    for sk in [
        SpriteKind::BigBall, SpriteKind::Bolt, SpriteKind::Fireball, SpriteKind::RaySpark, SpriteKind::Blast, SpriteKind::Slash,
        SpriteKind::Medkit, SpriteKind::Ammo, SpriteKind::Cells, SpriteKind::Player, SpriteKind::Knight, SpriteKind::Archer,
        SpriteKind::AltarRed, SpriteKind::AltarGreen, SpriteKind::AltarBlue,
    ] {
        sprite_tex.entry(sk).or_insert_with(|| sk.bake());
    }
    sprite_tex
}

impl Rasterizer for Renderer {
    fn name(&self) -> &'static str {
        "raycast"
    }

    fn render(&mut self, fb: &mut Framebuffer, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64]) {
        Renderer::render(self, fb, level, &view.camera(), sprites, doors);
    }

    fn sprite_rect(&self, view: &View, sprite: &Sprite, floor: f64, w: usize, h: usize) -> Option<(f64, f64, f64, f64, f64)> {
        sprite_screen_rect(&view.camera(), sprite, floor, w, h)
    }

    fn configure(&mut self, q: &Quality) {
        self.quality = *q;
        self.threads = q.thread_count();
        self.far = self.lut.far().min(q.draw_distance);
    }

    fn stats(&self) -> RenderStats {
        self.stats
    }

    fn surface_ids(&self) -> Option<SurfaceIds<'_>> {
        let (w, h) = (self.col_max.len(), if self.col_max.is_empty() { 0 } else { self.px.len() / self.col_max.len() });
        (w > 0 && self.ids.len() == w * h).then(|| SurfaceIds { w, h, ids: &self.ids, depth: &self.depth, column_major: true })
    }

    fn set_time(&mut self, seconds: f64) {
        self.clock = seconds;
    }

    fn render_windows(&mut self, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64], full: (usize, usize), windows: &[Window], sink: &mut dyn FnMut(Window, &[Rgb])) {
        let cam = view.camera();
        let threads = self.threads.max(1);
        let mut pool = std::mem::take(&mut self.pool);
        if pool.len() < threads {
            pool.resize_with(threads, Scratch::default);
        }
        // A batch at a time: the workers draw it, then it is handed over in order, so the pixels held
        // at once never exceed a few dozen windows however many there are.
        for chunk in windows.chunks(threads * 8) {
            let mut results: Vec<Vec<Rgb>> = vec![Vec::new(); chunk.len()];
            {
                let this: &Renderer = self;
                if threads == 1 || chunk.len() == 1 {
                    for (w, r) in chunk.iter().zip(results.iter_mut()) {
                        *r = this.window_core(&mut pool[0], level, &cam, sprites, doors, full, *w);
                    }
                } else {
                    let per = (chunk.len() + threads - 1) / threads;
                    let cam = &cam;
                    std::thread::scope(|s| {
                        for ((ws, rs), sc) in chunk.chunks(per).zip(results.chunks_mut(per)).zip(pool.iter_mut()) {
                            s.spawn(move || {
                                for (w, r) in ws.iter().zip(rs.iter_mut()) {
                                    *r = this.window_core(sc, level, cam, sprites, doors, full, *w);
                                }
                            });
                        }
                    });
                }
            }
            for (w, r) in chunk.iter().zip(&results) {
                sink(*w, r);
            }
        }
        self.pool = pool;
    }
}

/// The raycaster. Draws into column-major scratch buffers (a column is one contiguous slice, which
/// is what both the world pass and the sprite pass want), optionally on several threads, then
/// flips the result into the row-major [`Framebuffer`].
pub struct Renderer {
    textures: Vec<Texture>,
    sprite_tex: HashMap<SpriteKind, SpriteTexture>,
    lut: LightTable,
    quality: Quality,
    threads: usize,
    far: f64,
    /// Game time in seconds, for animated sprite pictures.
    clock: f64,
    /// Colour and depth, column-major: pixel (x, y) is at `x * h + y`.
    px: Vec<Rgb>,
    depth: Vec<f32>,
    /// Surface id of every pixel, laid out like `px`.
    ids: Vec<u16>,
    /// The furthest depth in each column; a sprite behind all of it is skipped outright.
    col_max: Vec<f32>,
    row_k: Vec<f64>,
    rays: Vec<(f64, f64)>,
    /// Which tiles some ray crossed this frame (tile index -> frame stamp).
    seen: Vec<AtomicU32>,
    stamp: u32,
    stats: RenderStats,
    /// Per-thread buffers for drawing windows (see [`Rasterizer::render_windows`]).
    pool: Vec<Scratch>,
}

/// The working buffers of one thread drawing a window.
#[derive(Default)]
struct Scratch {
    px: Vec<Rgb>,
    depth: Vec<f32>,
    ids: Vec<u16>,
    col_max: Vec<f32>,
    row_k: Vec<f64>,
    rays: Vec<(f64, f64)>,
}

/// The first pixel row whose centre is at or below screen position `y`.
fn row_at(y: f64) -> i64 {
    (y.clamp(-1.0e6, 1.0e6) - 0.5).ceil() as i64
}

/// The fractional part of a coordinate: where inside its tile it is, 0..1.
#[inline(always)]
fn frac(v: f64) -> f64 {
    // Truncate instead of `floor`: on baseline x86-64 `floor` is a library call, and this runs per pixel.
    let f = v - (v as i64) as f64;
    if f < 0.0 { f + 1.0 } else { f }
}

/// Everything a column needs, shared (read-only) between worker threads.
struct Cols<'a> {
    level: &'a Level,
    textures: &'a [Texture],
    lut: &'a LightTable,
    cam: &'a Camera,
    doors: &'a [f64],
    focal: f64,
    horizon: f64,
    ceil_z: f64,
    far: f64,
    bg: Rgb,
    lod: bool,
    h: usize,
    seen: &'a [AtomicU32],
    stamp: u32,
    mark_seen: bool,
    /// `focal / (row + 0.5 - horizon)` per screen row: a floor pixel's depth is `height_above * row_k`
    /// (and a ceiling's is `-height_below * row_k`), so there is no division per pixel.
    row_k: &'a [f64],
    /// The screen row of the first row being drawn (0 for a whole frame; a window starts further down).
    y0: i64,
    /// Rows `0..ceil_rows` look at the ceiling (above the horizon); rows `floor_start..h` at the floor.
    ceil_rows: i64,
    floor_start: i64,
    /// Depths at which the texel footprint reaches 1.5, 3, 6 and 12 texels per pixel, for a surface
    /// one unit from the eye; scale by `cbrt(distance)` for the real thing.
    lod_base: [f64; 4],
}

/// Distances at which a floor or ceiling `gap` units from the eye drops to the next mip level.
#[inline]
fn lod_thresholds(base: &[f64; 4], gap: f64) -> [f64; 4] {
    let c = gap.cbrt();
    [base[0] * c, base[1] * c, base[2] * c, base[3] * c]
}

#[inline(always)]
fn lod_at(th: &[f64; 4], d: f64) -> usize {
    (d >= th[0]) as usize + (d >= th[1]) as usize + (d >= th[2]) as usize + (d >= th[3]) as usize
}

/// A sprite that survived culling, with its screen placement worked out once per frame.
struct SpriteDraw<'a> {
    tex: &'a SpriteTexture,
    frame: usize,
    /// Surface id (see [`surface`]); each sprite on screen gets its own.
    id: u16,
    ty: f64,
    left: f64,
    pw: f64,
    top: f64,
    ph: f64,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

/// Run `f(first_column, pixels, depth, col_max)` over the columns, split across `threads` workers.
/// Columns are independent, so the result is identical for any thread count.
fn par_cols<F>(threads: usize, w: usize, h: usize, px: &mut [Rgb], dep: &mut [f32], ids: &mut [u16], cmax: &mut [f32], f: F)
where
    F: Fn(usize, &mut [Rgb], &mut [f32], &mut [u16], &mut [f32]) + Sync,
{
    let threads = threads.clamp(1, w.max(1));
    if threads == 1 {
        f(0, px, dep, ids, cmax);
        return;
    }
    let per = (w + threads - 1) / threads;
    std::thread::scope(|s| {
        let mut jobs = px.chunks_mut(per * h).zip(dep.chunks_mut(per * h)).zip(ids.chunks_mut(per * h)).zip(cmax.chunks_mut(per)).enumerate();
        let first = jobs.next();
        for (i, (((p, d), n), c)) in jobs {
            let f = &f;
            s.spawn(move || f(i * per, p, d, n, c));
        }
        if let Some((i, (((p, d), n), c))) = first {
            f(i * per, p, d, n, c);
        }
    });
}

impl Renderer {
    /// Bake every texture the level uses.
    pub fn new(level: &Level, lighting: Lighting) -> Self {
        let textures = level.palette().iter().map(|m| m.bake()).collect();
        let sprite_tex = bake_sprites(level);
        let reach = (level.width() as f64).hypot(level.height() as f64) + 4.0;
        let lut = LightTable::new(&lighting, reach);
        let quality = Quality::new();
        Renderer {
            textures,
            sprite_tex,
            far: lut.far(),
            lut,
            threads: 1,
            quality,
            px: Vec::new(),
            depth: Vec::new(),
            ids: Vec::new(),
            col_max: Vec::new(),
            row_k: Vec::new(),
            rays: Vec::new(),
            seen: Vec::new(),
            stamp: 0,
            stats: RenderStats::default(),
            clock: 0.0,
            pool: Vec::new(),
        }
    }

    /// Draw these sprite kinds from pictures instead of the built-in art.
    pub fn with_art(mut self, art: &[(SpriteKind, SpriteArt)]) -> Self {
        for (kind, a) in art {
            self.sprite_tex.insert(*kind, SpriteTexture::animated(a));
        }
        self
    }

    /// The same renderer, configured (mipmaps, culling, draw distance, threads).
    pub fn with_quality(mut self, q: &Quality) -> Self {
        Rasterizer::configure(&mut self, q);
        self
    }

    /// Draw one window of a virtual `full`-sized frame on this thread; returns its pixels, row by row.
    /// The same maths as [`render`](Self::render), restricted to the window's columns and rows.
    #[allow(clippy::too_many_arguments)]
    fn window_core(&self, sc: &mut Scratch, level: &Level, cam: &Camera, sprites: &[&Sprite], doors: &[f64], full: (usize, usize), win: Window) -> Vec<Rgb> {
        let (fw, fh) = full;
        let (x0, y0, ww, wh) = win;
        let mut out = vec![Rgb::BLACK; ww * wh];
        if ww == 0 || wh == 0 || fw == 0 || fh == 0 {
            return out;
        }
        let (wf, hf) = (fw as f64, fh as f64);
        let horizon = hf * 0.5 + (wf * 0.5) / cam.plane.len() * cam.pitch.clamp(-1.2, 1.2).tan();
        let focal = (wf * 0.5) / cam.plane.len();
        let Scratch { px, depth, ids, col_max, row_k, rays } = sc;
        rays.clear();
        for i in 0..ww {
            let cx = 2.0 * ((x0 + i) as f64 + 0.5) / wf - 1.0;
            rays.push((cam.dir.x + cam.plane.x * cx, cam.dir.y + cam.plane.y * cx));
        }
        px.resize(ww * wh, Rgb::BLACK);
        depth.resize(ww * wh, f32::INFINITY);
        ids.resize(ww * wh, 0);
        col_max.resize(ww, f32::INFINITY);
        row_k.clear();
        for i in 0..wh {
            let p = (y0 + i) as f64 + 0.5 - horizon;
            row_k.push(if p.abs() < 1e-9 { 0.0 } else { focal / p });
        }
        let ceil_rows = y0 as i64 + row_k.iter().take_while(|&&k| k < 0.0).count() as i64;
        let floor_start = y0 as i64 + row_k.iter().position(|&k| k > 0.0).unwrap_or(wh) as i64;
        let lod_base = [1.5, 3.0, 6.0, 12.0].map(|t: f64| (t * focal / TEX as f64).powf(2.0 / 3.0));
        {
            let cols = Cols {
                level,
                textures: &self.textures,
                lut: &self.lut,
                cam,
                doors,
                focal,
                horizon,
                ceil_z: level.ceiling_z(),
                far: self.far,
                bg: self.lut.background(),
                lod: self.quality.lod,
                h: wh,
                seen: &self.seen,
                stamp: 0,
                mark_seen: false, // windows are drawn on several threads; the picture needs no visibility record
                row_k,
                y0: y0 as i64,
                ceil_rows,
                floor_start,
                lod_base,
            };
            for (i, (((col, d), n), m)) in px.chunks_mut(wh).zip(depth.chunks_mut(wh)).zip(ids.chunks_mut(wh)).zip(col_max.iter_mut()).enumerate() {
                let (rx, ry) = rays[i];
                *m = draw_column(&cols, rx, ry, col, d, n);
            }
        }
        // Sprites: culled by distance, size and screen position (not by the visible-tile record, which a
        // window does not have).
        let list = prepare_sprites(&self.sprite_tex, self.clock, &self.seen, 0, self.far, level, cam, sprites, focal, horizon, fw, fh, self.quality.cull, false);
        for (i, ((col, d), m)) in px.chunks_mut(wh).zip(depth.chunks(wh)).zip(col_max.iter()).enumerate() {
            let x = x0 + i;
            for s in &list {
                if x < s.x0 || x >= s.x1 || s.ty >= *m as f64 {
                    continue;
                }
                let u = (x as f64 + 0.5 - s.left) / s.pw;
                for y in s.y0.max(y0)..s.y1.min(y0 + wh) {
                    let yl = y - y0;
                    if s.ty >= d[yl] as f64 {
                        continue;
                    }
                    let v = (y as f64 + 0.5 - s.top) / s.ph;
                    if let Some(c) = s.tex.sample_frame(u, v, s.frame) {
                        col[yl] = self.lut.apply(c, s.ty, 1.0);
                    }
                }
            }
        }
        for x in 0..ww {
            let col = &px[x * wh..][..wh];
            for y in 0..wh {
                out[y * ww + x] = col[y];
            }
        }
        out
    }

    /// `doors[i]` is how far door `i` has slid open (0..1); pass `&[]` when there are none.
    pub fn render(&mut self, fb: &mut Framebuffer, level: &Level, cam: &Camera, sprites: &[&Sprite], doors: &[f64]) {
        let (w, h) = (fb.width(), fb.height());
        if w == 0 || h == 0 {
            return;
        }
        let (wf, hf) = (w as f64, h as f64);
        // Looking up moves the horizon down the screen (the raycaster's stand-in for a tilted camera).
        let horizon = hf * 0.5 + (wf * 0.5) / cam.plane.len() * cam.pitch.clamp(-1.2, 1.2).tan();
        // Pixels per world unit at depth 1. Derived from the FOV so wall proportions stay correct
        // at any resolution (the pixels are square thanks to half-block characters).
        let focal = (wf * 0.5) / cam.plane.len();

        // One ray direction per screen column, reused by the world and sprite passes.
        self.rays.clear();
        for x in 0..w {
            let cx = 2.0 * (x as f64 + 0.5) / wf - 1.0;
            self.rays.push((cam.dir.x + cam.plane.x * cx, cam.dir.y + cam.plane.y * cx));
        }
        self.px.resize(w * h, Rgb::BLACK);
        self.depth.resize(w * h, f32::INFINITY);
        self.ids.resize(w * h, 0);
        self.col_max.resize(w, f32::INFINITY);
        self.row_k.clear();
        for r in 0..h {
            let p = r as f64 + 0.5 - horizon;
            self.row_k.push(if p.abs() < 1e-9 { 0.0 } else { focal / p });
        }
        let ceil_rows = self.row_k.iter().take_while(|&&k| k < 0.0).count() as i64;
        let floor_start = self.row_k.iter().position(|&k| k > 0.0).unwrap_or(h) as i64;
        let lod_base = [1.5, 3.0, 6.0, 12.0].map(|t: f64| (t * focal / TEX as f64).powf(2.0 / 3.0));

        let tiles = level.width() * level.height();
        if self.seen.len() != tiles {
            self.seen = (0..tiles).map(|_| AtomicU32::new(0)).collect();
            self.stamp = 0;
        }
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.seen.iter().for_each(|a| a.store(0, Ordering::Relaxed));
            self.stamp = 1;
        }
        let stamp = self.stamp;
        // Small pictures aren't worth the thread start-up.
        let threads = if w * h < 8192 { 1 } else { self.threads };
        let cull = self.quality.cull;

        // ---- world pass: floors, ceilings, risers, walls, one column at a time.
        {
            let cols = Cols {
                level,
                textures: &self.textures,
                lut: &self.lut,
                cam,
                doors,
                focal,
                horizon,
                ceil_z: level.ceiling_z(),
                far: self.far,
                bg: self.lut.background(),
                lod: self.quality.lod,
                h,
                seen: &self.seen,
                stamp,
                mark_seen: cull,
                row_k: &self.row_k,
                y0: 0,
                ceil_rows,
                floor_start,
                lod_base,
            };
            let rays = &self.rays;
            par_cols(threads, w, h, &mut self.px, &mut self.depth, &mut self.ids, &mut self.col_max, |first, px, dep, ids, cmax| {
                for (i, (((col, d), n), m)) in px.chunks_mut(h).zip(dep.chunks_mut(h)).zip(ids.chunks_mut(h)).zip(cmax.iter_mut()).enumerate() {
                    let (rx, ry) = rays[first + i];
                    *m = draw_column(&cols, rx, ry, col, d, n);
                }
            });
        }

        // ---- sprite pass: only sprites that can possibly be seen.
        let list = prepare_sprites(&self.sprite_tex, self.clock, &self.seen, stamp, self.far, level, cam, sprites, focal, horizon, w, h, cull, true);
        self.stats = RenderStats {
            tiles_visible: if cull { self.seen.iter().filter(|a| a.load(Ordering::Relaxed) == stamp).count() } else { tiles },
            quads_total: 0,
            quads_drawn: 0,
            sprites_total: sprites.len(),
            sprites_drawn: list.len(),
            ..RenderStats::default()
        };
        if !list.is_empty() {
            let lut = &self.lut;
            par_cols(threads, w, h, &mut self.px, &mut self.depth, &mut self.ids, &mut self.col_max, |first, px, dep, ids, cmax| {
                for (i, (((col, d), n), m)) in px.chunks_mut(h).zip(dep.chunks(h)).zip(ids.chunks_mut(h)).zip(cmax.iter()).enumerate() {
                    let x = first + i;
                    for s in &list {
                        if x < s.x0 || x >= s.x1 || s.ty >= *m as f64 {
                            continue; // not in this column, or hidden behind everything in it
                        }
                        let u = (x as f64 + 0.5 - s.left) / s.pw;
                        for y in s.y0..s.y1 {
                            if s.ty >= d[y] as f64 {
                                continue; // hidden behind a wall or a step
                            }
                            let v = (y as f64 + 0.5 - s.top) / s.ph;
                            if let Some(c) = s.tex.sample_frame(u, v, s.frame) {
                                col[y] = lut.apply(c, s.ty, 1.0);
                                n[y] = s.id;
                            }
                        }
                    }
                }
            });
        }

        // ---- flip the column-major scratch into the picture.
        const B: usize = 16;
        let out = fb.pixels_mut();
        for xb in (0..w).step_by(B) {
            for yb in (0..h).step_by(B) {
                for x in xb..(xb + B).min(w) {
                    let col = &self.px[x * h..][..h];
                    for y in yb..(yb + B).min(h) {
                        out[y * w + x] = col[y];
                    }
                }
            }
        }
    }
}

/// Place every sprite on screen and throw away the ones that cannot show: behind the camera,
/// off to the side, past the draw distance, too small to see, or standing in a part of the
/// level no ray reached this frame.
#[allow(clippy::too_many_arguments)]
fn prepare_sprites<'a>(sprite_tex: &'a HashMap<SpriteKind, SpriteTexture>, clock: f64, seen: &[AtomicU32], stamp: u32, far: f64, level: &Level, cam: &Camera, sprites: &[&Sprite], focal: f64, horizon: f64, w: usize, h: usize, cull: bool, use_seen: bool) -> Vec<SpriteDraw<'a>> {
    let wf = w as f64;
    let mut order: Vec<&&Sprite> = sprites.iter().collect();
    // Painter's algorithm: far sprites first. (Walls and steps are handled by the depth buffer.)
    order.sort_by(|a, b| {
        let da = (a.pos - cam.pos).len_sq();
        let db = (b.pos - cam.pos).len_sq();
        db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
    });
    // Express each sprite in camera space: rel = tx * plane + ty * dir.
    // `ty` is its depth, `tx / ty` where it lands across the screen (-1..1).
    let inv_det = 1.0 / (cam.plane.x * cam.dir.y - cam.dir.x * cam.plane.y);
    let (lw, lh) = (level.width() as i32, level.height() as i32);
    let mut out = Vec::with_capacity(order.len());
    for s in order {
        let rel = s.pos - cam.pos;
        let tx = inv_det * (cam.dir.y * rel.x - cam.dir.x * rel.y);
        let ty = inv_det * (-cam.plane.y * rel.x + cam.plane.x * rel.y);
        if ty <= 0.05 || ty > far {
            continue;
        }
        let Some(tex) = sprite_tex.get(&s.kind) else { continue };
        let (sw, sh) = s.kind.size();
        let (sw, sh) = (sw * s.scale, sh * s.scale);
        let scale = focal / ty;
        let (pw, ph) = (scale * sw, scale * sh);
        if cull && (pw < 0.35 || ph < 0.35) {
            continue; // smaller than a third of a pixel
        }
        let left = wf * 0.5 * (1.0 + tx / ty) - pw * 0.5;
        // Sprites rest on the floor of their own tile (plus whatever lift they have).
        let base = level.floor_at(s.pos) + s.kind.elevation() + s.lift;
        let bottom = horizon + (cam.z - base) * scale;
        let top = bottom - ph;
        let x0 = left.floor().max(0.0) as usize;
        let x1 = ((left + pw).ceil().max(0.0) as usize).min(w);
        let y0 = top.floor().max(0.0) as usize;
        let y1 = (bottom.ceil().max(0.0) as usize).min(h);
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        if cull && use_seen {
            // A sprite is only worth drawing if some ray crossed its tile or one beside it.
            let (tx0, ty0) = (s.pos.x.floor() as i32, s.pos.y.floor() as i32);
            let mut near = false;
            'tiles: for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (tx0 + dx, ty0 + dy);
                    if nx >= 0 && ny >= 0 && nx < lw && ny < lh && seen[(ny * lw + nx) as usize].load(Ordering::Relaxed) == stamp {
                        near = true;
                        break 'tiles;
                    }
                }
            }
            if !near {
                continue;
            }
        }
        let frame = tex.frame_at(crate::sprite::anim_time_ms(clock, s.pos));
        let id = surface::id(surface::SPRITE, 0, out.len() as u16 + 1);
        out.push(SpriteDraw { tex, frame, id, ty, left, pw, top, ph, x0, x1, y0, y1 });
    }
    out
}

/// Draw one screen column, nearest geometry first; returns the furthest depth it drew.
///
/// The ray walks the tiles it crosses. For each one we draw its ceiling and floor between where the
/// ray enters and leaves it, plus a *riser* (the vertical face of a step) when the floor rises
/// as we enter. Two numbers, `top` and `bot`, track the rows not yet covered; everything nearer
/// has already claimed the rows outside them, so each pixel is written once and never
/// overdrawn. When they meet, the column is full and the walk stops. The wall (or door panel)
/// the ray finally hits fills what is left.
fn draw_column(c: &Cols, rx: f64, ry: f64, col: &mut [Rgb], dep: &mut [f32], ids: &mut [u16]) -> f32 {
    let h = c.h;
    dep.fill(f32::INFINITY);
    ids.fill(surface::NONE);
    let cam = c.cam;
    let (ez, focal, horizon, ceil_z) = (cam.z, c.focal, c.horizon, c.ceil_z);
    let lw = c.level.width();
    // Screen row (as a float) of a point at depth `d` and height `z`.
    let proj = |d: f64, z: f64| horizon + (ez - z) * focal / d;
    let tex_px = TEX as f64;

    let mut prev_fh = c.level.floor_at(cam.pos);
    let y0 = c.y0;
    let mut top: i64 = y0;
    let mut bot: i64 = y0 + h as i64;
    let mut maxd = 0.0f32;
    let mut lod_gap = (f64::NAN, [0.0f64; 4]);

    let hit = raycast::walk(c.level, cam.pos, Vec2::new(rx, ry), c.doors, |span| {
        if span.enter > c.far {
            return false;
        }
        let Some(tile) = c.level.tile(span.tile.0, span.tile.1) else { return false };
        if c.mark_seen {
            c.seen[span.tile.1 as usize * lw + span.tile.0 as usize].store(c.stamp, Ordering::Relaxed);
        }
        let fh = tile.height as f64;

        // Step up: the vertical face between the previous floor and this one.
        if span.enter > 1e-9 && fh > prev_fh + 1e-9 {
            let d = span.enter;
            let (hi, lo) = (proj(d, fh), proj(d, prev_fh));
            let tex = &c.textures[tile.floor as usize];
            let along = if span.side == Side::X { cam.pos.y + d * ry } else { cam.pos.x + d * rx };
            let mut u = frac(along);
            if (span.side == Side::X && rx > 0.0) || (span.side == Side::Y && ry < 0.0) {
                u = 1.0 - u;
            }
            let k = if span.side == Side::Y { 0.72 } else { 1.0 } * 0.9;
            let riser_id = surface::id(surface::WALL, (span.side == Side::Y) as u16, tile.floor);
            let lod = if c.lod { mip_for(tex_px * d / focal) } else { 0 };
            for r in row_at(hi).max(top)..row_at(lo).min(bot) {
                let z = ez - (r as f64 + 0.5 - horizon) * d / focal;
                col[(r - y0) as usize] = c.lut.apply(tex.sample_mip(u, fh - z, lod), d, k);
                dep[(r - y0) as usize] = d as f32;
                ids[(r - y0) as usize] = riser_id;
                maxd = maxd.max(d as f32);
            }
            bot = bot.min(row_at(hi));
        }

        // Ceiling: rows above the horizon, from `top` down to where the far edge of this tile lands.
        if ez < ceil_z - 1e-6 {
            let end = row_at(proj(span.exit, ceil_z)).min(bot);
            let tex = &c.textures[tile.ceil as usize];
            let gap = ceil_z - ez;
            let ceil_id = surface::id(surface::CEILING, 0, tile.ceil);
            if lod_gap.0 != gap {
                lod_gap = (gap, lod_thresholds(&c.lod_base, gap));
            }
            let th = &lod_gap.1;
            let last = end.min(c.ceil_rows);
            if top < last {
                maxd = maxd.max((-gap * c.row_k[(last - 1 - y0) as usize]) as f32); // the nearest-horizon row is the furthest
            }
            for r in top..last {
                let d = -gap * c.row_k[(r - y0) as usize];
                let (wx, wy) = (cam.pos.x + rx * d, cam.pos.y + ry * d);
                let lod = if c.lod { lod_at(th, d) } else { 0 };
                col[(r - y0) as usize] = c.lut.apply(tex.sample_mip(frac(wx), frac(wy), lod), d, 1.0);
                dep[(r - y0) as usize] = d as f32;
                ids[(r - y0) as usize] = ceil_id;
            }
            top = top.max(end);
        }

        // Floor: rows below the horizon, from `bot` up to where the far edge of this tile lands.
        // (A floor above the eye can't be seen from below.)
        if fh < ez - 1e-6 {
            let start = row_at(proj(span.exit, fh)).max(top);
            let tex = &c.textures[tile.floor as usize];
            let gap = ez - fh;
            let floor_id = surface::id(surface::FLOOR, 0, tile.floor);
            if lod_gap.0 != gap {
                lod_gap = (gap, lod_thresholds(&c.lod_base, gap));
            }
            let th = &lod_gap.1;
            let first = start.max(c.floor_start);
            if first < bot {
                maxd = maxd.max((gap * c.row_k[(first - y0) as usize]) as f32); // the row nearest the horizon is the furthest
            }
            for r in first..bot {
                let d = gap * c.row_k[(r - y0) as usize];
                let (wx, wy) = (cam.pos.x + rx * d, cam.pos.y + ry * d);
                let lod = if c.lod { lod_at(th, d) } else { 0 };
                col[(r - y0) as usize] = c.lut.apply(tex.sample_mip(frac(wx), frac(wy), lod), d, 1.0);
                dep[(r - y0) as usize] = d as f32;
                ids[(r - y0) as usize] = floor_id;
            }
            bot = bot.min(start);
        }

        prev_fh = fh;
        top < bot
    });

    // The wall or door panel at the end of the ray, from the floor in front of it to the ceiling.
    match hit {
        Some(hit) if top < bot => {
            let d = hit.distance.max(1e-3);
            let (y_top, y_bot) = (proj(d, ceil_z), proj(d, prev_fh));
            // OOB (outside the map) uses palette slot 0, which is black.
            let id = if (hit.wall as usize) < c.textures.len() { hit.wall as usize } else { 0 };
            let tex = &c.textures[id];
            // Flip u on the faces we see "from behind" so textures never appear mirrored.
            let mut u = hit.wall_x;
            if (hit.side == Side::X && rx > 0.0) || (hit.side == Side::Y && ry < 0.0) {
                u = 1.0 - u;
            }
            // Cheap directional lighting: north/south faces are darker than east/west ones.
            let k = if hit.side == Side::Y { 0.72 } else { 1.0 };
            let wall_id = surface::id(surface::WALL, (hit.side == Side::Y) as u16, id as u16);
            let lod = if c.lod { mip_for(tex_px * d / focal) } else { 0 };
            for r in row_at(y_top).max(top)..row_at(y_bot).min(bot) {
                let z = ez - (r as f64 + 0.5 - horizon) * d / focal;
                // Textures hang from the ceiling and repeat every 1.0 of height.
                col[(r - y0) as usize] = c.lut.apply(tex.sample_mip(u, ceil_z - z, lod), d, k);
                dep[(r - y0) as usize] = d as f32;
                ids[(r - y0) as usize] = wall_id;
                maxd = maxd.max(d as f32);
            }
        }
        Some(_) => {}
        None => {
            // Past the draw distance, or off the map: the rest of the column is background (fog).
            if top < bot {
                col[(top - y0) as usize..(bot - y0) as usize].fill(c.bg);
                maxd = f32::INFINITY;
            }
        }
    }
    maxd
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Facing, Room};
    use crate::material::{Material, TEX};

    fn level() -> Level {
        Level::new("t", 10, 10)
            .room(Room::new("r", 1, 1, 8, 8).walls(Material::Brick))
            .spawn(2.5, 5.5, Facing::East)
    }

    #[test]
    fn renders_walls_floor_and_ceiling() {
        let l = level();
        let mut r = Renderer::new(&l, Lighting::new());
        let mut fb = Framebuffer::new(64, 40);
        let cam = Camera::new(l.spawn_pos(), 0.0, 66.0);
        r.render(&mut fb, &l, &cam, &[], &[]);
        let top = fb.get(32, 0);
        let mid = fb.get(32, 20);
        let bottom = fb.get(32, 39);
        assert_ne!(mid, top, "wall should differ from ceiling");
        assert_ne!(mid, bottom, "wall should differ from floor");
        assert_ne!(mid, Rgb::BLACK);
    }

    #[test]
    fn nearer_wall_is_taller() {
        let l = level();
        let mut r = Renderer::new(&l, Lighting::new());
        let mut wall_rows = |pos: Vec2| {
            let mut fb = Framebuffer::new(64, 64);
            r.render(&mut fb, &l, &Camera::new(pos, 0.0, 66.0), &[], &[]);
            // Brick walls are reddish: count pixels in the centre column where red clearly beats blue.
            (0..64).filter(|&y| { let c = fb.get(32, y); c.0 as i32 - c.2 as i32 > 30 }).count()
        };
        assert!(wall_rows(Vec2::new(6.5, 5.5)) > wall_rows(Vec2::new(2.5, 5.5)));
    }

    #[test]
    fn tex_size_is_power_of_two() {
        assert!(TEX.is_power_of_two());
    }

    // ------------------------------------------------------------------ heights

    use crate::level::Stairs;

    fn corridor(edit: impl FnOnce(Level) -> Level) -> Level {
        edit(Level::new("t", 20, 7)
            .room(Room::new("Hall", 1, 1, 17, 5).floor(Material::Flat(Rgb(200, 40, 40))).walls(Material::Flat(Rgb(90, 90, 90))))
            .spawn(2.5, 2.5, Facing::East))
    }

    fn column(level: &Level, cam: &Camera, w: usize, h: usize) -> Vec<Rgb> {
        let mut fb = Framebuffer::new(w, h);
        Renderer::new(level, Lighting::default()).render(&mut fb, level, cam, &[], &[]);
        (0..h).map(|y| fb.get(w / 2, y)).collect()
    }

    #[test]
    fn a_step_up_draws_a_riser_where_the_floor_used_to_be() {
        let flat = corridor(|l| l);
        let stepped = corridor(|l| l.stairs(Stairs::new(6, 2, Facing::East, 1).step_height(0.2).material(Material::Flat(Rgb(40, 40, 200)))));
        let cam = Camera::new(Vec2::new(2.5, 2.5), 0.0, 66.0);
        let (a, b) = (column(&flat, &cam, 80, 60), column(&stepped, &cam, 80, 60));
        // The riser is at distance 3.5, between heights 0.2 and 0: rows ~35..38.
        for y in 36..38 {
            assert!(a[y].0 > a[y].2, "row {y} is red floor when flat: {:?}", a[y]);
            assert!(b[y].2 > b[y].0, "row {y} is the blue riser when stepped: {:?}", b[y]);
        }
        // Below the riser (nearer floor) nothing changed.
        assert_eq!(a[50], b[50]);
    }

    #[test]
    fn taller_ceilings_make_taller_walls() {
        let count = |level: &Level| {
            let col = column(level, &Camera::new(Vec2::new(2.5, 2.5), 0.0, 66.0), 64, 120);
            col.iter().filter(|c| c.0 == c.1 && c.1 == c.2 && c.0 > 20).count()
        };
        let (short, tall) = (corridor(|l| l), corridor(|l| l.ceiling_height(2.0)));
        assert!(count(&tall) > count(&short) * 3 / 2, "{} vs {}", count(&tall), count(&short));
    }

    #[test]
    fn a_higher_eye_moves_everything_down_the_screen() {
        let l = corridor(|l| l);
        let first_wall = |z: f64| {
            let col = column(&l, &Camera::new(Vec2::new(14.5, 2.5), 0.0, 66.0).at_height(z), 64, 80);
            col.iter().position(|c| c.0 == c.1 && c.1 == c.2 && c.0 > 20).unwrap()
        };
        assert!(first_wall(0.8) > first_wall(0.5) + 3, "{} vs {}", first_wall(0.8), first_wall(0.5));
    }

    /// A hall with a grey floor, so the brown barrel stands out from it.
    fn grey_hall(edit: impl FnOnce(Level) -> Level) -> Level {
        edit(Level::new("t", 20, 7)
            .room(Room::new("Hall", 1, 1, 17, 5).floor(Material::Flat(Rgb(70, 70, 74))).walls(Material::Flat(Rgb(90, 90, 90))))
            .sprite(SpriteKind::Barrel, 16, 4) // so the renderer bakes a barrel texture
            .spawn(2.5, 2.5, Facing::East))
    }

    /// How many pixel rows of the centre column are barrel (brown), seen from (2.5, 2.5).
    fn barrel_rows(l: &Level, x: f64) -> (usize, usize) {
        let mut fb = Framebuffer::new(80, 60);
        let barrel = Sprite::new(SpriteKind::Barrel, Vec2::new(x, 2.5));
        Renderer::new(l, Lighting::default()).render(&mut fb, l, &Camera::new(Vec2::new(2.5, 2.5), 0.0, 66.0), &[&barrel], &[]);
        let rows: Vec<usize> = (0..60).filter(|&y| { let c = fb.get(40, y); c.0 > c.2 + 25 }).collect();
        (rows.len(), rows.last().copied().unwrap_or(0))
    }

    #[test]
    fn sprites_rest_on_the_floor_beneath_them() {
        let (n_flat, low_flat) = barrel_rows(&grey_hall(|l| l), 6.5);
        let (n_up, low_up) = barrel_rows(&grey_hall(|l| l.raise(6, 2, 1, 1, 0.3)), 6.5);
        assert!(n_flat > 4 && n_up > 4, "the barrel is visible: {n_flat}, {n_up}");
        assert!(low_up + 3 <= low_flat, "on a 0.3 platform its base sits higher on screen: {low_up} vs {low_flat}");
    }

    #[test]
    fn a_ledge_in_front_hides_the_base_of_a_sprite_behind_it() {
        let (open, _) = barrel_rows(&grey_hall(|l| l), 9.5);
        let (hidden, _) = barrel_rows(&grey_hall(|l| l.raise(7, 2, 2, 1, 0.45)), 9.5);
        assert!(hidden < open, "the ledge cuts off the barrel's lower part: {hidden} vs {open}");
        assert!(hidden > 0, "but not all of it");
    }

    /// A solid pure-blue 2x2 picture with a see-through top-right pixel.
    fn blue_art() -> SpriteArt {
        let mut a = SpriteArt::new("blue", 2, 2);
        a.palette = vec![Rgb(0, 0, 255)];
        a.frames[0].px = vec![Some(0), None, Some(0), Some(0)];
        a
    }

    #[test]
    fn a_picture_replaces_the_built_in_art_in_both_rasterizers() {
        use crate::raster::TriRenderer;
        let l = grey_hall(|l| l);
        let cam = Camera::new(Vec2::new(2.5, 2.5), 0.0, 66.0);
        let barrel = Sprite::new(SpriteKind::Barrel, Vec2::new(4.0, 2.5));
        let art = [(SpriteKind::Barrel, blue_art())];
        let blue_px = |fb: &Framebuffer| (0..60).flat_map(|y| (0..80).map(move |x| (x, y))).filter(|&(x, y)| { let c = fb.get(x, y); c.2 > 60 && c.0 == 0 && c.1 == 0 }).count();

        let mut fb = Framebuffer::new(80, 60);
        Renderer::new(&l, Lighting::default()).render(&mut fb, &l, &cam, &[&barrel], &[]);
        assert_eq!(blue_px(&fb), 0, "built-in barrel is brown");
        let mut fb = Framebuffer::new(80, 60);
        Renderer::new(&l, Lighting::default()).with_art(&art).render(&mut fb, &l, &cam, &[&barrel], &[]);
        let n = blue_px(&fb);
        assert!(n > 20, "the blue picture is drawn: {n}");
        // The see-through quarter stays see-through: fewer blue pixels than the whole sprite box.
        let (sw, sh) = SpriteKind::Barrel.size();
        let rect = sprite_screen_rect(&cam, &barrel, 0.0, 80, 60).unwrap();
        let full = ((rect.2 - rect.0) * (rect.3 - rect.1)) as usize;
        assert!(n < full * 85 / 100 && n > full * 6 / 10, "blue {n} of box {full} ({sw}x{sh})");

        let mut fb = Framebuffer::new(80, 60);
        let view = View { pos: Vec2::new(2.5, 2.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
        TriRenderer::new(&l, Lighting::default()).with_art(&art).render(&mut fb, &l, &view, &[&barrel], &[]);
        assert!(blue_px(&fb) > 20, "the triangle rasterizer draws it too");
    }

    #[test]
    fn hud_icons_and_textures_use_the_picture_size() {
        let t = SpriteTexture::from_art(&blue_art(), 0);
        assert_eq!(t.size(), (2, 2));
        assert_eq!(t.sample(0.1, 0.1), Some(Rgb(0, 0, 255)));
        assert_eq!(t.sample(0.9, 0.1), None);
        assert_eq!(t.sample(1.0, 1.0), Some(Rgb(0, 0, 255)), "u=v=1 does not run off the end");
        assert_eq!(SpriteKind::Barrel.bake().size(), (64, 64));
    }

    /// Two 1x1 frames, 100 ms each: pure blue, then pure red.
    fn blink_art() -> SpriteArt {
        let mut a = SpriteArt::new("blink", 1, 1);
        a.palette = vec![Rgb(0, 0, 255), Rgb(255, 0, 0)];
        a.frames[0].px = vec![Some(0)];
        a.add_frame(0, false);
        a.frames[1].px = vec![Some(1)];
        a
    }

    #[test]
    fn textures_pick_frames_by_time_and_idle_tag_selects_the_loop() {
        let a = blink_art();
        let t = SpriteTexture::animated(&a);
        assert_eq!(t.frame_count(), 2);
        assert_eq!((t.frame_at(0.0), t.frame_at(99.0), t.frame_at(100.0), t.frame_at(199.0), t.frame_at(200.0)), (0, 0, 1, 1, 0), "loops");
        assert_eq!(t.frame_at(-1.0), 1, "negative time wraps instead of panicking");
        assert_eq!(t.sample_frame(0.5, 0.5, 1), Some(Rgb(255, 0, 0)));
        assert_eq!(t.sample(0.5, 0.5), Some(Rgb(0, 0, 255)), "sample is the first frame");
        // uneven lengths
        let mut b = blink_art();
        b.frames[0].ms = 300;
        let t = SpriteTexture::animated(&b);
        assert_eq!((t.frame_at(299.0), t.frame_at(300.0), t.frame_at(399.0), t.frame_at(400.0)), (0, 1, 1, 0));
        // an `idle` tag picks its frames; a one-frame tag is a still picture
        let mut c = blink_art();
        c.add_frame(1, true);
        c.tags.push(crate::art::Tag { name: "idle".into(), first: 1, last: 2 });
        let t = SpriteTexture::animated(&c);
        assert_eq!(t.frame_count(), 2);
        assert_eq!(t.sample(0.5, 0.5), Some(Rgb(255, 0, 0)), "the loop starts at the tag's first frame");
        c.tags[0].last = 1;
        assert_eq!(SpriteTexture::animated(&c).frame_count(), 1);
        assert_eq!(SpriteTexture::animated(&SpriteArt::new("x", 2, 2)).frame_count(), 1);
    }

    #[test]
    fn animated_sprites_change_on_screen_as_the_clock_runs_in_both_rasterizers() {
        use crate::raster::TriRenderer;
        use crate::render::Rasterizer;
        let l = grey_hall(|l| l);
        let barrel = Sprite::new(SpriteKind::Barrel, Vec2::new(4.0, 2.5));
        let art = [(SpriteKind::Barrel, blink_art())];
        let view = View { pos: Vec2::new(2.5, 2.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
        let dominant = |fb: &Framebuffer| {
            let (mut blue, mut red) = (0, 0);
            for y in 0..60 {
                for x in 0..80 {
                    let c = fb.get(x, y);
                    blue += usize::from(c.2 > 60 && c.0 == 0 && c.1 == 0);
                    red += usize::from(c.0 > 60 && c.1 == 0 && c.2 == 0);
                }
            }
            (blue > 20, red > 20)
        };
        let mut rasterizers: Vec<Box<dyn Rasterizer>> = vec![
            Box::new(Renderer::new(&l, Lighting::default()).with_art(&art)),
            Box::new(TriRenderer::new(&l, Lighting::default()).with_art(&art)),
        ];
        for r in &mut rasterizers {
            let (mut saw_blue, mut saw_red) = (false, false);
            for step in 0..24 {
                r.set_time(step as f64 * 0.05); // 1.2 s: more than a whole 200 ms loop, at any phase
                let mut fb = Framebuffer::new(80, 60);
                r.render(&mut fb, &l, &view, &[&barrel], &[]);
                let (b, rd) = dominant(&fb);
                assert!(!(b && rd), "{}: one frame at a time", r.name());
                saw_blue |= b;
                saw_red |= rd;
            }
            assert!(saw_blue && saw_red, "{}: both frames were shown over time", r.name());
        }
    }
}
