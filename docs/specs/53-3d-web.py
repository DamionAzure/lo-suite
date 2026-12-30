part("cstlo-prism", "cstlo/cstlo-prism", "cstlo-prism: the 3D branch")

flow("10-render", "One rendered frame", [
    ("Build triangles", "transform, clip"), ("Order", "solid, then see-through far first"),
    ("Shadow maps", "per light"), ("Fill in bands", "one thread each"), ("Occlusion, bloom", "if switched on"),
    ("Gizmos", "debug lines"), ("Average down", "supersampling"),
], per_row=4, focus=3, tradeoff="Bands use up to eight cores without locks; one busy band can hold the others up.",
   files=["src/raster.rs", "src/shadow.rs", "src/post.rs"],
   symbols=["render_inner", "fill_band", "apply_ssao", "apply_bloom", "draw_gizmos", "supersample"])

graph("11-load", "What a Scene is made from", [
    N("model", 0, 0, "Model files", "glTF, GLB, OBJ", kind="data"),
    N("text", 0, 1, "Scene file", "one line each", kind="data"),
    N("code", 0, 2, "Code", "mesh, terrain, procgen"),
    N("scene", 1, 1, "Scene", "meshes, nodes, lights", kind="focus"),
    N("anim", 1, 2.3, "Rig and clips", "bend skinned meshes"),
    N("r", 2, 1, "Renderer"),
], [E("model", "scene"), E("text", "scene"), E("code", "scene"), E("anim", "scene"), E("scene", "r")],
   tradeoff="Everything becomes the same Scene, so the renderer never learns where content came from.",
   files=["src/model.rs", "src/scenefile.rs", "src/scene.rs", "src/anim.rs", "src/mesh.rs", "src/terrain.rs",
          "src/procgen.rs"], symbols=["Model", "Scene", "load"], solid="Becomes")

flow("12-stream", "Streaming the endless block world", [
    ("Where am I?", "current column"), ("Want nearby", "nearest first"), ("Generate", "seed gives the chunk"),
    ("Collect", "from worker threads"), ("Mesh", "into the Scene"), ("Unload far", "edits are remembered"),
], tradeoff="A chunk is a pure function of the seed, so only your edits need keeping.",
   files=["src/voxel_stream.rs"], symbols=["Gen", "Chunk", "ChunkedWorld", "Streamer", "update", "gen_budget", "unload"])

graph("13-tactics", "Explore and battle share one map", [
    N("ex", 0, 0, "Explore", "walk anywhere in range", round_=True),
    N("bat", 1, 0, "Battle", "take turns by side", round_=True, kind="focus"),
    N("win", 2, 0, "Battle over", round_=True),
], [E("ex", "bat", "enemy sees you"), E("bat", "win", "none left"), E("win", "ex")],
   tradeoff="With no separate arena, terrain and sight lines matter in both modes and a unit can walk away.",
   files=["src/tactics.rs", "src/hex.rs"], symbols=["Mode", "Explore", "Battle", "EXPLORE_BUDGET", "line_of_sight", "aggro"],
   solid="Changes to", gap_x=140)

graph("14-ecs", "The entity system sits beside the scene", [
    N("sys", 0, 0, "Schedule", "runs systems"), N("w", 1, 0, "ECS World", "components", kind="focus"),
    N("sync", 2, 0, "sync_scene", "copies positions"), N("scene", 3, 0, "Scene", "drawn"),
], [E("sys", "w"), E("sync", "w", "reads"), E("sync", "scene", "writes")],
   tradeoff="Renderer and physics need not know the ECS, and positions live in two places until synced.",
   files=["src/ecs.rs"], symbols=["Schedule", "World", "sync_scene", "SceneNode"], gap_x=80)

flow("15-walk", "Walking on solid meshes", [
    ("wish, jump", "from input"), ("Walker::step", "a body of spheres"), ("TriGrid", "nearby triangles"),
    ("Slide", "walls, floors, ramps"),
], per_row=4, tradeoff="A grid of triangles finds neighbours quickly and has to be kept up to date when meshes change.",
   files=["src/physics.rs"], symbols=["Walker", "TriGrid", "Ray", "Hit", "step"])


part("weblo", "weblo", "Weblo: the web engine")

flow("10-pipeline", "From source to computed styles", [
    ("HTML text", "and CSS text"), ("Tokenize HTML", "tags, text"), ("Build the tree", "forgiving, like browsers"),
    ("Parse CSS", "components, then rules"), ("Cascade", "specificity, layers"), ("ComputedStyle", "per element"),
], tradeoff="Weblo stops at styles: layout and drawing belong to whoever uses it.",
   files=["src/html/tokenizer.rs", "src/html/tree.rs", "src/css/*.rs", "src/style.rs", "src/dom.rs"],
   symbols=["Document", "parse_stylesheet", "Cascade", "ComputedStyle", "compute_all"])

