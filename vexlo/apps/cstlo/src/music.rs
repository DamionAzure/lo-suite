//! Opening the music for a program's `main`: sound if there is a sound card and the player did not ask for
//! silence, otherwise silence with a line saying why.
use cstlo_audio::Music;

/// Keeps the sound card open. Hold on to it until the program ends.
pub struct Keep(#[allow(dead_code)] Option<Box<dyn std::any::Any>>);

/// Music and sound effects (the music is rendered in the background; it starts when ready).
pub fn open(muted: bool) -> (Keep, Music) {
    open_with(muted, false)
}

/// Sound effects only (ready at once).
pub fn open_sfx(muted: bool) -> (Keep, Music) {
    open_with(muted, true)
}

fn open_with(muted: bool, sfx_only: bool) -> (Keep, Music) {
    #[cfg(feature = "sound")]
    {
        let (audio, music) = if sfx_only { cstlo_audio::output::open_sfx_or_silent(muted) } else { cstlo_audio::output::open_or_silent(muted) };
        (Keep(audio.map(|a| Box::new(a) as Box<dyn std::any::Any>)), music)
    }
    #[cfg(not(feature = "sound"))]
    {
        let _ = sfx_only;
        if !muted {
            eprintln!("music: built without the `sound` feature; playing silently");
        }
        (Keep(None), Music::silent())
    }
}
