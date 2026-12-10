//! Projectiles: things that fly through the level and hurt the other side.
//!
//! A [`Projectile`] is a *description* (what kind, whose, how fast, how hard); the game turns it
//! into a flying thing when somebody fires it. Kind and faction are independent, so any
//! combination works: an `Origin` BigBall is the player's BFG, an `Ally` Bolt is a friendly
//! sniper, a `Boss` Fireball is a boss attack, and so on.
//!
//! ```ignore
//! // The player's secondary weapon (key B): a slow ball of death.
//! PlayerConfig::new().secondary(Projectile::new(ProjectileKind::BigBall, Faction::Origin))
//!
//! // Tweak a built-in: a faster BigBall that sprays rays further.
//! Projectile::new(ProjectileKind::BigBall, Faction::Origin)
//!     .speed(4.5)
//!     .rays(RayEmitter::new().range(12.0).damage(20))
//!
//! // Fire anything from game code:
//! game.spawn_projectile(Projectile::new(ProjectileKind::Fireball, Faction::Boss), from, 0.4, dir);
//! ```
//!
//! **DamageRays.** A projectile with a [`RayEmitter`] (the BigBall has one) periodically fires a
//! DamageRay from where it is to every hostile it can see within range, and fires a bigger volley
//! when it detonates. Rays are instant: whoever they connect with takes the damage that frame. They
//! stay visible for a moment as a line of sparks.

use crate::faction::Faction;

/// Built-in projectile types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProjectileKind {
    /// Small and quick, no splash.
    Bolt,
    /// Medium speed, explodes with splash damage.
    Fireball,
    /// BFG-style: big, slow, devastating on contact, and it sprays DamageRays at everything
    /// hostile in its line of sight while it travels and when it goes off.
    BigBall,
}

/// Makes a projectile fire DamageRays at hostiles in its line of sight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayEmitter {
    /// Seconds between volleys while the projectile flies.
    pub interval: f64,
    /// How far (tiles) a ray can reach.
    pub range: f64,
    /// Damage of each in-flight ray.
    pub damage: i32,
    /// Damage of each ray in the final volley when the projectile detonates.
    pub burst_damage: i32,
    /// Sticky rays: instead of a one-off line per volley, each ray *attaches* to a hostile it can
    /// see and stays on it (following it as it moves), burning it for `tether_dps` damage per
    /// second until it dies, gets further than `range × 1.25`, or stays out of sight for half a second.
    pub stick: bool,
    /// Damage per second dealt through each attached ray (sticky rays only).
    pub tether_dps: f64,
    /// How many hostiles one projectile can hold on to at once (at most [`MAX_TETHERS`]).
    pub max_tethers: usize,
}

/// Most rays one projectile can have attached at a time.
pub const MAX_TETHERS: usize = 6;

impl RayEmitter {
    pub fn new() -> Self {
        RayEmitter { interval: 0.28, range: 9.0, damage: 14, burst_damage: 60, stick: true, tether_dps: 45.0, max_tethers: 4 }
    }
    /// Sticky (default) or old-style one-off rays.
    pub fn stick(mut self, on: bool) -> Self {
        self.stick = on;
        self
    }
    pub fn tether_dps(mut self, dps: f64) -> Self {
        self.tether_dps = dps.max(0.0);
        self
    }
    pub fn max_tethers(mut self, n: usize) -> Self {
        self.max_tethers = n.clamp(1, MAX_TETHERS);
        self
    }
    pub fn interval(mut self, seconds: f64) -> Self {
        self.interval = seconds.max(0.02);
        self
    }
    pub fn range(mut self, tiles: f64) -> Self {
        self.range = tiles.max(0.0);
        self
    }
    pub fn damage(mut self, damage: i32) -> Self {
        self.damage = damage;
        self
    }
    pub fn burst_damage(mut self, damage: i32) -> Self {
        self.burst_damage = damage;
        self
    }
}

impl Default for RayEmitter {
    fn default() -> Self {
        Self::new()
    }
}

/// What a projectile is and how it behaves. Start from [`Projectile::new`] and adjust.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projectile {
    pub kind: ProjectileKind,
    pub faction: Faction,
    /// Tiles per second.
    pub speed: f64,
    /// Hit radius in tiles: it connects when this close to a hostile.
    pub radius: f64,
    /// Damage of a direct hit.
    pub damage: i32,
    /// Everything hostile within this many tiles of the detonation takes up to `splash_damage`
    /// (less with distance). `0.0` = no splash.
    pub splash_radius: f64,
    pub splash_damage: i32,
    /// Seconds in the air before it fizzles out (or detonates, if it has splash or rays).
    pub life: f64,
    pub rays: Option<RayEmitter>,
    /// Seconds before a weapon can launch another one.
    pub cooldown: f64,
    /// Downward acceleration in tiles/s²: `0.0` (the default) flies dead straight at a fixed height.
    pub gravity: f64,
    /// Upward speed it is launched with (tiles/s); with `gravity` this makes a lobbed arc.
    pub lob: f64,
    /// Floor and wall hits it survives (bouncing) before it goes off.
    pub bounces: u8,
    /// Fraction of speed kept in each bounce.
    pub restitution: f64,
}

