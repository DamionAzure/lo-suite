//! A small cascade: document + stylesheets -> a [`ComputedStyle`] per element.
//!
//! Implemented: specificity, source order, `!important`, origins (user-agent < author),
//! inline `style=""`, `@layer`, `@media`, `@supports`, nesting (already flattened by the parser),
//! inheritance, `inherit`/`initial`/`unset`, custom properties and `var()` (with fallbacks and
//! cycle detection), pseudo-elements, and `margin`/`padding`/`inset`/`border-*` shorthand expansion.
//!
//! Not implemented: most other shorthands (`background`, `border`, `font`, ... stay as written),
//! `calc()` evaluation, `@container`, `@import` fetching (see [`Page::external_stylesheets`]),
//! and animation/transition. Values are kept as component lists; use `css::value` to read them.

use std::collections::HashMap;
use std::rc::Rc;

use crate::css::selector::{PseudoElement, Specificity};
use crate::css::syntax::{parse_components, trim_ws, BlockKind, Component, Declaration, Function};
use crate::css::tokenizer::Token;
use crate::css::value::{self, Color, CssColor, Length, LengthContext};
use crate::css::{parse_declaration_list, AtBlock, AtRule, MatchContext, Rule, SelectorList, Stylesheet};
use crate::dom::{Document, NodeId};

pub type Value = Vec<Component>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    UserAgent,
    Author,
}

/// What `@media` conditions are evaluated against.
#[derive(Clone, Copy, Debug)]
pub struct MediaEnv {
    pub width: f64,
    pub height: f64,
    pub dark: bool,
    pub print: bool,
}

impl Default for MediaEnv {
    fn default() -> Self {
        MediaEnv { width: 1280.0, height: 720.0, dark: false, print: false }
    }
}

/// A tiny user-agent stylesheet: enough defaults for documents to look like documents.
pub const UA_CSS: &str = "
html, body, div, p, ul, ol, dl, dt, dd, h1, h2, h3, h4, h5, h6, section, article, aside, nav, header, footer, main,
form, fieldset, legend, pre, blockquote, figure, figcaption, address, details, summary, hr, menu, dialog { display: block }
head, script, style, title, meta, link, base, template, area, datalist, [hidden] { display: none }
li { display: list-item } table { display: table } caption { display: table-caption }
thead { display: table-header-group } tbody { display: table-row-group } tfoot { display: table-footer-group }
tr { display: table-row } td, th { display: table-cell } col { display: table-column } colgroup { display: table-column-group }
img, video, canvas, svg, input, button, select, textarea { display: inline-block }
body { margin: 8px }
p, blockquote, ul, ol, dl, pre, figure { margin: 1em 0 }
blockquote { margin: 1em 40px } ul, ol { padding-left: 40px } dd { margin-left: 40px }
h1 { font-size: 2em; margin: .67em 0 } h2 { font-size: 1.5em; margin: .83em 0 } h3 { font-size: 1.17em; margin: 1em 0 }
h4 { margin: 1.33em 0 } h5 { font-size: .83em; margin: 1.67em 0 } h6 { font-size: .67em; margin: 2.33em 0 }
h1, h2, h3, h4, h5, h6, b, strong, th { font-weight: bold }
i, em, cite, dfn, var, address { font-style: italic }
u, ins { text-decoration: underline } s, strike, del { text-decoration: line-through }
a:any-link { color: #0000ee; text-decoration: underline; cursor: pointer }
pre, code, kbd, samp, tt { font-family: monospace } pre { white-space: pre }
th { text-align: center } center { text-align: center; display: block }
hr { border: 1px inset; margin: .5em auto }
small { font-size: .83em } sub, sup { font-size: .83em } mark { background-color: yellow; color: black }
";

/// Properties that inherit from the parent when not set. (`vexlo-render`/`vexlo-snap` inherit: a
/// grid element is a cell subtree.)
const INHERITED: &[&str] = &[
    "azimuth", "border-collapse", "border-spacing", "caption-side", "color", "color-scheme", "cursor", "direction",
    "empty-cells", "fill", "font", "font-family", "font-feature-settings", "font-kerning", "font-size", "font-stretch",
    "font-style", "font-variant", "font-weight", "hyphens", "letter-spacing", "line-height", "list-style",
    "list-style-image", "list-style-position", "list-style-type", "orphans", "overflow-wrap", "quotes", "stroke",
    "tab-size", "text-align", "text-indent", "text-shadow", "text-transform", "visibility", "white-space", "widows",
    "word-break", "word-spacing", "word-wrap", "vexlo-render", "vexlo-snap",
];

fn is_inherited(name: &str) -> bool {
    INHERITED.contains(&name)
}

// ---- computed style -----------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ComputedStyle {
    props: HashMap<String, Value>,
}

