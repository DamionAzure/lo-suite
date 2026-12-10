//! The Colosseum: a round arena with a raised dais in the middle (four flights of stairs), a ring
//! of pillars, weapons on pedestals and four gates that waves of enemies come through.

use cstlo::prelude::*;

pub fn level() -> Level {
    Level::new("The Colosseum", 32, 32)
        .fill(Material::Stone)
        .ceiling_height(3.2)
        .default_ceiling(Material::Flat(Rgb(18, 22, 40)))
        .room(
            Room::circle("Arena", 16.0, 16.0, 13.6)
                .walls(Material::Marble)
                .floor(Material::Checker)
                .ceiling(Material::Flat(Rgb(18, 22, 40))),
        )
        // ---- the dais ------------------------------------------------------------------------
        .raise(13, 13, 6, 6, 0.6)
        .stairs(Stairs::new(10, 15, Facing::East, 3).width(2).step_height(0.2).material(Material::Wood))
        .stairs(Stairs::new(21, 16, Facing::West, 3).width(2).step_height(0.2).material(Material::Wood))
        .stairs(Stairs::new(15, 10, Facing::South, 3).width(2).step_height(0.2).material(Material::Wood))
        .stairs(Stairs::new(16, 21, Facing::North, 3).width(2).step_height(0.2).material(Material::Wood))
        .spawn(16.5, 16.5, Facing::South)
        // ---- the four gates ------------------------------------------------------------------
        .spawner(16, 3)
        .spawner(28, 16)
        .spawner(16, 28)
        .spawner(3, 16)
        // ---- pillars around the dais and near the walls ---------------------------------------
        .sprite(SpriteKind::Pillar, 9, 9)
        .sprite(SpriteKind::Pillar, 22, 9)
        .sprite(SpriteKind::Pillar, 9, 22)
        .sprite(SpriteKind::Pillar, 22, 22)
        .sprite(SpriteKind::Pillar, 6, 12)
        .sprite(SpriteKind::Pillar, 25, 12)
        .sprite(SpriteKind::Pillar, 6, 19)
        .sprite(SpriteKind::Pillar, 25, 19)
        .sprite(SpriteKind::Lamp, 13, 13)
        .sprite(SpriteKind::Lamp, 18, 13)
        .sprite(SpriteKind::Lamp, 13, 18)
        .sprite(SpriteKind::Lamp, 18, 18)
        // ---- pedestals and supplies ------------------------------------------------------------
        .sprite(SpriteKind::WandPickup, 12, 6)
        .sprite(SpriteKind::BfgPickup, 19, 25)
        .sprite(SpriteKind::Cells, 7, 16)
        .sprite(SpriteKind::Cells, 24, 16)
        .sprite(SpriteKind::Cells, 16, 7)
        .sprite(SpriteKind::Cells, 16, 24)
        .sprite(SpriteKind::Ammo, 11, 11)
        .sprite(SpriteKind::Ammo, 20, 11)
        .sprite(SpriteKind::Ammo, 11, 20)
        .sprite(SpriteKind::Ammo, 20, 20)
        .sprite(SpriteKind::Medkit, 14, 14)
        .sprite(SpriteKind::Medkit, 17, 17)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_valid() {
        level().validate().unwrap();
    }

    #[test]
    fn the_dais_is_up_and_the_stairs_reach_it() {
        let l = level();
        assert!(l.floor_height(16, 16) > 0.5, "dais");
        assert_eq!(l.floor_height(8, 8), 0.0, "arena floor");
        for (x, y) in [(10, 15), (21, 16), (15, 10), (16, 21)] {
            assert!(l.floor_height(x, y) > 0.0 && l.floor_height(x, y) < 0.6, "first step at ({x},{y})");
        }
    }
}
