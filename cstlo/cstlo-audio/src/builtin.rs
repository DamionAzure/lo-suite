//! The music and sounds that come with the crate, so a game has something to play with from day one:
//! tracks `explore`, `battle`, `focus` and `break`; stingers `win`, `lose`, `escaped`, `chime` and `ping`;
//! and a bank of small sound effects made by the synthesizer.
use crate::dsp::{Biquad, FilterKind, Rng};
use crate::engine::Engine;
use crate::render::NoFiles;
use crate::sample::Sample;
use crate::score::{self, Score};
use crate::synth::{Drum, Patch, hit, note};

/// (file name, text) of every built-in score.
pub const MUSIC: &[(&str, &str)] = &[
    ("explore.music", include_str!("../music/explore.music")),
    ("battle.music", include_str!("../music/battle.music")),
    ("focus.music", include_str!("../music/focus.music")),
    ("break.music", include_str!("../music/break.music")),
    ("stingers.music", include_str!("../music/stingers.music")),
];

pub const SFX_NAMES: &[&str] = &["tick", "pop", "hit", "step", "thud", "miss", "alarm", "chime", "select"];

pub fn score() -> Score {
    let mut all = Score::default();
    for (name, text) in MUSIC {
        all.merge(score::parse(text).unwrap_or_else(|e| panic!("built-in {name}: {e}")));
    }
    all
}

fn mix(len: usize, parts: &[(&[f32], usize)]) -> Vec<f32> {
    let mut out = vec![0.0; len];
    for (buf, at) in parts {
        for (i, x) in buf.iter().enumerate() {
            if let Some(o) = out.get_mut(at + i) {
                *o += x;
            }
        }
    }
    out
}

/// One of the built-in sound effects.
pub fn sfx(name: &str, rate: u32) -> Option<Sample> {
    let sr = rate as f32;
    let secs = |s: f32| (s * sr) as usize;
    let mut rng = Rng::new(7);
    let m: Vec<f32> = match name {
        "tick" => hit(Drum::Rim, 0.8, rate),
        "pop" => {
            let mut phase = 0.0;
            (0..secs(0.09))
                .map(|i| {
                    let t = i as f32 / sr;
                    phase += (700.0 * (-t * 22.0).exp() + 180.0) / sr;
                    (phase * std::f32::consts::TAU).sin() * (-t / 0.03).exp() * 0.8
                })
                .collect()
        }
        "hit" => {
            let a = hit(Drum::Snare, 0.9, rate);
            let b = hit(Drum::Tom, 0.9, rate);
            mix(b.len(), &[(&a, 0), (&b, 0)])
        }
        "step" => {
            let mut lp = Biquad::new(FilterKind::Low, sr, 500.0, 0.7);
            (0..secs(0.07)).map(|i| lp.process(rng.signed()) * (-(i as f32 / sr) / 0.02).exp() * 1.6).collect()
        }
        "thud" => hit(Drum::Kick, 1.0, rate),
        "miss" => {
            let mut bp = Biquad::new(FilterKind::Band, sr, 2400.0, 1.0);
            (0..secs(0.22))
                .map(|i| {
                    let t = i as f32 / sr;
                    bp.set(FilterKind::Band, sr, 2400.0 * (-t * 7.0).exp() + 300.0, 1.0);
                    bp.process(rng.signed()) * (t / 0.05).min(1.0) * (-t / 0.1).exp() * 1.2
                })
                .collect()
        }
        "alarm" => {
            let p = Patch::preset("lead")?;
            let a = note(&p, 81.0, 0.8, 0.14, rate);
            let b = note(&p, 76.0, 0.8, 0.14, rate);
            let step = secs(0.2);
            let parts: Vec<(&[f32], usize)> = (0..6).map(|i| (if i % 2 == 0 { &a[..] } else { &b[..] }, i * step)).collect();
            mix(step * 6 + a.len(), &parts)
        }
        "chime" => {
            let p = Patch::preset("chime")?;
            let a = note(&p, 84.0, 0.8, 0.2, rate);
            let b = note(&p, 88.0, 0.8, 0.5, rate);
            mix(secs(0.25) + b.len(), &[(&a, 0), (&b, secs(0.2))])
        }
        "select" => {
            let p = Patch::preset("pluck")?;
            note(&p, 84.0, 0.7, 0.05, rate)
        }
        _ => return None,
    };
    let mut s = Sample::from_mono(rate, &m);
    s.normalize(0.8);
    Some(s)
}

