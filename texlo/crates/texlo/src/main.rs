//! texlo            start the host: hub + plugin launcher + the shell
//! texlo instance   open another shell attached to a running host
//!
//! Plugins are found in ./plugins.d (or $TEXLO_PLUGINS); install them with `cargo xtask install-plugins`.
//! What plugins save goes to ./texlo-data (or $TEXLO_DATA): one folder per plugin, plain files.
use anyhow::{anyhow, Result};
use texlo_core::{client::Client, hub::Hub};
use texlo_reg::Store;
use texlo_ui::shell::ShellPanel;
use texlo_x::{discover, Launcher, PluginKind};

const HUB: &str = "texlo";

fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref().unwrap_or("host") {
        "host" => host(),
        "instance" => instance(),
        other => Err(anyhow!("unknown mode '{other}'. usage: texlo [host|instance]")),
    }
}

fn plugins_dir() -> String {
    std::env::var("TEXLO_PLUGINS").unwrap_or_else(|_| "plugins.d".into())
}

fn host() -> Result<()> {
    let data = std::env::var("TEXLO_DATA").unwrap_or_else(|_| "texlo-data".into());
    Hub::new(Store::open(&data)?).start(HUB)?; // bound when this returns: clients can connect at once

    let mut launcher = Launcher::new(HUB, plugins_dir());
    let started = launcher.start_autostart();

    let client = Client::connect(HUB, "shell")?;
    let mut panel = ShellPanel::new().with_hub(HUB).with_screen_plugins(launcher.screen_plugins());
    panel.note(format!("plugin data is saved in {data}/ (one folder per plugin)"));
    for (dir, why) in launcher.errors() {
        panel.error(format!("skipped {}: {why}", dir.display()));
    }
    for (name, r) in started {
        if let Err(e) = r {
            panel.error(format!("could not start {name}: {e}"));
        }
    }
    if launcher.names().is_empty() {
        panel.note("no plugins installed. run `cargo xtask install-plugins`, then restart.");
    }
    // The closure owns the launcher: dropping the panel stops every plugin.
    panel = panel.with_status(move || {
        let s = launcher.status();
        if s.is_empty() {
            "no plugins".into()
        } else {
            s.iter().map(|p| format!("{} {}", p.name, p.state)).collect::<Vec<_>>().join(" · ")
        }
    });
    texlo_ui::run(&mut panel, &client)
}

fn instance() -> Result<()> {
    let client = Client::connect(HUB, "shell")?;
    let screens = discover(std::path::Path::new(&plugins_dir()))
        .plugins
        .into_iter()
        .filter(|p| p.kind == PluginKind::Screen)
        .collect();
    let mut panel = ShellPanel::new().with_hub(HUB).with_screen_plugins(screens);
    texlo_ui::run(&mut panel, &client)
}
