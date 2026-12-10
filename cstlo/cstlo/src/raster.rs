//! The triangle rasterizer: a second, interchangeable way to draw a level.
//!
//! The raycaster (`render::Renderer`) draws one vertical strip per screen column and can only
//! look straight ahead. This one turns the same [`Level`] into textured quads (floors, ceilings,
//! walls, step risers, door panels), projects them with a perspective camera that can **pitch**,
//! and fills the triangles with a depth buffer. Because it has a real camera it suits a
//! third-person view, where the camera sits behind and above the player and looks down.
//!
//! Both implement [`Rasterizer`]; a [`World`](crate::world::World) selects exactly one with
//! [`World::rasterizer`](crate::world::World::rasterizer). The rest of the engine (game logic, HUD,
//! lock-on) only talks to the trait.
//!
//! ## Pipeline per frame
//!
//! 1. **See-not.** A fan of rays walks the grid from the camera and marks every tile it crosses.
//!    Only quads belonging to marked tiles are considered; a room behind a wall costs nothing.
//! 2. **Cull.** Quads facing away from the eye, and quads wholly outside the view, are dropped.
//! 3. **Clip + set up.** Survivors are clipped against the near plane and become screen-space
//!    triangles with their perspective-correct (`u/z`, `v/z`, `1/z`) gradients worked out once.
//! 4. **Fill.** The screen is cut into horizontal bands (one per worker thread). Each band fills
//!    every triangle row by row from an exact left/right span (no bounding-box waste), picking a
//!    mip level from the texture gradient, applying distance light and fog, and depth-testing.
//! 5. **Sprites** are screen-aligned billboards depth-tested against the same buffer.

use crate::art::SpriteArt;
use crate::color::Rgb;
use crate::level::Level;
use crate::material::{Texture, TEX};
use crate::quality::{LightTable, Quality, RenderStats};
use crate::render::{bake_sprites, surface, Framebuffer, Rasterizer, SurfaceIds, View, Window};
use crate::sprite::{Sprite, SpriteKind, SpriteTexture};
use crate::world::Lighting;
use std::collections::HashMap;

const NEAR: f64 = 0.05;

/// A flat four-cornered face with texture coordinates.
#[derive(Clone, Copy, Debug)]
struct Quad {
    p: [[f64; 3]; 4],
    uv: [[f64; 2]; 4],
    tex: u16,
    /// Brightness multiplier for this face's orientation (north/south faces are darker).
    k: f32,
    /// Unit normal, pointing at the side the face can be seen from (`None`: visible from both,
    /// like a door panel).
    n: Option<[f64; 3]>,
}

/// A vertex in camera space (x right, y up, z forward) with texture coordinates.
#[derive(Clone, Copy, Debug, Default)]
struct CamVert {
    p: [f64; 3],
    uv: [f64; 2],
}

/// A screen-space triangle, ready to fill.
#[derive(Clone, Copy, Debug)]
struct Tri {
    tex: u16,
    /// Surface id (see [`surface`]).
    id: u16,
    k: f32,
    min_x: usize,
    max_x: usize,
    min_y: usize,
    max_y: usize,
    /// Barycentric weights as planes in pixel coordinates: `w_i = a*px + b*py + c`.
    w: [[f64; 3]; 3],
    /// `1/z`, `u/z`, `v/z` as planes `A*px + B*py + C`.
    iz: [f64; 3],
    uz: [f64; 3],
    vz: [f64; 3],
}

pub struct TriRenderer {
    textures: Vec<Texture>,
    sprite_tex: HashMap<SpriteKind, SpriteTexture>,
    lut: LightTable,
    quality: Quality,
    threads: usize,
    far: f64,
    /// Game time in seconds, for animated sprite pictures.
    clock: f64,
    quads: Vec<Quad>,
    /// For each tile (y * width + x): the range of `quads` that belong to it.
    tile_quads: Vec<(u32, u32)>,
    ceil_z: f64,
    depth: Vec<f32>,
    /// Surface id of every pixel of the last full frame, and that frame's size.
    ids: Vec<u16>,
    last_size: (usize, usize),
    tris: Vec<Tri>,
    seen: Vec<u32>,
    stamp: u32,
    visible: Vec<u32>,
    stats: RenderStats,
}

