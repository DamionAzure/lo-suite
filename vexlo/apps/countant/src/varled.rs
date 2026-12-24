//! Runtime-loaded binding for VarLed (ABI 3), read side only. The library is loaded with `libloading`, so no import
//! library is needed, and its ABI version, slot size and field offsets are checked before any region is touched.
//! Countant never writes a variable and never registers one: it only attaches, reads and detaches.
use libloading::Library;
use lo_finder::{LoadError, Spec};
use std::path::{Path, PathBuf};
use std::ffi::{CString, c_char, c_int, c_void};
use std::rc::Rc;

use crate::model::{Raw, RawRow, Source, SourceError};

pub const I64: u8 = 1;
pub const F64: u8 = 2;
pub const BYTES: u8 = 3;
pub const STRING: u8 = 4;
const EXPECTED_ABI: u32 = 3;
const EXPECTED_SLOT: u32 = 64;
const EXPECTED_OFFSETS: [(&str, i64); 7] = [("seq", 0), ("name", 8), ("type", 44), ("flags", 45), ("origin", 46), ("len", 48), ("head", 52)];

const ERR_NOT_FOUND: c_int = -2;
const ERR_RANGE: c_int = -9;
const ERR_TORN: c_int = -10;
const ERR_BUFSZ: c_int = -11;
const ERR_KEY: c_int = -12;
/// Values bigger than this are reported by size, not fetched into the window.
const MAX_FETCH: usize = 1 << 20;

#[repr(C)]
struct Info {
    name: [c_char; 36],
    ty: u8,
    flags: u8,
    origin: u16,
}

type Handle = *mut c_void;
type AttFn = unsafe extern "C" fn(*const c_char, *mut Handle) -> c_int;
type AttKeyFn = unsafe extern "C" fn(*const c_char, *const c_char, *mut Handle) -> c_int;
type DetFn = unsafe extern "C" fn(Handle);
type GetI = unsafe extern "C" fn(Handle, u16, *mut i64) -> c_int;
type GetF = unsafe extern "C" fn(Handle, u16, *mut f64) -> c_int;
type GetB = unsafe extern "C" fn(Handle, u16, *mut u8, u64, *mut u64) -> c_int;
type InfoFn = unsafe extern "C" fn(Handle, u16, *mut Info) -> c_int;

pub struct VarLedLib {
    pub path: PathBuf,
    _lib: Library,
    att: AttFn,
    att_key: AttKeyFn,
    detach: DetFn,
    get_i: GetI,
    get_f: GetF,
    get_b: GetB,
    info: InfoFn,
}

#[cfg(windows)]
const FILES: &[&str] = &["varled.dll", "libvarled.dll"];
#[cfg(target_os = "macos")]
const FILES: &[&str] = &["libvarled.dylib"];
#[cfg(not(any(windows, target_os = "macos")))]
const FILES: &[&str] = &["libvarled.so"];

/// Where to look for the VarLed library.
pub const SPEC: Spec = Spec { env: "VARLED_LIB", dirs: &["VarLed", "varled"], files: FILES };

impl VarLedLib {
    /// Find the library (see [`lo_finder`]) and verify it; `path` says which file was taken.
    pub fn load() -> Result<Rc<VarLedLib>, String> {
        lo_finder::find(&SPEC, Self::load_from).map(|(lib, _)| lib).map_err(|e| format!("VarLed library {e}"))
    }

    /// Load one file and verify it matches this binding; any mismatch is an error, never a guess.
    pub fn load_from(path: &Path) -> Result<Rc<VarLedLib>, LoadError> {
        let lib = unsafe { Library::new(path) }.map_err(|e| LoadError::CannotOpen(e.to_string()))?;
        let mut bound = Self::bind(lib).map_err(LoadError::Incompatible)?;
        bound.path = path.to_path_buf();
        Ok(Rc::new(bound))
    }

    fn bind(lib: Library) -> Result<VarLedLib, String> {
        macro_rules! sym {
            ($t:ty, $n:expr) => {
                unsafe { *lib.get::<$t>(concat!($n, "\0").as_bytes()).map_err(|e| format!("{}: {e}", $n))? }
            };
        }
        let abi = sym!(unsafe extern "C" fn() -> u32, "VarLed_AbiVersion");
        let slot = sym!(unsafe extern "C" fn() -> u32, "VarLed_SlotSize");
        let off = sym!(unsafe extern "C" fn(*const c_char) -> i64, "VarLed_FieldOffset");
        let (a, s) = unsafe { (abi(), slot()) };
        if a != EXPECTED_ABI {
            return Err(format!("VarLed ABI mismatch: library {a}, Countant expects {EXPECTED_ABI}"));
        }
        if s != EXPECTED_SLOT {
            return Err(format!("VarLed slot size mismatch: library {s}, Countant expects {EXPECTED_SLOT}"));
        }
        for (name, want) in EXPECTED_OFFSETS {
            let c = CString::new(name).unwrap();
            let got = unsafe { off(c.as_ptr()) };
            if got != want {
                return Err(format!("VarLed field {name:?} is at offset {got}, Countant expects {want}"));
            }
        }
        Ok(VarLedLib {
            path: PathBuf::new(),
            att: sym!(AttFn, "VarLed_Attach"),
            att_key: sym!(AttKeyFn, "VarLed_AttachKeyed"),
            detach: sym!(DetFn, "VarLed_Detach"),
            get_i: sym!(GetI, "VarLed_GetI64"),
            get_f: sym!(GetF, "VarLed_GetF64"),
            get_b: sym!(GetB, "VarLed_GetBytes"),
            info: sym!(InfoFn, "VarLed_GetInfo"),
            _lib: lib,
        })
    }
}

