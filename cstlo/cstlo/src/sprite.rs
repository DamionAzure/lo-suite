//! Billboard sprites: things that stand in the world and always face the camera
//! (lamps, barrels, pillars, treasure). Drawn procedurally, like materials.

use crate::color::Rgb;
use crate::material::TEX;
use crate::math::Vec2;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SpriteKind {
    Lamp,
    Barrel,
    Pillar,
    /// Collectible. Walk into it to pick it up.
    Treasure,
    Skeleton,
    Guard,
    Wraith,
    Spider,
    /// A teammate: an armoured knight (see `World::ally_style`).
    Knight,
    /// A teammate: a hooded archer.
    Archer,
    /// Heals when walked over (not at full health).
    Medkit,
    /// An ammo box. Does nothing until you give it a `Pickup` with `World::pickup`.
    Ammo,
    /// The player's own figure, drawn from behind in third-person views. Not placeable in levels.
    Player,
    /// An energy-cell pack (ammo for the BFG). Needs a `Pickup` from `World::pickup`.
    Cells,
    /// A BFG lying on a pedestal. Needs a `Pickup` (see the demo) that gives the weapon.
    BfgPickup,
    /// A fire wand lying on a pedestal. Needs a `Pickup` that gives the weapon.
    WandPickup,
    GoldKey,
    SilverKey,
    /// The level exit: walk into it to move on.
    Exit,
    /// The big green energy ball of [`ProjectileKind::BigBall`](crate::projectile::ProjectileKind::BigBall).
    BigBall,
    /// A small, quick bolt of light.
    Bolt,
    /// A burning fireball.
    Fireball,
    /// One spark of a DamageRay; a ray is drawn as a line of these.
    RaySpark,
    /// The flash of a detonation.
    Blast,
    /// A bright crescent: the trail of a sword swing. Spawned by [`Ctx::slash`](crate::ctx::Ctx::swing).
    Slash,
    /// A glowing orb on a pedestal: something to choose and walk into (a boon, a reward). Three colours,
    /// so a game can offer three things at once. Give each a `World::pickup`.
    AltarRed,
    AltarGreen,
    AltarBlue,
}

#[derive(Clone, Copy, Debug)]
pub struct Sprite {
    pub kind: SpriteKind,
    pub pos: Vec2,
    /// Extra height above where the sprite would normally rest (floor + `kind.elevation()`).
    /// Flying things use this; it is `0.0` for everything standing on the ground.
    pub lift: f64,
    /// Size multiplier (1.0 = normal). Bosses are bigger; blasts grow.
    pub scale: f64,
}

impl Sprite {
    /// A sprite standing on the floor at `pos`, normal size.
    pub fn new(kind: SpriteKind, pos: Vec2) -> Self {
        Sprite { kind, pos, lift: 0.0, scale: 1.0 }
    }
}

impl SpriteKind {
    /// (width, height) in world units (a wall tile is 1 × 1).
    pub fn size(self) -> (f64, f64) {
        match self {
            SpriteKind::Lamp => (0.40, 0.92),
            SpriteKind::Barrel => (0.55, 0.62),
            SpriteKind::Pillar => (0.62, 1.0),
            SpriteKind::Treasure => (0.40, 0.40),
            SpriteKind::Skeleton => (0.48, 0.88),
            SpriteKind::Guard => (0.58, 0.92),
            SpriteKind::Wraith => (0.52, 0.82),
            SpriteKind::Spider => (0.62, 0.42),
            SpriteKind::Knight => (0.58, 0.92),
            SpriteKind::Archer => (0.50, 0.86),
            SpriteKind::Medkit => (0.36, 0.28),
            SpriteKind::Ammo => (0.34, 0.24),
            SpriteKind::Cells => (0.30, 0.30),
            SpriteKind::Player => (0.46, 0.80),
            SpriteKind::BfgPickup | SpriteKind::WandPickup => (0.46, 0.50),
            SpriteKind::GoldKey | SpriteKind::SilverKey => (0.30, 0.30),
            SpriteKind::Exit => (0.80, 0.95),
            SpriteKind::BigBall => (0.62, 0.62),
            SpriteKind::Bolt => (0.20, 0.20),
            SpriteKind::Fireball => (0.36, 0.36),
            SpriteKind::RaySpark => (0.15, 0.15),
            SpriteKind::Blast => (1.00, 1.00),
            SpriteKind::Slash => (1.10, 0.80),
            SpriteKind::AltarRed | SpriteKind::AltarGreen | SpriteKind::AltarBlue => (0.62, 0.95),
        }
    }

