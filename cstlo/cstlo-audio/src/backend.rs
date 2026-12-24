//! Backends: the things that carry the engine's sound to a speaker (or anywhere else).
//!
//! The engine only ever fills buffers ([`Engine::render`]). A [`Backend`] is a small adapter that opens some
//! sound system and, from then on, asks the engine for more sound whenever that system wants it. Games never
//! name a backend: they call [`open_or_silent`] and hold the [`Music`] it gives back. Which backend is used is
//! decided here, from what was compiled in and (optionally) the `LO_AUDIO_BACKEND` environment variable.
//!
//! To add a backend: implement [`Backend`] (usually 20 lines), add it to [`available`], done. Nothing else in the
//! engine or in any game changes.
use crate::engine::Engine;
use crate::handle::Music;
use std::any::Any;
use std::sync::{Arc, Mutex};

/// The engine, shared between the game's thread (through [`Music`]) and the sound system's thread.
pub type SharedEngine = Arc<Mutex<Engine>>;

/// Fill `out` (interleaved stereo) from a shared engine. This is all a callback-style backend has to call.
pub fn render_shared(engine: &SharedEngine, out: &mut [f32]) {
    // a panic elsewhere must not silence the sound system for good
    engine.lock().unwrap_or_else(|p| p.into_inner()).render(out);
}

/// What a running backend leaves behind. Dropping it stops the sound and closes the device.
pub type Running = Box<dyn Any>;

pub trait Backend {
    /// A short lower-case name: what `LO_AUDIO_BACKEND` and error messages call it.
    fn name(&self) -> &'static str;

    /// Open the sound system and start pulling from `engine` (which runs at `rate` Hz, stereo) until the
    /// returned value is dropped. Fail with a message a person can act on if there is no device.
    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String>;
}

/// For backends whose device wants another sample rate than the engine's: pulls stereo from the engine at its own
/// rate and hands it out at the device's, by linear interpolation. Equal rates take a direct path with no
/// interpolation at all. Any callback-style backend can use it.
pub struct Pull {
    engine: SharedEngine,
    step: f64,
    direct: bool,
    /// Position between `prev` and `next`, 0..1.
    pos: f64,
    prev: [f32; 2],
    next: [f32; 2],
    scratch: Vec<f32>,
    primed: bool,
}

impl Pull {
    pub fn new(engine: SharedEngine, engine_rate: u32, device_rate: u32) -> Pull {
        Pull {
            engine,
            step: engine_rate as f64 / device_rate.max(1) as f64,
            direct: engine_rate == device_rate,
            pos: 0.0,
            prev: [0.0; 2],
            next: [0.0; 2],
            scratch: Vec::with_capacity(8192),
            primed: false,
        }
    }

    fn one(&mut self) -> [f32; 2] {
        let mut f = [0.0f32; 2];
        render_shared(&self.engine, &mut f);
        f
    }

    /// Fill `out` (interleaved stereo at the device's rate).
    pub fn fill(&mut self, out: &mut [f32]) {
        if self.direct {
            render_shared(&self.engine, out);
            return;
        }
        let frames = out.len() / 2;
        if !self.primed {
            self.next = self.one();
            self.primed = true;
        }
        // how many engine frames this much output will use, fetched in one go so the lock is taken once
        let need = ((self.pos + frames as f64 * self.step).floor() as usize).max(0);
        self.scratch.clear();
        self.scratch.resize(need * 2, 0.0);
        let mut scratch = std::mem::take(&mut self.scratch);
        render_shared(&self.engine, &mut scratch);
        let mut fetched = scratch.chunks_exact(2);
        for f in 0..frames {
            while self.pos >= 1.0 {
                self.pos -= 1.0;
                self.prev = self.next;
                if let Some(c) = fetched.next() {
                    self.next = [c[0], c[1]];
                }
            }
            let t = self.pos as f32;
            out[f * 2] = self.prev[0] + (self.next[0] - self.prev[0]) * t;
            out[f * 2 + 1] = self.prev[1] + (self.next[1] - self.prev[1]) * t;
            self.pos += self.step;
        }
        self.scratch = scratch;
    }
}

/// An open backend playing an engine. Keep this alive as long as there should be sound (it is not `Send` on
/// every platform); hand out [`Music`] handles to the rest of the program.
pub struct Audio {
    _running: Running,
    music: Music,
    backend: &'static str,
}

impl Audio {
    pub fn start_with(backend: &dyn Backend, engine: Engine) -> Result<Audio, String> {
        let rate = engine.rate();
        let music = Music::from_engine(engine);
        let running = backend.start(music.shared().expect("just made"), rate)?;
        Ok(Audio { _running: running, music, backend: backend.name() })
    }

