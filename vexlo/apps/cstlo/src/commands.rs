//! Real commands the pet may run: the ones you list in `commands.txt`, and (only if you switch it on) opening web
//! pages, folders, documents and installed apps.
//!
//! The file lives in the suite's config folder. One thing per line:
//!
//! ```text
//! # name = what to run (through cmd on Windows, sh elsewhere)
//! build = cargo build --manifest-path C:\code\thing\Cargo.toml
//! ip = ipconfig
//! # lets "open ..." work
//! allow-open = yes
//! ```
//!
//! Nothing outside that file can be run: what is typed only picks a name, it is never added to a command line.
//! Opening never goes through a shell. Commands are only ever started by something typed into the pet's own window
//! (or a suggestion confirmed there), never by the message board or a dropped file.
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

const MAX_FILE: u64 = 64 * 1024;
const MAX_NAME: usize = 40;
/// How long a command is waited for before the pet says it is still going.
pub const PATIENCE: Duration = Duration::from_secs(10);
/// Longest piece of a command's output that is repeated back.
const SAID: usize = 90;

/// Files that are safe to hand to whatever opens them: documents, pictures, sound and video. Programs, scripts,
/// installers and shortcuts are not on it.
const DOCUMENTS: [&str; 19] = ["txt", "md", "pdf", "png", "jpg", "jpeg", "gif", "webp", "bmp", "mp3", "wav", "flac", "ogg", "m4a", "mp4", "mkv", "webm", "csv", "log"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub allow_open: bool,
    /// (name, command line), in the order written.
    pub list: Vec<(String, String)>,
    /// Lines that were not understood, for the terminal.
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Web(String),
    Folder(PathBuf),
    File(PathBuf),
    /// An installed app, by the name it has in the start menu.
    App(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Run { name: String, line: String },
    Open(Target),
}

impl Action {
    /// Exactly what would happen, for asking first.
    pub fn describe(&self) -> String {
        match self {
            Action::Run { name, line } if line.chars().count() <= 70 => format!("run {name}: {line}"),
            Action::Run { name, line } => format!("run {name}: {}...", line.chars().take(67).collect::<String>()),
            Action::Open(Target::Web(url)) => format!("open {url}"),
            Action::Open(Target::Folder(p)) => format!("open the folder {}", p.display()),
            Action::Open(Target::File(p)) => format!("open the file {}", p.display()),
            Action::Open(Target::App(a)) => format!("open the app {a}"),
        }
    }
}

/// What a typed line amounts to.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// Not a command at all.
    Nothing,
    /// A command, but not one it will do; the text says why.
    Refused(String),
    Do(Action),
}

/// Folders that macOS treats as something to run or install.
const BUNDLES: [&str; 8] = ["app", "workflow", "action", "prefpane", "saver", "bundle", "plugin", "wdgt"];

/// Lower case, single spaces.
fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn yes(v: &str) -> bool {
    matches!(v.to_ascii_lowercase().as_str(), "yes" | "on" | "true" | "1")
}

impl Book {
    pub fn file(config_dir: &Path) -> PathBuf {
        config_dir.join("commands.txt")
    }

