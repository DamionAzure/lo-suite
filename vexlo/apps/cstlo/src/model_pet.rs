//! A pet made from a 3D model file (`.glb` or `.gltf`) in place of the built-in shapes, playing the model's own
//! animation clips. The file is only ever read.
use cstlo_prism::{Animator, Light, Model, Quat, Scene, Vec3, v3};
use std::path::{Path, PathBuf};

/// Bigger files and busier models are refused: the pet is drawn on the processor many times a second.
const MAX_FILE: u64 = 30 * 1024 * 1024;
const MAX_TRIANGLES: usize = 60_000;
/// The tallest and widest it is drawn, in the units of the pet's picture.
const TALL: f32 = 1.8;
const WIDE: f32 = 2.35;

/// Which of the model's clips is wanted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Motion {
    #[default]
    Idle,
    Walk,
    Run,
    Attack,
}

/// How to stand for one picture.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stance {
    pub motion: Motion,
    /// How fast the clip runs (1 is as authored).
    pub speed: f32,
    /// Turned about the upright: 0 faces the viewer, positive turns to the right.
    pub yaw: f32,
    /// Leaning or tumbling, about the line of sight.
    pub roll: f32,
    /// How far off the ground.
    pub lift: f32,
    /// Below 0 flattens it, above 0 stretches it.
    pub squash: f32,
}

/// The clip for each [`Motion`], from whatever a file calls them (`idle`, `Idle`, `Walk`, `Survey`, ...).
pub fn pick_clips(names: &[&str]) -> [Option<usize>; 4] {
    let lower: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    let find = |wanted: &[&str]| {
        wanted.iter().find_map(|w| lower.iter().position(|n| n == w).or_else(|| lower.iter().position(|n| n.contains(w))))
    };
    let alive = |n: &String| !["dead", "death", "die"].iter().any(|d| n.contains(d));
    let idle = find(&["idle", "survey", "stand"]).or_else(|| lower.iter().position(alive));
    let walk = find(&["walk", "move", "run"]);
    let run = find(&["run", "gallop"]);
    let attack = find(&["attack", "jump", "bite"]);
    [idle, walk, run, attack]
}

pub struct ModelPet {
    scene: Scene,
    /// Each node of the model: where it was put and how big, before any posing.
    parts: Vec<(usize, Vec3, Vec3)>,
    animator: Animator,
    clips: [Option<usize>; 4],
    playing: Option<Motion>,
    /// The pet's age when it was last posed.
    clock: f32,
    /// What to call it: the file's name, tidied.
    pub name: String,
    pub path: PathBuf,
}

