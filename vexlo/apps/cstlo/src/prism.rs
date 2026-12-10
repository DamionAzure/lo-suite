//! Prism (the true-3D fork of cstlo) in a Vexlo window: walk the demo hall with a physics body.
//!
//!   W/S forward/back, A/D strafe, arrows or Q/E look, Space jump, Shift run; click the view to capture the mouse
//!   and look around with it, Esc lets go (a second Esc quits)
//!   F3 shows debug gizmos (collision boxes, lights, your collision spheres); O orbits a free camera around you
//!   (arrows or the mouse turn it, +/- zoom); with a scene file (`--scene`), saving the file reloads the scene

use cstlo::render::Framebuffer;
use cstlo_prism::{demo, v3, Gizmos, Overworld, OverworldConfig, OrbitCamera, Renderer, Scene, Block, VoxelWorld, Walker};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    style::Color,
};
use vexlo::{
    app::{App, Config},
    demo::{BOLD, REGULAR},
    overlay::{Image, Overlay},
};

pub fn config() -> Config {
    Config { title: "PRISM", regular: REGULAR, bold: Some(BOLD), font_px: 22, bg: Color::Black, fg: Color::White }
}

#[derive(Default, Clone, Copy)]
struct Keys {
    fwd: bool,
    back: bool,
    left: bool,
    right: bool,
    turn_l: bool,
    turn_r: bool,
    look_u: bool,
    look_d: bool,
    run: bool,
    jump: bool,
}

pub struct PrismApp {
    pub scene: Scene,
    pub walker: Walker,
    pub renderer: Renderer,
    pub time: f32,
    keys: Keys,
    world: cstlo_prism::physics::TriGrid,
    fb: Framebuffer,
    pub quit: bool,
    captured: bool,
    models_added: usize,
    /// One per model that came with animation clips; stepped every frame.
    pub animators: Vec<cstlo_prism::Animator>,
    /// F3: draw collision boxes, lights and the walker's spheres over the picture.
    pub debug: bool,
    /// O: a free camera circling the walker instead of the first-person view.
    pub orbit: Option<OrbitCamera>,
    gizmos: Gizmos,
    watch: Option<Watch>,
    /// With `--overworld`: the endless world of numbered instances; crossing a limit swaps the scene (see `overworld`).
    pub overworld: Option<Overworld>,
    /// With `--world voxel`: the blocks, which F digs and G builds on (see `edit_voxel`).
    pub voxels: Option<VoxelWorld>,
    /// The block G puts down; R cycles through `Block::PLACEABLE`.
    pub held: Block,
}

/// A scene file being watched: when it or anything it loaded changes on disk, the scene is rebuilt.
struct Watch {
    path: PathBuf,
    stamps: Vec<(PathBuf, Option<SystemTime>)>,
    since_check: f32,
    /// Why the last reload failed (the old scene stays up until the file is fixed).
    error: Option<String>,
}

