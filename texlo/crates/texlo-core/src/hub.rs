//! The hub lives inside the parent program. Every TUI instance and plugin connects to it.
//! It is plain threads: one accept thread, and per connection a reader and a writer. Texlo only
//! ever has a handful of local connections, so there is no async runtime. The hub routes on
//! frame headers and stores values as opaque bytes.
use crate::endpoint::endpoint;
use crate::protocol::{ClientMsg, Payload, ServerMsg};
use crate::wire::{decode_client, encode_server, read_frame, trace};
use anyhow::Result;
use interprocess::local_socket::{prelude::*, Listener, ListenerOptions, Stream};
use std::collections::HashMap;
use std::io::Write;
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;
use texlo_reg::{SetOutcome, Store};

/// Frames queued for one connection. A peer that stops reading loses pushes instead of
/// stalling everyone else.
const OUTBOX: usize = 1024;

type Frame = Arc<Vec<u8>>;

struct Peer {
    tx: SyncSender<Frame>,
    prefixes: Vec<String>,
}

struct State {
    store: Store,
    peers: HashMap<u64, Peer>,
    next_id: u64,
}

#[derive(Clone)]
pub struct Hub {
    state: Arc<Mutex<State>>,
}

impl Hub {
    pub fn new(store: Store) -> Self {
        Self { state: Arc::new(Mutex::new(State { store, peers: HashMap::new(), next_id: 1 })) }
    }

    /// Bind `name` (a logical endpoint name such as "texlo") and serve on this thread, forever.
    pub fn serve(&self, name: &str) -> Result<()> {
        let listener = bind(name)?;
        self.accept_loop(listener);
        Ok(())
    }

    /// Bind `name` now and serve on a background thread. When this returns, clients can connect.
    pub fn start(&self, name: &str) -> Result<()> {
        let listener = bind(name)?;
        let hub = self.clone();
        thread::Builder::new().name("texlo-hub".into()).spawn(move || hub.accept_loop(listener))?;
        Ok(())
    }

    fn accept_loop(&self, listener: Listener) {
        for conn in listener.incoming() {
            match conn {
                Ok(stream) => {
                    let hub = self.clone();
                    let _ = thread::Builder::new().name("texlo-peer".into()).spawn(move || hub.handle(stream));
                }
                Err(e) => {
                    eprintln!("texlo hub: accept failed: {e}");
                    thread::sleep(std::time::Duration::from_millis(50));
                }
            }
        }
    }

    fn handle(&self, stream: Stream) {
        // One socket, shared by this connection's reader and writer (`&Stream` reads and writes).
        let stream = Arc::new(stream);
        let wstream = stream.clone();
        let (tx, rx) = sync_channel::<Frame>(OUTBOX);
        let id = {
            let mut s = self.state.lock().unwrap();
            let id = s.next_id;
            s.next_id += 1;
            s.peers.insert(id, Peer { tx: tx.clone(), prefixes: Vec::new() });
            id
        };
        // The writer owns the socket's send half, so a slow reader can only ever block itself.
        let writer = thread::spawn(move || {
            let mut w = &*wstream;
            for frame in rx {
                if w.write_all(&frame).is_err() {
                    break;
                }
            }
        });

        let welcome = ServerMsg::Welcome { instance_id: id };
        trace("hub→client", &welcome);
        if let Ok(f) = encode_server(&welcome) {
            let _ = tx.try_send(Arc::new(f));
        }
        let mut rd = &*stream;
        loop {
            match read_frame(&mut rd) {
                Ok(Some((h, body))) => match decode_client(&h, &body) {
                    Ok(m) => {
                        trace("client→hub", &m);
                        self.apply(id, &tx, m);
                    }
                    Err(e) => {
                        eprintln!("texlo hub: dropping client: {e}");
                        break;
                    }
                },
                _ => break,
            }
        }
        self.state.lock().unwrap().peers.remove(&id);
        drop(tx);
        let _ = writer.join();
    }

