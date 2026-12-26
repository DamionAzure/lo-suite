//! The engine: holds the rendered music, and mixes it live as the game changes its mind.
//!
//! The game talks to it in game terms (`play("battle")`, `set_intensity(0.8)`, `stinger("win")`, `sfx("hit")`);
//! the engine decides *when* each thing happens so it sounds musical: track changes wait for the next bar (or
//! beat, as the track says) and crossfade, layer changes wait for the next beat and then fade over a few beats,
//! stingers wait for the next beat, and sound effects play at once.
//!
//! `render` fills a buffer with interleaved stereo and needs no sound card, so the same code drives the speakers,
//! a WAV file, and the tests. Everything is counted in frames, never in clock time, so the result is identical
//! however the calls are split up.
use crate::dsp::soft_clip;
use crate::render::{Loader, RenderedTrack, render_stinger, render_track};
use crate::sample::Sample;
use crate::score::{self, Score};
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::sync::Arc;

const CHUNK: usize = 256;
const MAX_VOICES: usize = 32;

struct Playing {
    track: Arc<RenderedTrack>,
    /// Engine frame at which this track's loop position was 0.
    start: u64,
    /// Fade level 0..1 (equal-power curve is applied when mixing), moving towards `target`.
    level: f32,
    target: f32,
    step: f32,
    layer_gain: Vec<f32>,
}

impl Playing {
    fn new(track: Arc<RenderedTrack>, start: u64, level: f32, rate: u32) -> Playing {
        let step = 1.0 / (track.crossfade * track.frames_per_beat() as f32).max(rate as f32 * 0.01);
        let n = track.layers.len();
        Playing { track, start, level, target: 1.0, step, layer_gain: vec![0.0; n] }
    }

    fn fade_to_zero(&mut self, beats: f32, rate: u32) {
        self.target = 0.0;
        self.step = 1.0 / (beats * self.track.frames_per_beat() as f32).max(rate as f32 * 0.01);
    }

    fn finished(&self) -> bool {
        self.target == 0.0 && self.level <= 0.0
    }
}

/// Sound from outside the engine (a music file, say) played through it: see [`Engine::play_source`].
///
/// It is called from the sound card's thread, so it must not wait for anything.
pub trait Source: Send {
    /// Fill the start of `out`, interleaved stereo at the engine's rate, and say how many frames were written.
    /// Fewer than asked for (none, even) means the rest is not ready yet, or that there is no more.
    fn read(&mut self, out: &mut [f32]) -> usize;

    /// Has everything been read?
    fn finished(&self) -> bool;
}

/// A source being played, faded in and out so that starting and stopping do not click.
struct Deck {
    source: Box<dyn Source>,
    paused: bool,
    level: f32,
}

impl Deck {
    /// Add this source to `out`. `step` is how far the fade moves in one frame.
    fn mix(&mut self, out: &mut [f32], scratch: &mut [f32], gain: f32, step: f32, target: f32) {
        if target == 0.0 && self.level <= 0.0 {
            return;
        }
        let frames = self.source.read(&mut scratch[..out.len()]).min(out.len() / 2);
        for (to, from) in out.chunks_exact_mut(2).zip(scratch.chunks_exact(2)).take(frames) {
            self.level = if self.level < target { (self.level + step).min(target) } else { (self.level - step).max(target) };
            to[0] += from[0] * self.level * gain;
            to[1] += from[1] * self.level * gain;
        }
        // nothing to read (the end, or not ready): there is nothing to fade out either
        if frames == 0 && target == 0.0 {
            self.level = 0.0;
        }
    }
}

