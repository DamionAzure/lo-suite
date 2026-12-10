//! Tunable game rules, enemy stats and the event stream. Plain data: none of it knows about
//! the `Game`, so a game declares all of this in `world.rs` and the engine just applies it.

use crate::ctx::Ctx;
use crate::level::EnemyKind;
use crate::sprite::SpriteKind;

/// A function the engine calls when something happens. See [`Event`].
pub type EventHook = fn(&mut Ctx, &Event);

/// Things that happen during play. Register a hook with `World::on_event` (for the whole game)
/// or `Level::on_event` (for one level) and react with the [`Ctx`] you are handed.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    LevelStarted { index: usize },
    LevelFinished { index: usize },
    /// A hotbar item (see `Item`) was used successfully.
    ItemUsed { id: String },
    PickedUp { kind: SpriteKind },
    EnemyKilled { kind: EnemyKind },
    /// One of your allies was killed.
    AllyKilled { kind: EnemyKind },
    /// The player jumped.
    Jumped,
    PlayerHurt { amount: i32 },
    PlayerDied,
    DoorOpened { x: i32, y: i32 },
    /// A wave of enemies began (1-based).
    WaveStarted { number: u32 },
    WaveCleared { number: u32 },
    /// The last wave of a non-endless list was beaten.
    AllWavesCleared,
    /// Once per simulation step while the game is being played, with the seconds it covered.
    /// Use it for timers: regenerating a resource, a combo window…
    Tick { dt: f64 },
    /// The player started a dodge roll (see `PlayerConfig::dodge`).
    Dodged,
}

/// Global numbers that used to be buried in the engine.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub max_health: i32,
    /// Fraction of a door per second.
    pub door_speed: f64,
    /// Seconds a door stays open before closing.
    pub door_hold: f64,
    /// A level with no `.exit(..)` ends when all its treasure is collected.
    pub finish_on_all_treasure: bool,
}

impl Rules {
    pub fn new() -> Self {
        Rules { max_health: 100, door_speed: 1.8, door_hold: 4.0, finish_on_all_treasure: true }
    }
    pub fn max_health(mut self, hp: i32) -> Self { self.max_health = hp.max(1); self }
    pub fn door_speed(mut self, v: f64) -> Self { self.door_speed = v.max(0.1); self }
    pub fn door_hold(mut self, secs: f64) -> Self { self.door_hold = secs.max(0.0); self }
    pub fn finish_on_all_treasure(mut self, on: bool) -> Self { self.finish_on_all_treasure = on; self }
}
impl Default for Rules { fn default() -> Self { Self::new() } }

/// How a teammate fights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AllyStyle {
    /// Closes in and trades blows (drawn as a knight).
    Fighter,
    /// Stops at range and shoots bolts, backing off when pressed (drawn as an archer).
    Archer,
}

/// How an enemy kind behaves. Override per kind with `World::enemy_stats`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnemyStats {
    pub health: i32,
    /// Tiles per second.
    pub speed: f64,
    /// Sight range in tiles (it hears you from half of this, without needing to see you).
    pub aggro: f64,
    pub attack_range: f64,
    pub damage: i32,
    /// Seconds between attacks.
    pub attack_cooldown: f64,
}

impl EnemyStats {
    /// The built-in tuning of each kind.
    pub fn defaults(kind: EnemyKind) -> Self {
        let (health, speed, aggro, attack_range, damage, attack_cooldown) = match kind {
            EnemyKind::Skeleton => (80, 1.35, 9.0, 0.85, 12, 0.9),
            EnemyKind::Guard => (120, 0.85, 7.0, 0.85, 18, 1.15),
            EnemyKind::Wraith => (60, 1.75, 11.0, 1.35, 9, 0.8),
            EnemyKind::Spider => (45, 2.1, 6.0, 0.85, 7, 0.55),
        };
        EnemyStats { health, speed, aggro, attack_range, damage, attack_cooldown }
    }
    pub fn health(mut self, v: i32) -> Self { self.health = v.max(1); self }
    pub fn speed(mut self, v: f64) -> Self { self.speed = v.max(0.0); self }
    pub fn aggro(mut self, v: f64) -> Self { self.aggro = v.max(0.0); self }
    pub fn attack_range(mut self, v: f64) -> Self { self.attack_range = v.max(0.1); self }
    pub fn damage(mut self, v: i32) -> Self { self.damage = v.max(0); self }
    pub fn attack_cooldown(mut self, v: f64) -> Self { self.attack_cooldown = v.max(0.05); self }
}
