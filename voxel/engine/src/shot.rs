//! Things that are shot: arrows, bullets, cannonballs, grapeshot and bursting shells. Each is a point or a small ball
//! swept through the world, so however fast it goes it cannot jump a wall. It breaks what it has the energy to break,
//! pushes what it hits, and sticks, stops or bounces off the rest. Also here: the pressure wave of an explosion.
use crate::math::{Vec3, add, cross, dot, len, scale, sub};
use crate::matter::noise;
use crate::physics::Physics;
use crate::render::{Canvas, Iso};
use crate::world::{Cell, Material};

const MAX_SHOTS: usize = 400;
const MAX_CHIPS: usize = 600;
/// Below this speed nothing is broken, so that a resting cannonball does not grind through the floor.
const BREAKING_SPEED: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ammo { Arrow, Bullet, Cannonball, Grape, Shell }

/// Where an arrow is stuck.
#[derive(Clone, Copy, Debug)]
pub struct Stuck {
    /// `None` for the static world.
    pub body: Option<usize>,
    pub cell: Cell,
    /// The tip and the way it points, in the body's voxel coordinates (or the world's).
    at: Vec3,
    dir: Vec3,
}

#[derive(Clone, Debug)]
pub struct Shot {
    pub ammo: Ammo,
    pub pos: Vec3,
    pub vel: Vec3,
    /// Counting a voxel of wood as 1.
    pub mass: f32,
    pub radius: f32,
    /// How much the air slows it and the wind carries it off.
    pub drag: f32,
    /// The share of its energy it can spend breaking things. An arrow has little: it sticks rather than smashes.
    pub bite: f32,
    /// A fire arrow (or a red-hot ball): sets alight what it hits.
    pub alight: bool,
    pub stuck: Option<Stuck>,
    /// The body it was fired from, which it does not hit on the way out.
    from: Option<usize>,
    age: f32,
    spent: bool,
}

impl Shot {
    fn new(ammo: Ammo, pos: Vec3, vel: Vec3, mass: f32, radius: f32, drag: f32, bite: f32) -> Self {
        Shot { ammo, pos, vel, mass, radius, drag, bite, alight: false, stuck: None, from: None, age: 0.0, spent: false }
    }

    pub fn arrow(pos: Vec3, vel: Vec3) -> Self { Self::new(Ammo::Arrow, pos, vel, 0.1, 0.05, 0.004, 0.2) }

    pub fn bullet(pos: Vec3, vel: Vec3) -> Self { Self::new(Ammo::Bullet, pos, vel, 0.03, 0.05, 0.0005, 1.0) }

    /// A lead ball from a smoothbore: heavier than a bullet, and the wind gets more of a hold on it.
    pub fn musket_ball(pos: Vec3, vel: Vec3) -> Self { Self::new(Ammo::Bullet, pos, vel, 0.1, 0.05, 0.002, 1.0) }

    pub fn cannonball(pos: Vec3, vel: Vec3) -> Self { Self::new(Ammo::Cannonball, pos, vel, 8.0, 1.2, 0.0003, 1.0) }

    /// A cannonball that bursts on the first thing it cannot smash through.
    pub fn shell(pos: Vec3, vel: Vec3) -> Self { Shot { ammo: Ammo::Shell, bite: 0.0, ..Self::cannonball(pos, vel) } }
}

/// One shot striking something.
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    /// `None` for the static world.
    pub body: Option<usize>,
    pub point: Vec3,
    /// The shot's velocity as it struck.
    pub vel: Vec3,
    pub ammo: Ammo,
}

/// A splinter or a puff thrown out by a hit or a blast. Only for show.
#[derive(Clone, Copy, Debug)]
pub struct Chip {
    pub pos: Vec3,
    pub vel: Vec3,
    /// The material it broke off, or `None` for smoke.
    pub material: Option<Material>,
    pub life: f32,
}

/// The nearest point of cell `c` to `p`, and how far off it is.
fn nearest(c: Cell, p: Vec3) -> (Vec3, f32) {
    let q = [p[0].clamp(c.0 as f32, c.0 as f32 + 1.0), p[1].clamp(c.1 as f32, c.1 as f32 + 1.0), p[2].clamp(c.2 as f32, c.2 as f32 + 1.0)];
    (q, len(sub(p, q)))
}

