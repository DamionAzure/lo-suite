//! The engine as a WebAssembly module with a plain C interface (no wasm-bindgen, no JS glue to generate).
//!
//! Strings and buffers live in the module's memory: allocate with `lo_alloc`, write the bytes from JS, pass
//! pointer and length, free with `lo_free`. Functions that can fail return 0 for success, or the length of an error
//! message that `lo_error_ptr` then points to.
use cstlo_audio::Engine;
use std::cell::RefCell;

thread_local! {
    static ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn fail(e: String) -> u32 {
    ERROR.with(|x| *x.borrow_mut() = e);
    ERROR.with(|x| x.borrow().len() as u32).max(1)
}

unsafe fn text<'a>(ptr: *const u8, len: usize) -> &'a str {
    // SAFETY: the caller (JS) passes a pointer and length it wrote into this module's memory.
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(ptr, len) }).unwrap_or("")
}

#[unsafe(no_mangle)]
pub extern "C" fn lo_alloc(n: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(n.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr` and `n` must come from `lo_alloc(n)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_free(ptr: *mut u8, n: usize) {
    drop(unsafe { Vec::from_raw_parts(ptr, 0, n.max(1)) });
}

#[unsafe(no_mangle)]
pub extern "C" fn lo_error_ptr() -> *const u8 {
    ERROR.with(|x| x.borrow().as_ptr())
}

/// A new engine with the built-in tracks, stingers and effects (their synthesis happens now, which takes a moment).
#[unsafe(no_mangle)]
pub extern "C" fn lo_new(rate: u32) -> *mut Engine {
    Box::into_raw(Box::new(Engine::with_builtin(rate)))
}

/// An engine with nothing loaded.
#[unsafe(no_mangle)]
pub extern "C" fn lo_new_empty(rate: u32) -> *mut Engine {
    Box::into_raw(Box::new(Engine::new(rate)))
}

/// # Safety
/// `e` must come from `lo_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_destroy(e: *mut Engine) {
    drop(unsafe { Box::from_raw(e) });
}

/// Load a score written in the text format. Stems (`file`) cannot be read in a browser module, so a score that
/// uses one is refused with a message.
///
/// # Safety
/// `e` must be live; `ptr`/`len` a UTF-8 string in memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_load_text(e: *mut Engine, ptr: *const u8, len: usize) -> u32 {
    let e = unsafe { &mut *e };
    match e.load_text(unsafe { text(ptr, len) }, &cstlo_audio::render::NoFiles) {
        Ok(()) => 0,
        Err(m) => fail(m),
    }
}

/// # Safety
/// As `lo_load_text`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_play(e: *mut Engine, ptr: *const u8, len: usize) -> u32 {
    match unsafe { &mut *e }.play(unsafe { text(ptr, len) }) {
        Ok(()) => 0,
        Err(m) => fail(m),
    }
}

/// # Safety
/// `e` must be live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_stop(e: *mut Engine, fade_beats: f32) {
    unsafe { &mut *e }.stop(fade_beats);
}

/// # Safety
/// `e` must be live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_intensity(e: *mut Engine, v: f32) {
    unsafe { &mut *e }.set_intensity(v);
}

/// # Safety
/// As `lo_load_text`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_mode(e: *mut Engine, ptr: *const u8, len: usize) {
    unsafe { &mut *e }.set_mode(unsafe { text(ptr, len) });
}

/// # Safety
/// As `lo_load_text`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_stinger(e: *mut Engine, ptr: *const u8, len: usize) -> u32 {
    match unsafe { &mut *e }.stinger(unsafe { text(ptr, len) }) {
        Ok(()) => 0,
        Err(m) => fail(m),
    }
}

/// # Safety
/// As `lo_load_text`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_sfx(e: *mut Engine, ptr: *const u8, len: usize, gain: f32) -> u32 {
    match unsafe { &mut *e }.sfx(unsafe { text(ptr, len) }, gain) {
        Ok(()) => 0,
        Err(m) => fail(m),
    }
}

/// Fill `frames` frames of interleaved stereo f32 at `out`.
///
/// # Safety
/// `out` must have room for `frames * 2` f32 values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lo_render(e: *mut Engine, out: *mut f32, frames: usize) {
    unsafe { &mut *e }.render(unsafe { std::slice::from_raw_parts_mut(out, frames * 2) });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_c_interface_drives_an_engine_like_the_rust_one() {
        unsafe {
            let e = lo_new_empty(22_050);
            let score = "track t\n  tempo 120\n  bars 2\n  layer a\n    instrument pad\n    notes C4:4 E4:4\n";
            assert_eq!(lo_load_text(e, score.as_ptr(), score.len()), 0);
            assert_eq!(lo_play(e, b"t".as_ptr(), 1), 0);
            let mut buf = vec![0.0f32; 22_050 * 2];
            lo_render(e, buf.as_mut_ptr(), 22_050);
            assert!(buf.iter().any(|x| x.abs() > 0.01));
            let bad = lo_play(e, b"nope".as_ptr(), 4);
            assert!(bad > 0);
            let msg = std::slice::from_raw_parts(lo_error_ptr(), bad as usize);
            assert!(std::str::from_utf8(msg).unwrap().contains("nope"));
            lo_destroy(e);
        }
    }
}
