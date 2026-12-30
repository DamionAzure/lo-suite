part("vexlo", "vexlo", "vexlo: the window library")

graph("10-context", "An app, the shell and two renderers", [
    N("app", 0, 1, "Your app", "implements App", kind="client"),
    N("shell", 1, 1, "Desktop shell", "one winit window", kind="focus"),
    N("os", 2, 0, "Operating system", "events, window", kind="external"),
    N("gpu", 2, 1, "GPU renderer", "vendored ratatui-wgpu"),
    N("cpu", 2, 2, "CPU renderer", "softbuffer or layered"),
], [E("shell", "app", "events, ui()"), E("os", "shell", "events"), E("shell", "gpu", "draw"),
    E("shell", "cpu", "or draw")],
   tradeoff="An app never touches windowing, so anything the shell does not offer through App is out of reach.",
   files=["src/app.rs", "src/shell.rs", "src/cpu/mod.rs"], symbols=["App", "CpuRenderer", "render_frame"])

flow("11-frame", "One frame", [
    ("Measure dt", "since last frame"), ("Window info", "position, screen"), ("Held input", "repeats"),
    ("app.tick", "advance time"), ("app.ui", "cells and overlay"), ("Caret", "if the app has one"),
    ("Draw", "GPU, or CPU canvas"), ("App requests", "window commands"), ("Next frame", "CPU is paced"),
], tradeoff="The GPU path redraws continuously, which is simple and costs battery while nothing changes.",
   files=["src/shell.rs", "src/app.rs"], symbols=["frame", "tick", "render_frame", "CPU_FRAME", "flush_app_requests"])

graph("12-input", "Where pointer and keys go", [
    N("win", 0, 0.5, "winit event", kind="external"),
    N("track", 1, 0, "Input tracker", "every button, scroll"),
    N("ptr", 1, 1, "Pointer", "left button, regions"),
    N("in", 2, 0, "app.input", "raw Input"),
    N("ev", 2, 1, "app.event", "UiEvent, clicks"),
], [E("win", "track"), E("win", "ptr"), E("track", "in"), E("ptr", "ev")],
   tradeoff="Two paths let simple apps handle clicks only; an app that wants both must not count a click twice.",
   files=["src/shell.rs", "src/input.rs"], symbols=["button_down", "button_up", "dispatch"])

sequence("13-bus", "The message board", ["Sender", "bus.log", "Listener"], [
    ("Listener", "bus.log", "open: note where the file ends"),
    ("Sender", "Sender", "bad kind? send nothing"),
    ("Sender", "bus.log", "over 64 KB? remove, start afresh"),
    ("Sender", "bus.log", "append one line"),
    ("Listener", "bus.log", "poll from last offset"),
    ("bus.log", "Listener", "new whole lines", True),
], tradeoff="A text file needs no server or sockets, but a message is only seen when someone polls, and old ones are lost.",
   files=["src/bus.rs"], symbols=["MAX_FILE", "MAX_TEXT", "Listener", "poll", "send"], dashed="Returned data")


part("link", "link", "link: join the message board")

graph("10-tauri", "A Tauri pet beside lo-suite", [
    N("page", 0, 0, "Web page", "pet.js, lo-suite.js", kind="client"),
    N("rust", 1, 0, "lo_suite.rs", "translation layer", kind="focus"),
    N("link", 2, 0, "lo-link", "this crate"),
    N("log", 3, 0, "bus.log", "config folder", kind="data", cylinder=True),
    N("suite", 3, 1, "lo-suite", "pets and widgets"),
], [E("page", "rust", "lo_say, lo_at"), E("rust", "link", "send, poll"), E("link", "log"),
    E("suite", "log", "read, write"), E("rust", "page", "lo-suite event", True)],
   tradeoff="The page never touches files; anything new it should hear has to pass through the translation layer.",
   files=["tauri-example/src-tauri/src/lo_suite.rs", "tauri-example/ui/*.js", "src/lib.rs"],
   symbols=["lo_say", "lo_at", "lo_hello", "listen", "Listener"], dashed="Event, later")

table("11-events", "Board lines and what they become", ["Event"], [
    (kind, [event]) for kind, event in [
        ("timer-done", "TimerDone"), ("alarm", "Alarm"), ("focus-start", "FocusStarted"),
        ("focus-pause", "FocusPaused"), ("focus-done", "FocusDone"), ("break-start", "BreakStarted"),
        ("break-over", "BreakOver"), ("music-on / music-off", "Music"), ("quit-all", "QuitAll"),
        ("pet-at", "PetAt")]
], corner="kind", tradeoff="Unknown kinds arrive as Other, so a newer suite does not break an older pet.",
   files=["src/lib.rs"], symbols=["TimerDone", "FocusStarted", "BreakOver", "PetAt", "QuitAll", "Other"])


part("stolo", "stolo", "Stolo: the store")

flow("10-set", "Saving a value", [
    ("set(key, value)", "on an Area"), ("Check quota", "16 MiB by default"), ("Update memory", "order is kept"),
    ("Encode", "the whole area"), ("Write temp file", ".stolo.tmp"), ("Rename", "over the old file"),
], tradeoff="Rewriting the whole area each time cannot leave half a save, and gets slower as an area grows.",
   files=["src/lib.rs"], symbols=["set", "DEFAULT_QUOTA", "encode", "save", "rename"])

