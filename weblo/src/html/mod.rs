//! HTML parsing: `html::parse(text) -> Document`.
//!
//! ```
//! let doc = weblo::html::parse("<p class=intro>Hi <b>there</b>");
//! let p = doc.get_elements_by_tag_name("p")[0];
//! assert_eq!(doc.text_content(p), "Hi there");
//! ```

mod entities;
mod serialize;
mod tokenizer;
mod tree;

pub use tokenizer::{decode_entities, ParseError, RawKind, Token, Tokenizer};
pub use tree::Parsed;

use crate::dom::Document;

/// Parses an HTML document. Never fails: bad markup is repaired the way browsers repair it.
pub fn parse(input: &str) -> Document {
    tree::parse(input).document
}

/// Like [`parse`], but also returns the recoverable errors that were noticed on the way.
pub fn parse_with_errors(input: &str) -> Parsed {
    tree::parse(input)
}
