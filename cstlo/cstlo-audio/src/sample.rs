//! Recorded or rendered audio: stereo samples at some rate, resampling, and WAV reading and writing.
//! (Reading ogg, mp3 and flac is done by the `output` feature, which knows how to decode them.)

/// Audio as interleaved stereo `f32`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub rate: u32,
    /// Left, right, left, right ...
    pub data: Vec<f32>,
}

impl Sample {
    pub fn silent(rate: u32, frames: usize) -> Sample {
        Sample { rate, data: vec![0.0; frames * 2] }
    }

    pub fn from_mono(rate: u32, mono: &[f32]) -> Sample {
        Sample { rate, data: mono.iter().flat_map(|&x| [x, x]).collect() }
    }

    /// From interleaved samples with any number of channels (the first two are kept; one channel is doubled).
    pub fn from_interleaved(rate: u32, channels: usize, data: &[f32]) -> Sample {
        let ch = channels.max(1);
        let mut out = Vec::with_capacity(data.len() / ch * 2);
        for frame in data.chunks_exact(ch) {
            out.push(frame[0]);
            out.push(if ch > 1 { frame[1] } else { frame[0] });
        }
        Sample { rate, data: out }
    }

    pub fn frames(&self) -> usize {
        self.data.len() / 2
    }

    pub fn seconds(&self) -> f32 {
        self.frames() as f32 / self.rate.max(1) as f32
    }

