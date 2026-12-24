//! `lo-audio`: try the music without a game. It writes WAV files, so you can listen in any player.
use cstlo_audio::builtin;
use cstlo_audio::engine::Engine;
#[cfg(feature = "formats")]
use cstlo_audio::formats::FormatLoader as FsLoader;
#[cfg(not(feature = "formats"))]
use cstlo_audio::render::FsLoader;
use cstlo_audio::score;
use std::path::{Path, PathBuf};

const HELP: &str = "lo-audio: interactive music, rendered to WAV files so you can hear it

  lo-audio list                              what comes built in
  lo-audio check FILE.music...               read score files and say what is in them
  lo-audio render TRACK [options]            one track to a WAV
      --score FILE      a score of your own (stems are looked up next to it); a .mid file works too
      --intensity X     how many layers are on (0 = few, 1 = all)   default 0.5
      --mode NAME       a mode for layers that have one
      --loops N         how many times round the loop               default 1
      --rate HZ         sample rate                                 default 44100
      -o FILE           where to write; .flac and .ogg too with the formats feature   default TRACK.wav
  lo-audio midi FILE.mid [options]           turn a MIDI file into a score (needs the midi feature)
      --name NAME       track name                                  default the file name
      --adaptive        layers come in one by one as the intensity rises
      -o FILE           write the score text here                   default print it
  lo-audio soundfont SONG.mid FONT.sf2 [-o FILE]   play a MIDI file through a SoundFont (needs the soundfont feature)
  lo-audio convert IN OUT                    change a sound file's format (formats feature): reads wav flac mp3 ogg opus aac m4a (and mod xm it s3m with the tracker feature), writes wav flac ogg
  lo-audio sfx NAME [-o FILE]                a built-in sound effect
  lo-audio backends                          which sound systems this build can play through
  lo-audio demo [-o FOLDER]                  everything built in, one WAV each, plus a short game arc
";

struct Args(Vec<String>);

impl Args {
    fn take(&mut self, flag: &str) -> Option<String> {
        let i = self.0.iter().position(|a| a == flag)?;
        self.0.remove(i);
        (i < self.0.len()).then(|| self.0.remove(i))
    }
    fn num<T: std::str::FromStr>(&mut self, flag: &str, default: T) -> Result<T, String> {
        match self.take(flag) {
            None => Ok(default),
            Some(v) => v.parse().map_err(|_| format!("{flag} needs a number, not '{v}'")),
        }
    }
}

fn save(path: &Path, s: &cstlo_audio::sample::Sample) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    #[cfg(feature = "formats")]
    let bytes = cstlo_audio::formats::encode_for(&path.to_string_lossy(), s)?;
    #[cfg(not(feature = "formats"))]
    let bytes = s.to_wav();
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("wrote {} ({:.1} s)", path.display(), s.seconds());
    Ok(())
}

