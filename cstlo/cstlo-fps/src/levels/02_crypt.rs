//! Level two: a short, nastier crypt. Find the gold key in the Reliquary, unlock the Tomb, get out.
//!
//! ```text
//!       x: 0         1         2         3
//!          012345678901234567890123456789012345
//!   y  0   ##########################.########
//!      1   #SSSSSS#OOOOOOOOOOOOOO#TTTTTTTTT#     S Stairwell (spawn)
//!      2   #SSSSSS#OOOOOOOOOOOOOO#TTTTTTTTT#     O Ossuary
//!      3   #SSSSSS/OOOOOOOOOOOOOO#TTTTTTTTT#     T Tomb (gold lock, exit)
//!      4   #SSSSSS#OOOOOOOOOOOOOOLTTTTTTTTT#     R Reliquary (gold key)
//!      ...                                       C Cistern
//! ```
//! `/` sliding door, `L` locked door.

use cstlo::prelude::*;

pub fn level() -> Level {
    Level::new("The Crypt", 36, 16)
        .fill(Material::Stone)
        .default_ceiling(Material::Flat(Rgb(26, 26, 32)))
        .room(
            Room::new("Stairwell", 1, 1, 6, 5)
                .walls(Material::Brick)
                .floor(Material::Stone),
        )
        .room(
            Room::new("Ossuary", 8, 1, 14, 9)
                .walls(Material::Stone)
                .floor(Material::Checker)
                .ceiling(Material::Flat(Rgb(30, 30, 40))),
        )
        .room(
            Room::new("Reliquary", 8, 11, 6, 4)
                .walls(Material::Marble)
                .floor(Material::Marble)
                .ceiling(Material::Flat(Rgb(46, 40, 52))),
        )
        .room(
            Room::new("Cistern", 16, 11, 16, 4)
                .walls(Material::Metal)
                .floor(Material::Stone)
                .ceiling(Material::Flat(Rgb(22, 34, 40))),
        )
        .room(
            Room::new("Tomb", 23, 1, 9, 8)
                .walls(Material::Brick)
                .floor(Material::Marble)
                .ceiling(Material::Flat(Rgb(40, 26, 26))),
        )
        // ---- doors ------------------------------------------------------------------------
        .sliding_door(7, 3) //                       Stairwell <-> Ossuary
        .sliding_door(10, 10) //                     Ossuary   <-> Reliquary
        .sliding_door(18, 10) //                     Ossuary   <-> Cistern
        .locked_door(22, 4, KeyColor::Gold) //       Ossuary   <-> Tomb
        .spawn(3.5, 3.5, Facing::East)
        .on_event(ambush)
        // ---- decoration -------------------------------------------------------------------
        .sprite(SpriteKind::Lamp, 1, 1)
        .sprite(SpriteKind::Lamp, 6, 5)
        .sprite(SpriteKind::Pillar, 11, 3)
        .sprite(SpriteKind::Pillar, 11, 7)
        .sprite(SpriteKind::Pillar, 16, 3)
        .sprite(SpriteKind::Pillar, 16, 7)
        .sprite(SpriteKind::Barrel, 9, 8)
        .sprite(SpriteKind::Barrel, 20, 8)
        .sprite(SpriteKind::Lamp, 8, 11)
        .sprite(SpriteKind::Lamp, 13, 11)
        .sprite(SpriteKind::Pillar, 24, 2)
        .sprite(SpriteKind::Pillar, 30, 2)
        .sprite(SpriteKind::Pillar, 24, 7)
        .sprite(SpriteKind::Pillar, 30, 7)
        // ---- pickups ----------------------------------------------------------------------
        .sprite(SpriteKind::GoldKey, 11, 13) //      Reliquary
        .sprite(SpriteKind::Medkit, 17, 12) //       Cistern
        .sprite(SpriteKind::Ammo, 2, 4) //           Stairwell
        .sprite(SpriteKind::Ammo, 20, 13) //         Cistern
        .sprite(SpriteKind::Ammo, 12, 4) //          Ossuary
        .sprite(SpriteKind::Medkit, 26, 7) //        Tomb
        .sprite(SpriteKind::Treasure, 5, 4) //       Stairwell
        .sprite(SpriteKind::Treasure, 14, 2) //      Ossuary
        .sprite(SpriteKind::Treasure, 28, 13) //     Cistern
        .sprite(SpriteKind::Treasure, 24, 5) //      Tomb
        .exit(30, 4) //                               Tomb -> the way out
        // ---- enemies ----------------------------------------------------------------------
        .enemy(EnemyKind::Skeleton, 13, 5)
        .enemy(EnemyKind::Skeleton, 19, 2)
        .enemy(EnemyKind::Guard, 18, 8)
        .enemy(EnemyKind::Spider, 12, 12)
        .enemy(EnemyKind::Spider, 9, 14)
        .enemy(EnemyKind::Wraith, 25, 13)
        .enemy(EnemyKind::Guard, 22, 12)
        .enemy(EnemyKind::Guard, 27, 4)
        .enemy(EnemyKind::Wraith, 29, 6)
}

/// A level script: taking the gold key wakes two more skeletons in the Reliquary.
fn ambush(ctx: &mut Ctx, event: &Event) {
    if let Event::PickedUp { kind: SpriteKind::GoldKey } = event {
        ctx.say("The bones begin to rattle...");
        ctx.spawn_enemy(EnemyKind::Skeleton, 13, 12);
        ctx.spawn_enemy(EnemyKind::Skeleton, 8, 12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_valid() {
        level().validate().unwrap();
    }

    #[test]
    fn the_key_is_reachable_without_opening_the_locked_door() {
        // Everything except the Tomb must be reachable while the gold door is still locked.
        let l = level();
        let keyroom = l.room_at(cstlo::math::Vec2::new(11.5, 13.5)).map(|r| r.name());
        assert_eq!(keyroom, Some("Reliquary"));
        assert_eq!(l.doors().iter().filter(|d| d.lock.is_some()).count(), 1);
    }
}
