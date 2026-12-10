//! CSS parsing: `css::parse(text) -> Stylesheet`, selectors, and typed values.
//!
//! ```
//! let sheet = weblo::css::parse("a:hover, .btn > b { color: #f80 !important; margin: 0 auto }");
//! assert!(sheet.errors.is_empty());
//! let weblo::css::Rule::Style(rule) = &sheet.rules[0] else { panic!() };
//! assert_eq!(rule.selectors.0.len(), 2);
//! assert!(rule.declarations[0].important);
//! ```

mod colors;
pub mod matching;
pub mod selector;
pub mod syntax;
pub mod tokenizer;
pub mod value;

pub use matching::{ElementState, MatchContext, NoState, StateProvider};
pub use selector::{Selector, SelectorError, SelectorList, Specificity};
pub use syntax::{
    parse_components, parse_declaration_list, parse_stylesheet, AtBlock, AtRule, Component, Declaration, KeyframeRule,
    Rule, StyleRule, Stylesheet,
};
pub use value::{Color, CssColor, Length, LengthContext, LengthUnit};

/// Parses a stylesheet. Never fails; broken rules are dropped and listed in `Stylesheet::errors`.
pub fn parse(src: &str) -> Stylesheet {
    parse_stylesheet(src)
}

/// Parses a `style="..."` attribute value.
pub fn parse_declarations(src: &str) -> Vec<Declaration> {
    parse_declaration_list(src)
}
