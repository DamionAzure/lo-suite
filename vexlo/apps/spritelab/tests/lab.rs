use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use spritelab_vexlo::{MAX_STRESS, MINUS, PLUS, SpriteLab, checker, config, gradient};
use vexlo::{app::{App, render_frame}, demo::REGULAR, input::{Pointer, UiEvent}, overlay::Shared};

fn draw(app: &mut SpriteLab, shared: &std::sync::Arc<Shared>, t: f32) {
    let mut term = Terminal::new(TestBackend::new(100, 34)).unwrap();
    render_frame(app, &mut term, shared, config().cell_size(), REGULAR, t).expect("render");
}
fn key(app: &mut SpriteLab, c: KeyCode) {
    app.key(KeyEvent::new(c, KeyModifiers::NONE));
}

#[test]
fn pictures_load_once_and_a_missing_one_is_asked_for_once_and_draws_nothing() {
    let mut app = SpriteLab::new();
    let shared = Shared::new();
    for f in 0..5 {
        draw(&mut app, &shared, f as f32);
    }
    assert_eq!(app.loads.get(), 2, "checker + gradient, each loaded a single time");
    assert_eq!(app.failed_loads.get(), 1, "a failed load is remembered");
}

#[test]
fn page_keys_work_and_wrap() {
    let mut app = SpriteLab::new();
    key(&mut app, KeyCode::Left);
    assert_eq!(app.page, 3);
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.page, 0);
    key(&mut app, KeyCode::Char('2'));
    assert_eq!(app.page, 1);
}

#[test]
fn shapes_page_draws_in_a_fixed_order() {
    let mut app = SpriteLab::new();
    app.page = 1;
    let shared = Shared::new();
    draw(&mut app, &shared, 0.0);
    let a = shared.sprites().len();
    draw(&mut app, &shared, 9.0);
    assert_eq!(shared.sprites().len(), a, "static page: same sprites every frame");
}

#[test]
fn motion_page_moves_with_the_clock() {
    let mut app = SpriteLab::new();
    app.page = 2;
    let shared = Shared::new();
    draw(&mut app, &shared, 0.0);
    let first: Vec<[f32; 4]> = shared.sprites().iter().map(|s| s.rect).collect();
    draw(&mut app, &shared, 0.7);
    let second: Vec<[f32; 4]> = shared.sprites().iter().map(|s| s.rect).collect();
    assert_eq!(first.len(), second.len());
    assert!(first.iter().zip(&second).filter(|(a, b)| a != b).count() >= 8, "orbiters moved");
}

#[test]
fn stress_count_follows_the_buttons_and_the_hit_regions_work() {
    let mut app = SpriteLab::new();
    app.page = 3;
    let shared = Shared::new();
    draw(&mut app, &shared, 0.0);
    let base = shared.sprites().len();
    assert!(base >= app.stress, "{base} sprites for {}", app.stress);

    let cell = config().cell_size();
    let mut ptr = Pointer::default();
    let plus = (2.0 * cell.0 + 90.0 + 20.0, 2.0 * cell.1 + 10.0);
    for ev in [ptr.down(&shared, plus), ptr.up(&shared, plus)].into_iter().flatten() {
        app.event(ev);
    }
    assert_eq!(app.stress, 400);
    draw(&mut app, &shared, 0.0);
    assert_eq!(shared.sprites().len(), base + 100);

    app.event(UiEvent::Click(MINUS));
    app.event(UiEvent::Click(MINUS));
    assert_eq!(app.stress, 200);
    for _ in 0..100 { app.event(UiEvent::Click(PLUS)); }
    assert_eq!(app.stress, MAX_STRESS, "capped");
    for _ in 0..100 { app.event(UiEvent::Click(MINUS)); }
    assert_eq!(app.stress, 0, "floored, no underflow");
}

#[test]
fn generated_images_have_the_right_size_and_content() {
    let c = checker(8, 8, 2, [255, 0, 0, 255], [0, 0, 255, 255]);
    assert_eq!(c.rgba.len(), 8 * 8 * 4);
    assert_eq!(&c.rgba[0..4], &[255, 0, 0, 255]);
    assert_eq!(&c.rgba[2 * 4..2 * 4 + 4], &[0, 0, 255, 255], "next 2px cell flips color");
    let g = gradient(16, 4);
    assert_eq!(g.rgba[3], 255, "top-left opaque");
    assert!(g.rgba[(3 * 16 * 4) + 3] < g.rgba[3], "alpha fades downward");
}
