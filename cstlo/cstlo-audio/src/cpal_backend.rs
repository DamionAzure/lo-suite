//! The cpal backend: plays the engine straight through cpal (WASAPI, ASIO, CoreAudio, ALSA, JACK, AAudio, Web Audio),
//! with no rodio in between. Enabled by the `cpal` feature; pick it with `LO_AUDIO_BACKEND=cpal`.
use crate::backend::{Backend, Pull, Running, SharedEngine};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

pub struct CpalBackend;

impl Backend for CpalBackend {
    fn name(&self) -> &'static str {
        "cpal"
    }

    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String> {
        let device = cpal::default_host().default_output_device().ok_or("no output device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let (format, channels, device_rate) = (config.sample_format(), config.channels() as usize, config.sample_rate().0);
        let config: cpal::StreamConfig = config.into();
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, &config, engine, rate, device_rate, channels),
            SampleFormat::I16 => build::<i16>(&device, &config, engine, rate, device_rate, channels),
            SampleFormat::U16 => build::<u16>(&device, &config, engine, rate, device_rate, channels),
            other => Err(format!("the output device wants {other:?} samples, which this backend does not handle")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Box::new(stream))
    }
}

/// Spread stereo frames over a device's channels: mono gets the average, extra channels stay silent.
pub fn spread(stereo: &[f32], channels: usize, out: &mut [f32]) {
    for (frame, dst) in stereo.chunks_exact(2).zip(out.chunks_exact_mut(channels.max(1))) {
        match dst.len() {
            1 => dst[0] = (frame[0] + frame[1]) * 0.5,
            _ => {
                dst[0] = frame[0];
                dst[1] = frame[1];
                dst[2..].fill(0.0);
            }
        }
    }
}

fn build<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: &cpal::StreamConfig, engine: SharedEngine, rate: u32, device_rate: u32, channels: usize) -> Result<cpal::Stream, String> {
    let mut pull = Pull::new(engine, rate, device_rate);
    let (mut stereo, mut mixed) = (Vec::<f32>::new(), Vec::<f32>::new());
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                let frames = data.len() / channels.max(1);
                stereo.resize(frames * 2, 0.0);
                mixed.resize(data.len(), 0.0);
                pull.fill(&mut stereo);
                spread(&stereo, channels, &mut mixed);
                for (d, m) in data.iter_mut().zip(&mixed) {
                    *d = T::from_sample(*m);
                }
            },
            |e| eprintln!("music: audio stream error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_is_spread_over_any_number_of_device_channels() {
        let stereo = [0.2, 0.6, -0.4, 0.4];
        let mut mono = [0.0; 2];
        spread(&stereo, 1, &mut mono);
        assert_eq!(mono, [0.4, 0.0]);
        let mut two = [9.0; 4];
        spread(&stereo, 2, &mut two);
        assert_eq!(two, stereo);
        let mut six = [9.0; 12];
        spread(&stereo, 6, &mut six);
        assert_eq!(six, [0.2, 0.6, 0.0, 0.0, 0.0, 0.0, -0.4, 0.4, 0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn it_is_listed_and_without_a_device_it_says_so_instead_of_failing_hard() {
        assert!(crate::backend::available_names().contains(&"cpal"));
        // on a machine with a sound card this opens it (and closes it again at once); without one it is an error
        let engine = std::sync::Arc::new(std::sync::Mutex::new(crate::Engine::with_sfx(44_100)));
        match CpalBackend.start(engine, 44_100) {
            Ok(running) => drop(running),
            Err(e) => assert!(!e.is_empty()),
        }
    }
}
