//! Desktop widgets: small see-through, always-on-top windows that show the time and a calendar, run a pomodoro
//! or countdown timer, play the built-in music, and show CPU and memory use. They share the look, dragging, tray icon, saved position and
//! start-at-login handling in `frame`, and tell the companion pets about timer events over `vexlo::bus`.
//!
//! Everything that is decided (calendar maths, the timer's phases, parsing `/proc`) is plain code with tests; the
//! windows themselves have only been run headlessly (see the README).
pub mod case;
pub mod case_art;
pub mod clock;
pub mod dialog;
pub mod frame;
mod menu;
pub mod meters;
pub mod music;
pub mod playlist;
pub mod sound;
pub mod timer;

pub use frame::{Body, WidgetApp, config};
