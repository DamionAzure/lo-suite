//! Edge-adaptive supersampling: the way the high anti-aliasing levels (x4 ... x256) are actually drawn.
//!
//! Supersampling every pixel at 16x16 means drawing 256 times as many pixels (and holding them in
//! memory) even though almost all of the picture is a flat wall or a smooth floor that one sample
//! already gets right. Only edges and fine texture alias. So:
//!
//! 1. draw the frame once at one sample per pixel;
//! 2. find the 8x8-pixel tiles that contain a *contrast edge* (a pixel that differs noticeably from a
//!    neighbour: wall against floor, sprite against wall, a checkerboard too fine to resolve);
//! 3. draw just those tiles again, at `factor` x `factor` samples per pixel, as windows of a virtual
//!    frame (see [`Rasterizer::render_windows`]), and average the samples down.
//!
//! The result is the same as drawing everything at that rate except in regions whose neighbouring
//! pixels differ by less than the threshold, where aliasing cannot exceed it either. Cost is
//! `1 + edge_fraction * factor²` instead of `factor²`, and memory is one tile, not one huge frame.

use crate::color::Rgb;
use crate::level::Level;
use crate::quality::AaEdges;
use crate::render::{Framebuffer, Rasterizer, SurfaceIds, View, Window};
use crate::sprite::Sprite;

/// Side of a tile, in output pixels.
pub const TILE: usize = 8;

/// How different (sum of the red, green and blue differences) two neighbouring pixels must be for the
/// tile they are in to be redrawn with more samples. Low enough to catch a dark edge against a
/// slightly lighter one, high enough that texture grain and distance shading do not trigger it.
pub const THRESHOLD: i32 = 28;

/// What an adaptive frame did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdaptiveStats {
    pub tiles_total: usize,
    pub tiles_refined: usize,
}

fn contrast(a: Rgb, b: Rgb) -> i32 {
    (a.0 as i32 - b.0 as i32).abs() + (a.1 as i32 - b.1 as i32).abs() + (a.2 as i32 - b.2 as i32).abs()
}

/// Two neighbouring pixels at depths `a` and `b` are on different surfaces if one is this much nearer, relative
/// to the nearer one. (A floor or wall seen at an angle changes depth smoothly, well below this.)
pub const DEPTH_JUMP: f32 = 0.25;

/// The tiles (as `(tile_x, tile_y)`) that contain a *polygon* edge: some pixel has a different surface id from
/// the one to its right or below, or is much nearer or further than it. Texture detail never counts.
pub fn geometry_edge_tiles(s: &SurfaceIds) -> Vec<(usize, usize)> {
    let (w, h) = (s.w, s.h);
    let (tw, th) = ((w + TILE - 1) / TILE, (h + TILE - 1) / TILE);
    let mut flag = vec![false; tw * th];
    let differ = |a: usize, b: usize| -> bool {
        if s.ids[a] != s.ids[b] {
            return true;
        }
        let (da, db) = (s.depth[a], s.depth[b]);
        da.is_finite() && db.is_finite() && (da - db).abs() > DEPTH_JUMP * da.min(db)
    };
    for y in 0..h {
        for x in 0..w {
            let i = s.index(x, y);
            if x + 1 < w && differ(i, s.index(x + 1, y)) {
                flag[(y / TILE) * tw + x / TILE] = true;
                flag[(y / TILE) * tw + (x + 1) / TILE] = true;
            }
            if y + 1 < h && differ(i, s.index(x, y + 1)) {
                flag[(y / TILE) * tw + x / TILE] = true;
                flag[((y + 1) / TILE) * tw + x / TILE] = true;
            }
        }
    }
    let mut out = Vec::new();
    for ty in 0..th {
        for tx in 0..tw {
            if flag[ty * tw + tx] {
                out.push((tx, ty));
            }
        }
    }
    out
}

/// The tiles of `fb` (as `(tile_x, tile_y)`) that contain an edge: some pixel differs from the one to
/// its right or below by more than `threshold`. Both sides of an edge are marked, so an edge that
/// runs along a tile border refines both tiles.
pub fn edge_tiles(fb: &Framebuffer, threshold: i32) -> Vec<(usize, usize)> {
    let (w, h) = (fb.width(), fb.height());
    let (tw, th) = ((w + TILE - 1) / TILE, (h + TILE - 1) / TILE);
    let mut flag = vec![false; tw * th];
    let px = fb.pixels();
    for y in 0..h {
        let row = &px[y * w..][..w];
        let below = if y + 1 < h { Some(&px[(y + 1) * w..][..w]) } else { None };
        for x in 0..w {
            let p = row[x];
            if x + 1 < w && contrast(p, row[x + 1]) > threshold {
                flag[(y / TILE) * tw + x / TILE] = true;
                flag[(y / TILE) * tw + (x + 1) / TILE] = true;
            }
            if let Some(b) = below {
                if contrast(p, b[x]) > threshold {
                    flag[(y / TILE) * tw + x / TILE] = true;
                    flag[((y + 1) / TILE) * tw + x / TILE] = true;
                }
            }
        }
    }
    let mut out = Vec::new();
    for ty in 0..th {
        for tx in 0..tw {
            if flag[ty * tw + tx] {
                out.push((tx, ty));
            }
        }
    }
    out
}