struct Voice {
    sample: Arc<Sample>,
    pos: usize,
    gain: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum OpKind {
    Params { intensity: Option<f32>, mode: Option<String> },
    Switch(String),
    Stinger(String),
}

#[derive(Clone, Debug)]
struct Op {
    at: u64,
    kind: OpKind,
}

pub struct Engine {
    rate: u32,
    tracks: HashMap<String, Arc<RenderedTrack>>,
    stingers: HashMap<String, Arc<Sample>>,
    sfx: HashMap<String, Arc<Sample>>,
    clock: u64,
    current: Option<Playing>,
    outgoing: Vec<Playing>,
    intensity: f32,
    mode: String,
    ops: Vec<Op>,
    voices: Vec<Voice>,
    volume: f32,
    scratch: Vec<f32>,
    /// A track asked for before the music had finished loading; started as soon as it arrives.
    deferred: Option<String>,
    /// Peak of the latest mixed audio, decaying (for level meters).
    level: f32,
    /// The outside source being played, and ones still fading away.
    deck: Option<Deck>,
    ending: Vec<Deck>,
}

impl Engine {
    pub fn new(rate: u32) -> Engine {
        Engine {
            rate,
            tracks: HashMap::new(),
            stingers: HashMap::new(),
            sfx: HashMap::new(),
            clock: 0,
            current: None,
            outgoing: Vec::new(),
            intensity: 0.0,
            mode: String::new(),
            ops: Vec::new(),
            voices: Vec::new(),
            volume: 0.8,
            scratch: vec![0.0; CHUNK * 2],
            deferred: None,
            level: 0.0,
            deck: None,
            ending: Vec::new(),
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    // ---- loading

    /// Render every track and stinger of a score and keep them ready to play.
    pub fn load_score(&mut self, score: &Score, loader: &dyn Loader) -> Result<(), String> {
        for t in &score.tracks {
            self.tracks.insert(t.name.clone(), Arc::new(render_track(t, self.rate, loader)?));
        }
        for s in &score.stingers {
            self.stingers.insert(s.name.clone(), Arc::new(render_stinger(s, self.rate)?));
        }
        Ok(())
    }

    pub fn load_text(&mut self, text: &str, loader: &dyn Loader) -> Result<(), String> {
        let score = score::parse(text).map_err(|e| e.to_string())?;
        self.load_score(&score, loader)
    }

    /// Add a sound effect (any sample rate; it is converted).
    /// A new engine, stopped and at time zero, sharing this one's rendered tracks, stingers and effects. Costs
    /// next to nothing, unlike synthesizing them again.
    pub fn new_sharing_library(&self) -> Engine {
        let mut e = Engine::new(self.rate);
        e.tracks = self.tracks.clone();
        e.stingers = self.stingers.clone();
        e.sfx = self.sfx.clone();
        e
    }

    pub fn add_sfx(&mut self, name: &str, sample: Sample) {
        self.sfx.insert(name.to_string(), Arc::new(sample.resampled(self.rate)));
    }

    /// Take over everything `other` has loaded (it must run at the same rate). This is how music rendered on
    /// another thread is handed to the engine that is already playing: a quick swap, no rendering under the lock.
    /// A track that was asked for before it was ready starts now.
    pub fn adopt_library(&mut self, other: Engine) -> Result<(), String> {
        if other.rate != self.rate {
            return Err(format!("sample rates differ ({} and {})", other.rate, self.rate));
        }
        self.tracks.extend(other.tracks);
        self.stingers.extend(other.stingers);
        self.sfx.extend(other.sfx);
        if let Some(name) = self.deferred.take() {
            self.play(&name)?;
        }
        Ok(())
    }

    pub fn track_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.tracks.keys().cloned().collect();
        v.sort();
        v
    }

    pub fn sfx_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.sfx.keys().cloned().collect();
        v.sort();
        v
    }

    pub fn stinger_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.stingers.keys().cloned().collect();
        v.sort();
        v
    }

    // ---- the game's side

