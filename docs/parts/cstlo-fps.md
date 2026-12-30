# cstlo-fps: the first-person demo

[All parts](../DIAGRAMS.md)

## cstlo-fps: the first-person demo: what is in it

![cstlo-fps: the first-person demo: what is in it](../reference/cstlo-fps/00-map.svg)

**Trade-off:** The game is a library with a thin main, so a window front end can reuse it at the cost of one more layer.

## Twelve Rooms: the engine runs, this crate declares

![Twelve Rooms: the engine runs, this crate declares](../reference/cstlo-fps/10-how.svg)

**Trade-off:** Adding a level is one file, but game behaviour is limited to what the engine and its events offer.
