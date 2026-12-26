//! Changing the sample rate of a stream of stereo sound a piece at a time, without the whistles that drawing
//! straight lines between samples leaves: a windowed-sinc filter.

/// How many input frames go into each output frame.
const TAPS: usize = 48;
const HALF: usize = TAPS / 2;
/// The filter is worked out in advance at this many places between two input frames.
const PHASES: usize = 512;
/// Shape of the Kaiser window: about 80 dB between what passes and what is kept out.
const BETA: f64 = 8.0;

/// Converts interleaved stereo from one rate to another. Feed it with [`Resampler::push`].
pub struct Resampler {
    /// The two rates. Positions are counted in `1 / to` of an input frame, so that they are exact and the output
    /// does not depend on how the input was cut up.
    from: u64,
    to: u64,
    /// `PHASES + 1` rows of `TAPS` weights. Empty when the rates are the same.
    table: Vec<f32>,
    /// Input not yet used up, interleaved.
    held: Vec<f32>,
    /// Where the next output frame falls, from the start of `held`, in `1 / to` of an input frame.
    at: u64,
}

/// The modified Bessel function of order zero, for the window.
fn bessel(x: f64) -> f64 {
    let (mut term, mut sum, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Resampler {
        let (from, to) = (from.max(1) as u64, to.max(1) as u64);
        if from == to {
            return Resampler { from, to, table: Vec::new(), held: Vec::new(), at: 0 };
        }
        // going down, everything above half the new rate has to go
        let cutoff = (to as f64 / from as f64).min(1.0) * 0.95;
        let mut table = Vec::with_capacity((PHASES + 1) * TAPS);
        for phase in 0..=PHASES {
            let between = phase as f64 / PHASES as f64;
            let row: Vec<f64> = (0..TAPS)
                .map(|tap| {
                    let x = tap as f64 - (HALF - 1) as f64 - between;
                    let a = std::f64::consts::PI * x * cutoff;
                    let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    let w = x / HALF as f64;
                    let window = if w.abs() >= 1.0 { 0.0 } else { bessel(BETA * (1.0 - w * w).sqrt()) / bessel(BETA) };
                    sinc * window
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|v| (v / sum) as f32));
        }
        let mut r = Resampler { from, to, table, held: Vec::new(), at: 0 };
        r.reset();
        r
    }

    /// Forget what has gone before (after a jump in the song).
    pub fn reset(&mut self) {
        self.held.clear();
        if !self.table.is_empty() {
            // silence before the first frame, so the first output is that frame
            self.held.resize((HALF - 1) * 2, 0.0);
        }
        self.at = 0;
    }

    /// Take more input and add to `out` whatever can now be made from it.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.table.is_empty() {
            out.extend_from_slice(input);
            return;
        }
        self.held.extend_from_slice(input);
        let frames = self.held.len() / 2;
        loop {
            let first = (self.at / self.to) as usize;
            if first + TAPS > frames {
                break;
            }
            let part = (self.at % self.to) as f64 / self.to as f64 * PHASES as f64;
            let phase = (part as usize).min(PHASES - 1);
            let mix = (part - phase as f64) as f32;
            let (mut left, mut right) = (0.0f32, 0.0f32);
            let (a, b) = self.table[phase * TAPS..(phase + 2) * TAPS].split_at(TAPS);
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                let w = a + (b - a) * mix;
                left += self.held[(first + i) * 2] * w;
                right += self.held[(first + i) * 2 + 1] * w;
            }
            out.push(left);
            out.push(right);
            self.at += self.from;
        }
        let used = ((self.at / self.to) as usize).min(frames);
        self.held.drain(..used * 2);
        self.at -= used as u64 * self.to;
    }

    /// The input has ended: push silence through so the last of it comes out.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        if !self.table.is_empty() {
            self.push(&[0.0; HALF * 2], out);
        }
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, hz: f64, frames: usize) -> Vec<f32> {
        (0..frames).flat_map(|i| [(i as f64 / rate as f64 * hz * std::f64::consts::TAU).sin() as f32 * 0.5; 2]).collect()
    }

    fn run(from: u32, to: u32, input: &[f32], piece: usize) -> Vec<f32> {
        let mut r = Resampler::new(from, to);
        let mut out = Vec::new();
        for p in input.chunks(piece * 2) {
            r.push(p, &mut out);
        }
        r.flush(&mut out);
        out
    }

    #[test]
    fn a_tone_comes_through_at_the_new_rate_whatever_size_the_pieces_are() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (96_000, 44_100), (8_000, 44_100)] {
            let input = sine(from, 1000.0, from as usize);
            let out = run(from, to, &input, 1000);
            assert!((out.len() as i64 / 2 - to as i64).abs() < 8, "{from} to {to}: {} frames", out.len() / 2);
            // the same tone, in the same place
            let want = sine(to, 1000.0, out.len() / 2);
            let worst = (200..to as usize - 200).map(|i| (out[i * 2] - want[i * 2]).abs()).fold(0.0, f32::max);
            assert!(worst < 0.005, "{from} to {to}: {worst}");
            assert_eq!(out, run(from, to, &input, 37));
        }
    }

    #[test]
    fn what_the_lower_rate_cannot_hold_is_removed_not_folded_back() {
        // 15 kHz has no place in 22050 Hz sound (it would come back as 7 kHz)
        let out = run(44_100, 22_050, &sine(44_100, 15_000.0, 44_100), 512);
        let worst = out[400..out.len() - 400].iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(worst < 0.01, "{worst}");
    }

    #[test]
    fn the_same_rate_is_left_alone() {
        let input = sine(44_100, 440.0, 100);
        assert_eq!(run(44_100, 44_100, &input, 7), input);
    }
}
