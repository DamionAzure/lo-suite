//! Procedural worlds, built from seeds and simple 2D grids.
//!
//! * **`Overworld`**: an endless world made of bounded square *instances*. Each instance's terrain comes from
//!   the world seed plus the instance's grid position, and fades to one shared border height at its edges, so
//!   the seam is gentle. Walk past the limit in X or Z and `Overworld::step_edges` puts you at the opposite
//!   coordinate of the neighbouring instance, creating it the first time. Instances are numbered in the order
//!   they are discovered ("Overworld 0, 1, 2, ..."), and walking back through the same edge returns you to the
//!   instance you came from, because instances are looked up by grid position.
//! * **Villages and props**: each instance can hold a village (a `Grid<Tile>` layout on flattened ground) and
//!   trees and rocks scattered with a coarse occupancy grid.
//! * **`maze`**, **`dungeon`**: tile maps (`Grid<Tile>`) turned into walls and floors by `tiles_mesh`.
//! * **`voxel_columns`** / **`voxel_mesh`**: a `Grid<u8>` of column heights turned into blocky terrain.
//!
//! Everything is deterministic: the same seed (and grid position) always gives the same world, in any order of
//! discovery. Generators produce plain data first (heights, tiles, props) and meshes second, so tests can check
//! the data without drawing anything.
use crate::grid::Grid;
use crate::math::*;
use crate::mesh::{Mesh, Vertex};
use crate::scene::{Fog, Light, Material, Node, Scene, Sky};
use crate::terrain::{fbm, Terrain};
use std::collections::HashMap;

// ---------------------------------------------------------------- random numbers

/// A small, fast, seedable random number generator (splitmix64).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next_u32(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 32) as u32
    }
    /// In 0..1.
    pub fn f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f32()
    }
    /// In 0..n (0 if n is 0).
    pub fn below(&mut self, n: u32) -> u32 {
        if n == 0 { 0 } else { self.next_u32() % n }
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }
}

/// One seed per instance: the world seed mixed with the instance's grid position. (x, z) and (z, x) differ.
pub fn mix_seed(seed: u32, gx: i32, gz: i32) -> u32 {
    let mut h = seed ^ (gx as u32).wrapping_mul(0x9E37_79B1) ^ (gz as u32).wrapping_mul(0x85EB_CA6B).rotate_left(13);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^ (h >> 16)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

// ---------------------------------------------------------------- tiles and meshes from grids

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tile {
    #[default]
    Empty,
    Wall,
    Floor,
    Road,
    House,
    Well,
}

impl Tile {
    /// Whether you can walk through it (everything but walls and houses).
    pub fn open(self) -> bool {
        !matches!(self, Tile::Wall | Tile::House)
    }
}

/// Add a quad whose corners may be given in either order: the winding is fixed so it faces along `n`.
fn push_quad(m: &mut Mesh, mut p: [Vec3; 4], n: Vec3, color: [f32; 3]) {
    if (p[1] - p[0]).cross(p[2] - p[0]).dot(n) < 0.0 {
        p.reverse();
    }
    let base = m.vertices.len() as u32;
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for i in 0..4 {
        let mut v = Vertex::new(p[i], n, uv[i]);
        v.color = color;
        m.vertices.push(v);
    }
    m.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn jitter(c: [f32; 3], k: f32) -> [f32; 3] {
    c.map(|v| (v * (0.9 + 0.2 * k)).clamp(0.0, 1.0))
}

fn cell_hash(x: i32, z: i32, seed: u32) -> f32 {
    (mix_seed(seed, x, z) & 0xFFFF) as f32 / 65_535.0
}

/// Floors and walls for a tile map, centred on the origin: `cell` metres per tile, walls `wall_h` tall. Only the
/// wall faces that look onto open tiles are made. With `ceiling`, open tiles get a roof too. White material,
/// vertex colours do the tinting.
pub fn tiles_mesh(grid: &Grid<Tile>, cell: f32, wall_h: f32, ceiling: bool) -> Mesh {
    let (ox, oz) = (-(grid.w as f32) * cell / 2.0, -(grid.h as f32) * cell / 2.0);
    let mut m = Mesh::default();
    for (x, z, t) in grid.iter() {
        let (x0, z0) = (ox + x as f32 * cell, oz + z as f32 * cell);
        let (x1, z1) = (x0 + cell, z0 + cell);
        let k = cell_hash(x, z, 77);
        if *t == Tile::Wall {
            let col = jitter([0.46, 0.44, 0.42], k);
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                if !matches!(grid.get(x + dx, z + dz), Some(n) if *n != Tile::Wall) {
                    continue;
                }
                let n = v3(dx as f32, 0.0, dz as f32);
                let (a, b) = if dx != 0 {
                    let xe = if dx > 0 { x1 } else { x0 };
                    (v3(xe, 0.0, z0), v3(xe, 0.0, z1))
                } else {
                    let ze = if dz > 0 { z1 } else { z0 };
                    (v3(x0, 0.0, ze), v3(x1, 0.0, ze))
                };
                push_quad(&mut m, [a, b, b + v3(0.0, wall_h, 0.0), a + v3(0.0, wall_h, 0.0)], n, col);
            }
        } else {
            let col = match t {
                Tile::Road => jitter([0.6, 0.52, 0.38], k),
                _ => jitter([0.34, 0.31, 0.28], k),
            };
            push_quad(&mut m, [v3(x0, 0.0, z0), v3(x0, 0.0, z1), v3(x1, 0.0, z1), v3(x1, 0.0, z0)], Vec3::Y, col);
            if ceiling {
                push_quad(&mut m, [v3(x0, wall_h, z0), v3(x0, wall_h, z1), v3(x1, wall_h, z1), v3(x1, wall_h, z0)], -Vec3::Y, [0.25, 0.24, 0.23]);
            }
        }
    }
    m
}

/// World x, z of the middle of tile (x, z) for a grid drawn by `tiles_mesh`.
pub fn tile_centre(grid: &Grid<Tile>, cell: f32, x: i32, z: i32) -> (f32, f32) {
    (-(grid.w as f32) * cell / 2.0 + (x as f32 + 0.5) * cell, -(grid.h as f32) * cell / 2.0 + (z as f32 + 0.5) * cell)
}

/// How many open tiles can be reached from `from` by walking along edges (0 if `from` is not open).
pub fn reachable(grid: &Grid<Tile>, from: (i32, i32)) -> usize {
    if !matches!(grid.get(from.0, from.1), Some(t) if t.open()) {
        return 0;
    }
    let mut seen = Grid::new(grid.w, grid.h, false);
    let mut stack = vec![from];
    seen.set(from.0, from.1, true);
    let mut n = 0;
    while let Some((x, z)) = stack.pop() {
        n += 1;
        for (a, b) in grid.neighbours4(x, z) {
            if grid.get(a, b).is_some_and(|t| t.open()) && seen.get(a, b) == Some(&false) {
                seen.set(a, b, true);
                stack.push((a, b));
            }
        }
    }
    n
}

/// A scene around a tile map (a maze, a dungeon) lit by a few point lights, with the camera on the first open tile.
pub fn tiles_scene(grid: &Grid<Tile>, cell: f32, wall_h: f32) -> Scene {
    let mut s = Scene::default();
    s.ambient = [0.2, 0.2, 0.24];
    s.sky = Sky { zenith: [0.02; 3], horizon: [0.04; 3], ground: [0.02; 3], sun: Vec3::ZERO };
    s.fog = Some(Fog { color: [0.03, 0.03, 0.04], start: 6.0, end: 28.0 });
    let mi = s.add_mesh(tiles_mesh(grid, cell, wall_h, true));
    let mat = s.add_material(Material::color(1.0, 1.0, 1.0));
    s.add_node(Node::new("tiles", mi, mat).solid());
    let mut first = None;
    let mut k = 0;
    for (x, z, t) in grid.iter() {
        if t.open() {
            let (cx, cz) = tile_centre(grid, cell, x, z);
            first.get_or_insert((cx, cz));
            if k % 9 == 0 {
                s.lights.push(Light::Point { pos: v3(cx, wall_h * 0.8, cz), color: [1.0, 0.8, 0.5], range: cell * 7.0 });
            }
            k += 1;
        }
    }
    let (cx, cz) = first.unwrap_or((0.0, 0.0));
    s.camera.pos = v3(cx, 1.6, cz);
    s
}

// ---------------------------------------------------------------- mazes and dungeons

/// A perfect maze (exactly one path between any two cells): `cw` by `ch` cells in a `(2cw+1)` by `(2ch+1)` tile
/// grid, cells at odd coordinates, carved by a randomised depth-first walk. Start at (1, 1).
pub fn maze(cw: usize, ch: usize, seed: u32) -> Grid<Tile> {
    let (cw, ch) = (cw.max(1), ch.max(1));
    let mut g = Grid::new(cw * 2 + 1, ch * 2 + 1, Tile::Wall);
    let mut rng = Rng::new(seed as u64);
    let mut stack = vec![(1i32, 1i32)];
    g.set(1, 1, Tile::Floor);
    while let Some(&(x, z)) = stack.last() {
        let mut options: Vec<(i32, i32)> = [(2, 0), (-2, 0), (0, 2), (0, -2)]
            .into_iter()
            .map(|(dx, dz)| (x + dx, z + dz))
            .filter(|&(a, b)| g.get(a, b) == Some(&Tile::Wall) && a > 0 && b > 0 && a < g.w as i32 - 1 && b < g.h as i32 - 1)
            .collect();
        if options.is_empty() {
            stack.pop();
            continue;
        }
        let (a, b) = options.swap_remove(rng.below(options.len() as u32) as usize);
        g.set((x + a) / 2, (z + b) / 2, Tile::Floor);
        g.set(a, b, Tile::Floor);
        stack.push((a, b));
    }
    g
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    pub x: i32,
    pub z: i32,
    pub w: i32,
    pub h: i32,
}

impl Room {
    pub fn centre(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.z + self.h / 2)
    }
    fn overlaps(&self, o: &Room, pad: i32) -> bool {
        self.x - pad < o.x + o.w && o.x - pad < self.x + self.w && self.z - pad < o.z + o.h && o.z - pad < self.z + self.h
    }
}