graph("11-cascade", "What the cascade weighs", [
    N("ua", 0, 0, "User-agent CSS", kind="data"), N("page", 0, 1, "Page CSS", "and style=\"\"", kind="data"),
    N("env", 0, 2, "MediaEnv", "for @media", kind="data"),
    N("c", 1, 1, "Cascade", "origin, !important,", "layer, specificity", kind="focus"),
    N("in", 2, 1, "Inherit, var()", "with fallbacks"), N("out", 3, 1, "StyleMap"),
], [E("ua", "c"), E("page", "c"), E("env", "c"), E("c", "in"), E("in", "out")],
   tradeoff="calc(), most shorthands and animations are not evaluated, so pages that rely on them look different.",
   files=["src/style.rs"], symbols=["Origin", "MediaEnv", "Cascade", "StyleMap", "media_matches"], solid="Feeds")

flow("12-selector", "Does a selector match?", [
    ("Last compound", "against the element"), ("Combinator", "walk up or back"), ("Next compound", "right to left"),
    ("All matched", "rule applies"),
], per_row=4, tradeoff="Right to left rejects most elements at the first step.",
   files=["src/css/matching.rs", "src/css/selector.rs"], symbols=["matches"])


part("weblo-js", "weblo-js", "weblo-js: scripts for Weblo")

sequence("10-bridge", "A script changes the page", ["Caller", "JsPage", "dom.js", "Document"], [
    ("Caller", "JsPage", "load(html)"),
    ("JsPage", "dom.js", "run shim, then page scripts"),
    ("Caller", "JsPage", "click / advance(ms)"),
    ("JsPage", "dom.js", "events and due timers"),
    ("dom.js", "Document", "__h calls with node ids"),
    ("Caller", "JsPage", "version(): did it change?"),
], tradeoff="Timers only fire when the caller advances them, which is repeatable and needs a driving loop.",
   files=["src/lib.rs", "src/dom.js"], symbols=["JsPage", "advance", "click", "version", "__h"])


part("vexlo-weblo-view", "vexlo/apps/weblo-view", "weblo-view: Weblo in a window")

flow("10-pipeline", "From page to pixels", [
    ("Weblo", "DOM and styles"), ("css.rs", "styles to inputs"), ("taffy tree", "layout.rs"),
    ("Inline text", "lines inside boxes"), ("Paint list", "plain commands"), ("Vexlo overlay", "drawn"),
], tradeoff="Taffy lays out boxes but not text, so inline formatting is done here and is deliberately small.",
   files=["src/css.rs", "src/layout.rs", "src/inline.rs", "src/paint.rs", "src/lib.rs"],
   symbols=["relayout", "taffy", "WebView"])

graph("11-events", "A tap, and what follows", [
    N("tap", 0, 1, "Tap or key", kind="client"),
    N("view", 1, 1, "WebView", kind="focus"),
    N("nav", 2, 0, "History", "links, back"),
    N("form", 2, 1, "Forms", "typing, choosing"),
    N("js", 2, 2, "JsPage", "if scripts are on"),
    N("save", 3, 2, "Stolo area", "localStorage", kind="data"),
], [E("tap", "view"), E("view", "nav"), E("view", "form"), E("view", "js"), E("js", "save")],
   tradeoff="A change to the document triggers a new layout, which is simple and grows with the page.",
   files=["src/lib.rs", "src/nav.rs", "src/forms.rs", "src/select.rs"],
   symbols=["History", "JsPage", "storage", "Selection", "persist"])


part("loandash", "loandash", "loandash: loan risk dashboard")

sequence("10-run", "Opening a file", ["Window", "Thread", "analyze.py", "model.py"], [
    ("Window", "Thread", "a CSV path", True),
    ("Thread", "analyze.py", "run python"),
    ("analyze.py", "analyze.py", "clean, then SQL in memory"),
    ("analyze.py", "model.py", "train or score"),
    ("analyze.py", "Thread", "JSON on stdout"),
    ("Thread", "Window", "result on a channel", True),
], tradeoff="The window stays responsive, and the only contract between the two languages is the JSON.",
   files=["src/main.rs", "analyze.py", "model.py"], symbols=["run_python", "analyze", "train", "score"],
   dashed="Does not wait")

graph("11-paths", "Two kinds of input file", [
    N("csv", 0, 0.5, "A CSV", kind="data"),
    N("q", 1, 0.5, "Has outcomes?"),
    N("an", 2, 0, "Analyse", "three questions, bands"),
    N("sc", 2, 1, "Score", "learns from", "cs-training.csv", kind="focus"),
    N("out", 3, 1, "-scored.csv", "beside the input", kind="data"),
], [E("csv", "q"), E("q", "an", "yes"), E("q", "sc", "no"), E("sc", "out")],
   tradeoff="Scoring needs the training file in the same folder, and its rates are predictions, not results.",
   files=["analyze.py"], symbols=["score_file", "QUESTIONS", "sqlite3", "defaulted"], gap_x=90)
