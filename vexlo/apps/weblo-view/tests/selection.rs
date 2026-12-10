//! Mouse selection, Copy, Select all, the wheel, and the window title/colours following the page.
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use vexlo::{app::{App, render_frame}, input::UiEvent, overlay::Shared};
use weblo_view::{WebView, default_fonts, paint::{Cmd, paint}};

const CELL: (f32, f32) = (9.0, 18.0);

struct Rig {
    view: WebView,
    term: Terminal<TestBackend>,
    shared: std::sync::Arc<Shared>,
}

impl Rig {
    fn new(view: WebView) -> Self {
        let mut r = Rig { view, term: Terminal::new(TestBackend::new(80, 12)).unwrap(), shared: Shared::new() };
        r.frame();
        r
    }
    fn frame(&mut self) {
        render_frame(&mut self.view, &mut self.term, &self.shared, CELL, vexlo::demo::REGULAR, 0.0).unwrap();
    }
    fn find(&self, s: &str) -> (f32, f32) {
        paint(self.view.laid().unwrap(), &default_fonts(), CELL, 0.0, (720.0, 216.0))
            .into_iter()
            .find_map(|c| match c { Cmd::Text { x, y, text, .. } if text.contains(s) => Some((x, y)), _ => None })
            .unwrap_or_else(|| panic!("no {s:?}:\n{}", self.view.dump_text()))
    }
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.view.pointer_moved(Some(from)); // a mouse, not a finger
        self.view.event(UiEvent::Press { id: 1, pos: from });
        self.view.event(UiEvent::Drag { id: 1, pos: to });
        self.view.event(UiEvent::Release);
        self.frame();
    }
    fn ctrl(&mut self, c: char) {
        self.view.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    }
}

const PAGE: &str = r#"<head><title>First title</title><style>body{background:#102030;color:#eeeeee;margin:0}</style></head>
<body><p style="margin:0">alpha beta gamma</p><p style="margin:0">second line here</p></body>"#;

#[test]
fn dragging_selects_text_and_ctrl_c_copies_it() {
    let mut r = Rig::new(WebView::new(PAGE.into()));
    let (x, y) = r.find("alpha");
    // from just before "alpha" to well past the end of the second line
    r.drag((x + 1.0, y + 6.0), (700.0, y + 18.0 + 6.0));
    r.ctrl('c');
    let copied = r.view.take_copy().expect("something was copied");
    assert_eq!(copied, "alpha beta gamma\nsecond line here");
}

#[test]
fn a_partial_drag_copies_only_what_was_covered() {
    let mut r = Rig::new(WebView::new(PAGE.into()));
    let (x, y) = r.find("alpha");
    // "alpha " is 6 characters wide; end the drag inside "beta"
    let mid = x + default_fonts().width(0, "alpha beta", 16.0) - 2.0;
    r.drag((x + 1.0, y + 6.0), (mid, y + 6.0));
    r.ctrl('c');
    let copied = r.view.take_copy().unwrap();
    assert!(copied.starts_with("alpha ") && !copied.contains("gamma"), "{copied:?}");
}

#[test]
fn ctrl_a_selects_everything_and_esc_clears_before_quitting() {
    let mut r = Rig::new(WebView::new(PAGE.into()));
    r.ctrl('a');
    r.ctrl('c');
    let all = r.view.take_copy().unwrap();
    assert!(all.contains("alpha beta gamma") && all.contains("second line here"), "{all:?}");
    r.view.key(KeyEvent::from(KeyCode::Esc));
    assert!(!r.view.should_quit(), "first Esc only clears the selection");
    r.ctrl('c');
    assert_eq!(r.view.take_copy(), None, "nothing selected, nothing copied");
    r.view.key(KeyEvent::from(KeyCode::Esc));
    assert!(r.view.should_quit());
}

#[test]
fn touch_drag_still_scrolls_and_does_not_select() {
    let filler = "<p>line</p>".repeat(40);
    let mut r = Rig::new(WebView::new(format!("<body>{filler}</body>")));
    // no pointer_moved: a finger
    r.view.event(UiEvent::Press { id: 1, pos: (50.0, 150.0) });
    r.view.event(UiEvent::Drag { id: 1, pos: (50.0, 20.0) });
    r.view.event(UiEvent::Release);
    r.frame();
    assert!(r.view.scroll() > 0.0);
    r.ctrl('c');
    assert_eq!(r.view.take_copy(), None);
}

#[test]
fn wheel_scrolls() {
    let filler = "<p>line</p>".repeat(40);
    let mut r = Rig::new(WebView::new(format!("<body>{filler}</body>")));
    r.view.wheel(54.0);
    assert!(r.view.scroll() >= 54.0 - 0.1);
    r.view.wheel(-1000.0);
    assert_eq!(r.view.scroll(), 0.0);
}

#[test]
fn title_and_page_colours_follow_the_page_through_navigation() {
    let d = std::env::temp_dir().join(format!("weblo-title-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let two = r#"<head><title>Second title</title><style>body{background:#ffffff;color:#000000}</style></head><body><a href="one.html">back</a> two</body>"#;
    let one = PAGE.replace("<p style=\"margin:0\">alpha", "<p style=\"margin:0\"><a href=\"two.html\">alpha</a>");
    std::fs::write(d.join("one.html"), &one).unwrap();
    std::fs::write(d.join("two.html"), two).unwrap();
    let mut r = Rig::new(WebView::new(one).with_path(d.join("one.html")));
    assert_eq!(r.view.title().as_deref(), Some("First title"));
    let bg = |r: &Rig| r.term.backend().buffer()[(0, 0)].bg;
    assert_eq!(bg(&r), ratatui::style::Color::Rgb(0x10, 0x20, 0x30));
    r.view.follow("two.html");
    r.frame();
    assert_eq!(r.view.title().as_deref(), Some("Second title"));
    assert_eq!(bg(&r), ratatui::style::Color::Rgb(0xff, 0xff, 0xff));
    r.view.go_back();
    r.frame();
    assert_eq!(r.view.title().as_deref(), Some("First title"));
    assert_eq!(bg(&r), ratatui::style::Color::Rgb(0x10, 0x20, 0x30));
}

#[test]
fn a_click_that_changes_the_title_and_background_updates_the_window() {
    let html = r##"<head><title>Before</title><style>body{background:#000000;color:#fff;margin:0}</style></head>
      <body><p><a id=b href="#">flip</a></p>
      <script>document.getElementById('b').addEventListener('click', function(e){
        e.preventDefault(); document.title = 'After'; document.body.style.background = '#336699'; });</script></body>"##;
    let mut r = Rig::new(WebView::interactive(html.into()).unwrap());
    assert_eq!(r.view.title().as_deref(), Some("Before"));
    let (x, y) = r.find("flip");
    let pos = (x + 5.0, y + 8.0);
    r.view.event(UiEvent::Press { id: 1, pos });
    r.view.event(UiEvent::Click(1));
    r.frame();
    assert_eq!(r.view.title().as_deref(), Some("After"));
    assert_eq!(r.term.backend().buffer()[(0, 5)].bg, ratatui::style::Color::Rgb(0x33, 0x66, 0x99));
}
