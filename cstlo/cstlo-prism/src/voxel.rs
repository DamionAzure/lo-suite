//! A real 3D block world: caves, overhangs, trees, and blocks you can dig out and put back.
//!
//! The world is a bounded box of `sx` by `sy` by `sz` chunks (8 blocks a side), stored as one `Block` per cell.
//! Everything is made from the seed: height from layered noise, caves where a 3D noise field is high, sand on the
//! low ground, snow on the peaks, a few trees. Each chunk becomes its own mesh with only the faces that touch air,
//! so changing a block rebuilds one chunk (two or three when it sits on a chunk edge), not the world.
//!
//! Coordinates: a block is (x, y, z) in `0..width`, `0..height`, `0..depth`; the box is centred on the origin in x
//! and z and sits on y = 0. `raycast` walks the blocks along a ray (a DDA), so picking is exact and cheap.
use crate::math::*;
use crate::mesh::{Mesh, Vertex};
use crate::scene::{Light, Material, Node, Scene, Sky};
use std::collections::BTreeSet;

/// Blocks along a side of a chunk. Small on purpose: an edit re-meshes and re-indexes one chunk, so a chunk is the
/// unit of "the area that gets refreshed" (8 blocks is 8 m at the usual block size).
pub const CHUNK: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Block {
    #[default]
    Air,
    Grass,
    Dirt,
    Stone,
    Sand,
    Snow,
    Wood,
    Leaves,
    Brick,
}

impl Block {
    /// Every block, in the order of its saved number.
    pub const ALL: [Block; 9] = [Block::Air, Block::Grass, Block::Dirt, Block::Stone, Block::Sand, Block::Snow, Block::Wood, Block::Leaves, Block::Brick];

    /// The number a block is saved as (its place in `ALL`; new blocks go at the end so old saves stay valid).
    pub fn id(self) -> u8 {
        Block::ALL.iter().position(|b| *b == self).unwrap_or(0) as u8
    }

    pub fn from_id(id: u8) -> Option<Block> {
        Block::ALL.get(id as usize).copied()
    }

    pub const PLACEABLE: [Block; 8] = [Block::Stone, Block::Dirt, Block::Grass, Block::Sand, Block::Snow, Block::Wood, Block::Leaves, Block::Brick];

    pub fn solid(self) -> bool {
        self != Block::Air
    }

    pub fn name(self) -> &'static str {
        match self {
            Block::Air => "air",
            Block::Grass => "grass",
            Block::Dirt => "dirt",
            Block::Stone => "stone",
            Block::Sand => "sand",
            Block::Snow => "snow",
            Block::Wood => "wood",
            Block::Leaves => "leaves",
            Block::Brick => "brick",
        }
    }

    pub fn color(self) -> [f32; 3] {
        match self {
            Block::Air => [0.0; 3],
            Block::Grass => [0.30, 0.56, 0.20],
            Block::Dirt => [0.45, 0.31, 0.19],
            Block::Stone => [0.47, 0.46, 0.45],
            Block::Sand => [0.78, 0.72, 0.5],
            Block::Snow => [0.95, 0.96, 1.0],
            Block::Wood => [0.4, 0.27, 0.14],
            Block::Leaves => [0.16, 0.42, 0.14],
            Block::Brick => [0.62, 0.25, 0.2],
        }
    }
}

pub(crate) fn hash3(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(1_911_520_717) ^ (z as u32).wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_246_822_519);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h & 0xFF_FFFF) as f32 / 16_777_215.0
}

/// Smooth 3D value noise in 0..1.
pub fn noise3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    let (ix, iy, iz) = (fx as i32, fy as i32, fz as i32);
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty, tz) = (s(x - fx), s(y - fy), s(z - fz));
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let c = |dx, dy, dz| hash3(ix + dx, iy + dy, iz + dz, seed);
    let x00 = l(c(0, 0, 0), c(1, 0, 0), tx);
    let x10 = l(c(0, 1, 0), c(1, 1, 0), tx);
    let x01 = l(c(0, 0, 1), c(1, 0, 1), tx);
    let x11 = l(c(0, 1, 1), c(1, 1, 1), tx);
    l(l(x00, x10, ty), l(x01, x11, ty), tz)
}

