//! The heart of the engine: a **DDA** (Digital Differential Analyzer) grid walker.
//!
//! A ray starts somewhere inside a tile. Instead of stepping a tiny distance at a time
//! (slow, and can skip over thin walls), DDA jumps straight from one grid line to the next:
//!
//! * `delta.x` = how far along the ray we travel to cross one whole tile in x
//! * `side.x`  = how far along the ray until the *next* vertical grid line
//!
//! Each iteration we take whichever line is closer, step into that neighbouring tile, and ask
//! "is there a wall here?". The first yes is the hit. It visits only the tiles the ray touches.

use crate::level::Level;
use crate::math::Vec2;

/// Which kind of grid line the ray crossed to enter the wall tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Crossed a vertical line (x = integer): we are looking at an east/west-facing wall face.
    X,
    /// Crossed a horizontal line (y = integer): a north/south-facing wall face.
    Y,
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    /// The wall tile that was hit.
    pub tile: (i32, i32),
    /// Material id of that wall (index into `Level::palette`).
    pub wall: u16,
    pub side: Side,
    /// `t` such that `hit_point = origin + t * dir`. When `dir` is a screen ray
    /// (`camera.dir + camera.plane * k`) this is the *perpendicular* depth, which is exactly
    /// what projection needs — so there is no fish-eye and no cosine correction.
    pub distance: f64,
    /// Where along the wall face the ray landed, 0..1 (the texture's `u` before flipping).
    pub wall_x: f64,
}

/// Cast one ray. Returns `None` only if no wall is found within the map's extent
/// (which can't happen in a properly closed level).
pub fn cast(level: &Level, origin: Vec2, dir: Vec2) -> Option<Hit> {
    cast_doors(level, origin, dir, &[])
}

/// Like [`cast`], but sliding doors are seen: `open[i]` is how far door `i` of
/// [`Level::doors`] has slid (0 = shut, 1 = fully open; missing entries count as shut).
pub fn cast_doors(level: &Level, origin: Vec2, dir: Vec2, open: &[f64]) -> Option<Hit> {
    walk(level, origin, dir, open, |_| true)
}

/// One open tile a ray passes through, from where it enters to where it leaves.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub tile: (i32, i32),
    /// Ray distance at which it enters the tile (0 for the tile it starts in).
    pub enter: f64,
    /// Ray distance at which it leaves (or, in a door tile, where it hits the panel).
    pub exit: f64,
    /// Which kind of grid line it crossed to enter the tile (meaningless for the first tile).
    pub side: Side,
}

/// Like [`cast_doors`], but also reports every open tile on the way, nearest first, so a caller can
/// draw floors and ceilings (or check line of sight) tile by tile. `visit` returns `false` to stop
/// early, which ends the walk with `None`.
pub fn walk(level: &Level, origin: Vec2, dir: Vec2, open: &[f64], mut visit: impl FnMut(&Span) -> bool) -> Option<Hit> {
    let mut tile = (origin.x.floor() as i32, origin.y.floor() as i32);

    // Distance (in units of `t`) to travel for the ray to cross one full tile on each axis.
    let delta = Vec2::new(inv_abs(dir.x), inv_abs(dir.y));

    // Which way we step on each axis, and the distance to the first grid line on that axis.
    let (step_x, mut side_x) = if dir.x < 0.0 {
        (-1, (origin.x - tile.0 as f64) * delta.x)
    } else if dir.x > 0.0 {
        (1, (tile.0 as f64 + 1.0 - origin.x) * delta.x)
    } else {
        (0, f64::INFINITY) // never crosses a vertical line
    };
    let (step_y, mut side_y) = if dir.y < 0.0 {
        (-1, (origin.y - tile.1 as f64) * delta.y)
    } else if dir.y > 0.0 {
        (1, (tile.1 as f64 + 1.0 - origin.y) * delta.y)
    } else {
        (0, f64::INFINITY)
    };
    if step_x == 0 && step_y == 0 {
        return None; // no direction at all
    }

    let mut enter = 0.0;
    let mut entered_by = Side::X;
    let max_steps = level.width() + level.height() + 2;
    for _ in 0..max_steps {
        // We are in an open tile (the one we started in, or one checked below). Report it.
        let exit = side_x.min(side_y);
        if !visit(&Span { tile, enter, exit, side: entered_by }) {
            return None;
        }

        // Jump to whichever grid line is nearer.
        let side = if side_x < side_y {
            side_x += delta.x;
            tile.0 += step_x;
            Side::X
        } else {
            side_y += delta.y;
            tile.1 += step_y;
            Side::Y
        };
        // The distance at which the ray *entered* this new tile.
        enter = exit;
        entered_by = side;

        if let Some(d) = level.door_index(tile.0, tile.1) {
            let o = open.get(d).copied().unwrap_or(0.0);
            if o < 1.0 {
                if let Some(h) = door_hit(level, d, tile, origin, dir, o) {
                    // The floor up to the panel is still visible.
                    visit(&Span { tile, enter, exit: h.distance.max(enter), side });
                    return Some(h);
                }
            }
        }

        let wall = level.wall_at(tile.0, tile.1);
        if wall != 0 {
            let along = match side {
                Side::X => origin.y + enter * dir.y,
                Side::Y => origin.x + enter * dir.x,
            };
            return Some(Hit { tile, wall, side, distance: enter, wall_x: along - along.floor() });
        }
    }
    None
}

