//! The Aseprite reader against files saved by Aseprite itself, and the pictures Aseprite rendered from them
//! (the `.png` next to each file in `tests/data/aseprite`). Pixels must match exactly.

use cstlo::art::SpriteArt;
use cstlo::aseprite;
use cstlo::png;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/aseprite/");

fn read(name: &str) -> Vec<u8> {
    std::fs::read(format!("{DIR}{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Decode `<name>.aseprite` and compare each frame with its reference png.
fn matches_aseprite(name: &str, refs: &[&str]) -> aseprite::AseImage {
    let img = aseprite::decode(&read(&format!("{name}.aseprite"))).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(img.frames.len() >= refs.len(), "{name}: {} frames", img.frames.len());
    for (i, r) in refs.iter().enumerate() {
        let (w, h, want) = png::decode(&read(&format!("{r}.png"))).unwrap();
        assert_eq!((w, h), (img.w, img.h), "{r}: size");
        let got = &img.frames[i].1;
        for (px, (a, b)) in got.chunks(4).zip(want.chunks(4)).enumerate() {
            if a[3] == 0 && b[3] == 0 {
                continue; // fully see-through: the colour underneath is not meaningful
            }
            assert_eq!(a, b, "{r}: pixel ({}, {}) differs from what Aseprite drew", px % w, px / w);
        }
    }
    img
}

#[test]
fn plain_rgba_files() {
    let img = matches_aseprite("basic-16x16", &["basic-16x16"]);
    assert_eq!((img.w, img.h, img.frames.len()), (16, 16, 1));
    matches_aseprite("background", &["background"]);
    matches_aseprite("transparency", &["transparency_01", "transparency_02"]);
}

#[test]
fn layers_groups_tags_and_linked_cels() {
    let img = matches_aseprite("layers_and_tags", &["layers_and_tags_01", "layers_and_tags_02", "layers_and_tags_03", "layers_and_tags_04"]);
    assert_eq!((img.frames.len(), img.tags.len()), (4, 3));
    for t in &img.tags {
        assert!(t.from <= t.to && t.to < 4 && !t.name.is_empty(), "{t:?}");
    }
    matches_aseprite("linked_cels", &["linked_cels_01", "linked_cels_02", "linked_cels_03"]);
}

#[test]
fn indexed_grayscale_and_old_palettes() {
    matches_aseprite("indexed", &["indexed_01"]);
    matches_aseprite("grayscale", &["grayscale"]);
    matches_aseprite("256_color_old_palette_chunk", &["256_color_old_palette_chunk"]);
}

#[test]
fn tilemap_layers() {
    for n in ["tilemap", "tilemap_indexed", "tilemap_grayscale", "tilemap_multi"] {
        matches_aseprite(n, &[n]);
    }
}

#[test]
fn a_blend_mode_with_a_famous_quirk() {
    matches_aseprite("blend_saturation_bug", &["blend_saturation_bug"]);
}

#[test]
fn other_files_at_least_read_cleanly() {
    for n in ["rawcel", "palette"] {
        let img = aseprite::decode(&read(&format!("{n}.aseprite"))).unwrap_or_else(|e| panic!("{n}: {e}"));
        assert!(img.frames.iter().any(|(_, f)| f.chunks(4).any(|p| p[3] != 0)), "{n} has something drawn in it");
    }
    // A file full of user data, 8 frames and 3 tags: read without choking on the extra chunks.
    let img = aseprite::decode(&read("user_data.aseprite")).unwrap();
    assert_eq!((img.frames.len(), img.tags.len()), (8, 3));
}

#[test]
fn becomes_a_picture_with_frames_lengths_and_tags() {
    let art = SpriteArt::from_aseprite("lt", &read("layers_and_tags.aseprite")).unwrap();
    art.validate().unwrap();
    assert_eq!((art.w, art.h, art.frames.len(), art.tags.len()), (16, 16, 4, 3));
    assert!(art.frames.iter().all(|f| f.ms >= 1));
    assert!(art.palette.len() <= cstlo::art::MAX_COLORS);
    // The picture shows what Aseprite showed: compare frame 2 colour by colour with the reference.
    let (w, _, want) = png::decode(&read("layers_and_tags_02.png")).unwrap();
    for (i, p) in want.chunks(4).enumerate() {
        let got = art.color_at(1, (i % w) as i32, (i / w) as i32);
        if p[3] >= 128 {
            assert_eq!(got, Some(cstlo::color::Rgb(p[0], p[1], p[2])), "pixel {i}");
        } else {
            assert_eq!(got, None, "pixel {i}");
        }
    }
    // survives our own file format
    assert_eq!(SpriteArt::parse(&art.to_text()).unwrap(), art);
}

#[test]
fn from_image_file_tells_the_formats_apart_by_content() {
    let ase = read("basic-16x16.aseprite");
    assert!(aseprite::is_aseprite(&ase));
    assert!(!aseprite::is_aseprite(&read("basic-16x16.png")));
    let a = SpriteArt::from_image_file("x", &ase, None).unwrap();
    let b = SpriteArt::from_image_file("x", &read("basic-16x16.png"), None).unwrap();
    assert_eq!((a.w, a.h), (b.w, b.h));
    assert_eq!(a.frames, b.frames, "the .aseprite and the png Aseprite exported are the same picture");
    assert!(SpriteArt::from_image_file("x", b"neither", None).is_err());
}

#[test]
fn big_pictures_are_refused_politely() {
    // 256x256 is fine; the limit is 512, so fake a larger header
    let mut big = read("basic-16x16.aseprite");
    big[8..10].copy_from_slice(&600u16.to_le_bytes());
    assert!(aseprite::decode(&big).is_err() || SpriteArt::from_aseprite("b", &big).is_err());
}

#[test]
fn damaged_files_are_errors_not_panics() {
    let good = read("layers_and_tags.aseprite");
    for cut in [0usize, 5, 127, 128, 140, 200, good.len() / 2, good.len() - 1] {
        let _ = aseprite::decode(&good[..cut]);
    }
    // flip bytes all over the file: must never panic or hang
    for seed in 0..200usize {
        let mut bad = good.clone();
        for k in 0..4 {
            let i = (seed * 7919 + k * 104729) % bad.len();
            bad[i] ^= 0xA5 ^ (seed as u8);
        }
        let _ = aseprite::decode(&bad);
        let _ = SpriteArt::from_aseprite("x", &bad);
    }
    for n in ["tilemap_multi", "indexed"] {
        let good = read(&format!("{n}.aseprite"));
        for seed in 0..100usize {
            let mut bad = good.clone();
            let i = (seed * 6151 + 3) % bad.len();
            bad[i] = bad[i].wrapping_add(1 + seed as u8);
            let _ = aseprite::decode(&bad);
        }
    }
}
