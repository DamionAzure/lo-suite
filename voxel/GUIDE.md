# Building with voxel-engine

**The engine is frozen at 0.2.0 (29 December 2026).** Reference: [docs/DOCUMENTATION.md](docs/DOCUMENTATION.md). Demos
with pictures: [README.md](README.md).

A step-by-step guide, from one block to a tree you can rope and drag. This is the working reference for the engine:
**when the engine changes, change this file in the same commit.** Its Rust blocks run as tests
(`cargo test -p voxel-engine`), so a change that breaks them shows up.

**You need** Rust 1.88 or newer and the whole `lo-suite` folder layout. Run `cargo` from inside `voxel/`, never from
the repo root.

## 1. One voxel

**Goal:** a block on screen.
**Idea:** build a `Scene`, then draw it through an `Iso` camera into a `Canvas` of pixels.
**lo-suite:** `vexlo` shows a `Canvas` in a window; [`woodcut/src/main.rs`](woodcut/src/main.rs) does that.

```rust
use voxel_engine::render::{Canvas, Iso, Scene};

let camera = Iso { origin: (80.0, 40.0), step: (4.0, 2.0), rise: 4.0 };
let mut scene = Scene::new();
scene.add_cell([0.0, 0.0, 0.0], [200, 120, 60], None);
let mut canvas = Canvas::new(160, 100);
scene.draw(&camera, &mut canvas);
let picture = canvas.to_ppm();      // write this to a .ppm file to look at it
assert!(picture.starts_with(b"P6"));
```

**Try it:** draw a flat 32x32 floor with two shades of green.

## 2. Voxel data and clicking

**Goal:** an object made of many voxels, and knowing which one is under the pointer.
**Idea:** `Voxels` maps a cell `(x, y, z)` to a material number. The renderer remembers what each pixel shows, so a
click is a lookup (`pick_at`), with no ray casting.

```rust
use voxel_engine::{render::{Canvas, Iso, Scene}, world::{Voxels, components}};

let mut post = Voxels::new();
for y in 0..5 { post.insert((0, y, 0), 1); }

let camera = Iso { origin: (80.0, 60.0), step: (4.0, 2.0), rise: 4.0 };
let mut scene = Scene::new();
scene.add_voxels(0, &post, |c| [c.0 as f32, c.1 as f32, c.2 as f32], |_, _| [128, 88, 52]);
let mut canvas = Canvas::new(160, 100);
scene.draw(&camera, &mut canvas);
assert!(canvas.pick_at(84, 62).is_some());     // a click on the bottom block

post.remove(&(0, 2, 0));
assert_eq!(components(&post).len(), 2);        // the top is no longer attached
```

**Try it:** remove whichever voxel the player clicks.

## 3. Physics and collision

**Goal:** things fall, land, tip and split.
**Idea:** a `Body` is a rigid set of voxels. Static solids never move. One block is one metre unless you change
`gravity` (the demos use 25 cm blocks, so `-39.24`).

```rust
use voxel_engine::{physics::{Body, Physics}, world::Voxels};

let mut floor = Voxels::new();
for x in -8..8 { for z in -8..8 { floor.insert((x, -1, z), 1); } }
let mut world = Physics::new(floor);

let mut post = Voxels::new();
for y in 0..6 { post.insert((0, y, 0), 1); }
let tree = world.add(Body::at(post, [0.0, 0.0, 0.0], true));   // pinned

let pieces = world.cut(tree, &[(0, 2, 0)]);                    // chop it
world.bodies[pieces[1]].set_anchored(false);                   // free the top
for _ in 0..120 { world.step(1.0 / 60.0); }                    // once per frame
```

Draw bodies with `world.draw(&mut scene, |cell, material| colour)`.

**Try it:** give a piece a sideways `vel` and watch it topple.

## 4. Sprites that collide as voxels

**Goal:** pixel art on screen, solid voxels underneath.
**Idea:** set `body.sprite`. The voxels still do all the colliding; only the drawing changes. The art format is one
string per row, the same as Goblin Woods uses for its trees.

