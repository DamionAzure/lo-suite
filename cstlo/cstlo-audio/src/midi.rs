//! Standard MIDI files in, scores out.
//!
//! A `.mid` file becomes a [`Score`] with one track: each melodic channel is one layer per voice (notes that overlap
//! are spread over up to a few layers so none is cut short), channel 10 becomes a drum layer, and General MIDI
//! programs pick the nearest of our synthesized instruments. [`to_text`] writes the result back out in the text
//! score format, so an imported tune can be edited by hand and then given intensity layers.
//!
//! What it does not do: tempo changes (the first tempo wins), pitch bends, controllers, or the real General MIDI
//! sounds (that is what SoundFonts are for). Timing is rounded to 1/48 of a beat.
use crate::score::{Content, DrumLine, Layer, NoteEv, Quantize, Score, Track};
use crate::synth::Drum;
use midly::{MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use std::collections::HashMap;

/// Positions are kept in 48ths of a beat: sixteenths and triplets both land exactly.
const GRID: f64 = 48.0;
const MIN_LEN: i64 = 3;

#[derive(Clone, Debug)]
pub struct MidiOptions {
    /// Longest song accepted, in bars.
    pub max_bars: u32,
    /// Voices (layers) a channel may use for overlapping notes; further notes are dropped.
    pub max_voices: usize,
    /// Give the layers rising `from` values, so the song builds up as the intensity rises.
    pub adaptive: bool,
}

impl Default for MidiOptions {
    fn default() -> Self {
        MidiOptions { max_bars: 128, max_voices: 4, adaptive: false }
    }
}

#[derive(Clone, Debug)]
pub struct Imported {
    pub score: Score,
    /// Things worth telling the person: dropped notes, unmapped drums, ignored tempo changes.
    pub notes: Vec<String>,
}

/// The built-in instrument closest to a General MIDI program number (0-127).
pub fn gm_instrument(program: u8) -> &'static str {
    match program {
        0..=7 => "pluck",
        8..=15 => "bell",
        16..=23 => "organ",
        24..=31 => "pluck",
        32..=39 => "bass",
        40..=55 => "pad",
        56..=71 => "lead",
        72..=79 => "chime",
        80..=87 => "lead",
        88..=103 => "pad",
        104..=111 => "pluck",
        112..=119 => "bell",
        _ => "pad",
    }
}

/// The built-in drum closest to a General MIDI percussion key, if there is one.
pub fn gm_drum(key: u8) -> Option<Drum> {
    Some(match key {
        35 | 36 => Drum::Kick,
        38 | 40 => Drum::Snare,
        42 | 44 => Drum::Hat,
        46 | 49 | 51 | 52 | 55 | 57 | 59 => Drum::OpenHat,
        39 => Drum::Clap,
        37 | 56 | 75 | 76 | 77 => Drum::Rim,
        41 | 43 | 45 | 47 | 48 | 50 => Drum::Tom,
        _ => return None,
    })
}

struct Note {
    channel: u8,
    key: u8,
    start: i64,
    len: i64,
    vel: f32,
}

fn grid(ticks: u64, ppq: f64) -> i64 {
    (ticks as f64 / ppq * GRID).round() as i64
}