/// What a ray found: the block it entered, and which face it came through (`normal` points back out of the block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelHit {
    pub block: (i32, i32, i32),
    pub normal: (i32, i32, i32),
    pub t: f32,
}

#[derive(Clone, Debug)]
pub struct VoxelWorld {
    /// Size in chunks.
    pub chunks: (usize, usize, usize),
    /// Metres per block.
    pub block: f32,
    pub seed: u32,
    cells: Vec<Block>,
    dirty: BTreeSet<usize>,
}

impl VoxelWorld {
    /// An empty (all air) world.
    pub fn empty(chunks: (usize, usize, usize), block: f32) -> VoxelWorld {
        let (w, h, d) = (chunks.0 * CHUNK, chunks.1 * CHUNK, chunks.2 * CHUNK);
        VoxelWorld { chunks, block, seed: 0, cells: vec![Block::Air; w * h * d], dirty: BTreeSet::new() }
    }

    pub fn size(&self) -> (i32, i32, i32) {
        ((self.chunks.0 * CHUNK) as i32, (self.chunks.1 * CHUNK) as i32, (self.chunks.2 * CHUNK) as i32)
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.0 * self.chunks.1 * self.chunks.2
    }

    fn index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let (w, h, d) = self.size();
        (x >= 0 && y >= 0 && z >= 0 && x < w && y < h && z < d).then(|| ((y * d + z) * w + x) as usize)
    }

    /// The block at (x, y, z); air outside the world.
    pub fn get(&self, x: i32, y: i32, z: i32) -> Block {
        self.index(x, y, z).map_or(Block::Air, |i| self.cells[i])
    }

    /// Change a block and mark the chunks whose faces it touches for re-meshing. False outside the world or when
    /// nothing changes.
    pub fn set(&mut self, x: i32, y: i32, z: i32, b: Block) -> bool {
        let Some(i) = self.index(x, y, z) else { return false };
        if self.cells[i] == b {
            return false;
        }
        self.cells[i] = b;
        let c = CHUNK as i32;
        // every block within one step (diagonals too) can change its faces or its corner shading
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let (nx, ny, nz) = (x + dx, y + dy, z + dz);
                    if self.index(nx, ny, nz).is_some() {
                        let id = self.chunk_id((nx / c) as usize, (ny / c) as usize, (nz / c) as usize);
                        self.dirty.insert(id);
                    }
                }
            }
        }
        true
    }

    pub fn chunk_id(&self, cx: usize, cy: usize, cz: usize) -> usize {
        (cy * self.chunks.2 + cz) * self.chunks.0 + cx
    }

    /// Chunks changed since the last call (sorted), which need `mesh_chunk` again.
    pub fn take_dirty(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }

    /// World position of the minimum corner of a block.
    pub fn block_origin(&self, x: i32, y: i32, z: i32) -> Vec3 {
        let (w, _, d) = self.size();
        v3((x as f32 - w as f32 / 2.0) * self.block, y as f32 * self.block, (z as f32 - d as f32 / 2.0) * self.block)
    }

    /// The block containing a world position (it may be outside the world).
    pub fn block_at(&self, p: Vec3) -> (i32, i32, i32) {
        let (w, _, d) = self.size();
        (((p.x / self.block) + w as f32 / 2.0).floor() as i32, (p.y / self.block).floor() as i32, ((p.z / self.block) + d as f32 / 2.0).floor() as i32)
    }

    /// Y of the top of the highest solid block in the column under a world x, z (0 if the column is empty or outside).
    pub fn surface_y(&self, x: f32, z: f32) -> f32 {
        let (bx, _, bz) = self.block_at(v3(x, 0.0, z));
        (0..self.size().1).rev().find(|&y| self.get(bx, y, bz).solid()).map_or(0.0, |y| (y + 1) as f32 * self.block)
    }

    /// Fill the world from the seed: terrain, caves, sand and snow, trees.
    pub fn generate(chunks: (usize, usize, usize), block: f32, seed: u32) -> VoxelWorld {
        let mut w = VoxelWorld::empty(chunks, block);
        w.seed = seed;
        let (sx, sy, sz) = w.size();
        let fbm2 = |x: f32, z: f32, oct: u32| crate::terrain::fbm(x, z, seed, oct);
        let sea = (sy as f32 * 0.2) as i32;
        let mut heights = vec![0i32; (sx * sz) as usize];
        for z in 0..sz {
            for x in 0..sx {
                let n = fbm2(x as f32 / 28.0, z as f32 / 28.0, 4);
                let ridge = fbm2(x as f32 / 60.0 + 40.0, z as f32 / 60.0, 2);
                let h = sea as f32 + (n - 0.42) * sy as f32 * 1.1 + ridge * ridge * sy as f32 * 0.35;
                let h = (h.round() as i32).clamp(3, sy - 6);
                heights[(z * sx + x) as usize] = h;
                for y in 0..=h {
                    let depth = h - y;
                    let b = if y == 0 {
                        Block::Stone
                    } else if depth == 0 {
                        if h <= sea + 1 { Block::Sand } else if h > sy * 3 / 4 { Block::Snow } else if h > sy * 3 / 5 { Block::Stone } else { Block::Grass }
                    } else if depth <= 3 {
                        if h <= sea + 1 { Block::Sand } else { Block::Dirt }
                    } else {
                        Block::Stone
                    };
                    // caves: a 3D field that is high in winding tubes; keep a skin of rock below the surface and a floor
                    let cave = y > 2 && depth > 2 && noise3(x as f32 / 9.0, y as f32 / 6.0, z as f32 / 9.0, seed ^ 0xCA7E) > 0.64;
                    if !cave {
                        let i = w.index(x, y, z).unwrap();
                        w.cells[i] = b;
                    }
                }
            }
        }
        // trees on grass, never close to the edge or to each other
        let mut taken: Vec<(i32, i32)> = vec![];
        for z in 3..sz - 3 {
            for x in 3..sx - 3 {
                let h = heights[(z * sx + x) as usize];
                if w.get(x, h, z) != Block::Grass || hash3(x, 7, z, seed ^ 0x7EE) > 0.012 || taken.iter().any(|&(a, b)| (a - x).abs() < 5 && (b - z).abs() < 5) {
                    continue;
                }
                taken.push((x, z));
                let trunk = 4 + (hash3(x, 9, z, seed) * 2.0) as i32;
                for y in 1..=trunk {
                    w.set_raw(x, h + y, z, Block::Wood);
                }
                for dy in -1..=2 {
                    let r: i32 = if dy == 2 { 1 } else { 2 };
                    for dz in -r..=r {
                        for dx in -r..=r {
                            if dx.abs() + dz.abs() <= r + 1 && w.get(x + dx, h + trunk + dy, z + dz) == Block::Air {
                                w.set_raw(x + dx, h + trunk + dy, z + dz, Block::Leaves);
                            }
                        }
                    }
                }
            }
        }
        w.dirty.clear();
        w
    }

    fn set_raw(&mut self, x: i32, y: i32, z: i32, b: Block) {
        if let Some(i) = self.index(x, y, z) {
            self.cells[i] = b;
        }
    }

    /// The mesh of one chunk: a quad for each face of a solid block that looks at air. The bottom of the world has
    /// no faces (nobody sees it). White material; the vertex colours carry the block colour and a little shading.
    pub fn mesh_chunk(&self, id: usize) -> Mesh {
        let (cw, cd) = (self.chunks.0, self.chunks.2);
        let (cx, cz, cy) = (id % cw, (id / cw) % cd, id / (cw * cd));
        let c = CHUNK as i32;
        let mut m = Mesh::default();
        for ly in 0..c {
            for lz in 0..c {
                for lx in 0..c {
                    let (x, y, z) = (cx as i32 * c + lx, cy as i32 * c + ly, cz as i32 * c + lz);
                    let b = self.get(x, y, z);
                    if !b.solid() {
                        continue;
                    }
                    let k = hash3(x, y, z, 99);
                    let o = self.block_origin(x, y, z);
                    let s = self.block;
                    for (n, shade) in FACES {
                        let (nx, ny, nz) = (x + n.0, y + n.1, z + n.2);
                        if ny < 0 || self.get(nx, ny, nz).solid() {
                            continue;
                        }
                        let col = b.color().map(|v| (v * shade * (0.92 + 0.16 * k)).clamp(0.0, 1.0));
                        self.quad(&mut m, (x, y, z), o, s, n, col);
                    }
                }
            }
        }
        m
    }

    /// A day-lit scene with one solid node and mesh per chunk (node and mesh `i` are chunk `i`).
    pub fn scene(&self) -> Scene {
        let mut s = Scene::default();
        s.sky = Sky { zenith: [0.2, 0.42, 0.85], horizon: [0.75, 0.85, 0.95], ground: [0.3, 0.3, 0.3], sun: v3(-0.5, 0.45, -0.4) };
        s.ambient = [0.5, 0.52, 0.58];
        s.lights.push(Light::Directional { dir: v3(0.5, -0.6, 0.4), color: [1.0, 0.93, 0.8] });
        let mat = s.add_material(Material::color(1.0, 1.0, 1.0));
        for id in 0..self.chunk_count() {
            let mi = s.add_mesh(self.mesh_chunk(id));
            s.add_node(Node::new(&format!("chunk {id}"), mi, mat).solid());
        }
        s
    }

    /// Walk the blocks along a ray (origin and direction in world space) and return the first solid one within
    /// `max` metres, with the face it was entered through. A ray that starts inside a block hits that block.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<VoxelHit> {
        let (w, _, dd) = self.size();
        // work in block units with the box's corner at the origin
        let p = v3(origin.x / self.block + w as f32 / 2.0, origin.y / self.block, origin.z / self.block + dd as f32 / 2.0);
        dda(p, dir, max / self.block, &|x, y, z| self.get(x, y, z).solid(), Some(self.size())).map(|(block, normal, t)| VoxelHit { block, normal, t: t * self.block })
    }

    /// Remove the block a hit points at. Returns what it was.
    pub fn break_block(&mut self, hit: &VoxelHit) -> Option<Block> {
        let b = self.get(hit.block.0, hit.block.1, hit.block.2);
        (b.solid() && self.set(hit.block.0, hit.block.1, hit.block.2, Block::Air)).then_some(b)
    }

    /// Put `b` on the face a hit points at (in the air next to the hit block). False if that cell is outside the
    /// world, already solid, or the hit has no face (the ray started inside the block).
    pub fn place_block(&mut self, hit: &VoxelHit, b: Block) -> bool {
        if hit.normal == (0, 0, 0) {
            return false;
        }
        let (x, y, z) = (hit.block.0 + hit.normal.0, hit.block.1 + hit.normal.1, hit.block.2 + hit.normal.2);
        !self.get(x, y, z).solid() && self.set(x, y, z, b)
    }

    /// Does the box from `lo` to `hi` (world space) overlap a solid block?
    pub fn box_hits(&self, lo: Vec3, hi: Vec3) -> bool {
        let (a, b) = (self.block_at(lo), self.block_at(hi));
        (a.0..=b.0).any(|x| (a.1..=b.1).any(|y| (a.2..=b.2).any(|z| self.get(x, y, z).solid())))
    }
}

