//! Play the cstlo-audio engine through Bevy's audio.
//!
//! ```ignore
//! app.add_audio_source::<EngineAudio>();                       // once, at start-up
//! fn setup(mut commands: Commands, mut sources: ResMut<Assets<EngineAudio>>) {
//!     let music = cstlo_audio::Music::from_engine(cstlo_audio::Engine::with_sfx(44_100));
//!     music.load_builtin_in_background();
//!     music.play("explore");
//!     commands.spawn(AudioPlayer(sources.add(EngineAudio::new(music.clone()))));
//!     commands.insert_resource(MusicHandle(music));            // keep it to steer the music from systems
//! }
//! ```
//! Bevy owns the sound card; this supplies one never-ending stereo source that Bevy mixes with its own sounds.
use bevy_asset::Asset;
use bevy_audio::Decodable;
use bevy_reflect::TypePath;
use cstlo_audio::Music;
use cstlo_audio::backend::{Pull, SharedEngine};
use std::num::NonZero;

/// The engine as a Bevy audio asset.
#[derive(Asset, TypePath)]
pub struct EngineAudio {
    engine: SharedEngine,
    rate: u32,
}

impl EngineAudio {
    /// `None` if `music` is the silent handle (it has no engine to play).
    pub fn try_new(music: &Music) -> Option<EngineAudio> {
        Some(EngineAudio { engine: music.shared_engine()?, rate: music.with(|e| e.rate())? })
    }

    /// Like [`try_new`](Self::try_new); panics on a silent handle.
    pub fn new(music: Music) -> EngineAudio {
        EngineAudio::try_new(&music).expect("EngineAudio needs a Music that has an engine, not Music::silent()")
    }
}

impl Decodable for EngineAudio {
    type Decoder = EngineDecoder;

    fn decoder(&self) -> EngineDecoder {
        EngineDecoder { pull: Pull::new(self.engine.clone(), self.rate, self.rate), rate: self.rate, buf: vec![0.0; 2048], pos: 2048 }
    }
}

/// A rodio source that pulls blocks of stereo from the engine.
pub struct EngineDecoder {
    pull: Pull,
    rate: u32,
    buf: Vec<f32>,
    pos: usize,
}

impl Iterator for EngineDecoder {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<rodio::Sample> {
        if self.pos >= self.buf.len() {
            self.pull.fill(&mut self.buf);
            self.pos = 0;
        }
        self.pos += 1;
        Some(self.buf[self.pos - 1] as rodio::Sample)
    }
}

impl rodio::Source for EngineDecoder {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        NonZero::new(2).expect("2 is not 0")
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        NonZero::new(self.rate.max(1)).expect("max(1) is not 0")
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::Source;

    #[test]
    fn the_decoder_delivers_what_the_engine_renders_as_a_stereo_source_at_the_engines_rate() {
        let make = || {
            let mut e = cstlo_audio::Engine::with_sfx(44_100);
            e.sfx("hit", 1.0).unwrap();
            Music::from_engine(e)
        };
        let asset = EngineAudio::new(make());
        let mut dec = asset.decoder();
        assert_eq!((dec.channels().get(), dec.sample_rate().get()), (2, 44_100));
        assert!(dec.total_duration().is_none() && dec.current_span_len().is_none());
        let got: Vec<f32> = (&mut dec).take(5000).map(|x| x as f32).collect();
        let mut want = vec![0.0; 5000];
        make().with(|e| e.render(&mut want));
        assert_eq!(got, want);
        assert!(got.iter().any(|x| x.abs() > 0.1));
        assert!(EngineAudio::try_new(&Music::silent()).is_none());
    }
}