impl ComputedStyle {
    pub fn get(&self, name: &str) -> Option<&[Component]> {
        self.props.get(name).map(Vec::as_slice)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[Component])> {
        self.props.iter().map(|(k, v)| (k.as_str(), v.as_slice()))
    }

    /// A single-keyword value, lower-cased (`display: flex` -> `"flex"`).
    pub fn keyword(&self, name: &str) -> Option<String> {
        self.get(name).and_then(value::parse_keyword)
    }

    pub fn display(&self) -> String {
        self.keyword("display").unwrap_or_else(|| "inline".into())
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.get(name).and_then(value::parse_number)
    }

    pub fn length(&self, name: &str) -> Option<Length> {
        self.get(name).and_then(value::parse_length)
    }

    /// A color property resolved to RGBA (`currentcolor` becomes the element's `color`, default black).
    pub fn color(&self, name: &str) -> Option<Color> {
        match value::parse_color(self.get(name)?)? {
            CssColor::Rgba(c) => Some(c),
            CssColor::CurrentColor if name == "color" => Some(Color::rgb(0, 0, 0)),
            CssColor::CurrentColor => Some(self.color("color").unwrap_or(Color::rgb(0, 0, 0))),
        }
    }

    /// `font-size` in px, resolving `em`/`%` against `parent_px` and keywords against 16px.
    pub fn font_size_px(&self, parent_px: f64) -> f64 {
        let Some(v) = self.get("font-size") else { return parent_px };
        if let Some(l) = value::parse_length(v) {
            let cx = LengthContext { font_size: parent_px, root_font_size: 16.0, percent_base: parent_px, ..Default::default() };
            return l.to_px(&cx);
        }
        match value::parse_keyword(v).as_deref() {
            Some("xx-small") => 9.0,
            Some("x-small") => 10.0,
            Some("small") => 13.0,
            Some("medium") => 16.0,
            Some("large") => 18.0,
            Some("x-large") => 24.0,
            Some("xx-large") => 32.0,
            Some("smaller") => parent_px / 1.2,
            Some("larger") => parent_px * 1.2,
            _ => parent_px,
        }
    }

    pub fn render_mode(&self) -> crate::render::RenderMode {
        crate::render::RenderMode::from_style(self)
    }

    pub fn snap_mode(&self) -> crate::render::SnapMode {
        crate::render::SnapMode::from_style(self)
    }
}

/// Computed styles for every element of a document, indexed by `NodeId`.
pub struct StyleMap {
    styles: Vec<Option<ComputedStyle>>,
}

impl StyleMap {
    pub fn get(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(node.index()).and_then(Option::as_ref)
    }
}

// ---- the cascade --------------------------------------------------------------------

struct Entry {
    origin: Origin,
    selector: crate::css::Selector,
    decls: Rc<Vec<Declaration>>,
    layer: Option<usize>,
    order: u32,
}

pub struct Cascade {
    entries: Vec<Entry>,
    layers: Vec<String>,
    env: MediaEnv,
    anon_layers: usize,
    /// `@import` URLs found while adding stylesheets, for the caller to fetch.
    pub imports: Vec<String>,
}

impl Cascade {
    pub fn new(env: MediaEnv) -> Cascade {
        Cascade { entries: Vec::new(), layers: Vec::new(), env, anon_layers: 0, imports: Vec::new() }
    }

    /// A cascade that already contains [`UA_CSS`].
    pub fn with_ua(env: MediaEnv) -> Cascade {
        let mut c = Cascade::new(env);
        c.add_css(Origin::UserAgent, UA_CSS);
        c
    }

