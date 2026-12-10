//! Sound for the air game: plays the events the game raises ([`cstlo::air::Sfx`]).
//!
//! Every effect is synthesized in code by default; a folder of `wav`, `flac` or `mp3` files named after the
//! effects (`gun.wav`, `boom.flac`, `win.mp3` ... see [`cstlo::air::Sfx::name`]) replaces any of them.
//! Playback goes through the [`Output`] trait: rodio when built with the `sound` feature (the default),
//! nothing otherwise, and a recorder in the tests.

use cstlo::air::{SAMPLE_RATE, Sfx, find_sound_file, synth};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Decoded audio: interleaved f32 samples.
#[derive(Clone)]
pub struct Clip {
    pub channels: u16,
    pub rate: u32,
    pub samples: std::sync::Arc<Vec<f32>>,
}

/// Something that can play a clip at a volume (0..1).
pub trait Output {
    fn play(&mut self, clip: &Clip, volume: f32);
}

pub struct Sound {
    out: Option<Box<dyn Output>>,
    bank: HashMap<Sfx, Clip>,
    last: HashMap<Sfx, f64>,
    clock: f64,
    pub muted: bool,
    /// Effects replaced by your own files.
    pub from_files: Vec<Sfx>,
}

impl Sound {
    /// No audio device: events are dropped.
    pub fn silent() -> Sound {
        Sound {
            out: None,
            bank: HashMap::new(),
            last: HashMap::new(),
            clock: 0.0,
            muted: false,
            from_files: vec![],
        }
    }

    /// Play through `out`, with the synthesized effects and any files found in `dir`.
    pub fn with_output(out: Box<dyn Output>, dir: Option<&Path>) -> Sound {
        let mut s = Sound::silent();
        s.out = Some(out);
        for sfx in Sfx::ALL {
            let mut clip = Clip {
                channels: 1,
                rate: SAMPLE_RATE,
                samples: std::sync::Arc::new(synth(sfx)),
            };
            if let Some(path) = dir.and_then(|d| find_sound_file(d, sfx)) {
                match decode(&path) {
                    Ok(c) => {
                        clip = c;
                        s.from_files.push(sfx);
                    }
                    Err(e) => eprintln!(
                        "sound: cannot read {}: {e} (using the built-in effect)",
                        path.display()
                    ),
                }
            }
            s.bank.insert(sfx, clip);
        }
        s
    }

    /// Open the default audio device (rodio) and load the effects. Falls back to silence with a message.
    pub fn open(dir: Option<&Path>) -> Sound {
        #[cfg(feature = "sound")]
        {
            match RodioOut::new() {
                Ok(o) => return Sound::with_output(Box::new(o), dir),
                Err(e) => eprintln!("sound: no audio device ({e}); playing silently"),
            }
        }
        #[cfg(not(feature = "sound"))]
        eprintln!("sound: built without the `sound` feature; playing silently");
        let _ = dir;
        Sound::silent()
    }

    pub fn is_active(&self) -> bool {
        self.out.is_some()
    }

    /// Play the events of a `dt`-second slice of the game, skipping repeats that are too close together.
    pub fn play(&mut self, events: Vec<Sfx>, dt: f64) {
        self.clock += dt;
        for sfx in events {
            if self.muted || self.out.is_none() {
                continue;
            }
            if self
                .last
                .get(&sfx)
                .is_some_and(|t| self.clock - t < sfx.min_gap())
            {
                continue;
            }
            self.last.insert(sfx, self.clock);
            if let (Some(out), Some(clip)) = (self.out.as_mut(), self.bank.get(&sfx)) {
                out.play(clip, sfx.volume());
            }
        }
    }
}

/// The folder to look for sounds in: `--sounds DIR`, else `CSTLO_SOUNDS`, else `./sounds` when it exists.
pub fn sounds_dir(arg: Option<String>) -> Option<PathBuf> {
    let d = arg
        .or_else(|| std::env::var("CSTLO_SOUNDS").ok())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("sounds"));
    d.is_dir().then_some(d)
}

#[cfg(feature = "sound")]
fn decode(path: &Path) -> Result<Clip, String> {
    use rodio::Source;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let dec = rodio::Decoder::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
    let (channels, rate) = (dec.channels(), dec.sample_rate());
    let samples: Vec<f32> = dec.convert_samples::<f32>().collect();
    if samples.is_empty() {
        return Err("no audio in the file".into());
    }
    Ok(Clip {
        channels,
        rate,
        samples: std::sync::Arc::new(samples),
    })
}

#[cfg(not(feature = "sound"))]
fn decode(_path: &Path) -> Result<Clip, String> {
    Err("built without the `sound` feature".into())
}

