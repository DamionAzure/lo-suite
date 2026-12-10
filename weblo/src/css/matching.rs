//! Does this selector match this element? Works right-to-left: check the last compound on
//! the element, then walk up (descendant / child) or sideways (sibling) for the rest.

use super::selector::*;
use crate::dom::{Document, Element, Namespace, NodeId, NodeKind};

/// The element states a static document cannot know by itself. The app (for example Vexlo's
/// pointer handling) answers them, so `a:hover` can really react to the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementState {
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
    Target,
    Visited,
}

pub trait StateProvider {
    fn has_state(&self, node: NodeId, state: ElementState) -> bool;
}

/// "Nothing is hovered, focused or visited."
pub struct NoState;

impl StateProvider for NoState {
    fn has_state(&self, _: NodeId, _: ElementState) -> bool {
        false
    }
}

/// Any closure `|node, state| -> bool` works as a provider.
impl<F: Fn(NodeId, ElementState) -> bool> StateProvider for F {
    fn has_state(&self, node: NodeId, state: ElementState) -> bool {
        self(node, state)
    }
}

pub struct MatchContext<'a> {
    pub state: &'a dyn StateProvider,
    /// What `:scope` (and a top-level `&`) refers to. `None` means the root element.
    pub scope: Option<NodeId>,
}

static NO_STATE: NoState = NoState;

impl Default for MatchContext<'static> {
    fn default() -> Self {
        MatchContext { state: &NO_STATE, scope: None }
    }
}

impl<'a> MatchContext<'a> {
    pub fn with_state(state: &'a dyn StateProvider) -> Self {
        MatchContext { state, scope: None }
    }
}

impl SelectorList {
    pub fn matches(&self, doc: &Document, node: NodeId, cx: &MatchContext) -> bool {
        self.0.iter().any(|s| s.matches(doc, node, cx))
    }
}

impl Selector {
    /// Does `node` match? A pseudo-element on the selector is ignored here: the *originating
    /// element* is what matches (use `pseudo_element` to see what it targets).
    pub fn matches(&self, doc: &Document, node: NodeId, cx: &MatchContext) -> bool {
        match_from(doc, node, self, self.compounds.len() - 1, cx, None)
    }
}

fn match_from(
    doc: &Document,
    node: NodeId,
    sel: &Selector,
    idx: usize,
    cx: &MatchContext,
    anchor: Option<(NodeId, Combinator)>,
) -> bool {
    if !matches_compound(doc, node, &sel.compounds[idx], cx) {
        return false;
    }
    if idx == 0 {
        return match anchor {
            None => true,
            Some((scope, comb)) => related(doc, scope, node, comb),
        };
    }
    let next = |n: NodeId| match_from(doc, n, sel, idx - 1, cx, anchor);
    match sel.combinators[idx - 1] {
        Combinator::Child => doc.parent(node).is_some_and(next),
        Combinator::Descendant => doc.ancestors(node).any(next),
        Combinator::NextSibling => doc.prev_element_sibling(node).is_some_and(next),
        Combinator::LaterSibling => {
            let mut cur = doc.prev_element_sibling(node);
            while let Some(s) = cur {
                if next(s) {
                    return true;
                }
                cur = doc.prev_element_sibling(s);
            }
            false
        }
    }
}

/// Is `node` in relation `comb` to `scope`? (`:has(> a)`: `a` must be a child of the scope.)
fn related(doc: &Document, scope: NodeId, node: NodeId, comb: Combinator) -> bool {
    match comb {
        Combinator::Descendant => doc.ancestors(node).any(|a| a == scope),
        Combinator::Child => doc.parent(node) == Some(scope),
        Combinator::NextSibling => doc.prev_element_sibling(node) == Some(scope),
        Combinator::LaterSibling => {
            let mut cur = doc.prev_element_sibling(node);
            while let Some(s) = cur {
                if s == scope {
                    return true;
                }
                cur = doc.prev_element_sibling(s);
            }
            false
        }
    }
}

fn matches_compound(doc: &Document, node: NodeId, c: &Compound, cx: &MatchContext) -> bool {
    let Some(el) = doc.element(node) else { return false };
    match &c.tag {
        None | Some(TypeSelector::Universal) => {}
        Some(TypeSelector::Tag(name)) => {
            let ok = if el.ns == Namespace::Html { el.name.eq_ignore_ascii_case(name) } else { el.name == *name };
            if !ok {
                return false;
            }
        }
    }
    c.subclasses.iter().all(|s| match s {
        Simple::Id(id) => el.id() == Some(id.as_str()),
        Simple::Class(cl) => el.has_class(cl),
        Simple::Attr(a) => matches_attr(el, a),
        Simple::Pseudo(p) => matches_pseudo(doc, node, el, p, cx),
        Simple::Nesting => false, // resolved away at parse time
    })
}

