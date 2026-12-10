//! Native plugin launcher.
//!
//! Layout (one folder per plugin, discovered at startup):
//! ```text
//! plugins.d/
//!   networkspace/
//!     plugin.toml
//!     networkspace          (networkspace.exe on Windows)
//! ```
//! `plugin.toml`:
//! ```toml
//! name      = "networkspace"
//! version   = "0.1.0"
//! protocol  = 1                # texlo wire protocol this was built for
//! exec      = "networkspace"   # relative to this folder; ".exe" auto-added on Windows
//! args      = []
//! restart   = "on-failure"     # never | on-failure | always
//! autostart = true
//! [env]
//! SOME_VAR  = "value"
//! ```
//! Each plugin gets `TEXLO_HUB`, `TEXLO_PLUGIN` and `TEXLO_PLUGIN_DIR` in its
//! environment. Its stdout/stderr go to `plugins.d/.logs/<name>.log` so it can
//! never scribble on the terminal UI.
use anyhow::{anyhow, bail, Context, Result};
use crate::manifest::Manifest;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use texlo_core::wire::VERSION as WIRE_VERSION;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartPolicy {
    Never,
    OnFailure,
    Always,
}

/// How a plugin runs.
/// * `Service`: a background process the launcher keeps alive; it answers text
///   commands (`networkspace ping web`).
/// * `Screen`: a full-screen program started on demand in the foreground when
///   the user types `<name> --use`; Texlo steps aside until it exits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginKind {
    #[default]
    Service,
    Screen,
}

/// A validated plugin, ready to launch.
#[derive(Debug, Clone)]
pub struct PluginSpec {
    pub name: String,
    pub version: Option<String>,
    pub dir: PathBuf,
    pub exec: PathBuf,
    pub kind: PluginKind,
    pub package: Option<String>,
    pub description: Option<String>,
    pub args: Vec<String>,
    pub restart: RestartPolicy,
    pub autostart: bool,
    pub env: BTreeMap<String, String>,
}

impl PluginSpec {
    /// Read and validate `<dir>/plugin.toml`.
    pub fn load(dir: &Path) -> Result<Self> {
        // Always work with absolute paths: plugins are started with their own folder as the
        // working directory, which would otherwise re-interpret a relative `exec` path.
        let dir = std::path::absolute(dir).context("cannot resolve plugin folder")?;
        let dir = dir.as_path();
        let text = fs::read_to_string(dir.join("plugin.toml")).context("cannot read plugin.toml")?;
        let m = Manifest::parse(&text).map_err(|e| anyhow!("invalid plugin.toml: {e}"))?;

        if m.name.is_empty() || !m.name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            bail!("plugin name must be non-empty letters, digits, - or _ (got {:?})", m.name);
        }
        if m.protocol != WIRE_VERSION {
            bail!(
                "plugin '{}' was built for texlo protocol {} but this texlo speaks {}; \
                 get a matching build of the plugin",
                m.name, m.protocol, WIRE_VERSION
            );
        }
        // The executable must live inside the plugin folder.
        let rel = Path::new(&m.exec);
        if rel.is_absolute()
            || rel.components().any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
        {
            bail!("exec must be a relative path inside the plugin folder (got {:?})", m.exec);
        }
        let mut exec = dir.join(rel);
        if cfg!(windows) && !exec.exists() {
            let with_exe = exec.with_extension("exe");
            if with_exe.exists() {
                exec = with_exe;
            }
        }
        let meta = fs::metadata(&exec).map_err(|_| anyhow!("executable not found: {}", exec.display()))?;
        if !meta.is_file() {
            bail!("exec is not a file: {}", exec.display());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                bail!("exec is not executable (chmod +x {})", exec.display());
            }
        }
        Ok(PluginSpec {
            name: m.name,
            version: m.version,
            dir: dir.to_path_buf(),
            exec,
            kind: m.kind,
            package: m.package,
            description: m.description,
            args: m.args,
            restart: m.restart,
            autostart: m.autostart,
            env: m.env,
        })
    }
}

#[derive(Default)]
pub struct Discovery {
    pub plugins: Vec<PluginSpec>,
    /// Folders that looked like plugins but could not be used, and why.
    pub errors: Vec<(PathBuf, String)>,
}

