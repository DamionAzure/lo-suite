part("cstlo-engine", "cstlo/cstlo", "cstlo engine")

flow("10-loop", "The terminal game loop", [
    ("Read keys", "all waiting events"), ("game.step", "advance time"), ("game.render", "to a framebuffer"),
    ("Report time", "quality governor"), ("Present", "to the terminal"), ("Wait", "rest of the frame"),
], tradeoff="The terminal is only a presenter, so the same step and render run headless in tests.",
   files=["src/terminal.rs", "src/game.rs"], symbols=["run", "step", "render", "report_frame_time", "Presenter"])

flow("11-tick", "Fixed ticks inside step", [
    ("step(dt)", "dt at most 0.1 s"), ("Add to the bank", "and hold one-shot input"), ("Tick at 1/120 s", "at most 24 ticks"),
    ("Items and doors", "fire, interact"), ("Enemies, knockback", "waves"), ("Shots and effects", "then the player"),
    ("Keep alpha", "to draw in between"),
], per_row=4, tradeoff="Rules run the same at any frame rate; after a long stall the game slows rather than catching up.",
   files=["src/game.rs"], symbols=["TICK", "MAX_TICKS", "alpha", "update_doors", "update_enemies", "update_shots"])

graph("12-render", "Drawing a frame", [
    N("view", 0, 1, "View, sprites", "from game state"),
    N("tier", 1, 1, "Quality tier", "AA and scale"),
    N("ad", 2, 0, "Adaptive", "smooth edges only"),
    N("full", 2, 2, "Full or scaled", "then resolve"),
    N("r", 3, 1, "Renderer", "raycast or raster", kind="focus"),
    N("hud", 4, 1, "HUD", "drawn on top"),
], [E("view", "tier"), E("tier", "ad"), E("tier", "full"), E("ad", "r"), E("full", "r"), E("r", "hud")],
   tradeoff="One renderer trait allows two ways of drawing, and both must keep supporting every feature.",
   files=["src/game.rs", "src/raycast.rs", "src/raster.rs", "src/adaptive.rs", "src/quality.rs", "src/hud.rs"],
   symbols=["render", "render_adaptive", "Tier", "resolve_from", "upscale_from", "hud_data"], solid="Then",
   gap_x=60)

graph("13-declare", "A game is data plus hooks", [
    N("main", 0, 1, "main.rs", "your game", kind="client"),
    N("world", 1, 1, "World", "title, abilities", kind="focus"),
    N("level", 2, 0, "Level", "rooms, doors, enemies"),
    N("rules", 2, 1, "Rules, items, UI", "plain data"),
    N("hooks", 2, 2, "Hooks", "get a Ctx"),
    N("game", 3, 1, "Game", "runs it"),
], [E("main", "world"), E("world", "level"), E("world", "rules"), E("world", "hooks"), E("level", "game"),
    E("rules", "game"), E("hooks", "game")],
   tradeoff="Declaring a game is short, but behaviour the data cannot express has to go through hooks.",
   files=["src/world.rs", "src/level.rs", "src/rules.rs", "src/item.rs", "src/ui.rs", "src/ctx.rs"],
   symbols=["World", "Level", "Ctx"], solid="Feeds", gap_x=60)

graph("14-art", "Art from outside", [
    N("cspr", 0, 0, ".cspr text", kind="data"), N("ase", 0, 1, ".ase files", kind="data"),
    N("png", 0, 2, "PNG sheets", kind="data"), N("jpg", 0, 3, "JPEG", "baseline", kind="data"),
    N("art", 1, 1.5, "SpriteArt", kind="focus"), N("tex", 2, 1.5, "Sprite texture", "used in the world"),
], [E("cspr", "art"), E("ase", "art"), E("png", "art"), E("jpg", "art"), E("art", "tex")],
   tradeoff="Readers written in the crate avoid an image library and support only what they implement.",
   files=["src/art.rs", "src/aseprite.rs", "src/png.rs", "src/jpeg.rs", "src/chickxel.rs", "src/sprite.rs"],
   symbols=["SpriteArt", "from_png", "from_art"], solid="Becomes")


part("cstlo-build", "cstlo/cstlo-build", "cstlo-build")

flow("10-levels", "How levels are found", [
    ("build.rs", "calls levels()"), ("Read src/levels", "file-name order"), ("Write Rust", "cstlo_levels.rs"),
    ("include!", "the game gets all()"),
], per_row=4, tradeoff="Level order is the file-name order, so renaming a file reorders the game.",
   files=["src/lib.rs"], symbols=["levels", "generate", "OUT_DIR"])


part("cstlo-rpg", "cstlo/cstlo-rpg", "cstlo-rpg: Lantern Quay")

flow("10-battle", "An active-time battle turn", [
    ("Gauges fill", "by speed"), ("Gauge full", "a turn"), ("Choose", "gauges stop"), ("Action plays", "gauges stop"),
    ("Outcome?", "won, lost, go on"),
], tradeoff="Waiting while you choose means nothing happens behind your back, at the cost of tension.",
   files=["src/battle.rs"], symbols=["step", "Action", "Menu", "Outcome"])


