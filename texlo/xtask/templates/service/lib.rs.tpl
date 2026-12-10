//! @@NAME@@: a Texlo service plugin.
//!
//! The launcher starts `src/main.rs` in the background. In Texlo, type `@@NAME@@ --use`
//! to open this plugin's prompt, or `@@NAME@@ <command>` to run a single command.
//! Everything interesting lives here so it can be tested without a terminal or a hub.
use anyhow::{bail, Result};
use serde_json::json;
use texlo_core::{client::ClientHandle, plugin::PluginInfo, reg::SetOutcome};

pub const NAME: &str = "@@NAME@@";

const HELP: &str = "@@NAME@@ commands:
  echo <text>   print the text back
  count         bump a counter shared by every Texlo terminal
  help          this list";

/// How Texlo shows this plugin: the prompt while it owns the line, and a welcome banner.
pub fn info() -> PluginInfo {
    PluginInfo {
        name: NAME.into(),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        prompt: format!("{NAME}<"),
        banner: format!("{NAME} is ready. Type 'help'. ('exit' or Esc leaves.)"),
    }
}

/// Handle one command line and return the text to show. Pure apart from `bump`,
/// which is how this plugin touches shared state, so it is easy to test.
/// Add your own commands here.
pub fn handle(line: &str, bump: &dyn Fn() -> Result<u64>) -> String {
    let mut words = line.split_whitespace();
    match words.next() {
        None => String::new(),
        Some("help") => HELP.to_string(),
        Some("echo") => words.collect::<Vec<_>>().join(" "),
        Some("count") => match bump() {
            Ok(n) => format!("count is now {n}"),
            Err(e) => format!("error: {e}"),
        },
        Some(other) => format!("unknown command '{other}'. try: help"),
    }
}

/// A counter kept in Texlo's shared state, so every terminal sees the same number. Everything under
/// `x/@@NAME@@/` is also saved in `<data>/@@NAME@@/` as plain files, so it survives a restart.
/// (State that is only about "right now" belongs under `x/@@NAME@@/live/`: memory only, never saved.)
/// It uses compare-and-swap, so two terminals bumping at once never lose an update.
pub fn bump_shared(h: &ClientHandle) -> Result<u64> {
    let key = format!("x/{NAME}/count");
    for _ in 0..16 {
        let (n, rev) = match h.get_json(&key)? {
            Some((v, rev)) => (v.as_u64().unwrap_or(0), rev),
            None => (0, 0),
        };
        match h.set_json(&key, &json!(n + 1), Some(rev))? {
            SetOutcome::Ok { .. } => return Ok(n + 1),
            SetOutcome::Conflict { .. } => continue, // someone else got there first: retry
        }
    }
    bail!("could not update the counter (too much contention)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_do_what_help_says() {
        let bump = || -> Result<u64> { Ok(7) };
        assert_eq!(handle("echo hi   there", &bump), "hi there");
        assert_eq!(handle("count", &bump), "count is now 7");
        assert!(handle("help", &bump).contains("echo"));
        assert_eq!(handle("   ", &bump), "");
        assert_eq!(handle("nope", &bump), "unknown command 'nope'. try: help");
    }

    #[test]
    fn a_failing_bump_is_reported_not_swallowed() {
        let bump = || -> Result<u64> { bail!("hub is gone") };
        assert_eq!(handle("count", &bump), "error: hub is gone");
    }

    #[test]
    fn the_prompt_names_the_plugin() {
        assert_eq!(info().prompt, "@@NAME@@<");
    }
}
