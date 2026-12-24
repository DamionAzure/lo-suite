//! Opening the sound card for the timer widget.
use cstlo_audio::Music;

/// Keeps the sound card open. Hold on to it until the program ends.
pub struct Keep(#[allow(dead_code)] Option<Box<dyn std::any::Any>>);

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
