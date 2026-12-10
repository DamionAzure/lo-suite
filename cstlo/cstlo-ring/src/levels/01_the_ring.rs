//! The Ring: one circular stage with a two-step dais, eight pillars to fight around, a ring of
//! torches and eight gates the waves pour out of, plus four sealed annex rooms (north, east, south,
//! west) whose gold gates `world.rs` opens as you clear waves.
//!
//! ```text
//!          . - ~ ~ ~ - .
//!       .'  torches ring   '.        radius 13.5 stage, walls 2.6 high
//!      /  >   o  pillar  o   <  \    o = eight pillars (cover for you, not for them)
//!     |  o     .-"""-.      o   |    > < = gates: enemies appear here, one by one
//!     |       /  dais  \         |    two circular steps up to the centre (0.12, then 0.24)
//!     |  o    \  you   /      o  |
//!      \  >    '-.,.-'  o     <  /
//!       '.   gates ring     .'
//!          ' - . _ _ . - '
//! ```
//!
//! The level is only the architecture. How the fight goes (waves, rewards, which gate opens when,
//! the boon altars) lives in `world.rs`, which reads [`ANNEXES`] and [`altar_spots`] from here.

use cstlo::math::Vec2;
use cstlo::prelude::*;

/// Middle of the stage, in tiles (the map is 45 x 45 so the four annexes fit around it).
const CX: f64 = 22.5;
const CY: f64 = 22.5;
/// Radius of the stage floor.
const STAGE: f64 = 13.5;
/// How many gates there are, and how far from the middle they sit.
const GATES: usize = 8;
const GATE_RADIUS: f64 = 11.5;

/// An annex room behind a sealed gate: what it is called, which wall tile its gate is in, and how
/// many waves you must clear before the gate opens.
pub struct Annex {
    pub name: &'static str,
    pub door: (i32, i32),
    pub unlock_after: u32,
}

/// The four annexes, in the order they open.
pub const ANNEXES: [Annex; 4] = [
    Annex { name: "The Armory", door: (22, 8), unlock_after: 2 },
    Annex { name: "The Shrine", door: (36, 22), unlock_after: 4 },
    Annex { name: "The Vault", door: (22, 36), unlock_after: 6 },
    Annex { name: "The Sanctum", door: (8, 22), unlock_after: 8 },
];

/// Where the three boon altars stand on the dais: left, middle and right as you face north from the middle.
pub fn altar_spots() -> [Vec2; 3] {
    let at = |deg: f64| Vec2::new(CX + 2.2 * deg.to_radians().cos(), CY + 2.2 * deg.to_radians().sin());
    [at(210.0), at(270.0), at(330.0)]
}

