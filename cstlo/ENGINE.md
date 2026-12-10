# Engine batch 1: performance, quality, see-not, physics

Everything is additive: existing worlds look and play as before unless you opt in.

## Turn it on

```rust
World::new("My game")
    .target_fps(144)                                    // or 60: hold it, adaptively
    .quality(Quality::high())                           // 4 samples/pixel, mipmaps, culling
    .lighting(Lighting::new().fog(Fog::exp2(Rgb(120, 130, 150), 0.06)))
```

Command line (any game using `cstlo::run`): `--fps 144 --adaptive --aa x4 --no-lod --no-cull --draw-distance 40 --threads 4`.
Runtime: `game.set_fps(..)`, `set_quality(..)`, `set_adaptive(..)`, `report_frame_time(secs)` (call once per frame after `render`),
`render_tier()`, `render_stats()`.

## What changed

| Area | What | Where |
|---|---|---|
| **60 / 144 fps** | Raycaster: column-major buffers, per-row depth table (no per-pixel divide), fixed-point light, no libm `floor` per pixel, optional multithreading. Triangles: scanline span fill (no bounding-box waste), horizontal bands across threads. `LTO` release profile. | `render.rs`, `raster.rs`, `Cargo.toml` |
| **Frame-time governor** | Drops 4x AA, then 3D resolution (75%, 50%), when frames exceed the budget; climbs back after ~1.5 s of headroom. HUD stays sharp. | `quality.rs` `Governor` |
| **4 to 256 samples per pixel** | `Aa::X4` (2x2), `X16` (4x4), `X64` (8x8), `X256` (16x16): rendered at that many times the size and box-resolved; each step costs that many times more fill. `--aa x16` etc. The governor steps down through every level. Both rasterizers. | `Game::render`, `Framebuffer::resolve_from` |
| **Fog** | Linear / Exp / Exp2, blended per pixel via a light table. Geometry lost in fog is not drawn at all. | `quality.rs` `Fog`, `LightTable` |
| **LOD** | 4-level mip chain per texture, chosen per surface by texel footprint (per pixel in triangles). Draw distance. | `material.rs` |
| **See-not** | Raycaster records the tiles its rays cross; sprites in unseen tiles, behind everything in a column, off-screen or sub-pixel are skipped. Triangles: a ray fan marks visible tiles, quads grouped per tile, back-face + frustum culled. | `render.rs`, `raster.rs` |
| **Physics** | Fixed 120 Hz tick, whatever the frame rate. One-shot inputs wait for a tick (never lost, never doubled). Camera interpolates between ticks. A hitch becomes small steps: no tunnelling. | `game.rs` `step`/`tick` |
| **Sim LOD** | `Quality::sim_distance(n)`: far, non-fighting units re-plan routes less often. | `game.rs` |

## Measured (1 CPU core, same scene as before the work)

| | before | after |
|---|---|---|
| raycast 480x270 | 3.62 ms | 2.24 ms |
| raycast 960x540 (= 4x AA cost) | 14.39 ms | 9.03 ms |
| triangles 480x270 | 5.60 ms | 2.29 ms |
| triangles 960x540 | 18.59 ms | 8.82 ms |

`cargo run --release -p cstlo --example bench` reproduces this; `--example showcase -- dir` writes comparison images.
The sandbox had one core, so **multithread scaling is untested** (output is tested identical for 1..16 threads).
4x AA at 144 fps on one core does not fit (9 ms vs 6.9 ms); that's what the governor is for.

## Things to know

* `[profile.release]` (LTO) only applies from the *workspace root*. If you build `cstlo` from another workspace (Vexlo), copy it there.
* `Event::Tick { dt }` now fires per physics tick (120 Hz, `dt = 1/120`), not per frame.
* Terminals can't show 144 fps; the loop will aim for it, the picture is bounded by the emulator. Use the Vexlo window for that.
* Culling can flip a few pixels on triangle seams (depth ties); raycaster is pixel-exact.
* Two existing tests were tuned to the old coarse integrator and were adjusted (jump peak is capped by head clearance; bolt-dodge timing).

## Merged with Ember Ring (after batch 1)