/// The basis of a [`View`]: eye position and the unit vectors right / up / forward.
struct Basis {
    eye: [f64; 3],
    right: [f64; 3],
    up: [f64; 3],
    fwd: [f64; 3],
    focal: f64,
    cx: f64,
    cy: f64,
    /// Half-extent of the view at depth 1: `x/z` and `y/z` limits.
    tan_x: f64,
    tan_y: f64,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Basis {
    fn new(view: &View, w: usize, h: usize) -> Basis {
        let (sy, cy) = view.yaw.sin_cos();
        let (sp, cp) = view.pitch.sin_cos();
        let tan_x = (view.fov_deg.to_radians() * 0.5).tan();
        let focal = (w as f64 * 0.5) / tan_x;
        Basis {
            eye: [view.pos.x, view.pos.y, view.z],
            right: [-sy, cy, 0.0],
            up: [-sp * cy, -sp * sy, cp],
            fwd: [cp * cy, cp * sy, sp],
            focal,
            cx: w as f64 * 0.5,
            cy: h as f64 * 0.5,
            tan_x,
            tan_y: (h as f64 * 0.5) / focal,
        }
    }

    /// World point -> (x right, y up, z depth).
    fn to_cam(&self, p: [f64; 3]) -> [f64; 3] {
        let r = [p[0] - self.eye[0], p[1] - self.eye[1], p[2] - self.eye[2]];
        [dot(r, self.right), dot(r, self.up), dot(r, self.fwd)]
    }

    /// Camera-space point -> pixel (x, y).
    fn screen(&self, c: [f64; 3]) -> (f64, f64) {
        (self.cx + self.focal * c[0] / c[2], self.cy - self.focal * c[1] / c[2])
    }
}

impl TriRenderer {
    pub fn new(level: &Level, lighting: Lighting) -> Self {
        let textures = level.palette().iter().map(|m| m.bake()).collect();
        let sprite_tex = bake_sprites(level);
        let reach = (level.width() as f64).hypot(level.height() as f64) + 4.0;
        let lut = LightTable::new(&lighting, reach);
        let mut r = TriRenderer {
            textures,
            sprite_tex,
            far: lut.far(),
            lut,
            quality: Quality::new(),
            threads: 1,
            quads: Vec::new(),
            tile_quads: Vec::new(),
            ceil_z: level.ceiling_z(),
            depth: Vec::new(),
            ids: Vec::new(),
            last_size: (0, 0),
            tris: Vec::new(),
            seen: Vec::new(),
            stamp: 0,
            visible: Vec::new(),
            stats: RenderStats::default(),
            clock: 0.0,
        };
        r.build(level);
        r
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

    /// Turn the tile grid into quads, grouped by tile so a tile's quads can be found (or skipped) at once.
    fn build(&mut self, level: &Level) {
        let ceil_z = level.ceiling_z();
        let (w, h) = (level.width() as i32, level.height() as i32);
        let is_door = |x: i32, y: i32| level.door_index(x, y).is_some();
        let open = |x: i32, y: i32| level.tile(x, y).map_or(false, |t| t.wall == 0 || is_door(x, y));
        let mut q = Vec::new();
        let mut ranges = vec![(0u32, 0u32); (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                if !open(x, y) {
                    continue;
                }
                let start = q.len() as u32;
                let t = *level.tile(x, y).unwrap();
                let fh = t.height as f64;
                let (x0, y0, x1, y1) = (x as f64, y as f64, x as f64 + 1.0, y as f64 + 1.0);
                // Floor and ceiling use world coordinates as texture coordinates (the texture tiles).
                q.push(Quad { p: [[x0, y0, fh], [x1, y0, fh], [x1, y1, fh], [x0, y1, fh]], uv: [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], tex: t.floor, k: 1.0, n: Some([0.0, 0.0, 1.0]) });
                q.push(Quad { p: [[x0, y0, ceil_z], [x1, y0, ceil_z], [x1, y1, ceil_z], [x0, y1, ceil_z]], uv: [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], tex: t.ceil, k: 1.0, n: Some([0.0, 0.0, -1.0]) });
                // The four sides: (dx, dy) of the neighbour.
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    let (lo, hi, tex, n) = if open(nx, ny) {
                        let nh = level.tile(nx, ny).unwrap().height as f64;
                        if nh >= fh - 1e-9 {
                            continue; // not lower: the neighbour draws its own riser if needed
                        }
                        (nh, fh, t.floor, [dx as f64, dy as f64, 0.0]) // a step face, seen from the lower side
                    } else {
                        (fh, ceil_z, level.wall_at(nx, ny), [-dx as f64, -dy as f64, 0.0]) // a wall, seen from in here
                    };
                    // Corners of the shared edge, and which axis the face runs along.
                    let (a, b, along_x) = match (dx, dy) {
                        (1, 0) => ((x1, y0), (x1, y1), false),
                        (-1, 0) => ((x0, y1), (x0, y0), false),
                        (0, 1) => ((x1, y1), (x0, y1), true),
                        _ => ((x0, y0), (x1, y0), true),
                    };
                    let (ua, ub) = if along_x { (a.0, b.0) } else { (a.1, b.1) };
                    // Textures hang from the ceiling and repeat every 1.0 of height (as in the raycaster).
                    let (va, vb) = (ceil_z - lo, ceil_z - hi);
                    let tex = if (tex as usize) < self.textures.len() { tex } else { 0 };
                    let k = if along_x { 0.72 } else { 1.0 };
                    q.push(Quad { p: [[a.0, a.1, lo], [b.0, b.1, lo], [b.0, b.1, hi], [a.0, a.1, hi]], uv: [[ua, va], [ub, va], [ub, vb], [ua, vb]], tex, k, n: Some(n) });
                }
                ranges[(y * w + x) as usize] = (start, q.len() as u32);
            }
        }
        self.quads = q;
        self.tile_quads = ranges;
    }


