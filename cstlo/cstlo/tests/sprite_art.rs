//! Sprite pictures from `.cspr` files replace the built-in art through `World::sprite_art`.

use cstlo::art::SpriteArt;
use cstlo::sprite::SpriteKind;
use cstlo::world::World;

const GEM: &str = include_str!("../../cstlo-sprite-maker/examples/art/gem.cspr");

#[test]
fn the_example_gem_is_a_valid_picture() {
    let art = SpriteArt::parse(GEM).unwrap();
    art.validate().unwrap();
    assert_eq!((art.w, art.h, art.frames.len()), (8, 8, 1));
    assert_eq!(art.to_text(), GEM, "the example file is in the canonical form the Sprite Maker writes");
}

#[test]
fn a_world_remembers_art_and_a_second_picture_replaces_the_first() {
    let gem = SpriteArt::parse(GEM).unwrap();
    let mut other = gem.clone();
    other.name = "Other".into();
    let w = World::new("t").sprite_art(SpriteKind::Barrel, gem.clone()).sprite_art(SpriteKind::Barrel, other).sprite_art(SpriteKind::Treasure, gem);
    assert_eq!(w.sprite_art.len(), 2);
    let barrel = w.sprite_art.iter().find(|(k, _)| *k == SpriteKind::Barrel).unwrap();
    assert_eq!(barrel.1.name, "Other");
}

// ---- Aseprite file -> World -> pixels on screen ------------------------------------------------------

mod end_to_end {
    use cstlo::color::Rgb;
    use cstlo::game::Game;
    use cstlo::input::Input;
    use cstlo::level::{Facing, Level, Room};
    use cstlo::material::Material;
    use cstlo::render::Framebuffer;
    use cstlo::sprite::SpriteKind;
    use cstlo::world::World;

    const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/aseprite/");

    fn hall() -> Level {
        Level::new("t", 10, 10)
            .room(Room::new("Hall", 1, 1, 8, 8).floor(Material::Flat(Rgb(70, 70, 74))))
            .spawn(2.5, 5.5, Facing::East)
            .sprite(SpriteKind::Barrel, 4, 5)
    }

    fn screen(g: &mut Game) -> Vec<Rgb> {
        let mut fb = Framebuffer::new(80, 60);
        g.render(&mut fb);
        (0..60).flat_map(|y| (0..80).map(move |x| (x, y))).map(|(x, y)| fb.get(x, y)).collect()
    }

    /// Pixels whose colour is `c` under the game's distance shading (same hue, any brightness above a floor).
    fn shaded(px: &[Rgb], c: Rgb) -> usize {
        let k = (c.0 as f64 + c.1 as f64 + c.2 as f64).max(1.0);
        px.iter()
            .filter(|p| {
                let m = p.0 as f64 + p.1 as f64 + p.2 as f64;
                m > 90.0 && [(p.0, c.0), (p.1, c.1), (p.2, c.2)].iter().all(|&(a, b)| (a as f64 / m - b as f64 / k).abs() < 0.03)
            })
            .count()
    }

    #[test]
    fn an_aseprite_file_replaces_the_barrel_on_screen() {
        let bytes = std::fs::read(format!("{DIR}basic-16x16.aseprite")).unwrap();
        // The picture's most-used colour, from the same file read as the picture it becomes.
        let art = cstlo::art::SpriteArt::from_aseprite("b", &bytes).unwrap();
        let mut counts = vec![0usize; art.palette.len()];
        art.frames[0].px.iter().flatten().for_each(|&i| counts[i as usize] += 1);
        let main = art.palette[counts.iter().enumerate().max_by_key(|(_, n)| **n).unwrap().0];

        let mut plain = Game::new(World::new("T").level(hall())).unwrap();
        let mut with = Game::new(World::new("T").level(hall()).sprite_art_aseprite(SpriteKind::Barrel, &bytes).unwrap()).unwrap();
        plain.step(0.016, &Input::default());
        with.step(0.016, &Input::default());
        let (a, b) = (screen(&mut plain), screen(&mut with));
        assert_ne!(a, b, "the picture changed what is on screen");
        let (before, after) = (shaded(&a, main), shaded(&b, main));
        assert!(after > before + 20, "the file's main colour {main:?} shows up on the barrel: {before} -> {after}");
    }

    #[test]
    fn a_multi_frame_aseprite_file_animates_in_the_running_game() {
        let bytes = std::fs::read(format!("{DIR}layers_and_tags.aseprite")).unwrap();
        let mut g = Game::new(World::new("T").level(hall()).sprite_art_aseprite(SpriteKind::Barrel, &bytes).unwrap()).unwrap();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..40 {
            g.step(0.05, &Input::default()); // 2 seconds, over a 400 ms loop of four 100 ms frames
            seen.insert(screen(&mut g));
        }
        assert!(seen.len() >= 3, "the sprite changed as time passed: {} different pictures", seen.len());
    }

    #[test]
    fn bad_aseprite_bytes_are_an_error_not_a_panic() {
        assert!(World::new("T").sprite_art_aseprite(SpriteKind::Barrel, b"definitely not aseprite").is_err());
    }
}
