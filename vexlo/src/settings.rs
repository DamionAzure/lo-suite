//! Small saved settings for desktop apps (std only): a `key=value` text file in the user's config folder.
//!
//! `config_dir()` is `$XDG_CONFIG_HOME/lo-suite` or `~/.config/lo-suite` on Linux, `~/Library/Application
//! Support/lo-suite` on macOS and `%APPDATA%\lo-suite` on Windows. `Settings::open(name)` reads `<name>.cfg` from
//! there (a missing or damaged file is just empty), `set` changes values in memory and `save` writes the file to a
//! temporary name and renames it, so a crash leaves the old file or the new one.
//!
//! Keys are lower-case letters, digits, `.`, `_` and `-`; a value is one line of text (line breaks become spaces).
//! Lines starting with `#` are comments and are dropped when the file is saved again.
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

/// Where this suite keeps its per-user files, or `None` if the system gives no home folder.
pub fn config_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library").join("Application Support")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))?
    };
    Some(base.join("lo-suite"))
}

/// Is this a name that is safe to use as part of a file name (no folders, no dots at the start)?
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 60 && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    path: Option<PathBuf>,
    values: BTreeMap<String, String>,
}

impl Settings {
    /// Settings that are never written to disk (for tests, or when there is no config folder).
    pub fn in_memory() -> Settings {
        Settings::default()
    }

    /// `<config_dir>/<name>.cfg`, read if it exists. A bad `name` or a system without a config folder gives
    /// in-memory settings (so a program still runs).
    pub fn open(name: &str) -> Settings {
        match config_dir() {
            Some(dir) if valid_name(name) => Settings::open_in(&dir, name),
            _ => Settings::in_memory(),
        }
    }

    pub fn open_in(dir: &Path, name: &str) -> Settings {
        if !valid_name(name) {
            return Settings::in_memory();
        }
        let path = dir.join(format!("{name}.cfg"));
        let values = fs::read_to_string(&path).map(|t| parse(&t)).unwrap_or_default();
        Settings { path: Some(path), values }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn get_f32(&self, key: &str) -> Option<f32> {
        self.get(key)?.parse().ok().filter(|v: &f32| v.is_finite())
    }

    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key)?.parse().ok()
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            "true" | "on" | "yes" | "1" => Some(true),
            "false" | "off" | "no" | "0" => Some(false),
            _ => None,
        }
    }

    /// Set a value. A key with characters outside the allowed set is ignored (returns `false`).
    pub fn set(&mut self, key: &str, value: impl ToString) -> bool {
        if !valid_key(key) {
            return false;
        }
        let v = value.to_string().replace(['\n', '\r'], " ");
        self.values.insert(key.to_string(), v.trim().to_string());
        true
    }

    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Write the file (making the folder if needed). Does nothing for in-memory settings.
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("cfg.tmp");
        fs::write(&tmp, render(&self.values))?;
        fs::rename(&tmp, path)
    }
}

fn parse(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            if valid_key(k) {
                out.insert(k.to_string(), v.trim().to_string());
            }
        }
    }
    out
}

fn render(values: &BTreeMap<String, String>) -> String {
    let mut s = String::from("# saved by a lo-suite program; safe to edit by hand\n");
    for (k, v) in values {
        s.push_str(k);
        s.push('=');
        s.push_str(v);
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vexlo-settings-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn values_survive_a_save_and_reopen_and_odd_input_is_tamed() {
        let dir = temp("roundtrip");
        let mut s = Settings::open_in(&dir, "pet-mochi");
        assert!(s.is_empty());
        assert!(s.set("look.species", "cat"));
        assert!(s.set("x", 120.5));
        assert!(s.set("on", true));
        assert!(s.set("note", "two\nlines  "));
        assert!(!s.set("Bad Key", "x"), "keys are lower-case words");
        s.save().unwrap();
        let t = Settings::open_in(&dir, "pet-mochi");
        assert_eq!(t.get("look.species"), Some("cat"));
        assert_eq!(t.get_f32("x"), Some(120.5));
        assert_eq!(t.get_bool("on"), Some(true));
        assert_eq!(t.get("note"), Some("two lines"));
        assert_eq!(t.get("Bad Key"), None);
        assert!(!dir.join("pet-mochi.cfg.tmp").exists(), "the temporary file is gone after the rename");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_or_hand_edited_file_is_read_leniently() {
        let dir = temp("lenient");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("w.cfg"), "# comment\n\nnonsense line\nA=1\nok = 2 \nn=notanumber\ninf=inf\n\u{0}\u{1}=x\n").unwrap();
        let s = Settings::open_in(&dir, "w");
        assert_eq!(s.get("ok"), Some("2"));
        assert_eq!(s.get("A"), None, "upper case keys are not allowed");
        assert_eq!(s.get_f32("n"), None);
        assert_eq!(s.get_f32("inf"), None, "not a finite number");
        assert_eq!(s.get_i64("ok"), Some(2));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_that_could_leave_the_folder_give_settings_that_are_not_saved() {
        let dir = temp("names");
        for bad in ["../x", "a/b", "", ".hidden", "a b"] {
            assert!(!valid_name(bad), "{bad}");
            let mut s = Settings::open_in(&dir, bad);
            s.set("k", 1);
            s.save().unwrap();
        }
        assert!(!dir.exists(), "nothing was written anywhere");
    }

    #[test]
    fn the_config_folder_follows_the_platform_rules() {
        if cfg!(target_os = "linux") {
            if let Some(d) = config_dir() {
                assert!(d.ends_with("lo-suite"));
            }
        }
        assert!(valid_name("pet-1_a") && !valid_name(&"x".repeat(41)));
    }
}
