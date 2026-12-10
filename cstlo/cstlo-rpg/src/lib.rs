//! LANTERN QUAY: a small original RPG in the spirit of the late-90s painted-backdrop console games:
//! a walkable harbour town, a road with wandering monsters, and active-time-battle (ATB) combat.
//! Everything (art, maps, story) is original and drawn in code.
//!
//! The game is plain logic: feed [`Input`] to [`Game::step`], draw the world with [`Game::render`]
//! into a framebuffer and the text windows from [`Game::ui`] on top (any front end can do that).

pub mod battle;
pub mod data;
pub mod art;
pub mod draw;
pub mod game;
pub mod map;
pub mod paint;
pub mod ui;

pub use game::{Game, Input, Scene};
pub use ui::UiItem;

/// Size of the picture the game renders, in its own pixels. Windows and text use the same units.
pub const VIEW_W: usize = 480;
pub const VIEW_H: usize = 272;
/// Pixels per map tile.
pub const TILE: i32 = 16;
