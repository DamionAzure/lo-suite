//! Flintlocks. Writes one* (a soldier loading and firing), line* (a firing line), battle* (two armies with a gun each)
//! gale* (the same two armies in a very strong cross wind) and rain* (the same two in a downpour).
//!
//! `cargo run --release -p voxel-engine --example muskets -- out`
mod common;
use common::*;
use voxel_engine::{
    ground::Ground,
    gun::{Flintlock, Pull, Stage},
    math::{Vec3, add as plus, len, scale, sub},
    matter::Stuff,
    physics::Physics,
    rain::Rain,
    render::{Canvas, Iso, Scene},
    shot::{Ammo, Shot},
};

const RELOAD: f32 = 3.4;
const MUZZLE_SPEED: f32 = 150.0;

fn noise(a: usize, b: usize, c: usize) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77) ^ (c as u32).wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    ((h ^ (h >> 13)) % 1000) as f32 / 1000.0
}

struct Soldier {
    body: usize,
    side: usize,
    facing: f32,
    /// The hand that holds the musket, in the body's voxel coordinates.
    hand: Vec3,
    gun: Flintlock,
    /// The musket's angle above level, radians.
    angle: f32,
    kick: f32,
    /// Seconds since the ball left, or since falling.
    since_shot: f32,
    down: Option<f32>,
    still: f32,
}

impl Soldier {
    /// Stands with the near corner of his feet at `(x, z)`.
    fn new(world: &mut Physics, x: i32, z: i32, facing: i32, coat: u8, side: usize) -> Soldier {
        let mut v = block(x..x + 2, 0..3, z..z + 1, WHITE);
        v.extend(block(x..x + 2, 0..3, z + 2..z + 3, WHITE));
        v.extend(block(x..x + 2, 3..6, z..z + 3, coat));
        v.extend(block(x..x + 2, 6..8, z + 1..z + 2, SKIN));
        v.extend(block(x..x + 2, 8..10, z + 1..z + 2, BLACK));
        let front = if facing > 0 { x + 1 } else { x };
        v.insert((front, 4, z + 1), WHITE);
        let body = add(world, v, true);
        let hand = [x as f32 + 1.0 + facing as f32 * 0.5, 4.6, z as f32 + 3.4];
        Soldier { body, side, facing: facing as f32, hand, gun: Flintlock::new(RELOAD), angle: 1.3, kick: 0.0, since_shot: 9.0, down: None, still: 0.0 }
    }

    fn hand_world(&self, world: &Physics) -> Vec3 {
        let b = &world.bodies[self.body];
        let h = b.to_world(self.hand, &b.axes());
        [h[0] - self.facing * self.kick, h[1], h[2]]
    }

    fn aim_dir(&self) -> Vec3 { [self.facing * self.angle.cos(), self.angle.sin(), 0.0] }

    fn muzzle(&self, world: &Physics) -> Vec3 { plus(self.hand_world(world), scale(self.aim_dir(), 5.0)) }

    fn fall(&mut self, world: &mut Physics, blow: Vec3, hard: f32) {
        if self.down.is_some() {
            return;
        }
        self.down = Some(0.0);
        let flat = [blow[0], 0.0, blow[2]];
        let dir = scale(flat, 1.0 / len(flat).max(1e-6));
        let b = &mut world.bodies[self.body];
        b.set_anchored(false);
        b.vel = [dir[0] * hard, hard * 0.6, dir[2] * hard];
        b.ang = [dir[2] * hard * 0.7, 0.0, -dir[0] * hard * 0.7];
    }
}

struct Scene3 {
    world: Physics,
    ground: Ground,
    soldiers: Vec<Soldier>,
    cannons: Vec<(Cannon, usize)>,
    camera: Iso,
    size: (usize, usize),
    flags: Vec<(Vec3, [u8; 3])>,
    time: f32,
    shots: usize,
    misfires: usize,
}

impl Scene3 {
    fn new(field: (usize, usize), camera: (f32, f32), size: (usize, usize)) -> Scene3 {
        let mut world = world(field.0 as i32, field.1 as i32);
        // A uniform is not something a ball goes through: these are toy soldiers, and a hit knocks one over.
        for m in [RED, BLUE, WHITE, SKIN, BLACK] {
            world.materials.insert(m, Stuff { toughness: 1e9, ..Stuff::WOOD });
        }
        let camera = Iso { origin: camera, step: (4.0, 2.0), rise: 4.0 };
        let ground = Ground::new((0, 0), field, 0.0);
        Scene3 { world, ground, soldiers: Vec::new(), cannons: Vec::new(), camera, size, flags: Vec::new(), time: 0.0, shots: 0, misfires: 0 }
    }