```rust
use std::sync::Arc;
use voxel_engine::{physics::{Body, Physics}, render::{Scene, Sprite}, world::Voxels};

let art = ["..ss..", ".dddd.", "dddddd", "..tt..", "..tt.."];
let tree_art = Arc::new(Sprite::from_art(&art, |c| match c {
    's' => Some(0x6fbf4a),
    'd' => Some(0x2f7a36),
    't' => Some(0x5a3a22),
    _ => None,
}));

let mut trunk = Voxels::new();
for y in 0..5 { trunk.insert((0, y, 0), 1); }
let mut world = Physics::new(Voxels::new());
let tree = world.add(Body::at(trunk, [0.0, 0.0, 0.0], true));
world.bodies[tree].sprite = Some((tree_art, 4));               // 4 screen pixels per art pixel

let mut scene = Scene::new();
world.draw(&mut scene, |_, _| [128, 88, 52]);
assert_eq!(scene.sprites().len(), 1);
```

For scenery with no physics, call `scene.add_sprite(foot, sprite, scale, pick)` yourself.

Know these:
- A sprite always stands upright. A body tilted more than about 35 degrees is drawn as voxels, so a felled tree
  lies down properly.
- `cut` removes the sprite from the pieces, since the picture no longer matches. Give them new art if you want it.
- Clicking a sprite tells you the body, not which voxel: the pick's `cell` is just the body's first one. To chop at a
  height, work it out from the click yourself or draw voxels.
- You choose the voxel shape. Make it match the solid part of the art (a trunk, not the whole canopy).
- The CPU renderer sorts a whole sprite at once, so something very close can overlap it wrongly. The GPU renderer
  uses depth per pixel.

**Try it:** give the post from chapter 3 a sprite, chop it, and watch the pieces turn back into voxels.

## 5. Ropes and spikes

**Goal:** tie to any voxel and drag.
**Idea:** a `Rope` pulls, never pushes. Move its `end` to the player's hand each frame.

```rust
use voxel_engine::{physics::{Body, Physics, Rope}, world::Voxels};

let mut floor = Voxels::new();
for x in -8..48 { for z in -8..8 { floor.insert((x, -1, z), 1); } }
let mut world = Physics::new(floor);
let mut log = Voxels::new();
for x in 0..6 { for y in 0..2 { for z in 0..2 { log.insert((x, y, z), 1); } } }
let log = world.add(Body::at(log, [0.0, 0.0, 0.0], false));

let start = world.bodies[log].pos;
world.ropes.push(Rope::new(log, (5, 1, 0), [9.0, 3.0, 0.5], 4.0));
for tick in 0..120 {
    world.ropes[0].end = [9.0 + tick as f32 * 0.1, 3.0, 0.5];  // the player walking
    world.step(1.0 / 60.0);
}
assert!(world.bodies[log].pos[0] > start[0] + 4.0);
```

**Lashing one body to another:** `world.lash(log, cell, cart, point)` ties a voxel of `log` to a world point on `cart`,
just tight as things stand. It moves with both. Slant ropes in from each end so the load cannot slide forward or back.
Load things so they do not start inside each other, or they burst apart on the first step.

`tension` tells you how hard it is pulling (slow the player, snap the rope). `max_force` caps it.

**Try it:** lower `max_force` until the log will not budge.

## 6. Torn grass and snow paths

**Goal:** dragging leaves a mark.
**Idea:** `Ground` is a soft layer over the floor at height 0. Call `update` after every physics step.

```rust
use voxel_engine::{ground::Ground, physics::Physics, render::Scene, world::Voxels};

let mut world = Physics::new(Voxels::new());
let mut ground = Ground::new((0, 0), (32, 32), 1.6);   // snow depth; 0.0 gives grass
world.step(1.0 / 60.0);
ground.update(&mut world, 1.0 / 60.0);
let mut scene = Scene::new();
ground.draw(&mut scene);                               // then ground.draw_debris over the finished canvas
```

**Run the whole thing:** `mkdir out && cargo run --release -p voxel-engine --example drag -- out`
([`drag.rs`](engine/examples/drag.rs)) pulls a felled tree past a rock, on grass and on snow.

**Try it:** make the grass tougher with `ground.toughness`.

## 7. Carts: wheels and hinges

**Goal:** a rigid bed on two wheels that really turn.
**Idea:** three bodies. `make_wheel(radius)` makes a body touch the world as a true circle, however blocky it looks, so
it rolls smoothly. `hinge` lets it turn on an axle and nothing else. A `Joint` to a world point is the hand on the
handle: unlike a rope it pushes too. Joined bodies do not collide with each other.