fn matches_attr(el: &Element, a: &AttrSelector) -> bool {
    let value = if el.ns == Namespace::Html {
        el.attrs.iter().find(|x| x.name.eq_ignore_ascii_case(&a.name)).map(|x| x.value.as_str())
    } else {
        el.attr(&a.name)
    };
    let Some(value) = value else { return false };
    let Some((op, want)) = &a.op else { return true };
    let (v, w) = if a.case_insensitive {
        (value.to_ascii_lowercase(), want.to_ascii_lowercase())
    } else {
        (value.to_string(), want.clone())
    };
    match op {
        AttrOp::Equals => v == w,
        AttrOp::Includes => !w.is_empty() && !w.contains(char::is_whitespace) && v.split_ascii_whitespace().any(|x| x == w),
        AttrOp::DashMatch => v == w || v.strip_prefix(&w).is_some_and(|r| r.starts_with('-')),
        AttrOp::Prefix => !w.is_empty() && v.starts_with(&w),
        AttrOp::Suffix => !w.is_empty() && v.ends_with(&w),
        AttrOp::Substring => !w.is_empty() && v.contains(&w),
    }
}

/// 1-based position among the element siblings that qualify, or `None` if `node` does not.
fn sibling_index(
    doc: &Document,
    node: NodeId,
    of: Option<&SelectorList>,
    of_type: bool,
    from_end: bool,
    cx: &MatchContext,
) -> Option<usize> {
    let parent = doc.parent(node)?;
    let me = doc.element(node)?;
    let kids = doc.children(parent);
    let mut idx = 0;
    let mut visit = |s: NodeId| -> Option<bool> {
        let e = doc.element(s)?;
        if of_type && !(e.name == me.name && e.ns == me.ns) {
            return None;
        }
        if of.is_some_and(|l| !l.matches(doc, s, cx)) {
            return None;
        }
        idx += 1;
        Some(s == node)
    };
    if from_end {
        for &s in kids.iter().rev() {
            if visit(s) == Some(true) {
                return Some(idx);
            }
        }
    } else {
        for &s in kids {
            if visit(s) == Some(true) {
                return Some(idx);
            }
        }
    }
    None
}

fn is_control(name: &str) -> bool {
    matches!(name, "button" | "input" | "select" | "textarea" | "fieldset" | "optgroup" | "option")
}

fn is_disabled(doc: &Document, node: NodeId, el: &Element) -> bool {
    el.ns == Namespace::Html
        && is_control(&el.name)
        && (el.has_attr("disabled")
            || doc.ancestors(node).any(|a| doc.element(a).is_some_and(|p| p.is_html("fieldset") && p.has_attr("disabled"))))
}

fn is_read_write(el: &Element) -> bool {
    if el.ns != Namespace::Html {
        return false;
    }
    let editable_attr = el.attr("contenteditable").is_some_and(|v| !v.eq_ignore_ascii_case("false"));
    let text_input = match el.name.as_str() {
        "textarea" => true,
        "input" => matches!(
            el.attr("type").unwrap_or("text").to_ascii_lowercase().as_str(),
            "text" | "search" | "url" | "tel" | "email" | "password" | "number" | "date" | "datetime-local" | "month" | "week" | "time" | ""
        ),
        _ => false,
    };
    editable_attr || (text_input && !el.has_attr("readonly") && !el.has_attr("disabled"))
}

