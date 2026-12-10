//! @@NAME@@: a Texlo screen plugin.
//!
//! In Texlo, `@@NAME@@ --use` hands this program the whole terminal until it quits.
//! Texlo passes `TEXLO_HUB`, so every terminal that opens it shares one counter.
//! The UI logic lives here so it can be tested without a real terminal.
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent},
    layout::Alignment,
    widgets::{Block, Borders, Paragraph},
    Frame,
};

pub const NAME: &str = "@@NAME@@";
/// The shared state key. Everything under `x/@@NAME@@/` is yours, and Texlo saves it for you in
/// `<data>/@@NAME@@/` as plain files, so the counter survives a restart. Put state that is only about
/// "right now" under `x/@@NAME@@/live/` instead: that stays in memory and is never saved.
pub const KEY: &str = "x/@@NAME@@/counter";

pub struct App {
    pub counter: i64,
    pub rev: u64,
    /// The hub this app is linked through, if it was opened from Texlo.
    pub linked: Option<String>,
    pub should_quit: bool,
}

impl App {
    pub fn new(linked: Option<String>) -> Self {
        Self { counter: 0, rev: 0, linked, should_quit: false }
    }

    /// Handle a key. Returns `Some(value)` when the counter changed and should be shared.
    pub fn on_key(&mut self, key: KeyEvent) -> Option<i64> {
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.should_quit = true,
            KeyCode::Char('+') | KeyCode::Char('=') => {
                self.counter += 1;
                return Some(self.counter);
            }
            KeyCode::Char('-') => {
                self.counter -= 1;
                return Some(self.counter);
            }
            _ => {}
        }
        None
    }

    /// Another terminal changed the counter.
    pub fn on_remote(&mut self, value: i64, rev: u64) {
        self.counter = value;
        self.rev = rev;
    }

    pub fn draw(&self, f: &mut Frame) {
        let link = match &self.linked {
            Some(hub) => format!("linked to texlo hub '{hub}'"),
            None => "not linked (running on its own)".to_string(),
        };
        let text = format!(
            "{NAME}\n\ncounter: {}\nrevision: {}\n\n{link}\n\n[+] [-] change   [q] quit",
            self.counter, self.rev
        );
        let block = Block::default().borders(Borders::ALL).title(format!(" {NAME} "));
        f.render_widget(Paragraph::new(text).alignment(Alignment::Center).block(block), f.area());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, crossterm::event::KeyModifiers, Terminal};

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    #[test]
    fn keys_change_the_counter_and_ask_to_share_it() {
        let mut app = App::new(None);
        assert_eq!(app.on_key(key(KeyCode::Char('+'))), Some(1));
        assert_eq!(app.on_key(key(KeyCode::Char('-'))), Some(0));
        assert_eq!(app.on_key(key(KeyCode::Char('x'))), None);
        assert!(!app.should_quit);
        app.on_key(key(KeyCode::Char('q')));
        assert!(app.should_quit);
    }

    #[test]
    fn a_remote_change_replaces_the_counter() {
        let mut app = App::new(Some("texlo".into()));
        app.on_remote(41, 5);
        assert_eq!((app.counter, app.rev), (41, 5));
    }

    #[test]
    fn it_draws_its_name_and_link_state() {
        let mut t = Terminal::new(TestBackend::new(60, 14)).unwrap();
        t.draw(|f| App::new(Some("texlo".into())).draw(f)).unwrap();
        let screen: String = t.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("@@NAME@@") && screen.contains("linked to texlo hub"), "{screen}");
    }
}
