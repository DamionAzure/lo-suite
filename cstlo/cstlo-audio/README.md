# cstlo-audio

Interactive music and sound for games, in plain Rust. No audio middleware, no samples needed: instruments are synthesized, music is written in a small text format, and an engine fades layers and switches tracks **on the beat** as the game changes.

```
lo-audio demo -o demo/        # writes WAVs of everything built in, plus a short game arc
lo-audio list                 # what comes with it
lo-audio render explore --intensity 0.8 --loops 2 -o explore.wav
lo-audio check mymusic.music  # read your own score and say what is wrong, by line
```

Nothing here has been listened to by its author (an AI wrote it and cannot hear). It is tested for timing, levels and determinism; whether it sounds *good* is for your ears. Please tell me what sounds bad.

## From a game

```rust
let (_keep, music) = cstlo_vexlo::music::open(false);   // or cstlo_audio::output::open_or_silent(false)
music.play("explore");        // switches on the next bar, crossfading
music.intensity(0.7);         // layers with from/until come and go on the next beat
music.stinger("win");         // a short phrase laid over the music, on the next beat
music.sfx("hit");             // a sound effect, now
```

`Music` is cheap to clone, shareable between threads, and never fails: with no sound card (or `--mute`) every call does nothing. Hold the `_keep` value until the program ends.

The engine itself (`Engine`) needs no sound card: `render(&mut [f32])` fills interleaved stereo. Everything is counted in frames, so the same calls give identical samples however the buffers are cut. Features: `output` adds rodio for the speakers and for reading ogg/mp3/flac stems; without it the crate has no dependencies.

## Backends, formats and other engines

The engine only renders sound; something else has to carry it to a device. That something is a `Backend` (`backend.rs`):
`start(engine, rate)` returns a guard, and dropping the guard stops the sound. Choose at run time with
`LO_AUDIO_BACKEND=name` (or `Audio::start_with(&backend, engine)`); the first backend compiled in is the default.
`lo-audio backends` lists what a build has.

| Feature | Backend | What was run here |
|---|---|---|
| `output` | rodio (speakers; also reads ogg/mp3/flac stems) | source tested; real speakers not |
| `cpal` | cpal (WASAPI, CoreAudio, ALSA, JACK, ...) | compiled; the no-device error path tested; real device not |
| `sdl2` | SDL2 | callback tested on SDL's `dummy` driver |
| `kira` | Kira (`kira_adapter`: `engine_sound(&music)`) | tested with Kira's mock backend |
| `miniaudio` | miniaudio (built from source by the `maudio` crate; needs a C compiler) | device opened and pulled on miniaudio's `null` driver |
| `openal` | OpenAL (system library, no crate) | tested against OpenAL Soft's `wave` driver: the written file has the sound |
| `jack` | native JACK client `lo-audio` | tested against a real `jackd` on its dummy driver |
| `pipewire` | native PipeWire stream | compiled and the no-daemon error tested; the live test needs a real session (`--ignored`). Cannot tell if the stream reached a speaker |
| (own crate) `cstlo-audio-bevy` | Bevy: `EngineAudio` is a Bevy audio source | source tested against direct rendering; not run inside a Bevy app |
| (own crate) [`cstlo-audio-wasm`](../cstlo-audio-wasm) | Web: WebAssembly in an AudioWorklet | matches the native engine in Node; produced sound in headless Chromium |
| (own crate) [`cstlo-audio-clap`](../cstlo-audio-clap) | DAWs: CLAP and VST3 instrument | passes clap-validator and Steinberg's validator; no DAW tried |

Nothing in this table was heard on a real sound card, and nothing was built for Windows or macOS.

Sound formats:

