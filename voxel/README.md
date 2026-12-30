# voxel

A small voxel engine in Rust, built around physics: things made of voxels fall, roll, break, burn, float, get blown
about and get shot at.

> **Frozen at 0.2.0 (29 December 2026).** The features below are what it does. See
> [Limits](#limits-to-know-before-you-build-on-it) before you build on it.

| | |
|---|---|
| [**Documentation**](docs/DOCUMENTATION.md) | How each system works, its API, its settings and its limits. |
| [**Diagrams**](docs/DIAGRAMS.md) | 19 pictures of the structure, the flow of a frame and the states things go through. |
| [**Guide**](GUIDE.md) | Step by step, from one block upward. Its code runs as tests. |
| [`engine/`](engine) | `voxel-engine`. No dependencies unless you turn on the `gpu` feature. |
| [`woodcut/`](woodcut) | A small test game: chop a tree, rope the log, saw it into planks. |

## Quick start

Needs Rust 1.88 or newer, and `voxel/` sitting next to `vexlo/` in `lo-suite` (the test game uses it).

```sh
cd voxel
cargo test -p voxel-engine                      # engine tests and guide examples
mkdir out && cargo run --release -p voxel-engine --example mills -- out   # writes pictures into out/
cargo run --release -p woodcut                  # play (needs Vulkan, Metal or DX12)
```

The demos write `.ppm` pictures, not a window. `python3 docs/make_media.py` (needs `ffmpeg`) rebuilds every clip here.

In the clips, the **physics is the engine's**. The people, the horse and the cannon carriage are **demo code**, and
where someone walks or aims is scripted.

---

## Bodies, ropes and ground

### A tree tips over
![A notched tree standing, falling and lying on the ground](docs/media/topple.png)

A pinned trunk is notched under its heavy side, then set free. It tips, falls and comes to rest from gravity and
contact alone. These three stills are from the **GPU renderer**, which draws properly rotated cubes.

`--features gpu --example topple`

### Dragging a felled tree
![A tree dragged by a rope, tearing up grass on the left and pressing a path in snow on the right](docs/media/tree_drag.webp)

A spike and rope are fixed to one voxel of the log, and the player walks off with the other end. **Left, grass:** it is
torn out in tufts, leaving an earth trench that darkens with wear. **Right, snow:** the log presses a path and heaps
ridges beside it. The log swings, snags on the stone and follows, because the rope only ever pulls.

`--example drag`

### A horse cart, lashed and loose
![Two carts crossing a bank, one with its trees roped down](docs/media/log_cart.webp)

One rigid bed on two wheels that turn on hinges, pulled by a horse, with one wheel riding up a bank. **Left:** three
trees are roped down and stay put. **Right:** no ropes, and the top tree slides off. The horse follows a set path; the
cart and its load are fully simulated.

`--example cart`

### Water, wind, rope and chain
![A dam bursting in a gale, and a rope snapping beside a chain that holds](docs/media/elements.webp)

**Left:** a tank's gate opens while a gale gets up. Water is thousands of particles; wooden logs float off, the iron
block stays, leaves blow away unless a wall shelters them, and the water melts the snow. The ropes between the posts
sag and sway. **Right:** two heavy stones are hauled at the same pace. The rope goes taut and **snaps**; the chain
holds and drags its stone.

`--example elements`

## Machines

### Windmill and watermill
![A windmill and a watermill turning gears](docs/media/mills.webp)

**Left:** wind pushes on angled sails, turning a shaft that drives an upright shaft and a millstone through gears. A
brake then stops the whole train. **Right:** falling water hits the paddles one drop at a time and turns the wheel,
which drives a geared spindle.

`--example mills`

### Steam wheel
![A fire under a boiler blowing steam onto a paddle wheel](docs/media/steam_wheel.webp)

A real wood fire heats the boiler and the pressure gauge (top left) climbs to the safety valve's white mark. The
throttle opens and the jet pushes the paddles, turning the wheel and its gears. Then water is thrown on the fire: it
hisses into steam, the pressure drops and the wheel winds down.

`--example steam`

### Boiler burst
![A boiler with its valve tied down exploding](docs/media/boiler_burst.webp)

The same boiler with the valve tied down and the throttle shut. The gauge turns red, the shell splits, and the blast
throws the pieces, the water and a cloud of steam.

`--example steam`

## Weapons and fire

### Cannon
![A field gun firing round shot, grapeshot and a shell at a plank wall](docs/media/cannon.webp)

Round shot, grapeshot and then an exploding shell go into a plank wall and the crates behind it. Shots break only what
they are strong enough to break. The gun **recoils** on its wheels, throws **powder smoke**, and is run forward again.

`--example arms`

### Arrows, bullets and a fire arrow
![Arrows sticking in a target and a fire arrow burning a rope](docs/media/bows.webp)

Arrows arc and stick in a straw target. Bullets go into crates and a stone. A burning arrow sets a hung crate alight,
the fire **burns through the rope**, and the load drops.

`--example arms`

### Fire and a bursting dam
![A grass fire taking a thatched hut, and a dam bursting onto a fire](docs/media/blaze.webp)

**Left** (shown at 2.5 times speed): a fire arrow lights the grass, the wind drives the fire into a thatched hut, and it
burns down to nothing. **Right:** a reservoir fills, its jet reaching further as the water deepens, until **pressure**
bursts the earth bank and the flood puts out the fires below.

`--example blaze`

## Black powder

### One soldier
![A soldier firing a flintlock and reloading](docs/media/soldier.webp)

A flintlock: the flint sparks, the charge goes off a moment later with flash, ball and smoke, and the soldier rams in
the next charge before he can fire again.

`--example muskets` (as are the next four)

### Firing line
![Eight soldiers firing volleys](docs/media/firing_line.webp)

Eight side by side, firing volleys at pegs. The smoke builds into a bank in front of them.

### Two armies
![Two armies with cannon exchanging fire](docs/media/battle.webp)

Fourteen men and a cannon on each side. Balls are real projectiles, so a hit is where the ball went. A soldier who is
hit topples as one stiff body. Smoke hides the enemy.

### The same battle in a gale
![The same battle with strong cross wind](docs/media/gale.webp)

A very strong cross wind: flags stream, smoke is swept away at once, shots drift and flintlocks **misfire** often.

## Weather

### Storm
![Rain putting out open fires while a fire under a roof keeps burning](docs/media/rain.webp)

Fires are burning when the rain starts. **The open ones go out; the one under the stone roof does not.** The ground
darkens as it soaks, and water poured off the roof fills the stone trough.

`--example rain`

### Battle in the rain
![The two armies fighting in heavy rain](docs/media/rain_battle.webp)

Wet priming: many pulls of the trigger give only a spark, and smoke clears faster.

`--example muskets -- out rain`

### Fog
![Fog over a field, cleared near a campfire and then blown away](docs/media/fog.webp)

Ground fog hides the legs of things and lies thickest over the pond. The campfire burns itself a clearing. Then a wind
gets up and carries it all off. Your game can ask how much fog lies between two points, to decide who can see whom.

`--example fog`

---

## Limits to know before you build on it

- **Speed is the main one.** Resting bodies never sleep and every body is checked against every other. On a 2-core
  cloud machine, 40 resting 2x2x2 crates cost about 9 ms per 60 Hz frame and four 4x20x4 logs about 16 ms.
- **Collision is by sample points,** so two shallow edges can overlap, and thin floors can be punched through.
- **No chunks, terrain streaming, player collision, sound or saving.**
- **The window and the GPU renderer** have only been run on a headless machine with a software driver.

The full list is in the [documentation](docs/DOCUMENTATION.md#limits).
