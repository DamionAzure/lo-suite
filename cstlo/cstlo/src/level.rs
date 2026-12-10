//! A `Level` is declared by chaining function calls:
//!
//! ```ignore
//! Level::new("Hall", 30, 14)
//!     .room(Room::new("Entrance", 1, 1, 6, 5).walls(Material::Brick))
//!     .door(7, 3)
//!     .spawn(3.5, 3.5, Facing::East)
//! ```
//!
//! Coordinates are tile coordinates: (0, 0) is the top-left tile, x grows east, y grows south.
//! A level starts as solid rock; `room` carves open space and paints the walls around it.
//!
//! Rooms needn't be boxes (`Room::circle`, `Room::polygon`, `Room::union`, `.cut(..)`; see
//! [`Shape`]), floors can have height (`Room::floor_height`, `Level::raise`, [`Stairs`]), and
//! `Level::ceiling_height` makes the whole level taller. Heights are in wall units: 1.0 is one
//! standard wall, the player's eye is at 0.5, and the player can step up [`STEP_HEIGHT`] without
//! jumping.

use crate::color::Rgb;
use crate::faction::Faction;
use crate::material::Material;
use crate::rules::EventHook;
use crate::math::Vec2;
use crate::shape::Shape;
use crate::sprite::{Sprite, SpriteKind};

/// The tallest step anyone walks up without jumping, in wall units.
pub const STEP_HEIGHT: f64 = 0.3;
/// How high the player's jump lifts their feet by default, in wall units.
pub const JUMP_HEIGHT: f64 = 0.45;
/// Headroom needed above a floor for the player to stand there.
pub const HEADROOM: f64 = 0.7;

/// Built-in enemy archetypes. Each has distinct movement, durability, and attack behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnemyKind { Skeleton, Guard, Wraith, Spider }

impl EnemyKind {
    pub fn sprite(self) -> SpriteKind { match self { Self::Skeleton => SpriteKind::Skeleton, Self::Guard => SpriteKind::Guard, Self::Wraith => SpriteKind::Wraith, Self::Spider => SpriteKind::Spider } }
}

/// A unit placed in a level: a creature of some `kind` on some side (`faction`).
/// Enemies and bosses hunt the player; allies fight alongside the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    pub kind: EnemyKind,
    pub pos: Vec2,
    pub faction: Faction,
}
use std::collections::VecDeque;

/// Which key opens a locked door.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyColor { Gold, Silver }

impl KeyColor {
    pub fn name(self) -> &'static str { match self { Self::Gold => "gold", Self::Silver => "silver" } }
    pub fn sprite(self) -> SpriteKind { match self { Self::Gold => SpriteKind::GoldKey, Self::Silver => SpriteKind::SilverKey } }
}

/// A sliding door declared with [`Level::sliding_door`] or [`Level::locked_door`].
#[derive(Clone, Copy, Debug)]
pub struct Door {
    pub x: i32,
    pub y: i32,
    pub lock: Option<KeyColor>,
    /// Palette id of the panel's material.
    pub material: u16,
}

/// Returned by [`Level::wall_at`] for anything outside the map (treated as solid).
pub const OOB_WALL: u16 = u16::MAX;

/// One map cell. The `u16`s index into [`Level::palette`]; `wall == 0` means "open".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub wall: u16,
    pub floor: u16,
    pub ceil: u16,
    /// How high the floor surface is, in wall units (0.0 = ground level).
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    East,
    South,
    West,
    North,
}

impl Facing {
    pub fn radians(self) -> f64 {
        use std::f64::consts::PI;
        match self {
            Facing::East => 0.0,
            Facing::South => PI / 2.0,
            Facing::West => PI,
            Facing::North => PI * 1.5,
        }
    }
}

/// An open area. A [`Room::new`] room is a rectangle: `x, y` is the top-left *interior* tile and
/// `w, h` the interior size. Other constructors make other footprints (see [`Shape`]). The ring of
/// tiles around the interior becomes the room's walls.
#[derive(Clone, Debug)]
pub struct Room {
    name: String,
    shape: Shape,
    walls: Option<Material>,
    floor: Option<Material>,
    ceiling: Option<Material>,
    height: f64,
}

impl Room {
    /// A rectangular room.
    pub fn new(name: impl Into<String>, x: i32, y: i32, w: i32, h: i32) -> Self {
        Room::shape(name, Shape::Rect { x, y, w, h })
    }

    /// A room with any footprint.
    pub fn shape(name: impl Into<String>, shape: Shape) -> Self {
        Room { name: name.into(), shape, walls: None, floor: None, ceiling: None, height: 0.0 }
    }

    /// A round room: centre `(cx, cy)` and `radius`, in tile units (the middle of tile 5, 5 is `5.5, 5.5`).
    pub fn circle(name: impl Into<String>, cx: f64, cy: f64, radius: f64) -> Self {
        Room::ellipse(name, cx, cy, radius, radius)
    }

