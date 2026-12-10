//! A small entity-component-system that lives *beside* `Scene`, not instead of it.
//!
//! The scene stays what it is: meshes, materials and nodes that the renderer draws. The ECS holds the *game*
//! side (what moves, what expires, what belongs to which world instance) and points at scene nodes through the
//! `SceneNode` component. Each frame you run a `Schedule` of systems over the `World`, then call `sync_scene` to
//! copy positions into the nodes they drive. Nothing in the renderer or physics knows the ECS exists.
//!
//! * `Entity` is an index plus a generation, so a handle to a despawned entity never reaches whoever reuses the slot.
//! * Each component type has its own sparse set: dense arrays to loop over, O(1) add, get and remove.
//! * `each`, `each2` and `iter` loop over components; `despawn_later` queues removals while looping and
//!   `flush` (run by the `Schedule` after every system) applies them.
//! * Resources are single global values (a clock, the current overworld instance).
//! * Events (`send`, `events`, `drain_events`) pass messages between systems without them knowing each other.
//! * `SpatialHash` answers "what is within 10 m of here" from a few cells, and only re-files what moved.
//! * A `Schedule` orders systems with `before`/`after` and skips them with `run_if`.
use crate::math::*;
use crate::scene::Scene;
use std::any::{Any, TypeId};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Entity {
    pub index: u32,
    pub generation: u32,
}

const NONE: u32 = u32::MAX;

trait AnyStore: Any {
    fn remove_index(&mut self, index: u32);
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Sparse set: `sparse[entity index]` points into `dense_index` and `data`, which are packed side by side.
struct Store<T> {
    sparse: Vec<u32>,
    dense_index: Vec<u32>,
    data: Vec<T>,
}

impl<T> Store<T> {
    fn new() -> Store<T> {
        Store { sparse: vec![], dense_index: vec![], data: vec![] }
    }
    fn slot(&self, index: u32) -> Option<usize> {
        match self.sparse.get(index as usize) {
            Some(&s) if s != NONE => Some(s as usize),
            _ => None,
        }
    }
    fn insert(&mut self, index: u32, v: T) {
        if let Some(s) = self.slot(index) {
            self.data[s] = v;
            return;
        }
        if self.sparse.len() <= index as usize {
            self.sparse.resize(index as usize + 1, NONE);
        }
        self.sparse[index as usize] = self.data.len() as u32;
        self.dense_index.push(index);
        self.data.push(v);
    }
    fn remove(&mut self, index: u32) -> Option<T> {
        let s = self.slot(index)?;
        self.sparse[index as usize] = NONE;
        let v = self.data.swap_remove(s);
        self.dense_index.swap_remove(s);
        if s < self.data.len() {
            self.sparse[self.dense_index[s] as usize] = s as u32;
        }
        Some(v)
    }
}

impl<T: 'static> AnyStore for Store<T> {
    fn remove_index(&mut self, index: u32) {
        self.remove(index);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Default)]
pub struct World {
    generations: Vec<u32>,
    alive: Vec<bool>,
    free: Vec<u32>,
    stores: HashMap<TypeId, Box<dyn AnyStore>>,
    resources: HashMap<TypeId, Box<dyn Any>>,
    events: HashMap<TypeId, Box<dyn Any>>,
    doomed: Vec<Entity>,
}

/// `world.build().with(A).with(B).id()`: make an entity with its components in one go.
pub struct EntityBuilder<'w> {
    world: &'w mut World,
    entity: Entity,
}

impl<'w> EntityBuilder<'w> {
    pub fn with<T: 'static>(self, c: T) -> Self {
        self.world.insert(self.entity, c);
        self
    }
    pub fn id(self) -> Entity {
        self.entity
    }
}

impl World {
    pub fn new() -> World {
        World::default()
    }

    pub fn spawn(&mut self) -> Entity {
        if let Some(index) = self.free.pop() {
            self.alive[index as usize] = true;
            Entity { index, generation: self.generations[index as usize] }
        } else {
            self.generations.push(0);
            self.alive.push(true);
            Entity { index: self.generations.len() as u32 - 1, generation: 0 }
        }
    }

