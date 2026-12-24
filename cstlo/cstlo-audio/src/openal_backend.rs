//! The OpenAL backend: streams the engine through OpenAL (OpenAL Soft on Linux and Windows, Apple's framework on
//! macOS). Enabled by the `openal` feature, which links the system's OpenAL library (no Rust crate involved: the
//! dozen calls it needs are declared here). Pick it with `LO_AUDIO_BACKEND=openal`.
//!
//! It keeps a short queue of buffers on one source and refills them from a worker thread as OpenAL finishes with
//! them. OpenAL resamples to the device itself, so the engine's rate is passed straight through.
use crate::backend::{Backend, Running, SharedEngine, render_shared};
use std::ffi::{c_char, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

const AL_FORMAT_STEREO16: i32 = 0x1103;
const AL_SOURCE_STATE: i32 = 0x1010;
const AL_PLAYING: i32 = 0x1012;
const AL_BUFFERS_PROCESSED: i32 = 0x1016;

#[cfg_attr(target_os = "macos", link(name = "OpenAL", kind = "framework"))]
#[cfg_attr(all(windows, not(target_os = "macos")), link(name = "OpenAL32"))]
#[cfg_attr(not(any(windows, target_os = "macos")), link(name = "openal"))]
unsafe extern "C" {
    fn alcOpenDevice(name: *const c_char) -> *mut c_void;
    fn alcCloseDevice(device: *mut c_void) -> u8;
    fn alcCreateContext(device: *mut c_void, attrs: *const i32) -> *mut c_void;
    fn alcMakeContextCurrent(ctx: *mut c_void) -> u8;
    fn alcDestroyContext(ctx: *mut c_void);
    fn alGenSources(n: i32, sources: *mut u32);
    fn alDeleteSources(n: i32, sources: *const u32);
    fn alGenBuffers(n: i32, buffers: *mut u32);
    fn alDeleteBuffers(n: i32, buffers: *const u32);
    fn alBufferData(buffer: u32, format: i32, data: *const c_void, size: i32, freq: i32);
    fn alSourceQueueBuffers(source: u32, n: i32, buffers: *const u32);
    fn alSourceUnqueueBuffers(source: u32, n: i32, buffers: *mut u32);
    fn alGetSourcei(source: u32, param: i32, value: *mut i32);
    fn alSourcePlay(source: u32);
    fn alSourceStop(source: u32);
    fn alGetError() -> i32;
}

/// Frames in each buffer and buffers in the queue: about 140 ms of sound in flight.
const CHUNK: usize = 1024;
const QUEUE: usize = 6;

pub struct OpenAlBackend;

struct Stream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            t.join().ok();
        }
    }
}

fn fill(engine: &SharedEngine, buffer: u32, rate: u32, f: &mut Vec<f32>, pcm: &mut Vec<i16>) -> Result<(), String> {
    f.clear();
    f.resize(CHUNK * 2, 0.0);
    render_shared(engine, f);
    pcm.clear();
    pcm.extend(f.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0) as i16));
    unsafe {
        alBufferData(buffer, AL_FORMAT_STEREO16, pcm.as_ptr().cast(), (pcm.len() * 2) as i32, rate as i32);
        match alGetError() {
            0 => Ok(()),
            e => Err(format!("alBufferData failed (OpenAL error {e:#x})")),
        }
    }
}

