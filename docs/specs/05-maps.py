"""One map per part: every source file, and what it is for. `@key|folder|title|trade-off`, `#group`, `file|what`."""
MAPS = """
@cstlo-engine|cstlo/cstlo|cstlo engine|The engine is one crate, so a game gets everything from one dependency and also compiles parts it never uses.
#Declaring a game
src/lib.rs|The crate's front door
src/world.rs|Title, levels, abilities
src/level.rs|Levels built by chaining calls
src/shape.rs|Room outlines
src/rules.rs|Tuning, enemy stats, events
src/faction.rs|Who is on whose side
src/waves.rs|Wave spawning for arenas
src/item.rs|Items and pickups
src/ui.rs|HUD, declared as data
src/ctx.rs|What game code can reach
#Running it
src/game.rs|State and rules
src/physics.rs|Momentum and projectiles
src/projectile.rs|Things that fly and hurt
src/input.rs|What the player asks for
src/math.rs|2D vectors
src/cli.rs|run(world), for main.rs
src/terminal.rs|Terminal screen and keys
#Drawing
src/render.rs|Level and camera to pixels
src/raycast.rs|DDA grid walker
src/raster.rs|Triangle rasterizer
src/adaptive.rs|Smooths only the edges
src/quality.rs|Speed and picture settings
src/sprite.rs|Sprites that face the camera
src/hud.rs|Draws the HUD
src/font.rs|5x7 pixel font
src/color.rs|8-bit RGB colour
src/material.rs|Textures made in code
#Art files
src/art.rs|The .cspr sprite format
src/aseprite.rs|Reads .ase files
src/chickxel.rs|Reads Chickxel sheets
src/png.rs|PNG read and write
src/jpeg.rs|JPEG decoder
#Flight mode (src/air)
src/air/mod.rs|A second kind of game
src/air/game.rs|Flight, weapons, waves
src/air/ground.rs|Buildings, guns, objectives
src/air/render.rs|Sky, sea, land, aircraft
src/air/canvas.rs|Small software canvas
src/air/hud.rs|Gunsight, radar, gauges
src/air/sound.rs|Sound events and synth
src/air/terrain.rs|Procedural land
src/air/vec3.rs|3D vectors and attitude
#Examples and tests
examples/aa_compare.rs|Compares anti-aliasing
examples/bench.rs|Frame-time benchmark
examples/showcase.rs|Pictures, three renderers
tests/engine.rs|Speed and picture features
tests/adaptive.rs|Adaptive supersampling
tests/physics.rs|Physics through the game
tests/windows.rs|Part renders match full ones
tests/sprite_art.rs|.cspr art in a game
tests/png_interop.rs|PNGs from other writers
tests/aseprite_files.rs|Real Aseprite files

@cstlo-build|cstlo/cstlo-build|cstlo-build|Levels are found at build time, so adding one is dropping in a file, but the list is not visible in the source.
#One build helper
src/lib.rs|Turns src/levels into code

@cstlo-fps|cstlo/cstlo-fps|cstlo-fps: the first-person demo|The game is a library with a thin main, so a window front end can reuse it at the cost of one more layer.
#Game
src/lib.rs|The game as a library
src/world.rs|Rules not tied to a level
src/main.rs|Runs it in a terminal
build.rs|Collects the levels
#Levels
src/levels/01_twelve_rooms.rs|Twelve rooms
src/levels/02_crypt.rs|Find the gold key
src/levels/03_observatory.rs|A split-level keep

@cstlo-tps|cstlo/cstlo-tps|cstlo-tps: the third-person arena|It reuses the engine's triangle renderer, so the arena needs very little code of its own.
#Game
src/lib.rs|The game as a library
src/world.rs|Third-person wave arena
src/main.rs|Runs it in a terminal
build.rs|Collects the levels
src/levels/01_colosseum.rs|Round arena, raised dais

@cstlo-ring|cstlo/cstlo-ring|cstlo-ring: Ember Ring|All waves live in one world file, which is easy to tune and long to read.
#Game
src/lib.rs|The game as a library
src/world.rs|Waves, boons, champion
src/main.rs|Runs it in a terminal
build.rs|Collects the levels
src/levels/01_the_ring.rs|One circular stage
#Measuring
examples/bench.rs|Frame-time benchmark
examples/aa_bench.rs|Anti-aliasing comparison

@cstlo-air|cstlo/cstlo-air|cstlo-air: the dogfight game|Flight needs a real window, so this program only drives the headless modes.
#Game
src/lib.rs|The flight game as a library
src/world.rs|Waves, bandits, bases
src/main.rs|Headless runs
examples/aa_memory.rs|Memory and time per frame

@cstlo-rpg|cstlo/cstlo-rpg|cstlo-rpg: Lantern Quay|Sprites are painted from shapes in code, so there are no art files and every new look is more code.
#World
src/lib.rs|The game as a library
src/game.rs|Walking, talking, shopping
src/battle.rs|Active-time battles
src/data.rs|Heroes, spells, monsters
src/map.rs|Town and harbour road
#Pictures
src/draw.rs|Field and battle stage
src/art.rs|Characters painted in code
src/paint.rs|Clipped drawing helpers
src/ui.rs|Windows, text, gauges
examples/shots.rs|Writes pictures

@cstlo-sprite-maker|cstlo/cstlo-sprite-maker|cstlo-sprite-maker|The editor holds no terminal code, so it can be tested alone, and drawing needs its own module.
#Editor
src/lib.rs|The editor as a library
src/editor.rs|State and behaviour
src/command.rs|Text commands on pictures
src/ui.rs|Draws it, reads keys and mouse
src/main.rs|The program

@cstlo-audio|cstlo/cstlo-audio|cstlo-audio|Many optional backends cover many hosts, and each needs its own system library to build.
#Music
src/lib.rs|The crate's front door
src/score.rs|Text format for music
src/synth.rs|Instruments and drums
src/dsp.rs|Filters, noise and so on
src/render.rs|Score to sound buffers
src/engine.rs|Live mixing
src/handle.rs|Music: what a game holds
src/builtin.rs|Music that ships with it
src/main.rs|lo-audio: writes WAV files
#Files in and out
src/formats.rs|Other sound formats
src/sample.rs|Stereo samples and WAV
src/resample.rs|Changes sample rate
src/stream.rs|Plays while decoding
src/midi.rs|MIDI files to scores
src/soundfont.rs|SoundFont instruments
src/tracker.rs|Tracker module files
#Ways to the speaker
src/backend.rs|The common backend shape
src/output.rs|Sound card through rodio
src/cpal_backend.rs|cpal
src/sdl_backend.rs|SDL2
src/openal_backend.rs|OpenAL
src/jack_backend.rs|JACK client
src/pipewire_backend.rs|Native PipeWire
src/miniaudio_backend.rs|miniaudio
src/kira_adapter.rs|A sound inside Kira

@cstlo-audio-bevy|cstlo/cstlo-audio-bevy|cstlo-audio-bevy|A separate crate keeps Bevy out of every other build.
#One adapter
src/lib.rs|The engine as Bevy audio

@cstlo-audio-clap|cstlo/cstlo-audio-clap|cstlo-audio-clap: CLAP and VST3|The instrument is shared by both plugin formats, so each format only has its own wrapper.
#Plugin
src/synth.rs|The instrument itself
src/lib.rs|The CLAP side
src/vst3_plugin.rs|The VST3 side

@cstlo-audio-wasm|cstlo/cstlo-audio-wasm|cstlo-audio-wasm|A plain C interface needs no binding generator, and the JavaScript has to copy memory by hand.
#In the browser
src/lib.rs|Plain C interface
web/lo-audio.js|Starts audio on the page
web/worklet.js|Runs on the audio thread
examples/reference.rs|Writes samples to compare

@cstlo-prism|cstlo/cstlo-prism|cstlo-prism: the 3D branch|It draws on the CPU, so it runs anywhere and pays for every pixel itself.
#Scene and drawing
src/lib.rs|The crate's front door
src/math.rs|Vectors and matrices
src/mesh.rs|Triangle meshes
src/scene.rs|Camera, nodes, lights, sky
src/raster.rs|The renderer
src/shadow.rs|Depth maps per light
src/post.rs|Ambient occlusion and bloom
src/texture.rs|RGBA images
src/gizmos.rs|Debug drawing
src/orbit.rs|Orbit camera
#Content
src/model.rs|glTF and other model files
src/anim.rs|Rigs, clips, skins
src/scenefile.rs|Scenes from a text file
src/demo.rs|A ready-made hall
src/terrain.rs|Heightmap ground
src/water.rs|Sum of sine waves
src/procgen.rs|Worlds from seeds
#Worlds and play
src/voxel.rs|Block world with caves
src/voxel_stream.rs|Endless block world
src/hex.rs|Endless hex columns
src/tactics.rs|Battles on the hex world
src/physics.rs|Ray hits and walking
src/ecs.rs|Small entity system
src/grid.rs|Flat 2D grid
#Examples
examples/bench_edit.rs|Cost of a block edit
examples/bench_walk.rs|Cost of walking
examples/overworld.rs|Generators, no window
examples/post_demo.rs|With and without effects
examples/render_scene.rs|A scene file to a picture
examples/shots.rs|Pictures of the demo hall
examples/stream_demo.rs|Times chunk streaming
examples/stream_profile.rs|Cost of a new chunk
examples/stream_shots.rs|Streamed world pictures
examples/tactics_demo.rs|A scripted skirmish
examples/view_model.rs|Shows a model file
examples/waves.rs|Moving water pictures

@vexlo|vexlo|vexlo: the window library|Apps are plain Rust behind one trait, so each shell has to be written once per platform.
#App and input
src/lib.rs|What is exported
src/app.rs|Contract between app and shell
src/shell.rs|Desktop window (winit)
src/input.rs|Pointer logic, any platform
src/overlay.rs|Pixel drawing over the cells
src/scene3d.rs|3D scenes on the GPU
src/demo.rs|The demo app
src/main.rs|Runs the demo
#Desktop services
src/bus.rs|Message board between programs
src/settings.rs|key=value config files
src/tray.rs|Tray icon and menu
src/autostart.rs|Start at login
src/desktop.rs|Idle time and pointer
#CPU rendering (src/cpu)
src/cpu/mod.rs|Drawing without a GPU
src/cpu/grid.rs|Ratatui cells with a font
src/cpu/canvas.rs|Picture in memory
src/cpu/scene.rs|3D scene on the CPU
src/cpu/present.rs|To a window via softbuffer
src/cpu/layered.rs|See-through on Windows
src/cpu/tests.rs|Tests
examples/overlay_test.rs|Dumps the overlay pass

@vexlo-companion|vexlo/apps/cstlo|The companion and game windows|One package builds the pet and every game window, so they share code and also dependencies.
#The desktop pet
src/bin_companion.rs|Options and start-up
src/companion.rs|Pet, window, menu, input
src/pet_look.rs|Kind, colours, accessories
src/pet_memory.rs|Saved between runs
src/care.rs|Full, rested, happy
src/play.rs|Three mini games
src/tricks.rs|Tricks and words it knows
src/social.rs|Pets noticing each other
src/notice.rs|Remarks about the computer
src/commands.rs|Commands you allow
src/ai.rs|Your own AI key
src/sprite_pet.rs|Sprite sheet pets
src/model_pet.rs|3D model pets
#Game windows
src/lib.rs|cstlo games in a Vexlo window
src/main.rs|First-person game
src/bin_tps.rs|Third-person game
src/bin_ring.rs|Ember Ring
src/args.rs|Command-line flags
src/music.rs|Opens the music
src/air.rs|Dogfight window
src/bin_air.rs|Dogfight program
src/audio.rs|Flight sounds
src/gpu.rs|Flight drawn by the GPU
src/rpg.rs|Lantern Quay window
src/bin_rpg.rs|Lantern Quay program
src/prism.rs|3D hall window
src/bin_prism.rs|3D hall program
src/tactics.rs|Hex tactics window
src/bin_tactics.rs|Hex tactics program
#Examples and tests
examples/companion_looks.rs|Line-up of looks
examples/companion_shots.rs|Pictures of the pet
examples/tactics_shots.rs|Pictures of tactics
tests/link.rs|lo-link matches the board

@vexlo-widgets|vexlo/apps/widgets|The desktop widgets|Every widget is its own small window, so menus and drawing have to fit inside each one.
#Shared
src/frame.rs|Window, drawing, dragging
src/menu.rs|Right-click menu
src/sound.rs|Opens the sound card
src/dialog.rs|The system's open window
src/lib.rs|The widgets as a library
src/main.rs|Picks which to show
#Widgets
src/clock.rs|Clock and calendar
src/timer.rs|Pomodoro timer
src/meters.rs|CPU, memory, uptime
src/music.rs|Now-playing panel
src/playlist.rs|Your own music files
src/case.rs|Player as a CD jewel case
src/case_art.rs|The case artwork, in code
#Pictures
examples/widget_shots.rs|Draws each widget
examples/case_shots.rs|Jewel case poses

@vexlo-weblo-view|vexlo/apps/weblo-view|weblo-view: Weblo in a window|It draws its own paint list instead of embedding a browser engine, so only what it implements works.
#From page to pixels
src/lib.rs|WebView: ties it together
src/css.rs|Styles to layout inputs
src/layout.rs|Boxes with taffy
src/inline.rs|Lines of text
src/text.rs|Measures text
src/paint.rs|Boxes to draw commands
src/res.rs|The page's files on disk
#Interaction
src/nav.rs|Links and history
src/forms.rs|Form controls and keys
src/select.rs|Text selection
src/main.rs|The viewer program
#Examples
examples/boxes.rs|Box dump
examples/live.rs|Headless scripted page
examples/shot.rs|Headless paint dump
examples/snapshot.rs|Page to a picture
examples/render_shot.py|Picture helper
#Tests
tests/pipeline.rs|HTML to paint commands
tests/interactive.rs|Taps on a live page
tests/navigation.rs|Links and history
tests/selection.rs|Selection and copy
tests/images.rs|img boxes
tests/saves.rs|localStorage survives

@vexlo-countant|vexlo/apps/countant|Countant: a VarLed viewer|The VarLed library is loaded at run time, so the app builds without it and fails only when opened.
#App
src/main.rs|Opens a region
src/lib.rs|The window
src/model.rs|Region data, no window code
src/varled.rs|Loads VarLed, read only
#Examples and tests
examples/countant_shot/main.rs|A picture, made-up data
examples/countant_shot/render.rs|CPU renderer for it
tests/ui.rs|Window drawn headlessly
tests/load.rs|Loading decisions
tests/live.rs|Against the real library

@vexlo-wakebouy|vexlo/apps/wakebouy|Wakebouy: an ADS traffic viewer|The ADS library is loaded at run time, so no import library is needed and errors appear late.
#App
src/main.rs|Opens a region
src/lib.rs|The window
src/model.rs|Traffic data, no window code
src/ads.rs|Loads the ADS observer API
#Examples and tests
examples/wakebouy_shot/main.rs|A picture, made-up data
examples/wakebouy_shot/render.rs|CPU renderer for it
tests/ui.rs|Window drawn headlessly
tests/load.rs|Loading decisions
tests/live.rs|Against the real library

@vexlo-menu|vexlo/apps/menu|Lo menu: two viewers in one|Hosting the two apps in one window keeps one copy of each, at the cost of a layer between them.
#App
src/main.rs|Options and start-up
src/lib.rs|Countant and Wakebouy inside
src/real.rs|The real libraries
tests/menu.rs|Drawn headlessly
tests/live.rs|Over the real libraries

@vexlo-finder|vexlo/apps/finder|finder|Guessing where a library sits saves typing, and a wrong guess can only be fixed by an override.
#One library
src/lib.rs|Finds ADS and VarLed

@vexlo-gridlab|vexlo/apps/gridlab|GridLab|A small lab program keeps experiments out of the library.
#App
src/lib.rs|The lab
src/main.rs|Starts it
tests/lab.rs|Tests

@vexlo-inputlab|vexlo/apps/inputlab|InputLab|A small lab program keeps experiments out of the library.
#App
src/lib.rs|The lab
src/main.rs|Starts it
tests/lab.rs|Tests

@vexlo-spritelab|vexlo/apps/spritelab|SpriteLab|A small lab program keeps experiments out of the library.
#App
src/lib.rs|The lab
src/main.rs|Starts it
tests/lab.rs|Tests

@vexlo-textlab|vexlo/apps/textlab|TextLab|A small lab program keeps experiments out of the library.
#App
src/lib.rs|The lab
src/main.rs|Starts it
tests/lab.rs|Tests

@weblo|weblo|Weblo: the web engine|Everything is written from the specifications with no dependencies, so coverage grows one feature at a time.
#HTML and DOM
src/lib.rs|The crate's front door
src/html/mod.rs|html::parse
src/html/tokenizer.rs|Text to tokens
src/html/tree.rs|Tokens to Document
src/html/entities.rs|Named entities, generated
src/html/serialize.rs|Document back to text
src/dom.rs|Arena-based DOM
#CSS and style
src/css/mod.rs|css::parse
src/css/tokenizer.rs|CSS tokens
src/css/syntax.rs|Rules and declarations
src/css/selector.rs|Selectors, specificity
src/css/matching.rs|Does it match?
src/css/value.rs|Typed values
src/css/colors.rs|Named colours, generated
src/style.rs|Cascade to ComputedStyle
src/render.rs|Overlay or grid drawing
#JavaScript
src/js/mod.rs|A lexer only
src/js/lexer.rs|Source to tokens
#Tools and tests
tools/gen_tables.py|Writes the two tables
examples/dump.rs|Prints a parsed page
examples/parse_big.rs|Parses a large input
tests/html.rs|HTML
tests/css.rs|CSS
tests/style.rs|Cascade

@weblo-js|weblo-js|weblo-js: scripts for Weblo|QuickJS does the language, so only the DOM and browser globals had to be written.
#Bridge
src/lib.rs|QuickJS bound to a Document
src/dom.js|DOM and browser globals
examples/probe.rs|Small probe
tests/dom.rs|DOM tests

@stolo|stolo|Stolo: the store|One small crate is easy to trust and copy, and offers only what it implements.
#Store
src/lib.rs|The key-value store
tests/store.rs|Tests

@link|link|link: join the message board|It copies the board format instead of depending on vexlo, so a test has to keep the two in step.
#Library
src/lib.rs|Read and write the board
#Tauri sample
tauri-example/src-tauri/src/main.rs|The Tauri program
tauri-example/src-tauri/src/lo_suite.rs|Translation layer
tauri-example/src-tauri/build.rs|Tauri build step
tauri-example/ui/lo-suite.js|The page's side
tauri-example/ui/pet.js|A very small pet

@texlo|texlo|texlo: how the crates fit|Plugins are separate processes, so one crashing leaves the host running, and every call crosses a socket.
#Host program
crates/texlo/src/main.rs|Starts hub, launcher, shell
#texlo-core: messages
crates/texlo-core/src/lib.rs|What is exported
crates/texlo-core/src/protocol.rs|Message model
crates/texlo-core/src/wire.rs|Binary format
crates/texlo-core/src/endpoint.rs|Pipe or socket name
crates/texlo-core/src/hub.rs|Lives in the parent
crates/texlo-core/src/client.rs|Connects to the hub
crates/texlo-core/src/plugin.rs|Plugin and shell convention
crates/texlo-core/src/bundle.rs|Export and import of data
#Other crates
crates/texlo-reg/src/lib.rs|Keys and values in files
crates/texlo-ui/src/lib.rs|Terminal handling, Panel
crates/texlo-ui/src/shell.rs|The command line shell
crates/texlo-x/src/lib.rs|Native plugins
crates/texlo-x/src/launcher.rs|Starts and stops them
crates/texlo-x/src/manifest.rs|Reads plugin.toml
#Plugin and tooling
plugins/networkspace/src/lib.rs|A native plugin
plugins/networkspace/src/bin/networkspace.rs|Its process
plugins/networkspace/src/bin/ns-shell.rs|Its own prompt
xtask/src/main.rs|install-plugins
xtask/src/scaffold.rs|new-plugin
#Examples and tests
crates/texlo-core/examples/wire_bench.rs|Times the wire format
crates/texlo-ui/examples/demo.rs|Demo parent program
crates/texlo-core/tests/bundle.rs|Export and import
crates/texlo-core/tests/sync.rs|Hub synchronisation
crates/texlo-core/tests/wire.rs|Wire format
crates/texlo-ui/tests/shell.rs|Shell with fake plugins
crates/texlo-x/tests/launcher.rs|Launcher
crates/texlo-x/tests/manifest_vs_toml.rs|Manifest against toml
plugins/networkspace/tests/e2e.rs|End to end

@loandash|loandash|loandash: loan risk dashboard|The analysis stays in Python, so the Rust window needs a working Python beside it.
#Program
src/main.rs|A window that runs the script
analyze.py|SQL over the CSV, prints JSON
model.py|Trains and tests models
explain.py|Plain notes on the results
"""