pub struct Dungeon {
    pub grid: Grid<Tile>,
    pub rooms: Vec<Room>,
}

/// Rooms (4 to 9 tiles a side, never touching) joined one to the next by L-shaped corridors, so every room can be
/// reached from every other.
pub fn dungeon(w: usize, h: usize, seed: u32, attempts: usize) -> Dungeon {
    let (w, h) = (w.max(16), h.max(16));
    let mut g = Grid::new(w, h, Tile::Wall);
    let mut rng = Rng::new(seed as u64 ^ 0xD00D);
    let mut rooms: Vec<Room> = vec![];
    for _ in 0..attempts {
        let (rw, rh) = (4 + rng.below(6) as i32, 4 + rng.below(6) as i32);
        let (rx, rz) = (1 + rng.below((w as i32 - rw - 2) as u32) as i32, 1 + rng.below((h as i32 - rh - 2) as u32) as i32);
        let r = Room { x: rx, z: rz, w: rw, h: rh };
        if rooms.iter().any(|o| r.overlaps(o, 2)) {
            continue;
        }
        for z in r.z..r.z + r.h {
            for x in r.x..r.x + r.w {
                g.set(x, z, Tile::Floor);
            }
        }
        if let Some(prev) = rooms.last() {
            let ((ax, az), (bx, bz)) = (prev.centre(), r.centre());
            let horizontal_first = rng.chance(0.5);
            let (cx, cz) = if horizontal_first { (bx, az) } else { (ax, bz) };
            for (p, q) in [((ax, az), (cx, cz)), ((cx, cz), (bx, bz))] {
                for z in p.1.min(q.1)..=p.1.max(q.1) {
                    for x in p.0.min(q.0)..=p.0.max(q.0) {
                        g.set(x, z, Tile::Floor);
                    }
                }
            }
        }
        rooms.push(r);
    }
    Dungeon { grid: g, rooms }
}

// ---------------------------------------------------------------- voxel columns

/// Column heights (in blocks, 0..=`max_h`) from layered noise: a `Grid<u8>` is all a blocky world needs.
pub fn voxel_columns(w: usize, h: usize, seed: u32, max_h: u8) -> Grid<u8> {
    let mut g = Grid::new(w, h, 0u8);
    for z in 0..h {
        for x in 0..w {
            let n = fbm(x as f32 / 18.0, z as f32 / 18.0, seed, 4);
            let v = ((n - 0.25) * 2.0).clamp(0.0, 1.0) * max_h as f32;
            g.set(x as i32, z as i32, v.round() as u8);
        }
    }
    g
}

