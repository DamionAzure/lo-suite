//! Message model. The wire format is binary (see `wire`); every message also
//! implements `Serialize`, which is the human-readable JSON *view* used by
//! `TEXLO_TRACE=1`. There is one model, so the two can never drift.
use serde::{ser::Serializer, Serialize};
use serde_json::Value;
use texlo_reg::{Codec, KeyInfo, Usage};

/// An opaque value plus the codec that says how to read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payload {
    pub codec: Codec,
    pub bytes: Vec<u8>,
}

impl Payload {
    pub fn json(v: &Value) -> Self {
        Self { codec: Codec::Json, bytes: serde_json::to_vec(v).expect("Value serializes") }
    }
    pub fn utf8(s: impl Into<String>) -> Self {
        Self { codec: Codec::Utf8, bytes: s.into().into_bytes() }
    }
    pub fn raw(bytes: Vec<u8>) -> Self {
        Self { codec: Codec::Raw, bytes }
    }
    /// Parse as JSON if (and only if) the codec says it is JSON.
    pub fn as_json(&self) -> Option<Value> {
        (self.codec == Codec::Json).then(|| serde_json::from_slice(&self.bytes).ok()).flatten()
    }
}

#[derive(Serialize)]
struct PayloadView {
    codec: Codec,
    data: Value,
}

impl Serialize for Payload {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let data = match self.codec {
            Codec::Json => serde_json::from_slice(&self.bytes)
                .unwrap_or_else(|_| Value::String("<invalid json>".into())),
            Codec::Utf8 => Value::String(String::from_utf8_lossy(&self.bytes).into_owned()),
            Codec::Raw => {
                let head: String = self.bytes.iter().take(32).map(|b| format!("{b:02x}")).collect();
                let more = if self.bytes.len() > 32 { "…" } else { "" };
                Value::String(format!("{} bytes: {head}{more}", self.bytes.len()))
            }
        };
        PayloadView { codec: self.codec, data }.serialize(s)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { name: String },
    Get { key: String, req: u64 },
    /// `expected_rev: Some(n)` = compare-and-swap; `None` = last-write-wins.
    Set { key: String, value: Payload, expected_rev: Option<u64>, req: u64 },
    /// Receive `Changed` events for every key starting with `prefix`.
    Subscribe { prefix: String },
    /// List every key starting with `prefix` (saved and memory-only).
    List { prefix: String, req: u64 },
    /// Delete saved data: one key, or (`recursive`) every saved key under the prefix `key`.
    /// Memory-only keys are never deleted. Deletions are not pushed to subscribers.
    Delete { key: String, recursive: bool, req: u64 },
    /// How much room the data folder uses, per plugin.
    Usage { req: u64 },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    Welcome { instance_id: u64 },
    /// Reply to `Get` (value present) or ack of `Set` (value None, new rev).
    Value { key: String, value: Option<Payload>, rev: u64, req: u64 },
    /// Pushed to *other* subscribed instances when a key changes.
    Changed { key: String, value: Payload, rev: u64, by: u64 },
    Conflict { key: String, current_rev: u64, req: u64 },
    Error { message: String, req: u64 },
    Listing { entries: Vec<KeyInfo>, req: u64 },
    Deleted { count: u64, req: u64 },
    UsageReport { usage: Usage, req: u64 },
}

impl ServerMsg {
    /// The request id this message answers, or 0 if it is a push.
    pub fn req(&self) -> u64 {
        match self {
            ServerMsg::Value { req, .. }
            | ServerMsg::Conflict { req, .. }
            | ServerMsg::Error { req, .. }
            | ServerMsg::Listing { req, .. }
            | ServerMsg::Deleted { req, .. }
            | ServerMsg::UsageReport { req, .. } => *req,
            _ => 0,
        }
    }
}