    /// An oval room.
    pub fn ellipse(name: impl Into<String>, cx: f64, cy: f64, rx: f64, ry: f64) -> Self {
        Room::shape(name, Shape::Ellipse { cx, cy, rx, ry })
    }

    /// A room shaped like a polygon with these corner points (tile units, in order).
    pub fn polygon(name: impl Into<String>, points: &[(f64, f64)]) -> Self {
        Room::shape(name, Shape::Polygon(points.to_vec()))
    }

    /// A room made of several boxes `(x, y, w, h)` joined together: an L, a T, a cross.
    pub fn union(name: impl Into<String>, boxes: &[(i32, i32, i32, i32)]) -> Self {
        let parts = boxes.iter().map(|&(x, y, w, h)| Shape::Rect { x, y, w, h }).collect();
        Room::shape(name, Shape::Union(parts))
    }

    /// Cut a box out of the room (a pillar, a pit, a notch). Can be called repeatedly.
    pub fn cut(mut self, x: i32, y: i32, w: i32, h: i32) -> Self {
        let rest = std::mem::replace(&mut self.shape, Shape::Union(Vec::new()));
        self.shape = Shape::Without(Box::new(rest), Box::new(Shape::Rect { x, y, w, h }));
        self
    }

    pub fn walls(mut self, m: Material) -> Self {
        self.walls = Some(m);
        self
    }

    pub fn floor(mut self, m: Material) -> Self {
        self.floor = Some(m);
        self
    }

    pub fn ceiling(mut self, m: Material) -> Self {
        self.ceiling = Some(m);
        self
    }

    /// Raise (or, with a negative number, sink) the whole floor, in wall units. A room at 0.25 is
    /// one low step above the ground; connect heights with [`Stairs`] (or just jump).
    pub fn floor_height(mut self, h: f64) -> Self {
        self.height = h;
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn footprint(&self) -> &Shape {
        &self.shape
    }

    /// Is the tile (tx, ty) inside the room's interior?
    pub fn contains(&self, tx: i32, ty: i32) -> bool {
        self.shape.contains(tx, ty)
    }
}

/// A flight of steps. Declare it after the rooms it joins:
///
/// ```ignore
/// .room(Room::new("Cellar", 1, 1, 8, 6))
/// .room(Room::new("Gallery", 14, 1, 8, 6).floor_height(1.0))
/// .stairs(Stairs::new(9, 3, Facing::East, 5).step_height(0.2))   // 5 steps of 0.2 = up to 1.0
/// ```
///
/// Step `i` (counting from 1) is `i × step_height` above where the stairs start, so the top step
/// matches a room raised by `steps × step_height`. Keep `step_height` at or under
/// [`STEP_HEIGHT`] if the player should be able to just walk up.
#[derive(Clone, Copy, Debug)]
pub struct Stairs {
    x: i32,
    y: i32,
    facing: Facing,
    steps: i32,
    width: i32,
    step_height: f64,
    from: Option<f64>,
    material: Option<Material>,
}

impl Stairs {
    /// `steps` steps climbing from tile `(x, y)` in the direction `facing`. The first step is on
    /// `(x, y)` itself.
    pub fn new(x: i32, y: i32, facing: Facing, steps: i32) -> Self {
        Stairs { x, y, facing, steps, width: 1, step_height: 0.125, from: None, material: None }
    }

    /// How many tiles wide the flight is (default 1), measured to the right of the climbing direction.
    pub fn width(mut self, tiles: i32) -> Self {
        self.width = tiles;
        self
    }

    /// Height of each step (default 0.125).
    pub fn step_height(mut self, h: f64) -> Self {
        self.step_height = h;
        self
    }

    /// Height the stairs start from. By default: the floor height of the tile just before the first step.
    pub fn from(mut self, h: f64) -> Self {
        self.from = Some(h);
        self
    }

    /// Paint the steps' floor (and so their risers) with this material.
    pub fn material(mut self, m: Material) -> Self {
        self.material = Some(m);
        self
    }

