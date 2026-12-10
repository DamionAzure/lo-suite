//! Tree builder: turns the token stream into a `Document`.
//!
//! This is the forgiving, practical subset of the HTML5 tree-construction algorithm:
//!
//! * `<html>`, `<head>`, `<body>` always exist, created implicitly when you leave them out.
//! * Elements close each other the way browsers do (`<p>` before a `<div>`, `<li>` before
//!   the next `<li>`, `<td>` before the next `<td>`, `<option>`, `<dd>`/`<dt>`, headings...).
//! * Table structure gets its implied `<tbody>`/`<tr>`, and stray content in a table is
//!   foster-parented in front of the table, like browsers do.
//! * `<script>`, `<style>`, `<textarea>`, `<title>` and friends switch the tokenizer to raw text.
//! * Inline `<svg>` / `<math>` get their own namespace and camelCase names.
//!
//! Not implemented (see the README): the adoption agency algorithm and "reconstruct the
//! active formatting elements" (so misnested `<b><p></b>` differs from browsers),
//! `<select>`/`<frameset>` insertion modes, and `<template>` content fragments.

use super::tokenizer::{ParseError, RawKind, Token, Tokenizer};
use crate::dom::{Attr, Document, Element, Namespace, NodeId, NodeKind, QuirksMode};

/// The result of parsing: the tree, plus every recoverable problem that was noticed.
pub struct Parsed {
    pub document: Document,
    pub errors: Vec<ParseError>,
}

pub fn parse(input: &str) -> Parsed {
    // Spec preprocessing: CRLF and lone CR both become LF.
    let src = if input.contains('\r') { input.replace("\r\n", "\n").replace('\r', "\n") } else { input.to_string() };
    let mut b = Builder::new(&src);
    b.run();
    let mut errors = std::mem::take(&mut b.tok.errors);
    errors.append(&mut b.errors);
    errors.sort_by_key(|e| e.pos);
    Parsed { document: b.doc, errors }
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    /// Before `<body>` has started: we are in `<html>`/`<head>`.
    BeforeBody,
    InBody,
}

#[derive(Clone, Copy)]
enum Scope {
    Default,
    Button,
    ListItem,
    Table,
}

const VOID: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input", "keygen", "link", "meta",
    "param", "source", "track", "wbr",
];

const SPECIAL: &[&str] = &[
    "address", "applet", "area", "article", "aside", "base", "basefont", "bgsound", "blockquote", "body", "br", "button",
    "caption", "center", "col", "colgroup", "dd", "details", "dir", "div", "dl", "dt", "embed", "fieldset", "figcaption",
    "figure", "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head", "header", "hgroup", "hr",
    "html", "iframe", "img", "input", "keygen", "li", "link", "listing", "main", "marquee", "menu", "meta", "nav",
    "noembed", "noframes", "noscript", "object", "ol", "p", "param", "plaintext", "pre", "script", "search", "section",
    "select", "source", "style", "summary", "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead",
    "title", "tr", "track", "ul", "wbr", "xmp",
];

const IMPLIED_END: &[&str] = &["dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc"];

/// End tags that simply close the matching element if it is "in scope".
const BLOCK_END: &[&str] = &[
    "address", "article", "aside", "blockquote", "button", "center", "details", "dialog", "dir", "div", "dl", "fieldset",
    "figcaption", "figure", "footer", "form", "header", "hgroup", "listing", "main", "menu", "nav", "ol", "pre", "search",
    "section", "summary", "ul",
];

const FOREIGN_BREAKOUT: &[&str] = &[
    "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em", "embed", "h1", "h2", "h3",
    "h4", "h5", "h6", "head", "hr", "i", "img", "li", "listing", "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s",
    "small", "span", "strong", "strike", "sub", "sup", "table", "tt", "u", "ul", "var",
];

