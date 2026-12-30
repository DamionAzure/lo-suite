part("suite", ".", "The whole suite", "How the folders fit together.")

graph("01-folders", "Which folders depend on which", [
    N("woodcut", 0, 0, "woodcut", "voxel/woodcut", shadow=True),
    N("loandash", 1, 0, "loandash", "Loan risk dashboard", shadow=True),
    N("apps", 2, 0, "vexlo apps", "Ten programs", kind="focus", shadow=True),
    N("tauri", 3, 0, "tauri-example", "Sample Tauri pet", shadow=True),
    N("engine", 0, 1, "voxel-engine", "voxel/engine"),
    N("vexlo", 1, 1, "vexlo", "Terminal UI in a window"),
    N("cstlo", 2, 1, "cstlo", "Game and audio crates"),
    N("link", 3, 1, "link", "Message board client"),
    N("wj", 0, 2, "weblo-js", "Scripts for weblo"),
    N("weblo", 1, 2, "weblo", "Web engine"),
    N("stolo", 2, 2, "stolo", "Key-value store", kind="data"),
    N("texlo", 3, 2, "texlo", "Stands alone"),
], [
    E("woodcut", "engine"), E("woodcut", "vexlo"), E("loandash", "vexlo"), E("apps", "vexlo"), E("apps", "cstlo"),
    E("apps", "link", "tests only", True), E("tauri", "link"), E("apps", "weblo"), E("apps", "wj"),
    E("apps", "stolo"), E("wj", "weblo"),
], tradeoff="Path dependencies let folders change together without publishing crates, so the folder layout "
   "has to stay as it is.", files=["vexlo/apps/*/src/lib.rs", "vexlo/apps/*/src/main.rs"],
   solid="Depends on", dashed="Only in tests", note="Offset box: program. Red: most dependencies.")
