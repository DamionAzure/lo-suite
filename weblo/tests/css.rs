use weblo::css::{self, AtBlock, Rule, StyleRule};
use weblo::html;

fn style_rules(s: &css::Stylesheet) -> Vec<&StyleRule> {
    s.rules.iter().filter_map(|r| if let Rule::Style(x) = r { Some(x) } else { None }).collect()
}

#[test]
fn basic_rules_and_declarations() {
    let s = css::parse("a, b > c { color: red; margin : 0 auto !IMPORTANT ; --My-Var:  1px  2px }  p{}");
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let r = style_rules(&s);
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].selectors.0.len(), 2);
    let d = &r[0].declarations;
    assert_eq!((d[0].name.as_str(), d[0].value_css().as_str(), d[0].important), ("color", "red", false));
    assert_eq!((d[1].name.as_str(), d[1].value_css().as_str(), d[1].important), ("margin", "0 auto", true));
    assert_eq!((d[2].name.as_str(), d[2].value_css().as_str()), ("--My-Var", "1px 2px"));
    assert!(r[1].declarations.is_empty());
}

#[test]
fn error_recovery() {
    let s = css::parse("a { color: red; ; bogus; background } b:foo { x: y } c { width: 1px }  d");
    let r = style_rules(&s);
    // `a` keeps its valid declaration, `b:foo` is dropped for the unknown pseudo-class, `c` survives
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].declarations.len(), 1);
    assert_eq!(r[1].selector_text, "c");
    assert!(s.errors.iter().any(|e| e.contains(":foo")));
    assert!(s.errors.iter().any(|e| e.contains("without a")), "{:?}", s.errors); // trailing `d`
}

#[test]
fn braces_inside_strings_and_urls_do_not_confuse() {
    let s = css::parse("a::after { content: \"}{\"; background: url(a}b.png) } b { color: red }");
    let r = style_rules(&s);
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].declarations[0].value_css(), "\"}{\"");
}

#[test]
fn at_rules() {
    let s = css::parse(
        "@charset \"utf-8\"; @import url(a.css) screen; @import 'b.css';
         @media (min-width: 600px) and (max-width: 900px) { a { color: red } @media print { b {} } }
         @font-face { font-family: X; src: url(x.woff2) }
         @keyframes spin { from { transform: rotate(0) } 50%, 75% { opacity: .5 } to { transform: rotate(1turn) } }
         @layer base, theme; @layer base { p { margin: 0 } }
         @unknown foo { bar }",
    );
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let at = |i: usize| match &s.rules[i] {
        Rule::At(a) => a,
        _ => panic!("rule {i} is not an at-rule"),
    };
    assert_eq!(at(0).name, "charset");
    assert_eq!(at(1).import_url().as_deref(), Some("a.css"));
    assert_eq!(at(2).import_url().as_deref(), Some("b.css"));
    assert_eq!(at(3).prelude_css(), "(min-width: 600px) and (max-width: 900px)");
    let AtBlock::Rules(inner) = &at(3).block else { panic!() };
    assert_eq!(inner.len(), 2);
    let AtBlock::Declarations(d) = &at(4).block else { panic!() };
    assert_eq!(d.len(), 2);
    let AtBlock::Rules(frames) = &at(5).block else { panic!() };
    let offsets: Vec<_> = frames
        .iter()
        .map(|r| match r {
            Rule::Keyframe(k) => k.offsets.clone(),
            _ => panic!(),
        })
        .collect();
    assert_eq!(offsets, vec![vec![0.0], vec![50.0, 75.0], vec![100.0]]);
    assert!(matches!(at(6).block, AtBlock::None));
    assert!(matches!(at(7).block, AtBlock::Rules(_)));
    assert!(matches!(at(8).block, AtBlock::Raw(_)));
}

#[test]
fn nesting() {
    let s = css::parse(
        ".card { color: red; &:hover { color: blue } .title { font-weight: bold } > p { margin: 0 }
                 .dark & { color: white } @media (width > 1px) { padding: 1px; .x { top: 0 } } border: 1px solid }",
    );
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let card = style_rules(&s)[0];
    // both plain declarations survive, even the one after the nested rules
    assert_eq!(card.declarations.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["color", "border"]);
    let sels: Vec<_> = card.nested.iter().filter_map(|r| if let Rule::Style(x) = r { Some(x) } else { None }).collect();
    assert_eq!(sels.len(), 4);

    // check the resolved selectors by matching them against a document
    let doc = html::parse("<div class=card><p class=title>x</p></div><div class=dark><div class=card id=d2></div></div>");
    let cx = css::MatchContext::default();
    let card_div = doc.query_selector(".card").unwrap().unwrap();
    let title = doc.query_selector(".title").unwrap().unwrap();
    let p = title;
    assert!(sels[1].selectors.matches(&doc, title, &cx)); // .card .title
    assert!(sels[2].selectors.matches(&doc, p, &cx)); // .card > p
    let d2 = doc.get_element_by_id("d2").unwrap();
    assert!(sels[3].selectors.matches(&doc, d2, &cx)); // .dark .card
    assert!(!sels[3].selectors.matches(&doc, card_div, &cx));
    // &:hover has the specificity of .card plus :hover
    assert_eq!(sels[0].selectors.max_specificity(), css::Specificity(0, 2, 0));
    // nested @media
    let Rule::At(m) = &card.nested[4] else { panic!("{:?}", card.nested[4]) };
    let AtBlock::Rules(inner) = &m.block else { panic!() };
    assert_eq!(inner.len(), 2);
}

