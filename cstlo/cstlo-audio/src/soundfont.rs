//! Real instrument sounds from SoundFont (`.sf2`) files.
//!
//! The built-in instruments are synthesized and small; a SoundFont brings sampled ones (a piano, a string section,
//! a General MIDI drum kit). This plays a MIDI file through one and hands back audio, which then works anywhere a
//! sample does: as a sound effect, or as a stem layer in a score. [`SoundFontLoader`] does the second automatically:
//! a score line `file tune.mid` is rendered through the font and looped like any other stem.
//!
//! The synthesis is the `rustysynth` crate (MIT), pure Rust.
use crate::render::{FsLoader, Loader};
use crate::sample::Sample;
use rustysynth::{MidiFile, MidiFileSequencer, SoundFont, Synthesizer, SynthesizerSettings};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

/// Longest piece rendered in one go (renders happen up front, so this keeps memory sensible).
pub const MAX_SECONDS: f64 = 600.0;

#[derive(Clone)]
pub struct Font {
    font: Arc<SoundFont>,
}

impl Font {
    pub fn from_bytes(bytes: &[u8]) -> Result<Font, String> {
        let font = SoundFont::new(&mut Cursor::new(bytes)).map_err(|e| format!("not a usable SoundFont: {e}"))?;
        Ok(Font { font: Arc::new(font) })
    }

    pub fn from_file(path: impl AsRef<std::path::Path>) -> Result<Font, String> {
        let p = path.as_ref();
        Font::from_bytes(&std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?)
    }

    /// Play a MIDI file once through the font. `tail` seconds of silence are added so the last notes ring out;
    /// leave it at 0 for a loop that must fit its bars exactly.
    pub fn render_midi(&self, midi: &[u8], rate: u32, tail: f32) -> Result<Sample, String> {
        let file = MidiFile::new(&mut Cursor::new(midi)).map_err(|e| format!("not a MIDI file: {e}"))?;
        let secs = file.get_length();
        if !(secs > 0.0) {
            return Err("the MIDI file has no notes".into());
        }
        if secs > MAX_SECONDS {
            return Err(format!("the MIDI file is {secs:.0} s long; the limit is {MAX_SECONDS:.0} s"));
        }
        let settings = SynthesizerSettings::new(rate as i32);
        let synth = Synthesizer::new(&self.font, &settings).map_err(|e| format!("SoundFont synthesizer: {e}"))?;
        let mut seq = MidiFileSequencer::new(synth);
        seq.play(&Arc::new(file), false);
        let frames = ((secs + tail.max(0.0) as f64) * rate as f64).round() as usize;
        let (mut l, mut r) = (vec![0.0f32; frames], vec![0.0f32; frames]);
        for (cl, cr) in l.chunks_mut(4096).zip(r.chunks_mut(4096)) {
            seq.render(cl, cr);
        }
        let mut data = Vec::with_capacity(frames * 2);
        for (a, b) in l.iter().zip(&r) {
            data.push(*a);
            data.push(*b);
        }
        Ok(Sample::from_interleaved(rate, 2, &data))
    }
}

/// A [`Loader`] that renders `.mid` files through a SoundFont and reads everything else (WAV) from the folder.
pub struct SoundFontLoader {
    pub font: Font,
    pub dir: PathBuf,
    pub rate: u32,
}

impl Loader for SoundFontLoader {
    fn load(&self, path: &str) -> Result<Sample, String> {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".mid") || lower.ends_with(".midi") {
            let full = self.dir.join(path);
            let bytes = std::fs::read(&full).map_err(|e| format!("{}: {e}", full.display()))?;
            self.font.render_midi(&bytes, self.rate, 0.0).map_err(|e| format!("{}: {e}", full.display()))
        } else {
            FsLoader(self.dir.clone()).load(path)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::engine::Engine;

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend((body.len() as u32).to_le_bytes());
        v.extend(body);
        if body.len() % 2 == 1 {
            v.push(0);
        }
        v
    }
    fn list(kind: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
        let mut body = kind.to_vec();
        for p in parts {
            body.extend(p);
        }
        chunk(b"LIST", &body)
    }
    fn name(s: &str) -> [u8; 20] {
        let mut n = [0u8; 20];
        n[..s.len()].copy_from_slice(s.as_bytes());
        n
    }
    fn gens(g: &[(u16, i16)]) -> Vec<u8> {
        g.iter().flat_map(|(o, a)| o.to_le_bytes().into_iter().chain(a.to_le_bytes())).collect()
    }

