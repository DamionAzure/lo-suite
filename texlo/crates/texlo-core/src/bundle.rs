//! Export and import of one plugin's saved data as a single readable JSON file.
//!
//! ```json
//! {
//!   "texlo_export": 1,
//!   "plugin": "networkspace",
//!   "keys": [
//!     { "key": "alias/web", "codec": "json", "value": { "hosts": ["a.com"] } },
//!     { "key": "note",      "codec": "utf8", "value": "hello" },
//!     { "key": "blob",      "codec": "raw",  "base64": "AAEC" }
//!   ]
//! }
//! ```
//! Keys are relative to `x/<plugin>/`. JSON values stay JSON and text stays text, so a file can be read
//! and edited by hand (JSON is normalised: compact, keys sorted, as every Texlo writer already produces it).
//! Anything else, binary data or bytes that are not valid for their codec, is carried as `base64` and
//! round-trips exactly. Revisions are not exported: an import writes new values, so revisions count up.
//!
//! Import validates the whole file before it writes anything, only ever writes saved data (a file can
//! never set a plugin's memory-only `live/` keys), and with `replace` deletes extra keys only after
//! everything else was written, so a failure cannot lose data.
use crate::client::ClientHandle;
use crate::protocol::Payload;
use crate::wire::MAX_VALUE;
use anyhow::{anyhow, bail, Result};
use serde_json::Value;
use std::collections::BTreeSet;
use texlo_reg::{validate_saved_key, Codec};

pub const FORMAT: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleKey {
    /// Relative to `x/<plugin>/`, e.g. `alias/web`.
    pub key: String,
    pub codec: Codec,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub plugin: String,
    pub keys: Vec<BundleKey>,
}

/// What an import did (or, from `plan_import`, would do).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPlan {
    pub plugin: String,
    pub add: usize,
    pub replace: usize,
    /// Existing saved keys that are not in the file and would be deleted (`replace_all` only).
    pub delete: usize,
    pub bytes: u64,
}

pub fn codec_name(c: Codec) -> &'static str {
    match c {
        Codec::Raw => "raw",
        Codec::Json => "json",
        Codec::Utf8 => "utf8",
    }
}

/// Read every saved key of `plugin` from the hub.
pub fn export(h: &ClientHandle, plugin: &str) -> Result<Bundle> {
    if !crate::plugin::is_valid_name(plugin) {
        bail!("{plugin:?} is not a plugin name");
    }
    let prefix = format!("x/{plugin}/");
    let mut keys = Vec::new();
    for info in h.list(&prefix)?.into_iter().filter(|k| k.saved) {
        // a key deleted between the listing and now is simply skipped
        if let Some(e) = h.get(&info.key)? {
            keys.push(BundleKey { key: info.key[prefix.len()..].to_string(), codec: e.codec, bytes: e.value });
        }
    }
    Ok(Bundle { plugin: plugin.to_string(), keys })
}

impl Bundle {
    pub fn total_bytes(&self) -> u64 {
        self.keys.iter().map(|k| k.bytes.len() as u64).sum()
    }

    pub fn to_json(&self) -> String {
        let mut out = String::from("{\n  \"texlo_export\": 1,\n");
        out += &format!("  \"plugin\": {},\n", jstr(&self.plugin));
        if self.keys.is_empty() {
            return out + "  \"keys\": []\n}\n";
        }
        out += "  \"keys\": [\n";
        for (i, k) in self.keys.iter().enumerate() {
            out += "    {\n";
            out += &format!("      \"key\": {},\n", jstr(&k.key));
            out += &format!("      \"codec\": \"{}\",\n", codec_name(k.codec));
            match readable(k) {
                Some(v) => out += &format!("      \"value\": {}", v.replace('\n', "\n      ")),
                None => out += &format!("      \"base64\": {}", jstr(&b64_encode(&k.bytes))),
            }
            out += if i + 1 < self.keys.len() { "\n    },\n" } else { "\n    }\n" };
        }
        out + "  ]\n}\n"
    }

