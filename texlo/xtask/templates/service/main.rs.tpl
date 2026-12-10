//! Texlo's launcher starts this program; you normally never run it by hand.
//! In Texlo, type `@@NAME@@ --use` to open its prompt.
use anyhow::Result;
use texlo_@@IDENT@@::{bump_shared, handle, info, NAME};
use texlo_core::{client::Client, plugin};

fn main() -> Result<()> {
    let hub = std::env::var("TEXLO_HUB").unwrap_or_else(|_| "texlo".into());
    let client = Client::connect(&hub, NAME)?;
    let h = client.handle();
    h.subscribe(&plugin::cmd_prefix(NAME))?; // commands typed in Texlo arrive here
    plugin::announce(&h, &info())?; // tells Texlo this plugin exists, and its prompt
    eprintln!("{NAME}: ready on hub '{hub}'");

    for msg in client.events.iter() {
        let Some((session, id, line)) = plugin::parse_command(&msg, NAME) else { continue };
        let h = h.clone();
        // One thread per command, so a slow command never blocks the others.
        std::thread::spawn(move || {
            let text = handle(&line, &|| bump_shared(&h));
            let _ = plugin::reply(&h, NAME, &session, id, &text);
        });
    }
    Ok(())
}
