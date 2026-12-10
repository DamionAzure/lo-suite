//! Things on the ground: buildings, vehicles, gun emplacements and mission objectives,
//! plus the bombs you drop on them.

use super::canvas::{Cam, Canvas};
use super::game::{AirGame, Bullet};
use super::render::Tri;
use super::vec3::{Attitude, Vec3, UP};
use crate::color::Rgb;

pub const MAX_BOMBS: u32 = 8;
const BOMB_GRAVITY: f64 = 38.0;
/// Bombs leave the rack rocket-assisted: this much extra forward speed on top of the plane's own.
pub const BOMB_BOOST: f64 = 55.0;
/// Blast reach (metres) of a bomb along its line of flight, and its sideways/backwards reach.
pub const BOMB_BLAST_FWD: f64 = 95.0;
pub const BOMB_BLAST_SIDE: f64 = 58.0;
/// AA guns cannot depress onto a plane lower than this above the ground.
pub const AA_MIN_AGL: f64 = 5.0;

/// Launch velocity of a bomb dropped from a plane flying along `fwd` at `speed`.
pub fn bomb_velocity(fwd: Vec3, speed: f64) -> Vec3 {
    fwd * (speed + BOMB_BOOST)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroundKind {
    House,
    Hangar,
    Tower,
    /// Mission objective: fuel depot.
    Fuel,
    /// Mission objective: radar station.
    Radar,
    /// Anti-aircraft gun: shoots at planes in range.
    AaGun,
    /// Patrols the land and shoots at low planes.
    Tank,
}

impl GroundKind {
    pub fn name(self) -> &'static str {
        match self {
            GroundKind::House => "HOUSE",
            GroundKind::Hangar => "HANGAR",
            GroundKind::Tower => "TOWER",
            GroundKind::Fuel => "FUEL DEPOT",
            GroundKind::Radar => "RADAR",
            GroundKind::AaGun => "AA GUN",
            GroundKind::Tank => "TANK",
        }
    }
    pub fn max_hp(self) -> f64 {
        match self {
            GroundKind::House => 40.0,
            GroundKind::Hangar => 90.0,
            GroundKind::Tower => 60.0,
            GroundKind::Fuel => 70.0,
            GroundKind::Radar => 80.0,
            GroundKind::AaGun => 60.0,
            GroundKind::Tank => 80.0,
        }
    }
    /// Footprint radius.
    pub fn radius(self) -> f64 {
        match self {
            GroundKind::House => 8.0,
            GroundKind::Hangar => 15.0,
            GroundKind::Tower => 5.0,
            GroundKind::Fuel => 9.0,
            GroundKind::Radar => 7.0,
            GroundKind::AaGun => 5.0,
            GroundKind::Tank => 6.0,
        }
    }
    pub fn height(self) -> f64 {
        match self {
            GroundKind::House => 9.0,
            GroundKind::Hangar => 11.0,
            GroundKind::Tower => 28.0,
            GroundKind::Fuel => 8.0,
            GroundKind::Radar => 12.0,
            GroundKind::AaGun => 5.0,
            GroundKind::Tank => 4.0,
        }
    }
    pub fn score(self) -> u32 {
        match self {
            GroundKind::House => 25,
            GroundKind::Hangar => 60,
            GroundKind::Tower => 40,
            GroundKind::Fuel => 300,
            GroundKind::Radar => 400,
            GroundKind::AaGun => 200,
            GroundKind::Tank => 150,
        }
    }
    /// Must be destroyed to clear the wave.
    pub fn objective(self) -> bool {
        matches!(self, GroundKind::Fuel | GroundKind::Radar)
    }
    /// Missiles can lock onto it.
    pub fn lockable(self) -> bool {
        !matches!(self, GroundKind::House | GroundKind::Hangar | GroundKind::Tower)
    }
    fn weapon(self) -> Option<Weapon> {
        match self {
            GroundKind::AaGun => Some(Weapon { range: 650.0, burst: 6, gap: 0.14, rest: 1.6, spread: 0.05, bias: 0.04, lead_err: 0.3 }),
            GroundKind::Tank => Some(Weapon { range: 450.0, burst: 1, gap: 0.0, rest: 2.4, spread: 0.035, bias: 0.03, lead_err: 0.25 }),
            _ => None,
        }
    }
}

struct Weapon {
    range: f64,
    burst: u32,
    gap: f64,
    rest: f64,
    /// Per-shot aim error, one standard deviation in radians (Gaussian, each axis).
    spread: f64,
    /// Per-burst aim error (the whole burst walks off together), standard deviation in radians.
    bias: f64,
    /// Per-burst error in how far ahead of the target it leads, as a fraction (standard deviation).
    lead_err: f64,
}

#[derive(Clone, Debug)]
pub struct Ground {
    pub id: u32,
    pub kind: GroundKind,
    /// Base of the object, on the terrain.
    pub pos: Vec3,
    pub heading: f64,
    pub hp: f64,
    pub alive: bool,
    /// Belongs to your side: it shoots enemy planes, and your weapons pass it by.
    pub friendly: bool,
    /// Seconds since it was destroyed.
    pub wreck_t: f64,
    fire_cd: f64,
    burst: u32,
    smoke_cd: f64,
    /// This burst's (yaw, pitch, lead) error, rolled when a burst starts.
    aim_err: (f64, f64, f64),
}

impl Ground {
    pub fn centre(&self) -> Vec3 {
        self.pos + UP * (self.kind.height() * 0.5)
    }
    pub fn hit_radius(&self) -> f64 {
        self.kind.radius().max(self.kind.height() * 0.5) + 1.0
    }
}

#[derive(Clone, Debug)]
pub struct Bomb {
    pub pos: Vec3,
    pub vel: Vec3,
}

/// Where a bomb released at `p` with velocity `v` meets the ground.
/// How far `rel` (a point relative to the impact) is from the blast's edge: 0 at the centre, 1 on the edge
/// of the forward-stretched blast ellipse, more outside.
pub fn bomb_blast_distance(rel: Vec3, dir: Vec3, slack: f64) -> f64 {
    let h = Vec3::new(dir.x, dir.y, 0.0);
    let h = if h.len() < 1e-6 { Vec3::new(0.0, 1.0, 0.0) } else { h.norm() };
    let along = rel.x * h.x + rel.y * h.y;
    let across = rel.x * h.y - rel.y * h.x;
    let reach = if along > 0.0 { BOMB_BLAST_FWD } else { BOMB_BLAST_SIDE * 0.6 };
    let a = (along.abs() - slack).max(0.0) / reach;
    let c = (across.abs() - slack).max(0.0) / BOMB_BLAST_SIDE;
    let z = (rel.z.abs() - slack).max(0.0) / BOMB_BLAST_SIDE;
    (a * a + c * c + z * z).sqrt()
}

pub fn ballistic_impact(terrain: &super::terrain::Terrain, mut p: Vec3, mut v: Vec3) -> Option<Vec3> {
    for _ in 0..300 {
        v.z -= BOMB_GRAVITY * 0.05;
        p = p + v * 0.05;
        if p.z < terrain.height(p.x, p.y) {
            return Some(p);
        }
    }
    None
}

impl AirGame {
    pub fn objectives_left(&self) -> usize {
        self.ground.iter().filter(|g| g.alive && g.kind.objective()).count()
    }

    fn add_ground(&mut self, kind: GroundKind, x: f64, y: f64, heading: f64) -> bool {
        let h = self.terrain.height(x, y);
        if h < 1.0 {
            return false;
        }
        let id = self.next_id();
        self.ground.push(Ground { id, kind, pos: Vec3::new(x, y, h), heading, hp: kind.max_hp(), alive: true, friendly: false, wreck_t: 0.0, fire_cd: 1.5, burst: 0, smoke_cd: 0.0, aim_err: (0.0, 0.0, 0.0) });
        true
    }

