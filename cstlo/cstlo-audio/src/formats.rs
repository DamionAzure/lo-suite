//! Other sound formats, in and out.
//!
//! With the `tracker` feature as well, `.mod`, `.xm`, `.it` and `.s3m` files are played through libopenmpt.
//!
//! In: WAV, FLAC, MP3, Ogg Vorbis, Ogg Opus, AAC (raw `.aac` and `.m4a`/MP4), ALAC and ADPCM, through the pure-Rust
//! `symphonia` decoders. Out: FLAC (lossless, pure-Rust `flacenc`) and Ogg Vorbis (libvorbis via `vorbis_rs`, built
//! from bundled C source). Opus (mono or stereo, in Ogg) is read through the pure-Rust `opus-decoder`.
//!
//! [`FormatLoader`] makes every one of the input formats usable as a stem or sound effect in a score.
use crate::render::Loader;
use crate::sample::Sample;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, CODEC_TYPE_OPUS, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Longest clip decoded (seconds); decoding happens up front into memory.
pub const MAX_SECONDS: f64 = 900.0;

/// Decode any supported file. `extension` (like "m4a") only helps with detection and may be `None`.
pub fn decode(bytes: &[u8], extension: Option<&str>) -> Result<Sample, String> {
    #[cfg(feature = "tracker")]
    if extension.is_some_and(|e| crate::tracker::EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())) {
        return crate::tracker::render(bytes, 44_100);
    }
    let mss = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes.to_vec())), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = extension {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe().format(&hint, mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default()).map_err(|e| match e {
        SymError::Unsupported(_) => "not a sound format this build reads (WAV, FLAC, MP3, Ogg Vorbis, Ogg Opus, AAC/M4A)".to_string(),
        e => format!("cannot read the file: {e}"),
    })?;
    let mut format = probed.format;
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or("the file has no audio track")?;
    let id = track.id;
    if track.codec_params.codec == CODEC_TYPE_OPUS {
        let head = track.codec_params.extra_data.clone().ok_or("the Opus stream has no header")?;
        return decode_opus(format, id, &head);
    }
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).map_err(|e| match e {
        SymError::Unsupported(_) => "this audio codec is not supported".to_string(),
        e => format!("cannot decode: {e}"),
    })?;
    let mut data: Vec<f32> = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;
    let (mut rate, mut channels) = (0u32, 0usize);
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("reading the file: {e}")),
        };
        if packet.track_id() != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                rate = spec.rate;
                channels = spec.channels.count();
                let b = buf.get_or_insert_with(|| SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
                b.copy_interleaved_ref(decoded);
                data.extend_from_slice(b.samples());
                if rate > 0 && data.len() as f64 / (rate as f64 * channels.max(1) as f64) > MAX_SECONDS {
                    return Err(format!("the clip is longer than {MAX_SECONDS:.0} s"));
                }
            }
            Err(SymError::DecodeError(_)) => continue, // one bad packet: skip it
            Err(e) => return Err(format!("decoding: {e}")),
        }
    }
    if data.is_empty() || rate == 0 {
        return Err("the file decoded to no audio".into());
    }
    Ok(Sample::from_interleaved(rate, channels, &data))
}

