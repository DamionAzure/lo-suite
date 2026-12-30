//! What the shooting and fire demos share: materials, colours, and saving a picture.
#![allow(dead_code)]
use voxel_engine::{
    ground::Ground,
    matter::Stuff,
    physics::{Body, Physics},
    render::{Canvas, Iso, Scene},
    shot::Shot,
    world::{Cell, Voxels},
};

pub const DT: f32 = 1.0 / 60.0;
pub const CAMERA: Iso = Iso { origin: (124.0, 66.0), step: (4.0, 2.0), rise: 4.0 };
pub const WOOD: u8 = 1;
pub const DARK: u8 = 2;
pub const IRON: u8 = 3;
pub const EARTH: u8 = 4;
pub const THATCH: u8 = 5;
pub const STONE: u8 = 6;

pub fn shade(m: u8) -> [u8; 3] {
    match m {
        WOOD => [176, 122, 70],
        DARK => [118, 78, 46],
        IRON => [78, 82, 96],
        EARTH => [150, 112, 70],
        THATCH => [214, 184, 96],
        _ => [140, 142, 150],
    }
}

pub fn color(c: Cell, m: u8) -> [u8; 3] {
    // A little grain, so that flat walls still read as blocks.
    let dim = ((c.0 * 7 + c.1 * 13 + c.2 * 5).rem_euclid(5) * 4) as u8;
    shade(m).map(|v| v.saturating_sub(dim))
}

pub fn block(x: std::ops::Range<i32>, y: std::ops::Range<i32>, z: std::ops::Range<i32>, m: u8) -> Voxels {
    let mut v = Voxels::new();
    for i in x {
        for j in y.clone() {
            for k in z.clone() {
                v.insert((i, j, k), m);
            }
        }
    }
    v
}

/// A body whose voxels are given in world cells.
pub fn add(world: &mut Physics, voxels: Voxels, pinned: bool) -> usize { world.add(Body::at(voxels, [0.0; 3], pinned)) }

/// A floor at height -1, gravity for voxels of 25 cm, and what everything is made of.
pub fn world(width: i32, depth: i32) -> Physics {
    let mut world = Physics::new(block(-4..width + 4, -1..0, -4..depth + 4, STONE));
    world.gravity = [0.0, -39.24, 0.0];
    for (m, stuff) in [(WOOD, Stuff::WOOD), (DARK, Stuff::WOOD), (IRON, Stuff::IRON), (EARTH, Stuff::EARTH), (THATCH, Stuff::CLOTH), (STONE, Stuff::STONE)] {
        world.materials.insert(m, stuff);
    }
    world
}

pub fn picture(world: &Physics, ground: &Ground, folder: &str, name: &str, frame: usize) {
    save(&canvas(world, ground, color, shade), folder, name, frame);
}

pub fn save(canvas: &Canvas, folder: &str, name: &str, frame: usize) {
    std::fs::write(format!("{folder}/{name}-{frame:03}.ppm"), canvas.to_ppm()).expect("could not write a picture");
}

/// The finished picture, with a demo's own colours.
pub fn canvas(world: &Physics, ground: &Ground, color: impl Fn(Cell, u8) -> [u8; 3], shade: impl Fn(u8) -> [u8; 3]) -> Canvas {
    let mut scene = Scene::new();
    // The floor under the grass is not drawn.
    world.draw_statics(&mut scene, |c, m| (c.1 >= 0).then(|| color(c, m)));
    ground.draw(&mut scene);
    world.draw(&mut scene, &color);
    let mut canvas = Canvas::new(292, 216);
    canvas.clear([18, 22, 30]);
    scene.draw(&CAMERA, &mut canvas);
    world.draw_ropes(&CAMERA, &mut canvas);
    if let Some(water) = &world.water {
        water.draw(&CAMERA, &mut canvas);
    }
    world.draw_fog(&CAMERA, &mut canvas);
    world.draw_effects(&CAMERA, &mut canvas, shade);
    ground.draw_debris(&CAMERA, &mut canvas);
    canvas
}

pub const RED: u8 = 10;
pub const BLUE: u8 = 11;
pub const WHITE: u8 = 12;
pub const SKIN: u8 = 13;
pub const BLACK: u8 = 14;

/// Colours for soldiers, on top of [`color`].
pub fn dress(c: Cell, m: u8) -> [u8; 3] {
    match m {
        RED => [190, 48, 44],
        BLUE => [52, 86, 176],
        WHITE => [222, 218, 204],
        SKIN => [224, 172, 130],
        BLACK => [42, 40, 48],
        _ => color(c, m),
    }
}

