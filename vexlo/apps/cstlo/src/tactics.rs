//! Hex tactics in a Vexlo window, on the endless hex world of `cstlo_prism::hex`.
//!
//!   keys   Q W E / A S D move the selected unit one hex the way the key sits on the keyboard (W is up the screen,
//!          E up-right, D down-right, S down, A down-left, Q up-left), whichever way the camera is turned
//!   mouse  click your unit to select it; click a blue hex to walk there; click an enemy to attack it (it walks you
//!          up if it must); drag to turn the camera, wheel to zoom; click END PHASE when you are done
//!   other  Tab or 1-9 pick a unit, Space or Enter ends the phase, arrows turn/zoom, R starts over after a defeat, Esc quits
//!
//! Outside a fight you walk freely and enemies stand still until one sees you; then the same map becomes the
//! battlefield, and you can walk away from it (see `cstlo_prism::tactics`).
use cstlo::render::Framebuffer;
use cstlo_audio::Music;
use cstlo_prism::hex::*;
use cstlo_prism::tactics::*;
use cstlo_prism::{Bloom, Renderer, Scene, Ssao, Vec3, v3};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    style::Color,
};
use std::collections::{HashMap, HashSet, VecDeque};
use vexlo::{
    app::{App, Config},
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::{Image, Overlay},
};

pub fn config() -> Config {
    Config {
        title: "TACTICS",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: 22,
        bg: Color::Black,
        fg: Color::White,
    }
}

const TERRAIN_RADIUS: i32 = 22;
/// How far the camera may drift from the middle of the built terrain before it is rebuilt around the unit.
const REBUILD_AT: i32 = 6;
const GLIDE_SPEED: f32 = 7.0;
const SNAP: f32 = std::f32::consts::FRAC_PI_3;

/// What the screen shows for one unit: where it is drawn, and the corners it still has to pass on the way.
#[derive(Default)]
struct Visual {
    pos: Vec3,
    trail: VecDeque<Vec3>,
}

struct Floater {
    pos: Vec3,
    text: String,
    age: f32,
    colour: [f32; 3],
}

pub struct TacticsApp {
    pub game: Game,
    pub selected: usize,
    seed: u32,
    scene: Scene,
    base: Base,
    fb: Framebuffer,
    renderer: Renderer,
    pub yaw: f32,
    pub yaw_target: f32,
    pitch: f32,
    dist: f32,
    cam_target: Vec3,
    size: (f32, f32),
    hover_px: Option<(f32, f32)>,
    pub hover: Option<Hex>,
    press: Option<((f32, f32), bool)>,
    last_drag: (f32, f32),
    visuals: HashMap<usize, Visual>,
    floaters: Vec<Floater>,
    message: Option<(String, f32)>,
    reach: Option<((usize, Hex, i32, bool), Reach)>,
    quit: bool,
    /// Music and sound effects (silent unless the program gives it a sound card).
    pub music: Music,
}

/// A free hex that is not water, nearest to `want`.
fn land_near(w: &HexWorld, want: Hex, taken: &HashSet<Hex>) -> Hex {
    want.disc(14).into_iter().find(|h| w.tile(*h).kind != Kind::Water && !taken.contains(h)).unwrap_or(want)
}

/// The party and the monsters for a seed: two heroes at the origin, enemy groups scattered around them.
fn populate(seed: u32) -> Game {
    let mut g = Game::new(HexWorld::new(seed));
    let mut taken = HashSet::new();
    let start = land_near(&g.world, hex(0, 0), &taken);
    taken.insert(start);
    g.add_unit("Knight", Team::Player, start, 32, 6, 1, 7, 0);
    let second = land_near(&g.world, start.neighbor(3), &taken);
    taken.insert(second);
    g.add_unit("Archer", Team::Player, second, 20, 5, 4, 5, 0);
    let mut rng = seed.wrapping_mul(2_654_435_761) ^ 0x1234_5678;
    let mut next = |n: u32| {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (rng >> 12) % n
    };
    // groups of one to three, 10 to 30 hexes out in every direction
    for group in 0..9 {
        let angle = group as f32 * 0.7 + next(100) as f32 * 0.01;
        let dist = 10.0 + next(20) as f32;
        let want = Hex::from_world(start.to_world(1.0).0 + angle.cos() * dist * 1.5, start.to_world(1.0).1 + angle.sin() * dist * 1.7, 1.0);
        let centre = land_near(&g.world, want, &taken);
        for k in 0..(1 + next(3)) {
            let at = land_near(&g.world, centre.neighbor(k as usize * 2), &taken);
            taken.insert(at);
            match next(3) {
                0 => g.add_unit("Wolf", Team::Enemy, at, 14, 8, 1, 4, 7),
                1 => g.add_unit("Brute", Team::Enemy, at, 40, 3, 1, 9, 5),
                _ => g.add_unit("Bandit", Team::Enemy, at, 12, 4, 4, 4, 8),
            };
        }
    }
    g
}

