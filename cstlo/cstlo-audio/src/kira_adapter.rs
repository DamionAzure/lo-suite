//! Kira adapter: plays the engine as one sound inside a Kira `AudioManager`, for games that already use Kira for
//! everything else. Kira owns the device; this only supplies the sound. Enabled by the `kira` feature.
//!
//! ```ignore
//! let music = cstlo_audio::Music::from_engine(cstlo_audio::Engine::with_sfx(44_100));
//! music.load_builtin_in_background();
//! let mut manager = kira::AudioManager::<kira::DefaultBackend>::new(Default::default())?;
//! manager.play(cstlo_audio::kira_adapter::engine_sound(&music).unwrap())?;
//! music.play("explore");
//! ```
use crate::backend::{Pull, SharedEngine, RATE};
use crate::handle::Music;
use kira::Frame;
use kira::info::Info;
use kira::sound::{Sound, SoundData};
use std::convert::Infallible;

/// The engine as Kira sound data. Play it once with `AudioManager::play`; it never finishes by itself.
pub struct EngineSoundData {
    engine: SharedEngine,
    rate: u32,
}

/// Sound data for a [`Music`] handle, or `None` if it is silent.
pub fn engine_sound(music: &Music) -> Option<EngineSoundData> {
    let rate = music.with(|e| e.rate())?;
    Some(EngineSoundData { engine: music.shared()?, rate })
}

impl SoundData for EngineSoundData {
    type Error = Infallible;
    type Handle = ();

    fn into_sound(self) -> Result<(Box<dyn Sound>, ()), Infallible> {
        Ok((Box::new(EngineSound { engine: self.engine, rate: self.rate, pull: None, stereo: Vec::with_capacity(2048) }), ()))
    }
}

struct EngineSound {
    engine: SharedEngine,
    rate: u32,
    /// Made on the first call, when Kira's own sample rate is known (it is `1 / dt`).
    pull: Option<(u32, Pull)>,
    stereo: Vec<f32>,
}

impl Sound for EngineSound {
    fn process(&mut self, out: &mut [Frame], dt: f64, _info: &Info) {
        let device_rate = (1.0 / dt).round().max(1.0) as u32;
        if self.pull.as_ref().is_none_or(|(r, _)| *r != device_rate) {
            self.pull = Some((device_rate, Pull::new(self.engine.clone(), self.rate, device_rate)));
        }
        self.stereo.resize(out.len() * 2, 0.0);
        let (_, pull) = self.pull.as_mut().expect("just made");
        pull.fill(&mut self.stereo);
        for (f, c) in out.iter_mut().zip(self.stereo.chunks_exact(2)) {
            *f = Frame::new(c[0], c[1]);
        }
    }

    fn finished(&self) -> bool {
        false
    }
}

/// Handy default for programs that make their own engine for Kira.
pub fn default_rate() -> u32 {
    RATE
}

#[cfg(test)]
mod tests {
    use super::*;
    use kira::backend::mock::{MockBackend, MockBackendSettings};
    use kira::{AudioManager, AudioManagerSettings};

    /// Kira's mock backend lets a test call its audio callback by hand, so the whole path (Kira asking a custom
    /// sound for frames, the sound pulling from the engine) runs without a device.
    #[test]
    fn kira_pulls_the_engine_through_its_own_callback_at_its_own_rate() {
        let music = Music::from_engine(crate::Engine::with_sfx(RATE));
        let data = engine_sound(&music).unwrap();
        let mut manager = AudioManager::<MockBackend>::new(AudioManagerSettings {
            backend_settings: MockBackendSettings { sample_rate: 48_000 },
            ..Default::default()
        })
        .unwrap();
        manager.play(data).unwrap();
        music.sfx("hit");
        let before = music.with(|e| e.time()).unwrap();
        for _ in 0..40 {
            manager.backend_mut().on_start_processing();
            manager.backend_mut().process();
        }
        let spent = music.with(|e| e.time()).unwrap() - before;
        assert!(spent > 0.0, "Kira asked the engine for sound");
        assert!(engine_sound(&Music::silent()).is_none());
        assert_eq!(default_rate(), 44_100);
    }
}
