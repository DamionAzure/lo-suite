//! Against the real VarLed library. Set VARLED_LIB to its path; without it these tests say so and do nothing.
use countant_vexlo::{
    Countant, config,
    model::{Model, Raw, Source, SourceError, Status},
    varled::{RegionSource, VarLedLib, discover_regions},
};
use libloading::Library;
use ratatui::{Terminal, backend::TestBackend};
use std::ffi::{CString, c_char, c_int, c_void};
use vexlo::{app::{App, render_frame}, demo::REGULAR, overlay::Shared};

/// A minimal writer, so the tests can make a region the way a real program would.
struct Writer {
    lib: Library,
    h: *mut c_void,
    name: String,
}
impl Writer {
    fn create(name: &str, key: Option<&str>) -> Option<Writer> {
        let path = std::env::var("VARLED_LIB").ok()?;
        let lib = unsafe { Library::new(path).ok()? };
        let (c, mut h) = (CString::new(name).unwrap(), std::ptr::null_mut::<c_void>());
        let rc = unsafe {
            match key {
                None => (*lib.get::<unsafe extern "C" fn(*const c_char, u64, *mut *mut c_void) -> c_int>(b"VarLed_Create\0").unwrap())(c.as_ptr(), 0, &mut h),
                Some(k) => {
                    let kc = CString::new(k).unwrap();
                    (*lib.get::<unsafe extern "C" fn(*const c_char, u64, *const c_char, *mut *mut c_void) -> c_int>(b"VarLed_CreateKeyed\0").unwrap())(c.as_ptr(), 0, kc.as_ptr(), &mut h)
                }
            }
        };
        assert_eq!(rc, 0, "VarLed_Create failed ({rc})");
        Some(Writer { lib, h, name: name.into() })
    }
    fn reg(&self, name: &str, ty: c_int) -> u16 {
        let (c, mut a) = (CString::new(name).unwrap(), 0u16);
        let rc = unsafe { (*self.lib.get::<unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut u16) -> c_int>(b"VarLed_Register\0").unwrap())(self.h, c.as_ptr(), ty, &mut a) };
        assert_eq!(rc, 0);
        a
    }
    fn set_i(&self, a: u16, v: i64) {
        assert_eq!(unsafe { (*self.lib.get::<unsafe extern "C" fn(*mut c_void, u16, i64) -> c_int>(b"VarLed_SetI64\0").unwrap())(self.h, a, v) }, 0);
    }
    fn set_f(&self, a: u16, v: f64) {
        assert_eq!(unsafe { (*self.lib.get::<unsafe extern "C" fn(*mut c_void, u16, f64) -> c_int>(b"VarLed_SetF64\0").unwrap())(self.h, a, v) }, 0);
    }
    fn set_b(&self, a: u16, v: &[u8]) {
        assert_eq!(unsafe { (*self.lib.get::<unsafe extern "C" fn(*mut c_void, u16, *const u8, u64) -> c_int>(b"VarLed_SetBytes\0").unwrap())(self.h, a, v.as_ptr(), v.len() as u64) }, 0);
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        unsafe {
            (*self.lib.get::<unsafe extern "C" fn(*mut c_void)>(b"VarLed_Detach\0").unwrap())(self.h);
            let c = CString::new(self.name.as_str()).unwrap();
            (*self.lib.get::<unsafe extern "C" fn(*const c_char) -> c_int>(b"VarLed_Destroy\0").unwrap())(c.as_ptr());
        }
    }
}

fn name(tag: &str) -> String {
    format!("cnt{tag}{}", std::process::id())
}
fn lib() -> Option<std::rc::Rc<VarLedLib>> {
    if std::env::var("VARLED_LIB").is_err() {
        eprintln!("skipped: VARLED_LIB is not set");
        return None;
    }
    Some(VarLedLib::load().expect("the VarLed library loads and matches Countant's layout"))
}