pub fn level() -> Level {
    let mut level = Level::new("The Ring", 45, 45)
        .fill(Material::Stone)
        .ceiling_height(3.0)
        .default_ceiling(Material::Flat(Rgb(18, 16, 30)))
        // ---- the stage: a circle, with two circular steps up to a dais in the middle ----------
        .room(
            Room::circle("The Ring", CX, CY, STAGE)
                .walls(Material::Brick)
                .floor(Material::Checker)
                .ceiling(Material::Flat(Rgb(20, 16, 34))),
        )
        .room(Room::circle("Outer Dais", CX, CY, 6.2).floor(Material::Marble).floor_height(0.12))
        .room(Room::circle("Inner Dais", CX, CY, 3.4).floor(Material::Flat(Rgb(150, 70, 52))).floor_height(0.24))
        // ---- four annex rooms, one on each side, behind gold-locked gates --------------------------
        // Each shares the stage's wall; the gate is a locked door that a script opens (the only key lies in the last annex).
        .room(Room::new(ANNEXES[0].name, 18, 1, 9, 7).walls(Material::Metal).floor(Material::Metal).ceiling(Material::Flat(Rgb(24, 20, 30))))
        .room(Room::new(ANNEXES[1].name, 37, 18, 7, 9).walls(Material::Marble).floor(Material::Marble).ceiling(Material::Flat(Rgb(24, 20, 30))))
        .room(Room::new(ANNEXES[2].name, 18, 37, 9, 7).walls(Material::Stone).floor(Material::Stone).ceiling(Material::Flat(Rgb(24, 20, 30))))
        .room(Room::new(ANNEXES[3].name, 1, 18, 7, 9).walls(Material::Wood).floor(Material::Wood).ceiling(Material::Flat(Rgb(24, 20, 30))))
        .locked_door(ANNEXES[0].door.0, ANNEXES[0].door.1, KeyColor::Gold)
        .locked_door(ANNEXES[1].door.0, ANNEXES[1].door.1, KeyColor::Gold)
        .locked_door(ANNEXES[2].door.0, ANNEXES[2].door.1, KeyColor::Gold)
        .locked_door(ANNEXES[3].door.0, ANNEXES[3].door.1, KeyColor::Gold)
        .spawn(CX, CY, Facing::North)
        // your teammates stand on the dais with you (see `TEAM` in world.rs)
        .ally(EnemyKind::Guard, 21, 21)
        .ally(EnemyKind::Skeleton, 24, 21);

    // ---- eight pillars to fight around, a ring of torches along the wall, eight gates ----------
    for k in 0..8 {
        let a = (k as f64 + 0.5) * std::f64::consts::TAU / 8.0;
        level = level.sprite_at(SpriteKind::Pillar, CX + 9.0 * a.cos(), CY + 9.0 * a.sin());
    }
    // (Offset half a step, so no torch stands in front of a gate at north, east, south or west.)
    for k in 0..20 {
        let a = (k as f64 + 0.5) * std::f64::consts::TAU / 20.0;
        level = level.sprite_at(SpriteKind::Lamp, CX + (STAGE - 1.3) * a.cos(), CY + (STAGE - 1.3) * a.sin());
    }
    for (x, y) in gates() {
        level = level.spawner(x, y);
    }
    // ---- what waits in each annex -----------------------------------------------------------------
    // Armory: potions and focus crystals. Shrine: a row of potions. Vault: treasure. Sanctum: everything.
    for &(kind, x, y) in &[
        (SpriteKind::Medkit, 20, 3), (SpriteKind::Medkit, 24, 3), (SpriteKind::Cells, 21, 5), (SpriteKind::Cells, 23, 5),
        (SpriteKind::Lamp, 18, 1), (SpriteKind::Lamp, 26, 1), (SpriteKind::Barrel, 19, 6), (SpriteKind::Barrel, 25, 6),
        (SpriteKind::Medkit, 40, 20), (SpriteKind::Medkit, 40, 22), (SpriteKind::Medkit, 40, 24),
        (SpriteKind::Pillar, 38, 19), (SpriteKind::Pillar, 38, 25), (SpriteKind::Lamp, 43, 18), (SpriteKind::Lamp, 43, 26),
        (SpriteKind::Treasure, 20, 40), (SpriteKind::Treasure, 22, 39), (SpriteKind::Treasure, 22, 41), (SpriteKind::Treasure, 24, 40),
        (SpriteKind::Cells, 19, 42), (SpriteKind::Cells, 25, 42), (SpriteKind::Lamp, 18, 37), (SpriteKind::Lamp, 26, 37),
        (SpriteKind::Cells, 3, 20), (SpriteKind::Cells, 3, 22), (SpriteKind::Cells, 3, 24),
        (SpriteKind::Medkit, 5, 21), (SpriteKind::Medkit, 5, 23), (SpriteKind::Lamp, 1, 18), (SpriteKind::Lamp, 1, 26),
        // The validator wants every gold gate to have a gold key somewhere. This one is in the last annex, so it
        // can only be reached once every gate is already open: it can never skip one.
        (SpriteKind::GoldKey, 2, 22),
    ] {
        level = level.sprite(kind, x, y);
    }
    level
}

