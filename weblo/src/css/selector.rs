//! CSS selectors: the data types, the parser, and specificity.
//! (Matching against a DOM lives in `matching.rs`.)
//!
//! A selector like `ul > li.done:not(.x) a::before` is stored left-to-right as a list of
//! *compound selectors* (`ul`, `li.done:not(.x)`, `a`) joined by *combinators* (`>`, ` `).
//! Matching works right-to-left: test the last compound on the element, then walk
//! parents/siblings for the rest. That is why the structure is kept as two parallel vectors.

use std::fmt;
use std::ops::Add;

use super::syntax::{components_to_css, parse_components, split_commas, trim_ws, BlockKind, Component, Function};
use super::tokenizer::Token;

#[derive(Clone, Debug, PartialEq)]
pub struct SelectorList(pub Vec<Selector>);

#[derive(Clone, Debug, PartialEq)]
pub struct Selector {
    /// Left to right; never empty.
    pub compounds: Vec<Compound>,
    /// `combinators[i]` joins `compounds[i]` and `compounds[i + 1]`.
    pub combinators: Vec<Combinator>,
    /// `::before` and friends. Only allowed on the last compound.
    pub pseudo_element: Option<PseudoElement>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Compound {
    pub tag: Option<TypeSelector>,
    pub subclasses: Vec<Simple>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TypeSelector {
    Universal,
    Tag(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Simple {
    Id(String),
    Class(String),
    Attr(AttrSelector),
    Pseudo(PseudoClass),
    /// `&` in nested CSS. Replaced by `:is(parent)` while parsing a stylesheet.
    Nesting,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttrSelector {
    pub name: String,
    pub op: Option<(AttrOp, String)>,
    pub case_insensitive: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrOp {
    /// `[a=b]`
    Equals,
    /// `[a~=b]`: one of the whitespace-separated words
    Includes,
    /// `[a|=b]`: `b` or `b-...`
    DashMatch,
    /// `[a^=b]`
    Prefix,
    /// `[a$=b]`
    Suffix,
    /// `[a*=b]`
    Substring,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combinator {
    /// ` `
    Descendant,
    /// `>`
    Child,
    /// `+`
    NextSibling,
    /// `~`
    LaterSibling,
}

/// `an + b`, as used by `:nth-child()`. Matches 1-based positions `a*n + b` for n = 0, 1, 2, ...
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnPlusB {
    pub a: i32,
    pub b: i32,
}

impl AnPlusB {
    pub fn matches(&self, index: usize) -> bool {
        let diff = index as i64 - self.b as i64;
        let a = self.a as i64;
        if a == 0 { diff == 0 } else { diff % a == 0 && diff / a >= 0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelativeSelector {
    /// How the `:has()` subject relates to the element (`:has(> img)` is `Child`).
    pub combinator: Combinator,
    pub selector: Selector,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PseudoClass {
    // user-action / state (answered by a `StateProvider`)
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
    Visited,
    Target,
    // static, derived from attributes
    Link,
    AnyLink,
    Checked,
    Disabled,
    Enabled,
    Required,
    Optional,
    ReadOnly,
    ReadWrite,
    // structural
    Root,
    Empty,
    Scope,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(AnPlusB, Option<SelectorList>),
    NthLastChild(AnPlusB, Option<SelectorList>),
    NthOfType(AnPlusB),
    NthLastOfType(AnPlusB),
    // logical
    Not(SelectorList),
    Is(SelectorList),
    Where(SelectorList),
    Has(Vec<RelativeSelector>),
    Lang(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
    FirstLine,
    FirstLetter,
    Marker,
    Selection,
    Placeholder,
    Backdrop,
    /// Anything else (`::-webkit-scrollbar`, ...): parses fine, matches nothing here.
    Other(String),
}

impl PseudoElement {
    fn from_name(n: &str) -> Self {
        match n.to_ascii_lowercase().as_str() {
            "before" => Self::Before,
            "after" => Self::After,
            "first-line" => Self::FirstLine,
            "first-letter" => Self::FirstLetter,
            "marker" => Self::Marker,
            "selection" => Self::Selection,
            "placeholder" => Self::Placeholder,
            "backdrop" => Self::Backdrop,
            other => Self::Other(other.to_string()),
        }
    }

    /// CSS 2 allowed a single colon for these four.
    fn legacy(n: &str) -> Option<Self> {
        match n {
            "before" | "after" | "first-line" | "first-letter" => Some(Self::from_name(n)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectorError(pub String);

impl fmt::Display for SelectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SelectorError {}

type R<T> = Result<T, SelectorError>;

fn err<T>(msg: impl Into<String>) -> R<T> {
    Err(SelectorError(msg.into()))
}

// ---- specificity --------------------------------------------------------------------

/// (ids, classes/attributes/pseudo-classes, tags/pseudo-elements). Compared left to right,
/// so one id beats any number of classes. The derived `Ord` does exactly that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Specificity(pub u32, pub u32, pub u32);

impl Add for Specificity {
    type Output = Specificity;
    fn add(self, o: Specificity) -> Specificity {
        Specificity(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
}

impl SelectorList {
    pub fn parse(src: &str) -> R<SelectorList> {
        parse_selector_list_nested(&parse_components(src), None)
    }

    /// The highest specificity of any selector in the list.
    pub fn max_specificity(&self) -> Specificity {
        self.0.iter().map(Selector::specificity).max().unwrap_or_default()
    }

    /// A one-selector list that means `:is(parent)`: what `&` stands for.
    pub(crate) fn is_of(parent: &SelectorList) -> SelectorList {
        SelectorList(vec![Selector {
            compounds: vec![Compound { tag: None, subclasses: vec![Simple::Pseudo(PseudoClass::Is(parent.clone()))] }],
            combinators: vec![],
            pseudo_element: None,
        }])
    }
}

impl Selector {
    pub fn parse(src: &str) -> R<Selector> {
        let mut list = SelectorList::parse(src)?;
        if list.0.len() != 1 {
            return err("expected a single selector");
        }
        Ok(list.0.remove(0))
    }

    pub fn specificity(&self) -> Specificity {
        let mut s = Specificity::default();
        for c in &self.compounds {
            if matches!(c.tag, Some(TypeSelector::Tag(_))) {
                s.2 += 1;
            }
            for simple in &c.subclasses {
                s = s + match simple {
                    Simple::Id(_) => Specificity(1, 0, 0),
                    Simple::Class(_) | Simple::Attr(_) => Specificity(0, 1, 0),
                    Simple::Nesting => Specificity::default(),
                    Simple::Pseudo(p) => match p {
                        PseudoClass::Where(_) => Specificity::default(),
                        PseudoClass::Is(l) | PseudoClass::Not(l) => l.max_specificity(),
                        PseudoClass::Has(rels) => {
                            rels.iter().map(|r| r.selector.specificity()).max().unwrap_or_default()
                        }
                        PseudoClass::NthChild(_, of) | PseudoClass::NthLastChild(_, of) => {
                            Specificity(0, 1, 0) + of.as_ref().map(SelectorList::max_specificity).unwrap_or_default()
                        }
                        _ => Specificity(0, 1, 0),
                    },
                };
            }
        }
        if self.pseudo_element.is_some() {
            s.2 += 1;
        }
        s
    }
}

// ---- parsing ------------------------------------------------------------------------

struct Item {
    /// For relative selectors (`> a` inside `:has()` or nested rules).
    lead: Option<Combinator>,
    sel: Selector,
}

/// Parses a rule prelude. With `parent`, we are inside a style rule: `&` and relative
/// selectors are allowed and everything is resolved into plain selectors right here.
pub fn parse_selector_list_nested(comps: &[Component], parent: Option<&SelectorList>) -> R<SelectorList> {
    let items = parse_items(comps, false, parent.is_some())?;
    let mut out = Vec::new();
    for Item { lead, mut sel } in items {
        let has_top_nesting = sel.compounds.iter().any(|c| c.subclasses.iter().any(|s| matches!(s, Simple::Nesting)));
        substitute_nesting(&mut sel, parent);
        if let Some(parent) = parent {
            if !has_top_nesting {
                // `.child {}` inside `.parent {}` means `.parent .child {}`
                let first = Compound { tag: None, subclasses: vec![Simple::Pseudo(PseudoClass::Is(parent.clone()))] };
                sel.compounds.insert(0, first);
                sel.combinators.insert(0, lead.unwrap_or(Combinator::Descendant));
            }
        }
        out.push(sel);
    }
    Ok(SelectorList(out))
}

/// Replaces every `&` (also inside `:is()`, `:not()`, ...) by `:is(parent)`, or by `:scope` at top level.
fn substitute_nesting(sel: &mut Selector, parent: Option<&SelectorList>) {
    for comp in &mut sel.compounds {
        for s in &mut comp.subclasses {
            match s {
                Simple::Nesting => {
                    *s = Simple::Pseudo(match parent {
                        Some(p) => PseudoClass::Is(p.clone()),
                        None => PseudoClass::Scope,
                    })
                }
                Simple::Pseudo(pc) => match pc {
                    PseudoClass::Not(l) | PseudoClass::Is(l) | PseudoClass::Where(l) => {
                        l.0.iter_mut().for_each(|x| substitute_nesting(x, parent))
                    }
                    PseudoClass::NthChild(_, Some(l)) | PseudoClass::NthLastChild(_, Some(l)) => {
                        l.0.iter_mut().for_each(|x| substitute_nesting(x, parent))
                    }
                    PseudoClass::Has(rels) => rels.iter_mut().for_each(|r| substitute_nesting(&mut r.selector, parent)),
                    _ => {}
                },
                _ => {}
            }
        }
    }
}

/// A comma-separated list. `forgiving` (for `:is()`/`:where()`) drops broken entries instead of failing.
fn parse_items(comps: &[Component], forgiving: bool, allow_relative: bool) -> R<Vec<Item>> {
    let mut out = Vec::new();
    for part in split_commas(comps) {
        let part = trim_ws(part);
        if part.is_empty() {
            if forgiving {
                continue;
            }
            return err("empty selector");
        }
        match parse_complex(part, allow_relative) {
            Ok(it) => out.push(it),
            Err(_) if forgiving => {}
            Err(e) => return Err(e),
        }
    }
    if out.is_empty() && !forgiving {
        return err("empty selector list");
    }
    Ok(out)
}

fn plain_list(args: &[Component], forgiving: bool) -> R<SelectorList> {
    Ok(SelectorList(parse_items(args, forgiving, false)?.into_iter().map(|i| i.sel).collect()))
}

fn combinator_at(part: &[Component], i: usize) -> Option<Combinator> {
    match part.get(i)? {
        Component::Token(Token::Delim('>')) => Some(Combinator::Child),
        Component::Token(Token::Delim('+')) => Some(Combinator::NextSibling),
        Component::Token(Token::Delim('~')) => Some(Combinator::LaterSibling),
        _ => None,
    }
}

fn skip_ws(part: &[Component], i: &mut usize) -> bool {
    let start = *i;
    while part.get(*i).is_some_and(Component::is_whitespace) {
        *i += 1;
    }
    *i > start
}

fn parse_complex(part: &[Component], allow_relative: bool) -> R<Item> {
    let mut i = 0;
    let mut lead = None;
    if allow_relative {
        if let Some(c) = combinator_at(part, 0) {
            lead = Some(c);
            i = 1;
            skip_ws(part, &mut i);
        }
    }
    let (mut compounds, mut combinators, mut pseudo_element) = (Vec::new(), Vec::new(), None);
    loop {
        if pseudo_element.is_some() {
            return err("a pseudo-element must be the last part of a selector");
        }
        let (compound, pe, next) = parse_compound(part, i)?;
        compounds.push(compound);
        pseudo_element = pe;
        i = next;
        let had_ws = skip_ws(part, &mut i);
        if i >= part.len() {
            break;
        }
        let comb = if let Some(c) = combinator_at(part, i) {
            i += 1;
            skip_ws(part, &mut i);
            c
        } else if had_ws {
            Combinator::Descendant
        } else {
            return err(format!("unexpected `{}`", components_to_css(&part[i..=i])));
        };
        combinators.push(comb);
        if i >= part.len() {
            return err("a combinator needs a selector after it");
        }
    }
    Ok(Item { lead, sel: Selector { compounds, combinators, pseudo_element } })
}

fn parse_compound(part: &[Component], start: usize) -> R<(Compound, Option<PseudoElement>, usize)> {
    let mut i = start;
    let mut tag = None;
    let mut subs = Vec::new();
    let mut pe: Option<PseudoElement> = None;
    match part.get(i) {
        Some(Component::Token(Token::Ident(n))) => {
            tag = Some(TypeSelector::Tag(n.clone()));
            i += 1;
        }
        Some(c) if c.is_delim('*') => {
            tag = Some(TypeSelector::Universal);
            i += 1;
        }
        _ => {}
    }
    if part.get(i).is_some_and(|c| c.is_delim('|')) {
        return err("namespace selectors (`ns|tag`) are not supported");
    }
    while let Some(c) = part.get(i) {
        match c {
            Component::Token(Token::Hash { value, is_id }) => {
                if !is_id || pe.is_some() {
                    return err(format!("invalid id selector `#{value}`"));
                }
                subs.push(Simple::Id(value.clone()));
                i += 1;
            }
            Component::Token(Token::Delim('.')) => {
                let Some(Component::Token(Token::Ident(n))) = part.get(i + 1) else {
                    return err("expected a class name after `.`");
                };
                if pe.is_some() {
                    return err("a class cannot follow a pseudo-element");
                }
                subs.push(Simple::Class(n.clone()));
                i += 2;
            }
            Component::Token(Token::Delim('&')) => {
                subs.push(Simple::Nesting);
                i += 1;
            }
            Component::Block(b) if b.kind == BlockKind::Bracket => {
                if pe.is_some() {
                    return err("an attribute selector cannot follow a pseudo-element");
                }
                subs.push(Simple::Attr(parse_attr(&b.contents)?));
                i += 1;
            }
            Component::Token(Token::Colon) => {
                if matches!(part.get(i + 1), Some(Component::Token(Token::Colon))) {
                    if pe.is_some() {
                        return err("only one pseudo-element is allowed");
                    }
                    pe = Some(match part.get(i + 2) {
                        Some(Component::Token(Token::Ident(n))) => PseudoElement::from_name(n),
                        Some(Component::Function(f)) => PseudoElement::Other(format!("{}()", f.name.to_ascii_lowercase())),
                        _ => return err("expected a pseudo-element name after `::`"),
                    });
                    i += 3;
                } else {
                    match part.get(i + 1) {
                        Some(Component::Token(Token::Ident(n))) => {
                            let lname = n.to_ascii_lowercase();
                            if let Some(p) = PseudoElement::legacy(&lname) {
                                if pe.is_some() {
                                    return err("only one pseudo-element is allowed");
                                }
                                pe = Some(p);
                            } else {
                                subs.push(Simple::Pseudo(simple_pseudo(&lname)?));
                            }
                        }
                        Some(Component::Function(f)) => subs.push(Simple::Pseudo(functional_pseudo(f)?)),
                        _ => return err("expected a pseudo-class name after `:`"),
                    }
                    i += 2;
                }
            }
            _ => break,
        }
    }
    if tag.is_none() && subs.is_empty() && pe.is_none() {
        let found = part.get(i).map(|c| components_to_css(std::slice::from_ref(c))).unwrap_or_default();
        return err(format!("expected a selector, found `{found}`"));
    }
    Ok((Compound { tag, subclasses: subs }, pe, i))
}

fn parse_attr(contents: &[Component]) -> R<AttrSelector> {
    let c = trim_ws(contents);
    let Some(Component::Token(Token::Ident(name))) = c.first() else {
        return err("expected an attribute name");
    };
    let mut i = 1;
    skip_ws(c, &mut i);
    if i >= c.len() {
        return Ok(AttrSelector { name: name.clone(), op: None, case_insensitive: false });
    }
    let next_is_eq = c.get(i + 1).is_some_and(|x| x.is_delim('='));
    let op = match &c[i] {
        x if x.is_delim('=') => {
            i += 1;
            AttrOp::Equals
        }
        Component::Token(Token::Delim(ch @ ('~' | '|' | '^' | '$' | '*'))) if next_is_eq => {
            i += 2;
            match ch {
                '~' => AttrOp::Includes,
                '|' => AttrOp::DashMatch,
                '^' => AttrOp::Prefix,
                '$' => AttrOp::Suffix,
                _ => AttrOp::Substring,
            }
        }
        Component::Token(Token::Delim('|')) => return err("namespace selectors are not supported"),
        _ => return err("unknown attribute selector operator"),
    };
    skip_ws(c, &mut i);
    let value = match c.get(i) {
        Some(Component::Token(Token::Ident(v) | Token::String(v))) => v.clone(),
        _ => return err("expected an identifier or string as the attribute value"),
    };
    i += 1;
    skip_ws(c, &mut i);
    let mut case_insensitive = false;
    if let Some(Component::Token(Token::Ident(flag))) = c.get(i) {
        match flag.to_ascii_lowercase().as_str() {
            "i" => case_insensitive = true,
            "s" => {}
            _ => return err("unknown attribute selector flag"),
        }
        i += 1;
        skip_ws(c, &mut i);
    }
    if i < c.len() {
        return err("unexpected tokens in attribute selector");
    }
    Ok(AttrSelector { name: name.clone(), op: Some((op, value)), case_insensitive })
}

fn simple_pseudo(name: &str) -> R<PseudoClass> {
    use PseudoClass::*;
    Ok(match name {
        "hover" => Hover,
        "active" => Active,
        "focus" => Focus,
        "focus-visible" => FocusVisible,
        "focus-within" => FocusWithin,
        "visited" => Visited,
        "target" => Target,
        "link" => Link,
        "any-link" => AnyLink,
        "checked" => Checked,
        "disabled" => Disabled,
        "enabled" => Enabled,
        "required" => Required,
        "optional" => Optional,
        "read-only" => ReadOnly,
        "read-write" => ReadWrite,
        "root" => Root,
        "empty" => Empty,
        "scope" => Scope,
        "first-child" => FirstChild,
        "last-child" => LastChild,
        "only-child" => OnlyChild,
        "first-of-type" => FirstOfType,
        "last-of-type" => LastOfType,
        "only-of-type" => OnlyOfType,
        other => return err(format!("unknown pseudo-class `:{other}`")),
    })
}

fn functional_pseudo(f: &Function) -> R<PseudoClass> {
    use PseudoClass::*;
    let args = trim_ws(&f.args);
    let name = f.name.to_ascii_lowercase();
    Ok(match name.as_str() {
        "not" => Not(plain_list(args, false)?),
        "is" | "matches" | "-webkit-any" | "-moz-any" => Is(plain_list(args, true)?),
        "where" => Where(plain_list(args, true)?),
        "has" => Has(parse_items(args, false, true)?
            .into_iter()
            .map(|i| RelativeSelector { combinator: i.lead.unwrap_or(Combinator::Descendant), selector: i.sel })
            .collect()),
        "nth-child" | "nth-last-child" => {
            let of_pos = args.iter().position(|c| c.ident().is_some_and(|s| s.eq_ignore_ascii_case("of")));
            let (anb_part, of) = match of_pos {
                Some(p) => (&args[..p], Some(plain_list(trim_ws(&args[p + 1..]), false)?)),
                None => (args, None),
            };
            let anb = parse_anb(anb_part).ok_or_else(|| SelectorError(format!("invalid an+b in `:{name}()`")))?;
            if name == "nth-child" { NthChild(anb, of) } else { NthLastChild(anb, of) }
        }
        "nth-of-type" | "nth-last-of-type" => {
            let anb = parse_anb(args).ok_or_else(|| SelectorError(format!("invalid an+b in `:{name}()`")))?;
            if name == "nth-of-type" { NthOfType(anb) } else { NthLastOfType(anb) }
        }
        "lang" => {
            let mut langs = Vec::new();
            for part in split_commas(args) {
                match trim_ws(part) {
                    [Component::Token(Token::Ident(s) | Token::String(s))] => langs.push(s.clone()),
                    _ => return err("invalid `:lang()` argument"),
                }
            }
            Lang(langs)
        }
        other => return err(format!("unknown pseudo-class `:{other}()`")),
    })
}

/// `odd`, `even`, `3`, `2n+1`, `-n+3`, `n`, `+n`, `2n - 1` ...
pub fn parse_anb(comps: &[Component]) -> Option<AnPlusB> {
    let s: String = components_to_css(comps).chars().filter(|c| !c.is_ascii_whitespace()).collect::<String>().to_ascii_lowercase();
    match s.as_str() {
        "odd" => return Some(AnPlusB { a: 2, b: 1 }),
        "even" => return Some(AnPlusB { a: 2, b: 0 }),
        _ => {}
    }
    match s.find('n') {
        Some(n) => {
            let a = match &s[..n] {
                "" | "+" => 1,
                "-" => -1,
                x => x.parse::<i32>().ok()?,
            };
            let rest = &s[n + 1..];
            let b = if rest.is_empty() {
                0
            } else if rest.starts_with(['+', '-']) {
                rest.parse::<i32>().ok()?
            } else {
                return None;
            };
            Some(AnPlusB { a, b })
        }
        None => Some(AnPlusB { a: 0, b: s.parse::<i32>().ok()? }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(s: &str) -> (u32, u32, u32) {
        let Specificity(a, b, c) = Selector::parse(s).unwrap().specificity();
        (a, b, c)
    }

    #[test]
    fn specificity() {
        assert_eq!(spec("*"), (0, 0, 0));
        assert_eq!(spec("li"), (0, 0, 1));
        assert_eq!(spec("ul li"), (0, 0, 2));
        assert_eq!(spec("ul ol+li"), (0, 0, 3));
        assert_eq!(spec("li.red.level"), (0, 2, 1));
        assert_eq!(spec("#x34y"), (1, 0, 0));
        assert_eq!(spec("a:hover::before"), (0, 1, 2));
        assert_eq!(spec("[type=text]"), (0, 1, 0));
        assert_eq!(spec(":not(#a, .b)"), (1, 0, 0));
        assert_eq!(spec(":is(.a, #b) p"), (1, 0, 1));
        assert_eq!(spec(":where(#a) p"), (0, 0, 1));
        assert_eq!(spec("li:nth-child(2n+1)"), (0, 1, 1));
        assert_eq!(spec(":nth-child(2 of .x, #y)"), (1, 1, 0));
        assert_eq!(spec("div:has(> img.a)"), (0, 1, 2));
    }

    #[test]
    fn combinators_and_structure() {
        let s = Selector::parse("ul > li.done  +  a ~ b c").unwrap();
        assert_eq!(s.compounds.len(), 5);
        use Combinator::*;
        assert_eq!(s.combinators, [Child, NextSibling, LaterSibling, Descendant]);
    }

    #[test]
    fn invalid_selectors() {
        for bad in ["", "a >", "> a", "a,,b", "a:foo", "a::before b", "#1", ".", "a[", "a[b=", "a|b", "a:nth-child(x)", ":not()"] {
            assert!(SelectorList::parse(bad).is_err(), "{bad:?} should be invalid");
        }
        // forgiving lists
        assert!(SelectorList::parse(":is(, .a, :bogus)").is_ok());
    }

    #[test]
    fn anb() {
        let p = |s: &str| parse_anb(&parse_components(s));
        assert_eq!(p("odd"), Some(AnPlusB { a: 2, b: 1 }));
        assert_eq!(p("2n+1"), Some(AnPlusB { a: 2, b: 1 }));
        assert_eq!(p("2n - 1"), Some(AnPlusB { a: 2, b: -1 }));
        assert_eq!(p("-n+3"), Some(AnPlusB { a: -1, b: 3 }));
        assert_eq!(p("n"), Some(AnPlusB { a: 1, b: 0 }));
        assert_eq!(p("+n"), Some(AnPlusB { a: 1, b: 0 }));
        assert_eq!(p("5"), Some(AnPlusB { a: 0, b: 5 }));
        assert_eq!(p("n5"), None);
        let a = AnPlusB { a: -1, b: 3 };
        assert!([1, 2, 3].iter().all(|&i| a.matches(i)) && !a.matches(4));
        let a = AnPlusB { a: 2, b: 1 };
        assert!(a.matches(1) && !a.matches(2) && a.matches(5));
    }

    #[test]
    fn attr_selectors() {
        let s = Selector::parse("a[href^='http' i][data-x]").unwrap();
        let Simple::Attr(a) = &s.compounds[0].subclasses[0] else { panic!() };
        assert_eq!(a.op, Some((AttrOp::Prefix, "http".into())));
        assert!(a.case_insensitive);
    }
}
