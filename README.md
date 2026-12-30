# lo-suite

> **Status:** while not actively maintained, this remains one of my major projects. I built these libraries for my own
> graphics and app projects, then realised they're useful to other developers too, so I'm releasing them for anyone to use. They have test
> suites, but this isn't a supported product: I can't promise quick replies to issues or pull requests, and APIs,
> file formats and layouts may still change without notice.

A family of small, mostly dependency-light Rust libraries and Cargo projects for graphics and app making: terminal apps, GPU-drawn apps, and the pieces underneath them. They live
together because they depend on each other by relative path.

| Folder | What it is |
|---|---|
| [`vexlo/`](vexlo) | [Ratatui](https://ratatui.rs) drawn on the GPU (`ratatui-wgpu` + wgpu), plus a pixel-space overlay for what a terminal grid can't do: mixed font sizes, alpha, half-cell offsets, smooth motion. Also home to the Vexlo apps (a web page viewer, text, sprite, grid and input labs, and the cstlo games in a window), and to see-through **desktop companion** windows: a pet that wanders over your desktop, with a tray icon, hide-from-taskbar, start-at-login and a pointer/idle watcher, plus desktop widgets (clock and calendar, timer, system meters). |
| [`texlo/`](texlo) | A terminal shell that hosts plugins and shares live state between every terminal you open it in. Includes a reference plugin (`networkspace`) and templates for new ones. |
| [`weblo/`](weblo) | From-scratch HTML + CSS parsers (and a JS lexer) in pure Rust. No Node, no Chromium, no dependencies. |
| [`weblo-js/`](weblo-js) | Weblo plus QuickJS: runs a page's scripts against Weblo's DOM, no browser. |
| [`stolo/`](stolo) | A tiny persistent key-value store shaped like `localStorage`. Std only. |
| [`link/`](link) | Lets another program, such as a companion built with Tauri, talk with the pets and widgets. Std only, with a sample Tauri app. |
| [`voxel/`](voxel) | A small voxel engine built around physics (ropes, gears, water, fire, weather, steam, black powder) with CPU and `wgpu` renderers, and `woodcut`, a small test game on it. **Frozen at 0.2.0, no longer developed.** |
| [`cstlo/`](cstlo) | A declarative, Ratatui-style Wolfenstein 3D-like raycasting engine for the terminal, with demo games (FPS, TPS, ring, air combat, RPG), a software 3D "prism" renderer (streamed voxel worlds with background chunk meshing, plus a hex-tile **tactics game** on a big heightmapped world where you can run from battles), and a sprite editor. |

Each folder has its own README with details.

## Architecture

### lo-suite: how the folders fit together

![lo-suite: how the folders fit together](docs/diagrams/suite-map.svg)

For more detail, [docs/DIAGRAMS.md](docs/DIAGRAMS.md) has diagrams of every part.

## Newer things worth trying

```sh
cd cstlo && cargo run --release -p cstlo-prism --example tactics_demo   # hex tactics skirmish, written as pictures
cd vexlo && cargo run --release -p cstlo-vexlo --bin cstlo-tactics-vexlo # the tactics game in a window
cd vexlo && cargo run --release -p cstlo-vexlo --bin cstlo-companion-vexlo -- --pets 2 --look cat,mint,bow
cd vexlo && cargo run --release -p widgets-vexlo --bin vexlo-widgets -- all
cd cstlo && cargo run --release -p cstlo-audio --bin lo-audio -- demo -o demo   # music as WAV files
```

- **Tactics game** (`cstlo/cstlo-prism`, played from `vexlo/apps/cstlo`): flat-top hex columns with heights, one
  continuous world (no arena edge), line of sight, high ground and cover, and battles you can walk away from.
  Movement keys are Q W E / A S D; the mouse does the rest.
- **Desktop companions** (`vexlo`): a borderless, transparent, always-on-top window you can drag. Options include
  a tray icon, hiding from the taskbar/dock, starting at login (`--autostart on`), and reacting to the pointer and
  to being idle. It never sees which keys you press or which windows you use; it reads only what you type into the pet itself, and keeps none of it on disk. Pets come in five kinds, six colours
  and five accessories, remember their name and look between runs, and can be run several at a time (`--pets 3`).
  You can stroke them, throw them, type tricks to them and drop files on them, and they dance to the music widget.
  A pet can also wear your own animated 3D model (`--model file.glb`) or a Tauri desktop pet's sprite sheet
  (`--sprites folder-or-json`). It can run commands you list in `commands.txt`, open apps, folders and web pages if
  you allow it, and chat through Claude or an OpenAI-style service with your own key (off by default; it asks
  before running anything).
- **Widgets** (`vexlo/apps/widgets`): see-through desktop widgets: a clock with a month calendar, a pomodoro and
  countdown timer (the pets cheer you on through focus sessions), CPU/memory meters (Linux only for now), and a music
  player for your own files (MP3, FLAC, WAV, M4A, the sound of MP4 videos and more) or the built-in tracks, in three
  looks: a flat panel (`music`), a CD jewel case with buttons (`case`), or the case alone (`jewel`). Right-click any of
  them, or a pet, for a menu.
  `cargo run --release -p widgets-vexlo --bin vexlo-widgets -- all`.
- **Music and sound** (`cstlo/cstlo-audio`): our own pure-Rust audio engine. Synthesized instruments, a small text
  format for scores, layers that fade in and out with game intensity, track changes and jingles that wait for the
  beat, and your own recorded stems. The tactics game uses it (explore and battle music, jingles, effects), the
  companion pops when poked, the timer chimes and can play focus/break music; all take `--mute`. Never listened to
  by its author: only timing and levels are tested. It has backends for rodio, cpal, SDL2, miniaudio, OpenAL, JACK
  and PipeWire, adapters for Kira and Bevy, a web build (`cstlo/cstlo-audio-wasm`) and a CLAP/VST3 instrument
  (`cstlo/cstlo-audio-clap`). It reads MIDI, SoundFonts, tracker modules and FLAC/MP3/Ogg/Opus/AAC, and writes
  FLAC and Ogg. None has been heard on real hardware; its README says how far each one was tested.

Honest limits: nobody has heard the music yet (see above). The window, tray and desktop-watching code has only been compiled and unit-tested on Linux in a
sandbox with no display. The Vexlo apps' Windows code has been type-checked but never linked or run; the macOS
paths have not been compiled. None of it has been run on a real desktop. Wayland gives no pointer or idle information and no taskbar control, and GNOME needs the AppIndicator
extension for tray icons. Details are in `vexlo/README.md`.

## Building

You need Rust 1.85 or newer (the projects use the 2024 edition); `voxel` needs 1.88.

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
and `cstlo`. `voxel` needs `vexlo`, and so those too.

## Licence

[Apache License 2.0](LICENSE). Copyright 2026 DamionAzure.

Bundled fonts and test data keep their own licences: see [THIRD-PARTY.md](THIRD-PARTY.md).