#[test]
fn reads_every_type_from_a_real_region_and_notices_a_write() {
    let Some(lib) = lib() else { return };
    let n = name("rd");
    let w = Writer::create(&n, None).unwrap();
    let (i, f, s, b) = (w.reg("counter", 1), w.reg("temperature", 2), w.reg("status", 4), w.reg("blob", 3));
    w.set_i(i, 42);
    w.set_f(f, 23.75);
    w.set_b(s, "héllo".as_bytes());
    w.set_b(b, &[1, 0xff, 0x10]);
    let mut src = RegionSource::new(lib, &n, None);
    let rows = src.read().expect("attach and read");
    let got: Vec<(&str, u8, Raw)> = rows.iter().map(|r| (r.name.as_str(), r.ty, r.value.clone())).collect();
    assert_eq!(got, vec![("counter", 1, Raw::Int(42)), ("temperature", 2, Raw::Float(23.75)), ("status", 4, Raw::Text("héllo".into())), ("blob", 3, Raw::Bytes(vec![1, 0xff, 0x10]))]);
    let mut m = Model::new(&n);
    m.refresh(&mut src);
    w.set_i(i, 43);
    m.tick(1.0);
    m.refresh(&mut src);
    let c = m.rows.iter().find(|r| r.name == "counter").unwrap();
    assert_eq!((c.changes, c.text.as_str()), (1, "43"));
    assert!(matches!(m.status, Status::Live));
}

#[test]
fn a_missing_region_is_gone_and_it_appears_as_soon_as_it_exists() {
    let Some(lib) = lib() else { return };
    let n = name("gone");
    let mut src = RegionSource::new(lib, &n, None);
    assert_eq!(src.read().unwrap_err(), SourceError::Gone);
    let w = Writer::create(&n, None).unwrap();
    w.set_i(w.reg("late", 1), 7);
    assert_eq!(src.read().unwrap()[0].value, Raw::Int(7));
}

#[test]
fn a_keyed_region_refuses_a_missing_or_wrong_key_and_opens_with_the_right_one() {
    let Some(lib) = lib() else { return };
    let n = name("key");
    let w = Writer::create(&n, Some("s3cret")).unwrap();
    w.set_i(w.reg("x", 1), 1);
    assert_eq!(RegionSource::new(lib.clone(), &n, None).read().unwrap_err(), SourceError::Denied);
    assert_eq!(RegionSource::new(lib.clone(), &n, Some("nope".into())).read().unwrap_err(), SourceError::Denied);
    assert_eq!(RegionSource::new(lib, &n, Some("s3cret".into())).read().unwrap()[0].value, Raw::Int(1));
}

#[test]
fn discovery_lists_a_region_while_it_exists() {
    if lib().is_none() {
        return;
    }
    let n = name("disc");
    let w = Writer::create(&n, None).unwrap();
    assert!(discover_regions().contains(&n), "{:?}", discover_regions());
    drop(w);
    assert!(!discover_regions().contains(&n));
}

#[test]
fn the_whole_window_shows_a_real_region() {
    let Some(lib) = lib() else { return };
    let n = name("win");
    let w = Writer::create(&n, None).unwrap();
    w.set_i(w.reg("tick", 1), 5);
    let l = lib.clone();
    let mut app = Countant::new(Some(n.clone()), Box::new(move |nm| Box::new(RegionSource::new(l.clone(), nm, None))), Box::new(discover_regions));
    let mut term = Terminal::new(TestBackend::new(100, 20)).unwrap();
    render_frame(&mut app, &mut term, &Shared::new(), config().cell_size(), REGULAR, 0.0).unwrap();
    let buf = term.backend().buffer();
    let text: String = (0..buf.area.height).flat_map(|y| (0..buf.area.width).map(move |x| (x, y))).map(|(x, y)| buf[(x, y)].symbol().to_string()).collect();
    assert!(text.contains(&n) && text.contains("tick") && text.contains("live"), "{text}");
    assert_eq!(app.title().unwrap(), format!("Countant — {n} (1 variables)"));
}
