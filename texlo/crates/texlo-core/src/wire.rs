//! Binary wire format: a fixed 64-byte header (one cache line = 512 bits)
//! followed by `key_len` key bytes and `value_len` value bytes.
//!
//! ```text
//!  off size field
//!    0   4  magic "TXLO"
//!    4   1  version (1)
//!    5   1  kind
//!    6   2  flags     bit0 HAS_REV, bit1 HAS_VALUE, bit2 RECURSIVE
//!    8   8  req       request id (0 = push / fire-and-forget)
//!   16   8  rev       expected rev (Set) / rev (Value, Changed) / current rev (Conflict)
//!   24   8  instance  instance id (Welcome) / writer's id (Changed)
//!   32   4  key_len   (<= 4 KiB)
//!   36   4  value_len (<= 16 MiB)
//!   40   1  codec     how to read the value bytes
//!   41  23  reserved  (zero)
//!   64   …  key bytes, then value bytes
//! ```
//! All integers are little-endian. The hub routes on the header alone and
//! never parses values.
use crate::protocol::{ClientMsg, Payload, ServerMsg};
use serde::Serialize;
use std::fmt;
use std::sync::OnceLock;
use texlo_reg::{Codec, KeyInfo, PluginUsage, Usage};
use std::io::Read;

pub const HEADER_LEN: usize = 64;
pub const MAGIC: [u8; 4] = *b"TXLO";
pub const VERSION: u8 = 1;
pub const MAX_KEY: usize = 4096;
pub const MAX_VALUE: usize = 16 * 1024 * 1024;

mod kind {
    pub const HELLO: u8 = 1;
    pub const GET: u8 = 2;
    pub const SET: u8 = 3;
    pub const SUBSCRIBE: u8 = 4;
    pub const LIST: u8 = 5;
    pub const DELETE: u8 = 6;
    pub const USAGE: u8 = 7;
    pub const WELCOME: u8 = 16;
    pub const VALUE: u8 = 17;
    pub const CHANGED: u8 = 18;
    pub const CONFLICT: u8 = 19;
    pub const ERROR: u8 = 20;
    pub const LISTING: u8 = 21;
    pub const DELETED: u8 = 22;
    pub const USAGE_REPORT: u8 = 24;
}
pub const F_HAS_REV: u16 = 1;
pub const F_HAS_VALUE: u16 = 2;
pub const F_RECURSIVE: u16 = 4;

