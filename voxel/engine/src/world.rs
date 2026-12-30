//! Voxel data: a map from integer cell to material. Material 0 is air and is never stored.
//!
//! A plain `BTreeMap` on purpose: it is sparse (a tree is a few thousand cells, not a box of them), it iterates in a
//! fixed order (so output is repeatable), and it needs no dependencies. A cell `c` is the unit cube from `c` to
//! `c + 1` on each axis.
use std::collections::{BTreeMap, BTreeSet};

pub use crate::math::Vec3;

/// A block position in whole units of one voxel.
pub type Cell = (i32, i32, i32);
/// What a voxel is made of. The numbers are yours to define; 0 is reserved for air.
pub type Material = u8;
/// Solid voxels of one object, keyed by cell.
pub type Voxels = BTreeMap<Cell, Material>;

/// The six face neighbours of a cell.
pub const NEIGHBOURS: [Cell; 6] = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)];

/// The smallest and largest cell (both inclusive), or `None` when there are no voxels.
pub fn bounds(v: &Voxels) -> Option<(Cell, Cell)> {
    let mut cells = v.keys();
    let first = *cells.next()?;
    Some(cells.fold((first, first), |(lo, hi), &c| {
        (
            (lo.0.min(c.0), lo.1.min(c.1), lo.2.min(c.2)),
            (hi.0.max(c.0), hi.1.max(c.1), hi.2.max(c.2)),
        )
    }))
}

/// A copy of `v` with every voxel moved by `by`.
pub fn translate(v: &Voxels, by: Cell) -> Voxels {
    v.iter().map(|(&(x, y, z), &m)| ((x + by.0, y + by.1, z + by.2), m)).collect()
}

/// Splits `v` into pieces that touch face to face. Pieces that only meet at an edge or a corner stay apart.
pub fn components(v: &Voxels) -> Vec<Voxels> {
    let mut left: BTreeSet<Cell> = v.keys().copied().collect();
    let mut out = Vec::new();
    while let Some(&start) = left.iter().next() {
        left.remove(&start);
        let mut part = Voxels::new();
        let mut stack = vec![start];
        while let Some(c) = stack.pop() {
            part.insert(c, v[&c]);
            for d in NEIGHBOURS {
                let n = (c.0 + d.0, c.1 + d.1, c.2 + d.2);
                if left.remove(&n) {
                    stack.push(n);
                }
            }
        }
        out.push(part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_cover_every_cell() {
        let mut v = Voxels::new();
        assert_eq!(bounds(&v), None);
        v.insert((2, -1, 5), 1);
        v.insert((-3, 4, 0), 2);
        assert_eq!(bounds(&v), Some(((-3, -1, 0), (2, 4, 5))));
    }

    #[test]
    fn translate_moves_every_voxel() {
        let mut v = Voxels::new();
        v.insert((1, 2, 3), 7);
        let moved = translate(&v, (10, 0, -1));
        assert_eq!(moved.get(&(11, 2, 2)), Some(&7));
        assert_eq!(moved.len(), 1);
    }

    #[test]
    fn components_split_at_faces_not_edges() {
        let mut v = Voxels::new();
        v.insert((0, 0, 0), 1);
        v.insert((1, 0, 0), 1); // touches the first by a face
        v.insert((2, 1, 0), 1); // touches the second only at an edge
        assert_eq!(components(&v).len(), 2);
    }
}
