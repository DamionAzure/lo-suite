//! # Stolo
//!
//! A tiny persistent key-value store shaped like the browser's `localStorage`: string keys, string
//! values, insertion order kept, one **area** per name (a game, a site, a profile). No dependencies,
//! no async, no global state.
//!
//! ```
//! let stolo = stolo::Stolo::memory();            // or Stolo::open("/some/dir")
//! let saves = stolo.area("my-game");
//! saves.set("slot0", "{\"hp\":10}").unwrap();
//! assert_eq!(saves.get("slot0").as_deref(), Some("{\"hp\":10}"));
//! ```
//!
//! On disk each area is one file, `<dir>/<name>.stolo`, rewritten atomically (write a temp file,
//! then rename) after every change, so a crash never leaves half a save. A file that can't be read
//! is moved aside as `.bad` and the area starts empty, rather than failing the program.
//!
//! Handles are cheap to clone and `Send + Sync`; all handles to one area share the same data.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const MAGIC: &[u8; 8] = b"STOLO1\n\0";
/// Default size limit of one area (keys + values), like a browser's ~5 MB.
pub const DEFAULT_QUOTA: usize = 16 << 20;

/// Why a write failed.
#[derive(Debug)]
pub enum Error {
    /// The area would grow past its quota (`bytes` is what it would have been).
    Quota { bytes: usize, limit: usize },
    /// The file could not be written. The in-memory value is rolled back.
    Io(std::io::Error),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Quota { bytes, limit } => write!(f, "storage quota exceeded ({bytes} > {limit} bytes)"),
            Error::Io(e) => write!(f, "storage write failed: {e}"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Default)]
struct AreaData {
    /// Entries in insertion order (what `key(i)` indexes).
    entries: Vec<(String, String)>,
    index: HashMap<String, usize>,
    bytes: usize,
}

impl AreaData {
    fn from_entries(entries: Vec<(String, String)>) -> Self {
        let mut a = AreaData::default();
        for (k, v) in entries {
            a.put(k, v);
        }
        a
    }
    fn get(&self, k: &str) -> Option<&String> {
        self.index.get(k).map(|&i| &self.entries[i].1)
    }
    /// Returns the previous value.
    fn put(&mut self, k: String, v: String) -> Option<String> {
        match self.index.get(&k) {
            Some(&i) => {
                let old = std::mem::replace(&mut self.entries[i].1, v);
                self.bytes = self.bytes - old.len() + self.entries[i].1.len();
                Some(old)
            }
            None => {
                self.bytes += k.len() + v.len();
                self.index.insert(k.clone(), self.entries.len());
                self.entries.push((k, v));
                None
            }
        }
    }
    fn take(&mut self, k: &str) -> Option<(usize, String, String)> {
        let i = self.index.remove(k)?;
        let (key, val) = self.entries.remove(i);
        self.bytes -= key.len() + val.len();
        for j in self.index.values_mut() {
            if *j > i {
                *j -= 1;
            }
        }
        Some((i, key, val))
    }
}

struct AreaInner {
    path: Option<PathBuf>,
    quota: usize,
    data: AreaData,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A set of named areas, in a directory or in memory.
#[derive(Clone)]
pub struct Stolo {
    dir: Option<PathBuf>,
    quota: usize,
    areas: Arc<Mutex<HashMap<String, Area>>>,
}

impl Stolo {
    /// Areas that live only as long as the process.
    pub fn memory() -> Stolo {
        Stolo { dir: None, quota: DEFAULT_QUOTA, areas: Default::default() }
    }

    /// Areas stored as files in `dir` (created when first written).
    pub fn open(dir: impl Into<PathBuf>) -> Stolo {
        Stolo { dir: Some(dir.into()), quota: DEFAULT_QUOTA, areas: Default::default() }
    }

    /// The per-user data folder for `app`: `$XDG_DATA_HOME/<app>`, `~/.local/share/<app>`,
    /// `%APPDATA%\<app>` or `~/Library/Application Support/<app>`, falling back to `./.<app>`.
    pub fn default_dir(app: &str) -> PathBuf {
        let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(x) = env("XDG_DATA_HOME") {
            return x.join(app);
        }
        if let Some(a) = env("APPDATA") {
            return a.join(app);
        }
        if let Some(h) = env("HOME") {
            return if cfg!(target_os = "macos") { h.join("Library/Application Support").join(app) } else { h.join(".local/share").join(app) };
        }
        PathBuf::from(format!(".{app}"))
    }

    /// Sets the size limit for areas opened after this call.
    pub fn with_quota(mut self, bytes: usize) -> Stolo {
        self.quota = bytes;
        self
    }

