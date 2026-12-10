//! A `World` is the top-level declaration of a game: its title, its levels, the player's
//! abilities and the lighting. Your `world.rs` builds one and hands it to `cstlo::run`.

use crate::input::ViewController;
use crate::art::SpriteArt;
use crate::item::{default_pickups, Item, Pickup};
use crate::level::{EnemyKind, Level};
use crate::physics::Physics;
use crate::quality::{Fog, Quality};
use crate::rules::{AllyStyle, EnemyStats, EventHook, Rules};
use crate::sprite::SpriteKind;
use crate::ui::Ui;
use crate::waves::Waves;

/// How quickly light dies with distance. `shade(d) = 1 / (1 + (d / half_distance)²)`, never below `ambient`.
#[derive(Clone, Copy, Debug)]
pub struct Lighting {
    pub half_distance: f64,
    pub ambient: f32,
    /// Distance fog, if any (see [`Fog`](crate::quality::Fog)).
    pub fog: Option<Fog>,
}

impl Lighting {
    pub fn new() -> Self {
        Lighting { half_distance: 9.0, ambient: 0.10, fog: None }
    }

    /// Distance (in tiles) at which things are half as bright.
    pub fn half_distance(mut self, d: f64) -> Self {
        self.half_distance = d.max(0.1);
        self
    }

    /// Minimum brightness (0..1), so the far dark is never pure black.
    pub fn ambient(mut self, a: f32) -> Self {
        self.ambient = a.clamp(0.0, 1.0);
        self
    }

    /// Add distance fog: far surfaces fade into its colour, and what is lost in it is not drawn.
    pub fn fog(mut self, fog: Fog) -> Self {
        self.fog = Some(fog);
        self
    }

    pub fn shade(&self, distance: f64) -> f32 {
        let r = distance / self.half_distance;
        ((1.0 / (1.0 + r * r)) as f32).max(self.ambient)
    }
}

impl Default for Lighting {
    fn default() -> Self {
        Self::new()
    }
}

/// A quick roll in the direction you are moving (or backwards, standing still), during which
/// nothing can hurt you. Set it with [`PlayerConfig::dodge`]; it takes over the **jump** key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dodge {
    /// Tiles covered by the roll.
    pub distance: f64,
    /// How long the roll lasts, in seconds.
    pub duration: f64,
    /// Seconds after the roll starts during which attacks pass through you.
    pub invulnerable: f64,
    /// Seconds before the next roll is allowed (counted from the start of the last one).
    pub cooldown: f64,
}

impl Dodge {
    pub fn new() -> Self {
        Dodge { distance: 2.6, duration: 0.28, invulnerable: 0.4, cooldown: 0.9 }
    }
    pub fn distance(mut self, tiles: f64) -> Self { self.distance = tiles.max(0.1); self }
    pub fn duration(mut self, secs: f64) -> Self { self.duration = secs.max(0.05); self }
    pub fn invulnerable(mut self, secs: f64) -> Self { self.invulnerable = secs.max(0.0); self }
    pub fn cooldown(mut self, secs: f64) -> Self { self.cooldown = secs.max(0.0); self }
}

impl Default for Dodge {
    fn default() -> Self { Self::new() }
}

#[derive(Clone, Copy, Debug)]
pub struct PlayerConfig {
    /// A dodge roll on the jump key. `None` (the default) leaves the jump key jumping.
    pub dodge: Option<Dodge>,
    /// Tiles per second.
    pub move_speed: f64,
    /// Radians per second.
    pub turn_speed: f64,
    /// Collision radius in tiles (keep it under 0.5 so you fit through doors).
    pub radius: f64,
    /// Tiles per second while sprinting. Must be at least the walking speed.
    pub sprint_speed: f64,
    /// How high a jump lifts the feet, in wall units (1.0 = one standard wall).
    pub jump_height: f64,
    /// Downward acceleration in wall units per second². Higher = snappier jumps.
    pub gravity: f64,
    /// The tallest step (or low obstacle, like a barrel) walked up without jumping.
    pub step_height: f64,
    /// Height of the eye above the feet.
    pub eye_height: f64,
}

