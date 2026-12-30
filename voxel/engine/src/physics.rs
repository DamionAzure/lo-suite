//! Physics for voxel objects. A body is a rigid set of unit cubes (1 block = 1 metre, time in seconds). Bodies fall,
//! tip, stack, slide and knock each other over, and they can be cut apart and unpinned.
//!
//! How it works, and where it is weak:
//! - Each body is rigid: its mass is its cube count, and its inertia comes from the cube layout.
//! - Contacts are point tests. Sample points near every corner of a body's surface cubes are checked against the
//!   solid cells of the static world and of the other bodies. A point inside a solid becomes a contact, pushed out
//!   through the nearest open face. Edges crossing mid-span (two beams in an X) have no sample there and can sink
//!   into each other until a corner touches. Contacts are solved with sequential impulses (bounce, Coulomb friction) plus a position correction.
//! - It is stable for stacks, tipping and falling pieces. It is not an exact box-on-box solver, so thin or fast
//!   objects can clip, and two bodies that interpenetrate deeply are pushed apart only gradually.
//! - Pieces are split by face connectivity ([`crate::world::components`]), so cutting a body makes new bodies exactly
//!   where the cut leaves it in two.
use std::sync::Arc;
use crate::fog::Fog;
use crate::steam::Boiler;
use crate::tether::Link;
use crate::water::Water;
use crate::fire::Burn;
use crate::matter::Stuff;
use crate::gun::{Flash, Puff};
use crate::rain::Rain;
use crate::shot::{Chip, Impact, Shot};
use std::collections::BTreeMap;
use crate::shaft::{Gear, Shaft, Vane};
use std::collections::BTreeSet;

use crate::math::{Mat3, Quat, Vec3, add, cross, dot, inverse, len, mul, mul_t, scale, sub};
use crate::render::{Sprite, Pick, Scene};
use crate::world::{Cell, NEIGHBOURS, Voxels, components};

/// Physics steps are at most this long, so fast bodies do not tunnel through a one-block wall.
const MAX_SUBSTEP: f32 = 1.0 / 240.0;
const ITERATIONS: usize = 10;
/// Penetration allowed before a correction pushes bodies apart.
const SLOP: f32 = 0.002;
/// Share of the penetration corrected per substep.
const CORRECT: f32 = 0.6;
/// Depths below this are treated as touching, not penetrating (blocks, so in voxel units).
const EDGE: f32 = 1e-4;
/// Contact samples sit 1/INSET_STEPS of a block in from a cube's edges. Exactly aligned cubes would otherwise have
/// every sample on the edge of the cube below, where rounding can put all of them outside and lose the contact.
const INSET_STEPS: i32 = 20;

fn centre(c: Cell) -> Vec3 { [c.0 as f32 + 0.5, c.1 as f32 + 0.5, c.2 as f32 + 0.5] }

/// A rigid body of voxels. Positions are in blocks; `voxels` are in the body's own frame, where cell `c` spans
/// `c .. c + 1`. The body's centre of mass sits at `pos`, and `rot` turns the body's frame into the world's.
#[derive(Clone, Debug)]
pub struct Body {
    pub voxels: Voxels,
    /// World position of the centre of mass.
    pub pos: Vec3,
    pub rot: Quat,
    /// World velocity of the centre of mass, blocks per second.
    pub vel: Vec3,
    /// World angular velocity, radians per second.
    pub ang: Vec3,
    /// A pinned body does not move, like the ground. It still pushes other bodies.
    pub anchored: bool,
    /// Draw this picture (and its scale) in place of the voxels. Collision still uses the voxels.
    pub sprite: Option<(Arc<Sprite>, u32)>,
    /// Radius of a wheel that rolls about the body's own z axis. See [`Body::make_wheel`].
    wheel: Option<f32>,
    /// How much the wind gets hold of this body, for its size. 1 is solid wood; a sail or a bush is more.
    pub sail: f32,
    /// Set by [`Physics::mount`]: the body is on a shaft and can only turn.
    pub shaft: Option<Shaft>,
    /// Sail patches for the wind to push at an angle. See [`Vane`].
    pub vanes: Vec<Vane>,
    density: f32,
    /// Open faces along the body's x, y and z, which is the area it shows the wind.
    faces: Vec3,
    com: Vec3,
    inv_mass: f32,
    /// Inverse inertia about the centre of mass, in the body's frame (columns).
    inv_inertia: Mat3,
    /// Contact sample points on the voxels that touch air, in voxel coordinates.
    samples: Vec<Vec3>,
    /// Distance from `pos` that contains every voxel, for cheap rejection.
    radius: f32,
}

impl Body {
    pub fn new(voxels: Voxels, pos: Vec3, anchored: bool) -> Self {
        let mut b = Body {
            voxels,
            pos,
            rot: Quat::IDENTITY,
            vel: [0.0; 3],
            ang: [0.0; 3],
            anchored,
            sprite: None,
            wheel: None,
            sail: 1.0,
            shaft: None,
            vanes: Vec::new(),
            density: 1.0,
            faces: [0.0; 3],
            com: [0.0; 3],
            inv_mass: 0.0,
            inv_inertia: [[0.0; 3]; 3],
            samples: Vec::new(),
            radius: 0.0,
        };
        b.refresh();
        b
    }

    /// A body placed by where its voxel (0, 0, 0) corner sits in the world, rather than by its centre of mass.
    pub fn at(voxels: Voxels, origin: Vec3, anchored: bool) -> Self {
        let mut b = Self::new(voxels, origin, anchored);
        b.pos = add(origin, b.com);
        b
    }

    /// Recomputes mass, centre, inertia, contact samples and bounds from `voxels`.
    pub(crate) fn refresh(&mut self) {
        let n = self.voxels.len();
        if n == 0 {
            self.inv_mass = 0.0;
            self.inv_inertia = [[0.0; 3]; 3];
            self.samples.clear();
            self.radius = 0.0;
            return;
        }
        let mut com = [0.0; 3];
        for &c in self.voxels.keys() {
            com = add(com, centre(c));
        }
        self.com = scale(com, 1.0 / n as f32);
        if let Some(s) = &self.shaft {
            let (point, axis) = (s.point, s.axis);
            let axes = self.axes();
            let inertia: f32 = self
                .voxels
                .keys()
                .map(|&c| {
                    let r = sub(self.to_world(centre(c), &axes), point);
                    let out = sub(r, scale(axis, dot(r, axis)));
                    self.density * (dot(out, out) + 1.0 / 6.0)
                })
                .sum();
            if let Some(s) = &mut self.shaft {
                s.inertia = inertia.max(1e-3);
            }
        }
        self.faces = [(1, 0, 0), (0, 1, 0), (0, 0, 1)]
            .map(|d| self.voxels.keys().filter(|c| !self.voxels.contains_key(&(c.0 + d.0, c.1 + d.1, c.2 + d.2))).count() as f32);

        // Inertia about the centre: each unit cube adds (r^2 I - r r^T) plus its own 1/6 on each axis.
        let mut i = [[0.0f32; 3]; 3];
        for &c in self.voxels.keys() {
            let r = sub(centre(c), self.com);
            let r2 = dot(r, r);
            for a in 0..3 {
                for b in 0..3 {
                    let diag = if a == b { 1.0 } else { 0.0 };
                    i[a][b] += diag * (r2 + 1.0 / 6.0) - r[a] * r[b];
                }
            }
        }
        // Store as columns (the matrix is symmetric, so rows and columns agree).
        let cols: Mat3 = [[i[0][0], i[1][0], i[2][0]], [i[0][1], i[1][1], i[2][1]], [i[0][2], i[1][2], i[2][2]]].map(|c| scale(c, self.density));
        self.inv_mass = if self.anchored { 0.0 } else { 1.0 / (n as f32 * self.density) };
        self.inv_inertia = if self.anchored { [[0.0; 3]; 3] } else { inverse(&cols) };

        // Sample points: a 3 by 3 grid on every face that touches air, pulled in from the face's edges. The gaps are
        // under half a block, so a one-block obstacle or a crossing beam cannot slip between them. Positions are
        // kept as whole steps of 1/INSET_STEPS first, to drop repeats.
        let spots = [1, INSET_STEPS / 2, INSET_STEPS - 1];
        let mut set = BTreeSet::new();
        for &c in self.voxels.keys() {
            let cell = [c.0, c.1, c.2];
            for d in NEIGHBOURS {
                if self.voxels.contains_key(&(c.0 + d.0, c.1 + d.1, c.2 + d.2)) {
                    continue;
                }
                let step = [d.0, d.1, d.2];
                let axis = if d.0 != 0 { 0 } else if d.1 != 0 { 1 } else { 2 };
                for u in spots {
                    for v in spots {
                        let mut at = [0i32; 3];
                        at[axis] = (cell[axis] + (step[axis] > 0) as i32) * INSET_STEPS;
                        at[(axis + 1) % 3] = cell[(axis + 1) % 3] * INSET_STEPS + u;
                        at[(axis + 2) % 3] = cell[(axis + 2) % 3] * INSET_STEPS + v;
                        set.insert(at);
                    }
                }
            }
        }
        let unit = 1.0 / INSET_STEPS as f32;
        self.samples = set.into_iter().map(|at| at.map(|v| v as f32 * unit)).collect();
        let far = self.voxels.keys().map(|&c| len(sub(centre(c), self.com))).fold(0.0f32, f32::max);
        self.radius = far + 0.87;
        if let Some(r) = self.wheel {
            self.samples = (0..RIM_POINTS)
                .flat_map(|k| {
                    let a = k as f32 / RIM_POINTS as f32 * std::f32::consts::TAU;
                    [-0.45, 0.0, 0.45].map(|side| add(self.com, [r * a.cos(), r * a.sin(), side]))
                })
                .collect();
            self.radius = self.radius.max(r + 1.0);
        }
    }

