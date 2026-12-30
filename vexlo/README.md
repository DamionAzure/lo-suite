# vexlo

Ratatui drawn on the GPU (`ratatui-wgpu` 0.6 + wgpu), plus a pixel-space overlay
layer for what a terminal grid can't do: mixed font sizes, alpha, 0.5-cell offsets,
smooth motion.

Run the desktop demo: `cargo run --release` (press `q` to quit).

## Architecture

### vexlo: how a frame is drawn

![vexlo: how a frame is drawn](docs/diagrams/render.svg)

### vexlo: input and the app loop

![vexlo: input and the app loop](docs/diagrams/events.svg)

### vexlo: GPU or CPU

![vexlo: GPU or CPU](docs/diagrams/renderer-choice.svg)

### vexlo: apps and library

![vexlo: apps and library](docs/diagrams/crates.svg)

### vexlo: the live viewers

![vexlo: the live viewers](docs/diagrams/live-viewers.svg)

### vexlo: weblo-view

![vexlo: weblo-view](docs/diagrams/weblo-view.svg)

## Layout
- `src/overlay.rs` : overlay renderer + `Overlay` API (no windowing code)
- `src/app.rs`     : the `App` trait (ui / event / key / tick / should_quit) + `Config`
- `src/input.rs`   : windowing-agnostic pointer logic (hover/press/drag/click)
- `src/settings.rs`, `src/bus.rs`, `src/autostart.rs`, `src/tray.rs`, `src/desktop.rs` : small std-only helpers for desktop apps (saved settings, a message board between programs, start at login, tray icon, pointer/idle watching)
- `src/shell.rs`   : desktop shell (winit): `shell::run(config, app)`; feature `desktop` (default)
- `src/demo.rs`    : the demo, written as an `App` (no windowing code)
- `src/main.rs`    : `shell::run(config(), Demo::new())` (binary `vexlo-demo`)
- `examples/overlay_test.rs` : headless render (works on a software GPU) to raw RGBA

## Writing an app
```rust
struct MyApp { .. }
impl App for MyApp {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32) { /* ratatui widgets + overlay */ }
    fn event(&mut self, ev: UiEvent) { /* hover / click / drag on ov.hit(..) regions */ }
    fn input(&mut self, input: &Input) {} // everything else: see "Input" below
    fn wants_text_input(&self) -> bool { false } // turns the input method (IME) on
    fn key(&mut self, key: KeyEvent) { /* crossterm KeyEvent, synthesized by the shell */ }
    fn tick(&mut self, dt: f32) {}
    fn paste(&mut self, text: &str) {} // Ctrl+V / Cmd+V / Shift+Insert; use vexlo::app::paste_keys
    fn cursor(&self) -> Option<Cursor> { None } // opt in for a caret: Some(Cursor::at((col, row)))
}
fn main() {
    shell::run(
        Config { title: "my app", regular: FONT, bold: None, font_px: 22,
                 bg: Color::Rgb(0x1E, 0x23, 0x26), fg: Color::White },
        MyApp::new(),
    );
}
```

`Config.bg` / `Config.fg` set the window background and default text color (what `Color::Reset`
cells draw as). `Config::DEFAULT_BG` / `DEFAULT_FG` are white / black, the old behavior. You can also
chain `config().with_bg(Color::Black).with_fg(Color::White)`. Cells with an explicit `.bg(..)` are unaffected.
**Caret:** a window has no system text cursor, so an editor opts in with `App::cursor` returning
`Some(Cursor::at((col, row)))`; `render_frame` paints it over everything else each frame, in the
cell you name, blinking softly (`.steady()` for no blink, `.color([r, g, b, a])` and `.width(px)`
to style it). Returning `None` — the default — draws nothing.
**Paste:** the desktop shell reads the clipboard (`arboard`, text only) on Ctrl+V, Cmd+V, Ctrl+Shift+V or
Shift+Insert and calls `App::paste(text)`. `vexlo::app::paste_keys(text, accept)` turns it into key presses for a
text field (whitespace runs become one space, characters the field would not take are dropped, so pasted text can
never fire a shortcut). Apps that don't override `paste` ignore it. The chord detection, sanitizing and
app behavior are tested; the real clipboard read could not be tried in the headless sandbox.

