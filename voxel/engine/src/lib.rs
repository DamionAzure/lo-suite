//! voxel-engine: voxel data, rigid voxel physics, an isometric camera, and two renderers that agree on which voxel
//! is under a pixel: a CPU one (always there, no dependencies) and a GPU one (wgpu, behind the `gpu` feature).
//!
//! - [`world`]: voxel data and connectivity.
//! - [`physics`]: rigid bodies made of voxels, contacts, cutting, unpinning, spikes and ropes.
//! - [`ground`]: grass that tears out and snow that bodies plough.
//! - [`shot`]: arrows, bullets, cannonballs, grapeshot and blasts. [`matter`]: what breaks and burns.
//! - [`gun`]: powder smoke, muzzle flash and the flintlock.
//! - [`rain`]: falling rain that wets, floods and puts out.
//! - [`steam`]: boilers heated by real fire, steam jets, and bursting.
//! - [`fog`]: ground fog that drifts, and that fire and wind clear.
//! - [`render`]: the CPU renderer, the scene, and the camera.
//! - [`gpu`]: the wgpu renderer (needs `--features gpu`).
pub mod ground;
pub mod math;
pub mod matter;
mod fire;
pub mod fog;
pub mod gun;
pub mod shot;
pub mod physics;
pub mod rain;
pub mod shaft;
pub mod steam;
mod tether;
pub mod water;
pub mod render;
pub mod world;
#[cfg(feature = "gpu")]
pub mod gpu;

/// Compiles and runs the code in the guide as tests, so it stays true as the engine changes.
#[cfg(doctest)]
#[doc = include_str!("../../GUIDE.md")]
pub struct Guide;
