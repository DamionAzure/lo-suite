//! Game state and the generic rules machinery: movement, collision, doors, enemies, level
//! progression. What items *do*, what pickups give and how tough enemies are is **data** declared
//! in the `World` (see `item.rs` / `rules.rs`) and extended with event hooks and [`Ctx`] scripts.
//! No terminal code in here, so everything can be driven (and tested) headlessly:
//! `step(dt, &input)` then `render(&mut fb)`.

use crate::color::Rgb;
use crate::ctx::Ctx;
use crate::faction::Faction;
use crate::hud::{Hud, HudData, LockOn};
use crate::input::Input;
use crate::item::{Action, Effect, Hitscan, Item, Pickup, Track};
use crate::level::{EnemyKind, KeyColor, Level};
use crate::math::Vec2;
use crate::projectile::{Projectile, ProjectileKind, MAX_TETHERS};
use crate::raycast;
use crate::raster::TriRenderer;
use crate::quality::{Governor, Quality, RenderStats, Tier};
use crate::render::{Framebuffer, Rasterizer, Renderer, View};
use crate::waves::WavePhase;
use crate::world::{CameraMode, RasterizerKind};
use crate::rules::{AllyStyle, EnemyStats, Event};
use crate::sprite::{Sprite, SpriteKind};
use crate::world::World;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;

/// A unit on the field: an enemy, a boss or an ally (see [`Faction`]).
#[derive(Clone, Debug)]
struct EnemyState {
    kind: EnemyKind,
    faction: Faction,
    sprite_index: usize,
    health: i32,
    max_health: i32,
    cooldown: f64,
    shoot_cooldown: f64,
    path_timer: f64,
    waypoint: Option<(i32, i32)>,
    alerted: bool,
    /// Knockback velocity (tiles/s), dying away under drag.
    vel: Vec2,
}

/// Something a projectile or a DamageRay can hurt.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Player,
    /// An index into `Game::enemies`.
    Unit(usize),
}

/// A projectile in flight.
#[derive(Clone, Copy, Debug)]
struct Shot {
    spec: Projectile,
    pos: Vec2,
    /// Height above the ground.
    z: f64,
    dir: Vec2,
    age: f64,
    /// Seconds until its next volley of DamageRays.
    pulse: f64,
    /// Vertical speed (tiles/s, up) and bounces left, for ballistic shots (gravity / lob / bounces).
    vz: f64,
    bounces: u8,
    /// DamageRays currently stuck to a hostile (sticky emitters only).
    tethers: [Tether; MAX_TETHERS],
}

/// One DamageRay attached to a target.
#[derive(Clone, Copy, Debug)]
struct Tether {
    target: Option<Target>,
    /// Seconds the target has been out of sight.
    blind: f64,
    /// Fractional damage carried over between frames.
    acc: f64,
}

const NO_TETHER: Tether = Tether { target: None, blind: 0.0, acc: 0.0 };

/// A DamageRay, kept around for a moment so it can be drawn (the damage is already done).
#[derive(Clone, Copy, Debug)]
struct RayFx {
    from: Vec2,
    from_z: f64,
    to: Vec2,
    to_z: f64,
    ttl: f64,
}

/// The flash of a detonation.
#[derive(Clone, Copy, Debug)]
struct BlastFx {
    kind: SpriteKind,
    pos: Vec2,
    z: f64,
    ttl: f64,
    total: f64,
    radius: f64,
}

/// Most projectiles allowed in flight at once (a runaway script can't bog the game down).
const MAX_SHOTS: usize = 96;

/// Whether the game is running, lost, or finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Playing, Defeated, Won }

/// One-shot inputs that arrived before a physics tick was due; the next tick consumes them.
#[derive(Clone, Copy, Debug, Default)]
struct Pending {
    fire: bool,
    use_: bool,
    jump: bool,
    look: (f64, f64),
}

/// Physics runs at a fixed 120 Hz whatever the frame rate: the game plays identically at 30, 60 or 144 fps,
/// and a long frame becomes several small steps instead of one big one that could skip through a wall.
pub const TICK: f64 = 1.0 / 120.0;
/// The most ticks one frame may run (a stall is forgiven instead of spiralling).
const MAX_TICKS: usize = 24;

pub struct Game {
    world: World,
    level_idx: usize,
    cur: Rc<Level>,
    pos: Vec2,
    angle: f64,
    alive: Vec<bool>,
    runtime_sprites: Vec<Sprite>,
    enemies: Vec<EnemyState>,
    door_open: Vec<f64>,
    door_dir: Vec<i8>,
    door_timer: Vec<f64>,
    keys: Vec<KeyColor>,
    health: i32,
    use_cooldown: f64,
    noise: f64,
    collected: usize,
    selected_hotbar: usize,
    show_map: bool,
    phase: Phase,
    message: Option<(String, f64)>,
    renderer: Box<dyn Rasterizer>,
    /// Time not yet consumed by a fixed physics tick, and the one-shot inputs waiting for the next tick.
    acc: f64,
    /// Seconds of play, for animated sprite pictures.
    anim_clock: f64,
    pending: Pending,
    /// The player's momentum (when the world has [`Momentum`](crate::physics::Momentum)) and knockback velocity.
    vel: Vec2,
    kick: Vec2,
    /// The camera at the start of the last tick, to blend toward the current one between ticks.
    prev_pos: Vec2,
    prev_angle: f64,
    prev_eye: f64,
    alpha: f64,
    /// Frame rate, quality and the optional frame-time governor (see [`crate::quality`]).
    fps: u32,
    quality: Quality,
    governor: Option<Governor>,
    /// The 3D view when it is drawn at a different size from the window (supersampling, reduced scale).
    scene: Option<Framebuffer>,
    /// Adaptive anti-aliasing last frame: (tiles redrawn, tiles in the frame).
    aa_tiles: (usize, usize),
    /// Radians the view is tilted up (negative: down).
    pitch: f64,
    wave: u32,
    wave_phase: WavePhase,
    wave_rr: usize,
    hud: Hud,
    vars: HashMap<String, String>,
    /// Screen tint after being hurt or picking something up: (color, seconds left, total).
    flash: Option<(Rgb, f64, f64)>,
    events: Vec<Event>,
    finish_requested: bool,
    /// Index (into `enemies`) of the enemy the reticle is locked onto.
    target: Option<usize>,
    /// Height of the player's feet above the ground, vertical speed, and whether they are standing on something.
    z: f64,
    vz: f64,
    grounded: bool,
    /// The camera lags behind the feet when stepping up or down, so stairs glide instead of snapping.
    view_offset: f64,
    shots: Vec<Shot>,
    /// Player projectiles still waiting to leave (the rest of a volley): (seconds to go, spec, angle offset).
    volley: Vec<(f64, Projectile, f64)>,
    rays: Vec<RayFx>,
    blasts: Vec<BlastFx>,
    /// Seconds left in the current dodge roll, and the direction it goes.
    dodge_left: f64,
    dodge_dir: Vec2,
    /// Seconds until the next roll is allowed.
    dodge_cooldown: f64,
    /// Seconds during which nothing can hurt the player.
    invuln: f64,
    /// The direction the player last moved in.
    move_dir: Vec2,
}

impl Game {
    /// Checks every level (reporting mistakes as a readable error) and starts on the first.
    pub fn new(mut world: World) -> io::Result<Self> {
        if world.levels.is_empty() {
            return Err(invalid("the world has no levels — add one with `World::level(..)` or `World::levels(..)`".into()));
        }
        for level in &world.levels {
            level.validate().map_err(|e| invalid(format!("level '{}': {e}", level.name())))?;
        }
        resolve_items(&mut world)?;
        let first = &world.levels[0];
        let mut renderer = make_rasterizer(world.rasterizer, first, world.lighting, &world.sprite_art);
        renderer.configure(&world.quality);
        let (fps, quality) = (world.fps, world.quality);
        let governor = world.adaptive.then(|| Governor::new(fps, quality.aa));
        let mut game = Game {
            acc: 0.0,
            anim_clock: 0.0,
            pending: Pending::default(),
            vel: Vec2::new(0.0, 0.0),
            kick: Vec2::new(0.0, 0.0),
            prev_pos: first.spawn_pos(),
            prev_angle: first.spawn_facing().radians(),
            prev_eye: 0.0,
            alpha: 0.0,
            fps,
            quality,
            governor,
            scene: None,
            aa_tiles: (0, 0),
            pos: first.spawn_pos(),
            angle: first.spawn_facing().radians(),
            alive: Vec::new(),
            runtime_sprites: Vec::new(),
            enemies: Vec::new(),
            door_open: Vec::new(),
            door_dir: Vec::new(),
            door_timer: Vec::new(),
            keys: Vec::new(),
            health: world.rules.max_health,
            use_cooldown: 0.0,
            noise: 0.0,
            collected: 0,
            selected_hotbar: world.ui.hotbar.selected,
            show_map: world.ui.minimap.visible_by_default,
            phase: Phase::Playing,
            message: None,
            renderer,
            pitch: 0.0,
            wave: 0,
            wave_phase: WavePhase::Done,
            wave_rr: 0,
            hud: Hud::with_art(&world.ui, &world.sprite_art),
            vars: world.vars.iter().cloned().collect(),
            flash: None,
            events: Vec::new(),
            finish_requested: false,
            target: None,
            z: first.floor_at(first.spawn_pos()),
            vz: 0.0,
            grounded: true,
            view_offset: 0.0,
            shots: Vec::new(),
            volley: Vec::new(),
            rays: Vec::new(),
            blasts: Vec::new(),
            dodge_left: 0.0,
            dodge_dir: Vec2::new(0.0, 0.0),
            dodge_cooldown: 0.0,
            invuln: 0.0,
            move_dir: Vec2::new(0.0, 0.0),
            cur: Rc::new(first.clone()),
            level_idx: 0,
            world,
        };
        game.load_level(0, None);
        Ok(game)
    }

    /// (Re)start level `idx`. `keep_health` carries the player's health over from the last level.
    fn load_level(&mut self, idx: usize, keep_health: Option<i32>) {
        self.level_idx = idx;
        let level = &self.world.levels[idx];
        self.cur = Rc::new(level.clone());
        self.pos = level.spawn_pos();
        self.angle = level.spawn_facing().radians();
        self.runtime_sprites = level.sprites().to_vec();
        self.enemies.clear();
        let spawns: Vec<_> = level.units().to_vec();
        self.z = level.floor_at(level.spawn_pos());
        self.vz = 0.0;
        self.grounded = true;
        self.view_offset = 0.0;
        self.shots.clear();
        self.volley.clear();
        self.rays.clear();
        self.blasts.clear();
        self.dodge_left = 0.0;
        self.vel = Vec2::new(0.0, 0.0);
        self.kick = Vec2::new(0.0, 0.0);
        self.dodge_cooldown = 0.0;
        self.invuln = 0.0;
        for u in spawns {
            self.add_enemy(u.kind, u.pos, u.faction);
        }
        self.alive = vec![true; self.runtime_sprites.len()];
        let doors = self.cur.doors().len();
        self.door_open = vec![0.0; doors];
        self.door_dir = vec![0; doors];
        self.door_timer = vec![0.0; doors];
        self.keys.clear();
        self.health = keep_health.unwrap_or(self.world.rules.max_health);
        self.use_cooldown = 0.0;
        self.noise = 0.0;
        self.collected = 0;
        self.selected_hotbar = self.world.ui.hotbar.selected;
        self.phase = Phase::Playing;
        self.flash = None;
        self.finish_requested = false;
        self.snap_view();
        self.target = None;
        self.renderer = make_rasterizer(self.world.rasterizer, &self.cur, self.world.lighting, &self.world.sprite_art);
        self.renderer.configure(&self.quality);
        self.reset_waves();
        let intro = format!("Level {}/{}: {}", idx + 1, self.world.levels.len(), self.cur.name());
        self.message = Some((intro, 3.5));
        self.events.push(Event::LevelStarted { index: idx });
    }

    fn add_enemy(&mut self, kind: EnemyKind, pos: Vec2, faction: Faction) {
        let sprite_index = self.runtime_sprites.len();
        let sprite_kind = if faction == Faction::Ally {
            match self.ally_style(kind) {
                AllyStyle::Fighter => SpriteKind::Knight,
                AllyStyle::Archer => SpriteKind::Archer,
            }
        } else {
            kind.sprite()
        };
        let mut sprite = Sprite::new(sprite_kind, pos);
        if faction == Faction::Boss {
            sprite.scale = 1.6;
        }
        self.runtime_sprites.push(sprite);
        let max_health = self.unit_stats(kind, faction).health;
        self.enemies.push(EnemyState {
            kind,
            faction,
            sprite_index,
            health: max_health,
            max_health,
            cooldown: 0.0,
            shoot_cooldown: 1.0,
            path_timer: 0.0,
            waypoint: None,
            alerted: faction == Faction::Ally,
            vel: Vec2::new(0.0, 0.0),
        });
    }

    /// Stats of a unit: the kind's stats (with any `World::enemy_stats` override), adjusted for its
    /// faction. Bosses are much tougher and hit harder; allies keep up with a running player.
    fn unit_stats(&self, kind: EnemyKind, faction: Faction) -> EnemyStats {
        let mut s = match faction {
            Faction::Ally => self.world.ally_stats.iter().find(|(k, _)| *k == kind).map_or_else(|| self.stats(kind), |(_, s)| *s),
            _ => self.stats(kind),
        };
        match faction {
            Faction::Boss => {
                s.health *= 4;
                s.damage = s.damage * 3 / 2;
                s.aggro *= 1.4;
                s.attack_range += 0.3;
                s.speed *= 0.9;
            }
            Faction::Ally => s.speed *= 1.15,
            _ => {}
        }
        s
    }

    /// How a teammate of this kind fights (`World::ally`); archers unless told otherwise.
    fn ally_style(&self, kind: EnemyKind) -> AllyStyle {
        self.world.ally_styles.iter().find(|(k, _)| *k == kind).map_or(AllyStyle::Archer, |(_, s)| *s)
    }

    fn stats(&self, kind: EnemyKind) -> EnemyStats {
        self.world.enemy_stats.iter().find(|(k, _)| *k == kind).map_or_else(|| EnemyStats::defaults(kind), |(_, s)| *s)
    }

    /// The level exit was reached (or the level's treasure was all found): next level, or victory.
    pub(crate) fn finish_level(&mut self) {
        self.events.push(Event::LevelFinished { index: self.level_idx });
        if self.level_idx + 1 < self.world.levels.len() {
            let hp = self.health;
            self.load_level(self.level_idx + 1, Some(hp));
        } else {
            self.phase = Phase::Won;
            self.message = Some(("You escaped - you win! (Esc to quit)".into(), f64::INFINITY));
        }
    }

    pub fn level(&self) -> &Level {
        &self.world.levels[self.level_idx]
    }

    pub fn level_index(&self) -> usize {
        self.level_idx
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn health(&self) -> i32 {
        self.health
    }

    pub fn max_health(&self) -> i32 {
        self.world.rules.max_health
    }

    pub fn angle_deg(&self) -> f64 {
        self.angle.to_degrees()
    }

    /// How many hostile units (enemies and bosses) are still alive.
    pub fn enemies_alive(&self) -> usize {
        self.enemies.iter().filter(|e| e.health > 0 && e.faction.hostile_to(Faction::Origin)).count()
    }

    /// How far the view is tilted up in radians (negative looks down).
    pub fn pitch(&self) -> f64 {
        self.pitch
    }

    /// How this world lets the player aim.
    pub fn view_controller(&self) -> crate::input::ViewController {
        self.world.view_controller
    }

    /// Height of the player's feet above the ground (0.0 on the level floor; stairs and jumps raise it).
    pub fn player_z(&self) -> f64 {
        self.z
    }

    /// Is the player standing on something, rather than in the air?
    pub fn on_ground(&self) -> bool {
        self.grounded
    }

    /// Height of the camera above the ground.
    pub fn eye_z(&self) -> f64 {
        (self.z + self.world.player.eye_height + self.view_offset).min(self.cur.ceiling_z() - 0.04)
    }

    pub fn projectiles_in_flight(&self) -> usize {
        self.shots.len()
    }

    // ---------------------------------------------------------------- variables and messages

    /// Set a game variable. HUD templates like `{ammo}`, `Gauge`s and item ammo read these.
    pub fn set_var(&mut self, name: impl Into<String>, value: impl ToString) {
        self.vars.insert(name.into(), value.to_string());
    }

    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars.get(name).map(String::as_str)
    }

