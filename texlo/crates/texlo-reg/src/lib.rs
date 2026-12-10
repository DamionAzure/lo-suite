//! texlo-reg: the registry. Revisioned key/value storage kept as plain files.
//!
//! Layout: the key hierarchy *is* the folder tree.
//!
//! ```text
//! key  x/<plugin>/<a>/<b>      ->   <data>/<plugin>/<a>/<b>.txv
//! key  x/p/sessions/7/state    ->   <data>/p/sessions/7/state.txv     (one file per session)
//! ```
//! * Everything under `x/<plugin>/` is saved, in that plugin's own folder.
//! * Anything under `x/<plugin>/live/`, and anything outside `x/`, lives in memory only and
//!   never touches the disk (live clocks, command traffic, the plugin registry).
//! * Values are opaque bytes tagged with a [`Codec`]; the registry never parses them.
//!
//! File names are an escaped form of the key (`a-z 0-9 _ -` kept, every other byte as `%xx`), so a
//! key can never point outside the data folder, and keys that differ only by case cannot collide
//! on case-insensitive file systems. Writes are atomic (temp file + rename).
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// How to interpret a value's bytes. Stored as one byte on the wire and on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Codec {
    Raw = 0,
    Json = 1,
    Utf8 = 2,
}

impl Codec {
    pub fn from_u8(n: u8) -> Option<Self> {
        match n {
            0 => Some(Codec::Raw),
            1 => Some(Codec::Json),
            2 => Some(Codec::Utf8),
            _ => None,
        }
    }
    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub value: Vec<u8>,
    pub codec: Codec,
    pub rev: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetOutcome {
    Ok { rev: u64 },
    Conflict { current_rev: u64 },
}

const MAGIC: &[u8; 4] = b"TXV1";
const HEADER: usize = 4 + 1 + 8; // magic, codec, rev (little-endian)
/// Bytes a saved key's file adds to its value (magic, codec, revision).
pub const FILE_HEADER: u64 = HEADER as u64;
const EXT: &str = "txv";
const MAX_REL_PATH: usize = 200; // stays well inside Windows' 260-character limit

/// One key as seen by `Store::list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct KeyInfo {
    pub key: String,
    /// Length of the value in bytes.
    pub size: u64,
    pub codec: Codec,
    pub rev: u64,
    /// Saved data (`x/<plugin>/…`, kept as files), as opposed to memory-only keys.
    pub saved: bool,
}

/// What one plugin's saved data costs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct PluginUsage {
    pub name: String,
    /// Saved keys (one file each).
    pub keys: u64,
    /// File sizes added up: values plus a 13-byte header per key.
    pub bytes: u64,
    /// Space those files take on disk (see `Usage::disk_is_estimate`).
    pub disk: u64,
}

/// How much room the data folder uses.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// The data folder, as an absolute path. `None` for an in-memory store.
    pub folder: Option<String>,
    /// `true` where the real allocated size is not available (anything but Unix): sizes on disk are
    /// then counted in 4 KB blocks.
    pub disk_is_estimate: bool,
    pub plugins: Vec<PluginUsage>,
    /// Files in the folder that are not saved keys (stray, damaged, or put there by hand).
    pub other_files: u64,
    pub other_bytes: u64,
    pub other_disk: u64,
}

impl Usage {
    pub fn total_keys(&self) -> u64 {
        self.plugins.iter().map(|p| p.keys).sum()
    }
    pub fn total_bytes(&self) -> u64 {
        self.plugins.iter().map(|p| p.bytes).sum::<u64>() + self.other_bytes
    }
    pub fn total_disk(&self) -> u64 {
        self.plugins.iter().map(|p| p.disk).sum::<u64>() + self.other_disk
    }
}

/// Disk space a file of `len` bytes takes in 4 KB blocks (used where the real figure is unavailable).
pub fn estimate_disk(len: u64) -> u64 {
    len.div_ceil(4096) * 4096
}

#[cfg(unix)]
fn disk_size(md: &fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    md.blocks() * 512
}
#[cfg(not(unix))]
fn disk_size(md: &fs::Metadata) -> u64 {
    estimate_disk(md.len())
}

pub struct Store {
    /// `None` = keep everything in memory (tests, throwaway hubs).
    dir: Option<PathBuf>,
    /// Memory-only keys (everything, when `dir` is `None`).
    volatile: HashMap<String, Entry>,
}

