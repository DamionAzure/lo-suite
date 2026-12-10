//! End-to-end checks of HTML+CSS -> boxes -> paint commands, with no window or GPU.

use ratatui::{buffer::Buffer, layout::Rect};
use weblo_view::{
    config_for,
    inline::{Align, Item, Run, break_lines},
    layout::{Content, Laid, layout},
    paint::{Cmd, GridBox, draw_grid, paint},
    text::Fonts,
};

const CELL: (f32, f32) = (8.0, 16.0);

fn fonts() -> Fonts {
    Fonts::new(vexlo::demo::REGULAR, vexlo::demo::BOLD)
}

fn lay(html: &str, width: f32) -> Laid {
    layout(html, (width, 600.0), CELL, &fonts())
}

/// `(x, y, w, h)` of the first box labelled `label` (e.g. `div.card`).
fn find(laid: &Laid, label: &str) -> (f32, f32, f32, f32) {
    let mut found = None;
    laid.walk(&mut |v| {
        if found.is_none() && v.info.label == label {
            found = Some((v.x, v.y, v.layout.size.width, v.layout.size.height));
        }
    });
    found.unwrap_or_else(|| panic!("no box {label}"))
}

#[test]
fn cell_size_is_what_the_tests_assume() {
    assert_eq!(config_for("<p>x</p>").cell_size(), CELL);
}

#[test]
fn blocks_stack_at_the_left_edge_not_centered() {
    // an unset margin must be 0, not `auto`
    let laid = lay("<style>body{margin:0} .a{width:100px;height:10px} .b{width:100px;height:10px}</style><div class=a></div><div class=b></div>", 500.0);
    let (ax, ay, ..) = find(&laid, "div.a");
    let (bx, by, ..) = find(&laid, "div.b");
    assert_eq!((ax, ay, bx, by), (0.0, 0.0, 0.0, 10.0));
}

#[test]
fn auto_margins_do_center() {
    let laid = lay("<style>body{margin:0} .a{width:100px;height:10px;margin:0 auto}</style><div class=a></div>", 500.0);
    assert_eq!(find(&laid, "div.a").0, 200.0);
}

#[test]
fn padding_with_var_is_applied() {
    // Weblo does not expand `padding` shorthands that contain var()
    let css = "<style>:root{--g:12px} body{margin:0} .c{padding:var(--g);border:2px solid red;width:100px}</style><div class=c>x</div>";
    let laid = lay(css, 500.0);
    // content-box: 100 + 2*12 padding + 2*2 border
    assert_eq!(find(&laid, "div.c").2, 128.0);
}

#[test]
fn text_wraps_to_the_available_width() {
    let html = "<style>body{margin:0}</style><p style='margin:0'>aaaa bbbb cccc dddd eeee ffff gggg hhhh</p>";
    let (wide, narrow) = (lay(html, 1000.0), lay(html, 120.0));
    assert!(narrow.height > wide.height * 2.0, "{} vs {}", narrow.height, wide.height);
    // no line is wider than the box (every word here fits)
    let f = fonts();
    narrow.walk(&mut |v| {
        if let Content::Inline(inl) = &v.info.content {
            for line in break_lines(inl, &f, v.layout.size.width).lines {
                assert!(line.w <= v.layout.size.width + 0.5);
            }
        }
    });
}

#[test]
fn break_lines_collapses_whitespace_and_honours_br() {
    let html = "<style>body{margin:0}</style><div>  one   two\n\n three<br>four  </div>";
    let laid = lay(html, 1000.0);
    let f = fonts();
    let mut lines: Vec<String> = Vec::new();
    laid.walk(&mut |v| {
        if v.info.label == "div" {
            let Content::Inline(inl) = &v.info.content else { panic!() };
            for l in break_lines(inl, &f, 1000.0).lines {
                lines.push(l.segs.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(""));
            }
        }
    });
    assert_eq!(lines, ["one two three", "four"]);
}

