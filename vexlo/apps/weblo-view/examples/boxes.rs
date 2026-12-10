use weblo_view::{layout::{layout_doc, StyleCache, Content}, text::Fonts};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let js = weblo_js::JsPage::load(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    js.set_viewport(1000.0, 700.0);
    js.advance(1000);
    let fonts = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
    let laid = layout_doc(&js.document(), (1000.0, 700.0), (9.0, 18.0), &fonts, &mut StyleCache::default());
    laid.walk(&mut |v| {
        if v.y > 700.0 { return; }
        let kind = match &v.info.content { Content::Inline(_) => "inline", Content::Grid(_) => "grid", Content::Image(_) => "image", Content::Boxes => "boxes" };
        println!("{:<34} {kind:<6} x={:<6.0} y={:<5.0} w={:<6.0} h={:.0}", v.info.label, v.x, v.y, v.layout.size.width, v.layout.size.height);
    });
}