    pub fn music(&self) -> Music {
        self.music.clone()
    }

    /// Which backend is playing.
    pub fn backend(&self) -> &'static str {
        self.backend
    }
}

/// Every backend compiled into this build, best first.
pub fn available() -> Vec<Box<dyn Backend>> {
    #[allow(unused_mut)] // no backend features, nothing pushed
    let mut v: Vec<Box<dyn Backend>> = Vec::new();
    #[cfg(feature = "output")]
    v.push(Box::new(crate::output::RodioBackend));
    #[cfg(feature = "cpal")]
    v.push(Box::new(crate::cpal_backend::CpalBackend));
    #[cfg(feature = "sdl2")]
    v.push(Box::new(crate::sdl_backend::SdlBackend));
    #[cfg(feature = "miniaudio")]
    v.push(Box::new(crate::miniaudio_backend::MiniaudioBackend));
    #[cfg(feature = "openal")]
    v.push(Box::new(crate::openal_backend::OpenAlBackend));
    #[cfg(feature = "jack")]
    v.push(Box::new(crate::jack_backend::JackBackend));
    #[cfg(feature = "pipewire")]
    v.push(Box::new(crate::pipewire_backend::PipeWireBackend));
    v
}

pub fn available_names() -> Vec<&'static str> {
    available().iter().map(|b| b.name()).collect()
}

/// A backend by name, among those compiled in.
pub fn by_name(name: &str) -> Result<Box<dyn Backend>, String> {
    let mut all = available();
    match all.iter().position(|b| b.name() == name) {
        Some(i) => Ok(all.swap_remove(i)),
        None => Err(format!("no audio backend called '{name}' (this build has: {})", names_or_none())),
    }
}

fn names_or_none() -> String {
    let n = available_names();
    if n.is_empty() { "none; build with the `output` feature".into() } else { n.join(", ") }
}

/// The backend to use: the one named by `LO_AUDIO_BACKEND` if it is set, otherwise the first that is compiled in.
pub fn default_backend() -> Result<Box<dyn Backend>, String> {
    match std::env::var("LO_AUDIO_BACKEND") {
        Ok(name) if !name.trim().is_empty() => by_name(name.trim()),
        _ => available().into_iter().next().ok_or_else(|| format!("no audio backend in this build ({})", names_or_none())),
    }
}

/// The rate the built-in engines run at.
pub const RATE: u32 = 44_100;

/// What a game's `main` wants: sound if there is a backend and a device and the player did not ask for
/// silence, otherwise a silent handle and one line saying why. Keep the returned `Option<Audio>` alive until the
/// program ends. The built-in music is rendered in the background and starts when ready.
pub fn open_or_silent(muted: bool) -> (Option<Audio>, Music) {
    open_with(muted, false)
}

/// Like [`open_or_silent`], with the sound effects only (ready at once): for programs that never play music, or
/// only sometimes. Call `music.load_builtin_in_background()` later if the music turns out to be wanted.
pub fn open_sfx_or_silent(muted: bool) -> (Option<Audio>, Music) {
    open_with(muted, true)
}

fn open_with(muted: bool, sfx_only: bool) -> (Option<Audio>, Music) {
    if muted {
        return (None, Music::silent());
    }
    match default_backend().and_then(|b| Audio::start_with(&*b, Engine::with_sfx(RATE))) {
        Ok(a) => {
            let m = a.music();
            if !sfx_only {
                m.load_builtin_in_background();
            }
            (Some(a), m)
        }
        Err(e) => {
            eprintln!("music: no audio ({e}); playing silently");
            (None, Music::silent())
        }
    }
}

/// A backend with no device: nothing is played until the program calls [`Manual::pump`]. For tests, and for
/// programs that want to take the sound somewhere themselves (a file, a network stream, another engine).
#[derive(Clone, Default)]
pub struct Manual {
    engine: Arc<Mutex<Option<SharedEngine>>>,
}

struct ManualRunning(Arc<Mutex<Option<SharedEngine>>>);

impl Drop for ManualRunning {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}

impl Manual {
    pub fn new() -> Manual {
        Manual::default()
    }

    /// Render `frames` frames of stereo, as a device would ask for them. `None` if nothing is running on it.
    pub fn pump(&self, frames: usize) -> Option<Vec<f32>> {
        let e = self.engine.lock().unwrap_or_else(|p| p.into_inner()).clone()?;
        let mut out = vec![0.0; frames * 2];
        render_shared(&e, &mut out);
        Some(out)
    }
}

impl Backend for Manual {
    fn name(&self) -> &'static str {
        "manual"
    }

    fn start(&self, engine: SharedEngine, _rate: u32) -> Result<Running, String> {
        let mut slot = self.engine.lock().unwrap_or_else(|p| p.into_inner());
        if slot.is_some() {
            return Err("this manual backend is already running an engine".into());
        }
        *slot = Some(engine);
        Ok(Box::new(ManualRunning(self.engine.clone())))
    }
}

