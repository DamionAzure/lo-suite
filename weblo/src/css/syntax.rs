//! CSS syntax: tokens -> component values -> rules and declarations.
//!
//! Parsing happens in two layers, exactly like the spec:
//!
//! 1. **Component values.** The flat token list is grouped so that every `name( ... )` becomes a
//!    [`Function`] and every `( ... )`, `[ ... ]`, `{ ... }` becomes a [`Block`]. After this
//!    step, bracket matching is solved once and for all; everything later just walks a tree.
//! 2. **Rules.** A list of component values is split into at-rules (`@media ...`), style
//!    rules (`a:hover { ... }`) and declarations (`color: red`).
//!
//! Error handling is CSS's: a broken rule or declaration is *dropped* (and noted in
//! `Stylesheet::errors`), and parsing resumes at the next sensible boundary.

use super::selector::{self, SelectorList};
use super::tokenizer::{tokenize, Token};

// ---- component values ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Component {
    Token(Token),
    Function(Function),
    Block(Block),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: String,
    pub args: Vec<Component>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paren,
    Bracket,
    Brace,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    pub contents: Vec<Component>,
}

impl Component {
    pub fn is_whitespace(&self) -> bool {
        matches!(self, Component::Token(Token::Whitespace))
    }

    pub fn ident(&self) -> Option<&str> {
        match self {
            Component::Token(Token::Ident(s)) => Some(s),
            _ => None,
        }
    }

    pub fn is_delim(&self, c: char) -> bool {
        matches!(self, Component::Token(Token::Delim(d)) if *d == c)
    }

    pub fn is_comma(&self) -> bool {
        matches!(self, Component::Token(Token::Comma))
    }

    pub fn write_css(&self, out: &mut String) {
        match self {
            Component::Token(t) => t.write_css(out),
            Component::Function(f) => {
                Token::Function(f.name.clone()).write_css(out);
                for c in &f.args {
                    c.write_css(out);
                }
                out.push(')');
            }
            Component::Block(b) => {
                let (open, close) = match b.kind {
                    BlockKind::Paren => ('(', ')'),
                    BlockKind::Bracket => ('[', ']'),
                    BlockKind::Brace => ('{', '}'),
                };
                out.push(open);
                for c in &b.contents {
                    c.write_css(out);
                }
                out.push(close);
            }
        }
    }
}

/// Serializes component values back to CSS text.
pub fn components_to_css(comps: &[Component]) -> String {
    let mut out = String::new();
    for c in comps {
        c.write_css(&mut out);
    }
    out
}

/// Slices off leading and trailing whitespace.
pub fn trim_ws(mut c: &[Component]) -> &[Component] {
    while c.first().is_some_and(Component::is_whitespace) {
        c = &c[1..];
    }
    while c.last().is_some_and(Component::is_whitespace) {
        c = &c[..c.len() - 1];
    }
    c
}

/// Splits at top-level commas (commas inside functions/blocks are already nested away).
pub fn split_commas(c: &[Component]) -> Vec<&[Component]> {
    c.split(Component::is_comma).collect()
}

/// Nesting deeper than this is flattened, so `((((((...` can never overflow the stack.
const MAX_DEPTH: usize = 128;

pub fn parse_components(src: &str) -> Vec<Component> {
    group(&tokenize(src))
}

pub(crate) fn group(toks: &[Token]) -> Vec<Component> {
    let mut pos = 0;
    list(toks, &mut pos, None, 0)
}

fn list(toks: &[Token], pos: &mut usize, end: Option<&Token>, depth: usize) -> Vec<Component> {
    let mut out = Vec::new();
    while *pos < toks.len() {
        let t = &toks[*pos];
        *pos += 1;
        if Some(t) == end {
            return out;
        }
        let nest = depth < MAX_DEPTH;
        match t {
            Token::Function(name) if nest => {
                let args = list(toks, pos, Some(&Token::RParen), depth + 1);
                out.push(Component::Function(Function { name: name.clone(), args }));
            }
            Token::LParen if nest => {
                let contents = list(toks, pos, Some(&Token::RParen), depth + 1);
                out.push(Component::Block(Block { kind: BlockKind::Paren, contents }));
            }
            Token::LBracket if nest => {
                let contents = list(toks, pos, Some(&Token::RBracket), depth + 1);
                out.push(Component::Block(Block { kind: BlockKind::Bracket, contents }));
            }
            Token::LBrace if nest => {
                let contents = list(toks, pos, Some(&Token::RBrace), depth + 1);
                out.push(Component::Block(Block { kind: BlockKind::Brace, contents }));
            }
            t => out.push(Component::Token(t.clone())),
        }
    }
    out
}