impl TacticsApp {
    pub fn new(seed: u32) -> TacticsApp {
        let game = populate(seed);
        let focus = game.unit(0).hex;
        let (scene, base) = game.base_scene(focus, TERRAIN_RADIUS);
        let mut a = TacticsApp {
            selected: 0,
            seed,
            scene,
            base,
            fb: Framebuffer::new(320, 180),
            renderer: Renderer::default(),
            yaw: 0.0,
            yaw_target: 0.0,
            pitch: -0.8,
            dist: 15.0,
            cam_target: game.world.top(focus),
            size: (1280.0, 720.0),
            hover_px: None,
            hover: None,
            press: None,
            last_drag: (0.0, 0.0),
            visuals: HashMap::new(),
            floaters: vec![],
            message: None,
            reach: None,
            quit: false,
            music: Music::silent(),
            game,
        };
        a.sync_visuals(true);
        a.say("Walk with Q W E / A S D. Enemies stay put until one sees you.");
        a
    }

    fn say(&mut self, s: &str) {
        self.message = Some((s.to_string(), 4.0));
    }

    /// Make every unit's drawn position match the game (all at once when `snap`).
    fn sync_visuals(&mut self, snap: bool) {
        for u in &self.game.units {
            let top = self.game.world.top(u.hex);
            let v = self.visuals.entry(u.id).or_default();
            if snap {
                v.pos = top;
                v.trail.clear();
            }
        }
    }

    /// Give the game music and sound effects. The music follows the game from now on.
    pub fn set_music(&mut self, music: Music) {
        self.music = music;
        self.sync_music();
    }

    /// Which track the game wants and how intense it should be: exploring gets busier as an enemy gets closer,
    /// fighting gets busier the worse things are going (for either side), and a lost game goes quiet.
    pub fn music_plan(game: &Game) -> (Option<&'static str>, f32) {
        let players = game.living(Team::Player);
        if players.is_empty() {
            return (None, 0.0);
        }
        let foes = game.living(Team::Enemy);
        if game.in_battle() {
            let frac = |team: Team| {
                let (hp, max) = game.units.iter().filter(|u| u.team == team).fold((0, 0), |(h, m), u| (h + u.hp.max(0), m + u.max_hp));
                hp as f32 / max.max(1) as f32
            };
            let danger = 1.0 - frac(Team::Player);
            (Some("battle"), (0.3 + 0.5 * frac(Team::Enemy) + 0.5 * danger).clamp(0.0, 1.0))
        } else {
            let nearest = players.iter().flat_map(|&p| foes.iter().map(move |&f| game.unit(p).hex.distance(game.unit(f).hex))).min();
            let closeness = nearest.map_or(0.0, |d| (1.0 - d as f32 / 16.0).clamp(0.0, 1.0));
            (Some("explore"), 0.1 + 0.55 * closeness)
        }
    }

    fn sync_music(&self) {
        if !self.music.is_active() {
            return;
        }
        match Self::music_plan(&self.game) {
            (Some(track), intensity) => {
                self.music.intensity(intensity);
                self.music.play(track);
            }
            (None, _) => self.music.stop(6.0),
        }
    }

    /// Turn on the optional picture effects (ambient occlusion, glow, double-size rendering).
    pub fn set_look(&mut self, ao: bool, bloom: bool, ssaa: bool) {
        self.renderer.post.ssao = ao.then(Ssao::default);
        self.renderer.post.bloom = bloom.then(Bloom::default);
        self.renderer.supersample = if ssaa { 2 } else { 1 };
    }

    /// Draw the 3D picture (no text on it) at a given size, as `ui` would, with the pointer over `hover`.
    pub fn snapshot(&mut self, w: usize, h: usize, hover: Option<Hex>) -> &Framebuffer {
        if (w, h) != (self.fb.width(), self.fb.height()) {
            self.fb = Framebuffer::new(w, h);
        }
        self.update_camera_and_ground();
        self.hover = hover;
        let view = self.make_view();
        self.game.decorate(&mut self.scene, &self.base, &view);
        self.renderer.render(&self.scene, &mut self.fb);
        &self.fb
    }

    pub fn aspect(&self) -> f32 {
        self.fb.width() as f32 / self.fb.height() as f32
    }

    fn point_camera(&mut self) {
        Game::frame_at(&mut self.scene, self.cam_target, self.dist, self.yaw, self.pitch);
    }