/// Scan `dir` for plugin folders. A missing directory is just "no plugins".
pub fn discover(dir: &Path) -> Discovery {
    let mut d = Discovery::default();
    let Ok(rd) = fs::read_dir(dir) else { return d };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let hidden = e.file_name().to_string_lossy().starts_with('.');
        if hidden || !path.is_dir() || !path.join("plugin.toml").exists() {
            continue;
        }
        match PluginSpec::load(&path) {
            Ok(spec) if d.plugins.iter().any(|p| p.name == spec.name) => {
                d.errors.push((path, format!("duplicate plugin name '{}'", spec.name)))
            }
            Ok(spec) => d.plugins.push(spec),
            Err(err) => d.errors.push((path, format!("{err:#}"))),
        }
    }
    d
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Not started (or stopped by us).
    Stopped,
    Starting,
    Running,
    /// Crashed; waiting before the next restart.
    Backoff,
    /// Finished and the restart policy says leave it.
    Exited,
    /// Could not start, or is crash-looping; the launcher gave up.
    Failed(String),
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            State::Stopped => write!(f, "stopped"),
            State::Starting => write!(f, "starting"),
            State::Running => write!(f, "running"),
            State::Backoff => write!(f, "restarting"),
            State::Exited => write!(f, "exited"),
            State::Failed(why) => write!(f, "failed: {why}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PluginStatus {
    pub name: String,
    pub version: Option<String>,
    pub state: State,
    pub pid: Option<u32>,
    pub restarts: u32,
    pub last_exit: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LauncherConfig {
    pub initial_backoff: Duration,
    pub max_backoff: Duration,
    /// A run shorter than this counts as a "fast crash".
    pub fast_window: Duration,
    /// Give up after this many fast crashes in a row.
    pub max_fast_crashes: u32,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            initial_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(10),
            fast_window: Duration::from_secs(10),
            max_fast_crashes: 5,
        }
    }
}

struct Inner {
    state: State,
    pid: Option<u32>,
    restarts: u32,
    last_exit: Option<String>,
}

struct Running {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

pub struct Launcher {
    hub: String,
    log_dir: PathBuf,
    cfg: LauncherConfig,
    specs: BTreeMap<String, PluginSpec>,
    shared: BTreeMap<String, Arc<Mutex<Inner>>>,
    running: BTreeMap<String, Running>,
    errors: Vec<(PathBuf, String)>,
}

impl Launcher {
    /// `hub` is the logical endpoint name plugins should connect to.
    pub fn new(hub: &str, plugins_dir: impl AsRef<Path>) -> Self {
        Self::with_config(hub, plugins_dir, LauncherConfig::default())
    }

    pub fn with_config(hub: &str, plugins_dir: impl AsRef<Path>, cfg: LauncherConfig) -> Self {
        let dir = plugins_dir.as_ref();
        let Discovery { plugins, errors } = discover(dir);
        let mut specs = BTreeMap::new();
        let mut shared = BTreeMap::new();
        for p in plugins {
            shared.insert(
                p.name.clone(),
                Arc::new(Mutex::new(Inner { state: State::Stopped, pid: None, restarts: 0, last_exit: None })),
            );
            specs.insert(p.name.clone(), p);
        }
        Self {
            hub: hub.to_string(),
            log_dir: dir.join(".logs"),
            cfg,
            specs,
            shared,
            running: BTreeMap::new(),
            errors,
        }
    }

    /// Plugin folders that were found but rejected (bad manifest, wrong protocol, ...).
    pub fn errors(&self) -> &[(PathBuf, String)] {
        &self.errors
    }

    /// Every plugin found, of either kind.
    pub fn names(&self) -> Vec<String> {
        self.specs.keys().cloned().collect()
    }

    /// Screen plugins (launched in the foreground on demand, never supervised).
    pub fn screen_plugins(&self) -> Vec<PluginSpec> {
        self.specs.values().filter(|s| s.kind == PluginKind::Screen).cloned().collect()
    }

    pub fn log_path(&self, name: &str) -> PathBuf {
        self.log_dir.join(format!("{name}.log"))
    }

    /// Start every plugin whose manifest says `autostart = true`.
    pub fn start_autostart(&mut self) -> Vec<(String, Result<()>)> {
        let names: Vec<String> = self
            .specs
            .values()
            .filter(|s| s.autostart && s.kind == PluginKind::Service)
            .map(|s| s.name.clone())
            .collect();
        names.into_iter().map(|n| { let r = self.start(&n); (n, r) }).collect()
    }

