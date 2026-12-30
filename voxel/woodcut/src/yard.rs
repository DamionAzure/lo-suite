//! One-tree voxel test: chop, fall (worked out ahead), rope, cart, sawmill. A voxel is 25 cm.
use std::collections::BTreeMap;

pub use voxel_engine::world::Cell;
pub const BARK: u8 = 1;
pub const LEAF: u8 = 2;
pub const PLANK: u8 = 3;
pub const CART: (i32, i32) = (14, 34);
pub const SAW: (i32, i32) = (38, 38);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Tree, Falling, Log, Plank }

#[derive(Clone)]
pub struct Obj { pub kind: Kind, pub cells: BTreeMap<Cell, u8> }

/// The whole fall, computed the moment the trunk gives way.
pub struct Fall { pub obj: usize, pub cut: i32, pub dir: (i32, i32), pub angles: Vec<f32>, pub frame: usize }

pub struct Yard {
    pub objs: Vec<Obj>,
    pub fall: Option<Fall>,
    pub you: (i32, i32),
    pub cart: (i32, i32),
    pub roped: bool,
    pub pulling: bool,
    pub loaded: Option<usize>,
    pub xp: u32,
    pub note: String,
}

fn near(a: (i32, i32), b: (i32, i32), r: i32) -> bool { (a.0 - b.0).abs() <= r && (a.1 - b.1).abs() <= r }

impl Default for Yard {
    fn default() -> Self {
        let mut cells = BTreeMap::new();
        for y in 9..19i32 { for x in 16..28 { for z in 16..28 {
            let (dx, dy, dz) = (x as f32 - 21.5, (y - 14) as f32, z as f32 - 21.5);
            if dx * dx + dy * dy * 1.5 + dz * dz < 34.0 { cells.insert((x, y, z), LEAF); }
        } } }
        for y in 0..15 { for x in 20..24 { for z in 20..24 { cells.insert((x, y, z), BARK); } } }
        Yard { objs: vec![Obj { kind: Kind::Tree, cells }], fall: None, you: (28, 26), cart: CART, roped: false, pulling: false, loaded: None, xp: 0, note: "Click the trunk to chop.".into() }
    }
}

impl Yard {
    pub fn level(&self) -> u32 { (1 + self.xp / 4).min(3) }

    fn log(&self) -> Option<usize> { self.objs.iter().position(|o| o.kind == Kind::Log && !o.cells.is_empty()) }

    /// The axe bites out the wood nearest to where you struck.
    pub fn chop(&mut self, obj: usize, at: Cell) {
        let level = self.level();
        let Some(o) = self.objs.get_mut(obj) else { return };
        if o.kind != Kind::Tree || o.cells.get(&at) != Some(&BARK) { return; }
        if !near(self.you, (at.0, at.2), 8) { self.note = "Too far away.".into(); return; }
        let mut layer: Vec<Cell> = o.cells.iter().filter(|&(c, &m)| c.1 == at.1 && m == BARK).map(|(&c, _)| c).collect();
        layer.sort_by_key(|c| (c.0 - at.0).pow(2) + (c.2 - at.2).pow(2));
        for c in layer.iter().take(2 + level as usize) { o.cells.remove(c); }
        let left: Vec<Cell> = o.cells.iter().filter(|&(c, &m)| c.1 == at.1 && m == BARK).map(|(&c, _)| c).collect();
        self.note = format!("Notch: {} of 16 still holding.", left.len());
        if left.len() > 5 { return; }
        // It tips toward the notch, away from the wood still holding.
        let n = left.len().max(1) as f32;
        let (sx, sz) = left.iter().fold((0.0, 0.0), |a, c| (a.0 + c.0 as f32 - 21.5, a.1 + c.2 as f32 - 21.5));
        let dir = if (sx / n).abs() >= (sz / n).abs() { (if sx > 0.0 { -1 } else { 1 }, 0) } else { (0, if sz > 0.0 { -1 } else { 1 }) };
        let above: BTreeMap<Cell, u8> = o.cells.iter().filter(|(c, _)| c.1 >= at.1).map(|(&c, &m)| (c, m)).collect();
        o.cells.retain(|c, _| c.1 < at.1);
        let length = (15 - at.1) as f32 * 0.25;
        let (mut angle, mut speed, mut angles) = (0.08f32, 0.0f32, vec![]);
        while angle < std::f32::consts::FRAC_PI_2 {
            speed += 1.5 * 9.8 / length.max(0.5) * angle.sin() / 30.0;
            angle += speed / 30.0;
            angles.push(angle.min(std::f32::consts::FRAC_PI_2));
        }
        self.objs.push(Obj { kind: Kind::Falling, cells: above });
        self.fall = Some(Fall { obj: self.objs.len() - 1, cut: at.1, dir, angles, frame: 0 });
        self.note = "Timber!".into();
    }

    /// Plays one 30th of a second of the fall; on landing the trunk becomes a log.
    pub fn tick(&mut self) {
        let Some(f) = &mut self.fall else { return };
        f.frame += 1;
        if f.frame < f.angles.len() { return; }
        let (obj, cut, d) = (f.obj, f.cut, f.dir);
        let lying = self.objs[obj].cells.iter().filter(|&(_, &m)| m == BARK).map(|(&(x, y, z), _)| {
            let along = y - cut + 2;
            let c = if d.0 != 0 { (if d.0 > 0 { 23 } else { 20 } + d.0 * along, if d.0 > 0 { 23 - x } else { x - 20 }, z) }
                    else { (x, if d.1 > 0 { 23 - z } else { z - 20 }, if d.1 > 0 { 23 } else { 20 } + d.1 * along) };
            (c, BARK)
        }).collect();
        self.objs[obj] = Obj { kind: Kind::Log, cells: lying };
        self.fall = None;
        self.note = "The log is down. Stand by it and press E to rope it.".into();
    }

