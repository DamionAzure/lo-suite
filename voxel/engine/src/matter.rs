//! What voxels are made of, as far as breaking, burning and holding back water go. The engine knows a material only
//! by its number; put a [`Stuff`] for it in [`crate::physics::Physics::materials`].

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stuff {
    /// Energy it takes to knock one voxel out (half a mass times speed squared, wood voxels per second).
    pub toughness: f32,
    /// The depth of water, in voxels, it can hold back before it gives way. Only static blocks burst.
    pub holds: f32,
    /// Seconds beside a flame before it catches; 0 means it never burns.
    pub catches: f32,
    /// Seconds it burns before the voxel is gone.
    pub burns: f32,
}

impl Stuff {
    pub const WOOD: Stuff = Stuff { toughness: 150.0, holds: f32::INFINITY, catches: 1.2, burns: 8.0 };
    /// Cloth, thatch and leaves.
    pub const CLOTH: Stuff = Stuff { toughness: 30.0, holds: f32::INFINITY, catches: 0.4, burns: 3.0 };
    pub const STONE: Stuff = Stuff { toughness: 900.0, holds: f32::INFINITY, catches: 0.0, burns: 0.0 };
    pub const IRON: Stuff = Stuff { toughness: 8000.0, holds: f32::INFINITY, catches: 0.0, burns: 0.0 };
    /// Packed earth: a bank that bursts if water stands too deep against it.
    pub const EARTH: Stuff = Stuff { toughness: 250.0, holds: 5.0, catches: 0.0, burns: 0.0 };
}

/// A material nobody has described: as tough as wood, and fireproof, so that nothing burns unless the game says so.
impl Default for Stuff {
    fn default() -> Self { Stuff { catches: 0.0, burns: 0.0, ..Stuff::WOOD } }
}

/// A repeatable pseudo-random number in 0..1.
pub(crate) fn noise(a: i32, b: i32, c: u32) -> f32 {
    let mut h = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32).wrapping_mul(0x85EB_CA77) ^ c.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 13;
    (h % 1000) as f32 / 1000.0
}
