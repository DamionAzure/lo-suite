use inputlab_vexlo::{InputLab, LOG_LEN, PAD, SLIDER, config};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use vexlo::{app::{App, render_frame}, demo::REGULAR, input::{Button, Input, Mods, Mouse, Pointer, TouchKind, UiEvent}, overlay::Shared};

fn frame(app: &mut InputLab, shared: &std::sync::Arc<Shared>) -> Terminal<TestBackend> {
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    render_frame(app, &mut term, shared, config().cell_size(), REGULAR, 0.0).expect("render");
    term
}

fn text(term: &Terminal<TestBackend>) -> String {
    let b = term.backend().buffer();
    (0..b.area.height).map(|y| (0..b.area.width).map(|x| b[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

#[test]
fn keys_are_logged_with_their_modifiers() {
    let mut app = InputLab::new();
    app.key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    app.key(KeyEvent::new(KeyCode::F(5), KeyModifiers::CONTROL | KeyModifiers::SHIFT));
    app.key(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    let log: Vec<_> = app.log.iter().cloned().collect();
    assert_eq!(log, ["Key a", "Key Ctrl+Shift+F5", "Key Space"]);
    let shared = Shared::new();
    assert!(text(&frame(&mut app, &shared)).contains("Key Ctrl+Shift+F5"));
}

#[test]
fn esc_clears_the_log_and_ctrl_c_quits() {
    let mut app = InputLab::new();
    app.key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
    app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.log.is_empty());
    assert!(!app.should_quit());
    app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(app.should_quit());
}

#[test]
fn the_log_is_bounded() {
    let mut app = InputLab::new();
    for _ in 0..LOG_LEN + 50 {
        app.paste("hi");
    }
    assert_eq!(app.log.len(), LOG_LEN);
}

#[test]
fn paste_shows_length_and_a_preview_with_line_breaks_marked() {
    let mut app = InputLab::new();
    app.paste("one\ntwo");
    assert_eq!(app.log[0], "Paste 7 chars: one␤two");
}

/// Drive the real pointer logic against the regions the app registered, like a shell does.
#[test]
fn clicking_a_pad_button_counts_and_hover_is_reported() {
    let mut app = InputLab::new();
    let shared = Shared::new();
    frame(&mut app, &shared);
    let mut ptr = Pointer::default();
    let cell = config().cell_size();
    // the first pad button: x = cell.0.., y = 3 rows down
    let p = (cell.0 * 3.0, cell.1 * 3.0 + 10.0);
    if let Some(ev) = ptr.moved(&shared, p) { app.event(ev); }
    assert_eq!(app.hover, Some(PAD));
    if let Some(ev) = ptr.down(&shared, p) { app.event(ev); }
    assert_eq!(app.held, Some(PAD));
    if let Some(ev) = ptr.up(&shared, p) { app.event(ev); }
    assert_eq!(app.pad[0], 1);
    assert_eq!(app.held, None);
    assert!(app.log.iter().any(|l| l == "Click 100"));
}

#[test]
fn the_slider_follows_a_drag_even_outside_its_track() {
    let mut app = InputLab::new();
    let shared = Shared::new();
    frame(&mut app, &shared);
    app.event(UiEvent::Press { id: SLIDER, pos: (0.0, 0.0) });
    assert_eq!(app.slider, 0.0);
    app.event(UiEvent::Drag { id: SLIDER, pos: (10_000.0, 500.0) });
    assert_eq!(app.slider, 1.0, "clamped, not lost");
    app.event(UiEvent::Release);
    assert_eq!(app.held, None);
}

#[test]
fn tick_accumulates_time() {
    let mut app = InputLab::new();
    app.tick(0.25);
    app.tick(0.25);
    assert_eq!((app.ticks, app.seconds), (2, 0.5));
}

#[test]
fn the_full_input_stream_is_logged_in_plain_words() {
    let mut app = InputLab::new();
    let mods = Mods { ctrl: true, ..Mods::default() };
    let m = Mouse { button: Button::Right, pos: (10.0, 20.0), region: Some(100), mods, clicks: 2 };
    app.input(&Input::ButtonClick(m));
    app.input(&Input::Scroll { dx: -51.0, dy: 0.0, pos: (0.0, 0.0), region: None, mods: Mods::default() });
    app.input(&Input::Modifiers(Mods::default()));
    app.input(&Input::FileDrop("/home/me/Music/song.flac".into()));
    app.input(&Input::Touch { finger: 1, phase: TouchKind::Moved, pos: (1.0, 1.0), force: None });
    let log: Vec<_> = app.log.iter().cloned().collect();
    assert_eq!(log, ["Clicked Ctrl+Right (double) at (10,20) on 100", "Scroll x -51 y 0", "Modifiers none", "Dropped song.flac"]);
}