// ---- the stylesheet AST -------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
    /// One human-readable line per dropped rule/declaration.
    pub errors: Vec<String>,
}

#[derive(Clone, Debug)]
pub enum Rule {
    Style(StyleRule),
    At(AtRule),
    Keyframe(KeyframeRule),
}

#[derive(Clone, Debug)]
pub struct StyleRule {
    /// With any `&` already resolved against the parent rule (see `css::selector`).
    pub selectors: SelectorList,
    /// The selector text as written, for messages and debugging.
    pub selector_text: String,
    pub declarations: Vec<Declaration>,
    /// CSS nesting: rules written inside this one (their selectors are already resolved).
    pub nested: Vec<Rule>,
}

/// One step of an `@keyframes` animation: `from`, `50%`, `to`, or `0%, 100%`.
#[derive(Clone, Debug)]
pub struct KeyframeRule {
    /// Offsets in percent (0..=100).
    pub offsets: Vec<f32>,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug)]
pub struct AtRule {
    /// Lower-cased, without the `@`.
    pub name: String,
    pub prelude: Vec<Component>,
    pub block: AtBlock,
}

#[derive(Clone, Debug)]
pub enum AtBlock {
    /// `@import ...;` or `@layer a, b;`
    None,
    /// Conditional/grouping rules (`@media`, `@supports`, `@layer x {}`, `@container`, `@keyframes`, ...)
    Rules(Vec<Rule>),
    /// `@font-face`, `@page`, `@property`, ...
    Declarations(Vec<Declaration>),
    /// Anything we have no structure for.
    Raw(Vec<Component>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    /// Lower-cased, except custom properties (`--Name`), which are case-sensitive.
    pub name: String,
    pub value: Vec<Component>,
    pub important: bool,
}

impl Declaration {
    pub fn is_custom(&self) -> bool {
        self.name.starts_with("--")
    }

    /// The value as CSS text, e.g. `"1px solid #ccc"`.
    pub fn value_css(&self) -> String {
        components_to_css(&self.value)
    }
}

impl AtRule {
    pub fn prelude_css(&self) -> String {
        components_to_css(&self.prelude)
    }

    /// For `@import url(x.css)` / `@import "x.css"`: the URL.
    pub fn import_url(&self) -> Option<String> {
        if self.name != "import" {
            return None;
        }
        let first = self.prelude.iter().find(|c| !c.is_whitespace())?;
        match first {
            Component::Token(Token::String(s)) | Component::Token(Token::Url(s)) => Some(s.clone()),
            Component::Function(f) if f.name.eq_ignore_ascii_case("url") => {
                f.args.iter().find_map(|c| match c {
                    Component::Token(Token::String(s)) => Some(s.clone()),
                    _ => None,
                })
            }
            _ => None,
        }
    }
}

// ---- entry points -------------------------------------------------------------------

/// Parses a whole stylesheet (the contents of a `<style>` element or a `.css` file).
pub fn parse_stylesheet(src: &str) -> Stylesheet {
    let comps = parse_components(src);
    let mut p = Parser { errors: Vec::new() };
    let rules = p.rules(&comps, true, &Ctx { parent: None, keyframes: false });
    Stylesheet { rules, errors: p.errors }
}

/// Parses a declaration list, like the value of a `style="..."` attribute.
pub fn parse_declaration_list(src: &str) -> Vec<Declaration> {
    let comps = parse_components(src);
    let mut p = Parser { errors: Vec::new() };
    p.block_contents(&comps, None).0
}

// ---- the parser ---------------------------------------------------------------------

struct Ctx<'a> {
    /// The enclosing style rule's selectors (CSS nesting), if we are inside one.
    parent: Option<&'a SelectorList>,
    keyframes: bool,
}

struct Parser {
    errors: Vec<String>,
}