    pub fn build(&mut self) -> EntityBuilder<'_> {
        let entity = self.spawn();
        EntityBuilder { world: self, entity }
    }

    pub fn is_alive(&self, e: Entity) -> bool {
        self.alive.get(e.index as usize).copied().unwrap_or(false) && self.generations[e.index as usize] == e.generation
    }

    /// Remove an entity and all its components. Returns false if it was already gone.
    pub fn despawn(&mut self, e: Entity) -> bool {
        if !self.is_alive(e) {
            return false;
        }
        for s in self.stores.values_mut() {
            s.remove_index(e.index);
        }
        self.alive[e.index as usize] = false;
        self.generations[e.index as usize] = self.generations[e.index as usize].wrapping_add(1);
        self.free.push(e.index);
        true
    }

    /// Queue a despawn for the next `flush` (safe to call while looping over components).
    pub fn despawn_later(&mut self, e: Entity) {
        self.doomed.push(e);
    }

    /// Apply queued despawns.
    pub fn flush(&mut self) {
        for e in std::mem::take(&mut self.doomed) {
            self.despawn(e);
        }
    }

    pub fn len(&self) -> usize {
        self.alive.iter().filter(|a| **a).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn store<T: 'static>(&self) -> Option<&Store<T>> {
        self.stores.get(&TypeId::of::<T>()).and_then(|s| s.as_any().downcast_ref())
    }

    fn store_mut<T: 'static>(&mut self) -> &mut Store<T> {
        self.stores.entry(TypeId::of::<T>()).or_insert_with(|| Box::new(Store::<T>::new())).as_any_mut().downcast_mut().unwrap()
    }

    /// Add (or replace) a component. Returns false if the entity is gone.
    pub fn insert<T: 'static>(&mut self, e: Entity, c: T) -> bool {
        if !self.is_alive(e) {
            return false;
        }
        self.store_mut::<T>().insert(e.index, c);
        true
    }

    pub fn remove<T: 'static>(&mut self, e: Entity) -> Option<T> {
        if !self.is_alive(e) {
            return None;
        }
        self.store_mut::<T>().remove(e.index)
    }

    pub fn get<T: 'static>(&self, e: Entity) -> Option<&T> {
        if !self.is_alive(e) {
            return None;
        }
        let s = self.store::<T>()?;
        s.slot(e.index).map(|i| &s.data[i])
    }

    pub fn get_mut<T: 'static>(&mut self, e: Entity) -> Option<&mut T> {
        if !self.is_alive(e) {
            return None;
        }
        let s = self.store_mut::<T>();
        s.slot(e.index).map(move |i| &mut s.data[i])
    }

    pub fn has<T: 'static>(&self, e: Entity) -> bool {
        self.get::<T>(e).is_some()
    }

    fn entity_at(&self, index: u32) -> Entity {
        Entity { index, generation: self.generations[index as usize] }
    }

    /// Every entity that has a `T`, with the component.
    pub fn iter<T: 'static>(&self) -> impl Iterator<Item = (Entity, &T)> + '_ {
        self.store::<T>().into_iter().flat_map(move |s| s.dense_index.iter().zip(s.data.iter()).map(move |(&i, c)| (self.entity_at(i), c)))
    }

    /// Run `f` on every `T`.
    pub fn each<T: 'static>(&mut self, mut f: impl FnMut(Entity, &mut T)) {
        let Some(mut b) = self.stores.remove(&TypeId::of::<T>()) else { return };
        let s: &mut Store<T> = b.as_any_mut().downcast_mut().unwrap();
        for k in 0..s.data.len() {
            f(self.entity_at(s.dense_index[k]), &mut s.data[k]);
        }
        self.stores.insert(TypeId::of::<T>(), b);
    }

    /// Run `f` on every entity that has both an `A` (changeable) and a `B` (read only).
    pub fn each2<A: 'static, B: 'static>(&mut self, mut f: impl FnMut(Entity, &mut A, &B)) {
        assert_ne!(TypeId::of::<A>(), TypeId::of::<B>(), "each2 needs two different component types");
        let Some(mut b) = self.stores.remove(&TypeId::of::<A>()) else { return };
        let sa: &mut Store<A> = b.as_any_mut().downcast_mut().unwrap();
        if let Some(sb) = self.store::<B>() {
            for k in 0..sa.data.len() {
                let idx = sa.dense_index[k];
                if let Some(j) = sb.slot(idx) {
                    f(Entity { index: idx, generation: self.generations[idx as usize] }, &mut sa.data[k], &sb.data[j]);
                }
            }
        }
        self.stores.insert(TypeId::of::<A>(), b);
    }

    /// Queue an event for whoever reads it later (a system further down the schedule, or next frame).
    pub fn send<E: 'static>(&mut self, e: E) {
        self.events.entry(TypeId::of::<E>()).or_insert_with(|| Box::new(Vec::<E>::new())).downcast_mut::<Vec<E>>().unwrap().push(e);
    }

    /// The queued events of a type, oldest first, without removing them.
    pub fn events<E: 'static>(&self) -> &[E] {
        self.events.get(&TypeId::of::<E>()).and_then(|v| v.downcast_ref::<Vec<E>>()).map_or(&[], |v| v.as_slice())
    }

    /// Take all queued events of a type. Whoever handles an event drains it, so it is handled once.
    pub fn drain_events<E: 'static>(&mut self) -> Vec<E> {
        self.events.get_mut(&TypeId::of::<E>()).and_then(|v| v.downcast_mut::<Vec<E>>()).map(std::mem::take).unwrap_or_default()
    }

    pub fn remove_resource<T: 'static>(&mut self) -> Option<T> {
        self.resources.remove(&TypeId::of::<T>()).and_then(|r| r.downcast().ok()).map(|b| *b)
    }

    pub fn insert_resource<T: 'static>(&mut self, r: T) {
        self.resources.insert(TypeId::of::<T>(), Box::new(r));
    }

    pub fn resource<T: 'static>(&self) -> Option<&T> {
        self.resources.get(&TypeId::of::<T>()).and_then(|r| r.downcast_ref())
    }

    pub fn resource_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.resources.get_mut(&TypeId::of::<T>()).and_then(|r| r.downcast_mut())
    }
}

