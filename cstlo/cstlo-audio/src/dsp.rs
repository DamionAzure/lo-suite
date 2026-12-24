//! The small signal-processing pieces everything else is made of: a random-number generator, a filter, an
//! envelope, oscillators and a reverb. All of it is deterministic (no clocks, no system randomness), so the same
//! score always renders to the same samples.
use std::f32::consts::{PI, TAU};

/// A small, fast, seedable generator (xorshift32).
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng(if seed == 0 { 0x9E37_79B9 } else { seed })
    }
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// 0..1
    pub fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
    /// -1..1
    pub fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

/// A two-pole filter (RBJ cookbook), low-pass, high-pass or band-pass.
#[derive(Clone, Debug)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Low,
    High,
    Band,
}

impl Biquad {
    pub fn new(kind: FilterKind, rate: f32, cutoff: f32, q: f32) -> Biquad {
        let mut f = Biquad { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0, z1: 0.0, z2: 0.0 };
        f.set(kind, rate, cutoff, q);
        f
    }

    /// Change the cutoff without clearing the filter's memory (for sweeps).
    pub fn set(&mut self, kind: FilterKind, rate: f32, cutoff: f32, q: f32) {
        let fc = cutoff.clamp(10.0, rate * 0.45);
        let w = TAU * fc / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q.max(0.1));
        let a0 = 1.0 + alpha;
        let (b0, b1, b2) = match kind {
            FilterKind::Low => ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0),
            FilterKind::High => ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0),
            FilterKind::Band => (alpha, 0.0, -alpha),
        };
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = -2.0 * cos / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// Attack, decay, sustain level (0..1) and release, times in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adsr {
    pub attack: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Adsr {
    /// The level `t` seconds after the note began, for a note held for `held` seconds and then released.
    pub fn level(&self, t: f32, held: f32) -> f32 {
        let held_level = |t: f32| {
            if t < self.attack {
                t / self.attack.max(1e-4)
            } else if t < self.attack + self.decay {
                1.0 - (1.0 - self.sustain) * (t - self.attack) / self.decay.max(1e-4)
            } else {
                self.sustain
            }
        };
        if t < held {
            held_level(t)
        } else {
            held_level(held) * (1.0 - (t - held) / self.release.max(1e-4)).max(0.0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Saw,
    Square,
    Tri,
    Noise,
}

/// Correction that smooths the jump of a saw or square so it does not alias (PolyBLEP).
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// One sample of `wave` at `phase` (0..1) for a step of `dt` cycles per sample.
pub fn osc(wave: Wave, phase: f32, dt: f32, rng: &mut Rng) -> f32 {
    match wave {
        Wave::Sine => (phase * TAU).sin(),
        Wave::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
        Wave::Square => {
            let naive = if phase < 0.5 { 1.0 } else { -1.0 };
            naive + poly_blep(phase, dt) - poly_blep((phase + 0.5).fract(), dt)
        }
        Wave::Tri => 1.0 - 4.0 * (phase - 0.5).abs(),
        Wave::Noise => rng.signed(),
    }
}

pub fn midi_to_hz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// A small stereo reverb (four combs and two all-passes a side), used on layers to give them some air.
pub struct Reverb {
    combs: [Vec<Comb>; 2],
    allpass: [Vec<Allpass>; 2],
}

struct Comb {
    buf: Vec<f32>,
    i: usize,
    feedback: f32,
    damp: f32,
    store: f32,
}

struct Allpass {
    buf: Vec<f32>,
    i: usize,
}

impl Comb {
    fn new(len: usize, feedback: f32, damp: f32) -> Comb {
        Comb { buf: vec![0.0; len.max(1)], i: 0, feedback, damp, store: 0.0 }
    }
    fn process(&mut self, x: f32) -> f32 {
        let out = self.buf[self.i];
        self.store = out * (1.0 - self.damp) + self.store * self.damp;
        self.buf[self.i] = x + self.store * self.feedback;
        self.i = (self.i + 1) % self.buf.len();
        out
    }
}

impl Allpass {
    fn new(len: usize) -> Allpass {
        Allpass { buf: vec![0.0; len.max(1)], i: 0 }
    }
    fn process(&mut self, x: f32) -> f32 {
        let b = self.buf[self.i];
        let out = b - x;
        self.buf[self.i] = x + b * 0.5;
        self.i = (self.i + 1) % self.buf.len();
        out
    }
}

impl Reverb {
    pub fn new(rate: u32, room: f32, damp: f32) -> Reverb {
        let k = rate as f32 / 44_100.0;
        let tune = [1116.0, 1188.0, 1277.0, 1356.0];
        let side = |spread: f32| -> Vec<Comb> { tune.iter().map(|t| Comb::new(((t + spread) * k) as usize, room, damp)).collect() };
        let ap = |spread: f32| -> Vec<Allpass> { [556.0, 441.0].iter().map(|t| Allpass::new(((t + spread) * k) as usize)).collect() };
        Reverb { combs: [side(0.0), side(23.0)], allpass: [ap(0.0), ap(23.0)] }
    }

    /// Mono in, stereo out (wet only).
    pub fn process(&mut self, x: f32) -> (f32, f32) {
        let x = x * 0.015;
        let mut out = [0.0f32; 2];
        for (s, o) in out.iter_mut().enumerate() {
            let mut acc: f32 = self.combs[s].iter_mut().map(|c| c.process(x)).sum();
            for a in &mut self.allpass[s] {
                acc = a.process(acc);
            }
            *o = acc;
        }
        (out[0] * 3.0, out[1] * 3.0)
    }
}

/// Soft limiter: close to linear for small values and never above 1.
pub fn soft_clip(x: f32) -> f32 {
    if x.abs() < 0.6 { x } else { x.signum() * (0.6 + 0.4 * ((x.abs() - 0.6) / 0.4).tanh()) }
}

pub fn pan_gains(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
    (a.cos(), a.sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    fn tone(hz: f32, rate: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (TAU * hz * i as f32 / rate).sin()).collect()
    }

    #[test]
    fn the_generator_is_repeatable_and_roughly_even() {
        let (mut a, mut b) = (Rng::new(5), Rng::new(5));
        let xs: Vec<f32> = (0..20000).map(|_| a.unit()).collect();
        assert!(xs.iter().zip((0..20000).map(|_| b.unit())).all(|(x, y)| *x == y));
        let mean = xs.iter().sum::<f32>() / xs.len() as f32;
        assert!((mean - 0.5).abs() < 0.02 && xs.iter().all(|x| (0.0..1.0).contains(x)));
        assert_ne!(Rng::new(0).next_u32(), 0, "a zero seed still works");
    }

    #[test]
    fn a_low_pass_lets_bass_through_and_stops_treble_and_a_high_pass_does_the_opposite() {
        let rate = 44_100.0;
        let run = |kind, hz: f32| {
            let mut f = Biquad::new(kind, rate, 1000.0, 0.7);
            let out: Vec<f32> = tone(hz, rate, 8000).into_iter().map(|x| f.process(x)).collect();
            rms(&out[2000..])
        };
        assert!(run(FilterKind::Low, 100.0) > 0.65);
        assert!(run(FilterKind::Low, 8000.0) < 0.03);
        assert!(run(FilterKind::High, 100.0) < 0.03);
        assert!(run(FilterKind::High, 8000.0) > 0.65);
        let band = run(FilterKind::Band, 1000.0);
        assert!(band > run(FilterKind::Band, 100.0) * 3.0 && band > run(FilterKind::Band, 9000.0) * 3.0);
    }

    #[test]
    fn the_envelope_attacks_decays_sustains_and_releases() {
        let e = Adsr { attack: 0.1, decay: 0.2, sustain: 0.5, release: 0.4 };
        assert_eq!(e.level(0.0, 1.0), 0.0);
        assert!((e.level(0.05, 1.0) - 0.5).abs() < 1e-6);
        assert!((e.level(0.1, 1.0) - 1.0).abs() < 1e-6);
        assert!((e.level(0.2, 1.0) - 0.75).abs() < 1e-5);
        assert!((e.level(0.6, 1.0) - 0.5).abs() < 1e-6);
        assert!((e.level(1.2, 1.0) - 0.25).abs() < 1e-5, "halfway through the release");
        assert!(e.level(1.4, 1.0).abs() < 1e-6);
        // released during the attack: it fades from where it had got to
        assert!(e.level(0.07, 0.05) < 0.5 && e.level(0.07, 0.05) > 0.0);
    }

    #[test]
    fn oscillators_stay_in_range_and_have_the_right_pitch() {
        let rate = 44_100.0;
        let mut rng = Rng::new(1);
        for w in [Wave::Sine, Wave::Saw, Wave::Square, Wave::Tri, Wave::Noise] {
            let dt = 440.0 / rate;
            let mut ph = 0.0f32;
            let mut crossings = 0;
            let mut prev = 0.0;
            for i in 0..44100 {
                let s = osc(w, ph, dt, &mut rng);
                assert!(s.abs() <= 1.3, "{w:?} {s}");
                if i > 0 && prev < 0.0 && s >= 0.0 {
                    crossings += 1;
                }
                prev = s;
                ph = (ph + dt).fract();
            }
            if w != Wave::Noise {
                assert!((crossings as i32 - 440).abs() <= 2, "{w:?} rose through zero {crossings} times in a second");
            }
        }
        assert!((midi_to_hz(69.0) - 440.0).abs() < 1e-3 && (midi_to_hz(57.0) - 220.0).abs() < 1e-2);
    }

    #[test]
    fn the_reverb_rings_on_after_the_sound_stops_then_dies_away() {
        let mut r = Reverb::new(44_100, 0.8, 0.2);
        let mut out = vec![];
        for i in 0..44_100 * 3 {
            let x = if i < 200 { 1.0 } else { 0.0 };
            out.push(r.process(x));
        }
        let early: f32 = out[3000..13000].iter().map(|(l, _)| l.abs()).sum::<f32>() / 10000.0;
        let late: f32 = out[110_000..130_000].iter().map(|(l, _)| l.abs()).sum::<f32>() / 20000.0;
        assert!(early > 1e-4, "there is a tail: {early}");
        assert!(late < early * 0.5, "and it decays: {early} then {late}");
        assert!(out.iter().any(|(l, rr)| (l - rr).abs() > 1e-6), "the two sides differ");
    }

    #[test]
    fn the_limiter_is_gentle_below_and_firm_above_and_pan_keeps_the_power() {
        assert_eq!(soft_clip(0.3), 0.3);
        assert!(soft_clip(5.0) <= 1.0 && soft_clip(5.0) > 0.99);
        assert!(soft_clip(-5.0) >= -1.0);
        assert!(soft_clip(0.9) > soft_clip(0.7));
        for p in [-1.0, -0.4, 0.0, 0.7, 1.0] {
            let (l, r) = pan_gains(p);
            assert!((l * l + r * r - 1.0).abs() < 1e-5, "{p}");
        }
        assert!(pan_gains(-1.0).0 > 0.99 && pan_gains(1.0).1 > 0.99);
    }
}