impl ModelPet {
    /// Read a model from a file. The message of an error is for the terminal.
    pub fn load(path: &Path) -> Result<ModelPet, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if !meta.is_file() || meta.len() > MAX_FILE {
            return Err(format!("{}: not a file, or over {} MB", path.display(), MAX_FILE / (1024 * 1024)));
        }
        // a damaged file must not take the pet down with it
        let model = std::panic::catch_unwind(|| Model::load(path)).map_err(|_| format!("{}: the model is damaged", path.display()))??;
        for w in &model.warnings {
            eprintln!("{}: {w}", path.display());
        }
        let mut pet = ModelPet::from_model(&model)?;
        pet.path = path.to_path_buf();
        Ok(pet)
    }

    pub fn from_model(model: &Model) -> Result<ModelPet, String> {
        if model.triangle_count() > MAX_TRIANGLES {
            return Err(format!("the model has {} triangles; {MAX_TRIANGLES} is the most", model.triangle_count()));
        }
        let (lo, hi) = model.bounds();
        let (tall, across) = (hi.y - lo.y, (hi.x - lo.x).max(hi.z - lo.z).max(1e-4));
        if !(tall > 1e-4 && tall.is_finite() && across.is_finite()) {
            return Err("the model has no height".into());
        }
        let fit = (TALL / tall).min(WIDE / across);
        let mut scene = Scene { ambient: [0.55, 0.55, 0.6], ..Scene::default() };
        scene.lights.push(Light::Directional { dir: v3(0.4, -0.6, -0.7), color: [1.0, 0.95, 0.88] });
        let (nodes, animator) = scene.add_animated_model(model, Vec3::ZERO, Some(tall * fit));
        let parts = nodes.iter().map(|&n| (n, scene.nodes[n].pos, scene.nodes[n].scale)).collect();
        let clips = pick_clips(&animator.clip_names());
        let name: String = model.name.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(16).collect();
        let name = if name.is_empty() { "model".to_string() } else { name };
        Ok(ModelPet { scene, parts, animator, clips, playing: None, clock: 0.0, name, path: PathBuf::new() })
    }

    /// The clip that plays for `motion`, falling back to a calmer one the model does have.
    fn clip(&self, motion: Motion) -> Option<usize> {
        let [idle, walk, run, attack] = self.clips;
        match motion {
            Motion::Idle => idle,
            Motion::Walk => walk.or(idle),
            Motion::Run => run.or(walk).or(idle),
            Motion::Attack => attack.or(idle),
        }
    }

    /// Stand it as asked at `time` (the pet's age) and hand back the scene, ready to draw.
    pub(crate) fn pose(&mut self, stance: Stance, time: f32) -> &mut Scene {
        if self.playing != Some(stance.motion) {
            let fade = if self.playing.is_some() { 0.15 } else { 0.0 };
            if let Some(clip) = self.clip(stance.motion) {
                if self.animator.playing() != Some(clip) || stance.motion == Motion::Attack {
                    self.animator.play_index(clip, fade);
                }
            }
            self.animator.looping = stance.motion != Motion::Attack;
            self.playing = Some(stance.motion);
        }
        self.animator.speed = stance.speed;
        let dt = (time - self.clock).clamp(0.0, 0.25);
        self.clock = time;
        self.animator.update(&mut self.scene, dt);

        // flattening spreads it only a little: a long animal must still fit its window
        let stretch = v3(1.0 - stance.squash * 0.25, 1.0 + stance.squash, 1.0 - stance.squash * 0.25);
        let turn = Quat::axis_angle(Vec3::Y, stance.yaw);
        let roll = Quat::axis_angle(Vec3::Z, stance.roll);
        let middle = v3(0.0, TALL * 0.45, 0.0);
        for &(node, pos, scale) in &self.parts {
            let turned = turn.rotate(pos.mul_v(stretch));
            let n = &mut self.scene.nodes[node];
            n.pos = middle + roll.rotate(turned - middle) + v3(0.0, stance.lift, 0.0);
            n.rot = roll * turn;
            n.scale = scale.mul_v(stretch);
        }
        &mut self.scene
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo_prism::demo::sample_tentacle_glb;

    #[test]
    fn clips_are_found_under_whatever_names_a_file_uses() {
        assert_eq!(pick_clips(&["attack", "dead", "idle", "walk"]), [Some(2), Some(3), None, Some(0)]);
        assert_eq!(pick_clips(&["Death", "Idle", "Walk"]), [Some(1), Some(2), None, None]);
        assert_eq!(pick_clips(&["Survey", "Walk", "Run"]), [Some(0), Some(1), Some(2), None]);
        // nothing it knows: it idles on the first clip that is not a death
        assert_eq!(pick_clips(&["die", "Wiggle"]), [Some(1), None, None, None]);
        assert_eq!(pick_clips(&[]), [None; 4]);
    }

    fn corners(scene: &Scene) -> (f32, f32) {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for n in &scene.nodes {
            for v in &scene.meshes[n.mesh].vertices {
                let y = (n.pos + n.rot.rotate(v.pos.mul_v(n.scale))).y;
                (lo, hi) = (lo.min(y), hi.max(y));
            }
        }
        (lo, hi)
    }

    #[test]
    fn a_model_is_fitted_stood_on_the_ground_moved_and_posed() {
        let dir = std::env::temp_dir().join(format!("cstlo-model-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("wobbly_thing-2.glb");
        std::fs::write(&file, sample_tentacle_glb()).unwrap();
        let mut m = ModelPet::load(&file).unwrap();
        assert_eq!(m.name, "wobbly thing 2");
        let still = Stance { speed: 1.0, ..Default::default() };
        let (lo, hi) = corners(m.pose(still, 0.0));
        assert!(lo.abs() < 0.1 && (hi - lo - TALL).abs() < 0.2, "{lo} {hi}");
        let before: Vec<Vec3> = m.scene.meshes[m.scene.nodes[m.parts[0].0].mesh].vertices.iter().map(|v| v.pos).collect();
        for i in 1..6 {
            m.pose(still, i as f32 * 0.13);
        }
        let after: Vec<Vec3> = m.scene.meshes[m.scene.nodes[m.parts[0].0].mesh].vertices.iter().map(|v| v.pos).collect();
        assert!(before.iter().zip(&after).any(|(a, b)| (*a - *b).len() > 1e-3), "the clip moves it");
        let (up, _) = corners(m.pose(Stance { lift: 0.5, ..still }, 0.65));
        assert!(up > 0.35, "{up}");
        let (_, flat) = corners(m.pose(Stance { squash: -0.3, ..still }, 0.65));
        assert!(flat < TALL * 0.85, "{flat}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_bad_file_is_refused_politely() {
        let dir = std::env::temp_dir().join(format!("cstlo-badmodel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("broken.glb");
        std::fs::write(&file, b"glTF but not really, just some words").unwrap();
        assert!(ModelPet::load(&file).is_err());
        assert!(ModelPet::load(&dir).is_err());
        assert!(ModelPet::load(&dir.join("missing.glb")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