    /// A variable as a number: missing/unparseable is 0, `"inf"` is infinity.
    pub fn var_num(&self, name: &str) -> f64 {
        self.vars.get(name).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0)
    }

    /// `name += delta`, kept within `0..=max` (when given). Returns the new value.
    pub fn add_var(&mut self, name: &str, delta: f64, max: Option<f64>) -> f64 {
        let mut v = (self.var_num(name) + delta).max(0.0);
        if let Some(m) = max {
            v = v.min(m);
        }
        if v.is_nan() {
            v = 0.0;
        }
        self.vars.insert(name.to_string(), if v.is_infinite() { "inf".to_string() } else { format!("{}", (v * 1000.0).round() / 1000.0) });
        v
    }

    pub(crate) fn say(&mut self, message: String, secs: f64) {
        self.message = Some((message, secs));
    }

    pub(crate) fn flash(&mut self, color: Rgb, secs: f64) {
        self.flash = Some((color, secs, secs.max(0.01)));
    }

    pub fn toggle_map(&mut self) {
        self.show_map = !self.show_map;
    }

    pub fn has_key(&self, key: KeyColor) -> bool {
        self.keys.contains(&key)
    }

    pub(crate) fn give_key(&mut self, key: KeyColor) {
        if !self.keys.contains(&key) {
            self.keys.push(key);
        }
    }

    pub(crate) fn set_health(&mut self, hp: i32) {
        self.health = hp.clamp(0, self.world.rules.max_health);
        if self.health == 0 {
            self.die();
        }
    }

    /// Restore up to `amount` health; returns how much was actually restored.
    pub fn heal(&mut self, amount: i32) -> i32 {
        let before = self.health;
        self.health = (self.health + amount).clamp(0, self.world.rules.max_health);
        self.health - before
    }

    /// Deal `amount` damage to the player (a roll's invulnerability and a defeat both apply).
    pub fn hurt(&mut self, amount: i32) {
        if amount <= 0 || self.phase != Phase::Playing || self.invuln > 0.0 {
            return;
        }
        self.health = (self.health - amount).max(0);
        self.events.push(Event::PlayerHurt { amount });
        self.flash(Rgb(220, 20, 20), 0.45);
        if self.health == 0 {
            self.die();
        }
    }

    fn die(&mut self) {
        if self.phase == Phase::Playing {
            self.phase = Phase::Defeated;
            self.message = Some(("You were defeated — press F or Enter to retry the level".into(), f64::INFINITY));
            self.events.push(Event::PlayerDied);
        }
    }

    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// Change the target frame rate at run time (5 to 360).
    pub fn set_fps(&mut self, fps: u32) {
        self.fps = fps.clamp(5, 360);
        if self.governor.is_some() {
            self.governor = Some(Governor::new(self.fps, self.quality.aa));
        }
    }

    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// Change anti-aliasing, mipmaps, culling, draw distance or threads at run time.
    pub fn set_quality(&mut self, q: Quality) {
        self.quality = q;
        self.renderer.configure(&q);
        if self.governor.is_some() {
            self.governor = Some(Governor::new(self.fps, q.aa));
        }
    }

    /// Turn the frame-time governor on or off. On, it holds [`fps`](Self::fps) by lowering
    /// anti-aliasing and then the 3D resolution when frames run long, and restoring them when there is room.
    pub fn set_adaptive(&mut self, on: bool) {
        self.governor = on.then(|| Governor::new(self.fps, self.quality.aa));
    }

    /// Tell the governor how long the last `render` took (seconds). Backends call this once per frame;
    /// it is a no-op unless the governor is on.
    pub fn report_frame_time(&mut self, render_secs: f64) {
        if let Some(g) = &mut self.governor {
            g.record(render_secs);
        }
    }

    /// How the 3D view is being drawn right now: anti-aliasing and the fraction of the window's resolution.
    pub fn render_tier(&self) -> Tier {
        self.governor.as_ref().map_or(Tier { aa: self.quality.aa, scale: 1.0 }, |g| g.tier())
    }

    /// What the last frame drew and what culling skipped.
    pub fn render_stats(&self) -> RenderStats {
        RenderStats { aa_tiles_refined: self.aa_tiles.0, aa_tiles_total: self.aa_tiles.1, ..self.renderer.stats() }
    }

    pub fn max_cells(&self) -> (usize, usize) {
        self.world.max_cells
    }

    /// Whether the terminal's last row shows the plain-text status line.
    pub fn status_line(&self) -> bool {
        self.world.ui.status_line
    }

    /// Jump the camera somewhere (used for screenshots). `angle_deg`: 0 = east, 90 = south.
    pub fn set_view(&mut self, pos: Vec2, angle_deg: f64) {
        self.pos = pos;
        self.angle = angle_deg.to_radians();
        self.z = self.cur.floor_at(pos);
        self.vz = 0.0;
        self.grounded = true;
        self.view_offset = 0.0;
        self.vel = Vec2::new(0.0, 0.0);
        self.kick = Vec2::new(0.0, 0.0);
        self.snap_view();
    }

    /// Make the interpolated camera equal the real one (after a teleport, so it does not slide).
    fn snap_view(&mut self) {
        self.prev_pos = self.pos;
        self.prev_angle = self.angle;
        self.prev_eye = self.eye_z();
        self.alpha = 0.0;
    }

    pub fn set_minimap(&mut self, on: bool) {
        self.show_map = on;
    }

    pub fn position(&self) -> Vec2 {
        self.pos
    }

    /// Number of hotbar slots (0 when the hotbar is off).
    pub fn hotbar_len(&self) -> usize {
        if self.world.ui.hotbar.enabled { self.world.ui.hotbar.slots.len() } else { 0 }
    }

    /// Currently selected hotbar slot (zero-based).
    pub fn selected_hotbar(&self) -> usize {
        self.selected_hotbar
    }

    // ---------------------------------------------------------------- the simulation step

    /// Advance the simulation by `dt` seconds.
    pub fn step(&mut self, dt: f64, input: &Input) {
        let dt = dt.clamp(0.0, 0.1); // a hiccup must never teleport the player through a wall
        self.anim_clock += dt;
        if input.toggle_map {
            self.show_map = !self.show_map;
        }
        if let Some(slot) = input.select_hotbar {
            if self.world.ui.hotbar.enabled && slot < self.world.ui.hotbar.slots.len() {
                self.selected_hotbar = slot;
            }
        }
        if let Some((_, t)) = &mut self.message {
            *t -= dt;
            if *t <= 0.0 {
                self.message = None;
            }
        }
        if let Some((_, t, _)) = &mut self.flash {
            *t -= dt;
            if *t <= 0.0 {
                self.flash = None;
            }
        }
        match self.phase {
            Phase::Won => {
                self.dispatch_events();
                return;
            }
            Phase::Defeated => {
                if input.use_ {
                    self.load_level(self.level_idx, None); // retry the level
                }
                self.dispatch_events();
                return;
            }
            Phase::Playing => {}
        }

        // Fixed-timestep physics. Held keys apply on every tick; one-shots (fire, use, jump, mouse
        // movement) wait here until a tick takes them, so a fast frame that runs no tick loses nothing.
        self.pending.fire |= input.fire;
        self.pending.use_ |= input.use_;
        self.pending.jump |= input.jump;
        self.pending.look.0 += input.look.0;
        self.pending.look.1 += input.look.1;
        self.acc += dt;
        let mut ticks = 0;
        while self.acc >= TICK - 1e-9 && ticks < MAX_TICKS {
            let mut inp = *input;
            let p = std::mem::take(&mut self.pending);
            inp.fire = p.fire;
            inp.use_ = p.use_;
            inp.jump = p.jump;
            inp.look = p.look;
            self.prev_pos = self.pos;
            self.prev_angle = self.angle;
            self.prev_eye = self.eye_z();
            self.tick(TICK, &inp);
            self.acc -= TICK;
            ticks += 1;
            if self.phase != Phase::Playing {
                self.pending = Pending::default();
                break;
            }
        }
        if ticks == MAX_TICKS {
            self.acc = 0.0;
        }
        self.alpha = (self.acc / TICK).clamp(0.0, 1.0);
    }

    /// One fixed physics step of `dt` seconds.
    fn tick(&mut self, dt: f64, input: &Input) {
        let cfg = self.world.player;
        self.use_cooldown = (self.use_cooldown - dt).max(0.0);
        self.noise = (self.noise - dt).max(0.0);
        self.invuln = (self.invuln - dt).max(0.0);
        self.dodge_cooldown = (self.dodge_cooldown - dt).max(0.0);
        self.update_target();
        if input.fire && self.use_cooldown <= 0.0 {
            self.use_selected();
        }
        if input.use_ {
            self.interact();
        }
        self.update_doors(dt);
        self.update_enemies(dt);
        self.update_knock(dt);
        self.separate_units();
        self.update_waves(dt);
        self.update_volley(dt);
        self.update_shots(dt);
        self.update_fx(dt);
        let vc = self.world.view_controller;
        let mut dyaw = 0.0;
        if vc.keyboard {
            dyaw += input.turn_axis() * cfg.turn_speed * dt;
            self.pitch += input.pitch_axis() * vc.key_pitch_speed_deg.to_radians() * dt;
        }
        if vc.mouse {
            let k = vc.sensitivity.to_radians();
            dyaw += input.look.0 * k;
            self.pitch -= input.look.1 * k * if vc.invert_y { -1.0 } else { 1.0 };
        }
        let limit = vc.pitch_limit_deg.to_radians();
        self.pitch = self.pitch.clamp(-limit, limit);
        self.angle = (self.angle + dyaw).rem_euclid(std::f64::consts::TAU);

        let dir = Vec2::from_angle(self.angle);
        let mut wish = dir * input.forward_axis() + dir.right() * input.strafe_axis();
        if wish.len() > 1.0 {
            wish = wish * (1.0 / wish.len()); // no faster diagonally
        }
        let speed = if input.sprint { cfg.sprint_speed.max(cfg.move_speed) } else { cfg.move_speed };
        if wish.len() > 0.01 {
            self.move_dir = wish * (1.0 / wish.len());
        }
        if let Some(dodge) = cfg.dodge {
            // The jump key is the dodge key: roll the way you are moving (backwards if standing still).
            if input.jump && self.dodge_left <= 0.0 && self.dodge_cooldown <= 0.0 && self.grounded {
                let d = if wish.len() > 0.01 { wish * (1.0 / wish.len()) } else { dir * -1.0 };
                self.dodge_dir = d;
                self.dodge_left = dodge.duration;
                self.dodge_cooldown = dodge.cooldown.max(dodge.duration);
                self.invuln = self.invuln.max(dodge.invulnerable);
                self.events.push(Event::Dodged);
            }
            if self.dodge_left > 0.0 {
                let slice = dt.min(self.dodge_left);
                self.try_move(self.dodge_dir * (dodge.distance / dodge.duration * slice));
                self.dodge_left -= dt;
                if self.world.physics.momentum.is_some() {
                    self.vel = self.dodge_dir * (dodge.distance / dodge.duration); // leave the roll with its speed
                }
            } else {
                self.walk(wish, speed, dt);
            }
            self.update_vertical(dt, false);
        } else {
            self.walk(wish, speed, dt);
            self.update_vertical(dt, input.jump);
        }
        self.apply_kick(dt);
        self.collect_nearby();
        self.events.push(Event::Tick { dt });
        self.dispatch_events();
    }

    /// Run the world's and the level's event hooks for everything that happened.
    fn dispatch_events(&mut self) {
        for _ in 0..8 {
            // hooks may cause further events; the cap stops a hook that re-triggers itself forever
            if self.events.is_empty() {
                return;
            }
            let batch = std::mem::take(&mut self.events);
            for ev in batch {
                let level_hook = self.cur.hook();
                if let Some(h) = self.world.on_event {
                    h(&mut Ctx::new(self), &ev);
                }
                if let Some(h) = level_hook {
                    h(&mut Ctx::new(self), &ev);
                }
            }
        }
        self.events.clear();
    }

    // ---------------------------------------------------------------- items

    fn selected_item_id(&self) -> Option<String> {
        let hb = &self.world.ui.hotbar;
        if hb.enabled && !hb.slots.is_empty() {
            hb.slots.get(self.selected_hotbar).and_then(|s| s.item.clone())
        } else {
            self.world.default_item.clone()
        }
    }

    /// The fire key: use whatever item the selected hotbar slot is bound to.
    fn use_selected(&mut self) {
        let Some(id) = self.selected_item_id() else { return };
        let Some(item) = self.world.items.iter().find(|i| i.id == id).cloned() else { return };
        self.use_item(&item);
    }

    /// Use an item now. Returns false (and spends nothing) if it could not be used.
    pub fn use_item(&mut self, item: &Item) -> bool {
        if self.use_cooldown > 0.0 {
            return false;
        }
        if let Some(req) = &item.requires {
            if self.var_num(req) <= 0.0 {
                self.say(format!("You haven't found the {} yet", item.label), 1.5);
                self.use_cooldown = 0.3;
                return false;
            }
        }
        if let Some(ammo) = &item.ammo {
            if self.var_num(&ammo.var) < ammo.per_use {
                self.say(item.empty_message.clone(), 1.5);
                self.use_cooldown = 0.3;
                return false;
            }
        }
        let worked = match &item.action {
            Action::None => false,
            Action::Hitscan(shot) => {
                self.hitscan(shot);
                true
            }
            Action::Volley { projectile, count, interval, spread_deg } => {
                let n = (*count).max(1);
                for i in 0..n {
                    // Fan the shots evenly across `spread_deg` (centred on the crosshair).
                    let off = if n > 1 { (i as f64 / (n - 1) as f64 - 0.5) * spread_deg.to_radians() } else { 0.0 };
                    if i == 0 {
                        self.fire_player_projectile_at(*projectile, off);
                    } else {
                        self.volley.push((*interval * i as f64, *projectile, off));
                    }
                }
                true
            }
            Action::Projectile(spec) => {
                self.fire_player_projectile(*spec);
                true
            }
            Action::Heal(n) => {
                if self.health >= self.world.rules.max_health {
                    self.say("Already at full health".into(), 1.5);
                    false
                } else {
                    let got = self.heal(*n);
                    self.flash(Rgb(70, 220, 110), 0.3);
                    self.say(item.message.clone().unwrap_or_else(|| format!("+{got} HP")), 1.5);
                    return self.finish_use(item, true, false);
                }
            }
            Action::Interact => self.interact(),
            Action::ToggleMap => {
                self.toggle_map();
                true
            }
            Action::Custom(f) => {
                f(&mut Ctx::new(self));
                true
            }
        };
        self.finish_use(item, worked, true)
    }

    fn finish_use(&mut self, item: &Item, worked: bool, show_message: bool) -> bool {
        if !worked {
            return false;
        }
        if let Some(ammo) = &item.ammo {
            self.add_var(&ammo.var, -ammo.per_use, None);
        }
        self.use_cooldown = item.cooldown;
        if show_message {
            if let Some(m) = &item.message {
                self.say(m.clone(), 1.5);
            }
        }
        self.events.push(Event::ItemUsed { id: item.id.clone() });
        true
    }

    /// The equipped item's shot, if it is a hitscan with lock-on.
    fn tracking_shot(&self) -> Option<(Hitscan, Track)> {
        let id = self.selected_item_id()?;
        match &self.world.items.iter().find(|i| i.id == id)?.action {
            Action::Hitscan(shot) => shot.track.map(|t| (*shot, t)),
            _ => None,
        }
    }

    /// Can the player see enemy `n` within `range` tiles and `min_dot` (cosine of the angle off
    /// the crosshair)? Returns (distance, dot) if so. Walls and shut doors block it.
    fn sight(&self, n: usize, range: f64, min_dot: f64) -> Option<(f64, f64)> {
        let e = &self.enemies[n];
        if e.health <= 0 || !e.faction.hostile_to(Faction::Origin) {
            return None;
        }
        let delta = self.runtime_sprites[e.sprite_index].pos - self.pos;
        let dist = delta.len();
        if dist > range || dist < 0.1 {
            return None;
        }
        let dir = Vec2::from_angle(self.angle);
        let dot = (dir.x * delta.x + dir.y * delta.y) / dist;
        if dot < min_dot {
            return None;
        }
        let to_target = delta * (1.0 / dist);
        if raycast::cast_doors(&self.cur, self.pos, to_target, &self.door_open).map_or(false, |hit| hit.distance + 0.18 < dist) {
            return None;
        }
        Some((dist, dot))
    }

    /// Pick the enemy the reticle should hook onto: anything inside the tight aim cone wins
    /// (that's how you switch targets); otherwise a current lock holds while it stays in the
    /// wider sticky cone; otherwise the enemy nearest your crosshair inside the acquire cone.
    fn find_target(&self, shot: &Hitscan, track: &Track) -> Option<usize> {
        let range = track.range.unwrap_or(shot.range);
        let best_in = |deg: f64| -> Option<usize> {
            let min_dot = deg.to_radians().cos();
            (0..self.enemies.len())
                .filter_map(|n| self.sight(n, range, min_dot).map(|(dist, dot)| (n, dot, dist)))
                .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal).then(b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal)))
                .map(|(n, _, _)| n)
        };
        if let Some(n) = best_in(shot.aim_deg.min(track.cone_deg)) {
            return Some(n);
        }
        if let Some(cur) = self.target {
            if cur < self.enemies.len() && self.sight(cur, range, (track.cone_deg * track.sticky).to_radians().cos()).is_some() {
                return Some(cur);
            }
        }
        best_in(track.cone_deg)
    }

    fn update_target(&mut self) {
        self.target = match self.tracking_shot() {
            Some((shot, track)) => self.find_target(&shot, &track),
            None => None,
        };
    }

    /// Fire an instant-hit shot along the crosshair. With lock-on (`Hitscan::track`) it hits the
    /// locked enemy; otherwise whichever enemy is nearest inside the aim cone.
    /// Returns the kind of enemy hit.
    pub(crate) fn hitscan(&mut self, shot: &Hitscan) -> Option<EnemyKind> {
        self.noise = self.noise.max(shot.noise_secs);
        let mut best = shot.track.and_then(|t| self.find_target(shot, &t));
        if best.is_none() {
            let min_dot = shot.aim_deg.to_radians().cos();
            let mut nearest: Option<(usize, f64)> = None;
            for n in 0..self.enemies.len() {
                if let Some((dist, _)) = self.sight(n, shot.range, min_dot) {
                    if nearest.map_or(true, |(_, d)| dist < d) {
                        nearest = Some((n, dist));
                    }
                }
            }
            best = nearest.map(|(n, _)| n);
        }
        match best {
            Some(n) => {
                let kind = self.enemies[n].kind;
                if !self.damage_enemy(n, shot.damage) {
                    self.say("Hit!".into(), 0.45);
                    let away = self.runtime_sprites[self.enemies[n].sprite_index].pos - self.pos;
                    if away.len() > 1e-9 {
                        self.shove(Target::Unit(n), away * (1.0 / away.len()), shot.damage);
                    }
                }
                Some(kind)
            }
            None => {
                self.say("Shot fired".into(), 0.35);
                None
            }
        }
    }

    /// Damage enemy number `n`; returns true if that killed it.
    fn damage_enemy(&mut self, n: usize, amount: i32) -> bool {
        let e = &mut self.enemies[n];
        if e.health <= 0 {
            return false;
        }
        e.health = (e.health - amount).max(0);
        e.alerted = true;
        if e.health <= 0 {
            let (kind, idx, faction) = (e.kind, e.sprite_index, e.faction);
            self.alive[idx] = false;
            if faction.hostile_to(Faction::Origin) {
                self.say(if faction == Faction::Boss { "Boss defeated!" } else { "Enemy eliminated" }.into(), 1.2);
                self.events.push(Event::EnemyKilled { kind });
            } else {
                self.say("An ally fell".into(), 1.2);
                self.events.push(Event::AllyKilled { kind });
            }
            true
        } else {
            false
        }
    }

    pub(crate) fn damage_in_radius(&mut self, center: Vec2, radius: f64, damage: i32) -> usize {
        let hit: Vec<usize> = (0..self.enemies.len())
            .filter(|&n| {
                let e = &self.enemies[n];
                e.health > 0 && e.faction.hostile_to(Faction::Origin) && (self.runtime_sprites[e.sprite_index].pos - center).len() <= radius
            })
            .collect();
        for &n in &hit {
            self.damage_enemy(n, damage);
        }
        hit.len()
    }

    /// A melee swing: damage every living hostile within `range` tiles (measured to the edge of
    /// its body) and within `half_angle_deg` of where the player faces, with a clear line between.
    /// Each one is shoved `knockback` tiles away (never into a wall). Returns how many were hit.
    pub(crate) fn damage_in_arc(&mut self, range: f64, half_angle_deg: f64, damage: i32, knockback: f64) -> usize {
        self.noise = self.noise.max(0.6);
        let dir = Vec2::from_angle(self.angle);
        let min_dot = half_angle_deg.to_radians().cos();
        let level = Rc::clone(&self.cur);
        let mut hit = Vec::new();
        for n in 0..self.enemies.len() {
            let e = &self.enemies[n];
            if e.health <= 0 || !e.faction.hostile_to(Faction::Origin) {
                continue;
            }
            let s = self.runtime_sprites[e.sprite_index];
            let delta = s.pos - self.pos;
            let dist = delta.len();
            if dist - 0.22 * s.scale > range {
                continue;
            }
            if dist > 0.25 && (dir.x * delta.x + dir.y * delta.y) / dist < min_dot {
                continue;
            }
            if !has_line_of_sight(&level, &self.door_open, self.pos, s.pos) {
                continue;
            }
            hit.push((n, if dist > 1e-6 { delta * (1.0 / dist) } else { dir }));
        }
        for &(n, away) in &hit {
            self.damage_enemy(n, damage);
            if knockback > 0.0 && self.enemies[n].health > 0 {
                let idx = self.enemies[n].sprite_index;
                let from = self.runtime_sprites[idx].pos;
                let to = from + away * knockback;
                let (a, b) = ((from.x.floor() as i32, from.y.floor() as i32), (to.x.floor() as i32, to.y.floor() as i32));
                if a == b || (level.can_step(a, b) && level.door_index(b.0, b.1).is_none()) {
                    self.runtime_sprites[idx].pos = to;
                }
            }
        }
        hit.len()
    }

    /// A short-lived effect sprite (`kind`) at `pos`, `z` above the floor; it grows towards `scale` and fades after `secs`.
    pub(crate) fn burst(&mut self, kind: SpriteKind, pos: Vec2, z: f64, scale: f64, secs: f64) {
        let secs = secs.max(0.02);
        self.blasts.push(BlastFx { kind, pos, z, ttl: secs, total: secs, radius: scale });
    }

    /// Nothing can hurt the player for `secs`.
    pub(crate) fn guard(&mut self, secs: f64) {
        self.invuln = self.invuln.max(secs);
    }

    /// Put a new sprite into the running level (an altar, a pickup, decoration). It stands on the floor at `pos`.
    pub(crate) fn spawn_sprite(&mut self, kind: SpriteKind, pos: Vec2) {
        self.runtime_sprites.push(Sprite::new(kind, pos));
        self.alive.push(true);
    }

    /// Take every standing sprite of `kind` out of the level (enemies and effects are not affected). Returns how many.
    pub(crate) fn remove_sprites(&mut self, kind: SpriteKind) -> usize {
        let enemy_sprites: Vec<usize> = self.enemies.iter().map(|e| e.sprite_index).collect();
        let mut n = 0;
        for i in 0..self.runtime_sprites.len() {
            if self.alive[i] && self.runtime_sprites[i].kind == kind && !enemy_sprites.contains(&i) {
                self.alive[i] = false;
                n += 1;
            }
        }
        n
    }

    /// Where the standing sprites of `kind` are right now.
    pub fn sprite_positions(&self, kind: SpriteKind) -> Vec<Vec2> {
        (0..self.runtime_sprites.len()).filter(|&i| self.alive[i] && self.runtime_sprites[i].kind == kind).map(|i| self.runtime_sprites[i].pos).collect()
    }

    /// How open the door on tile (x, y) is, from 0.0 (shut) to 1.0 (open); `None` if there is no door there.
    pub fn door_openness(&self, x: i32, y: i32) -> Option<f64> {
        self.cur.door_index(x, y).map(|d| self.door_open[d])
    }

    pub fn is_rolling(&self) -> bool {
        self.dodge_left > 0.0
    }

    pub fn is_invulnerable(&self) -> bool {
        self.invuln > 0.0
    }

    /// Where every living hostile unit (enemy or boss) is, and what it is.
    pub fn hostile_positions(&self) -> Vec<(Vec2, EnemyKind)> {
        self.enemies
            .iter()
            .filter(|e| e.health > 0 && e.faction.hostile_to(Faction::Origin))
            .map(|e| (self.runtime_sprites[e.sprite_index].pos, e.kind))
            .collect()
    }

    /// Where every living allied unit is, and what it is.
    pub fn ally_positions(&self) -> Vec<(Vec2, EnemyKind)> {
        self.enemies
            .iter()
            .filter(|e| e.health > 0 && e.faction == Faction::Ally)
            .map(|e| (self.runtime_sprites[e.sprite_index].pos, e.kind))
            .collect()
    }

    /// The combined health of every living hostile unit.
    pub fn hostile_health_total(&self) -> i32 {
        self.enemies.iter().filter(|e| e.health > 0 && e.faction.hostile_to(Faction::Origin)).map(|e| e.health).sum()
    }

    /// Scenario setup for tests and tools: stand every living hostile unit on (or just around) `at`.
    #[doc(hidden)]
    pub fn place_hostiles(&mut self, at: Vec2) {
        let mut k = 0.0;
        for n in 0..self.enemies.len() {
            let e = &self.enemies[n];
            if e.health > 0 && e.faction.hostile_to(Faction::Origin) {
                self.runtime_sprites[e.sprite_index].pos = Vec2::new(at.x + k * 0.05, at.y);
                k += 1.0;
            }
        }
    }

    /// Scenario setup for tests and tools: kill every living hostile unit (raising the usual events).
    #[doc(hidden)]
    pub fn kill_all_hostiles(&mut self) {
        for n in 0..self.enemies.len() {
            if self.enemies[n].health > 0 && self.enemies[n].faction.hostile_to(Faction::Origin) {
                self.damage_enemy(n, i32::MAX / 2);
            }
        }
    }

    /// Scenario setup for tests and tools: hurt the first living ally of `kind`.
    #[doc(hidden)]
    pub fn hurt_ally_for_test(&mut self, kind: EnemyKind, amount: i32) {
        if let Some(n) = (0..self.enemies.len()).find(|&n| self.enemies[n].health > 0 && self.enemies[n].faction == Faction::Ally && self.enemies[n].kind == kind) {
            self.damage_enemy(n, amount);
        }
    }

    pub(crate) fn spawn_enemy(&mut self, kind: EnemyKind, tx: i32, ty: i32) {
        self.spawn_unit(Faction::Enemy, kind, tx, ty);
    }

    pub(crate) fn spawn_unit(&mut self, faction: Faction, kind: EnemyKind, tx: i32, ty: i32) {
        self.add_enemy(kind, Vec2::new(tx as f64 + 0.5, ty as f64 + 0.5), faction);
        self.alive.push(true);
        if let Some(e) = self.enemies.last_mut() {
            e.alerted = true;
        }
    }

    // ---------------------------------------------------------------- movement and doors

    /// Move axis by axis so you slide along walls instead of sticking to them.
    /// Slide by `delta`, one axis at a time so walls are slid along. Returns whether each axis was free.
    fn try_move(&mut self, delta: Vec2) -> (bool, bool) {
        let mut free = (true, true);
        let nx = Vec2::new(self.pos.x + delta.x, self.pos.y);
        if !self.blocked(nx) {
            self.pos = nx;
        } else {
            free.0 = delta.x == 0.0;
        }
        let ny = Vec2::new(self.pos.x, self.pos.y + delta.y);
        if !self.blocked(ny) {
            self.pos = ny;
        } else {
            free.1 = delta.y == 0.0;
        }
        free
    }

    /// Walk: instantly at `speed` (the classic way), or, if the world has momentum, by accelerating.
    fn walk(&mut self, wish: Vec2, speed: f64, dt: f64) {
        match self.world.physics.momentum {
            None => {
                self.try_move(wish * (speed * dt));
            }
            Some(m) => {
                self.vel = m.step(self.vel, wish * speed, dt, self.grounded);
                let (fx, fy) = self.try_move(self.vel * dt);
                if !fx {
                    self.vel.x = 0.0;
                }
                if !fy {
                    self.vel.y = 0.0;
                }
            }
        }
    }

    /// The player's knockback: slide along it, never into a wall, and let it die away.
    fn apply_kick(&mut self, dt: f64) {
        if self.kick.len() < 0.02 {
            self.kick = Vec2::new(0.0, 0.0);
            return;
        }
        let (fx, fy) = self.try_move(self.kick * dt);
        if !fx {
            self.kick.x = 0.0;
        }
        if !fy {
            self.kick.y = 0.0;
        }
        self.kick = self.kick * crate::physics::drag(dt);
    }

    /// A hit of `damage` from direction `dir` (a unit vector pointing *away from the attacker*) shoves
    /// `target`, if the world has knockback. Heavier units (more max health) move less.
    fn shove(&mut self, target: Target, dir: Vec2, damage: i32) {
        let k = self.world.physics.knockback;
        if k <= 0.0 || damage <= 0 || dir.len() < 1e-9 {
            return;
        }
        match target {
            Target::Player => {
                let v = crate::physics::knock_speed(k, damage, 1.0);
                self.kick = self.kick + dir * v;
                if self.kick.len() > 7.0 {
                    self.kick = self.kick * (7.0 / self.kick.len());
                }
            }
            Target::Unit(n) => {
                if self.enemies[n].health <= 0 {
                    return;
                }
                let v = crate::physics::knock_speed(k, damage, crate::physics::mass_of(self.enemies[n].max_health));
                let e = &mut self.enemies[n];
                e.vel = e.vel + dir * v;
                if e.vel.len() > 7.0 {
                    e.vel = e.vel * (7.0 / e.vel.len());
                }
            }
        }
    }

    /// Can a unit stand at `to`, having come from `from`? (Not in a wall, up a cliff or inside a shut door.)
    fn unit_can_stand(&self, from: Vec2, to: Vec2) -> bool {
        let (a, b) = ((from.x.floor() as i32, from.y.floor() as i32), (to.x.floor() as i32, to.y.floor() as i32));
        !self.tile_blocked(b.0, b.1) && (a == b || self.cur.can_step(a, b))
    }

    /// Knockback for units: each moves along its velocity (a wall stops that axis) and slows under drag.
    fn update_knock(&mut self, dt: f64) {
        if self.world.physics.knockback <= 0.0 {
            return;
        }
        for n in 0..self.enemies.len() {
            let v = self.enemies[n].vel;
            if self.enemies[n].health <= 0 || v.len() < 0.02 {
                self.enemies[n].vel = Vec2::new(0.0, 0.0);
                continue;
            }
            let idx = self.enemies[n].sprite_index;
            let pos = self.runtime_sprites[idx].pos;
            let mut vel = v;
            let mut at = pos;
            let nx = Vec2::new(at.x + vel.x * dt, at.y);
            if self.unit_can_stand(at, nx) {
                at = nx;
            } else {
                vel.x = 0.0;
            }
            let ny = Vec2::new(at.x, at.y + vel.y * dt);
            if self.unit_can_stand(at, ny) {
                at = ny;
            } else {
                vel.y = 0.0;
            }
            self.runtime_sprites[idx].pos = at;
            self.enemies[n].vel = vel * crate::physics::drag(dt);
        }
    }

    /// Living units that overlap push each other apart (half each), never into a wall.
    fn separate_units(&mut self) {
        if !self.world.physics.separation {
            return;
        }
        let live: Vec<usize> = (0..self.enemies.len()).filter(|&n| self.enemies[n].health > 0).collect();
        for (i, &a) in live.iter().enumerate() {
            for &b in &live[i + 1..] {
                let (ia, ib) = (self.enemies[a].sprite_index, self.enemies[b].sprite_index);
                let (pa, pb) = (self.runtime_sprites[ia].pos, self.runtime_sprites[ib].pos);
                if (pa.x - pb.x).abs() > 1.0 || (pa.y - pb.y).abs() > 1.0 {
                    continue;
                }
                let (ra, rb) = (0.22 * self.runtime_sprites[ia].scale, 0.22 * self.runtime_sprites[ib].scale);
                // Coincident units split along a direction fixed by their indices, so it is deterministic.
                let ang = (a * 7 + b * 13) as f64;
                let push = crate::physics::separation_push(pa, pb, ra, rb, Vec2::new(ang.cos(), ang.sin()));
                if push.len() < 1e-9 {
                    continue;
                }
                if self.unit_can_stand(pa, pa + push) {
                    self.runtime_sprites[ia].pos = pa + push;
                }
                if self.unit_can_stand(pb, pb - push) {
                    self.runtime_sprites[ib].pos = pb - push;
                }
            }
        }
    }

    /// The player's current momentum velocity (tiles/s); zero unless the world has [`Momentum`](crate::physics::Momentum).
    pub fn velocity(&self) -> Vec2 {
        self.vel
    }

    /// Where every projectile in flight is, and how high.
    pub fn projectile_positions(&self) -> Vec<(Vec2, f64)> {
        self.shots.iter().map(|s| (s.pos, s.z)).collect()
    }

    /// Is this tile impassable right now: a wall, or a door that hasn't slid open far enough?
    fn tile_blocked(&self, tx: i32, ty: i32) -> bool {
        if self.cur.is_solid(tx, ty) {
            return true;
        }
        self.cur.door_index(tx, ty).map_or(false, |d| self.door_open[d] < 0.8)
    }

    /// Height of the player's head above their feet.
    fn head_height(&self) -> f64 {
        self.world.player.eye_height + 0.1
    }

    /// How high the top of a solid sprite is (what you can stand on, or have to jump over).
    fn sprite_top(&self, s: &Sprite) -> f64 {
        self.cur.floor_at(s.pos) + s.kind.elevation() + s.kind.size().1 * s.scale
    }

    /// Would a circle of the player's radius at `p` overlap a wall, a shut door, a ledge or obstacle
    /// taller than a step above the player's feet, or a unit?
    fn blocked(&self, p: Vec2) -> bool {
        let r = self.world.player.radius;
        // Nothing is passable if the player's head wouldn't fit under the ceiling there.
        let reach = (self.z + self.world.player.step_height + 1e-6).min(self.cur.ceiling_z() - self.head_height());
        for (dx, dy) in [(-r, -r), (r, -r), (-r, r), (r, r)] {
            let (tx, ty) = ((p.x + dx).floor() as i32, (p.y + dy).floor() as i32);
            if self.tile_blocked(tx, ty) || self.cur.floor_height(tx, ty) > reach {
                return true;
            }
        }
        self.runtime_sprites.iter().enumerate().any(|(i, s)| {
            if !self.alive[i] {
                return false;
            }
            let Some(sr) = s.kind.blocks() else { return false };
            if (s.pos - p).len() >= r + sr {
                return false;
            }
            // Creatures always block; barrels and pillars only if they are taller than a step
            // (jump, and you can climb onto a barrel).
            s.kind.is_enemy() || self.sprite_top(s) > reach
        })
    }

    /// The highest thing the player could be standing on at `p`: the tallest floor under the
    /// player's circle, or the top of a low solid sprite they are over.
    fn ground_under(&self, p: Vec2) -> f64 {
        let r = self.world.player.radius;
        let reach = (self.z + self.world.player.step_height + 1e-6).min(self.cur.ceiling_z() - self.head_height());
        let mut ground = f64::NEG_INFINITY;
        for (dx, dy) in [(-r, -r), (r, -r), (-r, r), (r, r)] {
            let (tx, ty) = ((p.x + dx).floor() as i32, (p.y + dy).floor() as i32);
            if !self.tile_blocked(tx, ty) {
                ground = ground.max(self.cur.floor_height(tx, ty));
            }
        }
        for (i, s) in self.runtime_sprites.iter().enumerate() {
            let Some(sr) = s.kind.blocks() else { continue };
            if self.alive[i] && !s.kind.is_enemy() && (s.pos - p).len() < r + sr {
                let top = self.sprite_top(s);
                if top <= reach {
                    ground = ground.max(top);
                }
            }
        }
        if ground == f64::NEG_INFINITY { self.z } else { ground }
    }

    /// Gravity, jumping, and stepping up or down. Small height changes snap the feet and let the
    /// camera glide (`view_offset`); bigger drops are a fall.
    fn update_vertical(&mut self, dt: f64, jump: bool) {
        let cfg = self.world.player;
        let ground = self.ground_under(self.pos);
        if self.grounded {
            if jump && cfg.jump_height > 0.0 {
                self.vz = (2.0 * cfg.gravity * cfg.jump_height).sqrt();
                self.grounded = false;
                self.events.push(Event::Jumped);
            } else if ground > self.z + 1e-9 {
                self.view_offset -= ground - self.z; // stepped up
                self.z = ground;
            } else if ground < self.z - 1e-9 {
                let drop = self.z - ground;
                if drop <= cfg.step_height + 1e-9 {
                    self.view_offset += drop; // stepped down
                    self.z = ground;
                } else {
                    self.grounded = false; // walked off a ledge
                    self.vz = 0.0;
                }
            }
        }
        if !self.grounded {
            self.vz -= cfg.gravity * dt;
            self.z += self.vz * dt;
            let head = self.head_height();
            let ceiling = self.cur.ceiling_z();
            if self.z + head > ceiling {
                self.z = ceiling - head;
                self.vz = self.vz.min(0.0);
            }
            if self.z < ground {
                self.z = ground; // the floor came up to meet the feet
                if self.vz <= 0.0 {
                    self.vz = 0.0;
                    self.grounded = true;
                }
            }
        }
        self.view_offset *= (-14.0 * dt).exp();
    }

    /// The use key: open, close or unlock the door right in front of you.
    /// Returns whether there was a door to act on.
    fn interact(&mut self) -> bool {
        let dir = Vec2::from_angle(self.angle);
        for i in 1..=18 {
            let p = self.pos + dir * (i as f64 * 0.1); // reach: a little under two tiles
            let (tx, ty) = (p.x.floor() as i32, p.y.floor() as i32);
            if let Some(d) = self.cur.door_index(tx, ty) {
                if let Some(key) = self.cur.doors()[d].lock {
                    if !self.keys.contains(&key) {
                        self.say(format!("Locked — you need the {} key", key.name()), 2.0);
                        return false;
                    }
                }
                if self.door_open[d] >= 1.0 || self.door_dir[d] > 0 {
                    self.door_dir[d] = -1;
                } else {
                    self.door_dir[d] = 1;
                    self.door_timer[d] = 0.0;
                    self.events.push(Event::DoorOpened { x: tx, y: ty });
                }
                return true;
            }
            if self.cur.is_solid(tx, ty) {
                return false;
            }
        }
        false
    }

    pub(crate) fn open_door_at(&mut self, x: i32, y: i32) -> bool {
        match self.cur.door_index(x, y) {
            Some(d) => {
                if self.door_open[d] < 1.0 && self.door_dir[d] <= 0 {
                    self.door_dir[d] = 1;
                    self.door_timer[d] = 0.0;
                    self.events.push(Event::DoorOpened { x, y });
                }
                true
            }
            None => false,
        }
    }

    fn door_occupied(&self, d: usize) -> bool {
        let door = self.cur.doors()[d];
        let centre = Vec2::new(door.x as f64 + 0.5, door.y as f64 + 0.5);
        (self.pos - centre).len() < 0.8
            || self.enemies.iter().any(|e| e.health > 0 && (self.runtime_sprites[e.sprite_index].pos - centre).len() < 0.8)
    }

    fn update_doors(&mut self, dt: f64) {
        let (speed, hold) = (self.world.rules.door_speed, self.world.rules.door_hold);
        for d in 0..self.door_open.len() {
            if self.door_dir[d] > 0 {
                self.door_open[d] += speed * dt;
                if self.door_open[d] >= 1.0 {
                    self.door_open[d] = 1.0;
                    self.door_dir[d] = 0;
                    self.door_timer[d] = 0.0;
                }
            } else if self.door_dir[d] == 0 && self.door_open[d] >= 1.0 {
                self.door_timer[d] += dt;
                if self.door_timer[d] >= hold && !self.door_occupied(d) {
                    self.door_dir[d] = -1;
                }
            }
            if self.door_dir[d] < 0 {
                if self.door_occupied(d) {
                    self.door_dir[d] = 1; // never crush anyone
                } else {
                    self.door_open[d] -= speed * dt;
                    if self.door_open[d] <= 0.0 {
                        self.door_open[d] = 0.0;
                        self.door_dir[d] = 0;
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- pickups

    fn pickup_for(&self, kind: SpriteKind) -> Option<Pickup> {
        self.world.pickups.iter().find(|(k, _)| *k == kind).map(|(_, p)| p.clone())
    }

    fn collect_nearby(&mut self) {
        for i in 0..self.runtime_sprites.len() {
            if !self.alive[i] {
                continue;
            }
            let s = self.runtime_sprites[i];
            let Some(pickup) = self.pickup_for(s.kind) else { continue };
            if (s.pos - self.pos).len() >= pickup.radius {
                continue;
            }
            if self.apply_pickup(&pickup, s.kind) && pickup.consume {
                self.alive[i] = false;
            }
        }
        let total = self.cur.treasure_count();
        let all_found = self.world.rules.finish_on_all_treasure && self.cur.exit_tile().is_none() && total > 0 && self.collected == total;
        if self.finish_requested || all_found {
            self.finish_requested = false;
            self.finish_level();
        }
    }

    /// Apply a pickup's effects. Returns false if none of them could apply (e.g. a medkit at full health).
    fn apply_pickup(&mut self, pickup: &Pickup, kind: SpriteKind) -> bool {
        let max = self.world.rules.max_health;
        let mut applied = false;
        for effect in &pickup.effects {
            match effect {
                Effect::Heal(n) => {
                    if self.health < max {
                        self.heal(*n);
                        applied = true;
                    }
                }
                Effect::GiveKey(k) => {
                    self.give_key(*k);
                    applied = true;
                }
                Effect::AddVar { name, amount, max } => {
                    self.add_var(name, *amount, *max);
                    applied = true;
                }
                Effect::CollectTreasure => {
                    self.collected += 1;
                    applied = true;
                }
                Effect::FinishLevel => {
                    self.finish_requested = true;
                    applied = true;
                }
            }
        }
        if applied {
            if let Some(m) = &pickup.message {
                let text = self.template(m);
                self.say(text, 3.0);
            }
            if let Some(c) = pickup.flash {
                self.flash(c, 0.3);
            }
            self.events.push(Event::PickedUp { kind });
        }
        applied
    }

    // ---------------------------------------------------------------- text and drawing

    /// Fill `{placeholders}` in a template with the game's current values.
    pub fn template(&self, text: &str) -> String {
        crate::hud::expand(text, &self.hud_data(&[]))
    }

    fn hud_data<'a>(&'a self, visible: &'a [&'a Sprite]) -> HudData<'a> {
        let level = &self.world.levels[self.level_idx];
        let ui = &self.world.ui;
        HudData {
            health: self.health,
            max_health: self.world.rules.max_health,
            keys: &self.keys,
            treasure: self.collected,
            treasure_total: level.treasure_count(),
            enemies: self.enemies_alive(),
            level_index: self.level_idx,
            level_count: self.world.levels.len(),
            level_name: level.name(),
            room: level.room_at(self.pos).map_or("Doorway", |r| r.name()),
            title: &self.world.title,
            message: self.message.as_ref().map(|(m, t)| (m.as_str(), *t)),
            selected: self.selected_hotbar,
            selected_label: ui.hotbar.slots.get(self.selected_hotbar).map_or("", |s| s.label.as_str()),
            phase: self.phase,
            flash: self.flash.map(|(c, t, total)| (c, (t / total) as f32)),
            vars: &self.vars,
            show_map: self.show_map,
            level,
            pos: self.pos,
            angle: self.angle,
            sprites: visible,
            lock: None,
        }
    }

    /// One line of text for the bottom of the screen.
    pub fn status(&self) -> String {
        let level = self.level();
        let room = level.room_at(self.pos).map_or("Doorway", |r| r.name());
        let total = level.treasure_count();
        let mut fields = vec![self.world.title.clone(), format!("L{}/{} {}", self.level_idx + 1, self.world.levels.len(), level.name()), room.to_string()];
        if self.world.ui.health_bar.enabled && self.world.ui.health_bar.show_value {
            fields.push(format!("HP {}", self.health));
        }
        fields.push(format!("Treasure {}/{}", self.collected, total));
        if !self.keys.is_empty() {
            let names: Vec<&str> = self.keys.iter().map(|k| k.name()).collect();
            fields.push(format!("Keys {}", names.join("+")));
        }
        if self.world.ui.hotbar.enabled && !self.world.ui.hotbar.slots.is_empty() {
            let slots = self.world.ui.hotbar.slots.iter().enumerate().map(|(i, slot)| {
                if i == self.selected_hotbar { format!("[{}:{}]", i + 1, slot.label) }
                else { format!("{}:{}", i + 1, slot.label) }
            }).collect::<Vec<_>>().join("  ");
            fields.push(format!("Hotbar {slots}"));
        }
        for widget in self.world.ui.custom.iter().filter(|w| w.enabled && !w.text.is_empty()) {
            fields.push(format!("{}: {}", widget.id, self.template(&widget.text).replace('\n', " / ")));
        }
        let left = format!(" {} ", fields.join(" · "));
        match &self.message {
            Some((m, _)) => format!("{left}│ {m}"),
            None => format!("{left}│ WASD move · ←/→ turn · Space use item · F/Enter use door · M map · Esc quit"),
        }
    }

    /// What a unit shoots, if it shoots at all, and from how far.
    fn ranged_attack(&self, faction: Faction, kind: EnemyKind) -> Option<(Projectile, f64)> {
        if faction == Faction::Ally && self.ally_style(kind) == AllyStyle::Fighter {
            return None;
        }
        match faction {
            Faction::Boss => Some((Projectile::new(ProjectileKind::Fireball, Faction::Boss).cooldown(2.2), 11.0)),
            Faction::Ally => Some((Projectile::new(ProjectileKind::Bolt, Faction::Ally).cooldown(1.1), 9.0)),
            _ => None,
        }
    }

    /// Unit AI. Every unit picks the nearest hostile thing it can see (the player counts for
    /// enemies and bosses) and fights it: melee when close, projectiles if it has them (bosses and
    /// allies), otherwise it walks towards it. Enemies and bosses also hunt by sound, and allies
    /// follow the player when they have nothing to fight.
    fn update_enemies(&mut self, dt: f64) {
        let player = self.pos;
        let level = Rc::clone(&self.cur);
        let mut player_damage = 0;
        let mut player_pushes: Vec<(Vec2, i32)> = Vec::new();
        let mut unit_hits: Vec<(usize, i32)> = Vec::new();
        let mut volleys: Vec<(Projectile, Vec2, f64, Vec2)> = Vec::new();
        for n in 0..self.enemies.len() {
            if self.enemies[n].health <= 0 { continue; }
            let idx = self.enemies[n].sprite_index;
            let pos = self.runtime_sprites[idx].pos;
            let (kind, faction) = (self.enemies[n].kind, self.enemies[n].faction);
            let st = self.unit_stats(kind, faction);
            let hunts_player = faction.hostile_to(Faction::Origin);
            let dist_player = (player - pos).len();

            self.enemies[n].cooldown = (self.enemies[n].cooldown - dt).max(0.0);
            self.enemies[n].shoot_cooldown = (self.enemies[n].shoot_cooldown - dt).max(0.0);
            self.enemies[n].path_timer -= dt;

            // The nearest hostile thing in sight: (what, where, how far).
            let mut best: Option<(Target, Vec2, f64)> = None;
            if hunts_player && dist_player <= st.aggro && has_line_of_sight(&level, &self.door_open, pos, player) {
                best = Some((Target::Player, player, dist_player));
            }
            for m in 0..self.enemies.len() {
                if m == n || self.enemies[m].health <= 0 || !faction.hostile_to(self.enemies[m].faction) { continue; }
                let mpos = self.runtime_sprites[self.enemies[m].sprite_index].pos;
                let d = (mpos - pos).len();
                if d <= st.aggro && best.map_or(true, |b| d < b.2) && has_line_of_sight(&level, &self.door_open, pos, mpos) {
                    best = Some((Target::Unit(m), mpos, d));
                }
            }
            // Enemies also notice you by sound: gunfire carries, and so do close footsteps.
            let heard = hunts_player && ((self.noise > 0.0 && dist_player <= 10.0) || dist_player <= st.aggro * 0.5);
            if best.is_some() || heard { self.enemies[n].alerted = true; }

            if let Some((target, tpos, d)) = best {
                if d < st.attack_range {
                    if self.enemies[n].cooldown <= 0.0 {
                        match target {
                            Target::Player => {
                                player_damage += st.damage;
                                let away = player - pos;
                                if away.len() > 1e-9 {
                                    player_pushes.push((away * (1.0 / away.len()), st.damage));
                                }
                            }
                            Target::Unit(m) => unit_hits.push((m, st.damage)),
                        }
                        self.enemies[n].cooldown = st.attack_cooldown;
                    }
                    continue;
                }
                if let Some((spec, range)) = self.ranged_attack(faction, kind) {
                    if d >= 1.6 && d <= range && self.enemies[n].shoot_cooldown <= 0.0 {
                        let floor = level.floor_at(pos);
                        let size = self.runtime_sprites[idx].kind.size().1 * self.runtime_sprites[idx].scale;
                        let aim = (tpos - pos) * (1.0 / d);
                        volleys.push((spec, pos + aim * 0.35, floor + size * 0.55, aim));
                        self.enemies[n].shoot_cooldown = spec.cooldown;
                        continue;
                    }
                }
            }

            // Where to go: at what it is fighting; at the player once alerted; allies stay near the player.
            // Archers keep their distance: stand and shoot in range, back away when pressed.
            let archer = faction == Faction::Ally && self.ally_style(kind) == AllyStyle::Archer;
            let mut kite = false;
            if let (true, Some((_, _, d))) = (archer, best) {
                if d < 3.0 {
                    kite = true;
                } else if d <= 9.0 {
                    continue;
                }
            }
            let goal = match best {
                Some((_, tpos, d)) if kite => Some(pos + (pos - tpos) * (2.5 / d.max(0.1))),
                Some((_, tpos, _)) => Some(tpos),
                None if hunts_player && self.enemies[n].alerted => Some(player),
                None if faction == Faction::Ally && dist_player > 3.0 => Some(player),
                None => None,
            };
            let Some(goal) = goal else { continue };
            if self.enemies[n].path_timer <= 0.0 || self.enemies[n].waypoint.is_none() {
                self.enemies[n].waypoint = next_path_step(&level, pos, goal);
                // Units far from the player and not fighting anything re-plan less often (they still move every tick).
                let far = self.quality.sim_distance > 0.0 && dist_player > self.quality.sim_distance && best.is_none();
                self.enemies[n].path_timer = if far { 1.05 } else { 0.35 };
            }
            let mut target = self.enemies[n].waypoint.map(|(x,y)| Vec2::new(x as f64 + 0.5, y as f64 + 0.5)).unwrap_or(goal);
            if best.is_some() { target = goal; }
            let toward = target - pos;
            if toward.len() > 0.12 {
                let step = toward * ((st.speed * dt).min(toward.len()) / toward.len());
                let next = pos + step;
                let (tx, ty) = (next.x.floor() as i32, next.y.floor() as i32);
                if !level.can_step((pos.x.floor() as i32, pos.y.floor() as i32), (tx, ty)) {
                    self.enemies[n].path_timer = 0.0;
                } else if let Some(d) = level.door_index(tx, ty).filter(|&d| self.door_open[d] < 0.8) {
                    // A shut (unlocked) door: push it open and wait for it to slide.
                    if self.door_dir[d] <= 0 { self.door_dir[d] = 1; self.door_timer[d] = 0.0; }
                } else {
                    self.runtime_sprites[idx].pos = next;
                }
            } else if self.quality.sim_distance > 0.0 {
                // Arrived at the waypoint: plan the next leg now, so a long re-plan interval never leaves it standing.
                self.enemies[n].path_timer = 0.0;
            }
        }
        for (m, dmg) in unit_hits {
            self.damage_enemy(m, dmg);
        }
        for (spec, from, z, dir) in volleys {
            self.spawn_projectile(spec, from, z, dir);
        }
        if player_damage > 0 && self.invuln <= 0.0 {
            self.say(format!("Under attack! -{player_damage} HP"), 0.8);
            self.hurt(player_damage);
            for (dir, dmg) in player_pushes {
                self.shove(Target::Player, dir, dmg);
            }
        }
    }

    // ---------------------------------------------------------------- projectiles and DamageRays

    /// Launch `spec` from `from` at height `z` along `dir` (any length; zero does nothing).
    /// Game scripts use this through [`Ctx::spawn_projectile`].
    pub fn spawn_projectile(&mut self, spec: Projectile, from: Vec2, z: f64, dir: Vec2) {
        let len = dir.len();
        if len < 1e-9 || self.shots.len() >= MAX_SHOTS {
            return;
        }
        let pulse = spec.rays.map_or(0.0, |r| r.interval * 0.5);
        self.shots.push(Shot { spec, pos: from, z, dir: dir * (1.0 / len), age: 0.0, pulse, vz: spec.lob, bounces: spec.bounces, tethers: [NO_TETHER; MAX_TETHERS] });
    }

    /// The player fires `spec` along the crosshair, from chest height.
    fn fire_player_projectile(&mut self, spec: Projectile) {
        self.fire_player_projectile_at(spec, 0.0);
    }

    /// Release the queued rest of a volley when its time comes (an empty queue costs nothing).
    fn update_volley(&mut self, dt: f64) {
        if self.volley.is_empty() || self.phase != Phase::Playing {
            self.volley.clear();
            return;
        }
        let queued = std::mem::take(&mut self.volley);
        for (t, spec, off) in queued {
            if t - dt <= 0.0 {
                self.fire_player_projectile_at(spec, off);
            } else {
                self.volley.push((t - dt, spec, off));
            }
        }
    }

    /// Like [`Game::fire_player_projectile`], turned `offset` radians from the crosshair.
    fn fire_player_projectile_at(&mut self, spec: Projectile, offset: f64) {
        let dir = Vec2::from_angle(self.angle + offset);
        let ahead = self.pos + dir * 0.45;
        let from = if self.cur.is_solid(ahead.x.floor() as i32, ahead.y.floor() as i32) { self.pos } else { ahead };
        let z = self.eye_z() - 0.12;
        self.noise = self.noise.max(1.0);
        self.spawn_projectile(spec, from, z, dir);
    }

    /// Everything `faction` can hurt, as (what, where, height of its middle, radius).
    fn hostile_targets(&self, faction: Faction) -> Vec<(Target, Vec2, f64, f64)> {
        let mut out = Vec::new();
        if faction.hostile_to(Faction::Origin) {
            out.push((Target::Player, self.pos, self.z + 0.3, self.world.player.radius));
        }
        for (n, e) in self.enemies.iter().enumerate() {
            if e.health <= 0 || !faction.hostile_to(e.faction) {
                continue;
            }
            let s = &self.runtime_sprites[e.sprite_index];
            let mid = self.cur.floor_at(s.pos) + s.kind.elevation() + s.kind.size().1 * s.scale * 0.5;
            out.push((Target::Unit(n), s.pos, mid, 0.22 * s.scale));
        }
        out
    }

    fn damage_target(&mut self, target: Target, amount: i32) {
        if amount <= 0 {
            return;
        }
        match target {
            Target::Player => {
                if self.invuln <= 0.0 {
                    self.say(format!("Hit! -{amount} HP"), 0.8);
                }
                self.hurt(amount);
            }
            Target::Unit(n) => {
                self.damage_enemy(n, amount);
            }
        }
    }

    /// Fire a DamageRay from the shot to every hostile it can see within its emitter's range.
    fn emit_rays(&mut self, shot: &Shot, damage: i32) {
        let Some(emitter) = shot.spec.rays else { return };
        let level = Rc::clone(&self.cur);
        for (target, pos, z, _) in self.hostile_targets(shot.spec.faction) {
            if (pos - shot.pos).len() <= emitter.range && has_line_of_sight(&level, &self.door_open, shot.pos, pos) {
                self.rays.push(RayFx { from: shot.pos, from_z: shot.z, to: pos, to_z: z, ttl: 0.2 });
                self.damage_target(target, damage);
            }
        }
    }

    /// Sticky DamageRays: attach to hostiles in sight (once per pulse), then burn whatever is attached.
    fn update_tethers(&mut self, s: &mut Shot, emitter: &crate::projectile::RayEmitter, dt: f64) {
        let level = Rc::clone(&self.cur);
        let targets = self.hostile_targets(s.spec.faction);
        let slots = emitter.max_tethers.min(MAX_TETHERS);
        // 1. Keep or release what is already attached.
        for i in 0..MAX_TETHERS {
            let Some(t) = s.tethers[i].target else { continue };
            if i >= slots {
                s.tethers[i] = NO_TETHER;
                continue;
            }
            let Some(&(_, pos, _, _)) = targets.iter().find(|(tt, ..)| *tt == t) else {
                s.tethers[i] = NO_TETHER; // dead, or no longer hostile
                continue;
            };
            if (pos - s.pos).len() > emitter.range * 1.25 {
                s.tethers[i] = NO_TETHER;
                continue;
            }
            if has_line_of_sight(&level, &self.door_open, s.pos, pos) {
                s.tethers[i].blind = 0.0;
                s.tethers[i].acc += emitter.tether_dps * dt;
                let whole = s.tethers[i].acc.floor();
                if whole >= 1.0 {
                    s.tethers[i].acc -= whole;
                    self.damage_target(t, whole as i32);
                }
            } else {
                s.tethers[i].blind += dt;
                if s.tethers[i].blind > 0.5 {
                    s.tethers[i] = NO_TETHER;
                }
            }
        }
        // 2. On a pulse, grab the nearest visible hostiles that are not attached yet.
        if s.pulse <= 0.0 {
            let mut fresh: Vec<(f64, Target, Vec2, f64)> = targets
                .iter()
                .filter(|(t, pos, ..)| {
                    (*pos - s.pos).len() <= emitter.range
                        && !s.tethers[..slots].iter().any(|k| k.target == Some(*t))
                        && has_line_of_sight(&level, &self.door_open, s.pos, *pos)
                })
                .map(|(t, pos, z, _)| ((*pos - s.pos).len(), *t, *pos, *z))
                .collect();
            fresh.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (_, t, pos, z) in fresh {
                if let Some(slot) = s.tethers[..slots].iter().position(|k| k.target.is_none()) {
                    s.tethers[slot] = Tether { target: Some(t), blind: 0.0, acc: 0.0 };
                    self.rays.push(RayFx { from: s.pos, from_z: s.z, to: pos, to_z: z, ttl: 0.2 });
                }
            }
        }
    }

    /// The shot goes off: splash damage, a final volley of rays, a flash.
    fn detonate(&mut self, shot: &Shot, direct: Option<Target>) {
        let spec = shot.spec;
        if spec.splash_radius > 0.0 {
            for (target, pos, _, r) in self.hostile_targets(spec.faction) {
                if Some(target) == direct {
                    continue; // already took the direct hit
                }
                let gap = ((pos - shot.pos).len() - r).max(0.0);
                if gap < spec.splash_radius {
                    let falloff = 0.3 + 0.7 * (1.0 - gap / spec.splash_radius);
                    let dmg = (spec.splash_damage as f64 * falloff) as i32;
                    self.damage_target(target, dmg);
                    let away = pos - shot.pos;
                    if away.len() > 1e-9 {
                        self.shove(target, away * (1.0 / away.len()), dmg);
                    }
                }
            }
        }
        if let Some(emitter) = spec.rays {
            self.emit_rays(shot, emitter.burst_damage);
        }
        let radius = if spec.splash_radius > 0.0 { spec.splash_radius } else { 0.3 };
        let total = if spec.splash_radius > 0.0 { 0.45 } else { 0.15 };
        self.blasts.push(BlastFx { kind: SpriteKind::Blast, pos: shot.pos, z: shot.z, ttl: total, total, radius });
    }

    /// Fly one shot for `dt`. Returns it if it is still in the air.
    fn step_shot(&mut self, mut s: Shot, dt: f64) -> Option<Shot> {
        let level = Rc::clone(&self.cur);
        s.age += dt;
        let dist = s.spec.speed * dt;
        let steps = ((dist / 0.12).ceil() as usize).max(1); // small steps: never skip through a thin door panel
        let sub = dist / steps as f64;
        let ballistic = s.spec.gravity != 0.0 || s.vz != 0.0;
        let sub_dt = dt / steps as f64;
        for _ in 0..steps {
            let next = s.pos + s.dir * sub;
            let (tx, ty) = (next.x.floor() as i32, next.y.floor() as i32);
            let door_shut = |x: i32, y: i32| level.door_index(x, y).map_or(false, |d| self.door_open[d] < 0.5);
            let shut_door = door_shut(tx, ty);
            if ballistic {
                // Gravity pulls it down; the floor and ceiling bounce it (or, with no bounces left, set it off).
                let e = s.spec.restitution;
                s.vz -= s.spec.gravity * sub_dt;
                s.z += s.vz * sub_dt;
                let floor = level.floor_height(s.pos.x.floor() as i32, s.pos.y.floor() as i32);
                if s.z < floor {
                    let up = -s.vz * e;
                    s.z = floor;
                    if up < 0.5 {
                        s.vz = 0.0; // settled: it rolls, slowing as it goes
                        s.spec.speed *= (-2.5 * sub_dt).exp();
                    } else if s.bounces > 0 {
                        s.vz = up;
                        s.bounces -= 1;
                    } else {
                        self.detonate(&s, None);
                        return None;
                    }
                } else if s.z > level.ceiling_z() {
                    if s.bounces > 0 {
                        s.z = level.ceiling_z();
                        s.vz = -s.vz.abs() * e;
                        s.bounces -= 1;
                    } else {
                        self.detonate(&s, None);
                        return None;
                    }
                }
                if level.is_solid(tx, ty) || shut_door {
                    if s.bounces == 0 {
                        self.detonate(&s, None);
                        return None;
                    }
                    // Reflect off whichever wall it hit and lose some speed.
                    let (px, py) = (s.pos.x.floor() as i32, s.pos.y.floor() as i32);
                    let hit_x = level.is_solid(tx, py) || door_shut(tx, py);
                    let hit_y = level.is_solid(px, ty) || door_shut(px, ty);
                    if hit_x {
                        s.dir.x = -s.dir.x;
                    }
                    if hit_y {
                        s.dir.y = -s.dir.y;
                    }
                    if !hit_x && !hit_y {
                        s.dir = s.dir * -1.0; // a corner
                    }
                    s.spec.speed *= e;
                    s.bounces -= 1;
                    continue;
                }
            } else if level.is_solid(tx, ty) || shut_door || s.z < level.floor_height(tx, ty) - 0.02 || s.z > level.ceiling_z() {
                self.detonate(&s, None);
                return None;
            }
            s.pos = next;
            for (target, pos, mid, r) in self.hostile_targets(s.spec.faction) {
                if (pos - s.pos).len() < s.spec.radius + r && (s.z - mid).abs() < 0.55 {
                    self.damage_target(target, s.spec.damage);
                    self.shove(target, s.dir, s.spec.damage);
                    self.detonate(&s, Some(target));
                    return None;
                }
            }
        }
        if let Some(emitter) = s.spec.rays {
            s.pulse -= dt;
            if emitter.stick {
                self.update_tethers(&mut s, &emitter, dt);
                if s.pulse <= 0.0 {
                    s.pulse += emitter.interval;
                }
            } else if s.pulse <= 0.0 {
                self.emit_rays(&s, emitter.damage);
                s.pulse += emitter.interval;
            }
        }
        if s.age >= s.spec.life {
            self.detonate(&s, None);
            return None;
        }
        Some(s)
    }

    fn update_shots(&mut self, dt: f64) {
        let shots = std::mem::take(&mut self.shots);
        let mut flying = Vec::with_capacity(shots.len());
        for s in shots {
            if let Some(s) = self.step_shot(s, dt) {
                flying.push(s);
            }
        }
        // Shots spawned while this ran (none today, but scripts may) were pushed to `self.shots`.
        flying.append(&mut self.shots);
        self.shots = flying;
    }

    fn update_fx(&mut self, dt: f64) {
        for r in &mut self.rays {
            r.ttl -= dt;
        }
        self.rays.retain(|r| r.ttl > 0.0);
        for b in &mut self.blasts {
            b.ttl -= dt;
        }
        self.blasts.retain(|b| b.ttl > 0.0);
    }

    /// Projectiles, DamageRays and blasts as sprites for this frame.
    fn effect_sprites(&self) -> Vec<Sprite> {
        let level = &self.cur;
        let make = |kind: SpriteKind, pos: Vec2, z: f64, scale: f64| {
            let mut sprite = Sprite::new(kind, pos);
            sprite.scale = scale;
            sprite.lift = z - kind.size().1 * scale * 0.5 - level.floor_at(pos) - kind.elevation();
            sprite
        };
        let mut out = Vec::new();
        for s in &self.shots {
            let kind = match s.spec.kind {
                ProjectileKind::Bolt => SpriteKind::Bolt,
                ProjectileKind::Fireball => SpriteKind::Fireball,
                ProjectileKind::BigBall => SpriteKind::BigBall,
            };
            out.push(make(kind, s.pos, s.z, 1.0));
        }
        // Attached DamageRays follow their target every frame.
        let mut stuck: Vec<(Vec2, f64, Vec2, f64)> = Vec::new();
        for s in &self.shots {
            if s.spec.rays.is_none() {
                continue;
            }
            let targets = self.hostile_targets(s.spec.faction);
            for t in s.tethers.iter().filter_map(|t| t.target) {
                if let Some(&(_, pos, z, _)) = targets.iter().find(|(tt, ..)| *tt == t) {
                    stuck.push((s.pos, s.z, pos, z));
                }
            }
        }
        for (from, from_z, to, to_z) in stuck {
            let n = (((to - from).len() / 0.3).ceil() as usize).clamp(2, 48);
            for i in 0..=n {
                let t = i as f64 / n as f64;
                out.push(make(SpriteKind::RaySpark, from + (to - from) * t, from_z + (to_z - from_z) * t, 1.0));
            }
        }
        for r in &self.rays {
            // A ray is a line of sparks from the projectile to its target.
            let n = (((r.to - r.from).len() / 0.3).ceil() as usize).clamp(2, 48);
            for i in 0..=n {
                let t = i as f64 / n as f64;
                out.push(make(SpriteKind::RaySpark, r.from + (r.to - r.from) * t, r.from_z + (r.to_z - r.from_z) * t, 1.0));
            }
        }
        for b in &self.blasts {
            let progress = 1.0 - b.ttl / b.total;
            let scale = if b.kind == SpriteKind::Slash { b.radius * (0.55 + 0.45 * progress) } else { (b.radius * 2.0 * (0.25 + 0.75 * progress)).max(0.2) };
            out.push(make(b.kind, b.pos, b.z, scale));
        }
        out
    }

    /// Where the camera is this frame: at the player's eye, or (third person) pulled back behind and
    /// above them, sliding forward if a wall is in the way.
    pub fn view(&self) -> View {
        let level = &self.world.levels[self.level_idx];
        // Blend between the last two physics ticks so motion is smooth at any frame rate.
        let a = self.alpha;
        let pos = self.prev_pos + (self.pos - self.prev_pos) * a;
        let turn = (self.angle - self.prev_angle + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        let angle = self.prev_angle + turn * a;
        let eye = self.prev_eye + (self.eye_z() - self.prev_eye) * a;
        let mut v = View { pos, z: eye, yaw: angle, pitch: self.pitch, fov_deg: self.world.fov_deg };
        if let CameraMode::ThirdPerson { distance, height } = self.world.camera {
            // The camera orbits the player's chest: looking up lowers it, looking down raises it.
            let dir = Vec2::from_angle(angle);
            let chest = self.z + 0.45;
            let rise = height + eye - chest;
            let full = distance.hypot(rise).max(0.5);
            let elev = (rise.atan2(distance) - self.pitch).clamp(-0.25, 1.45);
            let wanted = full * elev.cos();
            let free = raycast::cast_doors(level, pos, dir * -1.0, &self.door_open).map_or(wanted, |h| h.distance - 0.3);
            let back = free.clamp(0.25, wanted);
            v.pos = pos - dir * back;
            // Never below the player's feet or the floor under the camera, never through the ceiling.
            let lowest = (self.z + 0.25).max(level.floor_at(v.pos) + 0.2);
            v.z = (chest + back * elev.tan()).clamp(lowest, (level.ceiling_z() - 0.15).max(lowest));
            v.pitch = -((v.z - chest).atan2(back));
        }
        v
    }

    /// Draw the current view into `fb`.
    pub fn render(&mut self, fb: &mut Framebuffer) {
        let level = &self.world.levels[self.level_idx];
        let view = self.view();
        let effects = self.effect_sprites();
        let mut visible: Vec<&Sprite> = self
            .runtime_sprites
            .iter()
            .enumerate()
            .filter(|(i, _)| self.alive[*i])
            .map(|(_, s)| s)
            .collect();
        visible.extend(effects.iter());
        // The player's own figure, only when the camera is not their eyes.
        let hero = Sprite { lift: (self.z - level.floor_at(self.pos)).max(0.0), ..Sprite::new(SpriteKind::Player, self.pos) };
        let mut drawn = visible.clone();
        if self.world.camera != CameraMode::FirstPerson && self.phase != Phase::Defeated {
            drawn.push(&hero);
        }
        self.renderer.set_time(self.anim_clock);
        let tier = self.governor.as_ref().map_or(Tier { aa: self.quality.aa, scale: 1.0 }, |g| g.tier());
        let (w, h) = (fb.width(), fb.height());
        let f = tier.aa.factor();
        self.aa_tiles = (0, 0);
        if f == 1 && tier.scale >= 0.999 {
            self.renderer.render(fb, level, &view, &drawn, &self.door_open);
        } else if f > 1 && tier.scale >= 0.999 && self.quality.adaptive_aa {
            // Draw once, then redraw only the tiles with edges at f x f samples per pixel.
            let st = crate::adaptive::render_adaptive(self.renderer.as_mut(), fb, level, &view, &drawn, &self.door_open, f, self.quality.aa_threshold, self.quality.aa_edges);
            self.aa_tiles = (st.tiles_refined, st.tiles_total);
        } else {
            // Draw the 3D view at another size, then fit it to the window: 2x2 supersampling draws four
            // samples per pixel and averages them; a reduced scale draws fewer pixels and stretches them.
            let reduced = tier.scale < 0.999;
            let (iw, ih) = if reduced {
                (((w as f64 * tier.scale).round() as usize).max(1), ((h as f64 * tier.scale).round() as usize).max(1))
            } else {
                (w * f, h * f)
            };
            let mut scene = match self.scene.take() {
                Some(s) if s.width() == iw && s.height() == ih => s,
                _ => Framebuffer::new(iw, ih),
            };
            self.renderer.render(&mut scene, level, &view, &drawn, &self.door_open);
            if reduced {
                fb.upscale_from(&scene);
            } else {
                fb.resolve_from(&scene, f);
            }
            self.scene = Some(scene);
        }
        let mut data = self.hud_data(&visible);
        data.lock = self.target.filter(|&n| self.enemies[n].health > 0).and_then(|n| {
            let e = &self.enemies[n];
            let sprite = self.runtime_sprites[e.sprite_index];
            let (l, t, r, b, _) = self.renderer.sprite_rect(&view, &sprite, level.floor_at(sprite.pos), fb.width(), fb.height())?;
            Some(LockOn {
                rect: (l as i32, t as i32, r as i32, b as i32),
                health_frac: e.health as f32 / e.max_health.max(1) as f32,
            })
        });
        self.hud.draw(fb, &self.world.ui, &data);
    }

    // ---------------------------------------------------------------- waves

    fn reset_waves(&mut self) {
        self.wave = 0;
        self.wave_rr = 0;
        self.wave_phase = match &self.world.waves {
            Some(w) if !w.list.is_empty() => WavePhase::Countdown(w.intermission.min(3.0)),
            _ => WavePhase::Done,
        };
        if self.world.waves.is_some() {
            self.set_var("wave", 0);
            self.set_var("wave_left", 0);
            self.set_var("wave_timer", 0);
        }
    }

    fn update_waves(&mut self, dt: f64) {
        let Some(cfg) = self.world.waves.as_ref() else { return };
        let (intermission, stagger, finish) = (cfg.intermission, cfg.stagger, cfg.finish_when_done && !cfg.endless);
        let level = Rc::clone(&self.cur);
        let mut spawners: Vec<(i32, i32)> = level.spawners().to_vec();
        if spawners.is_empty() {
            spawners.push((self.pos.x.floor() as i32, self.pos.y.floor() as i32));
        }
        match std::mem::replace(&mut self.wave_phase, WavePhase::Done) {
            WavePhase::Countdown(t) => {
                let t = t - dt;
                if t > 0.0 {
                    self.wave_phase = WavePhase::Countdown(t);
                    self.set_var("wave_timer", t.ceil() as i64);
                } else {
                    let next = self.wave + 1;
                    match self.world.waves.as_ref().and_then(|w| w.wave_for(next)) {
                        Some(w) => {
                            self.wave = next;
                            let mut queue: Vec<(EnemyKind, bool)> = Vec::new();
                            for (k, n) in &w.enemies {
                                queue.extend(std::iter::repeat((*k, false)).take(*n as usize));
                            }
                            if let Some(b) = w.boss {
                                queue.push((b, true));
                            }
                            // Mix kinds instead of spawning them in clumps: interleave by index.
                            let n = queue.len();
                            let mut mixed = Vec::with_capacity(n);
                            let (mut lo, mut hi) = (0, n);
                            while lo < hi {
                                mixed.push(queue[lo]);
                                lo += 1;
                                if lo < hi {
                                    hi -= 1;
                                    mixed.push(queue[hi]);
                                }
                            }
                            // The boss always comes last.
                            mixed.sort_by_key(|&(_, boss)| boss);
                            self.set_var("wave", next);
                            self.set_var("wave_timer", 0);
                            self.say(format!("Wave {next}"), 2.5);
                            self.events.push(Event::WaveStarted { number: next });
                            self.wave_phase = WavePhase::Spawning { queue: mixed, timer: 0.0 };
                        }
                        None => self.wave_phase = WavePhase::Done,
                    }
                }
            }
            WavePhase::Spawning { mut queue, mut timer } => {
                timer -= dt;
                if timer <= 0.0 && !queue.is_empty() {
                    let (kind, boss) = queue.remove(0);
                    let (tx, ty) = spawners[self.wave_rr % spawners.len()];
                    self.wave_rr += 1;
                    self.spawn_unit(if boss { Faction::Boss } else { Faction::Enemy }, kind, tx, ty);
                    timer = stagger;
                }
                self.set_var("wave_left", (queue.len() + self.enemies_alive()) as i64);
                self.wave_phase = if queue.is_empty() { WavePhase::Fighting } else { WavePhase::Spawning { queue, timer } };
            }
            WavePhase::Fighting => {
                let left = self.enemies_alive();
                self.set_var("wave_left", left as i64);
                if left == 0 {
                    let number = self.wave;
                    self.events.push(Event::WaveCleared { number });
                    let more = self.world.waves.as_ref().map_or(false, |w| w.wave_for(number + 1).is_some());
                    if more {
                        self.wave_phase = WavePhase::Countdown(intermission);
                    } else {
                        self.events.push(Event::AllWavesCleared);
                        self.wave_phase = WavePhase::Done;
                        if finish {
                            self.finish_requested = true;
                        }
                    }
                } else {
                    self.wave_phase = WavePhase::Fighting;
                }
            }
            WavePhase::Done => {}
        }
    }
}

fn make_rasterizer(kind: RasterizerKind, level: &Level, lighting: crate::world::Lighting, art: &[(SpriteKind, crate::art::SpriteArt)]) -> Box<dyn Rasterizer> {
    match kind {
        RasterizerKind::Raycast => Box::new(Renderer::new(level, lighting).with_art(art)),
        RasterizerKind::Triangles => Box::new(TriRenderer::new(level, lighting).with_art(art)),
    }
}

/// Bind hotbar slots to their items: check the ids, then copy label/icon/ammo count from the item
/// into slots that didn't set their own.
fn resolve_items(world: &mut World) -> io::Result<()> {
    for (i, a) in world.items.iter().enumerate() {
        if world.items[..i].iter().any(|b| b.id == a.id) {
            return Err(invalid(format!("two items share the id '{}'", a.id)));
        }
    }
    if let Some(id) = &world.default_item {
        if !world.items.iter().any(|i| &i.id == id) {
            return Err(invalid(format!("default item '{id}' is not declared (use `World::item`)")));
        }
    }
    for (n, slot) in world.ui.hotbar.slots.iter_mut().enumerate() {
        let Some(id) = slot.item.clone() else { continue };
        let Some(item) = world.items.iter().find(|i| i.id == id) else {
            return Err(invalid(format!("hotbar slot {} uses item '{id}', which is not declared (use `World::item`)", n + 1)));
        };
        if slot.label.is_empty() {
            slot.label = item.label.clone();
        }
        if slot.icon.is_none() {
            slot.icon = item.icon;
        }
        if slot.count.is_none() {
            slot.count = item.ammo.as_ref().map(|a| format!("{{{}}}", a.var));
        }
    }
    Ok(())
}

fn has_line_of_sight(level: &Level, doors: &[f64], from: Vec2, to: Vec2) -> bool {
    let delta = to - from; let dist = delta.len();
    if dist < 0.01 { return true; }
    let dir = delta * (1.0 / dist);
    raycast::cast_doors(level, from, dir, doors).map_or(true, |hit| hit.distance + 0.12 >= dist)
}

/// Grid BFS: returns the first tile on a shortest walkable route to the player's tile.
/// Walls and locked doors block it; ordinary doors do not (enemies open them).
fn next_path_step(level: &Level, from: Vec2, to: Vec2) -> Option<(i32, i32)> {
    use std::collections::VecDeque;
    let (sx, sy) = (from.x.floor() as i32, from.y.floor() as i32);
    let (gx, gy) = (to.x.floor() as i32, to.y.floor() as i32);
    if (sx, sy) == (gx, gy) { return Some((gx, gy)); }
    let w = level.width() as i32; let h = level.height() as i32;
    if sx < 0 || sy < 0 || sx >= w || sy >= h { return None; }
    let mut seen = vec![false; (w * h).max(0) as usize];
    let mut first = vec![None; seen.len()];
    let mut q = VecDeque::new();
    let start = (sy * w + sx) as usize; seen[start] = true; q.push_back((sx, sy));
    while let Some((x,y)) = q.pop_front() {
        for (dx,dy) in [(1,0),(-1,0),(0,1),(0,-1)] {
            let (nx,ny)=(x+dx,y+dy);
            if nx<0 || ny<0 || nx>=w || ny>=h || !level.can_step((x,y),(nx,ny)) { continue; }
            let i=(ny*w+nx) as usize; if seen[i] { continue; }
            seen[i]=true; first[i]=if (x,y)==(sx,sy) { Some((nx,ny)) } else { first[(y*w+x) as usize] };
            if (nx,ny)==(gx,gy) { return first[i]; }
            q.push_back((nx,ny));
        }
    }
    None
}

fn invalid(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

#[cfg(test)]
mod tests {
    #[test]
    fn game_time_drives_animated_sprite_pictures() {
        // A blue/red blinking picture for the barrel; stepping the game moves its clock, and the picture on screen changes.
        let mut art = crate::art::SpriteArt::new("blink", 1, 1);
        art.palette = vec![Rgb(0, 0, 255), Rgb(255, 0, 0)];
        art.frames[0].px = vec![Some(0)];
        art.add_frame(0, false);
        art.frames[1].px = vec![Some(1)];
        let level = Level::new("t", 10, 10)
            .room(Room::new("Hall", 1, 1, 8, 8).floor(crate::material::Material::Flat(Rgb(70, 70, 74))))
            .spawn(2.5, 5.5, Facing::East)
            .sprite(SpriteKind::Barrel, 4, 5);
        let mut g = Game::new(World::new("T").level(level).sprite_art(SpriteKind::Barrel, art)).unwrap();
        assert_eq!(g.anim_clock, 0.0);
        let (mut blue, mut red) = (false, false);
        for _ in 0..30 {
            g.step(0.05, &Input::default());
            let mut fb = Framebuffer::new(80, 60);
            g.render(&mut fb);
            let px: Vec<Rgb> = (0..60).flat_map(|y| (0..80).map(move |x| (x, y))).map(|(x, y)| fb.get(x, y)).collect();
            blue |= px.iter().filter(|c| c.2 > 60 && c.0 == 0 && c.1 == 0).count() > 10;
            red |= px.iter().filter(|c| c.0 > 60 && c.1 == 0 && c.2 == 0).count() > 10;
        }
        assert!((g.anim_clock - 1.5).abs() < 1e-9);
        assert!(blue && red, "both frames showed while the game ran: blue {blue} red {red}");
    }

    use super::*;
    use crate::level::{Facing, Room};
    use crate::sprite::SpriteKind;
    use crate::ui::{Hotbar, Ui};
    use crate::rules::Rules;

    fn game() -> Game {
        let level = Level::new("t", 10, 10)
            .room(Room::new("Hall", 1, 1, 8, 8))
            .spawn(2.5, 5.5, Facing::East)
            .sprite(SpriteKind::Treasure, 4, 5)
            .sprite(SpriteKind::Barrel, 7, 5);
        Game::new(World::new("T").level(level)).unwrap()
    }

    fn hold(forward: bool) -> Input {
        Input { forward, ..Input::default() }
    }

    #[test]
    fn walks_forward_and_collects_treasure() {
        let mut g = game();
        for _ in 0..60 {
            g.step(1.0 / 30.0, &hold(true));
        }
        assert_eq!(g.collected, 1);
        assert!(g.status().contains("Treasure 1/1"));
    }

    #[test]
    fn sprint_moves_faster_than_walking() {
        let open = || {
            let level = Level::new("t", 12, 10).room(Room::new("Hall", 1, 1, 10, 8)).spawn(2.5, 5.5, Facing::East);
            Game::new(World::new("T").level(level)).unwrap()
        };
        let mut walking = open();
        let mut sprinting = open();
        for _ in 0..15 {
            walking.step(1.0 / 30.0, &Input { forward: true, ..Input::default() });
            sprinting.step(1.0 / 30.0, &Input { forward: true, sprint: true, ..Input::default() });
        }
        assert!(sprinting.position().x > walking.position().x);
    }

    #[test]
    fn walls_and_barrels_block() {
        let mut g = game();
        for _ in 0..600 {
            g.step(1.0 / 30.0, &hold(true));
        }
        // Barrel at x=7.5 stops us (radius .25 + .28) well before the wall at x=9.
        assert!(g.position().x < 7.5 - 0.5, "stopped at {}", g.position().x);
    }

    #[test]
    fn hitscan_weapon_damages_visible_enemy() {
        let level = Level::new("arena", 12, 8)
            .room(Room::new("Arena", 1, 1, 10, 6))
            .spawn(2.5, 4.5, Facing::East)
            .enemy(EnemyKind::Skeleton, 6, 4);
        let mut g = Game::new(World::new("Test").level(level)).unwrap();
        g.step(1.0 / 30.0, &Input { fire: true, ..Input::default() });
        assert_eq!(g.enemies[0].health, 40);
    }

    #[test]
    fn enemies_pathfind_around_walls_after_detection() {
        let level = Level::new("arena", 12, 10)
            .room(Room::new("Arena", 1, 1, 10, 8))
            .block(5, 4, crate::material::Material::Stone)
            .spawn(7.5, 4.5, Facing::West)
            .enemy(EnemyKind::Skeleton, 3, 4);
        let mut g = Game::new(World::new("Test").level(level)).unwrap();
        let start = g.runtime_sprites[g.enemies[0].sprite_index].pos;
        for _ in 0..90 { g.step(1.0 / 30.0, &Input::default()); }
        let end = g.runtime_sprites[g.enemies[0].sprite_index].pos;
        assert!((end - start).len() > 0.5, "enemy should have moved from {start:?} to {end:?}");
    }

    #[test]
    fn unreachable_room_is_reported() {
        let level = Level::new("t", 12, 6)
            .room(Room::new("A", 1, 1, 3, 3))
            .room(Room::new("B", 6, 1, 3, 3))
            .spawn(2.5, 2.5, Facing::East);
        let err = Game::new(World::new("T").level(level)).err().expect("should fail");
        assert!(err.to_string().contains("room 'B'"), "{err}");
    }

    // ---------------------------------------------------------------- doors, keys, levels

    /// Two rooms joined by one door at (5, 3); the player starts in the left room facing it.
    fn door_world(door: impl Fn(Level) -> Level) -> Game {
        let level = Level::new("doors", 14, 7)
            .room(Room::new("Left", 1, 1, 4, 5))
            .room(Room::new("Right", 6, 1, 6, 5))
            .spawn(3.5, 3.5, Facing::East)
            .sprite(SpriteKind::GoldKey, 2, 5)
            .sprite(SpriteKind::Treasure, 10, 3);
        Game::new(World::new("T").level(door(level))).unwrap()
    }

    fn run(g: &mut Game, secs: f64, input: Input) {
        for _ in 0..(secs * 30.0) as usize {
            g.step(1.0 / 30.0, &input);
        }
    }

    #[test]
    fn a_shut_door_blocks_until_opened_with_use() {
        let mut g = door_world(|l| l.sliding_door(5, 3));
        run(&mut g, 2.0, hold(true));
        assert!(g.position().x < 5.0, "walked through a shut door: {}", g.position().x);
        g.step(1.0 / 30.0, &Input { use_: true, ..Input::default() });
        run(&mut g, 1.5, Input::default()); // it slides open
        assert!(g.door_open[0] >= 1.0);
        run(&mut g, 2.0, hold(true));
        assert!(g.position().x > 6.0, "stuck at {}", g.position().x);
    }

    #[test]
    fn a_door_closes_again_when_nobody_is_in_it() {
        let mut g = door_world(|l| l.sliding_door(5, 3));
        g.step(1.0 / 30.0, &Input { use_: true, ..Input::default() });
        run(&mut g, 1.0, Input::default());
        assert!(g.door_open[0] >= 1.0);
        let hold = g.world.rules.door_hold;
        run(&mut g, hold + 1.5, Input::default());
        assert_eq!(g.door_open[0], 0.0);
    }

    #[test]
    fn a_closing_door_never_crushes_the_player() {
        let mut g = door_world(|l| l.sliding_door(5, 3));
        g.pos = Vec2::new(5.5, 3.5); // standing in the doorway
        g.door_open[0] = 1.0;
        let hold = g.world.rules.door_hold;
        run(&mut g, hold + 2.0, Input::default());
        assert!(g.door_open[0] > 0.5, "door shut on the player");
    }

    #[test]
    fn closed_doors_hide_what_is_behind_them_and_open_ones_do_not() {
        let g = door_world(|l| l.sliding_door(5, 3));
        let dir = Vec2::new(1.0, 0.0);
        let shut = raycast::cast_doors(g.level(), g.pos, dir, &[0.0]).unwrap();
        assert_eq!(shut.tile, (5, 3));
        assert!((shut.distance - 2.0).abs() < 1e-9, "panel sits mid-tile: {}", shut.distance);
        let open = raycast::cast_doors(g.level(), g.pos, dir, &[1.0]).unwrap();
        assert_eq!(open.tile, (12, 3));
        let half = raycast::cast_doors(g.level(), Vec2::new(3.5, 3.2), dir, &[0.5]).unwrap();
        assert_eq!(half.tile, (5, 3), "left half of the panel is still in the way");
    }

    #[test]
    fn locked_door_needs_its_key() {
        let mut g = door_world(|l| l.locked_door(5, 3, KeyColor::Gold));
        g.step(1.0 / 30.0, &Input { use_: true, ..Input::default() });
        assert_eq!(g.door_dir[0], 0);
        assert!(g.status().contains("Locked"));
        // Walk to the key in the corner (2.5, 5.5), then back to the door.
        g.set_view(Vec2::new(2.5, 4.5), 90.0);
        run(&mut g, 1.0, hold(true));
        assert!(g.has_key(KeyColor::Gold));
        g.set_view(Vec2::new(3.5, 3.5), 0.0);
        g.step(1.0 / 30.0, &Input { use_: true, ..Input::default() });
        assert!(g.door_dir[0] > 0, "door should now open");
    }

    #[test]
    fn missing_key_is_a_level_error() {
        let level = Level::new("t", 12, 6)
            .room(Room::new("A", 1, 1, 3, 3))
            .room(Room::new("B", 5, 1, 3, 3))
            .locked_door(4, 2, KeyColor::Silver)
            .spawn(2.5, 2.5, Facing::East);
        let err = Game::new(World::new("T").level(level)).err().expect("should fail");
        assert!(err.to_string().contains("silver key"), "{err}");
    }

    #[test]
    fn medkits_heal_but_only_when_hurt() {
        let level = Level::new("t", 10, 6)
            .room(Room::new("A", 1, 1, 8, 4))
            .spawn(2.5, 2.5, Facing::East)
            .sprite(SpriteKind::Medkit, 4, 2);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        run(&mut g, 1.5, hold(true));
        assert!(g.alive[0], "a medkit is wasted at full health");
        g.health = 40;
        g.set_view(Vec2::new(2.5, 2.5), 0.0);
        run(&mut g, 1.5, hold(true));
        assert_eq!(g.health, 75);
    }

    #[test]
    fn exit_advances_to_the_next_level_and_keeps_health() {
        let a = Level::new("one", 10, 5).room(Room::new("A", 1, 1, 8, 3)).spawn(1.5, 2.5, Facing::East).exit(5, 2);
        let b = Level::new("two", 10, 5).room(Room::new("B", 1, 1, 8, 3)).spawn(1.5, 2.5, Facing::East).exit(8, 2);
        let mut g = Game::new(World::new("T").levels([a, b])).unwrap();
        g.health = 60;
        run(&mut g, 2.0, hold(true));
        assert_eq!(g.level_index(), 1);
        assert_eq!(g.health(), 60);
        assert!(g.status().contains("L2/2"));
        run(&mut g, 3.0, hold(true));
        assert_eq!(g.phase(), Phase::Won);
    }

    #[test]
    fn a_level_without_an_exit_ends_when_all_treasure_is_found() {
        let mut g = game();
        run(&mut g, 2.0, hold(true));
        assert_eq!(g.phase(), Phase::Won);
    }

    #[test]
    fn defeat_can_be_retried_with_the_use_key() {
        let mut g = game();
        g.health = 0;
        g.phase = Phase::Defeated;
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.phase(), Phase::Defeated);
        g.step(1.0 / 30.0, &Input { use_: true, ..Input::default() });
        assert_eq!((g.phase(), g.health()), (Phase::Playing, 100));
    }

    #[test]
    fn enemies_open_doors_to_reach_you() {
        let level = Level::new("t", 14, 7)
            .room(Room::new("Left", 1, 1, 4, 5))
            .room(Room::new("Right", 6, 1, 6, 5))
            .sliding_door(5, 3)
            .spawn(2.5, 3.5, Facing::West)
            .enemy(EnemyKind::Skeleton, 9, 3);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.noise = 5.0; // a shot was heard: the skeleton is now alerted and hunts the player
        run(&mut g, 8.0, Input::default());
        assert!(g.runtime_sprites[g.enemies[0].sprite_index].pos.x < 5.0, "enemy should have come through the door");
    }

    #[test]
    fn gunfire_cannot_pass_a_shut_door() {
        let level = Level::new("t", 14, 7)
            .room(Room::new("Left", 1, 1, 4, 5))
            .room(Room::new("Right", 6, 1, 6, 5))
            .sliding_door(5, 3)
            .spawn(2.5, 3.5, Facing::East)
            .enemy(EnemyKind::Skeleton, 9, 3);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.step(1.0 / 30.0, &Input { fire: true, ..Input::default() });
        assert_eq!(g.enemies[0].health, 80);
    }

    // ---------------------------------------------------------------- data-driven gameplay

    fn arena(world: World, enemy_at: Option<(EnemyKind, i32, i32)>) -> Game {
        let mut level = Level::new("arena", 14, 8)
            .room(Room::new("Arena", 1, 1, 12, 6))
            .spawn(2.5, 4.5, Facing::East)
            .sprite(SpriteKind::Treasure, 3, 1);
        if let Some((k, x, y)) = enemy_at {
            level = level.enemy(k, x, y);
        }
        Game::new(world.level(level)).unwrap()
    }

    fn fire() -> Input {
        Input { fire: true, ..Input::default() }
    }

    fn wait(g: &mut Game, secs: f64) {
        run(g, secs, Input::default());
    }

    #[test]
    fn an_item_declared_by_the_game_is_what_the_fire_key_uses() {
        let world = World::new("T")
            .clear_items()
            .item(Item::new("zap").action(Action::Hitscan(Hitscan::new(100).range(20.0))).ammo("cells", 1.0).cooldown(0.1))
            .default_item(Some("zap"))
            .var("cells", 2);
        let mut g = arena(world, Some((EnemyKind::Guard, 8, 4)));
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.enemies[0].health, 20, "120 hp guard takes the declared 100 damage");
        assert_eq!(g.var("cells"), Some("1"));
        wait(&mut g, 0.3);
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.enemies[0].health, 0);
        wait(&mut g, 0.3);
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.var("cells"), Some("0"), "no ammo, no spending");
        assert!(g.status().contains("Out of ammo"), "{}", g.status());
    }

    #[test]
    fn with_no_items_declared_the_fire_key_does_nothing() {
        let mut g = arena(World::new("T").clear_items(), Some((EnemyKind::Skeleton, 8, 4)));
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.enemies[0].health, 80);
    }

    #[test]
    fn hotbar_slots_take_their_label_icon_and_ammo_from_the_item() {
        let world = World::new("T")
            .ui(Ui::new().hotbar(Hotbar::new().item("pistol").item("medkit")))
            .var("medkits", 2);
        let g = arena(world, None);
        let slots = &g.world.ui.hotbar.slots;
        assert_eq!(slots[0].label, "Pistol");
        assert_eq!(slots[1].label, "Medkit");
        assert_eq!(slots[1].count.as_deref(), Some("{medkits}"));
        assert!(slots[0].icon.is_some());
    }

    #[test]
    fn unknown_or_duplicate_items_are_reported() {
        let bad = World::new("T").ui(Ui::new().hotbar(Hotbar::new().item("laser")));
        let err = Game::new(bad.level(Level::new("t", 6, 6).room(Room::new("r", 1, 1, 4, 4)))).err().expect("should fail");
        assert!(err.to_string().contains("'laser'"), "{err}");
        let mut dup = World::new("T");
        dup.items.push(Item::new("pistol"));
        let err = Game::new(dup.level(Level::new("t", 6, 6).room(Room::new("r", 1, 1, 4, 4)))).err().expect("should fail");
        assert!(err.to_string().contains("share the id"), "{err}");
    }

    #[test]
    fn the_selected_hotbar_slot_decides_what_fire_does() {
        let world = World::new("T")
            .clear_items()
            .item(Item::new("weak").action(Action::Hitscan(Hitscan::new(10))))
            .item(Item::new("strong").action(Action::Hitscan(Hitscan::new(70))).cooldown(0.1))
            .ui(Ui::new().hotbar(Hotbar::new().item("weak").item("strong")));
        let mut g = arena(world, Some((EnemyKind::Guard, 8, 4)));
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.enemies[0].health, 110);
        wait(&mut g, 0.5);
        g.step(1.0 / 30.0, &Input { select_hotbar: Some(1), fire: true, ..Input::default() });
        assert_eq!(g.enemies[0].health, 40);
    }

    #[test]
    fn a_healing_item_spends_its_variable_and_refuses_at_full_health() {
        let world = World::new("T").var("medkits", 2);
        let mut g = arena(world, None);
        let medkit = Item::medkit();
        assert!(!g.use_item(&medkit), "full health: nothing is used");
        assert_eq!(g.var("medkits"), Some("2"));
        g.health = 30;
        assert!(g.use_item(&medkit));
        assert_eq!((g.health(), g.var("medkits")), (65, Some("1")));
    }

    #[test]
    fn custom_actions_and_event_hooks_script_the_game() {
        fn bomb(ctx: &mut Ctx) {
            let at = ctx.position();
            let n = ctx.damage_in_radius(Vec2::new(at.x + 5.0, at.y), 3.0, 1000);
            ctx.set_var("bombed", n);
        }
        fn count_kills(ctx: &mut Ctx, ev: &Event) {
            match ev {
                Event::EnemyKilled { .. } => { ctx.add_var("kills", 1.0, None); }
                Event::ItemUsed { id } if id == "bomb" => ctx.say("boom"),
                _ => {}
            }
        }
        let world = World::new("T")
            .clear_items()
            .item(Item::new("bomb").action(Action::Custom(bomb)))
            .default_item(Some("bomb"))
            .on_event(count_kills);
        let mut g = arena(world, Some((EnemyKind::Skeleton, 7, 4)));
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.var("bombed"), Some("1"));
        assert_eq!(g.var("kills"), Some("1"), "the hook saw the kill");
        assert!(g.status().contains("boom"));
    }

    #[test]
    fn a_pickup_can_be_redefined_by_the_game() {
        let world = World::new("T").pickup(
            SpriteKind::Treasure,
            Pickup::new().effect(Effect::add_var("gold", 10.0)).message("+10 gold, now {gold}"),
        );
        let mut g = arena(world, None);
        g.set_view(Vec2::new(3.5, 2.5), 270.0);
        run(&mut g, 0.5, hold(true));
        assert_eq!(g.var("gold"), Some("10"));
        assert_eq!(g.collected, 0, "it no longer counts as treasure");
        assert!(g.status().contains("+10 gold, now 10"), "{}", g.status());
    }

    #[test]
    fn enemy_stats_and_rules_come_from_the_world() {
        let world = World::new("T")
            .rules(Rules::new().max_health(50))
            .enemy_stats(EnemyKind::Skeleton, EnemyStats::defaults(EnemyKind::Skeleton).health(30).damage(40).aggro(20.0));
        let mut g = arena(world, Some((EnemyKind::Skeleton, 8, 4)));
        assert_eq!(g.health(), 50);
        assert_eq!(g.enemies[0].health, 30);
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.enemies[0].health, 0, "one 40 damage pistol shot kills a 30 hp skeleton");
    }

    #[test]
    fn level_hooks_run_for_their_level_and_can_spawn_enemies() {
        fn ambush(ctx: &mut Ctx, ev: &Event) {
            if let Event::LevelStarted { .. } = ev {
                ctx.spawn_enemy(EnemyKind::Spider, 10, 3);
            }
        }
        let level = Level::new("a", 14, 8).room(Room::new("A", 1, 1, 12, 6)).spawn(2.5, 4.5, Facing::East).on_event(ambush);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.enemies_alive(), 1);
        assert_eq!(g.alive.len(), g.runtime_sprites.len(), "spawned sprites are tracked");
    }

    #[test]
    fn dying_raises_an_event_and_templates_read_game_state() {
        fn on(ctx: &mut Ctx, ev: &Event) {
            if *ev == Event::PlayerDied {
                ctx.set_var("died", 1);
            }
        }
        let mut g = arena(World::new("T").on_event(on).var("note", "hi"), None);
        g.hurt(500);
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.var("died"), Some("1"));
        assert_eq!(g.template("{health}hp {note} {treasure}/{treasure_total}"), "0hp hi 0/1");
    }

    // ---------------------------------------------------------------- lock-on (Track)

    /// Player at (2.5, 4.5) facing east; an enemy `deg` degrees off the crosshair, 6 tiles away.
    fn offset_enemy(deg: f64, shot: Hitscan) -> Game {
        let a = deg.to_radians();
        let (tx, ty) = (2.5 + 6.0 * a.cos(), 4.5 + 6.0 * a.sin());
        let level = Level::new("a", 16, 12)
            .room(Room::new("A", 1, 1, 14, 10))
            .spawn(2.5, 4.5, Facing::East)
            .enemy(EnemyKind::Spider, tx.floor() as i32, ty.floor() as i32);
        let world = World::new("T").clear_items().item(Item::new("gun").action(Action::Hitscan(shot))).default_item(Some("gun"));
        let mut g = Game::new(world.level(level)).unwrap();
        // put the spider at the exact angle (tile centres can't)
        let idx = g.enemies[0].sprite_index;
        g.runtime_sprites[idx].pos = Vec2::new(tx, ty);
        g
    }

    #[test]
    fn without_track_a_shot_off_the_crosshair_misses_the_spider() {
        let mut g = offset_enemy(16.0, Hitscan::new(100));
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.enemies[0].health, 45);
    }

    #[test]
    fn with_track_the_reticle_locks_on_and_the_shot_hits() {
        let mut g = offset_enemy(16.0, Hitscan::new(100).track(Track::new()));
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.target, Some(0), "locked before firing");
        g.step(1.0 / 30.0, &fire());
        assert_eq!(g.enemies[0].health, 0);
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.target, None, "a dead enemy is dropped");
    }

    #[test]
    fn track_only_locks_inside_its_cone_and_never_through_walls() {
        let mut far = offset_enemy(40.0, Hitscan::new(100).track(Track::new().cone_deg(22.0)));
        far.step(1.0 / 30.0, &fire());
        assert_eq!((far.target, far.enemies[0].health), (None, 45));

        let level = Level::new("w", 16, 12)
            .room(Room::new("A", 1, 1, 14, 10))
            .block(5, 4, crate::material::Material::Stone)
            .spawn(2.5, 4.5, Facing::East)
            .enemy(EnemyKind::Spider, 9, 4);
        let world = World::new("T").clear_items().item(Item::new("gun").action(Action::Hitscan(Hitscan::new(100).track(Track::new())))).default_item(Some("gun"));
        let mut g = Game::new(world.level(level)).unwrap();
        g.step(1.0 / 30.0, &fire());
        assert_eq!((g.target, g.enemies[0].health), (None, 45), "a wall blocks the lock and the shot");
    }

    #[test]
    fn a_lock_holds_while_the_enemy_drifts_within_the_sticky_cone() {
        let mut g = offset_enemy(10.0, Hitscan::new(10).aim_deg(5.0).track(Track::new().cone_deg(20.0).sticky(1.6)));
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.target, Some(0));
        let idx = g.enemies[0].sprite_index;
        let a = 28.0_f64.to_radians(); // outside the 20° acquire cone, inside 32°
        g.runtime_sprites[idx].pos = Vec2::new(2.5 + 6.0 * a.cos(), 4.5 + 6.0 * a.sin());
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.target, Some(0), "sticky lock keeps it");
        let a = 40.0_f64.to_radians();
        g.runtime_sprites[idx].pos = Vec2::new(2.5 + 6.0 * a.cos(), 4.5 + 6.0 * a.sin());
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.target, None, "too far off: released");
    }

    #[test]
    fn aiming_at_another_enemy_switches_the_lock() {
        let level = Level::new("a", 16, 12)
            .room(Room::new("A", 1, 1, 14, 10))
            .spawn(2.5, 4.5, Facing::East)
            .enemy(EnemyKind::Spider, 8, 6)
            .enemy(EnemyKind::Spider, 8, 4);
        let world = World::new("T").clear_items().item(Item::new("gun").action(Action::Hitscan(Hitscan::new(10).track(Track::new())))).default_item(Some("gun"));
        let mut g = Game::new(world.level(level)).unwrap();
        g.target = Some(0); // currently on the lower spider
        g.step(1.0 / 30.0, &Input::default());
        assert_eq!(g.target, Some(1), "the spider right on the crosshair takes over");
    }

    #[test]
    fn the_lock_shows_on_screen_around_the_enemy() {
        let mut g = offset_enemy(8.0, Hitscan::new(10).track(Track::new()));
        g.world.ui = Ui::new().crosshair(crate::ui::Crosshair::new());
        g.hud = Hud::with_art(&g.world.ui, &g.world.sprite_art);
        g.step(1.0 / 30.0, &Input::default());
        let mut locked = Framebuffer::new(200, 100);
        g.render(&mut locked);
        g.target = None;
        let mut free = Framebuffer::new(200, 100);
        g.render(&mut free);
        let differs = (0..100).any(|y| (0..200).any(|x| locked.get(x, y) != free.get(x, y)));
        assert!(differs, "brackets are drawn around the locked spider");
    }
}