/// Walk the cells a ray passes through (Amanatides and Woo), in units of one block. `p` is the start in block
/// coordinates, `dir` need not be normalised, `limit` is the farthest distance in blocks. Returns the first cell for
/// which `solid` is true, the face the ray came through (all zero if it started inside) and the distance in blocks.
/// With `bounds` (a box from the origin to that size) a ray that has left the box heading away gives up early.
pub(crate) fn dda(p: Vec3, dir: Vec3, limit: f32, solid: &dyn Fn(i32, i32, i32) -> bool, bounds: Option<(i32, i32, i32)>) -> Option<((i32, i32, i32), (i32, i32, i32), f32)> {
    let d = dir.norm();
    let mut cell = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let step = (if d.x >= 0.0 { 1 } else { -1 }, if d.y >= 0.0 { 1 } else { -1 }, if d.z >= 0.0 { 1 } else { -1 });
    let inv = |v: f32| if v.abs() < 1e-9 { f32::INFINITY } else { 1.0 / v.abs() };
    let delta = (inv(d.x), inv(d.y), inv(d.z));
    let next = |pc: f32, c: i32, s: i32, dl: f32| if dl.is_infinite() { f32::INFINITY } else { (if s > 0 { (c + 1) as f32 - pc } else { pc - c as f32 }) * dl };
    let mut t_max = (next(p.x, cell.0, step.0, delta.0), next(p.y, cell.1, step.1, delta.1), next(p.z, cell.2, step.2, delta.2));
    let mut t = 0.0f32;
    let mut normal = (0, 0, 0);
    loop {
        if solid(cell.0, cell.1, cell.2) {
            return Some((cell, normal, t));
        }
        if t_max.0 <= t_max.1 && t_max.0 <= t_max.2 {
            t = t_max.0;
            cell.0 += step.0;
            t_max.0 += delta.0;
            normal = (-step.0, 0, 0);
        } else if t_max.1 <= t_max.2 {
            t = t_max.1;
            cell.1 += step.1;
            t_max.1 += delta.1;
            normal = (0, -step.1, 0);
        } else {
            t = t_max.2;
            cell.2 += step.2;
            t_max.2 += delta.2;
            normal = (0, 0, -step.2);
        }
        if t > limit {
            return None;
        }
        if let Some((w, h, dd)) = bounds {
            if (cell.0 < -1 && step.0 < 0) || (cell.0 > w && step.0 > 0) || (cell.1 < -1 && step.1 < 0) || (cell.1 > h && step.1 > 0) || (cell.2 < -1 && step.2 < 0) || (cell.2 > dd && step.2 > 0) {
                return None;
            }
        }
    }
}

