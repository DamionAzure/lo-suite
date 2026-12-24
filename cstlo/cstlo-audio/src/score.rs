//! The text format music is written in. One line per setting, `#` starts a comment, indentation is ignored:
//!
//! ```text
//! track explore
//!   tempo 84
//!   bars 8
//!   layer pad
//!     instrument pad
//!     chords Am F C G
//!   layer pluck
//!     from 0.3
//!     instrument pluck
//!     chords Am F C G
//!     style arp
//!   layer drums
//!     from 0.5
//!     kick  x...|x...
//!     hat   ..x.
//!
//! stinger win
//!   tempo 120
//!   instrument bell
//!   notes C5:0.5 E5:0.5 G5:1 C6:2
//! ```
use crate::synth::{DRUM_NAMES, Drum, PATCH_NAMES, Patch};
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantize {
    Beat,
    Bar,
}

/// One note, chord (several pitches) or rest (none), in beats.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteEv {
    pub pitches: Vec<i32>,
    pub beats: f32,
    pub vel: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chord {
    pub name: String,
    /// Pitch class 0..11 (C is 0).
    pub root: i32,
    pub intervals: Vec<i32>,
    pub beats: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Pad,
    Arp,
    Stab,
    /// Just the root note of each chord, on every beat: a bass line that follows the harmony.
    Root,
}

/// One drum and its pattern, bar by bar; each step is a velocity (0 is a rest).
#[derive(Clone, Debug, PartialEq)]
pub struct DrumLine {
    pub drum: Drum,
    pub bars: Vec<Vec<f32>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Chords { chords: Vec<Chord>, style: Style },
    Notes(Vec<NoteEv>),
    Drums(Vec<DrumLine>),
    /// A recorded stem at the track's tempo, `bars` long, looped to fill the track.
    Stem { file: String, bars: Option<u32> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub instrument: String,
    pub gain: f32,
    pub pan: f32,
    pub reverb: f32,
    /// Heard when `from <= intensity < until`.
    pub from: f32,
    pub until: f32,
    pub mode: Option<String>,
    pub octave: i32,
    pub content: Content,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: String,
    pub tempo: f32,
    pub beats: u32,
    pub bars: u32,
    pub quantize: Quantize,
    /// Beats a layer takes to fade in or out.
    pub fade: f32,
    /// Beats the old track and the new one overlap when switching.
    pub crossfade: f32,
    pub gain: f32,
    pub normalize: bool,
    pub layers: Vec<Layer>,
}

impl Track {
    pub fn loop_beats(&self) -> u32 {
        self.beats * self.bars
    }
    pub fn seconds_per_beat(&self) -> f32 {
        60.0 / self.tempo
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stinger {
    pub name: String,
    pub tempo: f32,
    pub instrument: String,
    pub gain: f32,
    pub reverb: f32,
    pub notes: Vec<NoteEv>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Score {
    pub tracks: Vec<Track>,
    pub stingers: Vec<Stinger>,
}

impl Score {
    pub fn track(&self, name: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.name == name)
    }
    pub fn stinger(&self, name: &str) -> Option<&Stinger> {
        self.stingers.iter().find(|t| t.name == name)
    }
    /// Add everything from `other` (a later definition of the same name replaces the earlier one).
    pub fn merge(&mut self, other: Score) {
        for t in other.tracks {
            self.tracks.retain(|x| x.name != t.name);
            self.tracks.push(t);
        }
        for s in other.stingers {
            self.stingers.retain(|x| x.name != s.name);
            self.stingers.push(s);
        }
    }
}

/// `C4` is MIDI 60. Sharps `#`, flats `b`; `m60` is a MIDI number written directly.
pub fn parse_pitch(s: &str) -> Option<i32> {
    if let Some(n) = s.strip_prefix('m') {
        return n.parse::<i32>().ok().filter(|n| (0..=127).contains(n));
    }
    let mut ch = s.chars();
    let base = match ch.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = ch.collect();
    let (acc, oct) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, &rest[..]),
    };
    let oct: i32 = oct.parse().ok()?;
    let m = (oct + 1) * 12 + base + acc;
    (0..=127).contains(&m).then_some(m)
}

/// A chord symbol such as `Am`, `F`, `G7`, `Dm7`, `Cmaj7`, `Asus4`, `E5`, `Bdim`.
pub fn parse_chord(s: &str) -> Option<Chord> {
    let (name, beats) = match s.split_once(':') {
        Some((n, b)) => (n, Some(b.parse::<f32>().ok().filter(|b| *b > 0.0)?)),
        None => (s, None),
    };
    let mut ch = name.chars();
    let letter = ch.next()?.to_ascii_uppercase();
    let base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = ch.collect();
    let (acc, quality): (i32, &str) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, &rest[..]),
    };
    let intervals: Vec<i32> = match quality {
        "" | "maj" => vec![0, 4, 7],
        "m" | "min" => vec![0, 3, 7],
        "7" => vec![0, 4, 7, 10],
        "m7" | "min7" => vec![0, 3, 7, 10],
        "maj7" => vec![0, 4, 7, 11],
        "sus2" => vec![0, 2, 7],
        "sus4" => vec![0, 5, 7],
        "dim" => vec![0, 3, 6],
        "aug" => vec![0, 4, 8],
        "5" => vec![0, 7],
        _ => return None,
    };
    Some(Chord { name: name.to_string(), root: (base + acc).rem_euclid(12), intervals, beats })
}