    /// Who a soldier aims at: one of the standing enemies most nearly in front of him.
    fn choose(&self, who: usize) -> Option<Vec3> {
        let me = &self.soldiers[who];
        let at = self.world.bodies[me.body].pos;
        let mut enemies: Vec<Vec3> = self.soldiers.iter().filter(|s| s.side != me.side && s.down.is_none()).map(|s| self.world.bodies[s.body].pos).collect();
        enemies.sort_by(|a, b| (a[2] - at[2]).abs().total_cmp(&(b[2] - at[2]).abs()));
        let among = enemies.len().min(4);
        (among > 0).then(|| enemies[(noise(who, self.shots, 1) * among as f32) as usize])
    }

    /// One step: `present` says which sides have been told to level their muskets, `fire` which to pull the trigger.
    /// With no enemy left to aim at, a soldier aims at `mark`.
    fn step(&mut self, present: [bool; 2], fire: [bool; 2], marks: &[Vec3]) {
        for k in 0..self.soldiers.len() {
            let s = &self.soldiers[k];
            if s.down.is_some() {
                continue;
            }
            // Not every finger moves at once.
            if fire[s.side] && noise(k, (self.time * 60.0) as usize, 2) < 0.14 {
                let lock = plus(s.hand_world(&self.world), [0.0, 0.4, 0.0]);
                if self.soldiers[k].angle < 0.2 && self.soldiers[k].gun.pull(&mut self.world, lock) == Pull::Misfire {
                    self.misfires += 1;
                }
            }
            if self.soldiers[k].gun.update(DT) {
                let target = self.choose(k).or_else(|| marks.get(k % marks.len().max(1)).copied());
                let muzzle = self.soldiers[k].muzzle(&self.world);
                let Some(target) = target else { continue };
                let to = sub(target, muzzle);
                let flight = len(to) / MUZZLE_SPEED;
                let mut vel = scale(to, MUZZLE_SPEED / len(to));
                vel[1] += 0.5 * 39.24 * flight;
                // A smoothbore is not a rifle, and smoke makes it worse.
                let spread = MUZZLE_SPEED * (0.02 + 0.012 * self.world.smoke_between(muzzle, target).min(2.0));
                vel[1] += (noise(k, self.shots, 3) - 0.5) * spread;
                vel[2] += (noise(k, self.shots, 4) - 0.5) * spread;
                self.world.discharge(muzzle, vel, 1.0);
                self.world.fire_from(self.soldiers[k].body, Shot::musket_ball(muzzle, vel));
                self.shots += 1;
                (self.soldiers[k].kick, self.soldiers[k].since_shot) = (1.2, 0.0);
            }
        }
        for c in &self.cannons {
            c.0.serve(&mut self.world, self.time);
        }
        self.world.step(DT);
        self.time += DT;

        // Who was struck.
        let struck: Vec<(usize, Vec3, f32)> = self.world.hits.iter().filter(|h| h.ammo == Ammo::Bullet).filter_map(|h| h.body.map(|b| (b, h.vel, 8.0))).collect();
        let balls: Vec<(Vec3, Vec3)> = self.world.shots.iter().filter(|s| s.ammo == Ammo::Cannonball && len(s.vel) > 25.0).map(|s| (s.pos, s.vel)).collect();
        for s in &mut self.soldiers {
            if let Some(&(_, vel, hard)) = struck.iter().find(|h| h.0 == s.body) {
                s.fall(&mut self.world, vel, hard);
            }
            let at = self.world.bodies[s.body].pos;
            for &(p, vel) in &balls {
                if len(sub(p, at)) < 5.0 {
                    s.fall(&mut self.world, vel, 13.0);
                }
            }

            s.kick *= 0.86;
            s.since_shot += DT;
            if let Some(age) = &mut s.down {
                *age += DT;
                let b = &self.world.bodies[s.body];
                s.still = if len(b.vel) < 1.5 && len(b.ang) < 0.8 { s.still + DT } else { 0.0 };
                // Once he lies still, leave him be: a pinned body costs next to nothing.
                if *age > 1.0 && s.still > 0.4 && !b.anchored {
                    self.world.bodies[s.body].set_anchored(true);
                }
                continue;
            }
            // Level to fire, upright to load, on the shoulder otherwise.
            let want = match s.gun.stage {
                Stage::Sparked(_) => 0.02,
                _ if s.since_shot < 0.45 => 0.25,
                Stage::Loading(_) => 1.57,
                Stage::Ready if present[s.side] => 0.02,
                Stage::Ready => 1.25,
            };
            s.angle += (want - s.angle) * 0.16;
        }
    }

