# cstlo-audio-wasm

The cstlo-audio engine compiled to WebAssembly (about 190 KB), with an AudioWorklet player, so the same music and
sound effects play in a browser.

```
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/cstlo_audio_wasm.wasm web/
cd web && python3 -m http.server 8000        # then open http://localhost:8000 and press Start
```

A built `web/cstlo_audio_wasm.wasm` is included, so the demo page works without building anything.

```js
import { LoAudio } from './lo-audio.js';
const music = await LoAudio.start();        // call from a click: browsers only allow sound after a user gesture
music.play('explore'); music.intensity(0.7); music.stinger('win'); music.sfx('hit');
music.loadScore(textOfAScore);              // your own scores, in the text format (no stem files in the browser)
```

How it works: `src/lib.rs` exposes the engine through a plain C interface (no wasm-bindgen). `web/engine.mjs` wraps
that in JavaScript and runs anywhere WebAssembly does. `web/worklet.js` runs it on the audio thread and fills each
128-frame block; `web/lo-audio.js` is the main-thread side. Everything the engine does is counted in frames, so the
sound is identical however the browser cuts its blocks.

## What was checked

- `cargo test --lib` (native): the C interface drives an engine like the Rust one.
- `node web/test.mjs web/cstlo_audio_wasm.wasm reference.f32`: runs the real `.wasm` in Node, renders two seconds of
  `explore` in 128-frame blocks and compares with the native engine (the largest difference was 2e-7), then checks
  effects, stingers, error messages, and a score containing non-ASCII text.
- `node web/browser-test.mjs` (needs the `playwright` package and Chromium): loads the page code in headless
  Chromium and renders three seconds through the real AudioWorklet in an `OfflineAudioContext`; it produced sound
  (peak 0.21).

Not checked: playing through a real browser's speakers, Firefox and Safari, and phones. The first sound can take a
second or two after Start, while the built-in sounds are synthesized in the worklet.
