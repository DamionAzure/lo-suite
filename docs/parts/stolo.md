# Stolo: the store

[All parts](../DIAGRAMS.md)

## Stolo: the store: what is in it

![Stolo: the store: what is in it](../reference/stolo/00-map.svg)

**Trade-off:** One small crate is easy to trust and copy, and offers only what it implements.

## Saving a value

![Saving a value](../reference/stolo/10-set.svg)

**Trade-off:** Rewriting the whole area each time cannot leave half a save, and gets slower as an area grows.

## Opening an area

![Opening an area](../reference/stolo/11-load.svg)

**Trade-off:** A damaged file never blocks the program, but its data stays aside until someone looks.
