//! Fire, voxel by voxel. A burning voxel warms what is next to it until that catches too: upward and downwind fastest.
//! It chars, and after [`crate::matter::Stuff::burns`] seconds it is gone, so a burnt structure falls down. Water on
//! or beside a voxel puts it out. Ropes near flames weaken until they part. [`crate::ground::Ground`] carries fire
//! through the grass.
use std::collections::{BTreeMap, HashSet};

use crate::math::{Vec3, add, len, scale, sub};
use crate::matter::{Stuff, noise};
use crate::physics::Physics;
use crate::render::{Canvas, Iso, Scene};
use crate::world::{Cell, Material, NEIGHBOURS};

/// Fire moves on in steps of this many seconds.
const TICK: f32 = 0.1;
/// How much strength a rope loses in a second among flames.
const ROPE_BURN: f32 = 8000.0;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Burn {
    /// 1 is alight.
    heat: f32,
    alight: bool,
    /// Share of the voxel that has burnt away.
    burnt: f32,
    /// Seconds before it can catch again after being doused.
    wet: f32,
    /// Rain it has taken lately; 1 puts it out.
    soak: f32,
}

type Spot = (Option<usize>, Cell);

fn cell_of(p: Vec3) -> Cell { (p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32) }

fn charred(color: [u8; 3], burn: Option<&Burn>) -> [u8; 3] {
    let Some(b) = burn else { return color };
    let dark = 1.0 - 0.75 * (b.burnt * 1.6).min(1.0);
    let glow = if b.alight { 0.35 } else { 0.0 };
    let hot = [240.0, 96.0, 24.0];
    [0, 1, 2].map(|k| (color[k] as f32 * dark * (1.0 - glow) + hot[k] * glow) as u8)
}

impl Physics {
    pub fn stuff(&self, m: Material) -> Stuff { self.materials.get(&m).copied().unwrap_or_default() }

    /// The flammable voxel at a place in the world, if there is one.
    fn fuel_at(&self, p: Vec3) -> Option<Spot> {
        let c = cell_of(p);
        if let Some(&m) = self.statics.get(&c) {
            return (self.stuff(m).catches > 0.0).then_some((None, c));
        }
        self.bodies.iter().enumerate().find_map(|(i, b)| {
            if b.voxels.is_empty() || len(sub(p, b.pos)) > b.reach() {
                return None;
            }
            let c = cell_of(b.to_local(p, &b.axes()));
            b.voxels.get(&c).filter(|&&m| self.stuff(m).catches > 0.0).map(|_| (Some(i), c))
        })
    }

    fn spot_stuff(&self, (body, cell): Spot) -> Option<Stuff> {
        let m = match body {
            Some(i) => self.bodies.get(i)?.voxels.get(&cell),
            None => self.statics.get(&cell),
        };
        m.map(|&m| self.stuff(m))
    }

    fn spot_world(&self, (body, c): Spot) -> Vec3 {
        let mid = [c.0 as f32 + 0.5, c.1 as f32 + 0.5, c.2 as f32 + 0.5];
        match body {
            Some(i) => self.bodies[i].to_world(mid, &self.bodies[i].axes()),
            None => mid,
        }
    }

    /// Sets a voxel alight, if its material burns. `body` is `None` for the static world.
    pub fn ignite(&mut self, body: Option<usize>, cell: Cell) -> bool {
        if self.spot_stuff((body, cell)).is_none_or(|s| s.catches <= 0.0) {
            return false;
        }
        let burn = self.burning.entry((body, cell)).or_default();
        if burn.wet > 0.0 {
            return false;
        }
        (burn.heat, burn.alight) = (1.0, true);
        true
    }

    /// Holds a flame to a place: `seconds` of heat for whatever will burn there.
    pub fn heat_at(&mut self, p: Vec3, seconds: f32) {
        if let Some(spot) = self.fuel_at(p) {
            self.warm(spot, seconds);
        }
    }

    fn warm(&mut self, spot: Spot, seconds: f32) {
        let Some(stuff) = self.spot_stuff(spot).filter(|s| s.catches > 0.0) else { return };
        let burn = self.burning.entry(spot).or_default();
        if burn.wet <= 0.0 && !burn.alight {
            burn.heat += seconds / stuff.catches;
            burn.alight = burn.heat >= 1.0;
        }
    }

    pub fn is_burning(&self, body: Option<usize>, cell: Cell) -> bool { self.burning.get(&(body, cell)).is_some_and(|b| b.alight) }