/// Everything that touches OpenAL happens on this thread. `ready` reports whether opening worked.
fn worker(engine: SharedEngine, rate: u32, stop: Arc<AtomicBool>, ready: std::sync::mpsc::Sender<Result<(), String>>) {
    unsafe {
        let device = alcOpenDevice(std::ptr::null());
        if device.is_null() {
            ready.send(Err("OpenAL found no output device".into())).ok();
            return;
        }
        let ctx = alcCreateContext(device, std::ptr::null());
        if ctx.is_null() || alcMakeContextCurrent(ctx) == 0 {
            if !ctx.is_null() {
                alcDestroyContext(ctx);
            }
            alcCloseDevice(device);
            ready.send(Err("OpenAL could not make a context".into())).ok();
            return;
        }
        let mut source = 0u32;
        let mut buffers = [0u32; QUEUE];
        alGenSources(1, &mut source);
        alGenBuffers(QUEUE as i32, buffers.as_mut_ptr());
        let (mut f, mut pcm) = (Vec::new(), Vec::new());
        let primed = buffers.iter().try_for_each(|b| fill(&engine, *b, rate, &mut f, &mut pcm));
        match primed {
            Ok(()) => {
                alSourceQueueBuffers(source, QUEUE as i32, buffers.as_ptr());
                alSourcePlay(source);
                ready.send(Ok(())).ok();
            }
            Err(e) => ready.send(Err(e)).unwrap_or(()),
        }
        while !stop.load(Ordering::SeqCst) {
            let mut done = 0;
            alGetSourcei(source, AL_BUFFERS_PROCESSED, &mut done);
            for _ in 0..done {
                let mut b = 0u32;
                alSourceUnqueueBuffers(source, 1, &mut b);
                if fill(&engine, b, rate, &mut f, &mut pcm).is_ok() {
                    alSourceQueueBuffers(source, 1, &b);
                }
            }
            let mut state = 0;
            alGetSourcei(source, AL_SOURCE_STATE, &mut state);
            if state != AL_PLAYING {
                alSourcePlay(source); // it ran dry (a slow moment); start again
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        alSourceStop(source);
        alDeleteSources(1, &source);
        alDeleteBuffers(QUEUE as i32, buffers.as_ptr());
        alcMakeContextCurrent(std::ptr::null_mut());
        alcDestroyContext(ctx);
        alcCloseDevice(device);
    }
}

impl Backend for OpenAlBackend {
    fn name(&self) -> &'static str {
        "openal"
    }

    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let s = stop.clone();
        let thread = std::thread::Builder::new().name("lo-audio-openal".into()).spawn(move || worker(engine, rate, s, tx)).map_err(|e| format!("thread: {e}"))?;
        let running = Stream { stop, thread: Some(thread) };
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => Ok(Box::new(running)),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("OpenAL did not start in time".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// OpenAL Soft's "wave" driver writes what it would play into a WAV file, so the whole path (device, context,
    /// queue, refilling thread, shutdown) runs for real with no sound card, and the result can be inspected.
    #[test]
    fn the_openal_queue_streams_the_engine_into_the_device_and_stops_when_dropped() {
        let dir = std::env::temp_dir().join(format!("lo-openal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("out.wav");
        let conf = dir.join("alsoft.conf");
        std::fs::write(&conf, format!("[general]\ndrivers=wave\n[wave]\nfile={}\n", wav.display())).unwrap();
        // SAFETY: set before anything has used OpenAL in this process; this is the only test that does.
        unsafe { std::env::set_var("ALSOFT_CONF", &conf) };

        let engine = Arc::new(Mutex::new(crate::Engine::with_sfx(44_100)));
        engine.lock().unwrap().sfx("hit", 1.0).unwrap();
        let running = OpenAlBackend.start(engine.clone(), 44_100).expect("OpenAL Soft's wave driver opens");
        let mut spent = 0.0;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(20));
            spent = engine.lock().unwrap().time();
            if spent > 0.4 {
                break;
            }
        }
        assert!(spent > 0.2, "the engine was asked for {spent} s of sound");
        drop(running);
        let after = engine.lock().unwrap().time();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(engine.lock().unwrap().time(), after, "closing stops the pulling");

        let bytes = std::fs::read(&wav).expect("the wave driver wrote its file");
        assert!(bytes.len() > 44 && &bytes[0..4] == b"RIFF", "{} bytes", bytes.len());
        let loudest = bytes[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap_or(0);
        assert!(loudest > 500, "the file is silent (loudest sample {loudest})");
        std::fs::remove_dir_all(dir).ok();
    }
}