```rust
use voxel_engine::{physics::{Body, Joint, Physics}, world::Voxels};

let mut floor = Voxels::new();
for x in -8..32 { for z in -8..16 { floor.insert((x, -1, z), 1); } }
let mut world = Physics::new(floor);
world.gravity = [0.0, -39.24, 0.0];

let mut bed = Voxels::new();
for x in 0..10 { for z in 0..6 { bed.insert((x, 0, z), 1); } }
let cart = world.add(Body::at(bed, [0.0, 3.0, 0.0], false));

let mut disc = Voxels::new();
for x in -3..=3i32 { for y in -3..=3i32 { if x * x + y * y <= 10 { disc.insert((x, y, 0), 1); } } }
let wheels = [-2.0, 7.0].map(|z| {
    let mut wheel = Body::at(disc.clone(), [4.5, 3.0, z], false);
    wheel.make_wheel(3.5);
    let axle = wheel.pos;
    let wheel = world.add(wheel);
    world.hinge(cart, wheel, axle, [0.0, 0.0, 1.0]);       // the wheel turns about z
    wheel
});

let mut hand = [12.0, 3.5, 3.0];
world.joints.push(Joint { body: cart, at: [12.0, 0.5, 3.0], other: None, anchor: hand });
for _ in 0..120 {
    hand[0] += 0.1;                                        // the player walking
    world.joints.last_mut().unwrap().anchor = hand;
    world.step(1.0 / 60.0);
}
assert!(world.bodies[wheels[0]].ang[2] < -1.0);            // rolling forward
```

- A wheel's axle is its own z axis, so build the disc in x and y.
- Keep the disc's voxels inside the radius, or they will look sunk into the ground.
- Anything loose in the bed is just another body. Low sides keep it in.
- A wheel only turns freely: there is no motor or brake yet.

**Run:** `mkdir out && cargo run --release -p voxel-engine --example cart -- out`
([`cart.rs`](engine/examples/cart.rs)): a horse drawing three lashed trees past a steep bank, and the same ride with no
ropes. The horse is not a body: the game walks it, draws it with `add_oriented`, and moves the joint's anchor with it.

**Try it:** change `BANK` and see how steep it gets before the loose load falls off.

## 8. Taut, breaking ropes and chains

**Goal:** ropes that look slack or tight, snap when overloaded, and chains that do not.
**Idea:** `rope.taut` says whether it is stretched out. `rope.load` is the pull smoothed over a tenth of a second, and
past `rope.strength` the rope breaks (`rope.broken`). The default is 30,000; a voxel of wood hanging still weighs its
mass (1) times gravity. `Rope::chain` is tied the same way: far stronger, heavy, and barely moved by wind or water.

```rust
use voxel_engine::{physics::{Body, Physics, Rope}, world::Voxels};

let mut world = Physics::new(Voxels::new());
let mut weight = Voxels::new();
for y in 0..8 { weight.insert((0, y, 0), 1); }
let hung = world.add(Body::at(weight, [0.0, -6.0, 0.0], false));
let mut rope = Rope::new(hung, (0, 7, 0), [0.5, 6.0, 0.5], 4.5);
rope.strength = 40.0;                          // the weight is 8 x 9.81 = 78
world.ropes.push(rope);
for _ in 0..120 { world.step(1.0 / 60.0); }
assert!(world.ropes[0].broken);
```

`world.draw_ropes(&camera, &mut canvas)` draws them over the finished picture: sagging when slack, lying on things,
and in two pieces once broken. A sudden jerk counts, so walk a heavy load off gently or give it a stronger rope.

**Try it:** raise the strength until the rope just holds, then give the weight a downward `vel`.

## 9. Wind

**Goal:** weather that moves things.
**Idea:** set `world.wind` (voxels per second: about 20 is a breeze, 100 a gale) and `world.gust` (0 to 1). Every
body is pushed according to the area it shows. Light things go first; static blocks give shelter.

```rust
use voxel_engine::{physics::{Body, Physics}, world::Voxels};

let mut floor = Voxels::new();
for x in -16..16 { for z in -16..48 { floor.insert((x, -1, z), 1); } }
let mut world = Physics::new(floor);
let mut bush = Voxels::new();
for i in 0..8 { bush.insert((i & 1, (i >> 1) & 1, i >> 2), 1); }
let bush = world.add(Body::at(bush, [0.0, 0.0, 0.0], false));
world.bodies[bush].set_density(0.15);          // leaves; wood is 1
world.wind = [0.0, 0.0, 60.0];
for _ in 0..90 { world.step(1.0 / 60.0); }
assert!(world.bodies[bush].pos[2] > 2.0);
```

