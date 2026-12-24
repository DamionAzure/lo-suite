# cstlo-audio-clap: the engine as a CLAP and VST3 instrument

One library that is both plugin formats. A DAW track plays the engine's adaptive music and sound effects from MIDI
notes. There is no plugin window: the DAW draws the two sliders.

## Build and install (Linux)

```sh
cargo build --release

# CLAP
mkdir -p ~/.clap
cp target/release/libcstlo_audio_clap.so ~/.clap/cstlo-audio.clap

# VST3 (a folder with this layout)
mkdir -p ~/.vst3/cstlo-audio.vst3/Contents/x86_64-linux
cp target/release/libcstlo_audio_clap.so ~/.vst3/cstlo-audio.vst3/Contents/x86_64-linux/cstlo-audio.so
```

Windows and macOS builds have never been attempted.

## Playing it

| MIDI notes | Does |
|---|---|
| 35 | stop the music (2 s fade) |
| 36, 37, 38, 39 | play `explore`, `battle`, `focus`, `break` |
| 48 to 52 | stingers `win`, `lose`, `escaped`, `chime`, `ping` |
| 60 to 68 | effects `tick pop hit step thud miss alarm chime select`, louder with velocity |

Note 60 is middle C; DAWs disagree on whether to call it C3 or C4, so the table gives numbers.

Parameters: **Intensity** (how many layers play; the mod wheel moves it too) and **Volume**. Both can be automated
and are saved with the project. The music keeps its own tempo and does not follow the host's transport.

## What was checked

- `cargo test --release`: notes start sound on the exact sample, through both interfaces.
- [clap-validator](https://github.com/free-audio/clap-validator) 0.4.1: 35 passed, 0 failed, 9 skipped.
- Steinberg's VST3 `validator` (SDK 3.8): 47 of 47 passed; 537 of 537 with `-e` (extensive).

Not checked: **no DAW has loaded either one**, and nobody has listened to the output.

## Licences

This crate is Apache-2.0. It uses `clap-sys` and the `vst3` bindings (both MIT or Apache-2.0). Steinberg released
VST 3 under the MIT licence with SDK 3.8. "VST" is a Steinberg trademark: see their usage guidelines before using
the name or logo on a product.
