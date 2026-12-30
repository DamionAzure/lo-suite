# cstlo engine

[All parts](../DIAGRAMS.md)

## cstlo engine: what is in it

![cstlo engine: what is in it](../reference/cstlo-engine/00-map.svg)

**Trade-off:** The engine is one crate, so a game gets everything from one dependency and also compiles parts it never uses.

## The terminal game loop

![The terminal game loop](../reference/cstlo-engine/10-loop.svg)

**Trade-off:** The terminal is only a presenter, so the same step and render run headless in tests.

## Fixed ticks inside step

![Fixed ticks inside step](../reference/cstlo-engine/11-tick.svg)

**Trade-off:** Rules run the same at any frame rate; after a long stall the game slows rather than catching up.

## Drawing a frame

![Drawing a frame](../reference/cstlo-engine/12-render.svg)

**Trade-off:** One renderer trait allows two ways of drawing, and both must keep supporting every feature.

## A game is data plus hooks

![A game is data plus hooks](../reference/cstlo-engine/13-declare.svg)

**Trade-off:** Declaring a game is short, but behaviour the data cannot express has to go through hooks.

## Art from outside

![Art from outside](../reference/cstlo-engine/14-art.svg)

**Trade-off:** Readers written in the crate avoid an image library and support only what they implement.