    /// Height of the sprite's bottom edge above the floor.
    pub fn elevation(self) -> f64 {
        match self {
            SpriteKind::Treasure => 0.14,
            SpriteKind::BfgPickup | SpriteKind::WandPickup => 0.02,
            SpriteKind::GoldKey | SpriteKind::SilverKey => 0.16,
            SpriteKind::Wraith => 0.08,
            SpriteKind::Spider => 0.02,
            _ => 0.0,
        }
    }

    /// Collision radius, if the sprite is solid.
    pub fn blocks(self) -> Option<f64> {
        match self {
            SpriteKind::Barrel => Some(0.28),
            SpriteKind::Pillar => Some(0.30),
            SpriteKind::Lamp => Some(0.10),
            SpriteKind::AltarRed | SpriteKind::AltarGreen | SpriteKind::AltarBlue => None,
            SpriteKind::Treasure | SpriteKind::Medkit | SpriteKind::Ammo | SpriteKind::Cells | SpriteKind::BfgPickup | SpriteKind::WandPickup | SpriteKind::GoldKey | SpriteKind::SilverKey | SpriteKind::Exit => None,
            SpriteKind::BigBall | SpriteKind::Bolt | SpriteKind::Fireball | SpriteKind::RaySpark | SpriteKind::Blast | SpriteKind::Slash => None,
            SpriteKind::Skeleton | SpriteKind::Guard | SpriteKind::Wraith | SpriteKind::Spider | SpriteKind::Knight | SpriteKind::Archer => Some(0.22),
            SpriteKind::Player => None,
        }
    }

    /// Is this a short-lived effect (a projectile, ray spark or blast) rather than a thing in the level?
    pub fn is_effect(self) -> bool {
        matches!(self, SpriteKind::BigBall | SpriteKind::Bolt | SpriteKind::Fireball | SpriteKind::RaySpark | SpriteKind::Blast | SpriteKind::Slash)
    }

    pub fn is_enemy(self) -> bool {
        matches!(self, SpriteKind::Skeleton | SpriteKind::Guard | SpriteKind::Wraith | SpriteKind::Spider)
    }

    pub fn collectible(self) -> bool {
        matches!(self, SpriteKind::Treasure)
    }

    /// Which key color this sprite is, if it is a key.
    pub fn key(self) -> Option<crate::level::KeyColor> {
        match self {
            SpriteKind::GoldKey => Some(crate::level::KeyColor::Gold),
            SpriteKind::SilverKey => Some(crate::level::KeyColor::Silver),
            _ => None,
        }
    }

    pub fn bake(self) -> SpriteTexture {
        let mut px = Vec::with_capacity(TEX * TEX);
        for y in 0..TEX {
            for x in 0..TEX {
                let u = (x as f32 + 0.5) / TEX as f32;
                let v = (y as f32 + 0.5) / TEX as f32;
                px.push(self.pixel(u, v));
            }
        }
        SpriteTexture::still(TEX, TEX, px)
    }

