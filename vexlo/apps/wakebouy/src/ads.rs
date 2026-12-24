//! Runtime-loaded binding for the ADS observer API (ABI 4). `libloading` means no import library is needed.
//! `ADS_ObserverReadEvents` writes `sizeof(ADSEvent)` bytes per event into our buffer, so a stale hand-written mirror
//! is a buffer overflow, not a missing column: before anything else the library's own `ADS_EventSize` and every
//! `ADS_EventFieldOffset` are compared with this mirror, and a mismatch refuses to start.
use libloading::Library;
use lo_finder::{LoadError, Spec};
use std::path::{Path, PathBuf};
use std::ffi::{CString, c_char, c_void};
use std::mem::{offset_of, size_of};
use std::rc::Rc;

use crate::model::{Event, Feed, FeedError, Kind};

pub const SNAPLEN: usize = 398;
const EXPECTED_ABI: u32 = 4;
pub const ERR_NOT_FOUND: i32 = -2;
pub const ERR_ALREADY_EXISTS: i32 = -8;

#[repr(C)]
pub struct RawEvent {
    pub seq: u64,
    pub ts_ns: i64,
    pub kind: u8,
    pub to: u8,
    pub from: u8,
    pub dbid: u8,
    pub drid: u8,
    pub verb: [c_char; 20],
    pub func: [c_char; 40], // "fn" in C
    pub type_: [c_char; 12],
    pub key: [c_char; 36],
    pub value_len: u32,
    pub captured_len: u32,
    pub send_seq: u64,
    pub value: [u8; SNAPLEN],
}

