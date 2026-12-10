//! Turning a `Document` back into HTML text, and into a readable debug tree.

use crate::dom::{Document, Namespace, NodeId, NodeKind};

const VOID: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input", "keygen", "link", "meta",
    "param", "source", "track", "wbr",
];

/// Elements whose text is written out exactly as stored (no `&lt;` escaping).
const RAW_TEXT: &[&str] = &["style", "script", "xmp", "iframe", "noembed", "noframes", "plaintext"];

fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{A0}' => out.push_str("&nbsp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{A0}' => out.push_str("&nbsp;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

impl Document {
    /// The whole document as HTML (including the doctype, if there was one).
    pub fn to_html(&self) -> String {
        self.inner_html(self.root())
    }

    /// The children of `id`, serialized.
    pub fn inner_html(&self, id: NodeId) -> String {
        let mut out = String::new();
        for &c in self.children(id) {
            self.write_node(c, &mut out);
        }
        out
    }

    /// `id` itself and everything below it, serialized.
    pub fn outer_html(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.write_node(id, &mut out);
        out
    }

    fn write_node(&self, id: NodeId, out: &mut String) {
        match self.kind(id) {
            NodeKind::Document => {
                for &c in self.children(id) {
                    self.write_node(c, out);
                }
            }
            NodeKind::Doctype { name, .. } => {
                out.push_str("<!DOCTYPE ");
                out.push_str(name);
                out.push('>');
            }
            NodeKind::Comment(c) => {
                out.push_str("<!--");
                out.push_str(c);
                out.push_str("-->");
            }
            NodeKind::Text(t) => {
                let raw = self
                    .parent(id)
                    .and_then(|p| self.element(p))
                    .is_some_and(|e| e.ns == Namespace::Html && RAW_TEXT.contains(&e.name.as_str()));
                if raw {
                    out.push_str(t);
                } else {
                    escape_text(t, out);
                }
            }
            NodeKind::Element(e) => {
                out.push('<');
                out.push_str(&e.name);
                for a in &e.attrs {
                    out.push(' ');
                    out.push_str(&a.name);
                    out.push_str("=\"");
                    escape_attr(&a.value, out);
                    out.push('"');
                }
                out.push('>');
                if e.ns == Namespace::Html && VOID.contains(&e.name.as_str()) {
                    return;
                }
                for &c in self.children(id) {
                    self.write_node(c, out);
                }
                out.push_str("</");
                out.push_str(&e.name);
                out.push('>');
            }
        }
    }

    /// An indented outline in the format the html5lib test-suite uses. Handy for tests and
    /// for eyeballing what the parser built:
    ///
    /// ```text
    /// | <html>
    /// |   <head>
    /// |   <body>
    /// |     <p>
    /// |       class="intro"
    /// |       "Hello"
    /// ```
    pub fn debug_tree(&self) -> String {
        let mut out = String::new();
        for &c in self.children(self.root()) {
            self.write_debug(c, 0, &mut out);
        }
        out
    }

    fn write_debug(&self, id: NodeId, depth: usize, out: &mut String) {
        let pad = "  ".repeat(depth);
        match self.kind(id) {
            NodeKind::Document => {}
            NodeKind::Doctype { name, .. } => out.push_str(&format!("| {pad}<!DOCTYPE {name}>\n")),
            NodeKind::Comment(c) => out.push_str(&format!("| {pad}<!-- {c} -->\n")),
            NodeKind::Text(t) => out.push_str(&format!("| {pad}\"{t}\"\n")),
            NodeKind::Element(e) => {
                let prefix = match e.ns {
                    Namespace::Html => "",
                    Namespace::Svg => "svg ",
                    Namespace::MathMl => "math ",
                };
                out.push_str(&format!("| {pad}<{prefix}{}>\n", e.name));
                let mut attrs: Vec<_> = e.attrs.iter().collect();
                attrs.sort_by(|a, b| a.name.cmp(&b.name));
                for a in attrs {
                    out.push_str(&format!("| {pad}  {}=\"{}\"\n", a.name, a.value));
                }
                for &c in self.children(id) {
                    self.write_debug(c, depth + 1, out);
                }
            }
        }
    }
}
