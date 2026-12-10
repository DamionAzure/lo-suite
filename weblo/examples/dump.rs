//! `cargo run --example dump -- [page.html] [width]`  (from the weblo folder)
//! Parses a page and prints: the DOM, each element's notable computed styles and Vexlo render
//! mode, the stylesheet errors, and the tokens of every inline script.

use weblo::css::syntax::components_to_css;
use weblo::dom::NodeKind;
use weblo::js;
use weblo::style::{MediaEnv, Page};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| concat!(env!("CARGO_MANIFEST_DIR"), "/examples/sample.html").into());
    let width: f64 = args.next().and_then(|w| w.parse().ok()).unwrap_or(1280.0);
    let html = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {path}: {e}"));

    let parsed = weblo::html::parse_with_errors(&html);
    println!("== HTML parse: {} nodes, {} recoverable errors ==", parsed.document.len(), parsed.errors.len());
    for e in &parsed.errors {
        println!("  ! {}", e.message);
    }

    let page = Page::from_html(&html, MediaEnv { width, ..Default::default() });
    println!("\n== DOM + styles (viewport {width}px wide) ==");
    walk(&page, page.document.root(), 0);

    println!("\n== external stylesheets to fetch: {:?}", page.external_stylesheets);
    for (src, text) in page.scripts() {
        println!("\n== script {:?}: {} bytes ==", src, text.len());
        let lexed = js::tokenize(&text);
        for t in lexed.tokens.iter().take(40) {
            print!("{:?}:{:?}  ", t.kind, t.text(&text));
        }
        println!("\n  ({} tokens, {} lex errors)", lexed.tokens.len(), lexed.errors.len());
    }
}

fn walk(page: &Page, id: weblo::NodeId, depth: usize) {
    let doc = &page.document;
    let pad = "  ".repeat(depth);
    match doc.kind(id) {
        NodeKind::Element(e) => {
            let s = page.style(id).unwrap();
            let mut notes = vec![format!("display:{}", s.display()), format!("render:{:?}", s.render_mode())];
            for p in ["color", "padding", "padding-top", "font-weight"] {
                if let Some(v) = s.get(p) {
                    notes.push(format!("{p}:{}", components_to_css(v)));
                }
            }
            println!("{pad}<{}>  {}", e.name, notes.join("  "));
        }
        NodeKind::Text(t) if !t.trim().is_empty() && !matches!(doc.parent(id).and_then(|p| doc.tag_name(p)), Some("script" | "style")) => {
            println!("{pad}\"{}\"", t.trim().replace('\n', "⏎"))
        }
        _ => {}
    }
    for &c in doc.children(id) {
        walk(page, c, depth + 1);
    }
}
