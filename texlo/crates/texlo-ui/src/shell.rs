//! The Texlo shell: a command line with a scrollback. Type `<plugin> --use` to
//! hand the prompt to a plugin, `<plugin> <command>` to run one command, `exit`
//! (or Esc) to come back. Plugin commands never block the UI: they are sent
//! to the plugin process and the answer arrives later as a hub message.
use crate::{Foreground, Panel};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::time::{Duration, Instant};
use texlo_core::{
    bundle::{self, Bundle},
    client::{Client, ClientHandle},
    plugin::{self, PluginInfo},
    protocol::{Payload, ServerMsg},
    reg::{Codec, FILE_HEADER},
};
use texlo_x::PluginSpec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Input,
    Output,
    System,
    Error,
}

struct Entry {
    kind: Kind,
    text: String,
}

enum Mode {
    Texlo,
    Plugin(PluginInfo),
}

struct Pending {
    plugin: String,
    since: Instant,
}

pub struct ShellPanel {
    instance_id: u64,
    session: String,
    mode: Mode,
    log: Vec<Entry>,
    buf: Vec<char>,
    cur: usize,
    history: Vec<String>,
    hist: Option<usize>,
    pending: HashMap<u64, Pending>,
    next_id: u64,
    subscribed: HashSet<String>,
    scroll: usize,
    max_scroll: Cell<usize>,
    timeout: Duration,
    status: Option<Box<dyn Fn() -> String>>,
    /// Screen plugins (full-screen programs) this machine has installed.
    screens: Vec<PluginSpec>,
    hub: Option<String>,
    job: Option<Foreground>,
    running_screen: Option<String>,
    /// Something visible changed since the loop last asked (see `Panel::needs_redraw`).
    changed: bool,
    last_status: String,
}

