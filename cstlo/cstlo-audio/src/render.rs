//! Turning a score into audio. Every layer of a track is rendered once to a stereo buffer exactly one loop long;
//! the engine then only mixes and fades those buffers, so playing music costs next to nothing.
//!
//! Notes that ring past the end of the loop wrap around to the start, and each layer's reverb is run twice over
//! its buffer with the second pass kept, so the tail of the last bar flows into the first and the loop has no seam.
use crate::dsp::{Reverb, pan_gains};
use crate::sample::Sample;
use crate::score::{Chord, Content, Layer, NoteEv, Stinger, Style, Track};
use crate::synth::{Patch, hit, note};

/// Each synthesized layer is scaled to this peak, so a handful of them added together still leave headroom.
pub const LAYER_PEAK: f32 = 0.4;

/// Finds the audio for a `file` line in a score (a stem).
pub trait Loader {
    fn load(&self, path: &str) -> Result<Sample, String>;
}

/// A loader that has nothing: scores without stems do not need one.
pub struct NoFiles;

impl Loader for NoFiles {
    fn load(&self, path: &str) -> Result<Sample, String> {
        Err(format!("no way to load '{path}' here"))
    }
}

/// Loads WAV files relative to a folder, using only the standard library.
pub struct FsLoader(pub std::path::PathBuf);

impl Loader for FsLoader {
    fn load(&self, path: &str) -> Result<Sample, String> {
        let full = self.0.join(path);
        let bytes = std::fs::read(&full).map_err(|e| format!("{}: {e}", full.display()))?;
        Sample::from_wav(&bytes).map_err(|e| format!("{}: {e} (only .wav is read without the 'output' feature)", full.display()))
    }
}

#[derive(Clone, Debug)]
pub struct RenderedLayer {
    pub name: String,
    pub gain: f32,
    pub from: f32,
    pub until: f32,
    pub mode: Option<String>,
    /// Stereo interleaved, `frames` long.
    pub buf: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct RenderedTrack {
    pub name: String,
    pub rate: u32,
    pub frames: usize,
    pub tempo: f32,
    pub beats_per_bar: u32,
    pub loop_beats: u32,
    pub quantize_bar: bool,
    pub fade: f32,
    pub crossfade: f32,
    pub gain: f32,
    pub layers: Vec<RenderedLayer>,
}

impl RenderedTrack {
    pub fn frames_per_beat(&self) -> f64 {
        self.frames as f64 / self.loop_beats as f64
    }
}

/// Mix a mono buffer into stereo at `start`, wrapping round the end of `out`.
fn add_wrapped(out: &mut [f32], mono: &[f32], start: usize, gl: f32, gr: f32) {
    let frames = out.len() / 2;
    if frames == 0 {
        return;
    }
    for (i, &x) in mono.iter().enumerate() {
        let f = (start + i) % frames;
        out[f * 2] += x * gl;
        out[f * 2 + 1] += x * gr;
    }
}

fn add_wrapped_mono(out: &mut [f32], mono: &[f32], start: usize) {
    for (i, &x) in mono.iter().enumerate() {
        let f = (start + i) % out.len();
        out[f] += x;
    }
}

struct Placed {
    beat: f32,
    midi: f32,
    vel: f32,
    held_beats: f32,
}

fn chord_events(chords: &[Chord], style: Style, octave: i32, beats_per_bar: u32, loop_beats: u32) -> Vec<Placed> {
    let mut ev = Vec::new();
    let mut at = 0.0f32;
    let mut i = 0;
    let end = loop_beats as f32;
    while at < end - 1e-4 {
        let c = &chords[i % chords.len()];
        let span = c.beats.unwrap_or(beats_per_bar as f32).min(end - at);
        let root = ((octave + 1) * 12 + c.root) as f32;
        let tones: Vec<f32> = c.intervals.iter().map(|x| root + *x as f32).collect();
        match style {
            Style::Pad => {
                for t in &tones {
                    ev.push(Placed { beat: at, midi: *t, vel: 0.7, held_beats: span * 0.98 });
                }
            }
            Style::Root => {
                let mut b = 0.0;
                while b < span - 1e-4 {
                    ev.push(Placed { beat: at + b, midi: root, vel: if b == 0.0 { 0.9 } else { 0.65 }, held_beats: 0.85 });
                    b += 1.0;
                }
            }
            Style::Stab => {
                let mut b = 0.0;
                while b < span - 1e-4 {
                    for t in &tones {
                        ev.push(Placed { beat: at + b, midi: *t, vel: if b == 0.0 { 0.85 } else { 0.6 }, held_beats: 0.3 });
                    }
                    b += 1.0;
                }
            }
            Style::Arp => {
                // up through the chord and an octave higher, then back down: one eighth note per step
                let mut seq = tones.clone();
                seq.push(tones[0] + 12.0);
                let n = seq.len();
                let path: Vec<f32> = (0..n).chain((1..n - 1).rev()).map(|i| seq[i]).collect();
                let mut b = 0.0;
                let mut k = 0;
                while b < span - 1e-4 {
                    ev.push(Placed { beat: at + b, midi: path[k % path.len()], vel: if k % 2 == 0 { 0.8 } else { 0.55 }, held_beats: 0.4 });
                    b += 0.5;
                    k += 1;
                }
            }
        }
        at += span;
        i += 1;
    }
    ev
}

fn note_events(pattern: &[NoteEv], octave_shift: i32, loop_beats: u32) -> Vec<Placed> {
    let mut ev = Vec::new();
    let total: f32 = pattern.iter().map(|n| n.beats).sum();
    if total <= 0.0 {
        return ev;
    }
    let end = loop_beats as f32;
    let mut at = 0.0;
    'fill: loop {
        for n in pattern {
            if at >= end - 1e-4 {
                break 'fill;
            }
            for p in &n.pitches {
                ev.push(Placed { beat: at, midi: (*p + octave_shift * 12) as f32, vel: n.vel, held_beats: n.beats * 0.95 });
            }
            at += n.beats;
        }
    }
    ev
}

