//! PNGs written by a real encoder (Pillow: Huffman-compressed, adaptive row filters, palette and
//! grey images) must decode to exactly the pixels Pillow reports. The `.rgba` files next to each PNG
//! are Pillow's own RGBA dump of it.

use cstlo::art::SpriteArt;
use cstlo::png;

fn fixture(name: &str) -> (Vec<u8>, Vec<u8>) {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
    (std::fs::read(format!("{dir}{name}.png")).unwrap(), std::fs::read(format!("{dir}{name}.rgba")).unwrap())
}

#[test]
fn decodes_what_pillow_wrote() {
    for (name, size) in [("sheet_rgba", (12, 8)), ("indexed4", (5, 4)), ("grey_alpha", (3, 3)), ("noise_rgb", (120, 90))] {
        let (bytes, want) = fixture(name);
        let (w, h, rgba) = png::decode(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!((w, h), size, "{name}");
        assert_eq!(rgba, want, "{name}: pixels differ from Pillow's");
    }
}

#[test]
fn a_pixel_editor_sheet_becomes_frames() {
    let (bytes, _) = fixture("sheet_rgba");
    let art = SpriteArt::from_png("sheet", &bytes, Some((6, 8))).unwrap();
    assert_eq!((art.w, art.h, art.frames.len()), (6, 8, 2));
    // This sheet has more than 62 distinct colours, so they are merged a little: close, not exact.
    let c = art.color_at(0, 3, 2).unwrap();
    assert!(c.0.abs_diff(60) < 16 && c.1.abs_diff(60) < 16 && c.2.abs_diff(200) < 16, "{c:?}");
    assert!(art.palette.len() <= cstlo::art::MAX_COLORS);
    assert_eq!(art.get(0, 0, 0), None, "alpha 0 is see-through even with colour data");
    art.validate().unwrap();
    // our own writer is readable back by Pillow-grade decoders: round trip through the sheet
    let back = SpriteArt::from_png("sheet", &art.to_png(0), Some((6, 8))).unwrap();
    assert_eq!(back.frames, art.frames);
    assert!(SpriteArt::from_png("sheet", &bytes, Some((5, 8))).is_err(), "5 does not divide 12");
}

#[test]
fn damaged_files_are_errors_not_panics() {
    let (bytes, _) = fixture("noise_rgb");
    for cut in [0, 7, 8, 20, 40, bytes.len() / 2, bytes.len() - 1] {
        let _ = png::decode(&bytes[..cut]); // must return, Ok or Err
    }
    let mut bad = bytes.clone();
    for i in (60..bad.len() - 20).step_by(7) {
        bad[i] ^= 0x5a;
    }
    let _ = png::decode(&bad);
}