fn wheel() -> Voxels {
    let mut v = Voxels::new();
    for x in -3..=3i32 {
        for y in -3..=3i32 {
            let d = x * x + y * y;
            if d > 10 {
                continue;
            }
            if d >= 6 {
                v.insert((x, y, 0), IRON);
            } else if x == 0 || y == 0 {
                v.insert((x, y, 0), if d == 0 { IRON } else { WOOD });
            }
        }
    }
    v
}

#[derive(Clone, Copy)]
pub enum Load { Ball, Grape, Shell }

/// A field gun: a carriage with a trail that drags on the ground, an iron barrel, and two wheels that turn.
pub struct Cannon {
    pub carriage: usize,
    wheels: [usize; 2],
    facing: f32,
    tip: [f32; 3],
    home: f32,
    fired: f32,
}

impl Cannon {
    /// Its axle stands at `x`, its near side at `z`, and it points along `facing` (1 or -1) on x.
    pub fn new(world: &mut Physics, x: i32, z: i32, facing: i32) -> Cannon {
        let along = |from: i32, to: i32| if facing > 0 { x + from..x + to } else { x - to + 1..x - from + 1 };
        // The long trail and its iron shoe weigh a little more than the barrel's overhang, so it sits back on them.
        let mut gun = block(along(-2, 3), 2..4, z..z + 2, DARK);
        gun.extend(block(along(-7, -2), 1..3, z..z + 2, DARK));
        gun.extend(block(along(-8, -5), 0..1, z - 1..z + 3, IRON));
        gun.extend(block(along(-3, 7), 4..6, z..z + 2, IRON));
        let carriage = add(world, gun, false);
        world.bodies[carriage].set_density(1.5);
        let wheels = [z - 2, z + 3].map(|side| {
            let mut body = Body::at(wheel(), [x as f32, 2.5, side as f32], false);
            body.make_wheel(3.0);
            let hub = body.pos;
            let id = world.add(body);
            world.hinge(carriage, id, hub, [0.0, 0.0, 1.0]);
            id
        });
        let tip = [x as f32 + 0.5 + facing as f32 * 7.0, 5.0, z as f32 + 1.0];
        Cannon { carriage, wheels, facing: facing as f32, tip, home: x as f32 + 0.5, fired: -10.0 }
    }

    /// Fires, with a great cloud of smoke, and leaps back.
    pub fn fire(&mut self, world: &mut Physics, time: f32, lift: f32, load: Load) {
        let body = &world.bodies[self.carriage];
        let axes = body.axes();
        let muzzle = body.to_world(self.tip, &axes);
        let ahead = [axes[0][0] * self.facing, axes[0][1] * self.facing, axes[0][2] * self.facing];
        let out = |d: f32| [muzzle[0] + ahead[0] * d, muzzle[1] + ahead[1] * d, muzzle[2] + ahead[2] * d];
        let vel = |speed: f32| [ahead[0] * speed, ahead[1] * speed + lift, ahead[2] * speed];
        world.discharge(out(0.5), ahead, 12.0);
        match load {
            Load::Ball => world.fire_from(self.carriage, Shot::cannonball(out(1.5), vel(75.0))),
            Load::Grape => world.grapeshot(Some(self.carriage), out(1.5), vel(70.0), 40, 0.2),
            Load::Shell => world.fire_from(self.carriage, Shot::shell(out(1.5), vel(55.0))),
        }
        // The powder gas kicks harder than the shot alone.
        for id in [self.carriage, self.wheels[0], self.wheels[1]] {
            world.bodies[id].vel[0] = -self.facing * 13.0;
        }
        self.fired = time;
    }

    /// How upright the carriage is: 1 is level.
    pub fn level(&self, world: &Physics) -> f32 { world.bodies[self.carriage].axes()[1][1] }

    /// The crew runs it back up once it has stopped. Call every step.
    pub fn serve(&self, world: &mut Physics, time: f32) {
        let gone = (self.home - world.bodies[self.carriage].pos[0]) * self.facing;
        // Drag ropes and chocks take the recoil up in a few voxels.
        for id in [self.carriage, self.wheels[0], self.wheels[1]] {
            let body = &mut world.bodies[id];
            if time - self.fired > 1.6 && gone > 1.5 {
                body.vel[0] = self.facing * 2.5;
            } else {
                // Drag ropes and chocks: they take the recoil up in a few voxels, and hold the gun where it stands.
                body.vel[0] *= 0.955;
                body.vel[2] *= 0.9;
            }
        }
    }

    pub fn x(&self, world: &Physics) -> f32 { world.bodies[self.carriage].pos[0] }
}