/// Blocks as a mesh: a top face per column and side faces only where a neighbour is lower (the world's rim goes
/// down to zero). Centred on the origin, `block` metres a side.
pub fn voxel_mesh(cols: &Grid<u8>, block: f32) -> Mesh {
    let (ox, oz) = (-(cols.w as f32) * block / 2.0, -(cols.h as f32) * block / 2.0);
    let mut m = Mesh::default();
    let top_col = |hgt: u8, k: f32| {
        let c = match hgt {
            0..=2 => [0.76, 0.7, 0.5],
            3..=9 => [0.3, 0.55, 0.2],
            10..=15 => [0.45, 0.43, 0.4],
            _ => [0.95, 0.96, 1.0],
        };
        jitter(c, k)
    };
    for (x, z, &hgt) in cols.iter() {
        if hgt == 0 {
            continue;
        }
        let (x0, z0) = (ox + x as f32 * block, oz + z as f32 * block);
        let (x1, z1) = (x0 + block, z0 + block);
        let y = hgt as f32 * block;
        let k = cell_hash(x, z, 5);
        push_quad(&mut m, [v3(x0, y, z0), v3(x0, y, z1), v3(x1, y, z1), v3(x1, y, z0)], Vec3::Y, top_col(hgt, k));
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let nh = cols.get(x + dx, z + dz).copied().unwrap_or(0);
            if nh >= hgt {
                continue;
            }
            let (ylo, n) = (nh as f32 * block, v3(dx as f32, 0.0, dz as f32));
            let (a, b) = if dx != 0 {
                let xe = if dx > 0 { x1 } else { x0 };
                (v3(xe, ylo, z0), v3(xe, ylo, z1))
            } else {
                let ze = if dz > 0 { z1 } else { z0 };
                (v3(x0, ylo, ze), v3(x1, ylo, ze))
            };
            push_quad(&mut m, [a, b, b + v3(0.0, y - ylo, 0.0), a + v3(0.0, y - ylo, 0.0)], n, jitter([0.4, 0.3, 0.2], k));
        }
    }
    m
}

// ---------------------------------------------------------------- villages and props

#[derive(Clone, Debug)]
pub struct Village {
    /// World x, z of the village middle.
    pub centre: (f32, f32),
    /// Metres per tile.
    pub tile: f32,
    /// Height of the flattened ground it stands on.
    pub ground: f32,
    pub layout: Grid<Tile>,
}

impl Village {
    pub const TILES: usize = 11;

    fn generate(rng: &mut Rng, centre: (f32, f32), tile: f32, ground: f32) -> Village {
        let n = Self::TILES as i32;
        let c = n / 2;
        let mut g = Grid::new(Self::TILES, Self::TILES, Tile::Empty);
        // a main street along x and a cross street along z, each shortened a little at a random end
        let (a0, a1) = (rng.below(3) as i32, n - 1 - rng.below(3) as i32);
        let (b0, b1) = (rng.below(3) as i32, n - 1 - rng.below(3) as i32);
        for x in a0..=a1 {
            g.set(x, c, Tile::Road);
        }
        for z in b0..=b1 {
            g.set(c, z, Tile::Road);
        }
        for dz in -1..=1 {
            for dx in -1..=1 {
                g.set(c + dx, c + dz, Tile::Road);
            }
        }
        g.set(c, c, Tile::Well);
        let spots: Vec<(i32, i32)> = g.iter().filter(|(x, z, t)| **t == Tile::Empty && g.neighbours4(*x, *z).any(|(a, b)| g.get(a, b) == Some(&Tile::Road))).map(|(x, z, _)| (x, z)).collect();
        for (x, z) in spots {
            if rng.chance(0.6) {
                g.set(x, z, Tile::House);
            }
        }
        Village { centre, tile, ground, layout: g }
    }

    /// Half the side of the village square, in metres.
    pub fn half(&self) -> f32 {
        self.layout.w as f32 * self.tile / 2.0
    }

    pub fn tile_xz(&self, x: i32, z: i32) -> (f32, f32) {
        (self.centre.0 - self.half() + (x as f32 + 0.5) * self.tile, self.centre.1 - self.half() + (z as f32 + 0.5) * self.tile)
    }

    pub fn contains(&self, x: f32, z: f32, margin: f32) -> bool {
        (x - self.centre.0).abs() < self.half() + margin && (z - self.centre.1).abs() < self.half() + margin
    }

    pub fn houses(&self) -> usize {
        self.layout.count(&Tile::House)
    }

    /// Houses (walls, a pyramid roof, a door on the side facing the street), roads and the well, as one mesh.
    pub fn mesh(&self) -> Mesh {
        let mut m = Mesh::default();
        let t = self.tile;
        let g = self.ground;
        let body = t * 0.78;
        for (x, z, tile) in self.layout.iter() {
            let (cx, cz) = self.tile_xz(x, z);
            let k = cell_hash(x, z, 31);
            match tile {
                Tile::Road | Tile::Well => {
                    let h = t / 2.0;
                    push_quad(&mut m, [v3(cx - h, g + 0.03, cz - h), v3(cx - h, g + 0.03, cz + h), v3(cx + h, g + 0.03, cz + h), v3(cx + h, g + 0.03, cz - h)], Vec3::Y, jitter([0.62, 0.54, 0.4], k));
                    if *tile == Tile::Well {
                        m.merge(&Mesh::cylinder(0.9, 0.9, 12).transformed(&Mat4::translation(v3(cx, g + 0.45, cz))).tinted([0.5, 0.5, 0.52]));
                    }
                }
                Tile::House => {
                    let wall_h = 2.4;
                    m.merge(&Mesh::cuboid(body, wall_h, body).transformed(&Mat4::translation(v3(cx, g + wall_h / 2.0, cz))).tinted(jitter([0.86, 0.8, 0.68], k)));
                    let r = body / 2.0 * std::f32::consts::SQRT_2 * 1.15;
                    let roof = Mat4::trs(v3(cx, g + wall_h, cz), Quat::axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_4), v3(1.0, 1.0, 1.0));
                    m.merge(&Mesh::cone(r, 1.6, 4).transformed(&roof).tinted(jitter([0.62, 0.22, 0.16], k)));
                    if let Some((dx, dz)) = self.layout.neighbours4(x, z).map(|(a, b)| (a - x, b - z)).find(|&(dx, dz)| self.layout.get(x + dx, z + dz) == Some(&Tile::Road)) {
                        let off = body / 2.0 + 0.02;
                        let size = if dx != 0 { (0.1, 1.5, 0.7) } else { (0.7, 1.5, 0.1) };
                        let at = v3(cx + dx as f32 * off, g + 0.75, cz + dz as f32 * off);
                        m.merge(&Mesh::cuboid(size.0, size.1, size.2).transformed(&Mat4::translation(at)).tinted([0.3, 0.2, 0.12]));
                    }
                }
                _ => {}
            }
        }
        m
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Pine,
    Rock,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    pub pos: Vec3,
    pub scale: f32,
    pub yaw: f32,
    /// 0..1, picks a shade so no two trees look stamped.
    pub tint: f32,
}

// ---------------------------------------------------------------- the overworld

#[derive(Clone, Debug)]
pub struct OverworldConfig {
    pub seed: u32,
    /// Terrain points per side of an instance (odd, so there is a middle point).
    pub cols: usize,
    /// Metres between terrain points.
    pub cell: f32,
    pub amplitude: f32,
    pub wavelength: f32,
    /// The height every instance edge fades to (so neighbours meet at the same level).
    pub border_height: f32,
    /// How far in from the edge the fade reaches, in metres.
    pub fade: f32,
    /// Stop this far inside the terrain's last row, so the walker always has ground underfoot when it wraps.
    pub margin: f32,
    /// Water fills valleys below this height (None for a dry world).
    pub water_level: Option<f32>,
    pub villages: bool,
}

