use weblo::html;

fn tree(s: &str) -> String {
    html::parse(s).debug_tree()
}

#[test]
fn skeleton_is_implied() {
    assert_eq!(
        tree("hello"),
        "| <html>\n|   <head>\n|   <body>\n|     \"hello\"\n"
    );
    assert_eq!(tree(""), "| <html>\n|   <head>\n|   <body>\n");
}

#[test]
fn doctype_head_body() {
    let t = tree("<!DOCTYPE html><title>T &amp; U</title><meta charset=utf-8><p>x");
    assert_eq!(
        t,
        "| <!DOCTYPE html>\n| <html>\n|   <head>\n|     <title>\n|       \"T & U\"\n|     <meta>\n|       charset=\"utf-8\"\n|   <body>\n|     <p>\n|       \"x\"\n"
    );
}

#[test]
fn p_and_li_autoclose() {
    let d = html::parse("<p>a<p>b<div>c</div><ul><li>1<li>2<ul><li>x</ul><li>3</ul>");
    assert_eq!(
        d.body().map(|b| d.inner_html(b)).unwrap(),
        "<p>a</p><p>b</p><div>c</div><ul><li>1</li><li>2<ul><li>x</li></ul></li><li>3</li></ul>"
    );
}

#[test]
fn definition_lists_and_headings() {
    let d = html::parse("<dl><dt>a<dd>b<dt>c<dd>d</dl><h1>x<h2>y</h2>");
    assert_eq!(
        d.inner_html(d.body().unwrap()),
        "<dl><dt>a</dt><dd>b</dd><dt>c</dt><dd>d</dd></dl><h1>x</h1><h2>y</h2>"
    );
}

#[test]
fn tables_get_implied_parts() {
    let d = html::parse("<table><tr><td>a<td>b<tr><td>c</table>");
    assert_eq!(
        d.inner_html(d.body().unwrap()),
        "<table><tbody><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></tbody></table>"
    );
}

#[test]
fn table_foster_parenting() {
    let d = html::parse("<table>oops<tr><td>a</td></tr></table>");
    assert_eq!(
        d.inner_html(d.body().unwrap()),
        "oops<table><tbody><tr><td>a</td></tr></tbody></table>"
    );
}

#[test]
fn nested_tables_and_cells() {
    let d = html::parse("<table><tr><td><table><tr><td>in</table><td>out</table>");
    assert_eq!(
        d.inner_html(d.body().unwrap()),
        "<table><tbody><tr><td><table><tbody><tr><td>in</td></tr></tbody></table></td><td>out</td></tr></tbody></table>"
    );
}

#[test]
fn raw_text_elements() {
    let d = html::parse("<script>if (a<b && c>d) { x = '</p>' }</script><style>a>b{}</style><textarea>\n<b>&amp;</textarea>");
    let s = d.get_elements_by_tag_name("script")[0];
    assert_eq!(d.text_content(s), "if (a<b && c>d) { x = '</p>' }");
    let t = d.get_elements_by_tag_name("textarea")[0];
    assert_eq!(d.text_content(t), "<b>&"); // leading newline dropped, entity decoded, tag kept as text
    assert!(d.get_elements_by_tag_name("b").is_empty());
}

#[test]
fn void_elements_and_self_closing_div() {
    let d = html::parse("<p>a<br>b<img src=x><input disabled></p><div/>text");
    assert_eq!(
        d.inner_html(d.body().unwrap()),
        "<p>a<br>b<img src=\"x\"><input disabled=\"\"></p><div>text</div>"
    );
}

#[test]
fn misnested_end_tags() {
    // </div> must not close a <span> that is still open inside it... it closes both:
    let d = html::parse("<div><span>x</div>y");
    assert_eq!(d.inner_html(d.body().unwrap()), "<div><span>x</span></div>y");
    // stray end tags are ignored
    let d = html::parse("a</b>b</div>c");
    assert_eq!(d.inner_html(d.body().unwrap()), "abc");
    // </p> without <p> makes an empty paragraph, </br> is a <br>
    let d = html::parse("</p></br>");
    assert_eq!(d.inner_html(d.body().unwrap()), "<p></p><br>");
}