#[cfg(test)]
mod vertical_and_combat_tests {
    use crate::input::ViewController;
    use crate::waves::{Wave, Waves};
    use crate::world::CameraMode;
    use super::*;
    use crate::item::{Action, Item};
    use crate::level::{Facing, Room, Stairs};
    use crate::material::Material;
    use crate::projectile::RayEmitter;
    use crate::world::PlayerConfig;

    const DT: f64 = 1.0 / 30.0;

    /// A 22×10 hall; the player starts at (2.5, 5.5) facing east.
    fn hall(edit: impl FnOnce(Level) -> Level) -> Game {
        let level = Level::new("t", 24, 12).room(Room::new("Hall", 1, 1, 22, 10)).spawn(2.5, 5.5, Facing::East);
        Game::new(World::new("T").level(edit(level))).unwrap()
    }

    fn run(g: &mut Game, secs: f64, input: Input) {
        for _ in 0..(secs / DT).round() as usize {
            g.step(DT, &input);
        }
    }

    fn forward() -> Input {
        Input { forward: true, ..Input::default() }
    }

    fn jump_forward() -> Input {
        Input { forward: true, jump: true, ..Input::default() }
    }

    fn standing(g: &mut Game, x: f64, y: f64) {
        g.set_view(Vec2::new(x, y), 0.0);
    }