    /// Parse and fully validate an export file. Nothing is written anywhere.
    pub fn from_json(text: &str) -> Result<Bundle> {
        let v: Value = serde_json::from_str(text).map_err(|e| anyhow!("not valid JSON: {e}"))?;
        let obj = v.as_object().ok_or_else(|| anyhow!("not a Texlo export (expected a JSON object)"))?;
        match obj.get("texlo_export").and_then(Value::as_u64) {
            Some(FORMAT) => {}
            Some(n) => bail!("unsupported export version {n} (this Texlo reads version {FORMAT})"),
            None => bail!("not a Texlo export (no \"texlo_export\" version)"),
        }
        let plugin = obj.get("plugin").and_then(Value::as_str).ok_or_else(|| anyhow!("missing \"plugin\""))?;
        if !crate::plugin::is_valid_name(plugin) {
            bail!("\"plugin\" is not a valid plugin name: {plugin:?}");
        }
        let entries = obj.get("keys").and_then(Value::as_array).ok_or_else(|| anyhow!("missing \"keys\" list"))?;
        let mut seen = BTreeSet::new();
        let mut keys = Vec::with_capacity(entries.len());
        for (i, e) in entries.iter().enumerate() {
            let at = |m: &str| anyhow!("keys[{i}]: {m}");
            let e = e.as_object().ok_or_else(|| at("expected an object"))?;
            let key = e.get("key").and_then(Value::as_str).ok_or_else(|| at("missing \"key\""))?;
            check_key(plugin, key).map_err(|m| at(&m.to_string()))?;
            if !seen.insert(key.to_string()) {
                return Err(at(&format!("duplicate key {key:?}")));
            }
            let codec = match e.get("codec").and_then(Value::as_str) {
                Some("raw") => Codec::Raw,
                Some("json") => Codec::Json,
                Some("utf8") => Codec::Utf8,
                Some(other) => return Err(at(&format!("unknown codec {other:?} (use raw, json or utf8)"))),
                None => return Err(at("missing \"codec\"")),
            };
            let bytes = match (e.get("value"), e.get("base64")) {
                (Some(_), Some(_)) => return Err(at("give either \"value\" or \"base64\", not both")),
                (Some(v), None) => match (codec, v) {
                    (Codec::Json, v) => serde_json::to_vec(v).map_err(|e| at(&e.to_string()))?,
                    (Codec::Utf8, Value::String(s)) => s.clone().into_bytes(),
                    (Codec::Utf8, _) => return Err(at("a utf8 value must be a string")),
                    (Codec::Raw, _) => return Err(at("raw values must use \"base64\"")),
                },
                (None, Some(Value::String(s))) => b64_decode(s).map_err(|m| at(&m))?,
                (None, Some(_)) => return Err(at("\"base64\" must be a string")),
                (None, None) => return Err(at("needs a \"value\" or \"base64\"")),
            };
            if bytes.len() > MAX_VALUE {
                return Err(at(&format!("value is {} bytes; the limit is {MAX_VALUE}", bytes.len())));
            }
            keys.push(BundleKey { key: key.to_string(), codec, bytes });
        }
        Ok(Bundle { plugin: plugin.to_string(), keys })
    }
}

fn check_key(plugin: &str, rel: &str) -> Result<()> {
    if rel.is_empty() || rel.starts_with('/') || rel.ends_with('/') {
        bail!("bad key {rel:?}");
    }
    if rel.split('/').any(|s| s == "." || s == "..") {
        bail!("bad key {rel:?}: no . or .. segments");
    }
    validate_saved_key(&format!("x/{plugin}/{rel}"))
}

/// A bundle built in code gets the same checks as one read from a file.
fn validate(b: &Bundle) -> Result<()> {
    if !crate::plugin::is_valid_name(&b.plugin) {
        bail!("{:?} is not a valid plugin name", b.plugin);
    }
    let mut seen = BTreeSet::new();
    for k in &b.keys {
        check_key(&b.plugin, &k.key)?;
        if !seen.insert(k.key.as_str()) {
            bail!("duplicate key {:?}", k.key);
        }
        if k.bytes.len() > MAX_VALUE {
            bail!("{:?}: value is {} bytes; the limit is {MAX_VALUE}", k.key, k.bytes.len());
        }
    }
    Ok(())
}

/// What `apply_import` would do, without changing anything.
pub fn plan_import(h: &ClientHandle, b: &Bundle, replace_all: bool) -> Result<ImportPlan> {
    validate(b)?;
    let prefix = format!("x/{}/", b.plugin);
    let existing: BTreeSet<String> =
        h.list(&prefix)?.into_iter().filter(|k| k.saved).map(|k| k.key[prefix.len()..].to_string()).collect();
    let incoming: BTreeSet<&str> = b.keys.iter().map(|k| k.key.as_str()).collect();
    Ok(ImportPlan {
        plugin: b.plugin.clone(),
        add: b.keys.iter().filter(|k| !existing.contains(&k.key)).count(),
        replace: b.keys.iter().filter(|k| existing.contains(&k.key)).count(),
        delete: if replace_all { existing.iter().filter(|k| !incoming.contains(k.as_str())).count() } else { 0 },
        bytes: b.total_bytes(),
    })
}