#[test]
fn pre_swallows_first_newline() {
    let d = html::parse("<pre>\nline1\n\nline2</pre>");
    assert_eq!(d.text_content(d.get_elements_by_tag_name("pre")[0]), "line1\n\nline2");
}

#[test]
fn comments_everywhere() {
    let t = tree("<!--a--><html><!--b--><body><!--c--></body></html><!--d-->");
    assert_eq!(
        t,
        "| <!-- a -->\n| <html>\n|   <!-- b -->\n|   <head>\n|   <body>\n|     <!-- c -->\n|     <!-- d -->\n"
    );
}

#[test]
fn body_and_html_attributes_merge() {
    let d = html::parse("<html lang=en><body class=a><p>x<body class=b id=z>");
    let body = d.body().unwrap();
    let e = d.element(body).unwrap();
    assert_eq!(e.attr("class"), Some("a"));
    assert_eq!(e.attr("id"), Some("z"));
    assert_eq!(d.element(d.document_element().unwrap()).unwrap().attr("lang"), Some("en"));
}

#[test]
fn anchors_do_not_nest() {
    let d = html::parse("<a href=1>x<a href=2>y</a>");
    assert_eq!(d.inner_html(d.body().unwrap()), "<a href=\"1\">x</a><a href=\"2\">y</a>");
}

#[test]
fn svg_in_html() {
    let d = html::parse("<svg viewbox='0 0 1 1'><path d='M0 0'/><foreignobject><div>hi</div></foreignobject><linearGradient/></svg><p>after");
    let svg = d.get_elements_by_tag_name("svg")[0];
    assert_eq!(d.element(svg).unwrap().attr("viewBox"), Some("0 0 1 1"));
    assert_eq!(
        d.inner_html(d.body().unwrap()),
        "<svg viewBox=\"0 0 1 1\"><path d=\"M0 0\"></path><foreignObject><div>hi</div></foreignObject><linearGradient></linearGradient></svg><p>after</p>"
    );
}

#[test]
fn div_breaks_out_of_svg() {
    let d = html::parse("<svg><g><div>x</div></g></svg>");
    assert_eq!(d.inner_html(d.body().unwrap()), "<svg><g></g></svg><div>x</div>");
}

#[test]
fn roundtrip_is_stable() {
    let src = "<!DOCTYPE html><html><head><title>t</title><style>p>a{color:red}</style></head><body><p class=\"a b\">x &amp; y &lt; z&nbsp;!</p><ul><li>1</li></ul><!--c--></body></html>";
    let once = html::parse(src).to_html();
    let twice = html::parse(&once).to_html();
    assert_eq!(once, twice);
    assert_eq!(once, src.replace("&nbsp;", "&nbsp;"));
}

#[test]
fn errors_are_reported_not_fatal() {
    let p = html::parse_with_errors("<div class=a class=b></p><!-- x");
    assert!(p.errors.iter().any(|e| e.message == "duplicate-attribute"));
    assert!(p.errors.iter().any(|e| e.message == "eof-in-comment"));
}

#[test]
fn queries() {
    let d = html::parse("<div id=a><p class='x y'>1</p><p>2</p></div>");
    assert!(d.get_element_by_id("a").is_some());
    let ps = d.get_elements_by_tag_name("P");
    assert_eq!(ps.len(), 2);
    assert!(d.element(ps[0]).unwrap().has_class("y"));
    assert_eq!(d.ancestors(ps[0]).filter_map(|n| d.tag_name(n)).collect::<Vec<_>>(), ["div", "body", "html"]);
}

#[test]
fn unicode_and_stray_lt() {
    let d = html::parse("<p title='日本語'>héllo → a < b & c</p>");
    let p = d.get_elements_by_tag_name("p")[0];
    assert_eq!(d.element(p).unwrap().attr("title"), Some("日本語"));
    assert_eq!(d.text_content(p), "héllo → a < b & c");
}

#[test]
fn big_input_is_linear_enough() {
    let s = "<div><p>text <b>x</b> &amp; more</p></div>".repeat(20000);
    let d = html::parse(&s);
    assert!(d.len() > 100_000);
}