pub fn import(bytes: &[u8], name: &str, opts: &MidiOptions) -> Result<Imported, String> {
    let smf = Smf::parse(bytes).map_err(|e| format!("not a MIDI file: {e}"))?;
    let ppq = match smf.header.timing {
        Timing::Metrical(t) if t.as_int() > 0 => t.as_int() as f64,
        Timing::Metrical(_) => return Err("the MIDI file says 0 ticks per beat".into()),
        Timing::Timecode(..) => return Err("MIDI files timed in frames (SMPTE) are not supported, only beats".into()),
    };
    let mut report = Vec::new();

    let mut tempo_us: Option<(u64, u32)> = None;
    let mut sig: Option<(u64, u8, u8)> = None;
    let mut tempo_changes = 0;
    let mut programs: HashMap<u8, Vec<(u64, u8)>> = HashMap::new();
    let mut notes: Vec<Note> = Vec::new();

    for track in &smf.tracks {
        let mut tick = 0u64;
        let mut open: HashMap<(u8, u8), Vec<(u64, f32)>> = HashMap::new();
        for ev in track {
            tick += ev.delta.as_int() as u64;
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(t)) => {
                    tempo_changes += 1;
                    if tempo_us.is_none_or(|(at, _)| tick < at) {
                        tempo_us = Some((tick, t.as_int()));
                    }
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, ..)) => {
                    if sig.is_none_or(|(at, ..)| tick < at) {
                        sig = Some((tick, n, d));
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    match message {
                        MidiMessage::ProgramChange { program } => programs.entry(ch).or_default().push((tick, program.as_int())),
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => open.entry((ch, key.as_int())).or_default().push((tick, vel.as_int() as f32 / 127.0)),
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            if let Some(v) = open.get_mut(&(ch, key.as_int())).filter(|v| !v.is_empty()) {
                                let (start, vel) = v.remove(0);
                                notes.push(Note { channel: ch, key: key.as_int(), start: grid(start, ppq), len: (grid(tick, ppq) - grid(start, ppq)).max(MIN_LEN), vel });
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        for ((ch, key), v) in open {
            for (start, vel) in v {
                notes.push(Note { channel: ch, key, start: grid(start, ppq), len: (grid(tick, ppq) - grid(start, ppq)).max(MIN_LEN), vel });
            }
        }
    }
    if notes.is_empty() {
        return Err("the MIDI file has no notes".into());
    }
    if tempo_changes > 1 {
        report.push(format!("{tempo_changes} tempo settings found; only the first is used"));
    }

    let tempo = tempo_us.map_or(120.0, |(_, us)| 60_000_000.0 / us.max(1) as f32).clamp(20.0, 300.0);
    let beats = sig.map_or(4, |(_, n, d)| ((n as f32 * 4.0 / 2f32.powi(d as i32)).round() as u32).clamp(1, 16));
    let end = notes.iter().map(|n| n.start + n.len).max().unwrap();
    let per_bar = beats as i64 * GRID as i64;
    let bars = ((end + per_bar - 1) / per_bar).max(1) as u32;
    if bars > opts.max_bars.min(256) {
        return Err(format!("the song is {bars} bars long; the limit is {} (raise MidiOptions::max_bars up to 256, or cut the file shorter)", opts.max_bars.min(256)));
    }
    let loop_len = bars as i64 * per_bar;
    let beats_of = |g: i64| (g as f64 / GRID) as f32;

    let mut layers: Vec<Layer> = Vec::new();
    let mut channels: Vec<u8> = notes.iter().map(|n| n.channel).collect();
    channels.sort();
    channels.dedup();
    let mut dropped = 0;
    let mut unmapped: Vec<u8> = Vec::new();

    for &ch in &channels {
        let mine: Vec<&Note> = notes.iter().filter(|n| n.channel == ch).collect();
        if ch == 9 {
            let steps = beats as usize * 4;
            let mut lines: Vec<(Drum, Vec<Vec<f32>>)> = Vec::new();
            for n in &mine {
                let Some(d) = gm_drum(n.key) else {
                    if !unmapped.contains(&n.key) {
                        unmapped.push(n.key);
                    }
                    continue;
                };
                if !lines.iter().any(|(x, _)| *x == d) {
                    lines.push((d, vec![vec![0.0; steps]; bars as usize]));
                }
                let bars_v = &mut lines.iter_mut().find(|(x, _)| *x == d).unwrap().1;
                let step_g = GRID as i64 / 4;
                let s = ((n.start + step_g / 2) / step_g) as usize;
                let (bar, step) = (s / steps, s % steps);
                let v = if n.vel <= 0.5 { 0.4 } else if n.vel <= 0.85 { 0.8 } else { 1.0 };
                if let Some(b) = bars_v.get_mut(bar) {
                    b[step] = f32::max(b[step], v);
                }
            }
            if !lines.is_empty() {
                layers.push(Layer {
                    name: "drums".into(),
                    instrument: String::new(),
                    gain: 0.85,
                    pan: 0.0,
                    reverb: 0.05,
                    from: 0.0,
                    until: f32::INFINITY,
                    mode: None,
                    octave: 4,
                    content: Content::Drums(lines.into_iter().map(|(drum, bars)| DrumLine { drum, bars }).collect()),
                });
            }
            continue;
        }

        let first = mine.iter().map(|n| n.start).min().unwrap();
        let program = programs.get(&ch).and_then(|p| p.iter().filter(|(t, _)| grid(*t, ppq) <= first).max_by_key(|(t, _)| *t).or(p.first())).map_or(0, |(_, p)| *p);
        let patch = gm_instrument(program);

        // notes that start together and last as long become one chord
        let mut chords: Vec<(i64, i64, Vec<i32>, f32)> = Vec::new();
        let mut sorted = mine.clone();
        sorted.sort_by_key(|n| (n.start, n.len, n.key));
        for n in sorted {
            match chords.last_mut() {
                Some((s, l, keys, v)) if *s == n.start && *l == n.len => {
                    if !keys.contains(&(n.key as i32)) {
                        keys.push(n.key as i32);
                        *v = (*v + n.vel) / 2.0;
                    }
                }
                _ => chords.push((n.start, n.len, vec![n.key as i32], n.vel)),
            }
        }
        // spread overlapping chords over voices
        let mut voices: Vec<(i64, Vec<NoteEv>)> = Vec::new();
        for (start, len, keys, vel) in chords {
            let slot = voices.iter().position(|(cursor, _)| *cursor <= start).or_else(|| (voices.len() < opts.max_voices).then(|| { voices.push((0, vec![])); voices.len() - 1 }));
            let Some(i) = slot else {
                dropped += keys.len();
                continue;
            };
            let (cursor, evs) = &mut voices[i];
            if start > *cursor {
                evs.push(NoteEv { pitches: vec![], beats: beats_of(start - *cursor), vel: 0.85 });
            }
            let len = len.min(loop_len - start).max(1);
            evs.push(NoteEv { pitches: keys, beats: beats_of(len), vel: (vel * 100.0).round() / 100.0 });
            *cursor = start + len;
        }
        for (v, (cursor, mut evs)) in voices.into_iter().enumerate() {
            if cursor < loop_len {
                evs.push(NoteEv { pitches: vec![], beats: beats_of(loop_len - cursor), vel: 0.85 });
            }
            let pad = patch == "pad";
            layers.push(Layer {
                name: format!("ch{}{}", ch + 1, if v == 0 { String::new() } else { ((b'a' + v as u8) as char).to_string() }),
                instrument: patch.into(),
                gain: if pad { 0.7 } else if patch == "bass" { 0.9 } else { 0.8 },
                pan: ((layers.len() % 5) as f32 - 2.0) * 0.15,
                reverb: if pad || patch == "bell" || patch == "chime" { 0.3 } else { 0.1 },
                from: 0.0,
                until: f32::INFINITY,
                mode: None,
                octave: 4,
                content: Content::Notes(evs),
            });
        }
    }
    if dropped > 0 {
        report.push(format!("{dropped} notes dropped: more than {} overlapping voices on one channel", opts.max_voices));
    }
    if !unmapped.is_empty() {
        unmapped.sort();
        report.push(format!("drum keys with no matching drum were left out: {}", unmapped.iter().map(|k| k.to_string()).collect::<Vec<_>>().join(" ")));
    }
    if layers.is_empty() {
        return Err("nothing playable in the MIDI file (only drums we have no sounds for?)".into());
    }
    if opts.adaptive {
        let n = layers.len() as f32;
        for (i, l) in layers.iter_mut().enumerate() {
            l.from = (0.8 * i as f32 / n * 100.0).round() / 100.0;
        }
    }

    let track = Track {
        name: name.split_whitespace().collect::<Vec<_>>().join("-"),
        tempo: (tempo * 100.0).round() / 100.0,
        beats,
        bars,
        quantize: Quantize::Bar,
        fade: 4.0,
        crossfade: 4.0,
        gain: 1.0,
        normalize: true,
        layers,
    };
    if track.name.is_empty() {
        return Err("the track needs a name".into());
    }
    Ok(Imported { score: Score { tracks: vec![track], stingers: vec![] }, notes: report })
}

/// Import a MIDI file and add it to `engine` as a track called `name`. Returns the import's remarks.
pub fn load_into(engine: &mut crate::engine::Engine, bytes: &[u8], name: &str, opts: &MidiOptions) -> Result<Vec<String>, String> {
    let i = import(bytes, name, opts)?;
    engine.load_score(&i.score, &crate::render::NoFiles)?;
    Ok(i.notes)
}

fn drum_char(v: f32) -> char {
    if v <= 0.0 {
        '.'
    } else if v < 0.6 {
        'o'
    } else if v < 0.9 {
        'x'
    } else {
        'X'
    }
}

fn pitch_token(p: i32) -> String {
    format!("m{p}")
}

/// Write the tracks of a score that [`import`] makes (notes and drums) as score text. Other layer kinds are an error.
pub fn to_text(score: &Score) -> Result<String, String> {
    let mut out = String::new();
    for t in &score.tracks {
        out += &format!("track {}\n  tempo {}\n  beats {}\n  bars {}\n", t.name, t.tempo, t.beats, t.bars);
        out += &format!("  quantize {}\n  fade {}\n  crossfade {}\n\n", if t.quantize == Quantize::Bar { "bar" } else { "beat" }, t.fade, t.crossfade);
        for l in &t.layers {
            out += &format!("  layer {}\n", l.name);
            if !l.instrument.is_empty() {
                out += &format!("    instrument {}\n", l.instrument);
            }
            out += &format!("    gain {}\n    pan {}\n    reverb {}\n", l.gain, l.pan, l.reverb);
            if l.from != 0.0 {
                out += &format!("    from {}\n", l.from);
            }
            match &l.content {
                Content::Notes(evs) => {
                    let toks: Vec<String> = evs
                        .iter()
                        .map(|e| {
                            if e.pitches.is_empty() {
                                format!("r:{}", e.beats)
                            } else {
                                format!("{}:{}@{}", e.pitches.iter().map(|p| pitch_token(*p)).collect::<Vec<_>>().join("+"), e.beats, e.vel)
                            }
                        })
                        .collect();
                    out += &format!("    notes {}\n", toks.join(" "));
                }
                Content::Drums(lines) => {
                    for d in lines {
                        let name = crate::synth::DRUM_NAMES[d.drum as usize];
                        let bars: Vec<String> = d.bars.iter().map(|b| b.iter().map(|v| drum_char(*v)).collect()).collect();
                        out += &format!("    {name} {}\n", bars.join("|"));
                    }
                }
                _ => return Err(format!("layer {} has chords or a stem; only imported notes and drums can be written out", l.name)),
            }
            out += "\n";
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;
    use crate::render::NoFiles;
    use crate::score;

    fn vlq(mut n: u32) -> Vec<u8> {
        let mut v = vec![(n & 0x7F) as u8];
        while n > 0x7F {
            n >>= 7;
            v.insert(0, ((n & 0x7F) as u8) | 0x80);
        }
        v
    }

    /// A type 0 file: events are (delta ticks, bytes).
    fn smf(ppq: u16, events: &[(u32, Vec<u8>)]) -> Vec<u8> {
        let mut trk = Vec::new();
        for (d, b) in events {
            trk.extend(vlq(*d));
            trk.extend(b);
        }
        trk.extend([0, 0xFF, 0x2F, 0]);
        let mut f = b"MThd".to_vec();
        f.extend([0, 0, 0, 6, 0, 0, 0, 1]);
        f.extend(ppq.to_be_bytes());
        f.extend(b"MTrk");
        f.extend((trk.len() as u32).to_be_bytes());
        f.extend(trk);
        f
    }
    fn tempo(bpm: u32) -> (u32, Vec<u8>) {
        let us = 60_000_000 / bpm;
        (0, vec![0xFF, 0x51, 3, (us >> 16) as u8, (us >> 8) as u8, us as u8])
    }
    fn on(d: u32, ch: u8, key: u8, vel: u8) -> (u32, Vec<u8>) {
        (d, vec![0x90 | ch, key, vel])
    }
    fn off(d: u32, ch: u8, key: u8) -> (u32, Vec<u8>) {
        (d, vec![0x80 | ch, key, 0])
    }
    fn program(ch: u8, p: u8) -> (u32, Vec<u8>) {
        (0, vec![0xC0 | ch, p])
    }

    #[test]
    fn tempo_notes_and_lengths_come_through_in_beats() {
        // 96 ticks a beat: C4 for a beat, a beat of rest, E4 for two beats
        let f = smf(96, &[tempo(90), program(0, 73), on(0, 0, 60, 100), off(96, 0, 60), on(96, 0, 64, 64), off(192, 0, 64)]);
        let i = import(&f, "tune", &MidiOptions::default()).unwrap();
        let t = &i.score.tracks[0];
        assert_eq!((t.tempo, t.beats, t.bars, t.name.as_str()), (90.0, 4, 1, "tune"));
        assert_eq!(t.layers.len(), 1);
        assert_eq!(t.layers[0].instrument, "chime"); // GM 73 is a flute
        let Content::Notes(ev) = &t.layers[0].content else { panic!() };
        let shape: Vec<(Vec<i32>, f32)> = ev.iter().map(|e| (e.pitches.clone(), e.beats)).collect();
        assert_eq!(shape, vec![(vec![60], 1.0), (vec![], 1.0), (vec![64], 2.0)]);
        assert!((ev[0].vel - 0.79).abs() < 0.01 && (ev[2].vel - 0.5).abs() < 0.01);
        assert_eq!(ev.iter().map(|e| e.beats).sum::<f32>(), 4.0);
    }

    #[test]
    fn notes_that_start_together_make_a_chord_and_overlapping_ones_get_their_own_voice() {
        let f = smf(48, &[tempo(100), on(0, 0, 60, 90), on(0, 0, 64, 90), on(0, 0, 67, 90), on(0, 0, 72, 90), off(96, 0, 60), off(0, 0, 64), off(0, 0, 67), off(96, 0, 72)]);
        let i = import(&f, "c", &MidiOptions::default()).unwrap();
        let t = &i.score.tracks[0];
        assert_eq!(t.layers.len(), 2, "the long C5 overlaps the chord");
        assert_eq!(t.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["ch1", "ch1b"]);
        let Content::Notes(a) = &t.layers[0].content else { panic!() };
        assert_eq!(a[0].pitches, vec![60, 64, 67]);
        assert_eq!(a[0].beats, 2.0);
        let Content::Notes(b) = &t.layers[1].content else { panic!() };
        assert_eq!((b[0].pitches.clone(), b[0].beats), (vec![72], 4.0));
    }

    #[test]
    fn too_many_overlapping_notes_are_dropped_and_reported() {
        // six notes held to the same time would be one chord, so stagger the starts
        let mut ev3 = vec![tempo(100)];
        for k in 0..6u8 {
            ev3.push(on(if k == 0 { 0 } else { 6 }, 0, 50 + k * 3, 90));
        }
        for k in 0..6u8 {
            ev3.push(off(if k == 0 { 200 } else { 0 }, 0, 50 + k * 3));
        }
        let i = import(&smf(96, &ev3), "x", &MidiOptions { max_voices: 3, ..MidiOptions::default() }).unwrap();
        assert_eq!(i.score.tracks[0].layers.len(), 3);
        assert!(i.notes.iter().any(|n| n.starts_with("3 notes dropped")), "{:?}", i.notes);
    }

    #[test]
    fn channel_ten_becomes_drums_on_the_sixteenth_grid() {
        // ppq 4 → a sixteenth is a tick. Kick on beats 1 and 3, hat on every beat's off-sixteenth, an unknown key 80
        let mut ev = vec![tempo(120)];
        ev.push(on(0, 9, 36, 120));
        ev.push(on(8, 9, 36, 90));
        ev.push(on(0, 9, 80, 100));
        ev.push(on(0, 9, 42, 90));
        for (d, k) in [(0, 36), (0, 36), (0, 80), (0, 42)] {
            ev.push(off(d + 1, 9, k));
        }
        let i = import(&smf(4, &ev), "beat", &MidiOptions::default()).unwrap();
        let t = &i.score.tracks[0];
        let Content::Drums(lines) = &t.layers[0].content else { panic!() };
        let kick = lines.iter().find(|l| l.drum == Drum::Kick).unwrap();
        assert_eq!(kick.bars[0].len(), 16);
        assert_eq!(kick.bars[0][0], 1.0);
        assert_eq!(kick.bars[0][8], 0.8);
        assert!(lines.iter().any(|l| l.drum == Drum::Hat));
        assert!(i.notes.iter().any(|n| n.contains("80")), "{:?}", i.notes);
    }

    #[test]
    fn bad_files_are_refused_with_a_reason() {
        assert!(import(b"hello", "x", &MidiOptions::default()).unwrap_err().contains("not a MIDI file"));
        let empty = smf(96, &[tempo(100)]);
        assert!(import(&empty, "x", &MidiOptions::default()).unwrap_err().contains("no notes"));
        let long = smf(96, &[on(0, 0, 60, 90), off(96 * 4 * 200, 0, 60)]);
        let e = import(&long, "x", &MidiOptions::default()).unwrap_err();
        assert!(e.contains("200 bars"), "{e}");
    }

    #[test]
    fn the_written_text_reads_back_as_the_same_score_and_plays() {
        let f = smf(96, &[tempo(100), program(0, 0), on(0, 0, 60, 100), off(48, 0, 60), on(0, 0, 64, 80), off(24, 0, 64), on(24, 0, 67, 50), off(96, 0, 67),
            on(0, 9, 36, 100), off(10, 9, 36), on(86, 9, 38, 70), off(10, 9, 38)]);
        let i = import(&f, "round trip", &MidiOptions { adaptive: true, ..MidiOptions::default() }).unwrap();
        assert_eq!(i.score.tracks[0].name, "round-trip");
        let text = to_text(&i.score).unwrap();
        let back = score::parse(&text).unwrap();
        assert_eq!(back, i.score, "{text}");
        assert!(back.tracks[0].layers.iter().any(|l| l.from > 0.0));

        let mut e = Engine::new(22_050);
        e.load_score(&back, &NoFiles).unwrap();
        e.set_intensity(1.0);
        e.play("round-trip").unwrap();
        let s = e.render_seconds(3.0);
        assert!(s.peak() > 0.05 && s.peak() <= 1.0);
    }

    #[test]
    fn instruments_and_drums_map_sensibly() {
        assert_eq!((gm_instrument(0), gm_instrument(33), gm_instrument(48), gm_instrument(73), gm_instrument(10)), ("pluck", "bass", "pad", "chime", "bell"));
        assert_eq!((gm_drum(36), gm_drum(38), gm_drum(42), gm_drum(46), gm_drum(81)), (Some(Drum::Kick), Some(Drum::Snare), Some(Drum::Hat), Some(Drum::OpenHat), None));
    }
}