Apps never touch windowing, so the same app runs on any shell. The library builds without the
desktop shell (`--no-default-features`), which is what an Android or web shell would use.

## Overlay API
Rebuilt every frame, anchored to Ratatui `Rect`s with fractional-cell offsets:

```rust
let mut ov = Overlay::new(&shared, cell_px, FONT);
let o = ov.px(rect, (0.5, 0.5));         // half a cell off the grid
let (w, h) = ov.cells(30.0, 7.0);        // size in cells -> px
ov.fill(o, (w, h), [0.04, 0.05, 0.10, 0.58]);            // RGBA 0..1
ov.frame(o, (w, h), 2.0, [0.35, 0.9, 1.0, 0.95]);
let (_, th) = ov.label((o.0 + 16.0, o.1 + 12.0), "Title", 36.0, [1.0; 4]);
ov.finish();
```
Hooked into ratatui-wgpu through its `PostProcessor` trait: the default processor
draws the cell grid, then the overlay draws alpha-blended sprites on top.

## Hit testing
Register regions while building the frame, then feed pixel positions from any shell:

```rust
ov.hit(BTN, origin, size);                    // later regions sit on top
// in the shell:
if let Some(ev) = pointer.down(&shared, pos) { state.handle(ev); }
// UiEvent: Hover(Option<id>) | Press | Drag | Click(id) | Release
```
`input::px_to_cell` maps a pixel to a Ratatui cell for hit-testing normal widgets by `Rect`.
Desktop mouse and single-finger touch are wired in `main.rs`; the demo has a
hover/click button and a draggable knob. `cargo test` covers the logic headlessly.

## Input

`App::event` carries the left button (or one finger) as before. `App::input` adds the rest, as `vexlo::input::Input`:

| What | Events |
|---|---|
| Any mouse button (left, right, middle, back, forward, others) | `ButtonDown`, `ButtonUp`, `ButtonClick`, with position, hit region, held modifiers and the click count (2 is a double click) |
| Wheel and touchpad, both directions | `Scroll` |
| Shift, Ctrl, Alt, Super | `Modifiers`, and inside the mouse events |
| Typed text and input methods | `Text` (IME composition only while `wants_text_input` returns true) |
| Files dragged over the window | `FileHover`, `FileHoverEnd`, `FileDrop` |
| Every finger | `Touch`, and `LongPress` (hold for half a second; a touch screen's right click) |
| Other | `Focus`, `Pinch` and `Rotate` (macOS touchpads) |

Keys now include F13 to F24, the lock keys, PrintScreen, Pause, the Menu key and the media keys (only while the window
has the keyboard). `cargo run --release -p inputlab-vexlo` lists each event as it arrives, which is the quickest way
to see what your machine sends. Game controllers are not read. File drag and drop does not work on Wayland (a
limitation of the windowing library). Tried with simulated input on a virtual X display only.

## Known limitations
- Text is one run per image (no wrapping/shaping); distinct strings stay cached
  (a ticking counter would grow memory until eviction is added).
- The built-in gestures are click, drag and long press with one finger; further fingers arrive as raw `Touch` events.
- No game controllers.
- Mixed sizes/alpha exist only in the overlay; the cell grid is one font size.

## Other platforms (not built or tested here)
`ui()` and the overlay don't depend on winit, so they can sit behind other shells:
- Android: winit's android-activity feature + a touch-input mapping, and handling
  `suspended`/`resumed` (the surface must be recreated).
- Web: ratatui-wgpu supports WASM (`web` feature); replace `pollster::block_on`
  with async setup.

Fonts in `assets/` are under the SIL OFL (see the `*OFL.txt` files).

## Running a page's scripts (`apps/weblo-view --js`)
The page's own HTML+CSS run by `weblo-js` and laid out by Weblo + taffy, drawn through the overlay (only as good as Weblo's CSS coverage). `cargo run -p weblo-view --release -- page.html --js`

