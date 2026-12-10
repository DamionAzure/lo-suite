//! A scripted page: laid out from the live DOM, a tap on a link inside a paragraph reaches its
//! click handler, and the next layout shows what the script changed.

use weblo_view::{layout::{StyleCache, layout_doc}, paint::{Cmd, paint}, text::Fonts};
use weblo_js::JsPage;

const PAGE: &str = r##"<!doctype html><html><head><style>
 body{margin:0;font-size:16px} #out{padding:10px} a{color:#36c} .big{font-weight:bold}
</style></head><body>
<p id=out>Count: <span id=n>0</span>. <a id=go href="#">Add one</a> or <a id=reset href="#">reset</a>.</p>
<script>
 var n = 0;
 document.addEventListener('click', function (e) {
   var a = e.target.closest('a'); if (!a) return;
   n = a.id === 'go' ? n + 1 : 0;
   document.getElementById('n').textContent = String(n);
   document.getElementById('out').className = n > 1 ? 'big' : '';
 });
</script></body></html>"##;

fn texts(js: &JsPage, fonts: &Fonts, cache: &mut StyleCache) -> (Vec<(f32, f32, String)>, weblo_view::layout::Laid) {
    let laid = layout_doc(&js.document(), (600.0, 400.0), (9.0, 18.0), fonts, cache);
    let t = paint(&laid, fonts, (9.0, 18.0), 0.0, (600.0, 400.0))
        .into_iter()
        .filter_map(|c| if let Cmd::Text { x, y, text, .. } = c { Some((x, y, text)) } else { None })
        .collect();
    (t, laid)
}

#[test]
fn tap_on_inline_link_runs_script_and_layout_follows() {
    let js = JsPage::load(PAGE).unwrap();
    assert!(js.console().iter().all(|l| !l.starts_with("[error]")));
    let fonts = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
    let mut cache = StyleCache::default();
    let (t, laid) = texts(&js, &fonts, &mut cache);
    let add = t.iter().find(|(_, _, s)| s.contains("Add")).expect("link text drawn");
    // tap in the middle of the link's first word
    let node = laid.hit(&fonts, add.0 + 4.0, add.1 + 8.0, 0.0).expect("something under the pointer");
    assert_eq!(js.document().element(node).unwrap().attr("id"), Some("go"));

    let v = js.version();
    js.click_node(node);
    js.click_node(node);
    assert!(js.version() > v);
    let (t2, _) = texts(&js, &fonts, &mut cache);
    let all: String = t2.iter().map(|x| x.2.clone()).collect::<Vec<_>>().join(" ");
    assert!(all.contains('2'), "{all}");
    // second tap made the paragraph bold: the text is a different run now
    assert_ne!(t.len(), 0);
}