    fn picture(&self, folder: &str, name: &str, frame: usize) {
        let mut scene = Scene::new();
        self.ground.draw(&mut scene);
        self.world.draw(&mut scene, dress);
        let windy = len(self.world.wind_now());
        for &(foot, color) in &self.flags {
            for y in 0..15 {
                scene.add_cell([foot[0], foot[1] + y as f32, foot[2]], shade(DARK), None);
            }
            // The cloth hangs in calm air and streams out in a wind, rippling.
            let fly = (windy / 70.0).min(1.0);
            let down = if windy > 1.0 { scale(self.world.wind, 1.0 / len(self.world.wind)) } else { [0.0, 0.0, 1.0] };
            for i in 1..9 {
                for j in 0..5 {
                    let out = i as f32 * (0.3 + 0.7 * fly);
                    let ripple = (self.time * (5.0 + 9.0 * fly) - i as f32 * 0.9).sin() * 0.12 * i as f32 * (0.3 + fly);
                    let sag = i as f32 * 0.7 * (1.0 - fly);
                    let at = [foot[0] + down[0] * out + ripple * 0.7, foot[1] + 14.0 - j as f32 - sag + ripple * 0.3, foot[2] + down[2] * out];
                    scene.add_cell(at, if j == 2 || i == 4 { [236, 230, 210] } else { color }, None);
                }
            }
        }
        let mut canvas = Canvas::new(self.size.0, self.size.1);
        canvas.clear(if self.world.rain.is_some() { [34, 42, 56] } else { [18, 22, 30] });
        scene.draw(&self.camera, &mut canvas);
        self.muskets(&mut canvas);
        if windy > 40.0 {
            let way = scale(self.world.wind, 1.0 / len(self.world.wind));
            for k in 0..70 {
                let span = 60.0;
                let gone = (self.time * (0.8 + 0.5 * noise(k, 2, 40)) * windy / span + noise(k, 3, 40)) % 1.0;
                let from = [noise(k, 4, 40) * 68.0 - 8.0 + way[0] * gone * span, 0.5 + noise(k, 5, 40) * 11.0, -6.0 + way[2] * gone * span];
                for j in 0..7 {
                    let p = sub(from, scale(way, j as f32 * 0.45));
                    canvas.speck(self.camera.dot(p), p[0] + p[1] + p[2], [190, 196, 204], 0.32 * (1.0 - j as f32 / 8.0));
                }
            }
        }
        self.world.draw_effects(&self.camera, &mut canvas, shade);
        std::fs::write(format!("{folder}/{name}-{frame:03}.ppm"), canvas.to_ppm()).expect("could not write a picture");
    }

    fn muskets(&self, canvas: &mut Canvas) {
        let mut line = |from: Vec3, dir: Vec3, start: f32, end: f32, color: [u8; 3]| {
            let mut t = start;
            while t <= end {
                let p = plus(from, scale(dir, t));
                canvas.speck(self.camera.dot(p), p[0] + p[1] + p[2] + 0.8, color, 1.0);
                t += 0.3;
            }
        };
        for s in &self.soldiers {
            let (wood, steel) = ([150, 94, 46], [112, 118, 136]);
            if s.down.is_some() {
                // Dropped where he stood.
                let b = &self.world.bodies[s.body];
                let feet = [s.hand[0], 0.3, s.hand[2] + 0.4];
                if b.pos[1] < 4.0 {
                    line(feet, [s.facing, 0.0, 0.0], -2.0, 1.0, wood);
                    line(feet, [s.facing, 0.0, 0.0], 1.0, 4.5, steel);
                }
                continue;
            }
            let (hand, dir) = (s.hand_world(&self.world), s.aim_dir());
            let under = plus(hand, [s.facing * s.angle.sin() * 0.3, -s.angle.cos() * 0.3, 0.0]);
            line(under, dir, -2.0, 3.8, wood);
            line(hand, dir, -2.0, -0.6, wood);
            line(hand, dir, 0.0, 5.0, steel);
            // Ramming the charge home.
            if let Stage::Loading(left) = s.gun.stage
                && s.since_shot > 0.9
                && left > 0.9
            {
                let pump = 0.5 + 0.5 * (self.time * 11.0).sin();
                line(plus(hand, scale(dir, 5.0 + pump * 2.0)), dir, 0.0, 1.6, [222, 176, 98]);
            }
        }
    }

    fn down(&self, side: usize) -> usize { self.soldiers.iter().filter(|s| s.side == side && s.down.is_some()).count() }
}

/// Whether `t` falls in the stretch before or after any of the volley times.
fn within(t: f32, volleys: &[f32], before: f32, after: f32) -> bool { volleys.iter().any(|&v| t >= v - before && t < v + after) }

/// A pot on a post, to shoot at.
fn mark(world: &mut Physics, x: i32, z: i32) -> Vec3 {
    world.statics.extend(block(x..x + 1, 0..4, z..z + 1, DARK));
    let pot = add(world, block(x..x + 1, 4..6, z..z + 1, EARTH), false);
    world.bodies[pot].pos
}