    /// Steps 1-3 of the pipeline for a (virtual) frame of `w` x `h`: find the visible tiles, cull, clip,
    /// and set up the screen-space triangles. Returns them with how many quads were drawn and existed.
    fn build_tris(&mut self, level: &Level, view: &View, doors: &[f64], basis: &Basis, w: usize, h: usize) -> (Vec<Tri>, usize, usize) {
        let cull = self.quality.cull;
        let mut tris = std::mem::take(&mut self.tris);
        tris.clear();
        let door_quads = self.door_quads(level, doors);
        let mut drawn = 0usize;
        let total = self.quads.len() + door_quads.len();
        if cull {
            self.gather_visible(level, view, basis, doors);
            let eye = basis.eye;
            for &t in &self.visible {
                let (a, z) = self.tile_quads[t as usize];
                for q in &self.quads[a as usize..z as usize] {
                    if let Some(n) = q.n {
                        // Facing away from the eye: it can only be seen from behind.
                        let p = q.p[0];
                        if n[0] * (eye[0] - p[0]) + n[1] * (eye[1] - p[1]) + n[2] * (eye[2] - p[2]) <= 1e-9 {
                            continue;
                        }
                    }
                    drawn += setup_quad(&self.textures, basis, q, w, h, &mut tris) as usize;
                }
            }
        } else {
            for q in &self.quads {
                drawn += setup_quad(&self.textures, basis, q, w, h, &mut tris) as usize;
            }
        }
        for q in &door_quads {
            drawn += setup_quad(&self.textures, basis, q, w, h, &mut tris) as usize;
        }
        (tris, drawn, total)
    }

    fn door_quads(&self, level: &Level, doors: &[f64]) -> Vec<Quad> {
        let mut out = Vec::new();
        for (d, def) in level.doors().iter().enumerate() {
            let open = doors.get(d).copied().unwrap_or(0.0).clamp(0.0, 1.0);
            let visible = 1.0 - open;
            if visible <= 1e-6 {
                continue;
            }
            let fh = level.floor_height(def.x, def.y);
            let (x, y) = (def.x as f64, def.y as f64);
            let ceil_z = self.ceil_z;
            let (va, vb) = (ceil_z - fh, 0.0);
            let tex = def.material.min(self.textures.len().saturating_sub(1) as u16);
            // The panel covers `along` in 0..(1 - open) of the tile and shows texture u = along + open.
            let quad = if level.door_along_x(d) {
                Quad { p: [[x, y + 0.5, fh], [x + visible, y + 0.5, fh], [x + visible, y + 0.5, ceil_z], [x, y + 0.5, ceil_z]], uv: [[open, va], [1.0, va], [1.0, vb], [open, vb]], tex, k: 0.72, n: None }
            } else {
                Quad { p: [[x + 0.5, y, fh], [x + 0.5, y + visible, fh], [x + 0.5, y + visible, ceil_z], [x + 0.5, y, ceil_z]], uv: [[open, va], [1.0, va], [1.0, vb], [open, vb]], tex, k: 1.0, n: None }
            };
            out.push(quad);
        }
        out
    }

    /// Fan rays out from the camera over everything the view could show, marking each tile they
    /// cross. Walls and shut doors stop a ray, so whatever is behind them is never marked.
    fn gather_visible(&mut self, level: &Level, view: &View, b: &Basis, doors: &[f64]) {
        let lw = level.width();
        let tiles = lw * level.height();
        if self.seen.len() != tiles {
            self.seen = vec![0; tiles];
            self.stamp = 0;
        }
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.seen.iter_mut().for_each(|s| *s = 0);
            self.stamp = 1;
        }
        self.visible.clear();