impl OverworldConfig {
    pub fn new(seed: u32) -> OverworldConfig {
        OverworldConfig { seed, cols: 129, cell: 1.0, amplitude: 9.0, wavelength: 38.0, border_height: 0.0, fade: 22.0, margin: 1.5, water_level: Some(-1.6), villages: true }
    }

    /// Distance from the middle to the terrain's edge.
    pub fn half(&self) -> f32 {
        (self.cols - 1) as f32 * self.cell / 2.0
    }
}

/// One bounded square of the endless world.
#[derive(Clone, Debug)]
pub struct Instance {
    /// Discovery number: "Overworld {id}".
    pub id: usize,
    /// Where it sits in the grid of instances (the first is (0, 0), +x east, +z south).
    pub grid: (i32, i32),
    pub terrain: Terrain,
    pub village: Option<Village>,
    pub props: Vec<Prop>,
}

impl Instance {
    pub fn name(&self) -> String {
        format!("Overworld {}", self.id)
    }
}

/// What happened when a body crossed an instance limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    pub from: usize,
    pub to: usize,
    /// Where the body is now, in the new instance (height follows the ground).
    pub pos: Vec3,
    /// True if the new instance did not exist until now.
    pub discovered: bool,
}

pub struct Overworld {
    pub cfg: OverworldConfig,
    /// In discovery order: `instances[n].id == n`.
    pub instances: Vec<Instance>,
    by_grid: HashMap<(i32, i32), usize>,
    pub current: usize,
}

impl Overworld {
    pub fn new(cfg: OverworldConfig) -> Overworld {
        let mut w = Overworld { cfg, instances: vec![], by_grid: HashMap::new(), current: 0 };
        w.instance_at((0, 0));
        w
    }

    /// The distance from the middle at which a body wraps.
    pub fn limit(&self) -> f32 {
        self.cfg.half() - self.cfg.margin
    }

    pub fn current(&self) -> &Instance {
        &self.instances[self.current]
    }

    pub fn find(&self, grid: (i32, i32)) -> Option<usize> {
        self.by_grid.get(&grid).copied()
    }

    /// The id of the instance at a grid position, generating it if this is the first visit.
    pub fn instance_at(&mut self, grid: (i32, i32)) -> usize {
        if let Some(&id) = self.by_grid.get(&grid) {
            return id;
        }
        let id = self.instances.len();
        let inst = generate_instance(&self.cfg, id, grid);
        self.instances.push(inst);
        self.by_grid.insert(grid, id);
        id
    }

    /// Where a new arrival starts in the first instance: the level clearing at the middle.
    pub fn spawn_point(&self) -> Vec3 {
        v3(0.0, self.instances[0].terrain.height_at(0.0, 0.0) + 0.1, 0.0)
    }

    /// Call every frame with the body's position. Past the limit in x or z the body reappears at the opposite
    /// coordinate of the neighbouring instance (made on first arrival), which becomes the current one. Passing
    /// both limits at once goes to the diagonal neighbour. Returns `None` while the body is inside.
    pub fn step_edges(&mut self, pos: Vec3) -> Option<Crossing> {
        let limit = self.limit();
        let dir = |v: f32| if v > limit { 1 } else if v < -limit { -1 } else { 0 };
        let (dx, dz) = (dir(pos.x), dir(pos.z));
        if dx == 0 && dz == 0 {
            return None;
        }
        let from = self.current;
        let (gx, gz) = self.instances[from].grid;
        let known = self.instances.len();
        let to = self.instance_at((gx + dx, gz + dz));
        let new = v3(pos.x - dx as f32 * 2.0 * limit, pos.y, pos.z - dz as f32 * 2.0 * limit);
        let dy = self.instances[to].terrain.height_at(new.x, new.z) - self.instances[from].terrain.height_at(pos.x, pos.z);
        self.current = to;
        Some(Crossing { from, to, pos: v3(new.x, new.y + dy, new.z), discovered: to >= known })
    }

    /// A scene for one instance: terrain, props, village, water, sky, sun and fog. The camera is left at the
    /// origin; place it (or a `Walker`) yourself.
    pub fn scene(&self, id: usize) -> Scene {
        build_scene(&self.cfg, &self.instances[id])
    }
}

fn generate_terrain(cfg: &OverworldConfig, grid: (i32, i32)) -> Terrain {
    let mut t = Terrain::flat(cfg.cols, cfg.cols, cfg.cell);
    let half = cfg.half();
    let s = mix_seed(cfg.seed, grid.0, grid.1);
    for j in 0..t.rows {
        for i in 0..t.cols {
            let (x, z) = t.world_xz(i, j);
            let n = (fbm(x / cfg.wavelength, z / cfg.wavelength, s, 5) - 0.5) * 2.0;
            let edge = half - x.abs().max(z.abs());
            let mut k = smooth(edge / cfg.fade);
            if grid == (0, 0) {
                // a level clearing to start in
                k *= smooth((x.hypot(z) - 7.0) / 7.0);
            }
            t.heights[j * t.cols + i] = cfg.border_height + n * cfg.amplitude * k;
        }
    }
    t
}