    pub fn walk(&mut self, dx: i32, dz: i32) {
        let to = ((self.you.0 + dx).clamp(1, 46), (self.you.1 + dz).clamp(1, 46));
        let step = (to.0 - self.you.0, to.1 - self.you.1);
        self.you = to;
        let shift = |o: &mut Obj| o.cells = o.cells.iter().map(|(&(x, y, z), &m)| ((x + step.0, y, z + step.1), m)).collect();
        if let (true, Some(i)) = (self.roped, self.log()) {
            shift(&mut self.objs[i]);
            if self.objs[i].cells.keys().any(|c| near((c.0, c.2), self.cart, 4)) { self.load(i); }
        }
        if self.pulling {
            self.cart = (self.cart.0 + step.0, self.cart.1 + step.1);
            if let Some(i) = self.loaded { shift(&mut self.objs[i]); }
        }
    }

    fn load(&mut self, i: usize) {
        let o = &mut self.objs[i];
        let low = o.cells.keys().fold((i32::MAX, i32::MAX, i32::MAX), |a, c| (a.0.min(c.0), a.1.min(c.1), a.2.min(c.2)));
        let along_x = o.cells.keys().any(|c| c.0 > low.0 + 4);
        o.cells = o.cells.iter().map(|(&(x, y, z), &m)| {
            let (long, side) = if along_x { (x - low.0, z - low.2) } else { (z - low.2, x - low.0) };
            ((self.cart.0 - 5 + long, y - low.1 + 3, self.cart.1 - 2 + side), m)
        }).collect();
        (self.roped, self.loaded) = (false, Some(i));
        self.note = "Loaded. Press E by the cart to pull it to the saw.".into();
    }

    /// E: whatever makes sense where you stand.
    pub fn act(&mut self) {
        if let Some(i) = self.loaded.filter(|_| near(self.cart, SAW, 9) && near(self.you, SAW, 14)) { self.saw(i); return; }
        if self.pulling { self.pulling = false; self.note = "You let go of the cart.".into(); }
        else if self.roped { self.roped = false; self.note = "You drop the rope.".into(); }
        else if near(self.you, self.cart, 8) { self.pulling = true; self.note = "Pulling the cart.".into(); }
        else if self.log().is_some_and(|i| self.loaded != Some(i) && self.objs[i].cells.keys().any(|c| near((c.0, c.2), self.you, 4))) { self.roped = true; self.note = "Roped. Drag it to the cart.".into(); }
    }

    /// One pass takes the top layer. The plank is as long and wide as that layer;
    /// skill decides how much the blade wastes.
    fn saw(&mut self, i: usize) {
        let level = self.level();
        let Some(top) = self.objs[i].cells.keys().map(|c| c.1).max() else { return };
        let layer: Vec<Cell> = self.objs[i].cells.keys().filter(|c| c.1 == top).copied().collect();
        let first = layer.iter().map(|c| c.0).min().unwrap_or(0);
        let long = layer.iter().map(|c| c.0).max().unwrap_or(0) - first + 1;
        let trim = 3 - level as i32; // voxels lost off the end
        let count = self.objs.iter().filter(|o| o.kind == Kind::Plank).count() as i32;
        let cells = layer.iter().filter(|c| c.0 - first < long - trim).map(|c| {
            ((SAW.0 - 6 + c.0 - first, count, SAW.1 + 4 + c.2 - (self.cart.1 - 2)), PLANK)
        }).collect::<BTreeMap<_, _>>();
        let wide = layer.iter().map(|c| c.2).max().unwrap_or(0) - layer.iter().map(|c| c.2).min().unwrap_or(0) + 1;
        for c in layer { self.objs[i].cells.remove(&c); }
        self.note = format!("Plank: {:.2} m long, {:.2} m wide, 0.25 m thick.", (long - trim) as f32 * 0.25, wide as f32 * 0.25);
        self.objs.push(Obj { kind: Kind::Plank, cells });
        self.xp += 1;
        if self.objs[i].cells.is_empty() { self.loaded = None; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tree_to_planks() {
        let mut y = Yard::default();
        for _ in 0..12 { if y.fall.is_some() { break; } if let Some(&c) = y.objs[0].cells.iter().filter(|&(c, &m)| m == BARK && c.1 == 2).map(|(c, _)| c).max_by_key(|c| c.0) { y.chop(0, c); } }
        assert!(y.fall.is_some());
        for _ in 0..600 { y.tick(); }
        let i = y.log().unwrap();
        assert!(y.objs[i].cells.keys().all(|c| c.1 < 4));
        y.load(i);
        (y.cart, y.you) = (SAW, SAW);
        y.load(i);
        for _ in 0..8 { y.act(); }
        assert_eq!(y.objs.iter().filter(|o| o.kind == Kind::Plank).count(), 4);
        assert_eq!(y.level(), 2);
    }
}