    /// Where the flames are, in the world.
    pub fn flames(&self) -> impl Iterator<Item = Vec3> + '_ {
        self.burning.iter().filter(|(_, b)| b.alight).map(|(&spot, _)| self.spot_world(spot))
    }

    /// One raindrop on a voxel. A few in quick succession put a flame out; any keeps it from catching for a moment.
    pub(crate) fn rained_on(&mut self, body: Option<usize>, cell: Cell) {
        if self.spot_stuff((body, cell)).is_none_or(|s| s.catches <= 0.0) {
            return;
        }
        let burn = self.burning.entry((body, cell)).or_default();
        burn.soak += 0.4;
        let was_alight = burn.alight;
        if burn.soak >= 1.0 {
            (burn.alight, burn.heat, burn.wet) = (false, 0.0, 3.0);
        } else if !burn.alight {
            burn.wet = burn.wet.max(0.7);
            burn.heat = (burn.heat - 0.3).max(0.0);
        }
        if was_alight {
            let at = self.spot_world((body, cell));
            self.hiss(at, cell.0 * 31 + cell.2 * 7 + cell.1);
        }
    }

    pub(crate) fn step_fire(&mut self, dt: f32) {
        self.fire_clock += dt;
        while self.fire_clock >= TICK {
            self.fire_clock -= TICK;
            self.burn();
        }
    }

    fn burn(&mut self) {
        if self.burning.is_empty() {
            return;
        }
        let wet: HashSet<Cell> = self.water.iter().flat_map(|w| w.drops.iter().map(|d| cell_of(d.pos))).collect();
        let wind = self.wind_now();
        let windy = len([wind[0], 0.0, wind[2]]);
        let down = if windy > 1e-3 { [wind[0] / windy, 0.0, wind[2] / windy] } else { [0.0; 3] };
        let mut warm: Vec<(Spot, f32)> = Vec::new();
        let mut gone: BTreeMap<Option<usize>, Vec<Cell>> = BTreeMap::new();
        let mut flames = Vec::new();
        let mut hisses = Vec::new();
        for spot in self.burning.keys().copied().collect::<Vec<_>>() {
            let Some(stuff) = self.spot_stuff(spot) else {
                self.burning.remove(&spot);
                continue;
            };
            let p = self.spot_world(spot);
            let c = cell_of(p);
            let doused = wet.contains(&c) || NEIGHBOURS.iter().any(|d| wet.contains(&(c.0 + d.0, c.1 + d.1, c.2 + d.2)));
            let burn = self.burning.get_mut(&spot).unwrap();
            if doused {
                if burn.alight {
                    hisses.push(p);
                }
                (burn.alight, burn.heat, burn.wet) = (false, 0.0, 3.0);
            }
            burn.soak = (burn.soak - TICK * 0.3).max(0.0);
            if !burn.alight {
                burn.wet -= TICK;
                burn.heat -= TICK * 0.15;
                if burn.heat <= 0.0 && burn.wet <= 0.0 && burn.burnt == 0.0 {
                    self.burning.remove(&spot);
                }
                continue;
            }
            burn.burnt += TICK / stuff.burns.max(TICK);
            if burn.burnt >= 1.0 {
                gone.entry(spot.0).or_default().push(spot.1);
                continue;
            }
            flames.push(p);
            // Heat goes to the voxels face to face with this one, and across small gaps to anything near: further
            // upward, and further still downwind.
            let mut near: BTreeMap<Spot, f32> = BTreeMap::new();
            for d in NEIGHBOURS {
                let other = (spot.0, (spot.1.0 + d.0, spot.1.1 + d.1, spot.1.2 + d.2));
                if self.spot_stuff(other).is_some() {
                    let way = sub(self.spot_world(other), p);
                    near.insert(other, lean(way, down, windy));
                }
            }
            let mut ways = vec![[1.3, 0.0, 0.0], [-1.3, 0.0, 0.0], [0.0, 0.0, 1.3], [0.0, 0.0, -1.3], [0.0, 1.3, 0.0], [0.0, 2.3, 0.0]];
            if windy > 8.0 {
                ways.extend([2.0, 3.5].map(|r| scale(down, r * (windy / 40.0).min(1.5))));
            }
            for way in ways {
                if let Some(other) = self.fuel_at(add(p, way)).filter(|&o| o != spot) {
                    near.entry(other).or_insert(0.6 * lean(way, down, windy));
                }
            }
            warm.extend(near);
        }
        for (n, at) in hisses.into_iter().enumerate() {
            self.hiss(at, n as i32);
        }
        for (spot, bias) in warm {
            // Several flames at once heat faster, but each only gives a part.
            self.warm(spot, TICK * bias);
        }
        self.singe(&flames);
        for (body, cells) in gone {
            match body {
                Some(i) => {
                    for c in &cells {
                        self.burning.remove(&(body, *c));
                    }
                    self.crumble(i, &cells);
                }
                None => {
                    for c in &cells {
                        self.statics.remove(c);
                        self.burning.remove(&(body, *c));
                    }
                }
            }
        }
    }

    fn singe(&mut self, flames: &[Vec3]) {
        for k in 0..self.ropes.len() {
            let rope = &self.ropes[k];
            if rope.chain || rope.broken {
                continue;
            }
            let points = rope.points().chain(self.spike_point(rope));
            let hot = points.into_iter().any(|p| flames.iter().any(|&f| len(sub(p, f)) < 1.3));
            if hot {
                let rope = &mut self.ropes[k];
                rope.strength = (rope.strength - ROPE_BURN * TICK).max(0.0);
                rope.broken = rope.strength <= 0.0;
            }
        }
    }

    /// The static blocks, for drawing: like [`Physics::draw`] for bodies, with the burnt ones charred. Return `None`
    /// from `color` to leave a block out, such as a floor that a [`crate::ground::Ground`] covers.
    pub fn draw_statics(&self, scene: &mut Scene, color: impl Fn(Cell, Material) -> Option<[u8; 3]>) {
        for (&c, &m) in &self.statics {
            if let Some(shade) = color(c, m) {
                scene.add_cell([c.0 as f32, c.1 as f32, c.2 as f32], charred(shade, self.burning.get(&(None, c))), None);
            }
        }
    }

    pub(crate) fn char_color(&self, body: usize, cell: Cell, color: [u8; 3]) -> [u8; 3] { charred(color, self.burning.get(&(Some(body), cell))) }

    /// Flames and smoke, over a finished picture. [`Physics::draw_effects`] does this too.
    pub(crate) fn draw_flames(&self, iso: &Iso, canvas: &mut Canvas) {
        let lean = scale([self.wind[0], 0.0, self.wind[2]], 0.02);
        for (&(body, c), burn) in &self.burning {
            if !burn.alight {
                continue;
            }
            let p = self.spot_world((body, c));
            for k in 0..3u32 {
                let seed = |s| noise(c.0 * 31 + c.2, c.1 * 17 + body.map_or(0, |i| i as i32 + 1), s + k * 7);
                let rise = (self.time * 1.7 + seed(1)).fract();
                let smoke = k == 0 && seed(4) < 0.5;
                let height = if smoke { 2.0 + rise * 6.0 } else { 0.4 + rise * 1.8 };
                let at = add(p, [seed(2) - 0.5, height, seed(3) - 0.5]);
                let at = add(at, scale(lean, height));
                let color = match (smoke, rise) {
                    (true, _) => [96, 92, 90],
                    (_, r) if r < 0.35 => [255, 226, 90],
                    (_, r) if r < 0.7 => [255, 150, 30],
                    _ => [210, 70, 24],
                };
                canvas.speck(iso.dot(at), at[0] + at[1] + at[2] + 1.0, color, if smoke { 0.6 } else { 0.95 });
            }
        }
    }
}