fn one(folder: &str) {
    let mut sc = Scene3::new((34, 16), (76.0, 52.0), (224, 160));
    sc.soldiers.push(Soldier::new(&mut sc.world, 4, 7, 1, RED, 0));
    let marks = [mark(&mut sc.world, 27, 10)];
    let volleys = [1.4, 6.4];
    for tick in 0..600 {
        let t = tick as f32 / 60.0;
        sc.step([within(t, &volleys, 1.0, 0.5), false], [within(t, &volleys, 0.0, 0.6), false], &marks);
        if tick % 4 == 0 {
            sc.picture(folder, "one", tick / 4);
        }
    }
    println!("one: {} shots, {} misfires", sc.shots, sc.misfires);
}

fn line(folder: &str) {
    let mut sc = Scene3::new((42, 42), (178.0, 52.0), (356, 228));
    for k in 0..8 {
        sc.soldiers.push(Soldier::new(&mut sc.world, 5, 1 + k * 5, 1, RED, 0));
    }
    let marks: Vec<Vec3> = (0..8).map(|k| mark(&mut sc.world, 34, 2 + k * 5)).collect();
    let volleys = [1.5, 6.6];
    for tick in 0..600 {
        let t = tick as f32 / 60.0;
        sc.step([within(t, &volleys, 1.0, 0.5), false], [within(t, &volleys, 0.0, 0.7), false], &marks);
        if tick % 5 == 0 {
            sc.picture(folder, "line", tick / 5);
        }
    }
    println!("line: {} shots, {} misfires", sc.shots, sc.misfires);
}

fn battle(folder: &str, name: &str, wind: Vec3, rain: f32) {
    let mut sc = Scene3::new((60, 44), (188.0, 54.0), (440, 270));
    sc.world.wind = wind;
    sc.world.gust = 0.25;
    sc.world.rain = (rain > 0.0).then(|| Rain::new(rain, [-6.0, -6.0], [66.0, 50.0], 30.0));
    // Two ranks of seven files each, with a gap in each army where its gun stands.
    for (side, coat, facing, front, rear, gap) in [(0, RED, 1, 13, 6, 12), (1, BLUE, -1, 45, 52, 27)] {
        for k in 0..8 {
            let z = 2 + k * 5;
            if z == gap {
                continue;
            }
            sc.soldiers.push(Soldier::new(&mut sc.world, front, z, facing, coat, side));
            sc.soldiers.push(Soldier::new(&mut sc.world, rear, z + 2, facing, coat, side));
        }
    }
    sc.cannons.push((Cannon::new(&mut sc.world, 12, 13, 1), 0));
    sc.cannons.push((Cannon::new(&mut sc.world, 47, 28, -1), 1));
    sc.flags = vec![([2.0, 0.0, 20.0], [190, 48, 44]), ([57.0, 0.0, 20.0], [52, 86, 176])];

    let volleys = [[1.3, 6.2, 11.0], [2.5, 7.4, 12.2]];
    let windy = len(wind) > 1.0;
    for tick in 0..780 {
        let t = tick as f32 / 60.0;
        for (c, side) in &mut sc.cannons {
            if tick == [190, 520][*side] || (*side == 0 && tick == 640) {
                c.fire(&mut sc.world, sc.time, 3.0, Load::Ball);
            }
        }
        if windy && tick % 2 == 0 {
            // Dust and chaff torn off the ground.
            let (a, b) = (noise(tick, 1, 7), noise(tick, 2, 8));
            sc.world.puff([a * 70.0 - 6.0, 0.4 + b * 3.0, -2.0], wind, 0.25, 0.7, 165);
        }
        sc.step(
            [0, 1].map(|s| within(t, &volleys[s], 0.9, 0.5)),
            [0, 1].map(|s| within(t, &volleys[s], 0.0, 0.7)),
            &[],
        );
        if tick % 6 == 0 {
            sc.picture(folder, name, tick / 6);
        }
    }
    println!(
        "{name}: {} shots, {} misfires, down red {} blue {} of 14, guns at x {:.1} and {:.1}",
        sc.shots,
        sc.misfires,
        sc.down(0),
        sc.down(1),
        sc.cannons[0].0.x(&sc.world),
        sc.cannons[1].0.x(&sc.world)
    );
}

fn main() {
    let folder = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let only = std::env::args().nth(2);
    let want = |n: &str| only.as_deref().is_none_or(|o| o == n);
    if want("one") {
        one(&folder);
    }
    if want("line") {
        line(&folder);
    }
    if want("battle") {
        battle(&folder, "battle", [0.0; 3], 0.0);
    }
    if want("rain") {
        battle(&folder, "rain", [16.0, 0.0, 10.0], 1.0);
    }
    if want("gale") {
        battle(&folder, "gale", [14.0, 0.0, 135.0], 0.0);
    }
}
