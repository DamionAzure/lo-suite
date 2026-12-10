//! Start a program when the user logs in, the way each system does it, with no extra crates:
//!
//! * Linux: a `.desktop` file in `~/.config/autostart` (XDG autostart; GNOME, KDE, XFCE and others read it)
//! * macOS: a launch agent, a `.plist` in `~/Library/LaunchAgents`
//! * Windows: a value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (written with the system's `reg`)
//!
//! The text of each file is built by a pure function (tested), and the file-based systems take the folder as a
//! parameter so tests can use a scratch folder. Nothing here needs administrator rights, and `disable` removes
//! exactly what `enable` wrote.
use std::{
    io,
    path::{Path, PathBuf},
};

/// What to start: a short name (letters, digits, `-`, `_`), the program, and its arguments.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub exe: PathBuf,
    pub args: Vec<String>,
}

impl Entry {
    /// An entry that starts the program that is running now with `args`.
    pub fn current_exe(name: &str, args: &[&str]) -> io::Result<Entry> {
        Ok(Entry { name: name.into(), exe: std::env::current_exe()?, args: args.iter().map(|s| s.to_string()).collect() })
    }

    fn check(&self) -> io::Result<()> {
        let ok = !self.name.is_empty() && self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if ok { Ok(()) } else { Err(io::Error::new(io::ErrorKind::InvalidInput, "the autostart name may only have letters, digits, - and _")) }
    }
}

/// The `Exec=` line of a desktop entry: every word quoted the way the desktop-entry spec asks.
fn exec_line(e: &Entry) -> String {
    let q = |s: &str| {
        if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-=:+,@%".contains(c)) {
            s.to_string()
        } else {
            let mut o = String::from("\"");
            for c in s.chars() {
                if "\"`$\\".contains(c) {
                    o.push('\\');
                }
                o.push(c);
            }
            o.push('"');
            o
        }
    };
    let mut words = vec![q(&e.exe.to_string_lossy())];
    words.extend(e.args.iter().map(|a| q(a)));
    words.join(" ")
}

/// The contents of the XDG autostart file.
pub fn desktop_entry(e: &Entry) -> String {
    format!("[Desktop Entry]\nType=Application\nName={}\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n", e.name, exec_line(e))
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The contents of the macOS launch agent.
pub fn launch_agent(e: &Entry) -> String {
    let mut args = format!("    <string>{}</string>\n", xml(&e.exe.to_string_lossy()));
    for a in &e.args {
        args.push_str(&format!("    <string>{}</string>\n", xml(a)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>com.vexlo.{}</string>\n  <key>ProgramArguments</key>\n  <array>\n{}  </array>\n  <key>RunAtLoad</key>\n  <true/>\n</dict>\n</plist>\n",
        xml(&e.name),
        args
    )
}

/// The command line stored in the Windows registry value.
pub fn run_value(e: &Entry) -> String {
    let q = |s: &str| if s.contains(' ') || s.is_empty() { format!("\"{s}\"") } else { s.to_string() };
    let mut parts = vec![format!("\"{}\"", e.exe.to_string_lossy())];
    parts.extend(e.args.iter().map(|a| q(a)));
    parts.join(" ")
}

/// Where the file lives, under `home`, on the file-based systems.
pub fn desktop_entry_path(home: &Path, name: &str) -> PathBuf {
    home.join(".config").join("autostart").join(format!("{name}.desktop"))
}

pub fn launch_agent_path(home: &Path, name: &str) -> PathBuf {
    home.join("Library").join("LaunchAgents").join(format!("com.vexlo.{name}.plist"))
}

fn write_file(path: &Path, text: &str) -> io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(path, text)
}

fn remove_file(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Turn start-at-login on, in `home` (the folder that holds `.config` or `Library`).
#[cfg(not(windows))]
pub fn enable_in(home: &Path, e: &Entry) -> io::Result<PathBuf> {
    e.check()?;
    let (path, text) = if cfg!(target_os = "macos") { (launch_agent_path(home, &e.name), launch_agent(e)) } else { (desktop_entry_path(home, &e.name), desktop_entry(e)) };
    write_file(&path, &text)?;
    Ok(path)
}

#[cfg(not(windows))]
pub fn disable_in(home: &Path, name: &str) -> io::Result<()> {
    remove_file(&if cfg!(target_os = "macos") { launch_agent_path(home, name) } else { desktop_entry_path(home, name) })
}

#[cfg(not(windows))]
pub fn is_enabled_in(home: &Path, name: &str) -> bool {
    (if cfg!(target_os = "macos") { launch_agent_path(home, name) } else { desktop_entry_path(home, name) }).exists()
}

#[cfg(not(windows))]
fn home() -> io::Result<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))
}

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

