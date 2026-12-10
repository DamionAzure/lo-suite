//! A simple 2D grid: `w` columns by `h` rows in one flat `Vec`, row after row (x runs along a row, z down the
//! rows, matching `Terrain`). The procedural generators use it for tile maps (villages, mazes, dungeons,
//! occupancy), so a generated world is always plain data you can print, test and save before it becomes a mesh.

#[derive(Clone, Debug, PartialEq)]
pub struct Grid<T> {
    pub w: usize,
    pub h: usize,
    pub cells: Vec<T>,
}

impl<T: Clone> Grid<T> {
    pub fn new(w: usize, h: usize, fill: T) -> Grid<T> {
        Grid { w, h, cells: vec![fill; w * h] }
    }
}

impl<T> Grid<T> {
    pub fn in_bounds(&self, x: i32, z: i32) -> bool {
        x >= 0 && z >= 0 && (x as usize) < self.w && (z as usize) < self.h
    }

    /// The cell at (x, z), or `None` outside the grid.
    pub fn get(&self, x: i32, z: i32) -> Option<&T> {
        if self.in_bounds(x, z) { Some(&self.cells[z as usize * self.w + x as usize]) } else { None }
    }

    pub fn get_mut(&mut self, x: i32, z: i32) -> Option<&mut T> {
        if self.in_bounds(x, z) {
            let w = self.w;
            Some(&mut self.cells[z as usize * w + x as usize])
        } else {
            None
        }
    }

    /// Set a cell; returns false (and does nothing) outside the grid.
    pub fn set(&mut self, x: i32, z: i32, v: T) -> bool {
        match self.get_mut(x, z) {
            Some(c) => {
                *c = v;
                true
            }
            None => false,
        }
    }

    /// Every cell as (x, z, value), row after row.
    pub fn iter(&self) -> impl Iterator<Item = (i32, i32, &T)> + '_ {
        self.cells.iter().enumerate().map(move |(i, c)| ((i % self.w) as i32, (i / self.w) as i32, c))
    }

    /// The four edge neighbours that lie inside the grid.
    pub fn neighbours4(&self, x: i32, z: i32) -> impl Iterator<Item = (i32, i32)> + '_ {
        [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().map(move |(dx, dz)| (x + dx, z + dz)).filter(move |&(a, b)| self.in_bounds(a, b))
    }
}

impl<T: PartialEq> Grid<T> {
    pub fn count(&self, v: &T) -> usize {
        self.cells.iter().filter(|c| *c == v).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_flat_and_bounds_are_checked() {
        let mut g = Grid::new(4, 3, 0u8);
        assert!(g.set(3, 2, 9) && !g.set(4, 0, 1) && !g.set(-1, 0, 1));
        assert_eq!(g.cells[2 * 4 + 3], 9);
        assert_eq!(g.get(3, 2), Some(&9));
        assert_eq!(g.get(0, 3), None);
        assert_eq!(g.iter().count(), 12);
        assert_eq!(g.count(&9), 1);
        assert_eq!(g.neighbours4(0, 0).count(), 2);
        assert_eq!(g.neighbours4(1, 1).count(), 4);
    }
}