    /// Master volume, 0..1.
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v.clamp(0.0, 1.0);
    }

    /// Start or switch to a track. It waits for the next bar of the music that is playing (or starts at once if
    /// there is none) and crossfades. Asking for the track that is already playing does nothing.
    pub fn play(&mut self, name: &str) -> Result<(), String> {
        if !self.tracks.contains_key(name) {
            self.deferred = Some(name.to_string());
            return Err(format!("no track called '{name}' (have {})", self.track_names().join(", ")));
        }
        self.deferred = None;
        self.ops.retain(|o| !matches!(o.kind, OpKind::Switch(_)));
        if self.current.as_ref().is_some_and(|c| c.track.name == name && c.target > 0.0) {
            return Ok(());
        }
        let at = self.next_boundary(self.current.as_ref().is_some_and(|c| c.track.quantize_bar));
        self.queue(at, OpKind::Switch(name.to_string()));
        Ok(())
    }

    /// Fade the music out over `beats` (of the track now playing) and stop.
    pub fn stop(&mut self, beats: f32) {
        self.ops.retain(|o| !matches!(o.kind, OpKind::Switch(_)));
        let rate = self.rate;
        if let Some(c) = &mut self.current {
            c.fade_to_zero(beats.max(0.0), rate);
        }
    }

    /// How hard the music is going, 0 and up. Layers with `from`/`until` come and go on the next beat.
    pub fn set_intensity(&mut self, v: f32) {
        // the latest request wins, so a game can say it every frame without piling up
        self.ops.retain(|o| !matches!(&o.kind, OpKind::Params { intensity: Some(_), mode: None }));
        let at = self.next_boundary_beat();
        self.queue(at, OpKind::Params { intensity: Some(v.max(0.0)), mode: None });
    }

    /// A named mood; layers with a `mode` line are only heard in that mode.
    pub fn set_mode(&mut self, mode: &str) {
        self.ops.retain(|o| !matches!(&o.kind, OpKind::Params { intensity: None, mode: Some(_) }));
        let at = self.next_boundary_beat();
        self.queue(at, OpKind::Params { intensity: None, mode: Some(mode.to_string()) });
    }

    /// A short musical phrase (a victory, say) laid over the music on the next beat.
    pub fn stinger(&mut self, name: &str) -> Result<(), String> {
        if !self.stingers.contains_key(name) {
            return Err(format!("no stinger called '{name}' (have {})", self.stinger_names().join(", ")));
        }
        let at = self.next_boundary_beat();
        self.queue(at, OpKind::Stinger(name.to_string()));
        Ok(())
    }

    /// A sound effect, now.
    pub fn sfx(&mut self, name: &str, gain: f32) -> Result<(), String> {
        let s = self.sfx.get(name).cloned().ok_or_else(|| format!("no sound effect called '{name}' (have {})", self.sfx_names().join(", ")))?;
        self.start_voice(s, gain);
        Ok(())
    }

    // ---- what is going on

    // ---- sound from outside

    /// Play this along with whatever else is going on, in place of any source playing now. The master volume
    /// applies to it; it is not otherwise changed.
    pub fn play_source(&mut self, source: Box<dyn Source>) {
        self.stop_source();
        self.deck = Some(Deck { source, paused: false, level: 0.0 });
    }

    /// Hold the source where it is, or carry on.
    pub fn pause_source(&mut self, paused: bool) {
        if let Some(d) = &mut self.deck {
            d.paused = paused;
        }
    }

    /// Fade the source out and drop it.
    pub fn stop_source(&mut self) {
        // one that was never heard can go at once
        self.ending.extend(self.deck.take().filter(|d| d.level > 0.0));
    }

    /// Is there a source (playing, paused or at its end)?
    pub fn has_source(&self) -> bool {
        self.deck.is_some()
    }

    /// The track that is playing now (not one that is only queued).
    pub fn playing(&self) -> Option<&str> {
        self.current.as_ref().filter(|c| c.target > 0.0).map(|c| c.track.name.as_str())
    }

    /// Layers of the current track that are on (fading in or fully up).
    pub fn active_layers(&self) -> Vec<String> {
        match &self.current {
            Some(c) => c.track.layers.iter().filter(|l| self.wanted(l.from, l.until, &l.mode)).map(|l| l.name.clone()).collect(),
            None => vec![],
        }
    }

    pub fn intensity(&self) -> f32 {
        self.intensity
    }

    pub fn mode(&self) -> &str {
        &self.mode
    }

    /// Length of one pass of a track, in seconds.
    pub fn track_loop_seconds(&self, name: &str) -> Option<f32> {
        self.tracks.get(name).map(|t| t.frames as f32 / self.rate as f32)
    }

    /// How loud the latest output was, 0..1: its peak, falling away slowly. For level meters.
    pub fn level(&self) -> f32 {
        self.level.min(1.0)
    }

    pub fn voice_count(&self) -> usize {
        self.voices.len()
    }

    /// Seconds of audio rendered so far.
    pub fn time(&self) -> f64 {
        self.clock as f64 / self.rate as f64
    }

    /// Where the music is: (bar, beat within the bar, 0..1 through the beat), counting from 0.
    pub fn position(&self) -> Option<(u32, u32, f32)> {
        let c = self.current.as_ref()?;
        let pos = (self.clock - c.start) % c.track.frames as u64;
        let fpb = c.track.frames_per_beat();
        let beat = pos as f64 / fpb;
        let whole = beat.floor() as u32;
        Some((whole / c.track.beats_per_bar, whole % c.track.beats_per_bar, (beat - beat.floor()) as f32))
    }

    /// Render `secs` seconds into a [`Sample`] (for files and tests).
    pub fn render_seconds(&mut self, secs: f32) -> Sample {
        let mut data = vec![0.0; (secs * self.rate as f32) as usize * 2];
        self.render(&mut data);
        Sample { rate: self.rate, data }
    }

    // ---- internals

    fn wanted(&self, from: f32, until: f32, mode: &Option<String>) -> bool {
        self.intensity >= from && self.intensity < until && mode.as_ref().is_none_or(|m| *m == self.mode)
    }

    fn queue(&mut self, at: u64, kind: OpKind) {
        let idx = self.ops.iter().position(|o| o.at > at).unwrap_or(self.ops.len());
        self.ops.insert(idx, Op { at, kind });
    }

    fn boundary(&self, unit_beats: u32) -> u64 {
        let Some(c) = &self.current else { return self.clock };
        let unit = c.track.frames_per_beat() * unit_beats as f64;
        let elapsed = (self.clock - c.start) as f64;
        let k = (elapsed / unit - 1e-9).ceil().max(0.0);
        c.start + (k * unit).round() as u64
    }

    fn next_boundary(&self, bar: bool) -> u64 {
        let beats = self.current.as_ref().map_or(1, |c| if bar { c.track.beats_per_bar } else { 1 });
        self.boundary(beats)
    }

    fn next_boundary_beat(&self) -> u64 {
        self.boundary(1)
    }

    fn start_voice(&mut self, sample: Arc<Sample>, gain: f32) {
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice { sample, pos: 0, gain });
    }

    fn apply(&mut self, op: Op) {
        match op.kind {
            OpKind::Params { intensity, mode } => {
                if let Some(i) = intensity {
                    self.intensity = i;
                }
                if let Some(m) = mode {
                    self.mode = m;
                }
            }
            OpKind::Stinger(name) => {
                if let Some(s) = self.stingers.get(&name).cloned() {
                    self.start_voice(s, 1.0);
                }
            }
            OpKind::Switch(name) => {
                let Some(track) = self.tracks.get(&name).cloned() else { return };
                let rate = self.rate;
                let beats = track.crossfade;
                if let Some(mut old) = self.current.take() {
                    old.fade_to_zero(beats, rate);
                    self.outgoing.push(old);
                }
                // the new track starts at its first beat exactly at the switch, with the layers already set for now
                let mut p = Playing::new(track, op.at, 0.0, rate);
                for (g, l) in p.layer_gain.iter_mut().zip(&p.track.layers) {
                    *g = if self.intensity >= l.from && self.intensity < l.until && l.mode.as_ref().is_none_or(|m| *m == self.mode) { l.gain } else { 0.0 };
                }
                self.current = Some(p);
            }
        }
    }

    /// Fill `out` (interleaved stereo) with the next stretch of sound.
    pub fn render(&mut self, out: &mut [f32]) {
        let n = out.len() / 2;
        let mut done = 0;
        while done < n {
            while self.ops.first().is_some_and(|o| o.at <= self.clock) {
                let op = self.ops.remove(0);
                self.apply(op);
            }
            let to_next = self.ops.first().map_or(usize::MAX, |o| (o.at - self.clock) as usize);
            let seg = to_next.min(n - done).min(CHUNK);
            self.mix_chunk(&mut out[done * 2..(done + seg) * 2]);
            self.clock += seg as u64;
            done += seg;
        }
        if out.len() % 2 == 1 {
            *out.last_mut().unwrap() = 0.0;
        }
    }

    fn mix_chunk(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        out.fill(0.0);
        let mut scratch = std::mem::take(&mut self.scratch);
        let (intensity, mode) = (self.intensity, self.mode.clone());
        let clock = self.clock;
        let mut playing: Vec<&mut Playing> = self.outgoing.iter_mut().collect();
        if let Some(c) = &mut self.current {
            playing.push(c);
        }
        for p in playing {
            let track = p.track.clone();
            let total = track.frames as u64;
            let layer_step = 1.0 / (track.fade * track.frames_per_beat() as f32).max(self.rate as f32 * 0.005);
            // the fade level of this track for each frame of the chunk
            let mut lvl = [0.0f32; CHUNK];
            for l in lvl.iter_mut().take(frames) {
                if p.level < p.target {
                    p.level = (p.level + p.step).min(p.target);
                } else if p.level > p.target {
                    p.level = (p.level - p.step).max(p.target);
                }
                *l = (p.level * FRAC_PI_2).sin() * track.gain;
            }
            let silent = lvl[..frames].iter().all(|x| *x == 0.0);
            for (i, layer) in track.layers.iter().enumerate() {
                let on = intensity >= layer.from && intensity < layer.until && layer.mode.as_ref().is_none_or(|m| *m == mode);
                let target = if on { layer.gain } else { 0.0 };
                let mut g = p.layer_gain[i];
                if silent {
                    // nothing of this track is heard right now, so its layers can jump to where they should be
                    p.layer_gain[i] = target;
                    continue;
                }
                if g == 0.0 && target == 0.0 {
                    continue;
                }
                let pos0 = ((clock - p.start) % total) as usize;
                let ramp = layer_step * layer.gain.max(0.01);
                for f in 0..frames {
                    if g < target {
                        g = (g + ramp).min(target);
                    } else if g > target {
                        g = (g - ramp).max(target);
                    }
                    let q = (pos0 + f) % track.frames;
                    let a = g * lvl[f];
                    scratch[f * 2] = track.layers[i].buf[q * 2] * a;
                    scratch[f * 2 + 1] = track.layers[i].buf[q * 2 + 1] * a;
                }
                p.layer_gain[i] = g;
                for f in 0..frames * 2 {
                    out[f] += scratch[f];
                }
            }
        }
        self.outgoing.retain(|p| !p.finished());
        if self.current.as_ref().is_some_and(|c| c.finished()) {
            self.current = None;
        }
        for v in &mut self.voices {
            let take = frames.min(v.sample.frames() - v.pos);
            for f in 0..take {
                out[f * 2] += v.sample.data[(v.pos + f) * 2] * v.gain;
                out[f * 2 + 1] += v.sample.data[(v.pos + f) * 2 + 1] * v.gain;
            }
            v.pos += take;
        }
        self.voices.retain(|v| v.pos < v.sample.frames());
        for x in out.iter_mut() {
            *x = soft_clip(*x * self.volume);
        }
        // outside sound is mixed in after the soft clip, which would dull a loudly mastered song
        if self.deck.is_some() || !self.ending.is_empty() {
            let step = 1.0 / (self.rate as f32 * 0.015).max(1.0);
            if let Some(d) = &mut self.deck {
                let target = if d.paused { 0.0 } else { 1.0 };
                d.mix(out, &mut scratch, self.volume, step, target);
            }
            for d in &mut self.ending {
                d.mix(out, &mut scratch, self.volume, step, 0.0);
            }
            self.ending.retain(|d| d.level > 0.0);
        }
        let mut peak = 0.0f32;
        for x in out.iter_mut() {
            *x = x.clamp(-1.0, 1.0);
            peak = peak.max(x.abs());
        }
        self.level = peak.max(self.level * 0.9);
        self.scratch = scratch;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NoFiles;

    /// A source that gives a steady value for a given number of frames.
    struct Steady {
        value: f32,
        left: usize,
    }

    impl Source for Steady {
        fn read(&mut self, out: &mut [f32]) -> usize {
            let n = (out.len() / 2).min(self.left);
            out[..n * 2].fill(self.value);
            self.left -= n;
            n
        }
        fn finished(&self) -> bool {
            self.left == 0
        }
    }

    #[test]
    fn a_source_is_faded_in_and_out_follows_the_volume_and_holds_when_paused() {
        let mut e = Engine::new(RATE);
        e.set_volume(0.5);
        e.play_source(Box::new(Steady { value: 0.9, left: 4000 }));
        assert!(e.has_source());
        let a = render(&mut e, 1000);
        assert!(a[0] < 0.01 && (a[1999] - 0.45).abs() < 1e-6, "faded in to half of 0.9, not squashed");
        e.pause_source(true);
        let b = render(&mut e, 1000);
        assert!(b[0] > 0.4 && b[1999] == 0.0);
        assert!(render(&mut e, 1000).iter().all(|x| *x == 0.0));
        e.pause_source(false);
        let c = render(&mut e, 3000);
        assert!(c[1999] > 0.4);
        assert_eq!(c[5999], 0.0, "4000 frames in all: the pause cost none of them");
        e.play_source(Box::new(Steady { value: 0.2, left: 4000 }));
        render(&mut e, 500);
        e.stop_source();
        assert!(!e.has_source());
        let d = render(&mut e, 1000);
        assert!(d[0] > 0.05 && d[1999] == 0.0 && e.ending.is_empty());
    }

    const RATE: u32 = 8000;

    /// 240 bpm: a beat is 0.25 s = 2000 frames, a bar 8000 frames. Small and quick to render.
    const MUSIC: &str = "
track calm
  tempo 240
  bars 2
  fade 1
  crossfade 1
  layer pad
    instrument organ
    chords C G
  layer arp
    from 0.5
    instrument pluck
    chords C G
    style arp
track fight
  tempo 240
  bars 2
  crossfade 1
  layer bass
    instrument bass
    notes C2:1 C2:1
  layer hats
    mode angry
    hat xxxx
stinger win
  tempo 240
  instrument bell
  notes C5:1 G5:2
";

    fn engine() -> Engine {
        let mut e = Engine::new(RATE);
        e.load_text(MUSIC, &NoFiles).unwrap();
        e.add_sfx("pop", Sample::from_mono(RATE, &vec![0.5; 800]));
        e
    }

    fn render(e: &mut Engine, frames: usize) -> Vec<f32> {
        let mut v = vec![0.0; frames * 2];
        e.render(&mut v);
        v
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
    }

    #[test]
    fn an_idle_engine_is_silent_and_unknown_names_are_refused_helpfully() {
        let mut e = engine();
        assert!(render(&mut e, 1000).iter().all(|x| *x == 0.0));
        assert_eq!(e.playing(), None);
        assert!(e.play("nope").unwrap_err().contains("calm, fight"));
        assert!(e.stinger("nope").unwrap_err().contains("win"));
        assert!(e.sfx("nope", 1.0).unwrap_err().contains("pop"));
    }

    #[test]
    fn the_first_track_starts_at_once_and_is_audible() {
        let mut e = engine();
        e.play("calm").unwrap();
        let a = render(&mut e, 8000);
        assert_eq!(e.playing(), Some("calm"));
        assert!(rms(&a[8000..]) > 0.01, "{}", rms(&a[8000..]));
        assert!(a.iter().all(|x| x.abs() <= 1.0));
        assert!(e.position().is_some());
    }

    #[test]
    fn switching_waits_for_the_next_bar_then_crossfades() {
        let mut e = engine();
        e.play("calm").unwrap();
        render(&mut e, 8000 + 3000); // 1 bar and 1.5 beats in
        e.play("fight").unwrap();
        assert_eq!(e.playing(), Some("calm"), "not yet");
        let mut flipped_at = None;
        for _ in 0..700 {
            render(&mut e, 10);
            if e.playing() == Some("fight") {
                flipped_at = Some((e.time() * RATE as f64).round() as u64);
                break;
            }
        }
        // the flip is applied at the start of the render that crosses frame 16000 (the end of bar 2)
        let at = flipped_at.expect("switched");
        assert!((16_001..=16_010).contains(&at), "{at}");
        assert_eq!(e.position().unwrap().0, 0, "the new track begins at its bar 0");
    }

    #[test]
    fn asking_for_what_is_playing_changes_nothing_and_the_latest_request_wins() {
        let mut e = engine();
        e.play("calm").unwrap();
        render(&mut e, 100);
        e.play("calm").unwrap();
        assert!(e.ops.is_empty());
        e.play("fight").unwrap();
        e.play("calm").unwrap();
        assert!(e.ops.is_empty(), "going back to calm cancelled the queued switch");
        e.play("fight").unwrap();
        assert_eq!(e.ops.len(), 1);
    }

    #[test]
    fn layers_come_and_go_with_intensity_on_the_beat() {
        let mut e = engine();
        e.play("calm").unwrap();
        render(&mut e, 4000);
        assert_eq!(e.active_layers(), vec!["pad"]);
        e.set_intensity(0.8);
        assert_eq!(e.intensity(), 0.0, "applied at the next beat, not now");
        render(&mut e, 2000);
        assert_eq!(e.intensity(), 0.8);
        assert_eq!(e.active_layers(), vec!["pad", "arp"]);
        // after the fade (1 beat) the arpeggio is clearly louder than before
        let quiet = {
            let mut q = engine();
            q.play("calm").unwrap();
            render(&mut q, 4000);
            rms(&render(&mut q, 8000))
        };
        render(&mut e, 4000);
        let louder = rms(&render(&mut e, 8000));
        assert!(louder > quiet * 1.15, "{louder} vs {quiet}");
        e.set_intensity(0.1);
        render(&mut e, 12_000);
        assert_eq!(e.active_layers(), vec!["pad"]);
    }

    #[test]
    fn saying_the_intensity_every_frame_does_not_pile_up_and_the_last_value_wins() {
        let mut e = engine();
        e.play("calm").unwrap();
        render(&mut e, 100);
        for i in 0..50 {
            e.set_intensity(i as f32 / 50.0);
        }
        e.set_intensity(0.9);
        assert_eq!(e.ops.len(), 1);
        render(&mut e, 2100);
        assert_eq!(e.intensity(), 0.9);
    }

    #[test]
    fn a_layer_with_a_mode_is_only_heard_in_that_mode() {
        let mut e = engine();
        e.play("fight").unwrap();
        render(&mut e, 100);
        assert_eq!(e.active_layers(), vec!["bass"]);
        e.set_mode("angry");
        render(&mut e, 2100);
        assert_eq!(e.active_layers(), vec!["bass", "hats"]);
        assert_eq!(e.mode(), "angry");
    }

    #[test]
    fn an_engine_sharing_a_library_starts_fresh_and_sounds_the_same() {
        let mut a = Engine::with_builtin(RATE);
        let mut b = a.new_sharing_library();
        assert_eq!((a.track_names(), a.sfx_names(), a.stinger_names()), (b.track_names(), b.sfx_names(), b.stinger_names()));
        a.play("battle").unwrap();
        a.render_seconds(1.0);
        assert_eq!((b.time(), b.playing()), (0.0, None));
        let mut c = a.new_sharing_library();
        b.play("battle").unwrap();
        c.play("battle").unwrap();
        assert_eq!(b.render_seconds(1.0).data, c.render_seconds(1.0).data);
    }

    #[test]
    fn stingers_wait_for_the_beat_and_effects_play_at_once() {
        let mut e = engine();
        e.play("calm").unwrap();
        render(&mut e, 1000);
        e.stinger("win").unwrap();
        assert_eq!(e.voice_count(), 0);
        render(&mut e, 900);
        assert_eq!(e.voice_count(), 0, "still before the beat at frame 2000");
        render(&mut e, 200);
        assert_eq!(e.voice_count(), 1);
        e.sfx("pop", 1.0).unwrap();
        assert_eq!(e.voice_count(), 2);
        render(&mut e, 1000);
        assert_eq!(e.voice_count(), 1, "the 800-frame pop has finished");
        render(&mut e, 60_000);
        assert_eq!(e.voice_count(), 0);
    }

    #[test]
    fn music_asked_for_before_it_is_loaded_starts_when_it_arrives() {
        let mut early = Engine::new(RATE);
        early.set_intensity(0.7);
        assert!(early.play("calm").is_err());
        assert!(render(&mut early, 500).iter().all(|x| *x == 0.0));
        early.adopt_library(engine()).unwrap();
        render(&mut early, 100);
        assert_eq!(early.playing(), Some("calm"));
        assert!(early.sfx("pop", 1.0).is_ok() && early.stinger("win").is_ok());
        assert!(early.adopt_library(Engine::new(RATE * 2)).unwrap_err().contains("rates differ"));
    }

    #[test]
    fn stopping_fades_to_silence_and_clears_the_track() {
        let mut e = engine();
        e.play("calm").unwrap();
        render(&mut e, 8000);
        e.stop(1.0);
        assert_eq!(e.playing(), None);
        let tail = render(&mut e, 4000);
        assert!(rms(&tail[..1000]) > rms(&tail[6000..]) * 2.0, "fading");
        assert!(render(&mut e, 1000).iter().all(|x| *x == 0.0));
        assert!(e.position().is_none());
        e.play("fight").unwrap();
        render(&mut e, 100);
        assert_eq!(e.playing(), Some("fight"));
    }

    #[test]
    fn the_output_never_clips_even_with_everything_on_and_effects_piling_up() {
        let mut e = engine();
        e.play("calm").unwrap();
        e.set_intensity(1.0);
        let mut peak = 0.0f32;
        for i in 0..40 {
            if i % 3 == 0 {
                e.sfx("pop", 1.0).unwrap();
                e.stinger("win").unwrap();
            }
            peak = render(&mut e, 2500).iter().fold(peak, |m, x| m.max(x.abs()));
        }
        assert!(peak <= 1.0 && peak > 0.1, "{peak}");
        assert!(e.voice_count() <= MAX_VOICES);
    }

    #[test]
    fn the_result_does_not_depend_on_how_the_calls_are_split() {
        // the same commands at the same frames (9000 and 15000), with the buffers cut in different sizes
        let run = |sizes: &[usize]| {
            let mut e = engine();
            e.play("calm").unwrap();
            let mut all = Vec::new();
            let mut k = 0;
            while all.len() / 2 < 30_000 {
                let done = all.len() / 2;
                let mut n = sizes[k % sizes.len()];
                k += 1;
                // never step over a command frame
                for at in [9_000, 15_000] {
                    if done < at && done + n > at {
                        n = at - done;
                    }
                }
                if done == 9_000 {
                    e.set_intensity(0.9);
                    e.stinger("win").unwrap();
                }
                if done == 15_000 {
                    e.play("fight").unwrap();
                }
                all.extend(render(&mut e, n));
            }
            all.truncate(60_000);
            all
        };
        let a = run(&[1000]);
        let b = run(&[333, 77, 1000, 5]);
        let c = run(&[4096]);
        assert_eq!(a.len(), b.len());
        assert_eq!(a, b);
        assert_eq!(a, c);
    }
}
