//! The dogfight simulation: flight model, guns, missiles, bandits, waves.

use super::ground::{Bomb, Ground, MAX_BOMBS};
use super::terrain::Terrain;
use super::vec3::{Attitude, Vec3, UP};

pub const BULLET_SPEED: f64 = 460.0;
const GRAV: f64 = 30.0;
pub const MAX_MISSILES: u32 = 8;

/// One wave of enemies.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AirWave {
    pub bandits: u32,
    pub aces: u32,
}

/// Declarative description of an air game (what a game crate hands to the engine).
#[derive(Clone, Debug)]
pub struct AirWorld {
    pub title: String,
    pub seed: u32,
    pub player_hp: f64,
    pub missiles: u32,
    /// AI wingmen flying with you (0..=3).
    pub wingmen: u32,
    /// Bombs carried (reloaded a few per cleared wave).
    pub bombs: u32,
    /// From this wave on a friendly close-air-support wingman joins you and bombs ground targets (0 = never).
    pub cas_from: u32,
    /// From this wave on, enemy bases with objectives, guns and buildings appear (0 = never).
    pub ground_from: u32,
    /// Ground-only missiles granted at the start of each wave listed in `gm_waves`.
    pub gm_count: u32,
    pub gm_waves: Vec<u32>,
    /// From this wave on a second three-plane AI squad joins (0 = never).
    /// Scales the Gaussian aim error of ground guns (1.0 = normal, 0.0 = perfect aim, 2.0 = wild).
    pub ground_spread: f64,
    /// A friendly guest ace (REAPER) flies with you every wave. With an enemy ace up he hunts it; otherwise he
    /// isolates and kills bandits, then (rolling every 8 s) draws the base's fire or attacks it.
    pub guest_ace: bool,
    /// On this wave REAPER flies into the enemy rear at the start, two enemy aces are spawned to hunt only him,
    /// and one ordinary enemy ace joins (0 = never).
    pub reaper_raid: u32,
    /// (wave, tanks, AA guns): friendly ground units that appear on your side when that wave starts.
    pub allied: Vec<(u32, u32, u32)>,
    /// A third CAS plane (RAM) joins from this wave (0 = never).
    pub cas_third_from: u32,
    /// (wave, squads, planes per squad): extra enemy bandits that spawn and fly as tight squads.
    pub enemy_squads: Vec<(u32, u32, u32)>,
    /// The Sky Ship arrives on this wave (0 = never).
    pub sky_ship: u32,
    /// Waves whose bases are built close together in one cluster instead of scattered.
    pub base_clusters: Vec<u32>,
    /// (wave, seconds): a longer rest than the usual 5 s after the previous wave is cleared.
    pub rests: Vec<(u32, f64)>,
    /// (wave, cooldown seconds, damage): the Support: Railgun call, which only ever hurts the Sky Ship.
    pub railgun: (u32, f64, f64),
    /// The escort mission: (wave, bombers, bombers that must drop to win, guard squads of three).
    pub escort: (u32, u32, u32, u32),
    /// Enemy reinforcement during the escort wave: (period s, squads, extra-squads chance, extra squads, ace chance).
    pub reinforce: (f64, u32, f64, u32, f64),
    /// On this wave the enemy base is built 1500-2000 m away and fortified with extra guns (0 = never).
    pub far_base: u32,
    /// Enemy bandit squads of three that hit the cohort from every direction when the escort wave starts.
    pub assault: u32,
    /// Wave specs that replace the normal one for exactly that wave number.
    pub wave_overrides: Vec<(u32, AirWave)>,
    pub squads: Vec<u32>,
    /// Waves with an overridden number of enemy bases: (wave, bases).
    pub bases: Vec<(u32, u32)>,
    /// From this wave on a second CAS plane flies with HOG (0 = never).
    pub cas_wing_from: u32,
    /// From this wave on everyone (you and every ally) has `hp_mult` times the max hit points.
    pub boost_from: u32,
    pub boost_mult: f64,
    pub waves: Vec<AirWave>,
    pub endless: bool,
    pub fov: f64,
    pub mouse_sens: f64,
    pub invert_y: bool,
    pub assist: bool,
}

impl AirWorld {
    pub fn new(title: impl Into<String>) -> Self {
        AirWorld {
            title: title.into(),
            seed: 7,
            player_hp: 100.0,
            missiles: 4,
            wingmen: 0,
            bombs: 0,
            cas_from: 0,
            ground_from: 0,
            gm_count: 0,
            gm_waves: vec![],
            ground_spread: 1.0,
            guest_ace: false,
            reaper_raid: 0,
            allied: vec![],
            cas_third_from: 0,
            enemy_squads: vec![],
            sky_ship: 0,
            base_clusters: vec![],
            rests: vec![],
            railgun: (0, 0.0, 0.0),
            escort: (0, 0, 0, 0),
            reinforce: (15.0, 4, 0.25, 2, 0.3),
            far_base: 0,
            assault: 0,
            wave_overrides: vec![],
            squads: vec![],
            bases: vec![],
            cas_wing_from: 0,
            boost_from: 0,
            boost_mult: 1.0,
            waves: Vec::new(),
            endless: false,
            fov: 78.0,
            mouse_sens: 0.0018,
            invert_y: false,
            assist: true,
        }
    }
    pub fn seed(mut self, s: u32) -> Self {
        self.seed = s;
        self
    }
    pub fn hp(mut self, hp: f64) -> Self {
        self.player_hp = hp;
        self
    }
    pub fn missiles(mut self, n: u32) -> Self {
        self.missiles = n;
        self
    }
    /// AI wingmen who fly formation on you and engage bandits (at most three).
    pub fn wingmen(mut self, n: u32) -> Self {
        self.wingmen = n.min(3);
        self
    }
    pub fn cas_from(mut self, n: u32) -> Self {
        self.cas_from = n;
        self
    }
    pub fn bombs(mut self, n: u32) -> Self {
        self.bombs = n.min(MAX_BOMBS);
        self
    }
    /// Enemy bases (radar, fuel depot, AA guns, tanks, buildings) from wave `n` on.
    pub fn ground_from(mut self, n: u32) -> Self {
        self.ground_from = n;
        self
    }
    /// `n` extra missiles at the start of each of `waves`; they only fire at ground objects and buildings.
    pub fn ground_missiles(mut self, n: u32, waves: &[u32]) -> Self {
        self.gm_count = n;
        self.gm_waves = waves.to_vec();
        self
    }
    /// A second squad of three AI fighters (RAVEN, COBRA, HAWK) joins from this wave.
    pub fn guest_ace(mut self, on: bool) -> Self {
        self.guest_ace = on;
        self
    }
    /// On `wave`, REAPER breaks into the enemy rear and two enemy aces are sent to kill only him (plus one ordinary ace).
    pub fn reaper_raid(mut self, wave: u32) -> Self {
        self.reaper_raid = wave;
        self
    }

    /// Give your side `tanks` tanks and `aa_guns` AA guns when `wave` starts.
    pub fn allied_ground(mut self, wave: u32, tanks: u32, aa_guns: u32) -> Self {
        self.allied.push((wave, tanks, aa_guns));
        self
    }

    /// A third CAS plane (RAM) flies with HOG and BOAR from this wave.
    pub fn cas_third_from(mut self, n: u32) -> Self {
        self.cas_third_from = n;
        self
    }

    /// On `wave`, `squads` extra enemy squads of `size` bandits each.
    pub fn enemy_squads(mut self, wave: u32, squads: u32, size: u32) -> Self {
        self.enemy_squads.push((wave, squads, size));
        self
    }

    /// The Sky Ship (boss) arrives on `wave`; the wave ends only when it is destroyed.
    pub fn sky_ship(mut self, wave: u32) -> Self {
        self.sky_ship = wave;
        self
    }

    /// Build `wave`'s enemy bases tightly packed together (best effort: whatever does not fit on flat land
    /// near the first base is placed elsewhere).
    pub fn base_cluster(mut self, wave: u32) -> Self {
        self.base_clusters.push(wave);
        self
    }

    /// Rest `seconds` (instead of the usual 5) between the end of the previous wave and the start of `wave`.
    pub fn rest_before(mut self, wave: u32, seconds: f64) -> Self {
        self.rests.push((wave, seconds));
        self
    }

    /// Support: Railgun is available on `wave`: call it (C) and, after a short charge, one shot of `damage`
    /// hits the Sky Ship; then it needs `cooldown` seconds before it can be called again.
    pub fn railgun(mut self, wave: u32, cooldown: f64, damage: f64) -> Self {
        self.railgun = (wave, cooldown, damage);
        self
    }

    /// The escort mission on `wave`: `bombers` bombers (guarded by `guard_squads` friendly three-plane squads)
    /// fly to the far base. The run is won when `win_at` of them have dropped their bombs; it is lost as soon as
    /// fewer than `win_at` could still do so.
    pub fn escort(mut self, wave: u32, bombers: u32, win_at: u32, guard_squads: u32) -> Self {
        self.escort = (wave, bombers.min(BOMBERS.len() as u32), win_at, guard_squads.min(GUARDS.len() as u32));
        self
    }

    /// During the escort wave the enemy sends `squads` three-plane squads every `period` seconds, with a
    /// `extra_chance` chance of `extra` more squads, and a separate `ace_chance` roll for an ace.
    pub fn reinforce(mut self, period: f64, squads: u32, extra_chance: f64, extra: u32, ace_chance: f64) -> Self {
        self.reinforce = (period, squads, extra_chance, extra, ace_chance);
        self
    }

    /// When the escort wave starts, `squads` enemy bandit squads close in from all around.
    pub fn escort_assault(mut self, squads: u32) -> Self {
        self.assault = squads;
        self
    }

    /// The enemy base of `wave` is far away and fortified (see [`escort`](Self::escort)).
    pub fn far_base(mut self, wave: u32) -> Self {
        self.far_base = wave;
        self
    }

    /// Replace the normal wave spec for wave number `wave` only (the endless escalation after the
    /// listed waves is unaffected).
    pub fn wave_at(mut self, wave: u32, bandits: u32, aces: u32) -> Self {
        self.wave_overrides.push((wave, AirWave { bandits, aces }));
        self
    }

    pub fn ground_spread(mut self, k: f64) -> Self {
        self.ground_spread = k;
        self
    }
    pub fn squad_from(mut self, n: u32) -> Self {
        self.squads.push(n);
        self
    }
    /// `n` enemy bases on `wave` instead of the usual one or two.
    pub fn bases_on(mut self, wave: u32, n: u32) -> Self {
        self.bases.push((wave, n));
        self
    }
    /// A second CAS plane (BOAR) flies with HOG from this wave.
    pub fn cas_wing_from(mut self, n: u32) -> Self {
        self.cas_wing_from = n;
        self
    }
    /// From `wave` on you and every ally have `mult` times the max hit points (applied once).
    pub fn hp_boost(mut self, wave: u32, mult: f64) -> Self {
        self.boost_from = wave;
        self.boost_mult = mult;
        self
    }
    pub fn wave(mut self, bandits: u32, aces: u32) -> Self {
        self.waves.push(AirWave { bandits, aces });
        self
    }
    /// After the listed waves keep going, with more enemies each time.
    pub fn endless(mut self, on: bool) -> Self {
        self.endless = on;
        self
    }
    pub fn fov(mut self, deg: f64) -> Self {
        self.fov = deg;
        self
    }
    /// Mouse flight: stick units per pixel, and whether pushing the mouse up dives.
    pub fn mouse(mut self, sens: f64, invert_y: bool) -> Self {
        self.mouse_sens = sens;
        self.invert_y = invert_y;
        self
    }
    /// Wings self-level when you let go of roll.
    pub fn assist(mut self, on: bool) -> Self {
        self.assist = on;
        self
    }

    pub fn wave_spec(&self, n: u32) -> Option<AirWave> {
        if let Some((_, w)) = self.wave_overrides.iter().find(|(k, _)| *k == n) {
            return Some(*w);
        }
        let i = n.saturating_sub(1) as usize;
        if let Some(w) = self.waves.get(i) {
            return Some(*w);
        }
        if !self.endless {
            return None;
        }
        let last = self.waves.last().copied().unwrap_or(AirWave { bandits: 2, aces: 0 });
        let extra = (i + 1).saturating_sub(self.waves.len()) as u32;
        Some(AirWave { bandits: (last.bandits + extra).min(last.bandits.max(8)), aces: (last.aces + extra / 2).min(4) })
    }
}

/// What the pilot is doing this frame. Axes are -1..1.
#[derive(Clone, Copy, Debug, Default)]
pub struct AirInput {
    /// +1 pulls the nose up.
    pub pitch: f64,
    /// +1 banks right.
    pub roll: f64,
    /// +1 rudders right.
    pub yaw: f64,
    /// +1 opens the throttle, -1 closes it (rate, not position).
    pub throttle: f64,
    pub fire: bool,
    pub missile: bool,
    /// Drop a bomb (on press).
    pub bomb: bool,
    /// Call in the wave's support strike (on press).
    pub support: bool,
    /// Held; a fresh press switches chase/cockpit camera.
    pub view: bool,
    pub restart: bool,
    /// Mouse movement in pixels since last step (drives the virtual stick).
    pub look: (f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Bandit,
    Ace,
    /// The boss: a huge, slow airship bristling with turrets.
    SkyShip,
}

/// Hit points of the Sky Ship.
pub const SKY_SHIP_HP: f64 = 6000.0;

/// How long the railgun takes to charge after you call it (seconds).
pub const RAILGUN_CHARGE: f64 = 2.0;

impl Kind {
    /// Radius of the sphere bullets must pass through to hit.
    pub fn hit_radius(self) -> f64 {
        match self {
            Kind::Bandit => 6.5,
            Kind::Ace => 7.5,
            Kind::SkyShip => 62.0,
        }
    }

