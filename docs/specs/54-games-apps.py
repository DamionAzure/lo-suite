# How the games, the sprite editor, the viewer apps and the labs work.

part("cstlo-fps", "cstlo/cstlo-fps", "cstlo-fps")
graph("10-how", "Twelve Rooms: the engine runs, this crate declares", [
    N("lv", 0, 0, "Level files", "src/levels/*.rs", kind="data"),
    N("b", 1, 0, "build.rs", "gathers them"),
    N("w", 2, 0, "world()", "player, items, rules", kind="focus"),
    N("main", 2, 1, "main", "cstlo::run", kind="client"),
    N("eng", 3, 0, "cstlo engine", "loop and drawing"),
    N("rw", 3, 1, "rewards()", "a kill gives ammo"),
], [E("lv", "b"), E("b", "w"), E("main", "w"), E("w", "eng"), E("eng", "rw", "events")],
   tradeoff="Adding a level is one file, but game behaviour is limited to what the engine and its events offer.",
   files=["src/world.rs", "src/main.rs", "build.rs"], symbols=["world", "rewards", "levels"], gap_x=90)

part("cstlo-tps", "cstlo/cstlo-tps", "cstlo-tps")
flow("10-waves", "The arena's wave loop", [
    ("Countdown", "wave_timer"), ("Enemies pour in", "through the gates"), ("Fight", "a kill scores 10 x wave"),
    ("Wave cleared", "+25 health, +10 ammo"), ("Next wave", "until the last one"),
], tradeoff="The waves are a fixed list in code, so the difficulty curve is exact but hand made.",
   files=["src/world.rs"], symbols=["waves", "Wave", "arena_script", "WaveCleared"])

part("cstlo-ring", "cstlo/cstlo-ring", "cstlo-ring")
graph("10-clear", "Ember Ring: what clearing a wave opens", [
    N("c", 0, 1, "Wave cleared", "1 to 11", kind="focus"),
    N("p", 1, 0, "Patch up", "health, potion, team"),
    N("g", 1, 1, "Gold gate", "after 2, 4, 6, 8"),
    N("a", 1, 2, "Three altars", "after 3, 6, 9"),
    N("b", 2, 2, "Take one boon", "walk into it"),
], [E("c", "p"), E("c", "g"), E("c", "a"), E("a", "b")],
   tradeoff="One script holds every reward, which is easy to follow and grows long as the game does.",
   files=["src/world.rs"], symbols=["wave_cleared", "raise_altars", "take_boon", "ANNEXES", "BOON_EVERY"], solid="Gives")

part("cstlo-air", "cstlo/cstlo-air", "cstlo-air")
graph("10-how", "Dogfight: one step of the flight game", [
    N("in", 0, 1, "AirInput", "from a window", kind="client"),
    N("me", 1, 1, "Fly the player"),
    N("ai", 2, 0, "Planes and ground", "wingmen, enemies"),
    N("shot", 2, 1, "Weapons", "bombs, bullets, missiles"),
    N("wv", 2, 2, "Waves", "rest, then spawn", kind="focus"),
    N("cam", 3, 1, "Camera", "then render"),
], [E("in", "me"), E("me", "ai"), E("ai", "shot"), E("shot", "wv"), E("wv", "cam")],
   tradeoff="The crate declares the battle and cstlo's air module runs it; flying needs a window, only snapshots run headless.",
   files=["src/world.rs", "src/main.rs", "../cstlo/src/air/game.rs"],
   symbols=["AirWorld", "AirGame", "step", "update_waves", "update_missiles", "update_camera"], solid="Then")

part("cstlo-sprite-maker", "cstlo/cstlo-sprite-maker", "cstlo sprite maker")
graph("10-how", "Editor and command line share one command language", [
    N("term", 0, 0, "Editor", "keys and mouse", kind="client"),
    N("cli", 0, 2, "process", "from a script", kind="client"),
    N("ed", 1, 0, "Editor state", "undo and redo"),
    N("cmd", 2, 1, "command::apply", "flip, resize, trim", kind="focus"),
    N("art", 3, 1, "SpriteArt", "frames, palette"),
    N("file", 4, 1, ".cspr file", "or PNG sheet", kind="data", cylinder=True),
], [E("term", "ed"), E("ed", "cmd"), E("cli", "cmd"), E("cmd", "art"), E("art", "file")],
   tradeoff="Scripts and the editor cannot drift apart, but each new operation must work without a screen.",
   files=["src/main.rs", "src/editor.rs", "src/command.rs", "src/ui.rs"],
   symbols=["apply", "undo", "redo", "SpriteArt", "to_png"], gap_x=60)

part("vexlo-countant", "vexlo/apps/countant", "Countant")
graph("10-how", "Countant: watching a VarLed region", [
    N("lib", 0, 1, "VarLed library", "loaded at run time", kind="external"),
    N("src", 1, 1, "Source", "read only"),
    N("m", 2, 1, "Model", "what changed", kind="focus"),
    N("ui", 3, 1, "Window", "table, detail, graph", kind="client"),
    N("fake", 1, 2, "Scripted source", "tests and pictures", kind="data"),
], [E("src", "lib", "read"), E("m", "src", "refresh"), E("ui", "m"), E("fake", "src", "instead")],
   tradeoff="Polling sees the latest value only; changes between two reads are not counted.",
   files=["src/lib.rs", "src/model.rs", "src/varled.rs"], symbols=["Source", "Model", "refresh", "VarLedLib"], gap_x=90)