    pub fn start(&mut self, name: &str) -> Result<()> {
        let spec = self.specs.get(name).ok_or_else(|| anyhow!("no such plugin '{name}'"))?.clone();
        if spec.kind == PluginKind::Screen {
            bail!("'{name}' is a screen plugin: it is opened on demand with `{name} --use`, not kept running");
        }
        if let Some(r) = self.running.get(name) {
            if !r.thread.is_finished() {
                bail!("plugin '{name}' is already running");
            }
            let r = self.running.remove(name).unwrap();
            let _ = r.thread.join();
        }
        fs::create_dir_all(&self.log_dir).context("cannot create plugin log directory")?;
        let inner = self.shared[name].clone();
        {
            let mut i = inner.lock().unwrap();
            i.state = State::Starting;
            i.restarts = 0;
            i.last_exit = None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (hub, log, cfg, stop2) = (self.hub.clone(), self.log_path(name), self.cfg.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name(format!("texlo-plugin-{name}"))
            .spawn(move || supervise(spec, hub, log, cfg, inner, stop2))?;
        self.running.insert(name.to_string(), Running { stop, thread });
        Ok(())
    }

    pub fn stop(&mut self, name: &str) -> Result<()> {
        if !self.specs.contains_key(name) {
            bail!("no such plugin '{name}'");
        }
        if let Some(r) = self.running.remove(name) {
            r.stop.store(true, Ordering::SeqCst);
            let _ = r.thread.join();
        }
        Ok(())
    }

    pub fn restart(&mut self, name: &str) -> Result<()> {
        self.stop(name)?;
        self.start(name)
    }

    pub fn status(&self) -> Vec<PluginStatus> {
        self.specs
            .values()
            .filter(|s| s.kind == PluginKind::Service)
            .map(|s| {
                let i = self.shared[&s.name].lock().unwrap();
                PluginStatus {
                    name: s.name.clone(),
                    version: s.version.clone(),
                    state: i.state.clone(),
                    pid: i.pid,
                    restarts: i.restarts,
                    last_exit: i.last_exit.clone(),
                }
            })
            .collect()
    }

    /// Stop everything and wait. Called automatically on drop.
    pub fn shutdown(&mut self) {
        for r in self.running.values() {
            r.stop.store(true, Ordering::SeqCst); // signal all first so they stop in parallel
        }
        for (_, r) in std::mem::take(&mut self.running) {
            let _ = r.thread.join();
        }
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn set(inner: &Arc<Mutex<Inner>>, f: impl FnOnce(&mut Inner)) {
    f(&mut inner.lock().unwrap());
}

fn sleep_unless_stopped(d: Duration, stop: &AtomicBool) {
    let end = Instant::now() + d;
    while Instant::now() < end && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(20).min(d));
    }
}

fn spawn(spec: &PluginSpec, hub: &str, log: &Path) -> std::io::Result<Child> {
    let mut out = OpenOptions::new().create(true).append(true).open(log)?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = writeln!(out, "--- {} started (unix time {secs}) ---", spec.name);
    let err = out.try_clone()?;
    let mut c = Command::new(&spec.exec);
    c.args(&spec.args)
        .current_dir(&spec.dir)
        .envs(&spec.env)
        .env("TEXLO_HUB", hub)
        .env("TEXLO_PLUGIN", &spec.name)
        .env("TEXLO_PLUGIN_DIR", &spec.dir)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c.spawn()
}

fn describe(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(c) => format!("exit code {c}"),
        None => "killed by signal".to_string(),
    }
}

/// One thread per plugin: run it, restart it per policy, give up on crash loops.
fn supervise(spec: PluginSpec, hub: String, log: PathBuf, cfg: LauncherConfig, inner: Arc<Mutex<Inner>>, stop: Arc<AtomicBool>) {
    let mut backoff = cfg.initial_backoff;
    let mut fast_crashes = 0u32;
    loop {
        if stop.load(Ordering::SeqCst) {
            set(&inner, |i| { i.state = State::Stopped; i.pid = None; });
            return;
        }
        set(&inner, |i| i.state = State::Starting);
        let started = Instant::now();
        let mut child = match spawn(&spec, &hub, &log) {
            Ok(c) => c,
            Err(e) => {
                set(&inner, |i| i.state = State::Failed(format!("could not start: {e}")));
                return;
            }
        };
        let pid = child.id();
        set(&inner, |i| { i.state = State::Running; i.pid = Some(pid); });

        let status = loop {
            if stop.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                set(&inner, |i| { i.state = State::Stopped; i.pid = None; });
                return;
            }
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    set(&inner, |i| { i.state = State::Failed(format!("lost track of process: {e}")); i.pid = None; });
                    return;
                }
            }
        };

        let exit = describe(&status);
        let ok = status.success();
        set(&inner, |i| { i.pid = None; i.last_exit = Some(exit.clone()); });
        let restart = match spec.restart {
            RestartPolicy::Never => false,
            RestartPolicy::OnFailure => !ok,
            RestartPolicy::Always => true,
        };
        if !restart {
            set(&inner, |i| i.state = State::Exited);
            return;
        }
        if started.elapsed() >= cfg.fast_window {
            backoff = cfg.initial_backoff;
            fast_crashes = 0;
        } else {
            fast_crashes += 1;
            if fast_crashes >= cfg.max_fast_crashes {
                set(&inner, |i| {
                    i.state = State::Failed(format!(
                        "crash loop: {fast_crashes} quick exits in a row (last: {exit}); see log"
                    ))
                });
                return;
            }
        }
        set(&inner, |i| { i.restarts += 1; i.state = State::Backoff; });
        sleep_unless_stopped(backoff, &stop);
        backoff = (backoff * 2).min(cfg.max_backoff);
    }
}