    fn pixel(self, u: f32, v: f32) -> Option<Rgb> {
        let dx = (u - 0.5).abs() * 2.0; // 0 at the centre line, 1 at the edge
        match self {
            SpriteKind::Barrel => {
                let hw = 0.80 + 0.16 * (1.0 - (2.0 * v - 1.0).powi(2));
                if dx >= hw || !(0.03..0.98).contains(&v) {
                    return None;
                }
                let round = (1.0 - (dx / hw).powi(2)).sqrt() * 0.55 + 0.45;
                let band = (0.14..0.22).contains(&v) || (0.76..0.84).contains(&v);
                let base = if band {
                    Rgb(96, 98, 108)
                } else if (u * 7.0).fract() < 0.07 {
                    Rgb(88, 54, 28)
                } else {
                    Rgb(148, 94, 52)
                };
                Some(base.scale(round))
            }
            SpriteKind::Pillar => {
                let cap = !(0.07..0.93).contains(&v);
                let hw = if cap { 1.0 } else { 0.78 };
                if dx >= hw {
                    return None;
                }
                let round = if cap { 0.9 } else { (1.0 - (dx / hw).powi(2)).sqrt() * 0.5 + 0.5 };
                let flute = !cap && (u * 9.0).fract() < 0.08;
                let base = if flute { Rgb(120, 118, 114) } else { Rgb(158, 154, 148) };
                Some(base.scale(round))
            }
            SpriteKind::Lamp => {
                let bulb = ((u - 0.5).powi(2) + (v - 0.2).powi(2)).sqrt();
                if bulb < 0.16 {
                    let glow = 1.0 - bulb / 0.16;
                    return Some(Rgb(255, 232, 150).mix(Rgb(255, 255, 235), glow));
                }
                if (0.33..0.38).contains(&v) && dx < 0.2 {
                    return Some(Rgb(70, 70, 78));
                }
                if dx < 0.07 && v > 0.38 {
                    return Some(Rgb(60, 60, 68));
                }
                if v > 0.93 && dx < 0.36 {
                    return Some(Rgb(52, 52, 60));
                }
                None
            }
            SpriteKind::Skeleton => {
                if !(0.08..0.96).contains(&v) { return None; }
                if (0.08..0.42).contains(&v) && dx < 0.34 { Some(Rgb(220, 207, 170)) }
                else if v >= 0.42 && dx < 0.40 { Some(if (u * 8.0).fract() < 0.12 { Rgb(75, 35, 28) } else { Rgb(118, 52, 42) }) }
                else { None }
            }
            SpriteKind::Guard => {
                if !(0.04..0.98).contains(&v) || dx > 0.46 { return None; }
                Some(if v < 0.30 { Rgb(190, 178, 145) } else if v < 0.42 { Rgb(55, 65, 92) } else if (u * 8.0).fract() < 0.08 { Rgb(185, 150, 65) } else { Rgb(75, 88, 125) })
            }
            SpriteKind::Knight => {
                // gold-trimmed steel armour, a red plume and a round shield on the left
                if !(0.03..0.99).contains(&v) || dx > 0.46 { return None; }
                if v < 0.16 {
                    if dx > 0.14 && v > 0.06 { return None; }
                    return Some(Rgb(205, 40, 40)); // plume
                }
                if v < 0.36 {
                    if dx > 0.30 { return None; }
                    return Some(if (0.22..0.28).contains(&v) && dx < 0.2 { Rgb(25, 25, 32) } else { Rgb(185, 192, 205) }); // helm and visor
                }
                if u < 0.30 && (0.45..0.80).contains(&v) { return Some(if (u - 0.15).abs() < 0.04 { Rgb(235, 195, 80) } else { Rgb(60, 110, 200) }); } // shield
                if v > 0.80 { return Some(Rgb(95, 100, 112)); }
                Some(if (u * 8.0).fract() < 0.08 { Rgb(235, 195, 80) } else { Rgb(170, 178, 195) }.scale(0.85 + 0.15 * (1.0 - dx)))
            }
            SpriteKind::Archer => {
                // a green hood, brown tunic and a bow held out to the right
                if !(0.03..0.99).contains(&v) { return None; }
                let bow = (u - 0.86).abs() < 0.035 && (0.22..0.82).contains(&v);
                if bow { return Some(Rgb(150, 100, 52)); }
                if (u - 0.5).abs() > 0.34 { return None; }
                if v < 0.28 {
                    if dx > 0.22 { return None; }
                    return Some(if v > 0.14 && dx < 0.12 { Rgb(225, 190, 150) } else { Rgb(46, 120, 70) });
                }
                if v < 0.62 { return Some(if (u * 7.0).fract() < 0.1 { Rgb(110, 76, 40) } else { Rgb(60, 140, 82) }); }
                if dx > 0.26 { return None; }
                Some(Rgb(88, 62, 40))
            }
            SpriteKind::Wraith => {
                if v < 0.05 || v > 0.96 || dx > (0.72 - v * 0.25) { return None; }
                Some(if v < 0.34 && (u - 0.5).abs() < 0.28 { Rgb(205, 220, 255) } else { Rgb(105, 115, 205).scale(0.78 + 0.22 * (1.0-v)) })
            }
            SpriteKind::Spider => {
                if v < 0.22 || v > 0.82 || dx > 0.48 { return None; }
                Some(if (u * 8.0).fract() < 0.12 || v < 0.36 || v > 0.68 { Rgb(45, 38, 34) } else { Rgb(125, 62, 42) })
            }
            SpriteKind::Medkit => {
                if dx > 0.95 || !(0.08..0.97).contains(&v) { return None; }
                let cross = ((u - 0.5).abs() < 0.11 && (0.25..0.85).contains(&v))
                    || ((v - 0.55).abs() < 0.11 && dx < 0.5);
                if dx > 0.88 || v < 0.14 { return Some(Rgb(150, 150, 155)); }
                Some(if cross { Rgb(200, 30, 30) } else { Rgb(235, 235, 235) })
            }
            SpriteKind::Ammo => {
                if dx > 0.95 || !(0.2..0.97).contains(&v) { return None; }
                if v < 0.5 {
                    let cell = (u * 3.0).fract();
                    if !(0.15..0.85).contains(&cell) || v < 0.27 && !(0.3..0.7).contains(&cell) { return None; }
                    return Some(if v < 0.3 { Rgb(236, 196, 90) } else { Rgb(214, 168, 48) }.scale(0.8 + 0.3 * cell));
                }
                if dx > 0.9 || v > 0.93 { return Some(Rgb(40, 46, 30)); }
                Some(if (0.62..0.72).contains(&v) { Rgb(190, 180, 120) } else { Rgb(88, 100, 62) })
            }
            SpriteKind::Player => {
                // A hooded fighter seen from behind: head, shoulders, a pack, legs.
                let (a, b) = (u - 0.5, v);
                if v < 0.04 || v > 0.98 { return None; }
                if v < 0.24 {
                    // hood
                    let d = (a * a + (b - 0.13) * (b - 0.13) * 1.2).sqrt();
                    if d > 0.26 { return None; }
                    return Some(Rgb(52, 74, 120).scale(if u < 0.5 { 0.85 } else { 1.0 }));
                }
                if v < 0.62 {
                    // torso with a pack and arms
                    if dx > 0.95 { return None; }
                    if dx > 0.68 { return Some(Rgb(70, 96, 150).scale(0.9)); } // arms
                    if (0.34..0.58).contains(&v) && dx < 0.42 { return Some(Rgb(150, 110, 60)); } // pack
                    return Some(Rgb(60, 86, 140).scale(if u < 0.5 { 0.88 } else { 1.0 }));
                }
                // legs and boots
                if !(0.1..0.9).contains(&u) || (u - 0.5).abs() < 0.04 { return None; }
                Some(if v > 0.88 { Rgb(38, 34, 34) } else { Rgb(46, 52, 78) }.scale(if u < 0.5 { 0.9 } else { 1.05 }))
            }
            SpriteKind::Cells => {
                // Two stacked battery cells with a glowing green band.
                if dx > 0.9 || !(0.12..0.96).contains(&v) { return None; }
                if (0.40..0.52).contains(&v) { return Some(Rgb(90, 255, 140).scale(0.85 + 0.3 * (1.0 - dx))); }
                if v < 0.2 || dx > 0.84 { return Some(Rgb(60, 66, 74)); }
                Some(Rgb(120, 128, 140).scale(if u < 0.5 { 0.82 } else { 1.05 }))
            }
            SpriteKind::BfgPickup | SpriteKind::WandPickup => {
                // A stone pedestal with the weapon's signature orb floating above it.
                let (a, b) = (u - 0.5, v - 0.34);
                let d = (a * a + b * b).sqrt() * 2.0;
                if v > 0.62 {
                    if dx > 0.78 - (v - 0.62) * 0.0 || v > 0.98 { return None; }
                    let band = (0.62..0.7).contains(&v) || v > 0.9;
                    return Some(if band { Rgb(150, 150, 160) } else { Rgb(98, 98, 108) }.scale(if u < 0.5 { 0.85 } else { 1.0 }));
                }
                if d >= 0.9 { return None; }
                let (hot, cool) = if self == SpriteKind::BfgPickup { (Rgb(235, 255, 235), Rgb(60, 235, 110)) } else { (Rgb(255, 245, 190), Rgb(235, 90, 30)) };
                let swirl = 0.5 + 0.5 * (b.atan2(a) * 3.0 + d * 8.0).sin();
                Some(hot.mix(cool, (d * 1.3).min(1.0)).scale((0.85 + 0.25 * swirl) * if d > 0.74 { 0.6 } else { 1.0 }))
            }
            SpriteKind::GoldKey | SpriteKind::SilverKey => {
                let base = if self == SpriteKind::GoldKey { Rgb::GOLD } else { Rgb(200, 206, 220) };
                let ring = ((u - 0.5).powi(2) + (v - 0.28).powi(2)).sqrt();
                let shaft = dx < 0.14 && (0.45..0.96).contains(&v);
                let teeth = (0.5..0.78).contains(&u) && ((0.74..0.82).contains(&v) || (0.88..0.96).contains(&v));
                if (0.09..0.26).contains(&ring) || shaft || teeth {
                    Some(base.scale(if u < 0.5 { 0.85 } else { 1.05 }))
                } else {
                    None
                }
            }
            SpriteKind::Exit => {
                if dx > 0.98 || v < 0.03 { return None; }
                let arch = dx < 0.72 && v > 0.14 + 0.0 && (v > 0.3 || dx < 0.72 * (1.0 - ((0.3 - v) / 0.16).powi(2)).max(0.0).sqrt());
                if arch {
                    let glow = 0.55 + 0.45 * v;
                    Some(Rgb(60, 235, 150).mix(Rgb(235, 255, 235), 1.0 - glow))
                } else {
                    Some(Rgb(176, 138, 48).scale(if (u * 6.0).fract() < 0.1 { 0.7 } else { 1.0 }))
                }
            }
            SpriteKind::BigBall => {
                let (a, b) = (u - 0.5, v - 0.5);
                let d = (a * a + b * b).sqrt() * 2.0;
                if d >= 1.0 {
                    return None;
                }
                // A swirling green core with a bright centre and a darker rim.
                let swirl = 0.5 + 0.5 * (b.atan2(a) * 3.0 + d * 9.0).sin();
                let core = Rgb(235, 255, 235).mix(Rgb(70, 235, 110), (d * 1.5).min(1.0));
                let rim = if d > 0.82 { 0.55 } else { 1.0 };
                Some(core.scale((0.82 + 0.28 * swirl) * rim))
            }
            SpriteKind::Bolt => {
                let d = (u - 0.5).abs() + (v - 0.5).abs();
                if d >= 0.5 {
                    return None;
                }
                Some(Rgb(210, 245, 255).mix(Rgb(70, 170, 255), d * 2.0))
            }
            SpriteKind::Fireball => {
                let (a, b) = (u - 0.5, v - 0.5);
                let d = (a * a + b * b).sqrt() * 2.0;
                // A ragged edge so it reads as flame, not a disc.
                let ragged = 1.0 - 0.14 * (0.5 + 0.5 * (b.atan2(a) * 5.0).sin());
                if d >= ragged {
                    return None;
                }
                Some(Rgb(255, 245, 170).mix(Rgb(235, 90, 15), (d / ragged).powf(0.8)))
            }
            SpriteKind::RaySpark => {
                let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 2.0;
                if d >= 1.0 {
                    return None;
                }
                Some(Rgb(255, 255, 255).mix(Rgb(90, 255, 140), d))
            }
            SpriteKind::Blast => {
                let d = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt() * 2.0;
                if d >= 1.0 {
                    return None;
                }
                // A hot centre fading to an orange ring; the middle is see-through so it reads as a shockwave.
                let ring = (d - 0.75).abs() < 0.16;
                if d < 0.55 {
                    return if ((u * 17.0).floor() as i32 + (v * 17.0).floor() as i32) % 2 == 0 { Some(Rgb(255, 250, 200)) } else { None };
                }
                Some(if ring { Rgb(255, 170, 60) } else { Rgb(220, 70, 20) })
            }
            SpriteKind::AltarRed | SpriteKind::AltarGreen | SpriteKind::AltarBlue => {
                // A pedestal with a floating orb: the orb's colour says which altar it is.
                let c = match self {
                    SpriteKind::AltarRed => Rgb(255, 80, 64),
                    SpriteKind::AltarGreen => Rgb(70, 230, 110),
                    _ => Rgb(96, 156, 255),
                };
                let (a, b) = (u - 0.5, v - 0.30);
                let d = (a * a + b * b).sqrt();
                if d < 0.20 {
                    let hi = ((u - 0.44).powi(2) + (v - 0.24).powi(2)).sqrt();
                    return Some(if hi < 0.05 { Rgb(255, 255, 255) } else { c.scale(0.65 + 0.55 * (1.0 - (d / 0.20) as f32)) });
                }
                // A dithered glow around the orb (the textures have no partial transparency).
                if d < 0.31 && ((u * 22.0).floor() as i32 + (v * 22.0).floor() as i32) % 2 == 0 {
                    return Some(c.scale(0.75));
                }
                let half = if (0.58..0.64).contains(&v) {
                    0.20
                } else if (0.64..0.88).contains(&v) {
                    0.10
                } else if v >= 0.88 {
                    0.25
                } else {
                    return None;
                };
                if (u - 0.5).abs() > half {
                    return None;
                }
                let stone = Rgb(150, 150, 164);
                Some(if u < 0.5 { stone.scale(0.72) } else { stone })
            }
            SpriteKind::Slash => {
                // A crescent: the gap between two circles, brightest at its leading edge.
                let (a, b) = ((u - 0.5) * 2.0, (v - 0.5) * 2.0);
                let outer = (a * a + b * b).sqrt();
                let inner = ((a * 0.9).powi(2) + (b + 0.55).powi(2)).sqrt();
                if outer > 1.0 || inner < 0.95 || b > 0.35 {
                    return None;
                }
                let edge = ((outer - 0.55) / 0.45).clamp(0.0, 1.0) as f32;
                Some(Rgb(255, 255, 255).mix(Rgb(120, 200, 255), edge))
            }
            SpriteKind::Treasure => {
                let a = (u - 0.5).abs();
                let b = (v - 0.5).abs();
                let d = a + b;
                if d >= 0.42 {
                    return None;
                }
                if d > 0.38 {
                    return Some(Rgb(120, 84, 12));
                }
                if d < 0.09 {
                    return Some(Rgb(255, 244, 190));
                }
                let facet = (if u < 0.5 { 0.82 } else { 1.0 }) * (if v < 0.5 { 1.12 } else { 0.86 });
                Some(Rgb::GOLD.scale(facet))
            }
        }
    }
}

