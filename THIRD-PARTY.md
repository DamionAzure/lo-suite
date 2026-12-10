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

## Everything else

All other source, art, models and sample pages (including `cstlo/cstlo-prism/assets/` and the files in
`vexlo/apps/weblo-view/pages/`) were written for this project.