    /// The area called `name` (loading it from disk the first time). Names may hold any characters;
    /// they are made file-safe on disk.
    pub fn area(&self, name: &str) -> Area {
        let mut areas = lock(&self.areas);
        if let Some(a) = areas.get(name) {
            return a.clone();
        }
        let path = self.dir.as_ref().map(|d| d.join(format!("{}.stolo", file_name(name))));
        let data = path.as_deref().map(load).unwrap_or_default();
        let a = Area { inner: Arc::new(Mutex::new(AreaInner { path, quota: self.quota, data })) };
        areas.insert(name.to_string(), a.clone());
        a
    }

    /// Names of areas that exist on disk (the sanitised file names).
    pub fn saved_areas(&self) -> Vec<String> {
        let Some(d) = &self.dir else { return Vec::new() };
        let mut v: Vec<String> = std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".stolo").map(str::to_string))
            .collect();
        v.sort();
        v
    }
}

/// One named set of key/value pairs. Cheap to clone; clones share data.
#[derive(Clone)]
pub struct Area {
    inner: Arc<Mutex<AreaInner>>,
}

impl Area {
    /// An area with no file behind it.
    pub fn memory() -> Area {
        Stolo::memory().area("")
    }

    pub fn get(&self, key: &str) -> Option<String> {
        lock(&self.inner).data.get(key).cloned()
    }

    /// Stores `value`, replacing any old one (which keeps its position). The file is updated before
    /// this returns; on error nothing has changed.
    pub fn set(&self, key: &str, value: &str) -> Result<(), Error> {
        let mut g = lock(&self.inner);
        let old_len = g.data.get(key).map_or(0, |v| v.len());
        let new_bytes = if g.data.index.contains_key(key) { g.data.bytes - old_len + value.len() } else { g.data.bytes + key.len() + value.len() };
        if new_bytes > g.quota {
            return Err(Error::Quota { bytes: new_bytes, limit: g.quota });
        }
        let prev = g.data.put(key.to_string(), value.to_string());
        if let Err(e) = save(&g) {
            match prev {
                Some(p) => {
                    g.data.put(key.to_string(), p);
                }
                None => {
                    g.data.take(key);
                }
            }
            return Err(Error::Io(e));
        }
        Ok(())
    }

    /// Removes a key; returns whether it existed.
    pub fn remove(&self, key: &str) -> bool {
        let mut g = lock(&self.inner);
        let Some((i, k, v)) = g.data.take(key) else { return false };
        if save(&g).is_err() {
            // keep memory and disk in step: put it back where it was
            g.data.entries.insert(i, (k.clone(), v));
            g.data.bytes += k.len() + g.data.entries[i].1.len();
            let rebuilt = std::mem::take(&mut g.data.entries);
            g.data = AreaData::from_entries(rebuilt);
            return false;
        }
        true
    }

    /// Removes everything.
    pub fn clear(&self) {
        let mut g = lock(&self.inner);
        if g.data.entries.is_empty() {
            return;
        }
        g.data = AreaData::default();
        let _ = save(&g);
    }

    pub fn len(&self) -> usize {
        lock(&self.inner).data.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The `i`-th key in insertion order.
    pub fn key(&self, i: usize) -> Option<String> {
        lock(&self.inner).data.entries.get(i).map(|e| e.0.clone())
    }
    pub fn keys(&self) -> Vec<String> {
        lock(&self.inner).data.entries.iter().map(|e| e.0.clone()).collect()
    }
    /// Bytes used (keys + values).
    pub fn size(&self) -> usize {
        lock(&self.inner).data.bytes
    }
    /// The file behind this area, if any.
    pub fn path(&self) -> Option<PathBuf> {
        lock(&self.inner).path.clone()
    }
}

fn file_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    if s.is_empty() || s.starts_with('.') {
        s.insert(0, '_');
    }
    // different names that sanitise alike must not collide
    if s != name {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in name.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        s.push_str(&format!("-{:08x}", h as u32));
    }
    s.truncate(120);
    s
}

fn encode(d: &AreaData) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.bytes + 16 + d.entries.len() * 8);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(d.entries.len() as u32).to_le_bytes());
    for (k, v) in &d.entries {
        out.extend_from_slice(&(k.len() as u32).to_le_bytes());
        out.extend_from_slice(&(v.len() as u32).to_le_bytes());
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(v.as_bytes());
    }
    out
}