    fn bigball() -> Projectile {
        Projectile::new(ProjectileKind::BigBall, Faction::Origin)
    }

    // ------------------------------------------------------------------ jumping

    #[test]
    fn a_jump_goes_up_by_the_configured_height_and_comes_back_down() {
        let mut g = hall(|l| l);
        assert!(g.on_ground() && g.player_z() == 0.0);
        g.step(DT, &Input { jump: true, ..Input::default() });
        assert!(!g.on_ground());
        let mut peak: f64 = 0.0;
        for _ in 0..60 {
            g.step(DT, &Input::default());
            peak = peak.max(g.player_z());
        }
        // 0.45 is asked for, but the head clearance under the 1.0 ceiling caps it at 0.4.
        assert!(peak > 0.38 && peak < 0.46, "peak {peak}");
        assert!(g.on_ground() && g.player_z() == 0.0, "landed: z = {}", g.player_z());
    }

    #[test]
    fn you_cannot_jump_again_in_mid_air_and_jump_height_is_configurable() {
        let mut g = hall(|l| l);
        let mut peak: f64 = 0.0;
        for _ in 0..90 {
            g.step(DT, &Input { jump: true, ..Input::default() }); // mashing the key
            peak = peak.max(g.player_z());
        }
        assert!(peak < 0.5, "mashing jump never climbs higher than one jump: {peak}");

        let level = Level::new("t", 12, 8).room(Room::new("Hall", 1, 1, 10, 6)).ceiling_height(3.0).spawn(2.5, 3.5, Facing::East);
        let mut high = Game::new(World::new("T").level(level.clone()).player(PlayerConfig::new().jump_height(0.8).gravity(9.0))).unwrap();
        let mut off = Game::new(World::new("T").level(level).player(PlayerConfig::new().jump_height(0.0))).unwrap();
        let (mut peak_high, mut peak_off) = (0.0f64, 0.0f64);
        for _ in 0..60 {
            high.step(DT, &Input { jump: true, ..Input::default() });
            off.step(DT, &Input { jump: true, ..Input::default() });
            peak_high = peak_high.max(high.player_z());
            peak_off = peak_off.max(off.player_z());
        }
        assert!(peak_high > 0.7, "{peak_high}");
        assert_eq!(peak_off, 0.0);
    }