#[cfg(feature = "sound")]
struct RodioOut {
    _stream: rodio::OutputStream,
    handle: rodio::OutputStreamHandle,
}

#[cfg(feature = "sound")]
impl RodioOut {
    fn new() -> Result<RodioOut, String> {
        let (_stream, handle) = rodio::OutputStream::try_default().map_err(|e| e.to_string())?;
        Ok(RodioOut { _stream, handle })
    }
}

#[cfg(feature = "sound")]
impl Output for RodioOut {
    fn play(&mut self, clip: &Clip, volume: f32) {
        let _ = self.handle.play_raw(ClipSource {
            samples: clip.samples.clone(),
            pos: 0,
            channels: clip.channels,
            rate: clip.rate,
            gain: volume,
        });
    }
}

/// Plays a clip straight out of its shared buffer, so playing an effect copies nothing.
#[cfg(feature = "sound")]
struct ClipSource {
    samples: std::sync::Arc<Vec<f32>>,
    pos: usize,
    channels: u16,
    rate: u32,
    gain: f32,
}

#[cfg(feature = "sound")]
impl Iterator for ClipSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        let s = self.samples.get(self.pos)?;
        self.pos += 1;
        Some(s * self.gain)
    }
}

#[cfg(feature = "sound")]
impl rodio::Source for ClipSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        Some(std::time::Duration::from_secs_f64(
            self.samples.len() as f64 / (self.rate as f64 * self.channels as f64),
        ))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    /// Records what would have been played.
    pub struct Recorder(pub Rc<RefCell<Vec<(usize, f32)>>>);
    impl Output for Recorder {
        fn play(&mut self, clip: &Clip, volume: f32) {
            self.0.borrow_mut().push((clip.samples.len(), volume));
        }
    }

    #[test]
    fn plays_events_rate_limits_repeats_and_honours_mute() {
        let log = Rc::new(RefCell::new(vec![]));
        let mut s = Sound::with_output(Box::new(Recorder(log.clone())), None);
        assert!(s.is_active());
        s.play(vec![Sfx::Boom, Sfx::Win], 0.016);
        assert_eq!(log.borrow().len(), 2);
        s.play(vec![Sfx::Boom], 0.016); // 16 ms later: too soon for another boom
        assert_eq!(log.borrow().len(), 2);
        s.play(vec![Sfx::Boom], 0.2);
        assert_eq!(log.borrow().len(), 3);
        s.muted = true;
        s.play(vec![Sfx::Win], 5.0);
        assert_eq!(log.borrow().len(), 3, "muted");
        let mut silent = Sound::silent();
        silent.play(vec![Sfx::Win], 1.0);
        assert!(!silent.is_active());
    }

    #[cfg(feature = "sound")]
    fn write_wav(path: &Path, samples: &[i16]) {
        let mut b = Vec::new();
        let data = (samples.len() * 2) as u32;
        b.extend(b"RIFF");
        b.extend((36 + data).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(8000u32.to_le_bytes());
        b.extend(16000u32.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(data.to_le_bytes());
        for s in samples {
            b.extend(s.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    }

    #[cfg(feature = "sound")]
    #[test]
    fn your_wav_files_replace_the_built_in_effects() {
        let d = std::env::temp_dir().join(format!("cstlo-air-snd-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        write_wav(
            &d.join("gun.wav"),
            &(0..800)
                .map(|i| ((i * 40) % 20000) as i16)
                .collect::<Vec<_>>(),
        );
        std::fs::write(d.join("boom.mp3"), b"not really an mp3").unwrap();
        let log = Rc::new(RefCell::new(vec![]));
        let mut s = Sound::with_output(Box::new(Recorder(log.clone())), Some(&d));
        assert_eq!(
            s.from_files,
            vec![Sfx::Gun],
            "the broken mp3 falls back to the built-in boom"
        );
        s.play(vec![Sfx::Gun], 0.1);
        assert_eq!(log.borrow()[0].0, 800, "the wav's own samples are played");
        s.play(vec![Sfx::Boom], 0.1);
        assert!(log.borrow()[1].0 > 5000, "built-in boom");
        std::fs::remove_dir_all(&d).ok();
    }

    #[cfg(feature = "sound")]
    #[test]
    fn wav_flac_and_mp3_files_all_decode() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("test-sounds");
        for ext in ["wav", "flac", "mp3"] {
            let c =
                decode(&dir.join(format!("tone.{ext}"))).unwrap_or_else(|e| panic!("{ext}: {e}"));
            let secs = c.samples.len() as f64 / (c.rate as f64 * c.channels as f64);
            assert!((0.25..0.45).contains(&secs), "{ext}: {secs} s");
            assert!(
                c.samples.iter().any(|x| x.abs() > 0.05),
                "{ext} is not silent"
            );
        }
    }
}
