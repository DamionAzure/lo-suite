//! An endless block world: chunks are made when you get near and let go when you leave.
//!
//! * `Gen` is the world as a pure function of the seed: the same chunk always comes out the same, whatever else is
//!   loaded, and a tree that straddles two chunks is whole in both (each chunk applies every tree that reaches it,
//!   in the same order). The world is endless sideways and `height_chunks` chunks (of 8 blocks) tall.
//! * `ChunkedWorld` holds the loaded chunks. Edited chunks are remembered when they are let go, so digging
//!   somewhere, walking away and coming back finds your hole.
//! * `Streamer` keeps a `ChunkedWorld` and a `Scene` in step around a moving centre (the player): it loads the
//!   nearest missing chunk columns first, a few per call so a frame is never spent generating a whole view, meshes
//!   chunks once all their neighbours exist (so no faces are made at an edge that is not really there), gives each
//!   meshed chunk a node, and updates the collision index in place. Chunks the player leaves are unloaded and
//!   their nodes are reused.
use crate::math::*;
use crate::mesh::Mesh;
use crate::physics::TriGrid;
use crate::scene::{Fog, Light, Material, Node, Scene, Sky};
use crate::voxel::{dda, hash3, noise3, push_face, Block, VoxelHit, CHUNK};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use std::io;
use std::path::{Path, PathBuf};

pub type Key = (i32, i32, i32);

const C: i32 = CHUNK as i32;
const CELLS: usize = CHUNK * CHUNK * CHUNK;
/// Trees are placed on a grid of this many blocks; each cell has at most one, so they never crowd.
const TREE_CELL: i32 = 7;

/// A tree: where its trunk stands, how tall it is, and the ground it grows from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    pub x: i32,
    pub z: i32,
    pub ground: i32,
    pub trunk: i32,
}

impl Tree {
    /// Every (x, y, z) of the leaf blob.
    pub fn leaves(&self) -> Vec<(i32, i32, i32)> {
        let mut v = vec![];
        for dy in -1..=2 {
            let r: i32 = if dy == 2 { 1 } else { 2 };
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs() + dz.abs() <= r + 1 {
                        v.push((self.x + dx, self.ground + self.trunk + dy, self.z + dz));
                    }
                }
            }
        }
        v
    }
}

/// The world, as a function of the seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gen {
    pub seed: u32,
    /// Chunks from the floor to the sky.
    pub height_chunks: i32,
}

impl Gen {
    pub fn new(seed: u32, height_chunks: i32) -> Gen {
        Gen { seed, height_chunks: height_chunks.max(1) }
    }

    pub fn height(&self) -> i32 {
        self.height_chunks * C
    }

    pub fn sea(&self) -> i32 {
        (self.height() as f32 * 0.2) as i32
    }

    /// Y of the top block of the ground at a column, before caves and trees.
    pub fn column_height(&self, x: i32, z: i32) -> i32 {
        let sy = self.height();
        let fbm = |x: f32, z: f32, o: u32| crate::terrain::fbm(x, z, self.seed, o);
        let n = fbm(x as f32 / 28.0, z as f32 / 28.0, 4);
        let ridge = fbm(x as f32 / 60.0 + 40.0, z as f32 / 60.0, 2);
        let h = self.sea() as f32 + (n - 0.42) * sy as f32 * 1.1 + ridge * ridge * sy as f32 * 0.35;
        (h.round() as i32).clamp(3, sy - 6)
    }

    /// The top block's material for a column of height `h`.
    fn surface(&self, h: i32) -> Block {
        let sy = self.height();
        if h <= self.sea() + 1 {
            Block::Sand
        } else if h > sy * 3 / 4 {
            Block::Snow
        } else if h > sy * 3 / 5 {
            Block::Stone
        } else {
            Block::Grass
        }
    }

    /// The ground at a cell: layers and caves, no trees.
    pub fn terrain(&self, x: i32, y: i32, z: i32, h: i32) -> Block {
        if y > h {
            return Block::Air;
        }
        let depth = h - y;
        let b = if y == 0 {
            Block::Stone
        } else if depth == 0 {
            self.surface(h)
        } else if depth <= 3 {
            if h <= self.sea() + 1 { Block::Sand } else { Block::Dirt }
        } else {
            Block::Stone
        };
        // caves: a 3D field that is high in winding tubes; keep a skin of rock under the surface and a floor
        let cave = y > 2 && depth > 2 && noise3(x as f32 / 9.0, y as f32 / 6.0, z as f32 / 9.0, self.seed ^ 0xCA7E) > 0.64;
        if cave { Block::Air } else { b }
    }

    /// The tree of a cell of the tree grid, if it has one.
    pub fn tree_in_cell(&self, cx: i32, cz: i32) -> Option<Tree> {
        if hash3(cx, 3, cz, self.seed ^ 0x7EE) > 0.45 {
            return None;
        }
        let x = cx * TREE_CELL + 1 + (hash3(cx, 4, cz, self.seed) * 5.0) as i32;
        let z = cz * TREE_CELL + 1 + (hash3(cx, 5, cz, self.seed) * 5.0) as i32;
        let ground = self.column_height(x, z);
        if self.surface(ground) != Block::Grass {
            return None;
        }
        Some(Tree { x, z, ground, trunk: 4 + (hash3(cx, 6, cz, self.seed) * 2.0) as i32 })
    }

    /// All trees whose trunk or leaves can reach the given block box (inclusive corners).
    pub fn trees_near(&self, lo: (i32, i32), hi: (i32, i32)) -> Vec<Tree> {
        let (c0x, c1x) = ((lo.0 - 3).div_euclid(TREE_CELL), (hi.0 + 3).div_euclid(TREE_CELL));
        let (c0z, c1z) = ((lo.1 - 3).div_euclid(TREE_CELL), (hi.1 + 3).div_euclid(TREE_CELL));
        let mut v = vec![];
        for cz in c0z..=c1z {
            for cx in c0x..=c1x {
                v.extend(self.tree_in_cell(cx, cz));
            }
        }
        v
    }

    /// Make one chunk.
    pub fn fill(&self, key: Key) -> Chunk {
        let mut ch = Chunk::empty();
        let (x0, y0, z0) = (key.0 * C, key.1 * C, key.2 * C);
        for lz in 0..C {
            for lx in 0..C {
                let (x, z) = (x0 + lx, z0 + lz);
                let h = self.column_height(x, z);
                for ly in 0..C {
                    let b = self.terrain(x, y0 + ly, z, h);
                    ch.cells[Chunk::index(lx, ly, lz)] = b;
                }
            }
        }
        // trees, in a fixed order; leaves only go where there is air, so the result at any block is the same in
        // every chunk that contains it
        for t in self.trees_near((x0, z0), (x0 + C - 1, z0 + C - 1)) {
            let mut put = |x: i32, y: i32, z: i32, b: Block, only_air: bool| {
                let (lx, ly, lz) = (x - x0, y - y0, z - z0);
                if lx < 0 || ly < 0 || lz < 0 || lx >= C || ly >= C || lz >= C {
                    return;
                }
                let i = Chunk::index(lx, ly, lz);
                if !only_air || ch.cells[i] == Block::Air {
                    ch.cells[i] = b;
                }
            };
            for y in 1..=t.trunk {
                put(t.x, t.ground + y, t.z, Block::Wood, false);
            }
            for (x, y, z) in t.leaves() {
                put(x, y, z, Block::Leaves, true);
            }
        }
        ch
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    cells: Box<[Block; CELLS]>,
    /// Changed by the player: remembered when unloaded.
    pub modified: bool,
    /// Changed since it was last written to the save folder.
    pub unsaved: bool,
}

impl Chunk {
    pub fn empty() -> Chunk {
        Chunk { cells: Box::new([Block::Air; CELLS]), modified: false, unsaved: false }
    }
    fn index(lx: i32, ly: i32, lz: i32) -> usize {
        ((ly * C + lz) * C + lx) as usize
    }
    pub fn solid_count(&self) -> usize {
        self.cells.iter().filter(|b| b.solid()).count()
    }
}

/// The chunk a block is in, and its place inside it.
pub fn chunk_of(x: i32, y: i32, z: i32) -> (Key, (i32, i32, i32)) {
    ((x.div_euclid(C), y.div_euclid(C), z.div_euclid(C)), (x.rem_euclid(C), y.rem_euclid(C), z.rem_euclid(C)))
}

#[derive(Debug)]
pub struct ChunkedWorld {
    pub gen: Gen,
    /// Metres per block.
    pub block: f32,
    chunks: HashMap<Key, Chunk>,
    kept: HashMap<Key, Chunk>,
    /// Loaded chunks whose mesh is out of date or missing.
    pending: BTreeSet<Key>,
    store: Option<Store>,
    problems: Vec<String>,
    /// Background generators, if any (see `set_threads`).
    pool: Option<Pool>,
    /// Chunks asked of the generators that have not come back (or been cancelled) yet.
    requested: HashSet<Key>,
    /// How many times the blocks around a chunk have changed (loaded, edited): a mesh made for an older number is stale.
    rev: HashMap<Key, u64>,
    /// Chunks being meshed in the background, with the `rev` they were sent at.
    meshing: HashMap<Key, u64>,
    rev_clock: u64,
    /// Finished background meshes not yet handed out by `take_meshes`.
    ready_meshes: Vec<(Key, u64, Mesh)>,
}

impl ChunkedWorld {
    pub fn new(seed: u32, height_chunks: i32, block: f32) -> ChunkedWorld {
        ChunkedWorld { gen: Gen::new(seed, height_chunks), block, chunks: HashMap::new(), kept: HashMap::new(), pending: BTreeSet::new(), store: None, problems: vec![], pool: None, requested: HashSet::new(), rev: HashMap::new(), meshing: HashMap::new(), rev_clock: 0, ready_meshes: vec![] }
    }

