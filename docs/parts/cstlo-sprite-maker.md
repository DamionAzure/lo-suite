# cstlo-sprite-maker

[All parts](../DIAGRAMS.md)

## cstlo-sprite-maker: what is in it

![cstlo-sprite-maker: what is in it](../reference/cstlo-sprite-maker/00-map.svg)

**Trade-off:** The editor holds no terminal code, so it can be tested alone, and drawing needs its own module.

## Editor and command line share one command language

![Editor and command line share one command language](../reference/cstlo-sprite-maker/10-how.svg)

**Trade-off:** Scripts and the editor cannot drift apart, but each new operation must work without a screen.