    /// Makes the body a wheel: whatever its voxels look like, it touches the world as a true circle of `radius` in its
    /// own x-y plane, about its centre of mass, so it rolls smoothly instead of bumping from corner to corner.
    pub fn make_wheel(&mut self, radius: f32) {
        self.wheel = Some(radius);
        self.refresh();
    }

    /// Pins or frees the body. Pinned bodies stay where they are until freed.
    pub fn set_anchored(&mut self, anchored: bool) {
        self.anchored = anchored;
        self.refresh();
    }

    /// Mass, counting one voxel of wood as 1.
    pub fn mass(&self) -> f32 { self.voxels.len() as f32 * self.density }

    /// What the body is made of, against wood at 1. Water is 1.6, so anything denser than that sinks. Leaves are
    /// about 0.2, stone 3, iron 12.
    pub fn set_density(&mut self, density: f32) {
        self.density = density.max(0.01);
        self.refresh();
    }

    /// Distance from `pos` within which all of the body lies.
    pub(crate) fn reach(&self) -> f32 { self.radius }

    /// The body's orientation as its axes (columns).
    pub fn axes(&self) -> Mat3 { self.rot.axes() }

    /// Voxel coordinates to world position.
    pub fn to_world(&self, p: Vec3, axes: &Mat3) -> Vec3 { add(self.pos, mul(axes, sub(p, self.com))) }

    /// World position to voxel coordinates.
    pub fn to_local(&self, w: Vec3, axes: &Mat3) -> Vec3 { add(self.com, mul_t(axes, sub(w, self.pos))) }

    /// Velocity of the material at world point `p`.
    pub fn velocity_at(&self, p: Vec3) -> Vec3 { add(self.vel, cross(self.ang, sub(p, self.pos))) }

    fn inv_inertia_world(&self, v: Vec3) -> Vec3 {
        let axes = self.axes();
        mul(&axes, mul(&self.inv_inertia, mul_t(&axes, v)))
    }

    /// Effective inverse mass along direction `n` at world point `p`.
    pub(crate) fn inverse_mass_along(&self, p: Vec3, n: Vec3) -> f32 {
        if let Some(s) = &self.shaft {
            let lever = dot(s.axis, cross(sub(p, s.point), n));
            return lever * lever / s.inertia;
        }
        let r = sub(p, self.pos);
        self.inv_mass + dot(n, cross(self.inv_inertia_world(cross(r, n)), r))
    }

    /// How the velocity at `p` changes for a unit impulse `e` there.
    fn response(&self, p: Vec3, e: Vec3) -> Vec3 {
        if let Some(s) = &self.shaft {
            let r = sub(p, s.point);
            return cross(scale(s.axis, dot(s.axis, cross(r, e)) / s.inertia), r);
        }
        let r = sub(p, self.pos);
        add(scale(e, self.inv_mass), cross(self.inv_inertia_world(cross(r, e)), r))
    }

    /// How readily the body is shoved out of an overlap. One on a shaft is not.
    fn give(&self) -> f32 { if self.shaft.is_some() { 0.0 } else { self.inv_mass } }

    pub(crate) fn push(&mut self, p: Vec3, impulse: Vec3) {
        if let Some(s) = &mut self.shaft {
            s.speed += dot(s.axis, cross(sub(p, s.point), impulse)) / s.inertia;
            self.follow_shaft();
            return;
        }
        let r = sub(p, self.pos);
        self.vel = add(self.vel, scale(impulse, self.inv_mass));
        self.ang = add(self.ang, self.inv_inertia_world(cross(r, impulse)));
    }
}

/// Contact points round a wheel.
const RIM_POINTS: usize = 96;

/// Holds a point of one body to a point of another, or to a point in the world that the game moves (a hand on a
/// handle). Unlike a rope it pushes as well as pulls. Both points turn freely about each other.
#[derive(Clone, Debug)]
pub struct Joint {
    pub body: usize,
    /// The held point, in the body's voxel coordinates.
    pub at: Vec3,
    pub other: Option<usize>,
    /// The matching point: in `other`'s voxel coordinates, or in the world when `other` is `None`.
    pub anchor: Vec3,
}

/// How fast a stretched rope takes up its slack, per second, and the fastest it will reel.
const ROPE_STIFFNESS: f32 = 20.0;
/// How upright (cosine of the tilt, about 35 degrees) a body must be to wear its sprite.
const UPRIGHT: f32 = 0.82;
/// The share of a joint's gap closed each substep, and the fastest it is closed.
const JOINT_CORRECT: f32 = 0.2;
const JOINT_MAX_SPEED: f32 = 40.0;
/// Default breaking points, and the mass of a voxel's length of chain.
const ROPE_STRENGTH: f32 = 30_000.0;
const CHAIN_STRENGTH: f32 = 250_000.0;
const CHAIN_MASS: f32 = 0.5;
/// How long a jolt has to last to count against a rope's strength, seconds.
const SHOCK_TIME: f32 = 0.1;
/// Water's density against wood, and how quickly it takes hold of what is in it.
const WATER_DENSITY: f32 = 1.6;
const WATER_DRAG: f32 = 3.0;
const ROPE_MAX_REEL: f32 = 40.0;

/// A rope from a spike driven into one voxel of a body to a point the game moves (a hand, a hitch, a winch). It only
/// pulls: while the two ends are closer than `length` it hangs slack and does nothing.
#[derive(Clone, Debug)]
pub struct Rope {
    pub body: usize,
    /// The voxel the spike is in. It follows the body when the body is cut.
    pub cell: Cell,
    /// The body the other end is tied to, to lash one thing to another.
    pub other: Option<usize>,
    /// The other end: in `other`'s voxel coordinates, or in the world when `other` is `None` (move it every frame).
    pub end: Vec3,
    pub length: f32,
    /// The hardest the rope can pull. Below what it takes to move the load, the load stays put.
    pub max_force: f32,
    /// The average pull over the last step, for the game (slow the player, snap the rope).
    pub tension: f32,
    /// The pull smoothed over about a tenth of a second, so that one jolt is not the end of a rope.
    pub load: f32,
    /// The rope breaks when `load` passes this. A voxel of wood hanging still weighs its mass times gravity.
    pub strength: f32,
    pub broken: bool,
    /// Stretched to its full length, rather than hanging slack.
    pub taut: bool,
    /// A chain: much stronger, heavy, and hardly troubled by wind or water.
    pub chain: bool,
    impulse: f32,
    /// The points that are drawn, and the share of them hanging free.
    pub(crate) links: Vec<Link>,
    pub(crate) suspended: f32,
}

impl Rope {
    /// A chain tied the same way as a rope.
    pub fn chain(body: usize, cell: Cell, end: Vec3, length: f32) -> Self {
        Rope { chain: true, strength: CHAIN_STRENGTH, ..Self::new(body, cell, end, length) }
    }