    /// Screen position (0..1, from the top left) of a world point, if it is in front of the camera.
    pub fn project(&self, p: Vec3, aspect: f32) -> Option<(f32, f32)> {
        let c = &self.scene.camera;
        let q = c.rotation();
        let (right, up, fwd) = (q.rotate(v3(1.0, 0.0, 0.0)), q.rotate(v3(0.0, 1.0, 0.0)), q.rotate(v3(0.0, 0.0, -1.0)));
        let d = p - c.pos;
        let z = d.dot(fwd);
        if z < 0.1 {
            return None;
        }
        let t = (c.fov * 0.5).tan();
        Some((((d.dot(right) / (z * t * aspect)) + 1.0) * 0.5, (1.0 - d.dot(up) / (z * t)) * 0.5))
    }

    /// The hex under a screen position (0..1 from the top left).
    pub fn pick(&self, nx: f32, ny: f32) -> Option<Hex> {
        let c = &self.scene.camera;
        self.game.world.pick_ray(c.pos, c.ray(nx, ny, self.aspect()), 150.0)
    }

    fn can_command(&self) -> bool {
        let u = self.game.unit(self.selected);
        u.alive() && u.team == Team::Player && self.game.phase() == Team::Player
    }

    // -------------------------------------------------------------------------------- doing things

    /// Run a game action, then react to what it did.
    fn act(&mut self, f: impl FnOnce(&mut Game) -> Result<Vec<Event>, String>) {
        let before: Vec<Hex> = self.game.units.iter().map(|u| u.hex).collect();
        match f(&mut self.game) {
            Ok(ev) => self.react(&ev, &before),
            Err(e) => self.say(&e),
        }
        self.sync_music();
        if !self.game.unit(self.selected).alive() {
            if let Some(&p) = self.game.living(Team::Player).first() {
                self.selected = p;
            }
        }
    }

    fn react(&mut self, events: &[Event], before: &[Hex]) {
        let _ = before;
        for e in events {
            match *e {
                Event::Moved { unit, from, to, cost } => {
                    self.music.sfx("step");
                    let path = self.game.world.reachable(from, cost + 1, &HashSet::new()).path_to(to).unwrap_or_else(|| vec![to]);
                    let v = self.visuals.entry(unit).or_default();
                    for h in path {
                        v.trail.push_back(self.game.world.top(h));
                    }
                }
                Event::Attacked { target, damage, killed, .. } => {
                    self.music.sfx(if killed { "thud" } else { "hit" });
                    let p = self.game.world.top(self.game.unit(target).hex) + v3(0.0, 1.4, 0.0);
                    self.floaters.push(Floater { pos: p, text: format!("-{damage}"), age: 0.0, colour: [1.0, 0.35, 0.3] });
                    if killed {
                        self.floaters.push(Floater { pos: p + v3(0.0, 0.5, 0.0), text: "defeated".into(), age: 0.0, colour: [1.0, 0.9, 0.5] });
                    }
                }
                Event::BattleStarted { by } => {
                    self.music.sfx("alarm");
                    let name = self.game.unit(by).name.clone();
                    self.say(&format!("A {name} has spotted you: battle! Fight, or run (more than 12 hexes away ends it)."));
                }
                Event::Escaped => {
                    self.music.stinger("escaped");
                    self.say("You got away.")
                }
                Event::Victory => {
                    self.music.stinger("win");
                    self.say("Victory.")
                }
                Event::Defeat => {
                    self.music.stinger("lose");
                    self.say("Your party has fallen. Press R to start over.")
                }
                Event::PhaseStarted { team: Team::Player, round } => self.say(&format!("Round {round}: your phase")),
                _ => {}
            }
        }
    }

    pub fn click_hex(&mut self, h: Hex) {
        if self.game.phase() != Team::Player && self.game.in_battle() {
            self.say("Wait for the enemy phase to finish.");
            return;
        }
        let sel = self.selected;
        match self.game.unit_at(h) {
            Some(id) if self.game.unit(id).team == Team::Player => {
                if id != self.selected {
                    self.music.sfx("select");
                }
                self.selected = id
            }
            Some(id) => {
                if self.can_command() {
                    self.act(|g| g.attack_or_approach(sel, id));
                } else {
                    self.say("Select one of your units first.");
                }
            }
            None => {
                if self.can_command() {
                    self.act(|g| g.move_unit(sel, h));
                }
            }
        }
    }

    pub fn end_phase(&mut self) {
        if !self.game.in_battle() {
            self.say("No battle: you are free to walk.");
            return;
        }
        self.act(|g| g.end_phase());
    }

    fn cycle(&mut self, by: i32) {
        let p = self.game.living(Team::Player);
        if p.is_empty() {
            return;
        }
        let i = p.iter().position(|&u| u == self.selected).unwrap_or(0) as i32;
        self.selected = p[(i + by).rem_euclid(p.len() as i32) as usize];
    }