## cstlo on Vexlo (`apps/cstlo`)
The cstlo raycasting engine (Wolfenstein-style, from the `cstlo` repo, expected **next to this one**: `../cstlo`) in a GPU window,
so it stays playable on small screens. The engine and demo game are unchanged.

    cargo run -p cstlo-vexlo --release

- The 3D view and cstlo's own pixel HUD are rendered at ~2 window px per game px and shown through the overlay as a streamed image
  (new in Vexlo: `Overlay::stream` / `Shared::stream` overwrite one GPU image per frame).
- Vexlo changes: `App::key_up` and `App::focus_lost` (held keys), `Overlay::stream`.
- Desktop: W/S move, A/D strafe, Q/E or arrows turn, Shift sprint, Space fire, F/Enter use, J jump, 1-9 hotbar, M map, T toggles touch controls, Esc quit.
- Touch controls appear automatically when the window is under 900 px wide or portrait: a drag pad (up/down walk, left/right turn; one finger, so no
  walk+fire at once), FIRE, USE, JUMP, RUN (latch), MAP and hotbar buttons. Portrait puts the view on top and controls below.
- Not done: multi-touch, pixel-sharp (nearest) scaling of the game view (it is bilinear), checking on a real GPU window.


## Desktop companions (see-through windows)

An app can ask for a different kind of window with `App::window_style()`: `WindowStyle::companion((w, h))` is a small
**transparent, borderless, always-on-top** window. `App::window_info()` tells the app where its window and screen are
every frame, and `App::window_commands()` lets it move the window (`MoveTo`), start a mouse drag of it (`Drag`, send it
from a press/drag handler), resize it, let clicks through (`ClickThrough`) or change always-on-top. The default is the
ordinary opaque window, so existing apps are unchanged.

To make the surface see-through, `vendor/ratatui-wgpu` is `ratatui-wgpu 0.6.0` with two small additions
(`with_alpha_mode`, `with_transparent_background`; see `vendor/ratatui-wgpu/VEXLO-PATCH.md`), wired in through
`[patch.crates-io]`. The shell asks the GPU which alpha modes the surface supports and uses premultiplied or
post-multiplied; if neither exists it says so on stderr and opens an opaque window. Cells whose background is
`Color::Reset` are then transparent, and anything the overlay draws blends with the desktop.

**Windows is different.** Some drivers report a see-through surface and Windows still paints white behind it. So a
borderless see-through window on Windows is drawn by the processor and shown as a *layered window*
(`UpdateLayeredWindow`, `src/cpu/layered.rs`), which does not depend on the driver. Fully clear pixels also let
clicks through. It uses more processor time than the graphics card would, most of all for the jewel case player.
`VEXLO_RENDER=gpu` forces the graphics card path. The Windows code has been type-checked, never run.

`apps/cstlo/src/companion.rs` is a working example: a 3D pet that wanders along the bottom of the screen, blinks,
naps, hops when clicked (with a small sleep/bye menu), can be dragged and falls when dropped. Its picture is a
real-alpha render from the software engine (rendered on black and on white, alpha from the difference).
Right-click a pet, or hold a finger on it, for its menu with kind, colour, hat and help.
Run it with `cargo run -p cstlo-vexlo --bin cstlo-companion-vexlo --release` (`--scale`, `--seed`, `--still`).

**Not tested on a real desktop.** The behaviour, drag/move commands and the alpha picture are tested headlessly, but
see-through windows depend on the platform and GPU, a program cannot move its own window on Wayland (the pet then stays
put), `ClickThrough` can stop a window hearing the mouse at all on some platforms, and "skip the taskbar", a tray icon
and start-at-login are not there.

### Tray, taskbar, start at login, and watching the desktop

Added for companions (all optional; an app opts in through `App` methods):

