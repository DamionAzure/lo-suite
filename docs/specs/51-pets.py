part("vexlo-companion", "vexlo/apps/cstlo", "The companion and game windows")

flow("10-tick", "One tick of a pet", [
    ("Hear the board", "timer, music, pets"), ("Care", "needs change"), ("Remark", "busy CPU, full memory"),
    ("Save", "every 5 s"), ("Commands, AI", "collect answers"), ("Games, friends", "step_game, social"),
    ("pet.step", "walk, hop, sleep"), ("Move window", "if it moved"),
], per_row=4, tradeoff="Everything happens on one thread, so slow work (commands, AI) has to run elsewhere and be polled.",
   files=["src/companion.rs"], symbols=["tick", "step_care", "step_game", "step_social", "answered"])

graph("11-state", "What the body is doing", [
    N("idle", 1, 1, "Idle", round_=True, kind="focus"),
    N("walk", 0, 0, "Walk", "left or right", round_=True),
    N("sleep", 2, 0, "Sleep", round_=True),
    N("hop", 0, 2, "Hop", "a little jump", round_=True),
    N("held", 1, 2.6, "Held", "carried", round_=True),
    N("fall", 2, 2, "Fall", "let go high up", round_=True),
], [E("idle", "walk"), E("idle", "sleep"), E("idle", "hop", "poked"), E("idle", "held", "picked up"),
    E("held", "fall", "dropped"), E("fall", "idle", "lands"),
    E("walk", "idle", "arrives"), E("sleep", "idle", "wakes"), E("hop", "idle")],
   tradeoff="One state at a time keeps animation simple; tricks and games have to be layered on top of it.",
   files=["src/companion.rs"], symbols=["State", "Idle", "Walk", "Sleep", "Hop", "Held", "Fall"],
   solid="Changes to", gap_x=110, gap_y=90)

flow("12-typed", "What you type to a pet", [
    ("Enter", "in the pet's window"), ("Pending question?", "yes or no first"), ("A trick word?", "tricks::parse"),
    ("A listed command?", "commands.txt"), ("AI switched on?", "ask it"), ("Otherwise", "I don't know that one"),
], focus=0, tradeoff="Commands only start from the pet's own window, so no file or board message can trigger one.",
   files=["src/companion.rs", "src/tricks.rs", "src/commands.rs"], symbols=["submit", "confirmation", "parse", "Asked"])

graph("13-commands", "Which commands may run", [
    N("typed", 0, 1, "Typed words", kind="client"),
    N("book", 1, 1, "Book::read", "commands.txt", kind="focus"),
    N("run", 2, 0, "Listed command", "through a shell"),
    N("open", 2, 1, "Just open", "web, folder, file, app"),
    N("no", 2, 2, "Refused", "says why"),
], [E("typed", "book"), E("book", "run", "listed"), E("book", "open", "allow-open"), E("book", "no", "unsafe")],
   tradeoff="Only listed lines reach a shell; opening is limited by kind of target, which refuses some harmless files too.",
   files=["src/commands.rs"], symbols=["Book", "Refused", "allow_open", "Target"], solid="Leads to", gap_x=110)

sequence("14-ai", "Asking the AI", ["You", "Pet", "curl", "AI service"], [
    ("You", "Pet", "a question"),
    ("Pet", "curl", "request, key on stdin", True),
    ("curl", "AI service", "HTTPS"),
    ("AI service", "curl", "reply"),
    ("curl", "Pet", "picked up by a later tick", True),
    ("Pet", "You", "says it"),
    ("Pet", "You", "a RUN: line? asks first"),
    ("You", "Pet", "yes"),
    ("Pet", "Pet", "runs it, if the Book allows"),
], tradeoff="The AI can only suggest what the Book already allows, and every suggestion waits for your yes.",
   files=["src/ai.rs", "src/companion.rs"], symbols=["split_run", "ask", "answered", "ASK_WAITS", "poll"],
   dashed="Not waited for", focus="Pet")

graph("15-care", "Moods come from three needs", [
    N("full", 0, 0, "full", "0 to 100", kind="data"), N("energy", 0, 1, "energy", "0 to 100", kind="data"),
    N("happy", 0, 2, "happy", "0 to 100", kind="data"),
    N("mood", 1, 1, "mood()", "first rule wins", kind="focus"),
    N("h", 2, 0, "Hungry", "full below 30"), N("t", 2, 1, "Tired", "energy below 25"),
    N("l", 2, 2, "Lonely", "happy below 30"), N("j", 2, 3, "Happy", "all three high"),
    N("c", 2, 4, "Content", "otherwise"),
], [E("full", "mood"), E("energy", "mood"), E("happy", "mood"), E("mood", "h"), E("mood", "t"), E("mood", "l"),
    E("mood", "j"), E("mood", "c")],
   tradeoff="Nothing falls below 10 and time away counts for two days at most: gentle, and with little at stake.",
   files=["src/care.rs"], symbols=["Care", "FLOOR", "mood", "feed", "stroke", "away"], solid="Feeds")

modules("16-games", "Three mini games", [("play.rs holds the rules", [
    ("Catch", "toss a ball", "caught or missed"), ("Chase", "runs after the pointer", "20 s at most"),
    ("Hide", "counts 3 s, then hides", "gives up after 33 s")])],
    tradeoff="The rules have no window in them, so they are tested alone and drawn separately by the companion.",
    files=["src/play.rs", "src/companion.rs"], symbols=["Catch", "Chase", "Hide", "CHASE_SECONDS", "GIVE_UP_SECONDS"])