/// Start `e` at login. Returns where it was recorded.
pub fn enable(e: &Entry) -> io::Result<String> {
    e.check()?;
    #[cfg(windows)]
    {
        let ok = std::process::Command::new("reg").args(["add", RUN_KEY, "/v", &e.name, "/t", "REG_SZ", "/d", &run_value(e), "/f"]).output()?.status.success();
        if ok { Ok(format!("{RUN_KEY}\\{}", e.name)) } else { Err(io::Error::other("reg add failed")) }
    }
    #[cfg(not(windows))]
    {
        enable_in(&home()?, e).map(|p| p.display().to_string())
    }
}

/// Stop starting `name` at login (does nothing if it was not enabled).
pub fn disable(name: &str) -> io::Result<()> {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("reg").args(["delete", RUN_KEY, "/v", name, "/f"]).output()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        disable_in(&home()?, name)
    }
}

pub fn is_enabled(name: &str) -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("reg").args(["query", RUN_KEY, "/v", name]).output().is_ok_and(|o| o.status.success())
    }
    #[cfg(not(windows))]
    {
        home().is_ok_and(|h| is_enabled_in(&h, name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        Entry { name: "companion".into(), exe: "/opt/my apps/pet".into(), args: vec!["--scale".into(), "1.5".into(), "--name".into(), "Mr \"Bean\"".into()] }
    }

    #[test]
    fn the_desktop_entry_quotes_what_needs_quoting() {
        let t = desktop_entry(&entry());
        assert!(t.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(t.contains("Exec=\"/opt/my apps/pet\" --scale 1.5 --name \"Mr \\\"Bean\\\"\"\n"), "{t}");
        assert!(t.contains("Terminal=false"));
    }

    #[test]
    fn the_launch_agent_is_valid_xml_with_escaped_arguments() {
        let t = launch_agent(&Entry { args: vec!["a&b".into(), "<x>".into()], ..entry() });
        assert!(t.contains("<string>com.vexlo.companion</string>") && t.contains("<key>RunAtLoad</key>\n  <true/>"));
        assert!(t.contains("<string>a&amp;b</string>") && t.contains("<string>&lt;x&gt;</string>"));
        assert!(t.contains("<string>/opt/my apps/pet</string>"));
        assert_eq!(t.matches("<array>").count(), 1);
    }

    #[test]
    fn the_registry_value_quotes_the_program_and_spaced_arguments() {
        let v = run_value(&Entry { args: vec!["--note".into(), "two words".into(), "--scale".into(), "2".into()], ..entry() });
        assert_eq!(v, "\"/opt/my apps/pet\" --note \"two words\" --scale 2");
    }

    #[cfg(not(windows))]
    #[test]
    fn enable_writes_one_file_in_the_right_place_and_disable_removes_it() {
        let home = std::env::temp_dir().join(format!("vexlo-autostart-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        assert!(!is_enabled_in(&home, "companion"));
        let path = enable_in(&home, &entry()).unwrap();
        assert!(path.starts_with(&home) && path.exists());
        assert!(is_enabled_in(&home, "companion"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("companion") && text.contains("/opt/my apps/pet"));
        enable_in(&home, &entry()).unwrap(); // twice is fine
        disable_in(&home, "companion").unwrap();
        assert!(!is_enabled_in(&home, "companion"));
        disable_in(&home, "companion").unwrap(); // and so is removing what is not there
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn names_that_could_escape_the_folder_are_refused() {
        for bad in ["", "../evil", "a/b", "a b", "x.desktop"] {
            let e = Entry { name: bad.into(), ..entry() };
            assert!(e.check().is_err(), "{bad:?}");
        }
    }
}
