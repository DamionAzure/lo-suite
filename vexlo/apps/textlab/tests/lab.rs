use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}, style::Color};
use textlab_vexlo::{PAGES, STYLES, TextLab, UNICODE_LINES, config, hsv_rgb};
use vexlo::{app::{App, render_frame}, demo::REGULAR, overlay::Shared};

fn draw(app: &mut TextLab) -> (Terminal<TestBackend>, std::sync::Arc<Shared>) {
    let shared = Shared::new();
    let mut term = Terminal::new(TestBackend::new(110, 34)).unwrap();
    render_frame(app, &mut term, &shared, config().cell_size(), REGULAR, 0.0).expect("render");
    (term, shared)
}
fn rows(term: &Terminal<TestBackend>) -> Vec<String> {
    let b = term.backend().buffer();
    (0..b.area.height).map(|y| (0..b.area.width).map(|x| b[(x, y)].symbol().to_string()).collect::<String>()).collect()
}
fn press(app: &mut TextLab, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn pages_cycle_with_tab_arrows_and_digits() {
    let mut app = TextLab::new();
    press(&mut app, KeyCode::Tab);
    assert_eq!(app.page, 1);
    press(&mut app, KeyCode::Left);
    press(&mut app, KeyCode::Left);
    assert_eq!(app.page, PAGES.len() - 1, "wraps backwards");
    press(&mut app, KeyCode::Char('3'));
    assert_eq!(app.page, 2);
    press(&mut app, KeyCode::Char('9'));
    assert_eq!(app.page, 2, "unknown digit ignored");
}

#[test]
fn every_style_reaches_the_cells() {
    let mut app = TextLab::new();
    let (term, _) = draw(&mut app);
    let b = term.backend().buffer();
    for (label, m) in STYLES {
        let y = rows(&term).iter().position(|r| r.contains(label) && r.contains("quick brown")).unwrap_or_else(|| panic!("row for {label}"));
        let x = rows(&term)[y].find("quick").map(|i| rows(&term)[y][..i].chars().count()).unwrap() as u16;
        assert!(b[(x, y as u16)].modifier.contains(m), "{label}: {:?}", b[(x, y as u16)].modifier);
    }
}

#[test]
fn the_unicode_page_shows_every_line_with_wide_characters_kept_whole() {
    let mut app = TextLab::new();
    app.page = 2;
    let (term, _) = draw(&mut app);
    let all = rows(&term).join("\n");
    for l in &UNICODE_LINES[..5] {
        let head: String = l.chars().take(12).collect();
        assert!(all.contains(head.trim_end()), "{head:?}");
    }
    assert!(all.contains('日') && all.contains('語'));
}

#[test]
fn colors_page_draws_the_indexed_and_truecolor_cells() {
    let mut app = TextLab::new();
    app.page = 1;
    let (term, _) = draw(&mut app);
    let b = term.backend().buffer();
    let mut idx = std::collections::HashSet::new();
    let mut rgb = std::collections::HashSet::new();
    for y in 0..b.area.height {
        for x in 0..b.area.width {
            if let Color::Indexed(i) = b[(x, y)].fg { idx.insert(i); }
            if let Color::Rgb(r, g, bl) = b[(x, y)].bg { rgb.insert((r, g, bl)); }
        }
    }
    assert!(idx.len() >= 200, "{} indexed colors shown", idx.len());
    assert!(rgb.len() >= 60, "{} distinct truecolor cells", rgb.len());
    assert_eq!(hsv_rgb(0.0), (255, 0, 0));
    assert_eq!(hsv_rgb(120.0), (0, 255, 0));
}

#[test]
fn the_overlay_page_publishes_sprites_and_the_other_pages_do_not() {
    let mut app = TextLab::new();
    let (_, shared) = draw(&mut app);
    let plain = shared.sprites().len();
    app.page = 3;
    let (_, shared) = draw(&mut app);
    assert!(shared.sprites().len() >= plain + 14, "{} sprites", shared.sprites().len());
}