impl Rgb {
    /// Blend towards `other` by `t` (0..1). Local helper for sprite glow.
    fn mix(self, other: Rgb, t: f32) -> Rgb {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
        Rgb(m(self.0, other.0), m(self.1, other.1), m(self.2, other.2))
    }
}

/// A baked sprite image (64×64 for the built-in art, any size for art from a `.cspr` file); `None` pixels are
/// transparent. Art from a file may have several frames, which play in a loop (see [`SpriteTexture::animated`]).
pub struct SpriteTexture {
    w: usize,
    h: usize,
    frames: Vec<Vec<Option<Rgb>>>,
    /// How long each frame shows, in ms (same length as `frames`; empty for a still picture).
    ms: Vec<u32>,
    loop_ms: u32,
}

impl SpriteTexture {
    fn still(w: usize, h: usize, px: Vec<Option<Rgb>>) -> SpriteTexture {
        SpriteTexture { w, h, frames: vec![px], ms: Vec::new(), loop_ms: 0 }
    }

    fn frame_px(art: &crate::art::SpriteArt, frame: usize) -> Vec<Option<Rgb>> {
        let f = &art.frames[frame.min(art.frames.len() - 1)];
        f.px.iter().map(|p| p.and_then(|i| art.palette.get(i as usize).copied())).collect()
    }