    pub fn add_css(&mut self, origin: Origin, css: &str) {
        self.add_stylesheet(origin, &crate::css::parse(css));
    }

    pub fn add_stylesheet(&mut self, origin: Origin, sheet: &Stylesheet) {
        self.add_rules(origin, &sheet.rules, None);
    }

    fn layer_index(&mut self, name: &str) -> usize {
        match self.layers.iter().position(|l| l == name) {
            Some(i) => i,
            None => {
                self.layers.push(name.to_string());
                self.layers.len() - 1
            }
        }
    }

    fn add_rules(&mut self, origin: Origin, rules: &[Rule], layer: Option<usize>) {
        for rule in rules {
            match rule {
                Rule::Style(r) => {
                    let decls = Rc::new(expand_declarations(&r.declarations));
                    for sel in &r.selectors.0 {
                        let order = self.entries.len() as u32;
                        self.entries.push(Entry { origin, selector: sel.clone(), decls: decls.clone(), layer, order });
                    }
                    self.add_rules(origin, &r.nested, layer);
                }
                Rule::Keyframe(_) => {}
                Rule::At(at) => self.add_at_rule(origin, at, layer),
            }
        }
    }

    fn add_at_rule(&mut self, origin: Origin, at: &AtRule, layer: Option<usize>) {
        match (at.name.as_str(), &at.block) {
            ("import", _) => self.imports.extend(at.import_url()),
            ("media", AtBlock::Rules(rules)) => {
                if media_matches(&at.prelude, &self.env) {
                    self.add_rules(origin, rules, layer)
                }
            }
            ("supports", AtBlock::Rules(rules)) => {
                if supports_matches(&at.prelude) {
                    self.add_rules(origin, rules, layer)
                }
            }
            ("layer", AtBlock::None) => {
                // `@layer a, b;` fixes the layer order up front
                for part in crate::css::syntax::split_commas(&at.prelude) {
                    let name = crate::css::syntax::components_to_css(trim_ws(part));
                    self.layer_index(&name);
                }
            }
            ("layer", AtBlock::Rules(rules)) => {
                let name = crate::css::syntax::components_to_css(&at.prelude);
                let name = if name.is_empty() {
                    self.anon_layers += 1;
                    format!("<anonymous {}>", self.anon_layers)
                } else {
                    name
                };
                let idx = self.layer_index(&name);
                self.add_rules(origin, rules, Some(idx));
            }
            ("scope" | "starting-style" | "document" | "-moz-document", AtBlock::Rules(rules)) => {
                self.add_rules(origin, rules, layer)
            }
            _ => {} // @container, @font-face, @keyframes, ... are not part of the cascade here
        }
    }

    /// Computes the style of every element, parents before children.
    pub fn compute_all(&self, doc: &Document, cx: &MatchContext) -> StyleMap {
        let mut styles: Vec<Option<ComputedStyle>> = vec![None; doc.len()];
        for node in doc.descendant_elements(doc.root()) {
            let parent = doc.parent(node).and_then(|p| styles[p.index()].as_ref());
            let s = self.compute_element(doc, node, parent, None, cx);
            styles[node.index()] = Some(s);
        }
        StyleMap { styles }
    }