fn cstr(a: &[c_char]) -> String {
    let bytes: Vec<u8> = a.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

impl RawEvent {
    fn zeroed() -> RawEvent {
        unsafe { std::mem::zeroed() }
    }
    pub fn to_event(&self) -> Event {
        let captured = (self.captured_len as usize).min(SNAPLEN);
        Event {
            seq: self.seq,
            ts_ns: self.ts_ns,
            kind: Kind::from_u8(self.kind),
            to: self.to,
            from: self.from,
            dbid: self.dbid,
            drid: self.drid,
            verb: cstr(&self.verb),
            func: cstr(&self.func),
            type_: cstr(&self.type_),
            key: cstr(&self.key),
            value_len: self.value_len,
            captured_len: self.captured_len.min(SNAPLEN as u32),
            send_seq: self.send_seq,
            value: self.value[..captured].to_vec(),
            latency_ns: None,
        }
    }
}

type CreateFn = unsafe extern "C" fn(i64, i32, u64) -> i32;
type IdFn = unsafe extern "C" fn(i64) -> i32;
type ObsAttFn = unsafe extern "C" fn(i64, u64) -> i32;
type ReadFn = unsafe extern "C" fn(i64, u64, *mut RawEvent, i32, *mut u64) -> i32;
type SendFn = unsafe extern "C" fn(i64, u8, u8, u8, u8, *const c_char, *const c_char, *const c_char, *const c_char, *const c_void, u32) -> i32;
type RecvToFn = unsafe extern "C" fn(i64, i16, *mut c_void) -> i32;
type FreeFn = unsafe extern "C" fn(*mut c_void);

pub struct Ads {
    pub path: PathBuf,
    _lib: Library,
    create: CreateFn,
    attach: IdFn,
    destroy: IdFn,
    obs_attach: ObsAttFn,
    obs_detach: IdFn,
    read: ReadFn,
    send: SendFn,
    recv_to: RecvToFn,
    free: FreeFn,
    msg_size: usize,
}

#[cfg(windows)]
const FILES: &[&str] = &["ads.dll", "libads.dll"];
#[cfg(target_os = "macos")]
const FILES: &[&str] = &["libads.dylib"];
#[cfg(not(any(windows, target_os = "macos")))]
const FILES: &[&str] = &["libads.so", "libads.so.4"];

/// Where to look for the ADS library.
pub const SPEC: Spec = Spec { env: "ADS_LIB", dirs: &["ads", "ADS"], files: FILES };

impl Ads {
    /// Find the library (see [`lo_finder`]) and verify it; `path` says which file was taken.
    pub fn load() -> Result<Rc<Ads>, String> {
        lo_finder::find(&SPEC, Self::load_from).map(|(lib, _)| lib).map_err(|e| format!("ADS library {e}"))
    }

    /// Load one file and verify it matches this binding; any mismatch is an error, never a guess.
    pub fn load_from(path: &Path) -> Result<Rc<Ads>, LoadError> {
        let lib = unsafe { Library::new(path) }.map_err(|e| LoadError::CannotOpen(e.to_string()))?;
        let mut bound = Self::bind(lib).map_err(LoadError::Incompatible)?;
        bound.path = path.to_path_buf();
        Ok(Rc::new(bound))
    }

    fn bind(lib: Library) -> Result<Ads, String> {
        macro_rules! sym {
            ($t:ty, $n:expr) => {
                unsafe { *lib.get::<$t>(concat!($n, "\0").as_bytes()).map_err(|e| format!("{}: {e}", $n))? }
            };
        }
        let abi = sym!(unsafe extern "C" fn() -> u32, "ADS_AbiVersion");
        let esize = sym!(unsafe extern "C" fn() -> u32, "ADS_EventSize");
        let eoff = sym!(unsafe extern "C" fn(*const c_char) -> i32, "ADS_EventFieldOffset");
        let msize = sym!(unsafe extern "C" fn() -> u32, "ADS_MessageSize");
        let a = unsafe { abi() };
        if a != EXPECTED_ABI {
            return Err(format!("ADS ABI mismatch: library {a}, Wakebouy expects {EXPECTED_ABI}"));
        }
        let (got, want) = (unsafe { esize() }, size_of::<RawEvent>() as u32);
        if got != want {
            return Err(format!("ADSEvent size mismatch: library {got}, Wakebouy {want}"));
        }
        let fields: [(&str, usize); 15] = [
            ("seq", offset_of!(RawEvent, seq)),
            ("ts_ns", offset_of!(RawEvent, ts_ns)),
            ("kind", offset_of!(RawEvent, kind)),
            ("to", offset_of!(RawEvent, to)),
            ("from", offset_of!(RawEvent, from)),
            ("dbid", offset_of!(RawEvent, dbid)),
            ("drid", offset_of!(RawEvent, drid)),
            ("verb", offset_of!(RawEvent, verb)),
            ("fn", offset_of!(RawEvent, func)),
            ("type", offset_of!(RawEvent, type_)),
            ("key", offset_of!(RawEvent, key)),
            ("value_len", offset_of!(RawEvent, value_len)),
            ("captured_len", offset_of!(RawEvent, captured_len)),
            ("send_seq", offset_of!(RawEvent, send_seq)),
            ("value", offset_of!(RawEvent, value)),
        ];
        for (name, mine) in fields {
            let c = CString::new(name).unwrap();
            let theirs = unsafe { eoff(c.as_ptr()) };
            if theirs != mine as i32 {
                return Err(format!("ADSEvent.{name} offset mismatch: library {theirs}, Wakebouy {mine}"));
            }
        }
        let msg_size = unsafe { msize() } as usize;
        Ok(Ads {
            path: PathBuf::new(),
            create: sym!(CreateFn, "ADS_Create"),
            attach: sym!(IdFn, "ADS_Attach"),
            destroy: sym!(IdFn, "ADS_Destroy"),
            obs_attach: sym!(ObsAttFn, "ADS_ObserverAttach"),
            obs_detach: sym!(IdFn, "ADS_ObserverDetach"),
            read: sym!(ReadFn, "ADS_ObserverReadEvents"),
            send: sym!(SendFn, "ADS_Send"),
            recv_to: sym!(RecvToFn, "ADS_ReceiveByTo"),
            free: sym!(FreeFn, "ADS_FreeMessage"),
            msg_size,
            _lib: lib,
        })
    }

    // ---- traffic helpers: Wakebouy itself never sends or receives; these exist so tests can make real traffic ----
    pub fn create(&self, id: i64) -> i32 {
        unsafe { (self.create)(id, 1, 0) }
    }
    pub fn attach(&self, id: i64) -> i32 {
        unsafe { (self.attach)(id) }
    }
    pub fn destroy(&self, id: i64) -> i32 {
        unsafe { (self.destroy)(id) }
    }
    #[allow(clippy::too_many_arguments)] // mirrors ADS_Send
    pub fn send(&self, id: i64, to: u8, from: u8, verb: &str, ty: &str, key: &str, value: &[u8]) -> i32 {
        let (v, f, t, k) = (CString::new(verb).unwrap(), CString::new("fn").unwrap(), CString::new(ty).unwrap(), CString::new(key).unwrap());
        unsafe { (self.send)(id, to, from, 0, 0, v.as_ptr(), f.as_ptr(), t.as_ptr(), k.as_ptr(), value.as_ptr() as *const c_void, value.len() as u32) }
    }
    /// Receive (and free) the next message for `to`; true if there was one. The message struct is opaque here.
    pub fn receive_to(&self, id: i64, to: i16) -> bool {
        let mut buf = vec![0u64; self.msg_size.div_ceil(8)];
        let p = buf.as_mut_ptr() as *mut c_void;
        if unsafe { (self.recv_to)(id, to, p) } == 0 {
            unsafe { (self.free)(p) };
            true
        } else {
            false
        }
    }
}

/// An observer attachment to one region, as a [`Feed`]. Attaches the first time it is read (and keeps trying until the
/// region exists); dropping it detaches the observer and releases our attachment.
///
/// Meant for a process of its own. Inside the process that *created* the region, ADS shares one handle between create
/// and attach, so dropping the feed releases that process's only hold on it.
pub struct AdsFeed {
    ads: Rc<Ads>,
    id: i64,
    capacity: u64,
    attached: bool,
}

impl AdsFeed {
    pub fn new(ads: Rc<Ads>, id: i64, capacity: u64) -> AdsFeed {
        AdsFeed { ads, id, capacity, attached: false }
    }
}

impl Drop for AdsFeed {
    fn drop(&mut self) {
        if self.attached {
            unsafe {
                (self.ads.obs_detach)(self.id);
                (self.ads.destroy)(self.id);
            }
        }
    }
}

impl Feed for AdsFeed {
    fn label(&self) -> String {
        self.id.to_string()
    }
    fn read(&mut self, after: u64, max: usize) -> Result<(Vec<Event>, u64), FeedError> {
        if !self.attached {
            // ADS_ObserverAttach only works on a region this process has attached to first.
            match unsafe { (self.ads.attach)(self.id) } {
                0 => {}
                ERR_NOT_FOUND => return Err(FeedError::Gone),
                e => return Err(FeedError::Other(e)),
            }
            let rc = unsafe { (self.ads.obs_attach)(self.id, self.capacity) };
            if rc != 0 {
                unsafe { (self.ads.destroy)(self.id) };
                return Err(FeedError::Other(rc));
            }
            self.attached = true;
        }
        let mut buf: Vec<RawEvent> = (0..max).map(|_| RawEvent::zeroed()).collect();
        let mut dropped = 0u64;
        let n = unsafe { (self.ads.read)(self.id, after, buf.as_mut_ptr(), max as i32, &mut dropped) };
        if n < 0 {
            return Err(FeedError::Other(n));
        }
        Ok((buf[..n as usize].iter().map(RawEvent::to_event).collect(), dropped))
    }
}

/// The region id in an ADS object name: `ADS_<id>_hdr` (Windows mapping) or `ads_<id>_hdr` (POSIX shm).
pub fn id_from_object_name(name: &str) -> Option<i64> {
    name.strip_prefix("ADS_").or_else(|| name.strip_prefix("ads_"))?.strip_suffix("_hdr")?.parse().ok()
}

/// Ids of ADS regions this user can see: POSIX `/dev/shm`, or the Windows object directory that holds `Local\\`
/// names. Empty if the listing is not possible, in which case the id is given by hand.
pub fn discover_regions() -> Vec<i64> {
    #[cfg(windows)]
    let names = nt::local_object_names();
    #[cfg(not(windows))]
    let names: Vec<String> = std::fs::read_dir("/dev/shm").into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    let mut ids: Vec<i64> = names.iter().filter_map(|n| id_from_object_name(n)).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Named file mappings cannot be enumerated through the Win32 API; the object manager's directory can, through ntdll.
#[cfg(windows)]
mod nt {
    use libloading::Library;
    use std::ffi::c_void;

    #[repr(C)]
    struct UnicodeString {
        len: u16, // bytes, not characters
        max: u16,
        buf: *const u16,
    }
    #[repr(C)]
    struct ObjectAttributes {
        length: u32,
        root: *mut c_void,
        name: *const UnicodeString,
        attributes: u32,
        security: *mut c_void,
        qos: *mut c_void,
    }
    #[repr(C)]
    struct DirectoryEntry {
        name: UnicodeString,
        type_name: UnicodeString,
    }
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(size_of::<UnicodeString>() == 16 && size_of::<ObjectAttributes>() == 48 && size_of::<DirectoryEntry>() == 32);

    const DIRECTORY_QUERY: u32 = 0x0001;
    const OBJ_CASE_INSENSITIVE: u32 = 0x40;
    const STATUS_MORE_ENTRIES: i32 = 0x105;

    type OpenDirectory = unsafe extern "system" fn(*mut *mut c_void, u32, *const ObjectAttributes) -> i32;
    type QueryDirectory = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u8, u8, *mut u32, *mut u32) -> i32;
    type CloseHandle = unsafe extern "system" fn(*mut c_void) -> i32;
    type SessionOfProcess = unsafe extern "system" fn(u32, *mut u32) -> i32;

    pub fn local_object_names() -> Vec<String> {
        list().unwrap_or_default()
    }

    fn list() -> Option<Vec<String>> {
        unsafe {
            let ntdll = Library::new("ntdll.dll").ok()?;
            let kernel = Library::new("kernel32.dll").ok()?;
            let open = *ntdll.get::<OpenDirectory>(b"NtOpenDirectoryObject\0").ok()?;
            let query = *ntdll.get::<QueryDirectory>(b"NtQueryDirectoryObject\0").ok()?;
            let close = *ntdll.get::<CloseHandle>(b"NtClose\0").ok()?;
            let session_of = *kernel.get::<SessionOfProcess>(b"ProcessIdToSessionId\0").ok()?;
            let mut session = 0u32;
            if session_of(std::process::id(), &mut session) == 0 {
                return None;
            }
            // `Local\\` names live in the session's own directory; session 0 uses the global one
            let path = if session == 0 { "\\BaseNamedObjects".to_string() } else { format!("\\Sessions\\{session}\\BaseNamedObjects") };
            let wide: Vec<u16> = path.encode_utf16().collect();
            let name = UnicodeString { len: (wide.len() * 2) as u16, max: (wide.len() * 2) as u16, buf: wide.as_ptr() };
            let attrs = ObjectAttributes {
                length: size_of::<ObjectAttributes>() as u32,
                root: std::ptr::null_mut(),
                name: &name,
                attributes: OBJ_CASE_INSENSITIVE,
                security: std::ptr::null_mut(),
                qos: std::ptr::null_mut(),
            };
            let mut dir = std::ptr::null_mut();
            if open(&mut dir, DIRECTORY_QUERY, &attrs) < 0 {
                return None;
            }
            let mut out = Vec::new();
            let mut buf = vec![0u64; 8192]; // u64 for the entries' alignment
            let (mut context, mut returned, mut restart) = (0u32, 0u32, 1u8);
            loop {
                let status = query(dir, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, 0, restart, &mut context, &mut returned);
                if status < 0 {
                    break; // includes "no more entries"
                }
                let mut entry = buf.as_ptr().cast::<DirectoryEntry>();
                while !(*entry).name.buf.is_null() {
                    let chars = std::slice::from_raw_parts((*entry).name.buf, usize::from((*entry).name.len) / 2);
                    out.push(String::from_utf16_lossy(chars));
                    entry = entry.add(1);
                }
                if status != STATUS_MORE_ENTRIES {
                    break;
                }
                restart = 0;
            }
            close(dir);
            Some(out)
        }
    }
}
