//! The menu drawn headlessly, hosting the real Countant and Wakebouy over scripted data (no libraries needed).
use countant_vexlo::{Countant, model as cm};
use menu_vexlo::{Backend, Child, Menu, Screen, Tool, config};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use std::{cell::RefCell, rc::Rc};
use vexlo::{app::{App, render_frame}, demo::REGULAR, input::UiEvent, overlay::Shared};
use wakebouy_vexlo::{Wakebouy, model as wm};

#[derive(Default)]
struct World {
    missing: Vec<Tool>,
    opened: Vec<(Tool, Option<String>)>,
    reads: usize,
}
type Shared_ = Rc<RefCell<World>>;

struct Vars;
impl cm::Source for Vars {
    fn label(&self) -> String {
        "demo".into()
    }
    fn read(&mut self) -> Result<Vec<cm::RawRow>, cm::SourceError> {
        Ok(vec![cm::RawRow { addr: 0, name: "temperature".into(), ty: 2, value: cm::Raw::Float(23.75) }])
    }
}
struct Traffic(Shared_);
impl wm::Feed for Traffic {
    fn label(&self) -> String {
        "traffic".into()
    }
    fn read(&mut self, _after: u64, _max: usize) -> Result<(Vec<wm::Event>, u64), wm::FeedError> {
        self.0.borrow_mut().reads += 1;
        Ok((vec![], 0))
    }
}
struct Fake(Shared_);
impl Backend for Fake {
    fn library(&mut self, tool: Tool) -> Result<String, String> {
        if self.0.borrow().missing.contains(&tool) { Err("not found (build it, or set THE_LIB)".into()) } else { Ok(format!("/libs/{tool:?}.so")) }
    }
    fn regions(&mut self, tool: Tool) -> Vec<String> {
        match tool {
            Tool::Countant => vec!["sysmon".into()],
            Tool::Wakebouy => vec!["770101".into()],
        }
    }
    fn open(&mut self, tool: Tool, region: Option<&str>) -> Box<dyn Child> {
        self.0.borrow_mut().opened.push((tool, region.map(String::from)));
        match tool {
            Tool::Countant => Box::new(Countant::with_source("demo", Box::new(Vars))),
            Tool::Wakebouy => Box::new(Wakebouy::with_feed(region.unwrap_or("770101"), Box::new(Traffic(self.0.clone())))),
        }
    }
}

fn setup() -> (Menu, Shared_) {
    let w: Shared_ = Rc::default();
    (Menu::new(Box::new(Fake(w.clone()))), w)
}
fn draw(m: &mut Menu, s: &Shared) -> Vec<String> {
    let mut term = Terminal::new(TestBackend::new(120, 34)).unwrap();
    render_frame(m, &mut term, s, config().cell_size(), REGULAR, 0.0).expect("render");
    let buf = term.backend().buffer();
    (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()).collect()
}
fn screen(m: &mut Menu) -> String {
    draw(m, &Shared::new()).join("\n")
}
fn key(m: &mut Menu, c: KeyCode) {
    m.key(KeyEvent::new(c, KeyModifiers::NONE));
}

#[test]
fn both_tools_are_listed_with_their_library_and_regions() {
    let (mut m, _) = setup();
    let s = screen(&mut m);
    for want in ["Countant", "Wakebouy", "/libs/Countant.so", "/libs/Wakebouy.so", "sysmon", "770101"] {
        assert!(s.contains(want), "missing {want:?}\n{s}");
    }
}

#[test]
fn a_tool_opens_in_the_same_window_below_a_bar_and_f1_comes_back_without_reopening() {
    let (mut m, w) = setup();
    key(&mut m, KeyCode::Enter);
    assert_eq!(m.screen, Screen::Tool(Tool::Countant));
    let rows = draw(&mut m, &Shared::new());
    assert!(rows[0].contains("F1 menu"), "{}", rows[0]);
    let s = rows.join("\n");
    assert!(s.contains("temperature") && s.contains("q menu") && !s.contains("q quit"), "{s}");
    key(&mut m, KeyCode::F(1));
    assert_eq!(m.screen, Screen::Menu);
    key(&mut m, KeyCode::Enter);
    assert_eq!(w.borrow().opened.len(), 1);
}

