//! The menu over the real libraries. Set VARLED_LIB and ADS_LIB; without them this says so and does nothing.
use menu_vexlo::{Menu, Screen, Tool, config, real::Real};
use ratatui::{Terminal, backend::TestBackend, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}};
use vexlo::{app::{App, render_frame}, demo::REGULAR, overlay::Shared};
use wakebouy_vexlo::ads::Ads;

fn screen(m: &mut Menu) -> String {
    let mut term = Terminal::new(TestBackend::new(120, 34)).unwrap();
    render_frame(m, &mut term, &Shared::new(), config().cell_size(), REGULAR, 0.0).expect("render");
    let buf = term.backend().buffer();
    (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

#[test]
fn real_libraries_are_found_and_both_tools_open_on_real_data() {
    if std::env::var_os("VARLED_LIB").is_none() || std::env::var_os("ADS_LIB").is_none() {
        eprintln!("skipped: set VARLED_LIB and ADS_LIB");
        return;
    }
    let ads = Ads::load().expect("ADS_LIB");
    let id = 900_000 + i64::from(std::process::id() % 90_000);
    assert_eq!(ads.create(id), 0, "create a region");

    let mut m = Menu::new(Box::new(Real::new(None, 0)));
    let s = screen(&mut m);
    assert_eq!(s.matches('✓').count(), 2, "{s}");

    for c in id.to_string().chars() {
        m.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    m.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(m.screen, Screen::Tool(Tool::Wakebouy));
    assert!(ads.send(id, 2, 1, "SET", "string", "temperature", b"23.75\0") >= 0);
    m.tick(0.2);
    let s = screen(&mut m);
    assert!(s.contains("temperature") && s.contains("SEND"), "{s}");

    m.key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
    assert_eq!(m.screen, Screen::Tool(Tool::Countant));
    assert!(screen(&mut m).contains("Countant"));
    drop(m);
    ads.destroy(id);
}