/// Write the bundle's keys (last write wins). With `replace_all`, saved keys that are not in the bundle are
/// deleted afterwards, only once every key has been written.
pub fn apply_import(h: &ClientHandle, b: &Bundle, replace_all: bool) -> Result<ImportPlan> {
    let plan = plan_import(h, b, replace_all)?;
    let prefix = format!("x/{}/", b.plugin);
    let before: BTreeSet<String> =
        h.list(&prefix)?.into_iter().filter(|k| k.saved).map(|k| k.key[prefix.len()..].to_string()).collect();
    for (done, k) in b.keys.iter().enumerate() {
        h.set(&format!("{prefix}{}", k.key), Payload { codec: k.codec, bytes: k.bytes.clone() }, None)
            .map_err(|e| anyhow!("stopped after {done} of {} keys at {:?}: {e}. Nothing was deleted.", b.keys.len(), k.key))?;
    }
    if replace_all {
        let incoming: BTreeSet<&str> = b.keys.iter().map(|k| k.key.as_str()).collect();
        for extra in before.iter().filter(|k| !incoming.contains(k.as_str())) {
            h.delete(&format!("{prefix}{extra}"))?;
        }
    }
    Ok(plan)
}

fn jstr(s: &str) -> String {
    serde_json::to_string(s).expect("a string always serialises")
}