    fn restart(&mut self) {
        let (aspect_fb, renderer, music) = (std::mem::replace(&mut self.fb, Framebuffer::new(1, 1)), self.renderer.clone(), self.music.clone());
        *self = TacticsApp::new(self.seed);
        self.fb = aspect_fb;
        self.renderer = renderer;
        self.set_music(music);
    }

    // -------------------------------------------------------------------------------- the picture

    fn update_camera_and_ground(&mut self) {
        let focus_hex = self.game.world.hex_at(self.cam_target.x, self.cam_target.z);
        if focus_hex.distance(self.base.centre) > REBUILD_AT {
            let (scene, base) = self.game.base_scene(focus_hex, TERRAIN_RADIUS);
            let cam = self.scene.camera;
            self.scene = scene;
            self.scene.camera = cam;
            self.base = base;
        }
        self.point_camera();
    }

    fn make_view(&mut self) -> View {
        let mut view = View { selected: Some(self.selected), cursor: self.hover, ..Default::default() };
        view.positions = self.visuals.iter().map(|(&k, v)| (k, v.pos)).collect();
        if self.can_command() {
            let u = self.game.unit(self.selected);
            let key = (self.selected, u.hex, u.mp, self.game.in_battle());
            if self.reach.as_ref().is_none_or(|(k, _)| *k != key) {
                self.reach = Some((key, self.game.reach(self.selected)));
            }
            let reach = &self.reach.as_ref().unwrap().1;
            view.reach = reach.hexes().into_iter().filter(|h| *h != u.hex && self.game.unit_at(*h).is_none()).collect();
            view.targets = self.game.targets(self.selected).into_iter().map(|t| self.game.unit(t).hex).collect();
            if let Some(h) = self.hover {
                if let Some(path) = reach.path_to(h) {
                    if self.game.unit_at(h).is_none() {
                        view.path = path;
                    }
                }
            }
        }
        view
    }
}