fn decode(b: &[u8]) -> Option<Vec<(String, String)>> {
    let rest = b.strip_prefix(&MAGIC[..])?;
    let n = u32::from_le_bytes(rest.get(..4)?.try_into().ok()?) as usize;
    let mut p = 4;
    let mut v = Vec::new();
    for _ in 0..n {
        let kl = u32::from_le_bytes(rest.get(p..p + 4)?.try_into().ok()?) as usize;
        let vl = u32::from_le_bytes(rest.get(p + 4..p + 8)?.try_into().ok()?) as usize;
        p += 8;
        let k = std::str::from_utf8(rest.get(p..p.checked_add(kl)?)?).ok()?;
        p += kl;
        let val = std::str::from_utf8(rest.get(p..p.checked_add(vl)?)?).ok()?;
        p += vl;
        v.push((k.to_string(), val.to_string()));
    }
    (p == rest.len()).then_some(v)
}

fn load(path: &Path) -> AreaData {
    let Ok(bytes) = std::fs::read(path) else { return AreaData::default() };
    match decode(&bytes) {
        Some(e) => AreaData::from_entries(e),
        None => {
            let _ = std::fs::rename(path, path.with_extension("stolo.bad"));
            AreaData::default()
        }
    }
}

fn save(g: &AreaInner) -> std::io::Result<()> {
    let Some(path) = &g.path else { return Ok(()) };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("stolo.tmp");
    std::fs::write(&tmp, encode(&g.data))?;
    std::fs::rename(&tmp, path)
}

// ---- JSON import/export -----------------------------------------------------------------
//
// A flat JSON object of strings (`{"key":"value"}`), which is how a page's whole localStorage is
// usually handed around. Only that shape is understood.

impl Area {
    /// The whole area as a JSON object of strings, in insertion order.
    pub fn to_json(&self) -> String {
        let g = lock(&self.inner);
        let mut out = String::from("{");
        for (i, (k, v)) in g.data.entries.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            json_string(k, &mut out);
            out.push(':');
            json_string(v, &mut out);
        }
        out.push('}');
        out
    }

    /// Replaces the area's contents with a JSON object of strings, as one write. Keys that stay keep
    /// their order. On a parse error, a quota error or a write error nothing changes.
    pub fn replace_from_json(&self, json: &str) -> Result<(), Error> {
        let entries = parse_json_object(json).ok_or_else(|| Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, "not a JSON object of strings")))?;
        let mut g = lock(&self.inner);
        let new = AreaData::from_entries(entries);
        if new.bytes > g.quota {
            return Err(Error::Quota { bytes: new.bytes, limit: g.quota });
        }
        let old = std::mem::replace(&mut g.data, new);
        if let Err(e) = save(&g) {
            g.data = old;
            return Err(Error::Io(e));
        }
        Ok(())
    }
}

fn json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn parse_json_object(s: &str) -> Option<Vec<(String, String)>> {
    let mut it = s.chars().peekable();
    fn ws(it: &mut std::iter::Peekable<std::str::Chars<'_>>) {
        while it.next_if(|c| c.is_whitespace()).is_some() {}
    }
    fn string(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
        if it.next()? != '"' {
            return None;
        }
        let mut out = String::new();
        let mut pending_high: Option<u32> = None;
        loop {
            let c = it.next()?;
            if c != '\\' && pending_high.is_some() {
                return None;
            }
            match c {
                '"' => return pending_high.is_none().then_some(out),
                '\\' => {
                    let e = it.next()?;
                    if e != 'u' && pending_high.is_some() {
                        return None;
                    }
                    match e {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'u' => {
                            let mut n = 0u32;
                            for _ in 0..4 {
                                n = n * 16 + it.next()?.to_digit(16)?;
                            }
                            match (pending_high.take(), n) {
                                (Some(h), 0xDC00..=0xDFFF) => out.push(char::from_u32(0x10000 + ((h - 0xD800) << 10) + (n - 0xDC00))?),
                                (Some(_), _) => return None,
                                (None, 0xD800..=0xDBFF) => pending_high = Some(n),
                                (None, 0xDC00..=0xDFFF) => return None,
                                (None, n) => out.push(char::from_u32(n)?),
                            }
                        }
                        _ => return None,
                    }
                }
                c => out.push(c),
            }
        }
    }
    ws(&mut it);
    if it.next()? != '{' {
        return None;
    }
    let mut v = Vec::new();
    ws(&mut it);
    if it.next_if_eq(&'}').is_some() {
        ws(&mut it);
        return it.next().is_none().then_some(v);
    }
    loop {
        ws(&mut it);
        let k = string(&mut it)?;
        ws(&mut it);
        if it.next()? != ':' {
            return None;
        }
        ws(&mut it);
        let val = string(&mut it)?;
        v.push((k, val));
        ws(&mut it);
        match it.next()? {
            ',' => {}
            '}' => break,
            _ => return None,
        }
    }
    ws(&mut it);
    it.next().is_none().then_some(v)
}