    /// The style of one element (`pseudo: None`) or of its `::before`/`::after`/... box.
    /// For a pseudo-element, pass the originating element's style as `parent`.
    pub fn compute_element(
        &self,
        doc: &Document,
        node: NodeId,
        parent: Option<&ComputedStyle>,
        pseudo: Option<&PseudoElement>,
        cx: &MatchContext,
    ) -> ComputedStyle {
        // 1. collect matching declarations with their precedence
        struct Hit<'a> {
            decl: &'a Declaration,
            key: (u8, i64, Specificity, u32),
        }
        let inline: Vec<Declaration> = match (pseudo, doc.element(node).and_then(|e| e.attr("style"))) {
            (None, Some(s)) => expand_declarations(&parse_declaration_list(s)),
            _ => Vec::new(),
        };
        let mut hits: Vec<Hit> = Vec::new();
        let key = |origin: Origin, important: bool, layer: Option<usize>, spec: Specificity, order: u32| {
            let tier = match (origin, important) {
                (Origin::UserAgent, false) => 0,
                (Origin::Author, false) => 1,
                (Origin::Author, true) => 2,
                (Origin::UserAgent, true) => 3,
            };
            // layers: later wins for normal rules, earlier wins for !important; unlayered is outside them
            let l = match (important, layer) {
                (false, None) => i64::MAX,
                (false, Some(i)) => i as i64,
                (true, None) => i64::MIN,
                (true, Some(i)) => -(i as i64),
            };
            (tier, l, spec, order)
        };
        for e in &self.entries {
            if e.selector.pseudo_element.as_ref() != pseudo || !e.selector.matches(doc, node, cx) {
                continue;
            }
            let spec = e.selector.specificity();
            for d in e.decls.iter() {
                hits.push(Hit { decl: d, key: key(e.origin, d.important, e.layer, spec, e.order) });
            }
        }
        for d in inline.iter() {
            let spec = Specificity(u32::MAX, 0, 0);
            hits.push(Hit { decl: d, key: key(Origin::Author, d.important, None, spec, u32::MAX) });
        }
        // stable sort: equal keys (same rule twice) keep declaration order, later wins
        hits.sort_by(|a, b| a.key.cmp(&b.key));
        let mut winners: HashMap<&str, &Declaration> = HashMap::new();
        for h in &hits {
            winners.insert(h.decl.name.as_str(), h.decl);
        }

        // 2. custom properties: inherit, then resolve this element's own (var() inside them too)
        let inherited_custom: HashMap<String, Value> = parent
            .map(|p| p.props.iter().filter(|(k, _)| k.starts_with("--")).map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let declared_custom: HashMap<String, Value> =
            winners.iter().filter(|(k, _)| k.starts_with("--")).map(|(k, d)| (k.to_string(), d.value.clone())).collect();
        let mut custom = inherited_custom.clone();
        let mut done = HashMap::new();
        for name in declared_custom.keys() {
            match resolve_custom(name, &declared_custom, &inherited_custom, &mut done, &mut Vec::new()) {
                Some(v) => {
                    custom.insert(name.clone(), v);
                }
                None => {
                    custom.remove(name);
                }
            }
        }

        // 3. regular properties
        let mut props: HashMap<String, Value> = custom;
        for (name, decl) in &winners {
            if name.starts_with("--") {
                continue;
            }
            let Some(value) = substitute_vars(&decl.value, &mut |n| props.get(n).cloned()) else {
                // invalid at computed-value time: behaves like `unset`
                if is_inherited(name) {
                    if let Some(v) = parent.and_then(|p| p.props.get(*name)) {
                        props.insert(name.to_string(), v.clone());
                    }
                }
                continue;
            };
            let kw = value::parse_keyword(&value);
            match kw.as_deref() {
                Some("inherit") => {
                    if let Some(v) = parent.and_then(|p| p.props.get(*name)) {
                        props.insert(name.to_string(), v.clone());
                    }
                }
                Some("initial") => {}
                Some("unset" | "revert" | "revert-layer") => {
                    if is_inherited(name) {
                        if let Some(v) = parent.and_then(|p| p.props.get(*name)) {
                            props.insert(name.to_string(), v.clone());
                        }
                    }
                }
                _ => {
                    props.insert(name.to_string(), value);
                }
            }
        }
        // 4. inheritance for everything that was not set
        if let Some(p) = parent {
            for name in INHERITED {
                if !props.contains_key(*name) {
                    if let Some(v) = p.props.get(*name) {
                        props.insert(name.to_string(), v.clone());
                    }
                }
            }
        }
        ComputedStyle { props }
    }
}

// ---- var() --------------------------------------------------------------------------