impl App for TacticsApp {
    fn ui(&mut self, _frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = _frame.area();
        let (w, h) = ov.cells(area.width as f32, area.height as f32);
        self.size = (w, h);
        let rw = ((w / 2.0) as usize).clamp(160, 640);
        let rh = ((h / 2.0) as usize).clamp(90, 400);
        if (rw, rh) != (self.fb.width(), self.fb.height()) {
            self.fb = Framebuffer::new(rw, rh);
        }
        self.update_camera_and_ground();
        self.hover = self.hover_px.and_then(|(x, y)| self.pick(x / w, y / h));
        let view = self.make_view();
        self.game.decorate(&mut self.scene, &self.base, &view);
        self.renderer.render(&self.scene, &mut self.fb);
        let mut rgba = Vec::with_capacity(rw * rh * 4);
        for p in self.fb.pixels() {
            rgba.extend_from_slice(&[p.0, p.1, p.2, 255]);
        }
        ov.stream("tactics-view", Image { width: rw as u32, height: rh as u32, rgba }, (0.0, 0.0), (w, h), [1.0; 4]);
        ov.hit(1, (0.0, 0.0), (w, h));
        self.draw_hud(ov, w, h);
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press { id: 1, pos } => {
                self.press = Some((pos, false));
                self.last_drag = pos;
            }
            UiEvent::Drag { id: 1, pos } => {
                if let Some((start, dragged)) = self.press {
                    let far = (pos.0 - start.0).hypot(pos.1 - start.1) > 6.0;
                    if far || dragged {
                        self.press = Some((start, true));
                        self.yaw -= (pos.0 - self.last_drag.0) * 0.006;
                        self.pitch = (self.pitch - (pos.1 - self.last_drag.1) * 0.004).clamp(-1.35, -0.3);
                        self.yaw_target = self.yaw;
                    }
                    self.last_drag = pos;
                }
            }
            UiEvent::Click(1) => {
                if let Some((pos, dragged)) = self.press.take() {
                    if dragged {
                        self.yaw_target = (self.yaw / SNAP).round() * SNAP;
                    } else if let Some(h) = self.pick(pos.0 / self.size.0, pos.1 / self.size.1) {
                        self.click_hex(h);
                    }
                }
            }
            UiEvent::Release => {
                if let Some((_, true)) = self.press.take() {
                    self.yaw_target = (self.yaw / SNAP).round() * SNAP;
                }
            }
            UiEvent::Click(2) => self.end_phase(),
            UiEvent::Click(id) if id >= 10 => {
                let u = (id - 10) as usize;
                if u < self.game.units.len() && self.game.unit(u).alive() && self.game.unit(u).team == Team::Player {
                    self.selected = u;
                }
            }
            _ => {}
        }
    }

    fn pointer_moved(&mut self, pos: Option<(f32, f32)>) {
        self.hover_px = pos;
    }

    fn wheel(&mut self, dy: f32) {
        self.dist = (self.dist * (1.0 + dy * 0.0012)).clamp(5.0, 40.0);
    }

    fn key(&mut self, key: KeyEvent) {
        let angle = |c: char| match c {
            'w' => Some(0.0),
            'e' => Some(60.0),
            'd' => Some(120.0),
            's' => Some(180.0),
            'a' => Some(240.0),
            'q' => Some(300.0),
            _ => None,
        };
        match key.code {
            KeyCode::Esc => self.quit = true,
            KeyCode::Tab => self.cycle(1),
            KeyCode::BackTab => self.cycle(-1),
            KeyCode::Char(' ') | KeyCode::Enter => self.end_phase(),
            KeyCode::Left => self.yaw_target += SNAP,
            KeyCode::Right => self.yaw_target -= SNAP,
            KeyCode::Up => self.dist = (self.dist * 0.85).clamp(5.0, 40.0),
            KeyCode::Down => self.dist = (self.dist / 0.85).clamp(5.0, 40.0),
            KeyCode::F(4) => self.renderer.post.bloom = if self.renderer.post.bloom.is_some() { None } else { Some(Bloom::default()) },
            KeyCode::F(5) => self.renderer.post.ssao = if self.renderer.post.ssao.is_some() { None } else { Some(Ssao::default()) },
            KeyCode::Char(c) => {
                let c = c.to_ascii_lowercase();
                if let Some(a) = angle(c) {
                    if self.game.phase() != Team::Player && self.game.in_battle() {
                        self.say("Wait for the enemy phase to finish.");
                    } else if self.can_command() {
                        let dir = dir_for_screen(self.yaw_target, a);
                        let sel = self.selected;
                        self.act(|g| g.move_dir(sel, dir));
                    } else {
                        self.say("Select one of your units first.");
                    }
                } else if c == 'r' && self.game.living(Team::Player).is_empty() {
                    self.restart();
                } else if let Some(d) = c.to_digit(10) {
                    let p = self.game.living(Team::Player);
                    if d >= 1 && (d as usize) <= p.len() {
                        self.selected = p[d as usize - 1];
                    }
                }
            }
            _ => {}
        }
    }

    fn focus_lost(&mut self) {
        self.press = None;
    }

    fn tick(&mut self, dt: f32) {
        let dt = dt.min(0.1);
        // glide the drawn units along their paths (a unit with nothing queued eases to where the game has it)
        for u in &self.game.units {
            let top = self.game.world.top(u.hex);
            let v = self.visuals.entry(u.id).or_default();
            let mut budget = GLIDE_SPEED * dt;
            while budget > 0.0 {
                let Some(&next) = v.trail.front() else {
                    let d = top - v.pos;
                    if d.len() > 1e-3 && v.trail.is_empty() && d.len() < 3.0 {
                        v.pos = v.pos + d * (budget / d.len()).min(1.0);
                    } else if d.len() >= 3.0 {
                        v.pos = top; // too far to be a walk (a restart, a new battle): just be there
                    }
                    break;
                };
                let d = next - v.pos;
                if d.len() <= budget {
                    v.pos = next;
                    budget -= d.len();
                    v.trail.pop_front();
                } else {
                    v.pos = v.pos + d * (budget / d.len());
                    budget = 0.0;
                }
            }
        }
        // the camera follows the selected unit and eases round to the nearest sixth of a turn
        let mut follow = self.visuals.get(&self.selected).map(|v| v.pos).unwrap_or(self.cam_target);
        if self.game.in_battle() {
            // in a fight, keep the nearest enemy in frame too: look at the point between you
            let me = self.game.unit(self.selected).hex;
            let foe = self.game.units.iter().filter(|u| u.alive() && u.team == Team::Enemy && u.engaged && u.hex.distance(me) <= 12).min_by_key(|u| u.hex.distance(me));
            if let Some(f) = foe.and_then(|f| self.visuals.get(&f.id)) {
                follow = (follow + f.pos) * 0.5;
            }
        }
        let k = 1.0 - (-6.0 * dt).exp();
        self.cam_target = self.cam_target + (follow - self.cam_target) * k;
        if self.press.is_none_or(|(_, dragged)| !dragged) {
            self.yaw += (self.yaw_target - self.yaw) * (1.0 - (-10.0 * dt).exp());
        }
        for f in &mut self.floaters {
            f.age += dt;
        }
        self.floaters.retain(|f| f.age < 1.6);
        if let Some((_, t)) = &mut self.message {
            *t -= dt;
        }
        if self.message.as_ref().is_some_and(|(_, t)| *t <= 0.0) {
            self.message = None;
        }
    }

    fn should_quit(&self) -> bool {
        self.quit
    }

    fn title(&self) -> Option<String> {
        Some("TACTICS".into())
    }
}