#[test]
fn q_or_esc_in_a_tool_returns_to_the_menu_and_only_q_on_the_menu_exits() {
    let (mut m, _) = setup();
    for leave in [KeyCode::Char('q'), KeyCode::Esc] {
        key(&mut m, KeyCode::Enter);
        key(&mut m, leave);
        assert_eq!(m.screen, Screen::Menu);
        assert!(!m.should_quit());
    }
    key(&mut m, KeyCode::Enter);
    assert_eq!(m.screen, Screen::Tool(Tool::Countant), "a tool that was left can be entered again");
    key(&mut m, KeyCode::F(1));
    key(&mut m, KeyCode::Esc);
    assert!(!m.should_quit());
    key(&mut m, KeyCode::Char('q'));
    assert!(m.should_quit());
}

#[test]
fn f2_and_f3_jump_between_the_tools() {
    let (mut m, _) = setup();
    key(&mut m, KeyCode::F(3));
    assert_eq!(m.screen, Screen::Tool(Tool::Wakebouy));
    key(&mut m, KeyCode::F(2));
    assert_eq!(m.screen, Screen::Tool(Tool::Countant));
}

#[test]
fn a_missing_library_is_explained_and_is_picked_up_once_it_appears() {
    let (mut m, w) = setup();
    w.borrow_mut().missing = vec![Tool::Wakebouy];
    m.refresh();
    key(&mut m, KeyCode::Down);
    key(&mut m, KeyCode::Enter);
    assert_eq!(m.screen, Screen::Menu);
    let s = screen(&mut m);
    assert!(s.contains("set THE_LIB") && s.contains("gcc") && w.borrow().opened.is_empty(), "{s}");
    w.borrow_mut().missing.clear();
    m.tick(2.5);
    key(&mut m, KeyCode::Enter);
    assert_eq!(m.screen, Screen::Tool(Tool::Wakebouy));
}

#[test]
fn a_typed_region_id_opens_wakebouy_on_it_and_a_new_id_reopens() {
    let (mut m, w) = setup();
    for c in "4x21".chars() {
        key(&mut m, KeyCode::Char(c));
    }
    key(&mut m, KeyCode::Backspace);
    let s = screen(&mut m);
    assert!(s.contains("42_") && !s.contains("421"), "{s}");
    key(&mut m, KeyCode::Enter);
    assert_eq!(m.screen, Screen::Tool(Tool::Wakebouy));
    key(&mut m, KeyCode::F(1));
    key(&mut m, KeyCode::Char('7'));
    key(&mut m, KeyCode::Enter);
    assert_eq!(w.borrow().opened, vec![(Tool::Wakebouy, Some("42".into())), (Tool::Wakebouy, Some("7".into()))]);
}

#[test]
fn an_opened_tool_keeps_collecting_while_the_menu_is_shown() {
    let (mut m, w) = setup();
    key(&mut m, KeyCode::F(3));
    key(&mut m, KeyCode::F(1));
    let before = w.borrow().reads;
    for _ in 0..5 {
        m.tick(0.1);
    }
    assert!(w.borrow().reads > before);
}

#[test]
fn clicking_a_tool_opens_it() {
    let (mut m, _) = setup();
    let s = Shared::new();
    draw(&mut m, &s);
    // the second card, found by its hit id
    m.event(UiEvent::Click(menu_vexlo::CARD_BASE + 1));
    assert_eq!(m.screen, Screen::Tool(Tool::Wakebouy));
}

#[test]
fn the_text_report_says_what_was_found_and_how_to_build_what_was_not() {
    let w: Shared_ = Rc::default();
    w.borrow_mut().missing = vec![Tool::Wakebouy];
    let text = menu_vexlo::report(&mut Fake(w));
    for want in ["Countant: /libs/Countant.so", "regions: sysmon", "Wakebouy: not found", "gcc", "regions: 770101"] {
        assert!(text.contains(want), "missing {want:?}\n{text}");
    }
}

#[test]
fn every_symbol_the_tools_can_show_exists_in_the_font() {
    // scans the sources, so states that are hard to reach (paused, lost, dropped) are covered too
    use ab_glyph::{Font, FontRef};
    let font = FontRef::try_from_slice(REGULAR).unwrap();
    let sources = [
        include_str!("../src/lib.rs"),
        include_str!("../../countant/src/lib.rs"),
        include_str!("../../countant/src/model.rs"),
        include_str!("../../wakebouy/src/lib.rs"),
        include_str!("../../wakebouy/src/model.rs"),
    ];
    let mut absent: Vec<char> = sources
        .iter()
        .flat_map(|src| src.lines())
        .map(|line| line.split("//").next().unwrap_or(""))
        .flat_map(str::chars)
        .filter(|&c| !c.is_ascii() && font.glyph_id(c).0 == 0)
        .collect();
    absent.sort_unstable();
    absent.dedup();
    assert!(absent.is_empty(), "these would be drawn as boxes: {absent:?}");
}
