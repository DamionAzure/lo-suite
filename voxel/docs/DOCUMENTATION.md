# voxel-engine documentation

Version 0.2.0, frozen 29 December 2026. For a walkthrough with runnable code, read the [guide](../GUIDE.md); for pictures of how it fits together, the
[diagrams](DIAGRAMS.md). This page
is the reference.

**Contents:** [Layout](#layout) · [Core model](#core-model) · [Ropes](#ropes-and-chains) · [Wheels](#wheels-and-hinges) ·
[Ground](#grass-and-snow) · [Water](#water-and-pressure) · [Wind](#wind) · [Machines](#shafts-gears-and-sails) ·
[Steam](#steam) · [Shooting](#shooting) · [Fire](#fire-and-materials) · [Smoke](#smoke-and-flintlocks) ·
[Rain](#rain) · [Fog](#fog) · [Rendering](#rendering) · [Testing](#testing) · [Limits](#limits) · [Next](#if-you-unfreeze-it)

## Layout

```text
voxel/
  engine/src/       voxel-engine
  engine/examples/  one demo per clip; common/ holds the shared soldiers-and-cannon code
  woodcut/          the test game (rules in yard.rs, window in main.rs, through vexlo)
  docs/             this page, the clips, make_media.py
```

| Module | Holds |
|---|---|
| `world` | Voxel storage (`Voxels`: cell → material number), bounds, connected pieces |
| `math` | Vectors, matrices, quaternions |
| `physics` | `Physics`, `Body`, contacts, ropes, joints, wheels, cutting |
| `shaft` | Shafts, gears, sail vanes |
| `ground` | Grass, snow, wetness, grass fire, flying clumps |
| `water` | Particle liquid |
| `shot` | Arrows, bullets, cannonballs, grapeshot, shells, blasts |
| `fire`, `matter` | Burning voxels; what each material can take |
| `gun` | Powder smoke, muzzle flash, flintlock |
| `rain`, `fog`, `steam` | Weather and boilers |
| `render`, `gpu` | CPU renderer and camera; `wgpu` renderer (feature `gpu`) |

## Core model

A voxel is an integer cell `(x, y, z)` with a material number (`u8`). **y is up.** One voxel is one metre with the
default gravity of 9.81. The demos treat a voxel as 25 cm, so they set `gravity` to `-39.24`.

There are two kinds of solid:

- **Statics** (`world.statics`): terrain and walls. They never move.
- **Bodies** (`world.bodies`): rigid sets of voxels with position, rotation and velocity. A body can be `anchored`
  (pinned), which holds it still until you call `set_anchored(false)`.

Mass is voxel count × density (`set_density`, 1.0 by default). `cut(body, cells)` removes voxels, and every piece that
is no longer connected becomes its own body with the same pinned state: your game decides what falls.

```rust
use voxel_engine::{physics::{Body, Physics}, world::Voxels};

let mut floor = Voxels::new();
for x in -8..8 { for z in -8..8 { floor.insert((x, -1, z), 1); } }
let mut world = Physics::new(floor);
let mut crate_ = Voxels::new();
crate_.insert((0, 0, 0), 2);
world.add(Body::at(crate_, [0.0, 3.0, 0.0], false));
world.step(1.0 / 60.0);                    // once per frame
```

**One `step` runs, in order:** water, the rigid bodies (substeps of at most 1/240 s, 10 solver passes each), rope
breaking and draping, shots, steam, smoke, fog, rain, fire, and every 0.2 s a check for banks bursting under water.

**Contacts.** Each open face of a body carries a 3×3 grid of sample points, inset 0.05 of a voxel from the edges.
Points that enter another solid are pushed out with impulses and friction. `world.friction` (0.6), `bounce` (0) and
`damping` set the feel.

**Sprites.** Set `body.sprite` to draw pixel art while the voxels go on colliding. A body tipped past about 35° is
drawn as voxels again, so felled things lie down properly. Cutting a body drops its sprite.

## Ropes and chains

`Rope::new(body, cell, end, length)` ties one voxel of a body to a point. It **pulls, never pushes**. Move
`rope.end` each frame to lead it. `world.lash(body, cell, other, point)` ties one body to another.

| Field | Meaning |
|---|---|
| `length` | How far apart the ends can get |
| `max_force` | Cap on the pull. Too low and a heavy load stays put |
| `tension`, `load` | Pull over the last step, and the smoothed value that breaks it |
| `strength` | Breaks above this: 30,000 for rope, 250,000 for chain |
| `taut`, `broken` | State, for your game and the drawing |

`Rope::chain(...)` is stronger and heavy, so wind and water barely move it. Fire burns ropes through. Draw with
`world.draw_ropes`; slack ropes sag and drape. Clips: [tree_drag](media/tree_drag.webp),
[elements](media/elements.webp).

## Wheels and hinges

`body.make_wheel(radius)` makes a body **collide as a true circle**, so it rolls smoothly while still being drawn as
voxels. It rolls about its own z axis. `world.hinge(a, b, point, axis)` joins two bodies so they can only turn about
that axis. A cart is a bed plus two hinged wheels. Clips: [log_cart](media/log_cart.webp),
[cannon](media/cannon.webp).

## Grass and snow

`Ground::new(corner, size, snow_depth)` is a soft layer over hard ground at height 0. Call `ground.update(&mut world,
dt)` after each step, `ground.draw(&mut scene)` before rendering and `ground.draw_debris(...)` after. Dragged things
tear grass to bare earth; snow is pressed into a trench with ridges and slows the load slightly. Each column also
tracks wetness, snow, and grass fire. `toughness` sets how easily grass gives way. **It is a picture plus a little
drag: it does not reshape collision.**

## Water and pressure

Set `world.water = Some(Water::new())`, then `fill(min, max)` or `pour(position, velocity)`. Water is particles that
push each other apart (double density relaxation). Bodies float or sink by density relative to water's 1.6, and drift
with the flow. `surface(x, z)` gives the water level and `pressure(point)` the head of water above it. A static block
whose material has a finite `holds` (earth: 5 voxels) gives way when the water behind it is deeper than that, and a
fuller tank squirts further. Wind pushes surface drops and piles water downwind. Draw with `water.draw`.

**Cost** (release, 2-core cloud machine): about 7 ms a frame for 2,400 drops and 15 ms for 5,000.

## Wind

`world.wind` is a velocity and `world.gust` how much it swells. It pushes light things first, scaled by the area each
body shows and its `sail` value, sways ropes, carries smoke, fog, rain and shots, and drives sails and fire. Static
blocks give shelter (`world.sheltered`).

## Shafts, gears and sails

- `world.mount(body, point, axis)`: the body can now only turn. Its `shaft` has `angle`, `speed`, `drag` and `brake`.
- `world.gear(a, b, ratio)`: b turns at `ratio` × a's speed. Use a negative ratio for two cogs that mesh side by side.
- `body.vanes`: `Vane { at, normal, area }` patches the wind pushes on. Cut a sail off and its push goes with it.

Falling water drops push mounted bodies, which is all a watermill needs. Gear teeth are only for looks. A mounted part
that touches a static block jams, so leave clearance. Clip: [mills](media/mills.webp).

## Steam

`Boiler::new(firebox, nozzle, aim)`, pushed onto `world.boilers`. It is heated by the voxels **actually burning**
within 5 of `firebox`, boils its `water`, and builds `pressure`.

| Field | Meaning |
|---|---|
| `throttle` | 0 to 1. Opens the jet from `nozzle` along `aim`, which pushes the first body it meets |
| `thrust` | How hard the jet pushes per atmosphere |
| `valve` | Safety valve pressure (6). `None` disables it |
| `strength` | Bursts above this (10), splitting the `shell` body and blasting |

Water meeting fire hisses into steam puffs. Clips: [steam_wheel](media/steam_wheel.webp),
[boiler_burst](media/boiler_burst.webp).

## Shooting

`world.shoot(Shot::arrow(pos, velocity))`, or `bullet`, `musket_ball`, `cannonball`, `shell`. `fire_from(gun_body,
shot)` adds recoil, `grapeshot(gun, pos, velocity, count, spread)` sprays a cone, and `blast(at, radius, force)` is an
explosion that static blocks shield against. Shots arc under gravity and wind, are tested along their whole path, and
break a voxel only if they beat its `toughness`. Arrows stick. After each step `world.hits` lists what was struck.
Draw with `world.draw_effects`.

## Fire and materials

Describe materials in `world.materials`:

```rust
use voxel_engine::{matter::Stuff, physics::Physics, world::Voxels};

let mut world = Physics::new(Voxels::new());
world.materials.insert(1, Stuff::WOOD);    // also CLOTH, STONE, IRON, EARTH
```

`Stuff` has `toughness` (what breaks it), `holds` (water depth it can hold back), `catches` (how readily it lights)
and `burns` (seconds it lasts). Light things with `world.ignite(body, cell)` (`None` for statics) or a burning arrow.
Fire spreads faster upward and downwind, chars and consumes, runs through grass (`ground.ignite`) and parts ropes.
Water and rain put it out. Draw statics with `world.draw_statics` to see them char. Clips: [blaze](media/blaze.webp),
[bows](media/bows.webp).

## Smoke and flintlocks

- `world.discharge(muzzle, direction, charge)`: flash and a cloud of smoke. `puff` makes a single one.
- `world.smoke_between(a, b)`: how much smoke is in the way.
- `Flintlock::new(reload_seconds)`: `pull(&mut world, lock_position)` returns `Fired`, `Misfire` or `NotReady`.
  `update(dt)` returns true on the step the main charge goes off; fire your `musket_ball` then. Wind and rain raise
  the chance of a misfire.

Soldiers and the wheeled cannon are in [`examples/common`](../engine/examples/common/mod.rs) and
[`muskets.rs`](../engine/examples/muskets.rs), not in the engine. Copy what you need.

## Rain

`world.rain = Some(Rain::new(drops_per_square_per_second, [x0, z0], [x1, z1], height))`. Drops slant with the wind and
stop at the first thing in the way, so roofs shelter. Rain puts out fire, soaks `Ground`, thins smoke, gathers into
`water` if there is one (`pools` is the share that stays, up to 4,000 drops) and makes exposed flintlocks misfire.
`world.open_sky(point)` tells you if something is under cover. Drawn by `draw_effects`. Clips: [rain](media/rain.webp),
[rain_battle](media/rain_battle.webp).

## Fog

`world.fog = Some(Fog::new(density, [x0, z0], [x1, z1], top))`. It lies from the ground up to `top`, drifts and thins
with the wind, gathers over water and is cleared by flames. `world.fog_between(a, b)` is for sight checks (above about
1 is hard to see through). Call `world.draw_fog` after the scene and water, before effects. Clip:
[fog](media/fog.webp).

## Rendering

Build a `Scene`, choose an `Iso` camera (`origin`, `step`, `rise` in pixels) and get back a `Canvas`: RGBA pixels, a
depth value and the voxel under each pixel (`pick_at(x, y)`), so clicking needs no ray casting.

```rust,ignore
let mut scene = Scene::new();
world.draw_statics(&mut scene, |cell, material| Some(colour(material)));
ground.draw(&mut scene);
world.draw(&mut scene, |cell, material| colour(material));   // pick.object = body index

scene.draw(&camera, &mut canvas);                  // CPU, or:
// let mut canvas = gpu.render(&scene, &camera, background, width, height);

world.draw_ropes(&camera, &mut canvas);
water.draw(&camera, &mut canvas);
world.draw_fog(&camera, &mut canvas);
world.draw_effects(&camera, &mut canvas, |m| colour(m));     // shots, flames, smoke, rain
ground.draw_debris(&camera, &mut canvas);
```

The CPU renderer draws every cube as the same upright sprite, so tumbling bodies look stepped. `GpuRenderer::new()`
draws real rotated cubes ([topple](media/topple.png)). It rebuilds its buffers each frame and reads the picture back,
and its speed on a real GPU has not been measured.

## Testing

```sh
cargo test -p voxel-engine                    # engine and every Rust block in GUIDE.md
cargo test -p voxel-engine --features gpu     # also the GPU renderer (skips itself with no adapter)
cargo test -p woodcut
python3 docs/make_media.py --log              # reruns every demo, prints its numbers, rebuilds the clips
```

`woodcut` uses `voxel-engine` for drawing and clicking only; its tree fall is still scripted.

## Limits

**Speed**
- No sleeping and no spatial index: every body is checked against every other, every substep. 40 resting 2×2×2 crates
  cost about 9 ms per 60 Hz frame and four 4×20×4 logs about 16 ms (release, 2-core cloud machine).

**Collision**
- Sample points, not exact box contact: shallow edge overlaps can be missed.
- A shape balanced within 0.05 of a voxel from an edge will tip.
- Give floors and walls thickness; a hard hit can pass through a one-voxel floor.

**Simplifications**
- Ropes pull straight between their ends; they do not wrap round posts.
- Water moves floating bodies but drops do not push them (only mounted ones), so waves have no punch.
- Gears cannot slip or break, and two shaft bodies do not collide with each other.
- Shots pass through each other, water does not slow them, and unsupported static blocks stay in the air.
- Fire uses no air. Wind is blocked only by static blocks. Rain pushes nothing.
- Fog is a layer over the picture: it does not stop at walls, and `GpuRenderer` alone does not draw it.
- A boiler's water and pressure are numbers; pipes are only for looks.
- `woodcut`'s tree falls by a script, not by the engine's physics.
- `GpuRenderer` needs an adapter that can copy depth textures. On an OpenGL fallback it panics instead of returning
  an error.

**Not tried:** the window on a real display, and the GPU renderer on real graphics hardware.

## If you unfreeze it

In a sensible order: sleeping and faster collision lookups; a player that collides; chunks and face culling for large
worlds; terrain generation and streaming; sound and saving (`cstlo-audio`, `stolo`). Update the guide, this page and
the clips in the same commit as the change.