const SVG_TAGS: &[&str] = &[
    "altGlyph", "altGlyphDef", "altGlyphItem", "animateColor", "animateMotion", "animateTransform", "clipPath",
    "feBlend", "feColorMatrix", "feComponentTransfer", "feComposite", "feConvolveMatrix", "feDiffuseLighting",
    "feDisplacementMap", "feDistantLight", "feDropShadow", "feFlood", "feFuncA", "feFuncB", "feFuncG", "feFuncR",
    "feGaussianBlur", "feImage", "feMerge", "feMergeNode", "feMorphology", "feOffset", "fePointLight",
    "feSpecularLighting", "feSpotLight", "feTile", "feTurbulence", "foreignObject", "glyphRef", "linearGradient",
    "radialGradient", "textPath",
];

const SVG_ATTRS: &[&str] = &[
    "attributeName", "attributeType", "baseFrequency", "baseProfile", "calcMode", "clipPathUnits", "diffuseConstant",
    "edgeMode", "filterUnits", "glyphRef", "gradientTransform", "gradientUnits", "kernelMatrix", "kernelUnitLength",
    "keyPoints", "keySplines", "keyTimes", "lengthAdjust", "limitingConeAngle", "markerHeight", "markerUnits",
    "markerWidth", "maskContentUnits", "maskUnits", "numOctaves", "pathLength", "patternContentUnits",
    "patternTransform", "patternUnits", "pointsAtX", "pointsAtY", "pointsAtZ", "preserveAlpha",
    "preserveAspectRatio", "primitiveUnits", "refX", "refY", "repeatCount", "repeatDur", "requiredExtensions",
    "requiredFeatures", "specularConstant", "specularExponent", "spreadMethod", "startOffset", "stdDeviation",
    "stitchTiles", "surfaceScale", "systemLanguage", "tableValues", "targetX", "targetY", "textLength", "viewBox",
    "viewTarget", "xChannelSelector", "yChannelSelector", "zoomAndPan",
];

fn fix_case(lower: &str, table: &'static [&'static str]) -> Option<&'static str> {
    table.iter().copied().find(|c| c.eq_ignore_ascii_case(lower))
}

fn is_ws_str(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b' ' | b'\t' | b'\n' | 0x0C | b'\r'))
}