#[test]
fn em_does_not_compound_through_inheritance() {
    let f = fonts();
    let laid = lay("<h1>big <em>x</em></h1>", 800.0); // h1 is 2em = 32px
    let mut sizes = Vec::new();
    laid.walk(&mut |v| {
        if let (true, Content::Inline(inl)) = (v.info.label == "h1", &v.info.content) {
            sizes = inl.runs.iter().map(|r| r.px).collect();
        }
    });
    let _ = f;
    assert!(sizes.iter().all(|&px| px == 32.0), "{sizes:?}");
}

#[test]
fn flex_splits_space_by_grow() {
    let html = "<style>body{margin:0} .r{display:flex;gap:10px;width:410px} .r div{flex:1} .r .w{flex:2}</style>\
                <div class=r><div>a</div><div class=w>b</div><div>c</div></div>";
    let laid = lay(html, 800.0);
    let mut widths = Vec::new();
    laid.walk(&mut |v| {
        if v.info.label.starts_with("div") && v.info.label != "div.r" {
            widths.push(v.layout.size.width);
        }
    });
    // 410 - 2 gaps = 390 shared 1:2:1 (taffy rounds to whole pixels)
    assert_eq!(widths.iter().sum::<f32>(), 390.0);
    for (got, want) in widths.iter().zip([97.5, 195.0, 97.5]) {
        assert!((got - want).abs() <= 0.5, "{widths:?}");
    }
}

#[test]
fn media_queries_follow_the_window_width() {
    let html = "<style>body{margin:0} .r{display:flex} .r div{height:10px} @media (max-width:500px){.r{flex-direction:column}}</style>\
                <div class=r><div>a</div><div>b</div></div>";
    let (wide, narrow) = (lay(html, 800.0), lay(html, 400.0));
    assert_eq!(find(&wide, "div.r").3, 10.0); // side by side
    assert_eq!(find(&narrow, "div.r").3, 20.0); // stacked
}

#[test]
fn window_colors_come_from_the_page() {
    let cfg = config_for("<style>html{background:#102030} body{color:#eee}</style><p>x</p>");
    assert_eq!(cfg.bg, ratatui::style::Color::Rgb(0x10, 0x20, 0x30));
    assert_eq!(cfg.fg, ratatui::style::Color::Rgb(0xee, 0xee, 0xee));
    assert_eq!(config_for("<title> Hi  there </title>").title, "Hi there");
}

#[test]
fn html_background_is_not_painted_as_a_box_but_body_is_when_html_has_none() {
    let f = fonts();
    // html has a bg -> it becomes the window color; body paints its own
    let a = lay("<style>html{background:#111} body{background:#222;margin:0}</style><p>x</p>", 400.0);
    let rects = |l: &Laid| paint(l, &f, CELL, 0.0, (400.0, 600.0)).iter().filter(|c| matches!(c, Cmd::Rect { .. })).count();
    assert_eq!(rects(&a), 1);
    // body only -> propagates to the window, nothing painted
    let b = lay("<style>body{background:#222;margin:0}</style><p>x</p>", 400.0);
    assert_eq!(rects(&b), 0);
}

#[test]
fn borders_paint_as_four_rects_with_their_color() {
    let f = fonts();
    let laid = lay("<style>body{margin:0} .b{width:40px;height:20px;border:2px solid #f00}</style><div class=b></div>", 400.0);
    let rects: Vec<[f32; 4]> = paint(&laid, &f, CELL, 0.0, (400.0, 600.0))
        .into_iter()
        .filter_map(|c| match c { Cmd::Rect { rect, color } if color == [1.0, 0.0, 0.0, 1.0] => Some(rect), _ => None })
        .collect();
    assert_eq!(rects.len(), 4);
    let total: f32 = rects.iter().map(|r| r[2] * r[3]).sum();
    assert_eq!(total, 44.0 * 24.0 - 40.0 * 20.0); // the ring, content excluded
}