    pub fn new(body: usize, cell: Cell, end: Vec3, length: f32) -> Self {
        Rope { body, cell, other: None, end, length, max_force: f32::INFINITY, tension: 0.0, load: 0.0, strength: ROPE_STRENGTH, broken: false, taut: false, chain: false, impulse: 0.0, links: Vec::new(), suspended: 1.0 }
    }
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    body: usize,
    /// `None` for the static world.
    other: Option<usize>,
    point: Vec3,
    /// Points from the other side into `body`.
    normal: Vec3,
    depth: f32,
    /// Closing speed the solver aims for: 0, or a rebound when `bounce` is set.
    target: f32,
    /// Impulse built up over the solver's passes. It may shrink again, but never pulls.
    normal_impulse: f32,
    friction_impulse: Vec3,
}

impl Contact {
    fn new(body: usize, other: Option<usize>, point: Vec3, normal: Vec3, depth: f32) -> Self {
        Contact { body, other, point, normal, depth, target: 0.0, normal_impulse: 0.0, friction_impulse: [0.0; 3] }
    }
}

/// If `p` is inside a solid cell of `v`, the direction out of that cell through its nearest open face, and how deep.
/// A face only counts when the cell beyond it is empty: a point on the edge of a floor must be pushed up, not sideways
/// into more floor. Deep inside a solid with every side closed, it falls back to the nearest face of all.
fn cell_of(p: Vec3) -> Cell { (p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32) }

pub(crate) fn penetration(v: &Voxels, p: Vec3) -> Option<(Vec3, f32)> {
    let c = (p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32);
    if !v.contains_key(&c) {
        return None;
    }
    let f = [p[0] - c.0 as f32, p[1] - c.1 as f32, p[2] - c.2 as f32];
    // (distance to the face, outward normal, the cell beyond the face)
    let faces = [
        (f[0], [-1.0, 0.0, 0.0], (-1, 0, 0)),
        (1.0 - f[0], [1.0, 0.0, 0.0], (1, 0, 0)),
        (f[1], [0.0, -1.0, 0.0], (0, -1, 0)),
        (1.0 - f[1], [0.0, 1.0, 0.0], (0, 1, 0)),
        (f[2], [0.0, 0.0, -1.0], (0, 0, -1)),
        (1.0 - f[2], [0.0, 0.0, 1.0], (0, 0, 1)),
    ];
    let open = |&&(_, _, d): &&(f32, Vec3, Cell)| !v.contains_key(&(c.0 + d.0, c.1 + d.1, c.2 + d.2));
    let nearest = |best: Option<(f32, Vec3)>, cand: &(f32, Vec3, Cell)| match best {
        Some(b) if b.0 <= cand.0 => Some(b),
        _ => Some((cand.0, cand.1)),
    };
    let pick = faces.iter().filter(open).fold(None, nearest).or_else(|| faces.iter().fold(None, nearest));
    // Merely touching is not penetrating. (Returning the next face instead would shove a point resting on a floor
    // out through its underside.)
    let pick = pick.filter(|&(depth, _)| depth > EDGE);
    pick.map(|(depth, normal)| (normal, depth))
}

#[derive(Clone, Debug)]
pub struct Physics {
    pub gravity: Vec3,
    /// Solid cells that never move: terrain, walls, the floor.
    pub statics: Voxels,
    pub bodies: Vec<Body>,
    pub ropes: Vec<Rope>,
    /// Shafts in mesh with each other. See [`Physics::gear`].
    pub gears: Vec<Gear>,
    /// Bodies joined to each other do not collide with each other.
    pub joints: Vec<Joint>,
    /// Coulomb friction coefficient.
    pub friction: f32,
    /// Bounciness of contacts, 0 (dead stop) to 1 (perfect bounce).
    pub bounce: f32,
    /// Fraction of speed lost per second to air drag.
    pub damping: f32,
    /// The wind's velocity, voxels per second. About 20 is a breeze on 25 cm voxels, 100 a gale.
    pub wind: Vec3,
    /// How much the wind rises and falls, 0 (steady) to 1.
    pub gust: f32,
    /// How hard moving air pushes on each open face.
    pub air: f32,
    /// Liquid in the world, if there is any.
    pub water: Option<Water>,
    /// What each material number is made of. See [`Stuff`].
    pub materials: BTreeMap<u8, Stuff>,
    /// Arrows and other shot, in flight or stuck in things.
    pub shots: Vec<Shot>,
    /// Splinters and smoke from hits and blasts, for show.
    pub chips: Vec<Chip>,
    /// Powder smoke in the air. See [`crate::gun`].
    pub smoke: Vec<Puff>,
    pub(crate) flashes: Vec<Flash>,
    /// Falling rain, if it is raining. See [`crate::rain`].
    pub rain: Option<Rain>,
    /// Boilers making steam. See [`crate::steam`].
    pub boilers: Vec<Boiler>,
    /// Fog lying on the ground, if there is any. See [`crate::fog`].
    pub fog: Option<Fog>,
    /// What the shots struck during the last step.
    pub hits: Vec<Impact>,
    /// Shock waves still spreading: where, how big, how old.
    pub(crate) booms: Vec<(Vec3, f32, f32)>,
    pub(crate) burning: BTreeMap<(Option<usize>, Cell), Burn>,
    pub(crate) fire_clock: f32,
    pressure_clock: f32,
    pub(crate) time: f32,
}

impl Physics {
    /// An empty world with Earth gravity (9.81 blocks per second squared, so one block is one metre).
    pub fn new(statics: Voxels) -> Self {
        Self { gravity: [0.0, -9.81, 0.0], statics, bodies: Vec::new(), ropes: Vec::new(), gears: Vec::new(), joints: Vec::new(), friction: 0.6, bounce: 0.0, damping: 0.02, wind: [0.0; 3], gust: 0.0, air: 0.002, water: None, materials: BTreeMap::new(), shots: Vec::new(), chips: Vec::new(), smoke: Vec::new(), flashes: Vec::new(), hits: Vec::new(), rain: None, boilers: Vec::new(), fog: None, booms: Vec::new(), burning: BTreeMap::new(), fire_clock: 0.0, pressure_clock: 0.0, time: 0.0 }
    }

    /// Lashes the voxel `cell` of `body` to the world point `point` on `other`, just tight as things stand now.
    pub fn lash(&mut self, body: usize, cell: Cell, other: usize, point: Vec3) {
        let mut rope = Rope::new(body, cell, [0.0; 3], 0.0);
        rope.other = Some(other);
        rope.end = self.bodies[other].to_local(point, &self.bodies[other].axes());
        rope.length = self.spike_point(&rope).map_or(0.0, |p| len(sub(point, p)));
        self.ropes.push(rope);
    }

    /// Where a rope's other end is in the world.
    pub fn end_point(&self, rope: &Rope) -> Vec3 {
        match rope.other {
            Some(j) => self.bodies[j].to_world(rope.end, &self.bodies[j].axes()),
            None => rope.end,
        }
    }

    /// Adds a body and returns its index. Indices stay valid for the life of the world (cut bodies are reused).
    pub fn add(&mut self, body: Body) -> usize {
        self.bodies.push(body);
        self.bodies.len() - 1
    }

    /// Joins two bodies so they can only turn relative to each other about `axis`, through the world point `point`
    /// (a wheel on an axle, a door on its post).
    pub fn hinge(&mut self, a: usize, b: usize, point: Vec3, axis: Vec3) {
        let along = scale(axis, 2.0 / len(axis).max(1e-6));
        for p in [sub(point, along), add(point, along)] {
            let at = self.bodies[a].to_local(p, &self.bodies[a].axes());
            let anchor = self.bodies[b].to_local(p, &self.bodies[b].axes());
            self.joints.push(Joint { body: a, at, other: Some(b), anchor });
        }
    }

