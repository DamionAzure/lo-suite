//! Playing a music file while it is being decoded, so that a long one does not have to fit in memory and starts at
//! once (feature `decode`).
//!
//! [`open`] gives two ends. The [`FileSource`] goes to the engine ([`Engine::play_source`](crate::Engine::play_source));
//! the [`FileHandle`] stays with the program, which reads from it what the file is (title, length, cover picture) and
//! where it has got to, and can jump about in it. A thread of its own reads and decodes a couple of seconds ahead.
//!
//! Read: WAV, AIFF, CAF, FLAC, MP1/2/3, Ogg (Vorbis, Opus), AAC, MP4/M4A (AAC-LC, ALAC, Opus; a video file plays its
//! sound), and WebM/MKV (Vorbis, Opus, AAC). Not WMA.

use crate::engine::Source;
use crate::resample::Resampler;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, CODEC_TYPE_OPUS, CodecParameters, Decoder as Codec, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey, StandardVisualKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// The file name endings worth offering to open.
pub const EXTENSIONS: [&str; 18] =
    ["mp3", "mp2", "mp1", "flac", "wav", "aif", "aiff", "m4a", "m4b", "mp4", "m4v", "aac", "ogg", "oga", "opus", "webm", "mka", "caf"];

/// Is this a file this build can be expected to play, by its name?
pub fn is_music(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// What a file says about itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// How long it is, if the file says.
    pub seconds: Option<f64>,
    /// An embedded cover picture, as stored (usually JPEG or PNG).
    pub picture: Option<Arc<Vec<u8>>>,
}

/// A cover bigger than this is left alone.
const MAX_PICTURE: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct State {
    /// Decoded and waiting, interleaved stereo at the engine's rate.
    ahead: VecDeque<f32>,
    /// Where in the song the first waiting frame is, in frames at the engine's rate.
    at: u64,
    /// A jump asked for, in seconds.
    seek: Option<f64>,
    info: Option<Info>,
    error: Option<String>,
    /// The decoder has reached the end.
    done: bool,
    /// The source has been dropped: the thread goes home.
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// The end the engine plays. Dropping it stops the decoding.
pub struct FileSource {
    shared: Arc<Shared>,
    rate: u32,
}

/// The end the program keeps.
#[derive(Clone)]
pub struct FileHandle {
    shared: Arc<Shared>,
    rate: u32,
}

impl FileHandle {
    /// What the file is, once it has been looked at (a moment after [`open`]).
    pub fn info(&self) -> Option<Info> {
        self.shared.lock().info.clone()
    }

    /// Why it cannot be played.
    pub fn error(&self) -> Option<String> {
        self.shared.lock().error.clone()
    }

    /// How far into the song the sound has got.
    pub fn seconds(&self) -> f64 {
        let s = self.shared.lock();
        s.seek.unwrap_or(s.at as f64 / self.rate as f64)
    }

    /// Jump to this many seconds from the start.
    pub fn seek(&self, seconds: f64) {
        let mut s = self.shared.lock();
        let end = s.info.as_ref().and_then(|i| i.seconds).map_or(f64::MAX, |d| (d - 0.25).max(0.0));
        s.seek = Some(seconds.clamp(0.0, end));
        s.ahead.clear();
        s.done = false;
        self.shared.wake.notify_one();
    }

    /// Has all of it been played (or can it not be)?
    pub fn finished(&self) -> bool {
        let s = self.shared.lock();
        s.done && s.ahead.is_empty() && s.seek.is_none()
    }
}

impl Source for FileSource {
    fn read(&mut self, out: &mut [f32]) -> usize {
        let mut s = self.shared.lock();
        let frames = (out.len() / 2).min(s.ahead.len() / 2);
        for (to, from) in out.iter_mut().zip(s.ahead.drain(..frames * 2)) {
            *to = from;
        }
        s.at += frames as u64;
        if s.ahead.len() < self.rate as usize * 2 {
            self.shared.wake.notify_one();
        }
        frames
    }

    fn finished(&self) -> bool {
        let s = self.shared.lock();
        s.done && s.ahead.is_empty() && s.seek.is_none()
    }
}

impl Drop for FileSource {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_one();
    }
}