impl PlayerConfig {
    pub fn new() -> Self {
        PlayerConfig {
            dodge: None,
            move_speed: 3.0,
            sprint_speed: 5.0,
            turn_speed: 2.2,
            radius: 0.25,
            jump_height: crate::level::JUMP_HEIGHT,
            gravity: 7.0,
            step_height: crate::level::STEP_HEIGHT,
            eye_height: 0.5,
        }
    }

    pub fn move_speed(mut self, tiles_per_sec: f64) -> Self {
        self.move_speed = tiles_per_sec;
        self
    }

    /// Set the hold-to-sprint movement speed (tiles per second).
    pub fn sprint_speed(mut self, tiles_per_sec: f64) -> Self {
        self.sprint_speed = tiles_per_sec.max(self.move_speed);
        self
    }

    pub fn turn_speed_deg(mut self, degrees_per_sec: f64) -> Self {
        self.turn_speed = degrees_per_sec.to_radians();
        self
    }

    pub fn radius(mut self, r: f64) -> Self {
        self.radius = r.clamp(0.05, 0.49);
        self
    }

    /// How high a jump goes (default 0.45: enough to hop onto a barrel). `0.0` turns jumping off.
    pub fn jump_height(mut self, h: f64) -> Self {
        self.jump_height = h.max(0.0);
        self
    }

    pub fn gravity(mut self, g: f64) -> Self {
        self.gravity = g.max(0.5);
        self
    }

    /// The tallest step walked up without jumping (default 0.3).
    pub fn step_height(mut self, h: f64) -> Self {
        self.step_height = h.max(0.0);
        self
    }

    /// How high the eye sits above the feet (default 0.5, half a standard wall).
    /// Turn the jump key into a dodge roll (see [`Dodge`]). Jumping is off while it is set.
    pub fn dodge(mut self, dodge: Dodge) -> Self {
        self.dodge = Some(dodge);
        self
    }

    pub fn eye_height(mut self, h: f64) -> Self {
        self.eye_height = h.clamp(0.2, 0.9);
        self
    }
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self::new()
    }
}

/// Which drawing method a world uses. Exactly one is active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RasterizerKind {
    /// The Wolfenstein-style column raycaster: fast, looks straight ahead.
    #[default]
    Raycast,
    /// Textured triangles with a depth buffer and a pitching camera (see `raster.rs`).
    Triangles,
}

/// Where the camera sits relative to the player.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum CameraMode {
    #[default]
    FirstPerson,
    /// Behind and above the player, `distance` tiles back and `height` above the eye. It slides
    /// forward when a wall is in the way.
    ThirdPerson { distance: f64, height: f64 },
}

#[derive(Clone, Debug)]
pub struct World {
    pub title: String,
    pub levels: Vec<Level>,
    pub fov_deg: f64,
    pub player: PlayerConfig,
    pub lighting: Lighting,
    /// Largest picture drawn, in terminal cells (columns, rows). Smaller terminals shrink it.
    pub max_cells: (usize, usize),
    pub fps: u32,
    /// Hold `fps` by trading anti-aliasing and resolution for speed when frames run long.
    pub adaptive: bool,
    pub quality: Quality,
    /// Momentum, knockback and unit separation (all off by default).
    pub physics: Physics,
    pub ui: Ui,
    /// Starting values for HUD variables (`{name}` in templates). See `Game::set_var`.
    pub vars: Vec<(String, String)>,
    pub rules: Rules,
    pub items: Vec<Item>,
    /// Used by the fire key when the hotbar is off or empty.
    pub default_item: Option<String>,
    pub pickups: Vec<(SpriteKind, Pickup)>,
    pub enemy_stats: Vec<(EnemyKind, EnemyStats)>,
    /// Teammate overrides (see [`World::ally`]): stats and fighting style per kind.
    pub ally_stats: Vec<(EnemyKind, EnemyStats)>,
    pub ally_styles: Vec<(EnemyKind, AllyStyle)>,
    pub on_event: Option<EventHook>,
    pub rasterizer: RasterizerKind,
    pub camera: CameraMode,
    pub waves: Option<Waves>,
    pub view_controller: ViewController,
    /// Sprite kinds drawn from `.cspr` pictures instead of the built-in art. See [`World::sprite_art`].
    pub sprite_art: Vec<(SpriteKind, SpriteArt)>,
}