- **Tray icon** (`App::tray`, `tray_selected`): a menu of `(id, label)` items. Linux uses a StatusNotifierItem over
  D-Bus (`ksni`), Windows and macOS use `tray-icon`. Build with `--features tray` (the companion app does). If it
  can't start, a note goes to stderr and the app carries on without one. GNOME needs the AppIndicator extension.
- **Hide / show** (`WindowCommand::Visible`): while hidden the shell keeps polling the tray every 100 ms.
- **Not in the taskbar or dock** (`WindowStyle::skip_taskbar`): Windows `skip_taskbar`, X11 utility window, macOS
  "accessory" activity policy. Wayland has no way to ask for this.
- **Start at login** (`vexlo::autostart`): an XDG `.desktop` file, a macOS LaunchAgent plist, or the Windows
  `HKCU\...\Run` key. `Entry::current_exe(name, args)`, `enable`, `disable`, `is_enabled`. Companion: `--autostart on|off|status`.
- **Desktop watching** (`App::wants_desktop`, `desktop(&Activity)`): pointer position, speed, seconds since any
  input, and a "typing" guess. It does not read which keys are pressed or which window is active, and
  active-window reactions are deliberately not implemented. Linux X11 uses `x11rb` (XScreenSaver idle), Windows
  `GetCursorPos`/`GetLastInputInfo`, macOS CoreGraphics. Wayland and macOS-without-permission report
  `available = false` and the app simply doesn't react.

**Untested caveat:** these were compiled and unit-tested on Linux only (no display). The Windows and macOS code
(`tray-icon`, the FFI calls, skip-taskbar) has not been compiled here, and none of it has been run on a real desktop.

### Companion: kinds, colours, memory, several pets, and the widgets

`cstlo-companion-vexlo` (in `apps/cstlo`) grew up:

- **Looks.** Five kinds (blob, cat, bunny, bear, robot), six colours and five accessories (none, bow, party hat, scarf,
  glasses), chosen with `--look cat,mint,bow` or from the tray ("Next kind / colour / accessory"). `examples/companion_looks`
  draws a line-up.
- **Memory.** Each pet has a name (`--name`, default Mochi) and keeps `pet-<name>.cfg` in the config folder
  (`~/.config/lo-suite` on Linux, `~/Library/Application Support/lo-suite` on macOS, `%APPDATA%\lo-suite` on Windows,
  see `src/settings.rs`): its look, how many times it was poked, how many different days you have had it running,
  and how many focus sessions it sat through. It greets you by how long it has been. Nothing about what you do on the
  computer is stored. `--no-memory` turns the file off.
- **Several pets.** `--pets 3` starts three, each its own window and process, with its own name (Mochi, Pip, Bean,
  Nori, Tofu), look and memory. "Quit all pets and widgets" in any tray menu stops every one.
- **Widgets.** The pets listen to the timer widget. While a focus session runs they stop wandering and stay quiet,
  with a word of encouragement every ten minutes; they hop when a break starts or a timer rings (and keep hopping for
  a few seconds, even from a nap, until poked), and say well done at the end of a session.
  They dance while the music widget is playing (it says so every few seconds, so a pet stops soon after it closes).
  A sleeping pet sleeps through it, and none dance during a focus session.

#### Playing with a pet

- **Stroke it:** move the mouse back and forth over it, or turn the wheel on it. Hearts, and it gets happier.
- **Throw it:** drag it and let go while still moving. It flies, bounces off the screen edges and lands.
- **Double-click:** it spins.
- **Type to it:** click it, type, press Enter: `sit`, `jump`, `spin`, `dance`, `come`, `stay`, `go`, `sleep`, `wake`,
  `feed`, `catch`, `chase`, `hide`, `good pet`, `how are you`, `help`. Its name may go in front ("Mochi, sit!").
  Only what is typed into the pet's own window is read, and none of it is kept (with AI on, see below, what it does
  not know is sent to the service you chose). `come` needs desktop watching, so not with `--no-watch` or on Wayland.
- **Drop a file on it:** it says what it sniffs, going by the name. The file is never changed, moved or deleted.
  A song starts a dance; a `.glb` or `.gltf` model, or a sprite pet (see below), becomes its new body.