struct System {
    name: String,
    run: Box<dyn FnMut(&mut World, f32)>,
    condition: Option<Box<dyn Fn(&World) -> bool>>,
}

/// Systems run once per `run`, each with the world and the frame time, and the world is flushed (queued
/// despawns applied) after each one. By default they run in the order they were added; `before` and `after`
/// add constraints (the order is then sorted out once, ties keeping insertion order) and `run_if` skips a
/// system while its condition is false. A constraint that cannot be met (a cycle, a name nobody added) panics
/// on the first `run`; `order()` reports it as an error instead.
#[derive(Default)]
pub struct Schedule {
    systems: Vec<System>,
    /// (first, second): `first` must run before `second`.
    edges: Vec<(String, String)>,
    sorted: Option<Vec<usize>>,
}

impl Schedule {
    pub fn new() -> Schedule {
        Schedule::default()
    }
    pub fn add(&mut self, name: &str, f: impl FnMut(&mut World, f32) + 'static) -> &mut Self {
        self.systems.push(System { name: name.into(), run: Box::new(f), condition: None });
        self.sorted = None;
        self
    }
    /// `first` runs before `second`.
    pub fn order(&mut self, first: &str, second: &str) -> &mut Self {
        self.edges.push((first.into(), second.into()));
        self.sorted = None;
        self
    }
    pub fn before(&mut self, name: &str, other: &str) -> &mut Self {
        self.order(name, other)
    }
    pub fn after(&mut self, name: &str, other: &str) -> &mut Self {
        self.order(other, name)
    }
    /// Only run the named system while `cond` is true.
    pub fn run_if(&mut self, name: &str, cond: impl Fn(&World) -> bool + 'static) -> &mut Self {
        if let Some(s) = self.systems.iter_mut().find(|s| s.name == name) {
            s.condition = Some(Box::new(cond));
        }
        self
    }