/// A door is a thin panel through the middle of its tile that slides sideways into the wall.
fn door_hit(level: &Level, d: usize, tile: (i32, i32), origin: Vec2, dir: Vec2, open: f64) -> Option<Hit> {
    let def = level.doors()[d];
    let (t, along) = if level.door_along_x(d) {
        // Panel spans the tile in x, sits at y = tile.1 + 0.5.
        if dir.y == 0.0 { return None; }
        let t = (tile.1 as f64 + 0.5 - origin.y) / dir.y;
        (t, origin.x + t * dir.x - tile.0 as f64)
    } else {
        if dir.x == 0.0 { return None; }
        let t = (tile.0 as f64 + 0.5 - origin.x) / dir.x;
        (t, origin.y + t * dir.y - tile.1 as f64)
    };
    if t <= 0.0 || !(0.0..1.0).contains(&along) || along >= 1.0 - open {
        return None;
    }
    let side = if level.door_along_x(d) { Side::Y } else { Side::X };
    Some(Hit { tile, wall: def.material, side, distance: t, wall_x: along + open })
}

fn inv_abs(v: f64) -> f64 {
    if v == 0.0 {
        f64::INFINITY
    } else {
        (1.0 / v).abs()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Level, Room};

    /// 8×8 map: open interior x,y in 1..=6, stone border at 0 and 7.
    fn boxed() -> Level {
        Level::new("t", 8, 8).room(Room::new("r", 1, 1, 6, 6))
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn hits_east_wall() {
        let h = cast(&boxed(), Vec2::new(1.5, 3.5), Vec2::new(1.0, 0.0)).unwrap();
        assert_eq!(h.tile, (7, 3));
        assert_eq!(h.side, Side::X);
        assert!(close(h.distance, 5.5));
        assert!(close(h.wall_x, 0.5));
    }

    #[test]
    fn hits_west_wall() {
        let h = cast(&boxed(), Vec2::new(1.5, 3.5), Vec2::new(-1.0, 0.0)).unwrap();
        assert_eq!(h.tile, (0, 3));
        assert!(close(h.distance, 0.5));
    }

    #[test]
    fn hits_south_and_north_walls() {
        let s = cast(&boxed(), Vec2::new(3.5, 3.5), Vec2::new(0.0, 1.0)).unwrap();
        assert_eq!((s.tile, s.side), ((3, 7), Side::Y));
        assert!(close(s.distance, 3.5));
        let n = cast(&boxed(), Vec2::new(3.5, 3.5), Vec2::new(0.0, -1.0)).unwrap();
        assert_eq!(n.tile, (3, 0));
        assert!(close(n.distance, 2.5));
    }

    #[test]
    fn distance_scales_with_ray_length() {
        // A ray twice as long reaches the wall at half the `t`.
        let h = cast(&boxed(), Vec2::new(1.5, 3.5), Vec2::new(2.0, 0.0)).unwrap();
        assert!(close(h.distance, 2.75));
    }

    #[test]
    fn diagonal_into_corner() {
        let h = cast(&boxed(), Vec2::new(1.5, 1.5), Vec2::new(1.0, 1.0)).unwrap();
        assert!(close(h.distance, 5.5));
    }

    #[test]
    fn stops_at_interior_block() {
        let level = boxed().block(4, 3, crate::material::Material::Brick);
        let h = cast(&level, Vec2::new(1.5, 3.5), Vec2::new(1.0, 0.0)).unwrap();
        assert_eq!(h.tile, (4, 3));
        assert!(close(h.distance, 2.5));
    }

    #[test]
    fn zero_direction_is_none() {
        assert!(cast(&boxed(), Vec2::new(3.5, 3.5), Vec2::new(0.0, 0.0)).is_none());
    }

    #[test]
    fn walk_reports_every_open_tile_in_order_and_can_stop_early() {
        let l = Level::new("t", 12, 5).room(Room::new("Hall", 1, 1, 10, 3));
        let mut spans = Vec::new();
        let hit = walk(&l, Vec2::new(1.5, 2.5), Vec2::new(1.0, 0.0), &[], |s| {
            spans.push(*s);
            true
        })
        .unwrap();
        assert_eq!(hit.tile, (11, 2));
        assert_eq!(spans.len(), 10);
        assert_eq!(spans[0].tile, (1, 2));
        assert_eq!((spans[0].enter, spans[0].exit), (0.0, 0.5));
        for w in spans.windows(2) {
            assert!((w[0].exit - w[1].enter).abs() < 1e-9, "contiguous");
            assert_eq!(w[1].tile.0, w[0].tile.0 + 1);
        }
        assert!((spans[9].exit - hit.distance).abs() < 1e-9);

        let mut n = 0;
        assert!(walk(&l, Vec2::new(1.5, 2.5), Vec2::new(1.0, 0.0), &[], |_| { n += 1; n < 3 }).is_none());
        assert_eq!(n, 3);
    }
}