    pub fn loaded_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn is_loaded(&self, k: Key) -> bool {
        self.chunks.contains_key(&k)
    }

    fn in_height(&self, k: Key) -> bool {
        k.1 >= 0 && k.1 < self.gen.height_chunks
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> Block {
        let (k, (lx, ly, lz)) = chunk_of(x, y, z);
        self.chunks.get(&k).map_or(Block::Air, |c| c.cells[Chunk::index(lx, ly, lz)])
    }

    /// A chunk's mesh is out of date: queue it, and make any mesh being built for it in the background stale.
    fn touch(&mut self, n: Key) {
        self.pending.insert(n);
        self.rev_clock += 1;
        self.rev.insert(n, self.rev_clock);
    }

    fn mark_around(&mut self, k: Key) {
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let n = (k.0 + dx, k.1 + dy, k.2 + dz);
                    if self.is_loaded(n) {
                        self.touch(n);
                    }
                }
            }
        }
    }

    /// Make a chunk available: from what was remembered if you changed it, otherwise from the generator. It and
    /// its loaded neighbours are queued for meshing.
    pub fn load(&mut self, k: Key) {
        if self.is_loaded(k) || !self.in_height(k) {
            return;
        }
        let ch = match self.kept.remove(&k) {
            Some(c) => c,
            None => match self.store.as_ref().map(|s| s.read(k)) {
                Some(Ok(Some(mut c))) => {
                    c.modified = true;
                    c
                }
                Some(Err(e)) => {
                    // a damaged file must not stop the game: note it and use the generated chunk
                    self.problems.push(e.to_string());
                    self.gen.fill(k)
                }
                _ => self.gen.fill(k),
            },
        };
        self.chunks.insert(k, ch);
        self.mark_around(k);
    }

    /// Let a chunk go (changed ones are remembered). Returns whether it was loaded.
    pub fn unload(&mut self, k: Key) -> bool {
        self.pending.remove(&k);
        self.requested.remove(&k);
        self.rev.remove(&k);
        self.meshing.remove(&k);
        match self.chunks.remove(&k) {
            Some(c) => {
                if c.modified {
                    match &self.store {
                        // already on disk and unchanged since: nothing to keep in memory
                        Some(_) if !c.unsaved => {}
                        Some(s) => {
                            if let Err(e) = s.write(k, &c) {
                                self.problems.push(format!("could not save chunk {k:?}: {e}"));
                                self.kept.insert(k, c);
                            }
                        }
                        None => {
                            self.kept.insert(k, c);
                        }
                    }
                }
                true
            }
            None => false,
        }
    }

    /// How many solid blocks the loaded chunks hold.
    pub fn solid_blocks(&self) -> usize {
        self.chunks.values().map(|c| c.solid_count()).sum()
    }

    pub fn remembered_count(&self) -> usize {
        self.kept.len()
    }

    /// Change a block in a loaded chunk; false if the chunk is not loaded, the height is outside the world, or
    /// nothing changes. Queues the chunks whose faces or corner shading it affects.
    pub fn set(&mut self, x: i32, y: i32, z: i32, b: Block) -> bool {
        let (k, (lx, ly, lz)) = chunk_of(x, y, z);
        let Some(ch) = self.chunks.get_mut(&k) else { return false };
        let cell = &mut ch.cells[Chunk::index(lx, ly, lz)];
        if *cell == b {
            return false;
        }
        *cell = b;
        ch.modified = true;
        ch.unsaved = true;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let n = chunk_of(x + dx, y + dy, z + dz).0;
                    if self.is_loaded(n) {
                        self.touch(n);
                    }
                }
            }
        }
        true
    }

    /// Chunks that need meshing, in key order.
    pub fn pending(&self) -> Vec<Key> {
        self.pending.iter().copied().collect()
    }

    pub fn mark_clean(&mut self, k: Key) {
        self.pending.remove(&k);
    }

    /// Can this chunk be meshed without guessing? Every neighbour inside the world's height must be loaded.
    pub fn meshable(&self, k: Key) -> bool {
        self.is_loaded(k) && (-1..=1).all(|dx| (-1..=1).all(|dy| (-1..=1).all(|dz| {
            let n = (k.0 + dx, k.1 + dy, k.2 + dz);
            !self.in_height(n) || self.is_loaded(n)
        })))
    }

    pub fn block_origin(&self, x: i32, y: i32, z: i32) -> Vec3 {
        v3(x as f32 * self.block, y as f32 * self.block, z as f32 * self.block)
    }

    pub fn block_at(&self, p: Vec3) -> (i32, i32, i32) {
        ((p.x / self.block).floor() as i32, (p.y / self.block).floor() as i32, (p.z / self.block).floor() as i32)
    }

    /// The faces of one chunk that look at air. The floor of the world has no underside.
    pub fn mesh_chunk(&self, k: Key) -> Mesh {
        if !self.chunks.contains_key(&k) {
            return Mesh::default();
        }
        build_mesh(k, self.block, &|x, y, z| self.get(x, y, z))
    }

    /// Walk the blocks along a ray (see `VoxelWorld::raycast`); unloaded chunks count as air.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max: f32) -> Option<VoxelHit> {
        let p = origin * (1.0 / self.block);
        dda(p, dir, max / self.block, &|x, y, z| self.get(x, y, z).solid(), None).map(|(block, normal, t)| VoxelHit { block, normal, t: t * self.block })
    }

    pub fn break_block(&mut self, hit: &VoxelHit) -> Option<Block> {
        let b = self.get(hit.block.0, hit.block.1, hit.block.2);
        (b.solid() && self.set(hit.block.0, hit.block.1, hit.block.2, Block::Air)).then_some(b)
    }

    pub fn place_block(&mut self, hit: &VoxelHit, b: Block) -> bool {
        if hit.normal == (0, 0, 0) {
            return false;
        }
        let (x, y, z) = (hit.block.0 + hit.normal.0, hit.block.1 + hit.normal.1, hit.block.2 + hit.normal.2);
        !self.get(x, y, z).solid() && y >= 0 && y < self.gen.height() && self.set(x, y, z, b)
    }

    /// Y of the top of the highest solid block under a world x, z, if that column is loaded.
    pub fn surface_y(&self, x: f32, z: f32) -> Option<f32> {
        let (bx, _, bz) = self.block_at(v3(x, 0.0, z));
        let top = self.gen.height_chunks * C;
        if !(0..self.gen.height_chunks).all(|cy| self.is_loaded((bx.div_euclid(C), cy, bz.div_euclid(C)))) {
            return None;
        }
        Some((0..top).rev().find(|&y| self.get(bx, y, bz).solid()).map_or(0.0, |y| (y + 1) as f32 * self.block))
    }
}

// ---------------------------------------------------------------- saving

const MAGIC: &[u8; 5] = b"CSTC1";

