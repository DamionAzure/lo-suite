//! texlo-core: binary wire protocol, the hub (lives in the parent program) and
//! the client (lives in every TUI instance). Storage comes from texlo-reg.
pub mod bundle;
pub mod client;
pub mod endpoint;
pub mod hub;
pub mod plugin;
pub mod protocol;
pub mod wire;

pub use texlo_reg as reg;