/// Cells within `radius` of `p`, closest first.
fn touching(voxels: &crate::world::Voxels, p: Vec3, radius: f32) -> Vec<(Cell, Vec3, f32)> {
    let lo = p.map(|v| (v - radius).floor() as i32);
    let hi = p.map(|v| (v + radius).floor() as i32);
    let mut out = Vec::new();
    for x in lo[0]..=hi[0] {
        for y in lo[1]..=hi[1] {
            for z in lo[2]..=hi[2] {
                let (q, d) = nearest((x, y, z), p);
                if d <= radius && voxels.contains_key(&(x, y, z)) {
                    out.push(((x, y, z), q, d));
                }
            }
        }
    }
    out.sort_by(|a, b| a.2.total_cmp(&b.2));
    out
}

struct Hit {
    body: Option<usize>,
    /// Every cell touched, closest first.
    cells: Vec<Cell>,
    /// The closest point of the closest cell, in the world.
    point: Vec3,
}

impl Physics {
    /// Puts a shot in the air. It flies from the next [`Physics::step`].
    pub fn shoot(&mut self, shot: Shot) {
        self.shots.push(shot);
        if self.shots.len() > MAX_SHOTS {
            self.shots.remove(0);
        }
    }

    /// Shoots from a gun that is a body: the shot passes out through it, and it takes the recoil.
    pub fn fire_from(&mut self, body: usize, mut shot: Shot) {
        let kick = scale(shot.vel, -shot.mass);
        let at = self.bodies[body].pos;
        self.bodies[body].push(at, kick);
        shot.from = Some(body);
        self.shoot(shot);
    }

    /// A cannon full of small balls: `count` of them in a cone about `vel`. `spread` is the cone's half angle, roughly,
    /// in radians. Pass the gun's body to give it the recoil.
    pub fn grapeshot(&mut self, gun: Option<usize>, pos: Vec3, vel: Vec3, count: usize, spread: f32) {
        let speed = len(vel);
        let ahead = scale(vel, 1.0 / speed.max(1e-6));
        let flat = cross(ahead, [0.0, 1.0, 0.0]);
        let side = if len(flat) > 0.1 { scale(flat, 1.0 / len(flat)) } else { [1.0, 0.0, 0.0] };
        let up = cross(side, ahead);
        for k in 0..count {
            // A sunflower pattern, a little shaken, so that the cone fills evenly.
            let out = spread * ((k as f32 + 0.5) / count as f32).sqrt();
            let round = k as f32 * 2.4 + noise(k as i32, count as i32, 5) * 0.6;
            let dir = add(ahead, add(scale(side, out * round.cos()), scale(up, out * round.sin())));
            let fast = speed * (0.9 + 0.2 * noise(k as i32, count as i32, 9));
            let start = add(pos, add(scale(side, out * round.cos() * 3.0), scale(up, out * round.sin() * 3.0)));
            let shot = Shot::new(Ammo::Grape, start, scale(dir, fast / len(dir)), 0.5, 0.35, 0.001, 1.0);
            match gun {
                Some(body) => self.fire_from(body, shot),
                None => self.shoot(shot),
            }
        }
    }

    fn first_solid(&self, p: Vec3, radius: f32, skip: Option<usize>) -> Option<Hit> {
        let found = touching(&self.statics, p, radius);
        if let Some(&(_, point, _)) = found.first() {
            let across = if radius > 0.1 { touching(&self.statics, p, radius + 0.5) } else { found };
            return Some(Hit { body: None, cells: across.iter().map(|f| f.0).collect(), point });
        }
        for (i, b) in self.bodies.iter().enumerate() {
            if Some(i) == skip || b.voxels.is_empty() || len(sub(p, b.pos)) > b.reach() + radius {
                continue;
            }
            let axes = b.axes();
            let local = b.to_local(p, &axes);
            let found = touching(&b.voxels, local, radius);
            if let Some(&(_, point, _)) = found.first() {
                let across = if radius > 0.1 { touching(&b.voxels, local, radius + 0.5) } else { found };
                return Some(Hit { body: Some(i), cells: across.iter().map(|f| f.0).collect(), point: b.to_world(point, &axes) });
            }
        }
        None
    }

    fn material(&self, body: Option<usize>, cell: Cell) -> Option<Material> {
        match body {
            Some(i) => self.bodies[i].voxels.get(&cell).copied(),
            None => self.statics.get(&cell).copied(),
        }
    }