impl Store {
    /// Nothing is read or created until a key is saved.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self> {
        Ok(Self { dir: Some(dir.as_ref().to_path_buf()), volatile: HashMap::new() })
    }

    pub fn in_memory() -> Result<Self> {
        Ok(Self { dir: None, volatile: HashMap::new() })
    }

    pub fn data_dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    pub fn get(&self, key: &str) -> Result<Option<Entry>> {
        match self.file_for(key)? {
            Some(path) => read_entry(&path),
            None => Ok(self.volatile.get(key).cloned()),
        }
    }

    pub fn set(&mut self, key: &str, value: &[u8], codec: Codec, expected: Option<u64>) -> Result<SetOutcome> {
        let current = self.get(key)?.map(|e| e.rev).unwrap_or(0);
        if let Some(e) = expected {
            if e != current {
                return Ok(SetOutcome::Conflict { current_rev: current });
            }
        }
        let entry = Entry { value: value.to_vec(), codec, rev: current + 1 };
        match self.file_for(key)? {
            Some(path) => write_atomic(&path, &entry).with_context(|| format!("could not save {key}"))?,
            None => {
                self.volatile.insert(key.to_string(), entry);
            }
        }
        Ok(SetOutcome::Ok { rev: current + 1 })
    }

    /// Every key whose name starts with `prefix`, saved and memory-only, sorted by key.
    pub fn list(&self, prefix: &str) -> Result<Vec<KeyInfo>> {
        let mut out: Vec<KeyInfo> = self
            .volatile
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, e)| KeyInfo { key: k.clone(), size: e.value.len() as u64, codec: e.codec, rev: e.rev, saved: is_saved_key(k) })
            .collect();
        if let Some(dir) = &self.dir {
            // Narrow the walk to one plugin's folder when the prefix names it.
            let plugin = prefix.strip_prefix("x/").and_then(|r| r.split_once('/')).map(|(p, _)| p).filter(|p| !p.is_empty());
            let (start, mut segs) = match plugin {
                Some(p) => (dir.join(escape(p)), vec![p.to_string()]),
                None => (dir.clone(), vec![]),
            };
            walk_saved(&start, &mut segs, prefix, &mut out)?;
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(out)
    }

    /// How much room the data folder uses, per plugin, counting every file in it.
    pub fn usage(&self) -> Result<Usage> {
        let Some(dir) = &self.dir else {
            // Nothing is written, so report what saving these keys would take.
            let mut per: std::collections::BTreeMap<String, PluginUsage> = std::collections::BTreeMap::new();
            for (k, e) in self.volatile.iter().filter(|(k, _)| is_saved_key(k)) {
                let name = k.strip_prefix("x/").and_then(|r| r.split('/').next()).unwrap_or("?").to_string();
                let pu = per.entry(name.clone()).or_insert_with(|| PluginUsage { name, ..Default::default() });
                let bytes = e.value.len() as u64 + FILE_HEADER;
                (pu.keys, pu.bytes, pu.disk) = (pu.keys + 1, pu.bytes + bytes, pu.disk + estimate_disk(bytes));
            }
            return Ok(Usage { folder: None, disk_is_estimate: true, plugins: per.into_values().collect(), ..Default::default() });
        };
        let mut u = Usage {
            folder: Some(std::path::absolute(dir).unwrap_or_else(|_| dir.clone()).display().to_string()),
            disk_is_estimate: !cfg!(unix),
            ..Default::default()
        };
        let rd = match fs::read_dir(dir) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(u),
            Err(e) => return Err(anyhow!(e).context(format!("could not read {}", dir.display()))),
        };
        let mut per: std::collections::BTreeMap<String, PluginUsage> = std::collections::BTreeMap::new();
        let mut other = (0u64, 0u64, 0u64);
        for e in rd.flatten() {
            let (p, Ok(md)) = (e.path(), e.metadata()) else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            match (md.is_dir(), unescape(&name)) {
                (true, Some(plugin)) => {
                    let pu = per.entry(plugin.clone()).or_insert_with(|| PluginUsage { name: plugin, ..Default::default() });
                    tally(&p, pu, true, &mut other);
                }
                (true, None) => tally(&p, &mut PluginUsage::default(), false, &mut other),
                (false, _) if md.is_file() => {
                    other.0 += 1;
                    other.1 += md.len();
                    other.2 += disk_size(&md);
                }
                _ => {}
            }
        }
        u.plugins = per.into_values().collect();
        (u.other_files, u.other_bytes, u.other_disk) = other;
        Ok(u)
    }

    /// Delete one saved key. Memory-only keys are never deleted this way. `true` if something was removed.
    pub fn delete(&mut self, key: &str) -> Result<bool> {
        if !is_saved_key(key) {
            return Ok(false);
        }
        match self.file_for(key)? {
            Some(path) => match fs::remove_file(&path) {
                Ok(()) => {
                    self.prune_empty_folders(&path);
                    Ok(true)
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(anyhow!(e).context(format!("could not delete {key}"))),
            },
            None => Ok(self.volatile.remove(key).is_some()),
        }
    }

    /// Delete every saved key under `prefix` (memory-only keys are left alone). Returns how many.
    pub fn delete_prefix(&mut self, prefix: &str) -> Result<u64> {
        let keys: Vec<String> = self.list(prefix)?.into_iter().filter(|k| k.saved).map(|k| k.key).collect();
        let mut n = 0;
        for k in keys {
            if self.delete(&k)? {
                n += 1;
            }
        }
        Ok(n)
    }

    /// After a delete, remove folders that became empty (never the data folder itself).
    fn prune_empty_folders(&self, file: &Path) {
        let Some(root) = &self.dir else { return };
        let mut d = file.parent();
        while let Some(p) = d {
            if p == root.as_path() || fs::remove_dir(p).is_err() {
                break; // reached the data folder, or the folder still has files
            }
            d = p.parent();
        }
    }

    /// Where a key is stored on disk, or `None` if it lives in memory only.
    fn file_for(&self, key: &str) -> Result<Option<PathBuf>> {
        let Some(dir) = &self.dir else { return Ok(None) };
        Ok(relative_path(key)?.map(|rel| dir.join(rel)))
    }
}