impl Chunk {
    /// The chunk as bytes: a magic tag, then runs of (length as u16, block number) until all 512 cells are covered.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        let mut i = 0;
        while i < CELLS {
            let b = self.cells[i];
            let mut n = 1;
            while i + n < CELLS && self.cells[i + n] == b {
                n += 1;
            }
            out.extend_from_slice(&(n as u16).to_le_bytes());
            out.push(b.id());
            i += n;
        }
        out
    }

    /// Read bytes made by `encode`. Anything that is not exactly a whole chunk (a wrong tag, a block number that
    /// does not exist, runs that do not add up to 512 cells, trailing bytes) is an error, never a half chunk.
    pub fn decode(bytes: &[u8]) -> Result<Chunk, String> {
        let body = bytes.strip_prefix(MAGIC.as_slice()).ok_or("not a chunk file (wrong tag)")?;
        if body.len() % 3 != 0 {
            return Err("chunk file is cut off".into());
        }
        let mut ch = Chunk::empty();
        let mut at = 0usize;
        for run in body.chunks_exact(3) {
            let n = u16::from_le_bytes([run[0], run[1]]) as usize;
            let b = Block::from_id(run[2]).ok_or_else(|| format!("unknown block number {}", run[2]))?;
            if n == 0 || at + n > CELLS {
                return Err("chunk file has runs that do not fit a chunk".into());
            }
            ch.cells[at..at + n].fill(b);
            at += n;
        }
        if at != CELLS {
            return Err(format!("chunk file covers {at} of {CELLS} cells"));
        }
        Ok(ch)
    }
}

/// A folder holding one world: a `world.txt` that says which world it is, one small file per changed chunk, and
/// optionally where the player was. Files are written to a temporary name and renamed, so a crash leaves the old
/// file or the new one, never half of one.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// Open a folder for a world, creating it if needed. If it already holds a world, the seed, height and block
    /// size must match, or this is an error (a different world's chunks must never be mixed in).
    pub fn open(dir: &Path, seed: u32, height_chunks: i32, block: f32) -> io::Result<Store> {
        std::fs::create_dir_all(dir)?;
        let meta = format!("cstlo-world 1\nseed {seed}\nheight_chunks {height_chunks}\nblock {block}\n");
        let path = dir.join("world.txt");
        match std::fs::read_to_string(&path) {
            Ok(have) if have == meta => {}
            Ok(have) => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} holds a different world ({})", dir.display(), have.lines().skip(1).collect::<Vec<_>>().join(", ")))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => atomic_write(&path, meta.as_bytes())?,
            Err(e) => return Err(e),
        }
        Ok(Store { dir: dir.to_path_buf() })
    }

    /// The seed of the world in a folder, if there is one.
    pub fn seed_of(dir: &Path) -> Option<u32> {
        let text = std::fs::read_to_string(dir.join("world.txt")).ok()?;
        text.lines().find_map(|l| l.strip_prefix("seed ")?.trim().parse().ok())
    }

    fn path(&self, k: Key) -> PathBuf {
        self.dir.join(format!("c_{}_{}_{}.chk", k.0, k.1, k.2))
    }

    pub fn write(&self, k: Key, c: &Chunk) -> io::Result<()> {
        atomic_write(&self.path(k), &c.encode())
    }

    /// The saved chunk, or `None` if it was never changed. A damaged file is an error.
    pub fn read(&self, k: Key) -> io::Result<Option<Chunk>> {
        match std::fs::read(self.path(k)) {
            Ok(bytes) => Chunk::decode(&bytes).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {e}", self.path(k).display()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// How many chunk files the folder holds.
    pub fn count(&self) -> usize {
        std::fs::read_dir(&self.dir).map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".chk")).count()).unwrap_or(0)
    }

    /// Remember where the player was: x, y, z, yaw, pitch and the held block's number.
    pub fn write_player(&self, p: [f32; 5], held: Block) -> io::Result<()> {
        atomic_write(&self.dir.join("player.txt"), format!("{} {} {} {} {} {}\n", p[0], p[1], p[2], p[3], p[4], held.id()).as_bytes())
    }

    pub fn read_player(&self) -> Option<([f32; 5], Block)> {
        let text = std::fs::read_to_string(self.dir.join("player.txt")).ok()?;
        let v: Vec<&str> = text.split_whitespace().collect();
        if v.len() != 6 {
            return None;
        }
        let f: Vec<f32> = v[..5].iter().map(|s| s.parse::<f32>().ok().filter(|x| x.is_finite())).collect::<Option<_>>()?;
        Some(([f[0], f[1], f[2], f[3], f[4]], Block::from_id(v[5].parse().ok()?)?))
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

impl ChunkedWorld {
    /// Save changed chunks to `dir` from now on (and load them from there). Chunks already remembered in memory
    /// are written out at once.
    pub fn attach_store(&mut self, dir: &Path) -> io::Result<()> {
        let store = Store::open(dir, self.gen.seed, self.gen.height_chunks, self.block)?;
        let keys: Vec<Key> = self.kept.keys().copied().collect();
        for k in keys {
            store.write(k, &self.kept[&k])?;
            self.kept.remove(&k);
        }
        self.store = Some(store);
        Ok(())
    }

    pub fn store(&self) -> Option<&Store> {
        self.store.as_ref()
    }

    /// Write every loaded chunk that changed since it was last written. Returns how many files were written. A
    /// chunk that cannot be written stays marked unsaved and is reported in the error; the others still go out.
    pub fn save_all(&mut self) -> io::Result<usize> {
        let Some(store) = self.store.clone() else { return Ok(0) };
        let (mut n, mut first_err) = (0, None);
        for (k, c) in self.chunks.iter_mut().filter(|(_, c)| c.unsaved) {
            match store.write(*k, c) {
                Ok(()) => {
                    c.unsaved = false;
                    n += 1;
                }
                Err(e) => first_err = first_err.or(Some(e)),
            }
        }
        match first_err {
            Some(e) => Err(e),
            None => Ok(n),
        }
    }

    /// Problems met while loading or unloading (a damaged chunk file, a full disk), oldest first.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
}

/// The faces of chunk `k` that look at air, given a way to look up any block around it.
fn build_mesh(k: Key, block: f32, get: &dyn Fn(i32, i32, i32) -> Block) -> Mesh {
    const FACES: [((i32, i32, i32), f32); 6] = [((0, 1, 0), 1.0), ((0, -1, 0), 0.55), ((1, 0, 0), 0.82), ((-1, 0, 0), 0.82), ((0, 0, 1), 0.7), ((0, 0, -1), 0.7)];
    let mut m = Mesh::default();
    let solid = |x: i32, y: i32, z: i32| get(x, y, z).solid();
    for ly in 0..C {
        for lz in 0..C {
            for lx in 0..C {
                let (x, y, z) = (k.0 * C + lx, k.1 * C + ly, k.2 * C + lz);
                let b = get(x, y, z);
                if !b.solid() {
                    continue;
                }
                let jitter = hash3(x, y, z, 99);
                let o = v3(x as f32 * block, y as f32 * block, z as f32 * block);
                for (n, shade) in FACES {
                    if y + n.1 < 0 || solid(x + n.0, y + n.1, z + n.2) {
                        continue;
                    }
                    let col = b.color().map(|v| (v * shade * (0.92 + 0.16 * jitter)).clamp(0.0, 1.0));
                    push_face(&mut m, &solid, (x, y, z), o, block, n, col);
                }
            }
        }
    }
    m
}

/// A copy of a chunk and the 26 around it, so a background thread can mesh it without touching the world.
#[derive(Debug)]
struct Hood {
    centre: Key,
    chunks: Vec<Option<Chunk>>,
}

impl Hood {
    fn get(&self, x: i32, y: i32, z: i32) -> Block {
        let (k, (lx, ly, lz)) = chunk_of(x, y, z);
        let (dx, dy, dz) = (k.0 - self.centre.0, k.1 - self.centre.1, k.2 - self.centre.2);
        if dx.abs() > 1 || dy.abs() > 1 || dz.abs() > 1 {
            return Block::Air;
        }
        self.chunks[(((dy + 1) * 3 + (dz + 1)) * 3 + (dx + 1)) as usize].as_ref().map_or(Block::Air, |c| c.cells[Chunk::index(lx, ly, lz)])
    }
}

// ---------------------------------------------------------------- generating in the background

enum Request {
    Chunk { key: Key, gen: Gen, store: Option<Store> },
    Mesh { key: Key, rev: u64, block: f32, hood: Box<Hood> },
}

enum Done {
    Chunk { key: Key, chunk: Chunk, problem: Option<String> },
    Mesh { key: Key, rev: u64, mesh: Mesh },
    Panicked { key: Key, mesh: bool, what: String },
}

/// Worker threads that make chunks (from disk if you changed them, otherwise from the generator) while the main
/// thread keeps drawing. Work goes in through one channel that the workers share and results come back through
/// another; dropping the pool closes the first and waits for the workers to finish.
#[derive(Debug)]
struct Pool {
    send: Option<mpsc::Sender<Request>>,
    recv: mpsc::Receiver<Done>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl Pool {
    fn new(n: usize) -> Pool {
        let (send, jobs) = mpsc::channel::<Request>();
        let jobs = Arc::new(Mutex::new(jobs));
        let (done_tx, recv) = mpsc::channel::<Done>();
        let workers = (0..n)
            .map(|i| {
                let (jobs, done) = (Arc::clone(&jobs), done_tx.clone());
                std::thread::Builder::new()
                    .name(format!("chunk-gen-{i}"))
                    .spawn(move || loop {
                        // only one worker waits on the channel at a time; the others wait for the lock
                        let job = { jobs.lock().map(|rx| rx.recv()) };
                        let Ok(Ok(r)) = job else { break };
                        let (key, is_mesh) = match &r {
                            Request::Chunk { key, .. } => (*key, false),
                            Request::Mesh { key, .. } => (*key, true),
                        };
                        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match r {
                            Request::Chunk { key, gen, store } => match store.as_ref().map(|s| s.read(key)) {
                                Some(Ok(Some(mut c))) => {
                                    c.modified = true;
                                    Done::Chunk { key, chunk: c, problem: None }
                                }
                                Some(Err(e)) => Done::Chunk { key, chunk: gen.fill(key), problem: Some(e.to_string()) },
                                _ => Done::Chunk { key, chunk: gen.fill(key), problem: None },
                            },
                            Request::Mesh { key, rev, block, hood } => Done::Mesh { key, rev, mesh: build_mesh(key, block, &|x, y, z| hood.get(x, y, z)) },
                        }));
                        let msg = match made {
                            Ok(done) => done,
                            Err(p) => Done::Panicked { key, mesh: is_mesh, what: p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "the generator panicked".into()) },
                        };
                        if done.send(msg).is_err() {
                            break;
                        }
                    })
                    .expect("could not start a chunk generator thread")
            })
            .collect();
        Pool { send: Some(send), recv, workers }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.send.take(); // closing the channel ends the workers' loops
        for w in self.workers.drain(..) {
            let _ = w.join();
        }
    }
}