    fn cell_world(&self, body: Option<usize>, cell: Cell) -> Vec3 {
        let mid = [cell.0 as f32 + 0.5, cell.1 as f32 + 0.5, cell.2 as f32 + 0.5];
        match body {
            Some(i) => self.bodies[i].to_world(mid, &self.bodies[i].axes()),
            None => mid,
        }
    }

    fn chip(&mut self, pos: Vec3, vel: Vec3, material: Option<Material>, life: f32) {
        if self.chips.len() >= MAX_CHIPS {
            self.chips.remove(0);
        }
        self.chips.push(Chip { pos, vel, material, life });
    }

    /// Knocks `cells` out of a body or the static world, throwing splinters.
    pub(crate) fn break_cells(&mut self, body: Option<usize>, cells: &[Cell], throw: Vec3) {
        for (k, &c) in cells.iter().enumerate() {
            let Some(m) = self.material(body, c) else { continue };
            let jitter = |s| (noise(c.0 * 7 + c.2, c.1 + k as i32, s) - 0.5) * 14.0;
            let vel = add(scale(throw, 0.15), [jitter(1), jitter(2).abs(), jitter(3)]);
            self.chip(self.cell_world(body, c), vel, Some(m), 1.2);
        }
        match body {
            Some(i) => {
                self.crumble(i, cells);
            }
            None => {
                for c in cells {
                    self.statics.remove(c);
                    self.burning.remove(&(None, *c));
                }
            }
        }
    }

    /// [`Physics::cut`], and then whatever a pinned structure no longer holds up comes loose: of the pieces, the ones
    /// standing on a static block stay pinned and the rest fall.
    pub fn crumble(&mut self, body: usize, remove: &[Cell]) -> Vec<usize> {
        let pinned = self.bodies[body].anchored;
        let ids = self.cut(body, remove);
        if pinned && ids.len() > 1 {
            let rooted: Vec<bool> = ids
                .iter()
                .map(|&i| {
                    self.bodies[i].voxels.keys().any(|&c| {
                        let p = sub(self.cell_world(Some(i), c), [0.0, 1.0, 0.0]);
                        self.statics.contains_key(&(p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32))
                    })
                })
                .collect();
            if rooted.contains(&true) {
                for (&i, _) in ids.iter().zip(&rooted).filter(|(_, r)| !**r) {
                    self.bodies[i].set_anchored(false);
                }
            }
        }
        ids
    }

    pub(crate) fn step_shots(&mut self, dt: f32) {
        let wind = self.wind_now();
        self.hits.clear();
        let mut shots = std::mem::take(&mut self.shots);
        for s in &mut shots {
            self.fly(s, dt, wind);
        }
        shots.retain(|s| !s.spent);
        // Anything shot while these were flying (there is nothing that does, yet) goes after them.
        shots.append(&mut self.shots);
        self.shots = shots;

        let g = self.gravity;
        for c in &mut self.chips {
            c.life -= dt;
            match c.material {
                Some(_) => c.vel = add(c.vel, scale(g, dt)),
                None => c.vel = add(scale(c.vel, 1.0 - 2.0 * dt), scale(add(wind, [0.0, 40.0, 0.0]), 0.15 * dt)),
            }
            let next = add(c.pos, scale(c.vel, dt));
            if self.statics.contains_key(&(next[0].floor() as i32, next[1].floor() as i32, next[2].floor() as i32)) {
                c.vel = [0.0; 3];
            } else {
                c.pos = next;
            }
        }
        self.chips.retain(|c| c.life > 0.0 && c.pos[1] > -8.0);
        for b in &mut self.booms {
            b.2 += dt;
        }
        self.booms.retain(|b| b.2 < 0.35);
    }

