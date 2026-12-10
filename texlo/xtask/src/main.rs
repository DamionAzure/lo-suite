//! cargo xtask install-plugins [--release] [--dest plugins.d]
//!     Builds every native plugin under ./plugins (folders with a plugin.toml) and installs
//!     it as <dest>/<name>/{plugin.toml,<binary>}.
//! cargo xtask new-plugin <name> [--kind service|screen]
//!     Generates plugins/<name>/ from a template that builds, tests and installs as it is.
//! cargo xtask check-templates
//!     Generates one plugin of each kind, runs its tests, deletes it. Run it after editing a template.
mod scaffold;

use anyhow::{anyhow, bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("install-plugins") => {}
        Some("new-plugin") => return new_plugin(args),
        Some("check-templates") => return check_templates(),
        _ => bail!(
            "usage:\n  cargo xtask install-plugins [--release] [--dest <dir>]\n  cargo xtask new-plugin <name> [--kind service|screen]\n  cargo xtask check-templates"
        ),
    }
    let (mut release, mut dest) = (false, PathBuf::from("plugins.d"));
    while let Some(a) = args.next() {
        match a.as_str() {
            "--release" => release = true,
            "--dest" => dest = args.next().ok_or_else(|| anyhow!("--dest needs a folder"))?.into(),
            other => bail!("unknown option {other}"),
        }
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| root.join("target"));
    let profile = if release { "release" } else { "debug" };
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let dest = if dest.is_absolute() { dest } else { std::env::current_dir()?.join(dest) };

    let mut installed = 0;
    let mut dirs: Vec<_> = std::fs::read_dir(root.join("plugins"))?.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let manifest = dir.join("plugin.toml");
        if !manifest.exists() {
            continue; // not a plugin folder
        }
        let text = std::fs::read_to_string(&manifest)?;
        let m = texlo_x::Manifest::parse(&text).map_err(|e| anyhow!("{}: {e}", manifest.display()))?;
        let (name, exec) = (m.name.as_str(), m.exec.as_str());
        // `package = "..."` in plugin.toml, else the Cargo.toml next to it.
        let package: String = match m.package {
            Some(p) => p,
            None => {
                let text = std::fs::read_to_string(dir.join("Cargo.toml"))
                    .with_context(|| format!("{name}: set `package` in plugin.toml or add a Cargo.toml"))?;
                cargo_package_name(&text).ok_or_else(|| anyhow!("{name}: no [package] name in Cargo.toml; set `package` in plugin.toml"))?
            }
        };
        let package = package.as_str();

        println!("building {name} ({package})...");
        let mut cmd = Command::new(&cargo);
        cmd.current_dir(&root).args(["build", "-p", package, "--bin", exec]);
        if release {
            cmd.arg("--release");
        }
        if !cmd.status()?.success() {
            bail!("build of {package} failed");
        }

        let bin = format!("{exec}{}", std::env::consts::EXE_SUFFIX);
        let out = dest.join(name);
        std::fs::create_dir_all(&out)?;
        std::fs::copy(&manifest, out.join("plugin.toml"))?;
        std::fs::copy(target.join(profile).join(&bin), out.join(&bin))
            .with_context(|| format!("copying built binary {bin}"))?;
        println!("  installed -> {}", out.display());
        installed += 1;
    }
    println!("{installed} plugin(s) installed in {}", dest.display());
    Ok(())
}

fn new_plugin(mut args: impl Iterator<Item = String>) -> Result<()> {
    let name = args.next().ok_or_else(|| anyhow!("usage: cargo xtask new-plugin <name> [--kind service|screen]"))?;
    let mut kind = scaffold::Kind::Service;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--kind" => kind = scaffold::Kind::parse(&args.next().ok_or_else(|| anyhow!("--kind needs service or screen"))?)?,
            other => bail!("unknown option {other}"),
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let dir = scaffold::create(&root.join("plugins"), &name, kind, texlo_core::wire::VERSION)?;
    println!("created {}", dir.display());
    println!("\nnext:");
    println!("  cargo test -p texlo-{name}          # its own tests already pass");
    println!("  cargo xtask install-plugins          # build it into ./plugins.d");
    println!("  cargo run --bin texlo                # then type:  {name} --use");
    match kind {
        scaffold::Kind::Service => println!("\nedit plugins/{name}/src/lib.rs: `handle` is where your commands go."),
        scaffold::Kind::Screen => println!("\nedit plugins/{name}/src/lib.rs: `App` is your screen. Opened from Texlo it shares state with other terminals."),
    }
    Ok(())
}

/// Removes the generated folder even if a test fails or we are interrupted by `?`.
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn check_templates() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    for (kind, name) in [(scaffold::Kind::Service, "tpl-check-service"), (scaffold::Kind::Screen, "tpl-check-screen")] {
        let dir = scaffold::create(&root.join("plugins"), name, kind, texlo_core::wire::VERSION)?;
        let _cleanup = Cleanup(dir);
        println!("testing a generated {kind:?} plugin...");
        let ok = Command::new(&cargo).current_dir(root).args(["test", "-p", &format!("texlo-{name}")]).status()?.success();
        if !ok {
            bail!("the {kind:?} template no longer builds or passes its own tests");
        }
    }
    println!("both templates build and pass their own tests");
    Ok(())
}

/// The `name = "..."` of the `[package]` section, without a TOML library (Cargo.toml has far more syntax than we need).
fn cargo_package_name(cargo_toml: &str) -> Option<String> {
    let mut in_package = false;
    for line in cargo_toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package {
            if let Some(rest) = line.strip_prefix("name") {
                let value = rest.trim_start().strip_prefix('=')?.trim();
                let value = value.split('#').next()?.trim();
                return value.strip_prefix('"')?.strip_suffix('"').map(str::to_string);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::cargo_package_name;

    #[test]
    fn finds_the_package_name() {
        let t = "[package]\nname = \"texlo-x\"  # the crate\nversion = \"1\"\n\n[dependencies]\nname = \"not this\"\n";
        assert_eq!(cargo_package_name(t).as_deref(), Some("texlo-x"));
        assert_eq!(cargo_package_name("[dependencies]\nname = \"x\"\n"), None);
        assert_eq!(cargo_package_name("[package]\nname.workspace = true\n"), None);
    }
}