        // The plan-view angle of every screen corner ray. Looking steeply up or down makes the view
        // wrap around the vertical, so the fan covers the whole circle.
        let (sp, cp) = view.pitch.sin_cos();
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut full = false;
        for sx in [-1.0, 1.0] {
            for sy in [-1.0, 1.0] {
                let (x, y) = (sx * b.tan_x, sy * b.tan_y);
                let f = cp - sp * y;
                if f <= 0.02 {
                    full = true;
                }
                let a = x.atan2(f.max(1e-6));
                lo = lo.min(a);
                hi = hi.max(a);
            }
        }
        let reach = self.far.min(self.quality.draw_distance).min((level.width() as f64).hypot(level.height() as f64) + 2.0);
        let step = (0.4 / reach.max(2.0)).min(0.05);
        let (lo, hi) = if full { (-std::f64::consts::PI, std::f64::consts::PI) } else { (lo - step * 2.0, hi + step * 2.0) };
        let n = (((hi - lo) / step).ceil() as usize + 1).min(8192);
        let origin = view.pos;
        let (seen, visible, stamp) = (&mut self.seen, &mut self.visible, self.stamp);
        for i in 0..n {
            let a = view.yaw + lo + (hi - lo) * i as f64 / (n - 1).max(1) as f64;
            let dir = crate::math::Vec2::new(a.cos(), a.sin());
            crate::raycast::walk(level, origin, dir, doors, |span| {
                if span.enter > reach {
                    return false;
                }
                let (tx, ty) = span.tile;
                if tx >= 0 && ty >= 0 && (tx as usize) < lw {
                    let idx = ty as usize * lw + tx as usize;
                    if idx < tiles && seen[idx] != stamp {
                        seen[idx] = stamp;
                        visible.push(idx as u32);
                    }
                }
                true
            });
        }
    }
}

/// Place the billboards that can show: in front of the camera, within range, big enough to
/// see, on screen and in (or beside) a tile some ray reached.
#[allow(clippy::too_many_arguments)]
fn place_sprites<'a>(sprite_tex: &'a HashMap<SpriteKind, SpriteTexture>, clock: f64, seen: &[u32], stamp: u32, far: f64, level: &Level, b: &Basis, sprites: &[&Sprite], w: usize, h: usize, cull: bool) -> Vec<Billboard<'a>> {
    let (lw, lh) = (level.width() as i32, level.height() as i32);
    let is_seen = |x: i32, y: i32| x >= 0 && y >= 0 && x < lw && y < lh && seen[(y * lw + x) as usize] == stamp;
    let mut order: Vec<(f64, &Sprite)> = sprites
        .iter()
        .map(|s| (b.to_cam([s.pos.x, s.pos.y, level.floor_at(s.pos) + 0.3])[2], *s))
        .filter(|(d, _)| *d > NEAR && *d <= far)
        .collect();
    order.sort_by(|a, c| c.0.total_cmp(&a.0));
    let mut out = Vec::with_capacity(order.len());
    for (_, s) in order {
        let Some((l, t, r, bt, depth)) = sprite_rect_basis(b, s, level.floor_at(s.pos)) else { continue };
        let Some(tex) = sprite_tex.get(&s.kind) else { continue };
        let (x0, x1) = (l.floor().max(0.0) as usize, (r.ceil().max(0.0) as usize).min(w));
        let (y0, y1) = (t.floor().max(0.0) as usize, (bt.ceil().max(0.0) as usize).min(h));
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        if cull {
            if (r - l) < 0.35 || (bt - t) < 0.35 {
                continue;
            }
            let (tx, ty) = (s.pos.x.floor() as i32, s.pos.y.floor() as i32);
            let mut near = false;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    near |= is_seen(tx + dx, ty + dy);
                }
            }
            if !near {
                continue;
            }
        }
        let frame = tex.frame_at(crate::sprite::anim_time_ms(clock, s.pos));
        let id = surface::id(surface::SPRITE, 0, out.len() as u16 + 1);
        out.push(Billboard { tex, frame, id, depth, l, t, pw: (r - l).max(1e-6), ph: (bt - t).max(1e-6), x0, x1, y0, y1 });
    }
    out
}

/// A sprite placed on screen.
struct Billboard<'a> {
    tex: &'a SpriteTexture,
    frame: usize,
    id: u16,
    depth: f64,
    l: f64,
    t: f64,
    pw: f64,
    ph: f64,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
}