    /// The smallest useful SoundFont: one preset (bank 0, patch 0) holding one looped sine that sounds as A4.
    pub fn tiny_sf2() -> Vec<u8> {
        let period = 100usize; // at 44100 Hz that is 441 Hz, close enough to A4 for the test
        let cycles = 40;
        let n = period * cycles;
        let mut smpl: Vec<u8> = (0..n).flat_map(|i| (((i as f32 / period as f32 * std::f32::consts::TAU).sin() * 12000.0) as i16).to_le_bytes()).collect();
        smpl.extend(vec![0u8; 46 * 2]);

        let info = list(b"INFO", &[chunk(b"ifil", &[2, 0, 1, 0]), chunk(b"isng", b"EMU8000\0"), chunk(b"INAM", b"tiny\0\0")]);
        let sdta = list(b"sdta", &[chunk(b"smpl", &smpl)]);

        let mut phdr = Vec::new();
        for (nm, bag) in [("sine", 0u16), ("EOP", 1)] {
            phdr.extend(name(nm));
            phdr.extend(0u16.to_le_bytes()); // preset
            phdr.extend(0u16.to_le_bytes()); // bank
            phdr.extend(bag.to_le_bytes());
            phdr.extend([0u8; 12]);
        }
        let pbag: Vec<u8> = [0u16, 0, 1, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let pmod = vec![0u8; 10];
        let pgen = gens(&[(41, 0), (0, 0)]); // instrument 0, then the terminator
        let mut inst = Vec::new();
        for (nm, bag) in [("sine", 0u16), ("EOI", 1)] {
            inst.extend(name(nm));
            inst.extend(bag.to_le_bytes());
        }
        let ibag: Vec<u8> = [0u16, 0, 3, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let imod = vec![0u8; 10];
        // sampleModes 1 = loop; releaseVolEnv about 0.2 s; sampleID last
        let igen = gens(&[(54, 1), (38, -2800), (53, 0), (0, 0)]);
        let mut shdr = Vec::new();
        shdr.extend(name("sine"));
        for v in [0u32, n as u32, 0, n as u32, 44_100] {
            shdr.extend(v.to_le_bytes());
        }
        shdr.extend([69u8, 0]); // original pitch A4, correction 0
        shdr.extend(0u16.to_le_bytes());
        shdr.extend(1u16.to_le_bytes()); // mono sample
        shdr.extend(name("EOS"));
        shdr.extend([0u8; 26]);
        let pdta = list(
            b"pdta",
            &[chunk(b"phdr", &phdr), chunk(b"pbag", &pbag), chunk(b"pmod", &pmod), chunk(b"pgen", &pgen), chunk(b"inst", &inst), chunk(b"ibag", &ibag), chunk(b"imod", &imod), chunk(b"igen", &igen), chunk(b"shdr", &shdr)],
        );
        let mut body = b"sfbk".to_vec();
        for p in [info, sdta, pdta] {
            body.extend(p);
        }
        chunk(b"RIFF", &body)
    }

    fn vlq(mut n: u32) -> Vec<u8> {
        let mut v = vec![(n & 0x7F) as u8];
        while n > 0x7F {
            n >>= 7;
            v.insert(0, ((n & 0x7F) as u8) | 0x80);
        }
        v
    }
    /// One note of `key` lasting `beats` beats at 120 bpm (so half a second a beat).
    pub fn one_note_midi(key: u8, beats: u32) -> Vec<u8> {
        let mut t = vec![0, 0xFF, 0x51, 3, 0x07, 0xA1, 0x20, 0, 0x90, key, 100];
        t.extend(vlq(beats * 96));
        t.extend([0x80, key, 0, 0, 0xFF, 0x2F, 0]);
        let mut f = b"MThd".to_vec();
        f.extend([0, 0, 0, 6, 0, 0, 0, 1, 0, 96]);
        f.extend(b"MTrk");
        f.extend((t.len() as u32).to_be_bytes());
        f.extend(t);
        f
    }

    fn frequency(s: &Sample, from: f32, to: f32) -> f32 {
        let rate = s.rate as f32;
        let (a, b) = ((from * rate) as usize, (to * rate) as usize);
        let mono: Vec<f32> = (a..b).map(|i| s.data[i * 2]).collect();
        let crossings = mono.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f32 / (to - from)
    }

    #[test]
    fn a_midi_note_sounds_at_its_pitch_through_the_font() {
        let font = Font::from_bytes(&tiny_sf2()).unwrap();
        let a4 = font.render_midi(&one_note_midi(69, 2), 44_100, 0.5).unwrap();
        assert!((a4.seconds() - 1.5).abs() < 0.01, "{}", a4.seconds());
        assert!(a4.peak() > 0.01 && a4.peak() <= 1.0, "peak {}", a4.peak());
        let f = frequency(&a4, 0.2, 0.9);
        assert!((f - 441.0).abs() < 8.0, "A4 came out at {f} Hz");
        // an octave up (key 81) has twice the frequency
        let a5 = font.render_midi(&one_note_midi(81, 2), 44_100, 0.0).unwrap();
        let f5 = frequency(&a5, 0.2, 0.9);
        assert!((f5 / f - 2.0).abs() < 0.05, "{f5} vs {f}");
        // and the tail is quiet again after the release
        let end = &a4.data[(1.4 * 44_100.0) as usize * 2..];
        assert!(end.iter().all(|x| x.abs() < 0.02));
    }

    #[test]
    fn rates_other_than_44100_work_and_bad_input_is_refused() {
        let font = Font::from_bytes(&tiny_sf2()).unwrap();
        let s = font.render_midi(&one_note_midi(69, 1), 22_050, 0.0).unwrap();
        assert_eq!(s.rate, 22_050);
        assert!((frequency(&s, 0.1, 0.4) - 441.0).abs() < 12.0);
        assert!(Font::from_bytes(b"RIFFnope").is_err());
        assert!(font.render_midi(b"MThd garbage", 44_100, 0.0).is_err());
    }

    #[test]
    fn a_score_can_use_a_midi_file_as_a_stem_through_the_font() {
        let dir = std::env::temp_dir().join(format!("lo-sf2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tune.mid"), one_note_midi(69, 4)).unwrap(); // 2 s = 1 bar at 120 bpm in 4/4
        let font = Font::from_bytes(&tiny_sf2()).unwrap();
        let loader = SoundFontLoader { font, dir: dir.clone(), rate: 22_050 };
        let mut e = Engine::new(22_050);
        e.load_text("track song\n  tempo 120\n  bars 2\n  layer lead\n    file tune.mid\n    stem_bars 1\n", &loader).unwrap();
        e.play("song").unwrap();
        let s = e.render_seconds(4.0);
        assert!(s.peak() > 0.01, "silent, peak {}", s.peak());
        let missing = e.load_text("track t2\n  layer a\n    file nothing.mid\n", &loader);
        assert!(missing.unwrap_err().contains("nothing.mid"));
        std::fs::remove_dir_all(dir).ok();
    }
}
