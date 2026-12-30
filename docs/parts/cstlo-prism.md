# cstlo-prism: the 3D branch

[All parts](../DIAGRAMS.md)

Loads models, draws them on the CPU and runs block and hex worlds.

## cstlo-prism: the 3D branch: what is in it

![cstlo-prism: the 3D branch: what is in it](../reference/cstlo-prism/00-map.svg)

**Trade-off:** It draws on the CPU, so it runs anywhere and pays for every pixel itself.

## One rendered frame

![One rendered frame](../reference/cstlo-prism/10-render.svg)

**Trade-off:** Bands use up to eight cores without locks; one busy band can hold the others up.

## What a Scene is made from

![What a Scene is made from](../reference/cstlo-prism/11-load.svg)

**Trade-off:** Everything becomes the same Scene, so the renderer never learns where content came from.

## Streaming the endless block world

![Streaming the endless block world](../reference/cstlo-prism/12-stream.svg)

**Trade-off:** A chunk is a pure function of the seed, so only your edits need keeping.

## Explore and battle share one map

![Explore and battle share one map](../reference/cstlo-prism/13-tactics.svg)

**Trade-off:** With no separate arena, terrain and sight lines matter in both modes and a unit can walk away.

## The entity system sits beside the scene

![The entity system sits beside the scene](../reference/cstlo-prism/14-ecs.svg)

**Trade-off:** Renderer and physics need not know the ECS, and positions live in two places until synced.

## Walking on solid meshes

![Walking on solid meshes](../reference/cstlo-prism/15-walk.svg)

**Trade-off:** A grid of triangles finds neighbours quickly and has to be kept up to date when meshes change.
