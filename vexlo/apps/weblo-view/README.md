# weblo-view

Weblo (HTML + CSS) on Vexlo: open a web page in a Vexlo window.

```
cd vexlo
cargo run -p weblo-view --release                 # the built-in demo page
cargo run -p weblo-view --release -- my.html      # your own page
```

Keys: **Up/Down** scroll, **PageUp/PageDown/Space** page, **Home/End**, **Backspace** or **Alt+Left** back, **Alt+Right** forward, **Esc** quits.
Click links: `page.html` files open next to the current page, `#name` scrolls to the element, `http(s):` links are shown in the
status bar but not opened (no network). `a:hover` / `:active` CSS reacts to the mouse, and the hovered link's target shows at the bottom.
The window title, background and text color come from the page (`<title>`, `html`/`body` CSS).

No window? These need no GPU:

```
cargo run -p weblo-view -- --dump 800                                    # print every box + its text lines
cargo run -p weblo-view --example snapshot -- page.html out.ppm 800 600  # render to an image on the CPU
cargo test -p weblo-view
```

## How it works

```
HTML + CSS --weblo--> styled DOM --taffy--> pixel boxes --split by vexlo-render--> draw
                                                            |- overlay: Overlay::fill / label_with
                                                            `- grid:    ratatui cells (snap_to_cells)
```

| File | |
|---|---|
| `css.rs` | Weblo computed style -> taffy style, borders, colors, text properties |
| `inline.rs` | Inline text: whitespace collapsing, line breaking (taffy has no inline layout) |
| `layout.rs` | Builds the taffy tree; anonymous boxes for mixed block/inline content |
| `paint.rs` | Boxes -> `Cmd` list (`Rect`, `Text`, `Grid`); `draw_grid` clips to the window |
| `lib.rs` | `WebView`, the Vexlo `App`: relayout on resize, scrolling |

## Supported
Block and flex layout (`flex-direction`, `wrap`, `gap`, `justify-content`, `align-items`, `flex`, `flex-grow/shrink/basis`),
width/height/min/max, margin (incl. `auto`), padding, `box-sizing`, borders (all styles draw solid),
`background`/`background-color` (flat colors), `color`, `font-size`, `font-weight` (bold), `line-height`,
`text-align`, `white-space`, `<br>`, list bullets, CSS variables, `@media`, nesting, and
`vexlo-render: grid` (a cell-based box: flattened to text, padding/border rounded to whole cells).

## Not yet
Images, links/hover/click, `position`, CSS grid and tables (laid out as blocks), `border-radius`,
gradients, italics/underline, per-run font families (one regular + one bold font), `calc()`, JavaScript,
mouse-wheel scrolling (Vexlo's `UiEvent` has no wheel event yet), inline backgrounds/borders on `<span>`.
Elements inside a `vexlo-render: grid` box are flattened to plain text.

## Seeing a page without a window
    cargo run --release -p weblo-view --example shot -- page.html 1920 1050 out.json "Sign in" "Next"
    python3 apps/weblo-view/examples/render_shot.py out.json out.png    # run from the vexlo folder; needs Pillow
`shot` (set `WEBLO_RES` for pictures) lays the page out, taps the given texts in order, and writes the paint commands; the script draws them
(regular text is scaled by 0.8605 because layout measures with ab_glyph's px scale, as the overlay draws it).

## Pictures (`res.rs`)
`<img src="res/img/a.png">` is read from disk: png, jpeg, gif, webp. The base folder is the page's own folder
(so keep `res/` next to the page's .html), or `--res DIR`, or `$WEBLO_RES`. Size is the file's natural size unless
CSS or the `width`/`height` attributes say otherwise; `max-width: 100%` scales it down evenly. A missing or
unreadable file draws nothing, so a page without its assets still works.
Not done: CSS `background-image: url(...)`, `data:` URLs, `srcset`, animated gifs (first frame only).
For apps: `Overlay::picture(key, load, origin, size, tint)` in Vexlo draws any RGBA image.

## Merged from a friend's branch
* `border-radius` (one radius for all corners; `%` is of the shorter side): drawn by the overlay shader
  (`Overlay::fill_rounded` / `stroke_rounded`, `Cmd::Rounded`). Uniform borders become one anti-aliased ring.
* Numbered fonts (`text::Fonts`): Liberation Sans stands in for `sans-serif`/`serif`, Vexlo's mono pair for `monospace`;
  `font-family`, bold and italic pick the face, and `@font-face` with a base64 TTF/OTF `data:` URL is registered.
* Pictures: kept merged6's `res.rs` path; the friend's `images.rs` was not taken.

## Selecting and copying
* With a mouse, **drag** to select text (dragging past the top/bottom edge scrolls), **double-click** a word, **Ctrl+A** all,
  **Ctrl+C** copies to the system clipboard, **Esc** clears the selection (a second Esc quits). On touch, dragging still scrolls.
* The **wheel** scrolls. The window **title** and the page's background/text colour follow the page: after a click that
  changes `document.title`, after navigation, and after Back/Forward.
* Core hooks (`vexlo::app::App`): `pointer_moved`, `wheel`, `title`, `take_copy` — all optional, default no-ops.
