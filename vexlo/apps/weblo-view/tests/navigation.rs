//! Links, history, anchors and `:hover` in a `WebView`, driven the way the window shell drives it.
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent}};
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
    /// Position and colour of the first text run containing `s`, in window pixels.
    fn find(&self, s: &str) -> (f32, f32, [f32; 4]) {
        let laid = self.view.laid().unwrap();
        paint(laid, &default_fonts(), CELL, 0.0, (720.0, 216.0))
            .into_iter()
            .find_map(|c| match c { Cmd::Text { x, y, text, color, .. } if text.contains(s) => Some((x, y, color)), _ => None })
            .unwrap_or_else(|| panic!("no text {s:?} on screen:\n{}", self.view.dump_text()))
    }
    fn click_on(&mut self, s: &str) {
        let (x, y, _) = self.find(s);
        let pos = (x + 6.0, y + 9.0);
        self.view.pointer_moved(Some(pos));
        self.view.event(UiEvent::Press { id: 1, pos });
        self.view.event(UiEvent::Click(1));
        self.frame();
    }
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("weblo-nav-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

const ONE: &str = r#"<body style="margin:0"><p>Page one</p><p><a href="two.html">Go to two</a></p><p><a href="https://example.com/">Outside</a></p></body>"#;
const TWO: &str = r#"<body style="margin:0"><p>Page two</p><p><a href="one.html">Back to one</a></p></body>"#;

#[test]
fn a_link_opens_the_next_file_and_back_returns() {
    let d = tmp("files");
    std::fs::write(d.join("one.html"), ONE).unwrap();
    std::fs::write(d.join("two.html"), TWO).unwrap();
    let mut r = Rig::new(WebView::new(ONE.into()).with_path(d.join("one.html")));
    r.click_on("Go to two");
    assert!(r.view.dump_text().contains("Page two"), "{}", r.view.dump_text());
    r.click_on("Back to one");
    assert!(r.view.dump_text().contains("Page one"));
    r.view.key(KeyEvent::from(KeyCode::Backspace)); // back to two
    r.frame();
    assert!(r.view.dump_text().contains("Page two"));
    r.view.key(KeyEvent::new(KeyCode::Right, ratatui::crossterm::event::KeyModifiers::ALT)); // forward to one
    r.frame();
    assert!(r.view.dump_text().contains("Page one"));
}

#[test]
fn external_links_are_reported_not_opened() {
    let mut r = Rig::new(WebView::new(ONE.into()));
    r.click_on("Outside");
    assert!(r.view.dump_text().contains("Page one"), "still on the same page");
    assert!(r.view.note().is_some_and(|n| n.contains("example.com")), "{:?}", r.view.note());
}

#[test]
fn anchors_scroll_to_the_element() {
    let filler = "<p>line</p>".repeat(40);
    let html = format!(r##"<body style="margin:0"><p><a href="#end">jump</a></p>{filler}<h2 id="end">The end</h2></body>"##);
    let mut r = Rig::new(WebView::new(html));
    assert!(r.view.dump_text().contains("jump"));
    r.click_on("jump");
    assert!(r.view.dump_text().contains("The end"), "scrolled to the anchor:\n{}", r.view.dump_text());
    assert!(!r.view.dump_text().contains("jump"), "the link scrolled off");
}

#[test]
fn hover_applies_css_hover_rules_and_shows_the_target() {
    let html = r#"<style>a{color:#0000ff} a:hover{color:#ff0000}</style><body style="margin:0"><p><a href="two.html">link</a></p></body>"#;
    let mut r = Rig::new(WebView::new(html.into()));
    assert_eq!(r.find("link").2[..3], [0.0, 0.0, 1.0]);
    let (x, y, _) = r.find("link");
    r.view.pointer_moved(Some((x + 4.0, y + 9.0)));
    r.frame();
    assert_eq!(r.find("link").2[..3], [1.0, 0.0, 0.0], "red while hovered");
    assert_eq!(r.view.note(), Some("two.html"));
    r.view.pointer_moved(None);
    r.frame();
    assert_eq!(r.find("link").2[..3], [0.0, 0.0, 1.0], "blue again");
    assert_eq!(r.view.note(), None);
}

#[test]
fn a_script_that_prevents_default_stops_the_navigation() {
    let d = tmp("prevent");
    std::fs::write(d.join("two.html"), TWO).unwrap();
    let html = r#"<body style="margin:0"><p>Stay here</p><p><a id=l href="two.html">stay</a></p>
      <script>document.getElementById('l').addEventListener('click', function(e){ e.preventDefault(); });</script></body>"#;
    let mut r = Rig::new(WebView::interactive(html.into()).unwrap().with_path(d.join("one.html")));
    r.click_on("stay");
    assert!(r.view.dump_text().contains("Stay here"), "{}", r.view.dump_text());
}