#[derive(Debug)]
pub enum WireError {
    BadMagic,
    BadVersion(u8),
    TooLarge,
    BadKind(u8),
    BadCodec(u8),
    Malformed(&'static str),
    Io(std::io::Error),
}
impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::BadMagic => write!(f, "bad magic (not a texlo frame)"),
            WireError::BadVersion(v) => write!(f, "unsupported protocol version {v}"),
            WireError::TooLarge => write!(f, "frame exceeds size limits"),
            WireError::BadKind(k) => write!(f, "unknown message kind {k}"),
            WireError::BadCodec(c) => write!(f, "unknown codec {c}"),
            WireError::Malformed(m) => write!(f, "malformed frame: {m}"),
            WireError::Io(e) => write!(f, "io: {e}"),
        }
    }
}
impl std::error::Error for WireError {}
impl From<std::io::Error> for WireError {
    fn from(e: std::io::Error) -> Self {
        WireError::Io(e)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Header {
    pub kind: u8,
    pub flags: u16,
    pub req: u64,
    pub rev: u64,
    pub instance: u64,
    pub key_len: u32,
    pub value_len: u32,
    pub codec: u8,
}

impl Header {
    pub fn encode(&self) -> [u8; HEADER_LEN] {
        let mut b = [0u8; HEADER_LEN];
        b[0..4].copy_from_slice(&MAGIC);
        b[4] = VERSION;
        b[5] = self.kind;
        b[6..8].copy_from_slice(&self.flags.to_le_bytes());
        b[8..16].copy_from_slice(&self.req.to_le_bytes());
        b[16..24].copy_from_slice(&self.rev.to_le_bytes());
        b[24..32].copy_from_slice(&self.instance.to_le_bytes());
        b[32..36].copy_from_slice(&self.key_len.to_le_bytes());
        b[36..40].copy_from_slice(&self.value_len.to_le_bytes());
        b[40] = self.codec;
        b
    }

    pub fn decode(b: &[u8; HEADER_LEN]) -> Result<Self, WireError> {
        if b[0..4] != MAGIC {
            return Err(WireError::BadMagic);
        }
        if b[4] != VERSION {
            return Err(WireError::BadVersion(b[4]));
        }
        let u64_at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let h = Header {
            kind: b[5],
            flags: u16::from_le_bytes([b[6], b[7]]),
            req: u64_at(8),
            rev: u64_at(16),
            instance: u64_at(24),
            key_len: u32_at(32),
            value_len: u32_at(36),
            codec: b[40],
        };
        if h.key_len as usize > MAX_KEY || h.value_len as usize > MAX_VALUE {
            return Err(WireError::TooLarge);
        }
        Ok(h)
    }

    pub fn payload_len(&self) -> usize {
        self.key_len as usize + self.value_len as usize
    }
}

fn frame(mut h: Header, key: &[u8], value: &[u8]) -> Result<Vec<u8>, WireError> {
    if key.len() > MAX_KEY || value.len() > MAX_VALUE {
        return Err(WireError::TooLarge);
    }
    h.key_len = key.len() as u32;
    h.value_len = value.len() as u32;
    let mut v = Vec::with_capacity(HEADER_LEN + key.len() + value.len());
    v.extend_from_slice(&h.encode());
    v.extend_from_slice(key);
    v.extend_from_slice(value);
    Ok(v)
}

pub fn encode_client(m: &ClientMsg) -> Result<Vec<u8>, WireError> {
    let mut h = Header::default();
    match m {
        ClientMsg::Hello { name } => {
            h.kind = kind::HELLO;
            frame(h, name.as_bytes(), &[])
        }
        ClientMsg::Get { key, req } => {
            h.kind = kind::GET;
            h.req = *req;
            frame(h, key.as_bytes(), &[])
        }
        ClientMsg::Set { key, value, expected_rev, req } => {
            h.kind = kind::SET;
            h.req = *req;
            h.codec = value.codec.as_u8();
            if let Some(r) = expected_rev {
                h.flags |= F_HAS_REV;
                h.rev = *r;
            }
            frame(h, key.as_bytes(), &value.bytes)
        }
        ClientMsg::Subscribe { prefix } => {
            h.kind = kind::SUBSCRIBE;
            frame(h, prefix.as_bytes(), &[])
        }
        ClientMsg::List { prefix, req } => {
            h.kind = kind::LIST;
            h.req = *req;
            frame(h, prefix.as_bytes(), &[])
        }
        ClientMsg::Delete { key, recursive, req } => {
            h.kind = kind::DELETE;
            h.req = *req;
            if *recursive {
                h.flags |= F_RECURSIVE;
            }
            frame(h, key.as_bytes(), &[])
        }
        ClientMsg::Usage { req } => {
            h.kind = kind::USAGE;
            h.req = *req;
            frame(h, &[], &[])
        }
    }
}

pub fn encode_server(m: &ServerMsg) -> Result<Vec<u8>, WireError> {
    let mut h = Header::default();
    match m {
        ServerMsg::Welcome { instance_id } => {
            h.kind = kind::WELCOME;
            h.instance = *instance_id;
            frame(h, &[], &[])
        }
        ServerMsg::Value { key, value, rev, req } => {
            h.kind = kind::VALUE;
            h.req = *req;
            h.rev = *rev;
            match value {
                Some(p) => {
                    h.flags |= F_HAS_VALUE;
                    h.codec = p.codec.as_u8();
                    frame(h, key.as_bytes(), &p.bytes)
                }
                None => frame(h, key.as_bytes(), &[]),
            }
        }
        ServerMsg::Changed { key, value, rev, by } => {
            h.kind = kind::CHANGED;
            h.rev = *rev;
            h.instance = *by;
            h.codec = value.codec.as_u8();
            frame(h, key.as_bytes(), &value.bytes)
        }
        ServerMsg::Conflict { key, current_rev, req } => {
            h.kind = kind::CONFLICT;
            h.req = *req;
            h.rev = *current_rev;
            frame(h, key.as_bytes(), &[])
        }
        ServerMsg::Error { message, req } => {
            h.kind = kind::ERROR;
            h.req = *req;
            h.codec = Codec::Utf8.as_u8();
            frame(h, &[], message.as_bytes())
        }
        ServerMsg::Listing { entries, req } => {
            h.kind = kind::LISTING;
            h.req = *req;
            // value = count u32, then per entry: key_len u32, key, size u64, rev u64, codec u8, saved u8
            let mut v = Vec::new();
            v.extend_from_slice(&(entries.len() as u32).to_le_bytes());
            for e in entries {
                v.extend_from_slice(&(e.key.len() as u32).to_le_bytes());
                v.extend_from_slice(e.key.as_bytes());
                v.extend_from_slice(&e.size.to_le_bytes());
                v.extend_from_slice(&e.rev.to_le_bytes());
                v.push(e.codec.as_u8());
                v.push(e.saved as u8);
            }
            frame(h, &[], &v)
        }
        ServerMsg::Deleted { count, req } => {
            h.kind = kind::DELETED;
            h.req = *req;
            h.rev = *count;
            frame(h, &[], &[])
        }
        ServerMsg::UsageReport { usage, req } => {
            h.kind = kind::USAGE_REPORT;
            h.req = *req;
            // flags u8 (bit0 estimate, bit1 has folder), [folder: u32 len + bytes], other files/bytes/disk u64 x3,
            // plugin count u32, then per plugin: name (u32 len + bytes), keys u64, bytes u64, disk u64
            let mut v = vec![usage.disk_is_estimate as u8 | (usage.folder.is_some() as u8) << 1];
            if let Some(f) = &usage.folder {
                v.extend_from_slice(&(f.len() as u32).to_le_bytes());
                v.extend_from_slice(f.as_bytes());
            }
            for n in [usage.other_files, usage.other_bytes, usage.other_disk] {
                v.extend_from_slice(&n.to_le_bytes());
            }
            v.extend_from_slice(&(usage.plugins.len() as u32).to_le_bytes());
            for p in &usage.plugins {
                v.extend_from_slice(&(p.name.len() as u32).to_le_bytes());
                v.extend_from_slice(p.name.as_bytes());
                for n in [p.keys, p.bytes, p.disk] {
                    v.extend_from_slice(&n.to_le_bytes());
                }
            }
            frame(h, &[], &v)
        }
    }
}

fn split<'a>(h: &Header, payload: &'a [u8]) -> Result<(&'a [u8], &'a [u8]), WireError> {
    if payload.len() != h.payload_len() {
        return Err(WireError::Malformed("payload length mismatch"));
    }
    Ok(payload.split_at(h.key_len as usize))
}

fn text(b: &[u8]) -> Result<String, WireError> {
    String::from_utf8(b.to_vec()).map_err(|_| WireError::Malformed("key is not utf-8"))
}

fn payload(h: &Header, bytes: &[u8]) -> Result<Payload, WireError> {
    let codec = Codec::from_u8(h.codec).ok_or(WireError::BadCodec(h.codec))?;
    Ok(Payload { codec, bytes: bytes.to_vec() })
}

fn decode_usage(v: &[u8]) -> Result<Usage, WireError> {
    let bad = || WireError::Malformed("truncated usage report");
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], WireError> {
        let end = at.checked_add(n).ok_or_else(bad)?;
        let s = v.get(at..end).ok_or_else(bad)?;
        at = end;
        Ok(s)
    };
    let u32_ = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
    let u64_ = |b: &[u8]| u64::from_le_bytes(b.try_into().unwrap());
    let flags = take(1)?[0];
    let folder = if flags & 2 != 0 {
        let n = u32_(take(4)?);
        Some(String::from_utf8(take(n)?.to_vec()).map_err(|_| WireError::Malformed("folder is not utf-8"))?)
    } else {
        None
    };
    let (other_files, other_bytes, other_disk) = (u64_(take(8)?), u64_(take(8)?), u64_(take(8)?));
    let count = u32_(take(4)?);
    // each plugin is at least 28 bytes: refuse a count the payload cannot possibly hold
    if count > v.len() / 28 {
        return Err(bad());
    }
    let mut plugins = Vec::with_capacity(count);
    for _ in 0..count {
        let n = u32_(take(4)?);
        let name = String::from_utf8(take(n)?.to_vec()).map_err(|_| WireError::Malformed("name is not utf-8"))?;
        plugins.push(PluginUsage { name, keys: u64_(take(8)?), bytes: u64_(take(8)?), disk: u64_(take(8)?) });
    }
    if at != v.len() {
        return Err(WireError::Malformed("trailing bytes after the usage report"));
    }
    Ok(Usage { folder, disk_is_estimate: flags & 1 != 0, plugins, other_files, other_bytes, other_disk })
}