/// The gate tiles, evenly around the stage (turned a little so none lines up with a pillar).
pub fn gates() -> Vec<(i32, i32)> {
    (0..GATES)
        .map(|k| {
            let a = k as f64 * std::f64::consts::TAU / GATES as f64;
            ((CX + GATE_RADIUS * a.cos()).floor() as i32, (CY + GATE_RADIUS * a.sin()).floor() as i32)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_valid() {
        level().validate().unwrap();
    }

    #[test]
    fn the_stage_is_round_with_a_stepped_dais() {
        let l = level();
        // Open in the middle and along the middle of each side; solid in the corners.
        assert!(!l.is_solid(22, 22) && !l.is_solid(22, 10) && !l.is_solid(34, 22));
        assert!(l.is_solid(10, 10) && l.is_solid(34, 10) && l.is_solid(10, 34) && l.is_solid(34, 34));
        // Floor steps: stage 0, outer dais 0.12, inner dais 0.24 (each step is walkable).
        assert_eq!(l.floor_height(22, 12), 0.0);
        assert!((l.floor_height(22, 18) - 0.12).abs() < 1e-6);
        assert!((l.floor_height(22, 22) - 0.24).abs() < 1e-6);
    }

    #[test]
    fn each_annex_is_a_room_behind_a_sealed_gate_in_the_stage_wall() {
        let l = level();
        assert_eq!(l.doors().len(), 4, "four gates");
        for a in &ANNEXES {
            let (x, y) = a.door;
            assert!(l.door_index(x, y).is_some(), "{} has a gate at ({x},{y})", a.name);
            // The tile on one side is stage floor, on the other the annex's.
            let sides = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)];
            let open: Vec<_> = sides.iter().filter(|&&(sx, sy)| !l.is_solid(sx, sy) && l.door_index(sx, sy).is_none()).collect();
            assert_eq!(open.len(), 2, "{}: floor on both sides of its gate", a.name);
            assert!(l.rooms().iter().any(|r| r.name() == a.name), "room {} exists", a.name);
        }
        let waves: Vec<u32> = ANNEXES.iter().map(|a| a.unlock_after).collect();
        assert!(waves.windows(2).all(|w| w[0] < w[1]), "they open in order: {waves:?}");
    }

    #[test]
    fn nothing_stands_in_front_of_a_gate() {
        let l = level();
        for a in &ANNEXES {
            // The lane of tiles from the stage side of the gate, 4 deep, has no sprite that blocks.
            let (dx, dy) = ((22 - a.door.0).signum(), (22 - a.door.1).signum());
            for step in 1..=4 {
                let (tx, ty) = (a.door.0 + dx * step, a.door.1 + dy * step);
                for s in l.sprites() {
                    let near = (s.pos.x - (tx as f64 + 0.5)).abs() < 0.5 && (s.pos.y - (ty as f64 + 0.5)).abs() < 0.5;
                    assert!(!(near && s.kind.blocks().is_some()), "{:?} blocks the way to {} at ({tx},{ty})", s.kind, a.name);
                }
            }
        }
    }

    #[test]
    fn the_altar_spots_are_on_the_inner_dais_and_apart() {
        let l = level();
        let spots = altar_spots();
        for p in &spots {
            assert!((l.floor_at(*p) - 0.24).abs() < 1e-6, "{p:?} is on the inner dais");
        }
        assert!((spots[0] - spots[1]).len() > 1.5 && (spots[1] - spots[2]).len() > 1.5);
    }

    #[test]
    fn every_gate_is_on_the_stage_and_they_are_spread_out() {
        let l = level();
        let g = gates();
        assert_eq!(g.len(), GATES);
        for &(x, y) in &g {
            assert!(!l.is_solid(x, y), "gate ({x},{y}) is inside a wall");
        }
        assert_eq!(l.spawners().len(), GATES);
        for i in 0..g.len() {
            for j in i + 1..g.len() {
                let d = (((g[i].0 - g[j].0).pow(2) + (g[i].1 - g[j].1).pow(2)) as f64).sqrt();
                assert!(d > 5.0, "gates {i} and {j} are {d:.1} apart");
            }
        }
    }
}