    /// Advances the world by `dt` seconds, in substeps no longer than [`MAX_SUBSTEP`].
    pub fn step(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let n = (dt / MAX_SUBSTEP).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        self.time += dt;
        let wind = self.wind_now();
        if let Some(water) = &mut self.water {
            water.step(dt, self.gravity, wind, &self.statics, &mut self.bodies);
        }
        for rope in &mut self.ropes {
            rope.tension = 0.0;
        }
        for _ in 0..n {
            self.substep(h);
        }
        // The pull averaged over the whole step: a jerky rope may be slack in any one substep.
        for rope in &mut self.ropes {
            rope.tension /= dt;
            rope.load += (rope.tension - rope.load) * (dt / SHOCK_TIME).min(1.0);
            if rope.load > rope.strength {
                rope.broken = true;
            }
        }
        for k in 0..self.ropes.len() {
            let rope = &self.ropes[k];
            let taut = !rope.broken && self.spike_point(rope).is_some_and(|p| len(sub(self.end_point(rope), p)) > rope.length - 0.05);
            self.ropes[k].taut = taut;
        }
        self.hang_ropes(dt);
        self.step_shots(dt);
        self.step_steam(dt);
        self.step_smoke(dt);
        self.step_fog(dt);
        self.step_rain(dt);
        self.step_fire(dt);
        self.pressure_clock += dt;
        if self.pressure_clock >= 0.2 {
            self.pressure_clock = 0.0;
            self.burst();
        }
    }

    /// The wind this instant, gusts and all.
    pub fn wind_now(&self) -> Vec3 {
        let swell = 0.6 * (self.time * 2.3).sin() + 0.4 * (self.time * 5.1 + 1.7).sin();
        scale(self.wind, 1.0 + self.gust * swell)
    }

    /// Whether something static close upwind keeps the wind off `p`.
    pub fn sheltered(&self, p: Vec3, wind: Vec3) -> bool {
        let speed = len(wind);
        speed > 0.0
            && (1..=10).any(|k| {
                let q = sub(p, scale(wind, k as f32 / speed));
                self.statics.contains_key(&(q[0].floor() as i32, q[1].floor() as i32, q[2].floor() as i32))
            })
    }