    fn sort(&self) -> Result<Vec<usize>, String> {
        let n = self.systems.len();
        let index = |name: &str| self.systems.iter().position(|s| s.name == name).ok_or_else(|| format!("no system called \"{name}\""));
        let mut indegree = vec![0usize; n];
        let mut next: Vec<Vec<usize>> = vec![vec![]; n];
        for (a, b) in &self.edges {
            let (a, b) = (index(a)?, index(b)?);
            next[a].push(b);
            indegree[b] += 1;
        }
        let mut done = vec![];
        let mut ready: Vec<usize> = (0..n).filter(|&i| indegree[i] == 0).collect();
        while !ready.is_empty() {
            // lowest insertion index first, so unconstrained systems keep the order they were added in
            let k = (0..ready.len()).min_by_key(|&k| ready[k]).unwrap();
            let i = ready.swap_remove(k);
            done.push(i);
            for &j in &next[i] {
                indegree[j] -= 1;
                if indegree[j] == 0 {
                    ready.push(j);
                }
            }
        }
        if done.len() < n {
            let stuck: Vec<&str> = (0..n).filter(|i| !done.contains(i)).map(|i| self.systems[i].name.as_str()).collect();
            return Err(format!("systems depend on each other in a circle: {}", stuck.join(", ")));
        }
        Ok(done)
    }

    /// The names in the order they will run, or why no order exists.
    pub fn order_of_run(&self) -> Result<Vec<String>, String> {
        Ok(self.sort()?.into_iter().map(|i| self.systems[i].name.clone()).collect())
    }

    pub fn run(&mut self, world: &mut World, dt: f32) {
        if self.sorted.is_none() {
            self.sorted = Some(self.sort().unwrap_or_else(|e| panic!("{e}")));
        }
        for i in self.sorted.clone().unwrap_or_default() {
            let s = &mut self.systems[i];
            if s.condition.as_ref().map_or(true, |c| c(world)) {
                (s.run)(world, dt);
                world.flush();
            }
        }
    }

    /// The names in the order they were added.
    pub fn names(&self) -> Vec<&str> {
        self.systems.iter().map(|s| s.name.as_str()).collect()
    }
}

// ---- asking "what is near here?" without looking at everything

/// A hash grid of entities by `Position`, so "everything within 10 m of this point" looks at a few cells instead of
/// every entity. `update` re-files only entities that crossed into another cell (and drops despawned ones), so
/// a world where most things stand still costs one cheap check each per frame and no hash work.
#[derive(Debug, Default)]
pub struct SpatialHash {
    cell: f32,
    cells: HashMap<[i32; 3], Vec<Entity>>,
    at: HashMap<Entity, [i32; 3]>,
    /// How many entities were re-filed by the last `update` (for tuning and tests).
    pub moved: usize,
}

impl SpatialHash {
    pub fn new(cell: f32) -> SpatialHash {
        SpatialHash { cell: cell.max(0.1), ..Default::default() }
    }

    fn key(&self, p: Vec3) -> [i32; 3] {
        [(p.x / self.cell).floor() as i32, (p.y / self.cell).floor() as i32, (p.z / self.cell).floor() as i32]
    }

    fn unfile(&mut self, e: Entity, k: [i32; 3]) {
        if let Some(v) = self.cells.get_mut(&k) {
            v.retain(|&x| x != e);
            if v.is_empty() {
                self.cells.remove(&k);
            }
        }
    }

    /// Bring the grid up to date with the entities' positions.
    pub fn update(&mut self, w: &World) {
        self.moved = 0;
        for (e, p) in w.iter::<Position>() {
            let k = self.key(p.0);
            match self.at.get(&e).copied() {
                Some(old) if old == k => {}
                Some(old) => {
                    self.unfile(e, old);
                    self.cells.entry(k).or_default().push(e);
                    self.at.insert(e, k);
                    self.moved += 1;
                }
                None => {
                    self.cells.entry(k).or_default().push(e);
                    self.at.insert(e, k);
                    self.moved += 1;
                }
            }
        }
        let gone: Vec<Entity> = self.at.keys().copied().filter(|&e| !w.is_alive(e) || !w.has::<Position>(e)).collect();
        for e in gone {
            if let Some(k) = self.at.remove(&e) {
                self.unfile(e, k);
                self.moved += 1;
            }
        }
    }

