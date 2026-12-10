//! Sprite Maker: the editor behind Cstlo's `.cspr` sprite files.
//!
//! * [`command`]: text commands that transform a picture (`flip-h`, `resize 32x32`, `outline`, …).
//!   The `process` subcommand, the `:` prompt in the editor and tests all go through it.
//! * [`editor`]: the editor's state and behaviour (tools, undo, frames), with no terminal code in it.
//! * [`ui`]: drawing the editor with ratatui, and turning keys and mouse clicks into editor actions.
//!   `ui::draw` takes a plain `ratatui::Frame`, so it can also live inside a Vexlo window.

pub mod command;
pub mod editor;
pub mod ui;
