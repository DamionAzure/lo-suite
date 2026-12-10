//! `<img>` boxes: natural size, the width/height attributes, `max-width: 100%`, and a missing file.
use weblo_view::{layout::{Content, layout}, paint::{Cmd, paint}, res, text::Fonts};

#[test]
fn images_take_their_size_from_the_file_attributes_and_css() {
    let dir = std::env::temp_dir().join(format!("weblo-img-test-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("res/img")).unwrap();
    image::RgbaImage::from_pixel(40, 20, image::Rgba([200, 0, 0, 255])).save(dir.join("res/img/small.png")).unwrap();
    image::RgbaImage::from_pixel(400, 200, image::Rgba([0, 200, 0, 255])).save(dir.join("res/img/big.png")).unwrap();
    res::set_dir(&dir);
    let html = r#"<body style="margin:0"><div><img id=a src="res/img/small.png"></div>
        <div><img id=b src="res/img/small.png" width="100"></div>
        <div><img id=c src="res/img/big.png" style="max-width:100%"></div>
        <div><img id=d src="res/img/missing.png" alt="nope"></div></body>"#;
    let fonts = Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD);
    let laid = layout(html, (300.0, 600.0), (9.0, 18.0), &fonts);
    let mut sizes = Vec::new();
    laid.walk(&mut |v| {
        if let Content::Image(src) = &v.info.content {
            sizes.push((src.clone(), v.layout.size.width.round(), v.layout.size.height.round()));
        }
    });
    assert_eq!(sizes.len(), 3, "the missing file draws no image box: {sizes:?}");
    assert_eq!(sizes[0], ("res/img/small.png".to_string(), 40.0, 20.0), "natural size");
    assert_eq!(sizes[1], ("res/img/small.png".to_string(), 100.0, 50.0), "width attribute, height follows the aspect ratio");
    assert_eq!(sizes[2], ("res/img/big.png".to_string(), 300.0, 150.0), "max-width: 100% scales it down evenly");
    let cmds = paint(&laid, &fonts, (9.0, 18.0), 0.0, (300.0, 600.0));
    assert_eq!(cmds.iter().filter(|c| matches!(c, Cmd::Image { .. })).count(), 3);
    std::fs::remove_dir_all(dir).ok();
}