fn is_heading(name: &str) -> bool {
    matches!(name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

struct Builder<'a> {
    doc: Document,
    tok: Tokenizer<'a>,
    errors: Vec<ParseError>,
    /// The "stack of open elements": the path from `<html>` down to where we are now.
    stack: Vec<NodeId>,
    phase: Phase,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    /// `<pre>`, `<listing>` and `<textarea>` swallow a newline right after the start tag.
    skip_newline: bool,
    seen_doctype: bool,
}

impl<'a> Builder<'a> {
    fn new(src: &'a str) -> Self {
        let mut doc = Document::new();
        doc.quirks = QuirksMode::Quirks; // until a proper doctype says otherwise
        Builder {
            doc,
            tok: Tokenizer::new(src),
            errors: Vec::new(),
            stack: Vec::new(),
            phase: Phase::BeforeBody,
            html: None,
            head: None,
            body: None,
            skip_newline: false,
            seen_doctype: false,
        }
    }

    fn run(&mut self) {
        loop {
            let token = self.tok.next_token();
            let skip = std::mem::take(&mut self.skip_newline);
            match token {
                Token::Eof => break,
                Token::Doctype { name, public_id, system_id } => self.doctype(name, public_id, system_id),
                Token::Comment(c) => self.comment(c),
                Token::Text(s) => self.text(s, skip),
                Token::StartTag { name, attrs, self_closing } => self.start_tag(name, attrs, self_closing),
                Token::EndTag { name } => self.end_tag(&name),
            }
        }
        // Even an empty document gets html > head + body.
        self.start_body(Vec::new());
    }

    fn error(&mut self, message: &'static str) {
        self.errors.push(ParseError { pos: 0, message });
    }

    // ---- small helpers ----------------------------------------------------------------

    fn current(&self) -> Option<NodeId> {
        self.stack.last().copied()
    }

    fn element(&self, id: NodeId) -> &Element {
        self.doc.element(id).expect("the stack only holds elements")
    }

    /// Name of an HTML-namespace element, or `""` for SVG/MathML ones (so they never match HTML rules).
    fn html_name(&self, id: NodeId) -> &str {
        let e = self.element(id);
        if e.ns == Namespace::Html { e.name.as_str() } else { "" }
    }

    fn current_name(&self) -> &str {
        self.current().map_or("", |c| self.html_name(c))
    }

    fn is_special(&self, id: NodeId) -> bool {
        SPECIAL.contains(&self.html_name(id))
    }

    fn pop(&mut self) {
        self.stack.pop();
    }

    fn merge_attrs(&mut self, id: NodeId, attrs: Vec<Attr>) {
        if let Some(el) = self.doc.element_mut(id) {
            for a in attrs {
                if !el.has_attr(&a.name) {
                    el.attrs.push(a);
                }
            }
        }
    }

    // ---- the html / head / body skeleton ----------------------------------------------

    fn ensure_html(&mut self, attrs: Vec<Attr>) -> NodeId {
        if let Some(h) = self.html {
            self.merge_attrs(h, attrs);
            return h;
        }
        let id = self.doc.create(NodeKind::Element(Element { name: "html".into(), ns: Namespace::Html, attrs }));
        let root = self.doc.root();
        self.doc.append(root, id);
        self.stack.push(id);
        self.html = Some(id);
        id
    }

    /// Makes `<head>` exist and be the current node (for head-only elements like `<meta>`).
    fn enter_head(&mut self, attrs: Vec<Attr>) {
        let html = self.ensure_html(Vec::new());
        let head = match self.head {
            Some(h) => {
                self.merge_attrs(h, attrs);
                h
            }
            None => {
                let id = self.doc.create(NodeKind::Element(Element { name: "head".into(), ns: Namespace::Html, attrs }));
                self.doc.append(html, id);
                self.head = Some(id);
                id
            }
        };
        if !self.stack.contains(&head) {
            self.stack.push(head);
        }
    }

    /// Leaves the head and begins `<body>` (created now if it does not exist yet).
    fn start_body(&mut self, attrs: Vec<Attr>) {
        if self.phase == Phase::InBody {
            if let Some(b) = self.body {
                self.merge_attrs(b, attrs);
            }
            return;
        }
        let html = self.ensure_html(Vec::new());
        if self.head.is_none() {
            self.enter_head(Vec::new());
        }
        self.stack.truncate(1); // back to just <html>
        let id = self.doc.create(NodeKind::Element(Element { name: "body".into(), ns: Namespace::Html, attrs }));
        self.doc.append(html, id);
        self.stack.push(id);
        self.body = Some(id);
        self.phase = Phase::InBody;
    }

    // ---- inserting nodes --------------------------------------------------------------

    /// Where new nodes go. Normally the current node; with `foster`, content that is not allowed
    /// directly inside `<table>`/`<tbody>`/`<tr>` goes in front of the table instead.
    fn insertion_point(&self, foster: bool) -> (NodeId, Option<NodeId>) {
        let cur = self.current().unwrap_or(self.doc.root());
        if foster && matches!(self.current_name(), "table" | "tbody" | "thead" | "tfoot" | "tr") {
            if let Some(&table) = self.stack.iter().rev().find(|&&n| self.html_name(n) == "table") {
                if let Some(parent) = self.doc.parent(table) {
                    return (parent, Some(table));
                }
            }
        }
        (cur, None)
    }

    fn insert_element(&mut self, el: Element, foster: bool) -> NodeId {
        let (parent, before) = self.insertion_point(foster);
        let id = self.doc.create(NodeKind::Element(el));
        self.doc.insert_before(parent, id, before);
        self.stack.push(id);
        id
    }

    /// Opens an HTML element: inserts it, pushes it, and switches the tokenizer for raw-text elements.
    fn open(&mut self, name: &str, attrs: Vec<Attr>, foster: bool) -> NodeId {
        let id = self.insert_element(Element { name: name.to_string(), ns: Namespace::Html, attrs }, foster);
        match name {
            "title" | "textarea" => self.tok.set_raw(RawKind::Rcdata, name),
            "style" | "xmp" | "iframe" | "noembed" | "noframes" | "script" => self.tok.set_raw(RawKind::RawText, name),
            "plaintext" => self.tok.set_raw(RawKind::Plaintext, name),
            _ => {}
        }
        id
    }

    fn open_void(&mut self, name: &str, attrs: Vec<Attr>) {
        self.open(name, attrs, true);
        self.pop();
    }

    fn comment(&mut self, text: String) {
        let id = self.doc.create(NodeKind::Comment(text));
        let parent = if self.html.is_none() { self.doc.root() } else { self.current().unwrap_or(self.doc.root()) };
        self.doc.append(parent, id);
    }

    fn doctype(&mut self, name: Option<String>, public_id: Option<String>, system_id: Option<String>) {
        if self.seen_doctype || self.html.is_some() {
            self.error("unexpected-doctype");
            return;
        }
        self.seen_doctype = true;
        self.doc.quirks = if name.as_deref() == Some("html") { QuirksMode::NoQuirks } else { QuirksMode::Quirks };
        let id = self.doc.create(NodeKind::Doctype {
            name: name.unwrap_or_default(),
            public_id: public_id.unwrap_or_default(),
            system_id: system_id.unwrap_or_default(),
        });
        let root = self.doc.root();
        self.doc.append(root, id);
    }

    fn text(&mut self, mut s: String, skip_newline: bool) {
        if skip_newline && s.starts_with('\n') {
            s.remove(0);
        }
        if s.is_empty() {
            return;
        }
        let all_ws = is_ws_str(&s);
        if self.phase == Phase::BeforeBody {
            // Inside <title>/<script>/<style> (current node is not html/head) text is just text.
            let in_head_element = !matches!(self.current_name(), "" | "html" | "head");
            if !in_head_element {
                if all_ws {
                    if self.current_name() == "head" {
                        let (p, b) = self.insertion_point(false);
                        self.doc.insert_text(p, b, &s);
                    }
                    return; // whitespace between <html> and <body> carries no meaning
                }
                self.start_body(Vec::new());
            }
        }
        let (p, b) = self.insertion_point(!all_ws);
        self.doc.insert_text(p, b, &s);
    }

    // ---- scope & stack manipulation ---------------------------------------------------

    fn is_scope_boundary(&self, id: NodeId, scope: Scope) -> bool {
        let e = self.element(id);
        match e.ns {
            Namespace::Html => {
                let n = e.name.as_str();
                match scope {
                    Scope::Table => matches!(n, "html" | "table" | "template"),
                    _ => {
                        matches!(
                            n,
                            "applet" | "caption" | "html" | "table" | "td" | "th" | "marquee" | "object" | "template"
                        ) || (matches!(scope, Scope::Button) && n == "button")
                            || (matches!(scope, Scope::ListItem) && matches!(n, "ol" | "ul"))
                    }
                }
            }
            Namespace::Svg => !matches!(scope, Scope::Table) && matches!(e.name.as_str(), "foreignObject" | "desc" | "title"),
            Namespace::MathMl => {
                !matches!(scope, Scope::Table) && matches!(e.name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext" | "annotation-xml")
            }
        }
    }

    fn in_scope(&self, target: &str, scope: Scope) -> bool {
        for &n in self.stack.iter().rev() {
            if self.html_name(n) == target {
                return true;
            }
            if self.is_scope_boundary(n, scope) {
                return false;
            }
        }
        false
    }

    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        while let Some(c) = self.current() {
            let n = self.html_name(c);
            if IMPLIED_END.contains(&n) && Some(n) != except {
                self.pop();
            } else {
                break;
            }
        }
    }

    /// Pops elements until (and including) one named `name`.
    fn pop_until(&mut self, name: &str) {
        while let Some(c) = self.current() {
            let found = self.html_name(c) == name;
            self.pop();
            if found {
                break;
            }
        }
    }

    fn close_p(&mut self) {
        if self.in_scope("p", Scope::Button) {
            self.generate_implied_end_tags(Some("p"));
            self.pop_until("p");
        }
    }

    /// Pops until the current node is one of `names` (or `html`/`template`): used to jump back to
    /// the right level of a table before inserting a row or cell.
    fn clear_to(&mut self, names: &[&str]) {
        while let Some(c) = self.current() {
            let n = self.html_name(c);
            if names.contains(&n) || n == "html" || n == "template" {
                break;
            }
            self.pop();
        }
    }

    // ---- start tags -------------------------------------------------------------------

    fn start_tag(&mut self, name: String, attrs: Vec<Attr>, self_closing: bool) {
        if self.in_foreign_content() {
            let font_breakout =
                name == "font" && attrs.iter().any(|a| matches!(a.name.as_str(), "color" | "face" | "size"));
            if FOREIGN_BREAKOUT.contains(&name.as_str()) || font_breakout {
                // e.g. a <div> inside <svg>: leave the foreign content and carry on as HTML.
                while let Some(c) = self.current() {
                    let e = self.element(c);
                    if e.ns == Namespace::Html || self.is_integration_point(c) {
                        break;
                    }
                    self.pop();
                }
            } else {
                let ns = self.element(self.current().unwrap()).ns;
                return self.insert_foreign(&name, attrs, ns, self_closing);
            }
        }

        match name.as_str() {
            "html" => {
                self.ensure_html(attrs);
                return;
            }
            "head" => {
                if self.phase == Phase::BeforeBody {
                    self.enter_head(attrs);
                } else {
                    self.error("unexpected-head");
                }
                return;
            }
            "body" => {
                self.start_body(attrs);
                return;
            }
            "base" | "basefont" | "bgsound" | "link" | "meta" | "title" | "style" | "script" | "noscript" | "template"
            | "noframes"
                if self.phase == Phase::BeforeBody =>
            {
                self.enter_head(Vec::new());
                if VOID.contains(&name.as_str()) {
                    self.open_void(&name, attrs);
                } else {
                    self.open(&name, attrs, false);
                }
                return;
            }
            _ => {}
        }
        self.start_body(Vec::new());
        self.in_body_start(&name, attrs);
    }

    fn in_body_start(&mut self, name: &str, attrs: Vec<Attr>) {
        // A <colgroup> only holds <col>; anything else ends it.
        if self.current_name() == "colgroup" && name != "col" {
            self.pop();
        }
        match name {
            "image" => self.in_body_start("img", attrs),
            "address" | "article" | "aside" | "blockquote" | "center" | "details" | "dialog" | "dir" | "div" | "dl"
            | "fieldset" | "figcaption" | "figure" | "footer" | "header" | "hgroup" | "main" | "menu" | "nav" | "ol"
            | "p" | "search" | "section" | "summary" | "ul" | "form" | "xmp" | "plaintext" => {
                self.close_p();
                self.open(name, attrs, true);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.close_p();
                if is_heading(self.current_name()) {
                    self.error("nested-heading");
                    self.pop();
                }
                self.open(name, attrs, true);
            }
            "pre" | "listing" => {
                self.close_p();
                self.open(name, attrs, true);
                self.skip_newline = true;
            }
            "li" => {
                for i in (0..self.stack.len()).rev() {
                    let n = self.stack[i];
                    let nm = self.html_name(n);
                    if nm == "li" {
                        self.generate_implied_end_tags(Some("li"));
                        self.pop_until("li");
                        break;
                    }
                    if self.is_special(n) && !matches!(nm, "address" | "div" | "p") {
                        break;
                    }
                }
                self.close_p();
                self.open(name, attrs, true);
            }
            "dd" | "dt" => {
                for i in (0..self.stack.len()).rev() {
                    let n = self.stack[i];
                    let nm = self.html_name(n);
                    if nm == "dd" || nm == "dt" {
                        let nm = nm.to_string();
                        self.generate_implied_end_tags(Some(&nm));
                        self.pop_until(&nm);
                        break;
                    }
                    if self.is_special(n) && !matches!(nm, "address" | "div" | "p") {
                        break;
                    }
                }
                self.close_p();
                self.open(name, attrs, true);
            }
            "button" => {
                if self.in_scope("button", Scope::Default) {
                    self.generate_implied_end_tags(None);
                    self.pop_until("button");
                }
                self.open(name, attrs, true);
            }
            "a" => {
                // Simplified: an <a> inside an open <a> closes the outer one.
                for i in (0..self.stack.len()).rev() {
                    let n = self.stack[i];
                    if self.html_name(n) == "a" {
                        self.stack.truncate(i);
                        break;
                    }
                    if self.is_scope_boundary(n, Scope::Default) {
                        break;
                    }
                }
                self.open(name, attrs, true);
            }
            "table" => {
                if self.doc.quirks == QuirksMode::NoQuirks {
                    self.close_p();
                }
                self.open(name, attrs, true);
            }
            "hr" => {
                self.close_p();
                self.open_void(name, attrs);
            }
            "caption" | "colgroup" | "col" | "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" => {
                self.table_start(name, attrs)
            }
            "option" => {
                if self.current_name() == "option" {
                    self.pop();
                }
                self.open(name, attrs, true);
            }
            "optgroup" => {
                if self.current_name() == "option" {
                    self.pop();
                }
                if self.current_name() == "optgroup" {
                    self.pop();
                }
                self.open(name, attrs, true);
            }
            "textarea" => {
                self.open(name, attrs, true);
                self.skip_newline = true;
            }
            "svg" => self.insert_foreign("svg", attrs, Namespace::Svg, false),
            "math" => self.insert_foreign("math", attrs, Namespace::MathMl, false),
            "frame" | "frameset" | "head" | "isindex" => self.error("ignored-start-tag"),
            n if VOID.contains(&n) => self.open_void(n, attrs),
            _ => {
                self.open(name, attrs, true);
            }
        }
    }

    fn table_start(&mut self, name: &str, attrs: Vec<Attr>) {
        if !self.in_scope("table", Scope::Table) {
            self.error("table-part-outside-table");
            return;
        }
        match name {
            "caption" | "colgroup" => {
                self.clear_to(&["table"]);
                self.open(name, attrs, false);
            }
            "col" => {
                if self.current_name() != "colgroup" {
                    self.clear_to(&["table"]);
                    self.open("colgroup", Vec::new(), false);
                }
                self.open_void("col", attrs);
            }
            "thead" | "tbody" | "tfoot" => {
                self.clear_to(&["table"]);
                self.open(name, attrs, false);
            }
            "tr" => {
                self.clear_to(&["tbody", "thead", "tfoot", "table"]);
                if self.current_name() == "table" {
                    self.open("tbody", Vec::new(), false);
                }
                self.open(name, attrs, false);
            }
            _ => {
                // td / th
                self.clear_to(&["tr", "tbody", "thead", "tfoot", "table"]);
                if self.current_name() == "table" {
                    self.open("tbody", Vec::new(), false);
                }
                if matches!(self.current_name(), "tbody" | "thead" | "tfoot") {
                    self.open("tr", Vec::new(), false);
                }
                self.open(name, attrs, false);
            }
        }
    }

    // ---- end tags ---------------------------------------------------------------------

    fn end_tag(&mut self, name: &str) {
        if self.html.is_none() && !matches!(name, "p" | "br") {
            return;
        }
        if self.in_foreign_content() && self.end_tag_foreign(name) {
            return;
        }
        match name {
            "html" | "body" => {} // the document keeps accepting content (it lands in <body>)
            "head" => {
                if self.phase == Phase::BeforeBody {
                    if let Some(h) = self.head {
                        if let Some(i) = self.stack.iter().position(|&n| n == h) {
                            self.stack.truncate(i);
                        }
                    }
                }
            }
            "br" => {
                self.error("end-tag-br");
                self.start_tag("br".into(), Vec::new(), false);
            }
            "p" => {
                self.start_body(Vec::new());
                if !self.in_scope("p", Scope::Button) {
                    self.error("end-tag-p-without-start");
                    self.open("p", Vec::new(), true);
                }
                self.close_p();
            }
            "li" => {
                if self.in_scope("li", Scope::ListItem) {
                    self.generate_implied_end_tags(Some("li"));
                    self.pop_until("li");
                }
            }
            "dd" | "dt" => {
                if self.in_scope(name, Scope::Default) {
                    self.generate_implied_end_tags(Some(name));
                    self.pop_until(name);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let any = ["h1", "h2", "h3", "h4", "h5", "h6"].iter().any(|h| self.in_scope(h, Scope::Default));
                if any {
                    self.generate_implied_end_tags(None);
                    while let Some(c) = self.current() {
                        let was_heading = is_heading(self.html_name(c));
                        self.pop();
                        if was_heading {
                            break;
                        }
                    }
                }
            }
            n if BLOCK_END.contains(&n) => {
                if self.in_scope(n, Scope::Default) {
                    self.generate_implied_end_tags(None);
                    self.pop_until(n);
                }
            }
            "table" | "tbody" | "thead" | "tfoot" | "tr" | "td" | "th" | "caption" | "colgroup" => {
                if self.in_scope(name, Scope::Table) {
                    self.generate_implied_end_tags(None);
                    self.pop_until(name);
                }
            }
            _ => self.any_other_end_tag(name),
        }
    }

    /// The generic rule: close the nearest open element of that name, unless a "special"
    /// element (like `<div>`) is in the way, in which case the end tag is ignored.
    fn any_other_end_tag(&mut self, name: &str) {
        for i in (0..self.stack.len()).rev() {
            let n = self.stack[i];
            if self.element(n).name.eq_ignore_ascii_case(name) {
                self.generate_implied_end_tags(Some(name));
                self.stack.truncate(i);
                return;
            }
            if self.is_special(n) {
                self.error("unmatched-end-tag");
                return;
            }
        }
    }

    // ---- SVG / MathML -----------------------------------------------------------------

    fn is_integration_point(&self, id: NodeId) -> bool {
        let e = self.element(id);
        match e.ns {
            Namespace::Svg => matches!(e.name.as_str(), "foreignObject" | "desc" | "title"),
            Namespace::MathMl => matches!(e.name.as_str(), "mi" | "mo" | "mn" | "ms" | "mtext"),
            Namespace::Html => false,
        }
    }

    /// Are new tags parsed by the foreign (SVG/MathML) rules right now?
    fn in_foreign_content(&self) -> bool {
        match self.current() {
            Some(c) => self.element(c).ns != Namespace::Html && !self.is_integration_point(c),
            None => false,
        }
    }

    fn insert_foreign(&mut self, name: &str, attrs: Vec<Attr>, ns: Namespace, self_closing: bool) {
        let name = if ns == Namespace::Svg { fix_case(name, SVG_TAGS).unwrap_or(name) } else { name };
        let attrs = attrs
            .into_iter()
            .map(|mut a| {
                match ns {
                    Namespace::Svg => {
                        if let Some(fixed) = fix_case(&a.name, SVG_ATTRS) {
                            a.name = fixed.to_string();
                        }
                    }
                    Namespace::MathMl if a.name == "definitionurl" => a.name = "definitionURL".to_string(),
                    _ => {}
                }
                a
            })
            .collect();
        self.insert_element(Element { name: name.to_string(), ns, attrs }, true);
        if self_closing {
            self.pop(); // <path d="..."/> really is empty in foreign content
        }
    }

    /// Returns true if the end tag was consumed by the foreign-content rules.
    fn end_tag_foreign(&mut self, name: &str) -> bool {
        for i in (0..self.stack.len()).rev() {
            let e = self.element(self.stack[i]);
            if e.ns == Namespace::Html {
                return false;
            }
            if e.name.eq_ignore_ascii_case(name) {
                self.stack.truncate(i);
                return true;
            }
        }
        false
    }
}
