//! [`Music`]: the thing a game holds. It is cheap to clone, can be shared between threads, and never fails:
//! when there is no sound card (or the game was started muted) every call quietly does nothing.
use crate::engine::Engine;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Default)]
pub struct Music {
    engine: Option<Arc<Mutex<Engine>>>,
}

impl Music {
    /// Plays nothing; every call is accepted and ignored.
    pub fn silent() -> Music {
        Music { engine: None }
    }

    /// Wrap an engine that something else (a sound card, a test) will render.
    pub fn from_engine(engine: Engine) -> Music {
        Music { engine: Some(Arc::new(Mutex::new(engine))) }
    }

    /// The shared engine, for adapters that play it somewhere (Bevy, Kira, ...). `None` for the silent handle.
    pub fn shared_engine(&self) -> Option<Arc<Mutex<Engine>>> {
        self.engine.clone()
    }

    pub(crate) fn shared(&self) -> Option<Arc<Mutex<Engine>>> {
        self.engine.clone()
    }

    pub fn is_active(&self) -> bool {
        self.engine.is_some()
    }

    fn lock(&self) -> Option<MutexGuard<'_, Engine>> {
        // a panic on the audio thread must not take the game down with it
        self.engine.as_ref().map(|e| e.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// Render the built-in music on another thread (a couple of seconds of work) and hand it to the engine when it
    /// is done. Anything asked for in the meantime (a track, an intensity) starts as soon as it arrives.
    pub fn load_builtin_in_background(&self) {
        let Some(rate) = self.with(|e| e.rate()) else { return };
        let music = self.clone();
        std::thread::spawn(move || {
            let lib = Engine::with_builtin(rate);
            music.with(|e| e.adopt_library(lib));
        });
    }

    /// Run something on the engine. `None` when silent.
    pub fn with<R>(&self, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
        self.lock().map(|mut e| f(&mut e))
    }

    /// Start or switch to a track (on the next bar). Does nothing if it is already playing.
    pub fn play(&self, track: &str) {
        self.with(|e| {
            let _ = e.play(track);
        });
    }

    pub fn stop(&self, fade_beats: f32) {
        self.with(|e| e.stop(fade_beats));
    }

    pub fn intensity(&self, v: f32) {
        self.with(|e| e.set_intensity(v));
    }

    pub fn mode(&self, mode: &str) {
        self.with(|e| e.set_mode(mode));
    }

    pub fn stinger(&self, name: &str) {
        self.with(|e| {
            let _ = e.stinger(name);
        });
    }

    pub fn sfx(&self, name: &str) {
        self.sfx_at(name, 1.0);
    }

    pub fn sfx_at(&self, name: &str, gain: f32) {
        self.with(|e| {
            let _ = e.sfx(name, gain);
        });
    }

    /// 0 to 1; 0 is muted.
    pub fn volume(&self, v: f32) {
        self.with(|e| e.set_volume(v));
    }

    /// The track playing now.
    pub fn playing(&self) -> Option<String> {
        self.with(|e| e.playing().map(str::to_string)).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_silent_handle_accepts_everything_and_does_nothing() {
        let m = Music::silent();
        m.play("x");
        m.intensity(1.0);
        m.mode("a");
        m.stinger("y");
        m.sfx("z");
        m.volume(0.0);
        m.stop(1.0);
        assert!(!m.is_active() && m.playing().is_none() && m.with(|_| 1).is_none());
        assert!(!Music::default().is_active());
    }

    #[test]
    fn music_loaded_in_the_background_starts_what_was_asked_for_meanwhile() {
        let m = Music::from_engine(Engine::with_sfx(8000));
        m.play("explore"); // not there yet
        assert_eq!(m.playing(), None);
        m.load_builtin_in_background();
        let mut buf = vec![0.0; 800];
        for _ in 0..400 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            m.with(|e| e.render(&mut buf));
            if m.playing().is_some() {
                break;
            }
        }
        assert_eq!(m.playing().as_deref(), Some("explore"));
        Music::silent().load_builtin_in_background();
    }

    #[test]
    fn a_handle_drives_its_engine_and_clones_share_it() {
        let mut e = Engine::new(8000);
        e.load_text("track t\n tempo 240\n layer p\n  chords C", &crate::render::NoFiles).unwrap();
        e.add_sfx("pop", crate::sample::Sample::silent(8000, 1000));
        let m = Music::from_engine(e);
        let other = m.clone();
        m.play("t");
        other.sfx("pop");
        other.play("missing-track-is-just-ignored");
        let mut buf = vec![0.0; 400];
        m.with(|e| e.render(&mut buf));
        assert_eq!(other.playing().as_deref(), Some("t"));
        assert_eq!(m.with(|e| e.voice_count()), Some(1));
        m.volume(0.0);
        m.with(|e| e.render(&mut buf));
        assert!(buf.iter().all(|x| *x == 0.0));
    }
}