impl Parser {
    /// A list of rules: a stylesheet body, or the inside of `@media { ... }`.
    fn rules(&mut self, comps: &[Component], top_level: bool, ctx: &Ctx) -> Vec<Rule> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < comps.len() {
            match &comps[i] {
                c if c.is_whitespace() => i += 1,
                Component::Token(Token::Cdo | Token::Cdc) if top_level => i += 1,
                Component::Token(Token::AtKeyword(_)) => {
                    let (rule, next) = self.at_rule(comps, i, ctx);
                    out.extend(rule);
                    i = next;
                }
                _ => {
                    let (rule, next) = self.qualified_rule(comps, i, ctx, false);
                    out.extend(rule);
                    i = next;
                }
            }
        }
        out
    }

    fn at_rule(&mut self, comps: &[Component], i: usize, ctx: &Ctx) -> (Option<Rule>, usize) {
        let Component::Token(Token::AtKeyword(name)) = &comps[i] else { unreachable!() };
        let (mut end, mut next, mut block) = (comps.len(), comps.len(), None);
        for (k, c) in comps.iter().enumerate().skip(i + 1) {
            match c {
                Component::Token(Token::Semicolon) => {
                    end = k;
                    next = k + 1;
                    break;
                }
                Component::Block(b) if b.kind == BlockKind::Brace => {
                    end = k;
                    next = k + 1;
                    block = Some(&b.contents);
                    break;
                }
                _ => {}
            }
        }
        let prelude = trim_ws(&comps[i + 1..end]).to_vec();
        let name = name.to_ascii_lowercase();
        let body = match block {
            None => AtBlock::None,
            Some(contents) => match name.as_str() {
                "media" | "supports" | "layer" | "container" | "scope" | "starting-style" | "document"
                | "-moz-document" => match ctx.parent {
                    // `.a { @media (x) { color: red; .b { } } }`: bare declarations apply to `.a`
                    Some(parent) => {
                        let (decls, rules) = self.block_contents(contents, Some(parent));
                        let mut v = Vec::new();
                        if !decls.is_empty() {
                            v.push(Rule::Style(StyleRule {
                                selectors: selector::SelectorList::is_of(parent),
                                selector_text: "&".into(),
                                declarations: decls,
                                nested: Vec::new(),
                            }));
                        }
                        v.extend(rules);
                        AtBlock::Rules(v)
                    }
                    None => AtBlock::Rules(self.rules(contents, false, ctx)),
                },
                "keyframes" | "-webkit-keyframes" | "-moz-keyframes" => {
                    AtBlock::Rules(self.rules(contents, false, &Ctx { parent: None, keyframes: true }))
                }
                "font-face" | "page" | "property" | "counter-style" | "font-palette-values" | "viewport"
                | "position-try" => AtBlock::Declarations(self.block_contents(contents, None).0),
                _ => AtBlock::Raw(contents.clone()),
            },
        };
        (Some(Rule::At(AtRule { name, prelude, block: body })), next)
    }

    /// `prelude { block }`. `nested` is true inside a style rule, where a stray `;` means the
    /// thing we were reading was a broken declaration, not a rule.
    fn qualified_rule(&mut self, comps: &[Component], i: usize, ctx: &Ctx, nested: bool) -> (Option<Rule>, usize) {
        let mut k = i;
        let block = loop {
            match comps.get(k) {
                None => {
                    self.errors.push(format!("rule without a {{}} block: `{}`", components_to_css(trim_ws(&comps[i..]))));
                    return (None, comps.len());
                }
                Some(Component::Block(b)) if b.kind == BlockKind::Brace => break b,
                Some(Component::Token(Token::Semicolon)) if nested => {
                    self.errors.push(format!("invalid declaration: `{}`", components_to_css(trim_ws(&comps[i..k]))));
                    return (None, k + 1);
                }
                Some(_) => k += 1,
            }
        };
        let prelude = trim_ws(&comps[i..k]);
        let next = k + 1;

        if ctx.keyframes {
            return match keyframe_offsets(prelude) {
                Some(offsets) => {
                    let declarations = self.block_contents(&block.contents, None).0;
                    (Some(Rule::Keyframe(KeyframeRule { offsets, declarations })), next)
                }
                None => {
                    self.errors.push(format!("invalid keyframe selector: `{}`", components_to_css(prelude)));
                    (None, next)
                }
            };
        }

        match selector::parse_selector_list_nested(prelude, ctx.parent) {
            Ok(selectors) => {
                let (declarations, nested_rules) = self.block_contents(&block.contents, Some(&selectors));
                let rule = StyleRule {
                    selectors,
                    selector_text: components_to_css(prelude),
                    declarations,
                    nested: nested_rules,
                };
                (Some(Rule::Style(rule)), next)
            }
            Err(e) => {
                self.errors.push(format!("invalid selector `{}`: {e}", components_to_css(prelude)));
                (None, next)
            }
        }
    }

    /// The inside of a `{ }` block that may hold declarations, nested rules and at-rules.
    /// `parent` is `Some` inside a style rule (nested rules allowed), `None` for plain
    /// declaration lists (`style=""`, `@font-face`).
    fn block_contents(&mut self, comps: &[Component], parent: Option<&SelectorList>) -> (Vec<Declaration>, Vec<Rule>) {
        let ctx = Ctx { parent, keyframes: false };
        let (mut decls, mut rules) = (Vec::new(), Vec::new());
        let mut i = 0;
        while i < comps.len() {
            match &comps[i] {
                c if c.is_whitespace() => i += 1,
                Component::Token(Token::Semicolon) => i += 1,
                Component::Token(Token::AtKeyword(_)) => {
                    let (r, next) = self.at_rule(comps, i, &ctx);
                    rules.extend(r);
                    i = next;
                }
                first => {
                    let end = comps[i..]
                        .iter()
                        .position(|c| matches!(c, Component::Token(Token::Semicolon)))
                        .map_or(comps.len(), |p| i + p);
                    if first.ident().is_some() {
                        if let Some(d) = parse_declaration(&comps[i..end]) {
                            decls.push(d);
                            i = end + 1;
                            continue;
                        }
                    }
                    if parent.is_some() {
                        // `a:hover { ... }` looks like the declaration `a: hover {...}`; the
                        // spec says: if that fails, retry the same tokens as a nested rule.
                        let (r, next) = self.qualified_rule(comps, i, &ctx, true);
                        rules.extend(r);
                        i = next;
                    } else {
                        self.errors.push(format!("invalid declaration: `{}`", components_to_css(trim_ws(&comps[i..end]))));
                        i = end + 1;
                    }
                }
            }
        }
        (decls, rules)
    }
}