/// Move a quad into camera space, clip it to the near plane, and append its screen-space
/// triangles to `out`. Returns whether anything of it can be on screen.
fn setup_quad(textures: &[Texture], b: &Basis, quad: &Quad, w: usize, h: usize, out: &mut Vec<Tri>) -> bool {
    let mut poly = [CamVert::default(); 4];
    let (mut all_left, mut all_right, mut all_above, mut all_below, mut all_near) = (true, true, true, true, true);
    for i in 0..4 {
        let p = b.to_cam(quad.p[i]);
        poly[i] = CamVert { p, uv: quad.uv[i] };
        all_near &= p[2] < NEAR;
        all_left &= p[0] < -b.tan_x * p[2];
        all_right &= p[0] > b.tan_x * p[2];
        all_above &= p[1] > b.tan_y * p[2];
        all_below &= p[1] < -b.tan_y * p[2];
    }
    if all_near || all_left || all_right || all_above || all_below {
        return false; // wholly outside the view frustum
    }
    // Near-plane clip (Sutherland-Hodgman against z = NEAR): a quad gains at most one vertex.
    let mut clipped = [CamVert::default(); 6];
    let mut n = 0;
    for i in 0..4 {
        let (a, c) = (poly[i], poly[(i + 1) % 4]);
        let (ia, ic) = (a.p[2] >= NEAR, c.p[2] >= NEAR);
        if ia {
            clipped[n] = a;
            n += 1;
        }
        if ia != ic {
            let t = (NEAR - a.p[2]) / (c.p[2] - a.p[2]);
            clipped[n] = CamVert {
                p: [a.p[0] + (c.p[0] - a.p[0]) * t, a.p[1] + (c.p[1] - a.p[1]) * t, NEAR],
                uv: [a.uv[0] + (c.uv[0] - a.uv[0]) * t, a.uv[1] + (c.uv[1] - a.uv[1]) * t],
            };
            n += 1;
        }
    }
    if n < 3 {
        return false;
    }
    let tex = (quad.tex as usize).min(textures.len() - 1) as u16;
    let before = out.len();
    let id = match quad.n {
        None => surface::id(surface::DOOR, 0, tex),
        Some(n) if n[2] > 0.5 => surface::id(surface::FLOOR, 0, tex),
        Some(n) if n[2] < -0.5 => surface::id(surface::CEILING, 0, tex),
        Some(n) => surface::id(surface::WALL, (n[1].abs() > 0.5) as u16, tex),
    };
    for i in 1..n - 1 {
        if let Some(t) = setup_triangle(b, [clipped[0], clipped[i], clipped[i + 1]], tex, id, quad.k, w, h) {
            out.push(t);
        }
    }
    out.len() > before
}

fn setup_triangle(b: &Basis, tri: [CamVert; 3], tex: u16, id: u16, k: f32, w: usize, h: usize) -> Option<Tri> {
    let s: [(f64, f64); 3] = [b.screen(tri[0].p), b.screen(tri[1].p), b.screen(tri[2].p)];
    let area = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
    if area.abs() < 1e-9 {
        return None;
    }
    let min_x = s.iter().map(|p| p.0).fold(f64::INFINITY, f64::min).floor().max(0.0) as usize;
    let max_x = (s.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max).ceil().max(0.0) as usize).min(w);
    let min_y = s.iter().map(|p| p.1).fold(f64::INFINITY, f64::min).floor().max(0.0) as usize;
    let max_y = (s.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max).ceil().max(0.0) as usize).min(h);
    if min_x >= max_x || min_y >= max_y {
        return None;
    }
    let inv = 1.0 / area;
    // w_i = a*px + b*py + c, from the edge functions.
    let a0 = (s[1].1 - s[2].1) * inv;
    let b0 = (s[2].0 - s[1].0) * inv;
    let c0 = (s[1].0 * s[2].1 - s[2].0 * s[1].1) * inv;
    let a1 = (s[2].1 - s[0].1) * inv;
    let b1 = (s[0].0 - s[2].0) * inv;
    let c1 = (s[2].0 * s[0].1 - s[0].0 * s[2].1) * inv;
    let w = [[a0, b0, c0], [a1, b1, c1], [-a0 - a1, -b0 - b1, 1.0 - c0 - c1]];
    let iz = [1.0 / tri[0].p[2], 1.0 / tri[1].p[2], 1.0 / tri[2].p[2]];
    let plane = |v: [f64; 3]| -> [f64; 3] {
        let comb = |j: usize| w[0][j] * v[0] + w[1][j] * v[1] + w[2][j] * v[2];
        [comb(0), comb(1), comb(2)]
    };
    let uz = [tri[0].uv[0] * iz[0], tri[1].uv[0] * iz[1], tri[2].uv[0] * iz[2]];
    let vz = [tri[0].uv[1] * iz[0], tri[1].uv[1] * iz[1], tri[2].uv[1] * iz[2]];
    Some(Tri { tex, id, k, min_x, max_x, min_y, max_y, w, iz: plane(iz), uz: plane(uz), vz: plane(vz) })
}

/// `P > T^4` thresholds for the mip levels: P is (texels per pixel)^4, so these are 1.5, 3, 6 and 12.
const MIP_P: [f64; 4] = [5.0625, 81.0, 1296.0, 20736.0];