`body.sail` multiplies how much wind a body catches. Ropes sway and lone water drops drift too.

**Try it:** build a wall upwind of the bush.

## 10. Water

**Goal:** liquid that pours, floods, carries and floats.
**Idea:** water is particles. Each drop squeezes its neighbours apart, runs round blocks and bodies, and is drawn as a
dot. `fill` makes a pool, `pour` adds one drop (call it every frame for a spring). Bodies less dense than 1.6 float.
`Ground` under water gets muddy, tears more easily, and loses its snow.

```rust
use voxel_engine::{physics::{Body, Physics}, water::Water, world::Voxels};

let mut tank = Voxels::new();
for x in -1..9 { for z in -1..7 {
    tank.insert((x, -1, z), 1);
    if x == -1 || x == 8 || z == -1 || z == 6 { for y in 0..5 { tank.insert((x, y, z), 1); } }
} }
let mut world = Physics::new(tank);
world.gravity = [0.0, -39.24, 0.0];
let mut water = Water::new();
water.fill([0.0, 0.0, 0.0], [8.0, 3.0, 6.0]);
world.water = Some(water);                     // `world.step` moves it from now on

let mut crate_ = Voxels::new();
for i in 0..8 { crate_.insert((i & 1, (i >> 1) & 1, i >> 2), 1); }
let floating = world.add(Body::at(crate_, [3.0, 3.0, 2.0], false));
for _ in 0..120 { world.step(1.0 / 60.0); }
assert!(world.bodies[floating].pos[1] > 1.5);  // resting on the bottom would be 1.0
```

Draw it after the scene with `water.draw(&camera, &mut canvas)`; it hides behind whatever is nearer. To open a dam,
remove blocks from `world.statics`. About 2,400 drops cost 7 ms a frame on a 2-core machine, so keep pools modest.

**Run:** `mkdir out && cargo run --release -p voxel-engine --example elements -- out`
([`elements.rs`](engine/examples/elements.rs)): a dam bursts over snow in a gale, and a rope and a chain haul stones.

**Try it:** pour a spring on top of a slope of blocks.

## 11. Shafts and gears

**Goal:** wheels that turn on a fixed axle and drive each other.
**Idea:** `mount` puts a body on a shaft, so it can only turn about that line. `gear(a, b, ratio)` makes `b` turn
`ratio` radians for each radian of `a`; a minus sign means the other way. Use the tooth counts, `teeth_a / teeth_b`.
The gear is a rule, so the teeth you build are for looks. `drag` is the work being done (a millstone) and grows with
speed; `brake` is a steady grip.

```rust
use voxel_engine::{physics::{Body, Physics}, world::Voxels};

let mut world = Physics::new(Voxels::new());
let mut bar = Voxels::new();
for x in 0..7 { bar.insert((x, 0, 0), 1); }
let big = world.add(Body::at(bar.clone(), [0.0, 0.0, 0.0], false));
let small = world.add(Body::at(bar, [0.0, 0.0, 9.0], false));
world.mount(big, [3.5, 0.5, 0.5], [0.0, 0.0, 1.0]);      // a point on the axle, and its direction
world.mount(small, [3.5, 0.5, 9.5], [0.0, 0.0, 1.0]);
world.gear(big, small, -2.0);                            // twice as fast, the other way

world.bodies[big].ang = [0.0, 0.0, 3.0];                 // give it a shove
world.step(1.0 / 60.0);
let speed = |i: usize| world.bodies[i].shaft.as_ref().unwrap().speed;
assert!(speed(big) > 0.0);
assert!((speed(small) + 2.0 * speed(big)).abs() < 0.05);
```

**Keep a clear gap round moving parts.** A shaft body that touches a static block, even by one tooth, jams. Two shaft
bodies never collide with each other.

## 12. Windmills and watermills

**Goal:** let wind and water do the turning.
**Idea:** a windmill's sails are **vanes**: flat faces the wind pushes on. A vane has a place (`at`, in the body's voxel
coordinates), a direction its face looks (`normal`) and an `area`. Tilt the normals away from the axle, or the wind
only pushes along it and nothing turns. A watermill needs no extra code: drops from `Water` push any shaft body they
hit, so build paddles and pour water on one side of the axle.

