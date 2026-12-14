# vexlo

Ratatui drawn on the GPU (`ratatui-wgpu` 0.6 + wgpu), plus a pixel-space overlay
layer for what a terminal grid can't do: mixed font sizes, alpha, 0.5-cell offsets,
smooth motion.

Run the desktop demo: `cargo run --release` (press `q` to quit).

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

## Known limitations
- Text is one run per image (no wrapping/shaping); distinct strings stay cached
  (a ticking counter would grow memory until eviction is added).
- Touch is single-finger only (multi-touch ignored); no keyboard/IME text input.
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

`apps/cstlo/src/companion.rs` is a working example: a 3D pet that wanders along the bottom of the screen, blinks,
naps, hops when clicked (with a small sleep/bye menu), can be dragged and falls when dropped. Its picture is a
real-alpha render from the software engine (rendered on black and on white, alpha from the difference).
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

### Widgets (`apps/widgets`, binary `vexlo-widgets`)

Small see-through, always-on-top windows built like the companion: drag to move (they reopen where you left them), a
faint x to close, a tray icon (hide/show, the widget's own choices, start at login, quit all), `--scale`, `--no-tray`
and `--autostart on|off|status`.

- `vexlo-widgets clock`: time, date and a month calendar (click it to open or close the calendar; `<` and `>` browse,
  clicking the month name comes back to today). 12/24 hour, Monday/Sunday week start and seconds are tray choices.
- `vexlo-widgets timer`: a pomodoro cycle (25 / 5, a 15 minute break after every fourth stretch; lengths can be
  changed in `widget-timer.cfg`) and a plain countdown set by the minute. Focus starts and ends are posted on the
  shared board for the pets.
- `vexlo-widgets meters`: CPU (with a minute of history), memory, load and uptime, read from `/proc`. **Linux only
  for now**; elsewhere the widget says so rather than showing made-up numbers.
- `vexlo-widgets all` starts the three, each in its own process.

How they are put together: `src/settings.rs` (a `key=value` file per program, written by renaming a temporary file),
`src/bus.rs` (a text file every program appends a line to and reads from where it stopped; `vexlo::bus`), and in
`apps/widgets` a `Body` trait (size, draw, click) that `WidgetApp` wraps into an `App`. The date maths, the timer and
the `/proc` parsers are plain code with tests.

**Things to know.** The overlay keeps every distinct text string it has ever drawn, so the widgets draw changing text
(the time, counters) one character at a time instead of as whole strings; whole-string `label` calls with changing
text would grow memory for as long as the program runs. The board is a plain file, so a message can be lost if two
programs start a fresh file in the same instant; it is for pet chatter, not for anything important.

**Untested caveat:** all of this has been compiled and unit-tested on Linux only, and drawn headlessly (a small CPU copy
of the overlay shader, in `examples/widget_shots.rs`). Nobody has seen it on a real desktop, a real GPU window,
Windows or macOS.
