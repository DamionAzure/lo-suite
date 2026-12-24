// Writes the engine's first 2 seconds of `explore` at intensity 0.8 (22050 Hz) as raw little-endian f32, for the
// Node test to compare the WebAssembly build against.
use cstlo_audio::Engine;
fn main() {
    let mut e = Engine::with_builtin(22_050);
    e.play("explore").unwrap();
    e.set_intensity(0.8);
    let mut buf = vec![0.0f32; 22_050 * 2 * 2];
    e.render(&mut buf);
    let bytes: Vec<u8> = buf.iter().flat_map(|x| x.to_le_bytes()).collect();
    std::fs::write(std::env::args().nth(1).expect("output path"), bytes).unwrap();
}
