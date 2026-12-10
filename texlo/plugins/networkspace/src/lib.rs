//! networkspace: a *native* texlo plugin. It runs as its own process, talks to
//! the hub like any instance, and keeps its aliases in shared state, so every
//! texlo instance sees the same aliases.
//!
//! Protocol over existing state keys (no protocol changes needed):
//!   shell  -> x/networkspace/live/cmd/<session>  {"id":N,"line":"ping testing"}   (memory only)
//!   plugin -> x/networkspace/live/out/<session>  {"id":N,"text":"..."}            (memory only)
//! Aliases are saved as plain files: x/networkspace/alias/<name> -> <data>/networkspace/alias/<name>.txv
use anyhow::{anyhow, Result};
use serde_json::json;
use std::collections::HashMap;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use texlo_core::{
    client::{Client, ClientHandle},
    plugin,
    protocol::{Payload, ServerMsg},
    reg::Codec,
};

pub const NS: &str = "x/networkspace/";
const ALIAS_INDEX: &str = "x/networkspace/aliases";

/// Minimal string key/value view of shared state.
pub trait Kv {
    fn get(&self, key: &str) -> Result<Option<String>>;
    fn set(&self, key: &str, json: &str) -> Result<()>;
}

impl Kv for ClientHandle {
    fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(ClientHandle::get(self, key)?.map(|e| String::from_utf8_lossy(&e.value).into_owned()))
    }
    fn set(&self, key: &str, json: &str) -> Result<()> {
        let p = Payload { codec: Codec::Json, bytes: json.as_bytes().to_vec() };
        ClientHandle::set(self, key, p, None)?;
        Ok(())
    }
}

// ---------------------------------------------------------------- parsing

/// Pulls `--infer .com` out of the tokens and returns the (normalized) suffix.
fn take_infer(tokens: &mut Vec<String>) -> Result<Option<String>> {
    let Some(i) = tokens.iter().position(|t| t == "--infer") else { return Ok(None) };
    if i + 1 >= tokens.len() {
        return Err(anyhow!("--infer needs a suffix, e.g. --infer .com"));
    }
    let suffix = tokens.remove(i + 1);
    tokens.remove(i);
    Ok(Some(if suffix.starts_with('.') { suffix } else { format!(".{suffix}") }))
}

/// `youtube` -> `youtube.com`; leaves anything that already looks complete alone.
pub fn infer(host: &str, suffix: Option<&str>) -> String {
    match suffix {
        Some(s) if !host.contains('.') && !host.contains(':') && host != "localhost" => format!("{host}{s}"),
        _ => host.to_string(),
    }
}

fn split_hosts(words: &[String], suffix: Option<&str>) -> Vec<String> {
    words
        .join(" ")
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(|h| infer(h, suffix))
        .collect()
}

// ---------------------------------------------------------------- pinging

pub struct PingResult {
    pub host: String,
    pub outcome: Result<Duration, String>,
}

/// TCP connect "ping" (no admin rights needed, unlike ICMP). Default port 443;
/// use `host:port` to override.
fn ping_one(host: &str, timeout: Duration) -> Result<Duration, String> {
    let target = if host.contains(':') { host.to_string() } else { format!("{host}:443") };
    let addr = target
        .to_socket_addrs()
        .map_err(|e| format!("dns: {e}"))?
        .next()
        .ok_or_else(|| "dns: no address".to_string())?;
    let t = Instant::now();
    TcpStream::connect_timeout(&addr, timeout).map_err(|e| e.to_string())?;
    Ok(t.elapsed())
}

/// All hosts at once, one thread each; results come back in input order.
pub fn ping_all(hosts: &[String], timeout: Duration) -> Vec<PingResult> {
    let jobs: Vec<_> = hosts
        .iter()
        .cloned()
        .map(|h| {
            let h2 = h.clone();
            (h, std::thread::spawn(move || ping_one(&h2, timeout)))
        })
        .collect();
    jobs.into_iter()
        .map(|(host, j)| PingResult {
            outcome: j.join().unwrap_or_else(|_| Err("ping thread panicked".into())),
            host,
        })
        .collect()
}

// ---------------------------------------------------------------- engine

const HELP: &str = "networkspace commands:
  alias <name> set <a, b, c> [--infer .com]   save a group of hosts
  ping <alias | a, b, c> [--infer .com]       ping them all at once (TCP :443)
  aliases                                     list saved aliases
  (use host:port to ping another port)";

/// Run one command line against shared state and return the text to show.
pub fn run_line(line: &str, kv: &dyn Kv) -> String {
    match run_inner(line, kv) {
        Ok(s) => s,
        Err(e) => format!("error: {e}"),
    }
}

