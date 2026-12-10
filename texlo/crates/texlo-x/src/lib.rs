//! texlo-x: finds, starts, supervises and stops **native plugins** (separate processes that connect to the
//! hub like any instance), and describes them for the shell.
pub mod launcher;
pub mod manifest;

pub use manifest::Manifest;
pub use launcher::{
    discover, Discovery, Launcher, LauncherConfig, PluginKind, PluginSpec, PluginStatus, RestartPolicy, State,
};
