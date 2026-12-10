// Headless: load a scripted page, lay it out, print what would be drawn, click, repeat.
use weblo_view::{layout::{layout_doc, StyleCache}, paint::{paint, Cmd}, text::Fonts};
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let click = std::env::args().nth(2);
    let js = weblo_js::JsPage::load(&std::fs::read_to_string(path).unwrap()).unwrap();
    js.advance(1000);
    let fonts = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
    let (vp, cell) = ((1000.0, 700.0), (9.0, 18.0));
    let mut cache = StyleCache::default();
    let show = |js: &weblo_js::JsPage, cache: &mut StyleCache| {
        let t = std::time::Instant::now();
        let laid = layout_doc(&js.document(), vp, cell, &fonts, cache);
        let el = t.elapsed();
        let cmds = paint(&laid, &fonts, cell, 0.0, vp);
        let texts: Vec<String> = cmds.iter().filter_map(|c| if let Cmd::Text { text, y, x, .. } = c { Some(format!("({:.0},{:.0}) {}", x, y, text)) } else { None }).collect();
        let rects = cmds.iter().filter(|c| matches!(c, Cmd::Rect { .. })).count();
        println!("layout {:?}: doc height {}, {} rects, {} text runs", el, laid.height, rects, texts.len());
        for t in texts.iter().take(25) { println!("  {}", &t[..t.len().min(110)]); }
        laid
    };
    let laid = show(&js, &mut cache);
    if let Some(sel) = click {
        // find the element for the selector, then hit-test its text position by clicking directly
        println!("click {sel}: {}", js.click(&sel));
        js.advance(500);
        let _ = laid;
        show(&js, &mut cache);
    }
}
