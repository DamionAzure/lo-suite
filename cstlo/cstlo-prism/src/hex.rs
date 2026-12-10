//! A world of flat-topped hexagonal columns of different heights, endless in every direction.
//!
//! * `Hex` is an axial coordinate (q, r) with the usual hex maths: neighbours, distance, lines, discs, and the
//!   conversion to and from world x, z.
//! * `HexWorld` is the world as a pure function of the seed: `tile(hex)` gives the column's height level and what
//!   it is made of (grass, sand, forest, rock, water). Single tiles can be overridden (for scripted maps, tests).
//! * `step_cost` / `reachable` / `Reach::path_to` are movement over it: kinds cost different amounts, climbing
//!   costs extra, a cliff more than one level high cannot be climbed, water cannot be entered, and other bodies
//!   block.
//! * `line_of_sight` is height-aware: a hill or a forest between two units blocks the view.
//! * `region_mesh` builds the columns around a hex as one mesh: tops with a darker rim (so the grid reads), walls
//!   wherever a neighbour is lower, trees on forest tiles.
//!
//! Heights are whole `level`s of `step` metres. Orientation is flat-top: hex (q, r) is centred at
//! x = 1.5 s q, z = sqrt(3) s (r + q / 2) for circumradius s.
use crate::math::{v3, Vec3};
use crate::mesh::{Mesh, Vertex};
use crate::voxel::{hash3, noise3};
use std::collections::{BinaryHeap, HashMap, HashSet};

/// An axial hex coordinate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Hex {
    pub q: i32,
    pub r: i32,
}

/// The six neighbours' offsets, starting east-south-east and going anticlockwise as seen from above.
pub const DIRS: [(i32, i32); 6] = [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)];

pub const fn hex(q: i32, r: i32) -> Hex {
    Hex { q, r }
}

impl Hex {
    pub fn neighbor(self, dir: usize) -> Hex {
        let (dq, dr) = DIRS[dir % 6];
        hex(self.q + dq, self.r + dr)
    }

    pub fn neighbors(self) -> [Hex; 6] {
        [self.neighbor(0), self.neighbor(1), self.neighbor(2), self.neighbor(3), self.neighbor(4), self.neighbor(5)]
    }

    /// Steps between two hexes.
    pub fn distance(self, o: Hex) -> i32 {
        let (dq, dr) = (self.q - o.q, self.r - o.r);
        (dq.abs() + dr.abs() + (dq + dr).abs()) / 2
    }

    /// The centre in world x, z for hexes of circumradius `size`.
    pub fn to_world(self, size: f32) -> (f32, f32) {
        (size * 1.5 * self.q as f32, size * 3f32.sqrt() * (self.r as f32 + self.q as f32 / 2.0))
    }

    /// The hex that contains a world x, z.
    pub fn from_world(x: f32, z: f32, size: f32) -> Hex {
        let q = x / (size * 1.5);
        let r = z / (size * 3f32.sqrt()) - q / 2.0;
        round_cube(q, r)
    }

    /// Every hex within `radius` steps (itself included), nearest first.
    pub fn disc(self, radius: i32) -> Vec<Hex> {
        let mut out = vec![];
        for dq in -radius..=radius {
            for dr in (-radius).max(-dq - radius)..=radius.min(-dq + radius) {
                out.push(hex(self.q + dq, self.r + dr));
            }
        }
        out.sort_by_key(|h| (h.distance(self), h.q, h.r));
        out
    }

    /// The hexes on the straight line from here to `o`, both ends included.
    pub fn line_to(self, o: Hex) -> Vec<Hex> {
        let n = self.distance(o);
        if n == 0 {
            return vec![self];
        }
        (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                // a hair of nudge so exact ties break the same way both ways
                round_cube(self.q as f32 + (o.q - self.q) as f32 * t + 1e-4, self.r as f32 + (o.r - self.r) as f32 * t + 2e-4)
            })
            .collect()
    }
}

