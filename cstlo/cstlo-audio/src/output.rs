//! Playing the engine through the sound card (feature `output`, which brings in rodio), and reading
//! ogg, mp3, flac and wav stems.
use crate::backend::{Audio, Backend, Running, SharedEngine};
use crate::engine::Engine;
use crate::render::Loader;
use crate::sample::Sample;
use rodio::{OutputStream, Sink, Source};
use std::path::PathBuf;


pub use crate::backend::{RATE, open_or_silent, open_sfx_or_silent};
const BLOCK: usize = 1024;

/// Pulls sound from the engine a block at a time.
pub struct EngineSource {
    engine: SharedEngine,
    rate: u32,
    buf: Vec<f32>,
    pos: usize,
}

impl EngineSource {
    pub fn new(engine: SharedEngine, rate: u32) -> EngineSource {
        EngineSource { engine, rate, buf: vec![0.0; BLOCK * 2], pos: BLOCK * 2 }
    }
}

impl Iterator for EngineSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.pos >= self.buf.len() {
            self.engine.lock().unwrap_or_else(|p| p.into_inner()).render(&mut self.buf);
            self.pos = 0;
        }
        self.pos += 1;
        Some(self.buf[self.pos - 1])
    }
}

impl Source for EngineSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

/// The sample rate the default output runs at. An engine started at this rate is not converted again on the way to
/// the speakers.
pub fn device_rate() -> Option<u32> {
    use rodio::cpal::traits::HostTrait;
    let device = rodio::cpal::default_host().default_output_device()?;
    rodio::DeviceTrait::default_output_config(&device).ok().map(|c| c.sample_rate().0)
}

/// The rodio backend: plays the engine through the system's default output.
pub struct RodioBackend;

struct RodioRunning {
    _stream: OutputStream,
    _sink: Sink,
}

impl Backend for RodioBackend {
    fn name(&self) -> &'static str {
        "rodio"
    }

    fn start(&self, engine: SharedEngine, rate: u32) -> Result<Running, String> {
        let (stream, handle) = OutputStream::try_default().map_err(|e| e.to_string())?;
        let sink = Sink::try_new(&handle).map_err(|e| e.to_string())?;
        sink.append(EngineSource::new(engine, rate));
        Ok(Box::new(RodioRunning { _stream: stream, _sink: sink }))
    }
}

impl Audio {
    /// Open the default output through rodio with an engine of your own.
    pub fn start(engine: Engine) -> Result<Audio, String> {
        Audio::start_with(&RodioBackend, engine)
    }

    /// Open the sound card at once and load the built-in music in the background; whatever the game asks for in
    /// the meantime (a track, an intensity) is kept and starts as soon as the music is ready.
    pub fn start_builtin() -> Result<Audio, String> {
        let audio = Audio::start(Engine::with_sfx(RATE))?;
        audio.music().load_builtin_in_background();
        Ok(audio)
    }

    /// Open the sound card with just the built-in sound effects, which are ready at once.
    pub fn start_sfx() -> Result<Audio, String> {
        Audio::start(Engine::with_sfx(RATE))
    }
}

/// Reads stems from a folder: wav, flac, mp3 and ogg.
pub struct RodioLoader(pub PathBuf);

impl Loader for RodioLoader {
    fn load(&self, path: &str) -> Result<Sample, String> {
        let full = self.0.join(path);
        let file = std::fs::File::open(&full).map_err(|e| format!("{}: {e}", full.display()))?;
        let dec = rodio::Decoder::new(std::io::BufReader::new(file)).map_err(|e| format!("{}: {e}", full.display()))?;
        let (ch, rate) = (dec.channels() as usize, dec.sample_rate());
        let data: Vec<f32> = dec.convert_samples::<f32>().collect();
        if data.is_empty() {
            return Err(format!("{}: no audio in the file", full.display()));
        }
        Ok(Sample::from_interleaved(rate, ch, &data))
    }
}

/// A [`Music`] for a game's own folder of scores and stems (`*.music` files, read in name order after the
/// built-in ones, so yours replace the built-in tracks of the same name).
pub fn load_folder(engine: &mut Engine, dir: &std::path::Path) -> Result<usize, String> {
    let mut files: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "music")).collect();
    files.sort();
    for f in &files {
        let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        engine.load_text(&text, &RodioLoader(dir.to_path_buf())).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok(files.len())
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_source_delivers_exactly_what_the_engine_renders() {
        let mut a = Engine::new(8000);
        a.load_text("track t\n tempo 240\n layer p\n  chords C", &crate::render::NoFiles).unwrap();
        let mut b = Engine::new(8000);
        b.load_text("track t\n tempo 240\n layer p\n  chords C", &crate::render::NoFiles).unwrap();
        a.play("t").unwrap();
        b.play("t").unwrap();
        let mut want = vec![0.0; 6000];
        b.render(&mut want);
        let mut src = EngineSource::new(Arc::new(Mutex::new(a)), 8000);
        let got: Vec<f32> = (&mut src).take(6000).collect();
        assert_eq!(got, want);
        assert_eq!((src.channels(), src.sample_rate()), (2, 8000));
    }

    #[test]
    fn a_muted_start_opens_nothing_and_is_silent() {
        let (audio, music) = open_or_silent(true);
        assert!(audio.is_none() && !music.is_active());
    }

    #[test]
    fn stems_are_read_from_wav_files_by_the_rodio_loader_and_folders_of_scores_load() {
        let dir = std::env::temp_dir().join(format!("lo-audio-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tone: Vec<f32> = (0..4000).map(|i| 0.3 * (i as f32 * 0.1).sin()).collect();
        std::fs::write(dir.join("v.wav"), Sample::from_mono(8000, &tone).to_wav()).unwrap();
        let s = RodioLoader(dir.clone()).load("v.wav").unwrap();
        assert_eq!((s.rate, s.frames()), (8000, 4000));
        assert!((s.peak() - 0.3).abs() < 0.01);
        assert!(RodioLoader(dir.clone()).load("none.wav").is_err());
        std::fs::write(dir.join("a.music"), "track mine\n tempo 120\n bars 1\n layer v\n  file v.wav\n  stem_bars 1").unwrap();
        let mut e = Engine::new(8000);
        assert_eq!(load_folder(&mut e, &dir).unwrap(), 1);
        assert_eq!(e.track_names(), vec!["mine"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