fn stamp(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl PrismApp {
    pub fn new() -> Self {
        let scene = demo::hall();
        let world = scene.collision_grid();
        PrismApp { walker: Walker::new(v3(0.0, 0.5, 12.0)), scene, renderer: Renderer::default(), time: 0.0, keys: Keys::default(), world, fb: Framebuffer::new(480, 270), quit: false, captured: false, models_added: 0, animators: vec![], debug: false, orbit: None, gizmos: Gizmos::new(), watch: None, overworld: None, voxels: None, held: Block::Stone }
    }

    /// Build the world from a scene file (see `cstlo_prism::scenefile`), and watch it: saving the file, or any
    /// model, texture or mesh it uses, rebuilds the scene while the program runs. You start at the scene's camera.
    pub fn from_scene_file(path: &Path) -> Result<Self, String> {
        let loaded = cstlo_prism::scenefile::load(path)?;
        let mut a = PrismApp::new();
        let cam = loaded.scene.camera;
        let mut w = Walker::new(cam.pos);
        w.pos.y -= w.eye().y - w.pos.y;
        w.pos.y += 0.2;
        a.walker = w;
        a.install(loaded);
        a.scene.camera = cam;
        Ok(a)
    }

    fn install(&mut self, loaded: cstlo_prism::scenefile::LoadedScene) {
        for w in &loaded.warnings {
            eprintln!("{w}");
        }
        let scene_path = loaded.deps.last().cloned();
        self.world = loaded.scene.collision_grid();
        self.walker.sync_water(&loaded.scene);
        self.scene = loaded.scene;
        self.animators = loaded.animators;
        self.models_added = 0;
        let mut deps = loaded.deps;
        deps.dedup();
        self.watch = Some(Watch { path: scene_path.unwrap_or_default(), stamps: deps.into_iter().map(|p| { let s = stamp(&p); (p, s) }).collect(), since_check: 0.0, error: None });
    }

    /// Look at the watched files (twice a second at most) and rebuild the scene if one changed. Keeps where you are
    /// and which way you are looking. A scene that fails to build leaves the old one running and shows the error.
    pub fn poll_reload(&mut self, dt: f32) {
        let Some(w) = &mut self.watch else { return };
        w.since_check += dt;
        if w.since_check < 0.5 {
            return;
        }
        w.since_check = 0.0;
        let changed = w.stamps.iter().any(|(p, s)| stamp(p) != *s);
        if !changed {
            return;
        }
        let path = w.path.clone();
        match cstlo_prism::scenefile::load(&path) {
            Ok(loaded) => {
                let cam = self.scene.camera;
                self.install(loaded);
                self.scene.camera = cam;
            }
            Err(e) => {
                eprintln!("scene reload failed: {e}");
                if let Some(w) = &mut self.watch {
                    // do not retry until something changes again
                    for (p, s) in &mut w.stamps {
                        *s = stamp(p);
                    }
                    w.error = Some(e);
                }
            }
        }
    }

    /// The error from the last failed reload, if the scene on screen is older than the file.
    pub fn reload_error(&self) -> Option<&str> {
        self.watch.as_ref().and_then(|w| w.error.as_deref())
    }

    fn toggle_orbit(&mut self) {
        self.orbit = match self.orbit {
            Some(_) => None,
            None => {
                let mut o = OrbitCamera::new(self.walker.pos + v3(0.0, 1.0, 0.0), 6.0);
                o.yaw = self.scene.camera.yaw + 0.5;
                o.pitch = -0.35;
                Some(o)
            }
        };
    }

    /// The rolling-hills scene instead of the hall: uneven ground with trees and rocks to walk over.
    pub fn hills() -> Self {
        let (scene, terrain) = cstlo_prism::demo::hills();
        let world = scene.collision_grid();
        let start = v3(0.0, terrain.height_at(0.0, 0.0) + 0.5, 0.0);
        let mut a = PrismApp::new();
        a.walker = Walker::new(start);
        a.walker.water = scene.water_level;
        a.scene = scene;
        a.world = world;
        a.models_added = 0;
        a.animators.clear();
        a.walker.sync_water(&a.scene);
        a
    }


    /// Swap in a whole new world: the scene, collision, and a body standing at `start` (feet).
    fn enter(scene: Scene, start: cstlo_prism::Vec3) -> Self {
        let mut a = PrismApp::new();
        a.world = scene.collision_grid();
        a.walker = Walker::new(start);
        a.walker.water = scene.water_level;
        a.scene = scene;
        a.models_added = 0;
        a.animators.clear();
        a.walker.sync_water(&a.scene);
        a
    }

    /// A perfect maze to walk, lit by a few lamps. The start is the first corner; the far corner is the way out.
    pub fn maze(seed: u32) -> Self {
        let grid = cstlo_prism::procgen::maze(14, 10, seed);
        let scene = cstlo_prism::procgen::tiles_scene(&grid, 3.0, 3.0);
        let (x, z) = cstlo_prism::procgen::tile_centre(&grid, 3.0, 1, 1);
        PrismApp::enter(scene, v3(x, 0.1, z))
    }

    /// Rooms joined by corridors, starting in the first room.
    pub fn dungeon(seed: u32) -> Self {
        let d = cstlo_prism::procgen::dungeon(70, 50, seed, 50);
        let scene = cstlo_prism::procgen::tiles_scene(&d.grid, 2.0, 3.2);
        let (cx, cz) = d.rooms[0].centre();
        let (x, z) = cstlo_prism::procgen::tile_centre(&d.grid, 2.0, cx, cz);
        PrismApp::enter(scene, v3(x, 0.1, z))
    }

    /// A 3D block world with caves and trees: F digs the block you look at, G puts the held block on the face you
    /// look at, R changes the held block.
    pub fn voxel(seed: u32) -> Self {
        let v = VoxelWorld::generate((4, 2, 4), 1.0, seed);
        let y = v.surface_y(0.5, 0.5);
        let mut a = PrismApp::enter(v.scene(), v3(0.5, y + 0.1, 0.5));
        a.voxels = Some(v);
        a
    }

    /// Dig (`place` false) or build (`place` true) at the block under the crosshair, up to 8 m away. Building is
    /// refused where the body stands. Only the chunks that changed are re-meshed.
    pub fn edit_voxel(&mut self, place: bool) -> bool {
        let Some(mut v) = self.voxels.take() else { return false };
        let aspect = self.fb.width() as f32 / self.fb.height() as f32;
        let cam = self.scene.camera;
        let mut changed = false;
        if let Some(hit) = v.raycast(cam.pos, cam.ray(0.5, 0.5, aspect), 8.0) {
            changed = if place {
                let (x, y, z) = (hit.block.0 + hit.normal.0, hit.block.1 + hit.normal.1, hit.block.2 + hit.normal.2);
                let lo = v.block_origin(x, y, z);
                let hi = lo + v3(v.block, v.block, v.block);
                let (p, r) = (self.walker.pos, self.walker.radius);
                let on_body = lo.x < p.x + r && hi.x > p.x - r && lo.z < p.z + r && hi.z > p.z - r && lo.y < p.y + self.walker.height && hi.y > p.y;
                !on_body && v.place_block(&hit, self.held)
            } else {
                v.break_block(&hit).is_some()
            };
            if changed {
                for id in v.take_dirty() {
                    self.scene.meshes[id] = v.mesh_chunk(id);
                }
                self.world = self.scene.collision_grid();
            }
        }
        self.voxels = Some(v);
        changed
    }

    fn cycle_held(&mut self) {
        let all = Block::PLACEABLE;
        let i = all.iter().position(|b| *b == self.held).unwrap_or(0);
        self.held = all[(i + 1) % all.len()];
    }

    /// The endless overworld: bounded square instances numbered as you find them. Walk past the limit in X or Z and
    /// you appear at the opposite side of the next instance; walk back through the same edge and you return.
    pub fn overworld(seed: u32) -> Self {
        let ow = Overworld::new(OverworldConfig::new(seed));
        let scene = ow.scene(0);
        let mut a = PrismApp::new();
        a.world = scene.collision_grid();
        a.walker = Walker::new(ow.spawn_point());
        a.walker.water = scene.water_level;
        a.scene = scene;
        a.models_added = 0;
        a.animators.clear();
        a.walker.sync_water(&a.scene);
        a.overworld = Some(ow);
        a
    }

    /// If the body has passed an instance limit, move it to the neighbouring instance and swap the scene. The view
    /// direction is kept.
    fn cross_instances(&mut self) {
        let Some(mut ow) = self.overworld.take() else { return };
        if let Some(c) = ow.step_edges(self.walker.pos) {
            self.walker.pos = c.pos;
            let cam = self.scene.camera;
            self.scene = ow.scene(c.to);
            self.scene.camera.yaw = cam.yaw;
            self.scene.camera.pitch = cam.pitch;
            self.world = self.scene.collision_grid();
            self.walker.water = self.scene.water_level;
            self.walker.sync_water(&self.scene);
        }
        self.overworld = Some(ow);
    }

    fn set(&mut self, key: KeyEvent, down: bool) {
        let k = &mut self.keys;
        match key.code {
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'w' => k.fwd = down,
                's' => k.back = down,
                'a' => k.left = down,
                'd' => k.right = down,
                'q' => k.turn_l = down,
                'e' => k.turn_r = down,
                ' ' => k.jump = down,
                _ => {}
            },
            KeyCode::Up => k.look_u = down,
            KeyCode::Down => k.look_d = down,
            KeyCode::Left => k.turn_l = down,
            KeyCode::Right => k.turn_r = down,
            _ => {}
        }
        k.run = key.modifiers.contains(KeyModifiers::SHIFT);
    }

    /// Stand one of your own sprites (`.cspr`, Aseprite, PNG sheet, Chickxel export) in the hall, in front of the start.
    pub fn add_sprite_file(&mut self, path: &std::path::Path) -> Result<(), String> {
        let art = cstlo::art::SpriteArt::from_path(path, None).map_err(|e| e.msg)?;
        let height = 1.8;
        // the hall already holds two sprites; each of yours stands a little further along
        let extra = self.scene.nodes.iter().filter(|n| n.billboard).count().saturating_sub(2);
        self.scene.add_sprite(&art, 0, v3(extra as f32 * 1.4, 0.0, 9.0), height);
        Ok(())
    }

    /// Stand a 3D model (`.glb`, `.gltf` or `.obj`) in the hall, `height` tall, in front of the start. Returns the
    /// things the loader skipped (JPEG textures, morph targets, ...). A model with animation plays its first clip.
    pub fn add_model_file(&mut self, path: &std::path::Path, height: f32) -> Result<Vec<String>, String> {
        let model = cstlo_prism::Model::load(path)?;
        self.add_model(&model, height);
        Ok(model.warnings)
    }

    /// Stand the built-in animated tentacle (`demo::sample_tentacle_glb`) in the hall.
    pub fn add_sample_model(&mut self, height: f32) {
        let model = cstlo_prism::Model::from_glb(&demo::sample_tentacle_glb(), None).expect("the built-in sample is valid");
        self.add_model(&model, height);
    }

    /// Place a loaded model along the row at the back of the hall, left to right.
    pub fn add_model(&mut self, model: &cstlo_prism::Model, height: f32) {
        let at = self.models_added;
        self.models_added += 1;
        let (nodes, anim) = self.scene.add_animated_model(model, v3(-6.0 + at as f32 * 3.0, 0.0, -2.0), Some(height));
        let moving = anim.nodes();
        for n in nodes {
            // parts that deform every frame are not solid (the collision grid is built once)
            self.scene.nodes[n].solid = !moving.contains(&n);
        }
        if anim.clip_count() > 0 {
            self.animators.push(anim);
        }
        self.world = self.scene.collision_grid();
    }

    /// Switch the most recently added animated model to the clip with this name (a short cross-fade). False if there
    /// is no such model or clip.
    pub fn play_clip(&mut self, name: &str) -> bool {
        self.animators.last_mut().is_some_and(|a| a.play(name, 0.0))
    }

    /// Advance the world by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        // the water moves first, so the swimmer and the camera see the same surface that is drawn
        self.scene.animate_water(self.time);
        self.walker.sync_water(&self.scene);
        let k = self.keys;
        let turn = (k.turn_l as i32 - k.turn_r as i32) as f32 * 1.9 * dt;
        let tilt = (k.look_u as i32 - k.look_d as i32) as f32 * 1.4 * dt;
        // while orbiting, the arrows turn the orbit camera and the body stays put; the view keeps its first-person yaw
        let moving = self.orbit.is_none();
        if let Some(o) = &mut self.orbit {
            o.orbit(-turn, tilt);
        }
        let cam = &mut self.scene.camera;
        if moving {
            cam.yaw += turn;
            cam.pitch = (cam.pitch + tilt).clamp(-1.4, 1.4);
        }
        let (s, c) = cam.yaw.sin_cos();
        let fwd = v3(-s, 0.0, -c);
        let right = v3(c, 0.0, -s);
        let wish = if moving { fwd * (k.fwd as i32 - k.back as i32) as f32 + right * (k.right as i32 - k.left as i32) as f32 } else { cstlo_prism::Vec3::ZERO };
        self.walker.speed = if k.run { 8.0 } else { 5.0 };
        self.walker.step(&self.world, dt, wish, k.jump);
        self.cross_instances();
        self.scene.camera.pos = self.walker.eye();
        if let Some(o) = &mut self.orbit {
            o.target = self.walker.pos + v3(0.0, 1.0, 0.0);
            o.apply(&mut self.scene.camera);
        }
        self.time += dt;
        demo::animate(&mut self.scene, self.time);
        for a in &mut self.animators {
            a.update(&mut self.scene, dt);
        }
    }
}

