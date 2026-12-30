# Cstlo

A small, declarative **Wolfenstein 3D-style raycasting engine** for the terminal, written in Rust.
You describe a game by calling functions (the Ratatui way); the engine runs the loop.

```
cargo run -p cstlo-fps          # play the demo: 2 levels, doors, keys, enemies, exits
cargo test                       # 120+ tests (raycaster, doors, level builder, shapes, stairs, physics, projectiles, renderer, game rules)
```

Controls: **W/S** move · **A/D** strafe · **←/→** or **Q/E** turn · **J** jump · **Space** use selected item · **F/Enter** use (open a door, retry after defeat) · **1-9** hotbar · **M** minimap · **Esc** quit.
Needs a truecolor terminal (Windows Terminal, iTerm2, kitty, WezTerm, most Linux terminals).
Reach the exit (the green arch) of each level. Gold keys open gold doors; medkits heal; enemies hear gunfire and open doors to come for you.

Performance, quality and physics options (60/144 fps, anti-aliasing, fog, LOD, the frame-time governor) are in **[ENGINE.md](ENGINE.md)**.

## Architecture

### cstlo: crates

![cstlo: crates](docs/diagrams/crates.svg)

### cstlo: from level files to a running game

![cstlo: from level files to a running game](docs/diagrams/build.svg)

### cstlo: one frame

![cstlo: one frame](docs/diagrams/frame.svg)

### cstlo-prism: software 3D pipeline

![cstlo-prism: software 3D pipeline](docs/diagrams/prism.svg)

### cstlo-prism: chunk streaming

![cstlo-prism: chunk streaming](docs/diagrams/chunks.svg)

### cstlo-audio: from score to speakers

![cstlo-audio: from score to speakers](docs/diagrams/audio.svg)

### cstlo-audio: where the engine can run

![cstlo-audio: where the engine can run](docs/diagrams/audio-hosts.svg)

## A game is three things

```
my-game/
├── build.rs         fn main() { cstlo_build::levels("src/levels"); }
└── src/
    ├── main.rs      fn main() -> cstlo::Result<()> { cstlo::run(world::world()) }
    ├── world.rs     cstlo::levels!();  World::new("My Game").fov(66.0).levels(levels::all())
    └── levels/
        ├── 01_entrance.rs   pub fn level() -> Level { ... }
        └── 02_crypt.rs      every .rs file in here is a level — no `mod` lines to maintain
```

Levels run in file-name order (`mod.rs` is ignored). Drop a file in, rebuild, it is in the game.
`Cargo.toml` needs `cstlo` as a dependency and `cstlo-build` as a build-dependency.

`levels/01_entrance.rs` is just function calls:

```rust
Level::new("The Crypt", 36, 16)
    .room(Room::new("Stairwell", 1, 1, 6, 5).walls(Material::Brick))
    .room(Room::new("Ossuary", 8, 1, 14, 9).walls(Material::Stone))
    .sliding_door(7, 3)                          // press F to open; shuts by itself
    .locked_door(22, 4, KeyColor::Gold)          // needs the gold key
    .spawn(3.5, 3.5, Facing::East)
    .sprite(SpriteKind::GoldKey, 11, 13)
    .sprite(SpriteKind::Medkit, 17, 12)
    .enemy(EnemyKind::Skeleton, 13, 5)
    .exit(30, 4)                                 // touching it loads the next level
```

A level starts as solid rock; `room` carves open space and paints the wall ring around it, `door` opens a
gap, `sliding_door` / `locked_door` fill it with a Wolf-style door, `block` drops a single solid tile,
`sprite` places decoration or pickups, `enemy` places a monster, `exit` ends the level. When two rooms share a
wall, the first one declared decides how it looks.

Rooms needn't be boxes, floors needn't be flat: see **Room shapes** and **Height, stairs and jumping** below.

`Game::new` validates every level before starting and reports mistakes in plain words, e.g.
`level 'X': room 'Vault' can't be reached from the spawn point (missing a door?)`.

## Sprite Maker and `.cspr` files: your own pixel art

Built-in sprites are drawn by code. To use your own art instead, draw it in the **Sprite Maker** and hand it to the world:

```
cargo run -p cstlo-sprite-maker -- art/gem.cspr 16x16     # opens the editor (creates the file if new)
```

```rust
World::new("My Game")
    // from a .cspr file:
    .sprite_art(SpriteKind::Treasure, SpriteArt::parse(include_str!("art/gem.cspr")).unwrap())
    // or straight from an Aseprite file, no conversion step:
    .sprite_art_aseprite(SpriteKind::Barrel, include_bytes!("art/barrel.aseprite")).unwrap()
```

(Pictures replace the existing sprite kinds. They are compiled in with `include_str!` / `include_bytes!`, so changing a sprite needs a rebuild.)

`.cspr` is a small **text** file (palette of up to 62 colours, one or more frames, optional tags), so it diffs and merges in git
and can be edited by hand. See `cstlo-sprite-maker/examples/art/gem.cspr`.

**Aseprite works too.** The Sprite Maker reads `.aseprite` / `.ase` files directly (all frames, frame lengths, tags; layers,
groups, opacity, all 19 blend modes, linked cels, tilemaps, RGBA / grayscale / indexed), and PNG sprite sheets from any editor:

```
cstlo-sprite-maker import guard.aseprite art/guard.cspr       # or: open guard.aseprite in the editor; s saves guard.cspr
cstlo-sprite-maker import sheet.png art/guard.cspr 16x16      # 16x16 = size of one frame
cstlo-sprite-maker export art/guard.cspr preview.png          # frames as a PNG sheet
cstlo-sprite-maker process in.cspr out.cspr "resize 32x32" trim "outline #000000"
cstlo-sprite-maker info art/gem.cspr
```