/// `Ok` if `key` would be saved as data. Errors say why not: an invalid key, a key too long to save, or a
/// memory-only key (`x/<plugin>/live/…`, or anything outside `x/<plugin>/`).
pub fn validate_saved_key(key: &str) -> Result<()> {
    match relative_path(key)? {
        Some(_) => Ok(()),
        None => bail!("{key:?} is memory-only (live/ keys and keys outside x/<plugin>/ are never saved)"),
    }
}

/// Would this key be saved (as opposed to memory-only)? True even for an in-memory store.
fn is_saved_key(key: &str) -> bool {
    matches!(relative_path(key), Ok(Some(_)))
}

/// `x/<plugin>/<rest>` -> `<plugin>/<rest>.txv` (escaped), or `None` for memory-only keys.
fn relative_path(key: &str) -> Result<Option<PathBuf>> {
    let Some(rest) = key.strip_prefix("x/") else { return Ok(None) };
    let segs: Vec<&str> = rest.split('/').collect();
    if segs.len() < 2 || segs[1] == "live" {
        return Ok(None);
    }
    if segs.iter().any(|s| s.is_empty()) {
        bail!("invalid key {key:?}: empty path segment");
    }
    let mut rel = PathBuf::new();
    let mut len = 0;
    for (i, seg) in segs.iter().enumerate() {
        let mut name = escape(seg);
        if i + 1 == segs.len() {
            name.push('.');
            name.push_str(EXT);
        }
        len += name.len() + 1;
        rel.push(name);
    }
    if len > MAX_REL_PATH {
        bail!("key too long to save ({len} > {MAX_REL_PATH} characters of path)");
    }
    Ok(Some(rel))
}

/// Keep `a-z 0-9 _ -`; everything else (uppercase, `.`, `/`, spaces, non-ASCII...) as `%xx`.
/// Reserved Windows device names (`con`, `nul`, `com1`...) get their first letter escaped.
fn escape(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-' {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02x}"));
        }
    }
    const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];
    let is_com_lpt = (out.starts_with("com") || out.starts_with("lpt")) && out.len() == 4 && out.as_bytes()[3].is_ascii_digit();
    if RESERVED.contains(&out.as_str()) || is_com_lpt {
        let first = out.remove(0);
        out.insert_str(0, &format!("%{:02x}", first as u8));
    }
    out
}

/// The reverse of `escape`. Only names this store could have written decode; anything else is not ours.
fn unescape(name: &str) -> Option<String> {
    let b = name.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                if !hex.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
                    return None;
                }
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            c if c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-' => {
                out.push(c);
                i += 1;
            }
            _ => return None,
        }
    }
    String::from_utf8(out).ok()
}