    /// Put your side's tanks and AA guns on the land behind you (away from the enemy base) when the
    /// world says this is the wave. Returns how many (tanks, guns) found land.
    pub(super) fn spawn_allies(&mut self) -> (u32, u32) {
        let (mut tanks, mut guns) = (0, 0);
        for (w, t, a) in &self.world.allied {
            if *w != 0 && *w == self.wave {
                tanks += t;
                guns += a;
            }
        }
        if tanks + guns == 0 {
            return (0, 0);
        }
        let p = self.player.pos;
        let bases: Vec<Vec3> = self.ground.iter().filter(|g| !g.friendly && g.kind.objective()).map(|g| g.pos).collect();
        let away = if bases.is_empty() {
            Vec3::new(0.0, -1.0, 0.0)
        } else {
            let c = bases.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, b| a + *b) * (1.0 / bases.len() as f64);
            let d = Vec3::new(p.x - c.x, p.y - c.y, 0.0);
            if d.len() < 1.0 { Vec3::new(0.0, -1.0, 0.0) } else { d.norm() }
        };
        let (ax, ay) = (p.x + away.x * 350.0, p.y + away.y * 350.0);
        let mut placed = (0, 0);
        for (kind, want) in [(GroundKind::AaGun, guns), (GroundKind::Tank, tanks)] {
            let mut n = 0;
            for attempt in 0..300 {
                if n >= want {
                    break;
                }
                let a = self.rnd() * std::f64::consts::TAU;
                let r = 50.0 + self.rnd() * (90.0 + attempt as f64 * 5.0);
                let (x, y) = (ax + a.sin() * r, ay + a.cos() * r);
                if self.terrain.height(x, y) < 2.0 || self.ground.iter().any(|g| (g.pos.x - x).hypot(g.pos.y - y) < 25.0) {
                    continue;
                }
                let heading = self.rnd() * std::f64::consts::TAU;
                if self.add_ground(kind, x, y, heading) {
                    self.ground.last_mut().unwrap().friendly = true;
                    n += 1;
                }
            }
            if kind == GroundKind::AaGun {
                placed.1 = n;
            } else {
                placed.0 = n;
            }
        }
        if placed.0 + placed.1 > 0 {
            self.radio(format!("ALLIED GROUND FORCES: {} TANKS, {} AA GUNS", placed.0, placed.1), 3.5);
        }
        placed
    }

    /// Find flat-ish land 500-1000 units from the player and build an enemy base there.
    /// Returns false when the sea is all there is in reach.
    pub fn spawn_base(&mut self) -> bool {
        self.spawn_base_near(None)
    }

    /// Like [`spawn_base`](Self::spawn_base), but with `near` set the base is built 115-330 m from that
    /// point, at least 115 m from every other enemy base (tight, but they never overlap).
    pub fn spawn_base_near(&mut self, near: Option<Vec3>) -> bool {
        let p = self.player.pos;
        let far = near.is_none() && self.world.far_base != 0 && self.world.far_base == self.wave;
        let tries = if near.is_some() { 400 } else if far { 360 } else { 60 };
        for attempt in 0..tries {
            let a = self.rnd() * std::f64::consts::TAU;
            let (cx, cy) = match near {
                Some(h) => {
                    let d = 115.0 + self.rnd() * 215.0;
                    (h.x + a.sin() * d, h.y + a.cos() * d)
                }
                None => {
                    // the fortress of the escort wave sits far out (falls back to the usual range on a small island)
                    let d = if far && attempt < 300 { 2600.0 + self.rnd() * 700.0 } else { 500.0 + self.rnd() * 500.0 };
                    (p.x + a.sin() * d, p.y + a.cos() * d)
                }
            };
            if near.is_some() && self.ground.iter().any(|g| !g.friendly && g.kind.objective() && (g.pos.x - cx).hypot(g.pos.y - cy) < 115.0) {
                continue;
            }
            let h0 = self.terrain.height(cx, cy);
            if !(2.0..30.0).contains(&h0) {
                continue;
            }
            let flat = (0..8).all(|k| {
                let t = k as f64 * std::f64::consts::FRAC_PI_4;
                let h = self.terrain.height(cx + t.sin() * 70.0, cy + t.cos() * 70.0);
                h > 1.5 && (h - h0).abs() < 14.0
            });
            if !flat {
                continue;
            }
            let hd = self.rnd() * std::f64::consts::TAU;
            // the objectives sit in the middle
            let first = if self.rnd() < 0.5 { GroundKind::Radar } else { GroundKind::Fuel };
            let second = if first == GroundKind::Radar { GroundKind::Fuel } else { GroundKind::Radar };
            self.add_ground(first, cx, cy, hd);
            self.add_ground(second, cx + hd.cos() * 26.0, cy - hd.sin() * 26.0, hd);
            // guns ring the objectives
            for k in 0..3 {
                let t = hd + k as f64 * std::f64::consts::TAU / 3.0 + 0.5;
                self.add_ground(GroundKind::AaGun, cx + t.sin() * 48.0, cy + t.cos() * 48.0, t);
            }
            // a few buildings
            let n = 4 + (self.rnd() * 3.0) as usize;
            for k in 0..n {
                let t = hd + 0.9 + k as f64 * 0.95;
                let r = 30.0 + self.rnd() * 25.0;
                let kind = match k % 3 {
                    0 => GroundKind::House,
                    1 => GroundKind::Hangar,
                    _ => GroundKind::Tower,
                };
                self.add_ground(kind, cx + t.sin() * r, cy + t.cos() * r, t + 1.57);
            }
            // tanks patrol outside
            for k in 0..1 + (self.wave > 3) as usize {
                let t = hd + 2.0 + k as f64 * 3.0;
                self.add_ground(GroundKind::Tank, cx + t.sin() * 85.0, cy + t.cos() * 85.0, t);
            }
            return true;
        }
        false
    }

    pub(super) fn update_ground(&mut self, dt: f64) {
        let player = self.player.pos;
        let alive_player = !self.is_dead();
        let pvel = self.player.att.fwd * self.player.speed;
        let wings: Vec<(Vec3, Vec3)> = self.wingmen.iter().map(|w| (w.pos, w.att.fwd * w.speed)).collect();
        let foes: Vec<(Vec3, Vec3)> = self.enemies.iter().map(|e| (e.pos, e.att.fwd * e.speed)).collect();
        // what your own tanks shell when no enemy plane is in reach: the enemy's ground forces and base
        let enemy_ground: Vec<Vec3> = self.ground.iter().filter(|g| g.alive && !g.friendly).map(|g| g.centre()).collect();
        let mut shots: Vec<Bullet> = vec![];
        let mut smokes: Vec<Vec3> = vec![];
        // five Gaussian draws per object: shot yaw/pitch, then burst yaw/pitch/lead
        let spread_k = self.world.ground_spread;
        let mut jitter: Vec<f64> = vec![];
        for _ in 0..self.ground.len() * 5 {
            jitter.push(self.gauss());
        }
        for (i, g) in self.ground.iter_mut().enumerate() {
            if !g.alive {
                g.wreck_t += dt;
                g.smoke_cd -= dt;
                if g.wreck_t < 12.0 && g.smoke_cd <= 0.0 {
                    g.smoke_cd = 0.25;
                    smokes.push(g.pos + UP * 3.0);
                }
                continue;
            }
            if g.kind == GroundKind::Tank {
                let step = g.heading;
                let (nx, ny) = (g.pos.x + step.sin() * 5.0 * dt, g.pos.y + step.cos() * 5.0 * dt);
                let (ax, ay) = (g.pos.x + step.sin() * 25.0, g.pos.y + step.cos() * 25.0);
                if self.terrain.height(ax, ay) < 1.5 {
                    g.heading += 1.5 * dt * 2.0;
                } else {
                    g.pos.x = nx;
                    g.pos.y = ny;
                    g.pos.z = self.terrain.height(nx, ny);
                }
            }
            let Some(w) = g.kind.weapon() else { continue };
            g.fire_cd -= dt;
            // the nearest friendly plane in range, you first on a tie
            let mut tgt: Option<(Vec3, Vec3)> = None;
            let mut best = w.range;
            let aa = g.kind == GroundKind::AaGun;
            let too_low = |p: &Vec3| aa && p.z - self.terrain.height(p.x, p.y) < AA_MIN_AGL;
            if g.friendly {
                // your own guns and tanks shoot the nearest enemy plane
                for (ep, ev) in &foes {
                    if too_low(ep) {
                        continue;
                    }
                    let d = (*ep - g.pos).len();
                    if d < best {
                        best = d;
                        tgt = Some((*ep, *ev));
                    }
                }
                if tgt.is_none() && g.kind == GroundKind::Tank {
                    for cp in &enemy_ground {
                        let d = (*cp - g.pos).len();
                        if d < best {
                            best = d;
                            tgt = Some((*cp, Vec3::new(0.0, 0.0, 0.0)));
                        }
                    }
                }
            } else {
                if alive_player && !too_low(&player) {
                    let d = (player - g.pos).len();
                    if d < best {
                        best = d;
                        tgt = Some((player, pvel));
                    }
                }
                for (wp, wv) in &wings {
                    if too_low(wp) {
                        continue;
                    }
                    let d = (*wp - g.pos).len() * 0.7; // wingmen draw fire
                    if d < best {
                        best = d;
                        tgt = Some((*wp, *wv));
                    }
                }
            }
            let Some((tp, tv)) = tgt else { continue };
            // tanks only bother with low targets
            if g.kind == GroundKind::Tank && tp.z - g.pos.z > 170.0 {
                continue;
            }
            if g.fire_cd <= 0.0 {
                let muzzle = g.pos + UP * (g.kind.height() + 1.0);
                let d = (tp - muzzle).len();
                if g.burst == 0 {
                    g.aim_err = (jitter[i * 5 + 2] * w.bias * spread_k, jitter[i * 5 + 3] * w.bias * spread_k, jitter[i * 5 + 4] * w.lead_err * spread_k);
                }
                let lead = tp + tv * ((d / 380.0) * (1.0 + g.aim_err.2)).clamp(0.0, 1.8);
                let sp = jitter[i * 5] * w.spread * spread_k + g.aim_err.0;
                let sq = jitter[i * 5 + 1] * w.spread * spread_k + g.aim_err.1;
                let mut dir = (lead - muzzle).norm();
                let right = dir.cross(UP).norm();
                dir = (dir + right * sp + UP * sq).norm();
                shots.push(Bullet { pos: muzzle, vel: dir * 380.0, life: 2.2, friendly: g.friendly });
                g.burst += 1;
                g.fire_cd = w.gap;
                if g.burst >= w.burst {
                    g.burst = 0;
                    g.fire_cd = w.rest;
                }
            }
        }
        self.bullets.extend(shots);
        for p in smokes {
            self.smoke_at(p, 6.0);
        }
        self.reap_ground();
    }

    /// Announce and score everything that was just destroyed.
    pub(super) fn reap_ground(&mut self) {
        let mut done: Vec<(Vec3, GroundKind, bool)> = vec![];
        for g in self.ground.iter_mut() {
            if g.alive && g.hp <= 0.0 {
                g.alive = false;
                g.wreck_t = 0.0;
                done.push((g.pos + UP * 3.0, g.kind, g.friendly));
            }
        }
        for (p, k, ours) in done {
            self.boom(p, 8.0 + k.radius());
            if !ours {
                self.score += k.score() * self.wave.max(1);
            }
            if !self.is_dead() {
                let msg = if ours {
                    format!("ALLIED {} LOST", k.name())
                } else if k.objective() {
                    format!("{} DESTROYED", k.name())
                } else {
                    format!("{} DOWN", k.name())
                };
                self.say(msg, if k.objective() { 2.5 } else { 1.0 });
            }
        }
        if let Some((id, _)) = self.lock {
            if !self.enemies.iter().any(|e| e.id == id) && !self.ground.iter().any(|g| g.id == id && g.alive) {
                self.lock = None;
            }
        }
    }

    /// A bomb blast that throws its force along the line of flight: it reaches `BOMB_BLAST_FWD` metres ahead of the
    /// impact (and a little behind), `BOMB_BLAST_SIDE` to the sides. `dir` is the bomb's horizontal heading.
    pub fn blast_ground_forward(&mut self, at: Vec3, dir: Vec3, damage: f64) {
        for g in self.ground.iter_mut().filter(|g| g.alive && !g.friendly) {
            let rel = g.centre() - at;
            let d = bomb_blast_distance(rel, dir, g.kind.radius() * 0.5);
            if d < 1.0 {
                g.hp -= damage * (1.0 - 0.6 * d);
            }
        }
    }

    pub fn blast_ground(&mut self, at: Vec3, radius: f64, damage: f64) {
        for g in self.ground.iter_mut().filter(|g| g.alive && !g.friendly) {
            let d = ((g.centre() - at).len() - g.kind.radius() * 0.5).max(0.0);
            if d < radius {
                g.hp -= damage * (1.0 - 0.6 * d / radius);
            }
        }
    }

    pub(super) fn drop_bomb(&mut self) {
        if self.bombs_left == 0 {
            return;
        }
        self.bombs_left -= 1;
        let a = &self.player.att;
        self.bombs.push(Bomb { pos: self.player.pos - a.up * 2.0, vel: bomb_velocity(a.fwd, self.player.speed) });
        self.sfx(super::sound::Sfx::Bomb);
    }

    pub(super) fn update_bombs(&mut self, dt: f64) {
        let mut bombs = std::mem::take(&mut self.bombs);
        let mut blasts: Vec<(Vec3, Vec3)> = vec![];
        bombs.retain_mut(|b| {
            b.vel.z -= BOMB_GRAVITY * dt;
            b.pos = b.pos + b.vel * dt;
            let hit = b.pos.z < self.terrain.height(b.pos.x, b.pos.y)
                || self.ground.iter().any(|g| g.alive && !g.friendly && (g.centre() - b.pos).len() < g.hit_radius());
            if hit {
                blasts.push((b.pos, b.vel));
            }
            !hit
        });
        self.bombs = bombs;
        for (p, v) in blasts {
            self.boom(p, 34.0);
            // the fireball rolls on along the line of flight
            let dir = Vec3::new(v.x, v.y, 0.0);
            let dir = if dir.len() < 1e-6 { dir } else { dir.norm() };
            self.boom(p + dir * 28.0, 26.0);
            self.boom(p + dir * 56.0, 18.0);
            self.blast_ground_forward(p, dir, 260.0);
            for e in self.enemies.iter_mut() {
                let d = bomb_blast_distance(e.pos - p, dir, 0.0);
                if d < 0.6 {
                    e.hp -= 100.0 + 120.0 * (1.0 - d / 0.6);
                }
            }
        }
        self.reap_ground();
        self.reap_public();
    }

    /// Where a bomb dropped right now would land (for the bomb sight).
    pub fn bomb_impact(&self) -> Option<Vec3> {
        ballistic_impact(&self.terrain, self.player.pos, bomb_velocity(self.player.att.fwd, self.player.speed))
    }

    /// Would a plane at `p` fly into a building or vehicle?
    pub fn hits_ground(&self, p: Vec3) -> bool {
        self.ground.iter().any(|g| {
            g.alive && {
                let (dx, dy) = (p.x - g.pos.x, p.y - g.pos.y);
                (dx * dx + dy * dy).sqrt() < g.kind.radius() + 1.0 && p.z < g.pos.z + g.kind.height() + 1.0
            }
        })
    }

    /// Spawn this wave's bases (called when a wave starts).
    pub(super) fn start_ground(&mut self) {
        // the enemy's bases are rebuilt every wave; your own surviving tanks and guns stay
        self.ground.retain(|g| g.friendly && g.alive);
        self.bombs.clear();
        let from = self.world.ground_from;
        if from == 0 || self.wave < from {
            return;
        }
        let n = self.world.bases.iter().find(|b| b.0 == self.wave).map(|b| b.1).unwrap_or(if self.wave >= from + 4 { 2 } else { 1 });
        let mut built = 0;
        let clustered = self.world.base_clusters.contains(&self.wave);
        let mut hub: Option<Vec3> = None;
        for _ in 0..n {
            let at = self.ground.len();
            let ok = match hub {
                // every base after the first hugs the first one
                Some(h) if clustered => self.spawn_base_near(Some(h)) || self.spawn_base(),
                _ => self.spawn_base(),
            };
            if ok {
                built += 1;
                if hub.is_none() {
                    hub = Some(self.ground[at].pos);
                }
            }
        }
        if built > 0 && self.world.far_base == self.wave {
            // the fortress: a ring of extra AA guns around the hub
            if let Some(h) = hub {
                for k in 0..8 {
                    let t = 0.2 + k as f64 * std::f64::consts::TAU / 8.0;
                    let (x, y) = (h.x + t.sin() * 100.0, h.y + t.cos() * 100.0);
                    if self.terrain.height(x, y) > 1.5 {
                        self.add_ground(GroundKind::AaGun, x, y, t);
                    }
                }
            }
        }
        if built > 0 {
            self.say("DESTROY THE BASE".to_string(), 3.5);
        }
    }

    pub(super) fn ground_wave_cleared(&self) -> bool {
        self.objectives_left() == 0
    }

    #[cfg(test)]
    pub(super) fn hp_total_player(&self) -> f64 {
        self.player.hp
    }

    pub(super) fn reload_bombs(&mut self) {
        self.bombs_left = (self.bombs_left + 3).min(MAX_BOMBS).max(self.bombs_left);
    }

    // ------------------------------------------------------------ drawing

    pub(super) fn draw_ground(&self, cv: &mut Canvas, cam: &Cam) {
        for g in &self.ground {
            let d = (g.pos - cam.pos).len();
            if d > super::render::FAR + 100.0 || (g.pos - cam.pos).dot(cam.fwd) < -50.0 {
                continue;
            }
            let heading = if g.alive && g.kind == GroundKind::Radar { self.time * 0.9 } else { g.heading };
            let att = Attitude::level(heading);
            let mesh = if g.alive { ground_mesh(g.kind) } else { wreck_mesh(g.kind) };
            self.draw_mesh(cv, cam, &mesh, g.pos, &att, 1.0);
            if g.alive && g.friendly {
                // a cyan beacon over your own units so they are never mistaken for the enemy's
                cv.disc(cam, g.pos + UP * (g.kind.height() + 5.0), 2.2, Rgb(90, 220, 255), 0.9);
            }
        }
        for b in &self.bombs {
            cv.disc(cam, b.pos, 1.0, Rgb(40, 40, 46), 1.0);
            cv.disc(cam, b.pos + UP * 1.6, 0.7, Rgb(255, 160, 60), 0.8);
        }
    }

}

