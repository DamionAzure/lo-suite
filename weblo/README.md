# Weblo

From-scratch web-content parsing for Vexlo, in plain Rust. **No Node, no Chromium, zero dependencies.**
(Texlo, Vexlo, Weblo.) It builds in about a second and does no I/O and no windowing, like Vexlo's `App` trait,
so it can sit behind any shell (desktop, Android, WASM).

```rust
let page = weblo::style::Page::from_html(html, MediaEnv::default());
let card = page.document.query_selector(".card")?.unwrap();
let style = page.style(card).unwrap();
style.color("color");            // Some(Color { r, g, b, a })
style.keyword("display");        // Some("block")
style.render_mode();             // RenderMode::Overlay | Grid
```

Try it (from the `weblo/` folder; Weblo is a library, so plain `cargo run` has nothing to run):
`cargo run --example dump -- examples/sample.html 500` (second argument: viewport width).
Tests: `cargo test` (73: unit, integration, doc tests).
To see it in a window, use `weblo-view` in the Vexlo workspace: `cargo run -p weblo-view --release`.

## Architecture

### weblo: from text to draw mode

![weblo: from text to draw mode](docs/diagrams/pipeline.svg)

## Layout
| Module | What it does |
|---|---|
| `dom` | Arena DOM: `Document`, `NodeId` (a `Copy` index), `Element`, tree/sibling/ancestor walking |
| `html` | Tokenizer (WHATWG rules, all 2231 named entities) + forgiving tree builder; `parse`, `parse_with_errors`; `to_html`, `debug_tree` |
| `css` | Tokenizer, component values, stylesheet/at-rule/declaration parser incl. **CSS nesting**, selectors (`:is :not :where :has :nth-* of S`, attribute flags, specificity), matching, typed values (`Color`, `Length`) |
| `style` | Cascade: specificity, order, `!important`, origins, `@layer`, `@media`, `@supports`, inheritance, `var()`, pseudo-elements; `Page` ties it together |
| `render` | `vexlo-render` / `vexlo-snap` properties and `snap_to_cells` (see below) |
| `js` | JavaScript **lexer** (regex vs `/`, templates with nested `${}`, BigInt, private names, positions, ASI newline flag) |

`tools/gen_tables.py` regenerates `html/entities.rs` and `css/colors.rs` from Python's stdlib / matplotlib.

## Overlay vs Grid (`vexlo-render`)
Weblo decides the mode; layout and drawing happen elsewhere.
Pipeline: **parse -> cascade -> layout in pixels -> split by mode -> draw**.

```css
.log-panel { vexlo-render: grid; }          /* default is overlay */
.log-panel .fancy { vexlo-render: overlay } /* opt back out */
.log-panel { vexlo-snap: outward }          /* nearest (default) | outward */
```
- **Default `overlay`**, `grid` opt-in through the cascade (selector, class, `@media`, inline `style`).
- **Inherited**: a grid element is a cell subtree; its children are grid unless they opt out.
- **Snapping** rounds a pixel box to cells by its *edges*, so boxes that touched in pixels still touch in cells; never collapses a visible box to zero cells.
- **Layers**: Vexlo draws the grid first, the overlay on top. An overlay box can cover a grid box, never the reverse; `z-index` cannot change that.
- **Hit testing**: overlay boxes use `ov.hit(..)`, grid boxes use `CellRect::contains_px` / `input::px_to_cell`.

## Supported, and not
**HTML**: implied `html/head/body`; auto-closing `p li dd dt option h1-6 a td tr tbody`; implied `tbody/tr`; foster parenting; raw-text elements; inline SVG/MathML with case fixes; comments, doctype, bogus comments, error list.
Not: the adoption-agency algorithm and "reconstruct active formatting elements" (so `<b><p></b>x` differs from browsers), `<select>`/`<frameset>` modes, `<template>` fragments, `<![CDATA[]]>` in foreign content, fragment parsing.

**CSS**: everything in the table above. Not: namespaces (`ns|tag`), `@container`/`@import` evaluation (imports are *reported* in `Page::external_stylesheets`), `calc()` evaluation, most shorthands (only `margin padding inset border-width/color/style` expand, and not when they contain `var()`), `lab()/oklch()/color-mix()`, animations. Unknown pseudo-classes drop the rule, like browsers.

**JS**: tokens only. There is no parser or evaluator.

## Existing crates vs this
Weblo is a learning-sized, dependency-free subset. When you need spec-exact behaviour, swap the piece, not the design:
`html5ever` for HTML, `cssparser`/`lightningcss` for CSS, **`taffy` for flexbox/grid/block layout** (Weblo has none), `boa_engine`/`rquickjs` to *run* JS. Blitz (Dioxus) is a good reference for how DOM, style, layout and paint are split.