```rust
use voxel_engine::{physics::{Body, Physics}, shaft::Vane, world::Voxels};

let mut blades = Voxels::new();
for i in -4..=4 { blades.insert((i, 0, 0), 1); blades.insert((0, i, 0), 1); }
let mut world = Physics::new(Voxels::new());
let rotor = world.add(Body::at(blades, [0.0, 0.0, 0.0], false));
world.mount(rotor, [0.5, 0.5, 0.5], [0.0, 0.0, 1.0]);
for (x, y) in [(4.0_f32, 0.0_f32), (0.0, 4.0), (-4.0, 0.0), (0.0, -4.0)] {
    world.bodies[rotor].vanes.push(Vane {
        at: [x + 0.5, y + 0.5, 0.5],
        normal: [-y / 4.0 * 0.5, x / 4.0 * 0.5, 0.866],   // tilted 30 degrees
        area: 6.0,
    });
}
world.wind = [0.0, 0.0, -20.0];
for _ in 0..60 { world.step(1.0 / 60.0); }
assert!(world.bodies[rotor].shaft.as_ref().unwrap().speed.abs() > 0.1);
```

Chopping a sail off with `cut` takes its vanes with it, and the shaft stays with the piece nearest the axle.

**Run:** `mkdir out && cargo run --release -p voxel-engine --example mills -- out`
([`mills.rs`](engine/examples/mills.rs)): a gale turns a millstone until a brake stops it, and a stream turns a wheel.

**Try it:** swap the gear tooth counts and watch the millstone slow down.

## 13. Shooting

**Goal:** arrows, bullets, cannonballs, grapeshot and bursting shells.
**Idea:** a `Shot` is swept through the world, so it cannot jump a wall. It breaks a voxel only if it has the energy to
(`Stuff::toughness` against half its mass times speed squared). Give each material number a `Stuff`; a number you have
not described is as tough as wood and fireproof.

```rust
use voxel_engine::{matter::Stuff, physics::Physics, shot::Shot, world::Voxels};

let mut wall = Voxels::new();
for y in 0..6 { for z in -3..3 { wall.insert((10, y, z), 1); } }
let mut world = Physics::new(wall);
world.materials.insert(1, Stuff::WOOD);

world.shoot(Shot::arrow([0.0, 3.0, 0.5], [60.0, 0.0, 0.0]));       // sticks
for _ in 0..30 { world.step(1.0 / 60.0); }
assert!(world.shots[0].stuck.is_some());

world.shoot(Shot::cannonball([0.0, 3.0, 0.5], [70.0, 0.0, 0.0]));  // does not
for _ in 0..30 { world.step(1.0 / 60.0); }
assert!(world.statics.len() < 36);
```

- `fire_from(gun_body, shot)` adds recoil. `grapeshot(Some(gun), muzzle, velocity, count, spread)` fires a cone.
- `Shot::shell` bursts on impact. `world.blast(point, radius, force)` is the same pressure wave on its own; static
  blocks shield what is behind them.
- A pinned building that is shot apart drops what no longer stands on a static block (`crumble`).
- Draw with `world.draw_effects(&camera, &mut canvas, |material| colour)`.

## 14. Fire

**Goal:** fire that spreads, eats what it burns, and can be put out.
**Idea:** a burning voxel warms its neighbours until they catch, upward and downwind fastest. After
`Stuff::burns` seconds it is gone, so burnt things fall down. Water beside a voxel puts it out, and a rope in the
flames parts.

```rust
use voxel_engine::{matter::Stuff, physics::{Body, Physics}, world::Voxels};

let mut beam = Voxels::new();
for x in 0..6 { beam.insert((x, 0, 0), 1); }
let mut world = Physics::new(Voxels::new());
world.gravity = [0.0; 3];
world.materials.insert(1, Stuff::WOOD);
let id = world.add(Body::at(beam, [0.0; 3], true));

world.ignite(Some(id), (0, 0, 0));
for _ in 0..180 { world.step(1.0 / 60.0); }
assert!(world.is_burning(Some(id), (1, 0, 0)));
```

A `Ground` carries fire through dry grass: `ground.ignite(x, z)`, or land a fire arrow (`shot.alight = true`) in it.
Snow, wet grass and bare earth stop it. Draw static blocks with `world.draw_statics` so that they char.

## 15. Wind on water, and pressure

