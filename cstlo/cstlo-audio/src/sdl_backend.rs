//! The SDL2 backend: plays the engine through SDL2's audio, for programs that already use SDL. Enabled by the
//! `sdl2` feature (which needs the SDL2 development files installed); pick it with `LO_AUDIO_BACKEND=sdl2`.
//! SDL's own `SDL_AUDIODRIVER` variable chooses among SDL's drivers (alsa, pulseaudio, wasapi, ..., dummy).
use crate::backend::{Backend, Pull, Running, SharedEngine};
use sdl2::audio::{AudioCallback, AudioSpecDesired};

pub struct SdlBackend;

struct Callback {
    pull: Pull,
}

impl AudioCallback for Callback {
    type Channel = f32;

    fn callback(&mut self, out: &mut [f32]) {
        self.pull.fill(out);
    }
}

impl Backend for SdlBackend {
    fn name(&self) -> &'static str {
        "sdl2"
    }

    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String> {
        let sdl = sdl2::init()?;
        let audio = sdl.audio()?;
        let want = AudioSpecDesired { freq: Some(rate as i32), channels: Some(2), samples: Some(1024) };
        let mut bad_channels = None;
        let device = audio.open_playback(None, &want, |spec| {
            if spec.channels != 2 {
                bad_channels = Some(spec.channels);
            }
            Callback { pull: Pull::new(engine, rate, spec.freq.max(1) as u32) }
        })?;
        if let Some(n) = bad_channels {
            return Err(format!("SDL gave {n} channels where stereo was asked for"));
        }
        device.resume();
        // the SDL context and subsystem must outlive the device
        Ok(Box::new((device, audio, sdl)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// SDL's "dummy" driver has no hardware but does call the callback at real-time pace, so this runs the whole
    /// path (open, callback thread, pulling from the engine, closing) for real.
    #[test]
    fn the_sdl_callback_really_pulls_from_the_engine_even_with_no_sound_card() {
        sdl2::hint::set("SDL_AUDIODRIVER", "dummy");
        let engine = Arc::new(Mutex::new(crate::Engine::with_sfx(44_100)));
        let running = SdlBackend.start(engine.clone(), 44_100).expect("SDL's dummy audio driver opens");
        let mut spent = 0.0;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            spent = engine.lock().unwrap().time();
            if spent > 0.15 {
                break;
            }
        }
        assert!(spent > 0.05, "the engine was asked for {spent} s of sound");
        drop(running);
        let after = engine.lock().unwrap().time();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(engine.lock().unwrap().time(), after, "closing the device stops the pulling");
    }
}