fn generate_instance(cfg: &OverworldConfig, id: usize, grid: (i32, i32)) -> Instance {
    let mut terrain = generate_terrain(cfg, grid);
    let s = mix_seed(cfg.seed, grid.0, grid.1);
    let mut rng = Rng::new(s as u64);
    let half = cfg.half();
    let water = cfg.water_level.unwrap_or(f32::MIN);

    let mut village = None;
    if cfg.villages && (grid == (0, 0) || rng.chance(0.65)) {
        let tile = 3.0;
        let reach = Village::TILES as f32 * tile / 2.0 + 8.0;
        let max_c = (half - reach - 4.0).max(0.0);
        let mut best: Option<(f32, (f32, f32))> = None;
        for _ in 0..60 {
            let c = (rng.range(-max_c, max_c), rng.range(-max_c, max_c));
            if grid == (0, 0) && c.0.hypot(c.1) < 28.0 {
                continue; // keep the start clearing free
            }
            let mut lo = f32::MAX;
            let mut hi = f32::MIN;
            for a in -4..=4 {
                for b in -4..=4 {
                    let h = terrain.height_at(c.0 + a as f32 * 4.0, c.1 + b as f32 * 4.0);
                    lo = lo.min(h);
                    hi = hi.max(h);
                }
            }
            // the ground is levelled to the middle height, so only that has to stay clear of the water
            if terrain.height_at(c.0, c.1) > water + 0.8 && best.map_or(true, |(r, _)| hi - lo < r) {
                best = Some((hi - lo, c));
            }
        }
        if let Some((_, c)) = best {
            let ground = terrain.height_at(c.0, c.1);
            let v = Village::generate(&mut rng, c, tile, ground);
            // level the ground under it, easing back into the hills over 8 metres
            let (h, blend) = (v.half(), 8.0);
            for j in 0..terrain.rows {
                for i in 0..terrain.cols {
                    let (x, z) = terrain.world_xz(i, j);
                    let d = ((x - c.0).abs() - h).max((z - c.1).abs() - h);
                    let k = 1.0 - smooth(d / blend);
                    if k > 0.0 {
                        let old = terrain.get(i, j);
                        terrain.set(i, j, old + (ground - old) * k);
                    }
                }
            }
            village = Some(v);
        }
    }

    // scatter trees (denser in forest patches) and rocks, keeping a coarse grid so nothing overlaps
    let (lo, hi) = terrain.min_max();
    let spacing = 2.4;
    let n = (2.0 * half / spacing) as usize + 1;
    let mut taken = Grid::new(n, n, false);
    let mut props = vec![];
    for _ in 0..1600 {
        let (x, z) = (rng.range(-half + 6.0, half - 6.0), rng.range(-half + 6.0, half - 6.0));
        let (h, nrm) = (terrain.height_at(x, z), terrain.normal_at(x, z));
        let kind_roll = rng.f32();
        let (tint, scale_roll, yaw) = (rng.f32(), rng.f32(), rng.range(0.0, std::f32::consts::TAU));
        if nrm.y < 0.9 || h < water + 0.5 || h > lo + (hi - lo) * 0.82 {
            continue;
        }
        if grid == (0, 0) && x.hypot(z) < 11.0 {
            continue;
        }
        if village.as_ref().is_some_and(|v| v.contains(x, z, 9.0)) {
            continue;
        }
        let (cx, cz) = (((x + half) / spacing) as i32, ((z + half) / spacing) as i32);
        if taken.get(cx, cz) != Some(&false) {
            continue;
        }
        let forest = fbm(x / 55.0 + 40.0, z / 55.0, s ^ 0xF0E5, 3);
        let kind = if kind_roll < 0.25 + forest * 0.7 { PropKind::Pine } else if kind_roll < 0.96 { continue } else { PropKind::Rock };
        taken.set(cx, cz, true);
        let scale = match kind {
            PropKind::Pine => 0.8 + scale_roll * 0.8,
            PropKind::Rock => 0.5 + scale_roll * 1.1,
        };
        props.push(Prop { kind, pos: v3(x, h, z), scale, yaw, tint });
    }
    Instance { id, grid, terrain, village, props }
}

/// Trees and rocks as two meshes: the solid one (trunks, rocks) that bodies bump into, and the canopies, which
/// are only for looking at. A solid canopy would be a ceiling about 1.8 m up that pins a walker's head down.
fn props_meshes(props: &[Prop]) -> (Mesh, Mesh) {
    let trunk = Mesh::cylinder(0.22, 1.8, 10).tinted([0.4, 0.28, 0.18]);
    let low = Mesh::cone(1.5, 2.6, 14);
    let high = Mesh::cone(1.0, 2.2, 14);
    let rock = Mesh::sphere(1.0, 12, 8).tinted([0.5, 0.5, 0.52]);
    let (mut solid, mut canopy) = (Mesh::default(), Mesh::default());
    for p in props {
        let k = v3(p.scale, p.scale, p.scale);
        let turn = Quat::axis_angle(Vec3::Y, p.yaw);
        match p.kind {
            PropKind::Pine => {
                solid.merge(&trunk.transformed(&Mat4::trs(p.pos + v3(0.0, 0.9 * p.scale, 0.0), turn, k)));
                let g = 0.85 + 0.3 * p.tint;
                canopy.merge(&low.clone().tinted([0.16 * g, 0.42 * g, 0.2 * g]).transformed(&Mat4::trs(p.pos + v3(0.0, 1.2 * p.scale, 0.0), turn, k)));
                canopy.merge(&high.clone().tinted([0.22 * g, 0.52 * g, 0.24 * g]).transformed(&Mat4::trs(p.pos + v3(0.0, 2.9 * p.scale, 0.0), turn, k)));
            }
            PropKind::Rock => {
                solid.merge(&rock.transformed(&Mat4::trs(p.pos + v3(0.0, 0.2 * p.scale, 0.0), turn, v3(p.scale * 1.3, p.scale * 0.8, p.scale))));
            }
        }
    }
    (solid, canopy)
}