fn run_inner(line: &str, kv: &dyn Kv) -> Result<String> {
    let mut tokens: Vec<String> = line.split_whitespace().map(String::from).collect();
    if tokens.is_empty() {
        return Ok(String::new());
    }
    let suffix = take_infer(&mut tokens)?;
    let cmd = tokens.remove(0);
    match cmd.as_str() {
        "help" => Ok(HELP.to_string()),
        "aliases" => {
            let names: Vec<String> = match kv.get(ALIAS_INDEX)? {
                Some(j) => serde_json::from_str(&j)?,
                None => vec![],
            };
            if names.is_empty() {
                return Ok("no aliases yet. try: alias web set youtube, google --infer .com".into());
            }
            let mut out = String::new();
            for n in names {
                let hosts = load_alias(kv, &n)?.unwrap_or_default();
                out += &format!("  {n} -> {}\n", hosts.join(", "));
            }
            Ok(out.trim_end().to_string())
        }
        "alias" => {
            // alias <name> set <hosts...>
            let usage = || anyhow!("usage: alias <name> set <a, b, c> [--infer .com]");
            if tokens.len() < 3 || tokens[1] != "set" {
                return Err(usage());
            }
            let name = tokens[0].clone();
            if !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
                return Err(anyhow!("alias names may only contain letters, digits, - and _"));
            }
            let hosts = split_hosts(&tokens[2..], suffix.as_deref());
            if hosts.is_empty() {
                return Err(usage());
            }
            kv.set(&format!("{NS}alias/{name}"), &serde_json::to_string(&hosts)?)?;
            let mut names: Vec<String> = match kv.get(ALIAS_INDEX)? {
                Some(j) => serde_json::from_str(&j)?,
                None => vec![],
            };
            if !names.contains(&name) {
                names.push(name.clone());
                kv.set(ALIAS_INDEX, &serde_json::to_string(&names)?)?;
            }
            Ok(format!("networkspace alias {name} successfully set!\n  -> {}", hosts.join(", ")))
        }
        "ping" => {
            if tokens.is_empty() {
                return Err(anyhow!("usage: ping <alias | a, b, c> [--infer .com]"));
            }
            let (label, hosts) = if tokens.len() == 1 && !tokens[0].contains(',') {
                match load_alias(kv, &tokens[0])? {
                    Some(h) => (tokens[0].clone(), h),
                    None => (tokens[0].clone(), split_hosts(&tokens, suffix.as_deref())),
                }
            } else {
                ("hosts".to_string(), split_hosts(&tokens, suffix.as_deref()))
            };
            let results = ping_all(&hosts, Duration::from_secs(3));
            let w = results.iter().map(|r| r.host.len()).max().unwrap_or(0);
            let mut out = format!("ping {label} ({} hosts):\n", results.len());
            for r in results {
                match r.outcome {
                    Ok(d) => out += &format!("  {:<w$}  {:>6.0} ms\n", r.host, d.as_secs_f64() * 1000.0),
                    Err(e) => out += &format!("  {:<w$}  FAILED  {e}\n", r.host),
                }
            }
            Ok(out.trim_end().to_string())
        }
        other => Err(anyhow!("unknown command '{other}'. try: help")),
    }
}

fn load_alias(kv: &dyn Kv, name: &str) -> Result<Option<Vec<String>>> {
    Ok(match kv.get(&format!("{NS}alias/{name}"))? {
        Some(j) => Some(serde_json::from_str(&j)?),
        None => None,
    })
}

// ---------------------------------------------------------------- shell side

/// Client half: sends command lines to the plugin process and waits for output.
pub struct Shell {
    client: Client,
    session: String,
    next_id: u64,
}

impl Shell {
    pub fn connect(hub: &str) -> Result<Self> {
        let client = Client::connect(hub, "ns-shell")?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.subsec_nanos();
        let session = format!("{}-{nanos}", std::process::id());
        client.handle().subscribe(&plugin::out_key("networkspace", &session))?;
        Ok(Self { client, session, next_id: 0 })
    }

    pub fn run(&mut self, line: &str, timeout: Duration) -> Result<String> {
        self.next_id += 1;
        let id = self.next_id;
        while self.client.events.try_recv().is_ok() {} // drop stale pushes
        let cmd_key = plugin::cmd_key("networkspace", &self.session);
        let out_key = plugin::out_key("networkspace", &self.session);
        self.client.handle().set(
            &cmd_key,
            Payload::json(&json!({"id": id, "line": line})),
            None,
        )?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.client.events.recv_timeout(left) {
                Ok(ServerMsg::Changed { key, value, .. }) if key == out_key => {
                    if let Some(v) = value.as_json() {
                        if v["id"].as_u64() == Some(id) {
                            return Ok(v["text"].as_str().unwrap_or("").to_string());
                        }
                    }
                }
                Ok(_) => continue,
                Err(_) => return Err(anyhow!("networkspace plugin did not answer (is it running?)")),
            }
        }
    }
}

/// In-memory `Kv` for tests and offline use.
#[derive(Default)]
pub struct MemKv(pub std::sync::Mutex<HashMap<String, String>>);
impl Kv for MemKv {
    fn get(&self, k: &str) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(k).cloned())
    }
    fn set(&self, k: &str, v: &str) -> Result<()> {
        self.0.lock().unwrap().insert(k.into(), v.into());
        Ok(())
    }
}