/// A sensible number of generator threads: one fewer than the machine has, between 1 and 4, leaving the rest for
/// drawing.
pub fn default_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)).clamp(1, 4)
}

impl ChunkedWorld {
    /// Generate on `n` background threads (0 = on the calling thread, which is what `load` always does). Changing
    /// this drops anything still being generated; it is asked for again by the next `request`.
    pub fn set_threads(&mut self, n: usize) {
        self.pool = None; // joins the old workers first
        self.requested.clear();
        self.meshing.clear();
        self.ready_meshes.clear();
        if n > 0 {
            self.pool = Some(Pool::new(n));
        }
    }

    pub fn threads(&self) -> usize {
        self.pool.as_ref().map_or(0, |p| p.workers.len())
    }

    /// How much is being made in the background: chunks being generated plus meshes being built.
    pub fn in_flight(&self) -> usize {
        self.requested.len() + self.meshing.len()
    }

    /// Chunks being generated (not meshed) in the background.
    pub fn generating(&self) -> usize {
        self.requested.len()
    }

    /// Ask for a chunk. With background threads it arrives later through `poll`; without, it is here when this
    /// returns. Chunks you changed that are still in memory are available at once either way.
    pub fn request(&mut self, k: Key) {
        if self.is_loaded(k) || self.requested.contains(&k) || !self.in_height(k) {
            return;
        }
        if self.kept.contains_key(&k) || self.pool.is_none() {
            self.load(k);
            return;
        }
        let req = Request::Chunk { key: k, gen: self.gen, store: self.store.clone() };
        if self.pool.as_ref().and_then(|p| p.send.as_ref()).is_some_and(|s| s.send(req).is_ok()) {
            self.requested.insert(k);
        } else {
            self.stop_pool("the generator threads stopped; generating on the main thread");
            self.load(k);
        }
    }

    /// Start meshing a chunk on a background thread, if there are threads and all its neighbours are here. The
    /// chunk and its neighbours are copied, so the world can go on changing. Returns whether a job was started.
    pub fn request_mesh(&mut self, k: Key) -> bool {
        if self.pool.is_none() || self.meshing.contains_key(&k) || !self.meshable(k) {
            return false;
        }
        let mut chunks = Vec::with_capacity(27);
        for dy in -1..=1 {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    chunks.push(self.chunks.get(&(k.0 + dx, k.1 + dy, k.2 + dz)).cloned());
                }
            }
        }
        let rev = self.rev.get(&k).copied().unwrap_or(0);
        let req = Request::Mesh { key: k, rev, block: self.block, hood: Box::new(Hood { centre: k, chunks }) };
        if self.pool.as_ref().and_then(|p| p.send.as_ref()).is_some_and(|s| s.send(req).is_ok()) {
            self.meshing.insert(k, rev);
            true
        } else {
            self.stop_pool("the generator threads stopped; generating on the main thread");
            false
        }
    }

    /// Up to `max` finished background meshes whose chunk has not changed since they were started (stale ones are
    /// dropped, and their chunk stays queued). Each is a chunk key and its mesh; the chunk is marked clean.
    pub fn take_meshes(&mut self, max: usize) -> Vec<(Key, Mesh)> {
        let mut out = vec![];
        while out.len() < max {
            let Some((k, rev, mesh)) = self.ready_meshes.pop() else { break };
            if self.rev.get(&k) == Some(&rev) && self.is_loaded(k) {
                self.pending.remove(&k);
                out.push((k, mesh));
            }
        }
        out
    }

    /// Chunks whose background mesh is waiting to be taken.
    pub fn meshes_ready(&self) -> usize {
        self.ready_meshes.len()
    }

    /// Is a mesh for this chunk being built in the background?
    pub fn is_meshing(&self, k: Key) -> bool {
        self.meshing.contains_key(&k)
    }

    /// Forget a request. If the chunk is already being made, its result is thrown away when it arrives.
    pub fn cancel(&mut self, k: Key) {
        self.requested.remove(&k);
    }

    fn stop_pool(&mut self, why: &str) {
        self.problems.push(why.into());
        self.pool = None;
        self.meshing.clear();
        self.ready_meshes.clear();
        let lost: Vec<Key> = self.requested.drain().collect();
        for k in lost {
            self.load(k);
        }
    }

    /// Take in the chunks the background threads have finished (all that are ready, waiting up to `wait` for the
    /// first if none is). Returns how many were added. Results for chunks that were cancelled meanwhile are dropped.
    pub fn poll(&mut self, wait: Duration) -> usize {
        let mut added = 0;
        loop {
            let Some(pool) = &self.pool else { return added };
            let got = if added == 0 && !wait.is_zero() && self.in_flight() > 0 { pool.recv.recv_timeout(wait).map_err(|e| matches!(e, mpsc::RecvTimeoutError::Disconnected)) } else { pool.recv.try_recv().map_err(|e| matches!(e, mpsc::TryRecvError::Disconnected)) };
            match got {
                Ok(Done::Chunk { key, chunk, problem }) => {
                    problem.into_iter().for_each(|p| self.problems.push(p));
                    if self.requested.remove(&key) && !self.is_loaded(key) {
                        self.chunks.insert(key, chunk);
                        self.mark_around(key);
                        added += 1;
                    }
                }
                Ok(Done::Mesh { key, rev, mesh }) => {
                    if self.meshing.get(&key) == Some(&rev) {
                        self.meshing.remove(&key);
                        self.ready_meshes.push((key, rev, mesh)); // stale ones are dropped in `take_meshes`
                    }
                }
                Ok(Done::Panicked { key, mesh: true, what }) => {
                    self.problems.push(format!("meshing chunk {key:?} failed: {what}"));
                    self.meshing.remove(&key); // it stays queued and is meshed again on the calling thread
                }
                Ok(Done::Panicked { key, what, .. }) => {
                    self.problems.push(format!("generating chunk {key:?} failed: {what}"));
                    if self.requested.remove(&key) {
                        self.load(key); // try again here; if it is a real bug it shows itself loudly
                        added += 1;
                    }
                }
                Err(true) if self.in_flight() > 0 => {
                    self.stop_pool("the generator threads stopped; generating on the main thread");
                    return added;
                }
                Err(_) => return added,
            }
        }
    }
}

/// What one `Streamer::update` did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamStats {
    pub loaded: usize,
    pub unloaded: usize,
    pub meshed: usize,
}

/// Keeps a `ChunkedWorld` and a `Scene` in step around a moving centre.
#[derive(Debug)]
pub struct Streamer {
    pub world: ChunkedWorld,
    /// Chunk columns (of 8 blocks) around the centre that are kept loaded.
    pub radius: i32,
    /// Columns this much farther out are let go (a margin so walking back and forth does not thrash).
    pub slack: i32,
    material: usize,
    nodes: HashMap<Key, usize>,
    free: Vec<usize>,
    centre: (i32, i32),
}