impl World {
    pub fn new(title: impl Into<String>) -> Self {
        World {
            title: title.into(),
            levels: Vec::new(),
            fov_deg: 66.0,
            player: PlayerConfig::new(),
            lighting: Lighting::new(),
            max_cells: (180, 60),
            fps: 30,
            adaptive: false,
            quality: Quality::new(),
            physics: Physics::new(),
            ui: Ui::new(),
            vars: Vec::new(),
            rules: Rules::new(),
            items: vec![Item::pistol(), Item::medkit()],
            default_item: Some("pistol".into()),
            pickups: default_pickups(),
            enemy_stats: Vec::new(),
            ally_stats: Vec::new(),
            ally_styles: Vec::new(),
            on_event: None,
            rasterizer: RasterizerKind::Raycast,
            camera: CameraMode::FirstPerson,
            waves: None,
            view_controller: ViewController::keyboard(),
            sprite_art: Vec::new(),
        }
    }

    /// Add a level. The first one added is the one you start in.
    pub fn level(mut self, level: Level) -> Self {
        self.levels.push(level);
        self
    }

    /// Add several levels at once, in order (e.g. `levels::all()` from `cstlo::levels!()`).
    pub fn levels(mut self, levels: impl IntoIterator<Item = Level>) -> Self {
        self.levels.extend(levels);
        self
    }

    /// Horizontal field of view in degrees.
    pub fn fov(mut self, degrees: f64) -> Self {
        self.fov_deg = degrees.clamp(30.0, 120.0);
        self
    }

    pub fn player(mut self, p: PlayerConfig) -> Self {
        self.player = p;
        self
    }

    pub fn lighting(mut self, l: Lighting) -> Self {
        self.lighting = l;
        self
    }

    /// Cap the picture size (cells). Lower it if your terminal struggles to keep up.
    pub fn max_size(mut self, cols: usize, rows: usize) -> Self {
        self.max_cells = (cols.max(8), rows.max(3));
        self
    }

    /// Configure the built-in HUD and overlays.
    pub fn ui(mut self, ui: Ui) -> Self {
        self.ui = ui;
        self
    }

    /// Declare a HUD variable with its starting value, e.g. `.var("ammo", 12)`.
    pub fn var(mut self, name: impl Into<String>, value: impl ToString) -> Self {
        self.vars.push((name.into(), value.to_string()));
        self
    }

    pub fn rules(mut self, rules: Rules) -> Self {
        self.rules = rules;
        self
    }

    /// Declare (or replace, by id) an item the hotbar can use.
    pub fn item(mut self, item: Item) -> Self {
        self.items.retain(|i| i.id != item.id);
        self.items.push(item);
        self
    }

    /// Which item the fire key uses when there is no hotbar. `None` disables it.
    pub fn default_item(mut self, id: Option<&str>) -> Self {
        self.default_item = id.map(str::to_string);
        self
    }

    /// Remove the built-in pistol and medkit items, so only the items you declare exist.
    pub fn clear_items(mut self) -> Self {
        self.items.clear();
        self.default_item = None;
        self
    }

    /// Draw a sprite kind from a picture made in the Sprite Maker instead of the built-in art (its first
    /// frame; replaces an earlier picture for the same kind). The picture is stretched over the kind's
    /// usual size, so draw it with about that shape: see [`SpriteKind::size`].
    ///
    /// ```ignore
    /// World::new("My Game").sprite_art(SpriteKind::Treasure, SpriteArt::parse(include_str!("art/gem.cspr")).unwrap())
    /// ```
    pub fn sprite_art(mut self, kind: SpriteKind, art: SpriteArt) -> Self {
        self.sprite_art.retain(|(k, _)| *k != kind);
        self.sprite_art.push((kind, art));
        self
    }