/// Start reading `path` for an engine running at `rate`. This returns at once; a file that cannot be read says so
/// through [`FileHandle::error`].
pub fn open(path: impl Into<PathBuf>, rate: u32) -> (FileSource, FileHandle) {
    let shared = Arc::new(Shared::default());
    let path = path.into();
    let theirs = shared.clone();
    let rate = rate.max(1);
    let started = std::thread::Builder::new().name("music-file".into()).spawn(move || {
        // a decoder that trips over a damaged file must still leave a finished stream behind
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&path, rate, &theirs)));
        let problem = match result {
            Ok(Ok(())) => return,
            Ok(Err(e)) => e,
            Err(_) => "the file is damaged".to_string(),
        };
        let mut s = theirs.lock();
        s.error = Some(problem);
        s.done = true;
    });
    if let Err(e) = started {
        let mut s = shared.lock();
        s.error = Some(format!("no thread to read the file with: {e}"));
        s.done = true;
    }
    (FileSource { shared: shared.clone(), rate }, FileHandle { shared, rate })
}

/// The first 19 bytes and more of an Ogg Opus stream's identification header, checked.
/// Gives the channel count, the frames of lead-in to drop and the gain to apply.
pub(crate) fn opus_head(head: &[u8]) -> Result<(usize, usize, f32), String> {
    // "OpusHead", version, channel count, pre-skip, input rate, output gain, mapping family
    if head.len() < 19 || &head[..8] != b"OpusHead" {
        return Err("the Opus header is damaged".into());
    }
    let channels = head[9] as usize;
    if head[18] != 0 || !(1..=2).contains(&channels) {
        return Err(format!("only mono and stereo Opus is supported, this file has {channels} channels"));
    }
    // Ogg and WebM hold version 1, little-endian. From MP4, symphonia hands over the `dOps` box as it was:
    // version 0, big-endian.
    let pair = |i: usize| if head[8] == 0 { [head[i + 1], head[i]] } else { [head[i], head[i + 1]] };
    let pre_skip = u16::from_le_bytes(pair(10)) as usize;
    let gain = 10f32.powf(i16::from_le_bytes(pair(16)) as f32 / (20.0 * 256.0));
    Ok((channels, pre_skip, gain))
}

/// Opus as it sits in MP4 (the `dOps` box) or WebM (the Ogg header itself) to the same three numbers.
fn opus_setup(params: &CodecParameters) -> (usize, usize, f32) {
    if let Some(head) = params.extra_data.as_deref() {
        if let Ok(found) = opus_head(head) {
            return found;
        }
    }
    let channels = params.channels.map_or(2, |c| c.count()).clamp(1, 2);
    (channels, params.delay.unwrap_or(312) as usize, 1.0)
}

enum Decoder {
    Symphonia { codec: Box<dyn Codec>, buffer: Option<(SampleBuffer<f32>, u64)> },
    Opus { codec: Box<opus_decoder::OpusDecoder>, pcm: Vec<f32>, channels: usize, gain: f32 },
}

/// Decoded sound of one packet, as stereo, and its rate.
struct Block {
    stereo: Vec<f32>,
    rate: u32,
}

/// Any number of channels to two. The usual order for surround is left, right, centre, low, then the back pair.
fn to_stereo(data: &[f32], channels: usize) -> Vec<f32> {
    match channels {
        1 => data.iter().flat_map(|&v| [v, v]).collect(),
        2 => data.to_vec(),
        n => data
            .chunks_exact(n.max(1))
            .flat_map(|f| {
                let centre = if n == 3 || n >= 5 { f[2] * 0.707 } else { 0.0 };
                let back = match n {
                    4 => (f[2], f[3]),
                    5 => (f[3], f[4]),
                    6.. => (f[4], f[5]),
                    _ => (0.0, 0.0),
                };
                [(f[0] + centre + back.0 * 0.707) * 0.6, (f[1] + centre + back.1 * 0.707) * 0.6]
            })
            .collect(),
    }
}

impl Decoder {
    fn new(params: &CodecParameters) -> Result<Decoder, String> {
        if params.codec == CODEC_TYPE_OPUS {
            let (channels, _, gain) = opus_setup(params);
            let codec = opus_decoder::OpusDecoder::new(48_000, channels).map_err(|e| format!("Opus: {e}"))?;
            let pcm = vec![0.0; codec.max_frame_size_per_channel() * channels];
            return Ok(Decoder::Opus { codec: Box::new(codec), pcm, channels, gain });
        }
        let codec = symphonia::default::get_codecs().make(params, &DecoderOptions::default()).map_err(|e| match e {
            SymError::Unsupported(_) => "this audio codec is not supported".to_string(),
            e => format!("cannot decode: {e}"),
        })?;
        Ok(Decoder::Symphonia { codec, buffer: None })
    }

