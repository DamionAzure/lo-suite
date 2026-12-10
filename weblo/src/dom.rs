//! A small arena-based DOM.
//!
//! Rust trees are awkward with `Rc<RefCell<..>>` parent pointers, so Weblo stores every
//! node in one `Vec<Node>` and refers to nodes by index (`NodeId`). A `NodeId` is `Copy`,
//! cheap to store (selectors, style maps, hit-test tables all just hold ids), and can never
//! dangle because nodes are never freed while the `Document` lives.

use std::fmt;

/// Index of a node inside its `Document`. Only meaningful for the document that made it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub(crate) u32);

impl NodeId {
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// Rebuild an id from [`NodeId::index`] (for bindings that pass ids across a boundary).
    pub fn from_index(i: usize) -> NodeId {
        NodeId(i as u32)
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Which markup language an element belongs to. Only the HTML parser's foreign-content
/// rules care (inline `<svg>` and `<math>`), but selectors need it for case handling.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Namespace {
    Html,
    Svg,
    MathMl,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Attr {
    /// Lower-cased for HTML elements (the parser fixes SVG camelCase names like `viewBox`).
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Element {
    /// Local tag name. Lower-case for HTML (`div`), original camelCase for SVG (`foreignObject`).
    pub name: String,
    pub ns: Namespace,
    pub attrs: Vec<Attr>,
}

impl Element {
    pub fn new(name: &str, ns: Namespace) -> Self {
        Element { name: name.to_string(), ns, attrs: Vec::new() }
    }

    /// Value of attribute `name` (pass it lower-case).
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.name == name).map(|a| a.value.as_str())
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }

    pub fn id(&self) -> Option<&str> {
        self.attr("id")
    }

    /// The whitespace-separated tokens of the `class` attribute.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attr("class").unwrap_or("").split_ascii_whitespace()
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.classes().any(|c| c == class)
    }

    pub fn is_html(&self, name: &str) -> bool {
        self.ns == Namespace::Html && self.name == name
    }

    pub fn set_attr(&mut self, name: &str, value: &str) {
        match self.attrs.iter_mut().find(|a| a.name == name) {
            Some(a) => a.value = value.to_string(),
            None => self.attrs.push(Attr { name: name.to_string(), value: value.to_string() }),
        }
    }
}

#[derive(Clone, Debug)]
pub enum NodeKind {
    Document,
    Doctype { name: String, public_id: String, system_id: String },
    Element(Element),
    Text(String),
    Comment(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    pub kind: NodeKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QuirksMode {
    NoQuirks,
    Quirks,
}

#[derive(Clone, Debug)]
pub struct Document {
    nodes: Vec<Node>,
    pub quirks: QuirksMode,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    pub fn new() -> Self {
        Document {
            nodes: vec![Node { parent: None, children: Vec::new(), kind: NodeKind::Document }],
            quirks: QuirksMode::NoQuirks,
        }
    }

    /// The document node itself (the parent of `<!doctype>` and `<html>`).
    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    // ---- building ---------------------------------------------------------------------

    pub fn create(&mut self, kind: NodeKind) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node { parent: None, children: Vec::new(), kind });
        id
    }

    pub fn create_element(&mut self, name: &str, ns: Namespace) -> NodeId {
        self.create(NodeKind::Element(Element::new(name, ns)))
    }