// ------------------------------------------------------------------ meshes

fn quad(t: &mut Vec<Tri>, a: Vec3, b: Vec3, c: Vec3, d: Vec3, col: Rgb) {
    t.push(Tri { v: [a, b, c], c: col });
    t.push(Tri { v: [a, c, d], c: col });
}

/// Axis-aligned box centred on (cx, cy), from z0 up by h.
fn boxm(t: &mut Vec<Tri>, cx: f64, cy: f64, z0: f64, w: f64, l: f64, h: f64, col: Rgb) {
    let (x0, x1, y0, y1, z1) = (cx - w / 2.0, cx + w / 2.0, cy - l / 2.0, cy + l / 2.0, z0 + h);
    let v = Vec3::new;
    let shade = |k: f32| col.scale(k);
    quad(t, v(x0, y1, z0), v(x1, y1, z0), v(x1, y1, z1), v(x0, y1, z1), shade(0.95));
    quad(t, v(x1, y0, z0), v(x0, y0, z0), v(x0, y0, z1), v(x1, y0, z1), shade(0.7));
    quad(t, v(x1, y1, z0), v(x1, y0, z0), v(x1, y0, z1), v(x1, y1, z1), shade(0.85));
    quad(t, v(x0, y0, z0), v(x0, y1, z0), v(x0, y1, z1), v(x0, y0, z1), shade(0.78));
    quad(t, v(x0, y0, z1), v(x0, y1, z1), v(x1, y1, z1), v(x1, y0, z1), col);
}