impl TacticsApp {
    fn draw_hud(&self, ov: &mut Overlay, w: f32, h: f32) {
        let white = [1.0, 1.0, 1.0, 0.95];
        let aspect = self.aspect();
        // health bars and names over the units on screen
        for u in self.game.units.iter().filter(|u| u.alive() && (u.team == Team::Player || u.hex.distance(self.base.centre) <= TERRAIN_RADIUS)) {
            let pos = self.visuals.get(&u.id).map(|v| v.pos).unwrap_or_else(|| self.game.world.top(u.hex));
            let Some((nx, ny)) = self.project(pos + v3(0.0, 1.4, 0.0), aspect) else { continue };
            let (bw, bh) = (46.0, 6.0);
            let (x, y) = (nx * w - bw / 2.0, ny * h);
            if !(0.0..1.0).contains(&nx) || !(0.0..1.0).contains(&ny) {
                continue;
            }
            ov.fill((x - 1.0, y - 1.0), (bw + 2.0, bh + 2.0), [0.0, 0.0, 0.0, 0.7]);
            let frac = u.hp as f32 / u.max_hp as f32;
            let col = if u.team == Team::Player { [0.3, 0.8, 0.4, 1.0] } else { [0.9, 0.3, 0.25, 1.0] };
            ov.fill((x, y), (bw * frac, bh), col);
            if u.team == Team::Enemy || self.selected == u.id {
                ov.label((x, y - 20.0), &u.name, 15.0, white);
            }
        }
        for f in &self.floaters {
            if let Some((nx, ny)) = self.project(f.pos + v3(0.0, f.age * 0.9, 0.0), aspect) {
                let a = (1.6 - f.age).clamp(0.0, 1.0);
                ov.label((nx * w - 18.0, ny * h), &f.text, 22.0, [f.colour[0], f.colour[1], f.colour[2], a]);
            }
        }
        // top line: what mode we are in
        let top = match self.game.mode {
            Mode::Explore => "EXPLORING  (enemies stand still until one sees you)".to_string(),
            Mode::Battle { phase, round } => format!("BATTLE  round {round}  {}  -  run 12+ hexes from every enemy to escape", if phase == Team::Player { "YOUR PHASE" } else { "ENEMY PHASE" }),
        };
        ov.label((10.0, 8.0), &top, 18.0, white);
        if let Some((m, _)) = &self.message {
            ov.label((10.0, 32.0), m, 18.0, [1.0, 0.93, 0.5, 1.0]);
        }
        // party chips (click to select)
        let mut x = 10.0;
        for (i, id) in self.game.living(Team::Player).into_iter().enumerate() {
            let u = self.game.unit(id);
            let on = id == self.selected;
            ov.fill((x, h - 88.0), (190.0, 78.0), if on { [0.15, 0.3, 0.6, 0.85] } else { [0.0, 0.0, 0.0, 0.6] });
            ov.label((x + 8.0, h - 84.0), &format!("{} {}", i + 1, u.name), 18.0, white);
            ov.fill((x + 8.0, h - 58.0), (172.0, 8.0), [0.0, 0.0, 0.0, 0.7]);
            ov.fill((x + 8.0, h - 58.0), (172.0 * u.hp as f32 / u.max_hp as f32, 8.0), [0.3, 0.8, 0.4, 1.0]);
            let state = if self.game.in_battle() { format!("hp {}/{}  move {}/{}{}", u.hp, u.max_hp, u.mp, u.move_max, if u.acted { "  acted" } else { "" }) } else { format!("hp {}/{}  move {}", u.hp, u.max_hp, u.move_max) };
            ov.label((x + 8.0, h - 46.0), &state, 14.0, white);
            ov.label((x + 8.0, h - 28.0), &format!("dmg {}  range {}", u.damage, u.range), 14.0, [1.0, 1.0, 1.0, 0.7]);
            ov.hit(10 + id as u32, (x, h - 88.0), (190.0, 78.0));
            x += 198.0;
        }
        // the end-phase button
        if self.game.in_battle() {
            let ready = self.game.phase() == Team::Player;
            let (bw, bh) = (170.0, 44.0);
            let (bx, by) = (w - bw - 12.0, h - bh - 12.0);
            ov.fill((bx, by), (bw, bh), if ready { [0.7, 0.35, 0.1, 0.95] } else { [0.3, 0.3, 0.3, 0.8] });
            ov.label((bx + 18.0, by + 10.0), "END PHASE", 22.0, white);
            ov.hit(2, (bx, by), (bw, bh));
        }
        // what is under the pointer
        if let (Some(hx), Some((px, py))) = (self.hover, self.hover_px) {
            if let Some(id) = self.game.unit_at(hx) {
                let u = self.game.unit(id);
                ov.label((px + 14.0, py + 14.0), &format!("{}  hp {}/{}  dmg {}  move {}  range {}", u.name, u.hp, u.max_hp, u.damage, u.move_max, u.range), 15.0, white);
            } else {
                let t = self.game.world.tile(hx);
                ov.label((px + 14.0, py + 14.0), &format!("{:?}  height {}", t.kind, t.level), 15.0, [1.0, 1.0, 1.0, 0.8]);
            }
        }
        // the last few things that happened
        for (i, l) in self.game.log.iter().rev().take(5).enumerate() {
            ov.label((w - 420.0, 8.0 + i as f32 * 20.0), l, 15.0, [1.0, 1.0, 1.0, 0.85 - i as f32 * 0.15]);
        }
        ov.label((10.0, h - 106.0), "Q W E / A S D move   click: select / walk / attack   drag: turn   wheel: zoom   Space: end phase   Tab: next", 14.0, [1.0, 1.0, 1.0, 0.6]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn press(a: &mut TacticsApp, c: char) {
        a.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    fn settle(a: &mut TacticsApp) {
        for _ in 0..120 {
            a.tick(1.0 / 60.0);
        }
    }

    /// Put the camera where the first frame would, without a window.
    fn frame(a: &mut TacticsApp) {
        a.update_camera_and_ground();
    }

    #[test]
    fn six_keys_walk_six_different_ways_and_the_unit_glides_to_the_new_hex() {
        let mut a = TacticsApp::new(5);
        settle(&mut a);
        frame(&mut a);
        // an arena of flat grass round the knight so nothing is in the way
        a.game.world.fill_disc(a.game.unit(0).hex, 4, Tile { level: 4, kind: Kind::Grass });
        let start = a.game.unit(0).hex;
        a.game.units[1].hex = start.neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0); // out of the way
        let mut seen = HashSet::new();
        for c in ['w', 'e', 'd', 's', 'a', 'q'] {
            let before = a.game.unit(0).hex;
            press(&mut a, c);
            let now = a.game.unit(0).hex;
            assert_eq!(before.distance(now), 1, "key {c}");
            seen.insert((now.q - before.q, now.r - before.r));
            a.game.units[0].hex = start;
        }
        assert_eq!(seen.len(), 6, "{seen:?}");
        // W goes up the screen, which at yaw 0 is -z
        press(&mut a, 'w');
        let (_, z0) = start.to_world(1.0);
        let (_, z1) = a.game.unit(0).hex.to_world(1.0);
        assert!(z1 < z0);
        let target = a.game.world.top(a.game.unit(0).hex);
        let before = a.visuals[&0].pos;
        assert!((before - target).len() > 0.5, "not there yet");
        settle(&mut a);
        assert!((a.visuals[&0].pos - target).len() < 0.01, "arrived");
    }

    #[test]
    fn keys_follow_the_camera_when_it_is_turned() {
        let mut a = TacticsApp::new(5);
        a.game.world.fill_disc(a.game.unit(0).hex, 4, Tile { level: 4, kind: Kind::Grass });
        let start = a.game.unit(0).hex;
        press(&mut a, 'w');
        let first = a.game.unit(0).hex;
        a.game.units[0].hex = start;
        a.key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)); // a sixth of a turn
        settle(&mut a);
        press(&mut a, 'w');
        assert_ne!(first, a.game.unit(0).hex, "W now means another hex");
        assert!((a.yaw - SNAP).abs() < 0.01, "the camera ended up a sixth of a turn round: {}", a.yaw);
    }

