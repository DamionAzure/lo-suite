//! The miniaudio backend: the engine played through miniaudio (WASAPI, CoreAudio, ALSA, PulseAudio and more),
//! using the `maudio` crate, which builds miniaudio's C source itself, so nothing needs installing beyond a C
//! compiler. Enabled by the `miniaudio` feature. Pick it with `LO_AUDIO_BACKEND=miniaudio`.
use crate::backend::{Backend, Running, SharedEngine, render_shared};
use maudio::audio::sample_rate::SampleRate;
use maudio::backend::Backend as Driver;
use maudio::context::ContextBuilder;
use maudio::device::device_builder::{DeviceBuilder, DeviceBuilderOps};

pub struct MiniaudioBackend;

/// `drivers` is `None` for whatever miniaudio picks on this machine.
fn open(engine: SharedEngine, rate: u32, drivers: Option<Driver>) -> Result<Running, String> {
    let rate = SampleRate::try_from(rate).map_err(|e| format!("miniaudio cannot run at {rate} Hz: {e}"))?;
    let mut context = ContextBuilder::new();
    if let Some(d) = drivers {
        context.preferred_backends([d]);
    }
    let context = context.build().map_err(|e| format!("miniaudio found no sound system: {e}"))?;
    let mut device = DeviceBuilder::playback()
        .f32()
        .context(&context)
        .playback_channels(2)
        .sample_rate(rate)
        .with_callback(move |_, out| render_shared(&engine, out))
        .map_err(|e| format!("miniaudio could not open an output device: {e}"))?;
    device.device_start().map_err(|e| format!("miniaudio could not start the device: {e}"))?;
    // dropping the device stops it; it is listed first so it goes before the context
    Ok(Box::new((device, context)))
}

impl Backend for MiniaudioBackend {
    fn name(&self) -> &'static str {
        "miniaudio"
    }

    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String> {
        open(engine, rate, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// miniaudio's "null" driver runs the real device thread on a clock and throws the sound away, so this
    /// needs no sound card.
    #[test]
    fn the_miniaudio_device_pulls_from_the_engine_and_stops_when_dropped() {
        for rate in [44_100, 48_000, 22_050] {
            let engine = Arc::new(Mutex::new(crate::Engine::with_sfx(rate)));
            engine.lock().unwrap().sfx("hit", 1.0).unwrap();
            let running = open(engine.clone(), rate, Some(Driver::Null)).expect("the null driver opens");
            std::thread::sleep(Duration::from_millis(500));
            let asked = engine.lock().unwrap().time();
            assert!((0.2..1.5).contains(&asked), "{rate} Hz: the engine was asked for {asked} s in half a second");
            drop(running);
            let after = engine.lock().unwrap().time();
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(engine.lock().unwrap().time(), after, "closing stops the pulling");
        }
    }
}