    /// `None`: a bad packet, to be passed over.
    fn decode(&mut self, packet: &symphonia::core::formats::Packet) -> Result<Option<Block>, String> {
        match self {
            Decoder::Symphonia { codec, buffer } => match codec.decode(packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let room = decoded.capacity() as u64;
                    if buffer.as_ref().is_none_or(|b| b.1 < room * spec.channels.count() as u64) {
                        *buffer = Some((SampleBuffer::new(room, spec), room * spec.channels.count() as u64));
                    }
                    let Some((b, _)) = buffer else { return Ok(None) };
                    b.copy_interleaved_ref(decoded);
                    Ok(Some(Block { stereo: to_stereo(b.samples(), spec.channels.count()), rate: spec.rate }))
                }
                Err(SymError::DecodeError(_)) => Ok(None),
                Err(e) => Err(format!("decoding: {e}")),
            },
            Decoder::Opus { codec, pcm, channels, gain } => match codec.decode_float(&packet.data, pcm, false) {
                Ok(n) => {
                    let data: Vec<f32> = pcm[..n * *channels].iter().map(|v| v * *gain).collect();
                    Ok(Some(Block { stereo: to_stereo(&data, *channels), rate: 48_000 }))
                }
                Err(_) => Ok(None),
            },
        }
    }

    fn reset(&mut self) {
        match self {
            Decoder::Symphonia { codec, .. } => codec.reset(),
            Decoder::Opus { codec, .. } => codec.reset(),
        }
    }
}

/// Put what a set of tags says into `info`, where nothing is there yet.
fn read_tags(revision: &MetadataRevision, info: &mut Info) {
    for tag in revision.tags() {
        let slot = match tag.std_key {
            Some(StandardTagKey::TrackTitle) => &mut info.title,
            Some(StandardTagKey::Artist) => &mut info.artist,
            Some(StandardTagKey::Album) => &mut info.album,
            _ => continue,
        };
        let text = tag.value.to_string();
        let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
        if slot.is_none() && !text.is_empty() {
            *slot = Some(text.chars().take(200).collect());
        }
    }
    let visuals = revision.visuals();
    let front = visuals.iter().find(|v| v.usage == Some(StandardVisualKey::FrontCover)).or_else(|| visuals.first());
    if let Some(v) = front.filter(|v| info.picture.is_none() && v.data.len() <= MAX_PICTURE) {
        info.picture = Some(Arc::new(v.data.to_vec()));
    }
}

struct File {
    format: Box<dyn FormatReader>,
    track: u32,
    decoder: Decoder,
    info: Info,
    /// Seconds per tick of the container's clock.
    tick: Option<symphonia::core::units::TimeBase>,
    /// Frames to drop from the front (Opus lead-in), at 48 kHz.
    lead_in: usize,
}

fn look(path: &Path) -> Result<File, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("cannot open the file: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&e.to_ascii_lowercase());
    }
    let options = FormatOptions { enable_gapless: true, ..Default::default() };
    let mut probed = symphonia::default::get_probe().format(&hint, mss, &options, &MetadataOptions::default()).map_err(|e| match e {
        SymError::Unsupported(_) => "not a sound format this program reads".to_string(),
        e => format!("cannot read the file: {e}"),
    })?;
    let mut info = Info::default();
    // tags in front of the sound (ID3) are found by the probe, the others by the container
    if let Some(mut found) = probed.metadata.get() {
        if let Some(revision) = found.skip_to_latest() {
            read_tags(revision, &mut info);
        }
    }
    let mut format = probed.format;
    if let Some(revision) = format.metadata().skip_to_latest() {
        read_tags(revision, &mut info);
    }
    // a video file holds tracks this program has no decoder for: take the first it can play
    let mut problem = "the file has no sound in it".to_string();
    let mut chosen = None;
    for track in format.tracks().iter().filter(|t| t.codec_params.codec != CODEC_TYPE_NULL) {
        match Decoder::new(&track.codec_params) {
            Ok(decoder) => {
                chosen = Some((track.id, decoder, track.codec_params.clone()));
                break;
            }
            Err(e) => problem = e,
        }
    }
    let Some((track, decoder, params)) = chosen else { return Err(problem) };
    let lead_in = if params.codec == CODEC_TYPE_OPUS { opus_setup(&params).1 } else { 0 };
    info.seconds = match (params.time_base, params.n_frames) {
        (Some(base), Some(frames)) => {
            let t = base.calc_time(frames);
            Some(t.seconds as f64 + t.frac)
        }
        (None, Some(frames)) => params.sample_rate.map(|r| frames as f64 / r as f64),
        _ => None,
    }
    .map(|s| (s - lead_in as f64 / 48_000.0).max(0.0));
    Ok(File { format, track, decoder, info, tick: params.time_base, lead_in })
}