    /// How much bigger than a fighter the target is (missile fuses and blasts add this).
    pub fn hull(self) -> f64 {
        match self {
            Kind::SkyShip => 55.0,
            _ => 0.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Aircraft {
    pub pos: Vec3,
    pub att: Attitude,
    pub speed: f64,
    pub throttle: f64,
    pub hp: f64,
}

#[derive(Clone, Debug)]
pub struct Bandit {
    pub id: u32,
    pub kind: Kind,
    pub pos: Vec3,
    pub att: Attitude,
    pub speed: f64,
    pub hp: f64,
    pub max_hp: f64,
    fire_cd: f64,
    burst: u32,
    evade: f64,
    evade_dir: f64,
    smoke_cd: f64,
    /// Sent after REAPER and nobody else (while he is alive).
    pub hunts_reaper: bool,
    /// Enemy squad number (0 = flies alone). Squad members stay with their leader (the lowest id alive).
    pub squad: u8,
}

/// What REAPER does about an enemy base once no enemy planes are left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseOrder {
    /// Circle the base low and draw its guns away from you.
    DrawFire,
    /// Strafe the base's objectives, guns and vehicles.
    Attack,
}

/// The base tree re-rolls this often (seconds).
pub const BASE_TREE_PERIOD: f64 = 8.0;

/// Chance that a base-tree roll says "attack": it starts low and climbs with every roll (the longer
/// he has been drawing fire, the likelier he is to go in), capped at 90%.
pub fn base_attack_chance(rolls: u32) -> f64 {
    (0.25 + 0.15 * rolls as f64).min(0.9)
}

/// A friendly AI fighter.
#[derive(Clone, Debug)]
pub struct Wingman {
    pub id: u32,
    pub name: &'static str,
    pub pos: Vec3,
    pub att: Attitude,
    pub speed: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub target: Option<u32>,
    pub role: WingRole,
    pub bombs: u32,
    gtarget: Option<u32>,
    /// REAPER's current order at an enemy base, when no enemy planes are up.
    pub order: BaseOrder,
    bt_t: f64,
    bt_rolls: u32,
    /// Where REAPER is flying to at the start of the raid wave (the enemy rear).
    pub raid_to: Option<Vec3>,
    raid_t: f64,
    egress: f64,
    bomb_cd: f64,
    retarget: f64,
    fire_cd: f64,
    burst: u32,
    smoke_cd: f64,
    slot: f64,
    /// Bombers: the salvo has started / has finished.
    pub dropping: bool,
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WingRole {
    /// Flies formation and fights bandits.
    Fighter,
    /// Close air support: dive-bombs and strafes ground targets, and draws fire doing it.
    Cas,
    /// Guest ace: hunts enemy aces and nothing else.
    Hunter,
    /// Escort mission: a heavy bomber flying the convoy to the far base.
    Bomber,
    /// Escort mission: a fighter that guards the bomber cohort instead of following you.
    Guard,
}

pub const BOMBERS: [&str; 11] =
    ["ATLAS", "BEHEMOTH", "COLOSSUS", "DOLMEN", "EMBER", "FORGE", "GRANITE", "HAMMER", "IRONSIDE", "JUGGERNAUT", "KRAKEN"];
pub const GUARDS: [[&str; 3]; 6] = [
    ["AEGIS", "WARDEN", "BASTION"],
    ["SENTRY", "PALADIN", "RAMPART"],
    ["TEMPLAR", "ARBITER", "LEGION"],
    ["GRIFFIN", "CONDOR", "OSPREY"],
    ["BANSHEE", "SPECTRE", "PHANTOM"],
    ["MAVERICK", "RANGER", "VANGUARD"],
];
/// Hard cap on enemy planes flying at once during the escort wave.
pub const ESCORT_ENEMY_CAP: usize = 120;

pub const CALLSIGNS: [&str; 3] = ["FALCON", "VIPER", "GHOST"];
pub const SQUADS: [[&str; 3]; 6] = [
    ["RAVEN", "COBRA", "HAWK"],
    ["TALON", "ONYX", "BOLT"],
    ["SABRE", "DINGO", "FURY"],
    ["NOVA", "ECHO", "JADE"],
    ["KITE", "LYNX", "MAKO"],
    ["ORCA", "PIKE", "RUNE"],
];

#[derive(Clone, Debug)]
pub struct Bullet {
    pub pos: Vec3,
    pub vel: Vec3,
    pub life: f64,
    pub friendly: bool,
}

#[derive(Clone, Debug)]
pub struct Missile {
    pub pos: Vec3,
    pub fwd: Vec3,
    pub speed: f64,
    pub target: Option<u32>,
    pub age: f64,
    smoke_cd: f64,
}

impl Missile {
    /// A missile in flight (for scenarios and tests).
    pub fn launched(pos: Vec3, fwd: Vec3, target: Option<u32>) -> Missile {
        Missile { pos, fwd, speed: 150.0, target, age: 1.0, smoke_cd: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FxKind {
    Boom,
    Smoke,
    Spark,
}

#[derive(Clone, Debug)]
pub struct Fx {
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f64,
    pub life: f64,
    pub size: f64,
    pub kind: FxKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Intermission(f64),
    Fighting,
    Victory,
    /// The escort mission failed.
    Defeat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fate {
    Alive,
    Dead { shot_down: bool, t: f64 },
}

pub struct AirGame {
    pub world: AirWorld,
    pub terrain: Terrain,
    pub player: Aircraft,
    pub enemies: Vec<Bandit>,
    pub wingmen: Vec<Wingman>,
    pub ground: Vec<Ground>,
    pub bombs: Vec<Bomb>,
    pub bombs_left: u32,
    pub bullets: Vec<Bullet>,
    pub missiles: Vec<Missile>,
    pub fx: Vec<Fx>,
    pub score: u32,
    pub wave: u32,
    pub phase: Phase,
    pub fate: Fate,
    pub toast: Option<(String, f64)>,
    pub missiles_left: u32,
    /// Ground-only missiles (see `AirWorld::ground_missiles`).
    pub gmissiles_left: u32,
    /// Max-hp multiplier from the world's boost (1.0 until it triggers).
    pub hp_mult: f64,
    /// (target id, progress 0..1); locked at 1.
    pub lock: Option<(u32, f64)>,
    pub stick: (f64, f64),
    pub cockpit: bool,
    pub stall: bool,
    pub hit_flash: f64,
    pub time: f64,
    pub(super) cam_pos: Vec3,
    pub(super) cam_fwd: Vec3,
    pub(super) cam_up: Vec3,
    pub(super) zbuf: Vec<f32>,
    pub(super) aa_fb: Option<crate::render::Framebuffer>,
    /// Supersampling redoes only the bands of the picture that have edges in them (on by default); `false` redoes every band.
    pub aa_adaptive: bool,
    /// Threads for the supersampling bands (0 = one per core, up to 8).
    pub aa_threads: usize,
    /// How the terrain is meshed (see [`TerrainMesh`]).
    pub mesh: super::render::TerrainMesh,
    pub(super) hcache: (i32, i32, Vec<f64>),
    gun_cd: f64,
    missile_cd: f64,
    prev_view: bool,
    prev_missile: bool,
    prev_bomb: bool,
    prev_support: bool,
    /// Seconds until the support call can be used again (0 = ready).
    pub support_cd: f64,
    /// Seconds of charge left on a railgun shot already called in (0 = none pending).
    pub support_charge: f64,
    /// The last railgun shot: (from, to, seconds left on screen).
    pub beam: Option<(Vec3, Vec3, f64)>,
    /// Escort mission: the convoy's lead point and heading, the aim point over the base, bombers delivered.
    pub convoy: Option<(Vec3, Vec3)>,
    pub escort_aim: Option<Vec3>,
    pub delivered: u32,
    pub reinforce_t: f64,
    pub end_t: f64,
    ambient_t: f64,
    /// Sound events raised since the app last took them (see `take_sounds`).
    pub sounds: Vec<super::sound::Sfx>,
    next_squad: u8,
    next_id: u32,
    rng: u64,
}

fn seg_sphere(a: Vec3, b: Vec3, c: Vec3, r: f64) -> bool {
    let d = b - a;
    let dd = d.dot(d);
    let t = if dd < 1e-12 { 0.0 } else { ((c - a).dot(d) / dd).clamp(0.0, 1.0) };
    (a + d * t - c).len() < r
}

fn steer(fwd: Vec3, want: Vec3, max: f64) -> Vec3 {
    let ang = fwd.dot(want).clamp(-1.0, 1.0).acos();
    let axis = fwd.cross(want);
    if ang < 1e-9 || axis.len() < 1e-9 {
        return fwd;
    }
    fwd.rotate(axis.norm(), ang.min(max)).norm()
}

impl AirGame {
    pub fn new(world: AirWorld) -> Self {
        let terrain = Terrain::new(world.seed);
        let mut g = AirGame {
            player: Aircraft { pos: Vec3::default(), att: Attitude::level(0.0), speed: 65.0, throttle: 0.5, hp: world.player_hp },
            enemies: vec![],
            wingmen: vec![],
            ground: vec![],
            bombs: vec![],
            bombs_left: 0,
            prev_bomb: false,
            prev_support: false,
            support_cd: 0.0,
            support_charge: 0.0,
            beam: None,
            convoy: None,
            escort_aim: None,
            delivered: 0,
            reinforce_t: 0.0,
            end_t: 0.0,
            ambient_t: 0.0,
            sounds: vec![],
            next_squad: 20,
            bullets: vec![],
            missiles: vec![],
            fx: vec![],
            score: 0,
            wave: 0,
            phase: Phase::Intermission(3.0),
            fate: Fate::Alive,
            toast: None,
            missiles_left: world.missiles,
            gmissiles_left: 0,
            hp_mult: 1.0,
            lock: None,
            stick: (0.0, 0.0),
            cockpit: false,
            stall: false,
            hit_flash: 0.0,
            time: 0.0,
            cam_pos: Vec3::default(),
            cam_fwd: Vec3::new(0.0, 1.0, 0.0),
            cam_up: UP,
            zbuf: vec![],
            aa_fb: None,
            aa_adaptive: true,
            aa_threads: 0,
            mesh: Default::default(),
            hcache: (i32::MAX, 0, vec![]),
            gun_cd: 0.0,
            missile_cd: 0.0,
            prev_view: false,
            prev_missile: false,
            next_id: 1,
            rng: 0x2545_F491_4F6C_DD1D ^ world.seed as u64,
            terrain,
            world,
        };
        g.reset();
        g
    }

    /// Back to the start: fresh plane over the coast, wave 1 about to begin.
    pub fn reset(&mut self) {
        // find open sea-level approach: start 160 up, facing north
        let (x, y) = (0.0, 0.0);
        let z = (self.terrain.height(x, y) + 120.0).max(140.0);
        self.player = Aircraft { pos: Vec3::new(x, y, z), att: Attitude::level(0.0), speed: 65.0, throttle: 0.5, hp: self.world.player_hp * self.hp_mult };
        self.enemies.clear();
        self.wingmen.clear();
        self.ground.clear();
        self.bombs.clear();
        self.bombs_left = self.world.bombs;
        self.bullets.clear();
        self.missiles.clear();
        self.fx.clear();
        self.score = 0;
        self.wave = 0;
        self.phase = Phase::Intermission(3.0);
        self.fate = Fate::Alive;
        self.missiles_left = self.world.missiles;
        self.gmissiles_left = 0;
        self.hp_mult = 1.0;
        self.convoy = None;
        self.escort_aim = None;
        self.delivered = 0;
        self.reinforce_t = 0.0;
        self.end_t = 0.0;
        self.lock = None;
        self.stick = (0.0, 0.0);
        self.hit_flash = 0.0;
        self.toast = Some(("GET READY".into(), 2.5));
        for n in 0..self.world.wingmen as usize {
            self.spawn_wingman(n);
        }
        self.snap_camera();
    }

    pub(super) fn next_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// A standard normal sample (Box-Muller).
    pub(super) fn gauss(&mut self) -> f64 {
        let u = self.rnd().max(1e-12);
        let v = self.rnd();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }

    pub(super) fn rnd(&mut self) -> f64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Queue a sound for the app to play (bounded, so a game nobody listens to never grows it).
    pub(super) fn sfx(&mut self, s: super::sound::Sfx) {
        if self.sounds.len() < 256 {
            self.sounds.push(s);
        }
    }

    /// The sound events raised since the last call, oldest first.
    pub fn take_sounds(&mut self) -> Vec<super::sound::Sfx> {
        std::mem::take(&mut self.sounds)
    }

    /// A radio call: the message, with the burst of static that opens a transmission.
    pub(super) fn radio(&mut self, s: impl Into<String>, secs: f64) {
        self.say(s, secs);
        self.sfx(super::sound::Sfx::Radio);
    }

    pub(super) fn say(&mut self, s: impl Into<String>, secs: f64) {
        self.toast = Some((s.into(), secs));
    }

    pub fn is_dead(&self) -> bool {
        matches!(self.fate, Fate::Dead { .. })
    }

    /// Height of the ground (or sea) under the plane.
    pub fn ground_below(&self) -> f64 {
        self.terrain.height(self.player.pos.x, self.player.pos.y)
    }

    pub fn locked(&self) -> Option<u32> {
        self.lock.filter(|l| l.1 >= 1.0).map(|l| l.0)
    }

    pub fn step(&mut self, dt: f64, inp: &AirInput) {
        let dt = dt.clamp(0.0, 0.05);
        self.time += dt;
        self.hit_flash = (self.hit_flash - dt * 2.5).max(0.0);
        if let Some((_, t)) = &mut self.toast {
            *t -= dt;
        }
        if self.toast.as_ref().is_some_and(|t| t.1 <= 0.0) {
            self.toast = None;
        }
        if inp.view && !self.prev_view {
            self.cockpit = !self.cockpit;
        }
        self.prev_view = inp.view;

        if matches!(self.phase, Phase::Victory | Phase::Defeat) {
            self.end_t += dt;
            if self.end_t > 1.5 && (inp.restart || inp.fire) {
                self.reset();
                return;
            }
        }
        if let Fate::Dead { shot_down, t } = self.fate {
            self.fate = Fate::Dead { shot_down, t: t + dt };
            if t > 1.2 && (inp.restart || inp.fire) {
                self.reset();
                return;
            }
        } else {
            self.fly_player(dt, inp);
            self.weapons(dt, inp);
        }
        self.update_wingmen(dt);
        self.update_enemies(dt);
        self.update_ground(dt);
        self.update_bombs(dt);
        self.update_bullets(dt);
        self.update_missiles(dt);
        self.update_fx(dt);
        self.update_support(dt, inp.support && !self.prev_support);
        if !self.is_dead() {
            self.update_waves(dt);
            self.update_escort(dt);
            self.check_crash();
        }
        self.update_camera(dt);
        self.prev_missile = inp.missile;
        self.prev_bomb = inp.bomb;
        self.prev_support = inp.support;
    }

    // ---------------------------------------------------------------- player

    fn fly_player(&mut self, dt: f64, inp: &AirInput) {
        // mouse stick: accumulates, then drifts back to centre when the mouse rests
        let s = self.world.mouse_sens;
        if inp.look != (0.0, 0.0) {
            self.stick.0 += inp.look.0 * s;
            self.stick.1 += inp.look.1 * s;
            let l = (self.stick.0 * self.stick.0 + self.stick.1 * self.stick.1).sqrt();
            if l > 1.0 {
                self.stick = (self.stick.0 / l, self.stick.1 / l);
            }
        } else {
            let k = (-1.0 * dt).exp();
            self.stick = (self.stick.0 * k, self.stick.1 * k);
        }
        let inv = if self.world.invert_y { -1.0 } else { 1.0 };
        // response curve: small mouse movements make fine corrections, only a big sweep gives full stick
        let curve = |v: f64| v.signum() * v.abs().powf(1.7);
        let pitch_in = (inp.pitch - curve(self.stick.1) * inv).clamp(-1.0, 1.0);
        let roll_in = (inp.roll + curve(self.stick.0)).clamp(-1.0, 1.0);
        let yaw_in = inp.yaw.clamp(-1.0, 1.0);
        let assist = self.world.assist;

        let p = &mut self.player;
        p.throttle = (p.throttle + inp.throttle.clamp(-1.0, 1.0) * 0.45 * dt).clamp(0.0, 1.0);
        let auth = (p.speed / 45.0).clamp(0.35, 1.0);
        p.att.pitch(pitch_in * 1.15 * auth * dt);
        p.att.roll(roll_in * 2.6 * dt);
        p.att.yaw(yaw_in * 0.5 * dt);
        let bank = p.att.bank();
        p.att.turn(bank.sin() * 0.65 * dt);
        if assist && roll_in.abs() < 0.05 && bank.abs() < 2.2 {
            p.att.roll(-bank.clamp(-1.0, 1.0) * 0.7 * dt);
        }
        let target = 35.0 + 65.0 * p.throttle;
        p.speed += (target - p.speed) * 0.7 * dt;
        p.speed -= p.att.fwd.z * GRAV * dt;
        p.speed = p.speed.clamp(18.0, 135.0);
        self.stall = p.speed < 30.0;
        if self.stall {
            let k = (30.0 - p.speed) / 30.0;
            p.att.pitch(-k * 1.2 * dt);
        }
        p.att.fix();
        let sink = (38.0 - p.speed).max(0.0) * 0.5;
        let vel = p.att.fwd * p.speed + Vec3::new(0.0, 0.0, -sink);
        p.pos = p.pos + vel * dt;
        if p.pos.z > 700.0 {
            p.pos.z = 700.0;
            p.att.pitch(-0.8 * dt);
        }
    }

    fn weapons(&mut self, dt: f64, inp: &AirInput) {
        self.gun_cd -= dt;
        self.missile_cd -= dt;
        let (pos, fwd, right) = (self.player.pos, self.player.att.fwd, self.player.att.right());
        if inp.fire && self.gun_cd <= 0.0 {
            self.gun_cd = 0.075;
            let aim = pos + fwd * 350.0;
            for side in [-1.0, 1.0] {
                let m = pos + right * (side * 1.4) + fwd * 5.0;
                let dir = (aim - m).norm();
                self.bullets.push(Bullet { pos: m, vel: dir * BULLET_SPEED + fwd * self.player.speed, life: 1.3, friendly: true });
            }
            self.sfx(super::sound::Sfx::Gun);
        }
        // lock-on: nearest to the nose inside a 16 degree cone
        let mut best: Option<(u32, f64)> = None;
        let cands = self
            .enemies
            .iter()
            .map(|e| (e.id, e.pos))
            .chain(self.ground.iter().filter(|g| g.alive && !g.friendly && g.kind.lockable()).map(|g| (g.id, g.centre())));
        for (id, tpos) in cands {
            let to = tpos - pos;
            let d = to.len();
            if !(60.0..1100.0).contains(&d) {
                continue;
            }
            let c = fwd.dot(to * (1.0 / d));
            if c > 0.961 && best.is_none_or(|b| c > b.1) {
                best = Some((id, c));
            }
        }
        self.lock = match (best, self.lock) {
            (Some((id, _)), Some((cur, p))) if id == cur => Some((id, (p + dt).min(1.0))),
            (Some((id, _)), _) => Some((id, 0.0)),
            (None, Some((id, p))) => {
                let p = p - dt * 2.0;
                (p > 0.0).then_some((id, p))
            }
            (None, None) => None,
        };
        if inp.bomb && !self.prev_bomb {
            self.drop_bomb();
        }
        let lock_is_ground = self.locked().is_some_and(|id| self.ground.iter().any(|g| g.id == id));
        let use_gm = lock_is_ground && self.gmissiles_left > 0;
        if inp.missile && !self.prev_missile && (use_gm || self.missiles_left > 0) && self.missile_cd <= 0.0 {
            if use_gm {
                self.gmissiles_left -= 1;
            } else {
                self.missiles_left -= 1;
            }
            self.missile_cd = 0.6;
            let side = if (self.missiles_left + self.gmissiles_left) % 2 == 0 { 1.0 } else { -1.0 };
            self.missiles.push(Missile {
                pos: pos + right * (side * 2.5) - self.player.att.up * 0.6,
                fwd,
                speed: self.player.speed + 40.0,
                target: self.locked(),
                age: 0.0,
                smoke_cd: 0.0,
            });
            self.sfx(super::sound::Sfx::Missile);
        }
    }

    fn check_crash(&mut self) {
        let p = self.player.pos;
        if p.z < self.terrain.height(p.x, p.y) + 1.5 || p.z < 1.0 || self.hits_ground(p) {
            self.boom(p, 16.0);
            self.sfx(super::sound::Sfx::Down);
            self.player.hp = 0.0;
            self.fate = Fate::Dead { shot_down: false, t: 0.0 };
            self.say("CRASHED", 4.0);
        }
    }

    fn hurt_player(&mut self, dmg: f64) {
        self.player.hp -= dmg;
        self.hit_flash = 1.0;
        self.sfx(super::sound::Sfx::Hit);
        if self.player.hp <= 0.0 && !self.is_dead() {
            self.player.hp = 0.0;
            let p = self.player.pos;
            self.boom(p, 14.0);
            self.sfx(super::sound::Sfx::Down);
            self.fate = Fate::Dead { shot_down: true, t: 0.0 };
            self.say("SHOT DOWN", 4.0);
        }
    }

    // --------------------------------------------------------------- enemies

    pub fn spawn_enemy(&mut self, kind: Kind) {
        let ang = self.rnd() * std::f64::consts::TAU;
        let dist = 650.0 + self.rnd() * 250.0;
        let p = self.player.pos;
        let x = p.x + ang.sin() * dist;
        let y = p.y + ang.cos() * dist;
        let floor = self.terrain.height(x, y) + 70.0;
        let z = (p.z + (self.rnd() - 0.5) * 120.0).clamp(floor.max(90.0), 420.0f64.max(floor));
        self.spawn_enemy_at(kind, Vec3::new(x, y, z), p);
    }

    /// Put an enemy at `pos`, facing `toward` (with a little scatter).
    pub fn spawn_enemy_at(&mut self, kind: Kind, pos: Vec3, toward: Vec3) -> usize {
        let dir = (toward - pos).norm();
        let mut att = Attitude::level(dir.x.atan2(dir.y));
        att.turn((self.rnd() - 0.5) * 1.2);
        let hp = match kind {
            Kind::Ace => 120.0,
            Kind::Bandit => 45.0,
            Kind::SkyShip => SKY_SHIP_HP,
        };
        let id = self.next_id;
        self.next_id += 1;
        let fire_cd = 1.0 + self.rnd();
        self.enemies.push(Bandit {
            id,
            kind,
            pos,
            att,
            speed: 60.0,
            hp,
            max_hp: hp,
            fire_cd,
            burst: 0,
            evade: 0.0,
            evade_dir: 1.0,
            smoke_cd: 0.0,
            hunts_reaper: false,
            squad: 0,
        });
        self.enemies.len() - 1
    }

    fn update_enemies(&mut self, dt: f64) {
        let wave = self.wave as f64;
        let alive = !self.is_dead();
        let player_pos = self.player.pos;
        let player_vel = self.player.att.fwd * self.player.speed;
        let wings: Vec<(Vec3, Vec3, bool)> = self.wingmen.iter().map(|w| (w.pos, w.att.fwd * w.speed, w.role == WingRole::Hunter)).collect();
        let is_bomber: Vec<bool> = self.wingmen.iter().map(|w| w.role == WingRole::Bomber).collect();
        let mut wing_rams: Vec<usize> = vec![];
        let mut shots: Vec<Bullet> = vec![];
        let mut rams = 0.0;
        let mut rolls: Vec<f64> = vec![];
        for _ in 0..self.enemies.len() {
            rolls.push(self.rnd() - 0.5);
        }
        let mut smokes: Vec<Vec3> = vec![];
        let mut hull_hits: Vec<usize> = vec![];
        // each squad's leader is its lowest-id surviving member
        let mut leaders: Vec<(u8, u32, Vec3)> = vec![];
        for e in self.enemies.iter().filter(|e| e.squad != 0) {
            match leaders.iter_mut().find(|l| l.0 == e.squad) {
                Some(l) if e.id < l.1 => *l = (e.squad, e.id, e.pos),
                Some(_) => {}
                None => leaders.push((e.squad, e.id, e.pos)),
            }
        }
        for (i, e) in self.enemies.iter_mut().enumerate() {
            if e.kind == Kind::SkyShip {
                // a huge slow airship: it wheels around its station and its turrets do the fighting
                e.att.turn(0.035 * dt);
                e.speed = 16.0;
                e.pos = e.pos + e.att.fwd * e.speed * dt;
                const MOUNTS: [(f64, f64, f64); 8] =
                    [(-24.0, 70.0, 9.0), (24.0, 70.0, 9.0), (-30.0, 10.0, 10.0), (30.0, 10.0, 10.0), (-26.0, -50.0, 9.0), (26.0, -50.0, 9.0), (0.0, 100.0, 5.0), (0.0, -90.0, 12.0)];
                e.fire_cd -= dt;
                if e.fire_cd <= 0.0 {
                    e.fire_cd = 0.3;
                    let (mx, my, mz) = MOUNTS[(e.burst as usize) % MOUNTS.len()];
                    e.burst = e.burst.wrapping_add(1);
                    let muzzle = e.pos + e.att.right() * mx + e.att.fwd * my + e.att.up * mz;
                    // the nearest of you and your wings inside 700 m
                    let mut tgt: Option<(Vec3, Vec3)> = None;
                    let mut best = 700.0;
                    if alive && (player_pos - muzzle).len() < best {
                        best = (player_pos - muzzle).len();
                        tgt = Some((player_pos, player_vel));
                    }
                    for (wp, wv, _) in wings.iter() {
                        let d = (*wp - muzzle).len();
                        if d < best {
                            best = d;
                            tgt = Some((*wp, *wv));
                        }
                    }
                    if let Some((tp, tv)) = tgt {
                        let aim = (tp + tv * (best / 380.0).min(1.5) - muzzle).norm();
                        for s in 0..2 {
                            let sp = rolls[i] * 0.08 + ((e.burst as f64) * 1.7 + s as f64).sin() * 0.04;
                            let dir = (aim + e.att.right() * sp + e.att.up * (sp * 0.6)).norm();
                            shots.push(Bullet { pos: muzzle, vel: dir * 380.0, life: 2.2, friendly: false });
                        }
                    }
                }
                // flying through the hull hurts
                let r = e.kind.hit_radius();
                if alive && (player_pos - e.pos).len() < r * 0.95 {
                    rams += 150.0 * dt;
                }
                for (k, (wp, _, _)) in wings.iter().enumerate() {
                    if (*wp - e.pos).len() < r * 0.95 {
                        hull_hits.push(k);
                    }
                }
                if e.hp < e.max_hp * 0.6 {
                    e.smoke_cd -= dt;
                    if e.smoke_cd <= 0.0 {
                        e.smoke_cd = 0.12;
                        let k = (e.burst % 7) as f64 - 3.0;
                        smokes.push(e.pos + e.att.right() * (k * 6.0) + e.att.fwd * (k * 26.0) + e.att.up * 10.0);
                    }
                }
                continue;
            }
            let ace = e.kind == Kind::Ace;
            // go for the nearest of you and your wingmen, with a bias towards you
            let pd = (player_pos - e.pos).len();
            let mut at_player = true;
            let (mut pp, mut pvel) = (player_pos, player_vel);
            let mut widx = 0;
            let mut best = if alive { pd } else { f64::MAX };
            // raid aces want REAPER and nobody else (you and the others are ignored while he lives)
            let reaper_only = e.hunts_reaper && wings.iter().any(|w| w.2);
            if reaper_only {
                best = f64::MAX;
                at_player = false;
            }
            for (k, (wp, wv, hunter)) in wings.iter().enumerate() {
                if reaper_only && !*hunter {
                    continue;
                }
                // aces would rather duel the guest ace than chase you
                let wd = (*wp - e.pos).len() * if *hunter && ace { 0.5 } else if is_bomber[k] { 0.8 } else { 1.5 };
                if wd < best {
                    best = wd;
                    at_player = false;
                    pp = *wp;
                    pvel = *wv;
                    widx = k;
                }
            }
            let alive = alive || !at_player;
            let to = pp - e.pos;
            let dist = to.len();
            let lead = pp + pvel * (dist / BULLET_SPEED).min(1.5);
            let mut desired = (lead - e.pos).norm();
            if e.evade > 0.0 {
                e.evade -= dt;
                let away = (e.pos - pp).norm();
                desired = (away + UP * 0.25 + e.att.right() * e.evade_dir * 0.8).norm();
            } else if dist < 70.0 && alive {
                e.evade = 1.6;
                e.evade_dir = if rolls[i] > 0.0 { 1.0 } else { -1.0 };
            }
            // squad mates stay with their leader unless a target is close
            if e.squad != 0 && e.evade <= 0.0 && dist > 450.0 {
                if let Some(l) = leaders.iter().find(|l| l.0 == e.squad && l.1 != e.id) {
                    if (l.2 - e.pos).len() > 240.0 {
                        desired = (desired * 0.3 + (l.2 - e.pos).norm() * 0.7).norm();
                    }
                }
            }
            let ahead = e.pos + e.att.fwd * (e.speed * 1.8);
            let floor = (self.terrain.height(ahead.x, ahead.y).max(self.terrain.height(e.pos.x, e.pos.y)) + 55.0).max(45.0);
            if ahead.z < floor || e.pos.z < floor {
                desired = (desired + UP * 1.6).norm();
            }
            let rate = (1.2 + 0.04 * wave) * if ace { 1.3 } else { 1.0 };
            let side = desired.dot(e.att.right());
            e.att.steer_towards(desired, rate * dt);
            let target_bank = (side * 3.0).clamp(-1.1, 1.1);
            let diff = target_bank - e.att.bank();
            e.att.roll(diff.clamp(-2.0 * dt, 2.0 * dt));
            e.att.fix();
            let base = 58.0 + (wave * 3.0).min(25.0) + if ace { 10.0 } else { 0.0 };
            e.speed += (base - e.att.fwd.z * 25.0 - e.speed) * 0.8 * dt;
            e.speed = e.speed.clamp(35.0, 120.0);
            e.pos = e.pos + e.att.fwd * e.speed * dt;

            // gunnery
            e.fire_cd -= dt;
            let cos = e.att.fwd.dot((pp - e.pos).norm());
            if alive && cos > 0.9962 && dist < 480.0 && e.fire_cd <= 0.0 {
                e.fire_cd = 0.11;
                e.burst += 1;
                if e.burst >= 8 {
                    e.burst = 0;
                    e.fire_cd = if ace { 1.0 } else { 1.8 };
                }
                let sp = rolls[i] * 0.03;
                let dir = (e.att.fwd + e.att.right() * sp + e.att.up * (sp * 0.7)).norm();
                shots.push(Bullet { pos: e.pos + e.att.fwd * 6.0, vel: dir * 380.0 + e.att.fwd * e.speed, life: 1.5, friendly: false });
            }
            if alive && dist < 8.0 {
                if at_player {
                    rams += 25.0;
                } else {
                    wing_rams.push(widx);
                }
                e.hp = 0.0;
            }
            if e.hp < e.max_hp * 0.4 {
                e.smoke_cd -= dt;
                if e.smoke_cd <= 0.0 {
                    e.smoke_cd = 0.05;
                    smokes.push(e.pos - e.att.fwd * 4.0);
                }
            }
        }
        self.bullets.extend(shots);
        for p in smokes {
            self.smoke(p, 3.0);
        }
        if rams > 0.0 {
            self.hurt_player(rams);
        }
        for k in wing_rams {
            if let Some(w) = self.wingmen.get_mut(k) {
                w.hp -= 25.0;
            }
        }
        for k in hull_hits {
            if let Some(w) = self.wingmen.get_mut(k) {
                w.hp -= 60.0 * dt;
            }
        }
        self.reap();
    }

    // -------------------------------------------------------------- wingmen

    /// Put wingman number `n` (0-based) in formation just behind and beside you.
    pub fn spawn_wingman(&mut self, n: usize) {
        let side = if n % 2 == 0 { -1.0 } else { 1.0 };
        let rank = (n / 2 + 1) as f64;
        let a = &self.player.att;
        let pos = self.player.pos + a.right() * (side * 24.0 * rank) + a.fwd * (22.0 * rank) + a.up * 3.0;
        let id = self.next_id;
        self.next_id += 1;
        self.wingmen.push(Wingman {
            id,
            name: CALLSIGNS[n % 3],
            pos,
            att: *a,
            speed: self.player.speed,
            hp: 70.0 * self.hp_mult,
            max_hp: 70.0 * self.hp_mult,
            target: None,
            role: WingRole::Fighter,
            bombs: 0,
            gtarget: None,
            order: BaseOrder::DrawFire,
            bt_t: BASE_TREE_PERIOD,
            bt_rolls: 0,
            raid_to: None,
            raid_t: 0.0,
            egress: 0.0,
            bomb_cd: 0.0,
            retarget: 0.0,
            fire_cd: 0.5 * n as f64,
            burst: 0,
            smoke_cd: 0.0,
            slot: n as f64,
            dropping: false,
            done: false,
        });
    }

    /// The close-air-support wingman (callsign HOG), arriving from behind you.
    pub fn spawn_cas(&mut self) {
        self.spawn_wingman(0);
        let w = self.wingmen.last_mut().unwrap();
        w.name = "HOG";
        w.role = WingRole::Cas;
        w.hp = 90.0 * self.hp_mult;
        w.max_hp = 90.0 * self.hp_mult;
        w.bombs = 6;
        w.slot = 2.0;
        self.radio("HOG - CAS ON STATION", 2.5);
    }

    pub fn cas(&self) -> Option<&Wingman> {
        self.wingmen.iter().find(|w| w.role == WingRole::Cas)
    }

    /// Make sure HOG is flying once the world says so.
    /// The guest ace flies with you every wave (and comes back at the next wave start if lost).
    pub(super) fn ensure_guest(&mut self) {
        if !self.world.guest_ace || self.wingmen.iter().any(|w| w.role == WingRole::Hunter) {
            return;
        }
        self.spawn_wingman(1);
        let w = self.wingmen.last_mut().unwrap();
        w.name = "REAPER";
        w.role = WingRole::Hunter;
        w.hp = 160.0 * self.hp_mult;
        w.max_hp = w.hp;
        w.slot = 6.0;
        self.radio("REAPER - GUEST ACE ON STATION", 3.0);
    }

    /// Is Support: Railgun on offer this wave?
    pub fn railgun_wave(&self) -> bool {
        self.world.railgun.0 != 0 && self.wave == self.world.railgun.0
    }

    /// The support call: press to call the railgun, it charges, then one shot hits the Sky Ship.
    fn update_support(&mut self, dt: f64, pressed: bool) {
        self.support_cd = (self.support_cd - dt).max(0.0);
        if let Some(b) = &mut self.beam {
            b.2 -= dt;
        }
        if self.beam.is_some_and(|b| b.2 <= 0.0) {
            self.beam = None;
        }
        if self.is_dead() || !self.railgun_wave() {
            self.support_charge = 0.0;
            return;
        }
        let (_, cooldown, damage) = self.world.railgun;
        if pressed && self.support_charge <= 0.0 {
            if self.support_cd > 0.0 {
                self.say(format!("RAILGUN RECHARGING - {:.0}s", self.support_cd.ceil()), 1.5);
            } else if !self.enemies.iter().any(|e| e.kind == Kind::SkyShip) {
                self.say("RAILGUN - NO TARGET", 1.5);
            } else {
                self.support_charge = RAILGUN_CHARGE;
                self.support_cd = cooldown;
                self.say("SUPPORT: RAILGUN - CHARGING", RAILGUN_CHARGE);
            }
        }
        if self.support_charge > 0.0 {
            self.support_charge -= dt;
            if self.support_charge <= 0.0 {
                self.support_charge = 0.0;
                let Some(i) = self.enemies.iter().position(|e| e.kind == Kind::SkyShip) else {
                    // it died while the gun was charging: the call is refunded
                    self.support_cd = 0.0;
                    return;
                };
                let to = self.enemies[i].pos;
                let from = self.player.pos + self.player.att.right() * 45.0 - UP * 8.0;
                self.enemies[i].hp -= damage;
                self.beam = Some((from, to, 0.8));
                self.sfx(super::sound::Sfx::Railgun);
                for k in 0..3 {
                    let o = Vec3::new((k as f64 - 1.0) * 30.0, 0.0, (k % 2) as f64 * 14.0 - 7.0);
                    self.boom(to + o, 34.0);
                }
                self.say(format!("RAILGUN HIT - {:.0} DAMAGE", damage), 2.0);
                self.reap();
            }
        }
    }

    /// This wave's enemy squads: tight groups spawned on their own bearings around you.
    pub(super) fn spawn_enemy_squads(&mut self) {
        let specs: Vec<(u32, u32, u32)> = self.world.enemy_squads.iter().filter(|s| s.0 == self.wave).copied().collect();
        let p = self.player.pos;
        for (_, squads, size) in specs {
            for s in 0..squads {
                let bearing = (s as f64 + self.rnd() * 0.5) / squads.max(1) as f64 * std::f64::consts::TAU;
                let dist = 750.0 + self.rnd() * 200.0;
                let centre = Vec3::new(p.x + bearing.sin() * dist, p.y + bearing.cos() * dist, 0.0);
                let floor = self.terrain.height(centre.x, centre.y) + 70.0;
                let z = (p.z + (self.rnd() - 0.5) * 100.0).clamp(floor.max(110.0), 420.0f64.max(floor));
                for k in 0..size {
                    // a loose line abreast, 30 m apart
                    let off = (k as f64 - (size as f64 - 1.0) / 2.0) * 30.0;
                    let pos = Vec3::new(centre.x + bearing.cos() * off, centre.y - bearing.sin() * off, z + (k % 2) as f64 * 8.0);
                    let i = self.spawn_enemy_at(Kind::Bandit, pos, p);
                    self.enemies[i].squad = (s + 1) as u8;
                }
            }
        }
    }

    /// The boss wave: the Sky Ship comes in high, well away from you.
    pub(super) fn spawn_sky_ship(&mut self) {
        if self.world.sky_ship == 0 || self.wave != self.world.sky_ship {
            return;
        }
        let p = self.player.pos;
        let bearing = self.rnd() * std::f64::consts::TAU;
        let (x, y) = (p.x + bearing.sin() * 1500.0, p.y + bearing.cos() * 1500.0);
        let z = (self.terrain.height(x, y) + 230.0).clamp(330.0, 520.0);
        let i = self.spawn_enemy_at(Kind::SkyShip, Vec3::new(x, y, z), p);
        // level, not tilted toward you: the hull stays flat
        self.enemies[i].att = Attitude::level((p.x - x).atan2(p.y - y) + 1.2);
        self.radio("SKY SHIP INBOUND - DESTROY IT", 4.0);
    }

    /// The raid wave: REAPER breaks into the enemy rear, two aces are sent to kill only him, and one
    /// ordinary ace comes at you.
    pub(super) fn start_raid(&mut self) {
        if self.world.reaper_raid == 0 || self.wave != self.world.reaper_raid {
            return;
        }
        let p = self.player.pos;
        let c = if self.enemies.is_empty() {
            p + self.player.att.fwd * 800.0
        } else {
            let sum = self.enemies.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, e| a + e.pos);
            sum * (1.0 / self.enemies.len() as f64)
        };
        let flat = Vec3::new(c.x - p.x, c.y - p.y, 0.0);
        let away = if flat.len() < 1.0 { self.player.att.fwd } else { flat.norm() };
        let (rx, ry) = (c.x + away.x * 450.0, c.y + away.y * 450.0);
        let rear = Vec3::new(rx, ry, (self.terrain.height(rx, ry) + 190.0).clamp(150.0, 400.0));
        let Some(reaper) = self.wingmen.iter_mut().find(|w| w.role == WingRole::Hunter) else { return };
        reaper.raid_to = Some(rear);
        reaper.raid_t = 40.0;
        let from = reaper.pos;
        let side = Vec3::new(-away.y, away.x, 0.0);
        for k in 0..2 {
            let off = side * (if k == 0 { -140.0 } else { 140.0 }) + away * 60.0 * k as f64;
            let i = self.spawn_enemy_at(Kind::Ace, rear + off + Vec3::new(0.0, 0.0, 30.0 * k as f64), from);
            self.enemies[i].hunts_reaper = true;
        }
        self.spawn_enemy(Kind::Ace);
        self.radio("REAPER - BREAKING INTO THE ENEMY REAR", 3.5);
    }

    pub(super) fn ensure_cas(&mut self) {
        let wf = self.world.cas_wing_from;
        if wf > 0 && self.wave >= wf && !self.wingmen.iter().any(|w| w.name == "BOAR") {
            self.spawn_cas();
            let b = self.wingmen.last_mut().unwrap();
            b.name = "BOAR";
            b.slot = 3.0;
            self.radio("BOAR - CAS WINGMAN", 2.5);
        }
        let from = self.world.cas_from;
        if from > 0 && self.wave >= from && !self.wingmen.iter().any(|w| w.name == "HOG") {
            self.spawn_cas();
        }
        let tf = self.world.cas_third_from;
        if tf > 0 && self.wave >= tf && !self.wingmen.iter().any(|w| w.name == "RAM") {
            self.spawn_cas();
            let b = self.wingmen.last_mut().unwrap();
            b.name = "RAM";
            b.slot = 8.0;
            self.radio("RAM - THIRD CAS WINGMAN", 2.5);
        }
    }

    fn spawn_escort_plane(&mut self, role: WingRole, name: &'static str, hp: f64, slot: f64, pos: Vec3, dir: Vec3) {
        self.spawn_wingman(0);
        let m = self.hp_mult;
        let w = self.wingmen.last_mut().unwrap();
        w.name = name;
        w.role = role;
        w.hp = hp * m;
        w.max_hp = hp * m;
        w.slot = slot;
        w.pos = pos;
        w.att = Attitude::level(dir.x.atan2(dir.y));
        w.speed = 46.0;
        if role == WingRole::Bomber {
            w.bombs = 6;
        }
    }

    /// The escort wave: a cohort of bombers and their guard squads set out for the far base.
    pub(super) fn start_escort(&mut self) {
        let (wave, nb, win, ng) = self.world.escort;
        if wave == 0 || self.wave != wave {
            return;
        }
        let p = self.player.pos;
        let objs: Vec<Vec3> = self.ground.iter().filter(|g| !g.friendly && g.alive && g.kind.objective()).map(|g| g.pos).collect();
        let hub = if objs.is_empty() {
            let f = self.player.att.fwd;
            Vec3::new(p.x + f.x * 1600.0, p.y + f.y * 1600.0, 0.0)
        } else {
            objs.iter().fold(Vec3::new(0.0, 0.0, 0.0), |a, o| a + *o) * (1.0 / objs.len() as f64)
        };
        let aim = Vec3::new(hub.x, hub.y, self.terrain.height(hub.x, hub.y));
        let flat = Vec3::new(aim.x - p.x, aim.y - p.y, 0.0);
        let dir = if flat.len() < 1.0 { Vec3::new(self.player.att.fwd.x, self.player.att.fwd.y, 0.0).norm() } else { flat.norm() };
        let (sx, sy) = (p.x - dir.x * 120.0, p.y - dir.y * 120.0);
        let z = p.z.max(self.terrain.height(sx, sy) + 220.0).max(200.0);
        let cp = Vec3::new(sx, sy, z);
        let right = Vec3::new(dir.y, -dir.x, 0.0);
        for k in 0..nb as usize {
            let row = ((k + 1) / 2) as f64;
            let side = if k == 0 { 0.0 } else if k % 2 == 1 { -1.0 } else { 1.0 };
            let pos = cp - dir * (row * 46.0) + right * (side * row * 42.0);
            self.spawn_escort_plane(WingRole::Bomber, BOMBERS[k], 180.0, k as f64, pos, dir);
        }
        for s in 0..ng as usize {
            for m in 0..3 {
                let slot = (s * 3 + m) as f64;
                let a = slot * std::f64::consts::TAU / 18.0;
                let pos = cp + Vec3::new(a.sin() * 110.0, a.cos() * 110.0, (m as f64 - 1.0) * 25.0);
                self.spawn_escort_plane(WingRole::Guard, GUARDS[s][m], 70.0, slot, pos, dir);
            }
        }
        self.convoy = Some((cp, dir));
        self.escort_aim = Some(aim);
        self.delivered = 0;
        self.reinforce_t = 0.0;
        self.end_t = 0.0;
        // the opening assault: squads close in from every direction at once
        let n = self.world.assault;
        for s in 0..n {
            let bearing = (s as f64 + self.rnd() * 0.8) / n.max(1) as f64 * std::f64::consts::TAU;
            let dist = 700.0 + self.rnd() * 300.0;
            let c = cp + Vec3::new(bearing.sin() * dist, bearing.cos() * dist, 0.0);
            let z = (cp.z + (self.rnd() - 0.5) * 140.0).max(self.terrain.height(c.x, c.y) + 70.0).max(110.0);
            let id = self.next_squad;
            self.next_squad = if self.next_squad >= 250 { 20 } else { self.next_squad + 1 };
            for k in 0..3 {
                let off = (k as f64 - 1.0) * 30.0;
                let pos = Vec3::new(c.x + bearing.cos() * off, c.y - bearing.sin() * off, z + (k % 2) as f64 * 8.0);
                let i = self.spawn_enemy_at(Kind::Bandit, pos, cp);
                self.enemies[i].squad = id;
            }
        }
        self.radio(format!("ESCORT {nb} BOMBERS - {win} MUST DROP"), 4.0);
    }

    /// Enemy squads (and maybe an ace) fly in at the convoy from the base side.
    fn send_reinforcements(&mut self) {
        let (_, squads, extra_chance, extra, ace_chance) = self.world.reinforce;
        let mut n = squads;
        if self.rnd() < extra_chance {
            n += extra;
        }
        let ace = self.rnd() < ace_chance;
        let room = ESCORT_ENEMY_CAP.saturating_sub(self.enemies.len());
        let n = n.min((room / 3) as u32);
        let (cp, cd) = self.convoy.unwrap_or((self.player.pos, self.player.att.fwd));
        let right = Vec3::new(cd.y, -cd.x, 0.0);
        for _ in 0..n {
            let lateral = (self.rnd() - 0.5) * 900.0;
            let dist = 750.0 + self.rnd() * 150.0;
            let c = cp + cd * dist + right * lateral;
            let z = (cp.z + (self.rnd() - 0.5) * 120.0).max(self.terrain.height(c.x, c.y) + 70.0).max(110.0);
            let id = self.next_squad;
            self.next_squad = if self.next_squad >= 250 { 20 } else { self.next_squad + 1 };
            for k in 0..3 {
                let off = (k as f64 - 1.0) * 30.0;
                let pos = Vec3::new(c.x + right.x * off, c.y + right.y * off, z + (k % 2) as f64 * 8.0);
                let i = self.spawn_enemy_at(Kind::Bandit, pos, cp);
                self.enemies[i].squad = id;
            }
        }
        if n > 0 {
            self.sfx(super::sound::Sfx::Inbound);
        }
        if ace && room > 0 {
            self.sfx(super::sound::Sfx::Ace);
            let lateral = (self.rnd() - 0.5) * 700.0;
            let c = cp + cd * 800.0 + right * lateral;
            let z = (cp.z + 20.0).max(self.terrain.height(c.x, c.y) + 70.0);
            self.spawn_enemy_at(Kind::Ace, Vec3::new(c.x, c.y, z), cp);
        }
        if n > 0 || ace {
            let msg = match (n, ace) {
                (0, _) => "ENEMY ACE INBOUND".to_string(),
                (_, true) => format!("{n} ENEMY SQUADS + ACE INBOUND"),
                _ => format!("{n} ENEMY SQUADS INBOUND"),
            };
            self.radio(msg, 2.0);
        }
    }

    /// Escort rules: reinforcements every period; won when enough bombers have dropped, lost when too few could.
    pub(super) fn update_escort(&mut self, dt: f64) {
        let (wave, _, win, _) = self.world.escort;
        if wave == 0 || self.wave != wave || self.phase != Phase::Fighting {
            return;
        }
        // cosmetic explosions all around the cohort (visual only: they hurt nobody)
        self.ambient_t -= dt;
        if self.ambient_t <= 0.0 && self.fx.len() < 1500 {
            self.ambient_t = 0.12 + self.rnd() * 0.3;
            let (cp, _) = self.convoy.unwrap_or((self.player.pos, self.player.att.fwd));
            let a = self.rnd() * std::f64::consts::TAU;
            let r = 150.0 + self.rnd() * 850.0;
            let (x, y) = (cp.x + a.sin() * r, cp.y + a.cos() * r);
            let z = (cp.z + (self.rnd() - 0.5) * 320.0).max(self.terrain.height(x, y) + 15.0);
            let size = 8.0 + self.rnd() * 22.0;
            self.boom(Vec3::new(x, y, z), size);
        }
        self.reinforce_t -= dt;
        if self.reinforce_t <= 0.0 {
            self.reinforce_t += self.world.reinforce.0.max(1.0);
            self.send_reinforcements();
        }
        let enroute = self.wingmen.iter().filter(|w| w.role == WingRole::Bomber && !w.done).count() as u32;
        if self.delivered >= win && enroute == 0 {
            let total = self.world.escort.1;
            self.score += 1500 * (self.delivered - win + 1) + if self.delivered >= total { 3000 } else { 0 };
            self.phase = Phase::Victory;
            self.sfx(super::sound::Sfx::Win);
            self.end_t = 0.0;
            self.radio(format!("MISSION COMPLETE - {} BOMBERS DELIVERED", self.delivered), 99.0);
        } else if self.delivered + enroute < win {
            self.phase = Phase::Defeat;
            self.sfx(super::sound::Sfx::Lose);
            self.end_t = 0.0;
            self.radio("MISSION FAILED - THE BOMBERS ARE LOST", 99.0);
        }
    }

    /// Bring every squad whose wave has come up to strength.
    pub(super) fn ensure_squad(&mut self) {
        let mut joined: Option<&str> = None;
        for (k, from) in self.world.squads.clone().into_iter().enumerate().take(SQUADS.len()) {
            if from == 0 || self.wave < from {
                continue;
            }
            for (i, name) in SQUADS[k].iter().enumerate() {
                if !self.wingmen.iter().any(|w| w.name == *name) {
                    self.spawn_wingman(3 + 3 * k + i);
                    self.wingmen.last_mut().unwrap().name = name;
                    joined = Some(SQUADS[k][0]);
                }
            }
        }
        if let Some(n) = joined {
            self.radio(format!("{n} SQUAD JOINS"), 2.5);
        }
    }

    /// Fighters you can have flying at once.
    pub fn fighter_slots(&self) -> u32 {
        self.world.wingmen + 3 * self.world.squads.iter().filter(|&&f| f > 0 && self.wave >= f).count() as u32
    }

    /// Everyone gets tougher once the boost wave arrives (once per run).
    pub(super) fn apply_boost(&mut self) {
        let w = &self.world;
        if w.boost_from == 0 || self.wave < w.boost_from || self.hp_mult > 1.0 {
            return;
        }
        let m = w.boost_mult;
        self.hp_mult = m;
        self.player.hp *= m;
        for w in &mut self.wingmen {
            w.hp *= m;
            w.max_hp *= m;
        }
        self.say(format!("+{:.0}% MAX HP - ALL AIRCRAFT", (m - 1.0) * 100.0), 3.0);
    }

    fn update_wingmen(&mut self, dt: f64) {
        // escort mission: the convoy's lead point flies on toward the base, following the terrain
        if let Some((cp, cd)) = self.convoy {
            let mut np = cp + cd * 46.0 * dt;
            let ahead = np + cd * 200.0;
            let tz = (self.terrain.height(np.x, np.y).max(self.terrain.height(ahead.x, ahead.y)) + 210.0).max(200.0);
            np.z += (tz - np.z) * (dt * 0.8).min(1.0);
            self.convoy = Some((np, cd));
        }
        let convoy = self.convoy;
        let aim = self.escort_aim;
        let now = self.time;
        let mut delivered_now: Vec<&'static str> = vec![];
        let player = self.player.clone();
        let foes: Vec<(u32, Vec3, Vec3, bool)> = self.enemies.iter().map(|e| (e.id, e.pos, e.att.fwd * e.speed, e.kind == Kind::Ace)).collect();
        let boss_ids: Vec<u32> = self.enemies.iter().filter(|e| e.kind == Kind::SkyShip).map(|e| e.id).collect();
        let ship: Option<(Vec3, f64)> = self.enemies.iter().find(|e| e.kind == Kind::SkyShip).map(|e| (e.pos, e.kind.hit_radius()));
        let mut jitter: Vec<f64> = vec![];
        let mut dice: Vec<f64> = vec![];
        for k in 0..self.wingmen.len() {
            jitter.push(self.rnd() - 0.5);
            // only REAPER rolls dice, so worlds without him keep their random stream exactly as it was
            dice.push(if self.wingmen[k].role == WingRole::Hunter { self.rnd() } else { 1.0 });
        }
        // only the enemy's ground objects are targets (your own tanks and guns are not)
        let ground: Vec<(u32, super::ground::GroundKind, Vec3)> =
            self.ground.iter().filter(|g| g.alive && !g.friendly).map(|g| (g.id, g.kind, g.centre())).collect();
        let terrain = self.terrain;
        let mut new_bombs: Vec<super::ground::Bomb> = vec![];
        let mut shots = vec![];
        let mut smokes = vec![];
        for (i, w) in self.wingmen.iter_mut().enumerate() {
            // pick (and now and then re-pick) the closest bandit
            w.retarget -= dt;
            if w.retarget <= 0.0 || w.target.is_some_and(|t| !foes.iter().any(|f| f.0 == t)) {
                w.retarget = 1.5;
                let hunter = w.role == WingRole::Hunter;
                let aces_up = foes.iter().any(|f| f.3);
                w.target = if hunter && !aces_up {
                    // no enemy ace: pick off the loneliest bandit, the one with the fewest friends close by
                    let cost = |f: &(u32, Vec3, Vec3, bool)| {
                        let isolation = foes.iter().filter(|o| o.0 != f.0).map(|o| (o.1 - f.1).len()).fold(600.0, f64::min);
                        (f.1 - w.pos).len() - 1.2 * isolation
                    };
                    // the boss only draws him when nothing else is left
                    let small = foes.iter().filter(|f| !boss_ids.contains(&f.0)).min_by(|a, b| cost(a).total_cmp(&cost(b))).map(|f| f.0);
                    small.or_else(|| foes.iter().min_by(|a, b| cost(a).total_cmp(&cost(b))).map(|f| f.0))
                } else {
                    foes.iter().filter(|f| !hunter || f.3).filter(|f| w.role != WingRole::Guard || convoy.map_or(true, |c| (f.1 - c.0).len() < 900.0)).min_by(|a, b| (a.1 - w.pos).len().total_cmp(&(b.1 - w.pos).len())).map(|f| f.0)
                };
            }
            // REAPER's base tree: with no enemy planes up it re-rolls every few seconds between drawing the
            // base's fire and attacking it; any plane showing up resets it
            if w.role == WingRole::Hunter {
                if !foes.is_empty() {
                    w.order = BaseOrder::DrawFire;
                    w.bt_t = BASE_TREE_PERIOD;
                    w.bt_rolls = 0;
                } else {
                    w.bt_t -= dt;
                    if w.bt_t <= 0.0 {
                        w.bt_t += BASE_TREE_PERIOD;
                        w.bt_rolls += 1;
                        w.order = if dice[i] < base_attack_chance(w.bt_rolls) { BaseOrder::Attack } else { BaseOrder::DrawFire };
                    }
                }
                // the raid: fly into the enemy rear first
                w.raid_t -= dt;
                if w.raid_to.is_some_and(|t| (t - w.pos).len() < 180.0 || w.raid_t <= 0.0) {
                    w.raid_to = None;
                }
            }
            // with no enemy plane left, regular fighters go after the base too (guns only)
            let strafing = w.role == WingRole::Cas
                || (w.role == WingRole::Fighter && w.target.is_none() && foes.is_empty() && !ground.is_empty())
                || (w.role == WingRole::Hunter && w.raid_to.is_none() && w.target.is_none() && foes.is_empty() && w.order == BaseOrder::Attack && !ground.is_empty());
            let tgt = w.target.and_then(|t| foes.iter().find(|f| f.0 == t)).filter(|f| w.role != WingRole::Guard || convoy.map_or(true, |c| (f.1 - c.0).len() < 750.0));
            let n = (w.slot as usize) / 2 + 1;
            let side = if (w.slot as usize) % 2 == 0 { -1.0 } else { 1.0 };
            let slot_pos = player.pos + player.att.right() * (side * 24.0 * n as f64) + player.att.fwd * (22.0 * n as f64) + player.att.up * 3.0;
            // what this plane wants to steer at, and what (if anything) it is shooting at
            let mut fire_at: Option<(Vec3, f64, f64)> = None; // (point, max range, cone cos)
            let (desired, rate, speed_goal) = if w.role == WingRole::Bomber {
                // heavy bombers hold their place in the convoy's V and unload over the base
                let (cp, cd) = convoy.unwrap_or((w.pos, w.att.fwd));
                let right = Vec3::new(cd.y, -cd.x, 0.0).norm();
                let k = w.slot as usize;
                let row = ((k + 1) / 2) as f64;
                let side = if k == 0 { 0.0 } else if k % 2 == 1 { -1.0 } else { 1.0 };
                // the V closes up for the bomb run
                let tight = aim.map_or(1.0, |a| (((cp.x - a.x).hypot(cp.y - a.y) - 150.0) / 450.0).clamp(0.35, 1.0));
                let slot_pos = cp - cd * (row * 46.0) + right * (side * row * 42.0 * tight);
                if w.done {
                    let away = aim.map_or(cd, |a| Vec3::new(w.pos.x - a.x, w.pos.y - a.y, 0.0).norm());
                    ((away + UP * 0.12).norm(), 0.8, 92.0)
                } else {
                    if let Some(a) = aim {
                        w.bomb_cd -= dt;
                        let off = a + right * (side * row * 42.0 * tight * 0.4);
                        if w.bombs > 0 && w.bomb_cd <= 0.0 {
                            let v = super::ground::bomb_velocity(w.att.fwd, w.speed);
                            let over = super::ground::ballistic_impact(&terrain, w.pos, v).is_some_and(|h| (h - off).len() < 100.0);
                            if w.dropping || over {
                                w.dropping = true;
                                w.bombs -= 1;
                                w.bomb_cd = 0.25;
                                new_bombs.push(super::ground::Bomb { pos: w.pos - w.att.up * 3.0, vel: v });
                                if w.bombs == 0 {
                                    w.done = true;
                                    delivered_now.push(w.name);
                                }
                            }
                        }
                    }
                    let d = (slot_pos - w.pos).len();
                    let behind = (slot_pos - w.pos).dot(cd);
                    let want = if w.dropping || d <= 14.0 { cd } else { (slot_pos + cd * 30.0 - w.pos).norm() };
                    (want, 0.9, (46.0 + behind * 0.5).clamp(38.0, 95.0))
                }
            } else if let Some(to) = w.raid_to {
                // through the enemy lines, guns blazing at whatever crosses the nose
                fire_at = foes.iter().min_by(|a, b| (a.1 - w.pos).len().total_cmp(&(b.1 - w.pos).len())).map(|f| (f.1, 420.0, 0.996));
                ((to - w.pos).norm(), 2.0, 118.0)
            } else if strafing {
                use super::ground::GroundKind as K;
                w.retarget -= 0.0;
                if w.gtarget.is_some_and(|t| !ground.iter().any(|x| x.0 == t)) {
                    w.gtarget = None;
                }
                if w.gtarget.is_none() {
                    // objectives first, then guns, then vehicles, then whatever is nearest
                    w.gtarget = ground
                        .iter()
                        .min_by(|a, b| {
                            let cost = |x: &(u32, K, Vec3)| {
                                (x.2 - w.pos).len()
                                    - match x.1 {
                                        K::Radar | K::Fuel => 900.0,
                                        K::AaGun => 500.0,
                                        K::Tank => 250.0,
                                        _ => 0.0,
                                    }
                            };
                            cost(a).total_cmp(&cost(b))
                        })
                        .map(|x| x.0);
                }
                w.egress -= dt;
                w.bomb_cd -= dt;
                match w.gtarget.and_then(|t| ground.iter().find(|x| x.0 == t)) {
                    Some((_, _, tp)) if w.egress <= 0.0 => {
                        let flat = Vec3::new(tp.x - w.pos.x, tp.y - w.pos.y, 0.0).len();
                        // bomb when the predicted impact is on the target
                        if w.bombs > 0 && w.bomb_cd <= 0.0 && flat < 600.0 {
                            let v = super::ground::bomb_velocity(w.att.fwd, w.speed);
                            if let Some(hit) = super::ground::ballistic_impact(&terrain, w.pos, v) {
                                if (hit - *tp).len() < 26.0 {
                                    w.bombs -= 1;
                                    w.bomb_cd = 1.0;
                                    new_bombs.push(super::ground::Bomb { pos: w.pos - w.att.up * 2.0, vel: v });
                                }
                            }
                        }
                        fire_at = Some((*tp, 380.0, 0.9975));
                        if flat < 70.0 || (w.pos.z < tp.z + 22.0 && flat < 160.0) {
                            w.egress = 3.0;
                        }
                        // start the dive from a distance: aim a little high so the nose comes down late
                        ((*tp - w.pos).norm(), 1.3, 85.0)
                    }
                    Some(_) => {
                        // pulling off the target: climb away
                        ((w.att.fwd + UP * 0.55).norm(), 1.4, 95.0)
                    }
                    None => {
                        let d = (slot_pos - w.pos).len();
                        let behind = (slot_pos - w.pos).dot(w.att.fwd);
                        let want = if d > 12.0 { (slot_pos + player.att.fwd * 30.0 - w.pos).norm() } else { player.att.fwd };
                        (want, 1.4, (player.speed + behind * 0.6).clamp(40.0, 120.0))
                    }
                }
            } else {
                match tgt {
                    Some((_, tp, tv, _)) => {
                        let d = (*tp - w.pos).len();
                        let lead = *tp + *tv * (d / BULLET_SPEED).min(1.2);
                        let mut want = (lead - w.pos).norm();
                        if d < 45.0 {
                            // too close: break away rather than ram
                            want = (w.pos - *tp + w.att.right() * 30.0 + UP * 10.0).norm();
                        }
                        fire_at = Some((*tp, 420.0, if w.role == WingRole::Hunter { 0.996 } else { 0.9965 }));
                        if w.role == WingRole::Hunter {
                            (want, 2.2, 98.0)
                        } else {
                            (want, 1.6, 82.0)
                        }
                    }
                    None if w.role == WingRole::Guard => {
                        // nobody near the cohort: weave a loose ring around it
                        let (cp, _) = convoy.unwrap_or((player.pos, player.att.fwd));
                        let a = w.slot * std::f64::consts::TAU / 18.0 + now * 0.25;
                        let r = 110.0 + (w.slot as usize % 3) as f64 * 30.0;
                        let spot = cp + Vec3::new(a.sin() * r, a.cos() * r, ((w.slot as usize % 3) as f64 - 1.0) * 25.0);
                        ((spot - w.pos).norm(), 1.6, (62.0 + (spot - w.pos).len() * 0.25).clamp(45.0, 110.0))
                    }
                    None => {
                        // nobody to fight: if there is a base, circle it and draw its fire; else hold formation
                        let base = ground.iter().filter(|x| x.1.objective()).min_by(|a, b| (a.2 - w.pos).len().total_cmp(&(b.2 - w.pos).len()));
                        match base {
                            Some((_, _, c)) if (*c - player.pos).len() < 1800.0 => {
                                let r = Vec3::new(w.pos.x - c.x, w.pos.y - c.y, 0.0).norm();
                                let spot = Vec3::new(c.x, c.y, c.z + 150.0) + r.rotate(UP, -0.6) * 430.0;
                                ((spot - w.pos).norm(), 1.3, 85.0)
                            }
                            _ => {
                                let d = (slot_pos - w.pos).len();
                                // fly the formation point; match speed, speed up when well behind it
                                let behind = (slot_pos - w.pos).dot(w.att.fwd);
                                let want = if d > 12.0 { (slot_pos + player.att.fwd * 30.0 - w.pos).norm() } else { player.att.fwd };
                                (want, 1.4, (player.speed + behind * 0.6).clamp(40.0, 120.0))
                            }
                        }
                    }
                }
            };
            // nobody flies into the Sky Ship's hull
            let desired = match ship {
                Some((c, r)) if (c - w.pos).len() < r + 70.0 => ((w.pos - c).norm() + UP * 0.35).norm(),
                _ => desired,
            };
            let mut desired = desired;
            let ahead = w.pos + w.att.fwd * (w.speed * 1.8);
            let margin = if strafing && w.egress <= 0.0 { 14.0 } else { 50.0 };
            let floor = (terrain.height(ahead.x, ahead.y).max(terrain.height(w.pos.x, w.pos.y)) + margin).max(if margin < 20.0 { 0.0 } else { 40.0 });
            if ahead.z < floor || w.pos.z < floor {
                desired = (desired + UP * 1.6).norm();
            }
            // keep clear of the player's plane
            let from_you = w.pos - player.pos;
            if from_you.len() < 20.0 {
                desired = (desired + from_you.norm() * 1.2).norm();
            }
            let side_f = desired.dot(w.att.right());
            w.att.steer_towards(desired, rate * dt);
            let diff = (side_f * 3.0).clamp(-1.1, 1.1) - w.att.bank();
            w.att.roll(diff.clamp(-2.0 * dt, 2.0 * dt));
            w.att.fix();
            w.speed += (speed_goal - w.att.fwd.z * 25.0 - w.speed) * 0.9 * dt;
            w.speed = w.speed.clamp(35.0, 125.0);
            w.pos = w.pos + w.att.fwd * w.speed * dt;

            w.fire_cd -= dt;
            if let Some((tp, range, cone)) = fire_at {
                let d = (tp - w.pos).len();
                if w.att.fwd.dot((tp - w.pos).norm()) > cone && d < range && w.fire_cd <= 0.0 {
                    let hunter = w.role == WingRole::Hunter;
                    w.fire_cd = if hunter { 0.07 } else { 0.12 };
                    w.burst += 1;
                    if w.burst >= if hunter { 16 } else { 10 } {
                        w.burst = 0;
                        w.fire_cd = if hunter { 0.7 } else { 1.4 };
                    }
                    let sp = jitter[i] * if hunter { 0.01 } else { 0.02 };
                    let dir = (w.att.fwd + w.att.right() * sp + w.att.up * sp).norm();
                    shots.push(Bullet { pos: w.pos + w.att.fwd * 6.0, vel: dir * BULLET_SPEED + w.att.fwd * w.speed, life: 1.2, friendly: true });
                }
            }
            if w.hp < w.max_hp * 0.4 {
                w.smoke_cd -= dt;
                if w.smoke_cd <= 0.0 {
                    w.smoke_cd = 0.06;
                    smokes.push(w.pos - w.att.fwd * 4.0);
                }
            }
            if w.pos.z < terrain.height(w.pos.x, w.pos.y) + 1.0 {
                w.hp = 0.0;
            }
        }
        self.bullets.extend(shots);
        self.bombs.extend(new_bombs);
        for p in smokes {
            self.smoke(p, 3.0);
        }
        for name in delivered_now {
            self.delivered += 1;
            let win = self.world.escort.2;
            self.radio(format!("{name} BOMBS AWAY - {}/{win}", self.delivered), 2.5);
            self.sfx(super::sound::Sfx::BombsAway);
        }
    }

    fn reap(&mut self) {
        let mut dead = vec![];
        self.enemies.retain(|e| {
            if e.hp <= 0.0 {
                dead.push((e.pos, e.kind));
                false
            } else {
                true
            }
        });
        for (p, k) in dead {
            if k == Kind::SkyShip {
                // a chain of blasts down the whole hull
                for n in 0..9 {
                    let o = Vec3::new((n as f64 - 4.0) * 22.0 * ((n % 3) as f64 - 1.0).signum().max(0.6), (n as f64 - 4.0) * 24.0, (n % 3) as f64 * 6.0 - 6.0);
                    self.boom(p + o, 40.0);
                }
                self.boom(p, 90.0);
                self.score += 5000 * self.wave.max(1);
                self.missiles_left = MAX_MISSILES;
                self.say("SKY SHIP DESTROYED", 4.0);
                continue;
            }
            self.boom(p, if k == Kind::Ace { 18.0 } else { 12.0 });
            self.score += if k == Kind::Ace { 300 } else { 100 } * self.wave.max(1);
            if k == Kind::Ace && self.missiles_left < MAX_MISSILES {
                self.missiles_left += 1;
            }
            if !self.is_dead() {
                self.say(if k == Kind::Ace { "ACE DOWN" } else { "SPLASH ONE" }, 1.2);
            }
        }
        let mut lost: Vec<(Vec3, &'static str)> = vec![];
        self.wingmen.retain(|w| {
            if w.hp <= 0.0 {
                lost.push((w.pos, w.name));
                false
            } else {
                true
            }
        });
        for (p, name) in lost {
            self.boom(p, 12.0);
            self.sfx(if BOMBERS.contains(&name) { super::sound::Sfx::BomberLost } else { super::sound::Sfx::Lost });
            if !self.is_dead() {
                self.radio(format!("{name} DOWN"), 2.0);
            }
        }
        if let Some((id, _)) = self.lock {
            if !self.enemies.iter().any(|e| e.id == id) && !self.ground.iter().any(|x| x.id == id && x.alive) {
                self.lock = None;
            }
        }
    }

    // ------------------------------------------------------------ projectiles

    fn update_bullets(&mut self, dt: f64) {
        let mut bullets = std::mem::take(&mut self.bullets);
        let mut hurt = 0.0;
        let mut sparks: Vec<Vec3> = vec![];
        let alive = !self.is_dead();
        let pp = self.player.pos;
        let mut wing_hits: Vec<(Vec3, f64)> = self.wingmen.iter().map(|w| (w.pos, 0.0)).collect();
        bullets.retain_mut(|b| {
            let prev = b.pos;
            b.pos = b.pos + b.vel * dt;
            b.life -= dt;
            if b.life <= 0.0 || b.pos.z < self.terrain.height(b.pos.x, b.pos.y) {
                return false;
            }
            if b.friendly {
                for gr in self.ground.iter_mut().filter(|g| g.alive && !g.friendly) {
                    if seg_sphere(prev, b.pos, gr.centre(), gr.hit_radius()) {
                        gr.hp -= 9.0;
                        sparks.push(b.pos);
                        return false;
                    }
                }
                for e in self.enemies.iter_mut() {
                    let r = e.kind.hit_radius();
                    if seg_sphere(prev, b.pos, e.pos, r) {
                        e.hp -= 9.0;
                        sparks.push(b.pos);
                        return false;
                    }
                }
            } else {
                for gr in self.ground.iter_mut().filter(|g| g.alive && g.friendly) {
                    if seg_sphere(prev, b.pos, gr.centre(), gr.hit_radius()) {
                        gr.hp -= 9.0;
                        sparks.push(b.pos);
                        return false;
                    }
                }
                if alive && seg_sphere(prev, b.pos, pp, 5.0) {
                    hurt += 4.0;
                    return false;
                }
                for w in wing_hits.iter_mut() {
                    if seg_sphere(prev, b.pos, w.0, 5.0) {
                        w.1 += 4.0;
                        return false;
                    }
                }
            }
            true
        });
        self.bullets = bullets;
        for (w, h) in self.wingmen.iter_mut().zip(&wing_hits) {
            w.hp -= h.1;
        }
        for p in sparks {
            self.spark(p);
        }
        if hurt > 0.0 {
            self.hurt_player(hurt);
        }
        self.reap();
        self.reap_ground();
    }

    fn update_missiles(&mut self, dt: f64) {
        let mut ms = std::mem::take(&mut self.missiles);
        let mut booms: Vec<Vec3> = vec![];
        let mut trails: Vec<Vec3> = vec![];
        ms.retain_mut(|m| {
            m.age += dt;
            let tgt_hull = m.target.and_then(|id| {
                self.enemies.iter().find(|e| e.id == id).map(|e| (e.pos, e.kind.hull())).or_else(|| self.ground.iter().find(|g| g.id == id && g.alive).map(|g| (g.centre(), 0.0)))
            });
            let tgt = tgt_hull.map(|t| t.0);
            if let Some(t) = tgt {
                m.fwd = steer(m.fwd, (t - m.pos).norm(), 2.6 * dt);
            }
            m.speed = (m.speed + 130.0 * dt).min(240.0);
            m.pos = m.pos + m.fwd * m.speed * dt;
            m.smoke_cd -= dt;
            if m.smoke_cd <= 0.0 {
                m.smoke_cd = 0.03;
                trails.push(m.pos - m.fwd * 2.0);
            }
            let near = tgt_hull.is_some_and(|(t, hull)| (t - m.pos).len() < 11.0 + hull);
            let hit = near
                || m.age > 7.0
                || m.pos.z < self.terrain.height(m.pos.x, m.pos.y)
                || (m.age > 0.4 && self.enemies.iter().any(|e| (e.pos - m.pos).len() < 9.0 + e.kind.hull()))
                || self.ground.iter().any(|g| g.alive && !g.friendly && (g.centre() - m.pos).len() < g.hit_radius());
            if hit {
                booms.push(m.pos);
            }
            !hit
        });
        self.missiles = ms;
        for p in trails {
            self.smoke(p, 2.0);
        }
        for p in booms {
            self.boom(p, 10.0);
            self.blast_ground(p, 24.0, 90.0);
            for e in self.enemies.iter_mut() {
                let d = ((e.pos - p).len() - e.kind.hull()).max(0.0);
                if d < 20.0 {
                    e.hp -= 75.0 * (1.0 - d / 40.0);
                }
            }
        }
        self.reap();
        self.reap_ground();
    }

    // -------------------------------------------------------------------- fx

    pub fn boom(&mut self, p: Vec3, size: f64) {
        self.sfx(if size >= 30.0 { super::sound::Sfx::BigBoom } else { super::sound::Sfx::Boom });
        self.fx.push(Fx { pos: p, vel: Vec3::default(), age: 0.0, life: 0.9, size, kind: FxKind::Boom });
        for _ in 0..8 {
            let v = Vec3::new(self.rnd() - 0.5, self.rnd() - 0.5, self.rnd() - 0.5).norm() * (30.0 + self.rnd() * 50.0);
            let life = 0.6 + self.rnd() * 0.6;
            self.fx.push(Fx { pos: p, vel: v, age: 0.0, life, size: size * 0.18, kind: FxKind::Spark });
        }
        for _ in 0..4 {
            let v = Vec3::new(self.rnd() - 0.5, self.rnd() - 0.5, self.rnd() * 0.5) * 14.0;
            self.fx.push(Fx { pos: p, vel: v, age: 0.0, life: 1.6, size: size * 0.5, kind: FxKind::Smoke });
        }
    }

    fn spark(&mut self, p: Vec3) {
        self.fx.push(Fx { pos: p, vel: Vec3::default(), age: 0.0, life: 0.18, size: 1.8, kind: FxKind::Spark });
    }

    pub(super) fn smoke_at(&mut self, p: Vec3, size: f64) {
        self.smoke(p, size);
    }

    pub(super) fn reap_public(&mut self) {
        self.reap();
    }

    fn smoke(&mut self, p: Vec3, size: f64) {
        if self.fx.len() < 400 {
            self.fx.push(Fx { pos: p, vel: Vec3::new(0.0, 0.0, 3.0), age: 0.0, life: 1.4, size, kind: FxKind::Smoke });
        }
    }

    fn update_fx(&mut self, dt: f64) {
        for f in &mut self.fx {
            f.age += dt;
            f.pos = f.pos + f.vel * dt;
        }
        self.fx.retain(|f| f.age < f.life);
    }

    // ----------------------------------------------------------------- waves

    fn update_waves(&mut self, dt: f64) {
        match self.phase {
            Phase::Intermission(t) => {
                let t = t - dt;
                if t > 0.0 {
                    self.phase = Phase::Intermission(t);
                    return;
                }
                self.wave += 1;
                match self.world.wave_spec(self.wave) {
                    Some(w) => {
                        for _ in 0..w.bandits {
                            self.spawn_enemy(Kind::Bandit);
                        }
                        for _ in 0..w.aces {
                            self.spawn_enemy(Kind::Ace);
                        }
                        self.spawn_enemy_squads();
                        self.spawn_sky_ship();
                        self.say(format!("WAVE {}", self.wave), 2.5);
                        if self.world.gm_waves.contains(&self.wave) && self.world.gm_count > 0 {
                            self.gmissiles_left += self.world.gm_count;
                            self.say(format!("+{} GROUND MISSILES", self.world.gm_count), 3.0);
                        }
                        self.apply_boost();
                        self.ensure_guest();
                        self.ensure_cas();
                        self.ensure_squad();
                        self.start_ground();
                        self.ensure_cas();
                        self.spawn_allies();
                        self.start_raid();
                        self.start_escort();
                        self.sfx(super::sound::Sfx::WaveStart);
                        self.phase = Phase::Fighting;
                    }
                    None => {
                        self.wave -= 1;
                        self.say("VICTORY", 99.0);
                        self.phase = Phase::Victory;
                    }
                }
            }
            Phase::Fighting if self.wave != self.world.escort.0 && self.enemies.is_empty() && self.ground_wave_cleared() => {
                self.reload_bombs();
                self.score += 100 * self.wave;
                self.player.hp = (self.player.hp + 25.0).min(self.world.player_hp * self.hp_mult);
                self.missiles_left = (self.missiles_left + 2).min(MAX_MISSILES);
                for n in 0..self.world.wingmen as usize {
                    if !self.wingmen.iter().any(|w| w.name == CALLSIGNS[n % 3] && w.role == WingRole::Fighter) {
                        self.spawn_wingman(n);
                    }
                }
                self.ensure_squad();
                for w in &mut self.wingmen {
                    w.hp = w.max_hp;
                    if w.role == WingRole::Cas {
                        w.bombs = 6;
                    }
                }
                let rest = self.world.rests.iter().find(|r| r.0 == self.wave + 1).map_or(5.0, |r| r.1);
                if rest > 5.0 {
                    self.say(format!("WAVE {} CLEARED - REST {:.0}s", self.wave, rest), 3.5);
                } else {
                    self.say(format!("WAVE {} CLEARED", self.wave), 2.5);
                }
                self.sfx(super::sound::Sfx::WaveClear);
                self.phase = Phase::Intermission(rest);
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------- camera

    fn snap_camera(&mut self) {
        let p = &self.player;
        self.cam_pos = p.pos - p.att.fwd * 16.0 + p.att.up * 5.0;
        self.cam_fwd = p.att.fwd;
        self.cam_up = p.att.up;
    }

    fn update_camera(&mut self, dt: f64) {
        let p = &self.player;
        if self.cockpit {
            self.cam_pos = p.pos + p.att.up * 0.9 + p.att.fwd * 2.0;
            self.cam_fwd = p.att.fwd;
            self.cam_up = p.att.up;
            return;
        }
        let want = p.pos - p.att.fwd * 16.0 + p.att.up * 5.0;
        self.cam_pos = self.cam_pos.lerp(want, 1.0 - (-9.0 * dt).exp());
        self.cam_up = self.cam_up.lerp(p.att.up, 1.0 - (-5.0 * dt).exp()).norm();
        let ground = self.terrain.height(self.cam_pos.x, self.cam_pos.y) + 3.0;
        if self.cam_pos.z < ground {
            self.cam_pos.z = ground;
        }
        self.cam_fwd = (p.pos + p.att.fwd * 45.0 - self.cam_pos).norm();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game() -> AirGame {
        AirGame::new(AirWorld::new("t").wave(2, 0).wave(3, 1))
    }

    fn run(g: &mut AirGame, secs: f64, inp: AirInput) {
        let n = (secs / 0.02) as usize;
        for _ in 0..n {
            g.step(0.02, &inp);
        }
    }

    #[test]
    fn level_flight_holds_altitude_and_speed() {
        let mut g = game();
        let z0 = g.player.pos.z;
        run(&mut g, 3.0, AirInput::default());
        assert!((g.player.pos.z - z0).abs() < 5.0, "z {}", g.player.pos.z);
        assert!(g.player.pos.y > 150.0, "moved north: {}", g.player.pos.y);
    }

    #[test]
    fn pulling_up_climbs_and_loses_speed_diving_gains() {
        let mut g = game();
        let v0 = g.player.speed;
        run(&mut g, 2.0, AirInput { pitch: 1.0, ..Default::default() });
        assert!(g.player.att.elevation() > 0.5 && g.player.speed < v0 - 5.0, "{} {}", g.player.att.elevation(), g.player.speed);
        let mut g = game();
        run(&mut g, 1.5, AirInput { pitch: -1.0, ..Default::default() });
        assert!(g.player.speed > v0 + 5.0, "dive speed {}", g.player.speed);
    }

    #[test]
    fn rolling_right_turns_right_and_assist_levels_the_wings() {
        let mut g = game();
        run(&mut g, 1.0, AirInput { roll: 1.0, ..Default::default() });
        assert!(g.player.att.bank() > 0.5);
        let h = g.player.att.heading();
        run(&mut g, 1.0, AirInput { roll: 1.0, ..Default::default() });
        assert!(g.player.att.heading() != h);
        let mut g = game();
        run(&mut g, 0.5, AirInput { roll: 1.0, ..Default::default() });
        run(&mut g, 4.0, AirInput::default());
        assert!(g.player.att.bank().abs() < 0.15, "bank {}", g.player.att.bank());
        // east of north after banking right
        let mut g = game();
        run(&mut g, 1.5, AirInput { roll: 1.0, ..Default::default() });
        run(&mut g, 0.5, AirInput { roll: -1.0, ..Default::default() });
        assert!(g.player.pos.x > 5.0, "x {}", g.player.pos.x);
    }

    #[test]
    fn full_stall_drops_the_nose() {
        let mut g = game();
        g.world.assist = true;
        run(&mut g, 6.0, AirInput { pitch: 0.4, throttle: -1.0, ..Default::default() });
        // throttle closed and climbing: eventually nose is not pointing up
        run(&mut g, 6.0, AirInput { throttle: -1.0, ..Default::default() });
        assert!(g.player.att.elevation() < 0.3, "elev {}", g.player.att.elevation());
    }

    #[test]
    fn flying_into_the_sea_crashes_and_fire_restarts() {
        let mut g = game();
        run(&mut g, 12.0, AirInput { pitch: -0.5, ..Default::default() });
        assert!(g.is_dead(), "z {}", g.player.pos.z);
        run(&mut g, 2.0, AirInput::default());
        g.step(0.02, &AirInput { fire: true, ..Default::default() });
        assert!(!g.is_dead() && g.player.hp > 99.0 && g.score == 0);
    }

    #[test]
    fn gun_kills_a_bandit_dead_ahead() {
        let mut g = game();
        run(&mut g, 3.5, AirInput::default()); // wave 1 spawns
        assert!(!g.enemies.is_empty());
        g.enemies.truncate(1);
        let p = g.player.pos + g.player.att.fwd * 250.0;
        g.enemies[0].pos = p;
        g.enemies[0].att = g.player.att;
        g.enemies[0].speed = g.player.speed;
        let id = g.enemies[0].id;
        for _ in 0..200 {
            g.step(0.02, &AirInput { fire: true, ..Default::default() });
            if !g.enemies.iter().any(|e| e.id == id) {
                break;
            }
        }
        assert!(!g.enemies.iter().any(|e| e.id == id), "bandit still alive");
        assert!(g.score >= 100);
    }

    #[test]
    fn lock_builds_then_missile_hits() {
        let mut g = game();
        run(&mut g, 3.5, AirInput::default());
        g.enemies.truncate(1);
        let ahead = g.player.pos + g.player.att.fwd * 450.0;
        g.enemies[0].pos = ahead;
        g.enemies[0].att = g.player.att;
        g.enemies[0].speed = g.player.speed;
        g.enemies[0].hp = 40.0;
        let id = g.enemies[0].id;
        run(&mut g, 0.3, AirInput::default());
        assert!(g.lock.is_some() && g.locked().is_none(), "locking {:?}", g.lock);
        run(&mut g, 1.2, AirInput::default());
        assert_eq!(g.locked(), Some(id));
        let before = g.missiles_left;
        g.step(0.02, &AirInput { missile: true, ..Default::default() });
        assert_eq!(g.missiles_left, before - 1);
        for _ in 0..400 {
            g.step(0.02, &AirInput::default());
            if g.enemies.iter().all(|e| e.id != id) {
                break;
            }
        }
        assert!(g.enemies.iter().all(|e| e.id != id), "missile missed");
    }

    #[test]
    fn bandits_attack_and_can_shoot_the_player_down() {
        let mut g = game();
        g.world.player_hp = 30.0;
        g.player.hp = 30.0;
        run(&mut g, 3.5, AirInput::default());
        g.enemies.truncate(1);
        // put the bandit right behind and aimed at us
        let behind = g.player.pos - g.player.att.fwd * 120.0;
        g.enemies[0].pos = behind;
        g.enemies[0].att = g.player.att;
        g.enemies[0].speed = g.player.speed + 10.0;
        let mut ok = false;
        for _ in 0..1500 {
            g.step(0.02, &AirInput::default());
            if g.player.hp < 30.0 {
                ok = true;
                break;
            }
        }
        assert!(ok, "never took fire");
    }

    #[test]
    fn waves_advance_and_finish() {
        let mut g = AirGame::new(AirWorld::new("t").wave(1, 0));
        run(&mut g, 3.5, AirInput::default());
        assert_eq!(g.wave, 1);
        g.enemies.clear();
        g.step(0.02, &AirInput::default());
        assert!(matches!(g.phase, Phase::Intermission(_)));
        // keep the plane aloft while the intermission runs
        for _ in 0..400 {
            g.step(0.02, &AirInput::default());
            g.player.pos.z = 200.0;
        }
        assert_eq!(g.phase, Phase::Victory);
    }

    #[test]
    fn endless_scaling_is_capped() {
        let w = AirWorld::new("t").wave(2, 0).endless(true);
        assert_eq!(w.wave_spec(1), Some(AirWave { bandits: 2, aces: 0 }));
        assert!(w.wave_spec(30).unwrap().bandits <= 8);
        assert!(AirWorld::new("t").wave(2, 0).wave_spec(2).is_none());
    }

    #[test]
    fn mouse_stick_banks_and_recentres() {
        let mut g = game();
        g.step(0.02, &AirInput { look: (400.0, 0.0), ..Default::default() });
        assert!(g.stick.0 > 0.5);
        // a small flick is a gentle input, not a snap roll
        let mut small = game();
        small.step(0.02, &AirInput { look: (60.0, 0.0), ..Default::default() });
        assert!(small.stick.0 < 0.15, "60 px gave {}", small.stick.0);
        run(&mut g, 6.0, AirInput::default());
        assert!(g.stick.0.abs() < 0.05);
    }

    #[test]
    fn view_toggles_on_press_only() {
        let mut g = game();
        let v = AirInput { view: true, ..Default::default() };
        g.step(0.02, &v);
        g.step(0.02, &v);
        assert!(g.cockpit);
        g.step(0.02, &AirInput::default());
        g.step(0.02, &v);
        assert!(!g.cockpit);
    }

    fn team() -> AirGame {
        AirGame::new(AirWorld::new("t").wave(2, 0).wave(3, 0).wingmen(2))
    }

    #[test]
    fn wingmen_form_up_and_hold_formation() {
        let mut g = team();
        assert_eq!(g.wingmen.len(), 2);
        run(&mut g, 2.0, AirInput { roll: 1.0, ..Default::default() });
        run(&mut g, 1.5, AirInput::default());
        for w in &g.wingmen {
            let d = (w.pos - g.player.pos).len();
            assert!((10.0..150.0).contains(&d), "{} strayed {d:.0}", w.name);
        }
        // they do not shoot with nothing to shoot at
        assert!(g.bullets.iter().all(|b| !b.friendly));
    }

    #[test]
    fn wingmen_engage_and_kill_bandits_unaided() {
        let mut g = team();
        run(&mut g, 3.4, AirInput::default()); // wave 1 spawns
        g.enemies.truncate(1);
        let (wp, wf) = (g.wingmen[0].pos, g.wingmen[0].att.fwd);
        g.enemies[0].pos = wp + wf * 300.0 + Vec3::new(0.0, 0.0, 10.0);
        g.enemies[0].att = g.wingmen[0].att;
        let id = g.enemies[0].id;
        let mut fired = false;
        for _ in 0..1500 {
            g.step(0.02, &AirInput::default());
            fired |= g.bullets.iter().any(|b| b.friendly);
            if !g.enemies.iter().any(|e| e.id == id) {
                break;
            }
            g.player.pos.z = 220.0;
        }
        assert!(fired, "wingmen opened fire");
        assert!(!g.enemies.iter().any(|e| e.id == id), "bandit still alive");
        assert!(g.score >= 100, "team kills score");
    }

    #[test]
    fn bandits_can_shoot_a_wingman_down_and_he_returns_after_the_wave() {
        let mut g = team();
        run(&mut g, 3.4, AirInput::default());
        g.wingmen[1].hp = 1.0;
        g.bullets.push(Bullet { pos: g.wingmen[1].pos - g.wingmen[1].att.fwd * 3.0, vel: g.wingmen[1].att.fwd * 380.0, life: 1.0, friendly: false });
        g.step(0.02, &AirInput::default());
        assert_eq!(g.wingmen.len(), 1, "VIPER should be down");
        assert_eq!(g.toast.as_ref().map(|t| t.0.clone()), Some("VIPER DOWN".to_string()));
        g.enemies.clear();
        for _ in 0..5 {
            g.step(0.02, &AirInput::default());
            g.player.pos.z = 220.0;
        }
        assert_eq!(g.wingmen.len(), 2, "back after the wave is cleared");
    }

    #[test]
    fn bandits_split_their_attention_between_you_and_your_wingmen() {
        let mut g = team();
        run(&mut g, 3.4, AirInput::default());
        g.enemies.truncate(1);
        // bandit sits right on a wingman's tail, far from the player
        let w = g.wingmen[0].clone();
        g.enemies[0].pos = w.pos - w.att.fwd * 120.0;
        g.enemies[0].att = w.att;
        let hp0 = g.wingmen[0].hp;
        let mut hit = false;
        for _ in 0..1000 {
            g.step(0.02, &AirInput::default());
            g.player.pos.z = 220.0;
            if g.wingmen.iter().any(|x| x.name == w.name && x.hp < hp0) || g.wingmen.len() < 2 {
                hit = true;
                break;
            }
        }
        assert!(hit || g.enemies.is_empty(), "the bandit never went for the wingman");
    }

    #[test]
    fn wingmen_do_not_ram_the_player_and_stay_above_ground() {
        let mut g = team();
        run(&mut g, 20.0, AirInput { pitch: -0.15, ..Default::default() });
        for w in &g.wingmen {
            assert!((w.pos - g.player.pos).len() > 6.0);
        }
    }
}