/// Fill the rows `y0..y0 + rows` of `tri` into the band's slices. `px` and `dep` hold exactly those rows.
#[allow(clippy::too_many_arguments)]
fn fill_triangle(tri: &Tri, tex: &Texture, lut: &LightTable, lod: bool, w: usize, x0: usize, y0: usize, rows: usize, px: &mut [Rgb], dep: &mut [f32], ids: &mut [u16]) {
    const E: f64 = -1e-7;
    let ya = tri.min_y.max(y0);
    let yb = tri.max_y.min(y0 + rows);
    let tex_px4 = (TEX as f64).powi(4);
    let want_ids = !ids.is_empty();
    for y in ya..yb {
        let py = y as f64 + 0.5;
        // The span of pixel centres where all three weights are >= E.
        let (mut lo, mut hi) = (tri.min_x as f64 + 0.5 - 1.0, tri.max_x as f64 + 0.5);
        let mut empty = false;
        for wi in &tri.w {
            let r = wi[1] * py + wi[2] - E;
            if wi[0] > 1e-12 {
                lo = lo.max(-r / wi[0]);
            } else if wi[0] < -1e-12 {
                hi = hi.min(-r / wi[0]);
            } else if r < 0.0 {
                empty = true;
            }
        }
        if empty || lo > hi {
            continue;
        }
        let xs = ((lo - 0.5).ceil().max(tri.min_x.max(x0) as f64)) as usize;
        let xe = (((hi - 0.5).floor() + 1.0).min(tri.max_x.min(x0 + w) as f64)).max(0.0) as usize;
        if xs >= xe {
            continue;
        }
        let pxs = xs as f64 + 0.5;
        let mut iz = tri.iz[0] * pxs + tri.iz[1] * py + tri.iz[2];
        let mut uz = tri.uz[0] * pxs + tri.uz[1] * py + tri.uz[2];
        let mut vz = tri.vz[0] * pxs + tri.vz[1] * py + tri.vz[2];
        let row = (y - y0) * w;
        for x in xs..xe {
            if iz > 0.0 {
                let z = 1.0 / iz;
                let zf = z as f32;
                let di = row + (x - x0);
                if zf < dep[di] {
                    dep[di] = zf;
                    if want_ids {
                        ids[di] = tri.id;
                    }
                    let (u, v) = ((uz * z).max(0.0), (vz * z).max(0.0));
                    let level = if lod {
                        // Texel footprint from the gradient of (u, v): the geometric mean of the
                        // two screen axes, compared in the fourth power so no square roots are needed.
                        let (dux, dvx) = ((tri.uz[0] - u * tri.iz[0]) * z, (tri.vz[0] - v * tri.iz[0]) * z);
                        let (duy, dvy) = ((tri.uz[1] - u * tri.iz[1]) * z, (tri.vz[1] - v * tri.iz[1]) * z);
                        let p = (dux * dux + dvx * dvx) * (duy * duy + dvy * dvy) * tex_px4;
                        if p < MIP_P[0] { 0 } else if p < MIP_P[1] { 1 } else if p < MIP_P[2] { 2 } else if p < MIP_P[3] { 3 } else { 4 }
                    } else {
                        0
                    };
                    px[di] = lut.apply(tex.sample_mip(u, v, level), z, tri.k);
                }
            }
            iz += tri.iz[0];
            uz += tri.uz[0];
            vz += tri.vz[0];
        }
    }
}

/// Draw the rows `y0..y0 + rows` of a billboard.
fn fill_billboard(s: &Billboard, lut: &LightTable, w: usize, x0: usize, y0: usize, rows: usize, px: &mut [Rgb], dep: &[f32], ids: &mut [u16]) {
    let ya = s.y0.max(y0);
    let yb = s.y1.min(y0 + rows);
    for y in ya..yb {
        let v = (y as f64 + 0.5 - s.t) / s.ph;
        for x in s.x0.max(x0)..s.x1.min(x0 + w) {
            let di = (y - y0) * w + (x - x0);
            if s.depth as f32 >= dep[di] {
                continue;
            }
            let u = (x as f64 + 0.5 - s.l) / s.pw;
            if let Some(c) = s.tex.sample_frame(u, v, s.frame) {
                px[di] = lut.apply(c, s.depth, 1.0);
                if !ids.is_empty() {
                    ids[di] = s.id;
                }
            }
        }
    }
}

/// Screen rectangle (left, top, right, bottom, depth) of a billboard, with the base resting on `floor`.
fn sprite_rect_basis(b: &Basis, s: &Sprite, floor: f64) -> Option<(f64, f64, f64, f64, f64)> {
    let (sw, sh) = s.kind.size();
    let (sw, sh) = (sw * s.scale, sh * s.scale);
    let base = floor + s.kind.elevation() + s.lift;
    let bottom = b.to_cam([s.pos.x, s.pos.y, base]);
    let top = b.to_cam([s.pos.x, s.pos.y, base + sh]);
    let depth = (bottom[2] + top[2]) * 0.5;
    if bottom[2] <= NEAR || top[2] <= NEAR {
        return None;
    }
    let (cx, by) = b.screen(bottom);
    let (_, ty) = b.screen(top);
    let pw = b.focal * sw / depth;
    Some((cx - pw * 0.5, ty, cx + pw * 0.5, by, depth))
}

