//! Sound for the air game: the events the game raises, a small synthesizer that makes every effect in code
//! (so the game needs no audio files), and the lookup of sound files you provide to replace them.
//!
//! There is no audio device in here. The game just queues [`Sfx`] events ([`AirGame::take_sounds`]); the
//! window app plays them. Drop `gun.wav`, `boom.flac`, `win.mp3` ... into a sounds folder to override any
//! effect (see [`Sfx::name`] for the file names).
//!
//! [`AirGame::take_sounds`]: super::AirGame::take_sounds

use std::path::{Path, PathBuf};

/// Sample rate of the synthesized effects (mono).
pub const SAMPLE_RATE: u32 = 22_050;

/// File types a sounds folder may hold, in the order they are tried.
pub const SOUND_EXTS: [&str; 3] = ["wav", "flac", "mp3"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sfx {
    /// Your guns.
    Gun,
    /// A missile leaves the rail.
    Missile,
    /// A bomb drops from your plane.
    Bomb,
    Boom,
    BigBoom,
    /// You are hit.
    Hit,
    /// The railgun fires.
    Railgun,
    /// A wingman is shot down.
    Lost,
    /// A bomber is shot down (alarm).
    BomberLost,
    /// A bomber has dropped its salvo.
    BombsAway,
    /// A wave of enemy squads is inbound.
    Inbound,
    /// An enemy ace appears.
    Ace,
    WaveStart,
    WaveClear,
    Win,
    Lose,
    /// You crashed or were shot down.
    Down,
    /// A radio call comes in: a burst of static with a squelch click at each end.
    Radio,
}

impl Sfx {
    pub const ALL: [Sfx; 18] = [
        Sfx::Gun,
        Sfx::Missile,
        Sfx::Bomb,
        Sfx::Boom,
        Sfx::BigBoom,
        Sfx::Hit,
        Sfx::Railgun,
        Sfx::Lost,
        Sfx::BomberLost,
        Sfx::BombsAway,
        Sfx::Inbound,
        Sfx::Ace,
        Sfx::WaveStart,
        Sfx::WaveClear,
        Sfx::Win,
        Sfx::Lose,
        Sfx::Down,
        Sfx::Radio,
    ];

    /// The file name (without extension) that overrides this effect, e.g. `gun` -> `gun.wav`.
    pub fn name(self) -> &'static str {
        match self {
            Sfx::Gun => "gun",
            Sfx::Missile => "missile",
            Sfx::Bomb => "bomb",
            Sfx::Boom => "boom",
            Sfx::BigBoom => "bigboom",
            Sfx::Hit => "hit",
            Sfx::Railgun => "railgun",
            Sfx::Lost => "lost",
            Sfx::BomberLost => "bomberlost",
            Sfx::BombsAway => "bombsaway",
            Sfx::Inbound => "inbound",
            Sfx::Ace => "ace",
            Sfx::WaveStart => "wavestart",
            Sfx::WaveClear => "waveclear",
            Sfx::Win => "win",
            Sfx::Lose => "lose",
            Sfx::Down => "down",
            Sfx::Radio => "radio",
        }
    }

    /// Playback volume, 0..1.
    pub fn volume(self) -> f32 {
        match self {
            Sfx::Gun => 0.25,
            Sfx::Boom => 0.45,
            Sfx::Bomb => 0.4,
            Sfx::Hit => 0.7,
            Sfx::Radio => 0.45,
            _ => 0.8,
        }
    }

    /// Shortest time between two plays of the same effect, so a busy sky does not turn into a wall of noise.
    pub fn min_gap(self) -> f64 {
        match self {
            Sfx::Gun => 0.07,
            Sfx::Boom => 0.09,
            Sfx::BigBoom => 0.2,
            Sfx::Hit => 0.12,
            Sfx::Missile | Sfx::Bomb => 0.15,
            Sfx::Radio => 0.8,
            _ => 0.3,
        }
    }
}