    /// Append `child` as the last child of `parent`. `child` must not already have a parent.
    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        debug_assert!(self.nodes[child.index()].parent.is_none());
        self.nodes[child.index()].parent = Some(parent);
        self.nodes[parent.index()].children.push(child);
    }

    /// Insert `child` into `parent` right before `before` (or at the end if `before` is `None`).
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, before: Option<NodeId>) {
        let Some(before) = before else { return self.append(parent, child) };
        let pos = self.nodes[parent.index()]
            .children
            .iter()
            .position(|&c| c == before)
            .unwrap_or(self.nodes[parent.index()].children.len());
        self.nodes[child.index()].parent = Some(parent);
        self.nodes[parent.index()].children.insert(pos, child);
    }

    /// Add text under `parent` (before `before`, if given), merging with an adjacent text node
    /// the way browsers do, so `a<!-- -->b`-style splits are the only thing that makes two texts.
    pub fn insert_text(&mut self, parent: NodeId, before: Option<NodeId>, text: &str) {
        if text.is_empty() {
            return;
        }
        let kids = &self.nodes[parent.index()].children;
        let prev = match before {
            Some(b) => kids.iter().position(|&c| c == b).and_then(|p| p.checked_sub(1)).map(|p| kids[p]),
            None => kids.last().copied(),
        };
        if let Some(prev) = prev {
            if let NodeKind::Text(t) = &mut self.nodes[prev.index()].kind {
                t.push_str(text);
                return;
            }
        }
        let t = self.create(NodeKind::Text(text.to_string()));
        self.insert_before(parent, t, before);
    }

    // ---- mutating (for scripting: `removeChild`, `innerHTML = ...`, `cloneNode`) ----------

    /// Remove `id` from its parent (it stays in the arena, parentless, and can be re-inserted).
    pub fn detach(&mut self, id: NodeId) {
        if let Some(p) = self.nodes[id.index()].parent.take() {
            self.nodes[p.index()].children.retain(|&c| c != id);
        }
    }

    /// Detach every child of `id`.
    pub fn clear_children(&mut self, id: NodeId) {
        let kids = std::mem::take(&mut self.nodes[id.index()].children);
        for k in kids {
            self.nodes[k.index()].parent = None;
        }
    }

    /// Copy `src` (and, if `deep`, its subtree) out of `from` into this document as a parentless node.
    /// Works within one document too (`from` is then a clone of it, or a different one).
    pub fn import_node(&mut self, from: &Document, src: NodeId, deep: bool) -> NodeId {
        let id = self.create(from.nodes[src.index()].kind.clone());
        if deep {
            for &c in from.children(src) {
                let cc = self.import_node(from, c, true);
                self.append(id, cc);
            }
        }
        id
    }

    /// Replace the text of a text/comment node, or the data of any node's character data.
    pub fn set_character_data(&mut self, id: NodeId, text: &str) {
        match &mut self.nodes[id.index()].kind {
            NodeKind::Text(t) | NodeKind::Comment(t) => *t = text.to_string(),
            _ => {}
        }
    }

    /// Parse `html` as the children of a `<body>` and return the new top-level nodes, parentless,
    /// in this document (`innerHTML` / `insertAdjacentHTML` / `DOMParser`-style fragments).
    pub fn parse_fragment(&mut self, html: &str) -> Vec<NodeId> {
        let tmp = crate::html::parse(&format!("<!DOCTYPE html><body>{html}"));
        let Some(body) = tmp.body() else { return Vec::new() };
        let kids: Vec<NodeId> = tmp.children(body).to_vec();
        kids.into_iter().map(|k| self.import_node(&tmp, k, true)).collect()
    }

    // ---- reading ----------------------------------------------------------------------

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        false // a Document always contains its root node
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    pub fn kind(&self, id: NodeId) -> &NodeKind {
        &self.nodes[id.index()].kind
    }

    pub fn kind_mut(&mut self, id: NodeId) -> &mut NodeKind {
        &mut self.nodes[id.index()].kind
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes[id.index()].kind {
            NodeKind::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        match &mut self.nodes[id.index()].kind {
            NodeKind::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn is_element(&self, id: NodeId) -> bool {
        self.element(id).is_some()
    }

    pub fn tag_name(&self, id: NodeId) -> Option<&str> {
        self.element(id).map(|e| e.name.as_str())
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id.index()].parent
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id.index()].children
    }

    pub fn element_children(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.children(id).iter().copied().filter(|&c| self.is_element(c))
    }

    pub fn prev_sibling(&self, id: NodeId) -> Option<NodeId> {
        let p = self.parent(id)?;
        let kids = self.children(p);
        let i = kids.iter().position(|&c| c == id)?;
        i.checked_sub(1).map(|i| kids[i])
    }

    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        let p = self.parent(id)?;
        let kids = self.children(p);
        let i = kids.iter().position(|&c| c == id)?;
        kids.get(i + 1).copied()
    }

    pub fn prev_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let mut cur = self.prev_sibling(id);
        while let Some(c) = cur {
            if self.is_element(c) {
                return Some(c);
            }
            cur = self.prev_sibling(c);
        }
        None
    }

    pub fn next_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let mut cur = self.next_sibling(id);
        while let Some(c) = cur {
            if self.is_element(c) {
                return Some(c);
            }
            cur = self.next_sibling(c);
        }
        None
    }

    /// Parents going up: parent, grandparent, ... up to and including the document node.
    pub fn ancestors(&self, id: NodeId) -> Ancestors<'_> {
        Ancestors { doc: self, next: self.parent(id) }
    }

    /// Everything below `id` in document (pre-)order, not including `id` itself.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        let mut stack: Vec<NodeId> = self.children(id).to_vec();
        stack.reverse();
        Descendants { doc: self, stack }
    }

    /// Like `descendants`, but only elements.
    pub fn descendant_elements(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.descendants(id).filter(|&n| self.is_element(n))
    }

    // ---- well-known elements ----------------------------------------------------------

    /// The `<html>` element.
    pub fn document_element(&self) -> Option<NodeId> {
        self.element_children(self.root()).next()
    }

    pub fn head(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.element_children(html).find(|&c| self.element(c).is_some_and(|e| e.is_html("head")))
    }

    pub fn body(&self) -> Option<NodeId> {
        let html = self.document_element()?;
        self.element_children(html).find(|&c| self.element(c).is_some_and(|e| e.is_html("body")))
    }

    pub fn get_element_by_id(&self, id: &str) -> Option<NodeId> {
        self.descendant_elements(self.root()).find(|&n| self.element(n).and_then(|e| e.id()) == Some(id))
    }

    pub fn get_elements_by_tag_name(&self, name: &str) -> Vec<NodeId> {
        self.descendant_elements(self.root())
            .filter(|&n| self.element(n).is_some_and(|e| e.name.eq_ignore_ascii_case(name)))
            .collect()
    }

    /// All text below `id`, concatenated (like `textContent`).
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        if let NodeKind::Text(t) = self.kind(id) {
            out.push_str(t);
        }
        for d in self.descendants(id) {
            if let NodeKind::Text(t) = self.kind(d) {
                out.push_str(t);
            }
        }
        out
    }
}

pub struct Ancestors<'a> {
    doc: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for Ancestors<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let cur = self.next?;
        self.next = self.doc.parent(cur);
        Some(cur)
    }
}

pub struct Descendants<'a> {
    doc: &'a Document,
    stack: Vec<NodeId>,
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let cur = self.stack.pop()?;
        self.stack.extend(self.doc.children(cur).iter().rev());
        Some(cur)
    }
}