fn matches_pseudo(doc: &Document, node: NodeId, el: &Element, p: &PseudoClass, cx: &MatchContext) -> bool {
    use PseudoClass::*;
    let state = |s| cx.state.has_state(node, s);
    match p {
        Hover => state(ElementState::Hover),
        Active => state(ElementState::Active),
        Focus => state(ElementState::Focus),
        FocusVisible => state(ElementState::FocusVisible),
        FocusWithin => state(ElementState::FocusWithin),
        Target => state(ElementState::Target),
        Visited => state(ElementState::Visited),
        Link | AnyLink => el.ns == Namespace::Html && matches!(el.name.as_str(), "a" | "area" | "link") && el.has_attr("href"),
        Checked => {
            el.ns == Namespace::Html
                && ((el.name == "input"
                    && matches!(el.attr("type").unwrap_or("").to_ascii_lowercase().as_str(), "checkbox" | "radio")
                    && el.has_attr("checked"))
                    || (el.name == "option" && el.has_attr("selected")))
        }
        Disabled => is_disabled(doc, node, el),
        Enabled => el.ns == Namespace::Html && is_control(&el.name) && !is_disabled(doc, node, el),
        Required => el.ns == Namespace::Html && matches!(el.name.as_str(), "input" | "select" | "textarea") && el.has_attr("required"),
        Optional => el.ns == Namespace::Html && matches!(el.name.as_str(), "input" | "select" | "textarea") && !el.has_attr("required"),
        ReadWrite => is_read_write(el),
        ReadOnly => el.ns == Namespace::Html && !is_read_write(el),
        Root => doc.parent(node) == Some(doc.root()),
        Empty => doc.children(node).iter().all(|&c| match doc.kind(c) {
            NodeKind::Comment(_) => true,
            NodeKind::Text(t) => t.is_empty(),
            _ => false,
        }),
        Scope => match cx.scope {
            Some(s) => s == node,
            None => doc.parent(node) == Some(doc.root()),
        },
        FirstChild => doc.prev_element_sibling(node).is_none() && doc.parent(node).is_some(),
        LastChild => doc.next_element_sibling(node).is_none() && doc.parent(node).is_some(),
        OnlyChild => doc.prev_element_sibling(node).is_none() && doc.next_element_sibling(node).is_none(),
        FirstOfType => sibling_index(doc, node, None, true, false, cx) == Some(1),
        LastOfType => sibling_index(doc, node, None, true, true, cx) == Some(1),
        OnlyOfType => {
            sibling_index(doc, node, None, true, false, cx) == Some(1) && sibling_index(doc, node, None, true, true, cx) == Some(1)
        }
        NthChild(anb, of) => sibling_index(doc, node, of.as_ref(), false, false, cx).is_some_and(|i| anb.matches(i)),
        NthLastChild(anb, of) => sibling_index(doc, node, of.as_ref(), false, true, cx).is_some_and(|i| anb.matches(i)),
        NthOfType(anb) => sibling_index(doc, node, None, true, false, cx).is_some_and(|i| anb.matches(i)),
        NthLastOfType(anb) => sibling_index(doc, node, None, true, true, cx).is_some_and(|i| anb.matches(i)),
        Not(list) => !list.matches(doc, node, cx),
        Is(list) | Where(list) => list.matches(doc, node, cx),
        Has(rels) => rels.iter().any(|r| has_match(doc, node, r, cx)),
        Lang(ranges) => {
            let lang = std::iter::once(node)
                .chain(doc.ancestors(node))
                .find_map(|n| doc.element(n).and_then(|e| e.attr("lang")))
                .unwrap_or("")
                .to_ascii_lowercase();
            ranges.iter().any(|r| {
                let r = r.to_ascii_lowercase();
                (r == "*" && !lang.is_empty()) || lang == r || lang.strip_prefix(&r).is_some_and(|x| x.starts_with('-'))
            })
        }
    }
}

fn has_match(doc: &Document, node: NodeId, rel: &RelativeSelector, cx: &MatchContext) -> bool {
    let last = rel.selector.compounds.len() - 1;
    let test = |c: NodeId| match_from(doc, c, &rel.selector, last, cx, Some((node, rel.combinator)));
    match rel.combinator {
        Combinator::Descendant | Combinator::Child => doc.descendant_elements(node).any(test),
        Combinator::NextSibling | Combinator::LaterSibling => {
            let mut cur = doc.next_element_sibling(node);
            while let Some(s) = cur {
                if test(s) || doc.descendant_elements(s).any(test) {
                    return true;
                }
                if rel.combinator == Combinator::NextSibling {
                    return false;
                }
                cur = doc.next_element_sibling(s);
            }
            false
        }
    }
}

// ---- convenience on Document ---------------------------------------------------------

impl Document {
    /// `document.querySelectorAll(sel)`: every matching element, in document order.
    pub fn query_selector_all(&self, sel: &str) -> Result<Vec<NodeId>, SelectorError> {
        let list = SelectorList::parse(sel)?;
        let cx = MatchContext::default();
        Ok(self.descendant_elements(self.root()).filter(|&n| list.matches(self, n, &cx)).collect())
    }

    pub fn query_selector(&self, sel: &str) -> Result<Option<NodeId>, SelectorError> {
        Ok(self.query_selector_all(sel)?.into_iter().next())
    }

    /// `element.querySelectorAll(sel)`: matching descendants of `root` (not `root` itself), in document order.
    pub fn query_selector_all_in(&self, root: NodeId, sel: &str) -> Result<Vec<NodeId>, SelectorError> {
        let list = SelectorList::parse(sel)?;
        let cx = MatchContext::default();
        Ok(self.descendant_elements(root).filter(|&n| n != root && list.matches(self, n, &cx)).collect())
    }

    /// `element.matches(sel)`
    pub fn matches_selector(&self, node: NodeId, sel: &str) -> Result<bool, SelectorError> {
        Ok(SelectorList::parse(sel)?.matches(self, node, &MatchContext::default()))
    }
}
