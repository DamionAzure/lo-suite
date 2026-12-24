# Third-party material

Everything in this repository is covered by the [Apache License 2.0](LICENSE) **except** the files below, which
keep their own licences. Rust dependencies are fetched by Cargo at build time and are not included here; see each
project's `Cargo.lock` for the exact versions.

## Fonts (`vexlo/assets/`)

| File | Font | Licence | Licence text |
|---|---|---|---|
| `CascadiaMono-Regular.ttf` | Cascadia Mono, © Microsoft Corporation | SIL OFL 1.1 | `CascadiaOFL.txt` |
| `Fairfax.ttf` | Fairfax, © Kreative Software | SIL OFL 1.1 | `FairfaxOFL.txt` |
| `LiberationSans-Regular.ttf`, `-Bold.ttf`, `-Italic.ttf`, `-BoldItalic.ttf` | Liberation Sans, © Red Hat, Inc. (digitized data © Google Corporation) | SIL OFL 1.1 | `LiberationSans-LICENSE.txt` |

The OFL lets you use, bundle and redistribute these fonts, but not sell them on their own, and requires that the
licence text travel with them. Keep the `*OFL.txt` / `*-LICENSE.txt` files next to the fonts.

## Vendored code

- `vexlo/vendor/ratatui-wgpu/`: a copy of [`ratatui-wgpu`](https://github.com/Jesterhearts/ratatui-wgpu) 0.6.0, by
  Jesterhearts, MIT or Apache-2.0 (`LICENSE-MIT`, `LICENSE-Apache` in that folder), with two small additions for
  see-through windows described in `VEXLO-PATCH.md`.

## Test data

- `cstlo/cstlo/tests/data/aseprite/`: sample `.aseprite` files and PNG references from the
  [`asefile`](https://github.com/alpine-alpaca/asefile) project, © 2020 Alpine Alpaca Games, MIT licence
  (`LICENSE-asefile.txt` in the same folder).

## Optional audio dependencies (`cstlo/cstlo-audio`)

Fetched by Cargo only when the matching feature is on. Licences are as the crates declare them; check `Cargo.lock`
and each crate before redistributing a build.

| Feature | Crates | Licence |
|---|---|---|
| `formats` | `symphonia` | MPL-2.0 |
| `formats` | `flacenc` | Apache-2.0 |
| `formats` | `opus-decoder` | MIT or Apache-2.0 |
| `miniaudio` | `maudio` (builds miniaudio's C source, public domain or MIT-0) | MIT |
| `tracker` | links the system libopenmpt (BSD-3-Clause) | no code included |
| `formats` | `vorbis_rs` (bundles libvorbis/aoTuV and libogg) | BSD-3-Clause |
| `midi` | `midly` | Unlicense (public domain) |
| `soundfont` | `rustysynth` | MIT |
| `jack` / `pipewire` / `sdl2` | `jack`, `pipewire`, `sdl2` | MIT |
| `cpal` | `cpal` | Apache-2.0 |
| `kira` | `kira` | MIT or Apache-2.0 |
| `output` | `rodio` | MIT or Apache-2.0 |
| `openal` | links the system OpenAL (OpenAL Soft is LGPL-2.1) | no code included |

The plugin crate `cstlo/cstlo-audio-clap` also uses `clap-sys` and `vst3` (with `com-scrape-types`), all MIT or
Apache-2.0.

The small audio files in `cstlo/cstlo-audio/tests/fixtures/` are a synthetic 440 Hz sine tone, made with ffmpeg for
testing the decoders; they are not recordings of anything.

## CPU drawing and widgets (`vexlo`)

`softbuffer` (MIT or Apache-2.0) puts CPU-drawn pictures on screen. The meters widget uses `libc` (MIT or Apache-2.0).

## Everything else

All other source, art, models and sample pages (including `cstlo/cstlo-prism/assets/` and the files in
`vexlo/apps/weblo-view/pages/`) were written for this project.
