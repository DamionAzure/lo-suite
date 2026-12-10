//! The plugin process. Texlo's launcher starts it; you normally never run it
//! by hand. In Texlo, type `networkspace --use` to open its prompt.
use anyhow::Result;
use texlo_core::{client::Client, plugin};
use texlo_networkspace::run_line;

fn main() -> Result<()> {
    let hub = std::env::var("TEXLO_HUB").unwrap_or_else(|_| "texlo".into());
    let client = Client::connect(&hub, "networkspace")?;
    let h = client.handle();
    h.subscribe(&plugin::cmd_prefix("networkspace"))?;
    plugin::announce(
        &h,
        &plugin::PluginInfo {
            name: "networkspace".into(),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            prompt: "networkspace<".into(),
            banner: "networkspace: ping groups of hosts at once.\n\
                     try:  alias web set youtube, google, mysite --infer .com\n\
                     then: ping web          ('help' for more, 'exit' to leave)"
                .into(),
        },
    )?;
    eprintln!("networkspace: ready on hub '{hub}'");

    for msg in client.events.iter() {
        let Some((session, id, line)) = plugin::parse_command(&msg, "networkspace") else { continue };
        let h = h.clone();
        // One thread per command so a slow ping never blocks other shells.
        std::thread::spawn(move || {
            let text = run_line(&line, &h);
            let _ = plugin::reply(&h, "networkspace", &session, id, &text);
        });
    }
    Ok(())
}