    /// Turn one frame of a picture made in the Sprite Maker into a still texture.
    /// (Frame numbers past the end use the last frame.)
    pub fn from_art(art: &crate::art::SpriteArt, frame: usize) -> SpriteTexture {
        SpriteTexture::still(art.w, art.h, SpriteTexture::frame_px(art, frame))
    }

    /// A picture's animation: the frames of its `idle` tag if it has one, otherwise all frames, each shown for
    /// its own length, looping. A picture with one frame is just a still texture.
    pub fn animated(art: &crate::art::SpriteArt) -> SpriteTexture {
        let (first, last) = art.tags.iter().find(|t| t.name == ANIM_TAG).map_or((0, art.frames.len() - 1), |t| (t.first, t.last.min(art.frames.len() - 1)));
        if first >= last {
            return SpriteTexture::from_art(art, first);
        }
        let ms: Vec<u32> = (first..=last).map(|i| art.frames[i].ms.max(1)).collect();
        SpriteTexture { w: art.w, h: art.h, frames: (first..=last).map(|i| SpriteTexture::frame_px(art, i)).collect(), loop_ms: ms.iter().sum(), ms }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// How many frames the animation has (1 for a still picture).
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Which frame shows `t_ms` milliseconds into the loop.
    pub fn frame_at(&self, t_ms: f64) -> usize {
        if self.frames.len() < 2 || self.loop_ms == 0 {
            return 0;
        }
        let mut t = t_ms.rem_euclid(self.loop_ms as f64);
        for (i, &d) in self.ms.iter().enumerate() {
            if t < d as f64 {
                return i;
            }
            t -= d as f64;
        }
        self.frames.len() - 1
    }

    /// The colour at `(u, v)` (each 0..1) in the first frame; nearest pixel, so pixel art stays crisp at any size.
    pub fn sample(&self, u: f64, v: f64) -> Option<Rgb> {
        self.sample_frame(u, v, 0)
    }

    /// Like [`sample`](Self::sample), in frame `frame` (see [`frame_at`](Self::frame_at)).
    pub fn sample_frame(&self, u: f64, v: f64, frame: usize) -> Option<Rgb> {
        let x = ((u * self.w as f64) as usize).min(self.w - 1);
        let y = ((v * self.h as f64) as usize).min(self.h - 1);
        self.frames[frame.min(self.frames.len() - 1)][y * self.w + x]
    }
}

/// The tag whose frames play in the game, when a picture has one.
pub const ANIM_TAG: &str = "idle";

/// Where in its loop a sprite is at `clock` seconds. Sprites at different spots start at different points,
/// so a row of identical torches does not flicker in lockstep.
pub fn anim_time_ms(clock: f64, pos: Vec2) -> f64 {
    let phase = ((pos.x * 12.9898 + pos.y * 78.233).sin() * 43758.5453).fract().abs();
    clock * 1000.0 + phase * 1000.0
}

#[cfg(test)]
mod teammate_tests {
    use super::*;

    #[test]
    fn knight_and_archer_have_art_that_differs_from_enemies() {
        let solid = |k: SpriteKind| k.bake().frames[0].iter().filter(|p| p.is_some()).count();
        for k in [SpriteKind::Knight, SpriteKind::Archer] {
            let n = solid(k);
            assert!(n > TEX * TEX / 8 && n < TEX * TEX * 9 / 10, "{k:?} covers {n} texels");
            assert!(!k.is_enemy());
            assert!(k.blocks().is_some());
        }
        assert_ne!(SpriteKind::Knight.bake().frames[0], SpriteKind::Guard.bake().frames[0]);
        if let Ok(p) = std::env::var("SPRITE_SHEET") {
            let kinds = [SpriteKind::Knight, SpriteKind::Archer, SpriteKind::Guard, SpriteKind::Skeleton];
            let (w, h) = (TEX * kinds.len(), TEX);
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            for y in 0..h {
                for k in &kinds {
                    let t = k.bake();
                    for x in 0..TEX {
                        let c = t.frames[0][y * TEX + x].unwrap_or(Rgb(90, 140, 180));
                        out.extend([c.0, c.1, c.2]);
                    }
                }
            }
            std::fs::write(p, out).unwrap();
        }
    }
}