    #[test]
    fn jumping_is_an_event_and_the_camera_rises_with_the_feet() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static JUMPS: AtomicUsize = AtomicUsize::new(0);
        fn count(_: &mut Ctx, e: &Event) {
            if matches!(e, Event::Jumped) {
                JUMPS.fetch_add(1, Ordering::SeqCst);
            }
        }
        let mut g = hall(|l| l.on_event(count));
        let ground_eye = g.eye_z();
        assert!((ground_eye - 0.5).abs() < 1e-9);
        g.step(DT, &Input { jump: true, ..Input::default() });
        assert_eq!(JUMPS.load(Ordering::SeqCst), 1);
        run(&mut g, 0.3, Input::default());
        assert!(g.eye_z() > ground_eye + 0.2, "eye {}", g.eye_z());
    }

    // ------------------------------------------------------------------ stairs and ledges

    #[test]
    fn walking_up_stairs_lifts_you_and_the_camera_glides_instead_of_snapping() {
        let mut g = hall(|l| l.ceiling_height(2.0).raise(10, 1, 12, 10, 0.4).stairs(Stairs::new(6, 5, Facing::East, 4).step_height(0.1)));
        let mut last_eye = g.eye_z();
        let mut worst_jump: f64 = 0.0;
        let mut lowest_offset: f64 = 0.0;
        for _ in 0..90 {
            g.step(DT, &forward());
            worst_jump = worst_jump.max((g.eye_z() - last_eye).abs());
            last_eye = g.eye_z();
            lowest_offset = lowest_offset.min(g.view_offset);
        }
        assert!((g.player_z() - 0.4).abs() < 1e-6 && g.on_ground(), "z = {}", g.player_z());
        assert!(g.position().x > 10.0);
        assert!(lowest_offset < -0.05, "the camera lagged behind the feet: {lowest_offset}");
        assert!(worst_jump < 0.06, "the eye moved {worst_jump} in one frame");
    }

    #[test]
    fn a_ledge_taller_than_a_step_blocks_you_until_you_jump() {
        let mut g = hall(|l| l.raise(8, 1, 14, 10, 0.5).ceiling_height(2.0));
        run(&mut g, 3.0, forward());
        assert!(g.position().x < 8.0, "stopped by the ledge at {}", g.position().x);
        assert_eq!(g.player_z(), 0.0);

        standing(&mut g, 6.5, 5.5);
        g.step(DT, &jump_forward());
        run(&mut g, 1.2, forward());
        assert!(g.position().x > 8.5, "got up onto the ledge: x = {}", g.position().x);
        assert!((g.player_z() - 0.5).abs() < 1e-6 && g.on_ground(), "z = {}", g.player_z());
    }

    #[test]
    fn low_ledges_are_just_walked_up() {
        let mut g = hall(|l| l.raise(8, 1, 14, 10, 0.25));
        run(&mut g, 3.0, forward());
        assert!(g.position().x > 9.0 && (g.player_z() - 0.25).abs() < 1e-6);
    }

    #[test]
    fn walking_off_a_high_ledge_is_a_fall() {
        let mut g = hall(|l| l.raise(1, 1, 6, 10, 0.8).ceiling_height(2.0));
        assert!((g.player_z() - 0.8).abs() < 1e-6, "spawned on the ledge at z = {}", g.player_z());
        let mut airborne = false;
        for _ in 0..90 {
            g.step(DT, &forward());
            airborne |= !g.on_ground();
        }
        assert!(airborne, "should have fallen");
        assert!(g.on_ground() && g.player_z() == 0.0, "z = {}", g.player_z());
        assert!(g.position().x > 7.0);
    }

    #[test]
    fn small_drops_are_walked_down_not_fallen() {
        let mut g = hall(|l| l.raise(1, 1, 6, 10, 0.2));
        let mut airborne = false;
        for _ in 0..60 {
            g.step(DT, &forward());
            airborne |= !g.on_ground();
        }
        assert!(!airborne && g.player_z() == 0.0);
    }

    #[test]
    fn you_can_jump_onto_a_barrel_but_not_walk_through_it() {
        let mut g = hall(|l| l.ceiling_height(2.0).sprite(SpriteKind::Barrel, 6, 5));
        standing(&mut g, 4.6, 5.5);
        run(&mut g, 2.0, forward());
        assert!(g.position().x < 6.0 && g.player_z() == 0.0, "blocked at {}", g.position().x);

        standing(&mut g, 4.6, 5.5);
        g.step(DT, &jump_forward());
        run(&mut g, 0.5, forward());
        run(&mut g, 0.5, Input::default());
        assert!(g.on_ground() && (g.player_z() - 0.612).abs() < 0.02, "on top of the barrel: z = {}", g.player_z());
        assert!(g.position().x > 5.9);
    }

    #[test]
    fn pillars_are_too_tall_to_jump_onto() {
        let mut g = hall(|l| l.sprite(SpriteKind::Pillar, 6, 5));
        standing(&mut g, 4.6, 5.5);
        g.step(DT, &jump_forward());
        run(&mut g, 1.5, forward());
        assert!(g.position().x < 6.0 && g.player_z() == 0.0);
    }

    #[test]
    fn units_do_not_climb_ledges_either() {
        let level = Level::new("t", 14, 8)
            .room(Room::new("Hall", 1, 1, 12, 5))
            .raise(6, 1, 6, 5, 0.8)
            .ceiling_height(2.0)
            .spawn(2.5, 3.5, Facing::East)
            .enemy(EnemyKind::Skeleton, 9, 3);
        let l = level;
        assert!(l.can_step((6, 3), (5, 3)), "stepping down is always fine");
        assert!(!l.can_step((5, 3), (6, 3)), "but up 0.8 is a wall to a unit");
        assert!(next_path_step(&l, Vec2::new(2.5, 3.5), Vec2::new(9.5, 3.5)).is_none(), "no route up the ledge");
    }

    // ------------------------------------------------------------------ factions

    fn mixed_game() -> Game {
        let level = Level::new("t", 24, 12)
            .room(Room::new("Hall", 1, 1, 22, 10))
            .spawn(2.5, 5.5, Facing::East)
            .enemy(EnemyKind::Skeleton, 18, 2)
            .boss(EnemyKind::Guard, 18, 8)
            .ally(EnemyKind::Wraith, 3, 9);
        Game::new(World::new("T").level(level)).unwrap()
    }

    #[test]
    fn who_can_hurt_whom() {
        let g = mixed_game();
        let kinds = |f: Faction| {
            let mut v: Vec<&str> = g
                .hostile_targets(f)
                .iter()
                .map(|(t, ..)| match t {
                    Target::Player => "player",
                    Target::Unit(n) => match g.enemies[*n].faction {
                        Faction::Enemy => "enemy",
                        Faction::Boss => "boss",
                        Faction::Ally => "ally",
                        Faction::Origin => "origin",
                    },
                })
                .collect();
            v.sort();
            v
        };
        assert_eq!(kinds(Faction::Origin), vec!["boss", "enemy"]);
        assert_eq!(kinds(Faction::Ally), vec!["boss", "enemy"]);
        assert_eq!(kinds(Faction::Enemy), vec!["ally", "player"]);
        assert_eq!(kinds(Faction::Boss), vec!["ally", "player"]);
    }

    #[test]
    fn allies_boss_and_scale_in_the_unit_list() {
        let g = mixed_game();
        assert_eq!(g.enemies_alive(), 2, "allies are not enemies");
        let boss = g.enemies.iter().find(|e| e.faction == Faction::Boss).unwrap();
        let plain = g.unit_stats(EnemyKind::Guard, Faction::Enemy);
        assert_eq!(boss.max_health, plain.health * 4);
        assert!(g.runtime_sprites[boss.sprite_index].scale > 1.4, "bosses are drawn bigger");
    }

    #[test]
    fn the_lock_on_reticle_and_hitscan_ignore_allies() {
        let level = Level::new("t", 14, 8)
            .room(Room::new("Hall", 1, 1, 12, 5))
            .spawn(2.5, 3.5, Facing::East)
            .ally(EnemyKind::Skeleton, 6, 3);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.step(DT, &Input { fire: true, ..Input::default() });
        assert_eq!(g.enemies[0].health, g.enemies[0].max_health, "shot your ally?");
        assert!(g.target.is_none());
    }

    // ------------------------------------------------------------------ projectiles

    #[test]
    fn a_big_ball_is_slow_and_a_bolt_is_quick() {
        let mut g = hall(|l| l);
        g.spawn_projectile(bigball().no_rays(), Vec2::new(2.5, 5.5), 0.4, Vec2::new(1.0, 0.0));
        g.spawn_projectile(Projectile::new(ProjectileKind::Bolt, Faction::Origin), Vec2::new(2.5, 3.5), 0.4, Vec2::new(1.0, 0.0));
        run(&mut g, 1.0, Input::default());
        let mut xs: Vec<f64> = g.shots.iter().map(|s| s.pos.x).collect();
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!((xs[0] - (2.5 + 2.8)).abs() < 0.3, "big ball at {}", xs[0]);
        assert_eq!(xs.len(), 2);
        assert!((xs[1] - (2.5 + 13.0)).abs() < 0.5, "bolt at {:?}", xs);
    }

    #[test]
    fn a_direct_hit_kills_and_the_shot_is_gone() {
        let mut g = hall(|l| l.enemy(EnemyKind::Guard, 9, 5));
        g.enemies[0].alerted = false;
        g.spawn_projectile(bigball().no_rays().splash(0.0, 0), Vec2::new(3.0, 5.5), 0.35, Vec2::new(1.0, 0.0));
        run(&mut g, 3.0, Input::default());
        assert!(g.enemies[0].health <= 0, "guard has {} hp", g.enemies[0].health);
        assert!(g.shots.is_empty());
        assert_eq!(g.enemies_alive(), 0);
    }

    #[test]
    fn walls_stop_shots_and_make_them_go_off() {
        let mut g = hall(|l| l);
        g.spawn_projectile(Projectile::new(ProjectileKind::Fireball, Faction::Origin), Vec2::new(3.0, 5.5), 0.35, Vec2::new(1.0, 0.0));
        let mut frames = 0;
        while !g.shots.is_empty() && frames < 300 {
            g.step(DT, &Input::default());
            frames += 1;
        }
        assert!(g.shots.is_empty(), "the fireball should have hit the far wall");
        let blast = g.blasts.first().expect("it went off with a flash");
        assert!(blast.pos.x > 21.5 && blast.pos.x < 23.0, "exploded against the east wall, not through it: {}", blast.pos.x);
    }

    #[test]
    fn a_shut_door_stops_a_projectile() {
        let level = Level::new("t", 24, 8)
            .room(Room::new("A", 1, 1, 8, 5))
            .room(Room::new("B", 10, 1, 10, 5))
            .sliding_door(9, 3)
            .spawn(2.5, 3.5, Facing::East)
            .enemy(EnemyKind::Skeleton, 17, 3);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.spawn_projectile(bigball(), Vec2::new(3.0, 3.5), 0.4, Vec2::new(1.0, 0.0));
        run(&mut g, 6.0, Input::default());
        assert!(g.shots.is_empty());
        assert_eq!(g.enemies[0].health, g.enemies[0].max_health, "nothing got through the door");
    }

    #[test]
    fn friendly_projectiles_pass_through_friends() {
        let level = Level::new("t", 24, 12)
            .room(Room::new("Hall", 1, 1, 22, 10))
            .spawn(2.5, 5.5, Facing::East)
            .ally(EnemyKind::Guard, 8, 5);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.spawn_projectile(bigball().no_rays().splash(0.0, 0), Vec2::new(3.0, 5.5), 0.35, Vec2::new(1.0, 0.0));
        run(&mut g, 3.0, Input::default());
        assert_eq!(g.enemies[0].health, g.enemies[0].max_health);
        assert_eq!(g.health(), 100);
    }

    #[test]
    fn hostile_projectiles_hurt_the_player() {
        let mut g = hall(|l| l);
        let fireball = Projectile::new(ProjectileKind::Fireball, Faction::Enemy).splash(0.0, 0);
        g.spawn_projectile(fireball, Vec2::new(9.5, 5.5), 0.2, Vec2::new(-1.0, 0.0));
        run(&mut g, 2.5, Input::default());
        assert_eq!(g.health(), 70, "the 30-damage fireball hit");
    }

    #[test]
    fn jumping_at_the_right_moment_dodges_a_low_shot() {
        // A bolt (13 tiles/s) fired from 4 tiles away crosses the player while the jump is near its top
        // (feet above 0.35, so the 0.1-high bolt is more than 0.55 below the chest).
        let bolt = Projectile::new(ProjectileKind::Bolt, Faction::Enemy);
        let fire = |g: &mut Game| g.spawn_projectile(bolt, Vec2::new(6.5, 5.5), 0.1, Vec2::new(-1.0, 0.0));

        let mut standing = hall(|l| l);
        fire(&mut standing);
        run(&mut standing, 1.0, Input::default());
        assert_eq!(standing.health(), 75, "without jumping it hits");

        let mut jumper = hall(|l| l);
        fire(&mut jumper);
        jumper.step(DT, &Input { jump: true, ..Input::default() });
        run(&mut jumper, 1.0, Input::default());
        assert_eq!(jumper.health(), 100, "the shot passed under the player's feet");
    }

    #[test]
    fn the_big_ball_sprays_damage_rays_at_everything_it_can_see() {
        // The ball flies along y = 5.5. A spider far off to the side never touches it...
        let mut g = hall(|l| l.enemy(EnemyKind::Spider, 9, 9));
        g.enemies[0].alerted = false;
        let before = g.enemies[0].health;
        g.spawn_projectile(bigball(), Vec2::new(3.0, 5.5), 0.4, Vec2::new(1.0, 0.0));
        run(&mut g, 1.2, Input::default());
        assert!(g.enemies[0].health < before, "DamageRays reached the spider: {} / {}", g.enemies[0].health, before);
        assert!(!g.rays.is_empty() || g.enemies[0].health <= 0, "the rays are drawn for a moment");
        assert!(g.shots.len() == 1, "the ball itself is still flying");
    }

    #[test]
    fn view_controller_picks_which_inputs_aim() {
        let mk = |vc: ViewController| {
            let level = Level::new("t", 20, 9).room(Room::new("Hall", 1, 1, 18, 7)).spawn(10.5, 4.5, Facing::East);
            Game::new(World::new("T").level(level).view_controller(vc)).unwrap()
        };
        let mouse = Input { look: (100.0, -50.0), ..Input::default() };
        let keys = Input { turn_right: true, pitch_up: true, ..Input::default() };
        let deg = |g: &Game| g.view().yaw.to_degrees();

        let mut g = mk(ViewController::keyboard());
        g.step(0.1, &mouse);
        assert_eq!((deg(&g), g.pitch()), (0.0, 0.0), "keyboard mode ignores the mouse");
        g.step(0.1, &keys);
        assert!(deg(&g) > 5.0 && g.pitch() > 0.0, "and obeys the keys");

        let mut g = mk(ViewController::mouse().sensitivity(0.1));
        g.step(0.1, &keys);
        assert_eq!((deg(&g), g.pitch()), (0.0, 0.0), "mouse mode ignores the keys");
        g.step(0.1, &mouse);
        assert!((deg(&g) - 10.0).abs() < 1e-6, "100 px x 0.1 deg: {}", deg(&g));
        assert!((g.pitch().to_degrees() - 5.0).abs() < 1e-6, "moving the pointer up looks up");

        let mut g = mk(ViewController::mouse().invert_y(true).pitch_limit(20.0));
        g.step(0.1, &Input { look: (0.0, -5000.0), ..Input::default() });
        assert!(g.pitch() < 0.0, "inverted");
        assert!((g.pitch().to_degrees() + 20.0).abs() < 1e-6, "clamped to the limit: {}", g.pitch().to_degrees());

        let mut g = mk(ViewController::both());
        g.step(0.1, &Input { look: (50.0, 0.0), turn_right: true, ..Input::default() });
        assert!(deg(&g) > 7.0 + 5.0, "both add up");
    }

    #[test]
    fn looking_down_raises_the_third_person_camera_and_looking_up_lowers_it() {
        let mk = || {
            let level = Level::new("t", 30, 9).ceiling_height(3.0).room(Room::new("Hall", 1, 1, 28, 7)).spawn(15.5, 4.5, Facing::East);
            Game::new(World::new("T").level(level).camera(CameraMode::ThirdPerson { distance: 3.0, height: 1.0 }).view_controller(ViewController::mouse().pitch_limit(45.0))).unwrap()
        };
        let z_after = |dy: f64| {
            let mut g = mk();
            g.step(0.05, &Input { look: (0.0, dy), ..Input::default() });
            g.view().z
        };
        assert!(z_after(300.0) > z_after(0.0), "pointer down: look down, camera up");
        assert!(z_after(-300.0) < z_after(0.0), "pointer up: look up, camera down");
    }

    #[test]
    fn the_third_person_camera_sits_behind_the_player_and_stops_at_walls() {
        let level = Level::new("t", 20, 9).room(Room::new("Hall", 1, 1, 18, 7)).spawn(10.5, 4.5, Facing::East);
        let world = World::new("T").level(level).camera(CameraMode::ThirdPerson { distance: 3.0, height: 1.0 });
        let mut g = Game::new(world).unwrap();
        let v = g.view();
        assert!((v.pos.x - 7.5).abs() < 1e-6 && v.z > g.eye_z(), "{v:?}");
        g.set_view(Vec2::new(2.0, 4.5), 0.0); // 1 tile from the west wall, which is behind the player
        run(&mut g, 0.05, Input::default());
        assert!(g.view().pos.x > 1.2, "pulled in front of the wall: {:?}", g.view());
        assert_eq!(Game::new(World::new("T").level(Level::new("t", 6, 6).room(Room::new("r", 1, 1, 4, 4)).spawn(2.5, 2.5, Facing::East))).unwrap().view().pos.x, 2.5);
    }

    #[test]
    fn waves_spawn_then_clear_and_the_next_one_counts_down() {
        let level = Level::new("t", 30, 12).room(Room::new("Hall", 1, 1, 28, 10)).spawn(3.5, 6.5, Facing::East).spawner(26, 5).spawner(26, 8);
        let waves = Waves::new().wave(Wave::new().enemy(EnemyKind::Skeleton, 2)).wave(Wave::new().enemy(EnemyKind::Spider, 1)).intermission(1.0).stagger(0.2);
        let mut g = Game::new(World::new("T").level(level).waves(waves)).unwrap();
        run(&mut g, 2.0, Input::default());
        assert_eq!(g.var_num("wave"), 1.0);
        assert_eq!(g.enemies_alive(), 2, "both skeletons are out");
        for e in 0..g.enemies.len() {
            g.enemies[e].health = 0;
        }
        run(&mut g, 0.1, Input::default());
        assert!(g.var_num("wave_timer") > 0.0, "counting down to wave 2");
        run(&mut g, 1.5, Input::default());
        assert_eq!(g.var_num("wave"), 2.0);
        assert_eq!(g.enemies_alive(), 1);
    }

    #[test]
    fn a_volley_fires_its_shots_one_after_another_for_a_single_charge() {
        let mut g = hall(|l| l);
        g.set_var("cells", 10);
        let item = Item::new("v")
            .action(Action::Volley { projectile: Projectile::new(ProjectileKind::Bolt, Faction::Origin).life(5.0), count: 3, interval: 0.2, spread_deg: 10.0 })
            .ammo("cells", 2.0);
        assert!(g.use_item(&item));
        assert_eq!(g.projectiles_in_flight(), 1);
        run(&mut g, 0.25, Input::default());
        assert_eq!(g.projectiles_in_flight(), 2);
        run(&mut g, 0.25, Input::default());
        assert_eq!(g.projectiles_in_flight(), 3);
        assert_eq!(g.var_num("cells"), 8.0, "one charge, not three");
        let dirs: Vec<f64> = g.shots.iter().map(|s| s.dir.y.atan2(s.dir.x)).collect();
        assert!(dirs[0] != dirs[1] && dirs[1] != dirs[2], "fanned out: {dirs:?}");
    }

    #[test]
    fn sticky_rays_stay_attached_and_keep_burning_a_moving_target() {
        let level = Level::new("t", 30, 12)
            .room(Room::new("Hall", 1, 1, 28, 10))
            .spawn(2.5, 9.5, Facing::East)
            .enemy(EnemyKind::Guard, 12, 3);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.enemies[0].alerted = false;
        let max = g.enemies[0].max_health;
        // A stationary ball with sticky rays, 100 dps so the numbers are easy.
        let emitter = RayEmitter::new().range(9.0).tether_dps(100.0).burst_damage(0);
        g.spawn_projectile(bigball().rays(emitter).speed(0.0).life(3.0).splash(0.0, 0), Vec2::new(8.5, 3.5), 0.4, Vec2::new(0.0, 1.0));
        run(&mut g, 0.6, Input::default());
        let a = g.enemies[0].health;
        assert!(a < max, "attached and burning: {a}/{max}");
        // Drag the target around: the ray still follows and keeps hurting.
        let idx = g.enemies[0].sprite_index;
        g.runtime_sprites[idx].pos = Vec2::new(12.5, 6.5);
        run(&mut g, 0.5, Input::default());
        assert!(g.enemies[0].health < a, "still stuck after it moved: {} < {a}", g.enemies[0].health);
        assert!(g.shots[0].tethers.iter().any(|t| t.target.is_some()));
    }

    #[test]
    fn a_sticky_ray_lets_go_when_the_target_leaves_range_or_hides() {
        let level = Level::new("t", 40, 12)
            .room(Room::new("Hall", 1, 1, 38, 10))
            .block(20, 1, Material::Stone)
            .block(20, 2, Material::Stone)
            .block(20, 3, Material::Stone)
            .block(20, 4, Material::Stone)
            .block(20, 5, Material::Stone)
            .block(20, 6, Material::Stone)
            .spawn(2.5, 9.5, Facing::East)
            .enemy(EnemyKind::Guard, 12, 3);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.enemies[0].alerted = false;
        let emitter = RayEmitter::new().range(9.0).tether_dps(10.0).burst_damage(0);
        g.spawn_projectile(bigball().rays(emitter).speed(0.0).life(8.0).splash(0.0, 0), Vec2::new(8.5, 3.5), 0.4, Vec2::new(0.0, 1.0));
        run(&mut g, 0.5, Input::default());
        assert!(g.shots[0].tethers.iter().any(|t| t.target.is_some()), "attached");
        let idx = g.enemies[0].sprite_index;
        g.runtime_sprites[idx].pos = Vec2::new(30.5, 3.5); // far and behind the wall
        run(&mut g, 1.0, Input::default());
        assert!(g.shots[0].tethers.iter().all(|t| t.target.is_none()), "released");
    }

    #[test]
    fn old_style_one_off_rays_are_still_available() {
        let mut g = hall(|l| l.enemy(EnemyKind::Spider, 9, 9));
        g.enemies[0].alerted = false;
        g.spawn_projectile(bigball().rays(RayEmitter::new().stick(false)), Vec2::new(3.0, 5.5), 0.4, Vec2::new(1.0, 0.0));
        run(&mut g, 1.2, Input::default());
        assert!(g.shots[0].tethers.iter().all(|t| t.target.is_none()), "no tethers without stick");
        assert!(g.enemies[0].health < g.enemies[0].max_health);
    }

    #[test]
    fn damage_rays_need_line_of_sight_and_range_and_never_hit_friends() {
        let level = Level::new("t", 30, 12)
            .room(Room::new("Hall", 1, 1, 28, 10))
            .block(12, 1, Material::Stone)
            .block(12, 2, Material::Stone)
            .block(12, 3, Material::Stone)
            .block(12, 4, Material::Stone)
            .block(12, 5, Material::Stone)
            .spawn(2.5, 9.5, Facing::East)
            .enemy(EnemyKind::Guard, 14, 2) // behind the wall from the ball
            .enemy(EnemyKind::Guard, 27, 9) // out of range
            .ally(EnemyKind::Guard, 6, 8); // a friend, in plain sight
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.enemies[0].alerted = false;
        g.enemies[1].alerted = false;
        let emitter = RayEmitter::new().range(8.0);
        g.spawn_projectile(bigball().rays(emitter).speed(0.0).life(1.0), Vec2::new(8.5, 3.5), 0.4, Vec2::new(0.0, 1.0));
        g.set_view(Vec2::new(2.5, 9.5), 0.0);
        run(&mut g, 0.9, Input::default());
        assert_eq!(g.enemies[0].health, g.enemies[0].max_health, "the wall blocks the rays");
        assert_eq!(g.enemies[1].health, g.enemies[1].max_health, "too far away");
        assert_eq!(g.enemies[2].health, g.enemies[2].max_health, "friends are safe");
    }

    #[test]
    fn splash_hurts_the_nearby_with_falloff_but_not_friends_and_the_direct_target_is_not_hit_twice() {
        let level = Level::new("t", 24, 12)
            .room(Room::new("Hall", 1, 1, 22, 10))
            .spawn(2.5, 5.5, Facing::East)
            .enemy(EnemyKind::Guard, 12, 5)
            .enemy(EnemyKind::Guard, 12, 7)
            .enemy(EnemyKind::Guard, 12, 9)
            .ally(EnemyKind::Guard, 11, 6);
        // a melee ally charges in, as allies always did here (an archer would back away)
        let world = World::new("T").level(level).ally(EnemyKind::Guard, AllyStyle::Fighter, EnemyStats::defaults(EnemyKind::Guard));
        let mut g = Game::new(world).unwrap();
        for e in &mut g.enemies {
            e.max_health = 500;
            e.health = 500;
            e.cooldown = 99.0; // keep the AI out of the measurement
            e.shoot_cooldown = 99.0;
        }
        let ball = bigball().no_rays().damage(40).splash(2.5, 100);
        g.spawn_projectile(ball, Vec2::new(8.0, 5.5), 0.4, Vec2::new(1.0, 0.0));
        run(&mut g, 2.5, Input::default());
        let h: Vec<i32> = g.enemies.iter().map(|e| e.health).collect();
        assert_eq!(500 - h[0], 40, "direct hit only, not splash on top: {h:?}");
        assert!(500 - h[1] > 0 && 500 - h[1] < 100, "splash with falloff: {h:?}");
        assert_eq!(h[2], 500, "out of splash range: {h:?}");
        assert_eq!(h[3], 500, "the ally is never hurt");
    }

    #[test]
    fn the_player_is_never_hurt_by_their_own_bfg() {
        let mut g = hall(|l| l);
        g.spawn_projectile(bigball(), Vec2::new(3.0, 5.5), 0.4, Vec2::new(-1.0, 0.0));
        run(&mut g, 2.0, Input::default());
        assert_eq!(g.health(), 100);
    }

    // ------------------------------------------------------------------ unit AI with projectiles

    #[test]
    fn bosses_throw_fireballs_at_the_player() {
        let level = Level::new("t", 24, 12)
            .room(Room::new("Hall", 1, 1, 22, 10))
            .spawn(2.5, 5.5, Facing::East)
            .boss(EnemyKind::Skeleton, 12, 5);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        let mut thrown = false;
        for _ in 0..(6.0 / DT) as usize {
            g.step(DT, &Input::default());
            thrown |= g.shots.iter().any(|s| s.spec.faction == Faction::Boss && s.spec.kind == ProjectileKind::Fireball);
        }
        assert!(thrown, "the boss never fired");
        assert!(g.health() < 100);
    }

    #[test]
    fn allies_follow_you_and_shoot_enemies() {
        let level = Level::new("t", 24, 12)
            .room(Room::new("Hall", 1, 1, 22, 10))
            .spawn(2.5, 5.5, Facing::East)
            .ally(EnemyKind::Guard, 3, 8)
            .enemy(EnemyKind::Spider, 8, 7);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        // The spider is within the ally's sight: it should open fire.
        let mut bolts = false;
        for _ in 0..(14.0 / DT) as usize {
            g.step(DT, &Input::default());
            bolts |= g.shots.iter().any(|s| s.spec.faction == Faction::Ally);
        }
        assert!(bolts, "the ally never fired");
        assert!(g.enemies[1].health < g.enemies[1].max_health, "the spider was hit");
    }

    #[test]
    fn allies_trail_behind_when_there_is_nothing_to_fight() {
        let level = Level::new("t", 24, 12)
            .room(Room::new("Hall", 1, 1, 22, 10))
            .spawn(2.5, 5.5, Facing::East)
            .ally(EnemyKind::Skeleton, 20, 9);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        let start = (g.runtime_sprites[g.enemies[0].sprite_index].pos - g.pos).len();
        run(&mut g, 14.0, Input::default());
        let end = (g.runtime_sprites[g.enemies[0].sprite_index].pos - g.pos).len();
        assert!(end < start - 5.0 && end < 4.5, "ally moved from {start:.1} to {end:.1} tiles away");
    }

    #[test]
    fn units_kill_units_and_the_right_event_fires() {
        let level = Level::new("t", 14, 8)
            .room(Room::new("Hall", 1, 1, 12, 5))
            .spawn(2.5, 3.5, Facing::East)
            .ally(EnemyKind::Guard, 6, 3)
            .enemy(EnemyKind::Spider, 7, 3);
        let mut g = Game::new(World::new("T").level(level)).unwrap();
        g.damage_enemy(1, 1000);
        assert!(g.events.iter().any(|e| matches!(e, Event::EnemyKilled { kind: EnemyKind::Spider })));
        g.damage_enemy(0, 1000);
        assert!(g.events.iter().any(|e| matches!(e, Event::AllyKilled { kind: EnemyKind::Guard })));
    }

    // ------------------------------------------------------------------ the BFG as an item

    fn bfg_game() -> Game {
        let level = Level::new("t", 24, 12)
            .room(Room::new("Hall", 1, 1, 22, 10))
            .spawn(2.5, 5.5, Facing::East)
            .enemy(EnemyKind::Guard, 15, 5);
        let world = World::new("T").level(level).clear_items().item(Item::bfg()).default_item(Some("bfg")).var("cells", 25);
        Game::new(world).unwrap()
    }

    #[test]
    fn the_bfg_item_spends_cells_and_has_a_cooldown() {
        let mut g = bfg_game();
        g.step(DT, &Input { fire: true, ..Input::default() });
        assert_eq!(g.projectiles_in_flight(), 1);
        assert_eq!(g.var_num("cells"), 15.0);
        let s = g.shots[0];
        assert_eq!((s.spec.kind, s.spec.faction), (ProjectileKind::BigBall, Faction::Origin));
        assert!(s.pos.x > 2.5 && s.z > 0.2 && s.z < 0.6, "fired from chest height, ahead of the player: {s:?}");

        g.step(DT, &Input { fire: true, ..Input::default() });
        assert_eq!(g.projectiles_in_flight(), 1, "cooldown");
        run(&mut g, 2.1, Input::default());
        g.step(DT, &Input { fire: true, ..Input::default() });
        assert_eq!(g.var_num("cells"), 5.0);
        run(&mut g, 2.1, Input::default());
        g.step(DT, &Input { fire: true, ..Input::default() });
        assert_eq!(g.var_num("cells"), 5.0, "not enough cells for another");
        assert!(g.status().contains("Not enough cells"));
    }

    #[test]
    fn firing_the_bfg_at_a_guard_kills_it_with_rays_and_the_blast() {
        let mut g = bfg_game();
        g.step(DT, &Input { fire: true, ..Input::default() });
        run(&mut g, 6.0, Input::default());
        assert!(g.enemies[0].health <= 0, "guard hp {}", g.enemies[0].health);
        assert!(g.events.iter().any(|e| matches!(e, Event::EnemyKilled { .. })) || g.enemies_alive() == 0);
    }

    fn launch(ctx: &mut Ctx) {
        let p = ctx.position();
        ctx.spawn_projectile(Projectile::new(ProjectileKind::Bolt, Faction::Origin), p, 0.4, Vec2::new(1.0, 0.0));
    }

    #[test]
    fn scripts_can_fire_projectiles_and_read_height() {
        let level = Level::new("t", 14, 8).room(Room::new("Hall", 1, 1, 12, 5)).spawn(2.5, 3.5, Facing::East);
        let world = World::new("T").level(level).item(Item::new("zap").action(Action::Custom(launch)).cooldown(0.2)).default_item(Some("zap"));
        let mut g = Game::new(world).unwrap();
        g.step(DT, &Input { fire: true, ..Input::default() });
        assert_eq!(g.projectiles_in_flight(), 1);
        let ctx = Ctx::new(&mut g);
        assert_eq!(ctx.player_z(), 0.0);
        assert!(ctx.on_ground());
    }

    #[test]
    fn effects_are_drawn_and_never_collected() {
        let mut g = bfg_game();
        g.step(DT, &Input { fire: true, ..Input::default() });
        run(&mut g, 0.6, Input::default());
        assert!(!g.effect_sprites().is_empty());
        assert!(g.effect_sprites().iter().all(|s| s.kind.is_effect()));
        let mut fb = Framebuffer::new(80, 50);
        g.render(&mut fb); // must not panic with effects, heights and lock-on all at once
    }

    #[test]
    fn too_many_shots_are_capped() {
        let mut g = hall(|l| l);
        for _ in 0..500 {
            g.spawn_projectile(bigball(), Vec2::new(3.0, 5.5), 0.4, Vec2::new(1.0, 0.0));
        }
        assert_eq!(g.projectiles_in_flight(), MAX_SHOTS);
        g.spawn_projectile(bigball(), Vec2::new(3.0, 5.5), 0.4, Vec2::new(0.0, 0.0)); // zero direction: ignored
        assert_eq!(g.projectiles_in_flight(), MAX_SHOTS);
    }
}

