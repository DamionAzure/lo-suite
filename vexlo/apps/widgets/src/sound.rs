//! Opening the sound card.
use cstlo_audio::Music;

/// Keeps the sound card open. Hold on to it until the program ends.
pub struct Keep(#[allow(dead_code)] Option<Box<dyn std::any::Any>>);

/// For the music players: at the sound card's own rate, so that a file is converted to it once, not twice.
pub fn open_player(muted: bool) -> (Keep, Music) {
    #[cfg(feature = "sound")]
    {
        use cstlo_audio::{Engine, backend};
        if muted {
            return (Keep(None), Music::silent());
        }
        let rate = cstlo_audio::output::device_rate().unwrap_or(backend::RATE).clamp(22_050, 192_000);
        match backend::default_backend().and_then(|b| backend::Audio::start_with(&*b, Engine::with_sfx(rate))) {
            Ok(audio) => {
                let music = audio.music();
                (Keep(Some(Box::new(audio))), music)
            }
            Err(e) => {
                eprintln!("music: no audio ({e}); playing silently");
                (Keep(None), Music::silent())
            }
        }
    }
    #[cfg(not(feature = "sound"))]
    {
        open(muted)
    }
}

/// Sound effects at once (the chimes); the music is only rendered if the soundtrack is turned on.
pub fn open(muted: bool) -> (Keep, Music) {
    #[cfg(feature = "sound")]
    {
        let (audio, music) = cstlo_audio::output::open_sfx_or_silent(muted);
        (Keep(audio.map(|a| Box::new(a) as Box<dyn std::any::Any>)), music)
    }
    #[cfg(not(feature = "sound"))]
    {
        if !muted {
            eprintln!("sound: built without the `sound` feature; playing silently");
        }
        (Keep(None), Music::silent())
    }
}