/// The decoding thread: read ahead, jump when asked, until the source is dropped.
fn run(path: &Path, rate: u32, shared: &Shared) -> Result<(), String> {
    let mut file = look(path)?;
    shared.lock().info = Some(file.info.clone());
    // about two seconds of stereo
    let enough = rate as usize * 4;
    let mut resampler: Option<(u32, Resampler)> = None;
    let mut out: Vec<f32> = Vec::new();
    // frames (at the file's rate) still to be thrown away
    let mut skip = file.lead_in;
    let mut heard = false;
    loop {
        let jump = {
            let mut s = shared.lock();
            while !s.closed && s.seek.is_none() && (s.done || s.ahead.len() >= enough) {
                s = shared.wake.wait(s).unwrap_or_else(|p| p.into_inner());
            }
            if s.closed {
                return Ok(());
            }
            s.seek
        };
        if let Some(seconds) = jump {
            let time = Time::new(seconds.floor() as u64, seconds.fract());
            let landed = file.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(file.track) });
            file.decoder.reset();
            if let Some((_, r)) = &mut resampler {
                r.reset();
            }
            // the reader lands at or before the place asked for; drop the frames in between
            let over = match (landed, file.tick) {
                (Ok(to), Some(base)) => {
                    let actual = base.calc_time(to.actual_ts);
                    (seconds - (actual.seconds as f64 + actual.frac)).max(0.0)
                }
                _ => 0.0,
            };
            let source_rate = resampler.as_ref().map_or(rate, |r| r.0);
            skip = (over * source_rate as f64) as usize;
            let mut s = shared.lock();
            // another jump may have been asked for while this one was being made
            if s.seek == Some(seconds) {
                s.seek = None;
                s.done = false;
                s.at = (seconds * rate as f64) as u64;
                s.ahead.clear();
            }
            continue;
        }
        let packet = match file.format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                out.clear();
                if let Some((_, r)) = &mut resampler {
                    r.flush(&mut out);
                }
                let mut s = shared.lock();
                if s.seek.is_none() {
                    s.ahead.extend(out.iter().copied());
                    s.done = true;
                }
                if !heard {
                    return Err("there is no sound in the file".into());
                }
                continue;
            }
            Err(SymError::ResetRequired) => return Err("the file changes format part way".into()),
            Err(e) => return Err(format!("reading the file: {e}")),
        };
        if packet.track_id() != file.track {
            continue;
        }
        let Some(block) = file.decoder.decode(&packet)? else { continue };
        if block.rate == 0 || block.stereo.is_empty() {
            continue;
        }
        let drop = skip.min(block.stereo.len() / 2);
        skip -= drop;
        if resampler.as_ref().is_none_or(|r| r.0 != block.rate) {
            resampler = Some((block.rate, Resampler::new(block.rate, rate)));
        }
        out.clear();
        if let Some((_, r)) = &mut resampler {
            r.push(&block.stereo[drop * 2..], &mut out);
        }
        heard |= !out.is_empty();
        let mut s = shared.lock();
        // after a jump these are from the wrong place
        if s.seek.is_none() {
            s.ahead.extend(out.iter().copied());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    /// Read the whole of a source as the sound card would, waiting for the decoder when it is behind.
    fn drain(source: &mut FileSource) -> Vec<f32> {
        let mut all = Vec::new();
        let mut piece = [0.0f32; 1024];
        for _ in 0..20_000 {
            let n = source.read(&mut piece);
            all.extend_from_slice(&piece[..n * 2]);
            if source.finished() {
                return all;
            }
            if n == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        panic!("the file never ended");
    }

    fn wait_for(what: &str, done: impl Fn() -> bool) {
        for _ in 0..5000 {
            if done() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("{what}: never happened");
    }

    /// The pitch of the left channel between two moments, by counting rising crossings.
    fn pitch(sound: &[f32], rate: u32, from: f32, to: f32) -> f32 {
        let (a, b) = ((from * rate as f32) as usize, (to * rate as f32) as usize);
        let rises = (a..b - 1).filter(|&i| sound[i * 2] <= 0.0 && sound[i * 2 + 2] > 0.0).count();
        rises as f32 / (to - from)
    }

    #[test]
    fn every_kind_of_file_plays_at_the_engines_rate() {
        let files = [
            "tone.mp3", "tone.flac", "tone.ogg", "tone.opus", "tone-mono.opus", "tone.m4a", "tone.aac", "tone.aiff",
            "alac.m4a", "tone.webm", "opus.mp4", "video.mp4",
        ];
        for file in files {
            for rate in [44_100, 48_000] {
                let (mut source, handle) = open(fixture(file), rate);
                let sound = drain(&mut source);
                assert_eq!(handle.error(), None, "{file}");
                let long = sound.len() as f32 / 2.0 / rate as f32;
                assert!((long - 0.6).abs() < 0.12, "{file} at {rate}: {long} s");
                let hz = pitch(&sound, rate, 0.1, 0.5);
                assert!((hz - 440.0).abs() < 12.0, "{file} at {rate}: {hz} Hz");
                assert!(handle.finished() && (handle.seconds() - long as f64).abs() < 1e-3, "{file}");
            }
        }
    }

    #[test]
    fn names_artist_album_length_and_cover_are_read() {
        for file in ["tagged.mp3", "tagged.flac", "tagged.m4a"] {
            let (_source, handle) = open(fixture(file), 44_100);
            wait_for(file, || handle.info().is_some());
            let info = handle.info().unwrap();
            assert_eq!(
                (info.title.as_deref(), info.artist.as_deref(), info.album.as_deref()),
                (Some("Night Drive"), Some("The Tones"), Some("Test Pressing")),
                "{file}"
            );
            assert!(info.seconds.is_some_and(|s| (s - 0.6).abs() < 0.12), "{file}: {:?}", info.seconds);
            assert!(info.picture.is_some_and(|p| p.starts_with(b"\x89PNG")), "{file}");
        }
    }

    #[test]
    fn jumping_lands_where_asked_even_after_the_end() {
        // a second at 440 Hz, then a second at 880
        for file in ["two.mp3", "two.m4a", "two.flac"] {
            let (mut source, handle) = open(fixture(file), 44_100);
            wait_for(file, || handle.info().is_some());
            handle.seek(1.25);
            assert_eq!(handle.seconds(), 1.25);
            let sound = drain(&mut source);
            let long = sound.len() as f32 / 2.0 / 44_100.0;
            assert!((long - 0.75).abs() < 0.1, "{file}: {long} s left");
            let hz = pitch(&sound, 44_100, 0.05, 0.6);
            assert!((hz - 880.0).abs() < 20.0, "{file}: {hz} Hz");
            // back to the start once it has finished
            handle.seek(0.0);
            assert!(!handle.finished());
            let again = drain(&mut source);
            assert!((again.len() as f32 / 2.0 / 44_100.0 - 2.0).abs() < 0.12, "{file}");
            assert!((pitch(&again, 44_100, 0.2, 0.8) - 440.0).abs() < 12.0, "{file}");
        }
    }

    #[test]
    fn what_cannot_be_played_says_why_and_is_finished() {
        let junk = std::env::temp_dir().join(format!("lo-stream-junk-{}.mp3", std::process::id()));
        std::fs::write(&junk, b"this is not music at all").unwrap();
        for path in [junk.clone(), fixture("no such file.flac")] {
            let (mut source, handle) = open(&path, 44_100);
            assert!(drain(&mut source).is_empty());
            assert!(handle.error().is_some(), "{}", path.display());
        }
        let _ = std::fs::remove_file(junk);
    }

    #[test]
    fn music_files_are_known_by_their_names() {
        assert!(is_music(Path::new("A Song.FLAC")) && is_music(Path::new("/x/y.mp4")));
        assert!(!is_music(Path::new("cover.jpg")) && !is_music(Path::new("flac")) && !is_music(Path::new("old.wma")));
    }
}