    fn fly(&mut self, s: &mut Shot, dt: f32, wind: Vec3) {
        s.age += dt;
        // A fire arrow does not burn for ever.
        s.alight &= s.age < 12.0;
        if let Some(stuck) = s.stuck {
            if self.material(stuck.body, stuck.cell).is_some() {
                s.pos = match stuck.body {
                    Some(i) => self.bodies[i].to_world(stuck.at, &self.bodies[i].axes()),
                    None => stuck.at,
                };
                return;
            }
            s.stuck = None;
            s.vel = [0.0; 3];
        }
        // Short enough hops that nothing is skipped over.
        let n = (len(s.vel) * dt / 0.3).ceil().clamp(1.0, 400.0) as usize;
        let h = dt / n as f32;
        for _ in 0..n {
            s.vel = add(s.vel, scale(self.gravity, h));
            let past = sub(wind, s.vel);
            s.vel = add(s.vel, scale(past, (s.drag * len(past) * h).min(1.0)));
            s.pos = add(s.pos, scale(s.vel, h));
            if s.pos[1] < -32.0 || s.age > 30.0 {
                s.spent = true;
                return;
            }
            let skip = s.from.filter(|_| s.age < 0.2);
            let Some(hit) = self.first_solid(s.pos, s.radius, skip) else { continue };
            self.impact(s, hit);
            if s.spent || s.stuck.is_some() {
                return;
            }
        }
    }

    fn impact(&mut self, s: &mut Shot, hit: Hit) {
        let surface = hit.body.map_or([0.0; 3], |i| self.bodies[i].velocity_at(hit.point));
        let rel = sub(s.vel, surface);
        let speed = len(rel);
        let energy = 0.5 * s.mass * speed * speed;
        let cost: f32 = hit.cells.iter().map(|&c| self.material(hit.body, c).map_or(0.0, |m| self.stuff(m).toughness)).sum();
        let cell = hit.cells[0];
        if speed > BREAKING_SPEED {
            self.hits.push(Impact { body: hit.body, point: hit.point, vel: s.vel, ammo: s.ammo });
        }
        if s.alight {
            self.ignite(hit.body, cell);
        }
        if speed > BREAKING_SPEED && cost <= energy * s.bite {
            // Smashes through, and leaves what it spent behind.
            let keep = (2.0 * (energy - cost) / s.mass).sqrt() / speed;
            let lost = scale(rel, 1.0 - keep);
            s.vel = sub(s.vel, lost);
            if let Some(i) = hit.body {
                self.bodies[i].push(hit.point, scale(lost, s.mass));
            }
            self.break_cells(hit.body, &hit.cells, rel);
            return;
        }
        // The way the surface faces: from the nearest point out to the shot, or else back the way it came.
        let out = sub(s.pos, hit.point);
        let normal = if len(out) > 1e-4 { scale(out, 1.0 / len(out)) } else { scale(rel, -1.0 / speed.max(1e-6)) };
        // How much of the shot's mass the thing it hit "feels", given how light that thing is.
        let felt = |dir: Vec3| {
            let give = hit.body.map_or(0.0, |i| self.bodies[i].inverse_mass_along(hit.point, dir));
            1.0 / (1.0 / s.mass + give)
        };
        match s.ammo {
            Ammo::Arrow | Ammo::Bullet => {
                let dir = scale(rel, 1.0 / speed.max(1e-6));
                if let Some(i) = hit.body {
                    let push = scale(rel, felt(dir));
                    self.bodies[i].push(hit.point, push);
                }
                if s.ammo == Ammo::Bullet {
                    self.chip(hit.point, scale(normal, 8.0), self.material(hit.body, cell), 0.3);
                    s.spent = true;
                    return;
                }
                // The head beds in a little.
                let tip = add(hit.point, scale(dir, 0.3));
                let (at, dir) = match hit.body {
                    Some(i) => {
                        let b = &self.bodies[i];
                        let axes = b.axes();
                        let at = b.to_local(tip, &axes);
                        (at, sub(b.to_local(add(tip, dir), &axes), at))
                    }
                    None => (tip, dir),
                };
                s.pos = tip;
                s.vel = [0.0; 3];
                s.stuck = Some(Stuck { body: hit.body, cell, at, dir });
            }
            Ammo::Shell => {
                s.spent = true;
                self.blast(add(hit.point, scale(normal, 0.8)), 6.0, 1200.0);
            }
            Ammo::Cannonball | Ammo::Grape => {
                let closing = dot(rel, normal);
                if closing < 0.0 {
                    let hard = -closing > 6.0;
                    let bounce = if hard { 0.25 } else { 0.0 };
                    let j = -(1.0 + bounce) * closing * felt(normal);
                    s.vel = add(s.vel, scale(normal, j / s.mass));
                    if let Some(i) = hit.body {
                        self.bodies[i].push(hit.point, scale(normal, -j));
                    }
                    // A hard landing scrubs off speed along the surface; rolling hardly does.
                    let along = sub(s.vel, scale(normal, dot(s.vel, normal)));
                    s.vel = sub(s.vel, scale(along, if hard { 0.25 } else { 0.004 }));
                }
                s.pos = add(hit.point, scale(normal, s.radius + 0.01));
            }
        }
    }