/// The sound file for `sfx` in `dir` (`<name>.wav`, then `.flac`, then `.mp3`, any letter case).
pub fn find_sound_file(dir: &Path, sfx: Sfx) -> Option<PathBuf> {
    for ext in SOUND_EXTS {
        for e in [ext.to_string(), ext.to_uppercase()] {
            let p = dir.join(format!("{}.{e}", sfx.name()));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    }
}

/// Render `secs` of audio from `f(t, i)`.
fn render(secs: f64, mut f: impl FnMut(f64) -> f32) -> Vec<f32> {
    let n = (secs * SAMPLE_RATE as f64) as usize;
    (0..n).map(|i| f(i as f64 / SAMPLE_RATE as f64).clamp(-1.0, 1.0)).collect()
}

/// A sine/square voice with a gliding frequency.
struct Voice {
    phase: f64,
}

impl Voice {
    fn sine(&mut self, hz: f64) -> f32 {
        self.phase += hz / SAMPLE_RATE as f64;
        (self.phase * std::f64::consts::TAU).sin() as f32
    }
    fn square(&mut self, hz: f64) -> f32 {
        self.phase += hz / SAMPLE_RATE as f64;
        if self.phase.fract() < 0.5 { 0.6 } else { -0.6 }
    }
}

/// An exponential-ish decay envelope.
fn decay(t: f64, secs: f64, power: f64) -> f32 {
    (1.0 - t / secs).max(0.0).powf(power) as f32
}

/// Low-passed noise burst (`cut` 0..1: higher is brighter).
fn lp_noise(nz: &mut Noise, state: &mut f32, cut: f32) -> f32 {
    *state += (nz.next() - *state) * cut;
    *state
}

/// Synthesize `sfx` as mono f32 samples at [`SAMPLE_RATE`].
pub fn synth(sfx: Sfx) -> Vec<f32> {
    let mut nz = Noise(0x9E3779B97F4A7C15 ^ sfx as u64 * 7919);
    let mut v = Voice { phase: 0.0 };
    let mut lp = 0.0f32;
    match sfx {
        Sfx::Gun => render(0.08, |t| {
            let e = decay(t, 0.08, 2.0);
            (nz.next() * 0.7 + v.sine(190.0 - t * 1200.0) * 0.6) * e
        }),
        Sfx::Missile => render(0.8, |t| {
            let e = (t / 0.08).min(1.0) as f32 * decay(t, 0.8, 1.3);
            let cut = (0.08 + t * 0.35) as f32;
            (lp_noise(&mut nz, &mut lp, cut) * 1.6 + v.sine(90.0 + t * 260.0) * 0.3) * e
        }),
        Sfx::Bomb => render(1.0, |t| {
            let e = (t / 0.05).min(1.0) as f32 * decay(t, 1.0, 0.8);
            v.sine(1500.0 - 1000.0 * t) * 0.5 * e
        }),
        Sfx::Boom => render(0.75, |t| {
            let e = decay(t, 0.75, 2.0);
            let cut = (0.45 * (1.0 - t / 0.75).max(0.02)) as f32;
            (lp_noise(&mut nz, &mut lp, cut) * 2.2 + v.sine(70.0 - t * 30.0) * 0.7) * e
        }),
        Sfx::BigBoom | Sfx::Down => render(1.7, |t| {
            let e = decay(t, 1.7, 2.2);
            let cut = (0.3 * (1.0 - t / 1.7).max(0.02)) as f32;
            (lp_noise(&mut nz, &mut lp, cut) * 2.6 + v.sine(48.0 - t * 12.0) * 0.9) * e
        }),
        Sfx::Hit => render(0.18, |t| {
            let e = decay(t, 0.18, 1.5);
            (v.square(240.0 - t * 400.0) * 0.5 + nz.next() * 0.5) * e
        }),
        Sfx::Railgun => render(1.1, |t| {
            let e = decay(t, 1.1, 1.4);
            let crack = if t < 0.05 { nz.next() * (1.0 - (t / 0.05) as f32) } else { 0.0 };
            v.sine((3000.0 * (1.0 - t / 1.1).max(0.05)).max(120.0)) * 0.55 * e + crack
        }),
        Sfx::Lost => render(0.45, |t| {
            let hz = if t < 0.2 { 520.0 } else { 390.0 };
            v.square(hz) * 0.4 * decay(t % 0.2, 0.2, 0.6) * decay(t, 0.45, 0.5)
        }),
        Sfx::BomberLost => render(0.9, |t| {
            let hz = if (t * 6.0) as u32 % 2 == 0 { 880.0 } else { 660.0 };
            v.square(hz) * 0.45 * decay(t, 0.9, 0.4)
        }),
        Sfx::BombsAway => render(0.32, |t| {
            let hz = if t < 0.15 { 660.0 } else { 990.0 };
            v.sine(hz) * 0.5 * decay(t % 0.16, 0.16, 0.5)
        }),
        Sfx::Inbound => render(0.55, |t| {
            let on = (t % 0.25) < 0.14;
            if on { v.square(440.0) * 0.35 * decay(t, 0.55, 0.4) } else { 0.0 }
        }),
        Sfx::Ace => render(0.8, |t| {
            let trem = 0.6 + 0.4 * (t * 28.0 * std::f64::consts::TAU).sin() as f32;
            v.square(110.0 + (t * 5.0).sin() * 8.0) * 0.5 * trem * decay(t, 0.8, 0.6)
        }),
        Sfx::Radio => {
            // squelch click, then band-limited crackling static (hiss gated on and off at random), then the
            // closing click of the transmission
            let (mut lo, mut gate, mut hold) = (0.0f32, 1.0f32, 0u32);
            render(0.8, |t| {
                let n = nz.next();
                lo += (n - lo) * 0.55;
                let hiss = n - lo; // high-passed: thin and bright, like a speaker cone
                let click = |at: f64| if (t - at).abs() < 0.012 { n * (1.0 - ((t - at).abs() / 0.012) as f32) * 1.4 } else { 0.0 };
                if hold == 0 {
                    gate = if nz.next() > -0.35 { 1.0 } else { 0.25 };
                    hold = 40 + (nz.next().abs() * 200.0) as u32;
                }
                hold -= 1;
                let body = if (0.02..0.74).contains(&t) {
                    let fade = ((t - 0.02) / 0.03).min(1.0).min((0.74 - t) / 0.06) as f32;
                    hiss * gate * 0.8 * fade
                } else {
                    0.0
                };
                // a faint carrier whine under the static
                let whine = if (0.04..0.7).contains(&t) { v.sine(1450.0 + 60.0 * (t * 9.0).sin()) * 0.05 } else { 0.0 };
                body + whine + click(0.012) + click(0.76)
            })
        }
        Sfx::WaveStart => arpeggio(&[262.0, 330.0, 392.0], 0.14),
        Sfx::WaveClear => arpeggio(&[262.0, 330.0, 392.0, 523.0], 0.16),
        Sfx::Win => arpeggio(&[262.0, 330.0, 392.0, 523.0, 392.0, 523.0, 659.0], 0.17),
        Sfx::Lose => arpeggio(&[392.0, 330.0, 262.0, 196.0], 0.3),
    }
}

/// A run of notes, each `step` seconds long.
fn arpeggio(notes: &[f64], step: f64) -> Vec<f32> {
    let mut v = Voice { phase: 0.0 };
    render(step * notes.len() as f64 + 0.25, |t| {
        let i = ((t / step) as usize).min(notes.len() - 1);
        let local = t - i as f64 * step;
        let tail = if i == notes.len() - 1 { decay(local, step + 0.25, 1.0) } else { decay(local, step * 1.6, 0.7) };
        (v.sine(notes[i]) * 0.5 + v.sine(notes[i] * 2.0) * 0.0) * tail
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_is_synthesized_audible_and_in_range() {
        for s in Sfx::ALL {
            let a = synth(s);
            assert!(a.len() > 1500, "{s:?} too short");
            assert!(a.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{s:?} out of range");
            let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.15, "{s:?} is nearly silent ({peak})");
        }
    }

    #[test]
    fn names_are_unique_file_stems() {
        let mut n: Vec<_> = Sfx::ALL.iter().map(|s| s.name()).collect();
        n.sort();
        n.dedup();
        assert_eq!(n.len(), Sfx::ALL.len());
    }

    #[test]
    fn sound_files_are_found_in_wav_flac_mp3_order_any_case() {
        let d = std::env::temp_dir().join(format!("cstlo-snd-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(find_sound_file(&d, Sfx::Gun).is_none());
        std::fs::write(d.join("gun.mp3"), b"x").unwrap();
        assert!(find_sound_file(&d, Sfx::Gun).unwrap().ends_with("gun.mp3"));
        std::fs::write(d.join("gun.flac"), b"x").unwrap();
        assert!(find_sound_file(&d, Sfx::Gun).unwrap().ends_with("gun.flac"));
        std::fs::write(d.join("gun.wav"), b"x").unwrap();
        assert!(find_sound_file(&d, Sfx::Gun).unwrap().ends_with("gun.wav"));
        std::fs::write(d.join("boom.WAV"), b"x").unwrap();
        assert!(find_sound_file(&d, Sfx::Boom).is_some());
        std::fs::remove_dir_all(&d).ok();
    }
}