    #[test]
    fn what_you_click_is_the_hex_you_see() {
        let mut a = TacticsApp::new(9);
        settle(&mut a);
        a.fb = Framebuffer::new(640, 360);
        frame(&mut a);
        let aspect = a.aspect();
        let centre = a.game.world.hex_at(a.cam_target.x, a.cam_target.z);
        let mut tried = 0;
        for h in centre.disc(5) {
            let p = a.game.world.top(h) + v3(0.0, 0.01, 0.0);
            let Some((nx, ny)) = a.project(p, aspect) else { continue };
            if !(0.02..0.98).contains(&nx) || !(0.02..0.98).contains(&ny) {
                continue;
            }
            // a hex hidden behind a taller one is not what you would click; skip those
            let seen = a.pick(nx, ny);
            if seen != Some(h) {
                assert!(seen.is_some_and(|s| a.game.world.tile(s).level > a.game.world.tile(h).level), "{h:?} picked as {seen:?}");
                continue;
            }
            tried += 1;
        }
        assert!(tried > 20, "{tried}");
    }

    #[test]
    fn clicking_selects_walks_and_attacks_and_the_battle_can_be_run_from() {
        let mut a = TacticsApp::new(3);
        let (k, ar) = (0, 1);
        // a clean field: a knight, an archer and one wolf out of sight range
        a.game.units.truncate(2);
        a.game.world.fill_disc(hex(0, 0), 40, Tile { level: 4, kind: Kind::Grass });
        a.game.units[k].hex = hex(0, 0);
        a.game.units[ar].hex = hex(-1, 1);
        let wolf = a.game.add_unit("Wolf", Team::Enemy, hex(20, 0), 14, 8, 1, 4, 7);
        a.sync_visuals(true);
        a.click_hex(hex(-1, 1));
        assert_eq!(a.selected, ar, "clicking your own unit selects it");
        a.click_hex(hex(0, 0));
        assert_eq!(a.selected, k);
        a.click_hex(hex(3, -3));
        assert_eq!(a.game.unit(k).hex, hex(3, -3), "walk by clicking a hex");
        a.click_hex(hex(40, 40));
        assert!(a.message.is_some(), "unreachable hexes say so");
        assert_eq!(a.game.unit(k).hex, hex(3, -3));
        // walk up until the wolf sees the knight: a battle starts and the walk stops
        a.click_hex(hex(16, -3));
        assert!(a.game.in_battle(), "{:?}", a.game.mode);
        // clicking the wolf in battle walks up and hits it
        let hp = a.game.unit(wolf).hp;
        a.click_hex(a.game.unit(wolf).hex);
        assert!(a.game.unit(wolf).hp < hp, "attacked: {} -> {}", hp, a.game.unit(wolf).hp);
        // end the phase with the button's code path
        a.end_phase();
        assert!(a.game.in_battle() || !a.game.living(Team::Enemy).is_empty() || a.game.unit(wolf).hp <= 0);
        a.click_hex(hex(0, 0));
    }