/// Render one layer of a track to a stereo loop buffer.
fn render_layer(track: &Track, layer: &Layer, rate: u32, frames: usize, loader: &dyn Loader) -> Result<Vec<f32>, String> {
    let spb = track.seconds_per_beat();
    let fpb = frames as f64 / track.loop_beats() as f64;
    let sec = |beats: f32| beats * spb;
    let start_frame = |beat: f32| (beat as f64 * fpb).round() as usize;
    let (gl, gr) = pan_gains(layer.pan);
    let mut dry = vec![0.0f32; frames * 2];
    let mut send = vec![0.0f32; frames];

    match &layer.content {
        Content::Stem { file, bars } => {
            let s = loader.load(file).map_err(|e| format!("layer '{}': {e}", layer.name))?;
            let s = s.resampled(rate);
            let want = ((bars.unwrap_or(track.bars) * track.beats) as f64 * fpb).round() as usize;
            let want = want.clamp(1, frames.max(1));
            let mut cell = s.data;
            cell.resize(want * 2, 0.0);
            for f in 0..frames {
                let c = f % want;
                dry[f * 2] = cell[c * 2];
                dry[f * 2 + 1] = cell[c * 2 + 1];
            }
            // a stem keeps its own loudness and its own space, so no normalizing and no reverb here
            return Ok(dry);
        }
        Content::Drums(lines) => {
            for line in lines {
                let (_, drum) = (0, line.drum);
                for bar in 0..track.bars {
                    let steps = &line.bars[bar as usize % line.bars.len()];
                    let step_beats = track.beats as f32 / steps.len() as f32;
                    for (i, v) in steps.iter().enumerate() {
                        if *v > 0.0 {
                            let b = (bar * track.beats) as f32 + i as f32 * step_beats;
                            let h = hit(drum, *v, rate);
                            add_wrapped(&mut dry, &h, start_frame(b), gl, gr);
                            add_wrapped_mono(&mut send, &h, start_frame(b));
                        }
                    }
                }
            }
        }
        Content::Chords { .. } | Content::Notes(_) => {
            let patch = Patch::preset(&layer.instrument).ok_or_else(|| format!("layer '{}': no instrument '{}'", layer.name, layer.instrument))?;
            let events = match &layer.content {
                Content::Chords { chords, style } => chord_events(chords, *style, layer.octave, track.beats, track.loop_beats()),
                Content::Notes(n) => note_events(n, layer.octave - 4, track.loop_beats()),
                _ => unreachable!(),
            };
            for e in events {
                let buf = note(&patch, e.midi, e.vel, sec(e.held_beats), rate);
                add_wrapped(&mut dry, &buf, start_frame(e.beat), gl, gr);
                add_wrapped_mono(&mut send, &buf, start_frame(e.beat));
            }
        }
    }

    if layer.reverb > 0.0 {
        let mut rev = Reverb::new(rate, 0.84, 0.35);
        for &x in &send {
            rev.process(x); // first pass only fills the reverb with the loop's sound
        }
        for (f, &x) in send.iter().enumerate() {
            let (l, r) = rev.process(x);
            dry[f * 2] += l * layer.reverb;
            dry[f * 2 + 1] += r * layer.reverb;
        }
    }
    if track.normalize {
        let mut s = Sample { rate, data: dry };
        s.normalize(LAYER_PEAK);
        return Ok(s.data);
    }
    Ok(dry)
}