- The "play" menu and the tray menu have sit, spin, dance and come too.

#### Real commands

Nothing is allowed until you write it down. Make `commands.txt` in the suite's config folder
(`%APPDATA%\lo-suite` on Windows, `~/.config/lo-suite` on Linux, `~/Library/Application Support/lo-suite` on macOS):

```
# name = what to run (cmd on Windows, sh elsewhere)
ip = ipconfig
build = cargo build --manifest-path C:\code\thing\Cargo.toml
# lets "open ..." work
allow-open = yes
```

- Type a name (`ip`, or `run ip`) to the pet. It runs that line and says the first line of what came back. After
  10 seconds it says it is still going and leaves it running. Edits to the file count at once.
- With `allow-open = yes`: `open gobkit.com`, `open https://...`, `open C:\Users\me\Documents`, `open notepad`.
  Web addresses, folders, documents / pictures / music / video, and installed apps (start-menu names on Windows,
  desktop entries on Linux). Programs and scripts by path, network paths and other kinds of address are refused.
  No shell is used.
- Commands start only from the pet's own window: never from the message board or a dropped file. What you type
  only picks a name; it is never added to the command line.
- Whatever is in the file runs as you, with your rights. Do not let others write to it.

#### AI, with your own key

Off unless you turn it on, either with `--ai claude` / `--ai openai` or with `ai.txt` next to `commands.txt`:

```
service = claude            # or openai
# model = claude-haiku-5-5  # openai needs a model named; claude has this default
# key = sk-...              # or set ANTHROPIC_API_KEY / OPENAI_API_KEY
# url = http://localhost:11434/v1     # OpenAI-style servers: OpenRouter, Ollama, ...
# key-env = OPENROUTER_API_KEY        # the key for another url; the usual variables are not sent to it
```

(Put comments on their own lines; the ones above are only for this page.) Anything typed that is not a trick or a
command goes to the AI and the answer comes back in the bubble. It may suggest one of your commands, or an `open`;
the pet shows exactly what would happen and waits for you to type `yes` (30 seconds, then it forgets).

Sent: what you typed, the last few lines of that chat, the pet's name and your command *names*. Not the command
lines, files, window titles or anything typed elsewhere. The chat is not saved. It needs `curl` (in Windows 10 and
later, macOS and most Linux); the key is handed to it on standard input, so it does not show in the process list.
A key in `ai.txt` is plain text on your disk, and each question may cost money on your account.

#### Pets from Tauri desktop pets (sprite sheets)

`--sprites path` (or dropping the folder or `.json` on a pet) wears a character drawn for another pet app:

- **Codex / petdex** pets: a folder with `pet.json` and `spritesheet.webp` or `.png` (8 columns of 192x208 cells).
- **WindowPet**: its `.json` with `imageSrc`, `frameSize` and states; the picture beside it, or in the app's
  `public` folder.

Walking, jumping, being carried, falling, sitting, sleeping and waving use the sheet's own animations where it has
them. Only the picture and its description are read; none of the other app's code runs. Tried with WindowPet's
bundled sheets and a made-up Codex-style one; no real petdex download. The art stays its owner's: check the licence
before passing it on.

#### Living beside a Tauri app

[`../link`](../link) is a small library with no dependencies that lets another program use the same message board:
it hears timers, alarms, focus sessions and music, pets visit it and say hello, and it can make them speak. There
is a sample Tauri companion in `link/tauri-example`.

#### Pets made from 3D models

`--model fox.glb` (or dropping the file on a pet) wears a 3D model with its own animations instead of the built-in
shapes. It is remembered; "Next kind" in the tray, or `--model none`, takes it off.

- Clips are found by name: `idle`, `walk`, `run`, `attack` or `jump` (any capitals; `Survey` counts as idle). A
  model without one of them uses a calmer one. There is no sleep clip to look for: it slows down and flattens.
- The model should face +Z, as glTF asks. Textures must be PNG or baseline JPEG. Up to 60,000 triangles, 30 MB.
- Colours and accessories belong to the built-in shapes.
- The file stays where it is: move it and the pet goes back to its own shape.

