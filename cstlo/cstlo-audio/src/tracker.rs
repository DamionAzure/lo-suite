//! Tracker module files (`.mod`, `.xm`, `.it`, `.s3m` and the other formats libopenmpt knows) rendered to audio.
//!
//! Playback is done by libopenmpt, the reference tracker player (BSD-3-Clause), which this links as a system library:
//! `libopenmpt-dev` on Debian and Ubuntu, `brew install libopenmpt` on macOS. No Rust crate is involved; the five
//! calls it needs are declared here. The module is played once through to its end (loops are not followed) and the
//! result is a [`Sample`], so it works as a stem or a sound effect like any other.
use crate::sample::Sample;
use std::ffi::{c_char, c_int, c_void};

#[link(name = "openmpt")]
unsafe extern "C" {
    fn openmpt_module_create_from_memory2(
        data: *const c_void,
        size: usize,
        log: *const c_void,
        log_user: *mut c_void,
        err: *const c_void,
        err_user: *mut c_void,
        error: *mut c_int,
        error_message: *mut *const c_char,
        ctls: *const c_void,
    ) -> *mut c_void;
    fn openmpt_module_destroy(module: *mut c_void);
    fn openmpt_module_set_repeat_count(module: *mut c_void, count: i32) -> c_int;
    fn openmpt_module_get_duration_seconds(module: *mut c_void) -> f64;
    fn openmpt_module_read_interleaved_float_stereo(module: *mut c_void, rate: i32, count: usize, out: *mut f32) -> usize;
    fn openmpt_free_string(s: *const c_char);
}

/// Longest piece rendered, in seconds.
pub const MAX_SECONDS: f64 = 900.0;

/// File extensions this module is tried for.
pub const EXTENSIONS: &[&str] = &["mod", "xm", "it", "s3m", "mptm", "stm", "669", "far", "mtm", "med", "okt", "ult", "umx"];

struct Module(*mut c_void);

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: the pointer came from openmpt_module_create_from_memory2 and is destroyed once.
        unsafe { openmpt_module_destroy(self.0) };
    }
}

/// Play a tracker module through once at `rate` Hz.
pub fn render(bytes: &[u8], rate: u32) -> Result<Sample, String> {
    let (mut code, mut msg): (c_int, *const c_char) = (0, std::ptr::null());
    // SAFETY: bytes outlives the call, which copies what it needs; the optional callbacks and controls are null.
    let raw = unsafe { openmpt_module_create_from_memory2(bytes.as_ptr().cast(), bytes.len(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null(), std::ptr::null_mut(), &mut code, &mut msg, std::ptr::null()) };
    if raw.is_null() {
        let why = if msg.is_null() {
            "not a tracker module".to_string()
        } else {
            // SAFETY: libopenmpt returns a NUL-terminated string that we free with its own function.
            let t = unsafe { std::ffi::CStr::from_ptr(msg) }.to_string_lossy().into_owned();
            unsafe { openmpt_free_string(msg) };
            t
        };
        return Err(format!("cannot read the tracker module: {why}"));
    }
    let module = Module(raw);
    // SAFETY: module.0 is live for the whole function.
    let secs = unsafe { openmpt_module_get_duration_seconds(module.0) };
    if !(secs > 0.0) {
        return Err("the tracker module has no length".into());
    }
    if secs > MAX_SECONDS {
        return Err(format!("the tracker module plays for {secs:.0} s; the limit is {MAX_SECONDS:.0} s"));
    }
    unsafe { openmpt_module_set_repeat_count(module.0, 0) };
    let mut data: Vec<f32> = Vec::with_capacity((secs * rate as f64) as usize * 2 + 8192);
    let mut block = vec![0.0f32; 4096 * 2];
    loop {
        let n = unsafe { openmpt_module_read_interleaved_float_stereo(module.0, rate as i32, 4096, block.as_mut_ptr()) };
        if n == 0 {
            break;
        }
        data.extend_from_slice(&block[..n * 2]);
    }
    if data.is_empty() {
        return Err("the tracker module rendered no audio".into());
    }
    Ok(Sample { rate, data })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A four-channel ProTracker module built byte by byte: one looped sine instrument (32 samples a cycle), and a
    /// single pattern that plays C-2 on the first row and ends after `rows` rows with a pattern break.
    pub(crate) fn tiny_mod(rows: usize) -> Vec<u8> {
        let mut m = Vec::new();
        let mut title = b"lo test".to_vec();
        title.resize(20, 0);
        m.extend(title);
        // sample 1: 32 bytes, full volume, looped over the whole sample
        let mut name = b"sine".to_vec();
        name.resize(22, 0);
        m.extend(&name);
        m.extend(16u16.to_be_bytes()); // length in words
        m.extend([0, 64]); // finetune, volume
        m.extend(0u16.to_be_bytes()); // loop start
        m.extend(16u16.to_be_bytes()); // loop length in words
        for _ in 0..30 {
            m.extend(vec![0u8; 22]);
            m.extend([0, 0, 0, 64, 0, 0, 0, 1]);
        }
        m.push(1); // song length
        m.push(127);
        let mut order = vec![0u8; 128];
        order[0] = 0;
        m.extend(order);
        m.extend(b"M.K.");
        // pattern 0: 64 rows of 4 channels, 4 bytes each
        let mut p = vec![0u8; 64 * 4 * 4];
        let period: u16 = 428; // C-2
        p[0] = ((period >> 8) as u8) & 0x0F; // sample high nibble 0, period high
        p[1] = (period & 0xFF) as u8;
        p[2] = 0x10; // sample 1, no effect
        // pattern break to row 0 of the next order at the last row we want
        let at = (rows - 1) * 16; // the last wanted row, channel 0: bytes are period-hi, period-lo, sample|effect, parameter
        p[at + 2] = 0x0D; // effect D (pattern break), parameter 0
        m.extend(p);
        // sample data: one sine cycle of 32 signed bytes
        for i in 0..32 {
            m.push(((i as f32 / 32.0 * std::f32::consts::TAU).sin() * 100.0) as i8 as u8);
        }
        m
    }

    #[test]
    fn a_tracker_module_renders_at_its_pitch_and_length() {
        let s = render(&tiny_mod(8), 44_100).unwrap();
        // default speed 6 and tempo 125: a row lasts 0.12 s, so 8 rows are about a second
        assert!((s.seconds() - 0.96).abs() < 0.1, "{} s", s.seconds());
        assert!(s.peak() > 0.05 && s.peak() <= 1.0);
        // period 428 on a PAL Amiga plays the 32-sample cycle at 3546895 / 428 / 32 = 259 Hz
        let (a, b) = ((0.2 * 44_100.0) as usize, (0.8 * 44_100.0) as usize);
        let crossings = (a..b - 1).filter(|&i| s.data[i * 2] <= 0.0 && s.data[(i + 1) * 2] > 0.0).count();
        let f = crossings as f32 / 0.6;
        assert!((f - 259.0).abs() < 12.0, "{f} Hz");
        // another rate gives the same length
        let s2 = render(&tiny_mod(8), 22_050).unwrap();
        assert!((s2.seconds() - s.seconds()).abs() < 0.02);
    }

    #[test]
    fn rubbish_is_refused_with_a_reason() {
        let e = render(b"this is not a module at all", 44_100).unwrap_err();
        assert!(e.contains("tracker"), "{e}");
        assert!(render(&[], 44_100).is_err());
    }
}
