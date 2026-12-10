//! # Cstlo
//!
//! A tiny, declarative Wolfenstein 3D-style raycasting engine that renders into your terminal.
//!
//! The shape of a game mirrors how Ratatui apps look: you *describe* things by calling functions,
//! and the engine does the loop.
//!
//! ```text
//! my-game/
//! └── src/
//!     ├── main.rs          // fn main() { cstlo::run(world::world()) }
//!     ├── world.rs         // declares the World: title, player, lighting; `cstlo::levels!();`
//!     └── levels/
//!         ├── 01_hall.rs   // pub fn level() -> Level { Level::new(..).room(..).door(..) }
//!         └── 02_crypt.rs  // every .rs file here is picked up automatically (see `cstlo-build`)
//! ```
//!
//! Plus a two-line `build.rs`: `fn main() { cstlo_build::levels("src/levels"); }`.

pub mod adaptive;
pub mod air;
pub mod art;
pub mod aseprite;
pub mod chickxel;
pub mod color;
pub mod ctx;
pub mod faction;
pub mod font;
pub mod game;
pub mod hud;
pub mod input;
pub mod item;
pub mod jpeg;
pub mod level;
pub mod material;
pub mod math;
pub mod png;
pub mod physics;
pub mod projectile;
pub mod quality;
pub mod raster;
pub mod raycast;
pub mod render;
pub mod rules;
pub mod shape;
pub mod sprite;
pub mod terminal;
pub mod ui;
pub mod waves;
pub mod world;

mod cli;

pub use cli::run;

/// Engine-wide result type (I/O is the only thing that can fail at runtime;
/// level mistakes are reported as `InvalidData` I/O errors with a readable message).
pub type Result<T> = std::io::Result<T>;

/// Declares `mod levels` containing one module per file in your `levels/` folder and
/// `levels::all()`, the list of their `level()`s. Needs `cstlo_build::levels("src/levels")`
/// in your `build.rs`.
#[macro_export]
macro_rules! levels {
    () => {
        pub mod levels {
            include!(concat!(env!("OUT_DIR"), "/cstlo_levels.rs"));
        }
    };
}

/// `use cstlo::prelude::*;` brings in everything a level or world file needs.
pub mod prelude {
    pub use crate::color::Rgb;
    pub use crate::ctx::Ctx;
    pub use crate::input::ViewController;
    pub use crate::item::{Action, Effect, Hitscan, Item, Pickup, Track};
    pub use crate::rules::{EnemyStats, Event, Rules};
    pub use crate::faction::Faction;
    pub use crate::level::{EnemyKind, Facing, KeyColor, Level, Room, Stairs};
    pub use crate::material::Material;
    pub use crate::projectile::{Projectile, ProjectileKind, RayEmitter};
    pub use crate::shape::Shape;
    pub use crate::sprite::{Sprite, SpriteKind};
    pub use crate::waves::{Wave, Waves};
    pub use crate::physics::{Momentum, Physics};
    pub use crate::quality::{Aa, Fog, Quality};
    pub use crate::rules::AllyStyle;
    pub use crate::world::{CameraMode, Dodge, Lighting, PlayerConfig, RasterizerKind, World};
    pub use crate::ui::{
        Anchor, Crosshair, CrosshairStyle, Custom, Gauge, HealthBar, Hotbar, HotbarSlot, Icon, KeyRing, Minimap, Stat, Theme,
        Toast, Ui,
    };
    pub use crate::{run, Result};
}