    /// Static blocks give way where the water standing against them is deeper than they can hold.
    fn burst(&mut self) {
        let Some(water) = &self.water else { return };
        let mut broken = Vec::new();
        for ((x, z), level) in water.levels() {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let mut y = level.floor() as i32;
                while level - y as f32 <= 32.0 && y > -32 {
                    let c = (x + dx, y, z + dz);
                    match self.statics.get(&c) {
                        Some(&m) if level - y as f32 > self.stuff(m).holds => broken.push(c),
                        Some(_) => {}
                        // Below the water's own floor there is nothing to push against.
                        None if self.statics.contains_key(&(x, y, z)) => break,
                        None => {}
                    }
                    y -= 1;
                }
            }
        }
        // What stood on a part that gave way goes with it.
        for k in 0..broken.len() {
            let mut c = broken[k];
            let m = self.statics.get(&c).copied();
            while self.statics.get(&(c.0, c.1 + 1, c.2)).copied() == m {
                c.1 += 1;
                broken.push(c);
            }
        }
        broken.sort_unstable();
        broken.dedup();
        if !broken.is_empty() {
            self.break_cells(None, &broken, [0.0; 3]);
        }
    }

    /// Wind, water and the weight of chains, for one substep.
    fn elements(&mut self, h: f32) {
        let wind = self.wind_now();
        if wind != [0.0; 3] {
            for i in 0..self.bodies.len() {
                let b = &self.bodies[i];
                if b.anchored || b.shaft.is_some() || b.voxels.is_empty() || self.sheltered(b.pos, wind) {
                    continue;
                }
                let past = sub(wind, b.vel);
                let speed = len(past).max(1e-6);
                let dir = scale(past, 1.0 / speed);
                let shown = mul_t(&b.axes(), dir);
                let area: f32 = (0..3).map(|k| shown[k].abs() * b.faces[k]).sum();
                let dv = (self.air * area * b.sail * speed * speed * h * b.inv_mass).min(speed);
                self.bodies[i].vel = add(self.bodies[i].vel, scale(dir, dv));
            }
        }
        if let Some(water) = &self.water {
            for b in self.bodies.iter_mut().filter(|b| !b.anchored && b.shaft.is_none()) {
                let axes = b.axes();
                for &c in b.voxels.clone().keys() {
                    let at = b.to_world(centre(c), &axes);
                    let Some((level, flow)) = water.level(at, &self.statics) else { continue };
                    let under = (level - (at[1] - 0.5)).clamp(0.0, 1.0);
                    if under <= 0.0 {
                        continue;
                    }
                    let lift = scale(self.gravity, -WATER_DENSITY * under * h);
                    let drag = scale(sub(flow, b.velocity_at(at)), WATER_DENSITY * WATER_DRAG * under * h);
                    b.push(at, add(lift, drag));
                }
            }
        }
        for k in 0..self.ropes.len() {
            let rope = &self.ropes[k];
            if !rope.chain {
                continue;
            }
            let Some(p) = self.spike_point(rope) else { continue };
            let (body, other, end) = (rope.body, rope.other, self.end_point(rope));
            let half = scale(self.gravity, CHAIN_MASS * rope.length * 0.5 * rope.suspended * h);
            self.bodies[body].push(p, half);
            if let Some(j) = other {
                self.bodies[j].push(end, half);
            }
        }
    }

    fn substep(&mut self, h: f32) {
        let g = self.gravity;
        for b in self.bodies.iter_mut().filter(|b| !b.anchored) {
            if b.shaft.is_some() {
                // On a shaft, weight only counts where it is off balance.
                b.push(b.pos, scale(g, b.mass() * h));
            } else {
                b.vel = add(b.vel, scale(g, h));
            }
        }
        self.elements(h);
        self.fill_sails(h);
        self.brake_shafts(h);
        let mut contacts = self.contacts();
        if self.bounce > 0.0 {
            for c in contacts.iter_mut() {
                let vn = dot(self.closing_velocity(c), c.normal);
                c.target = (-vn * self.bounce).max(0.0);
            }
        }
        for rope in &mut self.ropes {
            rope.impulse = 0.0;
        }
        for _ in 0..ITERATIONS {
            for c in contacts.iter_mut() {
                self.solve(c);
            }
            self.solve_ropes(h);
            self.solve_joints(h);
            self.solve_gears(h);
        }
        for rope in &mut self.ropes {
            rope.tension += rope.impulse;
        }
        self.correct(&contacts);
        for b in self.bodies.iter_mut().filter(|b| !b.anchored) {
            if b.shaft.is_some() {
                b.turn(h);
                continue;
            }
            b.pos = add(b.pos, scale(b.vel, h));
            b.rot = b.rot.integrate(b.ang, h);
            let keep = (1.0 - self.damping * h).max(0.0);
            b.vel = scale(b.vel, keep);
            b.ang = scale(b.ang, keep);
        }
    }

    fn contacts(&self) -> Vec<Contact> {
        let mut out = Vec::new();
        for (i, b) in self.bodies.iter().enumerate() {
            if b.anchored || b.voxels.is_empty() {
                continue;
            }
            let axes = b.axes();
            for &local in &b.samples {
                let p = b.to_world(local, &axes);
                if let Some((n, depth)) = penetration(&self.statics, p) {
                    out.push(Contact::new(i, None, p, n, depth));
                }
                for (j, o) in self.bodies.iter().enumerate() {
                    if j == i || o.voxels.is_empty() || len(sub(p, o.pos)) > o.radius || self.joined(i, j) {
                        continue;
                    }
                    let oa = o.axes();
                    if let Some((n, depth)) = penetration(&o.voxels, o.to_local(p, &oa)) {
                        out.push(Contact::new(i, Some(j), p, mul(&oa, n), depth));
                    }
                }
            }
        }
        out
    }

    fn other_velocity(&self, c: &Contact) -> Vec3 {
        match c.other {
            Some(j) => self.bodies[j].velocity_at(c.point),
            None => [0.0; 3],
        }
    }

    fn effective_mass(&self, c: &Contact, dir: Vec3) -> f32 {
        let a = self.bodies[c.body].inverse_mass_along(c.point, dir);
        let b = c.other.map_or(0.0, |j| self.bodies[j].inverse_mass_along(c.point, dir));
        a + b
    }

    fn apply(&mut self, c: &Contact, impulse: Vec3) {
        self.bodies[c.body].push(c.point, impulse);
        if let Some(j) = c.other {
            self.bodies[j].push(c.point, scale(impulse, -1.0));
        }
    }

    fn closing_velocity(&self, c: &Contact) -> Vec3 {
        sub(self.bodies[c.body].velocity_at(c.point), self.other_velocity(c))
    }

    /// One pass of sequential impulses for a contact. Impulses are accumulated and clamped as a total, so a later
    /// pass can take back what an earlier one over-applied (four corners landing at once would otherwise bounce).
    fn solve(&mut self, c: &mut Contact) {
        let n = c.normal;
        let k = self.effective_mass(c, n);
        if k <= 0.0 {
            return;
        }
        let vn = dot(self.closing_velocity(c), n);
        let total = (c.normal_impulse + (c.target - vn) / k).max(0.0);
        let applied = total - c.normal_impulse;
        c.normal_impulse = total;
        self.apply(c, scale(n, applied));

        // Friction: remove sliding velocity, but never more than friction * the normal push.
        let vrel = self.closing_velocity(c);
        let vt = sub(vrel, scale(n, dot(vrel, n)));
        let speed = len(vt);
        if speed <= 1e-6 {
            return;
        }
        let kt = self.effective_mass(c, scale(vt, 1.0 / speed));
        if kt <= 0.0 {
            return;
        }
        let mut total = sub(c.friction_impulse, scale(vt, 1.0 / kt));
        let limit = self.friction * c.normal_impulse;
        let size = len(total);
        if size > limit {
            total = scale(total, limit / size.max(1e-12));
        }
        let applied = sub(total, c.friction_impulse);
        c.friction_impulse = total;
        self.apply(c, applied);
    }

    /// Where a rope's spike is in the world, or `None` if its body or voxel is gone.
    pub fn spike_point(&self, rope: &Rope) -> Option<Vec3> {
        let b = self.bodies.get(rope.body)?;
        b.voxels.contains_key(&rope.cell).then(|| b.to_world(centre(rope.cell), &b.axes()))
    }

    fn solve_ropes(&mut self, h: f32) {
        for k in 0..self.ropes.len() {
            let Some(p) = self.spike_point(&self.ropes[k]).filter(|_| !self.ropes[k].broken) else { continue };
            let rope = &self.ropes[k];
            let (body, other, end) = (rope.body, rope.other, self.end_point(rope));
            let stretch = len(sub(end, p)) - rope.length;
            if stretch <= 0.0 {
                continue;
            }
            let n = scale(sub(end, p), 1.0 / len(sub(end, p)).max(1e-6));
            let inv = self.bodies[body].inverse_mass_along(p, n)
                + other.map_or(0.0, |j| self.bodies[j].inverse_mass_along(end, n));
            if inv <= 0.0 {
                continue;
            }
            let target = (stretch * ROPE_STIFFNESS).min(ROPE_MAX_REEL);
            let closing = sub(self.bodies[body].velocity_at(p), other.map_or([0.0; 3], |j| self.bodies[j].velocity_at(end)));
            let rope = &mut self.ropes[k];
            let total = (rope.impulse + (target - dot(closing, n)) / inv).clamp(0.0, rope.max_force * h);
            let applied = total - rope.impulse;
            rope.impulse = total;
            self.bodies[body].push(p, scale(n, applied));
            if let Some(j) = other {
                self.bodies[j].push(end, scale(n, -applied));
            }
        }
    }

    fn joined(&self, a: usize, b: usize) -> bool {
        (self.bodies[a].shaft.is_some() && self.bodies[b].shaft.is_some()) || self.joints.iter().any(|j| (j.body == a && j.other == Some(b)) || (j.body == b && j.other == Some(a)))
    }

    fn solve_joints(&mut self, h: f32) {
        for k in 0..self.joints.len() {
            let joint = &self.joints[k];
            let (i, other) = (joint.body, joint.other);
            let a = &self.bodies[i];
            let p = a.to_world(joint.at, &a.axes());
            let q = match other {
                Some(j) => self.bodies[j].to_world(joint.anchor, &self.bodies[j].axes()),
                None => joint.anchor,
            };
            let va = a.velocity_at(p);
            let vb = other.map_or([0.0; 3], |j| self.bodies[j].velocity_at(q));
            // Remove the relative velocity, plus a little to close any gap that has opened.
            let error = sub(p, q);
            let bias = scale(error, -(JOINT_CORRECT / h).min(JOINT_MAX_SPEED / len(error).max(1e-6)));
            let need = sub(bias, sub(va, vb));
            // How much each unit impulse along x, y and z changes the relative velocity.
            let response = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|e| {
                add(a.response(p, e), other.map_or([0.0; 3], |j| self.bodies[j].response(q, e)))
            });
            if a.inv_mass + other.map_or(0.0, |j| self.bodies[j].inv_mass) <= 0.0 {
                continue;
            }
            // Two things that can each only turn may have no way to close the gap.
            if dot(response[0], cross(response[1], response[2])).abs() < 1e-12 {
                continue;
            }
            let impulse = mul(&inverse(&response), need);
            self.bodies[i].push(p, impulse);
            if let Some(j) = other {
                self.bodies[j].push(q, scale(impulse, -1.0));
            }
        }
    }

    /// Pushes overlapping bodies apart. Each contact only adds what earlier contacts have not already moved along its
    /// normal, so many corners on one face do not add up to many times the push.
    fn correct(&mut self, contacts: &[Contact]) {
        let mut moved = vec![[0.0f32; 3]; self.bodies.len()];
        for c in contacts {
            let ki = self.bodies[c.body].give();
            let kj = c.other.map_or(0.0, |j| self.bodies[j].give());
            let sum = ki + kj;
            if sum <= 0.0 {
                continue;
            }
            let other = c.other.map_or([0.0; 3], |j| moved[j]);
            let done = dot(sub(moved[c.body], other), c.normal);
            let push = (c.depth - SLOP) * CORRECT - done;
            if push <= 0.0 {
                continue;
            }
            moved[c.body] = add(moved[c.body], scale(c.normal, push * ki / sum));
            if let Some(j) = c.other {
                moved[j] = sub(moved[j], scale(c.normal, push * kj / sum));
            }
        }
        for (b, m) in self.bodies.iter_mut().zip(moved) {
            b.pos = add(b.pos, m);
        }
    }

    /// Removes `remove` (cells of body `body`) and splits what is left into pieces that touch face to face. The
    /// first piece keeps index `body`; the others are added at the end. Each piece stays exactly where its own centre
    /// of mass was, and keeps the parent's velocity and pinning. Returns the indices of all the pieces.
    pub fn cut(&mut self, body: usize, remove: &[Cell]) -> Vec<usize> {
        let old = self.bodies[body].clone();
        let mut left = old.voxels.clone();
        for c in remove {
            left.remove(c);
        }
        let parts = components(&left);
        if parts.is_empty() {
            let mut gone = old.clone();
            gone.voxels = Voxels::new();
            gone.refresh();
            self.bodies[body] = gone;
            self.ropes.retain(|r| r.body != body && r.other != Some(body));
            self.burning.retain(|k, _| k.0 != Some(body));
            return Vec::new();
        }
        let axes = old.axes();
        let mut parts = parts;
        // A shaft stays with the piece that reaches nearest to it.
        if let Some(s) = &old.shaft {
            let reach = |part: &Voxels| {
                part.keys()
                    .map(|&c| {
                        let r = sub(old.to_world(centre(c), &axes), s.point);
                        len(sub(r, scale(s.axis, dot(r, s.axis))))
                    })
                    .fold(f32::INFINITY, f32::min)
            };
            parts.sort_by(|a, b| reach(a).total_cmp(&reach(b)));
        }
        let mut ids = Vec::with_capacity(parts.len());
        for (k, part) in parts.into_iter().enumerate() {
            let mut piece = Body::new(part, old.pos, old.anchored);
            let offset = mul(&axes, sub(piece.com, old.com));
            piece.pos = add(old.pos, offset);
            piece.rot = old.rot;
            piece.vel = old.vel;
            piece.ang = old.ang;
            piece.sail = old.sail;
            piece.set_density(old.density);
            piece.vanes = old.vanes.iter().copied().filter(|v| piece.voxels.contains_key(&cell_of(v.at))).collect();
            if let (0, Some(s)) = (k, &old.shaft) {
                let mut s = s.clone();
                let back = Quat::from_axis_angle(s.axis, -s.angle);
                s.offset = mul(&back.axes(), sub(piece.pos, s.point));
                piece.shaft = Some(s);
                piece.refresh();
                piece.follow_shaft();
            }
            if k == 0 {
                self.bodies[body] = piece;
                ids.push(body);
            } else {
                self.bodies.push(piece);
                ids.push(self.bodies.len() - 1);
            }
        }
        // Fire and stuck arrows stay with their voxels.
        let moved: Vec<(Cell, Burn)> = self.burning.iter().filter(|(k, _)| k.0 == Some(body)).map(|(k, &b)| (k.1, b)).collect();
        for (c, burn) in moved {
            self.burning.remove(&(Some(body), c));
            if let Some(&i) = ids.iter().find(|&&i| self.bodies[i].voxels.contains_key(&c)) {
                self.burning.insert((Some(i), c), burn);
            }
        }
        for shot in &mut self.shots {
            if let Some(stuck) = &mut shot.stuck
                && stuck.body == Some(body)
                && let Some(&i) = ids.iter().find(|&&i| self.bodies[i].voxels.contains_key(&stuck.cell))
            {
                stuck.body = Some(i);
            }
        }
        // A spike stays with whichever piece holds its voxel; if that voxel was removed, the rope comes away.
        let bodies = &self.bodies;
        self.ropes.retain_mut(|r| {
            if r.body != body {
                return true;
            }
            let holder = ids.iter().copied().find(|&i| bodies[i].voxels.contains_key(&r.cell));
            if let Some(i) = holder {
                r.body = i;
            }
            holder.is_some()
        });
        ids
    }

    /// Draws every body into `scene`. The pick object is the body's index. `color` gives each cell's colour.
    pub fn draw(&self, scene: &mut Scene, color: impl Fn(Cell, u8) -> [u8; 3]) {
        for (i, b) in self.bodies.iter().enumerate() {
            let axes = b.axes();
            // A sprite cannot lie down, so a body that has tipped over is drawn as its voxels.
            let worn = b.sprite.as_ref().filter(|_| axes[1][1] > UPRIGHT);
            if let (Some((sprite, scale)), Some(&first)) = (worn, b.voxels.keys().next()) {
                let mut foot = [0.0, f32::INFINITY, 0.0];
                for &c in b.voxels.keys() {
                    let at = b.to_world(centre(c), &axes);
                    foot = [foot[0] + at[0], foot[1].min(at[1] - 0.5), foot[2] + at[2]];
                }
                let n = b.voxels.len() as f32;
                let pick = Some(Pick { object: i as u32, cell: first });
                scene.add_sprite([foot[0] / n, foot[1], foot[2] / n], sprite.clone(), *scale, pick);
                continue;
            }
            for (&c, &m) in &b.voxels {
                let center = b.to_world(centre(c), &axes);
                scene.add_oriented(center, axes, self.char_color(i, c, color(c, m)), Some(Pick { object: i as u32, cell: c }));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::water::Water;

    fn floor() -> Voxels {
        let mut v = Voxels::new();
        for x in -16..16 {
            for z in -16..16 {
                v.insert((x, -1, z), 1);
            }
        }
        v
    }

    fn block(size: (i32, i32, i32), at: Cell) -> Voxels {
        let mut v = Voxels::new();
        for x in 0..size.0 {
            for y in 0..size.1 {
                for z in 0..size.2 {
                    v.insert((at.0 + x, at.1 + y, at.2 + z), 1);
                }
            }
        }
        v
    }

    fn lowest_point(p: &Physics, body: usize) -> f32 {
        let b = &p.bodies[body];
        let axes = b.axes();
        b.samples.iter().map(|&c| b.to_world(c, &axes)[1]).fold(f32::MAX, f32::min)
    }

    #[test]
    fn a_cube_dropped_on_the_floor_comes_to_rest_on_it() {
        let mut p = Physics::new(floor());
        let i = p.add(Body::new(block((1, 1, 1), (0, 4, 0)), [0.5, 4.5, 0.5], false));
        for _ in 0..600 {
            p.step(1.0 / 60.0);
        }
        let low = lowest_point(&p, i);
        assert!(low.abs() < 0.02, "resting lowest point {low}");
        assert!(len(p.bodies[i].vel) < 0.05, "still moving at {:?}", p.bodies[i].vel);
    }

    #[test]
    fn a_stack_of_two_cubes_stands() {
        let mut p = Physics::new(floor());
        let bottom = p.add(Body::new(block((1, 1, 1), (0, 0, 0)), [0.5, 0.5, 0.5], false));
        let top = p.add(Body::new(block((1, 1, 1), (0, 0, 0)), [0.5, 1.8, 0.5], false));
        for _ in 0..900 {
            p.step(1.0 / 60.0);
        }
        assert!(lowest_point(&p, bottom).abs() < 0.03);
        let top_low = lowest_point(&p, top);
        assert!((top_low - 1.0).abs() < 0.05, "top cube's bottom at {top_low}");
    }

    #[test]
    fn a_notched_tree_with_a_crown_to_one_side_topples_once_unpinned() {
        // A 2x2 trunk, 10 high, with the base cells on the +x side removed and a crown hanging out on that side. The
        // centre of mass is past the edge of what is left of the base, so once free it must fall toward +x.
        let mut tree = block((2, 10, 2), (0, 0, 0));
        tree.retain(|&(x, y, _), _| !(y == 0 && x == 1));
        tree.extend(block((3, 2, 2), (2, 8, 0)));
        let mut p = Physics::new(floor());
        let i = p.add(Body::at(tree, [0.0, 0.0, 0.0], true));
        for _ in 0..30 {
            p.step(1.0 / 60.0);
        }
        p.bodies[i].set_anchored(false);
        for _ in 0..600 {
            p.step(1.0 / 60.0);
        }
        let b = &p.bodies[i];
        assert!(b.pos[0] > 3.0, "the tree did not fall toward +x: centre at {:?}", b.pos);
        let tilt = b.axes()[1][1].acos().to_degrees();
        assert!(tilt > 60.0, "the tree is still standing: tilted {tilt} degrees");
        // It must be lying on the floor, not falling past it, and no longer moving.
        let low = lowest_point(&p, i);
        assert!(low.abs() < 0.05, "not resting on the floor: lowest point {low}");
        assert!(len(b.vel) < 0.1 && len(b.ang) < 0.1, "still moving: {:?} {:?}", b.vel, b.ang);
    }

    #[test]
    fn a_fast_falling_cube_lands_on_an_aligned_one() {
        let mut p = Physics::new(floor());
        p.add(Body::at(block((1, 1, 1), (0, 0, 0)), [0.0, 0.0, 0.0], false));
        let top = p.add(Body::at(block((1, 1, 1), (0, 0, 0)), [0.0, 16.0, 0.0], false));
        for _ in 0..240 {
            p.step(1.0 / 60.0);
        }
        let low = lowest_point(&p, top);
        assert!(low > 0.9, "fell into or through the cube below: bottom at {low}");
    }

    #[test]
    fn cutting_a_body_splits_it_and_the_top_piece_falls() {
        let mut p = Physics::new(floor());
        let tower = p.add(Body::new(block((1, 6, 1), (0, 0, 0)), [0.5, 3.0, 0.5], false));
        p.bodies[tower].set_anchored(true);
        // Remove two layers in the middle: the bottom two and the top two cells become separate pieces.
        let cut: Vec<Cell> = vec![(0, 2, 0), (0, 3, 0)];
        let ids = p.cut(tower, &cut);
        assert_eq!(ids.len(), 2);
        let top = ids[1];
        p.bodies[top].set_anchored(false);
        let start = p.bodies[top].pos[1];
        for _ in 0..120 {
            p.step(1.0 / 60.0);
        }
        assert!(p.bodies[top].pos[1] < start - 0.5, "the top piece did not fall");
    }

    #[test]
    fn a_beam_rests_across_another_one() {
        let mut p = Physics::new(floor());
        p.add(Body::at(block((9, 1, 1), (0, 0, 0)), [-4.0, 0.0, 0.0], false));
        let top = p.add(Body::at(block((1, 1, 9), (0, 0, 0)), [0.0, 3.0, -4.0], false));
        for _ in 0..300 {
            p.step(1.0 / 60.0);
        }
        let low = lowest_point(&p, top);
        assert!(low > 0.9, "the crossing beam sank into the one below: bottom at {low}");
    }

    #[test]
    fn a_rope_drags_a_log_and_a_weak_one_cannot() {
        for (max_force, should_move) in [(f32::INFINITY, true), (20.0, false)] {
            let mut p = Physics::new(floor());
            let log = p.add(Body::at(block((6, 1, 1), (0, 0, 0)), [-8.0, 0.0, 0.0], false));
            let mut rope = Rope::new(log, (5, 0, 0), [-1.0, 1.0, 0.5], 2.0);
            rope.max_force = max_force;
            p.ropes.push(rope);
            let start = p.bodies[log].pos[0];
            for i in 0..180 {
                p.ropes[0].end[0] = -1.0 + i as f32 / 30.0;
                p.step(1.0 / 60.0);
            }
            let moved = p.bodies[log].pos[0] - start;
            if should_move {
                assert!(moved > 4.0, "the log only moved {moved}");
                assert!(len(sub(p.ropes[0].end, p.spike_point(&p.ropes[0]).unwrap())) < 3.0, "the rope stretched");
            } else {
                assert!(moved < 0.5, "a 20 N rope should not move a 6 kg log against friction: {moved}");
            }
        }
    }

    #[test]
    fn a_spike_follows_its_voxel_when_the_body_is_cut() {
        let mut p = Physics::new(floor());
        let log = p.add(Body::at(block((5, 1, 1), (0, 0, 0)), [0.0, 0.0, 0.0], false));
        p.ropes.push(Rope::new(log, (4, 0, 0), [8.0, 1.0, 0.5], 4.0));
        let ids = p.cut(log, &[(2, 0, 0)]);
        assert_eq!(p.ropes[0].body, ids[1]);
        p.cut(ids[1], &[(4, 0, 0)]);
        assert!(p.ropes.is_empty(), "removing the spiked voxel frees the rope");
    }

    #[test]
    fn drawing_a_body_puts_its_cubes_in_the_scene() {
        let mut p = Physics::new(Voxels::new());
        p.add(Body::new(block((2, 1, 1), (0, 0, 0)), [1.0, 0.5, 0.5], false));
        let mut scene = Scene::new();
        p.draw(&mut scene, |_, _| [200, 100, 50]);
        assert_eq!(scene.cubes().len(), 2);
    }

    #[test]
    fn a_sprite_body_collides_as_voxels_until_it_tips_or_is_cut() {
        let mut p = Physics::new(floor());
        let id = p.add(Body::at(block((2, 3, 2), (0, 0, 0)), [0.0, 4.0, 0.0], false));
        p.bodies[id].sprite = Some((Arc::new(Sprite::from_art(&["#"], |_| Some(0xffffff))), 8));
        for _ in 0..120 {
            p.step(1.0 / 60.0);
        }
        let mut scene = Scene::new();
        p.draw(&mut scene, |_, _| [0; 3]);
        assert_eq!((scene.sprites().len(), scene.cubes().len()), (1, 0));
        assert!(scene.sprites()[0].foot[1].abs() < 0.05, "the voxels landed on the floor");

        p.bodies[id].rot = Quat::from_axis_angle([0.0, 0.0, 1.0], 1.5);
        let mut scene = Scene::new();
        p.draw(&mut scene, |_, _| [0; 3]);
        assert_eq!((scene.sprites().len(), scene.cubes().len()), (0, 12));

        p.cut(id, &[(0, 0, 0)]);
        assert!(p.bodies[id].sprite.is_none());
    }

    #[test]
    fn a_pulled_cart_rolls_its_wheels_and_keeps_its_load() {
        let mut statics = Voxels::new();
        for x in -10..60 {
            for z in -10..20 {
                statics.insert((x, -1, z), 1);
            }
        }
        let mut p = Physics::new(statics);
        p.gravity = [0.0, -39.24, 0.0];
        let mut bed = block((14, 1, 8), (0, 0, 0));
        for x in 0..14 {
            for y in 1..3 {
                bed.insert((x, y, 0), 1);
                bed.insert((x, y, 7), 1);
            }
        }
        let bed = p.add(Body::at(bed, [0.0, 3.0, 0.0], false));
        let load = p.add(Body::at(block((2, 2, 2), (0, 0, 0)), [6.0, 4.0, 3.0], false));
        let wheels = [-1.5, 9.5].map(|z| {
            let mut disc = Voxels::new();
            for x in -3..=3 {
                for y in -3..=3 {
                    if x * x + y * y <= 10 {
                        disc.insert((x, y, 0), 1);
                    }
                }
            }
            let mut w = Body::at(disc, [6.5, 3.0, z - 0.5], false);
            w.make_wheel(3.5);
            let centre = w.pos;
            let w = p.add(w);
            p.hinge(bed, w, centre, [0.0, 0.0, 1.0]);
            w
        });
        let hand = [16.0, 3.5, 4.0];
        p.joints.push(Joint { body: bed, at: [16.0, 0.5, 4.0], other: None, anchor: hand });
        let mut turned = [0.0f32; 2];
        let start = p.bodies[bed].pos;
        for tick in 0..300 {
            let walked = (tick as f32 - 60.0).clamp(0.0, 180.0) * 0.1;
            p.joints.last_mut().unwrap().anchor = [hand[0] + walked, hand[1], hand[2]];
            p.step(1.0 / 60.0);
            for (t, &w) in turned.iter_mut().zip(&wheels) {
                *t += p.bodies[w].ang[2] / 60.0;
            }
        }
        let gone = p.bodies[bed].pos[0] - start[0];
        assert!((gone - 18.0).abs() < 1.5, "the cart moved {gone}");
        for (t, &w) in turned.iter().zip(&wheels) {
            // Rolling forward along +x turns clockwise about +z, one radian per radius travelled.
            assert!((-t - gone / 3.5).abs() < 0.9, "wheel turned {t} for {gone}");
            assert!((p.bodies[w].pos[1] - 3.5).abs() < 0.3, "wheel height {}", p.bodies[w].pos[1]);
        }
        let at = sub(p.bodies[load].pos, p.bodies[bed].pos);
        assert!(at[0].abs() < 8.0 && at[1] > 0.0 && at[2].abs() < 4.0, "the load fell out: {at:?}");
    }

    #[test]
    fn lashing_holds_a_load_on_a_steep_tilt() {
        let slide = |lashed: bool| {
            let mut p = Physics::new(floor());
            let deck = p.add(Body::at(block((8, 1, 8), (0, 0, 0)), [0.0, 4.0, 0.0], true));
            let log = p.add(Body::at(block((6, 2, 2), (0, 0, 0)), [1.0, 5.0, 3.0], false));
            if lashed {
                for x in [0, 5] {
                    let top = [1.5 + x as f32, 6.5, 3.5];
                    for z in [0.0, 8.0] {
                        p.lash(log, (x, 1, 0), deck, [top[0], 5.0, z]);
                    }
                }
            }
            p.gravity = [0.0, -7.0, 7.0]; // as if tipped 45 degrees sideways
            for _ in 0..180 {
                p.step(1.0 / 60.0);
            }
            p.bodies[log].pos[2] - 4.0
        };
        assert!(slide(false) > 3.0, "a loose log slides off");
        assert!(slide(true) < 1.0, "a lashed one stays: {}", slide(true));
    }

    #[test]
    fn a_rope_breaks_past_its_strength_and_a_chain_holds() {
        let hang = |mut rope: Rope, strength: Option<f32>| {
            let mut p = Physics::new(Voxels::new());
            p.add(Body::at(block((1, 8, 1), (0, 0, 0)), [0.0, -6.0, 0.0], false)); // hangs dead straight
            rope.strength = strength.unwrap_or(rope.strength);
            p.ropes.push(rope);
            for _ in 0..240 {
                p.step(1.0 / 60.0);
            }
            (p.ropes[0].broken, p.ropes[0].taut, p.ropes[0].load, p.bodies[0].pos[1])
        };
        let rope = Rope::new(0, (0, 7, 0), [0.5, 6.0, 0.5], 4.5);
        let (broken, taut, load, y) = hang(rope.clone(), Some(200.0));
        assert!(!broken && taut && y > -3.0, "a strong enough rope holds: {y}");
        assert!((load - 8.0 * 9.81).abs() < 20.0, "it carries the weight: {load}");
        let (broken, taut, _, y) = hang(rope, Some(40.0));
        assert!(broken && !taut && y < -12.0, "a weak one snaps and the load falls: {y}");
        let (broken, ..) = hang(Rope::chain(0, (0, 7, 0), [0.5, 6.0, 0.5], 4.5), None);
        assert!(!broken);
    }

    #[test]
    fn a_slack_rope_sags_and_wind_blows_it_but_hardly_moves_a_chain() {
        let run = |chain: bool, wind: f32| {
            let mut p = Physics::new(Voxels::new());
            p.add(Body::at(block((1, 1, 1), (0, 0, 0)), [0.0, 10.0, 0.0], true));
            let end = [8.5, 10.5, 0.5];
            p.ropes.push(if chain { Rope::chain(0, (0, 0, 0), end, 12.0) } else { Rope::new(0, (0, 0, 0), end, 12.0) });
            p.wind = [0.0, 0.0, wind];
            for _ in 0..300 {
                p.step(1.0 / 60.0);
            }
            let mut scene = Scene::new();
            p.draw(&mut scene, |_, _| [0; 3]);
            (p.ropes[0].taut, p.ropes[0].middle())
        };
        let (taut, still) = run(false, 0.0);
        assert!(!taut && still[1] < 8.0, "slack rope hangs below its ends: {still:?}");
        let (rope, chain) = (run(false, 30.0).1, run(true, 30.0).1);
        assert!(rope[2] - still[2] > 2.0, "the rope is blown aside: {rope:?}");
        assert!(rope[2] > 3.0 * (chain[2] - still[2]), "the chain barely: {chain:?}");
    }

    #[test]
    fn wind_shifts_light_things_unless_they_are_sheltered() {
        let blow = |density: f32, wall: bool| {
            let mut statics = floor();
            if wall {
                for x in -3..6 {
                    for y in 0..4 {
                        statics.insert((x, y, -3), 1);
                    }
                }
            }
            let mut p = Physics::new(statics);
            let id = p.add(Body::at(block((2, 2, 2), (0, 0, 0)), [0.0, 0.0, 0.0], false));
            p.bodies[id].set_density(density);
            p.wind = [0.0, 0.0, 60.0];
            for _ in 0..90 {
                p.step(1.0 / 60.0);
            }
            p.bodies[id].pos[2] - 1.0
        };
        assert!(blow(0.15, false) > 2.0, "leaves blow away");
        assert!(blow(3.0, false).abs() < 0.3, "stone does not");
        assert!(blow(0.15, true).abs() < 0.3, "nor what a wall shelters");
    }

    #[test]
    fn water_settles_floats_wood_and_sinks_iron() {
        let mut statics = Voxels::new();
        for x in -1..13 {
            for z in -1..9 {
                statics.insert((x, -1, z), 1);
                if x == -1 || x == 12 || z == -1 || z == 8 {
                    for y in 0..8 {
                        statics.insert((x, y, z), 1);
                    }
                }
            }
        }
        let mut p = Physics::new(statics);
        p.gravity = [0.0, -39.24, 0.0];
        let mut water = Water::new();
        water.fill([0.0, 0.0, 0.0], [12.0, 4.0, 8.0]);
        let drops = water.drops.len();
        p.water = Some(water);
        let wood = p.add(Body::at(block((2, 2, 2), (0, 0, 0)), [2.0, 4.0, 3.0], false));
        let iron = p.add(Body::at(block((2, 2, 2), (0, 0, 0)), [8.0, 4.0, 3.0], false));
        p.bodies[iron].set_density(12.0);
        for _ in 0..300 {
            p.step(1.0 / 60.0);
        }
        let water = p.water.as_ref().unwrap();
        assert_eq!(water.drops.len(), drops, "nothing leaks out of the tank");
        assert!(water.drops.iter().all(|d| d.pos[0] > -0.5 && d.pos[0] < 12.5 && d.pos[1] > -0.5 && d.pos[1] < 8.0));
        let level = water.surface(6, 1).unwrap();
        let (wood, iron) = (p.bodies[wood].pos[1], p.bodies[iron].pos[1]);
        println!("level {level:.2} wood {wood:.2} iron {iron:.2}");
        assert!(level > 2.0 && level < 5.5, "level {level}");
        assert!(wood > level - 1.2 && wood < level + 0.8, "wood floats at {wood} in {level}");
        assert!(iron < 1.4, "iron sinks: {iron}");
    }

    #[test]
    fn gears_keep_their_ratio_and_loads_slow_the_whole_train() {
        let mut p = Physics::new(Voxels::new());
        let ids = [0.0, 10.0, 20.0].map(|x| {
            let id = p.add(Body::at(block((3, 3, 1), (0, 0, 0)), [x, 0.0, 0.0], false));
            p.mount(id, [x + 1.5, 1.5, 0.5], [0.0, 0.0, 1.0]);
            id
        });
        p.gear(ids[0], ids[1], -2.0);
        p.gear(ids[1], ids[2], -3.0);
        p.bodies[ids[0]].shaft.as_mut().unwrap().speed = 2.0;
        for _ in 0..60 {
            p.step(1.0 / 60.0);
        }
        let speed = |p: &Physics, k: usize| p.bodies[ids[k]].shaft.as_ref().unwrap().speed;
        let first = speed(&p, 0);
        assert!(first > 0.0);
        assert!((speed(&p, 1) + 2.0 * first).abs() < 0.01 * first && (speed(&p, 2) - 6.0 * first).abs() < 0.03 * first);
        assert!((p.bodies[ids[0]].pos[1] - 1.5).abs() < 1e-3, "a shaft does not fall");
        p.bodies[ids[2]].shaft.as_mut().unwrap().brake = 500.0;
        for _ in 0..60 {
            p.step(1.0 / 60.0);
        }
        assert!(speed(&p, 0).abs() < 0.05, "a brake on the last shaft stops the first: {}", speed(&p, 0));
    }

    #[test]
    fn wind_on_angled_vanes_turns_a_shaft_and_shelter_does_not() {
        let turn = |wall: bool| {
            let mut statics = Voxels::new();
            if wall {
                for x in -8..9 {
                    for y in -8..9 {
                        statics.insert((x, y, 4), 1);
                    }
                }
            }
            let mut p = Physics::new(statics);
            let mut arms = block((9, 1, 1), (-4, 0, 0));
            arms.extend(block((1, 9, 1), (0, -4, 0)));
            let id = p.add(Body::at(arms, [-4.0, -4.0, 0.0], false));
            p.mount(id, p.bodies[id].pos, [0.0, 0.0, 1.0]);
            // Four patches, each leaning the same way round.
            let middle = [0.5, 0.5, 0.5];
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
                let at = [middle[0] + 4.0 * dx, middle[1] + 4.0 * dy, 0.5];
                p.bodies[id].vanes.push(Vane { at, normal: [-0.5 * dy, 0.5 * dx, 0.866], area: 6.0 });
            }
            p.wind = [0.0, 0.0, -30.0];
            for _ in 0..180 {
                p.step(1.0 / 60.0);
            }
            p.bodies[id].shaft.as_ref().unwrap().speed
        };
        assert!(turn(false).abs() > 1.0, "speed {}", turn(false));
        assert!(turn(true).abs() < 0.05, "speed {}", turn(true));
    }

    #[test]
    fn falling_water_turns_a_wheel() {
        let mut p = Physics::new(Voxels::new());
        p.gravity = [0.0, -39.24, 0.0];
        let mut wheel = block((11, 1, 3), (-5, 0, 0));
        wheel.extend(block((1, 11, 3), (0, -5, 0)));
        let id = p.add(Body::at(wheel, [0.0, 0.0, 0.0], false)); // hub at (0.5, 0.5)
        p.mount(id, p.bodies[id].pos, [0.0, 0.0, 1.0]);
        p.water = Some(Water::new());
        for tick in 0..90 {
            let jitter = (tick % 3) as f32 * 0.3;
            p.water.as_mut().unwrap().pour([3.0 + jitter, 6.0, 1.5], [0.0, -4.0, 0.0]);
            p.step(1.0 / 60.0);
        }
        let speed = p.bodies[id].shaft.as_ref().unwrap().speed;
        assert!(speed < -0.5, "water landing on the right turns it clockwise: {speed}");
    }

    #[test]
    fn chopping_a_sail_off_leaves_the_shaft_with_the_hub() {
        let mut p = Physics::new(Voxels::new());
        let id = p.add(Body::at(block((9, 1, 1), (-4, 0, 0)), [-4.0, 0.0, 0.0], false));
        p.mount(id, p.bodies[id].pos, [0.0, 0.0, 1.0]);
        let pieces = p.cut(id, &[(-2, 0, 0)]);
        assert!(p.bodies[pieces[0]].shaft.is_some() && p.bodies[pieces[0]].voxels.contains_key(&(0, 0, 0)));
        assert!(p.bodies[pieces[1]].shaft.is_none());
    }
}
