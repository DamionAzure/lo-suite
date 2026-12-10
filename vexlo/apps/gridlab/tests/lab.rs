use gridlab_vexlo::{GridLab, config};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use vexlo::{app::{App, fit_cell, render_frame}, demo::REGULAR, input::UiEvent, overlay::Shared};

fn draw(app: &mut GridLab, cols: u16, rows: u16, cell: (f32, f32)) -> Terminal<TestBackend> {
    let shared = Shared::new();
    let mut term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    render_frame(app, &mut term, &shared, cell, REGULAR, 0.0).expect("render");
    term
}
fn key(app: &mut GridLab, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn the_marker_cell_is_drawn_highlighted_where_the_marker_is() {
    let mut app = GridLab::new();
    let term = draw(&mut app, 60, 20, config().cell_size());
    let buf = term.backend().buffer();
    let (c, r) = app.marker;
    assert_eq!(buf[(c, r)].bg, ratatui::style::Color::Rgb(0xFF, 0xD0, 0x4A));
    assert_ne!(buf[(c + 1, r)].bg, buf[(c, r)].bg);
}

#[test]
fn keys_move_the_marker_and_clamp_at_the_edges() {
    let mut app = GridLab::new();
    draw(&mut app, 30, 12, config().cell_size());
    key(&mut app, KeyCode::Home);
    key(&mut app, KeyCode::Left);
    assert_eq!(app.marker.0, 0);
    key(&mut app, KeyCode::End);
    assert_eq!(app.marker.0, 29);
    key(&mut app, KeyCode::PageDown);
    key(&mut app, KeyCode::PageDown);
    assert_eq!(app.marker.1, 11);
    key(&mut app, KeyCode::PageUp);
    assert_eq!(app.marker.1, 1);
}

#[test]
fn the_caret_follows_the_marker_and_a_click_moves_it() {
    let mut app = GridLab::new();
    let cell = config().cell_size();
    draw(&mut app, 80, 24, cell);
    assert_eq!(app.cursor().unwrap().cell, app.marker);
    app.event(UiEvent::Press { id: 1, pos: (cell.0 * 20.5, cell.1 * 7.5) });
    assert_eq!(app.marker, (20, 7));
    assert_eq!(app.cursor().unwrap().cell, (20, 7));
}

/// A regression test for a caret bug: with a window that is not a multiple of the cell
/// size the grid is stretched, and a click on a cell's centre must still map to that cell when the
/// shell passes the stretched cell size.
#[test]
fn clicks_map_to_the_right_cell_in_a_stretched_grid() {
    let mut app = GridLab::new();
    let cell = fit_cell(config().cell_size(), (1920, 1050));
    assert!(cell.1 > 17.0);
    let (cols, rows) = (213, 61);
    draw(&mut app, cols, rows, cell);
    for (c, r) in [(0u16, 0u16), (100, 30), (212, 60)] {
        app.event(UiEvent::Press { id: 1, pos: ((c as f32 + 0.5) * cell.0, (r as f32 + 0.5) * cell.1) });
        assert_eq!(app.marker, (c, r));
    }
}

#[test]
fn toggles_and_quit() {
    let mut app = GridLab::new();
    key(&mut app, KeyCode::Char('g'));
    assert!(app.grid_lines);
    key(&mut app, KeyCode::Char('b'));
    assert!(!app.cursor().unwrap().blink);
    assert!(!app.should_quit());
    key(&mut app, KeyCode::Char('q'));
    assert!(app.should_quit());
}