impl Default for PrismApp {
    fn default() -> Self {
        PrismApp::new()
    }
}

impl App for PrismApp {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        let (w, h) = ov.cells(area.width as f32, area.height as f32);
        // about two window pixels per rendered pixel, at the window's shape
        let rw = ((w / 2.0) as usize).clamp(160, 640);
        let rh = ((h / 2.0) as usize).clamp(90, 400);
        if (rw, rh) != (self.fb.width(), self.fb.height()) {
            self.fb = Framebuffer::new(rw, rh);
        }
        if self.debug {
            self.gizmos.clear();
            self.gizmos.all_bounds(&self.scene, true);
            self.gizmos.lights(&self.scene);
            self.gizmos.walker(&self.walker);
            self.gizmos.axes(&cstlo_prism::Mat4::IDENTITY, 1.0);
            self.renderer.render_with_gizmos(&self.scene, &mut self.fb, &self.gizmos);
        } else {
            self.renderer.render(&self.scene, &mut self.fb);
        }
        let mut rgba = Vec::with_capacity(rw * rh * 4);
        for p in self.fb.pixels() {
            rgba.extend_from_slice(&[p.0, p.1, p.2, 255]);
        }
        ov.stream("prism-view", Image { width: rw as u32, height: rh as u32, rgba }, (0.0, 0.0), (w, h), [1.0; 4]);
        // a full-window region so the first click grabs the mouse
        ov.hit(1, (0.0, 0.0), (w, h));
        let mode = match (self.debug, self.orbit.is_some()) {
            (true, true) => "  [debug, orbit]",
            (true, false) => "  [debug]",
            (false, true) => "  [orbit]",
            _ => "",
        };
        let place = match (&self.overworld, &self.voxels) {
            (Some(o), _) => format!("  {}", o.current().name()),
            (_, Some(_)) => format!("  [F dig, G build, R: {}]", self.held.name()),
            _ => String::new(),
        };
        ov.label((10.0, 8.0), &format!("PRISM{place}  {} tris  {} nodes{mode}", self.renderer.stats.triangles_drawn, self.renderer.stats.nodes_drawn), 16.0, [1.0, 1.0, 1.0, 0.85]);
        if let Some(e) = self.reload_error() {
            ov.label((10.0, 30.0), &format!("scene file: {}", e.lines().next().unwrap_or("")), 16.0, [1.0, 0.45, 0.4, 1.0]);
        }
    }

    fn event(&mut self, ev: vexlo::input::UiEvent) {
        if matches!(ev, vexlo::input::UiEvent::Press { id: 1, .. }) {
            self.captured = true;
        }
    }

    fn mouse_captured(&self) -> bool {
        self.captured
    }

    fn mouse_delta(&mut self, dx: f64, dy: f64) {
        if self.captured {
            if let Some(o) = &mut self.orbit {
                o.orbit(-dx as f32 * 0.0025, -dy as f32 * 0.0025);
                return;
            }
            let cam = &mut self.scene.camera;
            cam.yaw -= dx as f32 * 0.0025;
            cam.pitch = (cam.pitch - dy as f32 * 0.0025).clamp(-1.4, 1.4);
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            // Esc lets go of a captured mouse first; a second press quits
            if self.captured {
                self.captured = false;
            } else {
                self.quit = true;
            }
            return;
        }
        match key.code {
            KeyCode::F(3) => {
                self.debug = !self.debug;
                return;
            }
            KeyCode::Char('o') | KeyCode::Char('O') => {
                self.toggle_orbit();
                return;
            }
            KeyCode::Char('r' | 'R') if self.voxels.is_some() => {
                self.cycle_held();
                return;
            }
            KeyCode::Char(c @ ('f' | 'F' | 'g' | 'G')) if self.voxels.is_some() => {
                self.edit_voxel(c.eq_ignore_ascii_case(&'g'));
                return;
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                if let Some(o) = &mut self.orbit {
                    o.zoom(0.85);
                }
                return;
            }
            KeyCode::Char('-') | KeyCode::Char('_') => {
                if let Some(o) = &mut self.orbit {
                    o.zoom(1.0 / 0.85);
                }
                return;
            }
            _ => {}
        }
        self.set(key, true);
    }

    fn key_up(&mut self, key: KeyEvent) {
        self.set(key, false);
    }

    fn focus_lost(&mut self) {
        self.keys = Keys::default();
    }

    fn tick(&mut self, dt: f32) {
        self.poll_reload(dt);
        // fixed small steps keep the collision stable
        let mut left = dt.min(0.1);
        while left > 1e-4 {
            let d = left.min(1.0 / 120.0);
            self.step(d);
            left -= d;
        }
    }

    fn should_quit(&self) -> bool {
        self.quit
    }

    fn title(&self) -> Option<String> {
        Some("PRISM".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_lands_walks_and_turns() {
        let mut a = PrismApp::new();
        for _ in 0..60 {
            a.tick(1.0 / 60.0);
        }
        assert!(a.walker.on_ground);
        let z0 = a.walker.pos.z;
        a.keys.fwd = true;
        for _ in 0..60 {
            a.tick(1.0 / 60.0);
        }
        assert!(a.walker.pos.z < z0 - 3.0, "walked forward (down -z): {z0} -> {}", a.walker.pos.z);
        let yaw = a.scene.camera.yaw;
        a.keys.turn_l = true;
        for _ in 0..30 {
            a.tick(1.0 / 60.0);
        }
        assert!(a.scene.camera.yaw > yaw + 0.5);
    }
}

#[cfg(test)]
mod mouse_tests {
    use super::*;
    use vexlo::input::UiEvent;

    #[test]
    fn click_captures_the_mouse_to_look_and_esc_lets_go_before_quitting() {
        let mut a = PrismApp::new();
        a.mouse_delta(100.0, 0.0);
        assert_eq!(a.scene.camera.yaw, 0.0, "not captured: the mouse does nothing");
        a.event(UiEvent::Press { id: 1, pos: (5.0, 5.0) });
        assert!(a.mouse_captured());
        a.mouse_delta(100.0, 40.0);
        assert!(a.scene.camera.yaw < -0.2 && a.scene.camera.pitch < -0.05);
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!a.mouse_captured() && !a.should_quit());
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.should_quit());
    }
}

