# cstlo-tps: the third-person arena

[All parts](../DIAGRAMS.md)

## cstlo-tps: the third-person arena: what is in it

![cstlo-tps: the third-person arena: what is in it](../reference/cstlo-tps/00-map.svg)

**Trade-off:** It reuses the engine's triangle renderer, so the arena needs very little code of its own.

## The arena's wave loop

![The arena's wave loop](../reference/cstlo-tps/10-waves.svg)

**Trade-off:** The waves are a fixed list in code, so the difficulty curve is exact but hand made.
