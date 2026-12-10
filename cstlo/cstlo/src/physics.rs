//! Physics: momentum, knockback, unit separation and ballistic projectiles.
//!
//! Everything here is **opt-in**: `Physics::new()` changes nothing, so existing games keep their feel.
//! The pure maths lives here (and is unit-tested without a game running); [`Game`](crate::game::Game)
//! applies it on its fixed 120 Hz tick, so the results do not depend on the frame rate.
//!
//! ```
//! use cstlo::prelude::*;
//! let world = World::new("Arena").physics(
//!     Physics::new()
//!         .momentum(Momentum::new())      // accelerate and slide instead of starting and stopping dead
//!         .knockback(1.0)                  // hits shove people; heavy things barely move
//!         .separation(true),               // units push each other apart instead of stacking
//! );
//! // A lobbed grenade: arcs, bounces twice off floor and walls, then goes off when its fuse ends.
//! let grenade = Projectile::new(ProjectileKind::Fireball, Faction::Origin)
//!     .gravity(9.8).lob(3.0).bounces(2).splash(2.0, 60).life(2.5);
//! ```

use crate::math::Vec2;

/// How the player's movement builds up and dies away.
///
/// Without it (the default) the player moves at full speed the instant a key goes down and stops the
/// instant it comes up. With it, velocity chases the wanted velocity at `accel` tiles/s², and drops
/// toward zero at `friction` tiles/s² when no key is held; in the air only `air_control` of that applies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Momentum {
    pub accel: f64,
    pub friction: f64,
    pub air_control: f64,
}

impl Momentum {
    /// Snappy but not instant: full speed in about an eighth of a second, a short slide to a stop.
    pub fn new() -> Self {
        Momentum { accel: 32.0, friction: 22.0, air_control: 0.35 }
    }

    /// Slippery (ice, low gravity, a heavy mech): slow to start, slow to stop.
    pub fn heavy() -> Self {
        Momentum { accel: 9.0, friction: 5.0, air_control: 0.2 }
    }

    pub fn accel(mut self, a: f64) -> Self {
        self.accel = a.max(0.1);
        self
    }
    pub fn friction(mut self, f: f64) -> Self {
        self.friction = f.max(0.1);
        self
    }
    /// Fraction of ground acceleration available while airborne (0 = none, 1 = full).
    pub fn air_control(mut self, a: f64) -> Self {
        self.air_control = a.clamp(0.0, 1.0);
        self
    }

    /// One step: move `vel` toward `target` (the velocity the player is asking for). The speed
    /// change per step is capped, never overshoots, and is independent of how `dt` is sliced
    /// for any `dt` small enough to matter.
    pub fn step(&self, vel: Vec2, target: Vec2, dt: f64, grounded: bool) -> Vec2 {
        let asking = target.len() > 1e-6;
        let rate = if asking { self.accel } else { self.friction } * if grounded { 1.0 } else { self.air_control };
        let delta = target - vel;
        let dist = delta.len();
        let max = rate * dt;
        if dist <= max {
            target
        } else {
            vel + delta * (max / dist)
        }
    }
}

impl Default for Momentum {
    fn default() -> Self {
        Self::new()
    }
}

/// The physics options of a world. `Physics::new()` is everything off.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Physics {
    pub momentum: Option<Momentum>,
    /// Knockback strength: 0 = off, 1 = a 25-damage hit on a Skeleton sends it off at about 3 tiles/s.
    pub knockback: f64,
    /// Living units push each other apart so they never share a spot.
    pub separation: bool,
}

impl Physics {
    pub fn new() -> Self {
        Physics { momentum: None, knockback: 0.0, separation: false }
    }
    pub fn momentum(mut self, m: Momentum) -> Self {
        self.momentum = Some(m);
        self
    }
    pub fn knockback(mut self, strength: f64) -> Self {
        self.knockback = strength.max(0.0);
        self
    }
    pub fn separation(mut self, on: bool) -> Self {
        self.separation = on;
        self
    }
}

/// How fast a hit of `damage` sends something of `mass` flying (tiles/s). Grows with the square
/// root of the damage (a 4x harder hit is twice as fast, not four), falls with mass, and is
/// capped so nothing is ever flung across the map.
pub fn knock_speed(strength: f64, damage: i32, mass: f64) -> f64 {
    if strength <= 0.0 || damage <= 0 {
        return 0.0;
    }
    (strength * 0.6 * (damage as f64).sqrt() / mass.max(0.25)).min(7.0)
}

/// How heavy a unit is for knockback purposes: more health, more mass. A Skeleton (80 health) is
/// 1.0, a Spider (45) about half that, a boss (4x health) 4.0.
pub fn mass_of(max_health: i32) -> f64 {
    (max_health as f64 / 80.0).clamp(0.4, 8.0)
}

/// Fraction of its speed a knocked-back body keeps after `dt` (exponential drag).
pub fn drag(dt: f64) -> f64 {
    (-KNOCK_DRAG * dt).exp()
}