    /// How far up the whole flight climbs.
    pub fn rise(&self) -> f64 {
        self.steps as f64 * self.step_height
    }
}

#[derive(Clone, Debug)]
pub struct Level {
    name: String,
    width: usize,
    height: usize,
    tiles: Vec<Tile>,
    palette: Vec<Material>,
    rooms: Vec<Room>,
    sprites: Vec<Sprite>,
    units: Vec<Unit>,
    spawners: Vec<(i32, i32)>,
    hook: Option<EventHook>,
    ceiling_z: f64,
    doors: Vec<Door>,
    door_ix: Vec<u16>,
    exit: Option<(i32, i32)>,
    spawn: Vec2,
    spawn_facing: Facing,
    base_wall: u16,
    base_floor: u16,
    base_ceil: u16,
    problems: Vec<String>,
}

impl Level {
    /// A `width × height` level of solid stone. Carve it up with `.room(..)`.
    pub fn new(name: impl Into<String>, width: usize, height: usize) -> Self {
        let mut level = Level {
            name: name.into(),
            width,
            height,
            tiles: Vec::new(),
            // Palette slot 0 is a placeholder: wall id 0 means "no wall", and the renderer
            // uses slot 0's (black) texture for anything outside the map.
            palette: vec![Material::Flat(Rgb::BLACK)],
            rooms: Vec::new(),
            sprites: Vec::new(),
            units: Vec::new(),
            spawners: Vec::new(),
            hook: None,
            ceiling_z: 1.0,
            doors: Vec::new(),
            door_ix: vec![0; width * height],
            exit: None,
            spawn: Vec2::new(1.5, 1.5),
            spawn_facing: Facing::East,
            base_wall: 0,
            base_floor: 0,
            base_ceil: 0,
            problems: Vec::new(),
        };
        level.base_wall = level.intern(Material::Stone);
        level.base_floor = level.intern(Material::Flat(Rgb(70, 70, 74)));
        level.base_ceil = level.intern(Material::Flat(Rgb(34, 34, 40)));
        let tile = Tile { wall: level.base_wall, floor: level.base_floor, ceil: level.base_ceil, height: 0.0 };
        level.tiles = vec![tile; width * height];
        level
    }

    // ------------------------------------------------------------------ declaring things

    /// Change the default wall material (call this first; it re-paints every still-unclaimed wall).
    pub fn fill(mut self, m: Material) -> Self {
        let old = self.base_wall;
        let new = self.intern(m);
        for t in &mut self.tiles {
            if t.wall == old {
                t.wall = new;
            }
        }
        self.base_wall = new;
        self
    }

    /// Default floor for rooms (and doors) that don't set their own.
    pub fn default_floor(mut self, m: Material) -> Self {
        self.base_floor = self.intern(m);
        self
    }

    /// Default ceiling for rooms (and doors) that don't set their own.
    pub fn default_ceiling(mut self, m: Material) -> Self {
        self.base_ceil = self.intern(m);
        self
    }

    /// Carve a room. Its surrounding wall ring takes `room.walls(..)`, but only on tiles nobody
    /// has claimed yet — so when two rooms share a wall, the first one declared decides its look.
    pub fn room(mut self, room: Room) -> Self {
        let cells = room.shape.tiles();
        if cells.is_empty() {
            self.problems.push(format!("room '{}' has no size", room.name));
            return self;
        }
        let floor = match room.floor {
            Some(m) => self.intern(m),
            None => self.base_floor,
        };
        let ceil = match room.ceiling {
            Some(m) => self.intern(m),
            None => self.base_ceil,
        };
        let wall = room.walls.map(|m| self.intern(m));

        for &(tx, ty) in &cells {
            match self.index(tx, ty) {
                Some(i) => self.tiles[i] = Tile { wall: 0, floor, ceil, height: room.height as f32 },
                None => {
                    self.problems.push(format!("room '{}' sticks out of the map at ({tx}, {ty})", room.name));
                    break;
                }
            }
        }
        if let Some(wall) = wall {
            let (x0, y0, x1, y1) = room.shape.bounds();
            for ty in y0 - 1..=y1 {
                for tx in x0 - 1..=x1 {
                    if room.contains(tx, ty) {
                        continue;
                    }
                    // Only tiles that touch the room (sides or corners) become its walls.
                    let touches = (-1..=1).any(|dy| (-1..=1).any(|dx| room.contains(tx + dx, ty + dy)));
                    if !touches {
                        continue;
                    }
                    if let Some(i) = self.index(tx, ty) {
                        if self.tiles[i].wall == self.base_wall {
                            self.tiles[i].wall = wall;
                        }
                    }
                }
            }
        }
        self.rooms.push(room);
        self
    }

    /// Make the whole level taller (default 1.0 = one standard wall). Needed for tall stairwells:
    /// the ceiling must clear the highest floor by [`HEADROOM`].
    pub fn ceiling_height(mut self, h: f64) -> Self {
        self.ceiling_z = h.max(0.8);
        self
    }

    /// Set the floor height of every open tile in a rectangle (a platform, a sunken pit).
    pub fn raise(mut self, x: i32, y: i32, w: i32, h: i32, height: f64) -> Self {
        for ty in y..y + h {
            for tx in x..x + w {
                match self.index(tx, ty) {
                    Some(i) if self.tiles[i].wall == 0 => self.tiles[i].height = height as f32,
                    Some(_) => {}
                    None => self.problems.push(format!("raised floor at ({tx}, {ty}) is outside the map")),
                }
            }
        }
        self
    }

