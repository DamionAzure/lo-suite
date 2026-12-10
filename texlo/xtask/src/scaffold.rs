//! `cargo xtask new-plugin <name> [--kind service|screen]`: generate a plugin that already
//! builds, passes its own tests and installs.
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Service,
    Screen,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "service" => Ok(Kind::Service),
            "screen" => Ok(Kind::Screen),
            other => bail!("unknown kind '{other}' (use service or screen)"),
        }
    }
}

/// Typed at the Texlo prompt, so a plugin may not shadow them.
const RESERVED: &[&str] = &["help", "plugins", "data", "export", "import", "clear", "exit", "quit", "texlo"];

pub fn validate_name(name: &str) -> Result<()> {
    let ok = name.len() <= 32
        && name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if !ok {
        bail!("plugin names start with a lowercase letter and use only a-z, 0-9, - and _ (got {name:?})");
    }
    if RESERVED.contains(&name) {
        bail!("'{name}' is a built-in texlo command; pick another name");
    }
    Ok(())
}

pub fn render(template: &str, name: &str, protocol: u8) -> String {
    template
        .replace("@@NAME@@", name)
        .replace("@@IDENT@@", &name.replace('-', "_"))
        .replace("@@PROTOCOL@@", &protocol.to_string())
}

fn templates(kind: Kind) -> [(&'static str, &'static str); 4] {
    match kind {
        Kind::Service => [
            ("Cargo.toml", include_str!("../templates/service/Cargo.toml.tpl")),
            ("plugin.toml", include_str!("../templates/service/plugin.toml.tpl")),
            ("src/lib.rs", include_str!("../templates/service/lib.rs.tpl")),
            ("src/main.rs", include_str!("../templates/service/main.rs.tpl")),
        ],
        Kind::Screen => [
            ("Cargo.toml", include_str!("../templates/screen/Cargo.toml.tpl")),
            ("plugin.toml", include_str!("../templates/screen/plugin.toml.tpl")),
            ("src/lib.rs", include_str!("../templates/screen/lib.rs.tpl")),
            ("src/main.rs", include_str!("../templates/screen/main.rs.tpl")),
        ],
    }
}

/// Create `<plugins_dir>/<name>/` from the template. Never overwrites anything.
pub fn create(plugins_dir: &Path, name: &str, kind: Kind, protocol: u8) -> Result<PathBuf> {
    validate_name(name)?;
    let dir = plugins_dir.join(name);
    if dir.exists() {
        bail!("{} already exists", dir.display());
    }
    for (rel, tpl) in templates(kind) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, render(tpl, name, protocol)).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("xtask-scaffold-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn names_are_validated() {
        for ok in ["hello", "my-plugin", "ping_all", "a1"] {
            assert!(validate_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "Hello", "1abc", "has space", "../evil", "a/b", "x".repeat(33).as_str()] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        for reserved in ["help", "plugins", "data", "export", "import", "exit", "clear", "quit", "texlo"] {
            let e = validate_name(reserved).unwrap_err().to_string();
            assert!(e.contains("built-in"), "{e}");
        }
    }

    #[test]
    fn every_placeholder_is_filled_for_both_kinds() {
        for kind in [Kind::Service, Kind::Screen] {
            let root = tmp(&format!("{kind:?}"));
            let dir = create(&root, "my-plug", kind, 7).unwrap();
            for rel in ["Cargo.toml", "plugin.toml", "src/lib.rs", "src/main.rs"] {
                let text = std::fs::read_to_string(dir.join(rel)).unwrap();
                assert!(!text.contains("@@"), "{kind:?} {rel} still has a placeholder");
            }
            let manifest = std::fs::read_to_string(dir.join("plugin.toml")).unwrap();
            assert!(manifest.contains("protocol") && manifest.contains("= 7"), "{manifest}");
            assert!(manifest.contains(match kind { Kind::Service => "\"service\"", Kind::Screen => "\"screen\"" }));
            // the crate name has a dash, the Rust path must have an underscore
            assert!(std::fs::read_to_string(dir.join("src/main.rs")).unwrap().contains("texlo_my_plug::"));
            let _ = std::fs::remove_dir_all(&root);
        }
    }

    #[test]
    fn it_never_overwrites_an_existing_plugin() {
        let root = tmp("exists");
        create(&root, "keep", Kind::Service, 1).unwrap();
        std::fs::write(root.join("keep/src/lib.rs"), "MY WORK").unwrap();
        assert!(create(&root, "keep", Kind::Service, 1).is_err());
        assert_eq!(std::fs::read_to_string(root.join("keep/src/lib.rs")).unwrap(), "MY WORK");
        let _ = std::fs::remove_dir_all(&root);
    }
}
