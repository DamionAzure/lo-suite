//! Links and history for [`WebView`](crate::WebView): what an `href` means, and back/forward.
//!
//! There is no network here: `http(s):` links are reported, not opened. Relative links open files
//! next to the current page; `#name` scrolls to the element with that id (or `<a name>`).

use std::path::{Path, PathBuf};

use weblo::{Document, NodeId};

/// What following a link does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `#name` (or `#`): scroll in the current page. Empty = top.
    Fragment(String),
    /// A file on disk, plus an optional `#fragment` to scroll to after loading.
    File(PathBuf, Option<String>),
    /// `http:`, `https:`, `mailto:`, ...: not opened.
    External(String),
    /// Empty, `javascript:` or otherwise nothing to do.
    Nothing,
}

/// Decides what `href` means for a page loaded from `base` (`None`: the page did not come from a file).
pub fn classify(href: &str, base: Option<&Path>) -> Target {
    let href = href.trim();
    if href.is_empty() {
        return Target::Nothing;
    }
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("javascript:") {
        return Target::Nothing;
    }
    if let Some(frag) = href.strip_prefix('#') {
        return Target::Fragment(percent_decode(frag));
    }
    if lower.starts_with("file://") {
        return file_target(&href[7..], None);
    }
    // A scheme: letters then ':' before any '/', '?' or '#' ("c:/x" on Windows is a path, not a scheme).
    if let Some(i) = href.find(':') {
        let scheme = &href[..i];
        if scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)) {
            return Target::External(href.to_string());
        }
    }
    file_target(href, base)
}

fn file_target(href: &str, base: Option<&Path>) -> Target {
    let (path, frag) = match href.split_once('#') {
        Some((p, f)) => (p, Some(percent_decode(f))),
        None => (href, None),
    };
    let path = path.split_once('?').map_or(path, |(p, _)| p);
    if path.is_empty() {
        return match frag {
            Some(f) => Target::Fragment(f),
            None => Target::Nothing,
        };
    }
    let path = percent_decode(path);
    let p = Path::new(&path);
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        match base.and_then(Path::parent) {
            Some(dir) => dir.join(p),
            None => p.to_path_buf(),
        }
    };
    Target::File(full, frag)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `<a href>` at or above `node`: the link element and its `href`.
pub fn link_at(doc: &Document, node: NodeId) -> Option<(NodeId, String)> {
    let mut cur = Some(node);
    while let Some(n) = cur {
        if let Some(e) = doc.element(n) {
            if e.is_html("a") {
                if let Some(h) = e.attr("href") {
                    return Some((n, h.to_string()));
                }
            }
        }
        cur = doc.parent(n);
    }
    None
}

/// The element a `#fragment` points at: `id="x"`, else `<a name="x">`.
pub fn find_fragment(doc: &Document, name: &str) -> Option<NodeId> {
    doc.get_element_by_id(name).or_else(|| {
        doc.descendant_elements(doc.root()).find(|&n| doc.element(n).is_some_and(|e| e.is_html("a") && e.attr("name") == Some(name)))
    })
}

/// True if `n` is `hovered` or one of its ancestors (CSS `:hover` applies up the tree).
pub fn is_self_or_ancestor(doc: &Document, n: NodeId, of: Option<NodeId>) -> bool {
    let mut cur = of;
    while let Some(c) = cur {
        if c == n {
            return true;
        }
        cur = doc.parent(c);
    }
    false
}

/// One visited page.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: Option<PathBuf>,
    pub html: String,
    pub scroll: f32,
}

/// Back/forward list.
#[derive(Default)]
pub struct History {
    entries: Vec<Entry>,
    idx: usize,
}

impl History {
    pub fn new(first: Entry) -> Self {
        Self { entries: vec![first], idx: 0 }
    }

    /// Remember where the current page was scrolled to.
    pub fn save_scroll(&mut self, scroll: f32) {
        if let Some(e) = self.entries.get_mut(self.idx) {
            e.scroll = scroll;
        }
    }

    /// Visit a new page: drops anything "forward" of here.
    pub fn push(&mut self, e: Entry) {
        self.entries.truncate(self.idx + 1);
        self.entries.push(e);
        self.idx = self.entries.len() - 1;
    }

    pub fn can_back(&self) -> bool {
        self.idx > 0
    }

    pub fn can_forward(&self) -> bool {
        self.idx + 1 < self.entries.len()
    }

    pub fn back(&mut self) -> Option<&Entry> {
        if self.can_back() {
            self.idx -= 1;
            self.entries.get(self.idx)
        } else {
            None
        }
    }

    pub fn forward(&mut self) -> Option<&Entry> {
        if self.can_forward() {
            self.idx += 1;
            self.entries.get(self.idx)
        } else {
            None
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_links() {
        let base = Path::new("/site/a/index.html");
        assert_eq!(classify("#top", Some(base)), Target::Fragment("top".into()));
        assert_eq!(classify("", Some(base)), Target::Nothing);
        assert_eq!(classify("javascript:void(0)", Some(base)), Target::Nothing);
        assert_eq!(classify("https://example.com/x", Some(base)), Target::External("https://example.com/x".into()));
        assert_eq!(classify("mailto:a@b.c", None), Target::External("mailto:a@b.c".into()));
        assert_eq!(classify("two.html", Some(base)), Target::File("/site/a/two.html".into(), None));
        assert_eq!(classify("../b/x.html#part", Some(base)), Target::File("/site/a/../b/x.html".into(), Some("part".into())));
        assert_eq!(classify("my%20page.html?x=1", Some(base)), Target::File("/site/a/my page.html".into(), None));
        assert_eq!(classify("index.html#s", Some(base)), Target::File("/site/a/index.html".into(), Some("s".into())));
        assert_eq!(classify("/abs/p.html", Some(base)), Target::File("/abs/p.html".into(), None));
    }

    #[test]
    fn history_goes_back_and_forward_and_drops_the_future() {
        let e = |n: &str| Entry { path: None, html: n.into(), scroll: 0.0 };
        let mut h = History::new(e("a"));
        h.save_scroll(48.0);
        h.push(e("b"));
        h.push(e("c"));
        assert_eq!(h.back().unwrap().html, "b");
        assert_eq!(h.back().unwrap().html, "a");
        assert_eq!(h.entries[0].scroll, 48.0);
        assert!(h.back().is_none());
        assert_eq!(h.forward().unwrap().html, "b");
        h.push(e("d"));
        assert!(!h.can_forward(), "pushing from the middle drops 'c'");
        assert_eq!(h.len(), 3);
    }

    #[test]
    fn finds_fragments_and_links() {
        let doc = weblo::html::parse(r##"<p id=top>x</p><a name=sec>y</a><a id=l href="#top"><b id=in>z</b></a>"##);
        assert!(find_fragment(&doc, "top").is_some());
        assert!(find_fragment(&doc, "sec").is_some());
        assert!(find_fragment(&doc, "nope").is_none());
        let inner = doc.get_element_by_id("in").unwrap();
        let (a, href) = link_at(&doc, inner).unwrap();
        assert_eq!(href, "#top");
        assert_eq!(Some(a), doc.get_element_by_id("l"));
        assert!(is_self_or_ancestor(&doc, a, Some(inner)));
        assert!(!is_self_or_ancestor(&doc, inner, Some(a)));
    }
}