fn build_scene(cfg: &OverworldConfig, inst: &Instance) -> Scene {
    let mut s = Scene::default();
    s.sky = Sky { zenith: [0.2, 0.42, 0.85], horizon: [0.75, 0.85, 0.95], ground: [0.3, 0.3, 0.3], sun: v3(-0.5, 0.45, -0.4) };
    s.ambient = [0.42, 0.46, 0.55];
    s.fog = Some(Fog { color: [0.72, 0.82, 0.93], start: 35.0, end: 110.0 });
    s.shadows = crate::ShadowSettings::on();
    s.lights.push(Light::Directional { dir: v3(0.5, -0.45, 0.4), color: [1.0, 0.93, 0.8] });
    let white = s.add_material(Material::color(1.0, 1.0, 1.0));
    let ground = s.add_mesh(inst.terrain.mesh());
    s.add_node(Node::new("terrain", ground, white).solid());
    if !inst.props.is_empty() {
        let (solid, canopy) = props_meshes(&inst.props);
        let sm = s.add_mesh(solid);
        s.add_node(Node::new("props", sm, white).solid());
        let cm = s.add_mesh(canopy);
        s.add_node(Node::new("canopy", cm, white));
    }
    if let Some(v) = &inst.village {
        let vm = s.add_mesh(v.mesh());
        s.add_node(Node::new("village", vm, white).solid());
    }
    if let Some(level) = cfg.water_level {
        if inst.terrain.min_max().0 < level {
            s.add_water_waves(level, cfg.half() * 2.0, [0.05, 0.3, 0.42], 0.55, crate::water::Waves::calm(), 96);
        }
    }
    s.camera.pos = v3(0.0, inst.terrain.height_at(0.0, 0.0) + 1.7, 0.0);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small(seed: u32) -> OverworldConfig {
        OverworldConfig { cols: 65, ..OverworldConfig::new(seed) }
    }

    #[test]
    fn seeds_are_deterministic_and_position_sensitive() {
        assert_eq!(mix_seed(1, 2, 3), mix_seed(1, 2, 3));
        assert_ne!(mix_seed(1, 2, 3), mix_seed(1, 3, 2));
        assert_ne!(mix_seed(1, 0, 0), mix_seed(2, 0, 0));
        let (mut a, mut b) = (Rng::new(5), Rng::new(5));
        assert!((0..50).all(|_| a.next_u32() == b.next_u32()));
        let mut r = Rng::new(9);
        assert!((0..1000).all(|_| (0.0..1.0).contains(&r.f32()) && r.below(7) < 7));
    }

    #[test]
    fn every_instance_edge_sits_at_the_shared_border_height() {
        // no villages here: on a small instance a levelled village would flatten most of the relief this checks
        let cfg = OverworldConfig { villages: false, ..small(7) };
        let mut w = Overworld::new(cfg.clone());
        for g in [(1, 0), (0, 1), (-1, 0), (1, 1), (-3, 2)] {
            w.instance_at(g);
        }
        for inst in &w.instances {
            let t = &inst.terrain;
            for k in 0..t.cols {
                for (i, j) in [(k, 0), (k, t.rows - 1), (0, k), (t.cols - 1, k)] {
                    assert!((t.get(i, j) - cfg.border_height).abs() < 1e-3, "{} edge ({i}, {j}) is {}", inst.name(), t.get(i, j));
                }
            }
            let (lo, hi) = t.min_max();
            assert!(hi - lo > 2.0, "{} has real relief ({})", inst.name(), hi - lo);
        }
        // and the middle of two neighbours differs: they are different places, not copies
        assert_ne!(w.instances[1].terrain.heights, w.instances[0].terrain.heights);
    }

    #[test]
    fn instance_terrain_depends_only_on_seed_and_grid_position() {
        let mut a = Overworld::new(small(11));
        let mut b = Overworld::new(small(11));
        let ea = a.instance_at((1, 0));
        a.instance_at((0, 1));
        b.instance_at((0, 1));
        let eb = b.instance_at((1, 0));
        assert_ne!(ea, eb, "different discovery order, different numbers");
        assert_eq!(a.instances[ea].terrain.heights, b.instances[eb].terrain.heights);
        assert_eq!(a.instances[ea].props, b.instances[eb].props);
        let c = Overworld::new(small(12));
        assert_ne!(a.instances[0].terrain.heights, c.instances[0].terrain.heights);
    }

    #[test]
    fn crossing_a_limit_wraps_numbers_instances_in_discovery_order_and_walking_back_returns() {
        let mut w = Overworld::new(small(3));
        let limit = w.limit();
        assert_eq!(w.current().name(), "Overworld 0");
        assert!(w.step_edges(v3(limit - 0.1, 0.0, 5.0)).is_none());

        // east into a new instance: the x coordinate flips to the opposite side, z is kept
        let c = w.step_edges(v3(limit + 0.2, 0.0, 5.0)).unwrap();
        assert_eq!((c.from, c.to, c.discovered), (0, 1, true));
        assert!((c.pos.x + limit - 0.2).abs() < 1e-4 && c.pos.z == 5.0, "{:?}", c.pos);
        assert_eq!(w.current().grid, (1, 0));
        // east again: Overworld 2
        let c = w.step_edges(v3(limit + 0.1, 0.0, 0.0)).unwrap();
        assert_eq!((c.to, c.discovered), (2, true));
        // back west through the same edge: returns to 1, then 0, nothing new made
        let c = w.step_edges(v3(-limit - 0.1, 0.0, 0.0)).unwrap();
        assert_eq!((c.to, c.discovered), (1, false));
        assert!(c.pos.x > 0.0, "appears at the east side of the instance it came from");
        let c = w.step_edges(v3(-limit - 0.1, 0.0, 0.0)).unwrap();
        assert_eq!((c.to, c.discovered), (0, false));
        assert_eq!(w.instances.len(), 3);
        // north is a new one, numbered next; z flips and x is kept
        let c = w.step_edges(v3(4.0, 0.0, -limit - 0.3)).unwrap();
        assert_eq!((c.to, c.discovered, w.current().grid), (3, true, (0, -1)));
        assert!(c.pos.z > 0.0 && c.pos.x == 4.0);
        // south returns
        let c = w.step_edges(v3(4.0, 0.0, limit + 0.1)).unwrap();
        assert_eq!((c.to, c.discovered), (0, false));
        // a corner goes diagonal, and the way back through the opposite corner returns
        let c = w.step_edges(v3(limit + 0.1, 0.0, limit + 0.1)).unwrap();
        assert_eq!((c.to, w.current().grid), (4, (1, 1)));
        let c = w.step_edges(v3(-limit - 0.1, 0.0, -limit - 0.1)).unwrap();
        assert_eq!((c.to, c.discovered), (0, false));
        for (n, i) in w.instances.iter().enumerate() {
            assert_eq!(i.id, n, "ids follow discovery order");
        }
    }

    #[test]
    fn the_arrival_height_follows_the_new_ground() {
        let mut w = Overworld::new(small(21));
        let limit = w.limit();
        let g0 = w.instances[0].terrain.height_at(limit + 0.1, 3.0);
        let c = w.step_edges(v3(limit + 0.1, g0 + 1.0, 3.0)).unwrap();
        let g1 = w.instances[c.to].terrain.height_at(c.pos.x, c.pos.z);
        assert!((c.pos.y - g1 - 1.0).abs() < 1e-3, "still one metre above the ground");
    }

    #[test]
    fn instances_have_props_clear_of_spawn_and_villages_on_level_ground() {
        let mut w = Overworld::new(OverworldConfig::new(5));
        for g in [(1, 0), (0, 1), (-1, -1), (2, 2), (3, -1), (-2, 1)] {
            w.instance_at(g);
        }
        let mut villages = 0;
        for inst in &w.instances {
            assert!(inst.props.len() > 20, "{} has {} props", inst.name(), inst.props.len());
            for p in &inst.props {
                assert!((p.pos.y - inst.terrain.height_at(p.pos.x, p.pos.z)).abs() < 1e-4, "props stand on the ground");
                if inst.grid == (0, 0) {
                    assert!(p.pos.x.hypot(p.pos.z) >= 11.0, "spawn clearing is free");
                }
                if let Some(v) = &inst.village {
                    assert!(!v.contains(p.pos.x, p.pos.z, 8.0), "no tree inside a village");
                }
            }
            if let Some(v) = &inst.village {
                villages += 1;
                assert!(v.houses() >= 3, "{} houses", v.houses());
                let (lo, hi) = (0..Village::TILES as i32).flat_map(|a| (0..Village::TILES as i32).map(move |b| (a, b))).fold((f32::MAX, f32::MIN), |(lo, hi), (a, b)| {
                    let (x, z) = v.tile_xz(a, b);
                    let h = inst.terrain.height_at(x, z);
                    (lo.min(h), hi.max(h))
                });
                assert!(hi - lo < 1e-3, "ground under a village is level ({lo}..{hi})");
                assert!(v.centre.0.hypot(v.centre.1) > 27.0 || inst.grid != (0, 0));
                // the edge is still at the border height after levelling
                assert!(inst.terrain.get(0, 0).abs() < 1e-3);
                assert!(!v.mesh().vertices.is_empty());
            }
        }
        assert!(w.instances[0].village.is_some(), "the first instance has a village near the start");
        assert!(villages >= 3, "{villages} villages in 7 instances");
    }

    #[test]
    fn a_walker_crosses_instances_and_comes_back() {
        let mut w = Overworld::new(small(8));
        let mut scene = w.scene(0);
        let mut grid = scene.collision_grid();
        let start = v3(w.limit() - 6.0, w.instances[0].terrain.height_at(w.limit() - 6.0, 0.0) + 0.5, 0.0);
        let mut body = crate::Walker::new(start);
        let mut visits = vec![0usize];
        for step in 0..6000 {
            // walk east until the first crossing, then west until back in Overworld 0
            let wish = if visits.len() < 2 { Vec3::X } else { -Vec3::X };
            body.step(&grid, 1.0 / 120.0, wish, false);
            if let Some(c) = w.step_edges(body.pos) {
                body.pos = c.pos;
                scene = w.scene(c.to);
                grid = scene.collision_grid();
                visits.push(c.to);
            }
            assert!(body.pos.y > -20.0, "never fell through the world at step {step}: {:?}", body.pos);
            if visits.len() == 3 {
                break;
            }
        }
        assert_eq!(visits, [0, 1, 0], "east into Overworld 1, then back west into Overworld 0");
        assert_eq!(w.instances.len(), 2, "no extra instance was made on the way back");
    }

    #[test]
    fn walking_into_trees_never_pins_a_walker_into_the_ground() {
        // Seed 2024's Overworld 1 had a pine whose solid canopy pushed a walker's head down into the terrain.
        let mut w = Overworld::new(OverworldConfig::new(2024));
        let id = w.instance_at((1, 0));
        let scene = w.scene(id);
        assert!(scene.nodes.iter().any(|n| n.name == "canopy" && !n.solid), "canopies are for looking at");
        let grid = scene.collision_grid();
        let inst = &w.instances[id];
        let pines: Vec<&Prop> = inst.props.iter().filter(|p| p.kind == PropKind::Pine).take(25).collect();
        assert!(pines.len() >= 10);
        for p in pines {
            // start two metres away on the uphill-agnostic west side and walk straight at the trunk
            let (sx, sz) = (p.pos.x - 2.0, p.pos.z);
            let mut body = crate::Walker::new(v3(sx, inst.terrain.height_at(sx, sz) + 0.3, sz));
            for step in 0..360 {
                body.step(&grid, 1.0 / 120.0, Vec3::X, false);
                let gap = body.pos.y - inst.terrain.height_at(body.pos.x, body.pos.z);
                assert!(gap > -0.15, "sank {gap:.2} m into the ground walking at the pine at ({:.1}, {:.1}), step {step}", p.pos.x, p.pos.z);
            }
        }
    }

    #[test]
    fn mazes_are_perfect_and_dungeons_are_connected() {
        for seed in 0..6 {
            let m = maze(9, 7, seed);
            assert_eq!((m.w, m.h), (19, 15));
            let floors = m.count(&Tile::Floor);
            assert_eq!(floors, 2 * 9 * 7 - 1, "a spanning tree of the cells: cells plus cells - 1 passages");
            assert_eq!(reachable(&m, (1, 1)), floors, "every cell reachable from the start");
            assert!(m.iter().all(|(x, z, t)| *t != Tile::Wall || !(x % 2 == 1 && z % 2 == 1)), "cells are never walls");
        }
        assert_eq!(maze(6, 6, 1), maze(6, 6, 1));
        assert_ne!(maze(6, 6, 1), maze(6, 6, 2));
        for seed in 0..6 {
            let d = dungeon(60, 40, seed, 40);
            assert!(d.rooms.len() >= 4, "{} rooms", d.rooms.len());
            for (i, a) in d.rooms.iter().enumerate() {
                for b in &d.rooms[i + 1..] {
                    assert!(!a.overlaps(b, 0), "rooms never overlap");
                }
            }
            let (cx, cz) = d.rooms[0].centre();
            assert_eq!(reachable(&d.grid, (cx, cz)), d.grid.count(&Tile::Floor), "all floor is one connected space");
            let border_open = d.grid.iter().any(|(x, z, t)| *t == Tile::Floor && (x == 0 || z == 0 || x == 59 || z == 39));
            assert!(!border_open, "the outer ring stays wall");
        }
    }

    #[test]
    fn tile_meshes_have_only_visible_faces_pointing_the_right_way() {
        let g = maze(5, 5, 4);
        let m = tiles_mesh(&g, 3.0, 3.0, true);
        assert!(m.triangle_count() > 100);
        // every wall face points toward an open tile: from the face's middle, one step along its normal is open
        for i in 0..m.triangle_count() {
            let [a, b, c] = m.tri(i);
            let n = (b - a).cross(c - a).norm();
            if n.y.abs() > 0.5 {
                continue;
            }
            let mid = (a + b + c) * (1.0 / 3.0) + n * 0.5;
            let (gx, gz) = (((mid.x + g.w as f32 * 1.5) / 3.0).floor() as i32, ((mid.z + g.h as f32 * 1.5) / 3.0).floor() as i32);
            assert!(g.get(gx, gz).is_some_and(|t| t.open()), "face {i} looks into a wall at tile ({gx}, {gz})");
        }
        // walking the maze: a walker dropped on the first tile stays inside the tiles
        let scene = tiles_scene(&g, 3.0, 3.0);
        let grid = scene.collision_grid();
        let mut body = crate::Walker::new(v3(scene.camera.pos.x, 0.3, scene.camera.pos.z));
        for _ in 0..600 {
            body.step(&grid, 1.0 / 120.0, v3(1.0, 0.0, 1.0).norm(), false);
        }
        assert!(body.on_ground && body.pos.y.abs() < 0.1 && body.pos.x.abs() < g.w as f32 * 1.5 && body.pos.z.abs() < g.h as f32 * 1.5, "{:?}", body.pos);
    }

    #[test]
    fn voxel_columns_make_a_hollow_free_skin() {
        let cols = voxel_columns(24, 20, 3, 18);
        assert!(cols.cells.iter().any(|h| *h > 6) && cols.cells.iter().any(|h| *h == 0));
        let m = voxel_mesh(&cols, 1.0);
        let tops = cols.cells.iter().filter(|h| **h > 0).count();
        assert!(m.triangle_count() >= tops * 2, "at least a top quad per column");
        // a single tall column in a flat world: one top + four sides
        let mut one = Grid::new(3, 3, 0u8);
        one.set(1, 1, 4);
        assert_eq!(voxel_mesh(&one, 1.0).triangle_count(), 10);
        // two equal neighbours hide the face between them
        let mut two = Grid::new(4, 3, 0u8);
        two.set(1, 1, 2);
        two.set(2, 1, 2);
        assert_eq!(voxel_mesh(&two, 1.0).triangle_count(), 2 * 2 + 2 * 6);
        for i in 0..m.triangle_count() {
            let [a, b, c] = m.tri(i);
            assert!((b - a).cross(c - a).len() > 1e-6, "no degenerate triangle");
        }
    }
}