/// Replaces every `var(--x, fallback)`. Returns `None` if a variable is missing with no fallback.
fn substitute_vars(comps: &[Component], lookup: &mut dyn FnMut(&str) -> Option<Value>) -> Option<Value> {
    let mut out = Vec::with_capacity(comps.len());
    for c in comps {
        match c {
            Component::Function(f) if f.name.eq_ignore_ascii_case("var") => {
                let args = trim_ws(&f.args);
                let name = args.first().and_then(Component::ident)?;
                let fallback = args.iter().position(Component::is_comma).map(|i| trim_ws(&args[i + 1..]));
                match lookup(name) {
                    Some(v) => out.extend(v),
                    None => out.extend(substitute_vars(fallback?, lookup)?),
                }
            }
            Component::Function(f) => {
                out.push(Component::Function(Function { name: f.name.clone(), args: substitute_vars(&f.args, lookup)? }))
            }
            Component::Block(b) => out.push(Component::Block(crate::css::syntax::Block {
                kind: b.kind,
                contents: substitute_vars(&b.contents, lookup)?,
            })),
            c => out.push(c.clone()),
        }
    }
    Some(out)
}

fn resolve_custom(
    name: &str,
    declared: &HashMap<String, Value>,
    inherited: &HashMap<String, Value>,
    done: &mut HashMap<String, Option<Value>>,
    stack: &mut Vec<String>,
) -> Option<Value> {
    if let Some(r) = done.get(name) {
        return r.clone();
    }
    let Some(raw) = declared.get(name) else { return inherited.get(name).cloned() };
    if stack.iter().any(|s| s == name) {
        return None; // a cycle makes every variable in it invalid
    }
    stack.push(name.to_string());
    let out = substitute_vars(raw, &mut |n| resolve_custom(n, declared, inherited, done, stack));
    stack.pop();
    done.insert(name.to_string(), out.clone());
    out
}

// ---- shorthands ---------------------------------------------------------------------

/// Expands the four-sided shorthands (`margin: 1px 2px` -> `margin-top: 1px; margin-right: 2px; ...`).
/// Values containing `var()` are left alone (they cannot be split before substitution).
fn expand_declarations(decls: &[Declaration]) -> Vec<Declaration> {
    let mut out = Vec::with_capacity(decls.len());
    for d in decls {
        let sides: Option<[&str; 4]> = match d.name.as_str() {
            "margin" => Some(["margin-top", "margin-right", "margin-bottom", "margin-left"]),
            "padding" => Some(["padding-top", "padding-right", "padding-bottom", "padding-left"]),
            "inset" => Some(["top", "right", "bottom", "left"]),
            "border-width" => Some(["border-top-width", "border-right-width", "border-bottom-width", "border-left-width"]),
            "border-color" => Some(["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"]),
            "border-style" => Some(["border-top-style", "border-right-style", "border-bottom-style", "border-left-style"]),
            _ => None,
        };
        let parts: Vec<Value> = trim_ws(&d.value).split(Component::is_whitespace).filter(|p| !p.is_empty()).map(<[_]>::to_vec).collect();
        let has_var = crate::css::syntax::components_to_css(&d.value).contains("var(");
        match sides {
            Some(names) if !has_var && (1..=4).contains(&parts.len()) && !matches!(value::parse_keyword(&d.value).as_deref(), Some("inherit" | "initial" | "unset")) => {
                let pick = match parts.len() {
                    1 => [0, 0, 0, 0],
                    2 => [0, 1, 0, 1],
                    3 => [0, 1, 2, 1],
                    _ => [0, 1, 2, 3],
                };
                for (name, i) in names.iter().zip(pick) {
                    out.push(Declaration { name: name.to_string(), value: parts[i].clone(), important: d.important });
                }
            }
            _ => out.push(d.clone()),
        }
    }
    out
}

// ---- @media / @supports -------------------------------------------------------------

/// Evaluates a media query list such as `screen and (min-width: 600px), print`.
pub fn media_matches(prelude: &[Component], env: &MediaEnv) -> bool {
    let prelude = trim_ws(prelude);
    prelude.is_empty() || crate::css::syntax::split_commas(prelude).into_iter().any(|q| query_matches(trim_ws(q), env))
}

fn query_matches(q: &[Component], env: &MediaEnv) -> bool {
    let (mut negate, mut ok) = (false, true);
    for c in q.iter().filter(|c| !c.is_whitespace()) {
        match c {
            Component::Token(Token::Ident(i)) => match i.to_ascii_lowercase().as_str() {
                "not" => negate = true,
                "only" | "and" => {}
                "all" | "screen" => {}
                "print" => ok &= env.print,
                _ => ok = false, // tv, speech, ... and anything unknown
            },
            Component::Block(b) if b.kind == BlockKind::Paren => ok &= feature_matches(&b.contents, env),
            _ => ok = false,
        }
    }
    ok != negate
}