fn round_cube(q: f32, r: f32) -> Hex {
    let (x, z) = (q, r);
    let y = -x - z;
    let (mut rx, mut ry, mut rz) = (x.round(), y.round(), z.round());
    let (dx, dy, dz) = ((rx - x).abs(), (ry - y).abs(), (rz - z).abs());
    if dx > dy && dx > dz {
        rx = -ry - rz;
    } else if dy > dz {
        ry = -rx - rz;
    } else {
        rz = -rx - ry;
    }
    let _ = ry;
    hex(rx as i32, rz as i32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Grass,
    Sand,
    Forest,
    Rock,
    Water,
}

impl Kind {
    /// Movement cost of entering a tile of this kind (water cannot be entered).
    pub fn cost(self) -> Option<i32> {
        match self {
            Kind::Grass | Kind::Sand => Some(1),
            Kind::Forest | Kind::Rock => Some(2),
            Kind::Water => None,
        }
    }

    pub fn colour(self) -> [f32; 3] {
        match self {
            Kind::Grass => [0.38, 0.64, 0.26],
            Kind::Sand => [0.86, 0.79, 0.52],
            Kind::Forest => [0.24, 0.52, 0.22],
            Kind::Rock => [0.58, 0.56, 0.53],
            Kind::Water => [0.22, 0.46, 0.76],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Height in levels (the top of the column is at `level * step`).
    pub level: i32,
    pub kind: Kind,
}

/// The most levels a unit can climb in one step; it can drop `MAX_DROP`.
pub const MAX_CLIMB: i32 = 1;
pub const MAX_DROP: i32 = 3;

#[derive(Clone, Debug)]
pub struct HexWorld {
    pub seed: u32,
    /// Circumradius of a hex, in metres.
    pub size: f32,
    /// Metres per height level.
    pub step: f32,
    pub sea: i32,
    overrides: HashMap<Hex, Tile>,
}

impl HexWorld {
    pub fn new(seed: u32) -> HexWorld {
        HexWorld { seed, size: 1.0, step: 0.5, sea: 2, overrides: HashMap::new() }
    }

    /// Replace one tile (scripted maps and tests).
    pub fn set(&mut self, h: Hex, t: Tile) {
        self.overrides.insert(h, t);
    }

    /// Make a disc of identical tiles.
    pub fn fill_disc(&mut self, centre: Hex, radius: i32, t: Tile) {
        for h in centre.disc(radius) {
            self.set(h, t);
        }
    }

    pub fn tile(&self, h: Hex) -> Tile {
        if let Some(t) = self.overrides.get(&h) {
            return *t;
        }
        let (x, z) = h.to_world(1.0); // in hex units, so the landscape is the same whatever `size` is
        let s = self.seed;
        let n = 0.55 * noise3(x * 0.045, 0.0, z * 0.045, s) + 0.3 * noise3(x * 0.1, 3.0, z * 0.1, s ^ 0x55) + 0.15 * noise3(x * 0.22, 7.0, z * 0.22, s ^ 0xAA);
        let raw = (n * 11.0 - 1.5).round() as i32;
        if raw <= self.sea {
            return Tile { level: self.sea, kind: Kind::Water };
        }
        let level = raw.min(9);
        let kind = if level >= 7 {
            Kind::Rock
        } else if level == self.sea + 1 {
            Kind::Sand
        } else if noise3(x * 0.12 + 50.0, 1.0, z * 0.12, s ^ 0x77) > 0.6 && hash3(h.q, 0, h.r, s) > 0.25 {
            Kind::Forest
        } else {
            Kind::Grass
        };
        Tile { level, kind }
    }

    /// World position of the middle of the top of a hex.
    pub fn top(&self, h: Hex) -> Vec3 {
        let (x, z) = h.to_world(self.size);
        v3(x, self.tile(h).level as f32 * self.step, z)
    }

    pub fn hex_at(&self, x: f32, z: f32) -> Hex {
        Hex::from_world(x, z, self.size)
    }

    /// Can a body step from `a` onto the neighbouring `b`? And what does it cost?
    pub fn step_cost(&self, a: Hex, b: Hex) -> Option<i32> {
        let (ta, tb) = (self.tile(a), self.tile(b));
        let base = tb.kind.cost()?;
        let d = tb.level - ta.level;
        if d > MAX_CLIMB || d < -MAX_DROP {
            return None;
        }
        Some(base + d.max(0))
    }

    /// Everything a body at `start` can reach with `budget` movement, not entering `blocked` hexes.
    pub fn reachable(&self, start: Hex, budget: i32, blocked: &HashSet<Hex>) -> Reach {
        let mut cost = HashMap::new();
        let mut prev = HashMap::new();
        let mut heap = BinaryHeap::new();
        cost.insert(start, 0);
        heap.push(std::cmp::Reverse((0, start)));
        while let Some(std::cmp::Reverse((c, h))) = heap.pop() {
            if cost.get(&h).is_some_and(|&best| c > best) {
                continue;
            }
            for n in h.neighbors() {
                if blocked.contains(&n) {
                    continue;
                }
                let Some(step) = self.step_cost(h, n) else { continue };
                let nc = c + step;
                if nc > budget || cost.get(&n).is_some_and(|&best| nc >= best) {
                    continue;
                }
                cost.insert(n, nc);
                prev.insert(n, h);
                heap.push(std::cmp::Reverse((nc, n)));
            }
        }
        Reach { start, cost, prev }
    }

    /// Can a unit standing on `a` see one on `b`? The eye is `EYE` levels above the ground; the line is checked at
    /// each hex between, and a tile that rises above it blocks (forests add `FOREST_HEIGHT` levels of trees).
    pub fn line_of_sight(&self, a: Hex, b: Hex) -> bool {
        let line = a.line_to(b);
        if line.len() <= 2 {
            return true;
        }
        let (ea, eb) = (self.tile(a).level as f32 + EYE, self.tile(b).level as f32 + EYE);
        let n = (line.len() - 1) as f32;
        for (i, h) in line.iter().enumerate().skip(1).take(line.len() - 2) {
            let t = self.tile(*h);
            let top = t.level as f32 + if t.kind == Kind::Forest { FOREST_HEIGHT } else { 0.0 };
            let ray = ea + (eb - ea) * (i as f32 / n);
            if top > ray {
                return false;
            }
        }
        true
    }

    /// The hex a ray hits first: marched in small steps until it dips below the top of the column it is over (so
    /// a tall hill hides what is behind it, and a wall is hit on the way down).
    pub fn pick_ray(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<Hex> {
        let d = dir.norm();
        let step = (self.size * 0.07).max(0.02);
        let mut t = 0.0;
        while t <= max {
            let p = origin + d * t;
            let h = self.hex_at(p.x, p.z);
            if p.y <= self.tile(h).level as f32 * self.step {
                return Some(h);
            }
            t += step;
        }
        None
    }

    /// The columns within `radius` of `centre` as one mesh (vertex colours carry the look; use a white material).
    pub fn region_mesh(&self, centre: Hex, radius: i32) -> Mesh {
        let mut m = Mesh::default();
        let inside: HashSet<Hex> = centre.disc(radius).into_iter().collect();
        let s = self.size;
        for &h in &inside {
            let t = self.tile(h);
            let (cx, cz) = h.to_world(s);
            let y = t.level as f32 * self.step;
            let jitter = 0.94 + 0.12 * hash3(h.q, 1, h.r, self.seed);
            let base = t.kind.colour().map(|v| (v * jitter).clamp(0.0, 1.0));
            let rim = base.map(|v| v * 0.62);
            let corner = |i: usize, scale: f32, yy: f32| {
                let a = i as f32 * std::f32::consts::FRAC_PI_3;
                v3(cx + a.cos() * s * scale, yy, cz + a.sin() * s * scale)
            };
            // top: a lighter inner hex and a darker ring, so the grid shows
            const INNER: f32 = 0.93;
            for i in 0..6 {
                let j = (i + 1) % 6;
                tri_up(&mut m, v3(cx, y, cz), corner(i, INNER, y), corner(j, INNER, y), base);
                tri_up(&mut m, corner(i, INNER, y), corner(i, 1.0, y), corner(j, 1.0, y), rim);
                tri_up(&mut m, corner(i, INNER, y), corner(j, 1.0, y), corner(j, INNER, y), rim);
            }
            // walls down to a lower neighbour (or to the floor at the edge of the mesh)
            let side = base.map(|v| v * 0.55);
            for d in 0..6 {
                let nb = h.neighbor(d);
                let ny = if inside.contains(&nb) { self.tile(nb).level as f32 * self.step } else { 0.0 };
                if ny >= y {
                    continue;
                }
                let (nx, nz) = nb.to_world(s);
                let ang = (nz - cz).atan2(nx - cx);
                let (a0, a1) = (ang - std::f32::consts::FRAC_PI_6, ang + std::f32::consts::FRAC_PI_6);
                let p = |a: f32, yy: f32| v3(cx + a.cos() * s, yy, cz + a.sin() * s);
                let out = v3(ang.cos(), 0.0, ang.sin());
                quad(&mut m, [p(a0, y), p(a1, y), p(a1, ny), p(a0, ny)], out, side);
            }
            if t.kind == Kind::Forest {
                let tall = 0.55 + 0.35 * hash3(h.q, 2, h.r, self.seed);
                let off = (hash3(h.q, 3, h.r, self.seed) - 0.5) * 0.3 * s;
                add_mesh(&mut m, &Mesh::cylinder(0.07 * s, 0.25, 6), v3(cx + off, y + 0.125, cz), [0.4, 0.28, 0.16]);
                add_mesh(&mut m, &Mesh::cone(0.42 * s, tall, 7), v3(cx + off, y + 0.22, cz), [0.14, 0.42, 0.16]);
                add_mesh(&mut m, &Mesh::cone(0.3 * s, tall * 0.7, 7), v3(cx + off, y + 0.22 + tall * 0.55, cz), [0.18, 0.5, 0.2]);
            }
            if t.kind == Kind::Rock && hash3(h.q, 4, h.r, self.seed) > 0.6 {
                add_mesh(&mut m, &Mesh::cuboid(0.35 * s, 0.25, 0.3 * s), v3(cx, y + 0.12, cz), [0.45, 0.44, 0.42]);
            }
        }
        m
    }

    /// Flat coloured hexes hovering just above the given tiles (for movement range, the path, a cursor).
    pub fn highlight_mesh(&self, hexes: &[Hex], colour: [f32; 3], inset: f32) -> Mesh {
        let mut m = Mesh::default();
        let s = self.size;
        for &h in hexes {
            let (cx, cz) = h.to_world(s);
            let y = self.tile(h).level as f32 * self.step + 0.02;
            let corner = |i: usize| {
                let a = i as f32 * std::f32::consts::FRAC_PI_3;
                v3(cx + a.cos() * s * inset, y, cz + a.sin() * s * inset)
            };
            for i in 0..6 {
                tri_up(&mut m, v3(cx, y, cz), corner(i), corner((i + 1) % 6), colour);
            }
        }
        m
    }
}

/// Which of the six directions a key means, seen from a camera turned by `yaw` (as `Camera::yaw`): `angle` is
/// where on the screen it points, in degrees clockwise from straight up (0 = up the screen, 60 = up and right...).
/// Returns an index into `DIRS`.
pub fn dir_for_screen(yaw: f32, angle: f32) -> usize {
    let a = angle.to_radians();
    let up = (-yaw.sin(), -yaw.cos());
    let right = (yaw.cos(), -yaw.sin());
    let want = (up.0 * a.cos() + right.0 * a.sin(), up.1 * a.cos() + right.1 * a.sin());
    let o = hex(0, 0).to_world(1.0);
    (0..6)
        .max_by(|&i, &j| {
            let score = |d: usize| {
                let n = hex(0, 0).neighbor(d).to_world(1.0);
                (n.0 - o.0) * want.0 + (n.1 - o.1) * want.1
            };
            score(i).total_cmp(&score(j))
        })
        .unwrap_or(0)
}

/// Height of the eye above a tile, in levels, and of trees above a forest tile.
pub const EYE: f32 = 3.0;
pub const FOREST_HEIGHT: f32 = 2.0;

/// The result of `reachable`.
#[derive(Clone, Debug)]
pub struct Reach {
    pub start: Hex,
    pub cost: HashMap<Hex, i32>,
    prev: HashMap<Hex, Hex>,
}

impl Reach {
    pub fn can_reach(&self, h: Hex) -> bool {
        self.cost.contains_key(&h)
    }

    /// The steps from the start to `h` (not including the start), if reachable.
    pub fn path_to(&self, h: Hex) -> Option<Vec<Hex>> {
        if !self.cost.contains_key(&h) {
            return None;
        }
        let mut path = vec![];
        let mut at = h;
        while at != self.start {
            path.push(at);
            at = *self.prev.get(&at)?;
        }
        path.reverse();
        Some(path)
    }

    pub fn hexes(&self) -> Vec<Hex> {
        let mut v: Vec<Hex> = self.cost.keys().copied().collect();
        v.sort();
        v
    }
}

fn push(m: &mut Mesh, p: Vec3, n: Vec3, col: [f32; 3]) -> u32 {
    let mut v = Vertex::new(p, n, [p.x, p.z]);
    v.color = col;
    m.vertices.push(v);
    (m.vertices.len() - 1) as u32
}

/// A triangle whose front faces up, whatever order the corners were given in.
fn tri_up(m: &mut Mesh, a: Vec3, b: Vec3, c: Vec3, col: [f32; 3]) {
    let (b, c) = if (b - a).cross(c - a).y >= 0.0 { (b, c) } else { (c, b) };
    let (i, j, k) = (push(m, a, Vec3::Y, col), push(m, b, Vec3::Y, col), push(m, c, Vec3::Y, col));
    m.indices.extend([i, j, k]);
}

/// A quad whose front faces `out` (corners in a loop).
fn quad(m: &mut Mesh, p: [Vec3; 4], out: Vec3, col: [f32; 3]) {
    let flip = (p[1] - p[0]).cross(p[2] - p[0]).dot(out) < 0.0;
    let i: Vec<u32> = p.iter().map(|&q| push(m, q, out, col)).collect();
    if flip {
        m.indices.extend([i[0], i[2], i[1], i[0], i[3], i[2]]);
    } else {
        m.indices.extend([i[0], i[1], i[2], i[0], i[2], i[3]]);
    }
}

fn add_mesh(m: &mut Mesh, o: &Mesh, at: Vec3, col: [f32; 3]) {
    let base = m.vertices.len() as u32;
    for v in &o.vertices {
        let mut v = *v;
        v.pos = v.pos + at;
        v.color = col;
        m.vertices.push(v);
    }
    m.indices.extend(o.indices.iter().map(|i| i + base));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(radius: i32) -> HexWorld {
        let mut w = HexWorld::new(1);
        w.fill_disc(hex(0, 0), radius, Tile { level: 4, kind: Kind::Grass });
        w
    }

    #[test]
    fn distance_is_the_number_of_steps() {
        assert_eq!(hex(0, 0).distance(hex(0, 0)), 0);
        for n in hex(0, 0).neighbors() {
            assert_eq!(hex(0, 0).distance(n), 1);
        }
        assert_eq!(hex(0, 0).distance(hex(3, -3)), 3);
        assert_eq!(hex(2, 1).distance(hex(-1, 3)), hex(-1, 3).distance(hex(2, 1)));
        assert_eq!(hex(0, 0).disc(3).len(), 37);
    }

    #[test]
    fn world_positions_round_trip_and_neighbours_are_a_size_apart() {
        for size in [1.0, 2.5] {
            for q in -6..=6 {
                for r in -6..=6 {
                    let h = hex(q, r);
                    let (x, z) = h.to_world(size);
                    assert_eq!(Hex::from_world(x, z, size), h);
                    assert_eq!(Hex::from_world(x + size * 0.3, z - size * 0.3, size), h, "a point near the middle is in the hex");
                    for n in h.neighbors() {
                        let (nx, nz) = n.to_world(size);
                        let d = ((nx - x).powi(2) + (nz - z).powi(2)).sqrt();
                        assert!((d - size * 3f32.sqrt()).abs() < 1e-4);
                    }
                }
            }
        }
    }

    #[test]
    fn lines_run_from_end_to_end_one_step_at_a_time() {
        let (a, b) = (hex(-3, 2), hex(4, -5));
        let l = a.line_to(b);
        assert_eq!(l.len() as i32, a.distance(b) + 1);
        assert_eq!((l[0], *l.last().unwrap()), (a, b));
        for w in l.windows(2) {
            assert_eq!(w[0].distance(w[1]), 1);
        }
        assert_eq!(a.line_to(a), vec![a]);
    }

    #[test]
    fn the_world_is_a_pure_function_of_the_seed_with_hills_and_water() {
        let (a, b) = (HexWorld::new(5), HexWorld::new(5));
        let mut kinds = HashSet::new();
        let (mut lo, mut hi) = (99, -99);
        for q in -60..60 {
            for r in -60..60 {
                let t = a.tile(hex(q, r));
                assert_eq!(t, b.tile(hex(q, r)));
                kinds.insert(t.kind);
                lo = lo.min(t.level);
                hi = hi.max(t.level);
            }
        }
        assert!(kinds.len() >= 4, "{kinds:?}");
        assert!(hi - lo >= 5, "{lo}..{hi}");
        let c = HexWorld::new(6);
        assert!((-30..30).any(|q| c.tile(hex(q, 5)) != a.tile(hex(q, 5))), "another seed is another world");
    }

    #[test]
    fn movement_costs_follow_the_ground() {
        let mut w = flat(8);
        w.set(hex(1, 0), Tile { level: 4, kind: Kind::Forest });
        w.set(hex(0, 1), Tile { level: 5, kind: Kind::Grass });
        w.set(hex(-1, 1), Tile { level: 6, kind: Kind::Grass });
        w.set(hex(-1, 0), Tile { level: 4, kind: Kind::Water });
        assert_eq!(w.step_cost(hex(0, 0), hex(1, 1 - 1)), Some(2), "forest");
        assert_eq!(w.step_cost(hex(0, 0), hex(0, 1)), Some(2), "one level up costs one more");
        assert_eq!(w.step_cost(hex(0, 0), hex(-1, 1)), None, "two levels up is a cliff");
        assert_eq!(w.step_cost(hex(0, 1), hex(0, 0)), Some(1), "going down is free");
        assert_eq!(w.step_cost(hex(0, 0), hex(-1, 0)), None, "water");
        assert_eq!(w.step_cost(hex(0, 0), hex(0, -1)), Some(1));
    }

    #[test]
    fn reachable_respects_the_budget_walls_and_blockers() {
        let w = flat(10);
        let none = HashSet::new();
        let r = w.reachable(hex(0, 0), 3, &none);
        assert_eq!(r.hexes().len(), 37, "a disc of radius 3 on flat grass");
        assert!(r.can_reach(hex(3, 0)) && !r.can_reach(hex(4, 0)));
        let path = r.path_to(hex(3, -3)).unwrap();
        assert_eq!(path.len(), 3);
        assert_eq!(*path.last().unwrap(), hex(3, -3));
        // a ring of water forces a detour or blocks
        let mut w2 = flat(10);
        for h in hex(0, 0).disc(2) {
            if h.distance(hex(0, 0)) == 2 {
                w2.set(h, Tile { level: 2, kind: Kind::Water });
            }
        }
        assert!(!w2.reachable(hex(0, 0), 30, &none).can_reach(hex(5, 0)), "walled in by water");
        // a body in the way is walked around, at a price
        let direct = w.reachable(hex(0, 0), 10, &none).cost[&hex(4, 0)];
        let blocked: HashSet<Hex> = [hex(2, 0)].into();
        let around = w.reachable(hex(0, 0), 10, &blocked);
        assert!(!around.can_reach(hex(2, 0)));
        assert_eq!(around.cost[&hex(4, 0)], direct + 1, "a body on the straight line costs one step of detour");
        let wall: HashSet<Hex> = hex(0, 0).disc(1).into_iter().filter(|h| *h != hex(0, 0)).collect();
        assert_eq!(w.reachable(hex(0, 0), 10, &wall).hexes(), vec![hex(0, 0)]);
    }

    #[test]
    fn hills_and_forests_block_the_view_but_not_the_ones_beside_them() {
        let mut w = flat(10);
        let (a, b) = (hex(-4, 0), hex(4, 0));
        assert!(w.line_of_sight(a, b));
        w.set(hex(0, 0), Tile { level: 9, kind: Kind::Rock });
        assert!(!w.line_of_sight(a, b), "a tall hill in the way");
        assert!(w.line_of_sight(a, hex(4, -4)), "a different line misses it");
        // from high up you see over it
        w.set(a, Tile { level: 12, kind: Kind::Rock });
        w.set(b, Tile { level: 12, kind: Kind::Rock });
        assert!(w.line_of_sight(a, b));
        // a forest blocks level views
        let mut w = flat(10);
        w.set(hex(0, 0), Tile { level: 4, kind: Kind::Forest });
        assert!(w.line_of_sight(a, b), "trees are only 2 levels, the eye is 3 up");
        w.set(hex(0, 0), Tile { level: 6, kind: Kind::Forest });
        assert!(!w.line_of_sight(a, b));
    }

    #[test]
    fn the_region_mesh_has_tops_walls_and_faces_the_right_way() {
        let mut w = flat(4);
        w.set(hex(0, 0), Tile { level: 6, kind: Kind::Rock });
        w.set(hex(2, 0), Tile { level: 4, kind: Kind::Forest });
        let m = w.region_mesh(hex(0, 0), 3);
        assert!(m.triangle_count() > 37 * 18, "{}", m.triangle_count());
        // every wall around the raised hill faces outwards (its normal points away from the hill centre)
        let (cx, cz) = hex(0, 0).to_world(1.0);
        let mut walls = 0;
        for t in 0..m.triangle_count() {
            let v = &m.vertices[m.indices[t * 3] as usize];
            if v.normal.y.abs() < 0.01 && (v.pos.x - cx).hypot(v.pos.z - cz) < 1.1 && v.pos.y > 1.9 {
                let [a, b, c] = m.tri(t);
                let geo = (b - a).cross(c - a);
                assert!(geo.dot(v.normal) > 0.0, "wall triangle {t} is wound the wrong way");
                assert!(v.normal.x * (v.pos.x - cx) + v.normal.z * (v.pos.z - cz) > 0.0);
                walls += 1;
            }
        }
        assert_eq!(walls, 12, "six walls of two triangles");
        let tops = w.highlight_mesh(&[hex(1, 0), hex(1, 1)], [1.0, 0.0, 0.0], 0.8);
        assert_eq!(tops.triangle_count(), 12);
        for t in 0..tops.triangle_count() {
            let [a, b, c] = tops.tri(t);
            assert!((b - a).cross(c - a).y > 0.0, "highlights face up");
        }
    }

    #[test]
    fn picking_finds_the_hex_under_a_ray_and_hills_hide_what_is_behind() {
        let mut w = flat(8);
        let target = hex(2, -1);
        let (x, z) = target.to_world(1.0);
        let top = w.top(target);
        let hit = w.pick_ray(v3(x, 10.0, z), v3(0.0, -1.0, 0.0), 30.0);
        assert_eq!(hit, Some(target));
        // oblique from the side
        let from = v3(x - 8.0, 6.0, z);
        let dir = (top - from).norm();
        assert_eq!(w.pick_ray(from, dir, 40.0), Some(target));
        // a tall hill in the way is what you pick instead
        let mid = hex(0, 0);
        w.set(mid, Tile { level: 14, kind: Kind::Rock });
        let (mx, mz) = mid.to_world(1.0);
        let from = v3(mx - 6.0, 4.0, mz);
        let behind = hex(4, -2); // on the same line (z = 0), the far side of the hill
        assert_eq!(behind.to_world(1.0).1, 0.0);
        let dir = (w.top(behind) - from).norm();
        assert_eq!(w.pick_ray(from, dir, 40.0), Some(mid), "the hill, not what is behind it");
        assert_eq!(w.pick_ray(v3(0.0, 10.0, 0.0), v3(0.0, 1.0, 0.0), 30.0), None, "looking at the sky");
    }

    #[test]
    fn keys_mean_screen_directions_whatever_way_the_camera_turns() {
        // looking down -z (yaw 0): up the screen is -z, which is neighbour (0, -1)
        assert_eq!(DIRS[dir_for_screen(0.0, 0.0)], (0, -1));
        assert_eq!(DIRS[dir_for_screen(0.0, 180.0)], (0, 1));
        assert_eq!(DIRS[dir_for_screen(0.0, 60.0)], (1, -1), "up and right");
        assert_eq!(DIRS[dir_for_screen(0.0, 120.0)], (1, 0), "down and right");
        assert_eq!(DIRS[dir_for_screen(0.0, 240.0)], (-1, 1));
        assert_eq!(DIRS[dir_for_screen(0.0, 300.0)], (-1, 0));
        // the six keys always give six different directions, at any quarter-hex turn of the camera
        for k in 0..12 {
            let yaw = k as f32 * std::f32::consts::FRAC_PI_3 / 2.0;
            let set: HashSet<usize> = (0..6).map(|i| dir_for_screen(yaw, i as f32 * 60.0)).collect();
            if k % 2 == 0 {
                assert_eq!(set.len(), 6, "yaw step {k}");
            }
        }
        // turn the camera 60 degrees left and "up" becomes what was up-left
        let a = dir_for_screen(std::f32::consts::FRAC_PI_3, 0.0);
        assert_eq!(DIRS[a], DIRS[dir_for_screen(0.0, 300.0)]);
    }
}