/// The windows of a virtual frame `factor` times the size of `w` x `h` that cover the given tiles.
///
/// Tiles that sit directly above one another are merged into one tall window. That matters: the
/// raycaster pays for walking the level once per window *column*, so a tall window shares that cost
/// over the whole run instead of paying it again for every tile.
pub fn tile_windows(tiles: &[(usize, usize)], w: usize, h: usize, factor: usize) -> Vec<Window> {
    let mut sorted: Vec<(usize, usize)> = tiles.to_vec();
    sorted.sort_unstable();
    let mut out: Vec<Window> = Vec::new();
    let mut run: Option<(usize, usize, usize)> = None; // (tile_x, first tile_y, tiles tall)
    let flush = |run: Option<(usize, usize, usize)>, out: &mut Vec<Window>| {
        if let Some((tx, ty0, n)) = run {
            let (x, y) = (tx * TILE, ty0 * TILE);
            let (ww, hh) = (TILE.min(w - x), (n * TILE).min(h - y));
            out.push((x * factor, y * factor, ww * factor, hh * factor));
        }
    };
    for (tx, ty) in sorted {
        run = match run {
            Some((rx, ry, n)) if rx == tx && ry + n == ty => Some((rx, ry, n + 1)),
            other => {
                flush(other, &mut out);
                Some((tx, ty, 1))
            }
        };
    }
    flush(run, &mut out);
    out
}