/// A live attachment to one region. Dropping it detaches.
pub struct Attached {
    lib: Rc<VarLedLib>,
    h: Handle,
}

impl Drop for Attached {
    fn drop(&mut self) {
        unsafe { (self.lib.detach)(self.h) }
    }
}

impl Attached {
    fn read_value(&self, addr: u16, ty: u8) -> Raw {
        match ty {
            I64 => {
                let mut x = 0i64;
                match unsafe { (self.lib.get_i)(self.h, addr, &mut x) } {
                    0 => Raw::Int(x),
                    ERR_TORN => Raw::Busy,
                    e => Raw::Error(e),
                }
            }
            F64 => {
                let mut x = 0f64;
                match unsafe { (self.lib.get_f)(self.h, addr, &mut x) } {
                    0 => Raw::Float(x),
                    ERR_TORN => Raw::Busy,
                    e => Raw::Error(e),
                }
            }
            _ => {
                let (mut cap, mut n) = (256usize, 0u64);
                loop {
                    let mut buf = vec![0u8; cap];
                    match unsafe { (self.lib.get_b)(self.h, addr, buf.as_mut_ptr(), cap as u64, &mut n) } {
                        ERR_BUFSZ => {
                            if n as usize > MAX_FETCH {
                                return Raw::TooLarge(n);
                            }
                            cap = n as usize + 1;
                        }
                        0 => {
                            buf.truncate(n as usize);
                            return if ty == STRING { Raw::Text(String::from_utf8_lossy(&buf).into_owned()) } else { Raw::Bytes(buf) };
                        }
                        ERR_TORN => return Raw::Busy,
                        e => return Raw::Error(e),
                    }
                }
            }
        }
    }

    /// Every registered variable, in address order (registered slots are 0..used_count; the first RANGE error ends it).
    pub fn rows(&self) -> Result<Vec<RawRow>, i32> {
        let mut out = Vec::new();
        for addr in 0..=u16::MAX {
            let mut info = Info { name: [0; 36], ty: 0, flags: 0, origin: 0 };
            match unsafe { (self.lib.info)(self.h, addr, &mut info) } {
                0 => {}
                ERR_RANGE => break,
                e => return Err(e),
            }
            let bytes: Vec<u8> = info.name.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
            out.push(RawRow { addr, name: String::from_utf8_lossy(&bytes).into_owned(), ty: info.ty, value: self.read_value(addr, info.ty) });
        }
        Ok(out)
    }
}

/// A [`Source`] that attaches to a named region the first time it is read, and keeps trying until it exists.
pub struct RegionSource {
    lib: Rc<VarLedLib>,
    name: String,
    key: Option<String>,
    attached: Option<Attached>,
}

impl RegionSource {
    pub fn new(lib: Rc<VarLedLib>, name: &str, key: Option<String>) -> Self {
        RegionSource { lib, name: name.to_string(), key, attached: None }
    }

    fn attach(&mut self) -> Result<(), SourceError> {
        let c = CString::new(self.name.as_str()).map_err(|_| SourceError::Other(-8))?;
        let mut h: Handle = std::ptr::null_mut();
        let rc = match &self.key {
            Some(k) => {
                let kc = CString::new(k.as_str()).map_err(|_| SourceError::Other(-8))?;
                unsafe { (self.lib.att_key)(c.as_ptr(), kc.as_ptr(), &mut h) }
            }
            None => unsafe { (self.lib.att)(c.as_ptr(), &mut h) },
        };
        match rc {
            0 => {
                self.attached = Some(Attached { lib: self.lib.clone(), h });
                Ok(())
            }
            ERR_NOT_FOUND => Err(SourceError::Gone),
            ERR_KEY => Err(SourceError::Denied),
            e => Err(SourceError::Other(e)),
        }
    }
}

impl Source for RegionSource {
    fn label(&self) -> String {
        self.name.clone()
    }
    fn read(&mut self) -> Result<Vec<RawRow>, SourceError> {
        if self.attached.is_none() {
            self.attach()?;
        }
        match self.attached.as_ref().unwrap().rows() {
            Ok(r) => Ok(r),
            Err(e) => {
                self.attached = None; // reattach on the next poll
                Err(SourceError::Other(e))
            }
        }
    }
}

/// Names of VarLed regions on this machine, if the platform lets us list them: POSIX shared memory objects
/// `/dev/shm/varled-<name>`, Windows files `%TEMP%\varled-<name>.shm`. Elsewhere the list is empty.
pub fn discover_regions() -> Vec<String> {
    let (dir, suffix) = if cfg!(windows) { (std::env::temp_dir(), ".shm") } else { (std::path::PathBuf::from("/dev/shm"), "") };
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_prefix("varled-").and_then(|r| r.strip_suffix(suffix)).filter(|r| !r.is_empty()).map(String::from))
        .collect();
    names.sort();
    names.dedup();
    names
}
