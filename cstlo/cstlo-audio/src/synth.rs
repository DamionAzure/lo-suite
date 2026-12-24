//! Instruments. A [`Patch`] is a few oscillators, an envelope and a low-pass filter; a [`Drum`] is a short
//! recipe of its own. Both render a single note or hit to a mono buffer, so the renderer can place them
//! wherever the score says.
use crate::dsp::{Adsr, Biquad, FilterKind, Rng, Wave, midi_to_hz, osc};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Osc {
    pub wave: Wave,
    /// Multiple of the note's frequency.
    pub ratio: f32,
    pub gain: f32,
    /// Detune in cents.
    pub cents: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    pub oscs: Vec<Osc>,
    pub adsr: Adsr,
    /// Low-pass cutoff in Hz at the start of the note...
    pub cutoff: f32,
    /// ...and where it falls to over `sweep` seconds (equal for a fixed filter).
    pub cutoff_end: f32,
    pub sweep: f32,
    pub q: f32,
    /// Slow pitch wobble: depth in cents, speed in Hz.
    pub vibrato: (f32, f32),
}

pub const PATCH_NAMES: &[&str] = &["pad", "bass", "lead", "pluck", "bell", "chime", "organ", "sub"];

fn o(wave: Wave, ratio: f32, gain: f32, cents: f32) -> Osc {
    Osc { wave, ratio, gain, cents }
}

impl Patch {
    pub fn preset(name: &str) -> Option<Patch> {
        let adsr = |attack, decay, sustain, release| Adsr { attack, decay, sustain, release };
        Some(match name {
            "pad" => Patch {
                oscs: vec![o(Wave::Saw, 1.0, 0.35, -9.0), o(Wave::Saw, 1.0, 0.35, 9.0), o(Wave::Tri, 0.5, 0.3, 0.0)],
                adsr: adsr(0.45, 0.4, 0.8, 0.9),
                cutoff: 1400.0,
                cutoff_end: 1400.0,
                sweep: 0.0,
                q: 0.7,
                vibrato: (6.0, 4.5),
            },
            "bass" => Patch {
                oscs: vec![o(Wave::Saw, 1.0, 0.6, 0.0), o(Wave::Square, 0.5, 0.4, 0.0)],
                adsr: adsr(0.005, 0.15, 0.6, 0.12),
                cutoff: 900.0,
                cutoff_end: 300.0,
                sweep: 0.25,
                q: 1.2,
                vibrato: (0.0, 0.0),
            },
            "sub" => Patch {
                oscs: vec![o(Wave::Sine, 1.0, 0.9, 0.0)],
                adsr: adsr(0.01, 0.1, 0.9, 0.15),
                cutoff: 400.0,
                cutoff_end: 400.0,
                sweep: 0.0,
                q: 0.7,
                vibrato: (0.0, 0.0),
            },
            "lead" => Patch {
                oscs: vec![o(Wave::Square, 1.0, 0.45, -5.0), o(Wave::Saw, 1.0, 0.35, 5.0)],
                adsr: adsr(0.02, 0.2, 0.65, 0.25),
                cutoff: 3200.0,
                cutoff_end: 2000.0,
                sweep: 0.4,
                q: 1.0,
                vibrato: (12.0, 5.5),
            },
            "pluck" => Patch {
                oscs: vec![o(Wave::Saw, 1.0, 0.5, 0.0), o(Wave::Tri, 2.0, 0.3, 3.0)],
                adsr: adsr(0.002, 0.28, 0.0, 0.1),
                cutoff: 4200.0,
                cutoff_end: 600.0,
                sweep: 0.3,
                q: 0.9,
                vibrato: (0.0, 0.0),
            },
            "bell" => Patch {
                oscs: vec![o(Wave::Sine, 1.0, 0.5, 0.0), o(Wave::Sine, 2.76, 0.25, 0.0), o(Wave::Sine, 5.4, 0.12, 0.0)],
                adsr: adsr(0.002, 1.2, 0.0, 0.6),
                cutoff: 9000.0,
                cutoff_end: 9000.0,
                sweep: 0.0,
                q: 0.7,
                vibrato: (0.0, 0.0),
            },
            "chime" => Patch {
                oscs: vec![o(Wave::Sine, 1.0, 0.6, 0.0), o(Wave::Sine, 3.0, 0.2, 0.0), o(Wave::Tri, 2.0, 0.15, 0.0)],
                adsr: adsr(0.003, 0.5, 0.0, 0.4),
                cutoff: 8000.0,
                cutoff_end: 8000.0,
                sweep: 0.0,
                q: 0.7,
                vibrato: (0.0, 0.0),
            },
            "organ" => Patch {
                oscs: vec![o(Wave::Sine, 1.0, 0.5, 0.0), o(Wave::Sine, 2.0, 0.3, 0.0), o(Wave::Sine, 3.0, 0.15, 0.0), o(Wave::Sine, 4.0, 0.08, 0.0)],
                adsr: adsr(0.03, 0.05, 0.9, 0.2),
                cutoff: 5000.0,
                cutoff_end: 5000.0,
                sweep: 0.0,
                q: 0.7,
                vibrato: (4.0, 5.0),
            },
            _ => return None,
        })
    }
}