/// A backend that always fails to start, with a given message. For testing how programs cope without sound.
pub struct Broken(pub &'static str);

impl Backend for Broken {
    fn name(&self) -> &'static str {
        "broken"
    }
    fn start(&self, _: SharedEngine, _: u32) -> Result<Running, String> {
        Err(self.0.to_string())
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backend_pulls_from_the_engine_and_stops_when_dropped() {
        let manual = Manual::new();
        assert!(manual.pump(10).is_none(), "nothing running yet");
        let audio = Audio::start_with(&manual, Engine::with_sfx(8000)).unwrap();
        assert_eq!(audio.backend(), "manual");
        let music = audio.music();
        assert!(manual.pump(100).unwrap().iter().all(|x| *x == 0.0));
        music.sfx("hit");
        let heard = manual.pump(800).unwrap();
        assert!(heard.iter().any(|x| x.abs() > 0.1), "the effect reaches the backend");
        assert!(Audio::start_with(&manual, Engine::with_sfx(8000)).is_err(), "one engine at a time");
        drop(audio);
        assert!(manual.pump(10).is_none(), "closed with the guard");
        assert!(Audio::start_with(&manual, Engine::with_sfx(8000)).is_ok(), "and can be reopened");
    }

    #[test]
    fn a_failing_backend_gives_a_message_and_unknown_names_list_what_exists() {
        let e = match Audio::start_with(&Broken("no such device"), Engine::new(8000)) {
            Err(e) => e,
            Ok(_) => panic!("should fail"),
        };
        assert_eq!(e, "no such device");
        let err = by_name("fmod").err().unwrap();
        assert!(err.contains("'fmod'") && err.contains("this build has"), "{err}");
        let (a, m) = open_or_silent(true);
        assert!(a.is_none() && !m.is_active());
    }

    #[test]
    fn render_shared_survives_a_poisoned_lock() {
        let shared: SharedEngine = Arc::new(Mutex::new(Engine::with_sfx(8000)));
        let s2 = shared.clone();
        let _ = std::thread::spawn(move || {
            let _g = s2.lock().unwrap();
            panic!("on purpose");
        })
        .join();
        let mut out = vec![1.0; 64];
        render_shared(&shared, &mut out);
        assert!(out.iter().all(|x| *x == 0.0));
    }

    fn constant_engine(rate: u32) -> SharedEngine {
        // a 441 Hz-ish test tone made of the built-in 'select' effect would not be steady; use a stem of a sine
        let mut e = Engine::new(rate);
        let tone: Vec<f32> = (0..rate as usize).map(|i| 0.5 * (std::f32::consts::TAU * 441.0 * i as f32 / rate as f32).sin()).collect();
        e.add_sfx("tone", crate::sample::Sample::from_mono(rate, &tone));
        e.sfx("tone", 1.0).unwrap();
        e.set_volume(1.0);
        Arc::new(Mutex::new(e))
    }

    #[test]
    fn pulling_at_the_same_rate_is_the_engine_untouched_and_at_another_rate_keeps_pitch_and_length() {
        let mut direct = Pull::new(constant_engine(44_100), 44_100, 44_100);
        let mut want = vec![0.0; 2000];
        render_shared(&constant_engine(44_100), &mut want);
        let mut got = vec![0.0; 2000];
        direct.fill(&mut got);
        assert_eq!(got, want);
        // 44.1 kHz engine to a 48 kHz device: a second of output still holds 441 cycles
        let mut p = Pull::new(constant_engine(44_100), 44_100, 48_000);
        let mut out = vec![0.0; 2 * 24_000];
        for chunk in out.chunks_mut(2 * 777) {
            p.fill(chunk); // odd sizes, like a real callback
        }
        let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
        let crossings = left.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;
        // half a second at 441 Hz is about 220 cycles
        assert!((crossings - 220.5).abs() <= 2.0, "{crossings}");
        assert!(left.iter().all(|x| x.abs() <= 0.51));
        // and down to 22.05 kHz
        let mut q = Pull::new(constant_engine(44_100), 44_100, 22_050);
        let mut o2 = vec![0.0; 2 * 11_025];
        q.fill(&mut o2);
        let c2 = o2.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;
        assert!((c2 - 220.5).abs() <= 2.0, "{c2}");
    }

    #[cfg(feature = "output")]
    #[test]
    fn the_rodio_backend_is_listed_first_when_compiled_in() {
        assert_eq!(available_names().first(), Some(&"rodio"));
        assert!(by_name("rodio").is_ok());
    }
}
