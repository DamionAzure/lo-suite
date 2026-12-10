//! [`Ctx`]: the handle your game code gets to reach into a running game.
//!
//! It is passed to event hooks (`World::on_event`, `Level::on_event`) and to `Action::Custom`
//! items. It is the *only* way game code touches the engine, so the engine can change underneath.

use crate::color::Rgb;
use crate::game::Game;
use crate::item::Hitscan;
use crate::faction::Faction;
use crate::level::{EnemyKind, KeyColor};
use crate::math::Vec2;
use crate::projectile::Projectile;
use crate::sprite::SpriteKind;

pub struct Ctx<'a> {
    game: &'a mut Game,
}

impl<'a> Ctx<'a> {
    pub(crate) fn new(game: &'a mut Game) -> Self {
        Ctx { game }
    }

    // ---- the player
    pub fn position(&self) -> Vec2 { self.game.position() }
    /// Facing in degrees (0 = east, 90 = south).
    pub fn angle_deg(&self) -> f64 { self.game.angle_deg() }
    pub fn health(&self) -> i32 { self.game.health() }
    pub fn max_health(&self) -> i32 { self.game.max_health() }
    pub fn set_health(&mut self, hp: i32) { self.game.set_health(hp) }
    /// Heal up to the maximum; returns how much was actually restored.
    pub fn heal(&mut self, amount: i32) -> i32 { self.game.heal(amount) }
    pub fn hurt(&mut self, amount: i32) { self.game.hurt(amount) }
    pub fn give_key(&mut self, key: KeyColor) { self.game.give_key(key) }
    pub fn has_key(&self, key: KeyColor) -> bool { self.game.has_key(key) }

    // ---- variables (what `{name}` in HUD templates and `Gauge`s read)
    pub fn var(&self, name: &str) -> Option<&str> { self.game.var(name) }
    /// The variable as a number; missing or unparseable counts as 0, `"inf"` as infinity.
    pub fn var_num(&self, name: &str) -> f64 { self.game.var_num(name) }
    pub fn set_var(&mut self, name: &str, value: impl ToString) { self.game.set_var(name, value) }
    /// `name += delta`, clamped to `0..=max` when `max` is given. Returns the new value.
    pub fn add_var(&mut self, name: &str, delta: f64, max: Option<f64>) -> f64 { self.game.add_var(name, delta, max) }

    // ---- the world
    pub fn level_index(&self) -> usize { self.game.level_index() }
    pub fn selected_slot(&self) -> usize { self.game.selected_hotbar() }
    pub fn say(&mut self, message: impl Into<String>) { self.game.say(message.into(), 2.5) }
    pub fn flash(&mut self, color: Rgb, secs: f64) { self.game.flash(color, secs) }
    pub fn toggle_map(&mut self) { self.game.toggle_map() }
    pub fn finish_level(&mut self) { self.game.finish_level() }
    /// Open the door on tile (x, y), ignoring locks.
    pub fn open_door(&mut self, x: i32, y: i32) -> bool { self.game.open_door_at(x, y) }
    pub fn spawn_enemy(&mut self, kind: EnemyKind, tx: i32, ty: i32) { self.game.spawn_enemy(kind, tx, ty) }
    pub fn enemies_alive(&self) -> usize { self.game.enemies_alive() }
    /// Spawn a unit of any faction (an ally that joins the fight, a boss that bursts in…).
    pub fn spawn_unit(&mut self, faction: Faction, kind: EnemyKind, tx: i32, ty: i32) { self.game.spawn_unit(faction, kind, tx, ty) }

    // ---- height and projectiles
    /// Height of the player's feet above the ground (0.0 on the level floor).
    pub fn player_z(&self) -> f64 { self.game.player_z() }
    /// Is the player standing on something (not in the air)?
    pub fn on_ground(&self) -> bool { self.game.on_ground() }
    /// Fire a projectile from `from` at height `z`, flying along `dir`.
    pub fn spawn_projectile(&mut self, projectile: Projectile, from: Vec2, z: f64, dir: Vec2) {
        self.game.spawn_projectile(projectile, from, z, dir)
    }
    /// How many projectiles are in flight right now.
    pub fn projectiles_in_flight(&self) -> usize { self.game.projectiles_in_flight() }

    // ---- melee, effects and defence
    /// A sword swing in front of the player: damages every hostile within `range` tiles and
    /// `half_angle_deg` of where they face (with a clear line to it), shoves each one back
    /// `knockback` tiles and draws a slash. Returns how many were hit.
    pub fn swing(&mut self, range: f64, half_angle_deg: f64, damage: i32, knockback: f64) -> usize {
        let dir = Vec2::from_angle(self.game.angle_deg().to_radians());
        let at = self.game.position() + dir * (range * 0.55);
        let z = self.game.player_z() + 0.42;
        self.game.burst(SpriteKind::Slash, at, z, range * 0.9, 0.18);
        self.game.damage_in_arc(range, half_angle_deg, damage, knockback)
    }
    /// Like [`swing`](Self::swing) but with no slash: just the damage.
    pub fn damage_in_arc(&mut self, range: f64, half_angle_deg: f64, damage: i32, knockback: f64) -> usize {
        self.game.damage_in_arc(range, half_angle_deg, damage, knockback)
    }
    /// A short-lived effect sprite (`SpriteKind::Blast`, `SpriteKind::Slash`…) at `pos`, `z` above the
    /// floor. It grows towards `scale` and is gone after `secs`.
    pub fn burst(&mut self, kind: SpriteKind, pos: Vec2, z: f64, scale: f64, secs: f64) {
        self.game.burst(kind, pos, z, scale, secs)
    }
    /// Put a new sprite (an altar, a pickup…) into the level at `pos`. Pickups defined with `World::pickup` work as usual.
    pub fn spawn_sprite(&mut self, kind: SpriteKind, pos: Vec2) { self.game.spawn_sprite(kind, pos) }
    /// Remove every standing sprite of `kind` from the level. Returns how many went.
    pub fn remove_sprites(&mut self, kind: SpriteKind) -> usize { self.game.remove_sprites(kind) }
    /// Nothing can hurt the player for `secs` seconds.
    pub fn guard(&mut self, secs: f64) { self.game.guard(secs) }
    pub fn is_rolling(&self) -> bool { self.game.is_rolling() }

    // ---- combat
    /// Fire a [`Hitscan`] along the crosshair. Returns the kind of enemy hit, if any.
    pub fn hitscan(&mut self, shot: &Hitscan) -> Option<EnemyKind> { self.game.hitscan(shot) }
    /// Damage every living enemy within `radius` tiles of `center`. Returns how many were hit.
    pub fn damage_in_radius(&mut self, center: Vec2, radius: f64, damage: i32) -> usize {
        self.game.damage_in_radius(center, radius, damage)
    }
}
