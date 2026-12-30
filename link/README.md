# lo-link

Lets another program live beside lo-suite's pets and widgets: a companion built with [Tauri](https://tauri.app), or
anything written in Rust. The programs share one small text file (`bus.log` in the suite's config folder), so there
is no server, port or start order. This crate has no dependencies.

Three ways to bring a Tauri companion together with lo-suite:

| | What you get | How |
|---|---|---|
| **Side by side** | Your app keeps its own window and art. It hears timers, alarms, focus sessions, music and "Quit all"; pets visit it and say hello; it can make them speak. | This crate |
| **Translation layer** | The same, without learning the board's words: messages arrive in your page as events, and you answer with three calls. | `tauri-example/src-tauri/src/lo_suite.rs` and `tauri-example/ui/lo-suite.js` |
| **Bring the pet over** | Its sprite sheet on a lo-suite pet, with all of the pet's behaviour. None of your app's code runs. | `cstlo-companion-vexlo --sprites <folder or json>` (see `vexlo/README.md`) |

lo-suite does not run a Tauri app's web page inside itself.

## Add it to your app

1. In `src-tauri/Cargo.toml`: `lo-link = { path = "<lo-suite>/link" }`
2. Copy `lo_suite.rs` into `src-tauri/src/` and add the calls marked 1 and 2 in the sample's `main.rs`.
3. Copy `lo-suite.js` into your page, set `"withGlobalTauri": true`, and:

```js
loSuite.on('timer-done', () => cheer());
loSuite.on('music', (m) => (m.on ? dance() : stop()));
loSuite.say('Hello from my app');        // the pets show it
loSuite.at('Pixel', windowX, false);     // every 2 s, so the pets can come over
```

Events: `timer-done`, `alarm`, `focus-start`, `focus-pause`, `focus-done`, `break-start`, `break-over`, `music`
(`on`), `pet-at` (`name`, `x`, `on` = asleep), `hello` and `tag` (`name` = from, `to`), `quit-all` (the sample
closes).

Without Tauri, `Listener::open()`, `poll()`, `Message::event()`, `say`, `at` and `hello` do the same from Rust.

## The sample

```sh
cd link/tauri-example/src-tauri
cargo run --release
```

On Linux, Tauri needs the WebKitGTK development packages; see its own setup guide. Built and run on Linux on a
virtual screen only: not on Windows or macOS. A see-through window on macOS also needs Tauri's
`macOSPrivateApi` setting.

## Limits

- Any program running as you can write to the board. Treat what you hear as news, not as an order to do anything
  that matters. lo-suite's pets never run a command because of it.
- Messages are one line of up to 200 characters and only reach programs that are running.