/// The human-readable form of a value, when it has one that round-trips; `None` means "use base64".
fn readable(k: &BundleKey) -> Option<String> {
    match k.codec {
        Codec::Json => serde_json::to_string_pretty(&serde_json::from_slice::<Value>(&k.bytes).ok()?).ok(),
        Codec::Utf8 => String::from_utf8(k.bytes.clone()).ok().map(|s| jstr(&s)),
        Codec::Raw => None,
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Strict standard base64 with padding.
pub fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    let b = s.as_bytes();
    if b.len() % 4 != 0 {
        return Err("base64 text must be a multiple of 4 characters (with = padding)".into());
    }
    let val = |c: u8| ALPHABET.iter().position(|a| *a == c).map(|p| p as u32);
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    for (i, q) in b.chunks(4).enumerate() {
        let last = (i + 1) * 4 == b.len();
        let pad = q.iter().rev().take_while(|c| **c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return Err("misplaced = padding in base64".into());
        }
        let mut n = 0u32;
        for (j, c) in q.iter().enumerate() {
            let v = if j >= 4 - pad { 0 } else { val(*c).ok_or_else(|| format!("invalid base64 character {:?}", *c as char))? };
            n = n << 6 | v;
        }
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(k: &str, codec: Codec, bytes: &[u8]) -> BundleKey {
        BundleKey { key: k.into(), codec, bytes: bytes.to_vec() }
    }

    #[test]
    fn base64_round_trips_every_length_and_byte_and_matches_the_standard() {
        assert_eq!(b64_encode(b""), "");
        assert_eq!(b64_encode(b"f"), "Zg==");
        assert_eq!(b64_encode(b"fo"), "Zm8=");
        assert_eq!(b64_encode(b"foo"), "Zm9v");
        assert_eq!(b64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64_encode(&[0, 255, 1, 254, 2]), "AP8B/gI=");
        let all: Vec<u8> = (0..=255u8).collect();
        for n in 0..=all.len() {
            let enc = b64_encode(&all[..n]);
            assert_eq!(b64_decode(&enc).unwrap(), &all[..n], "length {n}");
        }
        for bad in ["Zg=", "Zg", "Z===", "Zm9v====", "Zg==Zg==", "Zm 9", "Zm9é", "=Zg="] {
            assert!(b64_decode(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_bundle_round_trips_through_its_json_text_exactly() {
        let b = Bundle {
            plugin: "networkspace".into(),
            keys: vec![
                key("alias/web", Codec::Json, br#"{"hosts":["a.com","b.com"],"n":1}"#),
                key("note", Codec::Utf8, "héllo \"quoted\" \n 😀".as_bytes()),
                key("blob", Codec::Raw, &(0..=255u8).collect::<Vec<_>>()),
                key("not-really-json", Codec::Json, b"{broken"),
                key("not-really-text", Codec::Utf8, &[0xff, 0xfe]),
                key("empty", Codec::Utf8, b""),
                key("sessions/7/state", Codec::Json, b"41"),
            ],
        };
        let text = b.to_json();
        assert_eq!(Bundle::from_json(&text).unwrap(), b, "\n{text}");
        // JSON and text are readable in the file; only binary and invalid data fall back to base64
        assert!(text.contains("\"hosts\": [") && text.contains("héllo"), "{text}");
        assert_eq!(text.matches("\"base64\"").count(), 3, "{text}");
    }

    #[test]
    fn the_layout_is_stable_and_readable() {
        let b = Bundle { plugin: "p".into(), keys: vec![key("a", Codec::Json, br#"{"x":[1,2]}"#), key("b", Codec::Raw, b"\x00\x01")] };
        assert_eq!(
            b.to_json(),
            "{\n  \"texlo_export\": 1,\n  \"plugin\": \"p\",\n  \"keys\": [\n    {\n      \"key\": \"a\",\n      \"codec\": \"json\",\n      \"value\": {\n        \"x\": [\n          1,\n          2\n        ]\n      }\n    },\n    {\n      \"key\": \"b\",\n      \"codec\": \"raw\",\n      \"base64\": \"AAE=\"\n    }\n  ]\n}\n"
        );
        assert_eq!(Bundle { plugin: "p".into(), keys: vec![] }.to_json(), "{\n  \"texlo_export\": 1,\n  \"plugin\": \"p\",\n  \"keys\": []\n}\n");
    }

    #[test]
    fn hand_edited_files_work() {
        let b = Bundle::from_json(r#"{"texlo_export":1,"plugin":"p","keys":[
            {"key":"a","codec":"json","value":{"hosts":["edited.com"]}},
            {"key":"t","codec":"utf8","value":"plain"}]}"#)
        .unwrap();
        assert_eq!(b.keys[0].bytes, br#"{"hosts":["edited.com"]}"#);
        assert_eq!(b.keys[1].bytes, b"plain");
    }

    #[test]
    fn bad_files_are_refused_with_a_reason() {
        let wrap = |entry: &str| format!(r#"{{"texlo_export":1,"plugin":"p","keys":[{entry}]}}"#);
        let cases: Vec<(String, &str)> = vec![
            ("not json".into(), "not valid JSON"),
            ("[]".into(), "expected a JSON object"),
            (r#"{"plugin":"p","keys":[]}"#.into(), "no \"texlo_export\" version"),
            (r#"{"texlo_export":2,"plugin":"p","keys":[]}"#.into(), "unsupported export version 2"),
            (r#"{"texlo_export":1,"keys":[]}"#.into(), "missing \"plugin\""),
            (r#"{"texlo_export":1,"plugin":"../etc","keys":[]}"#.into(), "not a valid plugin name"),
            (r#"{"texlo_export":1,"plugin":"p"}"#.into(), "missing \"keys\""),
            (wrap(r#"5"#), "keys[0]: expected an object"),
            (wrap(r#"{"codec":"json","value":1}"#), "missing \"key\""),
            (wrap(r#"{"key":"a","value":1}"#), "missing \"codec\""),
            (wrap(r#"{"key":"a","codec":"xml","value":1}"#), "unknown codec \"xml\""),
            (wrap(r#"{"key":"a","codec":"json"}"#), "needs a \"value\" or \"base64\""),
            (wrap(r#"{"key":"a","codec":"json","value":1,"base64":"AA=="}"#), "not both"),
            (wrap(r#"{"key":"a","codec":"raw","value":"x"}"#), "raw values must use \"base64\""),
            (wrap(r#"{"key":"a","codec":"utf8","value":5}"#), "must be a string"),
            (wrap(r#"{"key":"a","codec":"raw","base64":"AA="}"#), "multiple of 4"),
            (wrap(r#"{"key":"a","codec":"raw","base64":5}"#), "must be a string"),
            (wrap(r#"{"key":"a","codec":"json","value":1},{"key":"a","codec":"json","value":2}"#), "duplicate key \"a\""),
            // a file must never be able to write memory-only state, escape, or smuggle odd keys
            (wrap(r#"{"key":"live/info","codec":"json","value":{"prompt":"evil>"}}"#), "memory-only"),
            (wrap(r#"{"key":"../other/k","codec":"json","value":1}"#), "no . or .. segments"),
            (wrap(r#"{"key":"a/../b","codec":"json","value":1}"#), "no . or .. segments"),
            (wrap(r#"{"key":"","codec":"json","value":1}"#), "bad key"),
            (wrap(r#"{"key":"/abs","codec":"json","value":1}"#), "bad key"),
            (wrap(r#"{"key":"a//b","codec":"json","value":1}"#), "empty path segment"),
            (wrap(&format!(r#"{{"key":"{}","codec":"json","value":1}}"#, "k".repeat(300))), "too long"),
        ];
        for (text, want) in cases {
            let e = Bundle::from_json(&text).expect_err(&text).to_string();
            assert!(e.contains(want), "for {text}\n  wanted: {want}\n  got:    {e}");
        }
    }

    #[test]
    fn oversized_values_are_refused_before_anything_is_written() {
        let big = b64_encode(&vec![0u8; MAX_VALUE + 1]);
        let text = format!(r#"{{"texlo_export":1,"plugin":"p","keys":[{{"key":"a","codec":"raw","base64":"{big}"}}]}}"#);
        assert!(Bundle::from_json(&text).unwrap_err().to_string().contains("the limit is"));
    }
}
