//! **Prism**: the formal 3D branch of cstlo.
//!
//! cstlo's main engine is a Doom-style raycaster with billboard sprites: a flat map drawn so it looks 3D.
//! Prism is real 3D: triangle meshes with normals, UVs and vertex colours, 4x4 matrices and quaternions,
//! a scene graph, homogeneous clipping, a perspective-correct depth-buffered rasterizer (multi-threaded in
//! bands, optional supersampling), textures, point and directional lights with fog, picking and ray casts,
//! and sphere-versus-triangle collision with a walking controller. Beside the scene sit a small ECS (`ecs`) for
//! game state and procedural worlds (`procgen`: an endless overworld of numbered instances, villages, mazes,
//! dungeons, voxel columns) built on a plain 2D `Grid`. It draws into cstlo's `Framebuffer`, so
//! every front end that shows a cstlo picture can show Prism.
//!
//! ```no_run
//! use cstlo_prism::*;
//! let mut scene = demo::hall();
//! scene.camera.pos = v3(0.0, 1.7, 8.0);
//! let mut fb = cstlo::render::Framebuffer::new(640, 360);
//! Renderer::default().render(&scene, &mut fb);
//! ```

pub mod anim;
pub mod gizmos;
pub mod orbit;
pub mod demo;
pub mod ecs;
pub mod grid;
pub mod hex;
pub mod math;
pub mod mesh;
pub mod model;
pub mod physics;
pub mod post;
pub mod procgen;
pub mod raster;
pub mod scene;
pub mod scenefile;
pub mod shadow;
pub mod tactics;
pub mod terrain;
pub mod voxel;
pub mod voxel_stream;
pub mod water;
pub mod texture;

pub use anim::Animator;
pub use ecs::{Entity, Schedule, World};
pub use gizmos::Gizmos;
pub use grid::Grid;
pub use hex::{hex, Hex, HexWorld};
pub use tactics::{Game as TacticsGame, Team};
pub use orbit::OrbitCamera;
pub use math::{v3, Mat4, Quat, Vec3};
pub use mesh::{Mesh, Vertex};
pub use model::Model;
pub use physics::{Hit, Ray, Walker};
pub use procgen::{Overworld, OverworldConfig, Voxels};
pub use post::{Bloom, PostSettings, Ssao};
pub use voxel::{Block, VoxelHit, VoxelWorld};
pub use voxel_stream::{default_threads, ChunkedWorld, Gen, Store, Streamer};
pub use raster::Renderer;
pub use scene::{Camera, Fog, Light, Material, Node, Scene, Sky};
pub use terrain::Terrain;
pub use shadow::ShadowSettings;
pub use texture::Texture;
pub use water::{Wave, Waves};