// ---------------------------------------------------------------- an editable block world

/// A blocky world you can dig in and build on: a `Grid<u8>` of column heights plus the rules for changing it.
/// `break_at` and `place_at` take a ray hit (point and surface normal, as `Scene::raycast` gives them) and change
/// the column the hit points at. Rebuild the mesh with `mesh()` after any change that returned true.
#[derive(Clone, Debug)]
pub struct Voxels {
    pub cols: Grid<u8>,
    pub block: f32,
    pub max_h: u8,
}

impl Voxels {
    pub fn new(w: usize, h: usize, seed: u32, max_h: u8, block: f32) -> Voxels {
        Voxels { cols: voxel_columns(w, h, seed, max_h), block, max_h }
    }

    /// The column under a world x, z (the grid is centred on the origin), or `None` outside it.
    pub fn column_at(&self, x: f32, z: f32) -> Option<(i32, i32)> {
        let cx = ((x + self.cols.w as f32 * self.block / 2.0) / self.block).floor() as i32;
        let cz = ((z + self.cols.h as f32 * self.block / 2.0) / self.block).floor() as i32;
        self.cols.in_bounds(cx, cz).then_some((cx, cz))
    }

    /// Height of the ground (top of the column) at a world x, z; 0 outside.
    pub fn top(&self, x: f32, z: f32) -> f32 {
        self.column_at(x, z).and_then(|(a, b)| self.cols.get(a, b)).map_or(0.0, |&h| h as f32 * self.block)
    }