    /// Entities whose position is within `radius` of `centre`, nearest first.
    pub fn near(&self, w: &World, centre: Vec3, radius: f32) -> Vec<Entity> {
        let r = v3(radius, radius, radius);
        let (a, b) = (self.key(centre - r), self.key(centre + r));
        let mut out: Vec<(f32, Entity)> = vec![];
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    for &e in self.cells.get(&[x, y, z]).into_iter().flatten() {
                        if let Some(p) = w.get::<Position>(e) {
                            let d2 = (p.0 - centre).len2();
                            if d2 <= radius * radius {
                                out.push((d2, e));
                            }
                        }
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        out.into_iter().map(|(_, e)| e).collect()
    }

    /// Run `f` on component `T` of every entity within `radius` of `centre`, nearest first. This is the shape of
    /// "something happened here": an explosion hurting what is near it, a footstep waking what can hear it.
    pub fn each_near<T: 'static>(&self, w: &mut World, centre: Vec3, radius: f32, mut f: impl FnMut(Entity, &mut T)) {
        for e in self.near(w, centre, radius) {
            if let Some(c) = w.get_mut::<T>(e) {
                f(e, c);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.at.len()
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }
}

/// A system that keeps the `SpatialHash` resource current. Insert `SpatialHash::new(8.0)` as a resource and add
/// this after anything that moves entities.
pub fn spatial_system(w: &mut World, _dt: f32) {
    if let Some(mut h) = w.remove_resource::<SpatialHash>() {
        h.update(w);
        w.insert_resource(h);
    }
}

// ---- a few components and systems most games want ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position(pub Vec3);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Velocity(pub Vec3);
/// Turn about Y at this many radians per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spin(pub f32);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Yaw(pub f32);
/// Despawn after this many seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lifetime(pub f32);
/// The scene node this entity drives (`sync_scene` copies `Position` and `Yaw` into it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneNode(pub usize);
#[derive(Clone, Debug, PartialEq)]
pub struct Name(pub String);
/// Which overworld instance (see `procgen::Overworld`) the entity lives in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InInstance(pub usize);

pub fn movement_system(w: &mut World, dt: f32) {
    w.each2::<Position, Velocity>(|_, p, v| p.0 += v.0 * dt);
    w.each2::<Yaw, Spin>(|_, y, s| y.0 += s.0 * dt);
}

pub fn lifetime_system(w: &mut World, dt: f32) {
    let mut dead = vec![];
    w.each::<Lifetime>(|e, l| {
        l.0 -= dt;
        if l.0 <= 0.0 {
            dead.push(e);
        }
    });
    for e in dead {
        w.despawn_later(e);
    }
}

/// Copy each entity's `Position` (and `Yaw`, if it has one) into its scene node. Call after the schedule runs.
pub fn sync_scene(w: &mut World, scene: &mut Scene) {
    let mut moves = vec![];
    for (e, n) in w.iter::<SceneNode>() {
        if let Some(p) = w.get::<Position>(e) {
            moves.push((n.0, p.0, w.get::<Yaw>(e).map(|y| y.0)));
        }
    }
    for (node, pos, yaw) in moves {
        if let Some(n) = scene.nodes.get_mut(node) {
            n.pos = pos;
            if let Some(y) = yaw {
                n.rot = Quat::axis_angle(Vec3::Y, y);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_handles_never_reach_a_reused_slot() {
        let mut w = World::new();
        let a = w.build().with(Position(Vec3::ZERO)).with(Name("a".into())).id();
        assert!(w.has::<Position>(a) && w.get::<Name>(a).unwrap().0 == "a");
        assert!(w.despawn(a) && !w.despawn(a) && !w.is_alive(a));
        let b = w.spawn();
        assert_eq!(a.index, b.index, "the slot is reused");
        assert_ne!(a.generation, b.generation);
        assert!(w.get::<Position>(a).is_none() && w.get::<Position>(b).is_none(), "components died with the entity");
        assert!(!w.insert(a, Position(Vec3::ZERO)), "cannot insert through a stale handle");
    }

    #[test]
    fn swap_remove_keeps_the_other_components_attached_to_the_right_entities() {
        let mut w = World::new();
        let es: Vec<Entity> = (0..6).map(|i| w.build().with(Yaw(i as f32)).id()).collect();
        w.despawn(es[1]);
        w.remove::<Yaw>(es[4]);
        for (k, e) in es.iter().enumerate() {
            match k {
                1 | 4 => assert!(w.get::<Yaw>(*e).is_none()),
                _ => assert_eq!(w.get::<Yaw>(*e).unwrap().0, k as f32),
            }
        }
        assert_eq!(w.iter::<Yaw>().count(), 4);
    }

    #[test]
    fn systems_run_in_order_and_queued_despawns_wait_for_the_flush() {
        let mut w = World::new();
        let mover = w.build().with(Position(Vec3::ZERO)).with(Velocity(v3(2.0, 0.0, 0.0))).id();
        let still = w.build().with(Position(v3(5.0, 0.0, 0.0))).id();
        let spark = w.build().with(Lifetime(0.25)).id();
        let mut s = Schedule::new();
        s.add("move", movement_system).add("expire", lifetime_system);
        assert_eq!(s.names(), ["move", "expire"]);
        s.run(&mut w, 0.2);
        assert!((w.get::<Position>(mover).unwrap().0.x - 0.4).abs() < 1e-6);
        assert_eq!(w.get::<Position>(still).unwrap().0.x, 5.0, "no Velocity, no movement");
        assert!(w.is_alive(spark));
        s.run(&mut w, 0.2);
        assert!(!w.is_alive(spark) && w.is_alive(mover));
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn near_finds_exactly_the_entities_in_range_and_only_refiles_movers() {
        let mut w = World::new();
        let mut h = SpatialHash::new(8.0);
        let mut ids = vec![];
        for i in 0..200 {
            let p = v3((i % 20) as f32 * 3.0, 0.0, (i / 20) as f32 * 3.0);
            ids.push(w.build().with(Position(p)).id());
        }
        h.update(&w);
        assert_eq!(h.len(), 200);
        assert_eq!(h.moved, 200, "everything was new");
        let c = v3(10.0, 0.0, 10.0);
        let got = h.near(&w, c, 10.0);
        let mut want: Vec<Entity> = w.iter::<Position>().filter(|(_, p)| (p.0 - c).len() <= 10.0).map(|(e, _)| e).collect();
        want.sort_by_key(|e| e.index);
        let mut sorted = got.clone();
        sorted.sort_by_key(|e| e.index);
        assert_eq!(sorted, want);
        let d: Vec<f32> = got.iter().map(|&e| (w.get::<Position>(e).unwrap().0 - c).len()).collect();
        assert!(d.windows(2).all(|p| p[0] <= p[1]), "nearest first");
        // nobody moved: nothing is re-filed
        h.update(&w);
        assert_eq!(h.moved, 0);
        // one entity steps within its cell (no work), then across (one re-file)
        w.get_mut::<Position>(ids[0]).unwrap().0 = v3(1.0, 0.0, 1.0);
        h.update(&w);
        assert_eq!(h.moved, 0);
        w.get_mut::<Position>(ids[0]).unwrap().0 = v3(100.0, 0.0, 100.0);
        h.update(&w);
        assert_eq!(h.moved, 1);
        assert!(h.near(&w, v3(100.0, 0.0, 100.0), 1.0).contains(&ids[0]));
        assert!(!h.near(&w, c, 10.0).contains(&ids[0]));
        // despawned entities disappear
        w.despawn(ids[1]);
        h.update(&w);
        assert_eq!(h.len(), 199);
    }

    #[test]
    fn each_near_touches_only_what_is_in_range() {
        let mut w = World::new();
        w.insert_resource(SpatialHash::new(4.0));
        let near = w.build().with(Position(v3(2.0, 0.0, 0.0))).with(Lifetime(10.0)).id();
        let far = w.build().with(Position(v3(50.0, 0.0, 0.0))).with(Lifetime(10.0)).id();
        let mut s = Schedule::new();
        s.add("index", spatial_system);
        s.run(&mut w, 0.0);
        let h = w.remove_resource::<SpatialHash>().unwrap();
        h.each_near::<Lifetime>(&mut w, Vec3::ZERO, 5.0, |_, l| l.0 -= 4.0);
        assert_eq!(w.get::<Lifetime>(near), Some(&Lifetime(6.0)));
        assert_eq!(w.get::<Lifetime>(far), Some(&Lifetime(10.0)));
    }

    #[test]
    fn events_are_read_in_order_and_drained_once() {
        let mut w = World::new();
        assert!(w.events::<u8>().is_empty() && w.drain_events::<u8>().is_empty());
        w.send(1u8);
        w.send(2u8);
        w.send("hi");
        assert_eq!(w.events::<u8>(), [1, 2]);
        assert_eq!(w.drain_events::<u8>(), vec![1, 2]);
        assert!(w.events::<u8>().is_empty());
        assert_eq!(w.events::<&str>(), ["hi"], "other types are untouched");
        w.insert_resource(5i64);
        assert_eq!(w.remove_resource::<i64>(), Some(5));
        assert!(w.resource::<i64>().is_none());
    }

    #[test]
    fn a_system_can_hand_work_to_a_later_one_by_event() {
        let mut w = World::new();
        w.insert_resource(Vec::<u32>::new());
        let mut s = Schedule::new();
        // added in the "wrong" order on purpose: the constraint puts `shout` first
        s.add("hear", |w, _| {
            let heard = w.drain_events::<u32>();
            w.resource_mut::<Vec<u32>>().unwrap().extend(heard);
        })
        .add("shout", |w, _| w.send(7u32))
        .after("hear", "shout");
        assert_eq!(s.order_of_run().unwrap(), ["shout", "hear"]);
        s.run(&mut w, 0.1);
        assert_eq!(w.resource::<Vec<u32>>().unwrap(), &vec![7]);
    }

    #[test]
    fn unconstrained_systems_keep_their_order_and_constraints_pull_only_what_they_must() {
        let mut s = Schedule::new();
        for n in ["a", "b", "c", "d"] {
            s.add(n, |_, _| {});
        }
        assert_eq!(s.order_of_run().unwrap(), ["a", "b", "c", "d"]);
        s.before("d", "b");
        assert_eq!(s.order_of_run().unwrap(), ["a", "c", "d", "b"]);
    }

    #[test]
    fn circles_and_unknown_names_are_errors() {
        let mut s = Schedule::new();
        s.add("a", |_, _| {}).add("b", |_, _| {}).order("a", "b").order("b", "a");
        assert!(s.order_of_run().unwrap_err().contains("circle"));
        let mut t = Schedule::new();
        t.add("a", |_, _| {}).order("a", "ghost");
        assert!(t.order_of_run().unwrap_err().contains("ghost"));
    }

    #[test]
    fn run_if_skips_a_system_while_its_condition_is_false() {
        let mut w = World::new();
        w.insert_resource(0u32);
        w.insert_resource(false);
        let mut s = Schedule::new();
        s.add("count", |w, _| *w.resource_mut::<u32>().unwrap() += 1).run_if("count", |w| *w.resource::<bool>().unwrap());
        s.run(&mut w, 0.1);
        assert_eq!(w.resource::<u32>(), Some(&0));
        *w.resource_mut::<bool>().unwrap() = true;
        s.run(&mut w, 0.1);
        s.run(&mut w, 0.1);
        assert_eq!(w.resource::<u32>(), Some(&2));
    }

    #[test]
    fn resources_and_scene_sync() {
        let mut w = World::new();
        w.insert_resource(41u32);
        *w.resource_mut::<u32>().unwrap() += 1;
        assert_eq!(w.resource::<u32>(), Some(&42));
        assert!(w.resource::<f32>().is_none());

        let mut scene = Scene::default();
        let m = scene.add_mesh(crate::Mesh::cube(1.0));
        let mat = scene.add_material(crate::Material::default());
        let node = scene.add_node(crate::Node::new("box", m, mat));
        let e = w.build().with(SceneNode(node)).with(Position(v3(1.0, 2.0, 3.0))).with(Yaw(0.5)).id();
        sync_scene(&mut w, &mut scene);
        assert_eq!(scene.nodes[node].pos, v3(1.0, 2.0, 3.0));
        assert!(w.is_alive(e));
    }
}