part("vexlo-wakebouy", "vexlo/apps/wakebouy", "Wakebouy")
graph("10-how", "Wakebouy: from events to the screen", [
    N("lib", 0, 1, "ADS library", "observer API", kind="external"),
    N("feed", 1, 1, "Feed", "batches of events"),
    N("m", 2, 1, "Model", "pairs by send_seq", kind="focus"),
    N("log", 3, 0, "Bounded log", "and counters"),
    N("lat", 3, 1, "Latency", "send to consume"),
    N("rate", 3, 2, "Rate graph", "per second"),
], [E("feed", "lib", "read"), E("m", "feed", "poll"), E("m", "log"), E("m", "lat"), E("m", "rate")],
   tradeoff="Everything kept is capped, so memory stays flat and old lines are dropped.",
   files=["src/lib.rs", "src/model.rs", "src/ads.rs"], symbols=["Feed", "Model", "poll", "send_seq", "latency"], gap_x=90)

part("vexlo-finder", "vexlo/apps/finder", "lo-finder")
flow("10-order", "Where a sibling library is looked for", [
    ("Env variable", "if set, only that"), ("Beside the program", "a copy"), ("Nearby projects", "build folders, 6 up"),
    ("Documents", "project folders"), ("Bare file name", "the system's search"),
], tradeoff="The search is narrow on purpose, because loading a library runs its code.",
   files=["src/lib.rs"], symbols=["candidates", "first_that_loads", "MAX_UP", "Roots"])

part("vexlo-menu", "vexlo/apps/menu", "Lo menu")
graph("10-how", "One window, two tools", [
    N("menu", 0, 1, "Menu screen", "choose a tool", kind="client"),
    N("be", 1, 0, "Backend", "libraries, regions"),
    N("open", 1, 1, "open()", "kept once opened", kind="focus"),
    N("c", 2, 0, "Countant", "F2"),
    N("w", 2, 2, "Wakebouy", "F3"),
], [E("menu", "be"), E("menu", "open"), E("open", "c"), E("open", "w")],
   tradeoff="An opened tool stays in memory when you leave it, so Wakebouy's log survives the trip to the menu.",
   files=["src/lib.rs", "src/real.rs", "src/main.rs"], symbols=["Backend", "Child", "open", "show_menu"], gap_x=90)

for key, folder, title in [("vexlo-gridlab", "vexlo/apps/gridlab", "GridLab"), ("vexlo-inputlab", "vexlo/apps/inputlab", "InputLab"),
                           ("vexlo-spritelab", "vexlo/apps/spritelab", "SpriteLab"), ("vexlo-textlab", "vexlo/apps/textlab", "TextLab")]:
    part(key, folder, title)

part("vexlo-gridlab", "vexlo/apps/gridlab", "GridLab")
graph("10-how", "Does a drawn pixel land on its cell?", [
    N("g", 0, 0, "Text grid", "drawn by Ratatui"),
    N("o", 0, 2, "Outline, rulers", "drawn by the overlay"),
    N("c", 1, 1, "Overlay::cells", "cell to pixels", kind="focus"),
    N("eye", 2, 1, "You compare", "drift means a bug", kind="client"),
], [E("c", "o"), E("g", "eye"), E("o", "eye")],
   tradeoff="The check is by eye, which shows drift a headless test might not.",
   files=["src/lib.rs"], symbols=["cells"], solid="Feeds", gap_x=90)

part("vexlo-inputlab", "vexlo/apps/inputlab", "InputLab")
graph("10-how", "What did the window actually send?", [
    N("s", 0, 1, "Window shell", "keys, pointer, touch"),
    N("k", 1, 0, "key()", "keys"),
    N("e", 1, 1, "event()", "pointer on a region"),
    N("i", 1, 2, "input()", "the full stream"),
    N("log", 2, 1, "Event log", "on screen", kind="focus"),
], [E("s", "k"), E("s", "e"), E("s", "i"), E("k", "log"), E("e", "log"), E("i", "log")],
   tradeoff="It shows what arrives, not what a platform never sends.",
   files=["src/lib.rs"], symbols=["key", "event", "input"], gap_x=90)

part("vexlo-spritelab", "vexlo/apps/spritelab", "SpriteLab")
modules("10-pages", "Four pages that exercise the overlay", [
    ("Pages", [("1 Pictures", "stretch, tint, a failing load"), ("2 Shapes", "rounded fills, alpha, order"),
               ("3 Motion", "driven by the frame clock"), ("4 Stress", "add 100 sprites at a time")]),
], tradeoff="A test app for looking at, so most faults are found by eye.",
   files=["src/lib.rs"], symbols=["picture"])

part("vexlo-textlab", "vexlo/apps/textlab", "TextLab")
modules("10-pages", "Four pages that exercise text", [
    ("Pages", [("1 Styles", "bold, italic, reverse"), ("2 Colors", "16, 256 and truecolor"),
               ("3 Unicode", "box drawing, CJK, emoji"), ("4 Overlay text", "free pixel sizes")]),
], tradeoff="A box, a gap or a wrong width here points at a font or width bug.",
   files=["src/lib.rs"], symbols=["Overlay"])