    /// Like [`sprite_art`](Self::sprite_art), straight from the bytes of an Aseprite file, so there is no
    /// conversion step. Frames, frame lengths and the `idle` tag come across (see [`crate::aseprite`]).
    ///
    /// ```ignore
    /// World::new("My Game").sprite_art_aseprite(SpriteKind::Treasure, include_bytes!("art/gem.aseprite"))?
    /// ```
    pub fn sprite_art_aseprite(self, kind: SpriteKind, bytes: &[u8]) -> Result<Self, crate::art::ArtError> {
        let art = SpriteArt::from_aseprite(&format!("{kind:?}"), bytes)?;
        Ok(self.sprite_art(kind, art))
    }

    /// Use a Chickxel sprite sheet (PNG) and its Unity `.meta` text for a sprite kind.
    ///
    /// ```ignore
    /// World::new("My Game").sprite_art_chickxel(SpriteKind::Barrel, include_bytes!("art/barrel.png"), include_str!("art/barrel.png.meta"))?
    /// ```
    pub fn sprite_art_chickxel(self, kind: SpriteKind, png: &[u8], meta: &str) -> Result<Self, crate::art::ArtError> {
        let art = SpriteArt::from_chickxel(&format!("{kind:?}"), png, Some(meta), None)?;
        Ok(self.sprite_art(kind, art))
    }

    /// Say what touching a sprite kind does (replaces the built-in behaviour for that kind).
    pub fn pickup(mut self, kind: SpriteKind, pickup: Pickup) -> Self {
        self.pickups.retain(|(k, _)| *k != kind);
        self.pickups.push((kind, pickup));
        self
    }

    /// Override an enemy kind's health, speed, damage…
    pub fn enemy_stats(mut self, kind: EnemyKind, stats: EnemyStats) -> Self {
        self.enemy_stats.retain(|(k, _)| *k != kind);
        self.enemy_stats.push((kind, stats));
        self
    }

    /// Tune a teammate: when a unit of `kind` fights on your side it uses these stats (not the enemy ones)
    /// and this style. The default for an ally is [`AllyStyle::Archer`] with the kind's stats.
    pub fn ally(mut self, kind: EnemyKind, style: AllyStyle, stats: EnemyStats) -> Self {
        self.ally_stats.retain(|(k, _)| *k != kind);
        self.ally_styles.retain(|(k, _)| *k != kind);
        self.ally_stats.push((kind, stats));
        self.ally_styles.push((kind, style));
        self
    }

    /// Call `hook` for every game event, in every level.
    pub fn on_event(mut self, hook: EventHook) -> Self {
        self.on_event = Some(hook);
        self
    }

    /// Pick the (single) active rasterizer.
    pub fn rasterizer(mut self, kind: RasterizerKind) -> Self {
        self.rasterizer = kind;
        self
    }

    /// First- or third-person camera.
    pub fn camera(mut self, mode: CameraMode) -> Self {
        self.camera = mode;
        self
    }

    /// How the player aims: keyboard, mouse / touch drag, or both.
    pub fn view_controller(mut self, vc: ViewController) -> Self {
        self.view_controller = vc;
        self
    }

    /// Enable wave spawning (arena games).
    pub fn waves(mut self, waves: Waves) -> Self {
        self.waves = Some(waves);
        self
    }

    /// The frame rate the loop aims for (5 to 360). Physics runs on its own fixed step, so the game
    /// plays the same at 30, 60 or 144.
    pub fn fps(mut self, fps: u32) -> Self {
        self.fps = fps.clamp(5, 360);
        self
    }

    /// Aim for `fps` *and hold it*: the frame-time governor lowers anti-aliasing and then the 3D
    /// resolution when frames take too long, and restores them once there is headroom.
    pub fn target_fps(mut self, fps: u32) -> Self {
        self.fps = fps.clamp(5, 360);
        self.adaptive = true;
        self
    }

    /// Momentum, knockback and unit separation: see [`Physics`].
    pub fn physics(mut self, p: Physics) -> Self {
        self.physics = p;
        self
    }

    /// Anti-aliasing, mipmaps, culling, draw distance, threads: see [`Quality`].
    pub fn quality(mut self, q: Quality) -> Self {
        self.quality = q;
        self
    }
}