/// Ogg Opus, through the pure-Rust `opus-decoder`. symphonia reads the container; Opus always decodes at 48 kHz.
fn decode_opus(mut format: Box<dyn FormatReader>, id: u32, head: &[u8]) -> Result<Sample, String> {
    // the OpusHead packet: "OpusHead", version, channel count, pre-skip, input rate, output gain, mapping family
    if head.len() < 19 || &head[..8] != b"OpusHead" {
        return Err("the Opus header is damaged".into());
    }
    let channels = head[9] as usize;
    if head[18] != 0 || !(1..=2).contains(&channels) {
        return Err(format!("only mono and stereo Opus is supported, this file has {channels} channels"));
    }
    let pre_skip = u16::from_le_bytes([head[10], head[11]]) as usize;
    let mut skip = pre_skip * channels;
    // the final page's position says where the sound really ends (it counts the lead-in too)
    let total = format.tracks().iter().find(|t| t.id == id).and_then(|t| t.codec_params.n_frames);
    let gain = 10f32.powf(i16::from_le_bytes([head[16], head[17]]) as f32 / (20.0 * 256.0));
    let mut decoder = opus_decoder::OpusDecoder::new(48_000, channels).map_err(|e| format!("Opus: {e}"))?;
    let mut pcm = vec![0.0f32; decoder.max_frame_size_per_channel() * channels];
    let mut data: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("reading the file: {e}")),
        };
        if packet.track_id() != id {
            continue;
        }
        let n = match decoder.decode_float(&packet.data, &mut pcm, false) {
            Ok(n) => n,
            Err(_) => continue, // one bad packet: skip it
        };
        // the encoder's lead-in (pre-skip) comes off the front
        let end = n * channels;
        let start = skip.min(end);
        skip -= start;
        data.extend(pcm[start..end].iter().map(|x| x * gain));
        if data.len() as f64 / (48_000.0 * channels as f64) > MAX_SECONDS {
            return Err(format!("the clip is longer than {MAX_SECONDS:.0} s"));
        }
    }
    if let Some(total) = total {
        data.truncate((total as usize).saturating_sub(pre_skip) * channels);
    }
    if data.is_empty() {
        return Err("the file decoded to no audio".into());
    }
    Ok(Sample::from_interleaved(48_000, channels, &data))
}

/// Lossless FLAC, 16 bit stereo.
///
/// Some readers (symphonia, so Air's own decoder) refuse a file whose last block is shorter than the others, so the
/// block size is chosen to divide the length exactly. If the length has no divisor between 576 and 4096 frames,
/// up to one block (under 0.1 s) of silence is added at the end instead.
pub fn encode_flac(s: &Sample) -> Result<Vec<u8>, String> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let frames = s.frames();
    let block = (576..=4096).rev().find(|b| frames % b == 0).unwrap_or(4096);
    let mut pcm: Vec<i32> = s.data.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0).round() as i32).collect();
    pcm.resize(frames.div_ceil(block) * block * 2, 0);
    let config = flacenc::config::Encoder::default().into_verified().map_err(|e| format!("FLAC settings: {e:?}"))?;
    let source = flacenc::source::MemSource::from_samples(&pcm, 2, 16, s.rate as usize);
    let stream = flacenc::encode_with_fixed_block_size(&config, source, block).map_err(|e| format!("FLAC encoding: {e:?}"))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).map_err(|e| format!("FLAC writing: {e:?}"))?;
    Ok(sink.as_slice().to_vec())
}

/// Ogg Vorbis at a quality from -0.1 (smallest) to 1.0 (best); 0.4 is a good music default.
pub fn encode_vorbis(s: &Sample, quality: f32) -> Result<Vec<u8>, String> {
    use std::num::{NonZeroU8, NonZeroU32};
    use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoderBuilder};
    let mut out = Vec::new();
    let mut enc = VorbisEncoderBuilder::new(NonZeroU32::new(s.rate).ok_or("rate 0")?, NonZeroU8::new(2).unwrap(), &mut out)
        .map_err(|e| format!("Vorbis: {e}"))?
        .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr { target_quality: quality.clamp(-0.1, 1.0) })
        .build()
        .map_err(|e| format!("Vorbis: {e}"))?;
    for block in s.data.chunks(2048 * 2) {
        let l: Vec<f32> = block.chunks_exact(2).map(|f| f[0]).collect();
        let r: Vec<f32> = block.chunks_exact(2).map(|f| f[1]).collect();
        enc.encode_audio_block([&l[..], &r[..]]).map_err(|e| format!("Vorbis: {e}"))?;
    }
    enc.finish().map_err(|e| format!("Vorbis: {e}"))?;
    Ok(out)
}