| Feature | What it does |
|---|---|
| `decode` | plays music files while they are being read, so long ones start at once: `stream::open` gives a source for `Engine::play_source` and a handle with the tags, cover picture, position and seeking. WAV, AIFF, CAF, FLAC, MP1/2/3, Ogg (Vorbis, Opus), AAC, MP4/M4A (AAC-LC, ALAC, Opus) and WebM/MKV, converted to the engine's rate with a windowed-sinc filter. Not WMA. HE-AAC plays without its upper range. |
| `formats` | (includes `decode`) reads WAV, FLAC, MP3, Ogg Vorbis, AAC and M4A (pure-Rust symphonia) and mono or stereo Ogg Opus (opus-decoder); writes FLAC and Ogg Vorbis. `lo-audio convert in.m4a out.flac`, `-o x.ogg` on any render, `FormatLoader` for stems. |
| `midi` | `lo-audio midi song.mid -o song.music` turns a MIDI file into a score (a layer per voice, drums on the sixteenth grid, General MIDI programs mapped to our instruments); `midi::load_into` adds it to an engine. First tempo only; no pitch bend. |
| `soundfont` | `lo-audio soundfont song.mid font.sf2` plays MIDI through a SoundFont (rustysynth); `SoundFontLoader` lets a score use `file tune.mid` as a stem. |
| `tracker` | reads MOD, XM, IT, S3M and other module files through the system's libopenmpt, as stems or with `convert` (needs `formats` for those two). Only a tiny hand-made MOD was tried. |

Not here: FMOD, Wwise and byProd are closed engines; the way to work with them is to render stems from this engine and
import those.

## Built in

Tracks `explore` (A minor, layers rise with intensity), `battle` (D minor), `focus`, `break`; stingers `win`, `lose`, `escaped`, `chime`, `ping`; sound effects `tick pop hit step thud miss alarm chime select`.

## Writing music

```text
track explore
  tempo 84            # beats per minute
  beats 4             # per bar (default 4)
  bars 8              # length of the loop (default 8)
  quantize bar        # when a switch to/from this track happens: bar or beat
  fade 4              # beats a layer takes to fade in or out
  crossfade 4         # beats the old and new track overlap
  gain 1  normalize on

  layer pad
    instrument pad    # pad bass sub lead pluck bell chime organ
    chords Am F C:2 G7   # one per bar, or :BEATS
    style pad         # pad, arp, stab or root (just the root note, a bass line)
    octave 3
    gain 0.8  pan -0.2  reverb 0.3
    from 0.3          # heard when from <= intensity < until
    until 1.5
    mode angry        # only heard in this mode (set_mode)

  layer line
    notes A4:1 r:0.5 C5:0.5@0.6 E5+G5:2   # pitch:beats, r = rest, +chord, @velocity 0..1
                                          # the pattern repeats to fill the loop

  layer drums
    kick x...|x.x.    # x hit  X accent  o soft  . rest  | next bar; steps spread across the bar
    snare ..x...x.    # drums: kick snare hat openhat clap rim tom
    hat   x.x.x.x.

  layer vocals
    file stems/vox.wav   # a recorded stem at this track's tempo, looped to fill it
    stem_bars 4

stinger win
  tempo 132
  instrument bell
  notes C5:0.5 E5:0.5 G5:1 C6:2
```

`#` starts a comment. Mistakes are reported with the line and what to try.

Synthesized layers are rendered once (each scaled to the same peak so `gain` balances them), with notes ringing past the loop end wrapped round and the reverb run twice, so loops have no seam. Stems are your own audio, resampled to the engine rate, kept at their own loudness (so `gain` is the only level control), and looped; they must already be at the track's tempo. Without `output` only `.wav` stems are read; with it, ogg, mp3 and flac too. `output::load_folder` reads a folder of `*.music` files and their stems.

Why not byProd? It is closed source, has no macOS build, is beta, and needs a C API from Rust. This engine does the same everyday jobs (layers, quantized transitions, stingers) in a few thousand lines of plain Rust that builds everywhere Rust does. byProd's authoring tool and richer behaviours are things this does not have.

Limits: linear-interpolation resampling (fine for loops, not hi-fi); no tempo changes inside a track; stems are not time-stretched; one mono-compatible reverb per layer.