**Chickxel works too.** [Chickxel](https://chickxel.com) writes a PNG sprite sheet plus a Unity `.meta` next to every project; the
Sprite Maker (and `SpriteArt::from_path` / `from_chickxel`) read that pair, so `import sheet.png art/sheet.cspr` picks up `sheet.png.meta`
by itself. Each slice becomes a frame (Unity's bottom-left rectangles are flipped, differently sized slices are lined up on their pivots),
and names like `walk_0`, `walk_1`, `idle_0` become tags `walk` and `idle`. The `.meta` holds no frame lengths (100 ms each) and Chickxel's
own `.chickxel` project file is not documented, so it is not read: open the sheet it writes beside it. In code:
`World::sprite_art_chickxel(kind, png_bytes, meta_text)`. This was written from Unity's documented sprite-sheet format, not from a real
Chickxel export, so send a sample if something does not line up.

Importing keeps your original file untouched. Semi-transparent pixels become solid or see-through, pictures with more than 62 colours
are reduced to 62, and a tag's play direction (reverse / ping-pong) is not kept; slices and user data are ignored.

**Animation.** If a picture has several frames, the game plays them in a loop, each for its own length (set it with `d` in the editor,
or in Aseprite). If the picture has a tag named `idle`, only that tag's frames play, so one file can hold `idle`, `walk`, `attack`...
Identical sprites in a room start at slightly different moments so they don't blink in lockstep. Frame choice follows game time, so it
works in both rasterizers.

In the editor: **Space** or left click paints, right click erases, `p e f l r R o O i` pick the tool (pencil, eraser, fill, line,
rect, ellipse, colour picker), `[ ]` or `1-9` pick colours, `c` edits a colour, `a` adds one, `m` mirrors, `, .` step frames,
`n` copies a frame, `P` plays the animation in the preview, `u`/`y` undo/redo, `s` saves, `:` opens a command line, `?` shows help.
A picture is stretched over the sprite kind's usual size (see `SpriteKind::size`), so draw it with about that shape.
(HUD icons use a picture's first frame.)
The format and every transform live in `cstlo::art` (with PNG in `cstlo::png`), so a game or tool can use them directly.

## Room shapes

A room is a *footprint* (a `Shape`) that the level carves out; every tile whose centre is inside becomes floor,
and the tiles touching it become its walls, so any shape gets proper walls with no extra work.

```rust
Room::new("Atrium", 1, 1, 14, 10)                          // a box (x, y, w, h)
Room::circle("Rotunda", 10.0, 12.0, 6.0)                   // centre (10, 12), radius 6, in tile units
Room::ellipse("Oval", 10.0, 8.0, 7.0, 4.0)
Room::polygon("Wedge", &[(2.0, 2.0), (12.0, 2.0), (2.0, 9.0)])
Room::union("L-Hall", &[(1, 1, 12, 4), (1, 5, 4, 8)])      // boxes joined together: an L, a T, a cross
Room::new("Courtyard", 1, 1, 14, 10).cut(6, 4, 2, 2)       // a box with a pillar-sized hole; call .cut() repeatedly
Room::shape("Anything", Shape::Union(vec![..]))            // build a Shape by hand (Rect, Ellipse, Polygon, Union, Without)
```

All the usual `.walls(..)`, `.floor(..)`, `.ceiling(..)` apply, doors go in any wall tile, and `room_at` and the
reachability check work on the real shape. Tiles are squares, so curves and diagonals come out stair-stepped;
true diagonal walls would need a different raycaster, so this stays on the grid.

## Height, stairs and jumping

Every tile has a **floor height** in wall units (1.0 = one standard wall; the eye is at 0.5). The renderer draws
step faces (*risers*), raised platforms seen from above, and sprites standing on whatever floor is under them.

```rust
Level::new("Keep", 42, 26)
    .ceiling_height(2.2)                                         // taller level (default 1.0); keep it ≥ highest floor + 0.7
    .room(Room::new("Cellar", 1, 1, 30, 10))
    .room(Room::new("Gallery", 34, 1, 6, 10).floor_height(1.0))  // a whole room raised
    .raise(10, 2, 4, 3, 0.25)                                    // or just a rectangle of tiles (a dais; a negative number is a pit)
    .stairs(Stairs::new(26, 5, Facing::East, 8)                  // 8 steps climbing east from tile (26, 5)
        .width(2).step_height(0.125).material(Material::Wood))   // step i is i × 0.125 above the floor behind the first step
```

Declare stairs after the rooms they run through. Step `i` is `i × step_height` above where the flight starts
(`.from(h)` overrides that), so a raised room at `steps × step_height` meets the top step exactly. Width extends to
the right of the climbing direction.

* **Walking.** You walk up anything up to `PlayerConfig::step_height` (0.3) and the camera glides over each step
  instead of snapping. Anything taller is a wall, until you jump. Stepping down is free; dropping more than a
  step makes you fall.
* **Jumping.** **J** (`Input::jump`): `PlayerConfig::new().jump_height(0.45).gravity(7.0)`; `jump_height(0.0)`
  turns it off. No double jumps. A jump clears a barrel (you can land on it), a ledge up to about 0.7 high, or a
  low projectile; pillars and walls stay too tall. There must be head room for wherever you land, so on a
  default-height level a barrel is a hop-over, and with `ceiling_height(2.0)` it becomes a perch.
* **Everyone else.** Units walk up steps of 0.3 or less and treat taller ledges as walls (pathfinding included).
* **Validation.** A floor with no head room under the ceiling, stairs that run into rock or off the map, and rooms
  only reachable over a ledge taller than step + jump are all reported in plain words.
* `Ctx::player_z()`, `Ctx::on_ground()` and `Event::Jumped` are there for game code; `Camera::z` and
  `Game::eye_z()` are the eye height the renderer uses.

## Factions and projectiles

Everything that fights has a `Faction`, and things only hurt the *other side*:

| faction | is | side |
|---|---|---|
| `Origin` | the player, and what the player fires | player's |
| `Ally` | friendly units, and what they fire | player's |
| `Enemy`, `Boss` | hostile units, and what they fire | hostile |

```rust
.enemy(EnemyKind::Skeleton, 13, 5)    // Faction::Enemy: hunts you, hears gunfire
.boss(EnemyKind::Guard, 36, 10)       // 4x health, hits harder, drawn 1.6x bigger, throws fireballs
.ally(EnemyKind::Wraith, 3, 3)        // follows you, shoots bolts at what it sees, never takes your lock-on
.unit(Faction::Ally, kind, tx, ty)    // any faction; Ctx::spawn_unit does the same at runtime
```

A **`Projectile`** is a description: *kind* and *faction* are independent fields, so any pairing works.
`ProjectileKind::Bolt` is quick and small, `Fireball` explodes with splash damage, and `BigBall` is the BFG: big,
slow, devastating on contact, and it sprays **DamageRays** at every hostile it can see.

```rust
Projectile::new(ProjectileKind::BigBall, Faction::Origin)           // the player's BFG
Projectile::new(ProjectileKind::BigBall, Faction::Boss).speed(2.0)  // ...a boss's, to dodge
    .damage(200).splash(3.0, 90).life(9.0)                          // direct hit, splash radius + damage, flight time
    .rays(RayEmitter::new().interval(0.28).range(9.0).damage(14).burst_damage(60))
    .no_rays()                                                      // or take them away
```

* **DamageRays.** A projectile with a `RayEmitter` fires a ray from itself to every hostile within `range` that it
  has a clear line of sight to, every `interval` seconds while it flies and as a bigger volley when it goes off.
  Rays are instant (the damage lands that frame) and are drawn as a line of sparks for a moment. Walls and shut
  doors block them; friends are never hit.
* **Flight.** Projectiles stop at walls, shut doors and step faces taller than their height; they connect with a
  hostile unit within their radius *and* at the right height, so a low shot can pass under a jumping player.
  Splash falls off with distance and skips whatever took the direct hit.
* **Using them.**
  - As an item: `Action::Projectile(Projectile::new(..))`, or the ready-made `Item::bfg()` (spends 10 `cells`):
    `.item(Item::bfg()).var("cells", 30)`, then put `"bfg"` on the hotbar or make it the `default_item`.
  - From a script: `ctx.spawn_projectile(projectile, from, z, dir)`.
  - Units: bosses throw `Fireball`s (range 11), allies shoot `Bolt`s (range 9).
* `Event::AllyKilled`, and `Event::EnemyKilled` for hostiles (however they died).

## Gameplay is data: items, pickups, rules, events

The engine has no idea what a pistol, a medkit or a skeleton's damage is. All of it is declared in `world.rs`:

```rust
World::new("My Game")
    .rules(Rules::new().max_health(100).door_hold(5.0))
    .enemy_stats(EnemyKind::Skeleton, EnemyStats::defaults(EnemyKind::Skeleton).health(60).damage(15))
    .var("ammo", 24).var("medkits", 0)                       // game variables: HUD {templates}, Gauges, item ammo
    .clear_items()                                           // drop the built-in pistol/medkit examples
    .item(Item::new("blaster").label("Blaster").icon(Icon::Pistol)
        .action(Action::Hitscan(Hitscan::new(40).range(12.0)))
        .cooldown(0.3).ammo("ammo", 1.0))                    // spends the `ammo` variable per use
    .item(Item::medkit())                                    // Action::Heal(35), spends `medkits`
    .item(Item::new("bomb").action(Action::Custom(bomb)))    // your own fn(&mut Ctx)
    .pickup(SpriteKind::Ammo, Pickup::new().effect(Effect::add_var_max("ammo", 8.0, 99.0)).message("+8 ammo ({ammo})"))
    .on_event(rewards)                                       // fn(&mut Ctx, &Event)
    .ui(Ui::new().hotbar(Hotbar::new().item("blaster").item("medkit").item("bomb")))
```

* **Hotbar ↔ items.** `Hotbar::item("id")` binds a slot to an item; label, icon and an ammo counter come from the
  item. Number keys select, **Space** uses the selected slot. With no hotbar, Space uses `World::default_item`.
* **Lock-on.** `Hitscan::new(40).track(Track::new())`: the reticle hooks onto the enemy nearest your crosshair that
  you have a clear line of sight to (red brackets + a health bar), and the shot hits it — however small, low or
  fast. `Track::new().cone_deg(22.0).range(14.0).sticky(1.5)`: aim inside the normal cone at another enemy to
  switch; walls and shut doors block both the lock and the shot. `Crosshair::lock_color(..)` sets the colour.
* **Actions.** `Hitscan`, `Projectile`, `Heal`, `Interact` (doors), `ToggleMap`, `None`, or `Custom(fn(&mut Ctx))`.
* **Pickups.** `Pickup::new().effect(..)` with `Heal`, `GiveKey`, `AddVar`, `CollectTreasure`, `FinishLevel`
  (the exit is just a pickup that finishes the level). Redefine any `SpriteKind`'s pickup with `World::pickup`.
* **Events and scripting.** `World::on_event` (everywhere) and `Level::on_event` (one level) get an `Event`
  (`LevelStarted/Finished`, `ItemUsed`, `PickedUp`, `EnemyKilled`, `AllyKilled`, `Jumped`, `PlayerHurt/Died`, `DoorOpened`) and a `Ctx`,
  the only handle game code has on the engine: health, variables, keys, messages and flashes, doors, spawning
  enemies, `hitscan`, `damage_in_radius`, `finish_level`. See `cstlo-fps/src/levels/02_crypt.rs` (an ambush when you
  take the key) and `cstlo-fps/src/world.rs` (ammo drops on kills).
* Validation: unknown or duplicate item ids are reported in plain words before the game starts.

## The HUD maker

The HUD is declared in `world.rs` and drawn *into the picture* with a built-in pixel font, so it looks the
same in every terminal and works in `--snapshot` screenshots. `Ui::standard()` gives a complete HUD to start
from; `Ui::new()` is empty.

```rust
Ui::new()
    .health_bar(HealthBar::new().position(Anchor::BottomLeft))
    .hotbar(Hotbar::new().position(Anchor::BottomCenter)
        .slot(HotbarSlot::new("Pistol").icon(Icon::Pistol).count("{ammo}"))
        .slot(HotbarSlot::new("Medkit").icon(SpriteKind::Medkit)))
    .keys(KeyRing::new().position(Anchor::BottomRight))       // gold/silver keys light up when held
    .stat(Stat::new("{treasure}/{treasure_total}").icon(SpriteKind::Treasure).position(Anchor::TopLeft))
    .gauge(Gauge::new("MANA", "mana").max(50.0))              // a bar for any game variable
    .custom(Custom::new("Where", "{room}\nLevel {level}/{levels}").position(Anchor::TopLeft))
    .minimap(Minimap::new().size(56).radius(8.0))             // player-centred; M toggles
    .toast(Toast::new().position(Anchor::TopCenter))          // "Picked up the gold key"
    .crosshair(Crosshair::new().style(CrosshairStyle::Brackets))
    .theme(Theme::new().accent(Rgb(120, 220, 255)))
    .flash(true)        // red when hurt, tint on pickups, red edges at low health
    .end_screens(true)  // YOU DIED / YOU ESCAPED cards
    .status_line(false) // hide the plain-text bottom row
```

* **Layout.** Widgets sharing an `Anchor` stack instead of overlapping (edge first: health, gauges, stats, keys,
  custom text, minimap, hotbar, toast). There are nine anchors (corners, edge centres, `Center`).
* **Templates.** Text in `Stat`, `Custom` and hotbar counts is filled in live: `{health}` `{max_health}`
  `{treasure}` `{treasure_total}` `{keys}` `{enemies}` `{level}` `{levels}` `{level_name}` `{room}` `{title}`
  `{selected}`, plus your own variables: declare with `World::var("ammo", 12)`, change at runtime with `Game::set_var`.
* **Icons.** Any `SpriteKind`, or `Icon::{Heart, Pistol, Map, Coin, Shield}`.
* **Scale.** The HUD draws at 1x or 2x depending on picture size (`Ui::scale(n)` forces it).
* Code: `ui.rs` (what you declare), `hud.rs` (layout + drawing), `font.rs` (5×7 pixel font).

## Under the hood

| file | job |
|---|---|
| `raycast.rs` | **DDA** grid walker: one ray in, `Hit { tile, side, distance, wall_x }` out, plus `walk` which reports every tile crossed; sliding doors are thin panels mid-tile |
| `render.rs` | per-column renderer: floors, ceilings, step risers and walls front to back, then depth-tested sprites → `Framebuffer` |
| `shape.rs` | room footprints: rectangles, ellipses, polygons, unions, cut-outs |
| `faction.rs`, `projectile.rs` | who hurts whom; projectile kinds, `RayEmitter` and DamageRays |
| `hud.rs`, `ui.rs`, `font.rs` | the HUD maker (see above) |
| `material.rs`, `sprite.rs` | procedural textures and sprite art (no image files) |
| `level.rs`, `world.rs` | the declarative builders |
| `item.rs`, `rules.rs`, `ctx.rs` | item/pickup/rule/event data and the `Ctx` scripting handle |
| `game.rs` | the generic machinery: movement, jumping and stairs, collisions, doors, unit AI, projectiles, level progression; **no terminal code**, so it's testable |
| `cstlo-build/` | the `build.rs` helper that turns every file in `levels/` into a level |
| `terminal.rs` | half-block `▀` truecolor output with per-cell diffing; key handling |
| `cli.rs` | `cstlo::run`, plus `--snapshot out.ppm` for headless screenshots |

**DDA in one paragraph.** From the player's tile, the ray knows how far it must travel to reach the next
vertical grid line (`side.x`) and the next horizontal one (`side.y`). Each step it jumps to whichever is nearer,
enters that neighbour tile, and checks for a wall. It only ever visits the tiles the ray actually crosses, and the
distance it ends with is already the *perpendicular* depth, so there is no fish-eye to correct.

**Heights in the renderer.** Each screen column walks its ray tile by tile (`raycast::walk`), nearest first. For
every tile it draws the ceiling and floor between where the ray enters and leaves it, plus a *riser* if the floor
rises as the ray enters. Two row numbers track what is still uncovered, so each pixel is written once; when they
meet the column is done. A point at depth `d` and height `z` lands on screen row `horizon + (eye − z) × focal / d`,
which is all the maths there is. A per-pixel depth buffer lets sprites hide behind steps as well as walls.

## Headless screenshots

```
cargo run -p cstlo-fps -- --snapshot out.ppm --size 640x400 --pos 14.5,3.5 --angle 0 --minimap
```

## Known limits / next steps

* Rooms are grid-aligned: round and slanted rooms are stair-stepped, not smooth. Floors have per-tile heights
  but the ceiling is one height per level, and there are no ramps (only steps), no looking up and down, and no
  multi-storey levels where you can see one floor from another.
* Projectiles fly level (no vertical aiming) and units don't dodge them. There is no sound.
* Terminals without key-release reporting use a short "held" timeout, so there is one small hitch between
  the first key press and the start of auto-repeat. Windows and kitty-protocol terminals get true held keys.
* Output is heavy at very large sizes; lower it with `World::max_size(cols, rows)` if your terminal lags.
* Levels are registered by hand in `levels/mod.rs` + `world.rs`; a `build.rs` could auto-discover `levels/*.rs`.


## Enemies and combat

Levels can declare built-in enemies with `.enemy(EnemyKind::Skeleton, x, y)`. The current archetypes are `Skeleton`, `Guard`, `Wraith`, and `Spider`. Enemies acquire the player when they have line of sight within their archetype's aggro range, use grid BFS to route around walls, and attack at close range. Their speed, health, attack damage, and cooldown differ by archetype.

The player has 100 health and a hitscan sidearm. Press **Space** to fire; shots travel along the view direction, stop at walls, and damage the nearest enemy in the weapon's narrow aim cone. The status line displays current health. Movement remains **WASD**, turning is **Left/Right** or **Q/E**, and **M** toggles the minimap.

## Player movement and HUD

Sprint is hold-based. Configure it independently from walking speed:

```rust
.player(PlayerConfig::new().move_speed(3.2).sprint_speed(5.4))
```

In the terminal demo, hold **Shift** while pressing a movement key to sprint. The built-in HUD is
configured declaratively on the world:

```rust
.ui(
    Ui::new()
        .health_bar(HealthBar::new().position(Anchor::BottomLeft).show_value(true))
        .crosshair(Crosshair::new())
        .minimap(Minimap::new().position(Anchor::TopRight)),
)
```

The current terminal backend draws the crosshair into the framebuffer, includes the health value
in the status line, and allows the minimap to be toggled with **M**. Anchor values are part of the
UI configuration API; terminal-specific placement is intentionally limited for now.


## Hotbar and game-specific UI

The hotbar is deliberately game-agnostic. A slot can mean a weapon, spell, tool, item,
ability, building piece, or anything else in a game fork. Number keys **1–9** select
slots that exist in the configured hotbar. CSTLO tracks the selected zero-based slot;
your game decides what selecting it does. The current terminal backend shows the slots
in the status row, with the selected slot bracketed.

```rust
.ui(
    Ui::new()
        .hotbar(Hotbar::new()
            .position(Anchor::BottomRight)
            .slot("Pistol")
            .slot("Medkit")
            .slot("Key"))
        .custom(Custom::new("Objective", "Find the exit")
            .position(Anchor::TopLeft)),
)
```

`Custom` is a small, named, game-defined HUD text widget. Add multiple with repeated
`.custom(..)` calls or `.customs(..)`. Its `id` is a stable key and its text, anchor,
visibility, and color are configuration data. This keeps CSTLO's built-in vocabulary
small while letting forks describe game-specific HUD elements without modifying the
engine. The current terminal backend displays enabled custom widgets in the status row;
other backends can use the anchor and color metadata for richer layouts.

The selected slot is available from game state with `Game::selected_hotbar()`. Selection
is intentionally separate from item behavior: a shooter can switch weapons, an RPG can
switch spells, and a builder can switch blocks using the same hotbar primitive.

## Level 3 and weapons you have to find
`cstlo-fps/src/levels/03_observatory.rs` is a split-level keep: stairs up to a marble gallery (1.2 high), a sunken armory, a
plinth you must jump onto for the gold key, a round Rotunda with a boss. Weapons are found, not given:

```rust
.var("has_bfg", 0)
.item(Item::bfg().requires("has_bfg"))                      // unusable until the variable is above zero
.pickup(SpriteKind::BfgPickup, Pickup::new().effect(Effect::add_var("has_bfg", 1.0)).effect(Effect::add_var_max("cells", 20.0, 90.0)))
```
New sprites: `Cells`, `BfgPickup`, `WandPickup` (each needs a `World::pickup`); new `Item::requires(var)`.

### Sticky DamageRays
The BFG's rays now *attach*: every pulse each ray hooks onto the nearest hostile it can see (up to `max_tethers`, default 4),
follows it as it moves, and burns it for `tether_dps` (default 45) until it dies, runs past 1.25x the range, or stays out of
sight for half a second. `RayEmitter::new().stick(false)` brings back the old one-off volleys.

```rust
Projectile::new(ProjectileKind::BigBall, Faction::Origin)
    .rays(RayEmitter::new().range(11.0).tether_dps(70.0).max_tethers(6))
```

### Volleys
`Action::Volley { projectile, count, interval, spread_deg }` fires `count` projectiles in a row, each along wherever the crosshair
points as it leaves, fanned across `spread_deg`, for a single ammo charge. `Item::fire_wand()` is three fireballs, 0.14 s apart.

## Two games, one engine: `cstlo-fps` and `cstlo-tps`
```
cstlo/        the engine (levels, items, rules, factions, projectiles, waves, HUD, both rasterizers)
cstlo-fps/    first-person game: three levels, doors, keys, weapons you find
cstlo-tps/    third-person wave arena: the Colosseum, endless waves with a boss every fifth
cstlo-ring/   third-person melee battler: Ember Ring, a circular stage, six waves and a champion
cstlo-build/  levels/ auto-discovery for build.rs
```
`cargo run -p cstlo-fps` / `cargo run -p cstlo-tps` / `cargo run -p cstlo-ring` (terminal). In the Vexlo window: `cargo run -p cstlo-vexlo --release`, `cargo run -p cstlo-vexlo --bin cstlo-tps-vexlo --release` or
`cargo run -p cstlo-vexlo --bin cstlo-ring-vexlo --release` (run these from the `vexlo` folder; the three games are binaries of one package).

### Rasterizers (pick one per world)
```rust
World::new("Arena").rasterizer(RasterizerKind::Triangles)   // or Raycast (the default)
```
- `Raycast` is the classic column raycaster: fastest, looks straight ahead (pitch is ignored).
- `Triangles` (`raster.rs`) turns the same level into textured quads (floors, ceilings, walls, step risers, door
  panels), clips them against the near plane and fills perspective-correct triangles with a depth buffer. Billboard
  sprites are depth-tested against it. About 5 ms a frame at 480x270.

Both implement `render::Rasterizer`, so the game logic, HUD and lock-on never care which is active. Write your own by
implementing the trait and adding a `RasterizerKind` variant.

### Third-person camera
```rust
.camera(CameraMode::ThirdPerson { distance: 3.4, height: 1.8 })
```
The camera floats behind and above the player (sliding forward when a wall is in the way) and the player's figure
(`SpriteKind::Player`) is drawn. With `Triangles` the camera tilts down at the player; with `Raycast` it stays level.

### Waves
```rust
.waves(Waves::new()
    .wave(Wave::new().enemy(EnemyKind::Skeleton, 4))
    .wave(Wave::new().enemy(EnemyKind::Skeleton, 5).enemy(EnemyKind::Spider, 2))
    .intermission(6.0).endless(true).boss_every(5))
// in the level: .spawner(16, 3).spawner(28, 16)
```
Enemies appear one by one at the level's spawners (round robin). Variables `wave`, `wave_left`, `wave_timer`;
events `WaveStarted`, `WaveCleared`, `AllWavesCleared` for your `on_event` hook. After the list, `endless(true)` repeats the
last wave, 25% bigger each time.

### Melee, dodging and timers (used by `cstlo-ring`)
```rust
.player(PlayerConfig::new().dodge(Dodge::new().distance(2.8).duration(0.3).invulnerable(0.42).cooldown(0.85)))
Item::new("sword").action(Action::Custom(|ctx| { if ctx.swing(1.9, 62.0, 50, 0.55) > 0 { ctx.add_var("focus", 7.0, Some(100.0)); } }))
```
- `PlayerConfig::dodge(Dodge)` turns the **jump key** into a roll: you slide `distance` tiles the way you are moving (backwards if
  standing still) in `duration` seconds and nothing can hurt you for `invulnerable` seconds. It raises `Event::Dodged`, and jumping
  is off while it is set. `Ctx::guard(secs)` gives the same invulnerability to a script (a shockwave that protects you).
- `Ctx::swing(range, half_angle_deg, damage, knockback)` is a melee arc in front of the player: every hostile within `range` tiles
  (to the edge of its body), inside the arc and in line of sight, takes `damage` and is shoved `knockback` tiles (never into a wall).
  It draws a `SpriteKind::Slash` crescent and returns how many it hit. `Ctx::damage_in_arc` is the same without the crescent;
  use `half_angle_deg = 180.0` for a full circle.
- `Ctx::burst(kind, pos, z, scale, secs)` shows a short-lived effect sprite (`Blast`, `Slash`) that grows and fades.
- `Event::Tick { dt }` arrives once per simulation step while playing: regenerate a resource, run a combo window.
- `Ui::defeat_text(title, subtitle)` / `Ui::victory_text(..)` replace the "YOU DIED" / "YOU ESCAPED" cards; subtitles take `{templates}`.
- `Game::hurt`, `Game::heal`, `Game::hostile_positions` and `Game::hostile_health_total` are public for tools and tests.

- `Ctx::spawn_sprite(kind, pos)` puts a new sprite into the running level (pickups defined with `World::pickup` work as usual);
  `Ctx::remove_sprites(kind)` takes every standing sprite of that kind out again. `SpriteKind::AltarRed/Green/Blue` are a glowing
  orb on a pedestal: three colours, so a game can offer three things at once.
- `Game::sprite_positions(kind)` and `Game::door_openness(x, y)` read the level back (for tools and tests).
- A door that a script opens (`Ctx::open_door`) shuts again after `Rules::door_hold` seconds; set it very large and the door stays open.

### Ember Ring (`cstlo-ring`)
A circular stage (radius 13.5) with a two-step dais, eight pillars, a ring of torches and eight gates the enemies walk out of, and
**four sealed rooms** around it. Twelve waves: a mini-champion at 6 and the champion at 12; clearing the twelfth ends the fight.

| clear wave | what happens |
|---|---|
| 2 | the gold gate in the north wall opens onto **The Armory**: two potions, two focus crystals |
| 4 | **The Shrine** (east): three potions |
| 6 | **The Vault** (south): four treasures (score, never ends the fight) |
| 8 | **The Sanctum** (west): focus crystals and potions |
| 3, 6, 9 | three **boon altars** rise on the dais; walk into one (left = R, middle = G, right = B) to take its boon. An unclaimed offer waits |

Boons stack and last until you fall: **Fury** (+25% Sword and Nova damage), **Reach** (the Sword swings farther and wider),
**Siphon** (heal 3 HP per kill), **Font** (focus returns faster), **Vigor** (regenerate 1 HP/s, +30 HP now), **Ward** (Sword hits
shield you briefly). Offers: wave 3 is Fury / Vigor / Font, wave 6 is Reach / Siphon / Ward, wave 9 is Fury / Font / Vigor.

The gates are gold-locked doors that the level's script opens with `Ctx::open_door` (so you can't open one early); the one gold key in
the level lies in the last room, where it opens nothing new. Waves, camera and rasterizer are the engine's (`Waves`,
`CameraMode::ThirdPerson`, `RasterizerKind::Triangles`); the game adds a free **Sword** (wide arc, knockback, +7 focus per enemy hit), a
**Bolt** (12 focus), a **Nova** (40 focus: a shockwave that hurts, shoves and briefly guards you), **Potions** (a wave clear gives one, max 5)
and the **J** dodge roll. Focus trickles back 3 a second and every kill adds 5.

`W/S A/D` move/strafe | `←/→` `Q/E` or mouse turn | `J` roll | `Shift` sprint | `1-4` pick a move | `Space` use it | `M` minimap | `Esc` quit.

### Aiming: `ViewController`
```rust
World::new("Arena").view_controller(ViewController::both().sensitivity(0.12))   // keyboard() is the default
```
- `keyboard()`: turn keys (Q/E, arrows) turn, PageUp/PageDown tilt. `mouse()`: only pointer movement (or a touch drag) aims
  and the turn keys do nothing. `both()`: either, added together. Also `.sensitivity(deg_per_px)`, `.invert_y(true)`, `.pitch_limit(deg)`.
- Backends feed `Input::look` (pixels moved) and `pitch_up` / `pitch_down`; the game keeps `Game::pitch()`.
- Pitch tilts the first-person view (the raycaster fakes it with a horizon shift, the triangle rasterizer tilts for real) and orbits the
  third-person camera around the player's chest (look down: camera rises; look up: it drops), always inside the room.
- Shots still travel along the player's heading; vertical aim is not simulated.
- Vexlo window: click the view to capture the mouse, move to aim, click to fire, Esc releases (a second Esc quits). On touch,
  drag anywhere outside the buttons to look. The terminal backend has no mouse, so there `mouse()` means no turning: use `keyboard()`/`both()`.

### Teammates (used by `cstlo-ring`)
```rust
World::new("..")
    .ally(EnemyKind::Guard, AllyStyle::Fighter, EnemyStats::defaults(EnemyKind::Guard).health(240).damage(24))   // knight
    .ally(EnemyKind::Skeleton, AllyStyle::Archer, EnemyStats::defaults(EnemyKind::Skeleton).health(110))          // archer
// in the level: .ally(EnemyKind::Guard, 21, 24).ally(EnemyKind::Skeleton, 24, 24)
```
- `World::ally(kind, style, stats)` gives units of that kind their own stats and fighting style when they are on your side (enemy
  stats are untouched). `Fighter` closes in and trades blows (drawn as a `Knight`); `Archer` stands at range and shoots bolts,
  backing off when pressed (drawn as an `Archer`). Allies follow you, and enemies fight them as well as you.
- Ember Ring has **Sir Aldric** (knight) and **Mira** (archer). If one falls, `Event::AllyKilled` marks them down and clearing the
  wave calls them back to the dais (`ctx.spawn_unit`).

## Flight: `cstlo-air` (DOGFIGHT)

A third kind of game on the same engine: `cstlo::air` is a self-contained flight mode (procedural terrain and sea, a roll-capable chase/cockpit camera, an arcade flight model, gun, lock-on homing missiles, AI bandits and aces in waves, a fighter HUD). A game crate only declares the data:

```rust
AirWorld::new("DOGFIGHT").seed(7).hp(100.0).missiles(4)
    .wave(2, 0).wave(3, 1).endless(true).fov(78.0).mouse(0.004, false)
```

Window only (`cargo run -p cstlo-vexlo --bin cstlo-air-vexlo` in the vexlo workspace). Headless screenshot: `cargo run -p cstlo-air -- --shot out.ppm 8`.

- Mouse: click to capture, move to fly (virtual stick that auto-centres), click fires, Esc releases. Keys: W/S pitch, A/D roll, Q/E rudder, R/F throttle, Space gun, Enter/M missile, V view.
- Touch: left pad is the stick; FIRE / MSL / THR+ / THR- / VIEW / AUTO (auto-fires when a bandit is in the sights).
- Keep a bandit near the nose for a second to lock, then fire a missile. Kills of aces give missiles; clearing a wave heals and reloads.
- Perf: scanline span fill, cached terrain heights, table-driven sky/sea (~4.7 ms at 480x270, was 11.6; `cstlo-air -- --bench`); the window app drops internal resolution to 75%/50% when frames run long.
- **Wingmen:** `.wingmen(2)` gives you AI teammates (FALCON, VIPER, GHOST). They fly formation just ahead of your wings, break off to hunt the nearest bandit and shoot when lined up, and leave room to avoid ramming you. Bandits split their attention between you and them (biased towards you). A downed wingman returns when the wave is cleared, and everyone is repaired. They appear as cyan diamonds with hull bars, on the radar, and as `WING n/m` in the HUD.
- **Waves:** waves 2 and 4 grant +2 ground-only missiles (`GND n` on the HUD; they fire only at a locked base object/vehicle and are spent first); wave 5 brings a second AI squad (RAVEN, COBRA, HAWK); wave 6 is a 10-bandit swarm. Builders: `.ground_missiles(2,&[2,4])`, `.squad_from(5)`.
- **Wave 7:** a third AI squad (TALON, ONYX, BOLT), 23 bandits, 3 bases, a second CAS plane (BOAR) with HOG, and +50% max HP for you and every ally. Builders: `.bases_on(7,3)`, `.cas_wing_from(7)`, `.hp_boost(7,1.5)`; `.squad_from(n)` can be repeated (up to three squads).
- **Ground gun accuracy:** AA guns and tanks aim with Gaussian error (per shot, plus a per-burst drift and lead error); `.ground_spread(k)` scales it (1.0 default, 0.0 = perfect aim).
- **Guest ace:** with `.guest_ace(true)`, REAPER (black/gold, 160 hp, fast guns) flies with you every wave (and returns at the next wave start if lost). Enemy aces prefer duelling him to chasing you. His orders:
  - *An enemy ace is up:* he hunts the ace and nothing else.
  - *No enemy ace:* he isolates enemy planes: he picks the bandit with the fewest friends nearby (cost = distance to him minus 1.2x the bandit's gap to its nearest wingmate, capped at 600) and kills it.
  - *No enemy planes left, a base standing:* a base behaviour tree re-rolls every 8 s (`BASE_TREE_PERIOD`) between `BaseOrder::DrawFire` (circle the base low and pull its guns off you) and `BaseOrder::Attack` (strafe objectives, then guns, then vehicles). The chance of Attack is `base_attack_chance(rolls)`: 40% on the first roll, +15% each roll, capped at 90%. Any enemy plane showing up resets the tree.
  - `.reaper_raid(7)`: at that wave's start REAPER flies into the enemy rear (beyond the enemy formation), two enemy aces are spawned there to hunt only him (`Bandit::hunts_reaper`; they ignore you and everyone else while he lives), and one ordinary ace comes at you.
- **Wave 8, the stress test** (`.wave_at(8, 0, 8)`, `.enemy_squads(8, 6, 4)`, `.sky_ship(8)`, `.squad_from(8)` x3, `.cas_third_from(8)`, `.allied_ground(8, 6, 4)`): against you, 8 aces, six enemy squads of four (members hold on their leader, the lowest id alive) and the **Sky Ship**, a 220 m, 6000 hp flying-wing boss that wheels slowly at 330-520 m, fires from eight turrets (700 m range) and hurts anything that flies through its hull. Your guns, missiles (blast counted from the hull skin) and allied AA hurt it; the wave ends only when it is down (5000 x wave score, missiles refilled). With you: three more squads of three (five in all), a third CAS plane (RAM), and 6 tanks + 4 AA guns on top of any survivors from wave 7. Wingmen steer clear of the hull. After wave 8 the usual endless escalation continues without the boss.
- **Wave 9** (`.rest_before(9, 15.0)`, `.bases_on(9, 5)`, `.base_cluster(9)`, `.wave_at(9, 60, 0)`): after wave 8 is cleared you get a 15 s rest (instead of 5; a "NEXT WAVE IN n" countdown shows), then five enemy bases built tightly packed (each 115-330 m from the first and never overlapping; any that do not fit on flat land nearby are placed elsewhere) and 60 ordinary enemy planes. Destroy every base objective and every plane to finish.

- **Wave 10, the escort mission** (`.escort(10, 11, 5, 6)`, `.reinforce(15.0, 4, 0.25, 2, 0.30)`, `.escort_assault(15)`, `.far_base(10)`, `.bases_on(10, 3)`, `.base_cluster(10)`, `.wave_at(10, 0, 0)`): eleven heavy bombers (hp 180, six bombs each) fly in a V toward a fortified base 2.6-3.3 km away (three packed bases plus a ring of eight extra AA guns). You do not have to command them: six extra friendly three-plane squads (`AEGIS/WARDEN/BASTION` ... `MAVERICK/RANGER/VANGUARD`, 18 guard fighters) circle the cohort and only engage enemies within ~750-900 m of it. The V closes up for the bomb run and each bomber unloads its six bombs over the base, then peels away. **Win** once 5 bombers have dropped (and none is still en route); the score is low at the minimum (1500) and grows by 1500 per extra bomber, +3000 if all 11 deliver. **Lost run** the moment fewer than 5 bombers could still deliver (alive and not yet dropped, plus those already dropped, is 4 or less). The wave never ends by killing everything. The enemy sends 4 three-plane squads every 15 s (the first at wave start), with a 25% chance of 2 more squads, and a separate 30% roll for an ace each time; enemies prefer bombers over your guards, and at most 120 are flying at once (`ESCORT_ENEMY_CAP`). The HUD shows `BOMBERS alive/total  DROPPED n/5  EN ROUTE n` and a MISSION COMPLETE / MISSION FAILED banner (fire to restart; the game state is `Phase::Victory` / `Phase::Defeat`). At wave start 15 extra bandit squads (45 planes) also close in from every direction around the cohort (`.escort_assault`), and cosmetic explosions go off all around it (visual only, they hurt nobody). With nobody flying for them the cohort usually fails (a hands-off simulation won 2 of 6 seeds), so your help matters. Tune with the `.escort`, `.reinforce`, `.escort_assault` and `.far_base` builders.

### Memory

The flight game's supersampling (`--aa x4|x16|x64|x256`) used to draw the whole frame at k x k the size, so memory grew with k squared: at 960x540 it took about 18 MB at x4, 60 MB at x16, 226 MB at x64 and 890 MB at x256 (measured with `cargo run -p cstlo-air --release --example aa_memory -- K`). It now draws the frame once at one sample per pixel, finds the rows that have visible edges, and redoes only those in horizontal bands of about 1M samples each, so memory stays at about 13 MB at every level (870 MB less at x256), and flat sky or sea rows are skipped. Bands that are redone match a full k x k frame to within a sprinkle of one-sample rounding differences (tests in `air/render.rs`). `AirGame::aa_adaptive = false` (or `--uniform-aa` on `cstlo-air-vexlo`) redoes every band, to compare. The bands are drawn on several threads (`AirGame::aa_threads`, 0 = one per core up to 8; each thread holds its own ~7 MB band, and the picture is identical at any thread count), which roughly halves the time on 2 cores (x16: 262 -> 142 ms, x64: 863 -> 490 ms at 960x540). The flight game is drawn by the CPU; the GPU only shows the finished picture. Time per frame is dominated by the samples drawn, so x256 is still slow.

### GPU rendering

`cstlo-air-vexlo` draws the 3D scene on the graphics card by default (`--gpu`); `--cpu` (or `CSTLO_RENDER=cpu`) keeps the original CPU rasterizer, which is what the tests, the AI and low-spec machines use. Both draw the same picture (a test renders one frame both ways and compares them: mean difference 0.25 of 255 at 1x, under 0.7 with anti-aliasing).

- **How:** the scene code is unchanged: a recording `Canvas` turns every triangle and disc the game draws into a vertex list (`AirGame::scene_geometry`), the sky and sea are shaded per pixel by a fragment shader, and the GPU does the projection and the depth test (`vexlo::scene3d`). The HUD is still drawn on the CPU (twice, over black and over white, to recover its transparency: `AirGame::hud_rgba`) and laid over the picture.
- **Resolution:** the world is drawn at the window's own resolution (up to 2560 wide) instead of the CPU's chunky 480-wide picture; the governor is not needed.
- **Anti-aliasing and video memory:** `--aa` becomes hardware 4x MSAA plus supersampling held in video memory: x4 = 4 samples per pixel, x16 = 16, x64 = 64, x256 = 100-256. Without `--aa` you still get 4x MSAA. The render targets are checked against the largest texture your GPU supports and a video-memory budget (`--vram MB`, default 512): when x256 would not fit (it needs over 1 GB at 960x540), the supersampling is lowered to fit rather than failing.
- **Tests:** they run the real GPU path on whatever adapter is present (on a machine with none, they are skipped); here that was a software Vulkan (llvmpipe), which checks correctness but not speed.

### Sound

The air game has sound. The game itself only queues events (`AirGame::take_sounds()` returns `cstlo::air::Sfx` values: gun, missile, bomb, boom, bigboom, hit, railgun, lost, bomberlost, bombsaway, inbound, ace, wavestart, waveclear, win, lose, down); the Vexlo window app plays them through rodio. Every effect is synthesized in code (`cstlo::air::synth`), so there are no audio files to ship.

To use your own sounds, put files named after the effects in a folder: `gun.wav`, `boom.flac`, `win.mp3` ... (`.wav`, `.flac` and `.mp3` are supported; if there is more than one, wav wins, then flac, then mp3). Any effect without a file keeps its built-in sound, and a file that cannot be decoded falls back to the built-in one with a message.

    cargo run -p cstlo-vexlo --bin cstlo-air-vexlo --release -- --sounds my-sounds

- `--sounds DIR` (or `CSTLO_SOUNDS=DIR`; `./sounds` is used when it exists) picks the folder.
- `--mute` / `--no-sound` (or `CSTLO_SOUND=0`) starts silent; `N` or the MUTE touch button toggles sound in the game.
- Repeats are rate-limited per effect so a busy sky is not a wall of noise.
- Linux needs the ALSA development files to build with sound (`libasound2-dev`); build with `--no-default-features` to leave sound out entirely.
- **Support: Railgun** (`.railgun(8, 120.0, 1500.0)`): on wave 8 press **C** (or the RAIL button) to call it in. After a 2 s charge one shot of 1500 damage hits the Sky Ship (and only the Sky Ship; there is a beam effect), then the call is on a 2-minute cooldown (shown at the top of the screen: READY / CHARGING / seconds left). With no Sky Ship up the call is refused and costs nothing.
- **Allied ground forces:** `.allied_ground(7, 4, 6)` puts 4 tanks and 6 AA guns on your side of the map when wave 7 starts (behind you, away from the enemy base; cyan beacon in the world, cyan squares on the radar). They shoot enemy planes only; your guns, missiles, bombs and CAS ignore them; they are not objectives; enemy bullets can destroy them; survivors stay for later waves.
- **Bombs:** released rocket-assisted (+55 m/s forward, so they carry further and the bomb sight accounts for it) with a bigger blast stretched along the line of flight: 95 m ahead of the impact, 58 m to the sides, about 35 m behind; 260 damage at the centre; planes caught in it take up to 220.
- **Everyone goes for the base:** once no enemy plane is left, regular fighter wingmen and squads strafe the base (objectives first, then guns, then vehicles) instead of just circling it; they still fight planes first. Your allied tanks shell enemy ground forces and base objects when no plane is in range (AA guns stay anti-air only).
- **Mouse steering** is gentler: sensitivity 0.0018 (was 0.004), a response curve so small movements are fine corrections and only a big sweep gives full stick, and a slower return to centre. `--mouse-sens 0.5` halves it again (2 doubles it).
- **Radio static:** every radio call (REAPER/HOG/BOAR/RAM checking in, squads joining, enemy squads or the Sky Ship inbound, bombers' "bombs away", allied ground forces, a wingman going down, mission result) opens with a burst of crackling static between two squelch clicks, Ace Combat style (the `radio` effect; drop `radio.wav` in your sounds folder to replace it). Kill callouts, wave banners and railgun messages stay silent.
- **AA guns** can't fire at a plane less than 5 m above the ground (`AA_MIN_AGL`); tanks still can. Skim the deck to get under them.
- **`cstlo-air-vexlo --fps 60|144`:** simulation rate and the frame budget the resolution governor aims for (30-360 accepted; default 60).
- **AA:** `cstlo-air-vexlo --aa off|x4|x16|x64|x256` supersamples the 3D scene (HUD stays crisp); the resolution governor still applies.
- **Ground war:** `.ground_from(2).bombs(4)` adds an enemy base to every wave from wave 2 (two later). A base has two objectives (a radar station and a fuel depot), three AA guns that shoot at you and your wingmen in range, houses, hangars and towers, and patrolling tanks that fire at low planes. A wave only ends when the bandits are down *and* the objectives are destroyed. Guns and missiles hurt ground targets (missiles lock vehicles and objectives, not houses); `B` / the BOMB button drops a bomb, and the amber X on the HUD shows where it would land. Flying into a building is fatal; wrecks smoke and are harmless. Wave clears reload 3 bombs.
- **Wingmen and the ground:** your fighter wingmen never attack ground targets, but they draw fire: AA guns and tanks prefer them over you when both are in range, and with no bandits left they circle the base to keep the guns busy while you attack. `.cas_from(6)` adds **HOG**, a friendly close-air-support wingman from wave 6 on: it picks objectives first, then guns, then vehicles, then buildings, dives on them with gun and bombs (it releases when its ballistic impact is on the target), pulls off, and comes back. It carries 6 bombs, is rearmed and repaired every cleared wave, and returns with the next wave if it is lost. Shown with its bomb count (`HOG B6`).
- `AirGame::step(dt, &AirInput)` + `render(&mut Framebuffer)` make it easy to test headless.

## Terrain meshing (`--mesh`)

The land is a grid of 30 m cells. `--mesh triangles|quads|greedy` (or `CSTLO_MESH`) picks how it becomes geometry,
on both the GPU and the CPU renderer:

- `triangles` (default): two lit triangles per cell, the original look.
- `quads` ("single rectangle"): one flat-coloured quad per cell. Same triangle count as above (a GPU still
  draws a quad as two triangles), but one colour per cell and no diagonal facets.
- `greedy` ("greedy fill"): neighbouring cells that lie on one surface (within a tolerance that grows with
  distance) and share a colour merge into one rectangle of up to 8x8 cells. In the test scene this took the
  terrain from 4861 to 1643 triangles in total (planes and effects included), with a small change in the picture.

## LANTERN QUAY (`cstlo-rpg`): a painted-town RPG demo

A small, original RPG in the spirit of late-90s painted-backdrop console games. It is its own game on the cstlo
software renderer, with its own world, characters and story (nothing is copied from any existing game).

    cargo run -p cstlo-vexlo --bin cstlo-rpg-vexlo --release        # in the vexlo workspace
    cargo run -p cstlo-rpg --example shots --release -- OUTDIR       # writes pictures of the game (headless)

- **Town** (Lantern Quay): cobbled plaza, fountain, ticket booth, item shop, inn, harbour and pier, lamps, boats
  and a handful of villagers. Buildings, props and people are drawn back-to-front with cast shadows and warm light.
- **Quest**: speak with Elder Marrow, buy a Harbour Road pass (50 gil) at the ticket booth, pass the gate, fight
  your way down the road, and face the Tidewyrm in the cove. The demo ends when it is beaten.
- **Active-time battles**: every fighter has a gauge that fills with speed; a full gauge is a turn (gauges wait
  while you choose). Commands: Attack, a hero skill (Cleave hits all, Focus restores MP, Flurry hits three times),
  Magic (Fire, Frost, Bolt, Cure; monsters are weak or resistant to some), Item, Defend, Run (not from the boss).
  Experience, levels (to 10) and new spells; the Tidewyrm has a four-turn pattern ending in a party-wide wave.
- **Field menu** (Tab / C): use items, check status. Losing a fight wakes you at the inn with half your gil.
- Keys: arrows / WASD walk; Z, Enter, Space confirm; X, Backspace, Esc cancel (Esc in the field opens the menu).
  Touch: on-screen pad, A, B and MENU. `--fps N` sets the simulation rate (30 to 360).
- The world is drawn on the CPU at 480x272 and stretched by the window; the text windows are drawn at window
  resolution. The game logic (`cstlo-rpg`) has no window code, so any front end can drive it.

## Prism: the true-3D fork

`cstlo-prism` is a separate, formal 3D engine in the same workspace. The main cstlo core is a raycaster with billboard sprites (fake 3D in 2D); Prism is real triangles.

- Right-handed, Y up, camera looks down -Z. Meshes (cube, cuboid, plane, sphere, cylinder, ramp, OBJ loader), textures (PNG, cstlo sprite art, procedural), a scene graph with parents.
- Software rasterizer: near/far clipping, perspective-correct UVs, depth buffer, back-face culling, bands rendered on all CPU threads, optional 2x supersampling.
- Lighting per pixel: ambient, directional and point lights, highlights, emissive, fog, sky gradient with a sun.
- Physics: ray casts and picking, and a `Walker` body that falls, jumps, slides along walls and climbs slopes.

Try it: `cargo run -p cstlo-vexlo --bin cstlo-prism-vexlo --release` (W/S/A/D, arrows or Q/E to look, Space jumps, Shift runs, click to look with the mouse (Esc lets go), `--ssaa` for smoother edges). Pictures without a window: `cargo run --release -p cstlo-prism --example shots -- out_dir`. The name is a placeholder: rename the crate and `cstlo_prism` paths to taste.

### Real 3D models

Prism loads **glTF 2.0** (`.glb` and `.gltf`, what Blender, Sketchfab and most tools export) and **Wavefront OBJ** with its `.mtl`:

    cargo run -p cstlo-vexlo --bin cstlo-prism-vexlo --release -- --model cstlo/cstlo-prism/assets/snowman.glb --height 2
    cargo run --release -p cstlo-prism --example view_model -- model.glb out.ppm 30     # a picture, no window

In code: `let m = Model::load(path)?; scene.add_model(&m, pos, Some(2.0));` (scaled to 2 tall, feet on `pos`).

- Read: meshes and the node tree (transforms baked in), normals (flat when missing), UVs, vertex colours, base colour, PNG and JPEG base-colour textures (embedded or beside the file), emissive, double-sided, alpha cut-out, roughness as a highlight, unlit. OBJ: `usemtl` parts, `Kd`, `Ke`, `Ks`, `Ns`, `map_Kd`.
- Not yet: morph targets, Draco/meshopt-compressed files (refused with a message, re-export without compression), progressive JPEG textures (plain colour instead, re-save as baseline), PBR (metal/roughness) maps. Anything skipped is listed in `Model::warnings`.
- External files must sit inside the model's folder; `..` and absolute paths are refused.

### Uneven terrain

`Terrain` is a heightmap that becomes a mesh: `Terrain::hills(cols, rows, cell, seed, amplitude, wavelength, clearing)` makes rolling hills with a level spot to start on, or build one by hand with `Terrain::flat` and `set`. `terrain.mesh()` has smooth normals and vertex colours (sand, grass, steep rock, snow), and `terrain.height_at(x, z)` / `normal_at` give exactly the surface you walk on, so trees and houses can be placed on it.

Collision uses a spatial grid (`scene.collision_grid()`), so a walker on a 130,000-triangle map costs the same as on a tiny one (about 2 microseconds a step on the dev machine; the old check-everything way was 1.3 ms for 32,000). The `Walker` follows slopes up and down, holds still on gentle ones, slides down ones steeper than `max_slope` (50 degrees by default), and is stopped by cliffs, and steps up stairs and ledges lower than `step_height` (0.5 m by default; 0 turns it off) without losing speed. Build the grid once; rebuild it when solid things move or are added.

    cargo run -p cstlo-vexlo --bin cstlo-prism-vexlo --release -- --hills     # hills, trees and rocks
    cargo run --release -p cstlo-prism --example bench_walk                      # physics timing

### Entities and procedural worlds

**ECS beside the scene.** `ecs::World` holds entities and components (sparse sets, generational handles so a stale handle never reaches a reused slot); a `Schedule` runs systems in order and applies queued despawns after each one. The `Scene` is untouched: an entity points at a scene node with the `SceneNode` component, and `sync_scene(&mut world, &mut scene)` copies `Position` and `Yaw` into the node once per frame.

    let mut world = World::new();
    let wisp = world.build().with(Position(v3(0.0, 2.0, 0.0))).with(Velocity(v3(0.0, 0.3, 0.0)))
                    .with(Lifetime(20.0)).with(SceneNode(node)).id();
    let mut systems = Schedule::new();
    systems.add("move", movement_system).add("expire", lifetime_system);
    // each frame:
    systems.run(&mut world, dt);
    sync_scene(&mut world, &mut scene);

`world.each2::<Position, Velocity>(|e, p, v| ...)` loops over entities that have both, `world.iter::<T>()` reads, `despawn_later` is safe inside a loop, and resources (`insert_resource`, `resource`) hold one-off values. Write your own systems as `FnMut(&mut World, f32)`.

*Events and ordering.* `world.send(ev)` queues a message of any type; a later system reads it with `world.events::<E>()` or takes it with `world.drain_events::<E>()`, so systems talk without knowing each other. Systems normally run in the order added; `schedule.after("hear", "shout")` / `.before(..)` / `.order(first, second)` add constraints (unconstrained systems keep their order), `.run_if("name", |w| ...)` skips one while a condition is false, and `order_of_run()` shows the final order or says why there is none (a circle, a missing name; `run` panics with the same message).

**The endless overworld.** `procgen::Overworld` is a world of bounded square *instances*. Each one's terrain comes from the world seed plus its grid position, and fades to one shared border height near its edges so neighbours meet gently. Past the limit in X or Z, `step_edges` puts the body at the opposite coordinate of the neighbouring instance, making it the first time. Instances are numbered in discovery order ("Overworld 0, 1, 2, ..."), and going back through the same edge returns to the instance you came from, because instances are found by grid position.

    let mut ow = Overworld::new(OverworldConfig::new(2024));
    let mut scene = ow.scene(0);
    let mut col = scene.collision_grid();
    // each frame, after walker.step:
    if let Some(c) = ow.step_edges(walker.pos) {
        walker.pos = c.pos;                 // opposite side, height follows the new ground
        scene = ow.scene(c.to);             // c.discovered says whether it is new
        col = scene.collision_grid();
    }

Each instance has trees and rocks (scattered with a coarse occupancy `Grid<bool>` so none overlap), and often a village: a `Grid<Tile>` layout of roads, a well and houses on levelled ground. Tree canopies are deliberately not solid (a solid canopy is a ceiling that pins a walker's head down); trunks and rocks are. Because an instance depends only on seed and grid position, the same place is the same whatever order you found it in; keep your ECS entities tied to an instance with `InInstance` and remake them when the scene is rebuilt.

**Grids, mazes, dungeons, voxels.** `Grid<T>` is a flat `w` by `h` array. `maze(cw, ch, seed)` is a perfect maze, `dungeon(w, h, seed, attempts)` joins non-overlapping rooms with corridors, and `tiles_scene` / `tiles_mesh` turn either into walls and floors. `voxel_columns` (a `Grid<u8>` of heights) and `voxel_mesh` make blocky terrain with only the visible faces. `Voxels` (the older height-field) wraps the columns with `break_at` / `place_at` (take a ray hit, change the column it points at) and `scene()`, so blocks can be dug and built; it is a height-field, so there are no caves or overhangs; for those use `voxel::VoxelWorld` below.

**A real 3D block world.** `voxel::VoxelWorld::generate((4, 2, 4), 1.0, seed)` makes a 64 x 32 x 64 block world (chunks of 16) with layered terrain, sand on low ground, snow on peaks, trees, and caves from a 3D noise field. Blocks are `Block::{Grass, Dirt, Stone, Sand, Snow, Wood, Leaves, Brick}`. `scene()` gives one solid node per chunk; `get`/`set` change blocks and mark chunks dirty; `take_dirty()` then `mesh_chunk(id)` re-meshes only those (a block on a chunk edge also dirties the neighbour). `raycast(origin, dir, max)` walks the blocks exactly (a DDA) and returns the block and the face; `break_block` and `place_block` act on that hit. Chunks are 8 x 8 x 8 blocks, and every face is shaded at its corners by baked ambient occlusion (creases and the feet of walls are darker, no lights or rays needed). Only faces that touch air are made. This fixed-size box is the simple version; the endless one is below. Neither has water, and lighting is a fixed per-face shade plus the baked corner shading.


### Endless block worlds (chunk streaming)

`voxel_stream` makes the block world endless sideways (and `height_chunks` chunks tall). `Gen` is the world as a pure function of the seed, so a chunk comes out the same whatever else is loaded, and a tree that straddles a chunk border is whole on both sides. `ChunkedWorld` holds the loaded chunks, and remembers the ones you changed when it lets them go (dig, walk away, come back: the hole is still there). `Streamer::new(seed, 4, 1.0, radius)` gives you the streamer and a scene with fog that hides where the world ends; call `streamer.update(&mut scene, &mut grid, player_pos, gen_budget, mesh_budget)` every frame. It loads the nearest missing chunk columns first (a few per call, so no frame generates a whole view), meshes a chunk only once all its neighbours exist (so there are no false walls at the edge of what is loaded), gives each meshed chunk a node, updates the collision index in place, and unloads columns beyond `radius + slack`, reusing their nodes. `ready_at(pos)` says whether the ground under a position is meshed yet, so a body can wait instead of falling through ground that has not arrived. `cargo run --release -p cstlo-prism --example stream_demo -- out_dir` walks 300 m and prints the cost: about 13 ms to build the first view of about 450 chunks, then about 0.1 ms a frame on average and about 2 ms at worst while walking at running speed. In the viewer, `--world voxel` is this world (6 chunk columns, about 48 m, of view). Limits: the unit is a chunk column's worth of generation, so a very fast mover (a teleport, a vehicle) waits for ground; the generator runs on the main thread (fine at this speed, but a bigger view or a heavier generator would want a worker thread); there is no water and no light from torches.

**Background threads.** `Streamer::new` starts `default_threads()` workers (cores minus one, 1 to 4; `set_threads(0)` turns them off, `--gen-threads N` in the viewer). They do three things off the main thread: generate a chunk, read a saved chunk from disk, and build a chunk's mesh from a *copy* of the chunk and its 26 neighbours. The main thread only asks (nearest first, with a short queue so what is nearest is made first) and installs what comes back, so a frame never waits on them. A mesh carries the chunk's revision; if the chunk changed while it was being built (or was meshed on the spot after an edit) the old mesh is dropped and the chunk stays queued. Dig/build edits still re-mesh on the calling thread so they appear this frame. A worker that panics or dies is reported in `problems()` and the work falls back to the calling thread. The result is the same world either way (tested). **Honest measurement:** on a 2-core sandbox the gain is small (about 0.15 ms of update per frame on average either way, worst frame 2-5 ms); per chunk generation is 18 us, meshing 54 us, and the collision-index refresh (30 us) must still run on the main thread because it edits the scene. The threads matter more on more cores, bigger radii and slower disks; this was not measured on such a machine.

**Saving.** `ChunkedWorld::attach_store(dir)` keeps your changes on disk: a folder with `world.txt` (which world it is), one small file per *changed* chunk (`c_X_Y_Z.chk`, run-length coded, about a few hundred bytes), and `player.txt`. A changed chunk is written when it is let go and by `save_all()`; a chunk loaded from disk and not changed again is never rewritten. Files are written to a temporary name and renamed, so a crash leaves the old file or the new one. A folder remembers its seed, height and block size, and refuses a different world rather than mixing chunks. A damaged chunk file does not stop the game: it is reported in `problems()` and that chunk is regenerated. In the viewer: `--world voxel --save DIR` saves every 20 s, on Esc, and when the program ends, and restores your position, view and held block (leave out `--seed` to open an existing folder; a different seed is an error). A failed save shows as `SAVE PROBLEM` in the corner. Only changed chunks are saved, so a folder stays small no matter how far you walk. Limits: saving happens on the main thread (a few files at a time, fast, but it is a disk write); if the program is killed outright, up to 20 s of changes are lost; there is no undo and no way to reset one chunk short of deleting its file.

### Hex tactics (`hex`, `tactics`)

A world of flat-topped hex *columns* of different heights, endless in every direction (`HexWorld`, a pure function of the seed; single tiles can be overridden for scripted maps). Tiles are grass, sand, forest, rock or water; movement costs differ (forest and rock 2, water cannot be entered), climbing costs one extra per level and a cliff of more than one level cannot be climbed (a drop of up to three is fine). `reachable` / `Reach::path_to` do the pathing, `line_of_sight` is height-aware (a ridge hides you; trees add two levels), `region_mesh` builds the columns around a hex with a darker rim so the grid reads, and `highlight_mesh` draws overlays.

`tactics::Game` puts battles *in* the world, with no arena. **Explore:** your units walk freely (up to 14 movement a move) and a move stops the moment an enemy within its `aggro` distance can see you. **Battle:** phases (all of yours, then all of theirs); each unit has `mp` movement points and one attack a phase (range, line of sight, +1 damage from two levels above, -1 against forest cover, a seeded swing so a fight is repeatable). Enemies near a noticed unit join, and idle ones that notice you later are drawn in. The battle ends in victory, defeat, or **escape**: if at the end of your phase every one of your units is more than 12 hexes from every engaged enemy, they stay where they are and you are back to exploring. Whether running works comes from the numbers: a unit with more movement than its pursuers gets away, one with less does not (both tested). Enemy AI is simple: attack from where it stands, else move to the cheapest hex it can attack from, else as close as it can get. `Game::scene` / `frame` draw the world with reach, target and path overlays; `examples/tactics_demo.rs` scripts a skirmish and writes pictures.

**Playing it.** `cargo run -p cstlo-vexlo --bin cstlo-tactics-vexlo --release` (from `vexlo/`) opens the hex tactics game: you lead a knight and an archer across the endless world. Q W E / A S D move the selected unit one hex the way the keys sit on the keyboard (W up the screen, E up-right, D down-right, S down, A down-left, Q up-left, whichever way the camera is turned); the mouse does the rest: click your unit to select, a hex to walk there (a yellow path previews it), an enemy to attack it (you walk up first if needed), drag to turn the camera (it settles on the nearest sixth of a turn), wheel to zoom, and the END PHASE button. Tab/1-9 pick a unit, Space/Enter end the phase, R restarts after a wipe-out. Untested in a real window: the logic, key mapping, picking (a click lands on the hex you see) and drawing are tested headlessly, but how it feels is not known. `apps/cstlo/examples/tactics_shots.rs` writes pictures of the 3D view by script.

Not there yet: opportunity attacks, abilities beyond a plain attack, items, a mouse-driven viewer, and caching of the terrain mesh (it is rebuilt for each `scene` call, which is fine for pictures but should be chunked for play).

### Local updates ("immediacy")

A change should cost what it touches, not what the world holds:

- **Collision.** `TriGrid::replace_node(node, tris)` / `refresh_node(&scene, node)` swap one node's triangles inside the existing index, touching only the cells they occupy; vacated slots are reused. A block edit re-meshes the 1 to 8 chunks around the block (a block also changes the shading of its diagonal neighbours) and refreshes just those nodes. `cargo run --release -p cstlo-prism --example bench_edit` measures it: on a 64 x 32 x 64 world (30,000 collision triangles) an edit took about 0.16 ms against about 5 ms for rebuilding the whole index, and the gap grows with the world.
- **Entities.** `ecs::SpatialHash` (add `spatial_system` to the schedule, with the hash as a resource) answers `near(world, centre, radius)` and `each_near::<T>(world, centre, radius, f)` from a few cells, nearest first. `update` re-files only entities that crossed into another cell, so standing still costs a cheap check and nothing more.

### Ambient occlusion and bloom

`Renderer::post` holds optional screen-space effects, both off by default. `Ssao { radius, strength, samples }` darkens creases and contact points: for each pixel it rebuilds nearby 3D positions from depth and counts those above the surface's tangent plane, so a flat floor at a grazing angle stays clean. `Bloom { threshold, strength, radius }` keeps what is at white-hot brightness (glowing materials, over-lit spots), blurs it at two scales, and adds it back. In the viewer: `--ao` / F5 and `--bloom` / F4. `cargo run --release -p cstlo-prism --example post_demo -- out_dir` writes before/after pictures. Limits: SSAO sees only what is on screen (no occlusion from things behind or off-frame), it also darkens glowing materials that sit against a surface because it cannot tell them apart, and the scene-file format has no statements for either effect yet.

    cargo run -p cstlo-vexlo --bin cstlo-prism-vexlo --release -- --world overworld|maze|dungeon|voxel [--seed N]
    # overworld: the title shows "Overworld N". voxel: F digs the block you look at, G builds the held block on the
    # face you look at, R changes the held block.
    # (--overworld on its own still works). voxel is endless and made as you walk; add --save DIR to keep your changes.
    cargo run --release -p cstlo-prism --example overworld -- out_dir [seed]   # crossings in the log, pictures in out_dir

### Water, see-through materials, JPEG

- **See-through materials:** `Material::alpha` below 1 is drawn after the solid things, far to near, blending with what is behind (and never hiding solids behind it). `Material::water(r, g, b, alpha)` adds sun glints and more reflection at glancing angles; glTF "BLEND" materials use their alpha too.
- **Water:** `scene.add_water(level, size, tint, alpha)` makes a sheet of water and remembers the level; set `walker.water = scene.water_level` and the body wades (slower), then floats with its head at the surface, swims with the jump key held, and walks out onto the shore. The camera turns murky blue-green when it dips below the surface. `--hills` has a lake in the valleys.
- **JPEG:** `cstlo::jpeg::decode` reads baseline and extended-sequential JPEG (any subsampling, grayscale, restart markers) and matches libjpeg to within rounding in the tests; about 90 ms for a worst-case 1024 by 1024 photo. `Texture::from_image` takes PNG or JPEG, so model textures work in either. Progressive JPEG is refused with a message (re-save as baseline).

### Normal maps

A normal map fakes fine surface detail (grooves, bumps, scratches) by bending the surface direction per pixel, so lights make bricks look embossed on a flat wall.

    let bricks = Material::textured(colour_texture).with_normal_map(Texture::from_image(&png_bytes)?, 1.0);
    mesh.compute_tangents();                       // needs normals and UVs on the mesh
    let height_map = picture.bump_to_normal(2.0);  // or build a normal map from any brightness-as-height picture

glTF `normalTexture` (with its `scale`) and `TANGENT` data are read, and tangents are worked out from the UVs when a file has none. OBJ/MTL `map_Bump` / `bump` / `norm` (with `-bm strength`) work too. Maps are tangent-space with green up (OpenGL / glTF style); if a map from a DirectX-style tool looks inside-out vertically, flip its green channel. The demo hall's brick walls and pillars use one, built from the brick pattern; run `CLOSEUP=name cargo run --release -p cstlo-prism --example shots -- out_dir` (add `NO_NORMALS=1` to compare).

### Skeletal animation

glTF skins and animation clips play. Skinned meshes bend with their joints (up to 4 joints per vertex); nodes that a clip moves without a skin (a door, a wheel) move rigidly. Posing is done on the CPU every frame, so it costs a little per animated vertex and nothing for the rest of the scene.

    let model = Model::load(Path::new("hero.glb"))?;
    println!("{:?}", model.clips.iter().map(|c| &c.name).collect::<Vec<_>>());
    let (nodes, mut anim) = scene.add_animated_model(&model, pos, Some(1.8)); // starts on the first clip, looping
    anim.play("run", 0.25);          // cross-fade to another clip over a quarter second
    anim.speed = 1.5;                // playback speed; anim.looping = false for one-shots (anim.finished tells you)
    // each frame:
    anim.update(&mut scene, dt);

`Animator::set_pose(scene, clip, time)` poses at an exact time instead. Translate, rotate and scale channels with STEP, LINEAR and CUBICSPLINE interpolation are read. Animated meshes change every frame, so do not mark their nodes solid (`Animator::nodes()` lists them). Not supported: morph targets (blend shapes), more than 4 joints per vertex (extra influences are ignored with a note), and retargeting a clip onto a different skeleton.

`demo::sample_tentacle_glb()` builds a small skinned model with two clips ("wave", "sway") so it can be tried with no outside file:

    cargo run -p cstlo-vexlo --bin cstlo-prism-vexlo --release -- --sample
    cargo run --release -p cstlo-prism --example view_model -- sample out.ppm   # CLIP=sway AT=1.5 to pose it

### Water waves

`add_water_waves` makes a lake whose surface moves: a sum of travelling sine waves displaces a finely divided sheet and tilts its normals, so the sun glints move across it.

    scene.add_water_waves(level, 170.0, [0.05, 0.3, 0.42], 0.55, Waves::calm(), 96);   // Waves::rough() for a metre of swell
    // each frame, before moving bodies:
    scene.animate_water(time);
    walker.sync_water(&scene);      // the swimmer and the underwater tint then follow the same moving surface

A `Wave` is a direction, a wavelength, an amplitude and a speed, so you can write your own set (`Waves { waves: vec![...] }`). `Scene::water_surface(x, z)` and `Walker::surface()` give the true surface height at a point. The sheet has `grid` quads per side; keep a quad under about a third of the shortest wavelength. Animating the demo lake costs under a millisecond. Not done: foam, ripples from things that enter the water, and waves breaking at the shore (the shoreline simply moves as the surface rises and falls through the terrain).

### Crocotile 3D

Crocotile 3D exports glTF, GLB, OBJ and COLLADA (.dae), according to its release notes. Prism reads the first three, so export **glTF/GLB** (the only one of them that keeps its rig and animation). What is done for its pixel-art style:

- textures stay crisp: a glTF sampler asking for NEAREST is honoured, and a texture with no sampler (or an OBJ/MTL one) that is 128 pixels or less across is taken to be pixel art and drawn crisp; bigger ones are smoothed
- a BLEND material whose picture has see-through texels (tileset holes) is drawn as a cut-out, with crisp edges and no sorting artefacts
- mirrored copies (negative scales) keep their faces pointing outward
- vertex colours, skins (bones and vertex weights) and animation clips play as above

Not read: `.dae` (export glTF instead), the `.crocotile` project file (plain JSON, but its layout is not documented), and animated tiles/UVs. This has been tested against hand-built files that follow the glTF spec, not against a real Crocotile export.

### Shadows

    scene.shadows = ShadowSettings::on();   // off by default; the demo scenes turn it on

The sun gets one shadow map fitted to the part of the view nearer than `distance` (60 m by default), snapped to whole texels so edges do not crawl when you move; the `point_lights` (2) nearest point lights each get a six-face cube map. Edges are soft (a 3x3 average) and surfaces are nudged along their normal so floors do not shadow themselves. See-through and glowing materials, billboard sprites and nodes made with `.no_shadow()` do not cast. It costs roughly 15 to 35 ms a frame in the demo scenes on the software renderer (more triangles, more time), so lower `sun_size` (1024) or `point_size` (256) on slow machines. Not done: ambient occlusion, soft shadows that widen with distance, and shadows from sprites.

### Gizmos, orbit camera, scene files, hot reload

**Gizmos** are immediate-mode debug drawing, like Bevy's: collect shapes each frame, draw them over the picture, and they are hidden behind solid things unless `xray` is on.

    let mut g = Gizmos::new();
    g.all_bounds(&scene, true);          // boxes around solid nodes (green); false for every node
    g.lights(&scene);                    // crosses, reach rings, an arrow for the sun
    g.walker(&walker);                   // the three collision spheres
    g.aabb(lo, hi, gizmos::RED); g.sphere(c, r, gizmos::CYAN); g.arrow(a, b, gizmos::YELLOW); g.axes(&matrix, 1.0); g.grid(c, 10, 1.0, gizmos::WHITE);
    renderer.render_with_gizmos(&scene, &mut fb, &g);

**`OrbitCamera`** circles a target: `orbit(dyaw, dpitch)`, `zoom(factor)`, `pan(dx, dy, fov)`, `frame(lo, hi, fov)` to fit a box, `apply(&mut camera)`.

**Scene files** describe a world in text (`scenefile::load`), one statement per line:

    camera pos=0,1.7,9 look=0,1.2,0
    shadows on
    light sun dir=-0.5,-0.45,-0.4
    material stone texture=bricks shininess=12
    mesh wall cuboid 12 3 0.6
    node back_wall mesh=wall material=stone at=0,1.5,-6 solid
    model hero file=hero.glb at=3,0,0 height=1.8 clip=run

Statements are `camera sky ambient fog shadows light material mesh node model sprite water terrain`; the full list of options is at the top of `scenefile.rs`, and `assets/courtyard.prs` is a working example. Mistakes are reported with their line (`line 7: there is no mesh called 'wal'`). `LoadedScene` gives you the scene, the animators for models with clips, and every file it read.

In the Vexlo app, `--scene FILE` runs a scene file and **watches it**: save the file, or any model, texture or mesh it uses, and the world rebuilds in place (you keep your position and view; a file with a mistake leaves the old world up and shows the error on screen). `F3` toggles the gizmos and `O` orbits a free camera around you (arrows or mouse turn, `+`/`-` zoom).

`cargo run --release -p cstlo-prism --example render_scene -- scene.prs out.ppm` renders a scene file to a picture (`DEBUG=1` for gizmos, `T=seconds`, `NO_SHADOWS=1`).

### Architecture

Prism is an imperative, retained-mode scene graph: a `Scene` holds nodes, meshes, materials and lights; you change it by hand; the renderer is a pure function of the scene; physics, animators and water are separate objects you update. It is not an ECS. Scene files are the declarative layer on top.

(The desktop companion, which uses the prism renderer for a see-through pet window with a tray icon, start-at-login and pointer/idle reactions, lives in `vexlo/apps/cstlo`; see `vexlo/README.md`. Not run on a real desktop.)

`cstlo-audio` is the music and sound engine (synthesized instruments, a text score format, layers that follow the game, stems). See its README; try `cargo run -p cstlo-audio --release --bin lo-audio -- demo`.
