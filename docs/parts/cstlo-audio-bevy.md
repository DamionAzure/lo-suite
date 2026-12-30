# cstlo-audio-bevy

[All parts](../DIAGRAMS.md)

## cstlo-audio-bevy: what is in it

![cstlo-audio-bevy: what is in it](../reference/cstlo-audio-bevy/00-map.svg)

**Trade-off:** A separate crate keeps Bevy out of every other build.

## The engine inside Bevy

![The engine inside Bevy](../reference/cstlo-audio-bevy/10-bevy.svg)

**Trade-off:** Bevy drives the timing; the engine only fills what it is asked for.