/// How quickly knockback dies away (per second): a shove lasts a third of a second or so.
pub const KNOCK_DRAG: f64 = 7.0;

/// The push that separates two circles of radii `ra` and `rb` centred `a` and `b`. Returns the
/// displacement to give `a` (give `b` the opposite); zero when they are not overlapping. Exactly
/// coincident circles are pushed apart along `fallback`.
pub fn separation_push(a: Vec2, b: Vec2, ra: f64, rb: f64, fallback: Vec2) -> Vec2 {
    let d = a - b;
    let dist = d.len();
    let min = ra + rb;
    if dist >= min {
        return Vec2::new(0.0, 0.0);
    }
    let dir = if dist > 1e-6 { d * (1.0 / dist) } else { fallback };
    dir * ((min - dist) * 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn momentum_accelerates_toward_the_wanted_velocity_without_overshooting() {
        let m = Momentum::new().accel(20.0);
        let mut vel = v(0.0, 0.0);
        let mut last = 0.0;
        for _ in 0..240 {
            vel = m.step(vel, v(4.0, 0.0), 1.0 / 120.0, true);
            assert!(vel.x >= last && vel.x <= 4.0 + 1e-12, "monotonic, never above the target");
            last = vel.x;
        }
        assert_eq!(vel, v(4.0, 0.0));
        // 4 tiles/s at 20 tiles/s² takes 0.2 s: after 0.1 s it is at half speed.
        let mut vel = v(0.0, 0.0);
        for _ in 0..12 {
            vel = m.step(vel, v(4.0, 0.0), 1.0 / 120.0, true);
        }
        assert!((vel.x - 2.0).abs() < 1e-9, "{vel:?}");
    }

    #[test]
    fn friction_brings_you_to_rest_and_stops_exactly_at_zero() {
        let m = Momentum::new().friction(10.0);
        let mut vel = v(3.0, -3.0);
        for _ in 0..60 {
            vel = m.step(vel, v(0.0, 0.0), 1.0 / 120.0, true);
        }
        assert_eq!(vel, v(0.0, 0.0), "no endless creep");
    }

    #[test]
    fn steering_in_the_air_is_weaker() {
        let m = Momentum::new().accel(30.0).air_control(0.25);
        let ground = m.step(v(0.0, 0.0), v(5.0, 0.0), 0.01, true);
        let air = m.step(v(0.0, 0.0), v(5.0, 0.0), 0.01, false);
        assert!((air.x - ground.x * 0.25).abs() < 1e-12);
    }

    #[test]
    fn reversing_direction_takes_longer_than_starting() {
        let m = Momentum::new().accel(20.0);
        let mut vel = v(4.0, 0.0);
        let mut ticks = 0;
        while vel.x > -4.0 + 1e-9 {
            vel = m.step(vel, v(-4.0, 0.0), 1.0 / 120.0, true);
            ticks += 1;
        }
        assert_eq!(ticks, 48, "a 8 tiles/s swing at 20 tiles/s² is 0.4 s");
    }

    #[test]
    fn knockback_scales_with_damage_and_mass_and_is_capped() {
        assert_eq!(knock_speed(0.0, 50, 1.0), 0.0);
        assert_eq!(knock_speed(1.0, 0, 1.0), 0.0);
        let light = knock_speed(1.0, 25, 1.0);
        assert!((light - 3.0).abs() < 1e-9, "{light}");
        assert!((knock_speed(1.0, 100, 1.0) - 2.0 * light).abs() < 1e-9, "4x the damage is 2x the speed");
        assert!((knock_speed(1.0, 25, 4.0) - light / 4.0).abs() < 1e-9, "four times the mass, a quarter the speed");
        assert_eq!(knock_speed(10.0, 10_000, 0.5), 7.0, "capped");
        assert_eq!(mass_of(80), 1.0);
        assert_eq!(mass_of(320), 4.0, "a boss is four times as heavy");
        assert_eq!(mass_of(1), 0.4, "floor");
    }

    #[test]
    fn knockback_drag_is_frame_rate_independent() {
        let one = drag(0.1);
        let ten: f64 = (0..10).map(|_| drag(0.01)).product();
        assert!((one - ten).abs() < 1e-12);
        assert!(drag(0.4) < 0.07, "mostly gone after 0.4 s");
    }

    #[test]
    fn overlapping_circles_are_pushed_apart_equally_and_separate_ones_left_alone() {
        let p = separation_push(v(1.0, 0.0), v(0.8, 0.0), 0.22, 0.22, v(1.0, 0.0));
        assert!((p.x - 0.12).abs() < 1e-12 && p.y == 0.0, "{p:?}");
        assert_eq!(separation_push(v(0.0, 0.0), v(1.0, 0.0), 0.22, 0.22, v(1.0, 0.0)), v(0.0, 0.0));
        let same = separation_push(v(2.0, 2.0), v(2.0, 2.0), 0.2, 0.2, v(0.0, 1.0));
        assert_eq!(same, v(0.0, 0.2), "coincident: along the fallback");
    }
}
