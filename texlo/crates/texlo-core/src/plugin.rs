//! The convention native plugins and the Texlo shell use to talk, built on
//! plain state keys (no extra protocol):
//!
//! ```text
//! x/<name>/live/info            plugin -> everyone   {name, version, prompt, banner}
//! x/<name>/live/cmd/<session>   shell  -> plugin     {"id": N, "line": "ping web"}
//! x/<name>/live/out/<session>   plugin -> shell      {"id": N, "text": "..."}
//! texlo/plugins                 index of announced plugin names (JSON array)
//! ```
//! Everything under `x/<name>/live/` (and anything outside `x/`) lives in memory only: it is
//! about who is running *now* and never survives a restart. A plugin's own saved state goes
//! elsewhere under `x/<name>/` and is written to `<data>/<name>/...` as plain files.
//! A plugin calls [`announce`] once at startup; that is how `networkspace --use`
//! knows the plugin exists and what its prompt looks like.
use crate::client::ClientHandle;
use crate::protocol::{ClientMsg, Payload, ServerMsg};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texlo_reg::SetOutcome;

pub const PLUGINS_INDEX: &str = "texlo/plugins";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginInfo {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    /// Shown while the plugin owns the prompt, e.g. `networkspace<`.
    pub prompt: String,
    /// Printed once when the user enters the plugin with `--use`.
    #[serde(default)]
    pub banner: String,
}

pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}
pub fn info_key(name: &str) -> String {
    format!("x/{name}/live/info")
}
pub fn cmd_prefix(name: &str) -> String {
    format!("x/{name}/live/cmd/")
}
pub fn cmd_key(name: &str, session: &str) -> String {
    format!("x/{name}/live/cmd/{session}")
}
pub fn out_key(name: &str, session: &str) -> String {
    format!("x/{name}/live/out/{session}")
}

/// Plugin side: publish `info` and add the plugin to the shared index.
pub fn announce(h: &ClientHandle, info: &PluginInfo) -> Result<()> {
    if !is_valid_name(&info.name) {
        bail!("invalid plugin name {:?}", info.name);
    }
    h.set(&info_key(&info.name), Payload::json(&serde_json::to_value(info)?), None)?;
    for _ in 0..16 {
        let (mut names, rev): (Vec<String>, u64) = match h.get(PLUGINS_INDEX)? {
            Some(e) => (serde_json::from_slice(&e.value)?, e.rev),
            None => (vec![], 0),
        };
        if names.contains(&info.name) {
            return Ok(());
        }
        names.push(info.name.clone());
        names.sort();
        match h.set(PLUGINS_INDEX, Payload::json(&serde_json::to_value(&names)?), Some(rev))? {
            SetOutcome::Ok { .. } => return Ok(()),
            SetOutcome::Conflict { .. } => continue, // someone else registered; retry
        }
    }
    Err(anyhow!("could not register plugin (index contention)"))
}

/// Shell side: what does plugin `name` look like? `None` if it never announced.
pub fn lookup(h: &ClientHandle, name: &str) -> Result<Option<PluginInfo>> {
    if !is_valid_name(name) {
        return Ok(None);
    }
    Ok(match h.get(&info_key(name))? {
        Some(e) => Some(serde_json::from_slice(&e.value)?),
        None => None,
    })
}

pub fn list(h: &ClientHandle) -> Result<Vec<PluginInfo>> {
    let names: Vec<String> = match h.get(PLUGINS_INDEX)? {
        Some(e) => serde_json::from_slice(&e.value)?,
        None => vec![],
    };
    let mut out = vec![];
    for n in names {
        if let Some(i) = lookup(h, &n)? {
            out.push(i);
        }
    }
    Ok(out)
}

/// Shell side, non-blocking: queue a command for the plugin.
pub fn send_command(h: &ClientHandle, name: &str, session: &str, id: u64, line: &str) -> Result<()> {
    h.send(ClientMsg::Set {
        key: cmd_key(name, session),
        value: Payload::json(&json!({"id": id, "line": line})),
        expected_rev: None,
        req: 0,
    })
}

/// Plugin side: is this push a command for me? Returns (session, id, line).
pub fn parse_command(msg: &ServerMsg, plugin: &str) -> Option<(String, u64, String)> {
    let ServerMsg::Changed { key, value, .. } = msg else { return None };
    let session = key.strip_prefix(&cmd_prefix(plugin))?.to_string();
    let v = value.as_json()?;
    Some((session, v["id"].as_u64().unwrap_or(0), v["line"].as_str().unwrap_or("").to_string()))
}

/// Plugin side: answer a command.
pub fn reply(h: &ClientHandle, name: &str, session: &str, id: u64, text: &str) -> Result<()> {
    h.set_json(&out_key(name, session), &json!({"id": id, "text": text}), None)?;
    Ok(())
}

/// Shell side: is this push a reply to my session? Returns (plugin, id, text).
pub fn parse_reply(msg: &ServerMsg, session: &str) -> Option<(String, u64, String)> {
    let ServerMsg::Changed { key, value, .. } = msg else { return None };
    let (plugin, s) = key.strip_prefix("x/")?.split_once("/live/out/")?;
    if s != session {
        return None;
    }
    let v = value.as_json()?;
    Some((plugin.to_string(), v["id"].as_u64().unwrap_or(0), v["text"].as_str().unwrap_or("").to_string()))
}