/// How much more heat goes this way: hot air rises, and the wind carries it.
fn lean(way: Vec3, down: Vec3, windy: f32) -> f32 {
    let far = len(way).max(1e-6);
    let along = (way[0] * down[0] + way[2] * down[2]) / far;
    let climb = way[1] / far;
    let up = if climb > 0.5 { 1.6 } else if climb < -0.5 { 0.5 } else { 1.0 };
    let blown = if along > 0.3 { 1.0 + (windy / 30.0).min(2.0) } else if along < -0.3 { (1.0 - windy / 40.0).max(0.1) } else { 1.0 };
    up * blown
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{Body, Rope};
    use crate::water::Water;
    use crate::world::Voxels;

    fn beam() -> (Physics, usize) {
        let mut floor = Voxels::new();
        for x in -4..28 {
            for z in -4..5 {
                floor.insert((x, -1, z), 9);
            }
        }
        let mut wood = Voxels::new();
        for x in 0..21 {
            wood.insert((x, 0, 0), 1);
        }
        let mut world = Physics::new(floor);
        world.materials.insert(1, Stuff::WOOD);
        let id = world.add(Body::at(wood, [0.0; 3], true));
        (world, id)
    }

    fn run(world: &mut Physics, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            world.step(1.0 / 60.0);
        }
    }

    #[test]
    fn fire_runs_downwind_faster_than_up_and_eats_the_wood() {
        let (mut world, id) = beam();
        world.wind = [30.0, 0.0, 0.0];
        assert!(world.ignite(Some(id), (10, 0, 0)));
        run(&mut world, 4.0);
        let reach = |world: &Physics, way: i32| (1..=10).filter(|k| world.is_burning(Some(id), (10 + way * k, 0, 0))).count();
        assert!(reach(&world, 1) > reach(&world, -1) + 1, "downwind {} upwind {}", reach(&world, 1), reach(&world, -1));
        world.wind = [0.0; 3];
        run(&mut world, 50.0);
        let left: usize = world.bodies.iter().map(|b| b.voxels.len()).sum();
        assert!(left < 6, "{left} voxels survived");
    }

    #[test]
    fn stone_does_not_burn_and_water_puts_fire_out() {
        let (mut world, id) = beam();
        assert!(!world.ignite(None, (0, -1, 0)));
        world.ignite(Some(id), (10, 0, 0));
        let mut water = Water::new();
        water.fill([8.0, 1.0, 0.0], [13.0, 3.0, 1.0]);
        world.water = Some(water);
        run(&mut world, 2.0);
        assert_eq!(world.flames().count(), 0, "still burning");
    }

    #[test]
    fn a_rope_in_the_flames_parts() {
        let (mut world, id) = beam();
        world.bodies[id].set_anchored(true);
        world.ropes.push(Rope::new(id, (5, 0, 0), [5.5, 6.0, 0.5], 6.0));
        world.ignite(Some(id), (5, 0, 0));
        run(&mut world, 5.0);
        assert!(world.ropes.is_empty() || world.ropes[0].broken);
    }
}
