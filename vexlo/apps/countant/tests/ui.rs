//! The window, drawn headlessly onto a TestBackend with a scripted source (no VarLed library needed).
use countant_vexlo::{
    Countant, ROW_BASE, config,
    model::{Raw, RawRow, Source, SourceError},
};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use std::{cell::RefCell, rc::Rc};
use vexlo::{app::{App, render_frame}, demo::REGULAR, input::UiEvent, overlay::Shared};

type Script = Rc<RefCell<Result<Vec<RawRow>, SourceError>>>;
struct Scripted(Script);
impl Source for Scripted {
    fn label(&self) -> String {
        "scripted".into()
    }
    fn read(&mut self) -> Result<Vec<RawRow>, SourceError> {
        self.0.borrow().clone()
    }
}
fn row(addr: u16, name: &str, ty: u8, v: Raw) -> RawRow {
    RawRow { addr, name: name.into(), ty, value: v }
}
fn sample() -> Vec<RawRow> {
    vec![
        row(0, "counter", 1, Raw::Int(42)),
        row(1, "temperature", 2, Raw::Float(23.75)),
        row(2, "status", 4, Raw::Text("published by Rust".into())),
        row(3, "evil", 4, Raw::Text("a\u{1b}[31mb".into())),
    ]
}
fn app_with(script: &Script) -> Countant {
    Countant::with_source("demo", Box::new(Scripted(script.clone())))
}
fn script(r: Result<Vec<RawRow>, SourceError>) -> Script {
    Rc::new(RefCell::new(r))
}
fn draw(app: &mut Countant, shared: &Shared) -> String {
    let mut term = Terminal::new(TestBackend::new(110, 30)).unwrap();
    render_frame(app, &mut term, shared, config().cell_size(), REGULAR, 0.0).expect("render");
    let buf = term.backend().buffer();
    (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
}
fn key(app: &mut Countant, c: KeyCode) {
    app.key(KeyEvent::new(c, KeyModifiers::NONE));
}

#[test]
fn every_variable_is_listed_with_type_and_value_and_the_header_says_live() {
    let s = script(Ok(sample()));
    let mut app = app_with(&s);
    let text = draw(&mut app, &Shared::new());
    for want in ["Countant", "demo", "live", "4 variables", "counter", "i64", "42", "temperature", "f64", "23.75", "status", "string", "published by Rust"] {
        assert!(text.contains(want), "missing {want:?} in:\n{text}");
    }
}

#[test]
fn control_characters_in_a_value_are_shown_escaped_never_raw() {
    let s = script(Ok(sample()));
    let mut app = app_with(&s);
    let text = draw(&mut app, &Shared::new());
    assert!(text.contains("a\\x1b[31mb"));
    assert!(!text.contains('\u{1b}'));
}

#[test]
fn a_changed_value_is_marked_with_a_fading_overlay_and_counted() {
    let s = script(Ok(sample()));
    let mut app = app_with(&s);
    let shared = Shared::new();
    draw(&mut app, &shared);
    let amber = |sh: &Shared| sh.sprites().iter().filter(|p| p.tint[0] > 0.9 && p.tint[1] > 0.7 && p.tint[2] < 0.3).count();
    assert_eq!(amber(&shared), 0, "nothing has changed yet");
    s.borrow_mut().as_mut().unwrap()[0].value = Raw::Int(43);
    app.tick(0.2);
    let shared = Shared::new();
    let text = draw(&mut app, &shared);
    assert_eq!(amber(&shared), 1);
    assert!(text.contains("43"));
    app.tick(2.0);
    let shared = Shared::new();
    draw(&mut app, &shared);
    assert_eq!(amber(&shared), 0, "the marker fades out");
}

#[test]
fn arrows_select_and_the_detail_pane_shows_the_selected_variable() {
    let s = script(Ok(sample()));
    let mut app = app_with(&s);
    draw(&mut app, &Shared::new());
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    let text = draw(&mut app, &Shared::new());
    assert_eq!(app.model.selected, Some(2));
    assert!(text.contains("selected") && text.contains("(17 bytes)"), "{text}");
    key(&mut app, KeyCode::Home);
    assert_eq!(app.model.selected, Some(0));
    key(&mut app, KeyCode::End);
    assert_eq!(app.model.selected, Some(3));
}

#[test]
fn clicking_a_row_selects_it_through_its_hit_region() {
    let s = script(Ok(sample()));
    let mut app = app_with(&s);
    let shared = Shared::new();
    draw(&mut app, &shared);
    let (cw, ch) = config().cell_size();
    // table body starts at screen row 3 (header) + 1 (border) + 1 (column header) = 5; click the third row (index 2)
    let pos = (cw * 10.0, ch * (5.0 + 2.0 + 0.5));
    let id = shared.hit_test(pos).expect("a row is under the pointer");
    assert_eq!(id, ROW_BASE + 2);
    app.event(UiEvent::Press { id, pos });
    assert_eq!(app.model.selected, Some(2));
}

#[test]
fn filter_mode_narrows_the_table_and_escape_clears_it() {
    let s = script(Ok(sample()));
    let mut app = app_with(&s);
    key(&mut app, KeyCode::Char('/'));
    for c in "TEMP".chars() {
        key(&mut app, KeyCode::Char(c));
    }
    let text = draw(&mut app, &Shared::new());
    assert!(text.contains("temperature") && !text.contains("counter") && text.contains("1 of 4 shown"), "{text}");
    assert!(app.cursor().is_some(), "typing shows a caret");
    key(&mut app, KeyCode::Esc);
    assert!(app.model.filter.is_empty() && !app.filtering);
    draw(&mut app, &Shared::new());
    assert!(app.cursor().is_none());
    assert!(!app.quit, "Esc inside the filter does not quit");
    key(&mut app, KeyCode::Char('q'));
    assert!(app.should_quit());
}

#[test]
fn paused_stops_polling_and_a_vanished_region_goes_stale_with_the_old_values_kept() {
    let s = script(Ok(sample()));
    let mut app = app_with(&s);
    key(&mut app, KeyCode::Char('p'));
    s.borrow_mut().as_mut().unwrap()[0].value = Raw::Int(99);
    app.tick(1.0);
    assert!(draw(&mut app, &Shared::new()).contains("paused") && app.model.rows[0].text == "42");
    key(&mut app, KeyCode::Char('p'));
    *s.borrow_mut() = Err(SourceError::Gone);
    app.tick(1.0);
    let text = draw(&mut app, &Shared::new());
    assert!(text.contains("stale") && text.contains("not found") && text.contains("counter"), "{text}");
}

#[test]
fn a_wrong_key_says_so_instead_of_showing_an_empty_window() {
    let s = script(Err(SourceError::Denied));
    let mut app = app_with(&s);
    let text = draw(&mut app, &Shared::new());
    assert!(text.contains("waiting") && text.contains("key"), "{text}");
}

#[test]
fn many_variables_scroll_with_the_selection_and_clicks_still_hit_the_right_row() {
    let rows: Vec<RawRow> = (0..80u16).map(|i| row(i, &format!("var{i:02}"), 1, Raw::Int(i as i64))).collect();
    let s = script(Ok(rows));
    let mut app = app_with(&s);
    draw(&mut app, &Shared::new());
    for _ in 0..60 {
        key(&mut app, KeyCode::Down);
    }
    let shared = Shared::new();
    let text = draw(&mut app, &shared);
    assert!(text.contains("var60") && !text.contains("var00"), "{text}");
    let (cw, ch) = config().cell_size();
    let id = shared.hit_test((cw * 10.0, ch * 5.5)).expect("first drawn row");
    assert!(id > ROW_BASE + 30, "ids follow the scrolled index, got {id}");
    app.event(UiEvent::Press { id, pos: (0.0, 0.0) });
    assert_eq!(app.model.selected, Some((id - ROW_BASE) as u16));
}

#[test]
fn a_region_that_appears_after_start_is_picked_up() {
    let names: Rc<RefCell<Vec<String>>> = Rc::default();
    let found = names.clone();
    let data = script(Ok(sample()));
    let mut a = Countant::new(
        None,
        Box::new(move |n| if n == "late" { Box::new(Scripted(data.clone())) } else { Box::new(Scripted(script(Err(SourceError::Gone)))) }),
        Box::new(move || found.borrow().clone()),
    );
    names.borrow_mut().push("late".into());
    a.tick(2.5);
    let shown = draw(&mut a, &Shared::new());
    assert!(shown.contains("temperature") && shown.contains("· late"), "{shown}");
}
