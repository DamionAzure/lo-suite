//! JavaScript: a **lexer** only (source text -> tokens). There is no parser yet.
//!
//! Executing page scripts is a different, much bigger job. The realistic route is to embed an
//! engine (for example `boa_engine` or `rquickjs`) behind a DOM bridge rather than translating JS;
//! this lexer is for the parts that only need tokens: syntax highlighting, finding `src`/`import`
//! strings, minification experiments, or as the first stage of a future parser.
//!
//! ```
//! let out = weblo::js::tokenize("let a = x / 2; let r = /re+/g;");
//! assert!(out.errors.is_empty());
//! assert_eq!(out.tokens.iter().filter(|t| matches!(t.kind, weblo::js::TokenKind::Regex)).count(), 1);
//! ```

mod lexer;

pub use lexer::{tokenize, unescape_string, LexError, Lexed, TemplatePart, Token, TokenKind};