ALSO = {"vexlo": "One copy of ratatui-wgpu is vendored in vexlo/vendor.",
        "cstlo-prism": "Loads models, draws them on the CPU and runs block and hex worlds."}

for block in MAPS.strip().split("\n\n"):
    head, *lines = block.split("\n")
    key, folder, title, tradeoff = head[1:].split("|")
    part(key, folder, title, ALSO.get(key, ""))
    groups = []
    for line in lines:
        if line.startswith("#"):
            groups.append((line[1:], []))
            continue
        path, what = line.split("|")
        if folder == "texlo":  # crates/x/src/file.rs -> x/file.rs
            name = path.replace("crates/texlo-", "").replace("crates/", "").replace("plugins/", "")
            for part_dir in ("/src/bin/", "/src/", "/tests/", "/examples/"):
                name = name.replace(part_dir, "/")
        else:
            name = path.replace("tauri-example/", "")
            for head_dir in ("src/", "tests/", "examples/"):
                name = name.removeprefix(head_dir)
        groups[-1][1].append((name, what, path))
    modules("00-map", f"{title}: what is in it", [(g, [(n, w) for n, w, _ in m]) for g, m in groups],
            tradeoff=tradeoff, files=[p for _, m in groups for _, _, p in m], cols=3 if key == "texlo" else 4)