/// `name : value [!important]`, or `None` if the tokens are not a valid declaration.
fn parse_declaration(comps: &[Component]) -> Option<Declaration> {
    let comps = trim_ws(comps);
    let name = comps.first()?.ident()?;
    let rest = trim_ws(&comps[1..]);
    if !matches!(rest.first(), Some(Component::Token(Token::Colon))) {
        return None;
    }
    let mut value = trim_ws(&rest[1..]).to_vec();

    // A `{}` block may only be the *entire* value; `a: hover {...}` is a nested rule, not a declaration.
    let is_brace = |c: &Component| matches!(c, Component::Block(b) if b.kind == BlockKind::Brace);
    if value.iter().any(is_brace) && value.iter().any(|c| !c.is_whitespace() && !is_brace(c)) {
        return None;
    }

    // `!important`
    let mut important = false;
    let last = value.iter().rposition(|c| !c.is_whitespace());
    if let Some(l) = last {
        if value[l].ident().is_some_and(|s| s.eq_ignore_ascii_case("important")) {
            if let Some(b) = value[..l].iter().rposition(|c| !c.is_whitespace()) {
                if value[b].is_delim('!') {
                    important = true;
                    value.truncate(b);
                    value = trim_ws(&value).to_vec();
                }
            }
        }
    }

    let custom = name.starts_with("--");
    if value.is_empty() && !custom {
        return None;
    }
    let name = if custom { name.to_string() } else { name.to_ascii_lowercase() };
    Some(Declaration { name, value, important })
}

fn keyframe_offsets(prelude: &[Component]) -> Option<Vec<f32>> {
    let mut out = Vec::new();
    for part in split_commas(prelude) {
        let part = trim_ws(part);
        let [one] = part else { return None };
        out.push(match one {
            Component::Token(Token::Ident(s)) if s.eq_ignore_ascii_case("from") => 0.0,
            Component::Token(Token::Ident(s)) if s.eq_ignore_ascii_case("to") => 100.0,
            Component::Token(Token::Percentage(n)) if (0.0..=100.0).contains(&n.value) => n.value as f32,
            _ => return None,
        });
    }
    Some(out)
}
