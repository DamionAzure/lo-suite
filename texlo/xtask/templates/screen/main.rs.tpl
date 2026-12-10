//! A Texlo screen plugin. In Texlo, type `@@NAME@@ --use`: Texlo steps aside and this
//! program gets the terminal. Quit it (q) to come back. When Texlo launches it, the
//! environment variable TEXLO_HUB names the hub, so it can share state with other terminals.
use anyhow::Result;
use ratatui::crossterm::event::{self, Event, KeyEventKind};
use serde_json::json;
use std::time::Duration;
use texlo_core::{client::Client, protocol::ServerMsg};
use texlo_@@IDENT@@::{App, KEY, NAME};

fn main() -> Result<()> {
    // Opened from Texlo: join its hub. Run on its own: no hub, no sharing.
    let (client, linked) = match std::env::var("TEXLO_HUB") {
        Ok(hub) => match Client::connect(&hub, NAME) {
            Ok(c) => (Some(c), Some(hub)),
            Err(e) => {
                eprintln!("{e}\nrunning unlinked");
                (None, None)
            }
        },
        Err(_) => (None, None),
    };
    let mut app = App::new(linked);
    if let Some(c) = &client {
        let h = c.handle();
        h.subscribe(KEY)?;
        if let Some((v, rev)) = h.get_json(KEY)? {
            app.on_remote(v.as_i64().unwrap_or(0), rev); // pick up what is already running
        }
    }

    let mut terminal = ratatui::init();
    let result = run(&mut terminal, &mut app, client.as_ref());
    ratatui::restore();
    result
}

fn run(terminal: &mut ratatui::DefaultTerminal, app: &mut App, client: Option<&Client>) -> Result<()> {
    while !app.should_quit {
        if let Some(c) = client {
            while let Ok(msg) = c.events.try_recv() {
                if let ServerMsg::Changed { key, value, rev, .. } = msg {
                    if key == KEY {
                        if let Some(n) = value.as_json().and_then(|v| v.as_i64()) {
                            app.on_remote(n, rev);
                        }
                    }
                }
            }
        }
        terminal.draw(|f| app.draw(f))?;
        if event::poll(Duration::from_millis(50))? {
            if let Event::Key(k) = event::read()? {
                if k.kind == KeyEventKind::Press {
                    if let Some(n) = app.on_key(k) {
                        if let Some(c) = client {
                            c.handle().set_json(KEY, &json!(n), None)?; // share it
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