fn feature_matches(contents: &[Component], env: &MediaEnv) -> bool {
    let c: Vec<&Component> = contents.iter().filter(|c| !c.is_whitespace()).collect();
    // `(prefers-color-scheme: dark)`, `(min-width: 600px)`
    if let Some(colon) = c.iter().position(|x| matches!(x, Component::Token(Token::Colon))) {
        let Some(name) = c.first().and_then(|x| x.ident()) else { return false };
        let val: Vec<Component> = c[colon + 1..].iter().map(|x| (*x).clone()).collect();
        let name = name.to_ascii_lowercase();
        let kw = value::parse_keyword(&val);
        let px = value::parse_length(&val).map(|l| l.to_px(&LengthContext::default()));
        return match name.as_str() {
            "width" => px == Some(env.width),
            "min-width" => px.is_some_and(|p| env.width >= p),
            "max-width" => px.is_some_and(|p| env.width <= p),
            "height" => px == Some(env.height),
            "min-height" => px.is_some_and(|p| env.height >= p),
            "max-height" => px.is_some_and(|p| env.height <= p),
            "prefers-color-scheme" => kw.as_deref() == Some(if env.dark { "dark" } else { "light" }),
            "orientation" => kw.as_deref() == Some(if env.width >= env.height { "landscape" } else { "portrait" }),
            "prefers-reduced-motion" => kw.as_deref() == Some("no-preference"),
            "hover" | "any-hover" => kw.as_deref() == Some("hover"),
            "pointer" | "any-pointer" => kw.as_deref() == Some("fine"),
            _ => false,
        };
    }
    // range syntax: `(width >= 600px)`, `(400px <= width <= 700px)`
    let mut items: Vec<f64> = Vec::new();
    let mut ops: Vec<&'static str> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            Component::Token(Token::Ident(n)) => match n.to_ascii_lowercase().as_str() {
                "width" => items.push(env.width),
                "height" => items.push(env.height),
                _ => return false,
            },
            x if value::length_of(x).is_some() => items.push(value::length_of(x).unwrap().to_px(&LengthContext::default())),
            Component::Token(Token::Delim(d @ ('<' | '>' | '='))) => {
                let eq = if *d == '=' { false } else { c.get(i + 1).is_some_and(|n| n.is_delim('=')) };
                ops.push(match (d, eq) {
                    ('<', false) => "<",
                    ('<', true) => "<=",
                    ('>', false) => ">",
                    ('>', true) => ">=",
                    _ => "=",
                });
                if eq {
                    i += 1;
                }
            }
            _ => return false,
        }
        i += 1;
    }
    if items.len() != ops.len() + 1 || ops.is_empty() || ops.len() > 2 {
        return false;
    }
    ops.iter().enumerate().all(|(k, op)| {
        let (a, b) = (items[k], items[k + 1]);
        match *op {
            "<" => a < b,
            "<=" => a <= b,
            ">" => a > b,
            ">=" => a >= b,
            _ => a == b,
        }
    })
}

/// `@supports`: we cannot know what a renderer will support, so declarations count as supported
/// and `selector()` is checked with our own parser. `not`/`and`/`or` are honored.
pub fn supports_matches(prelude: &[Component]) -> bool {
    let mut result: Option<bool> = None;
    let (mut negate, mut op_or) = (false, false);
    for c in prelude.iter().filter(|c| !c.is_whitespace()) {
        let term = match c {
            Component::Token(Token::Ident(i)) => {
                match i.to_ascii_lowercase().as_str() {
                    "not" => negate = true,
                    "or" => op_or = true,
                    _ => {}
                }
                continue;
            }
            Component::Block(b) if b.kind == BlockKind::Paren => {
                let inner = trim_ws(&b.contents);
                if matches!(inner.first(), Some(Component::Block(_))) || inner.first().and_then(Component::ident).is_some_and(|i| i.eq_ignore_ascii_case("not")) {
                    supports_matches(inner)
                } else {
                    true
                }
            }
            Component::Function(f) if f.name.eq_ignore_ascii_case("selector") => SelectorList::parse(&crate::css::syntax::components_to_css(&f.args)).is_ok(),
            _ => false,
        };
        let term = term != negate;
        negate = false;
        result = Some(match result {
            None => term,
            Some(r) if op_or => r || term,
            Some(r) => r && term,
        });
        op_or = false;
    }
    result.unwrap_or(false)
}