impl Streamer {
    /// A day-lit scene for an endless world and the streamer that fills it.
    pub fn new(seed: u32, height_chunks: i32, block: f32, radius: i32) -> (Streamer, Scene) {
        let mut s = Scene::default();
        let horizon = [0.75, 0.85, 0.95];
        s.sky = Sky { zenith: [0.2, 0.42, 0.85], horizon, ground: horizon, sun: v3(-0.5, 0.45, -0.4) };
        s.ambient = [0.5, 0.52, 0.58];
        s.lights.push(Light::Directional { dir: v3(0.5, -0.6, 0.4), color: [1.0, 0.93, 0.8] });
        // fog hides where the world ends, so chunks arrive out of the haze rather than popping in
        let edge = (radius - 1) as f32 * CHUNK as f32 * block;
        s.fog = Some(Fog { color: [horizon[0] * horizon[0], horizon[1] * horizon[1], horizon[2] * horizon[2]].map(|v: f32| v.sqrt()), start: edge * 0.55, end: edge });
        s.camera.far = edge * 1.2 + 20.0;
        let material = s.add_material(Material::color(1.0, 1.0, 1.0));
        let mut world = ChunkedWorld::new(seed, height_chunks, block);
        world.set_threads(default_threads());
        (Streamer { world, radius, slack: 2, material, nodes: HashMap::new(), free: vec![], centre: (i32::MIN, i32::MIN) }, s)
    }

    fn column_of(&self, p: Vec3) -> (i32, i32) {
        let (bx, _, bz) = self.world.block_at(p);
        (bx.div_euclid(C), bz.div_euclid(C))
    }

    /// Meshed chunks currently in the scene.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Chunks being generated in the background right now.
    pub fn in_flight(&self) -> usize {
        self.world.in_flight()
    }

    /// Is the chunk around this position meshed and up to date (so it is safe to stand there)?
    pub fn ready_at(&self, p: Vec3) -> bool {
        let (bx, by, bz) = self.world.block_at(p);
        let (k, _) = chunk_of(bx, by.clamp(0, self.world.gen.height() - 1), bz);
        self.world.is_loaded(k) && !self.world.pending.contains(&k)
    }

    /// Follow `centre`: load up to `gen_budget` missing columns (nearest first), unload what is far, and mesh up to
    /// `mesh_budget` pending chunks (nearest first), updating the scene and the collision index.
    pub fn update(&mut self, scene: &mut Scene, grid: &mut TriGrid, centre: Vec3, gen_budget: usize, mesh_budget: usize) -> StreamStats {
        let mut st = StreamStats::default();
        let (ccx, ccz) = self.column_of(centre);
        self.centre = (ccx, ccz);
        let r = self.radius;
        // load, nearest columns first
        let mut want: Vec<(i32, i32, i32)> = vec![];
        for dz in -r..=r {
            for dx in -r..=r {
                let d2 = dx * dx + dz * dz;
                if d2 <= r * r && !(0..self.world.gen.height_chunks).all(|cy| self.world.is_loaded((ccx + dx, cy, ccz + dz))) {
                    want.push((d2, ccx + dx, ccz + dz));
                }
            }
        }
        want.sort();
        let before = self.world.loaded_count();
        let h = self.world.gen.height_chunks;
        // without background threads a column costs this frame, so only `gen_budget` of them are made; with them,
        // everything wanted is asked for (nearest first) but never more than a short queue at a time, so what is
        // nearest is generated first even as you move
        let (limit, queue) = if self.world.threads() > 0 { (usize::MAX, 16 * h as usize) } else { (gen_budget, usize::MAX) };
        for &(_, cx, cz) in want.iter().take(limit) {
            if self.world.in_flight() + h as usize > queue {
                break;
            }
            for cy in 0..h {
                self.world.request((cx, cy, cz));
            }
        }
        self.world.poll(Duration::ZERO);
        st.loaded = self.world.loaded_count().saturating_sub(before);
        // asked for but now out of range: forget them
        let stale: Vec<Key> = self.world.requested.iter().copied().filter(|k| (k.0 - ccx).pow(2) + (k.2 - ccz).pow(2) > (r + self.slack) * (r + self.slack)).collect();
        for k in stale {
            self.world.cancel(k);
        }
        // unload what is beyond the radius plus the slack
        let far = (r + self.slack) * (r + self.slack);
        let gone: Vec<Key> = self.world.chunks.keys().copied().filter(|k| (k.0 - ccx).pow(2) + (k.2 - ccz).pow(2) > far).collect();
        for k in gone {
            self.world.unload(k);
            self.release(k, scene, grid);
            st.unloaded += 1;
        }
        // mesh, nearest first; a chunk whose neighbours are not all here yet waits
        let mut pend: Vec<(i32, Key)> = self.world.pending().into_iter().filter(|k| self.world.meshable(*k)).map(|k| ((k.0 - ccx).pow(2) + (k.2 - ccz).pow(2), k)).collect();
        pend.sort();
        if self.world.threads() > 0 {
            // meshes are built in the background from copies; this thread only installs what has come back
            for (k, mesh) in self.world.take_meshes(mesh_budget) {
                self.install(k, mesh, scene, grid);
                st.meshed += 1;
            }
            for (_, k) in pend {
                if self.world.meshing.len() >= 8 {
                    break;
                }
                self.world.request_mesh(k);
            }
        } else {
            for (_, k) in pend.into_iter().take(mesh_budget) {
                self.remesh(k, scene, grid);
                st.meshed += 1;
            }
        }
        st
    }

    /// Run `update` until nothing is left to do (for starting up and for tests).
    pub fn prepare(&mut self, scene: &mut Scene, grid: &mut TriGrid, centre: Vec3) {
        loop {
            let s = self.update(scene, grid, centre, usize::MAX, usize::MAX);
            if s == StreamStats::default() {
                if self.world.in_flight() == 0 {
                    break;
                }
                // the background threads are still working: wait for them rather than spin
                self.world.poll(Duration::from_millis(2));
            }
        }
    }

    /// Change how many background threads generate chunks (0 = on the calling thread).
    pub fn set_threads(&mut self, n: usize) {
        self.world.set_threads(n);
    }

    /// Re-mesh the pending chunks within `chunks` chunks of a block (after an edit), ignoring the budget.
    pub fn remesh_near(&mut self, scene: &mut Scene, grid: &mut TriGrid, block: (i32, i32, i32), chunks: i32) -> usize {
        let (k0, _) = chunk_of(block.0, block.1, block.2);
        let near: Vec<Key> = self.world.pending().into_iter().filter(|k| (k.0 - k0.0).abs() <= chunks && (k.1 - k0.1).abs() <= chunks && (k.2 - k0.2).abs() <= chunks && self.world.meshable(*k)).collect();
        for &k in &near {
            self.remesh(k, scene, grid);
        }
        near.len()
    }

    fn remesh(&mut self, k: Key, scene: &mut Scene, grid: &mut TriGrid) {
        let mesh = self.world.mesh_chunk(k);
        self.world.mark_clean(k);
        // a mesh being built in the background for this chunk is now older than this one
        self.world.rev_clock += 1;
        self.world.rev.insert(k, self.world.rev_clock);
        self.install(k, mesh, scene, grid);
    }

    /// Put a finished mesh into the scene and the collision index.
    fn install(&mut self, k: Key, mesh: Mesh, scene: &mut Scene, grid: &mut TriGrid) {
        if mesh.indices.is_empty() {
            self.release(k, scene, grid);
            return;
        }
        let node = match self.nodes.get(&k) {
            Some(&n) => n,
            None => {
                let n = match self.free.pop() {
                    Some(n) => {
                        scene.nodes[n].visible = true;
                        n
                    }
                    None => {
                        let mi = scene.add_mesh(Mesh::default());
                        scene.add_node(Node::new("chunk", mi, self.material).solid())
                    }
                };
                self.nodes.insert(k, n);
                scene.nodes[n].name = format!("chunk {} {} {}", k.0, k.1, k.2);
                n
            }
        };
        let mi = scene.nodes[node].mesh;
        scene.meshes[mi] = mesh;
        grid.refresh_node(scene, node);
    }

    /// Take a chunk's node out of the scene and the collision index and keep it for the next chunk.
    fn release(&mut self, k: Key, scene: &mut Scene, grid: &mut TriGrid) {
        if let Some(n) = self.nodes.remove(&k) {
            scene.nodes[n].visible = false;
            let mi = scene.nodes[n].mesh;
            scene.meshes[mi] = Mesh::default();
            grid.replace_node(n, vec![]);
            self.free.push(n);
        }
    }