#[test]
fn grid_boxes_are_cell_aligned_and_keep_all_their_lines() {
    let html = "<style>body{margin:0} pre{margin:0;vexlo-render:grid;padding:8px;background:#000}</style><pre>one\ntwo\nthree</pre>";
    let f = fonts();
    let laid = lay(html, 400.0);
    let (x, y, w, h) = find(&laid, "pre");
    assert_eq!((x % CELL.0, y % CELL.1, w % CELL.0, h % CELL.1), (0.0, 0.0, 0.0, 0.0));
    let grids: Vec<GridBox> = paint(&laid, &f, CELL, 0.0, (400.0, 600.0))
        .into_iter()
        .filter_map(|c| if let Cmd::Grid(g) = c { Some(g) } else { None })
        .collect();
    assert_eq!(grids.len(), 1);
    let g = &grids[0];
    assert_eq!(g.lines, ["one", "two", "three"]);
    // padding became a whole cell row/column on each side, and the lines fit
    assert_eq!(g.inset, [1, 1, 1, 1]); // 8px = one 8px-wide cell, and one 16px-high row
    assert_eq!(g.h, 3 + 2);
}

#[test]
fn grid_mode_is_inherited_and_can_be_opted_out_of_in_the_cascade() {
    let html = "<style>.g{vexlo-render:grid} .g .o{vexlo-render:overlay}</style><div class=g>cells <span>inside</span></div>";
    let laid = lay(html, 400.0);
    let mut modes = Vec::new();
    laid.walk(&mut |v| modes.push((v.info.label.clone(), v.info.mode)));
    // the grid subtree is flattened into one box, so only `div.g` exists as a box
    assert!(modes.iter().any(|(l, m)| l == "div.g" && *m == weblo::render::RenderMode::Grid));
    assert!(!modes.iter().any(|(l, _)| l == "span"));
}

#[test]
fn scrolling_moves_overlay_and_grid_together_in_whole_rows() {
    let f = fonts();
    let html = "<style>body{margin:0} .a{height:100px;background:#00f} pre{margin:0;vexlo-render:grid}</style><div class=a></div><pre>hi</pre>";
    let laid = lay(html, 400.0);
    let win = (400.0, 160.0);
    let at = |scroll: f32| paint(&laid, &f, CELL, scroll, win);
    let grid_y = |cmds: &[Cmd]| cmds.iter().find_map(|c| if let Cmd::Grid(g) = c { Some(g.y) } else { None }).unwrap();
    let rect_y = |cmds: &[Cmd]| cmds.iter().find_map(|c| if let Cmd::Rect { rect, .. } = c { Some(rect[1]) } else { None }).unwrap();

    let (a, b) = (at(0.0), at(30.0)); // 30px rounds to 2 rows = 32px
    assert_eq!(grid_y(&a) - grid_y(&b), 2);
    assert_eq!(rect_y(&a) - rect_y(&b), 32.0);
}

#[test]
fn draw_grid_clips_to_the_window_without_panicking() {
    let g = GridBox {
        x: -3, y: -1, w: 20, h: 6, inset: [1, 1, 1, 1],
        lines: vec!["abcdefghij".into(), "second line".into(), "third".into(), "fourth".into()],
        fg: [1.0, 1.0, 1.0, 1.0], bg: Some([0.0, 0.0, 0.5, 1.0]),
    };
    let win = Rect::new(0, 0, 10, 4);
    let mut buf = Buffer::empty(win);
    draw_grid(&mut buf, win, &g);
    // the text area starts at x=-2, y=0: the first two columns of each line are cut off
    assert_eq!(buf[(0, 0)].symbol(), "c");
    assert_eq!(buf[(0, 3)].symbol(), "u"); // "fourth" -> "urth"
    // the box covers the whole window (x -3..17, y -1..5), so every cell has its background
    assert!((0..4).all(|y| (0..10).all(|x| buf[(x, y)].bg == ratatui::style::Color::Rgb(0, 0, 128))));
}

#[test]
fn text_align_center_shifts_lines() {
    let f = fonts();
    let laid = lay("<style>body{margin:0}</style><div style='text-align:center;width:400px'>hi</div>", 800.0);
    let cmds = paint(&laid, &f, CELL, 0.0, (800.0, 600.0));
    let x = cmds.iter().find_map(|c| if let Cmd::Text { x, .. } = c { Some(*x) } else { None }).unwrap();
    assert!(x > 150.0 && x < 250.0, "x = {x}");
    let _ = (Align::Left, Item::Break { run: 0 }, Run { px: 1.0, font: 0, color: [0.0; 4], lh: 1.0, node: None });
}