impl Default for ShellPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellPanel {
    pub fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let mut p = Self {
            instance_id: 0,
            session: format!("{}-{nanos}", std::process::id()),
            mode: Mode::Texlo,
            log: vec![],
            buf: vec![],
            cur: 0,
            history: vec![],
            hist: None,
            pending: HashMap::new(),
            next_id: 0,
            subscribed: HashSet::new(),
            scroll: 0,
            max_scroll: Cell::new(0),
            timeout: Duration::from_secs(30),
            status: None,
            screens: vec![],
            hub: None,
            job: None,
            running_screen: None,
            changed: true,
            last_status: String::new(),
        };
        p.note("texlo shell. type 'help' for commands, 'plugins' to see what is installed.");
        p
    }

    /// How long to wait for a plugin before telling the user it is not answering.
    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    /// Full-screen plugins that can be opened with `<name> --use`.
    pub fn with_screen_plugins(mut self, screens: Vec<PluginSpec>) -> Self {
        self.screens = screens;
        self
    }

    /// The hub endpoint name handed to screen plugins as `TEXLO_HUB`.
    pub fn with_hub(mut self, name: &str) -> Self {
        self.hub = Some(name.to_string());
        self
    }

    /// A one-line status shown in the title bar (e.g. plugin health).
    pub fn with_status(mut self, f: impl Fn() -> String + 'static) -> Self {
        self.status = Some(Box::new(f));
        self
    }

    pub fn note(&mut self, text: impl Into<String>) {
        self.push(Kind::System, text.into());
    }
    pub fn error(&mut self, text: impl Into<String>) {
        self.push(Kind::Error, text.into());
    }

    // ---- inspection (used by tests and embedders) ----
    pub fn log_text(&self) -> String {
        self.log.iter().map(|e| e.text.as_str()).collect::<Vec<_>>().join("\n")
    }
    pub fn active_plugin(&self) -> Option<&str> {
        match &self.mode {
            Mode::Plugin(i) => Some(&i.name),
            Mode::Texlo => None,
        }
    }
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }
    pub fn input_text(&self) -> String {
        self.buf.iter().collect()
    }

    fn push(&mut self, kind: Kind, text: String) {
        self.log.push(Entry { kind, text });
        self.scroll = 0;
        self.changed = true;
    }

    fn prompt(&self) -> String {
        match &self.mode {
            Mode::Texlo => "texlo>".into(),
            Mode::Plugin(i) => i.prompt.clone(),
        }
    }

    fn submit(&mut self, client: &Client) -> bool {
        let line: String = self.buf.iter().collect();
        self.buf.clear();
        self.cur = 0;
        self.hist = None;
        let line = line.trim().to_string();
        if line.is_empty() {
            return true;
        }
        if self.history.last() != Some(&line) {
            self.history.push(line.clone());
        }
        let prompt = self.prompt();
        self.push(Kind::Input, format!("{prompt} {line}"));

        if let Mode::Plugin(info) = &self.mode {
            let name = info.name.clone();
            if matches!(line.as_str(), "exit" | "quit") {
                self.leave_plugin();
            } else {
                self.dispatch(client, &name, &line);
            }
            return true;
        }
        self.texlo_command(client, &line)
    }

    fn leave_plugin(&mut self) {
        if let Mode::Plugin(i) = &self.mode {
            let n = i.name.clone();
            self.note(format!("left {n}. back in texlo."));
        }
        self.mode = Mode::Texlo;
    }

    /// Returns false when the app should quit.
    fn texlo_command(&mut self, client: &Client, line: &str) -> bool {
        let mut parts = line.split_whitespace();
        let first = parts.next().unwrap_or("");
        let rest: Vec<&str> = parts.collect();
        match first {
            "exit" | "quit" => return false,
            "clear" => self.log.clear(),
            "help" => self.note(
                "texlo commands:\n  plugins              list installed plugins\n  <plugin> --use       open a plugin: text plugins get their prompt here (Esc or\n                       'exit' to leave); screen plugins take over the terminal\n                       until you quit them\n  <plugin> <command>   run one command in a text plugin without entering it\n  data                 how much room saved plugin data uses (data <plugin> [--by-size],\n                       data <plugin> show <key>, data <plugin> rm <key>, data <plugin> clear --yes)\n  export <plugin> [file]   save a plugin's data to one readable JSON file\n  import <file> [--yes]    load such a file back (previews first; also --replace, --as <plugin>)\n  clear                clear the screen\n  exit                 quit texlo",
            ),
            "plugins" => match plugin::list(&client.handle()) {
                Ok(list) if list.is_empty() && self.screens.is_empty() => self.note(
                    "no plugins running. install them with `cargo xtask install-plugins`, then restart texlo.",
                ),
                Ok(list) => {
                    let mut t = String::from("plugins:");
                    for p in list {
                        let v = p.version.map(|v| format!(" {v}")).unwrap_or_default();
                        t += &format!("\n  {}{v} (text)   ->  {} --use", p.name, p.name);
                    }
                    for sp in &self.screens {
                        let v = sp.version.as_ref().map(|v| format!(" {v}")).unwrap_or_default();
                        let d = sp.description.as_ref().map(|d| format!(" - {d}")).unwrap_or_default();
                        t += &format!("\n  {}{v} (screen){d}   ->  {} --use", sp.name, sp.name);
                    }
                    self.note(t);
                }
                Err(e) => self.error(format!("could not list plugins: {e}")),
            },
            "data" => self.data_command(client, &rest),
            "export" => self.export_command(client, line),
            "import" => self.import_command(client, line),
            name if self.screens.iter().any(|sp| sp.name == name) => {
                let spec = self.screens.iter().find(|sp| sp.name == name).cloned().unwrap();
                self.launch_screen(spec, &rest);
            }
            name => match plugin::lookup(&client.handle(), name) {
                Ok(Some(info)) => {
                    if rest == ["--use"] {
                        self.enter_plugin(client, info);
                    } else if rest.is_empty() {
                        self.note(format!("{name} --use   opens its prompt, or:  {name} <command>"));
                    } else {
                        self.dispatch(client, name, &rest.join(" "));
                    }
                }
                Ok(None) => self.error(format!(
                    "unknown command or plugin '{name}'. try 'help' or 'plugins'."
                )),
                Err(e) => self.error(format!("lookup failed: {e}")),
            },
        }
        true
    }

    /// `data`: see and manage what plugins have saved. It goes through the hub, so any terminal sees
    /// the same data no matter which folder it was started from. Memory-only (`live/`) keys are never
    /// deleted here, so clearing a running plugin's data cannot break its registration or live state.
    fn data_command(&mut self, client: &Client, args: &[&str]) {
        let h = client.handle();
        let usage = "usage: data | data <plugin> [--by-size] | data <plugin> show <key> | data <plugin> rm <key> | data <plugin> clear [--yes]";
        if let Some(name) = args.first() {
            if !plugin::is_valid_name(name) {
                return self.error(format!("'{name}' is not a plugin name. {usage}"));
            }
        }
        match args {
            [] => self.data_summary(&h),
            [name] => self.data_plugin(&h, name, false),
            [name, "--by-size"] => self.data_plugin(&h, name, true),
            [name, "show", key] => self.data_show(&h, name, key),
            [name, "rm", key] => self.data_rm(&h, name, key),
            [name, "clear"] => self.data_clear(&h, name, false),
            [name, "clear", "--yes"] => self.data_clear(&h, name, true),
            _ => self.error(usage),
        }
    }

    fn data_summary(&mut self, h: &ClientHandle) {
        let u = match h.usage() {
            Ok(u) => u,
            Err(e) => return self.error(format!("could not measure the data: {e}")),
        };
        if u.plugins.is_empty() && u.other_files == 0 {
            return self.note("nothing saved yet. Plugins save their state as plain files, one folder per plugin.");
        }
        let mut rows: Vec<_> = u.plugins.iter().collect();
        rows.sort_by(|a, b| b.disk.cmp(&a.disk).then_with(|| a.name.cmp(&b.name)));
        let total_disk = u.total_disk().max(1);
        let w = rows.iter().map(|p| p.name.chars().count()).max().unwrap_or(0).max(6);
        let values = |keys: u64, bytes: u64| bytes.saturating_sub(keys * FILE_HEADER);
        let mut t = match &u.folder {
            Some(f) => format!("saved plugin data in {f}"),
            None => "saved plugin data (in memory: nothing is written to disk)".to_string(),
        };
        t += &format!("\n  {:<w$}  {:>5}  {:>9}  {:>9}  share", "plugin", "keys", "data", "on disk");
        for p in &rows {
            let share = p.disk as f64 / total_disk as f64;
            t += &format!(
                "\n  {:<w$}  {:>5}  {:>9}  {:>9}  {:<12} {:>3.0}%",
                p.name,
                p.keys,
                human(values(p.keys, p.bytes)),
                human(p.disk),
                "█".repeat((share * 12.0).round() as usize),
                share * 100.0
            );
        }
        let (keys, data) = (u.total_keys(), u.plugins.iter().map(|p| values(p.keys, p.bytes)).sum::<u64>());
        t += &format!("\n  {:<w$}  {:>5}  {:>9}  {:>9}", "total", keys, human(data), human(u.total_disk()));
        if u.other_files > 0 {
            t += &format!(
                "\n  (+ {} other {} in the folder, {} on disk: not plugin data; stray, damaged or added by hand)",
                u.other_files,
                plural(u.other_files, "file"),
                human(u.other_disk)
            );
        }
        // Many tiny files cost far more disk than their content: every file takes at least one block.
        for p in rows.iter().filter(|p| p.keys >= 20 && p.disk >= p.bytes.saturating_mul(3)) {
            t += &format!(
                "\n  ! {} keeps {} small files: {} of data uses {} on disk (every file takes at least one block). Fewer, larger keys would save space. (data {} --by-size)",
                p.name,
                p.keys,
                human(values(p.keys, p.bytes)),
                human(p.disk),
                p.name
            );
        }
        if u.disk_is_estimate {
            t += "\n  (sizes on disk are estimated in 4 KB blocks)";
        }
        t += "\n(data <plugin> lists a plugin's keys; data <plugin> clear --yes deletes them)";
        self.note(t);
    }

    fn data_plugin(&mut self, h: &ClientHandle, name: &str, by_size: bool) {
        let prefix = format!("x/{name}/");
        let list = match h.list(&prefix) {
            Ok(l) => l,
            Err(e) => return self.error(format!("could not list data: {e}")),
        };
        let mut saved: Vec<_> = list.iter().filter(|k| k.saved).collect();
        let live = list.len() - saved.len();
        if saved.is_empty() {
            return self.note(format!("{name} has nothing saved{}.", live_note(live)));
        }
        let total: u64 = saved.iter().map(|k| k.size).sum();
        if by_size {
            saved.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.key.cmp(&b.key)));
        }
        let rel = |k: &str| k.strip_prefix(&prefix).unwrap_or(k).to_string();
        let mut t = format!("{name}: {} saved {}, {}{}", saved.len(), plural(saved.len() as u64, "key"), human(total), live_note(live));
        const SHOWN: usize = 25;
        let shown = &saved[..saved.len().min(SHOWN)];
        let w = shown.iter().map(|k| rel(&k.key).chars().count()).max().unwrap_or(0);
        for k in shown {
            t += &format!("\n  {:<w$}  {:<5} rev {:<3} {:>9}", rel(&k.key), codec_name(k.codec), k.rev, human(k.size));
        }
        if saved.len() > SHOWN {
            t += &format!("\n  … and {} more{}", saved.len() - SHOWN, if by_size { " (smaller ones)" } else { " (data <plugin> --by-size shows the biggest first)" });
        }
        self.note(t);
    }

    fn data_show(&mut self, h: &ClientHandle, name: &str, key: &str) {
        match h.get(&format!("x/{name}/{key}")) {
            Ok(Some(e)) => {
                let text = match e.codec {
                    Codec::Json => Payload { codec: e.codec, bytes: e.value.clone() }
                        .as_json()
                        .map(|v| format!("{v:#}"))
                        .unwrap_or_else(|| "<not valid json>".into()),
                    Codec::Utf8 => String::from_utf8_lossy(&e.value).into_owned(),
                    Codec::Raw => {
                        let hex: String = e.value.iter().take(48).map(|b| format!("{b:02x}")).collect();
                        let more = if e.value.len() > 48 { format!(" … ({} bytes)", e.value.len()) } else { String::new() };
                        format!("{hex}{more}")
                    }
                };
                let text = if text.chars().count() > 4000 {
                    format!("{}\n… (cut; {} in total)", text.chars().take(4000).collect::<String>(), human(e.value.len() as u64))
                } else {
                    text
                };
                self.note(format!("{key}  ({}, rev {}, {})\n{text}", codec_name(e.codec), e.rev, human(e.value.len() as u64)));
            }
            Ok(None) => self.error(format!("{name} has no key '{key}'. (data {name} lists its keys)")),
            Err(e) => self.error(format!("could not read it: {e}")),
        }
    }

    fn data_rm(&mut self, h: &ClientHandle, name: &str, key: &str) {
        match h.delete(&format!("x/{name}/{key}")) {
            Ok(true) => self.note(format!("deleted {name}/{key}")),
            Ok(false) => self.error(format!("{name} has no saved key '{key}'. (memory-only live/ keys are never deleted; data {name} lists what is saved)")),
            Err(e) => self.error(format!("could not delete it: {e}")),
        }
    }

    fn data_clear(&mut self, h: &ClientHandle, name: &str, yes: bool) {
        let prefix = format!("x/{name}/");
        let saved: Vec<_> = match h.list(&prefix) {
            Ok(l) => l.into_iter().filter(|k| k.saved).collect(),
            Err(e) => return self.error(format!("could not list data: {e}")),
        };
        if saved.is_empty() {
            return self.note(format!("{name} has nothing saved."));
        }
        let total: u64 = saved.iter().map(|k| k.size).sum();
        if !yes {
            let mut t = format!("this would delete {} saved {} of {name} ({}):", saved.len(), plural(saved.len() as u64, "key"), human(total));
            for k in saved.iter().take(8) {
                t += &format!("\n  {}", k.key.strip_prefix(&prefix).unwrap_or(&k.key));
            }
            if saved.len() > 8 {
                t += &format!("\n  … and {} more", saved.len() - 8);
            }
            t += &format!("\nnothing was deleted. To go ahead: data {name} clear --yes");
            return self.note(t);
        }
        match h.delete_prefix(&prefix) {
            Ok(n) => self.note(format!("deleted {n} saved {} of {name}. (its live state was left alone)", plural(n, "key"))),
            Err(e) => self.error(format!("could not clear it: {e}")),
        }
    }

    /// `export <plugin> [file] [--force]`: one readable JSON file with everything the plugin saved.
    fn export_command(&mut self, client: &Client, line: &str) {
        let usage = "usage: export <plugin> [file] [--force]   (the default file is <plugin>-data.json)";
        let toks = split_quoted(line);
        let (mut force, mut pos) = (false, Vec::new());
        for t in toks.iter().skip(1) {
            match t.as_str() {
                "--force" => force = true,
                o if o.starts_with("--") => return self.error(format!("unknown option {o}. {usage}")),
                _ => pos.push(t.as_str()),
            }
        }
        let (name, file) = match pos.as_slice() {
            [n] => (n.to_string(), format!("{n}-data.json")),
            [n, f] => (n.to_string(), f.to_string()),
            _ => return self.error(usage),
        };
        if !plugin::is_valid_name(&name) {
            return self.error(format!("'{name}' is not a plugin name. {usage}"));
        }
        let b = match bundle::export(&client.handle(), &name) {
            Ok(b) => b,
            Err(e) => return self.error(format!("could not read {name}'s data: {e}")),
        };
        if b.keys.is_empty() {
            return self.note(format!("{name} has nothing saved; nothing to export."));
        }
        let path = PathBuf::from(&file);
        if path.is_dir() {
            return self.error(format!("{file} is a folder; give a file name, e.g. {file}/{name}-data.json"));
        }
        let text = b.to_json();
        let written = if force {
            std::fs::write(&path, &text)
        } else {
            std::fs::OpenOptions::new().write(true).create_new(true).open(&path).and_then(|mut f| f.write_all(text.as_bytes()))
        };
        match written {
            Ok(()) => {
                let shown = std::path::absolute(&path).unwrap_or(path);
                self.note(format!(
                    "exported {} {} of {name} ({}) to {}",
                    b.keys.len(),
                    plural(b.keys.len() as u64, "key"),
                    human(b.total_bytes()),
                    shown.display()
                ))
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                self.error(format!("{file} already exists. Use --force to overwrite it, or choose another file name."))
            }
            Err(e) => self.error(format!("could not write {file}: {e}")),
        }
    }

    /// `import <file> [--replace] [--as <plugin>] [--yes]`. Without `--yes` it only previews.
    fn import_command(&mut self, client: &Client, line: &str) {
        const MAX_FILE: u64 = 64 * 1024 * 1024;
        let usage = "usage: import <file> [--replace] [--as <plugin>] [--yes]";
        let toks = split_quoted(line);
        let (mut yes, mut replace, mut as_name, mut file) = (false, false, None::<String>, None::<String>);
        let mut it = toks.iter().skip(1);
        while let Some(t) = it.next() {
            match t.as_str() {
                "--yes" => yes = true,
                "--replace" => replace = true,
                "--as" => match it.next() {
                    Some(n) => as_name = Some(n.clone()),
                    None => return self.error(format!("--as needs a plugin name. {usage}")),
                },
                o if o.starts_with("--") => return self.error(format!("unknown option {o}. {usage}")),
                f if file.is_none() => file = Some(f.to_string()),
                _ => return self.error(usage),
            }
        }
        let Some(file) = file else { return self.error(usage) };
        let size = match std::fs::metadata(&file) {
            Ok(m) if m.is_file() => m.len(),
            Ok(_) => return self.error(format!("{file} is not a file")),
            Err(e) => return self.error(format!("cannot open {file}: {e}")),
        };
        if size > MAX_FILE {
            return self.error(format!("{file} is {} (the limit for an import is {})", human(size), human(MAX_FILE)));
        }
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) => return self.error(format!("cannot read {file} as text: {e}")),
        };
        let mut b: Bundle = match Bundle::from_json(&text) {
            Ok(b) => b,
            Err(e) => return self.error(format!("{file} is not a usable Texlo export: {e}")),
        };
        if let Some(n) = as_name.clone() {
            if !plugin::is_valid_name(&n) {
                return self.error(format!("'{n}' is not a plugin name. {usage}"));
            }
            b.plugin = n;
        }
        if b.keys.is_empty() {
            return self.note(format!("{file} has no keys; nothing to import."));
        }
        let h = client.handle();
        let plan = match bundle::plan_import(&h, &b, replace) {
            Ok(p) => p,
            Err(e) => return self.error(format!("could not check the import: {e}")),
        };
        let mut what = format!("add {}, replace {}", plan.add, plan.replace);
        if plan.delete > 0 {
            what += &format!(", and delete {} saved {} that {} not in the file", plan.delete, plural(plan.delete as u64, "key"), if plan.delete == 1 { "is" } else { "are" });
        }
        if !yes {
            let mut again = format!("import {}", shell_quote(&file));
            if replace {
                again += " --replace";
            }
            if let Some(n) = &as_name {
                again += &format!(" --as {n}");
            }
            return self.note(format!(
                "{file} holds {} {} of {} ({}). Importing would {what}.\nNothing was changed. To go ahead: {again} --yes",
                b.keys.len(),
                plural(b.keys.len() as u64, "key"),
                plan.plugin,
                human(plan.bytes),
            ));
        }
        match bundle::apply_import(&h, &b, replace) {
            Ok(done) => self.note(format!("imported {} {} into {}: {} added, {} replaced{}.", b.keys.len(), plural(b.keys.len() as u64, "key"), done.plugin, done.add, done.replace, if done.delete > 0 { format!(", {} deleted", done.delete) } else { String::new() })),
            Err(e) => self.error(format!("import failed: {e}")),
        }
    }

    /// Queue a full-screen plugin; the run loop hands it the terminal.
    fn launch_screen(&mut self, spec: PluginSpec, rest: &[&str]) {
        let mut args = spec.args.clone();
        args.extend(rest.iter().filter(|a| **a != "--use").map(|a| a.to_string()));
        let mut env: Vec<(String, String)> = spec.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        if let Some(h) = &self.hub {
            env.push(("TEXLO_HUB".into(), h.clone()));
        }
        env.push(("TEXLO_PLUGIN".into(), spec.name.clone()));
        env.push(("TEXLO_PLUGIN_DIR".into(), spec.dir.display().to_string()));
        self.note(format!("opening {} (quit it to come back to texlo)", spec.name));
        self.running_screen = Some(spec.name.clone());
        self.job = Some(Foreground {
            label: spec.name,
            program: spec.exec,
            args,
            cwd: spec.dir,
            env,
        });
    }

    fn enter_plugin(&mut self, client: &Client, info: PluginInfo) {
        self.ensure_subscribed(client, &info.name);
        if !info.banner.is_empty() {
            self.note(info.banner.clone());
        }
        self.note("(Esc or 'exit' returns to texlo)");
        self.mode = Mode::Plugin(info);
    }

    fn ensure_subscribed(&mut self, client: &Client, name: &str) {
        let key = plugin::out_key(name, &self.session);
        if self.subscribed.insert(key.clone()) {
            let _ = client.handle().subscribe(&key);
        }
    }

    /// Send a command to a plugin and return immediately; the reply arrives
    /// later through `on_message`.
    fn dispatch(&mut self, client: &Client, name: &str, line: &str) {
        self.ensure_subscribed(client, name);
        self.next_id += 1;
        let id = self.next_id;
        match plugin::send_command(&client.handle(), name, &self.session, id, line) {
            Ok(()) => {
                self.pending.insert(id, Pending { plugin: name.to_string(), since: Instant::now() });
            }
            Err(e) => self.error(format!("could not send to {name}: {e}")),
        }
    }

    fn history_step(&mut self, up: bool) {
        if self.history.is_empty() {
            return;
        }
        let next = match (self.hist, up) {
            (None, true) => Some(self.history.len() - 1),
            (Some(i), true) => Some(i.saturating_sub(1)),
            (Some(i), false) if i + 1 < self.history.len() => Some(i + 1),
            (_, false) => None,
        };
        self.hist = next;
        self.buf = next.map(|i| self.history[i].chars().collect()).unwrap_or_default();
        self.cur = self.buf.len();
    }
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let text = text.replace('\t', "    ");
    if text.is_empty() {
        return vec![String::new()];
    }
    text.chars().collect::<Vec<_>>().chunks(width).map(|c| c.iter().collect()).collect()
}