fn decode_listing(v: &[u8]) -> Result<Vec<KeyInfo>, WireError> {
    let bad = || WireError::Malformed("truncated listing");
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], WireError> {
        let end = at.checked_add(n).ok_or_else(bad)?;
        let s = v.get(at..end).ok_or_else(bad)?;
        at = end;
        Ok(s)
    };
    let count = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
    // each entry is at least 22 bytes: refuse a count the payload cannot possibly hold
    if count > v.len() / 22 {
        return Err(bad());
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let klen = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
        let key = String::from_utf8(take(klen)?.to_vec()).map_err(|_| WireError::Malformed("key is not utf-8"))?;
        let size = u64::from_le_bytes(take(8)?.try_into().unwrap());
        let rev = u64::from_le_bytes(take(8)?.try_into().unwrap());
        let meta = take(2)?;
        let codec = Codec::from_u8(meta[0]).ok_or(WireError::BadCodec(meta[0]))?;
        out.push(KeyInfo { key, size, codec, rev, saved: meta[1] != 0 });
    }
    if at != v.len() {
        return Err(WireError::Malformed("trailing bytes after the listing"));
    }
    Ok(out)
}

pub fn decode_client(h: &Header, body: &[u8]) -> Result<ClientMsg, WireError> {
    let (k, v) = split(h, body)?;
    Ok(match h.kind {
        kind::HELLO => ClientMsg::Hello { name: text(k)? },
        kind::GET => ClientMsg::Get { key: text(k)?, req: h.req },
        kind::SET => ClientMsg::Set {
            key: text(k)?,
            value: payload(h, v)?,
            expected_rev: (h.flags & F_HAS_REV != 0).then_some(h.rev),
            req: h.req,
        },
        kind::SUBSCRIBE => ClientMsg::Subscribe { prefix: text(k)? },
        kind::LIST => ClientMsg::List { prefix: text(k)?, req: h.req },
        kind::DELETE => ClientMsg::Delete { key: text(k)?, recursive: h.flags & F_RECURSIVE != 0, req: h.req },
        kind::USAGE => ClientMsg::Usage { req: h.req },
        other => return Err(WireError::BadKind(other)),
    })
}