    /// Build a flight of steps (see [`Stairs`]). Declare it after the rooms it runs through.
    pub fn stairs(mut self, st: Stairs) -> Self {
        if st.steps < 1 || st.width < 1 {
            self.problems.push(format!("stairs at ({}, {}) need at least one step and one tile of width", st.x, st.y));
            return self;
        }
        let (fx, fy) = match st.facing {
            Facing::East => (1, 0),
            Facing::South => (0, 1),
            Facing::West => (-1, 0),
            Facing::North => (0, -1),
        };
        let (px, py) = (-fy, fx); // to the right of the climbing direction
        let base = st.from.unwrap_or_else(|| {
            // Start from whatever floor is just behind the first step.
            let (bx, by) = (st.x - fx, st.y - fy);
            if self.index(bx, by).is_some() && !self.is_solid(bx, by) { self.floor_height(bx, by) } else { 0.0 }
        });
        let floor_id = st.material.map(|m| self.intern(m));
        for i in 0..st.steps {
            for j in 0..st.width {
                let (tx, ty) = (st.x + fx * i + px * j, st.y + fy * i + py * j);
                let Some(k) = self.index(tx, ty) else {
                    self.problems.push(format!("stairs at ({}, {}) run off the map at ({tx}, {ty})", st.x, st.y));
                    continue;
                };
                if self.tiles[k].wall != 0 {
                    self.problems.push(format!(
                        "stairs at ({}, {}) run into a wall at ({tx}, {ty}) (declare the rooms before the stairs)",
                        st.x, st.y
                    ));
                    continue;
                }
                self.tiles[k].height = (base + (i + 1) as f64 * st.step_height) as f32;
                if let Some(id) = floor_id {
                    self.tiles[k].floor = id;
                }
            }
        }
        self
    }

    /// Run `hook` for every game [`Event`](crate::rules::Event) while this level is loaded
    /// (ambushes, scripted doors, objectives…). The hook gets a [`Ctx`](crate::ctx::Ctx).
    pub fn on_event(mut self, hook: EventHook) -> Self {
        self.hook = Some(hook);
        self
    }

    /// Open a doorway through a wall tile.
    pub fn door(mut self, x: i32, y: i32) -> Self {
        self.carve_door(x, y, None);
        self
    }

    /// Like [`door`](Self::door), and paints the two wall tiles flanking the opening with `frame`.
    pub fn door_framed(mut self, x: i32, y: i32, frame: Material) -> Self {
        self.carve_door(x, y, Some(frame));
        self
    }

    /// A closed door that slides open when you press the use key (`F` / Enter) and shuts again
    /// a few seconds later. Enemies open it too. Put it in a wall gap, like [`door`](Self::door).
    pub fn sliding_door(mut self, x: i32, y: i32) -> Self {
        self.add_door(x, y, None);
        self
    }

    /// A sliding door that only opens once the player carries the matching key
    /// (place the key with `.sprite(SpriteKind::GoldKey, ..)` or `SpriteKind::SilverKey`).
    pub fn locked_door(mut self, x: i32, y: i32, key: KeyColor) -> Self {
        self.add_door(x, y, Some(key));
        self
    }

    /// Mark the level exit: touching it moves on to the next level (or wins the game).
    /// Without an exit, collecting all the treasure finishes the level.
    pub fn exit(mut self, tx: i32, ty: i32) -> Self {
        self.exit = Some((tx, ty));
        self.sprite(SpriteKind::Exit, tx, ty)
    }

    /// Place a single solid block (a pillar, a column, a crate-sized lump of wall).
    pub fn block(mut self, x: i32, y: i32, m: Material) -> Self {
        let id = self.intern(m);
        match self.index(x, y) {
            Some(i) => self.tiles[i].wall = id,
            None => self.problems.push(format!("block at ({x}, {y}) is outside the map")),
        }
        self
    }

    /// Where the player starts, in world units (3.5, 3.5 is the centre of tile 3, 3).
    pub fn spawn(mut self, x: f64, y: f64, facing: Facing) -> Self {
        self.spawn = Vec2::new(x, y);
        self.spawn_facing = facing;
        self
    }

    /// Put a sprite in the centre of tile (tx, ty).
    pub fn sprite(self, kind: SpriteKind, tx: i32, ty: i32) -> Self {
        self.sprite_at(kind, tx as f64 + 0.5, ty as f64 + 0.5)
    }

    /// Add an enemy at the centre of a tile. Enemies use built-in AI and combat stats.
    pub fn enemy(self, kind: EnemyKind, tx: i32, ty: i32) -> Self {
        self.unit(Faction::Enemy, kind, tx, ty)
    }

    /// Add a boss: like an enemy of that `kind` but much tougher and bigger, and it throws fireballs.
    pub fn boss(self, kind: EnemyKind, tx: i32, ty: i32) -> Self {
        self.unit(Faction::Boss, kind, tx, ty)
    }