    pub fn parse(text: &str) -> Book {
        let mut book = Book::default();
        // Notepad likes to start a file with a byte order mark
        for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((name, value)) = line.split_once('=') else {
                book.problems.push(format!("line {}: expected name = command", n + 1));
                continue;
            };
            let (name, value) = (tidy(name), value.trim());
            if name == "allow-open" {
                book.allow_open = yes(value);
            } else if name.is_empty() || name.chars().count() > MAX_NAME || !name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_')) {
                book.problems.push(format!("line {}: a name is up to {MAX_NAME} letters, digits, spaces, - or _", n + 1));
            } else if value.is_empty() {
                book.problems.push(format!("line {}: nothing to run", n + 1));
            } else {
                book.list.retain(|(n, _)| *n != name);
                book.list.push((name, value.to_string()));
            }
        }
        book
    }

    /// No file is an empty book.
    pub fn load(path: &Path) -> Book {
        match std::fs::metadata(path) {
            Ok(m) if m.len() <= MAX_FILE => Book::parse(&String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default())),
            Ok(_) => Book { problems: vec!["commands.txt is too big; ignored".into()], ..Default::default() },
            Err(_) => Book::default(),
        }
    }

    fn listed(&self, name: &str) -> Option<Action> {
        self.list.iter().find(|(n, _)| n == name).map(|(name, line)| Action::Run { name: name.clone(), line: line.clone() })
    }

    /// Is this typed line a command? A listed name (with or without "run "), or "open something".
    pub fn read(&self, typed: &str) -> Asked {
        let typed = typed.trim();
        let low = tidy(typed);
        let bare = low.trim_end_matches(['!', '.']);
        if let Some(a) = self.listed(bare) {
            return Asked::Do(a);
        }
        if let Some(name) = bare.strip_prefix("run ").filter(|_| !self.list.is_empty()) {
            return self.listed(name).map_or_else(|| Asked::Refused(format!("\"{name}\" isn't on my list.")), Asked::Do);
        }
        let Some((first, rest)) = typed.split_once(char::is_whitespace) else { return Asked::Nothing };
        if !first.eq_ignore_ascii_case("open") {
            return Asked::Nothing;
        }
        if !self.allow_open {
            return Asked::Refused("Opening is off. Put allow-open = yes in commands.txt".into());
        }
        match target(rest.trim()) {
            Ok(t) => Asked::Do(Action::Open(t)),
            Err(why) => Asked::Refused(why),
        }
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

fn web(url: &str) -> Result<Target, String> {
    if url.len() > 500 || url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '<' | '>' | '`')) {
        return Err("That doesn't look like a web address.".into());
    }
    Ok(Target::Web(url.to_string()))
}

/// Something like `gobkit.com` or `example.org/page`.
fn looks_like_site(s: &str) -> bool {
    let host = s.split(['/', '?', '#']).next().unwrap_or("");
    let Some((before, end)) = host.rsplit_once('.') else { return false };
    !before.is_empty()
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && matches!(end.to_ascii_lowercase().as_str(), "com" | "org" | "net" | "io" | "dev" | "app" | "ph" | "uk" | "de" | "jp" | "edu" | "gov" | "ai")
}

/// What "open `what`" means.
pub fn target(what: &str) -> Result<Target, String> {
    let what = what.trim().trim_matches('"');
    if what.is_empty() {
        return Err("Open what?".into());
    }
    let low = what.to_ascii_lowercase();
    if low.starts_with("http://") || low.starts_with("https://") {
        return web(what);
    }
    if low.contains("://") {
        return Err("I only open http and https addresses.".into());
    }
    // a network path would send your Windows sign-in to whoever is named in it
    // (Windows takes either slash, in any mix)
    if what.chars().take(2).filter(|c| matches!(c, '\\' | '/')).count() == 2 {
        return Err("I don't open network paths.".into());
    }
    let path = match what.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => home().map(|h| h.join(rest.trim_start_matches(['/', '\\']))),
        _ => Some(PathBuf::from(what)),
    };
    let pathish = what.starts_with('~') || what.contains(['/', '\\']) || what.get(1..2) == Some(":");
    // on Windows "program.exe:note.txt" names something hidden inside the program
    if cfg!(windows) && what.chars().skip(2).any(|c| c == ':') {
        return Err("I can't open that.".into());
    }
    if let Some(path) = path.filter(|p| p.is_absolute() && p.exists()) {
        let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if path.is_dir() {
            return if BUNDLES.contains(&ext.as_str()) { Err("That is a program, not a folder.".into()) } else { Ok(Target::Folder(path)) };
        }
        return if DOCUMENTS.contains(&ext.as_str()) { Ok(Target::File(path)) } else { Err("I only open documents, pictures, music and video.".into()) };
    }
    if looks_like_site(what) {
        return web(&format!("https://{what}"));
    }
    if pathish {
        return Err("I can't find that. Give the whole path.".into());
    }
    if what.chars().count() > 60 || what.starts_with(['-', '.']) || !what.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '+')) {
        return Err("That isn't an app name.".into());
    }
    Ok(Target::App(what.to_string()))
}

/// How something ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Done { ok: bool, text: String },
    /// Not finished yet; it is left running.
    StillGoing,
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line: String = line.chars().filter(|c| !c.is_control()).collect();
    if line.chars().count() > SAID { format!("{}...", line.chars().take(SAID - 3).collect::<String>()) } else { line }
}

