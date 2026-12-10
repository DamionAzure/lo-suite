//! Level three: a split-level keep. Climb the stairs to the gallery, find the BFG, hop onto the
//! plinth for the gold key, then take the key to the Rotunda and the boss who guards the way out.
//!
//! ```text
//!   Gatehouse --door--> Great Hall ==stairs==> Gallery (1.2 up) --gold door--> Rotunda (boss, exit)
//!                            |                     (BFG, cells)
//!                          door
//!                            v
//!                         Armory (sunk 0.25; fire wand)        plinth in the Hall (0.55): jump onto it
//! ```

use cstlo::prelude::*;

pub fn level() -> Level {
    Level::new("The Observatory", 46, 28)
        .fill(Material::Stone)
        .ceiling_height(2.4)
        .default_ceiling(Material::Flat(Rgb(28, 30, 40)))
        .room(Room::new("Gatehouse", 1, 10, 6, 6).walls(Material::Brick).floor(Material::Stone))
        .room(
            Room::new("Great Hall", 8, 4, 16, 18)
                .walls(Material::Stone)
                .floor(Material::Checker)
                .ceiling(Material::Flat(Rgb(34, 32, 46))),
        )
        .room(
            Room::new("Gallery", 24, 4, 12, 18)
                .walls(Material::Marble)
                .floor(Material::Marble)
                .floor_height(1.2)
                .ceiling(Material::Flat(Rgb(46, 40, 54))),
        )
        .room(
            Room::new("Armory", 10, 23, 10, 4)
                .walls(Material::Metal)
                .floor(Material::Stone)
                .floor_height(-0.25)
                .ceiling(Material::Flat(Rgb(22, 34, 40))),
        )
        .room(
            Room::circle("Rotunda", 41.0, 12.0, 4.5)
                .walls(Material::Brick)
                .floor(Material::Marble)
                .floor_height(1.2)
                .ceiling(Material::Flat(Rgb(40, 26, 26))),
        )
        // ---- doors, stairs, the plinth ------------------------------------------------------
        .sliding_door(7, 12) //                       Gatehouse <-> Great Hall
        .sliding_door(14, 22) //                      Great Hall <-> Armory (a short step down)
        .locked_door(36, 12, KeyColor::Gold) //       Gallery <-> Rotunda
        .raise(36, 12, 1, 1, 1.2) //                  the doorway sits at gallery height
        .stairs(Stairs::new(18, 11, Facing::East, 6).width(3).step_height(0.2).material(Material::Wood)) // up 1.2
        .raise(12, 6, 3, 3, 0.55) //                  the plinth: too tall to walk onto, jump
        .spawn(3.5, 12.5, Facing::East)
        .on_event(wake_the_gallery)
        // ---- decoration ---------------------------------------------------------------------
        .sprite(SpriteKind::Lamp, 1, 10)
        .sprite(SpriteKind::Lamp, 6, 15)
        .sprite(SpriteKind::Pillar, 10, 10)
        .sprite(SpriteKind::Pillar, 10, 17)
        .sprite(SpriteKind::Pillar, 16, 17)
        .sprite(SpriteKind::Barrel, 21, 6)
        .sprite(SpriteKind::Barrel, 21, 18)
        .sprite(SpriteKind::Lamp, 26, 4)
        .sprite(SpriteKind::Lamp, 34, 4)
        .sprite(SpriteKind::Pillar, 28, 8)
        .sprite(SpriteKind::Pillar, 32, 8)
        .sprite(SpriteKind::Pillar, 28, 17)
        .sprite(SpriteKind::Pillar, 32, 17)
        .sprite(SpriteKind::Lamp, 12, 23)
        .sprite(SpriteKind::Lamp, 18, 26)
        // ---- pickups ------------------------------------------------------------------------
        .sprite(SpriteKind::Ammo, 3, 11)
        .sprite(SpriteKind::Medkit, 5, 14)
        .sprite(SpriteKind::GoldKey, 13, 7) //        on the plinth
        .sprite(SpriteKind::WandPickup, 15, 25) //    Armory
        .sprite(SpriteKind::Cells, 11, 25)
        .sprite(SpriteKind::Ammo, 18, 24)
        .sprite(SpriteKind::BfgPickup, 26, 12) //     Gallery, right at the top of the stairs
        .sprite(SpriteKind::Cells, 27, 6)
        .sprite(SpriteKind::Cells, 33, 19)
        .sprite(SpriteKind::Medkit, 34, 6)
        .sprite(SpriteKind::Ammo, 30, 12)
        .sprite(SpriteKind::Treasure, 9, 5)
        .sprite(SpriteKind::Treasure, 22, 20)
        .sprite(SpriteKind::Treasure, 17, 25)
        .sprite(SpriteKind::Treasure, 33, 12)
        .sprite(SpriteKind::Treasure, 41, 8)
        .sprite(SpriteKind::Medkit, 39, 15)
        .exit(44, 12)
        // ---- who lives here -----------------------------------------------------------------
        .ally(EnemyKind::Wraith, 3, 14)
        .enemy(EnemyKind::Skeleton, 12, 12)
        .enemy(EnemyKind::Skeleton, 20, 8)
        .enemy(EnemyKind::Guard, 21, 15)
        .enemy(EnemyKind::Spider, 12, 25)
        .enemy(EnemyKind::Spider, 17, 25)
        .enemy(EnemyKind::Guard, 30, 6)
        .enemy(EnemyKind::Wraith, 31, 14)
        .enemy(EnemyKind::Skeleton, 29, 19)
        .boss(EnemyKind::Guard, 40, 12)
}

/// Taking the gold key rouses the gallery: two wraiths drift out of the marble.
fn wake_the_gallery(ctx: &mut Ctx, event: &Event) {
    if let Event::PickedUp { kind: SpriteKind::GoldKey } = event {
        ctx.say("Something stirs upstairs...");
        ctx.spawn_enemy(EnemyKind::Wraith, 28, 10);
        ctx.spawn_enemy(EnemyKind::Wraith, 30, 15);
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
    fn has_a_ground_floor_a_gallery_and_a_sunken_armory() {
        let l = level();
        assert_eq!(l.floor_height(10, 12), 0.0);
        assert!(l.floor_height(30, 12) > 1.0);
        assert!(l.floor_height(15, 25) < 0.0);
    }
}
