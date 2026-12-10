# Stolo

A tiny persistent key-value store shaped like `localStorage`. Std only, no dependencies.

```rust
let stolo = stolo::Stolo::open(stolo::Stolo::default_dir("myapp")); // or Stolo::memory()
let saves = stolo.area("my-game");          // one file per area: <dir>/my-game.stolo
saves.set("slot0", "{\"hp\":10}")?;         // written atomically before it returns
assert_eq!(saves.get("slot0").as_deref(), Some("{\"hp\":10}"));
```

- **Areas** are named, isolated, cheap to clone and `Send + Sync`.
- **Insertion order** is kept (`key(i)`, `keys()`), like a browser's `Storage`.
- **Atomic writes**: temp file + rename, so a crash never leaves a half-written save. A write that fails is rolled back.
- **Damaged files** are moved aside as `.stolo.bad`; the area starts empty instead of failing.
- **Quota** (default 16 MiB per area, `Stolo::with_quota`): `set` returns `Error::Quota`.

Used by `weblo-js` (`JsPage::load_with(html, area)` backs `window.localStorage`) and `weblo-view`
(`--save-dir DIR`, `--no-save`). Expected layout: next to `weblo`, `weblo-js` and `vexlo`.