**Goal:** waves, jets and dams that burst.
**Idea:** wind drags the open surface, so water piles up downwind and gets choppy. Deeper water presses harder, so a
hole low in a tank squirts further the fuller the tank is. Give a static material a finite `holds` and it gives way
when the water against it is deeper than that; `Stuff::EARTH` holds 5 voxels. `water.pressure(point)` tells your game
how deep a point is.

```rust
use voxel_engine::{matter::Stuff, physics::Physics, water::Water, world::Voxels};

let mut tank = Voxels::new();
for x in -1..5 { for z in -1..5 {
    tank.insert((x, -1, z), 1);
    if x == -1 || x == 4 || z == -1 || z == 4 { for y in 0..10 { tank.insert((x, y, z), 2); } }
} }
let mut world = Physics::new(tank);
world.materials.insert(2, Stuff::EARTH);
world.gravity = [0.0, -39.24, 0.0];
let mut water = Water::new();
water.fill([0.0; 3], [4.0, 8.0, 4.0]);                 // too deep for an earth wall
world.water = Some(water);
let whole = world.statics.len();
for _ in 0..60 { world.step(1.0 / 60.0); }
assert!(world.statics.len() < whole);
```

**Run:** `mkdir out`, then `cargo run --release -p voxel-engine --example arms -- out`
([`arms.rs`](engine/examples/arms.rs): cannon, grapeshot, shell, arrows, bullets) or `--example blaze -- out`
([`blaze.rs`](engine/examples/blaze.rs): a grass fire takes a hut; a dam bursts and puts out a fire).

## 16. Powder, smoke and flintlocks

**Goal:** muskets and cannon that look and behave like black powder.
**Idea:** `discharge` makes the flash and the smoke; `fire_from` throws the ball and gives the recoil. A `Flintlock`
adds the delay between trigger and shot, the loading time, and misfires that get likelier in wind. Smoke is made of
puffs that swell, thin and ride the wind. `world.hits` lists what was struck in the last step, so your game decides
what a hit does.

```rust
use voxel_engine::{gun::{Flintlock, Pull}, physics::Physics, shot::Shot, world::Voxels};

let mut wall = Voxels::new();
for y in 0..8 { for z in -4..4 { wall.insert((20, y, z), 1); } }
let mut world = Physics::new(wall);
let mut musket = Flintlock::new(3.0);                      // three seconds to load
let (muzzle, aim) = ([0.0, 4.0, 0.5], [150.0, 3.0, 0.0]);

let mut hit = false;
if musket.pull(&mut world, muzzle) == Pull::Fired {
    for _ in 0..30 {
        if musket.update(1.0 / 60.0) {                     // the main charge goes now
            world.discharge(muzzle, aim, 1.0);             // 1 is a musket, about 12 a cannon
            world.shoot(Shot::musket_ball(muzzle, aim));
        }
        world.step(1.0 / 60.0);
        hit |= world.hits.iter().any(|h| h.body.is_none());
    }
    assert!(hit && !world.smoke.is_empty());
}
```

`world.smoke_between(a, b)` says how much smoke is in the way, for soldiers who cannot see what they are aiming at.

**Run:** `mkdir out && cargo run --release -p voxel-engine --example muskets -- out`
([`muskets.rs`](engine/examples/muskets.rs)): one soldier, a firing line, two armies, and the same armies in a gale.
Add `one`, `line`, `battle` or `gale` after the folder to run just that one. The soldiers and the wheeled field gun
are built in the example ([`common/mod.rs`](engine/examples/common/mod.rs)), not in the engine.

## 17. Rain

**Goal:** weather that does something.
**Idea:** set `world.rain`. Drops slant with the wind and stop at the first thing in their way, so roofs keep things dry.
Rain puts out fire, soaks `Ground`, thins smoke, gathers as water (`pools`, the share of drops that stay), and makes a
flintlock in the open misfire.

```rust
use voxel_engine::{physics::Physics, rain::Rain, water::Water, world::Voxels};

let mut floor = Voxels::new();
for x in 0..16 { for z in 0..16 { floor.insert((x, -1, z), 1); } }
let mut world = Physics::new(floor);
world.water = Some(Water::new());
let mut rain = Rain::new(1.0, [0.0, 0.0], [16.0, 16.0], 24.0);   // drops a second on each square, the patch, its height
rain.pools = 0.5;
world.rain = Some(rain);

for _ in 0..90 { world.step(1.0 / 60.0); }
assert!(!world.water.as_ref().unwrap().drops.is_empty());
assert!(world.open_sky([8.0, 0.5, 8.0]));
```