impl Rasterizer for TriRenderer {
    fn name(&self) -> &'static str {
        "triangles"
    }

    fn configure(&mut self, q: &Quality) {
        self.quality = *q;
        self.threads = q.thread_count();
        self.far = self.lut.far().min(q.draw_distance);
    }

    fn stats(&self) -> RenderStats {
        self.stats
    }

    fn set_time(&mut self, seconds: f64) {
        self.clock = seconds;
    }

    fn render(&mut self, fb: &mut Framebuffer, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64]) {
        let (w, h) = (fb.width(), fb.height());
        if w == 0 || h == 0 {
            return;
        }
        self.depth.resize(w * h, f32::INFINITY);
        self.ids.resize(w * h, 0);
        let basis = Basis::new(view, w, h);
        let cull = self.quality.cull;

        // ---- 1-3: decide what to draw, and turn it into triangles.
        let (tris, drawn, total) = self.build_tris(level, view, doors, &basis, w, h);
        let billboards = place_sprites(&self.sprite_tex, self.clock, &self.seen, self.stamp, self.far.min(self.quality.draw_distance), level, &basis, sprites, w, h, cull);
        let stats = RenderStats {
            tiles_visible: if cull { self.visible.len() } else { level.width() * level.height() },
            quads_total: total,
            quads_drawn: drawn,
            sprites_total: sprites.len(),
            sprites_drawn: billboards.len(),
            ..RenderStats::default()
        };

        // ---- 4-5: fill, in horizontal bands (one per thread). Sky first: whatever no triangle
        // covers is the fog colour, or a dark void.
        let bg = if self.lut.far().is_finite() { self.lut.background() } else { Rgb(8, 8, 12) };
        let threads = if w * h < 8192 { 1 } else { self.threads.clamp(1, h) };
        let rows_per = (h + threads - 1) / threads;
        let (textures, lut, lod) = (&self.textures, &self.lut, self.quality.lod);
        let (tris_ref, bb) = (&tris, &billboards);
        let band = |i: usize, px: &mut [Rgb], dep: &mut [f32], ids: &mut [u16]| {
            let y0 = i * rows_per;
            let rows = px.len() / w;
            px.fill(bg);
            dep.fill(f32::INFINITY);
            ids.fill(surface::NONE);
            for t in tris_ref.iter() {
                if t.max_y <= y0 || t.min_y >= y0 + rows {
                    continue;
                }
                fill_triangle(t, &textures[t.tex as usize], lut, lod, w, 0, y0, rows, px, dep, ids);
            }
            for s in bb.iter() {
                fill_billboard(s, lut, w, 0, y0, rows, px, dep, ids);
            }
        };
        let (pixels, depth, ids) = (fb.pixels_mut(), &mut self.depth[..w * h], &mut self.ids[..w * h]);
        if threads == 1 {
            band(0, pixels, depth, ids);
        } else {
            std::thread::scope(|s| {
                let mut jobs = pixels.chunks_mut(rows_per * w).zip(depth.chunks_mut(rows_per * w)).zip(ids.chunks_mut(rows_per * w)).enumerate();
                let first = jobs.next();
                for (i, ((p, d), n)) in jobs {
                    let band = &band;
                    s.spawn(move || band(i, p, d, n));
                }
                if let Some((i, ((p, d), n))) = first {
                    band(i, p, d, n);
                }
            });
        }
        self.last_size = (w, h);
        drop(billboards);
        self.stats = stats;
        self.tris = tris;
    }

    fn surface_ids(&self) -> Option<SurfaceIds<'_>> {
        let (w, h) = self.last_size;
        (w > 0 && self.ids.len() >= w * h).then(|| SurfaceIds { w, h, ids: &self.ids[..w * h], depth: &self.depth[..w * h], column_major: false })
    }

    fn render_windows(&mut self, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64], full: (usize, usize), windows: &[Window], sink: &mut dyn FnMut(Window, &[Rgb])) {
        let (w, h) = full;
        if w == 0 || h == 0 {
            return;
        }
        // Everything up to the fill is done once for the whole virtual frame; each window then only fills.
        let basis = Basis::new(view, w, h);
        let (tris, _, _) = self.build_tris(level, view, doors, &basis, w, h);
        let billboards = place_sprites(&self.sprite_tex, self.clock, &self.seen, self.stamp, self.far.min(self.quality.draw_distance), level, &basis, sprites, w, h, self.quality.cull);
        let bg = if self.lut.far().is_finite() { self.lut.background() } else { Rgb(8, 8, 12) };
        let (textures, lut, lod) = (&self.textures, &self.lut, self.quality.lod);
        let (tris_ref, bb) = (&tris, &billboards);
        let fill = |win: Window| -> Vec<Rgb> {
            let (x0, y0, ww, wh) = win;
            let mut px = vec![bg; ww * wh];
            let mut dep = vec![f32::INFINITY; ww * wh];
            for t in tris_ref.iter() {
                if t.max_x <= x0 || t.min_x >= x0 + ww || t.max_y <= y0 || t.min_y >= y0 + wh {
                    continue;
                }
                fill_triangle(t, &textures[t.tex as usize], lut, lod, ww, x0, y0, wh, &mut px, &mut dep, &mut []);
            }
            for s in bb.iter() {
                if s.x1 <= x0 || s.x0 >= x0 + ww || s.y1 <= y0 || s.y0 >= y0 + wh {
                    continue;
                }
                fill_billboard(s, lut, ww, x0, y0, wh, &mut px, &dep, &mut []);
            }
            px
        };
        let threads = self.threads.max(1);
        for chunk in windows.chunks(threads * 8) {
            let mut results: Vec<Vec<Rgb>> = vec![Vec::new(); chunk.len()];
            if threads == 1 || chunk.len() == 1 {
                for (win, r) in chunk.iter().zip(results.iter_mut()) {
                    *r = fill(*win);
                }
            } else {
                let per = (chunk.len() + threads - 1) / threads;
                std::thread::scope(|s| {
                    for (ws, rs) in chunk.chunks(per).zip(results.chunks_mut(per)) {
                        let fill = &fill;
                        s.spawn(move || {
                            for (win, r) in ws.iter().zip(rs.iter_mut()) {
                                *r = fill(*win);
                            }
                        });
                    }
                });
            }
            for (win, r) in chunk.iter().zip(&results) {
                sink(*win, r);
            }
        }
        drop(billboards);
        self.tris = tris;
    }

    fn sprite_rect(&self, view: &View, sprite: &Sprite, floor: f64, w: usize, h: usize) -> Option<(f64, f64, f64, f64, f64)> {
        sprite_rect_basis(&Basis::new(view, w, h), sprite, floor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Facing, Room};
    use crate::material::Material;
    use crate::math::Vec2;

    fn hall() -> Level {
        Level::new("t", 20, 9)
            .room(Room::new("Hall", 1, 1, 18, 7).walls(Material::Flat(Rgb(200, 40, 40))).floor(Material::Flat(Rgb(40, 200, 40))).ceiling(Material::Flat(Rgb(40, 40, 200))))
            .spawn(2.5, 4.5, Facing::East)
    }

    fn view(x: f64, pitch: f64) -> View {
        View { pos: Vec2::new(x, 4.5), z: 0.5, yaw: 0.0, pitch, fov_deg: 66.0 }
    }

    fn draw(l: &Level, v: &View) -> Framebuffer {
        let mut fb = Framebuffer::new(80, 60);
        TriRenderer::new(l, Lighting::new().ambient(1.0)).render(&mut fb, l, v, &[], &[]);
        fb
    }

    #[test]
    fn draws_ceiling_wall_and_floor_in_order() {
        let l = hall();
        let fb = draw(&l, &view(2.5, 0.0));
        let (top, mid, bottom) = (fb.get(40, 2), fb.get(40, 30), fb.get(40, 57));
        assert!(top.2 > top.0 && top.2 > top.1, "ceiling is blue: {top:?}");
        assert!(mid.0 > mid.1 && mid.0 > mid.2, "wall is red: {mid:?}");
        assert!(bottom.1 > bottom.0 && bottom.1 > bottom.2, "floor is green: {bottom:?}");
    }

    #[test]
    fn a_nearer_wall_fills_more_of_the_column() {
        let l = hall();
        let rows = |x: f64| {
            let fb = draw(&l, &view(x, 0.0));
            (0..60).filter(|&y| { let c = fb.get(40, y); c.0 > c.1 + 40 && c.0 > c.2 + 40 }).count()
        };
        assert!(rows(14.5) > rows(2.5), "{} vs {}", rows(14.5), rows(2.5));
    }

    #[test]
    fn looking_down_moves_the_horizon_up_the_screen() {
        let l = hall();
        let wall_top = |pitch: f64| {
            let fb = draw(&l, &view(2.5, pitch));
            (0..60).position(|y| { let c = fb.get(40, y); c.0 > c.1 + 40 && c.0 > c.2 + 40 }).unwrap_or(60)
        };
        assert!(wall_top(-0.3) < wall_top(0.0), "{} vs {}", wall_top(-0.3), wall_top(0.0));
    }

    #[test]
    fn a_closed_door_blocks_the_view_and_an_open_one_does_not() {
        let l = Level::new("t", 20, 9)
            .room(Room::new("A", 1, 1, 8, 7).walls(Material::Flat(Rgb(200, 40, 40))))
            .room(Room::new("B", 10, 1, 9, 7).walls(Material::Flat(Rgb(200, 40, 40))))
            .sliding_door(9, 4)
            .spawn(2.5, 4.5, Facing::East);
        let mut r = TriRenderer::new(&l, Lighting::new().ambient(1.0));
        let v = View { pos: Vec2::new(2.5, 4.5), z: 0.5, yaw: 0.0, pitch: 0.0, fov_deg: 66.0 };
        let mut shut = Framebuffer::new(64, 48);
        r.render(&mut shut, &l, &v, &[], &[0.0]);
        let mut open = Framebuffer::new(64, 48);
        r.render(&mut open, &l, &v, &[], &[1.0]);
        assert_ne!(shut.get(32, 24), open.get(32, 24), "the panel hides what is behind it");
    }
}