No models are included. Tried with the Khronos sample "Fox" and "CesiumMan"; other sources (GobKit's free CC0 set,
say) have not been tried. Check the licence of what you use.

### Widgets (`apps/widgets`, binary `vexlo-widgets`)

Small see-through, always-on-top windows built like the companion: drag to move (they reopen where you left them), a
faint x to close, a right-click menu (or hold a finger, the Menu key or Shift+F10) with everything the tray offers, a tray icon (hide/show, the widget's own choices, start at login, quit all), `--scale`, `--no-tray`
and `--autostart on|off|status`.

- `vexlo-widgets clock`: time, date and a month calendar (click it). Opened, it also has a daily alarm (snooze or stop
  when it rings; it rings only while the widget is running) and a second time zone set in half-hour steps from UTC (no
  daylight-saving rules).
- `vexlo-widgets timer`: a pomodoro cycle and a countdown. While stopped, `-` and `+` change the focus and break
  lengths. It keeps a tally of finished sessions for today and the last seven days.
- `vexlo-widgets meters`: CPU and each core, memory, disk, network, battery, load and uptime. **Linux only for now.**
- `vexlo-widgets music`: a player for your own music files and for the built-in focus, break, explore and battle
  tracks, with volume and a level meter. The built-in tracks also have "energy" (how many layers play) and can follow
  the timer. It does not control other players. See "Your own music" below.
- `vexlo-widgets case`: the music player as a CD jewel case. Press play (or click the case) and the lid opens on a
  spinning disc; "Back" turns it over to the track list; the tray menu switches between the thin and thick case. Use it
  instead of `music`, not alongside it. It is drawn by the processor and uses noticeably more of it than the flat player.
- `vexlo-widgets jewel`: the case alone, with no panel, and the case is the player. Click it to open and play, click
  the disc to stop, the page inside the lid for the next track, and the hinge (the left edge when shut) to turn it over
  and pick from the track list. The mouse wheel sets the volume, dragging the case moves it, and pointing at it shows
  what a click would do, plus the close mark. The tray menu has everything else (previous, energy, follow the timer,
  thin or thick case). `music`, `case` and `jewel` are three looks of one player: run one of them.
- `vexlo-widgets all` starts the first four, each in its own process. `--cpu` draws without the graphics card.

**Your own music** (`music`, `case` and `jewel`):

- Give it files or folders by dropping them on the player, naming them after the command
  (`vexlo-widgets jewel ~/Music/album`), or choosing "Open music files..." / "Open a folder..." from its menu. Folders
  are read with their subfolders, in name order; `.m3u` and `.m3u8` lists work too.
- MP3, FLAC, WAV, AIFF, CAF, Ogg Vorbis, Opus, M4A (AAC, ALAC), and the sound of MP4 and WebM/MKV videos. No video
  picture, and no WMA.
- The title, artist and cover come from the file's tags. In `case` and `jewel` the cover is printed on the case and
  the track list on the back.
- Shuffle, repeat (all, one, off) and a bar to jump about in the song. Space plays or pauses, `n` / `p` change track,
  left and right jump 5 seconds, up and down set the volume, `o` opens files, and the media keys work while the player
  has the keyboard.
- It remembers your list and settings. It never starts playing by itself.
- The "open files" window is the system's own. On Linux it needs `zenity` or `kdialog`; without them, drop the files.

## Drawing without a graphics card

`VEXLO_RENDER=cpu` (or `--cpu` on the widgets and the companion) draws with the processor and `softbuffer`; `gpu`
insists on the graphics card; the default, `auto`, falls back to the processor if the graphics card cannot be set up.
In CPU mode see-through windows work on Linux/X11, and on Windows for borderless windows (see above; with `auto`,
Windows uses this for every such window). They are opaque on macOS and Wayland. Text is drawn
one character at a time (no ligatures or complex shaping) and box lines are one pixel wide. `wgpu` is still compiled
in. Tried only on a virtual X display, not on real hardware.
