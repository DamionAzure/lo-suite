use weblo::css::{value::Color, ElementState, MatchContext, Specificity};
use weblo::render::{RenderMode, SnapMode};
use weblo::style::{MediaEnv, Page};

fn page(html: &str) -> Page {
    Page::from_html(html, MediaEnv::default())
}

fn kw(p: &Page, id: &str, prop: &str) -> Option<String> {
    let n = p.document.get_element_by_id(id).unwrap();
    p.style(n).unwrap().keyword(prop)
}

fn val(p: &Page, id: &str, prop: &str) -> Option<String> {
    let n = p.document.get_element_by_id(id).unwrap();
    p.style(n).unwrap().get(prop).map(weblo::css::syntax::components_to_css)
}

#[test]
fn specificity_order_and_important() {
    let p = page(
        "<style>
            p { color: red } #a { color: blue } .c { color: green }
            #b { color: blue } p.c { color: green !important } p { color: black }
            #c { width: 1px } #c { width: 2px }
         </style>
         <p id=a class=c>x</p><p id=b class=c>y</p><p id=c>z</p><p id=d style='color: pink'>w</p><p id=e style='color: pink' class=c>v</p>",
    );
    assert_eq!(kw(&p, "a", "color").as_deref(), Some("green")); // !important beats the id
    assert_eq!(kw(&p, "b", "color").as_deref(), Some("green"));
    assert_eq!(val(&p, "c", "width").as_deref(), Some("2px")); // later wins on a tie
    assert_eq!(kw(&p, "d", "color").as_deref(), Some("pink")); // inline beats `p`
    assert_eq!(kw(&p, "e", "color").as_deref(), Some("green")); // author !important beats inline normal
}

#[test]
fn ua_defaults_and_inheritance() {
    let p = page("<style>div { color: #123456; font-size: 20px }</style><div id=d><span id=s>x</span><h1 id=h>t</h1><script id=sc></script></div>");
    assert_eq!(kw(&p, "d", "display").as_deref(), Some("block"));
    assert_eq!(kw(&p, "s", "display"), None); // inline is the initial value
    assert_eq!(kw(&p, "sc", "display").as_deref(), Some("none"));
    let s = p.style(p.document.get_element_by_id("s").unwrap()).unwrap();
    assert_eq!(s.color("color"), Some(Color::rgb(0x12, 0x34, 0x56))); // inherited
    assert_eq!(s.get("margin-top"), None); // not inherited
    assert_eq!(kw(&p, "h", "font-weight").as_deref(), Some("bold"));
    assert_eq!(val(&p, "h", "font-size").as_deref(), Some("2em"));
}

#[test]
fn shorthand_expansion_and_longhand_override() {
    let p = page("<style>div { margin: 1px 2px 3px } #a { margin-left: 9px } #b { padding: 5px }</style><div id=a></div><div id=b></div>");
    assert_eq!(val(&p, "a", "margin-top").as_deref(), Some("1px"));
    assert_eq!(val(&p, "a", "margin-right").as_deref(), Some("2px"));
    assert_eq!(val(&p, "a", "margin-bottom").as_deref(), Some("3px"));
    assert_eq!(val(&p, "a", "margin-left").as_deref(), Some("9px")); // higher specificity longhand wins
    assert_eq!(val(&p, "b", "padding-left").as_deref(), Some("5px"));
}