impl Projectile {
    /// The standard version of `kind`, owned by `faction`.
    pub fn new(kind: ProjectileKind, faction: Faction) -> Self {
        let base = Projectile {
            kind,
            faction,
            speed: 8.0,
            radius: 0.15,
            damage: 20,
            splash_radius: 0.0,
            splash_damage: 0,
            life: 3.0,
            rays: None,
            cooldown: 0.6,
            gravity: 0.0,
            lob: 0.0,
            bounces: 0,
            restitution: 0.55,
        };
        match kind {
            ProjectileKind::Bolt => Projectile { speed: 13.0, radius: 0.10, damage: 25, life: 1.6, cooldown: 0.5, ..base },
            ProjectileKind::Fireball => Projectile {
                speed: 6.0,
                radius: 0.18,
                damage: 30,
                splash_radius: 1.4,
                splash_damage: 22,
                life: 4.0,
                cooldown: 1.2,
                ..base
            },
            ProjectileKind::BigBall => Projectile {
                speed: 2.8,
                radius: 0.32,
                damage: 220,
                splash_radius: 3.0,
                splash_damage: 90,
                life: 9.0,
                rays: Some(RayEmitter::new()),
                cooldown: 2.0,
                ..base
            },
        }
    }

    pub fn faction(mut self, faction: Faction) -> Self {
        self.faction = faction;
        self
    }
    pub fn speed(mut self, tiles_per_sec: f64) -> Self {
        self.speed = tiles_per_sec.max(0.0);
        self
    }
    pub fn radius(mut self, tiles: f64) -> Self {
        self.radius = tiles.max(0.01);
        self
    }
    pub fn damage(mut self, damage: i32) -> Self {
        self.damage = damage;
        self
    }
    pub fn splash(mut self, radius: f64, damage: i32) -> Self {
        self.splash_radius = radius.max(0.0);
        self.splash_damage = damage;
        self
    }
    pub fn life(mut self, seconds: f64) -> Self {
        self.life = seconds.max(0.05);
        self
    }
    /// Give it (or replace) a DamageRay emitter.
    pub fn rays(mut self, emitter: RayEmitter) -> Self {
        self.rays = Some(emitter);
        self
    }
    /// Take the DamageRays away.
    pub fn no_rays(mut self) -> Self {
        self.rays = None;
        self
    }
    pub fn cooldown(mut self, seconds: f64) -> Self {
        self.cooldown = seconds.max(0.0);
        self
    }
    /// Make it fall: tiles/s² downward (9.8 is Earth-ish at 1 tile = 1 m). Pair with [`lob`](Self::lob).
    pub fn gravity(mut self, g: f64) -> Self {
        self.gravity = g.max(0.0);
        self
    }
    /// Launch it upward at this speed (tiles/s) so it arcs.
    pub fn lob(mut self, up: f64) -> Self {
        self.lob = up;
        self
    }
    /// Let it bounce off floors, ceilings and walls this many times before it detonates.
    pub fn bounces(mut self, n: u8) -> Self {
        self.bounces = n;
        self
    }
    /// How much speed each bounce keeps (0 = dead stop, 1 = perfectly elastic).
    pub fn restitution(mut self, e: f64) -> Self {
        self.restitution = e.clamp(0.0, 1.0);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_big_ball_has_rays_by_default_and_it_is_the_slowest() {
        let f = Faction::Origin;
        let all = [ProjectileKind::Bolt, ProjectileKind::Fireball, ProjectileKind::BigBall].map(|k| Projectile::new(k, f));
        assert_eq!(all.iter().filter(|p| p.rays.is_some()).count(), 1);
        assert!(all[2].rays.is_some());
        assert!(all[2].speed < all[1].speed && all[1].speed < all[0].speed);
        assert!(all[2].damage > all[1].damage);
    }

    #[test]
    fn builders_adjust_and_faction_is_independent_of_kind() {
        let p = Projectile::new(ProjectileKind::BigBall, Faction::Boss).speed(4.0).no_rays().faction(Faction::Ally);
        assert_eq!((p.speed, p.faction, p.rays), (4.0, Faction::Ally, None));
        let q = Projectile::new(ProjectileKind::Bolt, Faction::Ally).rays(RayEmitter::new().range(3.0).damage(5));
        assert_eq!(q.rays.map(|r| (r.range, r.damage)), Some((3.0, 5)));
    }
}
