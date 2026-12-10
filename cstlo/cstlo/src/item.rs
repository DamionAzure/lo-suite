//! Items and pickups: what the hotbar slots *do*, and what happens when you walk over things.
//!
//! The engine has no idea what a "pistol" or a "medkit" is. You describe them:
//!
//! ```ignore
//! World::new("Game")
//!     .item(Item::new("blaster").label("Blaster").icon(Icon::Pistol)
//!         .action(Action::Hitscan(Hitscan::new(55).range(14.0)))
//!         .cooldown(0.35).ammo("cells", 1))
//!     .pickup(SpriteKind::Medkit, Pickup::new().effect(Effect::add_var("medkits", 1.0)).message("+1 medkit"))
//!     .ui(Ui::new().hotbar(Hotbar::new().item("blaster").item("medkit")))
//! ```
//! `Item::pistol()` and `Item::medkit()` are ready-made examples of the same thing.

use crate::color::Rgb;
use crate::ctx::Ctx;
use crate::faction::Faction;
use crate::level::KeyColor;
use crate::projectile::{Projectile, ProjectileKind};
use crate::sprite::SpriteKind;
use crate::ui::Icon;

/// Lock-on for a [`Hitscan`]: the reticle hooks onto the enemy nearest your crosshair that you
/// have a clear line of sight to, and the shot hits it, however small, low or fast it is.
///
/// A lock holds while the enemy stays inside `cone_deg × sticky` of where you look, so a spider
/// scuttling across the screen doesn't slip off. Aim at a different enemy (inside the normal aim
/// cone) to switch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    /// Half-angle (degrees) in which an enemy can be acquired.
    pub cone_deg: f64,
    /// Lock range in tiles; `None` uses the shot's own range.
    pub range: Option<f64>,
    /// An existing lock survives out to `cone_deg × sticky`.
    pub sticky: f64,
}
impl Track {
    pub fn new() -> Self { Track { cone_deg: 22.0, range: None, sticky: 1.5 } }
    pub fn cone_deg(mut self, deg: f64) -> Self { self.cone_deg = deg.clamp(1.0, 80.0); self }
    pub fn range(mut self, tiles: f64) -> Self { self.range = Some(tiles); self }
    pub fn sticky(mut self, factor: f64) -> Self { self.sticky = factor.max(1.0); self }
}
impl Default for Track { fn default() -> Self { Self::new() } }

/// A single instant-hit shot along the line of sight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hitscan {
    /// Lock-on assist. `None` = pure aim: only enemies inside `aim_deg` are hit.
    pub track: Option<Track>,
    pub damage: i32,
    pub range: f64,
    /// Half-angle (degrees) around the crosshair that still counts as a hit.
    pub aim_deg: f64,
    /// Seconds enemies can hear this shot.
    pub noise_secs: f64,
}
impl Hitscan {
    pub fn new(damage: i32) -> Self { Hitscan { track: None, damage, range: 12.0, aim_deg: 10.0, noise_secs: 1.0 } }
    pub fn range(mut self, tiles: f64) -> Self { self.range = tiles; self }
    pub fn aim_deg(mut self, deg: f64) -> Self { self.aim_deg = deg; self }
    pub fn noise(mut self, secs: f64) -> Self { self.noise_secs = secs; self }
    /// Add lock-on: the reticle hooks onto an enemy in line of sight and the shot hits it.
    pub fn track(mut self, track: Track) -> Self { self.track = Some(track); self }
}

/// What using an item does.
#[derive(Clone, Debug)]
pub enum Action {
    /// A passive item: shown in the hotbar, does nothing when used.
    None,
    Hitscan(Hitscan),
    /// Launch a [`Projectile`] from the player along the crosshair (a slow BigBall, a fireball…).
    Projectile(Projectile),
    /// Launch `count` projectiles in a row, `interval` seconds apart, each along wherever the
    /// crosshair points when it leaves (so you can sweep). `spread_deg` fans them out around the
    /// crosshair (0 = all straight). Ammo is spent once per use, not per projectile.
    Volley { projectile: Projectile, count: u32, interval: f64, spread_deg: f64 },
    /// Restore health (refused, without spending anything, at full health).
    Heal(i32),
    /// Open / close / unlock the door in front of you.
    Interact,
    ToggleMap,
    /// Anything else: your function gets a [`Ctx`] to the running game.
    Custom(fn(&mut Ctx)),
}

/// Spend `per_use` of the game variable `var` each time the item is used.
/// `"inf"` as the variable's value means unlimited.
#[derive(Clone, Debug, PartialEq)]
pub struct Ammo {
    pub var: String,
    pub per_use: f64,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub icon: Option<Icon>,
    pub action: Action,
    /// Seconds before anything can be used again.
    pub cooldown: f64,
    pub ammo: Option<Ammo>,
    /// Shown when out of ammo.
    pub empty_message: String,
    /// A game variable that must be above zero to use this item (a weapon you must pick up first).
    pub requires: Option<String>,
    /// Shown after a successful use.
    pub message: Option<String>,
}

