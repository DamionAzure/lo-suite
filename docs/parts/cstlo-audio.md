# cstlo-audio

[All parts](../DIAGRAMS.md)

## cstlo-audio: what is in it

![cstlo-audio: what is in it](../reference/cstlo-audio/00-map.svg)

**Trade-off:** Many optional backends cover many hosts, and each needs its own system library to build.

## From text to sound

![From text to sound](../reference/cstlo-audio/10-score.svg)

**Trade-off:** Rendering loops ahead makes playing cheap and costs memory and a wait at start.

## When a change is heard

![When a change is heard](../reference/cstlo-audio/11-timing.svg)

**Trade-off:** Waiting for the beat sounds musical and means a change is never instant.

## Who calls whom while playing

![Who calls whom while playing](../reference/cstlo-audio/12-threads.svg)

**Trade-off:** The engine counts frames and never reads a clock, so a test and the speakers get the same samples.

## Choosing a backend

![Choosing a backend](../reference/cstlo-audio/13-backend.svg)

**Trade-off:** A game never names a backend, so a missing sound card is quiet instead of an error.