    fn apply(&self, id: u64, tx: &SyncSender<Frame>, msg: ClientMsg) {
        let mut reply: Option<ServerMsg> = None;
        let mut push: Option<(Frame, Vec<SyncSender<Frame>>)> = None;
        {
            let mut s = self.state.lock().unwrap();
            match msg {
                ClientMsg::Hello { .. } => {}
                ClientMsg::Subscribe { prefix } => {
                    if let Some(p) = s.peers.get_mut(&id) {
                        p.prefixes.push(prefix);
                    }
                }
                ClientMsg::Get { key, req } => {
                    reply = Some(match s.store.get(&key) {
                        Ok(Some(e)) => ServerMsg::Value { key, value: Some(Payload { codec: e.codec, bytes: e.value }), rev: e.rev, req },
                        Ok(None) => ServerMsg::Value { key, value: None, rev: 0, req },
                        Err(e) => ServerMsg::Error { message: format!("{e:#}"), req },
                    });
                }
                ClientMsg::List { prefix, req } => {
                    reply = Some(match s.store.list(&prefix) {
                        Ok(entries) => ServerMsg::Listing { entries, req },
                        Err(e) => ServerMsg::Error { message: format!("{e:#}"), req },
                    });
                }
                ClientMsg::Usage { req } => {
                    reply = Some(match s.store.usage() {
                        Ok(usage) => ServerMsg::UsageReport { usage, req },
                        Err(e) => ServerMsg::Error { message: format!("{e:#}"), req },
                    });
                }
                ClientMsg::Delete { key, recursive, req } => {
                    let done = if recursive { s.store.delete_prefix(&key) } else { s.store.delete(&key).map(u64::from) };
                    reply = Some(match done {
                        Ok(count) => ServerMsg::Deleted { count, req },
                        Err(e) => ServerMsg::Error { message: format!("{e:#}"), req },
                    });
                }
                ClientMsg::Set { key, value, expected_rev, req } => {
                    reply = Some(match s.store.set(&key, &value.bytes, value.codec, expected_rev) {
                        Ok(SetOutcome::Ok { rev }) => {
                            let changed = ServerMsg::Changed { key: key.clone(), value, rev, by: id };
                            trace("hub→subscribers", &changed);
                            if let Ok(frame) = encode_server(&changed) {
                                // Encoded once; every subscriber shares the same bytes.
                                let targets = s
                                    .peers
                                    .iter()
                                    .filter(|(pid, p)| **pid != id && p.prefixes.iter().any(|x| key.starts_with(x.as_str())))
                                    .map(|(_, p)| p.tx.clone())
                                    .collect();
                                push = Some((Arc::new(frame), targets));
                            }
                            ServerMsg::Value { key, value: None, rev, req }
                        }
                        Ok(SetOutcome::Conflict { current_rev }) => ServerMsg::Conflict { key, current_rev, req },
                        Err(e) => ServerMsg::Error { message: format!("{e:#}"), req },
                    });
                }
            }
        }
        // Everything below runs without the lock held, and never blocks.
        if let Some(r) = reply {
            trace("hub→client", &r);
            // A reply that cannot be encoded (e.g. a listing over the size limit) becomes an error reply,
            // so the caller is told instead of timing out.
            let encoded = encode_server(&r).or_else(|e| encode_server(&ServerMsg::Error { message: e.to_string(), req: r.req() }));
            if let Ok(f) = encoded {
                if let Err(TrySendError::Full(_)) = tx.try_send(Arc::new(f)) {
                    eprintln!("texlo hub: client {id} is not reading; dropped a reply");
                }
            }
        }
        if let Some((frame, targets)) = push {
            for t in targets {
                let _ = t.try_send(frame.clone()); // a full or closed outbox just loses the push
            }
        }
    }
}

fn bind(name: &str) -> Result<Listener> {
    Ok(ListenerOptions::new().name(endpoint(name)?).try_overwrite(true).create_sync()?)
}