impl Cascade {
    /// Builds the cascade from the `<style>` and `<link rel=stylesheet>` elements of `doc`
    /// (UA sheet first). Also returns the stylesheet URLs to fetch (`<link href>` and `@import`).
    pub fn from_document(document: &Document, env: MediaEnv) -> (Cascade, Vec<String>) {
        let mut cascade = Cascade::with_ua(env);
        let mut external = Vec::new();
        for n in document.descendant_elements(document.root()) {
            let el = document.element(n).unwrap();
            if !el.is_html("style") && !el.is_html("link") {
                continue;
            }
            if let Some(media) = el.attr("media") {
                if !media_matches(&parse_components(media), &env) {
                    continue;
                }
            }
            if el.is_html("style") {
                if el.attr("type").is_none_or(|t| t.is_empty() || t.eq_ignore_ascii_case("text/css")) {
                    cascade.add_css(Origin::Author, &document.text_content(n));
                }
            } else if el.attr("rel").is_some_and(|r| r.split_ascii_whitespace().any(|w| w.eq_ignore_ascii_case("stylesheet"))) {
                if let Some(h) = el.attr("href") {
                    external.push(h.to_string());
                }
            }
        }
        external.extend(cascade.imports.iter().cloned());
        (cascade, external)
    }
}

/// A document with its computed styles, borrowed (what layout needs; see [`Page::as_ref`]).
#[derive(Clone, Copy)]
pub struct PageRef<'a> {
    pub document: &'a Document,
    pub styles: &'a StyleMap,
}

impl<'a> PageRef<'a> {
    pub fn style(&self, node: NodeId) -> Option<&'a ComputedStyle> {
        self.styles.get(node)
    }
}

// ---- Page: the convenient entry point -----------------------------------------------

/// HTML text -> document + author styles from its `<style>` elements, cascaded.
pub struct Page {
    pub document: Document,
    pub cascade: Cascade,
    pub styles: StyleMap,
    /// `<link rel=stylesheet href=...>` targets, in order. Weblo does no I/O: fetch them and call
    /// [`Page::add_stylesheet`] (then they apply in the order added, after the `<style>` elements).
    pub external_stylesheets: Vec<String>,
}

impl Page {
    pub fn from_html(html: &str, env: MediaEnv) -> Page {
        let document = crate::html::parse(html);
        let (cascade, external) = Cascade::from_document(&document, env);
        let styles = cascade.compute_all(&document, &MatchContext::default());
        Page { document, cascade, styles, external_stylesheets: external }
    }

    /// A borrowed view (document + styles) for code that only reads.
    pub fn as_ref(&self) -> PageRef<'_> {
        PageRef { document: &self.document, styles: &self.styles }
    }

    /// Adds a fetched stylesheet and recomputes every style.
    pub fn add_stylesheet(&mut self, css: &str) {
        self.cascade.add_css(Origin::Author, css);
        self.restyle(&MatchContext::default());
    }

    /// Recomputes all styles, for example after hover/focus changed (pass a state provider in `cx`).
    pub fn restyle(&mut self, cx: &MatchContext) {
        self.styles = self.cascade.compute_all(&self.document, cx);
    }

    pub fn style(&self, node: NodeId) -> Option<&ComputedStyle> {
        self.styles.get(node)
    }

    /// Text of every `<script>` in document order, with its `src` if it has one.
    pub fn scripts(&self) -> Vec<(Option<String>, String)> {
        self.document
            .get_elements_by_tag_name("script")
            .into_iter()
            .map(|n| (self.document.element(n).and_then(|e| e.attr("src")).map(str::to_string), self.document.text_content(n)))
            .collect()
    }
}