fn walk_saved(path: &Path, segs: &mut Vec<String>, prefix: &str, out: &mut Vec<KeyInfo>) -> Result<()> {
    let rd = match fs::read_dir(path) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(anyhow!(e).context(format!("could not read {}", path.display()))),
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let p = entry.path();
        if p.is_dir() {
            if let Some(seg) = unescape(&name) {
                segs.push(seg);
                walk_saved(&p, segs, prefix, out)?;
                segs.pop();
            }
        } else if let Some(stem) = name.strip_suffix(".txv") {
            if segs.is_empty() {
                continue; // a file straight in the data folder is not a key
            }
            let Some(seg) = unescape(stem) else { continue };
            let key = format!("x/{}/{}", segs.join("/"), seg);
            if key.starts_with(prefix) {
                if let Some(info) = read_info(&p, key)? {
                    out.push(info);
                }
            }
        }
    }
    Ok(())
}

/// Add up the files under `dir`. Files that are saved keys count for the plugin; anything else is "other".
/// Symlinks are never followed, so a link cannot cause a loop or count a file twice.
fn tally(dir: &Path, plugin: &mut PluginUsage, plugin_dir: bool, other: &mut (u64, u64, u64)) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let (p, Ok(md)) = (e.path(), e.metadata()) else { continue };
        if md.is_dir() {
            tally(&p, plugin, plugin_dir, other);
        } else if md.is_file() {
            let is_key = plugin_dir
                && p.extension().is_some_and(|x| x == EXT)
                && matches!(read_info(&p, String::new()), Ok(Some(_)));
            let disk = disk_size(&md);
            if is_key {
                plugin.keys += 1;
                plugin.bytes += md.len();
                plugin.disk += disk;
            } else {
                other.0 += 1;
                other.1 += md.len();
                other.2 += disk;
            }
        }
    }
}

/// Size, codec and revision from the file header only (the value itself is not read).
fn read_info(path: &Path, key: String) -> Result<Option<KeyInfo>> {
    use std::io::Read;
    let Ok(mut f) = fs::File::open(path) else { return Ok(None) };
    let len = f.metadata()?.len();
    let mut h = [0u8; HEADER];
    if len < HEADER as u64 || f.read_exact(&mut h).is_err() || &h[..4] != MAGIC {
        return Ok(None);
    }
    let Some(codec) = Codec::from_u8(h[4]) else { return Ok(None) };
    Ok(Some(KeyInfo { key, size: len - HEADER as u64, codec, rev: u64::from_le_bytes(h[5..13].try_into().unwrap()), saved: true }))
}

fn read_entry(path: &Path) -> Result<Option<Entry>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(anyhow!(e).context(format!("could not read {}", path.display()))),
    };
    // A damaged file is treated as missing; the next write replaces it.
    if bytes.len() < HEADER || &bytes[..4] != MAGIC {
        return Ok(None);
    }
    let Some(codec) = Codec::from_u8(bytes[4]) else { return Ok(None) };
    let rev = u64::from_le_bytes(bytes[5..13].try_into().unwrap());
    Ok(Some(Entry { value: bytes[HEADER..].to_vec(), codec, rev }))
}