/// Face normal and a brightness for it (tops brightest, undersides darkest): a fixed look that needs no lights.
const FACES: [((i32, i32, i32), f32); 6] = [((0, 1, 0), 1.0), ((0, -1, 0), 0.55), ((1, 0, 0), 0.82), ((-1, 0, 0), 0.82), ((0, 0, 1), 0.7), ((0, 0, -1), 0.7)];

/// How much light a corner gets (0 = shut in, 3 = open), from the two blocks beside it and the one diagonal. If both
/// sides are solid the corner is fully shut in whatever the diagonal says.
fn corner_openness(side1: bool, side2: bool, diagonal: bool) -> usize {
    if side1 && side2 { 0 } else { 3 - (side1 as usize + side2 as usize + diagonal as usize) }
}

/// Brightness for each openness level: a shaded crease where blocks meet, without any lights or rays.
const AO_LEVEL: [f32; 4] = [0.5, 0.68, 0.84, 1.0];

impl VoxelWorld {
    fn quad(&self, m: &mut Mesh, at: (i32, i32, i32), o: Vec3, s: f32, n: (i32, i32, i32), color: [f32; 3]) {
        push_face(m, &|x, y, z| self.get(x, y, z).solid(), at, o, s, n, color);
    }
}

/// One face of the block `at` (origin `o`, size `s`) looking along `n`, with baked ambient occlusion at the four
/// corners. The quad's diagonal is chosen so the shading does not break along the wrong one. `solid_at` says what
/// is solid around it, so any kind of world can use this.
pub(crate) fn push_face(m: &mut Mesh, solid_at: &dyn Fn(i32, i32, i32) -> bool, at: (i32, i32, i32), o: Vec3, s: f32, n: (i32, i32, i32), color: [f32; 3]) {
    {
        let nv = v3(n.0 as f32, n.1 as f32, n.2 as f32);
        // two unit steps in the face's plane, as whole blocks (for looking at neighbours) and as vectors
        let (ui, vi) = match (n.0 != 0, n.1 != 0) {
            (true, _) => ((0, 1, 0), (0, 0, 1)),
            (_, true) => ((0, 0, 1), (1, 0, 0)),
            _ => ((1, 0, 0), (0, 1, 0)),
        };
        let vec = |t: (i32, i32, i32)| v3(t.0 as f32, t.1 as f32, t.2 as f32);
        let centre = o + v3(0.5 * s, 0.5 * s, 0.5 * s) + nv * (0.5 * s);
        let (a, b) = (vec(ui) * (0.5 * s), vec(vi) * (0.5 * s));
        let front = (at.0 + n.0, at.1 + n.1, at.2 + n.2);
        let solid = |d: (i32, i32, i32)| solid_at(front.0 + d.0, front.1 + d.1, front.2 + d.2);
        let step = |su: i32, sv: i32| (ui.0 * su + vi.0 * sv, ui.1 * su + vi.1 * sv, ui.2 * su + vi.2 * sv);
        // corners in order (-,-), (+,-), (+,+), (-,+)
        let signs = [(-1, -1), (1, -1), (1, 1), (-1, 1)];
        let mut p = [centre - a - b, centre + a - b, centre + a + b, centre - a + b];
        let mut ao = [0.0f32; 4];
        let mut open = [0usize; 4];
        for i in 0..4 {
            let (su, sv) = signs[i];
            open[i] = corner_openness(solid(step(su, 0)), solid(step(0, sv)), solid(step(su, sv)));
            ao[i] = AO_LEVEL[open[i]];
        }
        if (p[1] - p[0]).cross(p[2] - p[0]).dot(nv) < 0.0 {
            p.reverse();
            ao.reverse();
            open.reverse();
        }
        let base = m.vertices.len() as u32;
        let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        for i in 0..4 {
            let mut vert = Vertex::new(p[i], nv, uv[i]);
            vert.color = color.map(|c| c * ao[i]);
            m.vertices.push(vert);
        }
        // split along the diagonal whose ends are the more alike, so a dark corner does not smear across the face
        if open[0] + open[2] >= open[1] + open[3] {
            m.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        } else {
            m.indices.extend([base + 1, base + 2, base + 3, base + 1, base + 3, base]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floor_world() -> VoxelWorld {
        let mut w = VoxelWorld::empty((4, 1, 4), 1.0);
        for z in 0..32 {
            for x in 0..32 {
                w.set(x, 0, z, Block::Stone);
            }
        }
        w.take_dirty();
        w
    }

    #[test]
    fn get_and_set_stay_inside_the_world() {
        let mut w = floor_world();
        assert_eq!(w.get(3, 0, 3), Block::Stone);
        assert_eq!(w.get(-1, 0, 0), Block::Air);
        assert_eq!(w.get(0, 99, 0), Block::Air);
        assert!(!w.set(40, 0, 0, Block::Dirt) && !w.set(3, 0, 3, Block::Stone), "outside, and no change");
        assert!(w.set(3, 1, 3, Block::Brick));
    }

    #[test]
    fn an_edit_marks_only_the_chunks_it_touches() {
        let mut w = floor_world();
        w.set(5, 1, 5, Block::Dirt);
        assert_eq!(w.take_dirty(), vec![w.chunk_id(0, 0, 0)], "the middle of a chunk");
        assert!(w.take_dirty().is_empty());
        w.set(7, 1, 5, Block::Dirt);
        assert_eq!(w.take_dirty(), vec![w.chunk_id(0, 0, 0), w.chunk_id(1, 0, 0)], "on the edge: the neighbour shows a new face too");
    }

    #[test]
    fn meshes_have_only_faces_that_touch_air() {
        let mut w = VoxelWorld::empty((1, 1, 1), 1.0);
        w.set(4, 4, 4, Block::Stone);
        assert_eq!(w.mesh_chunk(0).indices.len(), 6 * 6, "a lone cube shows six faces");
        w.set(5, 4, 4, Block::Stone);
        assert_eq!(w.mesh_chunk(0).indices.len(), 10 * 6, "two touching cubes hide the faces between them");
        // a block on the bottom of the world has no underside
        let mut f = VoxelWorld::empty((1, 1, 1), 1.0);
        f.set(1, 0, 1, Block::Stone);
        assert_eq!(f.mesh_chunk(0).indices.len(), 5 * 6);
    }

    #[test]
    fn faces_look_outwards() {
        let mut w = VoxelWorld::empty((1, 1, 1), 1.0);
        w.set(4, 4, 4, Block::Stone);
        let m = w.mesh_chunk(0);
        for t in m.indices.chunks(3) {
            let (a, b, c) = (m.vertices[t[0] as usize].pos, m.vertices[t[1] as usize].pos, m.vertices[t[2] as usize].pos);
            let n = (b - a).cross(c - a).norm();
            let centre = (a + b + c) * (1.0 / 3.0);
            let cube = w.block_origin(4, 4, 4) + v3(0.5, 0.5, 0.5);
            assert!(n.dot(centre - cube) > 0.4, "counter-clockwise seen from outside");
            assert!(n.dot(m.vertices[t[0] as usize].normal) > 0.99, "normal matches winding");
        }
    }

    #[test]
    fn rays_find_the_first_block_and_the_face() {
        let mut w = floor_world();
        w.set(20, 1, 16, Block::Brick);
        // straight down onto the floor
        let o = w.block_origin(8, 0, 8) + v3(0.5, 5.0, 0.5);
        let h = w.raycast(o, -Vec3::Y, 20.0).unwrap();
        assert_eq!((h.block, h.normal), ((8, 0, 8), (0, 1, 0)));
        assert!((h.t - 4.0).abs() < 1e-3, "{}", h.t);
        // along the floor into the brick from the west
        let o = w.block_origin(10, 1, 16) + v3(0.5, 0.5, 0.5);
        let h = w.raycast(o, Vec3::X, 20.0).unwrap();
        assert_eq!((h.block, h.normal), ((20, 1, 16), (-1, 0, 0)));
        assert!((h.t - 9.5).abs() < 1e-3);
        assert!(w.raycast(o, Vec3::X, 5.0).is_none(), "too far");
        assert!(w.raycast(o, Vec3::Y, 50.0).is_none(), "into the sky");
        // diagonals neither skip nor repeat blocks
        let h = w.raycast(w.block_origin(2, 5, 2) + v3(0.1, 0.1, 0.1), v3(1.0, -1.0, 1.0), 20.0).unwrap();
        assert_eq!(h.block.1, 0);
    }

    #[test]
    fn breaking_and_placing_follow_the_face() {
        let mut w = floor_world();
        let o = w.block_origin(8, 0, 8) + v3(0.5, 5.0, 0.5);
        let hit = w.raycast(o, -Vec3::Y, 20.0).unwrap();
        assert!(w.place_block(&hit, Block::Brick));
        assert_eq!(w.get(8, 1, 8), Block::Brick);
        let hit = w.raycast(o, -Vec3::Y, 20.0).unwrap();
        assert_eq!(hit.block, (8, 1, 8));
        assert_eq!(w.break_block(&hit), Some(Block::Brick));
        assert_eq!(w.get(8, 1, 8), Block::Air);
        // digging a hole in the floor opens the way down
        let hit = w.raycast(o, -Vec3::Y, 20.0).unwrap();
        assert_eq!(w.break_block(&hit), Some(Block::Stone));
        assert!(w.raycast(o, -Vec3::Y, 20.0).is_none(), "one-block floor, nothing under it");
        let started_inside = VoxelHit { block: (1, 0, 1), normal: (0, 0, 0), t: 0.0 };
        assert!(!w.place_block(&started_inside, Block::Dirt));
    }

    #[test]
    fn generation_is_deterministic_and_has_caves_trees_and_layers() {
        let a = VoxelWorld::generate((8, 4, 8), 1.0, 11);
        let b = VoxelWorld::generate((8, 4, 8), 1.0, 11);
        let c = VoxelWorld::generate((8, 4, 8), 1.0, 12);
        assert_eq!(a.cells, b.cells, "same seed, same world");
        assert_ne!(a.cells, c.cells, "a different seed makes a different world");
        let count = |w: &VoxelWorld, t: Block| w.cells.iter().filter(|&&b| b == t).count();
        assert!(count(&a, Block::Stone) > 2000 && count(&a, Block::Dirt) > 500);
        assert!(count(&a, Block::Wood) > 0 && count(&a, Block::Leaves) > 0, "trees");
        // a cave is air with stone above it and below it
        let (sx, sy, sz) = a.size();
        let mut caves = 0;
        for z in 0..sz {
            for x in 0..sx {
                for y in 3..sy - 1 {
                    if a.get(x, y, z) == Block::Air && a.get(x, y - 1, z) == Block::Stone && a.get(x, y + 1, z).solid() {
                        caves += 1;
                    }
                }
            }
        }
        assert!(caves > 20, "caves under the ground: {caves}");
        assert!((0..sx).all(|x| a.get(x, 0, 5).solid()), "a solid floor");
        assert!(a.take_dirty_len() == 0);
    }

    impl VoxelWorld {
        fn take_dirty_len(&self) -> usize {
            self.dirty.len()
        }
    }

    #[test]
    fn the_scene_has_a_solid_node_for_each_chunk_and_the_ground_can_be_walked() {
        let w = VoxelWorld::generate((8, 4, 8), 1.0, 3);
        let s = w.scene();
        assert_eq!(s.nodes.len(), 256);
        assert!(s.nodes.iter().all(|n| n.solid));
        let y = w.surface_y(0.5, 0.5);
        assert!(y >= 1.0);
        let mut body = crate::physics::Walker::new(v3(0.5, y + 1.0, 0.5));
        let col = s.collision_grid();
        for _ in 0..240 {
            body.step(&col, 1.0 / 60.0, Vec3::ZERO, false);
        }
        assert!(body.on_ground && (body.pos.y - y).abs() < 0.3, "{:?} vs {y}", body.pos);
    }

    #[test]
    fn corners_beside_walls_are_darker_and_open_ground_is_full_bright() {
        let mut w = VoxelWorld::empty((2, 1, 2), 1.0);
        for z in 0..16 {
            for x in 0..16 {
                w.set(x, 0, z, Block::Stone);
            }
        }
        w.set(12, 1, 12, Block::Stone); // a pillar one block tall
        let m = w.mesh_chunk(w.chunk_id(0, 0, 0)); // blocks 0..8, the pillar is in chunk (1,0,1)
        let tops = |m: &Mesh| m.vertices.iter().filter(|v| v.normal.y > 0.9).map(|v| v.color[0]).collect::<Vec<f32>>();
        let t = tops(&m);
        let (lo, hi) = (t.iter().cloned().fold(1.0f32, f32::min), t.iter().cloned().fold(0.0f32, f32::max));
        assert!(hi < lo * 1.25, "open ground varies only by the little per-block jitter: {lo}..{hi}");
        let m = w.mesh_chunk(w.chunk_id(1, 0, 1));
        // the floor top faces next to the pillar have corners touching it: those vertices are darker than open ones
        let floor_tops: Vec<f32> = m.vertices.iter().filter(|v| v.normal.y > 0.9 && v.pos.y < 1.01 && v.pos.y > 0.99).map(|v| v.color[0]).collect();
        let (lo, hi) = (floor_tops.iter().cloned().fold(1.0f32, f32::min), floor_tops.iter().cloned().fold(0.0f32, f32::max));
        assert!(lo < 0.75 * hi, "creases shade: {lo} vs {hi}");
    }

    #[test]
    fn corner_openness_follows_the_three_neighbours() {
        assert_eq!(corner_openness(false, false, false), 3);
        assert_eq!(corner_openness(true, false, false), 2);
        assert_eq!(corner_openness(false, false, true), 2);
        assert_eq!(corner_openness(true, true, false), 0);
        assert_eq!(corner_openness(true, true, true), 0, "two walls shut the corner in even with the diagonal filled");
        assert_eq!(corner_openness(true, false, true), 1);
    }

    #[test]
    fn an_edit_re_meshes_only_the_few_chunks_around_it() {
        let mut w = VoxelWorld::generate((8, 4, 8), 1.0, 5);
        w.take_dirty();
        w.set(20, 10, 20, Block::Air);
        w.set(20, 10, 20, Block::Stone);
        let n = w.take_dirty().len();
        assert!(n >= 1 && n <= 8, "{n} chunks of {}", w.chunk_count());
    }

    #[test]
    fn box_hits_sees_blocks() {
        let w = floor_world();
        let o = w.block_origin(8, 0, 8);
        assert!(w.box_hits(o + v3(0.2, 0.2, 0.2), o + v3(0.8, 0.8, 0.8)));
        assert!(!w.box_hits(o + v3(0.2, 1.2, 0.2), o + v3(0.8, 2.8, 0.8)));
    }
}