    /// A tile where wave enemies appear (see `World::waves`).
    pub fn spawner(mut self, tx: i32, ty: i32) -> Self {
        self.spawners.push((tx, ty));
        self
    }

    pub fn spawners(&self) -> &[(i32, i32)] {
        &self.spawners
    }

    /// Add an ally: it follows you, fights enemies and bosses it sees, and shoots bolts at them.
    pub fn ally(self, kind: EnemyKind, tx: i32, ty: i32) -> Self {
        self.unit(Faction::Ally, kind, tx, ty)
    }

    /// Add a unit of any faction at the centre of a tile.
    pub fn unit(mut self, faction: Faction, kind: EnemyKind, tx: i32, ty: i32) -> Self {
        self.units.push(Unit { kind, pos: Vec2::new(tx as f64 + 0.5, ty as f64 + 0.5), faction });
        self
    }

    /// Put a sprite at an exact world position.
    pub fn sprite_at(mut self, kind: SpriteKind, x: f64, y: f64) -> Self {
        self.sprites.push(Sprite::new(kind, Vec2::new(x, y)));
        self
    }

    // ------------------------------------------------------------------ reading the level

    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }
    pub fn palette(&self) -> &[Material] {
        &self.palette
    }
    pub fn rooms(&self) -> &[Room] {
        &self.rooms
    }
    pub fn sprites(&self) -> &[Sprite] {
        &self.sprites
    }
    /// Every enemy, boss and ally placed in the level.
    pub fn units(&self) -> &[Unit] { &self.units }
    pub fn hook(&self) -> Option<EventHook> { self.hook }
    /// Height of the ceiling above the ground, in wall units.
    pub fn ceiling_z(&self) -> f64 { self.ceiling_z }

    /// Floor height of a tile (0.0 outside the map).
    pub fn floor_height(&self, x: i32, y: i32) -> f64 {
        self.tile(x, y).map_or(0.0, |t| t.height as f64)
    }

    /// Floor height under a world position.
    pub fn floor_at(&self, p: Vec2) -> f64 {
        self.floor_height(p.x.floor() as i32, p.y.floor() as i32)
    }
    pub fn doors(&self) -> &[Door] { &self.doors }
    pub fn exit_tile(&self) -> Option<(i32, i32)> { self.exit }

    /// Index into [`doors`](Self::doors) of the door standing on this tile, if any.
    pub fn door_index(&self, x: i32, y: i32) -> Option<usize> {
        match self.index(x, y) {
            Some(i) if self.door_ix[i] != 0 => Some(self.door_ix[i] as usize - 1),
            _ => None,
        }
    }

    /// True if the door's panel runs east-west (the corridor through it runs north-south).
    pub fn door_along_x(&self, d: usize) -> bool {
        let Door { x, y, .. } = self.doors[d];
        let stacked = self.is_solid(x, y - 1) && self.is_solid(x, y + 1);
        let side_by_side = self.is_solid(x - 1, y) && self.is_solid(x + 1, y);
        side_by_side || !stacked
    }

    /// Can an enemy ever walk through this tile? (Walls and locked doors: no.)
    pub fn blocks_enemy(&self, x: i32, y: i32) -> bool {
        self.is_solid(x, y) || self.door_index(x, y).map_or(false, |d| self.doors[d].lock.is_some())
    }

    /// Can a unit step from tile `from` to the neighbouring tile `to`? Walls and locked doors
    /// block it, and so does a step up taller than [`STEP_HEIGHT`] (stepping down is always fine).
    pub fn can_step(&self, from: (i32, i32), to: (i32, i32)) -> bool {
        !self.blocks_enemy(to.0, to.1) && self.floor_height(to.0, to.1) - self.floor_height(from.0, from.1) <= STEP_HEIGHT + 1e-9
    }
    pub fn spawn_pos(&self) -> Vec2 {
        self.spawn
    }
    pub fn spawn_facing(&self) -> Facing {
        self.spawn_facing
    }

    pub fn treasure_count(&self) -> usize {
        self.sprites.iter().filter(|s| s.kind.collectible()).count()
    }

    pub fn tile(&self, x: i32, y: i32) -> Option<&Tile> {
        self.index(x, y).map(|i| &self.tiles[i])
    }

    /// Wall id at a tile: 0 = open, [`OOB_WALL`] = outside the map, anything else = solid.
    pub fn wall_at(&self, x: i32, y: i32) -> u16 {
        match self.index(x, y) {
            Some(i) => self.tiles[i].wall,
            None => OOB_WALL,
        }
    }

    pub fn is_solid(&self, x: i32, y: i32) -> bool {
        self.wall_at(x, y) != 0
    }

    /// Which room (if any) contains this world position.
    pub fn room_at(&self, p: Vec2) -> Option<&Room> {
        let (tx, ty) = (p.x.floor() as i32, p.y.floor() as i32);
        self.rooms.iter().find(|r| r.contains(tx, ty))
    }