#[cfg(test)]
mod teammate_tests {
    use super::*;
    use crate::{input::Input, level::{Facing, Room}};

    fn arena(style: AllyStyle) -> Game {
        let level = Level::new("t", 30, 12)
            .room(Room::new("Hall", 1, 1, 28, 10))
            .spawn(2.5, 9.5, Facing::East)
            .ally(EnemyKind::Guard, 10, 5)
            .enemy(EnemyKind::Guard, 12, 5);
        Game::new(World::new("T").level(level).ally(EnemyKind::Guard, style, EnemyStats::defaults(EnemyKind::Guard).health(5000).aggro(14.0).speed(1.6))).unwrap()
    }

    fn run(g: &mut Game, secs: f64) {
        for _ in 0..(secs * 60.0) as usize {
            g.step(1.0 / 60.0, &Input::default());
        }
    }

    #[test]
    fn allies_are_drawn_by_their_style() {
        for (style, kind) in [(AllyStyle::Fighter, SpriteKind::Knight), (AllyStyle::Archer, SpriteKind::Archer)] {
            let g = arena(style);
            let i = g.enemies.iter().find(|e| e.faction == Faction::Ally).unwrap().sprite_index;
            assert_eq!(g.runtime_sprites[i].kind, kind);
        }
    }

    #[test]
    fn a_fighter_closes_in_and_never_shoots_while_an_archer_keeps_away_and_does() {
        let mut shots = [false; 2];
        let mut gap = [0.0f64; 2];
        for (i, style) in [AllyStyle::Fighter, AllyStyle::Archer].into_iter().enumerate() {
            let mut g = arena(style);
            g.enemies[1].health = 100_000; // the target outlasts the test
            g.enemies[1].max_health = 100_000;
            g.enemies[1].cooldown = 1.0e9;
            for _ in 0..(3 * 60) {
                g.step(1.0 / 60.0, &Input::default());
                shots[i] |= g.shots.iter().any(|s| s.spec.faction == Faction::Ally);
            }
            let ally = g.runtime_sprites[g.enemies[0].sprite_index].pos;
            let foe = g.runtime_sprites[g.enemies[1].sprite_index].pos;
            gap[i] = (ally - foe).len();
        }
        assert!(!shots[0], "knights swing, they do not shoot");
        assert!(shots[1], "archers shoot");
        assert!(gap[0] < 1.6, "the knight is in its face: {}", gap[0]);
        assert!(gap[1] > 2.4, "the archer keeps its distance: {}", gap[1]);
    }

    #[test]
    fn ally_stats_are_separate_from_enemy_stats() {
        let g = arena(AllyStyle::Fighter);
        assert_eq!(g.enemies[0].max_health, 5000);
        let _ = run;
    }
}
