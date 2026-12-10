# lo-suite

> **Status:** while not actively maintained, this remains one of my major projects. I built these libraries for my own
> graphics and app projects, then realised they're useful to other developers too, so I'm releasing them for anyone to use. They have test
> suites, but this isn't a supported product: I can't promise quick replies to issues or pull requests, and APIs,
> file formats and layouts may still change without notice.

A family of small, mostly dependency-light Rust libraries and Cargo projects for graphics and app making: terminal apps, GPU-drawn apps, and the pieces underneath them. They live
together because they depend on each other by relative path.

| Folder | What it is |
|---|---|
| [`vexlo/`](vexlo) | [Ratatui](https://ratatui.rs) drawn on the GPU (`ratatui-wgpu` + wgpu), plus a pixel-space overlay for what a terminal grid can't do: mixed font sizes, alpha, half-cell offsets, smooth motion. Also home to the Vexlo apps (a web page viewer, text, sprite, grid and input labs, and the cstlo games in a window). |
| [`texlo/`](texlo) | A terminal shell that hosts plugins and shares live state between every terminal you open it in. Includes a reference plugin (`networkspace`) and templates for new ones. |
| [`weblo/`](weblo) | From-scratch HTML + CSS parsers (and a JS lexer) in pure Rust. No Node, no Chromium, no dependencies. |
| [`weblo-js/`](weblo-js) | Weblo plus QuickJS: runs a page's scripts against Weblo's DOM, no browser. |
| [`stolo/`](stolo) | A tiny persistent key-value store shaped like `localStorage`. Std only. |
| [`cstlo/`](cstlo) | A declarative, Ratatui-style Wolfenstein 3D-like raycasting engine for the terminal, with demo games (FPS, TPS, ring, air combat, RPG), a software 3D "prism" renderer, and a sprite editor. |

Each folder has its own README with details.

## Building

You need Rust 1.85 or newer (the projects use the 2024 edition).

**Every project is its own Cargo workspace.** Run `cargo` from inside the project's folder, not from the repo root:

```sh
cd weblo && cargo test            # no dependencies, builds in about a second
cd stolo && cargo test
cd cstlo && cargo run -p cstlo-fps    # play the demo in your terminal
cd vexlo && cargo run --release       # GPU demo window (needs a GPU with Vulkan, Metal or DX12)
```

**Keep the folder layout intact.** The projects reference each other with relative paths (for example
`vexlo/apps/cstlo` points at `../../../cstlo/...`), so don't move a folder out on its own. If you only want one
project, copy it together with the folders it depends on: `vexlo` needs `weblo`, `weblo-js`, `stolo`
and `cstlo`.

## Licence

[Apache License 2.0](LICENSE). Copyright 2026 DamionAzure.

Bundled fonts and test data keep their own licences: see [THIRD-PARTY.md](THIRD-PARTY.md).
