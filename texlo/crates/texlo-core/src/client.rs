//! A connection to the hub: two small threads (reader and writer). `Client` gives the UI thread an
//! event stream (pushes); `ClientHandle` is a cheap, cloneable, thread-safe handle with *blocking*
//! request/response calls, which is what synchronous callers need.
use crate::endpoint::endpoint;
use crate::protocol::{ClientMsg, Payload, ServerMsg};
use crate::wire::{decode_server, encode_client, read_frame, trace};
use anyhow::{anyhow, Result};
use interprocess::local_socket::{prelude::*, Stream};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::Duration;
use texlo_reg::{Codec, Entry, KeyInfo, SetOutcome, Usage};

type Pending = Arc<Mutex<HashMap<u64, mpsc::Sender<ServerMsg>>>>;

#[derive(Clone)]
pub struct ClientHandle {
    /// Already-encoded frames, so encoding errors surface to the caller.
    tx: mpsc::Sender<Vec<u8>>,
    pending: Pending,
    next_req: Arc<AtomicU64>,
}

pub struct Client {
    handle: ClientHandle,
    /// Pushed messages (`Changed`, `Welcome`). The iterator ends when the hub goes away.
    pub events: mpsc::Receiver<ServerMsg>,
}

impl ClientHandle {
    /// Fire-and-forget. Errors if the message is too large or the hub is gone.
    pub fn send(&self, msg: ClientMsg) -> Result<()> {
        trace("client→hub", &msg);
        let frame = encode_client(&msg)?;
        self.tx.send(frame).map_err(|_| anyhow!("hub connection closed"))
    }

    pub fn subscribe(&self, prefix: &str) -> Result<()> {
        self.send(ClientMsg::Subscribe { prefix: prefix.to_string() })
    }

    fn request(&self, build: impl FnOnce(u64) -> ClientMsg) -> Result<ServerMsg> {
        let req = self.next_req.fetch_add(1, Ordering::Relaxed) + 1;
        let msg = build(req);
        trace("client→hub", &msg);
        let frame = encode_client(&msg)?;
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(req, tx);
        let reply = if self.tx.send(frame).is_ok() {
            rx.recv_timeout(Duration::from_secs(3)).map_err(|_| anyhow!("hub request timed out"))
        } else {
            Err(anyhow!("hub connection closed"))
        };
        self.pending.lock().unwrap().remove(&req);
        reply
    }

    /// Blocking read of raw bytes + codec. `None` if the key does not exist.
    pub fn get(&self, key: &str) -> Result<Option<Entry>> {
        match self.request(|req| ClientMsg::Get { key: key.to_string(), req })? {
            ServerMsg::Value { value: Some(p), rev, .. } => Ok(Some(Entry { value: p.bytes, codec: p.codec, rev })),
            ServerMsg::Value { value: None, .. } => Ok(None),
            ServerMsg::Error { message, .. } => Err(anyhow!(message)),
            other => Err(anyhow!("unexpected reply: {other:?}")),
        }
    }

    /// Blocking write. `expected_rev: Some(n)` makes it a compare-and-swap.
    pub fn set(&self, key: &str, value: Payload, expected_rev: Option<u64>) -> Result<SetOutcome> {
        let reply = self.request(|req| ClientMsg::Set { key: key.to_string(), value, expected_rev, req })?;
        match reply {
            ServerMsg::Value { rev, .. } => Ok(SetOutcome::Ok { rev }),
            ServerMsg::Conflict { current_rev, .. } => Ok(SetOutcome::Conflict { current_rev }),
            ServerMsg::Error { message, .. } => Err(anyhow!(message)),
            other => Err(anyhow!("unexpected reply: {other:?}")),
        }
    }

    /// Every key starting with `prefix`, saved and memory-only, sorted by key.
    pub fn list(&self, prefix: &str) -> Result<Vec<KeyInfo>> {
        match self.request(|req| ClientMsg::List { prefix: prefix.to_string(), req })? {
            ServerMsg::Listing { entries, .. } => Ok(entries),
            ServerMsg::Error { message, .. } => Err(anyhow!(message)),
            other => Err(anyhow!("unexpected reply: {other:?}")),
        }
    }