* The batch was cut from the six-wave Ember Ring; this tree carries the current one (12 waves, four annex rooms, boons) on top of
  the batch engine. The engine pieces that came after the batch (altar sprites, `Ctx::spawn_sprite` / `remove_sprites`,
  `Game::sprite_positions` / `door_openness`) are re-applied on it. All tests pass: engine 133 + 23, fps 3, tps 12, ring 29, Vexlo 8.
* `cstlo-ring` now asks for `.target_fps(60)` and `Quality::high()` (4x AA, mipmaps, culling), so the governor is on: it drops AA and
  then 3D resolution on a slow machine and climbs back. `--aa off`, `--fps N`, `--no-lod`, ... still override it. Tested in
  `it_asks_for_60_fps_with_4x_aa_and_backs_off_when_frames_run_long`.
* Vexlo now feeds the governor: `vexlo/apps/cstlo` times each render and calls `game.report_frame_time(..)` (batch 1 had left this
  undone, so `target_fps` games ran at fixed quality in the window). Its `--aa` command-line flags are not wired; the window has no CLI.
* `cargo run --release -p cstlo-ring --example bench` measures the real game (wave 1 in progress, camera circling the dais).
  One core, release, this machine:

  | Ember Ring | before batch 1 | after |
  |---|---|---|
  | 480x270 | 4.79 ms (209 fps) | 2.88 ms (347 fps) |
  | 960x540 | 16.49 ms (61 fps) | 9.31 ms (107 fps) |
  | 480x270, 4x AA | n/a | 10.25 ms (98 fps) |
  | 960x540, 4x AA | n/a | 37.26 ms (27 fps), so the governor steps down here |

  Culling and LOD cost a little in this open, round arena (nearly everything is visible): at 960x540 turning both off measured
  7.9 ms against 9.3 ms. That was one run, so treat it as a hint, not a result; LOD is what keeps the floor checkerboard from shimmering.
* The Vexlo workspace has no `[profile.release]` with LTO (it only applies from the workspace root it is written in). Copy the three
  `[profile.release]` lines from `cstlo/Cargo.toml` into `vexlo/Cargo.toml` for the full speed-up; I did not change Vexlo's profile
  because it affects every Vexlo app's release build time.

## Batch 2: physics (all opt-in; `Physics::new()` changes nothing)

```rust
World::new("Arena")
    .physics(Physics::new()
        .momentum(Momentum::new())     // or Momentum::heavy() for ice / mechs; .accel() .friction() .air_control()
        .knockback(1.0)                 // hits shove people; heavy things barely move
        .separation(true))              // units push each other apart
// a grenade: arcs, bounces twice off floor/walls/ceiling, goes off when its fuse ends or bounces run out
Projectile::new(ProjectileKind::Fireball, Faction::Origin).gravity(9.8).lob(3.0).bounces(2).restitution(0.55).splash(2.0, 60)
```

| Feature | How it behaves |
|---|---|
| **Momentum** | Velocity chases the wanted velocity at `accel` tiles/s², falls toward zero at `friction` when no key is held, `air_control` of that in the air. A wall zeroes that axis only, so you still slide along it. The dodge roll hands its speed to the slide. `Game::velocity()` reads it. |
| **Knockback** | Speed = `strength * 0.6 * sqrt(damage) / mass`, capped at 7 tiles/s, dying under exponential drag (frame-rate independent). Mass = max health / 80, so a Skeleton is 1.0 and a boss 4.0. Applies to direct hits, splash, hitscan and melee, for units and for the player. Never into a wall. |
| **Separation** | Overlapping living units are pushed half each, never into a wall; units stacked on one spot split along a direction fixed by their indices (deterministic). |
| **Ballistics** | `gravity` + `lob` give an arc; floor/ceiling/wall hits bounce (keeping `restitution` of the speed) while `bounces` last, then detonate. A shot that has nearly stopped bouncing rolls to a halt instead of burning its bounces. Default projectiles are untouched: `gravity`, `lob` and `bounces` are all zero. `Game::projectile_positions()` returns position and height. |