graph("11-load", "Opening an area", [
    N("start", 0, 1, "area(name)", round_=True),
    N("none", 1, 0, "No file", "starts empty", round_=True),
    N("ok", 1, 1, "Decodes", "entries loaded", round_=True),
    N("bad", 1, 2, "Unreadable", "moved to .bad", kind="focus", round_=True),
], [E("start", "none"), E("start", "ok"), E("start", "bad")],
   tradeoff="A damaged file never blocks the program, but its data stays aside until someone looks.",
   files=["src/lib.rs"], symbols=["load", "decode", "from_entries"], solid="Outcome", gap_x=90)


part("texlo", "texlo", "texlo: how the crates fit")

graph("10-runtime", "What runs, and who talks to whom", [
    N("user", 0, 0.5, "You", "in a terminal", kind="client"),
    N("host", 1, 0, "texlo host", "hub and launcher", kind="focus", shadow=True),
    N("tui", 1, 1, "Shell instance", "texlo-ui", shadow=True),
    N("reg", 2, 0, "Registry", "files per key", kind="data", cylinder=True),
    N("plug", 2, 1, "Native plugin", "own process", shadow=True),
], [E("user", "tui"), E("tui", "host", "socket"), E("host", "reg", "get, set"), E("plug", "host", "socket"),
    E("host", "plug", "starts", True)],
   tradeoff="Everything goes through the hub, so plugins need not know each other and the hub is the one point of failure.",
   files=["crates/texlo/src/main.rs", "crates/texlo-core/src/hub.rs", "crates/texlo-core/src/endpoint.rs"],
   symbols=["Hub", "Store", "serve"], dashed="Starts a process", gap_x=120)

sequence("11-set", "Setting a key", ["Writer", "Hub", "Store", "Subscribers"], [
    ("Subscribers", "Hub", "Subscribe(prefix)"),
    ("Writer", "Hub", "Set(key, value, expected rev)"),
    ("Hub", "Store", "set"),
    ("Store", "Hub", "new rev, or conflict"),
    ("Hub", "Writer", "Value(rev) or Conflict", True),
    ("Hub", "Subscribers", "Changed, if prefix matches", True),
], tradeoff="The writer is not sent its own change, and a client that stops reading loses replies instead of stalling the hub.",
   files=["crates/texlo-core/src/hub.rs"], symbols=["apply", "Subscribe", "Changed", "Conflict", "try_send"],
   dashed="Sent without waiting")

table("12-wire", "The 64-byte header", ["Bytes", "Meaning"], [
    ("magic", ["0-3", "TXLO"]), ("version", ["4", "1"]), ("kind", ["5", "message type"]),
    ("flags", ["6-7", "rev, value, recursive"]), ("req", ["8-15", "request id"]), ("rev", ["16-23", "revision"]),
    ("instance", ["24-31", "who wrote"]), ("key_len", ["32-35", "at most 4 KiB"]),
    ("value_len", ["36-39", "at most 16 MiB"]), ("codec", ["40", "how to read value"]),
    ("reserved", ["41-63", "zero"])],
    corner="Field", tradeoff="A fixed header lets the hub route without reading values; 23 bytes are spent on room to grow.",
    files=["crates/texlo-core/src/wire.rs"], symbols=["HEADER_LEN", "MAGIC", "MAX_KEY", "MAX_VALUE", "Header"])

graph("13-registry", "Where a key is kept", [
    N("key", 0, 0.5, "key", "x/plugin/a/b", kind="client"),
    N("q", 1, 0.5, "Saved key?", "under x/, not live/"),
    N("disk", 2, 0, "A .txv file", "folders follow key", kind="data", cylinder=True),
    N("mem", 2, 1, "Memory only", "gone on exit"),
], [E("key", "q"), E("q", "disk", "yes"), E("q", "mem", "no")],
   tradeoff="One file per key is easy to inspect and back up, and costs a disk block even for tiny values.",
   files=["crates/texlo-reg/src/lib.rs"], symbols=["Store", "write_atomic", "is_saved_key", "relative_path"])

graph("14-plugin", "A plugin's life", [
    N("start", 0, 0, "Starting", round_=True),
    N("run", 1, 0, "Running", round_=True, kind="focus"),
    N("back", 1, 1, "Backoff", "delay doubles", round_=True),
    N("exit", 2, 0, "Exited", "no restart", round_=True),
    N("fail", 2, 1, "Failed", "crash loop", round_=True),
    N("stop", 0, 1, "Stopped", "asked to stop", round_=True),
], [E("start", "run", "spawned"), E("run", "exit", "done"), E("run", "back", "restart"),
    E("back", "start"), E("run", "stop", "stop"), E("back", "fail", "too fast")],
   tradeoff="Giving up after several quick exits protects the machine, and a plugin then needs a manual start.",
   files=["crates/texlo-x/src/launcher.rs"], symbols=["supervise", "Backoff", "max_fast_crashes", "RestartPolicy"],
   solid="Changes to", gap_x=110)

flow("15-shell", "A line typed in the shell", [
    ("Enter", "a line"), ("Split words", "quotes kept"), ("Built-in?", "data, export, import"),
    ("Plugin command", "<name> <command>"), ("Sent as a message", "never blocks"), ("Answer arrives", "as a hub message"),
], tradeoff="The screen never freezes on a slow plugin, so each request needs its own timeout.",
   files=["crates/texlo-ui/src/shell.rs"], symbols=["submit", "split_quoted", "dispatch", "on_message", "with_timeout"])