fn write_atomic(path: &Path, e: &Entry) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{EXT}.tmp"));
    let result = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(MAGIC)?;
        f.write_all(&[e.codec.as_u8()])?;
        f.write_all(&e.rev.to_le_bytes())?;
        f.write_all(&e.value)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn tmp(tag: &str) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("texlo-reg-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&d);
        d
    }
    fn files(dir: &Path) -> Vec<String> {
        fn walk(d: &Path, base: &Path, out: &mut Vec<String>) {
            let Ok(rd) = fs::read_dir(d) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, base, out);
                } else {
                    out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut v = vec![];
        walk(dir, dir, &mut v);
        v.sort();
        v
    }
    fn set(s: &mut Store, k: &str, v: &[u8]) -> SetOutcome {
        s.set(k, v, Codec::Raw, None).unwrap()
    }

    #[test]
    fn values_revisions_and_compare_and_swap() {
        let mut s = Store::in_memory().unwrap();
        assert_eq!(s.get("x/p/a").unwrap(), None);
        assert_eq!(set(&mut s, "x/p/a", b"one"), SetOutcome::Ok { rev: 1 });
        assert_eq!(set(&mut s, "x/p/a", b"two"), SetOutcome::Ok { rev: 2 });
        assert_eq!(s.set("x/p/a", b"x", Codec::Raw, Some(1)).unwrap(), SetOutcome::Conflict { current_rev: 2 });
        assert_eq!(s.set("x/p/a", b"three", Codec::Json, Some(2)).unwrap(), SetOutcome::Ok { rev: 3 });
        assert_eq!(s.set("x/p/new", b"v", Codec::Utf8, Some(0)).unwrap(), SetOutcome::Ok { rev: 1 }, "Some(0) = must not exist");
        let e = s.get("x/p/a").unwrap().unwrap();
        assert_eq!((e.value, e.codec, e.rev), (b"three".to_vec(), Codec::Json, 3));
    }

    #[test]
    fn saved_values_survive_a_restart_with_their_revisions() {
        let dir = tmp("restart");
        {
            let mut s = Store::open(&dir).unwrap();
            set(&mut s, "x/networkspace/alias/web", b"[\"a.com\"]");
            s.set("x/networkspace/alias/web", b"[\"b.com\"]", Codec::Json, Some(1)).unwrap();
        }
        let s = Store::open(&dir).unwrap();
        let e = s.get("x/networkspace/alias/web").unwrap().unwrap();
        assert_eq!((e.value.as_slice(), e.codec, e.rev), (&b"[\"b.com\"]"[..], Codec::Json, 2));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_plugin_gets_a_folder_and_each_session_its_own_files() {
        let dir = tmp("layout");
        let mut s = Store::open(&dir).unwrap();
        set(&mut s, "x/networkspace/alias/web", b"1");
        set(&mut s, "x/planner/sessions/7/state", b"2");
        set(&mut s, "x/planner/sessions/8/state", b"3");
        set(&mut s, "x/planner/sessions/8/notes", b"4");
        assert_eq!(
            files(&dir),
            vec![
                "networkspace/alias/web.txv",
                "planner/sessions/7/state.txv",
                "planner/sessions/8/notes.txv",
                "planner/sessions/8/state.txv",
            ]
        );
        // dropping one session is deleting one folder
        fs::remove_dir_all(dir.join("planner/sessions/7")).unwrap();
        assert_eq!(s.get("x/planner/sessions/7/state").unwrap(), None);
        assert!(s.get("x/planner/sessions/8/state").unwrap().is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_and_unowned_keys_never_touch_the_disk() {
        let dir = tmp("live");
        let mut s = Store::open(&dir).unwrap();
        for k in ["x/p/live/info", "x/p/live/cmd/1-2", "x/p/live/out/1-2", "texlo/plugins", "planner/session", "x/p"] {
            assert_eq!(set(&mut s, k, b"v"), SetOutcome::Ok { rev: 1 }, "{k}");
            assert_eq!(set(&mut s, k, b"w"), SetOutcome::Ok { rev: 2 }, "{k} keeps revisions in memory");
            assert_eq!(s.get(k).unwrap().unwrap().value, b"w");
        }
        assert!(!dir.exists(), "nothing may be created for memory-only keys");
    }

    #[test]
    fn a_key_can_be_both_a_value_and_a_folder() {
        let dir = tmp("both");
        let mut s = Store::open(&dir).unwrap();
        set(&mut s, "x/p/a", b"file");
        set(&mut s, "x/p/a/b", b"nested");
        assert_eq!(s.get("x/p/a").unwrap().unwrap().value, b"file");
        assert_eq!(s.get("x/p/a/b").unwrap().unwrap().value, b"nested");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hostile_keys_cannot_escape_the_data_folder() {
        let root = tmp("escape");
        let dir = root.join("data");
        let mut s = Store::open(&dir).unwrap();
        let keys = ["x/p/../../evil", "x/p/..", "x/p/a\\..\\..\\evil", "x/p/C:/evil", "x/../etc/passwd", "x/p/%2e%2e/x", "x/p/a\0b", "x/p/é/😀"];
        for k in keys {
            let r = s.set(k, b"pwned", Codec::Raw, None);
            assert!(r.is_ok() || r.is_err()); // either is fine; what matters is where files land
        }
        // every file written is inside <root>/data, and nothing exists beside it
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "only the data folder may exist");
        for f in files(&dir) {
            assert!(!f.contains(".."), "{f}");
        }
        // and nothing named evil/passwd anywhere above
        assert!(!root.join("evil").exists() && !root.join("etc").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn keys_that_differ_only_by_case_or_look_like_device_names_are_safe_on_every_os() {
        let dir = tmp("names");
        let mut s = Store::open(&dir).unwrap();
        set(&mut s, "x/p/Web", b"upper");
        set(&mut s, "x/p/web", b"lower");
        set(&mut s, "x/p/con", b"device");
        set(&mut s, "x/p/COM1", b"device2");
        set(&mut s, "x/p/a.b", b"dot");
        assert_eq!(s.get("x/p/Web").unwrap().unwrap().value, b"upper");
        assert_eq!(s.get("x/p/web").unwrap().unwrap().value, b"lower");
        for f in files(&dir) {
            let name = f.rsplit('/').next().unwrap();
            assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_-%.".contains(c)), "{f}");
            assert!(!["con.txv", "com1.txv"].contains(&name), "{f} is a reserved Windows name");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_segments_and_overlong_keys_are_refused_not_mangled() {
        let dir = tmp("refuse");
        let mut s = Store::open(&dir).unwrap();
        assert!(s.set("x/p//a", b"v", Codec::Raw, None).is_err());
        assert!(s.set("x/p/a/", b"v", Codec::Raw, None).is_err());
        let long = format!("x/p/{}", "a".repeat(300));
        let e = s.set(&long, b"v", Codec::Raw, None).unwrap_err().to_string();
        assert!(e.contains("too long"), "{e}");
        assert_eq!(set(&mut s, "x/p/fine", b"v"), SetOutcome::Ok { rev: 1 });
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_reads_as_missing_and_is_replaced_by_the_next_write() {
        let dir = tmp("damaged");
        let mut s = Store::open(&dir).unwrap();
        set(&mut s, "x/p/a", b"good");
        let path = dir.join("p/a.txv");
        fs::write(&path, b"garbage").unwrap();
        assert_eq!(s.get("x/p/a").unwrap(), None);
        assert_eq!(set(&mut s, "x/p/a", b"again"), SetOutcome::Ok { rev: 1 });
        assert_eq!(s.get("x/p/a").unwrap().unwrap().value, b"again");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn binary_values_round_trip_and_no_temp_files_are_left_behind() {
        let dir = tmp("binary");
        let mut s = Store::open(&dir).unwrap();
        let blob: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
        s.set("x/p/blob", &blob, Codec::Raw, None).unwrap();
        s.set("x/p/empty", b"", Codec::Utf8, None).unwrap();
        assert_eq!(s.get("x/p/blob").unwrap().unwrap().value, blob);
        let e = s.get("x/p/empty").unwrap().unwrap();
        assert_eq!((e.value.len(), e.codec), (0, Codec::Utf8));
        assert!(files(&dir).iter().all(|f| f.ends_with(".txv")), "{:?}", files(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_shows_saved_and_memory_only_keys_with_sizes() {
        let dir = tmp("list");
        let mut s = Store::open(&dir).unwrap();
        set(&mut s, "x/notes/alias/web", b"12345");
        s.set("x/notes/aliases", b"[]", Codec::Json, None).unwrap();
        set(&mut s, "x/notes/sessions/7/state", b"abc");
        set(&mut s, "x/notes/live/info", b"running");
        set(&mut s, "x/other/k", b"x");
        set(&mut s, "texlo/plugins", b"[]");
        let key = |l: &[KeyInfo]| l.iter().map(|k| k.key.as_str()).collect::<Vec<_>>().join(" ");

        let notes = s.list("x/notes/").unwrap();
        assert_eq!(key(&notes), "x/notes/alias/web x/notes/aliases x/notes/live/info x/notes/sessions/7/state");
        let web = &notes[0];
        assert_eq!((web.size, web.codec, web.rev, web.saved), (5, Codec::Raw, 1, true));
        assert_eq!(notes[1].codec, Codec::Json);
        assert!(!notes[2].saved, "live keys are listed but not saved");
        // narrower and wider prefixes
        assert_eq!(key(&s.list("x/notes/sessions/").unwrap()), "x/notes/sessions/7/state");
        assert_eq!(key(&s.list("x/not").unwrap()), "x/notes/alias/web x/notes/aliases x/notes/live/info x/notes/sessions/7/state");
        assert_eq!(key(&s.list("x/").unwrap()), "x/notes/alias/web x/notes/aliases x/notes/live/info x/notes/sessions/7/state x/other/k");
        assert!(s.list("x/nothing/").unwrap().is_empty());
        // a second Store over the same folder sees the saved keys but not the memory-only ones
        let again = Store::open(&dir).unwrap().list("x/notes/").unwrap();
        assert_eq!(key(&again), "x/notes/alias/web x/notes/aliases x/notes/sessions/7/state");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keys_with_odd_characters_list_under_their_real_names() {
        let dir = tmp("oddlist");
        let mut s = Store::open(&dir).unwrap();
        for k in ["x/p/Web Site", "x/p/é/😀", "x/p/a.b", "x/Mixed/Case"] {
            set(&mut s, k, b"v");
        }
        let got: Vec<String> = Store::open(&dir).unwrap().list("x/").unwrap().into_iter().map(|k| k.key).collect();
        assert_eq!(got, vec!["x/Mixed/Case", "x/p/Web Site", "x/p/a.b", "x/p/é/😀"]);
        // foreign files in the data folder are ignored, never misread as keys
        fs::write(dir.join("p/readme.txt"), b"hi").unwrap();
        fs::write(dir.join("p/Strange.txv"), b"x").unwrap();
        fs::write(dir.join("stray.txv"), b"x").unwrap();
        fs::write(dir.join("p/a.txv.tmp"), b"x").unwrap();
        assert_eq!(Store::open(&dir).unwrap().list("x/").unwrap().len(), 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_removes_saved_keys_prunes_empty_folders_and_spares_memory_only_keys() {
        let dir = tmp("delete");
        let mut s = Store::open(&dir).unwrap();
        set(&mut s, "x/p/a/b/c", b"1");
        set(&mut s, "x/p/keep", b"2");
        set(&mut s, "x/p/live/info", b"live");
        assert!(s.delete("x/p/a/b/c").unwrap());
        assert!(!dir.join("p/a").exists(), "the now-empty folders are removed");
        assert!(dir.join("p/keep.txv").exists());
        assert!(!s.delete("x/p/a/b/c").unwrap(), "already gone");
        assert!(!s.delete("x/p/live/info").unwrap(), "memory-only keys are never deleted this way");
        assert!(s.get("x/p/live/info").unwrap().is_some());
        assert!(!s.delete("planner/session").unwrap());
        assert!(!s.delete("x/p//bad").unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn delete_prefix_clears_one_plugin_and_nothing_else() {
        let dir = tmp("clear");
        let mut s = Store::open(&dir).unwrap();
        for k in ["x/p/a", "x/p/sessions/1/s", "x/p/sessions/2/s", "x/q/a"] {
            set(&mut s, k, b"v");
        }
        set(&mut s, "x/p/live/info", b"live");
        assert_eq!(s.delete_prefix("x/p/").unwrap(), 3);
        assert!(!dir.join("p").exists(), "the plugin's folder is gone");
        assert!(dir.join("q/a.txv").exists(), "other plugins are untouched");
        assert!(s.get("x/p/live/info").unwrap().is_some(), "live state survives a clear");
        assert_eq!(s.delete_prefix("x/p/").unwrap(), 0);
        assert!(dir.exists(), "the data folder itself is never removed");
        // the same rules hold for an in-memory store
        let mut m = Store::in_memory().unwrap();
        set(&mut m, "x/p/a", b"1");
        set(&mut m, "x/p/live/i", b"2");
        assert_eq!(m.delete_prefix("x/p/").unwrap(), 1);
        assert!(m.get("x/p/live/i").unwrap().is_some() && m.get("x/p/a").unwrap().is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_saved_key_says_why_a_key_is_not_saved_data() {
        assert!(validate_saved_key("x/p/a/b").is_ok());
        assert!(validate_saved_key("x/p/live/info").unwrap_err().to_string().contains("memory-only"));
        assert!(validate_saved_key("planner/session").unwrap_err().to_string().contains("memory-only"));
        assert!(validate_saved_key("x/p//a").unwrap_err().to_string().contains("empty path segment"));
        assert!(validate_saved_key(&format!("x/p/{}", "a".repeat(300))).unwrap_err().to_string().contains("too long"));
    }

    #[test]
    fn escape_and_unescape_are_inverses_for_anything() {
        for seg in ["web", "Web", "a b", "a.b", "é", "😀", "a/b", "%", "%41", "con", "COM1", "\\..\\", "0", "-_"] {
            let e = escape(seg);
            assert_eq!(unescape(&e).as_deref(), Some(seg), "{seg:?} -> {e:?}");
        }
        for foreign in ["Upper", "a.b", "a b", "%zz", "%4", "%", "é"] {
            assert_eq!(unescape(foreign), None, "{foreign:?}");
        }
    }

    #[test]
    fn disk_estimates_round_up_to_whole_blocks() {
        assert_eq!([0, 1, 4095, 4096, 4097, 10_000].map(estimate_disk), [0, 4096, 4096, 4096, 8192, 12_288]);
    }

    #[test]
    fn usage_counts_every_file_per_plugin_and_separates_what_is_not_plugin_data() {
        let dir = tmp("usage");
        let mut s = Store::open(&dir).unwrap();
        assert_eq!(s.usage().unwrap().folder.is_some(), true);
        assert_eq!(s.usage().unwrap().plugins, vec![], "a folder that does not exist yet is just empty");
        set(&mut s, "x/big/blob", &vec![7u8; 10_000]);
        set(&mut s, "x/big/sessions/1/s", b"12345");
        set(&mut s, "x/big/sessions/2/s", b"123");
        set(&mut s, "x/small/k", b"v");
        set(&mut s, "x/live-only/live/info", b"not on disk");
        set(&mut s, "x/Mixed Case/k", b"v");

        let u = s.usage().unwrap();
        let by = |n: &str| u.plugins.iter().find(|p| p.name == n).cloned().unwrap_or_else(|| panic!("{n} in {u:?}"));
        assert_eq!((by("big").keys, by("big").bytes), (3, 3 * 13 + 10_000 + 5 + 3), "13-byte header per key plus the values");
        assert_eq!((by("small").keys, by("small").bytes), (1, 14));
        assert_eq!(by("Mixed Case").keys, 1, "escaped folder names are shown under their real name");
        assert!(u.plugins.iter().all(|p| p.name != "live-only"), "memory-only keys use no disk");
        assert_eq!((u.other_files, u.other_bytes), (0, 0));
        assert_eq!(u.total_keys(), 5);
        assert!(by("big").disk > 0 && u.total_disk() >= by("big").disk);

        // anything else in the folder is counted as "other", never hidden and never misread as a key
        fs::write(dir.join("big/notes.txt"), b"hand written").unwrap();
        fs::write(dir.join("big/damaged.txv"), b"garbage").unwrap();
        fs::write(dir.join("big/blob.txv.tmp"), b"leftover").unwrap();
        fs::write(dir.join("stray-at-top.txv"), b"x").unwrap();
        fs::create_dir_all(dir.join("Not-Ours")).unwrap();
        fs::write(dir.join("Not-Ours/file"), b"foreign").unwrap();
        let u = s.usage().unwrap();
        assert_eq!(by_name(&u, "big").keys, 3, "damaged and stray files are not keys");
        assert_eq!((u.other_files, u.other_bytes), (5, 12 + 7 + 8 + 1 + 7));
        assert_eq!(u.total_bytes(), 3 * 13 + 10_000 + 8 + 14 + 14 + (12 + 7 + 8 + 1 + 7));
        let _ = fs::remove_dir_all(&dir);
    }

    fn by_name(u: &Usage, n: &str) -> PluginUsage {
        u.plugins.iter().find(|p| p.name == n).cloned().unwrap()
    }

    #[test]
    fn an_in_memory_store_reports_what_saving_would_take_and_ignores_memory_only_keys() {
        let mut m = Store::in_memory().unwrap();
        set(&mut m, "x/p/a", b"12345");
        set(&mut m, "x/p/b", b"1");
        set(&mut m, "x/p/live/info", b"memory only");
        set(&mut m, "texlo/plugins", b"[]");
        let u = m.usage().unwrap();
        assert_eq!((u.folder.clone(), u.disk_is_estimate, u.other_files), (None, true, 0));
        assert_eq!(u.plugins, vec![PluginUsage { name: "p".into(), keys: 2, bytes: 18 + 14, disk: 8192 }]);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let dir = tmp("symlink");
        let mut s = Store::open(&dir).unwrap();
        set(&mut s, "x/p/a", b"value");
        std::os::unix::fs::symlink(&dir, dir.join("p/loop")).unwrap(); // would recurse forever if followed
        std::os::unix::fs::symlink(dir.join("p/a.txv"), dir.join("p/link.txv")).unwrap(); // would count twice
        let u = s.usage().unwrap();
        assert_eq!(by_name(&u, "p").keys, 1);
        assert_eq!(u.other_files, 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