/// The bytes of `s` in the format the file name's extension says: `.wav`, `.flac` or `.ogg`.
pub fn encode_for(path: &str, s: &Sample) -> Result<Vec<u8>, String> {
    match path.rsplit('.').next().map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("flac") => encode_flac(s),
        Some("ogg") | Some("oga") => encode_vorbis(s, 0.4),
        Some("wav") | None => Ok(s.to_wav()),
        Some(other) => Err(format!(".{other} cannot be written (use .wav, .flac or .ogg)")),
    }
}

/// A [`Loader`] for every readable format, relative to a folder.
pub struct FormatLoader(pub std::path::PathBuf);

impl Loader for FormatLoader {
    fn load(&self, path: &str) -> Result<Sample, String> {
        let full = self.0.join(path);
        let bytes = std::fs::read(&full).map_err(|e| format!("{}: {e}", full.display()))?;
        let ext = full.extension().and_then(|e| e.to_str());
        decode(&bytes, ext).map_err(|e| format!("{}: {e}", full.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap()
    }
    fn frequency(s: &Sample) -> f32 {
        let (a, b) = ((0.15 * s.rate as f32) as usize, (0.5 * s.rate as f32) as usize);
        let crossings = (a..b - 1).filter(|&i| s.data[i * 2] <= 0.0 && s.data[(i + 1) * 2] > 0.0).count();
        crossings as f32 / ((b - a) as f32 / s.rate as f32)
    }
    fn tone(rate: u32, secs: f32, hz: f32) -> Sample {
        let n = (rate as f32 * secs) as usize;
        let mono: Vec<f32> = (0..n).map(|i| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 0.5).collect();
        Sample::from_mono(rate, &mono)
    }

    #[test]
    fn every_input_format_decodes_to_the_tone_it_holds() {
        // 0.6 s of 440 Hz made by ffmpeg in each format
        for (file, ext) in [("tone.m4a", "m4a"), ("tone.aac", "aac"), ("tone.mp3", "mp3"), ("tone.ogg", "ogg"), ("tone.flac", "flac"), ("tone.opus", "opus")] {
            let s = decode(&fixture(file), Some(ext)).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(s.rate, if ext == "opus" { 48_000 } else { 44_100 }, "{file}");
            assert!((s.seconds() - 0.6).abs() < 0.12, "{file} is {} s", s.seconds());
            assert!(s.peak() > 0.05 && s.peak() < 1.0, "{file} peak {}", s.peak());
            let f = frequency(&s);
            assert!((f - 440.0).abs() < 12.0, "{file}: {f} Hz");
        }
        // detection also works with no hint at all
        assert!(decode(&fixture("tone.m4a"), None).is_ok());
        // Opus: always 48 kHz, with the encoder's lead-in removed, so the length is exact
        let o = decode(&fixture("tone.opus"), Some("opus")).unwrap();
        assert_eq!(o.rate, 48_000);
        assert!((o.seconds() - 0.6).abs() < 0.002, "{} s", o.seconds());
        let m = decode(&fixture("tone-mono.opus"), Some("opus")).unwrap();
        assert!((m.seconds() - 0.6).abs() < 0.002 && (frequency(&m) - 440.0).abs() < 8.0 && m.data[2000] == m.data[2001]);
    }

    #[test]
    fn wav_and_the_error_cases() {
        let s = tone(22_050, 0.5, 440.0);
        let back = decode(&s.to_wav(), Some("wav")).unwrap();
        assert_eq!((back.rate, back.frames()), (22_050, s.frames()));
        assert!(decode(b"definitely not audio at all, just words", None).is_err());
        assert!(decode(&[], None).is_err());
    }

    #[test]
    fn flac_is_lossless_to_sixteen_bits_and_smaller_than_wav() {
        let s = tone(44_100, 1.0, 440.0);
        let flac = encode_flac(&s).unwrap();
        assert_eq!(&flac[..4], b"fLaC");
        assert!(flac.len() < s.to_wav().len() / 2, "{} vs {}", flac.len(), s.to_wav().len());
        let back = decode(&flac, Some("flac")).unwrap();
        assert_eq!((back.rate, back.frames()), (44_100, s.frames()));
        let worst = s.data.iter().zip(&back.data).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 1.0 / 32000.0, "worst error {worst}");
    }

    #[test]
    fn flac_files_of_any_length_read_back_whole() {
        for n in [4096usize, 12_388, 44_100, 1009, 5000] {
            let mono: Vec<f32> = (0..n).map(|i| (i as f32 * 0.06).sin() * 0.5).collect();
            let s = Sample::from_mono(44_100, &mono);
            let back = decode(&encode_flac(&s).unwrap(), Some("flac")).unwrap_or_else(|e| panic!("{n} frames: {e}"));
            assert!(back.frames() >= n && back.frames() < n + 4096, "{n} became {}", back.frames());
            assert_eq!(&back.data[..n * 2].iter().map(|x| (x * 32767.0).round()).collect::<Vec<_>>()[..], &s.data.iter().map(|x| (x * 32767.0).round()).collect::<Vec<_>>()[..]);
        }
    }

    #[test]
    fn vorbis_comes_back_as_the_same_tone_and_is_much_smaller() {
        let s = tone(44_100, 1.5, 440.0);
        let ogg = encode_vorbis(&s, 0.4).unwrap();
        assert_eq!(&ogg[..4], b"OggS");
        assert!(ogg.len() < s.to_wav().len() / 5, "{} bytes", ogg.len());
        let back = decode(&ogg, Some("ogg")).unwrap();
        assert_eq!(back.rate, 44_100);
        assert!((back.seconds() - 1.5).abs() < 0.1, "{}", back.seconds());
        assert!((frequency(&back) - 440.0).abs() < 8.0);
        assert!((back.peak() - 0.5).abs() < 0.1, "{}", back.peak());
    }

    #[test]
    fn the_extension_picks_the_output_format() {
        let s = tone(44_100, 0.3, 300.0);
        assert_eq!(&encode_for("a.flac", &s).unwrap()[..4], b"fLaC");
        assert_eq!(&encode_for("a.OGG", &s).unwrap()[..4], b"OggS");
        assert_eq!(&encode_for("a.wav", &s).unwrap()[..4], b"RIFF");
        assert!(encode_for("a.mp3", &s).unwrap_err().contains(".mp3"));
    }

    #[cfg(feature = "tracker")]
    #[test]
    fn a_module_file_is_a_stem_too() {
        let dir = std::env::temp_dir().join(format!("lo-trk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("song.mod"), crate::tracker::tests::tiny_mod(8)).unwrap();
        let s = FormatLoader(dir.clone()).load("song.mod").unwrap();
        assert!((s.seconds() - 0.96).abs() < 0.1 && s.peak() > 0.05);
        let mut e = crate::Engine::new(22_050);
        e.load_text("track t\n  tempo 125\n  bars 1\n  layer a\n    file song.mod\n    stem_bars 1\n", &FormatLoader(dir.clone())).unwrap();
        e.play("t").unwrap();
        assert!(e.render_seconds(2.0).peak() > 0.01);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_score_can_use_an_m4a_stem_through_the_loader() {
        let dir = std::env::temp_dir().join(format!("lo-fmt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tone.m4a"), fixture("tone.m4a")).unwrap();
        let mut e = crate::Engine::new(22_050);
        e.load_text("track t\n  tempo 100\n  bars 1\n  layer a\n    file tone.m4a\n    stem_bars 1\n", &FormatLoader(dir.clone())).unwrap();
        e.play("t").unwrap();
        assert!(e.render_seconds(3.0).peak() > 0.01);
        std::fs::remove_dir_all(dir).ok();
    }
}