#[test]
fn style_attribute() {
    let d = css::parse_declarations("color: red; background: url(a.png) no-repeat; ; width");
    assert_eq!(d.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), ["color", "background"]);
}

#[test]
fn deep_nesting_does_not_overflow() {
    let s = format!("a {{ b: {} }}", "(".repeat(100_000));
    let _ = css::parse(&s);
    let s = format!("{}x{}", "a{".repeat(20_000), "}".repeat(20_000));
    let _ = css::parse(&s);
}

fn q(doc: &weblo::Document, sel: &str) -> Vec<String> {
    doc.query_selector_all(sel)
        .unwrap()
        .into_iter()
        .map(|n| {
            let e = doc.element(n).unwrap();
            format!("{}{}", e.name, e.id().map(|i| format!("#{i}")).unwrap_or_default())
        })
        .collect()
}

#[test]
fn selector_matching() {
    let doc = html::parse(
        "<ul id=l><li id=a class='x y'>1</li><li id=b lang='en-US'>2</li><li id=c>3<ul><li id=d>4</li></ul></li><li id=e data-k='v-1' hidden>5</li></ul>
         <p id=p1>t</p><!--c--><p id=p2></p><p id=p3> </p><a href=x id=lnk>l</a><input id=i1 disabled><input id=i2 type=checkbox checked><input id=i3 required>",
    );
    assert_eq!(q(&doc, "ul > li"), ["li#a", "li#b", "li#c", "li#d", "li#e"]);
    assert_eq!(q(&doc, "#l li"), ["li#a", "li#b", "li#c", "li#d", "li#e"]);
    assert_eq!(q(&doc, "#l > li ul li"), ["li#d"]);
    assert_eq!(q(&doc, "li.x.y"), ["li#a"]);
    assert_eq!(q(&doc, "li + li"), ["li#b", "li#c", "li#e"]);
    assert_eq!(q(&doc, "#a ~ li"), ["li#b", "li#c", "li#e"]);
    assert_eq!(q(&doc, "li:first-child"), ["li#a", "li#d"]);
    assert_eq!(q(&doc, "li:last-child"), ["li#d", "li#e"]);
    assert_eq!(q(&doc, "#l > li:nth-child(odd)"), ["li#a", "li#c"]);
    assert_eq!(q(&doc, "#l > li:nth-child(2n+2)"), ["li#b", "li#e"]);
    assert_eq!(q(&doc, "#l > li:nth-last-child(1)"), ["li#e"]);
    assert_eq!(q(&doc, "#l > li:nth-child(-n+2)"), ["li#a", "li#b"]);
    assert_eq!(q(&doc, "#l > :nth-child(2 of .x, [lang])"), ["li#b"]);
    assert_eq!(q(&doc, "p:first-of-type"), ["p#p1"]);
    assert_eq!(q(&doc, "p:nth-of-type(2)"), ["p#p2"]);
    assert_eq!(q(&doc, "p:empty"), ["p#p2"]);
    assert_eq!(q(&doc, "li:not(.x):not([lang])"), ["li#c", "li#d", "li#e"]);
    assert_eq!(q(&doc, "li:is(.x, #e)"), ["li#a", "li#e"]);
    assert_eq!(q(&doc, "[lang|=en]"), ["li#b"]);
    assert_eq!(q(&doc, ":lang(en)"), ["li#b"]);
    assert_eq!(q(&doc, "[data-k^=v][data-k$='1'][data-k*='-']"), ["li#e"]);
    assert_eq!(q(&doc, "[class~=y]"), ["li#a"]);
    assert_eq!(q(&doc, "[DATA-K='V-1' i]"), ["li#e"]);
    assert_eq!(q(&doc, "li:has(ul)"), ["li#c"]);
    assert_eq!(q(&doc, "ul:has(> li > ul)"), ["ul#l"]);
    assert_eq!(q(&doc, "li:has(+ li[hidden])"), ["li#c"]);
    assert_eq!(q(&doc, "li:has(~ [hidden])"), ["li#a", "li#b", "li#c"]);
    assert_eq!(q(&doc, ":root"), ["html"]);
    assert_eq!(q(&doc, "a:link"), ["a#lnk"]);
    assert_eq!(q(&doc, "input:disabled"), ["input#i1"]);
    assert_eq!(q(&doc, "input:enabled"), ["input#i2", "input#i3"]);
    assert_eq!(q(&doc, "input:checked"), ["input#i2"]);
    assert_eq!(q(&doc, "input:required"), ["input#i3"]);
    assert!(doc.query_selector_all("*|*").is_err()); // namespace syntax is unsupported
}

#[test]
fn query_errors_and_state() {
    let doc = html::parse("<a id=x href=#>hi</a><a id=y>no</a>");
    assert!(doc.query_selector_all("a:bogus").is_err());
    let list = css::SelectorList::parse("a:hover").unwrap();
    let x = doc.get_element_by_id("x").unwrap();
    assert!(!list.matches(&doc, x, &css::MatchContext::default()));
    let hovered = |n, s| n == x && s == css::ElementState::Hover;
    assert!(list.matches(&doc, x, &css::MatchContext::with_state(&hovered)));
}