impl Panel for ShellPanel {
    fn on_message(&mut self, msg: ServerMsg) {
        if let ServerMsg::Welcome { instance_id } = &msg {
            self.instance_id = *instance_id;
            return;
        }
        if let Some((plugin, id, text)) = plugin::parse_reply(&msg, &self.session) {
            let known = self.pending.remove(&id).is_some();
            let text = if known { text } else { format!("(late reply from {plugin})\n{text}") };
            if !text.is_empty() {
                self.push(Kind::Output, text);
            }
        }
    }

    fn needs_redraw(&mut self) -> bool {
        // the spinner moves while a command is pending; the status bar can change on its own
        let status_changed = match &self.status {
            Some(f) => {
                let now = f();
                let changed = now != self.last_status;
                self.last_status = now;
                changed
            }
            None => false,
        };
        std::mem::take(&mut self.changed) || status_changed || !self.pending.is_empty()
    }

    fn take_foreground(&mut self) -> Option<Foreground> {
        self.job.take()
    }

    fn foreground_done(&mut self, result: std::io::Result<ExitStatus>) {
        let name = self.running_screen.take().unwrap_or_default();
        match result {
            Ok(st) if st.success() => self.note(format!("{name} closed. back in texlo.")),
            Ok(st) => self.error(format!("{name} exited with {st}.")),
            Err(e) => self.error(format!("could not start {name}: {e}")),
        }
    }

