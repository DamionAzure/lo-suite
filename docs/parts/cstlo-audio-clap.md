# cstlo-audio-clap: CLAP and VST3

[All parts](../DIAGRAMS.md)

## cstlo-audio-clap: CLAP and VST3: what is in it

![cstlo-audio-clap: CLAP and VST3: what is in it](../reference/cstlo-audio-clap/00-map.svg)

**Trade-off:** The instrument is shared by both plugin formats, so each format only has its own wrapper.

## One instrument, two plugin formats

![One instrument, two plugin formats](../reference/cstlo-audio-clap/10-hosts.svg)

**Trade-off:** Note handling is written once; each format still needs its own parameters and saved state.