    /// An explosion at `at`: a wave of pressure that breaks what is weak enough within `radius`, throws bodies and water
    /// out to twice that, and sets light to what will burn. `force` is compared with [`crate::matter::Stuff::toughness`].
    /// Static blocks shield what is behind them.
    pub fn blast(&mut self, at: Vec3, radius: f32, force: f32) {
        let power = |d: f32, reach: f32| (1.0 - d / reach).max(0.0).powi(2);
        let shielded = |world: &Physics, p: Vec3| {
            let to = sub(p, at);
            let steps = (len(to) / 0.5) as i32;
            (1..steps).any(|k| {
                let q = add(at, scale(to, k as f32 / steps as f32));
                let c = (q[0].floor() as i32, q[1].floor() as i32, q[2].floor() as i32);
                let end = (p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32);
                c != end && world.statics.contains_key(&c)
            })
        };
        // What breaks and what burns is settled before anything moves.
        let owners = std::iter::once(None).chain((0..self.bodies.len()).map(Some));
        for body in owners.collect::<Vec<_>>() {
            let cells: Vec<(Cell, Material)> = match body {
                Some(i) => self.bodies[i].voxels.iter().map(|(&c, &m)| (c, m)).collect(),
                None => self.statics.iter().map(|(&c, &m)| (c, m)).collect(),
            };
            let mut broken = Vec::new();
            for (c, m) in cells {
                let p = self.cell_world(body, c);
                let d = len(sub(p, at));
                if d >= radius || shielded(self, p) {
                    continue;
                }
                if force * power(d, radius) >= self.stuff(m).toughness {
                    broken.push(c);
                } else if d < radius * 0.5 {
                    self.ignite(body, c);
                }
            }
            if !broken.is_empty() {
                self.break_cells(body, &broken, [0.0; 3]);
            }
        }
        let reach = radius * 2.0;
        for i in 0..self.bodies.len() {
            let b = &self.bodies[i];
            if b.anchored || len(sub(b.pos, at)) > reach + b.reach() {
                continue;
            }
            let mut pushes = Vec::new();
            for &c in b.voxels.keys() {
                let p = self.cell_world(Some(i), c);
                let d = len(sub(p, at));
                if d >= reach || d < 1e-3 || shielded(self, p) {
                    continue;
                }
                // Only the faces turned towards the blast take the push.
                let back = scale(sub(at, p), 1.0 / d);
                let front = add(p, back);
                let local = b.to_local(front, &b.axes());
                if b.voxels.contains_key(&(local[0].floor() as i32, local[1].floor() as i32, local[2].floor() as i32)) {
                    continue;
                }
                pushes.push((p, scale(back, -0.05 * force * power(d, reach))));
            }
            for (p, j) in pushes {
                self.bodies[i].push(p, j);
            }
        }
        if let Some(water) = &mut self.water {
            for d in &mut water.drops {
                let away = sub(d.pos, at);
                let dist = len(away);
                if dist < reach && dist > 1e-3 {
                    d.vel = add(d.vel, scale(away, 0.05 * force * power(dist, reach) / dist));
                }
            }
        }
        for k in 0..40 {
            let dir = [noise(k, 1, 77) - 0.5, noise(k, 2, 77) - 0.2, noise(k, 3, 77) - 0.5];
            let speed = radius * (3.0 + 5.0 * noise(k, 4, 77)) / len(dir).max(0.2);
            self.chip(at, scale(dir, speed), None, 0.5 + noise(k, 5, 77));
        }
        self.booms.push((at, radius, 0.0));
    }