pub fn render_track(track: &Track, rate: u32, loader: &dyn Loader) -> Result<RenderedTrack, String> {
    let frames = (track.loop_beats() as f64 * track.seconds_per_beat() as f64 * rate as f64).round() as usize;
    let mut layers = Vec::new();
    for l in &track.layers {
        let buf = render_layer(track, l, rate, frames, loader)?;
        layers.push(RenderedLayer { name: l.name.clone(), gain: l.gain, from: l.from, until: l.until, mode: l.mode.clone(), buf });
    }
    Ok(RenderedTrack {
        name: track.name.clone(),
        rate,
        frames,
        tempo: track.tempo,
        beats_per_bar: track.beats,
        loop_beats: track.loop_beats(),
        quantize_bar: track.quantize == crate::score::Quantize::Bar,
        fade: track.fade,
        crossfade: track.crossfade,
        gain: track.gain,
        layers,
    })
}

/// A stinger: its notes one after another, with a reverb tail, loudness set by its gain.
pub fn render_stinger(s: &Stinger, rate: u32) -> Result<Sample, String> {
    let patch = Patch::preset(&s.instrument).ok_or_else(|| format!("stinger '{}': no instrument '{}'", s.name, s.instrument))?;
    let spb = 60.0 / s.tempo;
    let total_beats: f32 = s.notes.iter().map(|n| n.beats).sum();
    let tail = if s.reverb > 0.0 { 2.0 } else { 0.5 };
    let frames = ((total_beats * spb + tail) * rate as f32) as usize;
    let mut mono = vec![0.0f32; frames];
    let mut at = 0.0f32;
    for n in &s.notes {
        for p in &n.pitches {
            let buf = note(&patch, *p as f32, n.vel, n.beats * spb * 0.95, rate);
            let start = (at * spb * rate as f32) as usize;
            for (i, x) in buf.iter().enumerate() {
                if let Some(m) = mono.get_mut(start + i) {
                    *m += x;
                }
            }
        }
        at += n.beats;
    }
    let mut out = Sample::from_mono(rate, &mono);
    if s.reverb > 0.0 {
        let mut rev = Reverb::new(rate, 0.84, 0.35);
        for (f, &x) in mono.iter().enumerate() {
            let (l, r) = rev.process(x);
            out.data[f * 2] += l * s.reverb;
            out.data[f * 2 + 1] += r * s.reverb;
        }
    }
    out.normalize(0.8);
    out.scale(s.gain);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::parse;

    fn track(text: &str) -> Track {
        parse(text).unwrap().tracks.remove(0)
    }

    fn peak_at(buf: &[f32], from: usize, to: usize) -> f32 {
        buf[from * 2..to * 2].iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn a_track_renders_one_loop_per_layer_of_exactly_the_right_length() {
        let t = track("track a\n tempo 120\n bars 2\n layer p\n  chords Am F\n layer d\n  kick x...");
        let r = render_track(&t, 22_050, &NoFiles).unwrap();
        // 2 bars of 4 beats at 120 bpm is 4 seconds
        assert_eq!(r.frames, 88_200);
        assert_eq!(r.layers.len(), 2);
        assert!(r.layers.iter().all(|l| l.buf.len() == r.frames * 2 && l.buf.iter().all(|x| x.is_finite())));
        assert!(r.layers.iter().all(|l| (l.buf.iter().fold(0.0f32, |m, x| m.max(x.abs())) - LAYER_PEAK).abs() < 0.01), "normalized to the layer peak");
    }

    #[test]
    fn rendering_twice_gives_identical_samples() {
        let t = track("track a\n tempo 100\n bars 1\n layer p\n  chords Am\n  reverb 0.3\n layer l\n  notes C5 E5 G5 r\n layer d\n  snare .x.x\n  hat xxxx");
        let a = render_track(&t, 16_000, &NoFiles).unwrap();
        let b = render_track(&t, 16_000, &NoFiles).unwrap();
        assert!(a.layers.iter().zip(&b.layers).all(|(x, y)| x.buf == y.buf));
    }

    #[test]
    fn drum_hits_land_on_the_beat() {
        // one bar, kick on beat 1 and 3 only
        let t = track("track a\n tempo 120\n bars 1\n layer d\n  kick x.x.");
        let r = render_track(&t, 22_050, &NoFiles).unwrap();
        let buf = &r.layers[0].buf;
        let fpb = r.frames_per_beat() as usize; // 11025
        assert!(peak_at(buf, 0, 400) > 0.2, "hit at the start of beat 1");
        assert!(peak_at(buf, fpb * 2, fpb * 2 + 400) > 0.2, "hit at the start of beat 3");
        // beat 2: the first kick has died away by then (0.38 s tail at most; 0.5 s later it is quiet)
        assert!(peak_at(buf, fpb + 8000, fpb + 8400) < 0.02, "nothing on beat 2");
    }

    #[test]
    fn a_ringing_note_wraps_round_the_loop_end_so_there_is_no_seam() {
        // a long bell on the last beat keeps ringing at the start of the next pass
        let t = track("track a\n tempo 120\n bars 1\n layer b\n  instrument bell\n  notes r r r C5:1");
        let r = render_track(&t, 22_050, &NoFiles).unwrap();
        let buf = &r.layers[0].buf;
        assert!(peak_at(buf, 0, 2000) > 0.05, "the tail is heard at the very start: {}", peak_at(buf, 0, 2000));
        // the step across the seam is no bigger than the steps inside the sound (a bell is not smooth, but it is continuous)
        let jump = (buf[buf.len() - 2] - buf[0]).abs();
        let inside = (1..400).map(|i| (buf[i * 2] - buf[i * 2 - 2]).abs()).fold(0.0, f32::max);
        assert!(jump <= inside * 1.2, "{jump} vs {inside}");
    }

    #[test]
    fn pad_chords_follow_the_progression_one_per_bar_unless_told_otherwise() {
        let t = track("track a\n tempo 120\n bars 2\n layer p\n  chords C:2 G:6\n  instrument sub");
        let evs = chord_events(&match &t.layers[0].content { Content::Chords { chords, .. } => chords.clone(), _ => panic!() }, Style::Pad, 3, 4, 8);
        let starts: Vec<f32> = evs.iter().map(|e| e.beat).collect();
        assert_eq!(starts.iter().filter(|b| **b == 0.0).count(), 3);
        assert_eq!(starts.iter().filter(|b| **b == 2.0).count(), 3);
        assert_eq!(evs.len(), 6);
        // a chord longer than what is left is cut at the loop end
        let evs = chord_events(&[parse_chord_for_test("C:20")], Style::Pad, 3, 4, 8);
        assert!((evs[0].held_beats - 8.0 * 0.98).abs() < 1e-4);
    }

    fn parse_chord_for_test(s: &str) -> Chord {
        crate::score::parse_chord(s).unwrap()
    }

    #[test]
    fn arps_play_eighth_notes_and_note_patterns_repeat_to_fill_the_loop() {
        let c = [parse_chord_for_test("Am")];
        let arp = chord_events(&c, Style::Arp, 4, 4, 4);
        assert_eq!(arp.len(), 8);
        assert!(arp.windows(2).all(|w| (w[1].beat - w[0].beat - 0.5).abs() < 1e-5));
        let n = crate::score::parse("track a\n layer x\n  notes C4 E4\n").unwrap();
        let Content::Notes(p) = &n.tracks[0].layers[0].content else { panic!() };
        let ev = note_events(p, 0, 8);
        assert_eq!(ev.len(), 8);
        assert_eq!(ev[7].beat, 7.0);
        assert_eq!(ev[2].midi, 60.0);
        let up = note_events(p, 1, 2);
        assert_eq!(up[0].midi, 72.0 + 0.0);
    }

    struct OneStem;
    impl Loader for OneStem {
        fn load(&self, path: &str) -> Result<Sample, String> {
            if path == "tone.wav" {
                // one bar at 120 bpm is 2 s; recorded at 11025 Hz and quiet
                let tone: Vec<f32> = (0..22_050).map(|i| 0.3 * (i as f32 * 0.05).sin()).collect();
                Ok(Sample::from_mono(11_025, &tone))
            } else {
                Err("missing".into())
            }
        }
    }

    #[test]
    fn stems_are_resampled_looped_and_left_at_their_own_loudness() {
        let t = track("track a\n tempo 120\n bars 4\n layer v\n  file tone.wav\n  stem_bars 1\n  gain 0.5");
        let r = render_track(&t, 44_100, &OneStem).unwrap();
        assert_eq!(r.frames, 4 * 2 * 44_100);
        let buf = &r.layers[0].buf;
        let p = buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((p - 0.3).abs() < 0.01, "not normalized: {p}");
        // the one-bar stem repeats every 2 seconds
        let bar = 2 * 44_100;
        assert!((buf[1000 * 2] - buf[(bar + 1000) * 2]).abs() < 1e-6);
        assert!((buf[1000 * 2] - buf[(3 * bar + 1000) * 2]).abs() < 1e-6);
        let e = render_track(&track("track a\n layer v\n  file nope.wav"), 22_050, &OneStem).unwrap_err();
        assert!(e.contains("layer 'v'") && e.contains("missing"), "{e}");
    }

    #[test]
    fn stingers_have_a_tail_and_respect_gain() {
        let s = crate::score::parse("stinger w\n tempo 120\n notes C5:0.5 G5:1\n gain 0.5").unwrap().stingers.remove(0);
        let a = render_stinger(&s, 22_050).unwrap();
        assert!(a.seconds() > 0.75 + 1.5, "{}", a.seconds());
        assert!((a.peak() - 0.4).abs() < 0.02, "{}", a.peak());
        let mut loud = s.clone();
        loud.gain = 1.0;
        assert!(render_stinger(&loud, 22_050).unwrap().peak() > a.peak() * 1.8);
    }
}
