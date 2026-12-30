# weblo-js

QuickJS (`rquickjs`) bound to a [Weblo](../weblo) document. Runs a page's scripts with no browser:
jQuery-style pages boot and run.

```rust
let page = weblo_js::JsPage::load(&std::fs::read_to_string("page.html")?)?;
page.advance(1000);                       // virtual time: timers only fire when you advance
page.click("#menu a");                // dispatches a real click event (bubbles, delegation works)
let changed = page.version();             // bumps on any DOM change -> re-run layout/paint
let doc = page.document();                // the live weblo::Document
for line in page.console() { println!("{line}") }
```

How it works: Rust exposes ~25 primitives on node ids (`__h.*` in `src/lib.rs`); `src/dom.js` builds the
DOM API on top (Node/Element/Document, events with capture/bubble, classList, style, dataset, timers,
storage, `getComputedStyle`, ...). No layout yet, so `offsetWidth` etc. are 0 and `getBoundingClientRect` is empty.

Debug a page's scripts: `cargo run --release --example probe -- page.html "document.title"` (prints console output, then each expression's value).

Not there yet: `<link>`/`src` loading, real layout numbers, `MutationObserver`, `IndexedDB`, audio, canvas.

## Architecture

### weblo-js: scripts against the DOM

![weblo-js: scripts against the DOM](docs/diagrams/bridge.svg)