    /// Draws shots, splinters, smoke, flames and shock waves over a finished picture. `color` gives each material's
    /// colour, as for [`Physics::draw`].
    pub fn draw_effects(&self, iso: &Iso, canvas: &mut Canvas, color: impl Fn(Material) -> [u8; 3]) {
        let mut speck = |p: Vec3, c: [u8; 3], nearer: f32| canvas.speck(iso.dot(p), p[0] + p[1] + p[2] + nearer, c, 1.0);
        for s in &self.shots {
            match s.ammo {
                Ammo::Arrow => {
                    let dir = match s.stuck {
                        Some(Stuck { body: Some(i), dir, .. }) => crate::math::mul(&self.bodies[i].axes(), dir),
                        Some(Stuck { dir, .. }) => dir,
                        None => scale(s.vel, 1.0 / len(s.vel).max(1e-6)),
                    };
                    for k in 0..10 {
                        let p = sub(s.pos, scale(dir, k as f32 * 0.3));
                        let shade = match k {
                            0 => [200, 204, 214],
                            8 | 9 => [238, 236, 224],
                            _ => [222, 176, 98],
                        };
                        speck(p, shade, 0.3);
                    }
                    if s.alight {
                        speck(add(s.pos, [0.0, 0.5, 0.0]), [255, 170, 40], 1.5);
                    }
                }
                Ammo::Bullet => {
                    for k in 0..5 {
                        let p = sub(s.pos, scale(s.vel, k as f32 * 0.002));
                        speck(p, [255, 236 - 20 * k, 150 - 24 * k], 0.3);
                    }
                }
                Ammo::Cannonball | Ammo::Shell | Ammo::Grape => {
                    let r = s.radius * 0.8;
                    let steps = if s.ammo == Ammo::Grape { 1 } else { 3 };
                    for x in -steps..=steps {
                        for y in -steps..=steps {
                            for z in -steps..=steps {
                                let at = [x, y, z].map(|v| v as f32 / steps as f32 * r);
                                if len(at) > r * 1.1 {
                                    continue;
                                }
                                // Lit from above and behind the eye.
                                let lit = (60.0 + 46.0 * (at[1] / r.max(1e-6)) + 14.0 * (at[2] / r.max(1e-6))) as u8;
                                speck(add(s.pos, at), [lit, lit, lit + 12], 0.0);
                            }
                        }
                    }
                }
            }
        }
        for c in &self.chips {
            match c.material {
                Some(m) => speck(c.pos, color(m), 0.0),
                None => {
                    let grey = (90.0 + 90.0 * c.life.min(1.0)) as u8;
                    speck(c.pos, [grey, grey, grey], 0.0);
                }
            }
        }
        for &(at, radius, age) in &self.booms {
            let r = radius * (0.3 + age * 5.0);
            for k in 0..90 {
                let a = k as f32 * std::f32::consts::TAU / 90.0;
                speck(add(at, [r * a.cos(), 0.0, r * a.sin()]), [255, 226, 160], 4.0);
                if age < 0.12 {
                    let out = radius * 0.5 * noise(k, 8, 3);
                    let up = radius * 0.5 * noise(k, 9, 3);
                    speck(add(at, [out * a.cos(), up, out * a.sin()]), [255, 190 - (k % 3) as u8 * 50, 40], 6.0);
                }
            }
        }
        self.draw_flames(iso, canvas);
        self.draw_smoke(iso, canvas);
        self.draw_rain(iso, canvas);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matter::Stuff;
    use crate::physics::Body;
    use crate::world::Voxels;

    fn wall(x: i32, thick: i32, material: u8) -> Voxels {
        let mut v = Voxels::new();
        for dx in 0..thick {
            for y in 0..8 {
                for z in -4..4 {
                    v.insert((x + dx, y, z), material);
                }
            }
        }
        v
    }

    fn run(world: &mut Physics, seconds: f32) {
        for _ in 0..(seconds * 60.0) as usize {
            world.step(1.0 / 60.0);
        }
    }

    #[test]
    fn an_arrow_sticks_in_wood_and_stays_with_it() {
        let mut world = Physics::new(Voxels::new());
        world.gravity = [0.0; 3];
        let id = world.add(Body::at(wall(10, 2, 1), [0.0; 3], false));
        world.shoot(Shot::arrow([0.0, 4.5, 0.5], [60.0, 0.0, 0.0]));
        run(&mut world, 1.0);
        assert_eq!(world.shots[0].stuck.unwrap().body, Some(id));
        assert_eq!(world.bodies[id].voxels.len(), 128, "an arrow broke the wall");
        assert!(world.bodies[id].vel[0] > 0.0, "the wall felt nothing");
        assert!((world.shots[0].pos[0] - world.bodies[id].pos[0] + 1.0).abs() < 1.0, "the arrow was left behind");
    }

    #[test]
    fn a_bullet_goes_through_wood_but_not_stone() {
        for (stuff, through) in [(Stuff::WOOD, true), (Stuff::STONE, false)] {
            let mut world = Physics::new(wall(10, 2, 1));
            world.gravity = [0.0; 3];
            world.materials.insert(1, stuff);
            world.shoot(Shot::bullet([0.0, 4.5, 0.5], [200.0, 0.0, 0.0]));
            run(&mut world, 0.3);
            assert_eq!(world.statics.len() < 128, through);
            assert_eq!(world.shots.iter().any(|s| s.pos[0] > 12.0), through);
        }
    }

    #[test]
    fn a_cannonball_smashes_a_wall_and_recoils_the_gun() {
        let mut world = Physics::new(wall(20, 2, 1));
        world.gravity = [0.0; 3];
        let mut barrel = Voxels::new();
        for x in 0..5 {
            barrel.insert((x, 0, 0), 2);
        }
        let gun = world.add(Body::at(barrel, [0.0, 3.5, 0.0], false));
        world.fire_from(gun, Shot::cannonball([5.5, 4.0, 0.5], [80.0, 0.0, 0.0]));
        run(&mut world, 0.5);
        assert!(world.statics.len() < 128 - 8, "no hole: {}", world.statics.len());
        assert!(world.shots[0].pos[0] > 23.0, "it did not come out the far side");
        assert!(world.bodies[gun].vel[0] < -50.0, "no recoil");
    }

    #[test]
    fn a_fast_shot_does_not_jump_a_thin_iron_wall() {
        let mut world = Physics::new(wall(10, 1, 1));
        world.materials.insert(1, Stuff { toughness: 1e12, ..Stuff::IRON });
        world.shoot(Shot::cannonball([0.0, 4.0, 0.0], [600.0, 0.0, 0.0]));
        run(&mut world, 0.5);
        assert!(world.shots[0].pos[0] < 10.0);
    }

    #[test]
    fn grapeshot_spreads() {
        let mut world = Physics::new(Voxels::new());
        world.gravity = [0.0; 3];
        world.grapeshot(None, [0.0; 3], [60.0, 0.0, 0.0], 30, 0.15);
        assert_eq!(world.shots.len(), 30);
        run(&mut world, 0.5);
        let far = |k: usize| world.shots.iter().map(|s| s.pos[k]).fold(f32::MIN, f32::max) - world.shots.iter().map(|s| s.pos[k]).fold(f32::MAX, f32::min);
        assert!(far(1) > 5.0 && far(2) > 5.0, "too tight: {} {}", far(1), far(2));
    }

    #[test]
    fn a_blast_throws_what_is_in_the_open_and_stone_shields_what_is_behind_it() {
        let mut floor = wall(6, 1, 1);
        for x in -16..16 {
            for z in -8..8 {
                floor.insert((x, -1, z), 1);
            }
        }
        let mut world = Physics::new(floor);
        world.materials.insert(1, Stuff::IRON);
        let mut crate_ = Voxels::new();
        for k in 0..8 {
            crate_.insert((k & 1, (k >> 1) & 1, k >> 2), 2);
        }
        let open = world.add(Body::at(crate_.clone(), [-4.0, 0.0, 0.0], false));
        let hidden = world.add(Body::at(crate_, [8.0, 0.0, 0.0], false));
        world.blast([1.0, 1.0, 1.0], 6.0, 600.0);
        assert!(world.bodies[open].vel[0] < -5.0, "not thrown: {:?}", world.bodies[open].vel);
        assert_eq!(world.bodies[hidden].vel, [0.0; 3]);
        assert_eq!(world.bodies[open].voxels.len(), 8, "a crate out of reach broke");
    }

    #[test]
    fn a_shot_off_tower_loses_its_top() {
        let mut floor = Voxels::new();
        for x in -8..24 {
            for z in -8..8 {
                floor.insert((x, -1, z), 9);
            }
        }
        let mut post = Voxels::new();
        for y in 0..10 {
            post.insert((10, y, 0), 1);
        }
        let mut world = Physics::new(floor);
        let id = world.add(Body::at(post, [0.0; 3], true));
        world.shoot(Shot::cannonball([0.0, 4.0, 0.5], [70.0, 0.0, 0.0]));
        run(&mut world, 1.0);
        assert!(world.bodies[id].anchored, "the stump came loose");
        assert!(world.bodies.len() == 2 && !world.bodies[1].anchored, "the top stayed up");
        assert!(world.bodies[1].pos[1] < 5.0);
    }
}
