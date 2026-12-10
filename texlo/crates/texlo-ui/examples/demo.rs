//! Demo parent program.
//!   cargo run -p texlo-ui --example demo -- host       (hub + first instance)
//!   cargo run -p texlo-ui --example demo -- instance   (more terminals)
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    layout::Alignment,
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use texlo_core::{client::Client, hub::Hub, protocol::*};
use texlo_reg::Store;
use texlo_ui::Panel;
use texlo_x::Launcher;

const KEY: &str = "demo/counter";

#[derive(Default)]
struct Counter {
    id: u64,
    value: i64,
    rev: u64,
    /// Only the host owns a launcher. Dropping it (on quit) stops every plugin.
    launcher: Option<Launcher>,
}

impl Panel for Counter {
    fn on_message(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Welcome { instance_id } => self.id = instance_id,
            ServerMsg::Value { key, value, rev, .. } if key == KEY => {
                if let Some(v) = value.and_then(|p| p.as_json()).and_then(|v| v.as_i64()) {
                    self.value = v;
                }
                self.rev = rev;
            }
            ServerMsg::Changed { key, value, rev, .. } if key == KEY => {
                self.value = value.as_json().and_then(|v| v.as_i64()).unwrap_or(self.value);
                self.rev = rev;
            }
            _ => {}
        }
    }

    fn on_key(&mut self, key: KeyEvent, client: &Client) -> bool {
        let delta = match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return false,
            KeyCode::Char('+') | KeyCode::Char('=') => 1,
            KeyCode::Char('-') => -1,
            _ => return true,
        };
        self.value += delta; // optimistic; the hub fans out to the others
        let _ = client.send(ClientMsg::Set {
            key: KEY.into(),
            value: Payload::json(&serde_json::json!(self.value)),
            expected_rev: None,
            req: 0,
        });
        true
    }

    fn needs_redraw(&mut self) -> bool {
        self.launcher.is_some() // the plugin status below changes on its own
    }

    fn draw(&self, f: &mut Frame) {
        let mut text = format!(
            "shared counter: {}\nrevision: {}\n\n[+] [-] change   [q] quit",
            self.value, self.rev
        );
        if let Some(l) = &self.launcher {
            text += "\n\nplugins:";
            let status = l.status();
            if status.is_empty() {
                text += "\n  (none found in the plugins folder)";
            }
            for s in status {
                let pid = s.pid.map(|p| format!(" pid {p}")).unwrap_or_default();
                text += &format!("\n  {} {}{} restarts {}", s.name, s.state, pid, s.restarts);
            }
            for (dir, why) in l.errors() {
                text += &format!("\n  ! {}: {why}", dir.display());
            }
        }
        let block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" texlo · instance #{} ", self.id));
        f.render_widget(Paragraph::new(text).alignment(Alignment::Center).block(block), f.area());
    }
}

fn main() -> Result<()> {
    let role = std::env::args().nth(1).unwrap_or_else(|| "host".into());
    let sock = "texlo-demo".to_string();

    let mut launcher = None;
    if role == "host" {
        Hub::new(Store::in_memory()?).start(&sock)?; // bound when this returns

        // Start every plugin found in ./plugins.d (or $TEXLO_PLUGINS).
        let dir = std::env::var("TEXLO_PLUGINS").unwrap_or_else(|_| "plugins.d".into());
        let mut l = Launcher::new(&sock, dir);
        l.start_autostart();
        launcher = Some(l);
    }

    let client = Client::connect(&sock, &role)?;
    client.send(ClientMsg::Subscribe { prefix: "demo/".into() })?;
    client.send(ClientMsg::Get { key: KEY.into(), req: 0 })?;
    let mut panel = Counter { launcher, ..Default::default() };
    texlo_ui::run(&mut panel, &client)
}