    pub fn peak(&self) -> f32 {
        self.data.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    pub fn scale(&mut self, gain: f32) {
        for x in &mut self.data {
            *x *= gain;
        }
    }

    /// Scale so the loudest sample is `target` (silence is left alone).
    pub fn normalize(&mut self, target: f32) {
        let p = self.peak();
        if p > 1e-9 {
            self.scale(target / p);
        }
    }

    /// The same audio at another rate (linear interpolation: fine for loops and effects, not for hi-fi).
    pub fn resampled(&self, rate: u32) -> Sample {
        if rate == self.rate || self.frames() == 0 {
            return Sample { rate, data: self.data.clone() };
        }
        let ratio = self.rate as f64 / rate as f64;
        let n = (self.frames() as f64 / ratio).round() as usize;
        let mut data = Vec::with_capacity(n * 2);
        let last = self.frames() - 1;
        for i in 0..n {
            let pos = i as f64 * ratio;
            let (a, frac) = (pos.floor() as usize, (pos - pos.floor()) as f32);
            let (a, b) = (a.min(last), (a + 1).min(last));
            for c in 0..2 {
                data.push(self.data[a * 2 + c] * (1.0 - frac) + self.data[b * 2 + c] * frac);
            }
        }
        Sample { rate, data }
    }

    /// A 16-bit stereo WAV file.
    pub fn to_wav(&self) -> Vec<u8> {
        let bytes = self.data.len() * 2;
        let mut out = Vec::with_capacity(44 + bytes);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + bytes as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&(self.rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(bytes as u32).to_le_bytes());
        for &x in &self.data {
            out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
        }
        out
    }

    /// Read a WAV file: 8, 16, 24 or 32-bit integer or 32-bit float PCM, any number of channels.
    pub fn from_wav(bytes: &[u8]) -> Result<Sample, String> {
        let u16_at = |i: usize| bytes.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let u32_at = |i: usize| bytes.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if bytes.get(0..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
            return Err("not a WAV file".into());
        }
        let (mut fmt, mut data) = (None, None);
        let mut i = 12;
        while i + 8 <= bytes.len() {
            let id = &bytes[i..i + 4];
            let len = u32_at(i + 4).ok_or("truncated")? as usize;
            let body = i + 8;
            let end = (body + len).min(bytes.len());
            match id {
                b"fmt " => fmt = Some((u16_at(body).ok_or("bad fmt")?, u16_at(body + 2).ok_or("bad fmt")?, u32_at(body + 4).ok_or("bad fmt")?, u16_at(body + 14).ok_or("bad fmt")?)),
                b"data" => data = Some(&bytes[body..end]),
                _ => {}
            }
            i = body + len + (len & 1);
        }
        let (format, channels, rate, bits) = fmt.ok_or("no fmt chunk")?;
        let data = data.ok_or("no data chunk")?;
        // 0xFFFE is "extensible": the real format is in the sub-format, but plain PCM / float is what it holds in practice
        let float = format == 3 || (format == 0xFFFE && bits == 32 && false);
        if channels == 0 || rate == 0 || !matches!((format, bits), (1 | 0xFFFE, 8 | 16 | 24 | 32) | (3, 32)) {
            return Err(format!("unsupported WAV (format {format}, {bits} bits, {channels} channels)"));
        }
        let width = bits as usize / 8;
        let samples: Vec<f32> = data
            .chunks_exact(width)
            .map(|c| match (float, bits) {
                (true, _) => f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                (_, 8) => (c[0] as f32 - 128.0) / 128.0,
                (_, 16) => i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0,
                (_, 24) => (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8_388_608.0,
                _ => i32::from_le_bytes([c[0], c[1], c[2], c[3]]) as f32 / 2_147_483_648.0,
            })
            .collect();
        Ok(Sample::from_interleaved(rate, channels as usize, &samples))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_written_and_read_back_is_the_same_to_16_bits() {
        let mut s = Sample::silent(22_050, 100);
        for i in 0..100 {
            s.data[i * 2] = (i as f32 / 50.0 - 1.0) * 0.9;
            s.data[i * 2 + 1] = -s.data[i * 2];
        }
        let wav = s.to_wav();
        assert_eq!(&wav[..4], b"RIFF");
        let back = Sample::from_wav(&wav).unwrap();
        assert_eq!((back.rate, back.frames()), (22_050, 100));
        assert!(s.data.iter().zip(&back.data).all(|(a, b)| (a - b).abs() < 1.0 / 16000.0));
        assert!(Sample::from_wav(b"nope").is_err());
        assert!(Sample::from_wav(&wav[..30]).is_err(), "cut off before the data");
    }

    fn wav(format: u16, channels: u16, bits: u16, body: &[u8]) -> Vec<u8> {
        let mut v = b"RIFF".to_vec();
        v.extend((36 + body.len() as u32).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(format.to_le_bytes());
        v.extend(channels.to_le_bytes());
        v.extend(8000u32.to_le_bytes());
        v.extend((8000 * channels as u32 * bits as u32 / 8).to_le_bytes());
        v.extend((channels * bits / 8).to_le_bytes());
        v.extend(bits.to_le_bytes());
        v.extend(b"data");
        v.extend((body.len() as u32).to_le_bytes());
        v.extend(body);
        v
    }

    #[test]
    fn other_wav_layouts_are_read_mono_is_doubled_and_extra_channels_dropped() {
        let mono8 = Sample::from_wav(&wav(1, 1, 8, &[128, 255, 0])).unwrap();
        assert_eq!(mono8.data, vec![0.0, 0.0, 127.0 / 128.0, 127.0 / 128.0, -1.0, -1.0]);
        let s24 = Sample::from_wav(&wav(1, 1, 24, &[0, 0, 0x40, 0, 0, 0xC0])).unwrap();
        assert!((s24.data[0] - 0.5).abs() < 1e-6 && (s24.data[2] + 0.5).abs() < 1e-6);
        let f32s = Sample::from_wav(&wav(3, 2, 32, &[&0.25f32.to_le_bytes()[..], &(-0.5f32).to_le_bytes()[..]].concat())).unwrap();
        assert_eq!(f32s.data, vec![0.25, -0.5]);
        let six: Vec<u8> = (1..=6i16).flat_map(|v| (v * 1000).to_le_bytes()).collect();
        let s6 = Sample::from_wav(&wav(1, 6, 16, &six)).unwrap();
        assert_eq!(s6.frames(), 1);
        assert!((s6.data[0] - 1000.0 / 32768.0).abs() < 1e-6 && (s6.data[1] - 2000.0 / 32768.0).abs() < 1e-6);
        assert!(Sample::from_wav(&wav(2, 1, 4, &[0, 0])).is_err(), "ADPCM and friends are refused with a message");
    }

    #[test]
    fn resampling_keeps_the_length_in_seconds_and_the_pitch() {
        let tone: Vec<f32> = (0..22_050).map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / 22_050.0).sin()).collect();
        let a = Sample::from_mono(22_050, &tone);
        let b = a.resampled(44_100);
        assert_eq!(b.frames(), 44_100);
        assert!((b.seconds() - a.seconds()).abs() < 1e-3);
        let crossings = b.data.chunks(2).map(|f| f[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((crossings as i32 - 440).abs() <= 2, "{crossings}");
        assert_eq!(a.resampled(22_050), a);
        assert_eq!(Sample::silent(8000, 0).resampled(44_100).frames(), 0);
    }

    #[test]
    fn normalizing_scales_to_the_target_and_leaves_silence_alone() {
        let mut s = Sample::from_mono(8000, &[0.1, -0.2, 0.05]);
        s.normalize(0.8);
        assert!((s.peak() - 0.8).abs() < 1e-6);
        let mut z = Sample::silent(8000, 10);
        z.normalize(0.8);
        assert_eq!(z.peak(), 0.0);
    }
}