#[test]
fn custom_properties() {
    let p = page(
        "<style>
           :root { --gap: 4px; --pad: calc(var(--gap) * 2); --c: #f00; --loop-a: var(--loop-b); --loop-b: var(--loop-a) }
           .box { margin: var(--gap); width: var(--pad); color: var(--missing, blue); height: var(--missing) ; border-color: var(--c) }
           .inner { --gap: 10px }
           .loop { top: var(--loop-a, 7px) }
         </style>
         <div class=box id=a><div class='box inner' id=b></div></div><div class=loop id=l></div>",
    );
    assert_eq!(val(&p, "a", "width").as_deref(), Some("calc(4px * 2)"));
    assert_eq!(val(&p, "a", "margin").as_deref(), Some("4px")); // shorthand with var() stays unexpanded
    assert_eq!(kw(&p, "a", "color").as_deref(), Some("blue")); // fallback
    assert_eq!(val(&p, "a", "height"), None); // no fallback -> invalid
    assert_eq!(val(&p, "b", "margin").as_deref(), Some("10px")); // redefined on the element
    assert_eq!(val(&p, "b", "width").as_deref(), Some("calc(4px * 2)")); // --pad was resolved on :root already
    assert_eq!(val(&p, "l", "top").as_deref(), Some("7px")); // cycle -> fallback
    let n = p.document.get_element_by_id("a").unwrap();
    assert_eq!(p.style(n).unwrap().color("border-color"), Some(Color::rgb(255, 0, 0)));
}

#[test]
fn css_wide_keywords() {
    let p = page("<style>#p { color: red; margin-top: 3px } #c { color: inherit; margin-top: inherit; font-weight: initial } #u { color: unset; margin-top: unset }</style>
        <div id=p><b id=c></b><b id=u></b></div>");
    assert_eq!(kw(&p, "c", "color").as_deref(), Some("red"));
    assert_eq!(val(&p, "c", "margin-top").as_deref(), Some("3px"));
    assert_eq!(kw(&p, "c", "font-weight"), None); // initial beats the UA's `bold`
    assert_eq!(kw(&p, "u", "color").as_deref(), Some("red")); // unset on an inherited property
    assert_eq!(val(&p, "u", "margin-top"), None); // unset on a non-inherited one
}

#[test]
fn layers() {
    let p = page(
        "<style>
           @layer base, theme;
           @layer theme { p { color: green; width: 1px !important } }
           @layer base  { #a { color: red; width: 2px !important } }
           p { height: 5px }
           @layer base { p { height: 9px } }
         </style><p id=a>x</p>",
    );
    assert_eq!(kw(&p, "a", "color").as_deref(), Some("green")); // theme is declared after base, so it wins
    assert_eq!(val(&p, "a", "height").as_deref(), Some("5px")); // unlayered beats any layer
    assert_eq!(val(&p, "a", "width").as_deref(), Some("2px")); // !important flips: earlier layer wins
}

#[test]
fn media_and_supports() {
    let html = "<style>
          p { color: red }
          @media (min-width: 1000px) { p { color: green } }
          @media (max-width: 500px), print { p { color: blue } }
          @media (400px <= width < 900px) { p { padding-top: 1px } }
          @media (prefers-color-scheme: dark) { p { background-color: black } }
          @media not screen { p { top: 1px } }
          @supports (display: grid) and (color: red) { p { left: 1px } }
          @supports not (display: grid) { p { right: 1px } }
          @supports selector(:has(a)) { p { bottom: 1px } }
        </style><p id=a>x</p>";
    let wide = Page::from_html(html, MediaEnv { width: 1200.0, height: 800.0, dark: true, print: false });
    assert_eq!(kw(&wide, "a", "color").as_deref(), Some("green"));
    assert_eq!(kw(&wide, "a", "background-color").as_deref(), Some("black"));
    assert_eq!(val(&wide, "a", "padding-top"), None);
    assert_eq!(val(&wide, "a", "top"), None);
    assert_eq!(val(&wide, "a", "left").as_deref(), Some("1px"));
    assert_eq!(val(&wide, "a", "right"), None);
    assert_eq!(val(&wide, "a", "bottom").as_deref(), Some("1px"));
    let narrow = Page::from_html(html, MediaEnv { width: 450.0, height: 800.0, dark: false, print: false });
    assert_eq!(kw(&narrow, "a", "color").as_deref(), Some("blue"));
    assert_eq!(val(&narrow, "a", "padding-top").as_deref(), Some("1px"));
    assert_eq!(kw(&narrow, "a", "background-color"), None);
}

#[test]
fn hover_restyle_and_pseudo_elements() {
    let mut p = page("<style>a { color: red } a:hover { color: blue } a::before { content: '>' ; color: green }</style><a id=x href=#>l</a>");
    assert_eq!(kw(&p, "x", "color").as_deref(), Some("red"));
    let x = p.document.get_element_by_id("x").unwrap();
    let hovered = move |n, s| n == x && s == ElementState::Hover;
    p.restyle(&MatchContext::with_state(&hovered));
    assert_eq!(kw(&p, "x", "color").as_deref(), Some("blue"));

    let parent = p.style(x).unwrap().clone();
    let before = p.cascade.compute_element(
        &p.document,
        x,
        Some(&parent),
        Some(&weblo::css::selector::PseudoElement::Before),
        &MatchContext::default(),
    );
    assert_eq!(before.keyword("color").as_deref(), Some("green"));
    assert_eq!(before.get("content").map(weblo::css::syntax::components_to_css).as_deref(), Some("\">\""));
}

#[test]
fn nested_css_in_cascade() {
    let p = page("<style>.card { color: red; &:hover { color: blue } .t { color: green } }</style><div class=card><i id=t class=t></i></div>");
    assert_eq!(kw(&p, "t", "color").as_deref(), Some("green"));
}

#[test]
fn link_stylesheets_and_scripts_are_reported() {
    let p = page("<link rel='stylesheet' href='a.css'><link rel=icon href=i.png><style media='print'>p{color:red}</style><style>@import 'b.css'; p{color:blue}</style><script src=x.js></script><script>var a=1;</script><p id=a>");
    assert_eq!(p.external_stylesheets, ["a.css", "b.css"]);
    assert_eq!(kw(&p, "a", "color").as_deref(), Some("blue")); // media=print sheet skipped
    let s = p.scripts();
    assert_eq!(s[0].0.as_deref(), Some("x.js"));
    assert_eq!(s[1], (None, "var a=1;".to_string()));
    let mut p = p;
    p.add_stylesheet("p { color: pink }");
    assert_eq!(kw(&p, "a", "color").as_deref(), Some("pink"));
}

#[test]
fn render_mode_default_inherit_and_optout() {
    let p = page(
        "<style>
           .log-panel { vexlo-render: grid; vexlo-snap: outward }
           .log-panel .fancy { vexlo-render: overlay }
           @media (max-width: 100px) { #plain { vexlo-render: grid } }
         </style>
         <div id=plain></div><div class=log-panel id=g><p id=child><span id=deep></span></p><div class=fancy id=f><b id=inner></b></div></div>",
    );
    let mode = |id: &str| {
        let s = p.style(p.document.get_element_by_id(id).unwrap()).unwrap();
        (s.render_mode(), s.snap_mode())
    };
    assert_eq!(mode("plain"), (RenderMode::Overlay, SnapMode::Nearest)); // default
    assert_eq!(mode("g"), (RenderMode::Grid, SnapMode::Outward));
    assert_eq!(mode("deep"), (RenderMode::Grid, SnapMode::Outward)); // inherited by descendants
    assert_eq!(mode("f"), (RenderMode::Overlay, SnapMode::Outward)); // opted back out
    assert_eq!(mode("inner"), (RenderMode::Overlay, SnapMode::Outward)); // ...and its children follow
}

#[test]
fn specificity_exposed() {
    assert!(Specificity(1, 0, 0) > Specificity(0, 99, 99));
}