impl Item {
    pub fn new(id: impl Into<String>) -> Self {
        let id = id.into();
        Item { label: id.clone(), id, icon: None, action: Action::None, cooldown: 0.25, ammo: None, empty_message: "Out of ammo".into(), requires: None, message: None }
    }
    pub fn label(mut self, label: impl Into<String>) -> Self { self.label = label.into(); self }
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self { self.icon = Some(icon.into()); self }
    pub fn action(mut self, action: Action) -> Self { self.action = action; self }
    pub fn cooldown(mut self, secs: f64) -> Self { self.cooldown = secs.max(0.0); self }
    pub fn ammo(mut self, var: impl Into<String>, per_use: f64) -> Self { self.ammo = Some(Ammo { var: var.into(), per_use }); self }
    pub fn empty_message(mut self, m: impl Into<String>) -> Self { self.empty_message = m.into(); self }
    pub fn message(mut self, m: impl Into<String>) -> Self { self.message = Some(m.into()); self }
    /// Only usable once the variable `var` is above zero (give it with a pickup: `Effect::add_var(var, 1.0)`).
    pub fn requires(mut self, var: impl Into<String>) -> Self { self.requires = Some(var.into()); self }

    /// A ready-made hitscan sidearm with unlimited ammo.
    pub fn pistol() -> Self {
        Item::new("pistol").label("Pistol").icon(Icon::Pistol).action(Action::Hitscan(Hitscan::new(40).track(Track::new()))).cooldown(0.28)
    }

    /// A ready-made BFG: launches a slow [`ProjectileKind::BigBall`] that sprays DamageRays at
    /// everything hostile it can see. Spends 10 of the `cells` variable per shot.
    pub fn bfg() -> Self {
        Item::new("bfg")
            .label("BFG")
            .icon(SpriteKind::BigBall)
            .action(Action::Projectile(Projectile::new(ProjectileKind::BigBall, Faction::Origin)))
            .cooldown(2.0)
            .ammo("cells", 10.0)
            .empty_message("Not enough cells")
    }

    /// A ready-made fire wand: three fireballs per use, a little fanned out. Spends 2 `cells`.
    pub fn fire_wand() -> Self {
        Item::new("wand")
            .label("Fire Wand")
            .icon(SpriteKind::Fireball)
            .action(Action::Volley { projectile: Projectile::new(ProjectileKind::Fireball, Faction::Origin), count: 3, interval: 0.14, spread_deg: 4.0 })
            .cooldown(0.9)
            .ammo("cells", 2.0)
            .empty_message("Not enough cells")
    }

    /// A ready-made healing item that spends the `medkits` variable.
    pub fn medkit() -> Self {
        Item::new("medkit")
            .label("Medkit")
            .icon(SpriteKind::Medkit)
            .action(Action::Heal(35))
            .cooldown(0.6)
            .ammo("medkits", 1.0)
            .empty_message("No medkits")
            .message("Used a medkit")
    }
}

/// One thing a pickup does when collected.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Heal; not applicable (so the pickup stays) at full health.
    Heal(i32),
    GiveKey(KeyColor),
    /// `name += amount`, clamped to `max` when given.
    AddVar { name: String, amount: f64, max: Option<f64> },
    /// Counts toward the level's treasure total.
    CollectTreasure,
    /// Ends the level (this is what the exit does).
    FinishLevel,
}
impl Effect {
    pub fn add_var(name: impl Into<String>, amount: f64) -> Self {
        Effect::AddVar { name: name.into(), amount, max: None }
    }
    pub fn add_var_max(name: impl Into<String>, amount: f64, max: f64) -> Self {
        Effect::AddVar { name: name.into(), amount, max: Some(max) }
    }
}

/// What a sprite does when the player walks into it. Registered per [`SpriteKind`].
#[derive(Clone, Debug)]
pub struct Pickup {
    pub effects: Vec<Effect>,
    /// Template (`{treasure}`, `{room}`…) shown after pickup.
    pub message: Option<String>,
    pub flash: Option<Rgb>,
    pub radius: f64,
    /// Disappear once collected (the exit stays).
    pub consume: bool,
}
impl Pickup {
    pub fn new() -> Self { Pickup { effects: Vec::new(), message: None, flash: None, radius: 0.55, consume: true } }
    pub fn effect(mut self, e: Effect) -> Self { self.effects.push(e); self }
    pub fn message(mut self, m: impl Into<String>) -> Self { self.message = Some(m.into()); self }
    pub fn flash(mut self, c: Rgb) -> Self { self.flash = Some(c); self }
    pub fn radius(mut self, r: f64) -> Self { self.radius = r; self }
    /// Stay in the world after being touched.
    pub fn keep(mut self) -> Self { self.consume = false; self }
}
impl Default for Pickup { fn default() -> Self { Self::new() } }

/// The built-in pickups every `World` starts with (override any with `World::pickup`).
pub fn default_pickups() -> Vec<(SpriteKind, Pickup)> {
    vec![
        (SpriteKind::Treasure, Pickup::new().effect(Effect::CollectTreasure).message("Treasure {treasure}/{treasure_total} in the {room}").flash(Rgb(255, 214, 90))),
        (SpriteKind::Medkit, Pickup::new().effect(Effect::Heal(35)).message("Medkit +35 HP").flash(Rgb(70, 220, 110))),
        (SpriteKind::GoldKey, Pickup::new().effect(Effect::GiveKey(KeyColor::Gold)).message("Picked up the gold key").flash(Rgb(255, 255, 255))),
        (SpriteKind::SilverKey, Pickup::new().effect(Effect::GiveKey(KeyColor::Silver)).message("Picked up the silver key").flash(Rgb(255, 255, 255))),
        (SpriteKind::Exit, Pickup::new().effect(Effect::FinishLevel).radius(0.6).keep()),
    ]
}