fn run(mut a: Args) -> Result<(), String> {
    let cmd = if a.0.is_empty() { "help".to_string() } else { a.0.remove(0) };
    match cmd.as_str() {
        "backends" => {
            let names = cstlo_audio::backend::available_names();
            if names.is_empty() {
                println!("no backends in this build (add --features output, or cpal)");
            } else {
                println!("backends in this build: {}", names.join(", "));
                println!("the first is used; set LO_AUDIO_BACKEND=NAME to pick another");
            }
            Ok(())
        }
        "midi" => {
            #[cfg(not(feature = "midi"))]
            return Err("this build has no MIDI support (build with --features midi)".into());
            #[cfg(feature = "midi")]
            {
                let name = a.take("--name");
                let adaptive = a.0.iter().position(|x| x == "--adaptive").map(|i| a.0.remove(i)).is_some();
                let out = a.take("-o");
                let f = a.0.first().cloned().ok_or("midi needs a .mid file")?;
                let bytes = std::fs::read(&f).map_err(|e| format!("{f}: {e}"))?;
                let stem = Path::new(&f).file_stem().and_then(|s| s.to_str()).unwrap_or("song").to_string();
                let opts = cstlo_audio::midi::MidiOptions { adaptive, ..Default::default() };
                let i = cstlo_audio::midi::import(&bytes, &name.unwrap_or(stem), &opts).map_err(|e| format!("{f}: {e}"))?;
                for n in &i.notes {
                    eprintln!("note: {n}");
                }
                let text = cstlo_audio::midi::to_text(&i.score)?;
                match out {
                    Some(o) => {
                        std::fs::write(&o, &text).map_err(|e| format!("{o}: {e}"))?;
                        let t = &i.score.tracks[0];
                        println!("wrote {o}: track {} ({} bpm, {} bars, {} layers)", t.name, t.tempo, t.bars, t.layers.len());
                    }
                    None => print!("{text}"),
                }
                Ok(())
            }
        }
        "soundfont" => {
            #[cfg(not(feature = "soundfont"))]
            return Err("this build has no SoundFont support (build with --features soundfont)".into());
            #[cfg(feature = "soundfont")]
            {
                let out = a.take("-o");
                let (mid, sf) = match a.0.as_slice() {
                    [m, s] => (m.clone(), s.clone()),
                    _ => return Err("soundfont needs a .mid file and a .sf2 file".into()),
                };
                let font = cstlo_audio::soundfont::Font::from_file(&sf)?;
                let bytes = std::fs::read(&mid).map_err(|e| format!("{mid}: {e}"))?;
                let s = font.render_midi(&bytes, 44_100, 1.5).map_err(|e| format!("{mid}: {e}"))?;
                let stem = Path::new(&mid).file_stem().and_then(|s| s.to_str()).unwrap_or("song").to_string();
                save(&PathBuf::from(out.unwrap_or(format!("{stem}.wav"))), &s)
            }
        }
        "convert" => {
            #[cfg(not(feature = "formats"))]
            return Err("this build has no format support (build with --features formats)".into());
            #[cfg(feature = "formats")]
            {
                let (i, o) = match a.0.as_slice() {
                    [i, o] => (i.clone(), o.clone()),
                    _ => return Err("convert needs an input file and an output file".into()),
                };
                let bytes = std::fs::read(&i).map_err(|e| format!("{i}: {e}"))?;
                let s = cstlo_audio::formats::decode(&bytes, Path::new(&i).extension().and_then(|e| e.to_str())).map_err(|e| format!("{i}: {e}"))?;
                save(&PathBuf::from(o), &s)
            }
        }
        "list" => {
            let s = builtin::score();
            for t in &s.tracks {
                println!("track   {:8} {:>3} bpm, {} bars, layers: {}", t.name, t.tempo, t.bars, t.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(" "));
            }
            println!("stinger {}", s.stingers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(" "));
            println!("sfx     {}", builtin::SFX_NAMES.join(" "));
            Ok(())
        }
        "check" => {
            if a.0.is_empty() {
                return Err("check needs at least one score file".into());
            }
            for f in &a.0 {
                let text = std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"))?;
                let sc = score::parse(&text).map_err(|e| format!("{f}: {e}"))?;
                let dir = Path::new(f).parent().map(Path::to_path_buf).unwrap_or_default();
                let mut e = Engine::new(22_050);
                e.load_score(&sc, &FsLoader(dir)).map_err(|e| format!("{f}: {e}"))?;
                println!("{f}: ok, {} tracks, {} stingers", sc.tracks.len(), sc.stingers.len());
                for t in &sc.tracks {
                    println!("  track {} ({} bpm, {} bars, {:.1} s a loop): {}", t.name, t.tempo, t.bars, t.loop_beats() as f32 * 60.0 / t.tempo, t.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(", "));
                }
            }
            Ok(())
        }
        "render" => {
            let score_file = a.take("--score");
            let intensity: f32 = a.num("--intensity", 0.5)?;
            let mode = a.take("--mode");
            let loops: f32 = a.num("--loops", 1.0)?;
            let rate: u32 = a.num("--rate", 44_100)?;
            let out = a.take("-o");
            let name = a.0.first().cloned().ok_or("render needs a track name (try 'lo-audio list')")?;
            let mut e = match &score_file {
                None => Engine::with_builtin(rate),
                #[cfg(feature = "midi")]
                Some(f) if f.ends_with(".mid") || f.ends_with(".midi") => {
                    let mut e = Engine::new(rate);
                    let bytes = std::fs::read(f).map_err(|x| format!("{f}: {x}"))?;
                    let stem = Path::new(f).file_stem().and_then(|s| s.to_str()).unwrap_or("song");
                    for n in cstlo_audio::midi::load_into(&mut e, &bytes, stem, &Default::default())? {
                        eprintln!("note: {n}");
                    }
                    e
                }
                Some(f) => {
                    let mut e = Engine::new(rate);
                    let dir = Path::new(f).parent().map(Path::to_path_buf).unwrap_or_default();
                    e.load_text(&std::fs::read_to_string(f).map_err(|x| format!("{f}: {x}"))?, &FsLoader(dir))?;
                    e
                }
            };
            e.set_intensity(intensity);
            if let Some(m) = &mode {
                e.set_mode(m);
            }
            e.play(&name)?;
            let one = e.track_loop_seconds(&name).ok_or("no such track")?;
            let s = e.render_seconds(one * loops);
            save(&PathBuf::from(out.unwrap_or(format!("{name}.wav"))), &s)
        }
        "sfx" => {
            let out = a.take("-o");
            let name = a.0.first().cloned().ok_or("sfx needs a name (try 'lo-audio list')")?;
            let s = builtin::sfx(&name, 44_100).ok_or(format!("no sound effect '{name}' (have {})", builtin::SFX_NAMES.join(", ")))?;
            save(&PathBuf::from(out.unwrap_or(format!("{name}.wav"))), &s)
        }
        "demo" => {
            let dir = PathBuf::from(a.take("-o").unwrap_or("lo-audio-demo".into()));
            let rate = 44_100;
            let mut e = Engine::with_builtin(rate);
            for t in ["explore", "battle", "focus", "break"] {
                for (label, i) in [("calm", 0.0), ("full", 1.0)] {
                    let mut e = Engine::with_builtin(rate);
                    e.set_intensity(i);
                    e.play(t).unwrap();
                    let secs = e.track_loop_seconds(t).unwrap();
                    save(&dir.join(format!("{t}-{label}.wav")), &e.render_seconds(secs))?;
                }
            }
            for n in e.stinger_names() {
                let mut e = Engine::with_builtin(rate);
                e.stinger(&n)?;
                save(&dir.join(format!("stinger-{n}.wav")), &e.render_seconds(4.0))?;
            }
            for n in builtin::SFX_NAMES {
                save(&dir.join(format!("sfx-{n}.wav")), &builtin::sfx(n, rate).unwrap())?;
            }
            // a little game: explore, a fight breaks out, victory, back to exploring
            e.set_intensity(0.2);
            e.play("explore")?;
            let mut arc = e.render_seconds(12.0);
            e.set_intensity(0.6);
            arc.data.extend(e.render_seconds(8.0).data);
            e.play("battle")?;
            e.set_intensity(0.7);
            arc.data.extend(e.render_seconds(14.0).data);
            e.stinger("win")?;
            e.sfx("hit", 1.0)?;
            arc.data.extend(e.render_seconds(4.0).data);
            e.play("explore")?;
            e.set_intensity(0.3);
            arc.data.extend(e.render_seconds(16.0).data);
            save(&dir.join("game-arc.wav"), &arc)?;
            println!("\nlisten to game-arc.wav first: explore, then a fight (switches on the bar), a victory jingle, and back.");
            Ok(())
        }
        _ => {
            print!("{HELP}");
            if cmd != "help" && cmd != "--help" && cmd != "-h" {
                return Err(format!("unknown command '{cmd}'"));
            }
            Ok(())
        }
    }
}

fn main() {
    if let Err(e) = run(Args(std::env::args().skip(1).collect())) {
        eprintln!("lo-audio: {e}");
        std::process::exit(1);
    }
}