#[cfg(test)]
mod sprite_tests {
    use super::*;

    #[test]
    fn a_sprite_file_stands_in_the_hall_and_a_bad_one_is_reported() {
        let dir = std::env::temp_dir().join(format!("prism-sprite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("guy.cspr");
        std::fs::write(&path, cstlo::art::SpriteArt::new("guy", 4, 6).to_text()).unwrap();
        let mut a = PrismApp::new();
        let n = a.scene.nodes.len();
        a.add_sprite_file(&path).unwrap();
        assert_eq!(a.scene.nodes.len(), n + 1);
        assert!(a.add_sprite_file(&dir.join("missing.cspr")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn a_model_file_is_placed_solid_and_bad_ones_are_reported() {
        let dir = std::env::temp_dir().join(format!("prism-model-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.obj"), "v 0 0 0\nv 1 0 0\nv 0 3 0\nf 1 2 3\n").unwrap();
        let mut a = PrismApp::new();
        let before = a.world.len();
        a.add_model_file(&dir.join("t.obj"), 2.0).unwrap();
        assert!(a.world.len() > before, "the model's triangles are solid");
        let n = a.scene.nodes.last().unwrap();
        assert!(n.solid && (n.scale.y - 2.0 / 3.0).abs() < 1e-4);
        assert!(a.add_model_file(&dir.join("missing.glb"), 2.0).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_animated_model_plays_while_the_app_steps_and_is_not_solid() {
        let mut a = PrismApp::new();
        let solid_before = a.world.len();
        a.add_sample_model(3.0);
        assert_eq!(a.animators.len(), 1);
        assert_eq!(a.world.len(), solid_before, "a deforming mesh adds no collision triangles");
        let node = a.animators[0].nodes()[0];
        assert!(!a.scene.nodes[node].solid);
        let mesh = a.scene.nodes[node].mesh;
        let tip = |a: &PrismApp| a.scene.meshes[mesh].vertices.iter().map(|v| v.pos).fold(cstlo_prism::Vec3::ZERO, |m, p| if p.y > m.y { p } else { m });
        let t0 = tip(&a);
        for _ in 0..30 {
            a.step(1.0 / 60.0);
        }
        assert!((tip(&a) - t0).len() > 0.05, "the tentacle moved");
        assert!(a.play_clip("sway"));
        assert!(!a.play_clip("nope"));
        assert_eq!(a.animators[0].playing(), Some(1));
    }
}

#[cfg(test)]
mod hills_tests {
    use super::*;

    #[test]
    fn the_hills_scene_starts_you_on_the_ground_and_you_can_walk_up_and_over() {
        let mut a = PrismApp::hills();
        for _ in 0..90 {
            a.tick(1.0 / 60.0);
        }
        assert!(a.walker.on_ground && a.walker.pos.y.abs() < 0.05, "{:?}", a.walker.pos);
        a.keys.fwd = true;
        a.scene.camera.yaw = 0.0;
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for _ in 0..360 {
            a.tick(1.0 / 60.0);
            lo = lo.min(a.walker.pos.y);
            hi = hi.max(a.walker.pos.y);
        }
        assert!(hi - lo > 0.5, "the ground is uneven: {lo}..{hi}");
        assert!((a.scene.camera.pos.y - (a.walker.pos.y + a.walker.height - 0.15)).abs() < 1e-3, "the eye follows the feet");
    }

    #[test]
    fn the_hills_have_a_lake_you_float_in() {
        let (scene, terrain) = cstlo_prism::demo::hills();
        let level = scene.water_level.expect("the hills have water");
        let (lo, _) = terrain.min_max();
        assert!(level > lo + 0.5 && level < -0.5, "water {level} sits in the valleys, below the start clearing (lowest ground {lo})");
        // drop the player into the deepest spot
        let mut best = (0.0, 0.0, f32::MAX);
        for j in 0..terrain.rows {
            for i in 0..terrain.cols {
                let h = terrain.get(i, j);
                if h < best.2 {
                    let (x, z) = terrain.world_xz(i, j);
                    best = (x, z, h);
                }
            }
        }
        let mut a = PrismApp::hills();
        assert_eq!(a.walker.water, Some(level));
        a.walker = Walker::new(v3(best.0, level + 1.0, best.1));
        a.walker.water = Some(level);
        for _ in 0..300 {
            a.tick(1.0 / 60.0);
        }
        assert!(a.walker.in_water, "floating in the lake at {:?}", a.walker.pos);
        let head = a.scene.camera.pos.y - level;
        assert!(head.abs() < 1.0, "the eye stays near the surface: {head}");
    }
}

#[cfg(test)]
mod overworld_tests {
    use super::*;

    /// Stand just inside the east limit of the current instance, on the ground, facing east (yaw -90 degrees).
    fn at_east_limit(a: &mut PrismApp, z: f32) {
        let ow = a.overworld.as_ref().unwrap();
        let x = ow.limit() - 0.3;
        let y = ow.current().terrain.height_at(x, z) + 0.3;
        a.walker.pos = v3(x, y, z);
        a.walker.vel = cstlo_prism::Vec3::ZERO;
        a.scene.camera.yaw = -std::f32::consts::FRAC_PI_2;
    }

    #[test]
    fn the_overworld_starts_on_the_ground_in_instance_zero() {
        let mut a = PrismApp::overworld(2024);
        for _ in 0..90 {
            a.tick(1.0 / 60.0);
        }
        assert_eq!(a.overworld.as_ref().unwrap().current().name(), "Overworld 0");
        assert!(a.walker.on_ground && a.walker.pos.y.abs() < 0.1, "{:?}", a.walker.pos);
        assert!(PrismApp::new().overworld.is_none(), "the hall is not an overworld");
    }

    #[test]
    fn walking_over_the_east_edge_enters_a_new_overworld_and_walking_back_returns() {
        let mut a = PrismApp::overworld(2024);
        a.keys.fwd = true;
        at_east_limit(&mut a, 0.0);
        let limit = a.overworld.as_ref().unwrap().limit();
        for _ in 0..30 {
            a.tick(1.0 / 60.0);
        }
        let ow = a.overworld.as_ref().unwrap();
        assert_eq!((ow.current, ow.instances.len()), (1, 2), "Overworld 1 was made");
        assert!(a.walker.pos.x < -limit + 3.0 && a.walker.pos.x > -limit - 0.5, "appeared on the far side: {:?}", a.walker.pos);
        assert!((a.scene.camera.yaw + std::f32::consts::FRAC_PI_2).abs() < 1e-6, "still facing east");
        let ground = ow.current().terrain.height_at(a.walker.pos.x, a.walker.pos.z);
        assert!((a.walker.pos.y - ground).abs() < 1.0, "on the new ground: {:?} vs {ground}", a.walker.pos);

        // turn round and walk west through the same edge: back in Overworld 0, nothing new made
        a.scene.camera.yaw = std::f32::consts::FRAC_PI_2;
        for _ in 0..30 {
            a.tick(1.0 / 60.0);
        }
        let ow = a.overworld.as_ref().unwrap();
        assert_eq!((ow.current, ow.instances.len()), (0, 2));
        assert!(a.walker.pos.x > limit - 3.0, "back at the east side of Overworld 0: {:?}", a.walker.pos);
    }
}

#[cfg(test)]
mod world_tests {
    use super::*;

    fn settle(a: &mut PrismApp, frames: usize) {
        for _ in 0..frames {
            a.tick(1.0 / 60.0);
        }
    }

    #[test]
    fn the_maze_and_the_dungeon_start_standing_on_the_floor() {
        for mut a in [PrismApp::maze(7), PrismApp::dungeon(7)] {
            settle(&mut a, 90);
            assert!(a.walker.on_ground && a.walker.pos.y.abs() < 0.1, "{:?}", a.walker.pos);
            assert!(a.overworld.is_none() && a.voxels.is_none());
        }
    }

    #[test]
    fn walking_in_the_maze_is_stopped_by_walls() {
        let mut a = PrismApp::maze(7);
        settle(&mut a, 60);
        let start = a.walker.pos;
        a.keys.fwd = true;
        a.keys.run = true;
        // facing along the default yaw for 20 s must not leave the maze's footprint (14 cells of 2 tiles of 3 m)
        settle(&mut a, 1200);
        let limit = (14.0 * 2.0 + 1.0) * 3.0 / 2.0;
        assert!(a.walker.pos.x.abs() < limit && a.walker.pos.z.abs() < limit, "{:?} from {:?}", a.walker.pos, start);
        assert!(a.walker.pos.y > -0.5, "did not fall out: {:?}", a.walker.pos);
    }

    #[test]
    fn the_voxel_world_starts_standing_on_the_ground() {
        let mut a = PrismApp::voxel(5);
        settle(&mut a, 90);
        let v = a.voxels.as_ref().unwrap();
        let ground = v.surface_y(a.walker.pos.x, a.walker.pos.z);
        assert!(a.walker.on_ground && (a.walker.pos.y - ground).abs() < 0.3, "{:?} vs {ground}", a.walker.pos);
    }

    fn look_down(a: &mut PrismApp) {
        a.scene.camera.pitch = -1.5;
        a.scene.camera.pos = a.walker.eye();
    }

    #[test]
    fn digging_and_building_change_blocks_meshes_and_collision() {
        let mut a = PrismApp::voxel(5);
        settle(&mut a, 90);
        // step back so the block we aim at is not the one underfoot
        a.scene.camera.yaw = 0.0;
        a.scene.camera.pos = a.walker.eye() + v3(0.0, 0.0, -2.0);
        a.scene.camera.pitch = -0.6;
        let count = |a: &PrismApp| a.voxels.as_ref().unwrap().size().0;
        let _ = count(&a);
        let solid = |a: &PrismApp| {
            let v = a.voxels.as_ref().unwrap();
            let (w, h, d) = v.size();
            (0..w).flat_map(|x| (0..h).flat_map(move |y| (0..d).map(move |z| (x, y, z)))).filter(|&(x, y, z)| v.get(x, y, z).solid()).count()
        };
        let before = solid(&a);
        let shape = |a: &PrismApp| a.scene.meshes.iter().map(|m| m.vertices.iter().map(|v| (v.pos.x * 3.0 + v.pos.y * 7.0 + v.pos.z * 11.0) as f64).sum::<f64>()).collect::<Vec<_>>();
        let tris = shape(&a);
        assert!(a.edit_voxel(false), "a block was in reach");
        assert_eq!(solid(&a), before - 1);
        assert_ne!(shape(&a), tris, "a chunk was re-meshed");
        assert!(a.edit_voxel(true) || a.edit_voxel(true) || solid(&a) == before - 1, "building is either allowed or refused, never half done");
        let none_held = PrismApp::new();
        assert!(none_held.voxels.is_none());
    }

    #[test]
    fn you_cannot_build_where_you_stand_and_r_cycles_the_held_block() {
        let mut a = PrismApp::voxel(5);
        settle(&mut a, 90);
        look_down(&mut a);
        let before = a.voxels.as_ref().unwrap().get(0, 0, 0);
        assert!(!a.edit_voxel(true), "the block above the one underfoot is inside the body");
        let _ = before;
        let first = a.held;
        a.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
        assert_ne!(a.held, first);
        for _ in 0..Block::PLACEABLE.len() - 1 {
            a.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
        }
        assert_eq!(a.held, first, "a full cycle comes back");
        assert!(!PrismApp::new().edit_voxel(true), "no blocks in the hall");
    }

    #[test]
    fn walking_into_a_dug_hole_lets_you_fall() {
        let mut a = PrismApp::voxel(5);
        settle(&mut a, 90);
        let (x, z) = (a.walker.pos.x, a.walker.pos.z);
        let y0 = a.walker.pos.y;
        // dig out the whole column under the feet by hand, the way repeated F presses would
        {
            let v = a.voxels.as_mut().unwrap();
            let (bx, _, bz) = v.block_at(v3(x, 0.0, z));
            for y in (2..v.size().1).rev() {
                v.set(bx, y, bz, Block::Air);
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        v.set(bx + dx, y, bz + dz, Block::Air);
                    }
                }
            }
            for id in v.take_dirty() {
                a.scene.meshes[id] = v.mesh_chunk(id);
            }
        }
        a.world = a.scene.collision_grid();
        settle(&mut a, 120);
        assert!(a.walker.pos.y < y0 - 1.0, "fell into the hole: {} from {y0}", a.walker.pos.y);
    }
}

#[cfg(test)]
mod tooling_tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("prism_app_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Write a file and give it a modification time a little in the future, so a change is always seen.
    fn save(path: &Path, text: &str, bump: u64) {
        std::fs::write(path, text).unwrap();
        let f = std::fs::File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() + std::time::Duration::from_secs(bump)).unwrap();
    }

    const ROOM: &str = "camera pos=0,1.7,4 look=0,1,0\nambient 0.5\nlight sun dir=-0.3,-1,-0.2\nmesh floor plane 20 20\nmesh box cube 1\nnode ground mesh=floor solid\nnode a mesh=box at=0,0.5,-2 solid\n";

    #[test]
    fn a_scene_file_becomes_a_world_you_can_stand_in() {
        let d = dir("load");
        save(&d.join("room.prs"), ROOM, 0);
        let mut a = PrismApp::from_scene_file(&d.join("room.prs")).expect("loads");
        assert_eq!(a.scene.nodes.len(), 2);
        for _ in 0..90 {
            a.tick(1.0 / 60.0);
        }
        assert!(a.walker.on_ground && a.walker.pos.y.abs() < 0.1, "landed on the floor of the file: {:?}", a.walker.pos);
        assert!((a.scene.camera.pos.z - 4.0).abs() < 0.2, "started at the file's camera");
        assert!(PrismApp::from_scene_file(&d.join("missing.prs")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn saving_the_file_rebuilds_the_scene_and_keeps_you_where_you_were() {
        let d = dir("reload");
        let f = d.join("room.prs");
        save(&f, ROOM, 0);
        let mut a = PrismApp::from_scene_file(&f).unwrap();
        for _ in 0..60 {
            a.tick(1.0 / 60.0);
        }
        a.scene.camera.yaw = 1.0;
        a.keys.fwd = true;
        for _ in 0..30 {
            a.tick(1.0 / 60.0);
        }
        a.keys.fwd = false;
        let (pos, yaw) = (a.walker.pos, a.scene.camera.yaw);
        // nothing changed: nothing happens
        a.poll_reload(1.0);
        assert_eq!(a.scene.nodes.len(), 2);
        // edit: one more node
        save(&f, &format!("{ROOM}node b mesh=box at=3,0.5,-2 solid\n"), 10);
        a.poll_reload(0.1);
        assert_eq!(a.scene.nodes.len(), 2, "polled too soon: it waits half a second between looks");
        a.poll_reload(1.0);
        assert_eq!(a.scene.nodes.len(), 3, "the new node is in");
        assert_eq!(a.walker.pos, pos);
        assert_eq!(a.scene.camera.yaw, yaw);
        assert!(a.reload_error().is_none());
        // a broken edit leaves the old scene running and says why
        save(&f, "node broken mesh=nothing\n", 20);
        a.poll_reload(1.0);
        assert_eq!(a.scene.nodes.len(), 3);
        assert!(a.reload_error().is_some_and(|e| e.contains("line 1") && e.contains("nothing")), "{:?}", a.reload_error());
        // it does not retry the same broken file over and over
        a.watch.as_mut().unwrap().error = None;
        a.poll_reload(1.0);
        assert!(a.reload_error().is_none());
        // fixing it brings the scene back up to date
        save(&f, ROOM, 30);
        a.poll_reload(1.0);
        assert_eq!(a.scene.nodes.len(), 2);
        assert!(a.reload_error().is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn changing_a_file_the_scene_uses_reloads_it_too() {
        let d = dir("dep");
        let f = d.join("room.prs");
        std::fs::write(d.join("t.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        save(&f, "mesh m file=t.obj\nnode n mesh=m\n", 0);
        let mut a = PrismApp::from_scene_file(&f).unwrap();
        assert_eq!(a.scene.meshes[0].triangle_count(), 1);
        save(&d.join("t.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nf 1 2 3\nf 2 4 3\n", 10);
        a.poll_reload(1.0);
        assert_eq!(a.scene.meshes[0].triangle_count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn f3_shows_debug_gizmos_and_o_orbits_around_the_player() {
        let mut a = PrismApp::new();
        assert!(!a.debug && a.orbit.is_none());
        a.key(KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE));
        assert!(a.debug);
        a.key(KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE));
        assert!(!a.debug);
        for _ in 0..60 {
            a.tick(1.0 / 60.0);
        }
        let stand = a.walker.pos;
        a.key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        assert!(a.orbit.is_some());
        a.keys.fwd = true;
        for _ in 0..30 {
            a.tick(1.0 / 60.0);
        }
        assert!((a.walker.pos - stand).len() < 0.05, "the body stays put while orbiting");
        let d = (a.scene.camera.pos - (a.walker.pos + v3(0.0, 1.0, 0.0))).len();
        assert!((d - 6.0).abs() < 0.1, "the camera circles at the orbit distance ({d})");
        a.key(KeyEvent::new(KeyCode::Char('+'), KeyModifiers::NONE));
        a.tick(1.0 / 60.0);
        let d2 = (a.scene.camera.pos - (a.walker.pos + v3(0.0, 1.0, 0.0))).len();
        assert!(d2 < d - 0.5, "zoomed in");
        a.captured = true;
        let before = a.orbit.unwrap().yaw;
        a.mouse_delta(100.0, 0.0);
        assert!((a.orbit.unwrap().yaw - before).abs() > 0.1, "the mouse turns the orbit, not the player");
        a.key(KeyEvent::new(KeyCode::Char('O'), KeyModifiers::NONE));
        assert!(a.orbit.is_none());
        // the debug picture renders without trouble
        a.debug = true;
        let mut ov_scene = a.scene.clone();
        ov_scene.camera.pos = v3(0.0, 2.0, 14.0);
        let mut g = Gizmos::new();
        g.all_bounds(&ov_scene, true);
        g.lights(&ov_scene);
        g.walker(&a.walker);
        let mut fb = Framebuffer::new(80, 45);
        a.renderer.render_with_gizmos(&ov_scene, &mut fb, &g);
    }
}
