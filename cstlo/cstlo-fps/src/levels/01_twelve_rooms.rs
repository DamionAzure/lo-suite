//! The test level: twelve rooms, twelve treasures, and several interconnected routes.
//!
//! ```text
//!       x: 0         1         2
//!          012345678901234567890123456789
//!   y  0   ##############################
//!      1   #AAAAAA#BBBBBBBBBBBB#CCCCCCCC#   A Entrance   (spawn, facing east)
//!      2   #AAAAAA#BBBBBBBBBBBB#CCCCCCCC#   B Great Hall
//!      3   #AAAAAA.BBBBBBBBBBBB.CCCCCCCC#   C Library
//!      4   #AAAAAA#BBBBBBBBBBBB#CCCCCCCC#   D Armory
//!      5   #AAAAAA#BBBBBBBBBBBB#CCCCCCCC#   E Vault
//!      6   #############.#######CCCCCCCC#   . doorway
//!      7   ########DDDDDDDDDDDD#CCCCCCCC#
//!      8   #EEEEEE#DDDDDDDDDDDD#CCCCCCCC#
//!      9   #EEEEEE#DDDDDDDDDDDD.CCCCCCCC#
//!     10   #EEEEEE.DDDDDDDDDDDD#CCCCCCCC#
//!     11   #EEEEEE#DDDDDDDDDDDD#CCCCCCCC#
//!     12   #EEEEEE#DDDDDDDDDDDD#CCCCCCCC#
//!     13   ##############################
//! ```

use cstlo::prelude::*;

const GOLD_TRIM: Material = Material::Flat(Rgb(176, 138, 48));

