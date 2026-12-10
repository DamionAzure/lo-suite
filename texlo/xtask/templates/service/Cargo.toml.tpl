[package]
name = "texlo-@@NAME@@"
version.workspace = true
edition.workspace = true
description = "@@NAME@@: a Texlo service plugin"

[dependencies]
texlo-core.workspace = true
anyhow.workspace = true
serde_json.workspace = true

[[bin]]
name = "@@NAME@@"
path = "src/main.rs"
