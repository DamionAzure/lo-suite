//! The footprint of a room. Rooms don't have to be boxes.
//!
//! A [`Shape`] answers one question: "is tile (x, y) inside?" Rooms carve out every tile whose
//! centre is inside, then wall in whatever touches them, so any shape gets proper walls.
//!
//! ```ignore
//! Room::circle("Rotunda", 10.0, 8.0, 5.0)                    // centre (10, 8), radius 5 tiles
//! Room::polygon("Wedge", &[(2.0, 2.0), (12.0, 2.0), (2.0, 9.0)])
//! Room::union("L-Hall", &[(1, 1, 12, 4), (1, 5, 4, 8)])        // two boxes make an L
//! Room::new("Atrium", 1, 1, 14, 10).cut(5, 4, 4, 2)            // a box with a hole (pillar block)
//! ```
//!
//! Tiles are squares, so curved and diagonal edges come out as stair-stepped walls. Real
//! diagonal walls would need a different raycaster, so this stays on the grid.

/// A set of tiles.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// `x, y` top-left tile, `w × h` tiles.
    Rect { x: i32, y: i32, w: i32, h: i32 },
    /// Centre and radii in tile units (tile `(0, 0)` spans `0.0..1.0`).
    Ellipse { cx: f64, cy: f64, rx: f64, ry: f64 },
    /// Corner points in tile units, in order (either winding).
    Polygon(Vec<(f64, f64)>),
    /// Everything in any of the parts.
    Union(Vec<Shape>),
    /// The first shape minus the second.
    Without(Box<Shape>, Box<Shape>),
}

impl Shape {
    /// Is the tile `(tx, ty)` inside? Decided by the tile's centre.
    pub fn contains(&self, tx: i32, ty: i32) -> bool {
        let (px, py) = (tx as f64 + 0.5, ty as f64 + 0.5);
        match self {
            Shape::Rect { x, y, w, h } => tx >= *x && tx < x + w && ty >= *y && ty < y + h,
            Shape::Ellipse { cx, cy, rx, ry } => {
                if *rx <= 0.0 || *ry <= 0.0 {
                    return false;
                }
                let (dx, dy) = ((px - cx) / rx, (py - cy) / ry);
                dx * dx + dy * dy <= 1.0
            }
            Shape::Polygon(points) => point_in_polygon(points, px, py),
            Shape::Union(parts) => parts.iter().any(|s| s.contains(tx, ty)),
            Shape::Without(a, b) => a.contains(tx, ty) && !b.contains(tx, ty),
        }
    }

    /// A box `(x0, y0, x1, y1)` (end-exclusive) that surrounds every tile that could be inside.
    pub fn bounds(&self) -> (i32, i32, i32, i32) {
        match self {
            Shape::Rect { x, y, w, h } => (*x, *y, x + w.max(&0), y + h.max(&0)),
            Shape::Ellipse { cx, cy, rx, ry } => {
                ((cx - rx).floor() as i32, (cy - ry).floor() as i32, (cx + rx).ceil() as i32, (cy + ry).ceil() as i32)
            }
            Shape::Polygon(points) => {
                if points.is_empty() {
                    return (0, 0, 0, 0);
                }
                let min = |f: fn(&(f64, f64)) -> f64| points.iter().map(f).fold(f64::INFINITY, f64::min);
                let max = |f: fn(&(f64, f64)) -> f64| points.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
                (min(|p| p.0).floor() as i32, min(|p| p.1).floor() as i32, max(|p| p.0).ceil() as i32, max(|p| p.1).ceil() as i32)
            }
            Shape::Union(parts) => parts.iter().map(Shape::bounds).fold(None, |acc, b| match acc {
                None => Some(b),
                Some(a) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
            })
            .unwrap_or((0, 0, 0, 0)),
            Shape::Without(a, _) => a.bounds(),
        }
    }

    /// Every tile inside, row by row.
    pub fn tiles(&self) -> Vec<(i32, i32)> {
        let (x0, y0, x1, y1) = self.bounds();
        let mut out = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                if self.contains(x, y) {
                    out.push((x, y));
                }
            }
        }
        out
    }
}

/// Even-odd rule, tested at the point (px, py).
fn point_in_polygon(points: &[(f64, f64)], px: f64, py: f64) -> bool {
    if points.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_contains_its_tiles_only() {
        let r = Shape::Rect { x: 2, y: 3, w: 4, h: 2 };
        assert!(r.contains(2, 3) && r.contains(5, 4));
        assert!(!r.contains(6, 3) && !r.contains(2, 5) && !r.contains(1, 3));
        assert_eq!(r.tiles().len(), 8);
    }

    #[test]
    fn a_circle_is_round_and_symmetric() {
        let c = Shape::Ellipse { cx: 6.0, cy: 6.0, rx: 4.0, ry: 4.0 };
        assert!(c.contains(5, 5) && c.contains(6, 6) && c.contains(2, 5));
        assert!(!c.contains(2, 2), "the corner of the bounding box is outside");
        assert!(!c.contains(10, 10));
        // Mirror symmetry about the centre.
        for (x, y) in c.tiles() {
            assert!(c.contains(11 - x, y) && c.contains(x, 11 - y), "({x}, {y})");
        }
    }

    #[test]
    fn polygon_triangle() {
        let t = Shape::Polygon(vec![(0.0, 0.0), (8.0, 0.0), (0.0, 8.0)]);
        assert!(t.contains(1, 1) && t.contains(5, 1) && t.contains(1, 5));
        assert!(!t.contains(6, 6) && !t.contains(7, 7));
        assert_eq!(t.bounds(), (0, 0, 8, 8));
    }

    #[test]
    fn union_makes_an_l_and_without_cuts_a_hole() {
        let l = Shape::Union(vec![Shape::Rect { x: 0, y: 0, w: 6, h: 2 }, Shape::Rect { x: 0, y: 2, w: 2, h: 4 }]);
        assert!(l.contains(5, 0) && l.contains(0, 5));
        assert!(!l.contains(5, 5));
        assert_eq!(l.bounds(), (0, 0, 6, 6));

        let holey = Shape::Without(Box::new(Shape::Rect { x: 0, y: 0, w: 5, h: 5 }), Box::new(Shape::Rect { x: 2, y: 2, w: 1, h: 1 }));
        assert!(holey.contains(1, 1) && !holey.contains(2, 2));
        assert_eq!(holey.tiles().len(), 24);
    }

    #[test]
    fn degenerate_shapes_are_empty() {
        assert!(Shape::Polygon(vec![(0.0, 0.0), (1.0, 1.0)]).tiles().is_empty());
        assert!(Shape::Rect { x: 0, y: 0, w: 0, h: 4 }.tiles().is_empty());
        assert!(Shape::Ellipse { cx: 3.0, cy: 3.0, rx: 0.0, ry: 2.0 }.tiles().is_empty());
        assert!(Shape::Union(vec![]).tiles().is_empty());
    }
}