/// The command for one listed line.
fn shell(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut c = Command::new("cmd");
        // /S takes off the outer quotes and runs the rest just as written
        c.arg("/D").arg("/S").arg("/C").raw_arg(format!("\"{line}\"")).creation_flags(NO_WINDOW);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.arg("-c").arg(line);
        c
    }
}

/// Keep reading (so it is never blocked by a full pipe), remembering only the start.
fn drain(mut from: impl Read + Send + 'static) -> Arc<Mutex<Vec<u8>>> {
    let kept = Arc::new(Mutex::new(Vec::new()));
    let into = kept.clone();
    thread::spawn(move || {
        let mut buf = [0u8; 1024];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            let mut k = into.lock().unwrap_or_else(|e| e.into_inner());
            let room = 4096usize.saturating_sub(k.len());
            k.extend_from_slice(&buf[..n.min(room)]);
        }
    });
    kept
}

fn watch(mut child: Child, patience: Duration, tx: mpsc::Sender<Outcome>) {
    let out = child.stdout.take().map(drain);
    let err = child.stderr.take().map(drain);
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                thread::sleep(Duration::from_millis(100));
                let get = |b: &Option<Arc<Mutex<Vec<u8>>>>| b.as_ref().map(|b| first_line(&b.lock().unwrap_or_else(|e| e.into_inner()))).unwrap_or_default();
                let mut text = get(&out);
                if text.is_empty() || !status.success() {
                    let e = get(&err);
                    if !e.is_empty() {
                        text = e;
                    }
                }
                let _ = tx.send(Outcome::Done { ok: status.success(), text });
                return;
            }
            Ok(None) if began.elapsed() < patience => thread::sleep(Duration::from_millis(30)),
            Ok(None) => {
                let _ = tx.send(Outcome::StillGoing);
                let _ = child.wait();
                return;
            }
            Err(e) => {
                let _ = tx.send(Outcome::Done { ok: false, text: e.to_string() });
                return;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

pub const HERE: Os = if cfg!(windows) { Os::Windows } else if cfg!(target_os = "macos") { Os::Mac } else { Os::Linux };

/// Start-menu shortcuts (Windows) or desktop entries (Linux) under `dirs` whose name is `name`.
fn find_app(dirs: &[PathBuf], name: &str, ext: &str) -> Option<PathBuf> {
    let want = tidy(name);
    let mut stack: Vec<(PathBuf, u8)> = dirs.iter().map(|d| (d.clone(), 0)).collect();
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                if depth < 4 {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if path.extension().is_none_or(|x| !x.eq_ignore_ascii_case(ext)) {
                continue;
            }
            let stem = path.file_stem().map(|s| tidy(&s.to_string_lossy())).unwrap_or_default();
            if stem.contains("uninstall") {
                continue;
            }
            if stem == want {
                return Some(path);
            }
            // a desktop entry also says its own name
            if ext == "desktop" {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                if text.lines().find_map(|l| l.strip_prefix("Name=")).is_some_and(|n| tidy(n) == want) {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn app_dirs(os: Os) -> Vec<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    match os {
        Os::Windows => ["ProgramData", "APPDATA"].into_iter().filter_map(var).map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs")).collect(),
        Os::Mac => vec![],
        Os::Linux => {
            let mut dirs: Vec<PathBuf> = var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share"))).into_iter().collect();
            let all = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
            dirs.extend(all.split(':').map(PathBuf::from));
            dirs.into_iter().map(|d| d.join("applications")).collect()
        }
    }
}

/// The program and arguments that open `t`. No shell is involved.
pub fn opener(t: &Target, os: Os, dirs: &[PathBuf]) -> Result<(String, Vec<String>), String> {
    let one = |p: &str, a: &str| Ok((p.to_string(), vec![a.to_string()]));
    let path = |p: &Path| p.to_string_lossy().into_owned();
    match (os, t) {
        (Os::Windows, Target::Web(u)) => Ok(("rundll32".into(), vec!["url.dll,FileProtocolHandler".into(), u.clone()])),
        (Os::Windows, Target::Folder(p) | Target::File(p)) => one("explorer", &path(p)),
        (Os::Windows, Target::App(a)) => match find_app(dirs, a, "lnk") {
            Some(lnk) => one("explorer", &path(&lnk)),
            // these come with Windows and have no shortcut of their own on every version
            None => match tidy(a).as_str() {
                "notepad" => Ok(("notepad".into(), vec![])),
                "calculator" | "calc" => Ok(("calc".into(), vec![])),
                "paint" => Ok(("mspaint".into(), vec![])),
                _ => Err(format!("I can't find an app called {a}.")),
            },
        },
        (Os::Mac, Target::Web(u)) => one("open", u),
        (Os::Mac, Target::Folder(p) | Target::File(p)) => one("open", &path(p)),
        (Os::Mac, Target::App(a)) => Ok(("open".into(), vec!["-a".into(), a.clone()])),
        (Os::Linux, Target::Web(u)) => one("xdg-open", u),
        (Os::Linux, Target::Folder(p) | Target::File(p)) => one("xdg-open", &path(p)),
        (Os::Linux, Target::App(a)) => {
            let entry = find_app(dirs, a, "desktop").ok_or_else(|| format!("I can't find an app called {a}."))?;
            let id = entry.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            one("gtk-launch", &id)
        }
    }
}

/// Start it. What happened arrives on the receiver.
pub fn start(action: &Action) -> Receiver<Outcome> {
    start_waiting(action, PATIENCE)
}

fn start_waiting(action: &Action, patience: Duration) -> Receiver<Outcome> {
    let (tx, rx) = mpsc::channel();
    let (command, opening) = match action {
        Action::Run { line, .. } => (Ok(shell(line)), false),
        Action::Open(t) => (
            opener(t, HERE, &app_dirs(HERE)).map(|(program, args)| {
                let mut c = Command::new(program);
                c.args(args);
                c
            }),
            true,
        ),
    };
    match command {
        Err(why) => {
            let _ = tx.send(Outcome::Done { ok: false, text: why });
        }
        Ok(mut c) => {
            c.stdin(Stdio::null());
            if opening {
                // an opened app may live for hours; it gets no pipes
                c.stdout(Stdio::null()).stderr(Stdio::null());
            } else {
                c.stdout(Stdio::piped()).stderr(Stdio::piped());
            }
            match c.spawn() {
                Err(e) => {
                    let _ = tx.send(Outcome::Done { ok: false, text: format!("It wouldn't start: {e}") });
                }
                Ok(child) if opening => {
                    let mut child = child;
                    thread::spawn(move || {
                        // explorer says it failed even when it worked
                        let ok = child.wait().map(|s| s.success() || cfg!(windows)).unwrap_or(false);
                        let _ = tx.send(Outcome::Done { ok, text: String::new() });
                    });
                }
                Ok(child) => {
                    thread::spawn(move || watch(child, patience, tx));
                }
            }
        }
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lo-commands-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn book() -> Book {
        Book::parse("\u{feff}# mine\nBuild  It = cargo build\nip=ipconfig /all\nallow-open = yes\nbad line\n$x = y\nempty =\n")
    }

    #[test]
    fn the_file_is_read_and_bad_lines_are_reported() {
        let b = book();
        assert!(b.allow_open);
        assert_eq!(b.list, [("build it".to_string(), "cargo build".to_string()), ("ip".to_string(), "ipconfig /all".to_string())]);
        assert_eq!(b.problems.len(), 3, "{:?}", b.problems);
        assert_eq!(Book::parse("a = 1\na = 2").list, [("a".to_string(), "2".to_string())]);
        assert!(!Book::parse("x = y").allow_open);
        assert_eq!(Book::load(Path::new("/no/such/file")), Book::default());
    }

    #[test]
    fn only_listed_names_run_and_nothing_typed_is_added_to_the_line() {
        let b = book();
        let run = Asked::Do(Action::Run { name: "build it".into(), line: "cargo build".into() });
        for typed in ["build it", "  Build   IT! ", "run build it"] {
            assert_eq!(b.read(typed), run, "{typed}");
        }
        assert_eq!(b.read("build it && rm -rf /"), Asked::Nothing);
        assert!(matches!(b.read("run rm -rf /"), Asked::Refused(_)));
        assert_eq!(b.read("hello there"), Asked::Nothing);
        assert_eq!(b.read("open"), Asked::Nothing);
    }

    #[test]
    fn opening_has_to_be_switched_on() {
        let b = Book::parse("ip = ipconfig");
        assert!(matches!(b.read("open https://example.com"), Asked::Refused(why) if why.contains("allow-open")));
    }

    #[test]
    fn what_open_means_and_what_it_refuses() {
        let dir = temp("open");
        std::fs::write(dir.join("Notes.TXT"), "x").unwrap();
        std::fs::write(dir.join("setup.exe"), "x").unwrap();
        std::fs::write(dir.join("go.bat"), "x").unwrap();
        std::fs::write(dir.join("page.svg"), "<svg/>").unwrap();
        std::fs::create_dir_all(dir.join("Tool.app")).unwrap();
        let at = |n: &str| dir.join(n).to_string_lossy().into_owned();
        assert_eq!(target("https://gobkit.com/freebies"), Ok(Target::Web("https://gobkit.com/freebies".into())));
        assert_eq!(target("gobkit.com"), Ok(Target::Web("https://gobkit.com".into())));
        assert_eq!(target(&dir.to_string_lossy()), Ok(Target::Folder(dir.clone())));
        assert_eq!(target(&at("Notes.TXT")), Ok(Target::File(dir.join("Notes.TXT"))));
        assert_eq!(target("Visual Studio Code"), Ok(Target::App("Visual Studio Code".into())));
        for bad in [at("setup.exe"), at("go.bat"), at("missing.txt"), r"\\evil\share".into(), "//evil/share".into(), r"\/evil\share".into(), r"/\evil\share".into(), at("page.svg"), at("Tool.app"), "file:///etc/passwd".into(), "ms-settings://x".into(), "https://a b".into(), "-rf".into(), "calc & del".into(), "".into()] {
            assert!(target(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn openers_never_use_a_shell() {
        let web = Target::Web("https://a.b/?x=1&y=2".into());
        for os in [Os::Windows, Os::Mac, Os::Linux] {
            let (program, args) = opener(&web, os, &[]).unwrap();
            assert!(!["cmd", "sh", "powershell"].contains(&program.as_str()));
            assert_eq!(args.last().unwrap(), "https://a.b/?x=1&y=2");
        }
        let dir = temp("apps");
        std::fs::create_dir_all(dir.join("Games")).unwrap();
        std::fs::write(dir.join("Games/My Game.lnk"), "").unwrap();
        std::fs::write(dir.join("Uninstall My Game.lnk"), "").unwrap();
        std::fs::write(dir.join("org.gimp.GIMP.desktop"), "[Desktop Entry]\nName=GNU Image Manipulation Program\n").unwrap();
        let dirs = [dir.clone()];
        let (p, a) = opener(&Target::App("my game".into()), Os::Windows, &dirs).unwrap();
        assert_eq!((p.as_str(), a[0].ends_with("My Game.lnk")), ("explorer", true));
        assert!(opener(&Target::App("uninstall my game".into()), Os::Windows, &dirs).is_err());
        assert!(opener(&Target::App("shutdown".into()), Os::Windows, &dirs).is_err(), "only installed apps, not any program");
        let linux = opener(&Target::App("gnu image manipulation program".into()), Os::Linux, &dirs).unwrap();
        assert_eq!(linux, ("gtk-launch".into(), vec!["org.gimp.GIMP".into()]));
        assert!(opener(&Target::App("reboot".into()), Os::Linux, &dirs).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_listed_command_runs_and_reports_its_first_line() {
        let wait = |line: &str, patience| start_waiting(&Action::Run { name: "t".into(), line: line.into() }, patience).recv_timeout(Duration::from_secs(8)).unwrap();
        assert_eq!(wait("echo; echo hello there; echo more", PATIENCE), Outcome::Done { ok: true, text: "hello there".into() });
        assert_eq!(wait("echo partial; echo broke >&2; exit 3", PATIENCE), Outcome::Done { ok: false, text: "broke".into() });
        assert_eq!(wait("sleep 3", Duration::from_millis(200)), Outcome::StillGoing);
        // much more output than a pipe holds does not wedge it
        assert!(matches!(wait("yes | head -c 2000000", PATIENCE), Outcome::Done { ok: true, .. }));
    }
}