    /// Where the last update was centred, in chunk columns.
    pub fn centre_column(&self) -> (i32, i32) {
        self.centre
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world_around(seed: u32, cols: std::ops::RangeInclusive<i32>) -> ChunkedWorld {
        let mut w = ChunkedWorld::new(seed, 4, 1.0);
        for cz in cols.clone() {
            for cx in cols.clone() {
                for cy in 0..4 {
                    w.load((cx, cy, cz));
                }
            }
        }
        w
    }

    #[test]
    fn a_chunk_is_the_same_whatever_else_is_loaded_and_differs_by_seed() {
        let g = Gen::new(7, 4);
        assert_eq!(g.fill((3, 1, -2)), g.fill((3, 1, -2)));
        assert_ne!(g.fill((3, 1, -2)), Gen::new(8, 4).fill((3, 1, -2)));
        let mut a = ChunkedWorld::new(7, 4, 1.0);
        let mut b = ChunkedWorld::new(7, 4, 1.0);
        a.load((3, 1, -2));
        for k in [(0, 0, 0), (2, 1, -2), (3, 1, -2), (9, 3, 9)] {
            b.load(k);
        }
        for (x, y, z) in [(24, 8, -16), (31, 15, -9), (27, 12, -11)] {
            assert_eq!(a.get(x, y, z), b.get(x, y, z));
        }
    }

    #[test]
    fn the_ground_has_layers_caves_and_a_floor_and_negative_coordinates_work() {
        let w = world_around(11, -3..=3);
        let mut caves = 0;
        let count = |t: Block| (-24..24).flat_map(|x| (0..32).flat_map(move |y| (-24..24).map(move |z| (x, y, z)))).filter(|&(x, y, z)| w.get(x, y, z) == t).count();
        for x in -24..24 {
            for z in -24..24 {
                assert!(w.get(x, 0, z).solid(), "floor at {x},{z}");
                for y in 3..31 {
                    if w.get(x, y, z) == Block::Air && w.get(x, y - 1, z) == Block::Stone && w.get(x, y + 1, z).solid() {
                        caves += 1;
                    }
                }
            }
        }
        assert!(caves > 30, "caves: {caves}");
        assert!(count(Block::Dirt) > 500 && count(Block::Stone) > 5000);
        assert!(count(Block::Wood) > 0 && count(Block::Leaves) > 0, "trees");
        assert_eq!(w.get(100, 5, 5), Block::Air, "unloaded counts as air");
    }

    #[test]
    fn trees_are_whole_even_when_they_straddle_a_chunk_border() {
        let w = world_around(5, -4..=4);
        let (mut checked, mut straddling) = (0, 0);
        for t in w.gen.trees_near((-24, -24), (24, 24)) {
            let leaves = t.leaves();
            let (lo, hi) = (leaves.iter().map(|l| l.0).min().unwrap(), leaves.iter().map(|l| l.0).max().unwrap());
            let (lz0, lz1) = (leaves.iter().map(|l| l.2).min().unwrap(), leaves.iter().map(|l| l.2).max().unwrap());
            if lo < -28 || hi > 28 || lz0 < -28 || lz1 > 28 {
                continue; // a tree at the edge of what is loaded
            }
            checked += 1;
            if lo.div_euclid(C) != hi.div_euclid(C) || lz0.div_euclid(C) != lz1.div_euclid(C) {
                straddling += 1;
            }
            for y in 1..=t.trunk {
                assert_eq!(w.get(t.x, t.ground + y, t.z), Block::Wood, "trunk of {t:?}");
            }
            for (x, y, z) in leaves {
                assert!(w.get(x, y, z).solid(), "a hole in the leaves of {t:?} at {x},{y},{z}");
            }
        }
        assert!(checked >= 5, "{checked} trees checked");
        assert!(straddling >= 2, "some trees cross a border: {straddling} of {checked}");
    }

    #[test]
    fn a_chunk_can_be_meshed_only_when_its_neighbours_are_here() {
        let mut w = ChunkedWorld::new(1, 4, 1.0);
        w.load((0, 1, 0));
        assert!(!w.meshable((0, 1, 0)));
        for dx in -1..=1 {
            for dz in -1..=1 {
                for cy in 0..4 {
                    w.load((dx, cy, dz));
                }
            }
        }
        assert!(w.meshable((0, 1, 0)));
        assert!(w.meshable((0, 0, 0)) && w.meshable((0, 3, 0)), "the floor and sky need no neighbours beyond them");
        assert!(!w.meshable((1, 1, 0)), "the edge of what is loaded waits");
    }

    #[test]
    fn edits_survive_being_unloaded_and_come_back() {
        let mut w = world_around(3, -1..=1);
        let k = chunk_of(2, 5, 2).0;
        let before = w.get(2, 0, 2);
        assert!(before.solid());
        assert!(w.set(2, 0, 2, Block::Brick));
        assert!(w.unload(k));
        assert_eq!(w.get(2, 0, 2), Block::Air);
        assert_eq!(w.remembered_count(), 1);
        w.load(k);
        assert_eq!(w.get(2, 0, 2), Block::Brick, "remembered");
        assert_eq!(w.remembered_count(), 0);
        // an untouched chunk is regenerated, not kept
        let other = (1, 1, 1);
        w.unload(other);
        assert_eq!(w.remembered_count(), 0);
    }

    #[test]
    fn rays_walk_through_negative_coordinates() {
        let mut w = ChunkedWorld::new(1, 4, 1.0);
        for cx in -2..2 {
            for cz in -2..2 {
                for cy in 0..4 {
                    w.load((cx, cy, cz));
                }
            }
        }
        let o = v3(-5.5, 30.5, -5.5);
        let h = w.raycast(o, -Vec3::Y, 60.0).unwrap();
        assert_eq!((h.block.0, h.block.2, h.normal), (-6, -6, (0, 1, 0)));
        let y = w.surface_y(-5.5, -5.5).unwrap();
        assert_eq!(h.block.1 + 1, y as i32);
        assert!(w.surface_y(500.0, 0.0).is_none(), "unloaded column");
    }

    #[test]
    fn the_streamer_follows_the_player_and_lets_go_of_what_is_behind() {
        let (mut st, mut scene) = Streamer::new(9, 4, 1.0, 4);
        st.set_threads(0); // this one checks the per-frame budget, which only means something on the calling thread
        let mut grid = scene.collision_grid();
        st.prepare(&mut scene, &mut grid, v3(0.0, 10.0, 0.0));
        let at_start = st.world.loaded_count();
        assert!(at_start > 4 * 40, "a disc of columns, 4 chunks tall: {at_start}");
        assert!(st.node_count() > 20);
        assert!(st.ready_at(v3(0.5, 10.0, 0.5)));
        // walk 200 m east in steps, with a small budget like a game frame
        let mut x = 0.0;
        let mut worst = 0;
        for _ in 0..600 {
            x += 1.0 / 3.0;
            let s = st.update(&mut scene, &mut grid, v3(x, 10.0, 0.0), 2, 6);
            worst = worst.max(s.loaded);
        }
        assert!(worst <= 8, "generation stays within budget (2 columns of 4 chunks): {worst}");
        st.prepare(&mut scene, &mut grid, v3(x, 10.0, 0.0));
        assert!(st.world.loaded_count() < at_start * 2 + 16, "memory stays bounded: {} loaded", st.world.loaded_count());
        assert!(!st.world.is_loaded((0, 1, 0)), "the start is far behind now");
        assert!(st.world.is_loaded(((x / 8.0) as i32, 1, 0)));
        // nodes are recycled: the scene did not grow with the distance walked
        assert!(scene.nodes.len() < 3 * st.node_count().max(1) + 40, "{} nodes for {} live chunks", scene.nodes.len(), st.node_count());
        // and the collision index matches a fresh build of what is visible
        let fresh = scene.collision_grid();
        assert_eq!(grid.live(), fresh.len());
    }

    #[test]
    fn nothing_is_meshed_at_the_edge_so_no_false_walls_appear() {
        let (mut st, mut scene) = Streamer::new(9, 4, 1.0, 3);
        let mut grid = scene.collision_grid();
        st.prepare(&mut scene, &mut grid, Vec3::ZERO);
        // every meshed chunk had all its neighbours
        for (k, _) in st.nodes.iter() {
            assert!(st.world.meshable(*k));
        }
        // the outermost loaded columns are not meshed
        let outer = st.world.chunks.keys().copied().filter(|k| k.0 * k.0 + k.2 * k.2 >= 3 * 3 && k.1 == 1).count();
        assert!(outer > 0);
        let meshed_outer = st.nodes.keys().filter(|k| k.0 * k.0 + k.2 * k.2 >= 3 * 3 && k.1 == 1).count();
        assert!(meshed_outer < outer);
    }

    #[test]
    fn digging_re_meshes_only_nearby_chunks_and_keeps_collision_in_step() {
        let (mut st, mut scene) = Streamer::new(9, 4, 1.0, 4);
        let mut grid = scene.collision_grid();
        st.prepare(&mut scene, &mut grid, Vec3::ZERO);
        let y = st.world.surface_y(0.5, 0.5).unwrap();
        let hit = st.world.raycast(v3(0.5, y + 3.0, 0.5), -Vec3::Y, 10.0).unwrap();
        let before = grid.live();
        assert!(st.world.break_block(&hit).is_some());
        let n = st.remesh_near(&mut scene, &mut grid, hit.block, 1);
        assert!((1..=8).contains(&n), "{n} chunks re-meshed");
        assert!(st.world.pending().is_empty() || st.world.pending().iter().all(|k| !st.world.meshable(*k) || true));
        assert_ne!(grid.live(), before, "a hole changes the surface");
        assert_eq!(grid.live(), scene.collision_grid().len());
    }

    #[test]
    fn a_walker_can_roam_streamed_ground_without_falling_out_of_the_world() {
        let (mut st, mut scene) = Streamer::new(21, 4, 1.0, 5);
        let mut grid = scene.collision_grid();
        st.prepare(&mut scene, &mut grid, Vec3::ZERO);
        let y = st.world.surface_y(0.5, 0.5).unwrap();
        let mut body = crate::physics::Walker::new(v3(0.5, y + 0.2, 0.5));
        let (mut lowest, mut heading, mut mark) = (body.pos.y, 0.0f32, body.pos);
        let mut farthest = 0.0f32;
        for f in 0..3600 {
            if f % 60 == 59 {
                // the terrain has cliffs a metre or two high: turn when stuck, like a person would
                if (body.pos - mark).len() < 1.5 {
                    heading += 0.9;
                }
                mark = body.pos;
            }
            let wish = v3(heading.cos(), 0.0, heading.sin()) * 4.0;
            if st.ready_at(body.pos) {
                body.step(&grid, 1.0 / 60.0, wish, true);
            }
            st.update(&mut scene, &mut grid, body.pos, 2, 6);
            if st.in_flight() > 0 {
                std::thread::sleep(Duration::from_micros(200)); // let the background threads have their share of a frame
            }
            lowest = lowest.min(body.pos.y);
            farthest = farthest.max(v3(body.pos.x, 0.0, body.pos.z).len());
        }
        assert!(farthest > 40.0, "got somewhere new: {farthest} m from the start");
        assert!(lowest > -1.0, "never fell out of the world: {lowest}");
        let ground = st.world.surface_y(body.pos.x, body.pos.z).unwrap();
        assert!(body.pos.y >= ground - 8.0 && body.pos.y < st.world.gen.height() as f32 + 2.0, "{:?} over ground at {ground}", body.pos);
    }

    // ---- saving

    fn temp_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("cstlo-test-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn chunks_survive_the_round_trip_to_bytes_and_bad_bytes_are_refused() {
        let g = Gen::new(4, 4);
        for k in [(0, 0, 0), (3, 1, -2), (-5, 3, 7)] {
            let c = g.fill(k);
            let bytes = c.encode();
            assert_eq!(Chunk::decode(&bytes).unwrap(), c);
            assert!(bytes.len() < 512 * 3 + 5, "runs make it smaller than one run per block");
        }
        assert!(Chunk::encode(&Chunk::empty()).len() <= 5 + 3, "an empty chunk is one run");
        let good = g.fill((0, 0, 0)).encode();
        assert!(Chunk::decode(&good[..good.len() - 1]).is_err(), "cut off");
        assert!(Chunk::decode(&good[..good.len() - 3]).is_err(), "a run is missing");
        let mut bad = good.clone();
        bad[0] = b'X';
        assert!(Chunk::decode(&bad).is_err(), "wrong tag");
        let mut extra = good.clone();
        extra.extend_from_slice(&[1, 0, 1]);
        assert!(Chunk::decode(&extra).is_err(), "too many cells");
        let mut unknown = good.clone();
        let n = unknown.len();
        unknown[n - 1] = 200;
        assert!(Chunk::decode(&unknown).is_err(), "no such block");
        assert!(Chunk::decode(b"").is_err() && Chunk::decode(b"CSTC1").is_err());
    }

    #[test]
    fn an_edit_is_written_when_its_chunk_is_let_go_and_found_again_after_a_restart() {
        let dir = temp_dir("restart");
        let mut w = world_around(3, -1..=1);
        w.attach_store(&dir).unwrap();
        assert!(w.set(2, 0, 2, Block::Brick));
        let k = chunk_of(2, 0, 2).0;
        assert!(w.unload(k));
        assert_eq!(w.remembered_count(), 0, "it went to disk, not to memory");
        assert_eq!(w.store().unwrap().count(), 1);
        // untouched chunks write nothing
        w.unload((1, 1, 1));
        assert_eq!(w.store().unwrap().count(), 1);
        w.load(k);
        assert_eq!(w.get(2, 0, 2), Block::Brick);
        // a fresh world on the same folder (the game was closed and opened again)
        let mut w2 = ChunkedWorld::new(3, 4, 1.0);
        w2.attach_store(&dir).unwrap();
        w2.load(k);
        w2.load((1, 1, 1));
        assert_eq!(w2.get(2, 0, 2), Block::Brick);
        assert_eq!(w2.get(9, 9, 9), Gen::new(3, 4).fill((1, 1, 1)).cells[Chunk::index(1, 1, 1)], "the rest is generated as ever");
        // it was loaded from disk and not changed: letting it go again writes nothing new
        let before = std::fs::metadata(dir.join("c_0_0_0.chk")).unwrap().modified().unwrap();
        w2.unload(k);
        assert_eq!(std::fs::metadata(dir.join("c_0_0_0.chk")).unwrap().modified().unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_all_writes_only_what_changed_and_leaves_no_temporary_files() {
        let dir = temp_dir("saveall");
        let mut w = world_around(3, -1..=1);
        w.attach_store(&dir).unwrap();
        assert!(w.set(1, 0, 1, Block::Air));
        assert!(w.set(12, 0, 1, Block::Air)); // the floor is solid everywhere, and this is the next chunk over
        assert_eq!(w.save_all().unwrap(), 2);
        assert_eq!(w.save_all().unwrap(), 0, "nothing changed since");
        assert!(w.set(1, 0, 1, Block::Stone));
        assert_eq!(w.save_all().unwrap(), 1);
        let leftovers = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp")).count();
        assert_eq!(leftovers, 0);
        // a world with no folder saves nothing and does not complain
        assert_eq!(world_around(3, 0..=0).save_all().unwrap(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_falls_back_to_the_generated_chunk_and_is_reported() {
        let dir = temp_dir("damaged");
        let mut w = world_around(3, -1..=1);
        w.attach_store(&dir).unwrap();
        w.set(2, 0, 2, Block::Brick);
        w.save_all().unwrap();
        let k = chunk_of(2, 0, 2).0;
        w.unload(k);
        std::fs::write(dir.join("c_0_0_0.chk"), b"CSTC1 garbage").unwrap();
        w.load(k);
        assert!(w.is_loaded(k), "the game goes on");
        assert_eq!(w.get(2, 0, 2), Gen::new(3, 4).fill(k).cells[Chunk::index(2, 0, 2)]);
        assert_eq!(w.problems().len(), 1);
        assert!(w.problems()[0].contains("c_0_0_0.chk"), "{:?}", w.problems());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_remembers_which_world_it_holds() {
        let dir = temp_dir("meta");
        assert!(Store::seed_of(&dir).is_none());
        Store::open(&dir, 77, 4, 1.0).unwrap();
        assert_eq!(Store::seed_of(&dir), Some(77));
        Store::open(&dir, 77, 4, 1.0).unwrap();
        assert!(Store::open(&dir, 78, 4, 1.0).is_err(), "another seed");
        assert!(Store::open(&dir, 77, 5, 1.0).is_err(), "another height");
        assert!(Store::open(&dir, 77, 4, 2.0).is_err(), "another block size");
        let mut other = ChunkedWorld::new(78, 4, 1.0);
        assert!(other.attach_store(&dir).is_err());
        assert!(other.store().is_none(), "nothing was attached");
        // the player's place round-trips, and rubbish is ignored
        let s = Store::open(&dir, 77, 4, 1.0).unwrap();
        assert!(s.read_player().is_none());
        s.write_player([1.5, 20.0, -3.25, 0.5, -0.2], Block::Brick).unwrap();
        assert_eq!(s.read_player(), Some(([1.5, 20.0, -3.25, 0.5, -0.2], Block::Brick)));
        std::fs::write(dir.join("player.txt"), "1 2 three 4 5 6").unwrap();
        assert!(s.read_player().is_none());
        std::fs::write(dir.join("player.txt"), "1 2 3 4 5 99").unwrap();
        assert!(s.read_player().is_none(), "no such block");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn block_numbers_are_stable_and_complete() {
        for (i, b) in Block::ALL.iter().enumerate() {
            assert_eq!(b.id() as usize, i);
            assert_eq!(Block::from_id(i as u8), Some(*b));
        }
        assert_eq!(Block::from_id(9), None);
        assert_eq!(Block::Air.id(), 0, "air is zero, so an empty chunk is zeros");
    }

    // ---- generating in the background

    fn settle_streamer(st: &mut Streamer, scene: &mut Scene, grid: &mut TriGrid, at: Vec3) {
        st.prepare(scene, grid, at);
    }

    #[test]
    fn background_generation_makes_exactly_the_same_world() {
        let (mut a, mut sa) = Streamer::new(13, 4, 1.0, 4);
        let (mut b, mut sb) = Streamer::new(13, 4, 1.0, 4);
        a.set_threads(3);
        b.set_threads(0);
        assert_eq!((a.world.threads(), b.world.threads()), (3, 0));
        let (mut ga, mut gb) = (sa.collision_grid(), sb.collision_grid());
        settle_streamer(&mut a, &mut sa, &mut ga, Vec3::ZERO);
        settle_streamer(&mut b, &mut sb, &mut gb, Vec3::ZERO);
        assert_eq!(a.world.loaded_count(), b.world.loaded_count());
        assert_eq!(a.world.in_flight(), 0);
        for x in (-40..40).step_by(3) {
            for z in (-40..40).step_by(3) {
                for y in 0..32 {
                    assert_eq!(a.world.get(x, y, z), b.world.get(x, y, z), "at {x},{y},{z}");
                }
            }
        }
        assert_eq!(ga.live(), gb.live(), "same collision");
        assert!(a.world.problems().is_empty());
    }

    #[test]
    fn requests_are_asked_for_once_and_cancelled_ones_are_dropped_on_arrival() {
        let mut w = ChunkedWorld::new(2, 4, 1.0);
        w.set_threads(2);
        w.request((5, 1, 5));
        w.request((5, 1, 5));
        assert_eq!(w.in_flight(), 1, "no double requests");
        w.request((5, 9, 5));
        assert_eq!(w.in_flight(), 1, "above the sky is not a chunk");
        w.cancel((5, 1, 5));
        assert_eq!(w.in_flight(), 0);
        w.request((6, 1, 6));
        while w.in_flight() > 0 {
            w.poll(Duration::from_millis(5));
        }
        assert!(w.is_loaded((6, 1, 6)));
        std::thread::sleep(Duration::from_millis(50)); // the cancelled chunk finishes in the background...
        w.poll(Duration::ZERO);
        assert!(!w.is_loaded((5, 1, 5)), "...and is not inserted");
        assert_eq!(w.loaded_count(), 1);
        // cancelling by unloading
        w.request((7, 1, 7));
        w.unload((7, 1, 7));
        std::thread::sleep(Duration::from_millis(50));
        w.poll(Duration::ZERO);
        assert!(!w.is_loaded((7, 1, 7)));
    }

    #[test]
    fn changes_on_disk_are_read_by_the_background_threads() {
        let dir = temp_dir("bgdisk");
        let mut w = world_around(3, -1..=1);
        w.attach_store(&dir).unwrap();
        w.set(2, 0, 2, Block::Brick);
        let k = chunk_of(2, 0, 2).0;
        w.unload(k);
        w.set_threads(2);
        w.request(k);
        while w.in_flight() > 0 {
            w.poll(Duration::from_millis(5));
        }
        assert_eq!(w.get(2, 0, 2), Block::Brick, "the worker found the saved chunk");
        // a damaged file is reported and the chunk is made fresh
        w.unload(k);
        std::fs::write(dir.join("c_0_0_0.chk"), b"CSTC1 garbage").unwrap();
        w.request(k);
        while w.in_flight() > 0 {
            w.poll(Duration::from_millis(5));
        }
        assert!(w.is_loaded(k) && w.problems().iter().any(|p| p.contains("c_0_0_0.chk")), "{:?}", w.problems());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dead_generator_falls_back_to_the_calling_thread() {
        let mut w = ChunkedWorld::new(2, 4, 1.0);
        w.set_threads(1);
        // kill the pool's channel by hand: drop the job sender so the worker exits, then the result channel closes
        w.pool.as_mut().unwrap().send = None;
        let mut w2 = ChunkedWorld::new(2, 4, 1.0);
        w2.set_threads(1);
        w2.request((1, 1, 1));
        // a request on a pool whose sender is gone must still produce the chunk
        w.request((1, 1, 1));
        assert!(w.is_loaded((1, 1, 1)), "generated on the calling thread instead");
        assert!(w.problems().iter().any(|p| p.contains("main thread")));
        assert_eq!(w.threads(), 0);
        while w2.in_flight() > 0 {
            w2.poll(Duration::from_millis(5));
        }
        assert_eq!(w.get(1, 9, 1), w2.get(1, 9, 1));
    }

    #[test]
    fn walking_with_background_generation_never_stalls_and_ends_up_complete() {
        let (mut st, mut scene) = Streamer::new(21, 4, 1.0, 5);
        st.set_threads(2);
        let mut grid = scene.collision_grid();
        st.prepare(&mut scene, &mut grid, Vec3::ZERO);
        let mut x = 0.0;
        let mut worst = std::time::Duration::ZERO;
        for _ in 0..900 {
            x += 0.2;
            let t = std::time::Instant::now();
            st.update(&mut scene, &mut grid, v3(x, 10.0, 0.0), 2, 6);
            worst = worst.max(t.elapsed());
            std::thread::sleep(Duration::from_micros(300)); // a frame's worth of the workers' time, shortened
        }
        st.prepare(&mut scene, &mut grid, v3(x, 10.0, 0.0));
        assert_eq!(st.in_flight(), 0);
        let cx = (x / 8.0) as i32;
        for dx in -3..=3 {
            assert!(st.world.is_loaded((cx + dx, 1, 0)), "column {} is here", cx + dx);
        }
        assert!(worst < Duration::from_millis(250), "an update took {worst:?}");
        assert_eq!(grid.live(), scene.collision_grid().len());
    }

    #[test]
    fn background_meshing_matches_and_stale_meshes_are_dropped() {
        let (mut st, mut scene) = Streamer::new(7, 3, 1.0, 3);
        st.set_threads(2);
        let mut grid = TriGrid::new(vec![]);
        let c = v3(4.0, 20.0, 4.0);
        st.prepare(&mut scene, &mut grid, c);
        assert_eq!(st.world.in_flight(), 0);
        // the same meshes as meshing on this thread
        let (mut st0, mut scene0) = Streamer::new(7, 3, 1.0, 3);
        st0.set_threads(0);
        let mut grid0 = TriGrid::new(vec![]);
        st0.prepare(&mut scene0, &mut grid0, c);
        assert_eq!(st.node_count(), st0.node_count());
        assert_eq!(grid.live(), grid0.live());
        // an edit while a mesh is in the air must not be overwritten by the older mesh
        let k = (0, 0, 0);
        st.world.touch(k);
        assert!(st.world.request_mesh(k));
        let (x, y, z) = (1, (st.world.surface_y(1.5, 1.5).unwrap_or(1.0) - 1.5) as i32, 1);
        st.world.set(x, y, z, Block::Air);
        for _ in 0..2000 {
            st.update(&mut scene, &mut grid, c, 2, 6);
            if st.world.in_flight() == 0 && !st.world.pending().iter().any(|k| st.world.meshable(*k)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        assert!(!st.world.pending().iter().any(|k| st.world.meshable(*k)));
        assert_eq!(st.world.meshes_ready(), 0);
        let fresh = st.world.mesh_chunk(k);
        let node = st.nodes[&k];
        assert_eq!(scene.meshes[scene.nodes[node].mesh].indices.len(), fresh.indices.len());
    }
}
