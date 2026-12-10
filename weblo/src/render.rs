//! How a laid-out box gets drawn in Vexlo: **Overlay** (real CSS boxes, pixel-exact) or
//! **Grid** (terminal cells, ratatui widgets). Weblo only *decides and describes*; it does no
//! layout and no drawing. Pipeline: parse -> cascade -> layout in pixels -> split by mode -> draw.
//!
//! ```css
//! .log-panel { vexlo-render: grid; }          /* a cell-based subtree */
//! .log-panel .tight { vexlo-snap: outward; }  /* how its box is rounded to cells */
//! ```
//!
//! The rules (kept deliberately small):
//!
//! * **Default is `overlay`.** `grid` is opt-in per element, through the cascade, so it can be
//!   set by any selector, class, media query or inline `style`.
//! * **Inherited.** Children of a `grid` element are `grid` too (a grid element is a cell subtree);
//!   one can opt back out with `vexlo-render: overlay`.
//! * **Snapping.** A grid element still gets a pixel box from layout. It is rounded to whole cells
//!   by its *edges* (not origin + size), so neighbours that touched in pixels still touch in cells.
//!   `nearest` (default) rounds each edge to the closest cell line; `outward` always grows the box.
//!   A box with any size never snaps to zero cells.
//! * **Layers.** The Vexlo pipeline draws the cell grid first and the overlay on top, so an
//!   overlay box can cover a grid box but never the other way round. `z-index` cannot lift a grid
//!   box above an overlay box.
//! * **Hit testing.** Overlay boxes register regions with `Overlay::hit`; grid boxes are tested
//!   with `input::px_to_cell`. [`CellRect::contains_px`] does the second for a snapped box.

use crate::css::value::parse_keyword;
use crate::style::ComputedStyle;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RenderMode {
    #[default]
    Overlay,
    Grid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SnapMode {
    #[default]
    Nearest,
    Outward,
}

impl RenderMode {
    pub fn from_style(style: &ComputedStyle) -> RenderMode {
        match style.get("vexlo-render").and_then(parse_keyword).as_deref() {
            Some("grid") => RenderMode::Grid,
            _ => RenderMode::Overlay,
        }
    }
}

impl SnapMode {
    pub fn from_style(style: &ComputedStyle) -> SnapMode {
        match style.get("vexlo-snap").and_then(parse_keyword).as_deref() {
            Some("outward") => SnapMode::Outward,
            _ => SnapMode::Nearest,
        }
    }
}

/// A box in pixels, as a layout engine reports it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PxRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A box in whole terminal cells (same fields as `ratatui::layout::Rect`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl CellRect {
    /// Is the pixel position inside this cell box? (`cell` is the cell size in pixels.)
    pub fn contains_px(&self, pos: (f32, f32), cell: (f32, f32)) -> bool {
        let (cx, cy) = ((pos.0 / cell.0).floor(), (pos.1 / cell.1).floor());
        cx >= self.x as f32 && cx < (self.x + self.w) as f32 && cy >= self.y as f32 && cy < (self.y + self.h) as f32
    }
}

/// Rounds a pixel box to whole cells by edges. See the module docs for why edges.
pub fn snap_to_cells(r: PxRect, cell: (f32, f32), mode: SnapMode) -> CellRect {
    let edge = |lo: f32, size: f32, cell: f32| -> (u16, u16) {
        let (a, b) = (lo / cell, (lo + size) / cell);
        let (mut a, mut b) = match mode {
            SnapMode::Nearest => (a.round(), b.round()),
            SnapMode::Outward => (a.floor(), b.ceil()),
        };
        a = a.max(0.0);
        if b <= a && size > 0.0 {
            b = a + 1.0; // never collapse a visible box to nothing
        }
        (a as u16, (b.max(a) - a) as u16)
    };
    let (x, w) = edge(r.x, r.w, cell.0);
    let (y, h) = edge(r.y, r.h, cell.1);
    CellRect { x, y, w, h }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: (f32, f32) = (10.0, 20.0);

    fn px(x: f32, y: f32, w: f32, h: f32) -> PxRect {
        PxRect { x, y, w, h }
    }

    #[test]
    fn nearest_rounds_edges() {
        assert_eq!(snap_to_cells(px(14.0, 0.0, 30.0, 40.0), C, SnapMode::Nearest), CellRect { x: 1, y: 0, w: 3, h: 2 });
        // two boxes that touch in pixels still touch in cells
        let a = snap_to_cells(px(0.0, 0.0, 33.0, 20.0), C, SnapMode::Nearest);
        let b = snap_to_cells(px(33.0, 0.0, 30.0, 20.0), C, SnapMode::Nearest);
        assert_eq!(a.x + a.w, b.x);
    }

    #[test]
    fn outward_always_covers() {
        let r = px(14.0, 3.0, 31.0, 40.0);
        let c = snap_to_cells(r, C, SnapMode::Outward);
        assert_eq!(c, CellRect { x: 1, y: 0, w: 4, h: 3 });
        assert!((c.x as f32) * C.0 <= r.x && ((c.x + c.w) as f32) * C.0 >= r.x + r.w);
    }

    #[test]
    fn tiny_boxes_keep_one_cell_and_empty_stays_empty() {
        assert_eq!(snap_to_cells(px(12.0, 5.0, 2.0, 3.0), C, SnapMode::Nearest), CellRect { x: 1, y: 0, w: 1, h: 1 });
        assert_eq!(snap_to_cells(px(12.0, 5.0, 0.0, 0.0), C, SnapMode::Nearest).w, 0);
    }

    #[test]
    fn hit_test() {
        let c = CellRect { x: 2, y: 1, w: 3, h: 2 };
        assert!(c.contains_px((25.0, 25.0), C) && c.contains_px((49.9, 59.9), C));
        assert!(!c.contains_px((50.0, 25.0), C) && !c.contains_px((19.9, 25.0), C));
    }
}