fn roof(t: &mut Vec<Tri>, cx: f64, cy: f64, z0: f64, w: f64, l: f64, h: f64, col: Rgb) {
    let v = Vec3::new;
    let (x0, x1, y0, y1) = (cx - w / 2.0, cx + w / 2.0, cy - l / 2.0, cy + l / 2.0);
    let top = v(cx, cy, z0 + h);
    t.push(Tri { v: [v(x0, y0, z0), v(x1, y0, z0), top], c: col.scale(0.8) });
    t.push(Tri { v: [v(x1, y0, z0), v(x1, y1, z0), top], c: col });
    t.push(Tri { v: [v(x1, y1, z0), v(x0, y1, z0), top], c: col.scale(0.9) });
    t.push(Tri { v: [v(x0, y1, z0), v(x0, y0, z0), top], c: col.scale(0.7) });
}

fn prism(t: &mut Vec<Tri>, cx: f64, cy: f64, z0: f64, r: f64, h: f64, n: usize, col: Rgb) {
    let v = Vec3::new;
    for k in 0..n {
        let (a0, a1) = (k as f64 / n as f64 * std::f64::consts::TAU, (k + 1) as f64 / n as f64 * std::f64::consts::TAU);
        let (p0, p1) = ((cx + a0.cos() * r, cy + a0.sin() * r), (cx + a1.cos() * r, cy + a1.sin() * r));
        let shade = 0.75 + 0.25 * ((a0 + a1) * 0.5).cos();
        quad(t, v(p0.0, p0.1, z0), v(p1.0, p1.1, z0), v(p1.0, p1.1, z0 + h), v(p0.0, p0.1, z0 + h), col.scale(shade as f32));
        t.push(Tri { v: [v(cx, cy, z0 + h), v(p0.0, p0.1, z0 + h), v(p1.0, p1.1, z0 + h)], c: col });
    }
}

/// A thin square tube between two points (gun barrels, masts).
fn strut(t: &mut Vec<Tri>, a: Vec3, b: Vec3, w: f64, col: Rgb) {
    let v = Vec3::new;
    t.push(Tri { v: [a + v(w, 0.0, 0.0), a - v(w, 0.0, 0.0), b], c: col });
    t.push(Tri { v: [a + v(0.0, 0.0, w), a - v(0.0, 0.0, w), b], c: col.scale(0.85) });
}