    /// World x, z of the middle of a column.
    pub fn column_centre(&self, cx: i32, cz: i32) -> (f32, f32) {
        (-(self.cols.w as f32) * self.block / 2.0 + (cx as f32 + 0.5) * self.block, -(self.cols.h as f32) * self.block / 2.0 + (cz as f32 + 0.5) * self.block)
    }

    /// Take the top block off the column the hit is on. The point is nudged into the block that was hit.
    pub fn break_at(&mut self, point: Vec3, normal: Vec3) -> bool {
        let inside = point - normal * (self.block * 0.01);
        let Some((cx, cz)) = self.column_at(inside.x, inside.z) else { return false };
        match self.cols.get_mut(cx, cz) {
            Some(h) if *h > 0 => {
                *h -= 1;
                true
            }
            _ => false,
        }
    }

    /// Put a block on the face that was hit: on top of the column for a top face, on the neighbouring column for a
    /// side face. Refuses beyond `max_h` and outside the grid.
    pub fn place_at(&mut self, point: Vec3, normal: Vec3) -> bool {
        let outside = point + normal * (self.block * 0.01);
        let Some((cx, cz)) = self.column_at(outside.x, outside.z) else { return false };
        match self.cols.get_mut(cx, cz) {
            Some(h) if *h < self.max_h => {
                *h += 1;
                true
            }
            _ => false,
        }
    }

    pub fn mesh(&self) -> Mesh {
        voxel_mesh(&self.cols, self.block)
    }

    /// A sunny scene holding the blocks as one solid node (mesh index 0, node index 0).
    pub fn scene(&self) -> Scene {
        let mut s = Scene::default();
        s.sky = Sky { zenith: [0.2, 0.42, 0.85], horizon: [0.75, 0.85, 0.95], ground: [0.3, 0.3, 0.3], sun: v3(-0.5, 0.45, -0.4) };
        s.ambient = [0.45, 0.48, 0.55];
        s.lights.push(Light::Directional { dir: v3(0.5, -0.6, 0.4), color: [1.0, 0.93, 0.8] });
        let mi = s.add_mesh(self.mesh());
        let mat = s.add_material(Material::color(1.0, 1.0, 1.0));
        s.add_node(Node::new("voxels", mi, mat).solid());
        s
    }
}

#[cfg(test)]
mod voxel_edit_tests {
    use super::*;

    fn flat(h: u8) -> Voxels {
        let mut v = Voxels::new(8, 8, 1, 10, 1.0);
        v.cols = Grid::new(8, 8, h);
        v
    }

    #[test]
    fn columns_are_found_from_world_positions() {
        let v = flat(3);
        assert_eq!(v.column_at(-3.9, -3.9), Some((0, 0)));
        assert_eq!(v.column_at(0.2, 0.2), Some((4, 4)));
        assert_eq!(v.column_at(4.1, 0.0), None);
        assert_eq!(v.top(0.2, 0.2), 3.0);
        assert_eq!(v.top(40.0, 0.0), 0.0);
        let (x, z) = v.column_centre(4, 4);
        assert_eq!(v.column_at(x, z), Some((4, 4)));
    }

    #[test]
    fn breaking_lowers_the_column_and_placing_raises_it() {
        let mut v = flat(3);
        // a hit on the top face of column (4, 4)
        assert!(v.break_at(v3(0.5, 3.0, 0.5), Vec3::Y));
        assert_eq!(v.cols.get(4, 4), Some(&2));
        assert!(v.place_at(v3(0.5, 2.0, 0.5), Vec3::Y));
        assert_eq!(v.cols.get(4, 4), Some(&3));
    }

    #[test]
    fn a_side_face_builds_on_the_neighbour_and_digs_into_the_hit_column() {
        let mut v = flat(3);
        v.cols.set(5, 4, 1); // a step down to the east of (4, 4)
        // the +x side face of column (4, 4), at x = 1.0
        assert!(v.place_at(v3(1.0, 2.0, 0.5), Vec3::X));
        assert_eq!(v.cols.get(5, 4), Some(&2), "the block goes where the air was");
        assert!(v.break_at(v3(1.0, 2.5, 0.5), Vec3::X));
        assert_eq!(v.cols.get(4, 4), Some(&2), "the column that was hit loses its top block");
    }

    #[test]
    fn limits_hold() {
        let mut v = flat(10);
        assert!(!v.place_at(v3(0.5, 10.0, 0.5), Vec3::Y), "no taller than max_h");
        let mut z = flat(0);
        assert!(!z.break_at(v3(0.5, 0.0, 0.5), Vec3::Y), "nothing to break");
        assert!(!z.break_at(v3(99.0, 0.0, 0.5), Vec3::Y), "outside the world");
        assert!(!z.place_at(v3(99.0, 0.0, 0.5), Vec3::Y));
    }

    #[test]
    fn the_mesh_follows_the_edit() {
        let mut v = flat(2);
        let before = v.mesh().vertices.len();
        v.break_at(v3(0.5, 2.0, 0.5), Vec3::Y);
        assert!(v.mesh().vertices.len() > before, "a pit gains four wall faces");
        assert_eq!(v.scene().nodes.len(), 1);
    }
}