/// Draw a frame into `fb` with `factor`x`factor` samples per pixel where it matters.
#[allow(clippy::too_many_arguments)]
pub fn render_adaptive(r: &mut dyn Rasterizer, fb: &mut Framebuffer, level: &Level, view: &View, sprites: &[&Sprite], doors: &[f64], factor: usize, threshold: i32, edges: AaEdges) -> AdaptiveStats {
    let (w, h) = (fb.width(), fb.height());
    r.render(fb, level, view, sprites, doors);
    if factor <= 1 || w == 0 || h == 0 {
        return AdaptiveStats::default();
    }
    // Polygon edges if asked for and the rasterizer can say where they are; otherwise any contrast.
    let tiles = match (edges, r.surface_ids()) {
        (AaEdges::Geometry, Some(ids)) => geometry_edge_tiles(&ids),
        _ => edge_tiles(fb, threshold),
    };
    let stats = AdaptiveStats { tiles_total: ((w + TILE - 1) / TILE) * ((h + TILE - 1) / TILE), tiles_refined: tiles.len() };
    let windows = tile_windows(&tiles, w, h, factor);
    r.render_windows(level, view, sprites, doors, (w * factor, h * factor), &windows, &mut |(x, y, ww, _), px| {
        fb.resolve_window(px, ww, factor, x / factor, y / factor);
    });
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fb_with(w: usize, h: usize, f: impl Fn(usize, usize) -> Rgb) -> Framebuffer {
        let mut fb = Framebuffer::new(w, h);
        for y in 0..h {
            for x in 0..w {
                fb.set(x, y, f(x, y));
            }
        }
        fb
    }

    #[test]
    fn a_flat_picture_has_no_edges() {
        assert!(edge_tiles(&fb_with(40, 24, |_, _| Rgb(90, 90, 90)), THRESHOLD).is_empty());
    }

    #[test]
    fn a_gentle_gradient_is_not_an_edge_but_a_step_is() {
        let ramp = fb_with(64, 32, |x, _| Rgb((x * 2) as u8, (x * 2) as u8, (x * 2) as u8));
        assert!(edge_tiles(&ramp, THRESHOLD).is_empty(), "2 levels per pixel is smooth");
        let step = fb_with(64, 32, |x, _| if x < 30 { Rgb(20, 20, 20) } else { Rgb(200, 200, 200) });
        let t = edge_tiles(&step, THRESHOLD);
        assert_eq!(t.len(), 4, "one column of tiles, 32 rows / 8: {t:?}");
        assert!(t.iter().all(|&(tx, _)| tx == 3), "x = 29|30 is in tile 3");
    }

    #[test]
    fn an_edge_on_a_tile_border_refines_both_tiles() {
        let fb = fb_with(32, 16, |x, _| if x < 16 { Rgb(0, 0, 0) } else { Rgb(255, 255, 255) });
        let t = edge_tiles(&fb, THRESHOLD);
        assert!(t.contains(&(1, 0)) && t.contains(&(2, 0)), "{t:?}");
    }

    #[test]
    fn windows_scale_up_and_clip_at_the_picture_edge() {
        let w = tile_windows(&[(0, 0), (1, 1)], 12, 10, 4);
        assert_eq!(w, vec![(0, 0, 32, 32), (32, 32, 16, 8)], "the right/bottom tile is only 4 x 2 pixels, times 4");
    }

    #[test]
    fn tiles_stacked_vertically_merge_into_one_tall_window() {
        // Column 1 has tiles 2,3,4 (one run) and 7 (another); column 0 has tile 0. Input order is scrambled.
        let w = tile_windows(&[(1, 3), (0, 0), (1, 7), (1, 2), (1, 4)], 24, 80, 2);
        assert_eq!(w, vec![(0, 0, 16, 16), (16, 32, 16, 48), (16, 112, 16, 16)]);
        let covered: usize = w.iter().map(|&(_, _, ww, wh)| ww * wh).sum();
        assert_eq!(covered, 5 * (TILE * 2) * (TILE * 2), "exactly the five tiles' worth of samples");
    }

    fn ids_of(w: usize, h: usize, id: impl Fn(usize, usize) -> u16, depth: impl Fn(usize, usize) -> f32) -> (Vec<u16>, Vec<f32>) {
        let mut ids = vec![0; w * h];
        let mut d = vec![0.0; w * h];
        for y in 0..h {
            for x in 0..w {
                ids[y * w + x] = id(x, y);
                d[y * w + x] = depth(x, y);
            }
        }
        (ids, d)
    }

    #[test]
    fn one_surface_with_any_texture_has_no_geometry_edges() {
        // The *picture* here would be a wild checkerboard, but ids and depth show one smooth plane.
        let (ids, depth) = ids_of(64, 40, |_, _| 7, |x, y| 3.0 + 0.01 * x as f32 + 0.02 * y as f32);
        let s = SurfaceIds { w: 64, h: 40, ids: &ids, depth: &depth, column_major: false };
        assert!(geometry_edge_tiles(&s).is_empty());
    }

    #[test]
    fn a_change_of_surface_or_a_depth_jump_is_a_geometry_edge() {
        let (ids, depth) = ids_of(64, 32, |x, _| if x < 30 { 1 } else { 2 }, |_, _| 5.0);
        let s = SurfaceIds { w: 64, h: 32, ids: &ids, depth: &depth, column_major: false };
        assert_eq!(geometry_edge_tiles(&s).len(), 4, "the id change at x = 29|30");
        // Same id on both sides, but one side is twice as far: a pillar in front of a wall of the same material.
        let (ids, depth) = ids_of(64, 32, |_, _| 1, |x, _| if x < 30 { 4.0 } else { 8.0 });
        let s = SurfaceIds { w: 64, h: 32, ids: &ids, depth: &depth, column_major: false };
        assert_eq!(geometry_edge_tiles(&s).len(), 4, "the depth jump");
        // Empty sky next to empty sky is nothing.
        let (ids, depth) = ids_of(64, 32, |_, _| 0, |_, _| f32::INFINITY);
        let s = SurfaceIds { w: 64, h: 32, ids: &ids, depth: &depth, column_major: false };
        assert!(geometry_edge_tiles(&s).is_empty());
    }

    #[test]
    fn column_major_ids_give_the_same_tiles_as_row_major() {
        let f = |x: usize, y: usize| if x + y > 40 { 3u16 } else { 1 };
        let (rm, d) = ids_of(48, 30, f, |_, _| 6.0);
        let mut cm = vec![0u16; 48 * 30];
        for y in 0..30 {
            for x in 0..48 {
                cm[x * 30 + y] = rm[y * 48 + x];
            }
        }
        let a = geometry_edge_tiles(&SurfaceIds { w: 48, h: 30, ids: &rm, depth: &d, column_major: false });
        let b = geometry_edge_tiles(&SurfaceIds { w: 48, h: 30, ids: &cm, depth: &d, column_major: true });
        assert_eq!(a, b);
        assert!(!a.is_empty());
    }

    #[test]
    fn grain_below_the_threshold_is_ignored() {
        let fb = fb_with(64, 64, |x, y| {
            let n = ((x * 7 + y * 13) % 5) as u8; // 0..4 grain
            Rgb(100 + n, 100 + n, 100 + n)
        });
        assert!(edge_tiles(&fb, THRESHOLD).is_empty());
    }
}