/// One note as mono samples: `midi` pitch (69 is A440), `vel` 0..1, held for `held` seconds, then released.
/// The buffer runs through the release, so it is a little longer than `held`.
pub fn note(patch: &Patch, midi: f32, vel: f32, held: f32, rate: u32) -> Vec<f32> {
    let sr = rate as f32;
    let total = ((held + patch.adsr.release) * sr).ceil().max(1.0) as usize;
    let base = midi_to_hz(midi);
    // a fixed seed per note keeps rendering deterministic
    let mut rng = Rng::new(0x5EED ^ (midi as u32).wrapping_mul(2654435761));
    let mut phases: Vec<f32> = patch.oscs.iter().enumerate().map(|(i, _)| (i as f32 * 0.37).fract()).collect();
    let mut filter = Biquad::new(FilterKind::Low, sr, patch.cutoff, patch.q);
    let norm: f32 = patch.oscs.iter().map(|x| x.gain).sum::<f32>().max(0.001);
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let t = i as f32 / sr;
        let env = patch.adsr.level(t, held);
        if env <= 0.0 && t > held {
            out.resize(total, 0.0);
            break;
        }
        let vib = if patch.vibrato.0 > 0.0 {
            // vibrato fades in so the note starts steady
            patch.vibrato.0 * (std::f32::consts::TAU * patch.vibrato.1 * t).sin() * (t * 3.0).min(1.0)
        } else {
            0.0
        };
        let mut s = 0.0;
        for (p, osc_def) in phases.iter_mut().zip(&patch.oscs) {
            let hz = base * osc_def.ratio * 2f32.powf((osc_def.cents + vib) / 1200.0);
            let dt = (hz / sr).min(0.45);
            s += osc(osc_def.wave, *p, dt, &mut rng) * osc_def.gain;
            *p = (*p + dt).fract();
        }
        if patch.sweep > 0.0 && i % 16 == 0 {
            let k = (t / patch.sweep).min(1.0);
            let cut = patch.cutoff * (patch.cutoff_end / patch.cutoff).powf(k);
            filter.set(FilterKind::Low, sr, cut, patch.q);
        }
        out.push(filter.process(s / norm) * env * vel);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drum {
    Kick,
    Snare,
    Hat,
    OpenHat,
    Clap,
    Rim,
    Tom,
}

pub const DRUM_NAMES: &[&str] = &["kick", "snare", "hat", "openhat", "clap", "rim", "tom"];

impl Drum {
    pub fn from_name(name: &str) -> Option<Drum> {
        Some(match name {
            "kick" => Drum::Kick,
            "snare" => Drum::Snare,
            "hat" => Drum::Hat,
            "openhat" => Drum::OpenHat,
            "clap" => Drum::Clap,
            "rim" => Drum::Rim,
            "tom" => Drum::Tom,
            _ => return None,
        })
    }
}

/// One drum hit as mono samples, `vel` 0..1.
pub fn hit(drum: Drum, vel: f32, rate: u32) -> Vec<f32> {
    let sr = rate as f32;
    let len = |secs: f32| (secs * sr) as usize;
    let mut rng = Rng::new(0xD12 + drum as u32 * 977);
    let tau = std::f32::consts::TAU;
    match drum {
        Drum::Kick | Drum::Tom => {
            let (f0, f1, secs, sweep) = if drum == Drum::Kick { (150.0, 45.0, 0.38, 0.05) } else { (200.0, 110.0, 0.3, 0.09) };
            let mut phase = 0.0;
            (0..len(secs))
                .map(|i| {
                    let t = i as f32 / sr;
                    let f = f1 + (f0 - f1) * (-t / sweep).exp();
                    phase += f / sr;
                    let click = if i < 40 { rng.signed() * 0.3 * (1.0 - i as f32 / 40.0) } else { 0.0 };
                    ((phase * tau).sin() * (-t / (secs * 0.35)).exp() + click) * vel
                })
                .collect()
        }
        Drum::Snare => {
            let mut hp = Biquad::new(FilterKind::High, sr, 1500.0, 0.7);
            let mut phase = 0.0;
            (0..len(0.22))
                .map(|i| {
                    let t = i as f32 / sr;
                    phase += (190.0 - 60.0 * (t * 20.0).min(1.0)) / sr;
                    let noise = hp.process(rng.signed()) * (-t / 0.07).exp() * 0.8;
                    let body = (phase * tau).sin() * (-t / 0.05).exp() * 0.6;
                    (noise + body) * vel
                })
                .collect()
        }
        Drum::Hat | Drum::OpenHat => {
            let secs = if drum == Drum::Hat { 0.06 } else { 0.35 };
            let mut hp = Biquad::new(FilterKind::High, sr, 7000.0, 0.8);
            (0..len(secs)).map(|i| hp.process(rng.signed()) * (-(i as f32 / sr) / (secs * 0.3)).exp() * 0.5 * vel).collect()
        }
        Drum::Clap => {
            let mut bp = Biquad::new(FilterKind::Band, sr, 1800.0, 1.2);
            (0..len(0.25))
                .map(|i| {
                    let t = i as f32 / sr;
                    // three quick bursts, then a tail
                    let burst = [0.0, 0.011, 0.022].iter().map(|&b| if t >= b { (-(t - b) / 0.006).exp() } else { 0.0 }).sum::<f32>();
                    bp.process(rng.signed()) * (burst * 0.4 + (-t / 0.08).exp() * 0.5) * vel
                })
                .collect()
        }
        Drum::Rim => {
            let mut phase = 0.0;
            (0..len(0.06))
                .map(|i| {
                    let t = i as f32 / sr;
                    phase += 1700.0 / sr;
                    ((phase * tau).sin() * 0.6 + rng.signed() * 0.2) * (-t / 0.012).exp() * vel
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(v: &[f32]) -> f32 {
        v.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    /// Frequency by counting upward zero crossings.
    fn hz(v: &[f32], rate: u32) -> f32 {
        let c = v.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        c as f32 * rate as f32 / v.len() as f32
    }

    #[test]
    fn every_preset_and_drum_name_resolves_and_renders_something_finite_and_in_range() {
        for n in PATCH_NAMES {
            let p = Patch::preset(n).unwrap_or_else(|| panic!("{n}"));
            let b = note(&p, 57.0, 1.0, 0.4, 22_050);
            assert!(b.iter().all(|x| x.is_finite()), "{n}");
            assert!(peak(&b) > 0.02 && peak(&b) < 1.5, "{n}: {}", peak(&b));
        }
        for n in DRUM_NAMES {
            let b = hit(Drum::from_name(n).unwrap(), 1.0, 22_050);
            assert!(b.iter().all(|x| x.is_finite()) && peak(&b) > 0.05 && peak(&b) < 1.5, "{n}");
        }
        assert!(Patch::preset("kazoo").is_none() && Drum::from_name("cowbell").is_none());
    }

    #[test]
    fn a_note_has_the_pitch_asked_for() {
        let p = Patch::preset("sub").unwrap();
        let rate = 44_100;
        let a = note(&p, 69.0, 1.0, 1.0, rate);
        assert!((hz(&a[4000..30_000], rate) - 440.0).abs() < 12.0, "{}", hz(&a[4000..30_000], rate));
        let low = note(&p, 45.0, 1.0, 1.0, rate);
        assert!((hz(&low[4000..40_000], rate) - 110.0).abs() < 6.0);
    }

    #[test]
    fn a_note_is_as_long_as_held_plus_release_and_ends_silent() {
        let p = Patch::preset("pluck").unwrap();
        let b = note(&p, 60.0, 0.8, 0.5, 22_050);
        assert_eq!(b.len(), ((0.5 + p.adsr.release) * 22_050.0).ceil() as usize);
        assert!(b.last().unwrap().abs() < 0.01);
        let soft = note(&p, 60.0, 0.4, 0.5, 22_050);
        assert!(peak(&soft) < peak(&b) * 0.7, "velocity scales loudness");
    }

    #[test]
    fn notes_and_drums_are_deterministic() {
        let p = Patch::preset("lead").unwrap();
        assert_eq!(note(&p, 64.0, 1.0, 0.3, 22_050), note(&p, 64.0, 1.0, 0.3, 22_050));
        assert_eq!(hit(Drum::Snare, 1.0, 22_050), hit(Drum::Snare, 1.0, 22_050));
    }

    #[test]
    fn a_kick_is_low_and_a_hat_is_bright() {
        let rate = 22_050;
        let k = hit(Drum::Kick, 1.0, rate);
        let h = hit(Drum::Hat, 1.0, rate);
        // zero-crossing rate is a rough brightness measure
        let zc = |v: &[f32]| v.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count() as f32 / v.len() as f32;
        assert!(zc(&k) < 0.05 && zc(&h) > 0.2, "{} {}", zc(&k), zc(&h));
    }
}