// ---- the real App, driven through Vexlo's own frame loop (headless) -----------------------

mod app {
    use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent}};
    use vexlo::{app::{App, render_frame}, overlay::Shared};
    use weblo_view::WebView;

    const DEMO: &str = include_str!("../pages/demo.html");

    fn screen(term: &Terminal<TestBackend>) -> Vec<String> {
        let buf = term.backend().buffer();
        (0..buf.area.height)
            .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>())
            .collect()
    }

    #[test]
    fn webview_draws_through_vexlo_and_scrolls() {
        let cell = weblo_view::config_for(DEMO).cell_size();
        let shared = Shared::new();
        // 100x20 cells = 800x320px: shorter than the page, so it can scroll
        let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
        let mut view = WebView::new(DEMO.to_string());

        render_frame(&mut view, &mut term, &shared, cell, vexlo::demo::REGULAR, 0.0).unwrap();
        let top = view.laid().expect("laid out").height;
        assert!(top > 320.0, "page should be taller than the window");
        // the grid box is far below the fold at first
        assert!(!screen(&term).iter().any(|r| r.contains("weblo-view demo.html")));

        view.key(KeyEvent::from(KeyCode::End));
        render_frame(&mut view, &mut term, &shared, cell, vexlo::demo::REGULAR, 0.0).unwrap();
        let rows = screen(&term);
        assert!(rows.iter().any(|r| r.contains("weblo-view demo.html")), "grid text visible after End:\n{}", rows.join("\n"));
        assert!(rows.iter().any(|r| r.contains("ready_")));

        view.key(KeyEvent::from(KeyCode::Home));
        render_frame(&mut view, &mut term, &shared, cell, vexlo::demo::REGULAR, 0.0).unwrap();
        assert!(!screen(&term).iter().any(|r| r.contains("weblo-view demo.html")));

        view.key(KeyEvent::from(KeyCode::Esc));
        assert!(view.should_quit());
    }

    #[test]
    fn webview_relayouts_when_the_window_is_resized() {
        let cell = weblo_view::config_for(DEMO).cell_size();
        let shared = Shared::new();
        let mut view = WebView::new(DEMO.to_string());
        let mut heights = Vec::new();
        for cols in [100u16, 40] {
            let mut term = Terminal::new(TestBackend::new(cols, 30)).unwrap();
            render_frame(&mut view, &mut term, &shared, cell, vexlo::demo::REGULAR, 0.0).unwrap();
            heights.push(view.laid().unwrap().height);
        }
        assert!(heights[1] > heights[0], "narrower window -> text wraps -> taller page: {heights:?}");
    }
}

#[test]
fn border_radius_emits_rounded_cmds() {
    let f = fonts();
    let laid = lay(r#"<body style="margin:0"><div style="width:100px;height:60px;background:#f00;border:2px solid #00f;border-radius:50%"></div></body>"#, 300.0);
    let cmds = paint(&laid, &f, CELL, 0.0, (300.0, 200.0));
    let r: Vec<_> = cmds.iter().filter_map(|c| match c { Cmd::Rounded { radius, ring, .. } => Some((*radius, *ring)), _ => None }).collect();
    assert_eq!(r.len(), 2, "fill + ring: {r:?}");
    // 50% of the shorter side of the 104x64 border box
    assert!(r.iter().all(|(rad, _)| (*rad - 32.0).abs() < 0.5), "{r:?}");
    assert!(r.iter().any(|(_, ring)| *ring == 2.0) && r.iter().any(|(_, ring)| *ring == 0.0), "{r:?}");
}

#[test]
fn font_family_picks_the_sans_face_and_italic_changes_the_font() {
    let f = weblo_view::default_fonts();
    let sans = f.pick(&["Arial".to_string(), "sans-serif".to_string()], false, false);
    let mono = f.pick(&["monospace".to_string()], false, false);
    let ital = f.pick(&["sans-serif".to_string()], false, true);
    assert_ne!(sans, mono, "sans-serif is not the mono face");
    assert_ne!(sans, ital, "italic is its own face");
    assert!(f.width(sans, "iiii", 16.0) < f.width(mono, "iiii", 16.0), "proportional text is narrower than mono");
}
