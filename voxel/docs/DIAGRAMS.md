# Diagrams

Drawn for voxel-engine 0.2.0. Rebuild with `python3 docs/make_diagrams.py`.

## Structure

### Context: who uses voxel-engine

![Context: who uses voxel-engine](diagrams/01-context.svg)

**Trade-off:** The engine draws into pixels and leaves the window to someone else: easy to host anywhere, at the cost of copying every GPU frame back before it can be shown.

### Containers: what gets built in voxel/

![Containers: what gets built in voxel/](diagrams/02-containers.svg)

**Trade-off:** One library with no dependencies by default keeps builds quick; the price is that demo code (soldiers, cannon, horse) lives outside it and a game has to copy what it wants.

### lo-suite: which folders depend on which

![lo-suite: which folders depend on which](diagrams/03-lo-suite.svg)

**Trade-off:** Path dependencies let folders change together without publishing crates, so the folder layout has to stay as it is. (texlo links to no other folder and is left out.)

### Components inside voxel-engine

![Components inside voxel-engine](diagrams/04-components.svg)

**Trade-off:** Every system adds its methods to one Physics type. Systems can affect each other in a line of code, but none of them can be taken out on its own.

### What a game holds, and what Physics holds

![What a game holds, and what Physics holds](diagrams/05-data-model.svg)

**Trade-off:** Plain public fields make anything reachable and easy to script, but nothing stops a game from leaving an index pointing at a body it has already emptied.

## How it runs

### One frame of a game

![One frame of a game](diagrams/06-game-loop.svg)

**Trade-off:** A single fixed order is easy to follow and to repeat, but drawing waits for physics, so a slow step is a slow frame.

### Inside world.step: the order systems run

![Inside world.step: the order systems run](diagrams/07-step-order.svg)

**Trade-off:** Running systems one after another avoids solving them together; an effect from a later system (fire eating a rope) is felt one frame late.

### One rigid-body substep

![One rigid-body substep](diagrams/08-substep.svg)

**Trade-off:** Point samples and repeated impulses are small and stable enough for a game, but are not exact: shallow edge overlaps can be missed.

### Drawing: what goes over what

![Drawing: what goes over what](diagrams/09-draw-order.svg)

**Trade-off:** Layering effects over a finished picture works with either renderer, but fog cannot stop at walls and clumps draw over everything.

### Sequence: a click chops the tree in Woodcut

![Sequence: a click chops the tree in Woodcut](diagrams/10-click-to-chop.svg)

**Trade-off:** Looking the voxel up in the last picture is exact for what the player sees and needs no ray casting, but it only ever answers about what was drawn.

### What affects what

![What affects what](diagrams/11-interactions.svg)

**Trade-off:** A table shows 28 links that arrows could not without crossing. Each is a simple game rule, not a coupled simulation.

### Turning power: wind, water and steam

![Turning power: wind, water and steam](diagrams/12-power.svg)

**Trade-off:** A gear is just a speed ratio between two shafts: cheap and it never jitters, but it cannot slip or break.

### The life of a shot

![The life of a shot](diagrams/13-shot-life.svg)

**Trade-off:** Shots are points or balls moved in short hops, so fast ones never tunnel, but they pass through each other.

## States

### States of a boiler

![States of a boiler](diagrams/14-boiler.svg)

**Trade-off:** Heat comes from voxels that are really burning, so fire, water and fuel all matter; pressure itself is one number, not simulated gas.

### States of a flintlock

![States of a flintlock](diagrams/15-flintlock.svg)

**Trade-off:** The lock only keeps time and luck. The ball, smoke and recoil are the game's to fire, which keeps it usable for any gun.

### States of a voxel that can burn

![States of a voxel that can burn](diagrams/16-burning-voxel.svg)

**Trade-off:** Only voxels near fire are tracked, so an unburnt world costs nothing; air, oxygen and real heat are not modelled.

### States of a rope or chain

![States of a rope or chain](diagrams/17-rope.svg)

**Trade-off:** A rope pulls straight between its two ends, which is cheap and stable, so it cannot wrap round a post and pull from there.

### States of a patch of ground

![States of a patch of ground](diagrams/18-ground.svg)

**Trade-off:** Ground is a height-free layer of columns: it can be torn, soaked and burnt, but a trench does not change collision.

## Tooling

### How the engine is tested and its pictures made

![How the engine is tested and its pictures made](diagrams/19-build-and-docs.svg)

**Trade-off:** The clips are rebuilt from the real demos, so they cannot drift from the code, but someone has to run the script and look at them.
