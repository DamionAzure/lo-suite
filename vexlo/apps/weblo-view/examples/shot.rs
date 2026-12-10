// Headless "screenshot": lay out a scripted page, optionally tap text (by substring), dump paint commands as JSON.
use weblo_view::{layout::{layout_doc, StyleCache}, paint::{paint, Cmd}, text::Fonts};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let res = std::env::var("WEBLO_RES").unwrap_or_else(|_| std::path::Path::new(&a[1]).parent().map_or(".".into(), |d| d.to_string_lossy().into_owned()));
    weblo_view::res::set_dir(if res.is_empty() { ".".into() } else { res });
    let js = weblo_js::JsPage::load(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let (vw, vh): (f32, f32) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    js.set_viewport(vw, vh);
    js.advance(1000);
    let fonts = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
    let cell = (9.0, 18.0);
    let mut cache = StyleCache::default();
    let mut laid = layout_doc(&js.document(), (vw, vh), cell, &fonts, &mut cache);
    // taps: remaining args are text snippets to tap, in order
    for tap in &a[5..] {
        let cmds = paint(&laid, &fonts, cell, 0.0, (vw, vh));
        let hit = cmds.iter().find_map(|c| match c { Cmd::Text { x, y, text, .. } if text.contains(tap.as_str()) => Some((*x + 5.0, *y + 8.0)), _ => None });
        let Some((x, y)) = hit else { eprintln!("no text {tap:?}"); continue };
        let Some(n) = laid.hit(&fonts, x, y, 0.0) else { eprintln!("nothing at {x},{y}"); continue };
        js.click_node(n);
        js.advance(1000);
        for l in js.console() { if l.starts_with("[error]") || l.starts_with("[warn]") { eprintln!("{}", &l[..l.len().min(200)]); } }
        laid = layout_doc(&js.document(), (vw, vh), cell, &fonts, &mut cache);
    }
    let bg = laid.canvas.bg.unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let mut out = format!("{{\"w\":{vw},\"h\":{vh},\"bg\":{:?},\"cmds\":[", bg);
    let mut first = true;
    for c in paint(&laid, &fonts, cell, 0.0, (vw, vh)) {
        if !first { out.push(','); }
        first = false;
        match c {
            Cmd::Rect { rect, color } => out += &format!("[\"r\",{:?},{:?}]", rect, color),
            Cmd::Rounded { rect, color, radius, ring } => out += &format!("[\"R\",{:?},{:?},{radius},{ring}]", rect, color),
            Cmd::Text { x, y, text, px, font, color } => out += &format!("[\"t\",{x},{y},{},{px},{font},{:?}]", js_str(&text), color),
            Cmd::Image { rect, src, alpha } => out += &format!("[\"i\",{:?},{},{alpha}]", rect, js_str(&src)),
            Cmd::Grid(_) => {}
        }
    }
    out.push_str("]}");
    std::fs::write(&a[4], out).unwrap();
}

fn js_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
