//! Sound for the air game: plays the events the game raises ([`cstlo::air::Sfx`]).
//!
//! Every effect is synthesized in code by default; a folder of `wav`, `flac` or `mp3` files named after the
//! effects (`gun.wav`, `boom.flac`, `win.mp3` ... see [`cstlo::air::Sfx::name`]) replaces any of them.
//! Playback goes through the [`Output`] trait: the music engine's sound effects ([`EngineOut`], which uses
//! whatever backend the engine has; with the `sound` feature that is rodio), nothing otherwise, and a recorder
//! in the tests.

use cstlo::air::{SAMPLE_RATE, Sfx, find_sound_file, synth};
use cstlo_audio::{Music, backend::Audio, sample::Sample};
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

    /// Open the default audio device through the music engine and load the effects. Falls back to silence, with
    /// a message saying why.
    pub fn open(dir: Option<&Path>) -> Sound {
        match cstlo_audio::backend::open_sfx_or_silent(false) {
            (Some(audio), _) => Sound::with_output(Box::new(EngineOut::with_audio(audio)), dir),
            (None, _) => Sound::silent(),
        }
    }

    /// Play through an engine that the program already has open (its music, say), so there is only one
    /// connection to the sound card.
    pub fn with_music(music: Music, dir: Option<&Path>) -> Sound {
        if !music.is_active() {
            return Sound::silent();
        }
        Sound::with_output(Box::new(EngineOut::new(music)), dir)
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

/// Plays clips through the music engine (`cstlo-audio`), so this game shares one sound system, one device and
/// one volume with the music and with every other program that uses the engine. Each distinct clip is handed to
/// the engine the first time it is played.
pub struct EngineOut {
    music: Music,
    names: HashMap<usize, String>,
    /// The open backend, when this output opened one itself (rather than sharing a [`Music`]).
    _audio: Option<Audio>,
}

impl EngineOut {
    /// Share an engine that something else keeps open.
    pub fn new(music: Music) -> EngineOut {
        EngineOut { music, names: HashMap::new(), _audio: None }
    }

    /// Own a backend that was opened for this.
    pub fn with_audio(audio: Audio) -> EngineOut {
        EngineOut { music: audio.music(), names: HashMap::new(), _audio: Some(audio) }
    }
}

impl Output for EngineOut {
    fn play(&mut self, clip: &Clip, volume: f32) {
        let id = std::sync::Arc::as_ptr(&clip.samples) as usize;
        let music = &self.music;
        let name = self.names.entry(id).or_insert_with(|| {
            let name = format!("air-{id}");
            let sample = Sample::from_interleaved(clip.rate, clip.channels as usize, &clip.samples);
            music.with(|e| e.add_sfx(&name, sample));
            name
        });
        self.music.sfx_at(name, volume);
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

    #[test]
    fn the_air_game_plays_through_the_music_engine_and_shares_it() {
        use cstlo_audio::{Engine, backend::{Audio, Manual}};
        let manual = Manual::new();
        let audio = Audio::start_with(&manual, Engine::with_sfx(cstlo_audio::backend::RATE)).unwrap();
        let music = audio.music();
        // the program's own music engine is shared: the air game opens nothing of its own
        let mut s = Sound::with_music(music.clone(), None);
        assert!(s.is_active());
        assert!(manual.pump(512).unwrap().iter().all(|x| *x == 0.0), "quiet before anything happens");
        s.play(vec![Sfx::Boom], 0.016);
        let heard = manual.pump(4000).unwrap();
        assert!(heard.iter().any(|x| x.abs() > 0.05), "the boom comes out of the engine");
        assert_eq!(music.with(|e| e.voice_count()), Some(1), "still ringing");
        s.play(vec![Sfx::Boom], 0.016);
        assert_eq!(music.with(|e| e.voice_count()), Some(1), "rate limit still applies");
        s.muted = true;
        s.play(vec![Sfx::Win], 5.0);
        assert_eq!(music.with(|e| e.voice_count()), Some(1), "muted");
        assert!(!Sound::with_music(Music::silent(), None).is_active());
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