Draw it with `world.draw_effects`. **Run:** `--example rain -- out`, and `--example muskets -- out rain`.

## 18. Fog

**Goal:** mist that hides things, and can be cleared.
**Idea:** `Fog` lies from the ground up to `top`. It drifts and thins with the wind, gathers over water, and fire burns a
clearing in it. Draw it after the scene and water with `world.draw_fog`, then draw effects so flames shine through.
`world.fog_between(a, b)` tells a sentry how much is in the way.

```rust
use voxel_engine::{fog::Fog, physics::Physics, world::Voxels};

let mut world = Physics::new(Voxels::new());
world.fog = Some(Fog::new(0.11, [0.0, 0.0], [48.0, 32.0], 11.0));   // thickness, the patch, how high
let (sentry, stranger) = ([2.0, 4.0, 16.0], [46.0, 4.0, 16.0]);
assert!(world.fog_between(sentry, stranger) > 1.0);                  // cannot make him out

world.wind = [25.0, 0.0, 0.0];
for _ in 0..360 { world.step(1.0 / 60.0); }
assert!(world.fog_between(sentry, stranger) < 1.0);
```

**Run:** `--example fog -- out`.

## 19. Steam

**Goal:** fire makes steam, and steam makes things turn.
**Idea:** a `Boiler` is heated by the voxels really burning within 5 of its `firebox`. Open the `throttle` and a jet
leaves the `nozzle` along `aim`, pushing the first thing it meets, so a paddle wheel on a shaft (chapter 11) is a steam
wheel. The safety `valve` lets off spare pressure. Set it to `None` and the boiler bursts past `strength`, splitting its
`shell` body. Put the fire out and the pressure falls. Water meeting fire hisses into steam.

```rust
use voxel_engine::{matter::Stuff, physics::{Body, Physics}, steam::Boiler, world::Voxels};

let mut world = Physics::new(Voxels::new());
world.materials.insert(1, Stuff { burns: 500.0, ..Stuff::WOOD });
let mut logs = Voxels::new();
for x in 0..4 { for z in 0..3 { logs.insert((x, 0, z), 1); } }
let fire = world.add(Body::at(logs, [0.0; 3], true));
for x in 0..4 { for z in 0..3 { world.ignite(Some(fire), (x, 0, z)); } }

let mut paddle = Voxels::new();
for y in 4..9 { for z in 0..3 { paddle.insert((8, y, z), 2); } }
let wheel = world.add(Body::at(paddle, [0.0; 3], false));
world.mount(wheel, [8.5, 8.5, 1.5], [0.0, 0.0, 1.0]);

// firebox, nozzle, aim
world.boilers.push(Boiler::new([2.0, 0.5, 1.5], [6.0, 4.5, 1.5], [1.0, 0.0, 0.0]));
for _ in 0..900 { world.step(1.0 / 60.0); }
world.boilers[0].throttle = 1.0;
for _ in 0..30 { world.step(1.0 / 60.0); }
assert!(world.bodies[wheel].shaft.as_ref().unwrap().angle > 0.3);
```

**Run:** `--example steam -- out` ([`steam.rs`](engine/examples/steam.rs)): a working boiler, wheel and gears, then
one with its valve tied down.

## 20. GPU drawing

**Goal:** the same scene on the graphics card.
**Idea:** enable the `gpu` feature, make one `GpuRenderer`, and swap `scene.draw(..)` for
`gpu.render(&scene, &camera, background, width, height)`. You get the same kind of `Canvas`, picks included.
**Run:** `cargo run --release -p woodcut --features gpu -- --gpu`

It needs Vulkan, Metal or DX12, and has only been tried on a software driver.

## Not built yet

In a sensible order:

1. **Sleeping and faster collision lookups.** Four large logs already cost a whole 60 fps frame.
2. **A player that collides**, resolved one axis at a time against the voxels.
3. **Chunks and visible-face culling** for large worlds (`div_euclid` / `rem_euclid`, so negatives work).
4. **Terrain generation and streaming.**
5. **Sound and saving**, with `cstlo-audio` (not yet tried on real audio hardware) and `stolo`.

Each gets a chapter here when it lands.