Also new: `Game::ally_positions()`, `Game::velocity()`, `Game::projectile_positions()`.
Tests: `cargo test -p cstlo --test physics` (19) plus 7 unit tests in `physics.rs`; every knockback and momentum result is also checked identical at 30 and 144 fps.

Not switched on in any shipped game: Ember Ring keeps its classic movement. To try it there, add `.physics(Physics::new().momentum(Momentum::new()).knockback(0.8).separation(true))` to its `World`.

## Batch 3: adaptive supersampling (the x4 ... x256 levels, made affordable)

Drawing every pixel at 16x16 samples means a 256x larger frame: at 480x270 that is a 7680x4320 image, hundreds of
megabytes, and at 1080p it runs out of memory. Almost all of that work is wasted on flat surfaces. Now the extra
samples are spent only where they matter, on by default (`Quality::adaptive_aa`):

1. draw the frame once at 1 sample per pixel;
2. find the 8x8 tiles that contain an *edge*;
3. redraw just those tiles at f x f samples (as windows of a virtual frame) and average them down.

Memory is one run of tiles, not one giant frame, so x256 works at any window size.

```rust
Quality::new().aa(Aa::X64).aa_edges(AaEdges::Geometry)   // or --aa x64 --aa-edges geometry
```

| `AaEdges` | An edge is | Use it for |
|---|---|---|
| `Contrast` (default) | any visible contrast between neighbours, texture detail included (`aa_threshold`, default 28) | the same look as uniform supersampling, incl. smoothing fine texture moire |
| `Geometry` | a change of *surface id* (floor / ceiling / wall face + material / sprite) or a depth jump | much faster: only polygon edges are refined; blocky texels stay crisp (uniform supersampling blurs them) |

How it works underneath: `Rasterizer::render_windows` draws any rectangle of a virtual high-res frame (pixel-exact with
the same crop of a full render, tested for both rasterizers, with and without culling, at 1..N threads);
`Rasterizer::surface_ids` returns each pixel's surface id + depth (both built-in rasterizers keep them). A custom
rasterizer that implements neither still works: the defaults draw the whole virtual frame and cut it up.

Measured on the real Ember Ring scene (320x180, 1 thread, camera circling the dais), vs uniform supersampling at the same level:

| level | `Contrast` | `Geometry` |
|---|---|---|
| x4  | 0.7x (79% of tiles refined) | **1.4x** (26% refined) |
| x16 | 1.0x | **2.4x** |
| x64 | 1.2x | **3.1x** |

`Contrast` matches uniform to within ~0.4 on a 0-765 scale (essentially identical) but this scene is full of texture
detail, so it refines most tiles and saves little: it is the right choice for fidelity, not speed. `Geometry` differs
from uniform by ~11 on average, which is the texel-blurring uniform supersampling does and `Geometry` deliberately doesn't.
One honest limit: `Geometry` does not smooth *texture* aliasing (a checkerboard shimmering in the distance); use `Contrast`
(or leave mipmaps on) for that. `x4` is only worth it as `Geometry`; with `Contrast` plain uniform x4 is cheaper.

Flags (engine CLI and the Vexlo window): `--aa-edges geometry|contrast`, `--uniform-aa` (the old draw-everything way, for comparing).
New: `Game::render_stats()` also reports `aa_tiles_refined` / `aa_tiles_total`; `examples/aa_compare.rs` (cstlo) and
`examples/aa_bench.rs` (cstlo-ring) reproduce the numbers.

## Next batches (not done yet)

1. **Physics II**: unit-vs-player body collision response (shoving past), moving platforms / elevators, explosion force on sprites, swept (continuous) projectile-vs-sprite hits for very fast shots.
2. **Render**: coalesce floor/ceiling quads, perspective-correct sprite shadows, texture filtering (bilinear/trilinear), vertical-FOV/aspect options.
3. **See-not II**: streamed level chunks (lazy texture bake per room), per-room enemy sleep, occlusion for sprites against the depth buffer in the triangle path.
4. **Host**: ~~wire the governor into the Vexlo window loop~~ (done, see above); `--aa` style options for the window, persistent render thread pool instead of scoped spawn per frame.