    /// How much room the data folder uses, per plugin (the hub walks the folder).
    pub fn usage(&self) -> Result<Usage> {
        match self.request(|req| ClientMsg::Usage { req })? {
            ServerMsg::UsageReport { usage, .. } => Ok(usage),
            ServerMsg::Error { message, .. } => Err(anyhow!(message)),
            other => Err(anyhow!("unexpected reply: {other:?}")),
        }
    }

    /// Delete one saved key. `true` if it existed. Memory-only keys are never deleted.
    pub fn delete(&self, key: &str) -> Result<bool> {
        Ok(self.delete_inner(key, false)? > 0)
    }

    /// Delete every saved key under `prefix` (e.g. `x/<plugin>/`). Returns how many.
    pub fn delete_prefix(&self, prefix: &str) -> Result<u64> {
        self.delete_inner(prefix, true)
    }

    fn delete_inner(&self, key: &str, recursive: bool) -> Result<u64> {
        match self.request(|req| ClientMsg::Delete { key: key.to_string(), recursive, req })? {
            ServerMsg::Deleted { count, .. } => Ok(count),
            ServerMsg::Error { message, .. } => Err(anyhow!(message)),
            other => Err(anyhow!("unexpected reply: {other:?}")),
        }
    }

    /// Convenience: read a JSON-coded value.
    pub fn get_json(&self, key: &str) -> Result<Option<(Value, u64)>> {
        Ok(match self.get(key)? {
            Some(e) if e.codec == Codec::Json => Some((serde_json::from_slice(&e.value)?, e.rev)),
            Some(e) => return Err(anyhow!("{key} holds {:?}, not json", e.codec)),
            None => None,
        })
    }

    /// Convenience: write a JSON-coded value.
    pub fn set_json(&self, key: &str, value: &Value, expected_rev: Option<u64>) -> Result<SetOutcome> {
        self.set(key, Payload::json(value), expected_rev)
    }
}

impl Client {
    /// `endpoint_name` is the hub's logical name, e.g. "texlo".
    pub fn connect(endpoint_name: &str, name: &str) -> Result<Self> {
        let stream = Stream::connect(endpoint(endpoint_name)?).map_err(|e| {
            anyhow!(
                "cannot reach the texlo hub '{endpoint_name}': {e}\n\
                 Start the Texlo host first (it launches plugins for you); \
                 plugins are not meant to be run by hand."
            )
        })?;
        let stream = Arc::new(stream);
        let wstream = stream.clone();
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let (ev_tx, events) = mpsc::channel();
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let pending_rd = pending.clone();
        tx.send(encode_client(&ClientMsg::Hello { name: name.to_string() })?).ok();

        std::thread::Builder::new().name("texlo-client-writer".into()).spawn(move || {
            let mut w = &*wstream;
            for frame in rx {
                if w.write_all(&frame).is_err() {
                    break;
                }
            }
        })?;
        std::thread::Builder::new().name("texlo-client-reader".into()).spawn(move || {
            let mut rd = &*stream;
            while let Ok(Some((h, body))) = read_frame(&mut rd) {
                let Ok(m) = decode_server(&h, &body) else { break };
                trace("hub→client", &m);
                let r = m.req();
                if r != 0 {
                    let waiter = pending_rd.lock().unwrap().get(&r).cloned();
                    if let Some(w) = waiter {
                        let _ = w.send(m);
                        continue;
                    }
                }
                // Nobody listening for pushes (only a handle was kept) is fine: replies still flow.
                let _ = ev_tx.send(m);
            }
            // ev_tx drops here: `events` ends, so a plugin's `for msg in client.events` loop exits
        })?;
        Ok(Self { handle: ClientHandle { tx, pending, next_req: Arc::new(AtomicU64::new(0)) }, events })
    }

    pub fn handle(&self) -> ClientHandle {
        self.handle.clone()
    }

    pub fn send(&self, msg: ClientMsg) -> Result<()> {
        self.handle.send(msg)
    }
}