fn parse_note_token(tok: &str) -> Result<NoteEv, String> {
    let (body, vel) = match tok.split_once('@') {
        Some((b, v)) => (b, v.parse::<f32>().ok().filter(|v| (0.0..=1.0).contains(v)).ok_or(format!("'{v}' is not a velocity between 0 and 1"))?),
        None => (tok, 0.85),
    };
    let (pitch_part, beats) = match body.split_once(':') {
        Some((p, b)) => (p, b.parse::<f32>().ok().filter(|b| *b > 0.0).ok_or(format!("'{b}' is not a length in beats"))?),
        None => (body, 1.0),
    };
    if pitch_part == "r" {
        return Ok(NoteEv { pitches: vec![], beats, vel });
    }
    let pitches = pitch_part
        .split('+')
        .map(|p| parse_pitch(p).ok_or(format!("'{p}' is not a note (try C4, F#3, Bb2, or r for a rest)")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(NoteEv { pitches, beats, vel })
}

fn parse_notes(rest: &str) -> Result<Vec<NoteEv>, String> {
    let v = rest.split_whitespace().map(parse_note_token).collect::<Result<Vec<_>, _>>()?;
    if v.is_empty() {
        return Err("no notes after 'notes'".into());
    }
    Ok(v)
}

fn parse_drum_pattern(rest: &str) -> Result<Vec<Vec<f32>>, String> {
    let mut bars = Vec::new();
    for bar in rest.split('|').map(|b| b.trim()).filter(|b| !b.is_empty()) {
        let mut steps = Vec::new();
        for c in bar.chars().filter(|c| !c.is_whitespace()) {
            steps.push(match c {
                'x' => 0.8,
                'X' => 1.0,
                'o' => 0.4,
                '.' | '-' => 0.0,
                other => return Err(format!("'{other}' in a drum pattern (use x X o . and | between bars)")),
            });
        }
        bars.push(steps);
    }
    if bars.is_empty() {
        return Err("empty drum pattern".into());
    }
    Ok(bars)
}

fn num(s: &str, what: &str) -> Result<f32, String> {
    s.trim().parse::<f32>().ok().filter(|v| v.is_finite()).ok_or(format!("{what} needs a number, not '{s}'"))
}

fn on_off(s: &str) -> Result<bool, String> {
    match s.trim() {
        "on" | "yes" | "true" => Ok(true),
        "off" | "no" | "false" => Ok(false),
        other => Err(format!("expected on or off, not '{other}'")),
    }
}

struct LayerDraft {
    line: usize,
    name: String,
    instrument: Option<String>,
    gain: f32,
    pan: f32,
    reverb: f32,
    from: f32,
    until: f32,
    mode: Option<String>,
    octave: Option<i32>,
    chords: Option<Vec<Chord>>,
    style: Option<Style>,
    notes: Option<Vec<NoteEv>>,
    drums: Vec<DrumLine>,
    file: Option<String>,
    stem_bars: Option<u32>,
    kind: Option<String>,
}

enum Open {
    None,
    Track(Track, Option<LayerDraft>),
    Stinger(Stinger),
}

fn finish_layer(d: LayerDraft) -> Result<Layer, ParseError> {
    let err = |m: String| ParseError { line: d.line, message: format!("layer '{}': {m}", d.name) };
    let kinds = [d.chords.is_some(), d.notes.is_some(), !d.drums.is_empty(), d.file.is_some()].iter().filter(|b| **b).count();
    if kinds == 0 {
        return Err(err("has no content (give it chords, notes, drum lines or a file)".into()));
    }
    if kinds > 1 {
        return Err(err("mixes chords, notes, drums or a file; use one kind per layer".into()));
    }
    let want = match (&d.chords, &d.notes, d.drums.is_empty(), &d.file) {
        (Some(_), ..) => "chords",
        (_, Some(_), ..) => "notes",
        (_, _, false, _) => "drums",
        _ => "stem",
    };
    if let Some(k) = &d.kind {
        if k != want {
            return Err(err(format!("says kind {k} but its content is {want}")));
        }
    }
    let instrument = d.instrument.clone().unwrap_or_else(|| {
        match want {
            "chords" => "pad",
            "notes" => "lead",
            _ => "",
        }
        .to_string()
    });
    let content = match want {
        "chords" => Content::Chords { chords: d.chords.unwrap(), style: d.style.unwrap_or(Style::Pad) },
        "notes" => Content::Notes(d.notes.unwrap()),
        "drums" => Content::Drums(d.drums),
        _ => Content::Stem { file: d.file.unwrap(), bars: d.stem_bars },
    };
    Ok(Layer {
        name: d.name,
        instrument,
        gain: d.gain,
        pan: d.pan,
        reverb: d.reverb,
        from: d.from,
        until: d.until,
        mode: d.mode,
        octave: d.octave.unwrap_or(match &content {
            Content::Chords { style: Style::Pad, .. } => 3,
            Content::Chords { style: Style::Root, .. } => 2,
            Content::Chords { .. } => 4,
            _ => 4,
        }),
        content,
    })
}

fn check_instrument(name: &str) -> Result<(), String> {
    if Patch::preset(name).is_some() {
        Ok(())
    } else {
        Err(format!("no instrument called '{name}' (have {})", PATCH_NAMES.join(", ")))
    }
}

pub fn parse(text: &str) -> Result<Score, ParseError> {
    let mut score = Score::default();
    let mut open = Open::None;
    let mut last_line = 0;

    fn close(open: Open, score: &mut Score) -> Result<(), ParseError> {
        match open {
            Open::None => {}
            Open::Track(mut t, layer) => {
                if let Some(l) = layer {
                    t.layers.push(finish_layer(l)?);
                }
                score.tracks.push(t);
            }
            Open::Stinger(s) => score.stingers.push(s),
        }
        Ok(())
    }

    for (idx, raw) in text.lines().enumerate() {
        let line = idx + 1;
        last_line = line;
        let content = raw.split('#').next().unwrap_or("").trim();
        if content.is_empty() {
            continue;
        }
        let (key, rest) = match content.split_once(char::is_whitespace) {
            Some((k, r)) => (k, r.trim()),
            None => (content, ""),
        };
        let fail = |message: String| ParseError { line, message };

        // headings
        if key == "track" || key == "stinger" || key == "layer" {
            if rest.is_empty() || rest.contains(char::is_whitespace) {
                return Err(fail(format!("'{key}' needs one name, like '{key} explore'")));
            }
            match key {
                "layer" => {
                    let Open::Track(t, layer) = &mut open else {
                        return Err(fail("'layer' belongs inside a track".into()));
                    };
                    if let Some(l) = layer.take() {
                        t.layers.push(finish_layer(l)?);
                    }
                    if t.layers.iter().any(|l| l.name == rest) {
                        return Err(fail(format!("the track already has a layer called '{rest}'")));
                    }
                    *layer = Some(LayerDraft {
                        line,
                        name: rest.to_string(),
                        instrument: None,
                        gain: 1.0,
                        pan: 0.0,
                        reverb: 0.0,
                        from: 0.0,
                        until: f32::INFINITY,
                        mode: None,
                        octave: None,
                        chords: None,
                        style: None,
                        notes: None,
                        drums: vec![],
                        file: None,
                        stem_bars: None,
                        kind: None,
                    });
                }
                "track" => {
                    close(std::mem::replace(&mut open, Open::None), &mut score)?;
                    if score.tracks.iter().any(|t| t.name == rest) {
                        return Err(fail(format!("there is already a track called '{rest}'")));
                    }
                    open = Open::Track(
                        Track { name: rest.into(), tempo: 100.0, beats: 4, bars: 8, quantize: Quantize::Bar, fade: 4.0, crossfade: 4.0, gain: 1.0, normalize: true, layers: vec![] },
                        None,
                    );
                }
                _ => {
                    close(std::mem::replace(&mut open, Open::None), &mut score)?;
                    if score.stingers.iter().any(|t| t.name == rest) {
                        return Err(fail(format!("there is already a stinger called '{rest}'")));
                    }
                    open = Open::Stinger(Stinger { name: rest.into(), tempo: 100.0, instrument: "bell".into(), gain: 1.0, reverb: 0.2, notes: vec![] });
                }
            }
            continue;
        }

        let r: Result<(), String> = (|| {
            match &mut open {
                Open::None => Err(format!("'{key}' has to come after a 'track' or 'stinger' line")),
                Open::Stinger(s) => match key {
                    "tempo" => num(rest, "tempo").and_then(|v| if (20.0..=300.0).contains(&v) { s.tempo = v; Ok(()) } else { Err("tempo should be between 20 and 300".into()) }),
                    "instrument" => check_instrument(rest).map(|_| s.instrument = rest.into()),
                    "gain" => num(rest, "gain").map(|v| s.gain = v.max(0.0)),
                    "reverb" => num(rest, "reverb").map(|v| s.reverb = v.clamp(0.0, 1.0)),
                    "notes" => parse_notes(rest).map(|n| s.notes = n),
                    other => Err(format!("a stinger has no '{other}' (tempo, instrument, gain, reverb, notes)")),
                },
                Open::Track(t, layer) => match (layer.as_mut(), key) {
                    (None, "tempo") => num(rest, "tempo").and_then(|v| if (20.0..=300.0).contains(&v) { t.tempo = v; Ok(()) } else { Err("tempo should be between 20 and 300".into()) }),
                    (None, "beats") => rest.parse::<u32>().ok().filter(|v| (1..=16).contains(v)).map(|v| t.beats = v).ok_or("beats per bar should be a whole number from 1 to 16".into()),
                    (None, "bars") => rest.parse::<u32>().ok().filter(|v| (1..=256).contains(v)).map(|v| t.bars = v).ok_or("bars should be a whole number from 1 to 256".into()),
                    (None, "quantize") => match rest {
                        "beat" => Ok(t.quantize = Quantize::Beat),
                        "bar" => Ok(t.quantize = Quantize::Bar),
                        o => Err(format!("quantize is beat or bar, not '{o}'")),
                    },
                    (None, "fade") => num(rest, "fade").map(|v| t.fade = v.max(0.0)),
                    (None, "crossfade") => num(rest, "crossfade").map(|v| t.crossfade = v.max(0.0)),
                    (None, "gain") => num(rest, "gain").map(|v| t.gain = v.max(0.0)),
                    (None, "normalize") => on_off(rest).map(|v| t.normalize = v),
                    (None, other) => Err(format!("a track has no '{other}' (tempo, beats, bars, quantize, fade, crossfade, gain, normalize), or start a layer")),
                    (Some(l), "kind") => match rest {
                        "chords" | "notes" | "drums" | "stem" => Ok(l.kind = Some(rest.into())),
                        o => Err(format!("kind is chords, notes, drums or stem, not '{o}'")),
                    },
                    (Some(l), "instrument") => check_instrument(rest).map(|_| l.instrument = Some(rest.into())),
                    (Some(l), "gain") => num(rest, "gain").map(|v| l.gain = v.max(0.0)),
                    (Some(l), "pan") => num(rest, "pan").map(|v| l.pan = v.clamp(-1.0, 1.0)),
                    (Some(l), "reverb") => num(rest, "reverb").map(|v| l.reverb = v.clamp(0.0, 1.0)),
                    (Some(l), "from") => num(rest, "from").map(|v| l.from = v),
                    (Some(l), "until") => num(rest, "until").map(|v| l.until = v),
                    (Some(l), "mode") => if rest.is_empty() { Err("mode needs a name".into()) } else { Ok(l.mode = Some(rest.into())) },
                    (Some(l), "octave") => rest.parse::<i32>().ok().filter(|o| (-1..=8).contains(o)).map(|o| l.octave = Some(o)).ok_or("octave should be a whole number from -1 to 8".into()),
                    (Some(l), "style") => match rest {
                        "pad" => Ok(l.style = Some(Style::Pad)),
                        "arp" => Ok(l.style = Some(Style::Arp)),
                        "stab" => Ok(l.style = Some(Style::Stab)),
                        "root" => Ok(l.style = Some(Style::Root)),
                        o => Err(format!("style is pad, arp, stab or root, not '{o}'")),
                    },
                    (Some(l), "chords") => rest
                        .split_whitespace()
                        .map(|c| parse_chord(c).ok_or(format!("'{c}' is not a chord (try Am, F, G7, Dm7, Cmaj7, Asus4)")))
                        .collect::<Result<Vec<_>, _>>()
                        .and_then(|c| if c.is_empty() { Err("no chords after 'chords'".into()) } else { Ok(l.chords = Some(c)) }),
                    (Some(l), "notes") => parse_notes(rest).map(|n| l.notes = Some(n)),
                    (Some(l), "file") => if rest.is_empty() { Err("file needs a path".into()) } else { Ok(l.file = Some(rest.into())) },
                    (Some(l), "stem_bars") => rest.parse::<u32>().ok().filter(|v| *v >= 1).map(|v| l.stem_bars = Some(v)).ok_or("stem_bars should be a whole number, 1 or more".into()),
                    (Some(l), drum) if Drum::from_name(drum).is_some() => parse_drum_pattern(rest).map(|bars| l.drums.push(DrumLine { drum: Drum::from_name(drum).unwrap(), bars })),
                    (Some(_), other) => Err(format!("a layer has no '{other}' (instrument, gain, pan, reverb, from, until, mode, octave, chords, style, notes, file, stem_bars, or a drum: {})", DRUM_NAMES.join(" "))),
                },
            }
        })();
        r.map_err(fail)?;
    }
    let _ = last_line;
    close(open, &mut score)?;
    for t in &score.stingers {
        if t.notes.is_empty() {
            return Err(ParseError { line: 1, message: format!("stinger '{}' has no notes", t.name) });
        }
    }
    for t in &score.tracks {
        if t.layers.is_empty() {
            return Err(ParseError { line: 1, message: format!("track '{}' has no layers", t.name) });
        }
    }
    Ok(score)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
# a small one
track explore
  tempo 84
  bars 4
  quantize beat
  layer pad
    chords Am F C:2 G7
    from 0
  layer drums
    from 0.5
    until 1.5
    mode calm
    kick x...|x.x.
    hat ..x. # offbeat
  layer low
    notes A2:1 r:0.5 A2:0.5@0.5 C3+E3:2
    instrument bass
    pan -0.3

stinger win
  tempo 120
  notes C5:0.5 E5 G5:2
";

    #[test]
    fn a_whole_score_parses_into_the_right_pieces() {
        let s = parse(SAMPLE).unwrap();
        assert_eq!((s.tracks.len(), s.stingers.len()), (1, 1));
        let t = s.track("explore").unwrap();
        assert_eq!((t.tempo, t.bars, t.beats, t.quantize, t.loop_beats()), (84.0, 4, 4, Quantize::Beat, 16));
        assert_eq!(t.layers.len(), 3);
        let Content::Chords { chords, style } = &t.layers[0].content else { panic!() };
        assert_eq!((chords.len(), *style, chords[2].beats), (4, Style::Pad, Some(2.0)));
        assert_eq!(chords[0].root, 9);
        assert_eq!(chords[0].intervals, vec![0, 3, 7]);
        assert_eq!(chords[3].intervals.len(), 4);
        let d = &t.layers[1];
        assert_eq!((d.from, d.until, d.mode.as_deref()), (0.5, 1.5, Some("calm")));
        let Content::Drums(lines) = &d.content else { panic!() };
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].bars, vec![vec![0.8, 0.0, 0.0, 0.0], vec![0.8, 0.0, 0.8, 0.0]]);
        let n = &t.layers[2];
        assert_eq!((n.instrument.as_str(), n.pan), ("bass", -0.3));
        let Content::Notes(ev) = &n.content else { panic!() };
        assert_eq!(ev.len(), 4);
        assert_eq!(ev[0].pitches, vec![45]);
        assert!(ev[1].pitches.is_empty());
        assert_eq!(ev[2].vel, 0.5);
        assert_eq!(ev[3].pitches, vec![48, 52]);
        let w = s.stinger("win").unwrap();
        assert_eq!((w.tempo, w.notes.len(), w.notes[1].beats), (120.0, 3, 1.0));
    }

    #[test]
    fn pitches_and_chords_are_read_correctly() {
        assert_eq!(parse_pitch("C4"), Some(60));
        assert_eq!(parse_pitch("A4"), Some(69));
        assert_eq!(parse_pitch("F#3"), Some(54));
        assert_eq!(parse_pitch("Bb2"), Some(46));
        assert_eq!(parse_pitch("m72"), Some(72));
        assert_eq!(parse_pitch("H4"), None);
        assert_eq!(parse_pitch("C"), None);
        assert_eq!(parse_pitch("C99"), None);
        let c = parse_chord("Bbmaj7").unwrap();
        assert_eq!((c.root, c.intervals), (10, vec![0, 4, 7, 11]));
        assert_eq!(parse_chord("F#m").unwrap().root, 6);
        assert!(parse_chord("Hm").is_none() && parse_chord("Cxyz").is_none() && parse_chord("C:0").is_none());
    }

    fn fails_at(text: &str, line: usize, containing: &str) {
        let e = parse(text).unwrap_err();
        assert_eq!(e.line, line, "{e}");
        assert!(e.message.contains(containing), "{e}");
    }

    #[test]
    fn mistakes_are_reported_with_the_line_and_what_to_do() {
        fails_at("tempo 90", 1, "after a 'track'");
        fails_at("track a\n  tempo fast", 2, "needs a number");
        fails_at("track a\n  tempo 900", 2, "between 20 and 300");
        fails_at("track a\n  layer x\n    instrument kazoo", 3, "no instrument called 'kazoo'");
        fails_at("track a\n  layer x\n    chords Am Hm", 3, "'Hm' is not a chord");
        fails_at("track a\n  layer x\n    notes C4 Q9", 3, "'Q9' is not a note");
        fails_at("track a\n  layer x\n    kick x?..", 3, "drum pattern");
        fails_at("track a\n  layer x\n    wobble 3", 3, "no 'wobble'");
        fails_at("track a\n  layer x\n    notes C4\n  layer x", 4, "already has a layer");
        fails_at("track a\n  layer x\n  layer y\n    notes C4", 2, "no content");
        fails_at("track a\n  layer x\n    notes C4\n    chords C", 2, "one kind per layer");
        fails_at("track a\n  layer x\n    kind drums\n    notes C4", 2, "says kind drums");
        fails_at("layer x", 1, "inside a track");
        fails_at("track a\n  layer x\n    notes C4\ntrack a", 4, "already a track");
        fails_at("track a b", 1, "one name");
        fails_at("track a\n  quantize often", 2, "beat or bar");
        fails_at("track a", 1, "no layers");
        fails_at("stinger s\n  tempo 90", 1, "no notes");
        assert_eq!(parse("track a\n  layer x\n    notes C4\n    gain x").unwrap_err().to_string(), "line 4: gain needs a number, not 'x'");
    }

    #[test]
    fn stems_and_defaults_and_merging() {
        let s = parse("track t\n layer v\n  file stems/v.wav\n  stem_bars 4\n layer p\n  chords C").unwrap();
        let t = &s.tracks[0];
        assert_eq!(t.layers[0].content, Content::Stem { file: "stems/v.wav".into(), bars: Some(4) });
        assert_eq!((t.tempo, t.beats, t.bars, t.quantize, t.normalize), (100.0, 4, 8, Quantize::Bar, true));
        assert_eq!((t.layers[1].instrument.as_str(), t.layers[1].octave, t.layers[1].until), ("pad", 3, f32::INFINITY));
        let mut a = parse("track t\n layer a\n  chords C").unwrap();
        a.merge(parse("track t\n layer b\n  chords G\ntrack u\n layer c\n  chords D").unwrap());
        assert_eq!(a.tracks.len(), 2);
        assert_eq!(a.track("t").unwrap().layers[0].name, "b");
    }
}