    fn tick(&mut self, _client: &Client) {
        let timeout = self.timeout;
        let expired: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, p)| p.since.elapsed() > timeout)
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            if let Some(p) = self.pending.remove(&id) {
                self.error(format!(
                    "no answer from '{}' after {}s. is it running? (see the status bar)",
                    p.plugin,
                    timeout.as_secs()
                ));
            }
        }
    }

    fn on_key(&mut self, key: KeyEvent, client: &Client) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => return false,
            KeyCode::Char('l') if ctrl => self.log.clear(),
            KeyCode::Char('u') if ctrl => {
                self.buf.clear();
                self.cur = 0;
            }
            KeyCode::Char('a') if ctrl => self.cur = 0,
            KeyCode::Char('e') if ctrl => self.cur = self.buf.len(),
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.buf.insert(self.cur, c);
                self.cur += 1;
            }
            KeyCode::Backspace if self.cur > 0 => {
                self.cur -= 1;
                self.buf.remove(self.cur);
            }
            KeyCode::Delete if self.cur < self.buf.len() => {
                self.buf.remove(self.cur);
            }
            KeyCode::Left => self.cur = self.cur.saturating_sub(1),
            KeyCode::Right => self.cur = (self.cur + 1).min(self.buf.len()),
            KeyCode::Home => self.cur = 0,
            KeyCode::End => self.cur = self.buf.len(),
            KeyCode::Up => self.history_step(true),
            KeyCode::Down => self.history_step(false),
            KeyCode::PageUp => self.scroll = (self.scroll + 10).min(self.max_scroll.get()),
            KeyCode::PageDown => self.scroll = self.scroll.saturating_sub(10),
            KeyCode::Esc => {
                if matches!(self.mode, Mode::Plugin(_)) {
                    self.leave_plugin();
                }
            }
            KeyCode::Enter => return self.submit(client),
            _ => {}
        }
        true
    }

    fn draw(&self, f: &mut Frame) {
        let [top, bottom] = Layout::vertical([Constraint::Min(3), Constraint::Length(3)]).areas(f.area());

        // ---- scrollback, anchored to the bottom ----
        let inner_w = top.width.saturating_sub(2) as usize;
        let inner_h = top.height.saturating_sub(2) as usize;
        let mut lines: Vec<Line> = vec![];
        for e in &self.log {
            let style = match e.kind {
                Kind::Input => Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD),
                Kind::Output => Style::default(),
                Kind::System => Style::default().fg(Color::DarkGray).add_modifier(Modifier::ITALIC),
                Kind::Error => Style::default().fg(Color::Red),
            };
            for l in e.text.split('\n') {
                for w in wrap(l, inner_w) {
                    lines.push(Line::from(Span::styled(w, style)));
                }
            }
        }
        let max_scroll = lines.len().saturating_sub(inner_h);
        self.max_scroll.set(max_scroll);
        let scroll = self.scroll.min(max_scroll);
        let end = lines.len() - scroll;
        let start = end.saturating_sub(inner_h);
        let visible: Vec<Line> = lines[start..end].to_vec();

        let where_ = match &self.mode {
            Mode::Texlo => String::new(),
            Mode::Plugin(i) => format!(" · {}", i.name),
        };
        let mut block = Block::default()
            .borders(Borders::ALL)
            .title(format!(" texlo · instance #{}{where_} ", self.instance_id));
        if let Some(s) = &self.status {
            block = block.title(Line::from(format!(" {} ", s())).right_aligned());
        }
        if scroll > 0 {
            block = block.title_bottom(format!(" scrolled up {scroll} (PgDn) "));
        }
        f.render_widget(Paragraph::new(visible).block(block), top);

        // ---- input line ----
        let prompt = self.prompt();
        let text: String = self.buf.iter().collect();
        let full: Vec<char> = format!("{prompt} {text}").chars().collect();
        let w = bottom.width.saturating_sub(2).max(1) as usize;
        let cursor_abs = prompt.chars().count() + 1 + self.cur;
        let offset = cursor_abs.saturating_sub(w - 1);
        let shown: String = full.iter().skip(offset).take(w).collect();

        let mut ib = Block::default().borders(Borders::ALL);
        if !self.pending.is_empty() {
            const SPIN: [char; 4] = ['|', '/', '-', '\\'];
            let t = self.pending.values().map(|p| p.since.elapsed().as_millis()).max().unwrap_or(0);
            let c = SPIN[(t / 120) as usize % 4];
            ib = ib.title_bottom(format!(" {c} waiting for {} reply... ", self.pending.len()));
        } else {
            ib = ib.title_bottom(" Enter run · Up/Down history · PgUp/PgDn scroll · Esc leave plugin · Ctrl+C quit ");
        }
        f.render_widget(Paragraph::new(shown).block(ib), bottom);
        f.set_cursor_position((bottom.x + 1 + (cursor_abs - offset) as u16, bottom.y + 1));
    }
}

fn plural(n: u64, word: &str) -> String {
    if n == 1 { word.to_string() } else { format!("{word}s") }
}

fn live_note(live: usize) -> String {
    match live {
        0 => String::new(),
        n => format!(" (+{n} memory-only {}, never saved)", plural(n as u64, "key")),
    }
}

fn codec_name(c: Codec) -> &'static str {
    match c {
        Codec::Raw => "raw",
        Codec::Json => "json",
        Codec::Utf8 => "utf8",
    }
}

fn human(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{:.1} MB", b as f64 / (1024.0 * 1024.0)),
    }
}

/// Split a command line into words. Double quotes group a word that contains spaces (Windows paths);
/// there are no escapes, so a backslash is just a backslash.
fn split_quoted(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut in_quote, mut started) = (Vec::new(), String::new(), false, false);
    for c in line.chars() {
        match c {
            '"' => {
                in_quote = !in_quote;
                started = true;
            }
            c if c.is_whitespace() && !in_quote => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    out
}

fn shell_quote(s: &str) -> String {
    if s.chars().any(char::is_whitespace) { format!("\"{s}\"") } else { s.to_string() }
}