pub fn decode_server(h: &Header, body: &[u8]) -> Result<ServerMsg, WireError> {
    let (k, v) = split(h, body)?;
    Ok(match h.kind {
        kind::WELCOME => ServerMsg::Welcome { instance_id: h.instance },
        kind::VALUE => ServerMsg::Value {
            key: text(k)?,
            value: if h.flags & F_HAS_VALUE != 0 { Some(payload(h, v)?) } else { None },
            rev: h.rev,
            req: h.req,
        },
        kind::CHANGED => ServerMsg::Changed {
            key: text(k)?,
            value: payload(h, v)?,
            rev: h.rev,
            by: h.instance,
        },
        kind::CONFLICT => ServerMsg::Conflict { key: text(k)?, current_rev: h.rev, req: h.req },
        kind::ERROR => ServerMsg::Error { message: text(v)?, req: h.req },
        kind::LISTING => ServerMsg::Listing { entries: decode_listing(v)?, req: h.req },
        kind::DELETED => ServerMsg::Deleted { count: h.rev, req: h.req },
        kind::USAGE_REPORT => ServerMsg::UsageReport { usage: decode_usage(v)?, req: h.req },
        other => return Err(WireError::BadKind(other)),
    })
}

/// Read one frame, blocking. `Ok(None)` = peer closed cleanly between frames.
pub fn read_frame<R: Read>(r: &mut R) -> Result<Option<(Header, Vec<u8>)>, WireError> {
    let mut hb = [0u8; HEADER_LEN];
    loop {
        match r.read(&mut hb[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
    r.read_exact(&mut hb[1..])?;
    let h = Header::decode(&hb)?;
    let mut body = vec![0u8; h.payload_len()];
    r.read_exact(&mut body)?;
    Ok(Some((h, body)))
}

/// The by-eye path: `TEXLO_TRACE=1` prints every message as one JSON line.
pub fn trace(dir: &str, msg: &impl Serialize) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("TEXLO_TRACE").is_some()) {
        if let Ok(j) = serde_json::to_string(msg) {
            eprintln!("[texlo {dir}] {j}");
        }
    }
}