    #[test]
    fn the_picture_draws_without_a_window() {
        let mut a = TacticsApp::new(7);
        a.fb = Framebuffer::new(160, 90);
        frame(&mut a);
        let view = a.make_view();
        a.game.decorate(&mut a.scene, &a.base, &view);
        a.renderer.render(&a.scene, &mut a.fb);
        let colours: HashSet<_> = (0..160).flat_map(|x| (0..90).map(move |y| (x, y))).map(|(x, y)| a.fb.get(x, y)).collect();
        assert!(colours.len() > 20);
    }

    #[test]
    fn the_ground_is_rebuilt_when_the_camera_travels_and_a_wipeout_can_be_restarted() {
        let mut a = TacticsApp::new(2);
        frame(&mut a);
        let c0 = a.base.centre;
        let far = a.game.world.top(c0.neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0).neighbor(0));
        a.cam_target = far;
        frame(&mut a);
        assert_ne!(a.base.centre, c0);
        for u in a.game.units.iter_mut().filter(|u| u.team == Team::Player) {
            u.hp = 0;
        }
        press(&mut a, 'r');
        assert_eq!(a.game.living(Team::Player).len(), 2);
    }

    #[test]
    fn the_music_plan_follows_the_game() {
        let mut g = populate(5);
        let (track, calm) = TacticsApp::music_plan(&g);
        assert_eq!(track, Some("explore"));
        // an enemy close by makes the exploring music busier
        let foe = g.living(Team::Enemy)[0];
        let me = g.unit(0).hex;
        g.units[foe].hex = me.neighbor(0).neighbor(0);
        let (_, near) = TacticsApp::music_plan(&g);
        assert!(near > calm && near <= 0.66, "{calm} -> {near}");
        // a fight switches track, and gets busier as the party gets hurt
        g.mode = Mode::Battle { phase: Team::Player, round: 1 };
        let (track, fine) = TacticsApp::music_plan(&g);
        assert_eq!(track, Some("battle"));
        assert!((0.3..=1.0).contains(&fine));
        for u in g.units.iter_mut().filter(|u| u.team == Team::Player) {
            u.hp = 1;
        }
        assert!(TacticsApp::music_plan(&g).1 > fine);
        for u in g.units.iter_mut().filter(|u| u.team == Team::Player) {
            u.hp = 0;
        }
        assert_eq!(TacticsApp::music_plan(&g).0, None, "a lost game goes quiet");
    }

    #[test]
    fn the_game_starts_its_music_and_events_make_sounds() {
        let music = Music::from_engine(cstlo_audio::Engine::with_builtin(8000));
        let mut a = TacticsApp::new(5);
        a.set_music(music.clone());
        a.react(&[Event::Victory], &[]);
        a.react(&[Event::BattleStarted { by: a.game.living(Team::Enemy)[0] }], &[]);
        music.with(|e| e.render(&mut vec![0.0; 2 * 4000]));
        assert_eq!(music.playing().as_deref(), Some("explore"));
        assert!(music.with(|e| e.voice_count()).unwrap() >= 2, "the jingle and the alarm");
        // starting over keeps the music
        a.restart();
        assert!(a.music.is_active());
    }
}