part("cstlo-audio", "cstlo/cstlo-audio", "cstlo-audio")

flow("10-score", "From text to sound", [
    ("Score text", "tracks, layers"), ("Score::parse", "with line errors"), ("Render layers", "once, one loop long"),
    ("Engine mixes", "fades between them"), ("Backend", "pulls stereo"), ("Speaker", "or a WAV file"),
], focus=2, tradeoff="Rendering loops ahead makes playing cheap and costs memory and a wait at start.",
   files=["src/score.rs", "src/render.rs", "src/engine.rs", "src/backend.rs"],
   symbols=["Score", "parse", "RenderedLayer", "RenderedTrack", "Engine", "Backend"])

table("11-timing", "When a change is heard", ["Starts on", "How"], [
    ("Another track", ["next bar or beat", "crossfade"]), ("Layer change", ["next beat", "fade"]),
    ("Stinger", ["next beat", "plays once"]), ("Sound effect", ["at once", "plays once"])],
    corner="Request", tradeoff="Waiting for the beat sounds musical and means a change is never instant.",
    files=["src/engine.rs"], symbols=["Engine", "render"])

graph("12-threads", "Who calls whom while playing", [
    N("game", 0, 0.5, "Game thread", "play, intensity", kind="client"),
    N("music", 1, 0.5, "Music", "cheap to clone"),
    N("eng", 2, 0.5, "Engine", "counts frames", kind="focus"),
    N("back", 3, 0.5, "Audio backend", "its own thread", kind="external"),
    N("dec", 1, 1.6, "Decoder thread", "a few seconds ahead"),
], [E("game", "music"), E("music", "eng", "locks"), E("back", "eng", "asks for more"),
    E("dec", "eng", "FileSource", True)],
   tradeoff="The engine counts frames and never reads a clock, so a test and the speakers get the same samples.",
   files=["src/handle.rs", "src/engine.rs", "src/backend.rs", "src/stream.rs"],
   symbols=["Music", "Engine", "SharedEngine", "Pull", "FileSource", "FileHandle"], dashed="Fed ahead of time",
   gap_x=130)

flow("13-backend", "Choosing a backend", [
    ("open_or_silent", "what a game calls"), ("Compiled in?", "cargo features"), ("LO_AUDIO_BACKEND", "can name one"),
    ("start()", "open the device"), ("No device?", "carry on silent"),
], tradeoff="A game never names a backend, so a missing sound card is quiet instead of an error.",
   files=["src/backend.rs"], symbols=["open_or_silent", "available", "by_name", "Backend"])


part("cstlo-audio-clap", "cstlo/cstlo-audio-clap", "cstlo-audio-clap: CLAP and VST3")

graph("10-hosts", "One instrument, two plugin formats", [
    N("daw", 0, 0.5, "DAW track", "MIDI notes", kind="client"),
    N("clap", 1, 0, "CLAP wrapper", "lib.rs"), N("vst", 1, 1, "VST3 wrapper", "processor, controller"),
    N("syn", 2, 0.5, "Instrument", "synth.rs", kind="focus"), N("eng", 3, 0.5, "cstlo-audio", "Engine"),
], [E("daw", "clap"), E("daw", "vst"), E("clap", "syn"), E("vst", "syn"), E("syn", "eng")],
   tradeoff="Note handling is written once; each format still needs its own parameters and saved state.",
   files=["src/*.rs"], symbols=["Engine"], gap_x=80)


part("cstlo-audio-wasm", "cstlo/cstlo-audio-wasm", "cstlo-audio-wasm")

sequence("10-web", "Sound in a web page", ["Page", "lo-audio.js", "worklet.js", "wasm engine"], [
    ("Page", "lo-audio.js", "start"),
    ("lo-audio.js", "worklet.js", "load the module", True),
    ("worklet.js", "wasm engine", "render a block"),
    ("wasm engine", "worklet.js", "samples in memory"),
    ("Page", "lo-audio.js", "change the music"),
    ("lo-audio.js", "worklet.js", "message", True),
], tradeoff="Audio runs on its own thread, so every change from the page travels as a message.",
   files=["web/*.js", "src/lib.rs"], symbols=["AudioWorklet", "postMessage"], dashed="Message")


part("cstlo-audio-bevy", "cstlo/cstlo-audio-bevy", "cstlo-audio-bevy")

graph("10-bevy", "The engine inside Bevy", [
    N("sys", 0, 0, "Your systems", "change the music", kind="client"),
    N("ad", 1, 0, "This crate", "an audio source", kind="focus"),
    N("bevy", 2, 0, "Bevy audio", kind="external"),
], [E("sys", "ad"), E("bevy", "ad", "asks for samples")],
   tradeoff="Bevy drives the timing; the engine only fills what it is asked for.",
   files=["src/lib.rs"], symbols=["Engine"])