pub fn ground_mesh(kind: GroundKind) -> Vec<Tri> {
    let mut t = vec![];
    let v = Vec3::new;
    match kind {
        GroundKind::House => {
            boxm(&mut t, 0.0, 0.0, 0.0, 10.0, 13.0, 6.0, Rgb(214, 198, 170));
            roof(&mut t, 0.0, 0.0, 6.0, 11.0, 14.0, 3.5, Rgb(168, 62, 50));
        }
        GroundKind::Hangar => {
            boxm(&mut t, 0.0, 0.0, 0.0, 20.0, 28.0, 7.0, Rgb(150, 156, 162));
            roof(&mut t, 0.0, 0.0, 7.0, 21.0, 29.0, 4.0, Rgb(104, 112, 120));
        }
        GroundKind::Tower => {
            boxm(&mut t, 0.0, 0.0, 0.0, 4.0, 4.0, 20.0, Rgb(184, 184, 190));
            boxm(&mut t, 0.0, 0.0, 20.0, 8.0, 8.0, 5.0, Rgb(70, 94, 120));
            roof(&mut t, 0.0, 0.0, 25.0, 9.0, 9.0, 3.0, Rgb(210, 56, 50));
        }
        GroundKind::Fuel => {
            prism(&mut t, 0.0, 0.0, 0.0, 8.0, 8.0, 8, Rgb(224, 226, 230));
            prism(&mut t, 0.0, 0.0, 3.0, 8.3, 2.0, 8, Rgb(208, 62, 50));
        }
        GroundKind::Radar => {
            boxm(&mut t, 0.0, 0.0, 0.0, 7.0, 7.0, 3.0, Rgb(92, 98, 106));
            boxm(&mut t, 0.0, 0.0, 3.0, 1.6, 1.6, 6.0, Rgb(140, 144, 150));
            // the dish: a tilted fan, off-centre so it sweeps as the whole mesh turns
            let c = v(0.0, 2.2, 10.0);
            for k in 0..8 {
                let (a0, a1) = (k as f64 / 8.0 * std::f64::consts::TAU, (k + 1) as f64 / 8.0 * std::f64::consts::TAU);
                let p = |a: f64| v(a.cos() * 5.0, 2.2 + a.sin() * 2.0, 10.0 + a.sin() * 3.6);
                t.push(Tri { v: [c, p(a0), p(a1)], c: Rgb(225, 228, 232).scale(0.8 + 0.2 * a0.cos() as f32) });
            }
            t.push(Tri { v: [v(0.0, 0.0, 9.0), v(0.0, 2.2, 10.0), v(0.3, 2.0, 9.6)], c: Rgb(120, 124, 130) });
            t.push(Tri { v: [v(-1.0, 0.0, 12.5), v(1.0, 0.0, 12.5), v(0.0, 0.0, 14.0)], c: Rgb(220, 60, 50) });
        }
        GroundKind::AaGun => {
            boxm(&mut t, 0.0, 0.0, 0.0, 6.0, 6.0, 1.8, Rgb(86, 96, 74));
            boxm(&mut t, 0.0, 0.0, 1.8, 3.2, 3.6, 1.8, Rgb(72, 84, 62));
            for s in [-0.9, 0.9] {
                strut(&mut t, v(s, 1.0, 3.0), v(s, 4.6, 6.4), 0.35, Rgb(40, 44, 40));
            }
        }
        GroundKind::Tank => {
            boxm(&mut t, 0.0, 0.0, 0.0, 6.0, 10.0, 2.0, Rgb(92, 106, 74));
            boxm(&mut t, 0.0, -0.6, 2.0, 3.8, 4.2, 1.6, Rgb(80, 94, 64));
            strut(&mut t, v(0.0, 1.4, 2.9), v(0.0, 7.6, 3.3), 0.4, Rgb(50, 56, 46));
        }
    }
    t
}

fn wreck_mesh(kind: GroundKind) -> Vec<Tri> {
    let mut t = vec![];
    let r = kind.radius();
    boxm(&mut t, 0.0, 0.0, 0.0, r * 1.5, r * 1.7, 1.4, Rgb(46, 42, 40));
    boxm(&mut t, r * 0.2, -r * 0.1, 1.4, r * 0.7, r * 0.8, 1.0, Rgb(30, 28, 28));
    t
}


#[cfg(test)]
mod tests {
    use super::super::game::{AirInput, AirWorld, Fate, Phase};
    use super::*;

    fn world() -> AirWorld {
        AirWorld::new("t").wave(1, 0).wave(1, 0).bombs(4).ground_from(1)
    }

    /// A game on wave 1 with a base spawned, bandits removed so only the ground matters.
    fn base_game() -> AirGame {
        let mut g = AirGame::new(world());
        for _ in 0..180 {
            g.step(0.02, &AirInput::default());
        }
        g.enemies.clear();
        g
    }

    fn run(g: &mut AirGame, secs: f64, inp: AirInput) {
        for _ in 0..(secs / 0.02) as usize {
            g.step(0.02, &inp);
        }
    }

    #[test]
    fn a_base_has_objectives_guns_buildings_and_is_on_land() {
        let g = base_game();
        let count = |k: GroundKind| g.ground.iter().filter(|x| x.kind == k).count();
        assert_eq!(count(GroundKind::Radar), 1);
        assert_eq!(count(GroundKind::Fuel), 1);
        assert_eq!(count(GroundKind::AaGun), 3);
        assert!(g.ground.iter().filter(|x| !x.kind.lockable()).count() >= 4, "buildings");
        assert!(g.ground.iter().all(|x| x.pos.z >= 1.0 && (x.pos.z - g.terrain.height(x.pos.x, x.pos.y)).abs() < 1e-6));
        assert_eq!(g.objectives_left(), 2);
    }

    #[test]
    fn same_seed_same_base_and_no_ground_when_disabled() {
        let (a, b) = (base_game(), base_game());
        assert_eq!(a.ground.len(), b.ground.len());
        assert_eq!(a.ground[0].pos, b.ground[0].pos);
        let mut g = AirGame::new(AirWorld::new("t").wave(1, 0));
        run(&mut g, 4.0, AirInput::default());
        assert!(g.ground.is_empty());
    }

    #[test]
    fn guns_destroy_a_building_and_score() {
        let mut g = base_game();
        let h = g.ground.iter().find(|x| x.kind == GroundKind::House).unwrap().clone();
        g.ground.retain(|x| x.id == h.id || x.kind.objective());
        g.wingmen.clear();
        // hold the plane 250 units out and a little above, aimed at the house
        let mut spot = h.centre() + Vec3::new(0.0, -250.0, 0.0);
        spot.z = (h.centre().z + 6.0).max(g.terrain.height(spot.x, spot.y) + 25.0);
        let drop = spot.z - h.centre().z;
        let aim = |g: &mut AirGame| {
            g.player.pos = spot;
            g.player.att = Attitude::level(0.0);
            g.player.att.pitch(-drop.atan2(250.0));
        };
        let s0 = g.score;
        for _ in 0..200 {
            aim(&mut g);
            g.step(0.02, &AirInput { fire: true, ..Default::default() });
            if !g.ground.iter().find(|x| x.id == h.id).unwrap().alive {
                break;
            }
        }
        let now = g.ground.iter().find(|x| x.id == h.id).unwrap();
        assert!(!now.alive, "house still standing, hp {}", now.hp);
        assert!(g.score > s0);
    }

