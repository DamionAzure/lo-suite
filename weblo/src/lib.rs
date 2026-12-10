//! # Weblo
//!
//! From-scratch web-content parsing in plain Rust: no Node, no Chromium, no dependencies.
//!
//! * [`html`]: HTML tokenizer + forgiving tree builder -> [`dom::Document`]
//! * [`css`]: CSS tokenizer, stylesheet/rule/declaration parser, selectors (parse, match,
//!   specificity), colors and lengths
//! * [`style`]: a small cascade (specificity, `!important`, `@layer`, `@media`, inheritance,
//!   `var()`) that turns document + stylesheets into per-element computed styles
//! * [`render`]: the Overlay/Grid render-mode property (`vexlo-render`) and cell snapping
//! * [`js`]: a JavaScript *lexer* (tokens only, no parser yet)
//!
//! Part of the Texlo / Vexlo family: Vexlo draws a ratatui UI on the GPU; Weblo is the piece
//! that understands web documents, so a Vexlo app can lay them out and paint them.

pub mod css;
pub mod dom;
pub mod html;
pub mod js;
pub mod render;
pub mod style;

pub use dom::{Document, NodeId};