pub fn level() -> Level {
    Level::new("The Twelve Rooms", 44, 30)
        .fill(Material::Stone)
        // ---- rooms (name, x, y, width, height) -------------------------------------------
        .room(
            Room::new("Entrance", 1, 1, 6, 5)
                .walls(Material::Brick)
                .floor(Material::Stone)
                .ceiling(Material::Flat(Rgb(48, 42, 40))),
        )
        .room(
            Room::new("Great Hall", 8, 1, 12, 5)
                .walls(Material::Stone)
                .floor(Material::Checker)
                .ceiling(Material::Flat(Rgb(36, 40, 62))),
        )
        .room(
            Room::new("Library", 21, 1, 8, 12)
                .walls(Material::Wood)
                .floor(Material::Wood)
                .ceiling(Material::Flat(Rgb(56, 40, 30))),
        )
        .room(
            Room::new("Armory", 8, 7, 12, 6)
                .walls(Material::Metal)
                .floor(Material::Metal)
                .ceiling(Material::Flat(Rgb(28, 34, 44))),
        )
        .room(
            Room::new("Vault", 1, 8, 6, 5)
                .walls(Material::Marble)
                .floor(Material::Marble)
                .ceiling(Material::Flat(Rgb(46, 46, 52))),
        )
        // ---- new rooms --------------------------------------------------------------------
        .room(
            Room::new("Garden", 1, 14, 6, 6)
                .walls(Material::Wood)
                .floor(Material::Checker)
                .ceiling(Material::Flat(Rgb(38, 54, 42))),
        )
        .room(
            Room::new("Workshop", 8, 14, 12, 6)
                .walls(Material::Metal)
                .floor(Material::Stone)
                .ceiling(Material::Flat(Rgb(42, 46, 52))),
        )
        .room(
            Room::new("Chapel", 21, 14, 8, 6)
                .walls(Material::Marble)
                .floor(Material::Marble)
                .ceiling(Material::Flat(Rgb(48, 44, 62))),
        )
        .room(
            Room::new("Observatory", 30, 14, 12, 6)
                .walls(Material::Stone)
                .floor(Material::Checker)
                .ceiling(Material::Flat(Rgb(24, 30, 54))),
        )
        .room(
            Room::new("Catacombs", 1, 21, 6, 6)
                .walls(Material::Brick)
                .floor(Material::Stone)
                .ceiling(Material::Flat(Rgb(28, 28, 34))),
        )
        .room(
            Room::new("Gallery", 8, 21, 12, 6)
                .walls(Material::Wood)
                .floor(Material::Wood)
                .ceiling(Material::Flat(Rgb(58, 42, 34))),
        )
        .room(
            Room::new("Archive", 21, 21, 8, 6)
                .walls(Material::Stone)
                .floor(Material::Marble)
                .ceiling(Material::Flat(Rgb(38, 42, 52))),
        )
        // ---- doorways ---------------------------------------------------------------------
        .door_framed(7, 3, GOLD_TRIM) //   Entrance  <-> Great Hall
        .sliding_door(20, 3) //                Great Hall <-> Library (slides open: press F)
        .door_framed(13, 6, GOLD_TRIM) //  Great Hall <-> Armory
        .door_framed(20, 9, GOLD_TRIM) //  Armory     <-> Library
        .locked_door(7, 10, KeyColor::Gold) //  Armory     <-> Vault (needs the key from the Armory)
        .door_framed(3, 13, GOLD_TRIM) //  Vault      <-> Garden
        .door_framed(13, 13, GOLD_TRIM) // Armory     <-> Workshop
        .door_framed(24, 13, GOLD_TRIM) // Library    <-> Chapel
        .sliding_door(29, 17) //               Chapel     <-> Observatory
        .door_framed(3, 20, GOLD_TRIM) //  Garden     <-> Catacombs
        .door_framed(13, 20, GOLD_TRIM) // Workshop   <-> Gallery
        .door_framed(24, 20, GOLD_TRIM) // Chapel     <-> Archive
        // ---- player -----------------------------------------------------------------------
        .spawn(3.5, 3.5, Facing::East)
        // ---- decoration -------------------------------------------------------------------
        .sprite(SpriteKind::Lamp, 1, 1)
        .sprite(SpriteKind::Lamp, 6, 1)
        .sprite(SpriteKind::Pillar, 11, 2)
        .sprite(SpriteKind::Pillar, 11, 4)
        .sprite(SpriteKind::Pillar, 16, 2)
        .sprite(SpriteKind::Pillar, 16, 4)
        .sprite(SpriteKind::Pillar, 23, 4)
        .sprite(SpriteKind::Pillar, 26, 4)
        .sprite(SpriteKind::Pillar, 23, 9)
        .sprite(SpriteKind::Pillar, 26, 9)
        .sprite(SpriteKind::Lamp, 28, 1)
        .sprite(SpriteKind::Lamp, 28, 12)
        .sprite(SpriteKind::Barrel, 9, 8)
        .sprite(SpriteKind::Barrel, 10, 8)
        .sprite(SpriteKind::Barrel, 18, 12)
        .sprite(SpriteKind::Barrel, 19, 12)
        .sprite(SpriteKind::Lamp, 1, 8)
        .sprite(SpriteKind::Lamp, 6, 8)
        .sprite(SpriteKind::Lamp, 1, 12)
        .sprite(SpriteKind::Lamp, 6, 12)
        .sprite(SpriteKind::Lamp, 1, 14)
        .sprite(SpriteKind::Lamp, 6, 19)
        .sprite(SpriteKind::Barrel, 9, 15)
        .sprite(SpriteKind::Barrel, 18, 18)
        .sprite(SpriteKind::Pillar, 23, 15)
        .sprite(SpriteKind::Pillar, 26, 18)
        .sprite(SpriteKind::Lamp, 40, 15)
        .sprite(SpriteKind::Lamp, 40, 19)
        .sprite(SpriteKind::Barrel, 2, 22)
        .sprite(SpriteKind::Barrel, 5, 25)
        .sprite(SpriteKind::Pillar, 10, 22)
        .sprite(SpriteKind::Pillar, 17, 25)
        .sprite(SpriteKind::Pillar, 23, 22)
        .sprite(SpriteKind::Pillar, 26, 25)
        // ---- enemies ----------------------------------------------------------------------
        .enemy(EnemyKind::Skeleton, 14, 3)
        .enemy(EnemyKind::Guard, 25, 3)
        .enemy(EnemyKind::Wraith, 25, 16)
        .enemy(EnemyKind::Spider, 2, 26)
        .enemy(EnemyKind::Skeleton, 18, 23)
        // ---- keys, medkits and the way out ------------------------------------------------
        .sprite(SpriteKind::GoldKey, 9, 11) //   Armory (opens the Vault)
        .sprite(SpriteKind::Medkit, 10, 18) //   Workshop
        .sprite(SpriteKind::Ammo, 2, 2) //       Entrance
        .sprite(SpriteKind::Ammo, 12, 10) //     Armory
        .sprite(SpriteKind::Ammo, 16, 18) //     Workshop
        .sprite(SpriteKind::Medkit, 5, 2) //     Entrance (stored for later)
        .sprite(SpriteKind::Medkit, 23, 1) //    Library
        .exit(40, 17) //                         Observatory -> next level
        // ---- treasure: one per room -------------------------------------------------------
        .sprite(SpriteKind::Treasure, 5, 4) //   Entrance
        .sprite(SpriteKind::Treasure, 18, 2) //  Great Hall
        .sprite(SpriteKind::Treasure, 25, 6) //  Library
        .sprite(SpriteKind::Treasure, 17, 10) // Armory
        .sprite(SpriteKind::Treasure, 3, 10) //  Vault
        .sprite(SpriteKind::Treasure, 4, 17) //  Garden
        .sprite(SpriteKind::Treasure, 15, 16) // Workshop
        .sprite(SpriteKind::Treasure, 25, 17) // Chapel
        .sprite(SpriteKind::Treasure, 37, 17) // Observatory
        .sprite(SpriteKind::Treasure, 4, 24) //  Catacombs
        .sprite(SpriteKind::Treasure, 15, 24) // Gallery
        .sprite(SpriteKind::Treasure, 25, 24) // Archive
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_twelve_rooms_and_twelve_treasures() {
        let l = level();
        assert_eq!(l.rooms().len(), 12);
        assert_eq!(l.treasure_count(), 12);
    }

    #[test]
    fn is_valid_and_every_room_is_reachable() {
        level().validate().unwrap();
    }

    #[test]
    fn every_door_connects_two_different_rooms() {
        let l = level();
        for (x, y) in [(7, 3), (20, 3), (13, 6), (20, 9), (7, 10), (3, 13), (13, 13), (24, 13), (29, 17), (3, 20), (13, 20), (24, 20)] {
            assert!(!l.is_solid(x, y), "door ({x},{y}) should be passable");
            let name = |dx: i32, dy: i32| l.room_at(cstlo::math::Vec2::new((x + dx) as f64 + 0.5, (y + dy) as f64 + 0.5)).map(|r| r.name());
            let a = name(-1, 0).or(name(0, -1)).unwrap();
            let b = name(1, 0).or(name(0, 1)).unwrap();
            assert_ne!(a, b, "door ({x},{y})");
        }
    }

    #[test]
    fn the_whole_world_starts() {
        cstlo::game::Game::new(crate::world::world()).unwrap();
    }
}