sequence("17-friends", "Pets noticing each other", ["Pet A", "bus.log", "Pet B"], [
    ("Pet A", "bus.log", "pet-at: name, x, asleep"),
    ("bus.log", "Pet B", "read on B's next tick", True),
    ("Pet B", "Pet B", "decide: greet, visit, nap, tag"),
    ("Pet B", "bus.log", "pet-hello or pet-tag"),
    ("bus.log", "Pet A", "read on A's next tick", True),
], tradeoff="Pets need no connection to each other, so they react a moment late.",
   files=["src/social.rs"], symbols=["AT", "HELLO", "TAG", "Plan", "decide", "heard_at"], dashed="Read later")

graph("18-costume", "How a pet is drawn", [
    N("pet", 0, 1, "Pet", "behaviour only", kind="focus"),
    N("own", 1, 0, "Own shapes", "pet_look.rs"),
    N("model", 1, 1, "Model pet", ".glb or .gltf"),
    N("sprite", 1, 2, "Sprite pet", "Codex or WindowPet"),
    N("win", 2, 1, "See-through window"),
], [E("pet", "own"), E("pet", "model"), E("pet", "sprite"), E("own", "win"), E("model", "win"), E("sprite", "win")],
   tradeoff="Behaviour never knows its costume, so a costume cannot add moves of its own.",
   files=["src/companion.rs", "src/model_pet.rs", "src/sprite_pet.rs", "src/pet_look.rs"],
   symbols=["Costume", "ModelPet", "SpritePet", "Look"], solid="Drawn as")


part("vexlo-widgets", "vexlo/apps/widgets", "The desktop widgets")

graph("10-frame", "One frame, many bodies", [
    N("shell", 0, 1.5, "Vexlo shell", kind="external"),
    N("app", 1, 1.5, "WidgetApp", "window, menu, tray", "position, board", kind="focus"),
    N("clock", 2, 0, "Clock"), N("timer", 2, 1, "Timer"), N("meters", 2, 2, "Meters"),
    N("music", 2, 3, "Music"), N("case", 2, 4, "Jewel case"),
], [E("shell", "app", "App"), E("app", "clock"), E("app", "timer"), E("app", "meters", "Body"), E("app", "music"),
    E("app", "case")],
   tradeoff="A widget only draws and answers clicks, so anything the frame does not pass on needs a new Body method.",
   files=["src/frame.rs", "src/clock.rs", "src/timer.rs", "src/meters.rs", "src/music.rs", "src/case.rs"],
   symbols=["WidgetApp", "Body", "Painter", "ClockBody", "TimerBody", "MetersBody", "MusicBody", "CaseBody"], gap_x=110)

graph("11-pomodoro", "The pomodoro cycle", [
    N("focus", 0, 0, "Focus", round_=True, kind="focus"),
    N("short", 1, 0, "Short break", round_=True),
    N("long", 0, 1, "Long break", "every few sessions", round_=True),
], [E("focus", "short", "done"), E("short", "focus", "over"), E("focus", "long"), E("long", "focus")],
   tradeoff="The timer only counts the time it is given, so it is easy to test and keeps no clock of its own.",
   files=["src/timer.rs"], symbols=["Phase", "Short", "Long", "Pomodoro", "tick", "skip"], solid="Changes to",
   gap_x=140, gap_y=110)

sequence("12-timer-pets", "A timer that pets hear", ["You", "Timer", "bus.log", "Pet", "Music"], [
    ("You", "Timer", "start"),
    ("Timer", "bus.log", "focus-start"),
    ("bus.log", "Pet", "goes quiet", True),
    ("bus.log", "Music", "focus track", True),
    ("Timer", "bus.log", "focus-done"),
    ("bus.log", "Pet", "cheers, counts it", True),
], tradeoff="Widgets and pets share only word messages, so either works without the other.",
   files=["src/timer.rs", "src/frame.rs", "src/music.rs"], symbols=["FocusStart", "send", "heard"],
   dashed="Read later")

flow("13-playlist", "Your own music", [
    ("Drop or choose", "files, folders"), ("find()", "walks folders"), ("Natural order", "2 before 10"),
    ("Playlist", "shuffle, repeat"), ("cstlo-audio", "decodes and plays"), ("write_list", "kept for next time"),
], tradeoff="The list is capped at 5000 files, which bounds the walk through a very large folder.",
   files=["src/playlist.rs", "src/music.rs"], symbols=["find", "natural", "Playlist", "write_list", "MOST", "Repeat"])

graph("14-case", "The jewel case controls", [
    N("shut", 0, 0, "Shut", round_=True),
    N("open", 1, 0, "Open and playing", round_=True, kind="focus"),
    N("back", 2, 0, "Turned over", "track list", round_=True),
], [E("shut", "open", "click"), E("open", "shut", "click the disc"), E("open", "back", "hinge"), E("back", "open")],
   tradeoff="With no buttons the object is the player, so each control has to be found by trying it.",
   files=["src/case.rs"], symbols=["DISC", "BOOKLET", "SPINE", "FLIP", "CaseBody"], solid="Changes to", gap_x=140)

flow("15-meters", "Reading the meters", [
    ("Source", "a trait"), ("/proc", "Linux only"), ("Parse", "cpu, memory, load"), ("Compare", "with last sample"),
    ("Draw", "bars and history"),
], tradeoff="Elsewhere than Linux the widget says so instead of showing made-up numbers.",
   files=["src/meters.rs"], symbols=["Source", "ProcSource", "parse_cpu", "cpu_fraction", "spark"])

flow("16-menu", "The right-click menu", [
    ("Right-click", "or long press"), ("Window grows", "to make room"), ("Near an edge?", "grow the other way"),
    ("Pick a row", "mouse or keys"), ("Window shrinks", "back in place"),
], tradeoff="A menu cannot leave its window, so the window itself has to move and resize.",
   files=["src/menu.rs", "src/frame.rs"], symbols=["Menu", "open_menu", "close_menu", "pick"])