impl Engine {
    /// An engine with only the sound effects (ready at once; no music to render).
    pub fn with_sfx(rate: u32) -> Engine {
        let mut e = Engine::new(rate);
        for n in SFX_NAMES {
            e.add_sfx(n, sfx(n, rate).expect("built-in sfx"));
        }
        e
    }

    /// An engine with the built-in music, stingers and sound effects loaded (rendering takes a moment).
    pub fn with_builtin(rate: u32) -> Engine {
        let mut e = Engine::new(rate);
        e.load_score(&score(), &NoFiles).expect("built-in music renders");
        for n in SFX_NAMES {
            e.add_sfx(n, sfx(n, rate).expect("built-in sfx"));
        }
        e
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render_track;

    #[test]
    fn the_built_in_scores_parse_and_have_what_the_docs_promise() {
        let s = score();
        for t in ["explore", "battle", "focus", "break"] {
            let t = s.track(t).unwrap_or_else(|| panic!("{t}"));
            assert!(t.layers.len() >= 3 && t.loop_beats() == 32);
            // a lone layer from 0 so every track is audible at intensity 0
            assert!(t.layers.iter().any(|l| l.from <= 0.0 && l.mode.is_none()));
        }
        for n in ["win", "lose", "escaped", "chime", "ping"] {
            assert!(s.stinger(n).is_some(), "{n}");
        }
    }

    #[test]
    fn every_built_in_track_renders_clean_and_loops_to_the_exact_length() {
        for t in ["explore", "battle", "focus", "break"] {
            let track = score().tracks.into_iter().find(|x| x.name == t).unwrap();
            let r = render_track(&track, 11_025, &NoFiles).unwrap();
            let secs = track.loop_beats() as f32 * 60.0 / track.tempo;
            assert!((r.frames as f32 / 11_025.0 - secs).abs() < 0.001, "{t}");
            for l in &r.layers {
                let peak = l.buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(l.buf.iter().all(|x| x.is_finite()) && (peak - crate::render::LAYER_PEAK).abs() < 0.01, "{t}/{}: {peak}", l.name);
            }
        }
    }

    #[test]
    fn every_sound_effect_exists_is_short_and_in_range() {
        for n in SFX_NAMES {
            let s = sfx(n, 22_050).unwrap_or_else(|| panic!("{n}"));
            assert!(s.seconds() > 0.03 && s.seconds() < 2.0, "{n}: {}", s.seconds());
            assert!((s.peak() - 0.8).abs() < 0.01, "{n}");
        }
        assert!(sfx("moo", 22_050).is_none());
    }

    #[test]
    fn the_ready_made_engine_plays_the_whole_game_arc_without_clipping() {
        let mut e = Engine::with_builtin(11_025);
        assert_eq!(e.track_names(), vec!["battle", "break", "explore", "focus"]);
        assert_eq!(e.sfx_names().len(), SFX_NAMES.len());
        let mut peak = 0.0f32;
        let go = |e: &mut Engine, secs: f32| {
            let mut v = vec![0.0; (secs * 11_025.0) as usize * 2];
            e.render(&mut v);
            v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
        };
        e.play("explore").unwrap();
        e.set_intensity(1.0);
        peak = peak.max(go(&mut e, 8.0));
        e.play("battle").unwrap();
        peak = peak.max(go(&mut e, 12.0));
        assert_eq!(e.playing(), Some("battle"));
        e.stinger("win").unwrap();
        e.sfx("hit", 1.0).unwrap();
        peak = peak.max(go(&mut e, 3.0));
        e.play("explore").unwrap();
        peak = peak.max(go(&mut e, 12.0));
        assert_eq!(e.playing(), Some("explore"));
        assert!(peak > 0.3 && peak <= 1.0, "{peak}");
    }
}