    /// Check the level for mistakes: things sticking out of the map, a spawn inside a wall,
    /// rooms you can't walk to (forgot a door?), sprites buried in walls.
    pub fn validate(&self) -> Result<(), String> {
        let mut errs = self.problems.clone();
        let (sx, sy) = (self.spawn.x.floor() as i32, self.spawn.y.floor() as i32);
        if self.is_solid(sx, sy) {
            errs.push(format!("spawn ({:.1}, {:.1}) is inside a wall or outside the map", self.spawn.x, self.spawn.y));
        } else {
            let reach = self.flood_fill(sx, sy);
            for room in &self.rooms {
                let reachable = room.shape.tiles().iter().any(|&(x, y)| self.index(x, y).map_or(false, |i| reach[i]));
                if !reachable {
                    errs.push(format!(
                        "room '{}' can't be reached from the spawn point (missing a door, or stairs? a ledge taller than a step plus a jump counts as a wall)",
                        room.name
                    ));
                }
            }
        }
        for u in &self.units {
            if self.is_solid(u.pos.x.floor() as i32, u.pos.y.floor() as i32) {
                errs.push(format!("a {:?} {:?} unit at ({:.1}, {:.1}) is inside a wall", u.faction, u.kind, u.pos.x, u.pos.y));
            }
        }
        for &(x, y) in &self.spawners {
            if self.is_solid(x, y) {
                errs.push(format!("a wave spawner at ({x}, {y}) is inside a wall"));
            }
        }
        if let Some((x, y, h)) = self.tallest_floor() {
            if h + HEADROOM > self.ceiling_z + 1e-9 {
                errs.push(format!(
                    "the floor at ({x}, {y}) is {h:.2} high but the ceiling is only {:.2}; raise it with `Level::ceiling_height({:.1})`",
                    self.ceiling_z,
                    (h + 1.0).ceil()
                ));
            }
        }
        for d in &self.doors {
            if let Some(k) = d.lock {
                if !self.sprites.iter().any(|s| s.kind.key() == Some(k)) {
                    errs.push(format!("the {} door at ({}, {}) has no {} key in the level", k.name(), d.x, d.y, k.name()));
                }
            }
        }
        for s in &self.sprites {
            let (tx, ty) = (s.pos.x.floor() as i32, s.pos.y.floor() as i32);
            if self.is_solid(tx, ty) {
                errs.push(format!("a {:?} at ({:.1}, {:.1}) is inside a wall", s.kind, s.pos.x, s.pos.y));
            }
        }
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs.join("; "))
        }
    }

    // ------------------------------------------------------------------ internals

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            None
        } else {
            Some(y as usize * self.width + x as usize)
        }
    }

    /// Find `m` in the palette, adding it if it's new. Returns its index (the "material id").
    fn intern(&mut self, m: Material) -> u16 {
        if let Some(i) = self.palette.iter().position(|&p| p == m) {
            return i as u16;
        }
        self.palette.push(m);
        (self.palette.len() - 1) as u16
    }

    fn add_door(&mut self, x: i32, y: i32, lock: Option<KeyColor>) {
        self.carve_door(x, y, None);
        let Some(i) = self.index(x, y) else { return };
        let material = self.intern(match lock {
            None => Material::Metal,
            Some(KeyColor::Gold) => Material::Flat(Rgb(190, 150, 40)),
            Some(KeyColor::Silver) => Material::Flat(Rgb(170, 176, 192)),
        });
        self.doors.push(Door { x, y, lock, material });
        self.door_ix[i] = self.doors.len() as u16;
    }

    fn carve_door(&mut self, x: i32, y: i32, frame: Option<Material>) {
        let Some(i) = self.index(x, y) else {
            self.problems.push(format!("door at ({x}, {y}) is outside the map"));
            return;
        };
        // The doorway borrows its floor and ceiling from the first open neighbour.
        let (mut floor, mut ceil, mut height) = (self.base_floor, self.base_ceil, 0.0);
        for (dx, dy) in [(-1, 0), (0, -1), (1, 0), (0, 1)] {
            if let Some(j) = self.index(x + dx, y + dy) {
                if self.tiles[j].wall == 0 {
                    floor = self.tiles[j].floor;
                    ceil = self.tiles[j].ceil;
                    height = self.tiles[j].height;
                    break;
                }
            }
        }
        self.tiles[i] = Tile { wall: 0, floor, ceil, height };

        if let Some(m) = frame {
            let id = self.intern(m);
            let side_by_side = self.is_solid(x - 1, y) && self.is_solid(x + 1, y);
            let stacked = self.is_solid(x, y - 1) && self.is_solid(x, y + 1);
            let flank = if side_by_side {
                [(x - 1, y), (x + 1, y)]
            } else if stacked {
                [(x, y - 1), (x, y + 1)]
            } else {
                return;
            };
            for (fx, fy) in flank {
                if let Some(j) = self.index(fx, fy) {
                    self.tiles[j].wall = id;
                }
            }
        }
    }

    /// The highest open floor in the level: `(x, y, height)`.
    fn tallest_floor(&self) -> Option<(i32, i32, f64)> {
        let mut best: Option<(i32, i32, f64)> = None;
        for (i, t) in self.tiles.iter().enumerate() {
            if t.wall == 0 && best.map_or(true, |b| t.height as f64 > b.2) {
                best = Some(((i % self.width) as i32, (i / self.width) as i32, t.height as f64));
            }
        }
        best
    }

    /// Breadth-first search over open tiles; `result[i]` is true if tile `i` is reachable.
    /// Going up is allowed by a step plus a jump (the player can do both); going down always is.
    fn flood_fill(&self, sx: i32, sy: i32) -> Vec<bool> {
        let mut seen = vec![false; self.tiles.len()];
        let mut queue = VecDeque::new();
        if let Some(i) = self.index(sx, sy) {
            seen[i] = true;
            queue.push_back((sx, sy));
        }
        while let Some((x, y)) = queue.pop_front() {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if let Some(j) = self.index(nx, ny) {
                    let climb = self.tiles[j].height as f64 - self.floor_height(x, y);
                    if !seen[j] && self.tiles[j].wall == 0 && climb <= STEP_HEIGHT + JUMP_HEIGHT + 1e-9 {
                        seen[j] = true;
                        queue.push_back((nx, ny));
                    }
                }
            }
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room_tiles_open(l: &Level, name: &str) -> usize {
        let room = l.rooms().iter().find(|r| r.name() == name).unwrap();
        room.footprint().tiles().iter().filter(|&&(x, y)| !l.is_solid(x, y)).count()
    }

    #[test]
    fn a_round_room_is_open_inside_and_walled_in() {
        let l = Level::new("t", 16, 16)
            .room(Room::circle("Rotunda", 8.0, 8.0, 5.0).walls(Material::Brick))
            .spawn(8.5, 8.5, Facing::East);
        l.validate().unwrap();
        assert!(!l.is_solid(8, 8) && !l.is_solid(4, 8));
        assert!(l.is_solid(2, 2), "the corner of the bounding box stays rock");
        // Every open tile is fenced in: none of its neighbours (even diagonal) is outside the map's rock or room.
        let brick = l.wall_at(2, 8);
        assert!(brick != 0 && l.palette()[brick as usize] == Material::Brick, "ring tile should be brick");
        assert_eq!(l.room_at(Vec2::new(8.5, 8.5)).map(Room::name), Some("Rotunda"));
        assert_eq!(l.room_at(Vec2::new(2.5, 2.5)).map(Room::name), None);
    }

    #[test]
    fn an_l_shaped_room_and_a_cut_pillar() {
        let l = Level::new("t", 20, 20)
            .room(Room::union("L", &[(1, 1, 10, 3), (1, 4, 3, 8)]).walls(Material::Stone))
            .room(Room::new("Hall", 12, 1, 6, 6).cut(14, 3, 2, 2).walls(Material::Stone))
            .door(11, 2)
            .spawn(2.5, 2.5, Facing::East);
        l.validate().unwrap();
        assert!(!l.is_solid(9, 2) && !l.is_solid(2, 10));
        assert!(l.is_solid(8, 8), "the notch of the L is rock");
        assert!(l.is_solid(14, 3) && l.is_solid(15, 4), "the cut-out is solid");
        assert!(!l.is_solid(13, 3));
        assert_eq!(room_tiles_open(&l, "Hall"), 6 * 6 - 4);
    }

    #[test]
    fn a_polygon_room_and_empty_rooms_are_reported() {
        let l = Level::new("t", 14, 14)
            .room(Room::polygon("Wedge", &[(1.0, 1.0), (12.0, 1.0), (1.0, 12.0)]).walls(Material::Stone))
            .spawn(2.5, 2.5, Facing::East);
        l.validate().unwrap();
        assert!(!l.is_solid(3, 3) && l.is_solid(10, 10));

        let bad = Level::new("t", 8, 8)
            .room(Room::circle("Dot", 4.0, 4.0, 0.0))
            .room(Room::polygon("Line", &[(1.0, 1.0), (5.0, 5.0)]))
            .spawn(1.5, 1.5, Facing::East);
        let err = bad.validate().unwrap_err();
        assert!(err.contains("'Dot' has no size") && err.contains("'Line' has no size"), "{err}");
    }

    #[test]
    fn a_non_box_room_must_still_be_reachable() {
        let l = Level::new("t", 20, 12)
            .room(Room::new("A", 1, 1, 4, 4).walls(Material::Stone))
            .room(Room::circle("B", 12.0, 6.0, 4.0).walls(Material::Stone))
            .spawn(2.5, 2.5, Facing::East);
        assert!(l.validate().unwrap_err().contains("room 'B' can't be reached"));
    }

    #[test]
    fn stairs_climb_one_step_at_a_time_from_the_floor_behind_them() {
        let l = Level::new("t", 20, 8)
            .room(Room::new("Hall", 1, 1, 16, 5).walls(Material::Stone))
            .raise(12, 1, 5, 5, 0.5)
            .ceiling_height(1.5)
            .stairs(Stairs::new(8, 3, Facing::East, 4).step_height(0.125))
            .spawn(2.5, 3.5, Facing::East);
        l.validate().unwrap();
        let hs: Vec<f64> = (8..12).map(|x| l.floor_height(x, 3)).collect();
        assert_eq!(hs, vec![0.125, 0.25, 0.375, 0.5]);
        assert_eq!(l.floor_height(7, 3), 0.0);
        assert_eq!(l.floor_height(12, 3), 0.5, "the raised end matches the top step");
        assert!(l.can_step((7, 3), (8, 3)) && l.can_step((9, 3), (8, 3)));
        // Beside the flight there is a real ledge: 0.5 is more than a step.
        assert!(!l.can_step((11, 2), (12, 2)));
    }

    #[test]
    fn stairs_can_be_wide_start_from_a_given_height_and_are_checked() {
        let l = Level::new("t", 14, 10)
            .room(Room::new("Hall", 1, 1, 12, 8).walls(Material::Stone))
            .ceiling_height(3.0)
            .stairs(Stairs::new(4, 2, Facing::South, 3).width(3).from(1.0).step_height(0.2).material(Material::Wood))
            .spawn(2.5, 2.5, Facing::East);
        l.validate().unwrap();
        // Facing south, "width" extends to the right hand, which is west: columns 4, 3, 2.
        for y in 2..5 {
            for x in 2..5 {
                assert!((l.floor_height(x, y) - (1.0 + 0.2 * (y - 1) as f64)).abs() < 1e-6, "({x}, {y})");
            }
        }
        // Stairs through rock, off the map, or with no steps are reported.
        let bad = Level::new("t", 8, 8)
            .room(Room::new("A", 1, 1, 3, 3).walls(Material::Stone))
            .stairs(Stairs::new(2, 2, Facing::East, 4))
            .stairs(Stairs::new(0, 0, Facing::North, 2))
            .stairs(Stairs::new(2, 2, Facing::East, 0))
            .spawn(1.5, 1.5, Facing::East);
        let err = bad.validate().unwrap_err();
        assert!(err.contains("run into a wall") && err.contains("run off the map") && err.contains("at least one step"), "{err}");
    }

    #[test]
    fn a_ceiling_too_low_for_the_floor_and_a_ledge_too_high_to_reach_are_reported() {
        let low = Level::new("t", 12, 8)
            .room(Room::new("A", 1, 1, 8, 5).walls(Material::Stone))
            .raise(5, 1, 4, 5, 0.6)
            .spawn(2.5, 2.5, Facing::East);
        assert!(low.validate().unwrap_err().contains("ceiling is only 1.00"), "{:?}", low.validate());

        let tall = Level::new("t", 14, 8)
            .room(Room::new("A", 1, 1, 5, 5).walls(Material::Stone))
            .room(Room::new("Ledge", 7, 1, 5, 5).floor_height(1.2).walls(Material::Stone))
            .ceiling_height(2.0)
            .door(6, 3)
            .spawn(2.5, 2.5, Facing::East);
        assert!(tall.validate().unwrap_err().contains("room 'Ledge' can't be reached"), "{:?}", tall.validate());
    }

    #[test]
    fn doorways_borrow_the_floor_height_of_the_room_they_open_into() {
        let l = Level::new("t", 14, 8)
            .room(Room::new("A", 1, 1, 5, 5).walls(Material::Stone))
            .room(Room::new("B", 7, 1, 5, 5).floor_height(0.25).walls(Material::Stone))
            .door(6, 3)
            .spawn(2.5, 2.5, Facing::East);
        l.validate().unwrap();
        assert_eq!(l.floor_height(6, 3), 0.0, "the doorway takes the first open neighbour's height");
    }

    #[test]
    fn factions_of_placed_units() {
        let l = Level::new("t", 12, 8)
            .room(Room::new("A", 1, 1, 10, 6))
            .enemy(EnemyKind::Skeleton, 3, 3)
            .boss(EnemyKind::Guard, 5, 3)
            .ally(EnemyKind::Wraith, 7, 3)
            .spawn(1.5, 1.5, Facing::East);
        l.validate().unwrap();
        let f: Vec<Faction> = l.units().iter().map(|u| u.faction).collect();
        assert_eq!(f, vec![Faction::Enemy, Faction::Boss, Faction::Ally]);
    }
}
