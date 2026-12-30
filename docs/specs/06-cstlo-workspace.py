part("cstlo", "cstlo", "cstlo: the workspace", "How the crates under cstlo/ depend on each other.")

graph("01-crates", "Crates and what they build on", [
    N("fps", 0, 0, "cstlo-fps", "First-person demo", shadow=True),
    N("tps", 1, 0, "cstlo-tps", "Third-person arena", shadow=True),
    N("ring", 2, 0, "cstlo-ring", "Ember Ring", shadow=True),
    N("build", 3, 0, "cstlo-build", "Finds levels"),
    N("air", 0, 1, "cstlo-air", "Dogfight", shadow=True),
    N("cstlo", 1.5, 1.5, "cstlo", "The engine", kind="focus"),
    N("rpg", 3, 1, "cstlo-rpg", "Lantern Quay", shadow=True),
    N("sm", 0, 2.5, "sprite-maker", ".cspr editor", shadow=True),
    N("prism", 3, 2.5, "cstlo-prism", "3D branch"),
    N("audio", 1.5, 3.5, "cstlo-audio", "Music and sound"),
    N("bevy", 0, 4.5, "audio-bevy", "For Bevy"),
    N("clap", 1.5, 4.5, "audio-clap", "CLAP and VST3", shadow=True),
    N("wasm", 3, 4.5, "audio-wasm", "For browsers"),
], [
    E("fps", "cstlo"), E("tps", "cstlo"), E("ring", "cstlo"), E("air", "cstlo"), E("rpg", "cstlo"),
    E("sm", "cstlo"), E("prism", "cstlo"), E("bevy", "audio"), E("clap", "audio"), E("wasm", "audio"),
], tradeoff="The audio crates share nothing with the engine, so either half can be used alone.",
   files=["*/Cargo.toml"], solid="Depends on",
   note="cstlo-fps, cstlo-tps and cstlo-ring also use cstlo-build at build time.")