    #[test]
    fn a_bomb_falls_and_destroys_what_it_lands_on_but_not_far_things() {
        let mut g = base_game();
        let id = g.ground.iter().find(|x| x.kind == GroundKind::Hangar).unwrap().id;
        let (hp, c) = {
            let h = g.ground.iter().find(|x| x.id == id).unwrap();
            (h.hp, h.centre())
        };
        g.ground.iter_mut().for_each(|x| if x.id != id { x.pos = x.pos + Vec3::new(0.0, 0.0, 0.0) });
        // fly in level, 120 up, and release when the sight sits on the hangar
        g.wingmen.clear();
        g.player.att = Attitude::level(0.0);
        g.player.speed = 65.0;
        g.player.throttle = 0.5;
        let mut dropped = false;
        'out: for _ in 0..60 {
            g.player.pos = Vec3::new(c.x, c.y - 900.0, c.z + 120.0);
            for _ in 0..1200 {
                g.player.pos.z = c.z + 120.0;
                g.step(0.02, &AirInput { bomb: !dropped && g.bomb_impact().is_some_and(|p| (p - c).len() < 30.0 && p.y < c.y), ..Default::default() });
                if g.bombs_left < 4 {
                    dropped = true;
                }
                if dropped && g.bombs.is_empty() {
                    break 'out;
                }
            }
            break;
        }
        assert!(dropped, "never lined up");
        let h = g.ground.iter().find(|x| x.id == id).unwrap();
        assert!(h.hp < hp, "the bomb did nothing: {} vs {hp}", h.hp);
        // (a base wiped out by the blast ends the wave and rearms you)
        assert!(g.bombs_left == 3 || g.objectives_left() == 0, "bombs left {}", g.bombs_left);
    }

    #[test]
    fn bomb_blast_reaches_further_ahead_than_to_the_sides_or_back() {
        let dir = Vec3::new(0.0, 1.0, 0.0);
        let at = |x: f64, y: f64| bomb_blast_distance(Vec3::new(x, y, 0.0), dir, 0.0);
        assert!(at(0.0, 80.0) < 1.0, "80 m ahead is inside: {}", at(0.0, 80.0));
        assert!(at(80.0, 0.0) > 1.0, "80 m to the side is outside");
        assert!(at(0.0, -50.0) > 1.0, "50 m behind is outside");
        assert!(at(0.0, 0.0) == 0.0 && at(0.0, 20.0) < at(0.0, 60.0));
        // the old blast was a 34 m ball: this one clearly covers more
        assert!(BOMB_BLAST_FWD > 34.0 * 2.0 && BOMB_BLAST_SIDE > 34.0);
    }

    #[test]
    fn bombs_are_tossed_forward_and_the_sight_knows() {
        let mut g = base_game();
        g.ground.clear();
        g.player.pos = Vec3::new(0.0, 0.0, 150.0);
        g.player.att = Attitude::level(0.0);
        g.player.speed = 65.0;
        let sight = g.bomb_impact().unwrap();
        // plain release at plane speed would fall short of the boosted bomb
        let plain = ballistic_impact(&g.terrain, g.player.pos, g.player.att.fwd * 65.0).unwrap();
        assert!(sight.y > plain.y + 40.0, "sight {} plain {}", sight.y, plain.y);
        g.drop_bomb();
        assert!((g.bombs[0].vel.y - (65.0 + BOMB_BOOST)).abs() < 1e-9);
    }

    #[test]
    fn a_bomb_hurts_a_target_ahead_of_the_impact_but_not_one_behind_it() {
        let mut g = base_game();
        let ids: Vec<u32> = g.ground.iter().filter(|x| x.kind == GroundKind::Hangar || x.kind == GroundKind::House).map(|x| x.id).take(2).collect();
        assert_eq!(ids.len(), 2);
        let at = Vec3::new(5000.0, 5000.0, 10.0);
        for (k, id) in ids.iter().enumerate() {
            let gr = g.ground.iter_mut().find(|x| x.id == *id).unwrap();
            gr.pos = Vec3::new(at.x, at.y + if k == 0 { 75.0 } else { -75.0 }, 10.0); // 75 m ahead / behind
            gr.hp = gr.kind.max_hp();
        }
        g.blast_ground_forward(at, Vec3::new(0.0, 1.0, 0.0), 260.0);
        let (ahead, behind) = (g.ground.iter().find(|x| x.id == ids[0]).unwrap(), g.ground.iter().find(|x| x.id == ids[1]).unwrap());
        assert!(ahead.hp < ahead.kind.max_hp(), "target ahead untouched");
        assert_eq!(behind.hp, behind.kind.max_hp(), "target behind should be outside the blast");
    }

    #[test]
    fn allied_tanks_shell_the_enemy_base_when_no_planes_are_near() {
        let mut g = base_game();
        g.wingmen.clear();
        g.enemies.clear();
        g.bullets.clear();
        g.phase = Phase::Intermission(99.0);
        let tgt = g.ground.iter().find(|x| x.kind == GroundKind::Radar).unwrap().clone();
        g.ground.retain(|x| x.id == tgt.id);
        let (x, y) = (tgt.pos.x + 150.0, tgt.pos.y);
        let h = g.terrain.height(x, y);
        g.ground.push(Ground { id: 9999, kind: GroundKind::Tank, pos: Vec3::new(x, y, h), heading: 0.0, hp: 100.0, alive: true, friendly: true, wreck_t: 0.0, fire_cd: 0.0, burst: 0, smoke_cd: 0.0, aim_err: (0.0, 0.0, 0.0) });
        g.player.pos = Vec3::new(tgt.pos.x, tgt.pos.y - 3000.0, 400.0);
        let mut shots = 0;
        for _ in 0..300 {
            g.player.hp = 1e9;
            g.step(0.02, &AirInput::default());
            shots += g.bullets.iter().filter(|b| b.friendly).count();
        }
        assert!(shots > 0, "the allied tank never fired");
    }

    #[test]
    fn aa_guns_cannot_fire_at_a_plane_hugging_the_ground() {
        let mut g = base_game();
        g.wingmen.clear();
        g.enemies.clear();
        g.bullets.clear();
        g.phase = Phase::Intermission(99.0);
        let gun = g.ground.iter().find(|x| x.kind == GroundKind::AaGun).unwrap().clone();
        g.ground.retain(|x| x.id == gun.id);
        let spot = Vec3::new(gun.pos.x, gun.pos.y + 250.0, 0.0);
        let mut fired = |agl: f64| {
            let mut n = 0;
            for _ in 0..200 {
                g.player.pos = Vec3::new(spot.x, spot.y, g.terrain.height(spot.x, spot.y) + agl);
                g.player.hp = 1e9;
                g.fate = Fate::Alive;
                g.bullets.clear();
                g.step(0.02, &AirInput::default());
                n += g.bullets.iter().filter(|b| !b.friendly).count();
            }
            n
        };
        assert!(fired(25.0) > 0, "should shoot at a plane 25 m up");
        assert_eq!(fired(3.0), 0, "must not shoot at a plane 3 m above the ground");
    }

    #[test]
    fn bomb_sight_matches_where_the_bomb_actually_lands() {
        let mut g = base_game();
        g.ground.clear();
        g.player.pos = Vec3::new(0.0, 0.0, 150.0);
        g.player.att = Attitude::level(0.0);
        let sight = g.bomb_impact().unwrap();
        g.drop_bomb();
        for _ in 0..600 {
            g.update_bombs(0.02);
            if g.bombs.is_empty() {
                break;
            }
        }
        assert!(g.bombs.is_empty());
        // the bomb went off near the predicted spot: its crater smoke/boom is there
        let boom = g.fx.iter().find(|f| f.kind == super::super::game::FxKind::Boom).map(|f| f.pos).unwrap();
        assert!((boom - sight).len() < 15.0, "sight {sight:?} boom {boom:?}");
    }

    #[test]
    fn aa_guns_shoot_at_you_and_only_when_you_are_in_range() {
        let mut g = base_game();
        g.wingmen.clear();
        let gun = g.ground.iter().find(|x| x.kind == GroundKind::AaGun).unwrap().pos;
        g.player.pos = gun + Vec3::new(0.0, -2000.0, 150.0);
        run(&mut g, 2.0, AirInput::default());
        assert!(g.bullets.iter().all(|b| b.friendly), "no fire at 2 km");
        g.player.pos = gun + Vec3::new(200.0, 0.0, 120.0);
        g.player.att = Attitude::level(0.0);
        let mut fired = false;
        for _ in 0..200 {
            g.step(0.02, &AirInput::default());
            g.player.pos = gun + Vec3::new(200.0, -100.0, 120.0);
            fired |= g.bullets.iter().any(|b| !b.friendly);
        }
        assert!(fired, "the AA gun held fire");
    }

    #[test]
    fn wave_needs_the_objectives_not_just_the_bandits() {
        let mut g = base_game();
        g.wingmen.clear();
        g.player.pos = Vec3::new(0.0, 0.0, 400.0);
        run(&mut g, 0.1, AirInput::default());
        assert!(g.phase == Phase::Fighting, "bandits are gone but the base stands");
        for x in g.ground.iter_mut().filter(|x| x.kind.objective()) {
            x.hp = 0.0;
        }
        g.player.pos = Vec3::new(0.0, 0.0, 400.0);
        g.step(0.02, &AirInput::default());
        g.player.pos = Vec3::new(0.0, 0.0, 400.0);
        g.step(0.02, &AirInput::default());
        assert!(matches!(g.phase, Phase::Intermission(_)), "{:?}", g.phase);
        assert!(g.bombs_left >= 3);
    }

    #[test]
    fn gauss_is_standard_normal() {
        let mut g = base_game();
        let v: Vec<f64> = (0..20000).map(|_| g.gauss()).collect();
        let m = v.iter().sum::<f64>() / v.len() as f64;
        let sd = (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
        let within = v.iter().filter(|x| x.abs() < 1.0).count() as f64 / v.len() as f64;
        assert!(m.abs() < 0.03 && (sd - 1.0).abs() < 0.03, "mean {m} sd {sd}");
        assert!((within - 0.683).abs() < 0.02, "{within}");
    }

    /// Angular error (radians) of every bullet the AA guns fire at a stationary player.
    fn aa_errors(spread: f64) -> Vec<f64> {
        let mut g = AirGame::new(world().ground_spread(spread));
        for _ in 0..180 {
            g.step(0.02, &AirInput::default());
        }
        g.enemies.clear();
        g.wingmen.clear();
        g.bullets.clear();
        let gun = g.ground.iter().find(|x| x.kind == GroundKind::AaGun).unwrap().clone();
        g.ground.retain(|x| x.id == gun.id || x.kind == GroundKind::Radar); // radar keeps the wave from ending
        let target = gun.pos + Vec3::new(0.0, 300.0, 120.0);
        let mut errs = vec![];
        for _ in 0..8000 {
            g.player.pos = target;
            g.player.speed = 0.0;
            g.player.hp = 1e9;
            g.fate = Fate::Alive;
            g.bullets.clear();
            g.step(0.02, &AirInput::default());
            g.player.pos = target;
            let muzzle = gun.pos + Vec3::new(0.0, 0.0, gun.kind.height() + 1.0);
            for b in g.bullets.iter().filter(|b| !b.friendly) {
                let ideal = (target - muzzle).norm();
                errs.push(b.vel.norm().dot(ideal).clamp(-1.0, 1.0).acos());
            }
        }
        errs
    }

    #[test]
    fn aa_aim_error_is_gaussian_and_scalable() {
        let mean = |v: &[f64]| {
            let mut s = v.to_vec();
            s.sort_by(|a, b| a.total_cmp(b));
            s[s.len() / 2] // median: robust to the odd frame where the test plane teleports
        };
        let normal = aa_errors(1.0);
        let perfect = aa_errors(0.0);
        let wild = aa_errors(2.0);
        assert!(normal.len() > 60, "{} shots", normal.len());
        assert!(mean(&perfect) < 0.08, "perfect aim: {}", mean(&perfect)); // only the lead on a moving target
        assert!(mean(&normal) > mean(&perfect) + 0.03, "{} vs {}", mean(&normal), mean(&perfect));
        assert!(mean(&wild) > mean(&normal) * 1.3, "{} vs {}", mean(&wild), mean(&normal));
        // some shots are close, some are way off: it is a spread, not a fixed offset
        let (lo, hi) = (normal.iter().cloned().fold(9.0, f64::min), normal.iter().cloned().fold(0.0, f64::max));
        assert!(hi > lo * 4.0, "{lo}..{hi}");
    }

    #[test]
    fn ground_missiles_are_spent_first_on_ground_locks_and_never_on_air_targets() {
        let mut g = base_game();
        g.wingmen.clear();
        g.gmissiles_left = 2;
        let tgt = g.ground.iter().find(|x| x.kind == GroundKind::Radar).unwrap().clone();
        g.ground.retain(|x| x.id == tgt.id);
        let dir = Vec3::new(0.0, 1.0, 0.0);
        let place = |g: &mut AirGame| g.player.pos = tgt.centre() - dir * 500.0 + Vec3::new(0.0, 0.0, 120.0);
        place(&mut g);
        g.player.att = Attitude::level(0.0);
        g.player.att.pitch(-(120.0f64 - tgt.kind.height() * 0.5).atan2(500.0));
        for _ in 0..60 {
            g.step(0.02, &AirInput::default());
            place(&mut g);
        }
        assert_eq!(g.locked(), Some(tgt.id));
        let regular = g.missiles_left;
        g.step(0.02, &AirInput { missile: true, ..Default::default() });
        assert_eq!((g.gmissiles_left, g.missiles_left), (1, regular), "ground stock should be used first");
        // with nothing locked a ground missile is not available: the regular stock goes instead
        let mut h = base_game();
        h.ground.clear();
        h.wingmen.clear();
        h.phase = Phase::Intermission(99.0); // no wave-clear bonus mid-test
        h.gmissiles_left = 2;
        let before = h.missiles_left;
        h.step(0.02, &AirInput { missile: true, ..Default::default() });
        assert_eq!((h.gmissiles_left, h.missiles_left), (2, before - 1));
    }

    #[test]
    fn missiles_lock_vehicles_and_objectives_not_houses() {
        let mut g = base_game();
        g.wingmen.clear();
        let tgt = g.ground.iter().find(|x| x.kind == GroundKind::Radar).unwrap().clone();
        g.ground.retain(|x| x.id == tgt.id);
        let dir = Vec3::new(0.0, 1.0, 0.0);
        g.player.pos = tgt.centre() - dir * 500.0 + Vec3::new(0.0, 0.0, 120.0);
        g.player.att = Attitude::level(0.0);
        g.player.att.pitch(-(120.0f64 - tgt.kind.height() * 0.5).atan2(500.0));
        let mut locked = false;
        for _ in 0..60 {
            g.step(0.02, &AirInput::default());
            g.player.pos = tgt.centre() - dir * 500.0 + Vec3::new(0.0, 0.0, 120.0);
            locked |= g.locked() == Some(tgt.id);
        }
        assert!(locked, "no lock on the radar: {:?} fate {:?} pos {:?} tgt {:?} fwd {:?}", g.lock, g.fate, g.player.pos, tgt.centre(), g.player.att.fwd);
        g.step(0.02, &AirInput { missile: true, ..Default::default() });
        for _ in 0..400 {
            g.step(0.02, &AirInput::default());
            g.player.pos = tgt.centre() - dir * 500.0 + Vec3::new(0.0, 0.0, 120.0);
            if !g.ground[0].alive {
                break;
            }
        }
        assert!(!g.ground[0].alive, "radar survived a missile: hp {}", g.ground[0].hp);
        let mut h = base_game();
        let house = h.ground.iter().find(|x| x.kind == GroundKind::House).unwrap().clone();
        assert!(!house.kind.lockable());
        h.ground.retain(|x| x.id == house.id);
        assert!(h.locked().is_none());
    }

    #[test]
    fn flying_into_a_building_is_fatal_and_wrecks_do_not_count() {
        let mut g = base_game();
        let t = g.ground.iter().find(|x| x.kind == GroundKind::Tower).unwrap().clone();
        assert!(g.hits_ground(t.pos + Vec3::new(0.0, 0.0, 10.0)));
        assert!(!g.hits_ground(t.pos + Vec3::new(0.0, 0.0, 60.0)));
        g.ground.iter_mut().find(|x| x.id == t.id).unwrap().hp = 0.0;
        g.reap_ground();
        assert!(!g.hits_ground(t.pos + Vec3::new(0.0, 0.0, 10.0)));
        // and for real
        let mut g = base_game();
        g.wingmen.clear();
        let t = g.ground.iter().find(|x| x.kind == GroundKind::Tower).unwrap().clone();
        g.player.pos = t.pos + Vec3::new(0.0, -150.0, 12.0);
        g.player.att = Attitude::level(0.0);
        for _ in 0..300 {
            g.step(0.02, &AirInput::default());
            if g.is_dead() {
                break;
            }
            let p = g.player.pos;
            g.player.pos = Vec3::new(t.pos.x, p.y, 12.0 + t.pos.z);
        }
        assert!(matches!(g.fate, Fate::Dead { shot_down: false, .. }), "fate {:?}", g.fate);
    }

    #[test]
    fn tanks_patrol_and_stay_on_land() {
        let mut g = AirGame::new(AirWorld::new("t").wave(1, 0).ground_from(1));
        run(&mut g, 3.2, AirInput::default());
        let tank = g.ground.iter().find(|x| x.kind == GroundKind::Tank).cloned();
        let Some(t0) = tank else { return };
        g.player.pos = Vec3::new(0.0, 0.0, 800.0);
        for _ in 0..600 {
            g.step(0.02, &AirInput::default());
            g.player.pos = Vec3::new(0.0, 0.0, 800.0);
        }
        let t1 = g.ground.iter().find(|x| x.id == t0.id).unwrap();
        assert!((t1.pos - t0.pos).len() > 10.0, "tank sat still");
        assert!(t1.pos.z >= 1.0);
    }

    // ---------------------------------------------------------- wingmen vs ground

    use super::super::game::WingRole;

    fn cas_world() -> AirWorld {
        AirWorld::new("t").wave(1, 0).wave(1, 0).wingmen(2).bombs(4).ground_from(1).cas_from(1)
    }

    fn cas_game() -> AirGame {
        let mut g = AirGame::new(cas_world());
        for _ in 0..180 {
            g.step(0.02, &AirInput::default());
        }
        g.enemies.clear();
        g
    }

    fn keep_away(g: &mut AirGame) {
        // park the player high and far so the test is about the wingmen
        g.player.pos = Vec3::new(0.0, -300.0, 650.0);
        g.player.att = Attitude::level(0.0);
    }

    #[test]
    fn hog_joins_only_when_the_world_says_so() {
        let g = cas_game();
        assert!(g.cas().is_some());
        assert_eq!(g.wingmen.len(), 3);
        let g = base_game();
        assert!(g.cas().is_none());
        let late = AirWorld::new("t").wave(1, 0).wave(1, 0).cas_from(2);
        let mut g = AirGame::new(late);
        for _ in 0..200 {
            g.step(0.02, &AirInput::default());
        }
        assert!(g.cas().is_none(), "wave 1: not yet");
    }

    #[test]
    fn fighters_ignore_the_base_while_enemy_planes_are_up_then_attack_it() {
        let mut g = cas_game();
        g.wingmen.retain(|w| w.role == WingRole::Fighter);
        g.ground.retain(|x| x.kind != GroundKind::AaGun && x.kind != GroundKind::Tank);
        let hp0: f64 = g.ground.iter().map(|x| x.hp).sum();
        // a plane that never dies keeps them busy in the air
        g.enemies.clear();
        g.spawn_enemy(super::super::game::Kind::Bandit);
        assert_eq!(g.enemies.len(), 1);
        for _ in 0..1000 {
            keep_away(&mut g);
            if g.enemies.is_empty() {
                g.spawn_enemy(super::super::game::Kind::Bandit); // a rammed or shot one is replaced
            }
            g.enemies[0].hp = 1e9;
            g.enemies[0].max_hp = 1e9;
            g.step(0.02, &AirInput::default());
        }
        let busy: f64 = g.ground.iter().map(|x| x.hp).sum();
        assert_eq!(hp0, busy, "fighters hit the base while a plane was still up");
        // once the sky is clear they go for the base
        g.enemies.clear();
        g.phase = Phase::Fighting;
        for _ in 0..3000 {
            keep_away(&mut g);
            g.step(0.02, &AirInput::default());
            if g.ground.iter().map(|x| x.hp).sum::<f64>() < busy - 30.0 {
                return;
            }
        }
        panic!("fighters never attacked the base");
    }

    #[test]
    fn idle_fighters_circle_the_base_and_draw_its_fire() {
        let mut g = cas_game();
        g.wingmen.retain(|w| w.role == WingRole::Fighter);
        let c = g.ground.iter().find(|x| x.kind.objective()).unwrap().pos;
        let mut hurt = false;
        let mut near = 0;
        for _ in 0..2500 {
            // the player stays out of the guns' reach
            g.player.pos = c + Vec3::new(0.0, -1500.0, 600.0);
            g.player.att = Attitude::level(0.0);
            g.step(0.02, &AirInput::default());
            hurt |= g.wingmen.iter().any(|w| w.hp < w.max_hp) || g.wingmen.len() < 2;
            near += g.wingmen.iter().filter(|w| Vec3::new(w.pos.x - c.x, w.pos.y - c.y, 0.0).len() < 800.0).count();
        }
        assert!(near > 500, "wingmen never went to the base ({near})");
        assert!(hurt, "the AA never shot at them");
        assert_eq!(g.hp_total_player(), g.world.player_hp, "while you were not touched");
    }

    #[test]
    fn the_guns_favour_a_wingman_over_you_when_both_are_in_range() {
        let mut g = cas_game();
        g.world.wingmen = 0; // nobody respawns behind our back
        g.world.cas_from = 0;
        g.wingmen.clear();
        g.ground.retain(|x| x.kind == GroundKind::AaGun);
        let gun = g.ground[0].pos;
        g.ground.truncate(1);
        g.ground[0].kind = GroundKind::AaGun;
        // a lone gun, you at 400, a wingman at 450 (still the nearer by the "draw fire" weighting)
        g.spawn_wingman(0);
        let me = gun + Vec3::new(400.0, 0.0, 100.0);
        let wing = gun + Vec3::new(0.0, 450.0, 100.0);
        let mut at_wing = 0;
        let mut at_me = 0;
        for _ in 0..200 {
            g.player.pos = me;
            g.player.att = Attitude::level(0.0);
            g.wingmen[0].pos = wing;
            g.wingmen[0].hp = g.wingmen[0].max_hp; // keep the decoy alive so it stays the preferred target
            g.wingmen[0].att = Attitude::level(0.0);
            g.step(0.02, &AirInput::default());
            for b in g.bullets.iter().filter(|b| !b.friendly && b.life > 2.15) {
                let to_me = (me - b.pos).norm().dot(b.vel.norm());
                let to_wing = (wing - b.pos).norm().dot(b.vel.norm());
                if to_wing > to_me {
                    at_wing += 1;
                } else {
                    at_me += 1;
                }
            }
        }
        assert!(at_wing > 0 && at_me == 0, "wing {at_wing} me {at_me}");
    }

    #[test]
    fn hog_dive_bombs_the_base_unaided() {
        let mut g = cas_game();
        g.ground.retain(|x| x.kind != GroundKind::AaGun && x.kind != GroundKind::Tank);
        g.wingmen.retain(|w| w.role == WingRole::Cas);
        let before = g.ground.iter().filter(|x| x.alive).count();
        let mut dropped = false;
        let mut fewest = 6;
        for _ in 0..8000 {
            keep_away(&mut g);
            g.step(0.02, &AirInput::default());
            dropped |= !g.bombs.is_empty();
            fewest = fewest.min(g.cas().map_or(6, |c| c.bombs));
            if g.cas().is_none() || g.ground.iter().filter(|x| x.alive).count() + 3 <= before {
                break;
            }
        }
        assert!(g.cas().is_some(), "HOG flew into the ground");
        assert!(dropped, "no bombs were dropped");
        let now = g.ground.iter().filter(|x| x.alive).count();
        assert!(now + 3 <= before || g.objectives_left() == 0 || g.ground.is_empty(), "alive {before} -> {now}");
        assert!(fewest < 6, "HOG still has all its bombs");
    }

    #[test]
    fn hog_comes_back_at_the_next_wave_and_rearms() {
        let mut g = cas_game();
        g.wingmen.retain(|w| w.role == WingRole::Cas);
        g.ground.retain(|x| x.kind.objective());
        // empty and wounded going into the clear
        for w in g.wingmen.iter_mut() {
            w.bombs = 0;
            w.hp = 10.0;
        }
        for x in g.ground.iter_mut() {
            x.hp = 0.0;
        }
        g.player.pos = Vec3::new(0.0, 0.0, 400.0);
        g.step(0.02, &AirInput::default());
        g.step(0.02, &AirInput::default());
        assert!(matches!(g.phase, Phase::Intermission(_)), "{:?}", g.phase);
        let h = g.cas().expect("HOG survives");
        assert_eq!((h.bombs, h.hp), (6, h.max_hp), "rearmed and repaired");
        // and if HOG is lost it is back for the next wave
        g.wingmen.retain(|w| w.role != WingRole::Cas);
        for _ in 0..600 {
            g.player.pos = Vec3::new(0.0, 0.0, 400.0);
            g.step(0.02, &AirInput::default());
        }
        assert!(g.wave >= 2 && g.cas().is_some(), "HOG returns with the new wave");
    }
}
