//! A desktop companion: a small 3D pet that lives in a see-through, borderless window on top of your other windows.
//!
//! It wanders along the bottom of the screen, naps, blinks, and falls back down if you pick it up and drop it.
//! Click it for a word and a small menu (sleep / quit); right-click it (or hold a finger on it) for the menu with
//! its looks as well; drag it to carry it. Esc closes the menu, or quits.
//!
//! The pet is drawn by the `cstlo-prism` software renderer. To get a *see-through* picture out of a renderer that
//! only outputs opaque colour, each frame is rendered twice, once on black and once on white; the difference gives
//! the exact alpha of every pixel (`alpha = 1 - (white - black) / 255`) and the black render divided by alpha gives
//! the colour, so soft edges blend with whatever is behind the window.
//!
//! Untested on a real desktop: see-through windows depend on the platform and GPU (the shell says on stderr if it
//! cannot make one), and where a window cannot be moved by the program (Wayland) the pet stays where it is.
use cstlo::render::Framebuffer;
use std::{path::{Path, PathBuf}, sync::mpsc::Receiver};
use crate::{
    ai::{self, Ai},
    care::Mood,
    commands::{self, Action, Asked, Book},
    model_pet::{ModelPet, Motion, Stance},
    notice::Notice,
    pet_look::{Accessory, Colour, Look, Species},
    pet_memory::Memory,
    play::{self, Catch, Chase, Hide, Outcome},
    social::{self, Plan, Social},
    sprite_pet::{Act, SpritePet},
    tricks::{self, Command, Stroking, Swing, Treat, Trick},
};
use cstlo_prism::{Light, Material, Mesh, Node, Quat, Renderer, Scene, Sky, Vec3, v3};
use ratatui::{Frame, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}, style::Color};
use vexlo::{
    app::{App, Config, TraySpec, WindowCommand, WindowInfo, WindowStyle},
    autostart, bus,
    desktop::Activity,
    demo::{BOLD, REGULAR},
    input::{Button, Input, UiEvent},
    overlay::{Image, Overlay},
    settings::Settings,
};

pub fn config() -> Config {
    Config { title: "Companion", regular: REGULAR, bold: Some(BOLD), font_px: 18, bg: Color::Black, fg: Color::White }
}

/// Window size at scale 1, in pixels; the picture is the lower part, the speech bubble the upper.
pub const WIN: (f32, f32) = (220.0, 270.0);
/// Seconds a menu that was asked for stays up.
const MENU_STAYS: f32 = 8.0;
const PIC: (f32, f32) = (165.0, 195.0);
const GROUND_MARGIN: f32 = 4.0;
const WALK_SPEED: f32 = 55.0;
const GRAVITY: f32 = 2200.0;
/// How long it goes on dancing after it last heard there was music.
const MUSIC_HEARD: f32 = 10.0;
/// The longest thing that can be typed to it.
const TYPED_MAX: usize = 200;
/// How long an unanswered "may I?" waits.
const ASK_WAITS: f32 = 30.0;
/// The longest address or path an AI's suggestion may have: all of it has to fit in the question.
const SUGGESTED_MAX: usize = 110;

const LINES: [&str; 8] = ["Hello!", "Hi hi hi.", "Did you drink water?", "Boop.", "You are doing fine.", "Snack time?", "I'm watching the cursor.", "Take a stretch!"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Idle,
    /// Walking; +1 right, -1 left.
    Walk(f32),
    Sleep,
    /// A little jump after being poked.
    Hop,
    /// Being carried.
    Held,
    Fall(f32),
}

/// The pet's behaviour, with no window or drawing in it: where it is, what it is doing, what it says.
#[derive(Clone, Debug)]
pub struct Pet {
    pub x: f32,
    pub y: f32,
    pub state: State,
    pub timer: f32,
    pub facing: f32,
    pub say: Option<(String, f32)>,
    pub menu: f32,
    pub age: f32,
    rng: u32,
    pub win: (f32, f32),
    pub screen: (f32, f32, f32, f32),
    /// Where it is looking, each -1..1 (right, down): towards the mouse pointer when the desktop is watched.
    pub gaze: (f32, f32),
    /// Seconds of continuous typing seen so far (and when it last said something about it).
    pub typing_for: f32,
    praise_cooldown: f32,
    /// It fell asleep because the user went away (so it wakes when they come back).
    away_sleep: bool,
    pub sleepy_after: f32,
    pub look: Look,
    /// A focus session is running (told by the timer widget): it keeps still and quiet and cheers now and then.
    pub focus: bool,
    pub focus_for: f32,
    cheer_at: f32,
    /// Seconds left of hopping for attention after a timer rang.
    pub alert: f32,
    alert_tick: f32,
    /// Somewhere to walk to (window left edge, in screen pixels), and how much faster than a stroll.
    pub goal: Option<f32>,
    pub hurry: f32,
    /// It reached `goal`; whoever set it takes this.
    pub arrived: bool,
    /// A random number above this, when it is deciding what to do next, sends it to sleep.
    pub nap_above: f32,
    /// The trick it is doing, and the seconds of it left.
    pub trick: Option<(Trick, f32)>,
    /// Seconds of music still to dance to (the music widget keeps topping this up).
    pub music: f32,
    /// Sideways speed while it is in the air.
    pub vx: f32,
    /// It was thrown rather than put down, so it bounces.
    pub thrown: bool,
    swing: Swing,
}

/// What a message from the board means for the app around the pet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Nothing,
    Quit,
    SessionDone,
}

impl Pet {
    pub fn new(seed: u32, win: (f32, f32)) -> Pet {
        Pet { x: 200.0, y: 0.0, state: State::Idle, timer: 2.0, facing: 1.0, say: None, menu: 0.0, age: 0.0, rng: seed ^ 0x9E37_79B9, win, screen: (0.0, 0.0, 1920.0, 1080.0), gaze: (0.0, 0.0), typing_for: 0.0, praise_cooldown: 0.0, away_sleep: false, sleepy_after: 300.0, look: Look::default(), focus: false, focus_for: 0.0, cheer_at: 600.0, alert: 0.0, alert_tick: 0.0, goal: None, hurry: 1.0, arrived: false, nap_above: 0.93, trick: None, music: 0.0, vx: 0.0, thrown: false, swing: Swing::default() }
    }

    pub(crate) fn roll(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Where the bottom of the screen is for this window.
    pub fn ground(&self) -> f32 {
        self.screen.1 + self.screen.3 - self.win.1 - GROUND_MARGIN
    }

    pub fn set_screen(&mut self, pos: (i32, i32), size: (u32, u32)) {
        self.screen = (pos.0 as f32, pos.1 as f32, size.0 as f32, size.1 as f32);
    }

    pub fn speak(&mut self, s: &str) {
        self.say = Some((s.to_string(), 3.5));
    }

    pub fn poke(&mut self) {
        self.alert = 0.0;
        let line = LINES[(self.roll() * LINES.len() as f32) as usize % LINES.len()];
        self.speak(line);
        self.state = State::Hop;
        self.timer = 0.55;
        self.menu = 5.0;
        self.goal = None;
    }

    pub fn pick_up(&mut self) {
        self.state = State::Held;
        self.timer = 0.0;
        self.menu = 0.0;
        self.goal = None;
        self.trick = None;
        self.swing.clear();
    }

    /// The window was seen somewhere other than where we put it: someone is carrying it.
    pub fn carried_to(&mut self, x: f32, y: f32) {
        self.x = x;
        self.y = y;
        self.state = State::Held;
        self.timer = 0.3; // dropped once it has been still this long
        self.trick = None;
        self.swing.seen(self.age, x, y);
    }

    fn in_the_air(&self) -> bool {
        matches!(self.state, State::Held | State::Fall(_))
    }

    /// Start a trick (it has to have its feet on the ground).
    pub fn do_trick(&mut self, trick: Trick) {
        if self.in_the_air() {
            return;
        }
        self.state = State::Idle;
        self.timer = 1.0;
        self.goal = None;
        self.trick = Some((trick, trick.seconds()));
    }

    /// Stay where it is and pay attention for a moment.
    pub fn attend(&mut self, seconds: f32) {
        if matches!(self.state, State::Walk(_)) {
            self.state = State::Idle;
        }
        if self.state == State::Idle {
            self.goal = None;
            self.timer = self.timer.max(seconds);
        }
    }

    /// Dancing: asked to, or standing about while there is music.
    pub fn dancing(&self) -> bool {
        matches!(self.trick, Some((Trick::Dance, _))) || (self.trick.is_none() && self.music > 0.0 && self.state == State::Idle && !self.focus)
    }

    pub fn sleep(&mut self) {
        self.state = State::Sleep;
        self.menu = 0.0;
        self.goal = None;
        self.trick = None;
        self.speak("Zzz...");
    }

    /// React to what the user is doing (see `vexlo::desktop`): look at the pointer, keep still and quiet while they
    /// type (and cheer when a long stretch ends), nod off when they have been away, and welcome them back.
    pub fn react(&mut self, dt: f32, a: &Activity) {
        self.praise_cooldown = (self.praise_cooldown - dt).max(0.0);
        if !a.available {
            self.gaze = (self.gaze.0 * 0.9, self.gaze.1 * 0.9);
            return;
        }
        let centre = (self.x + self.win.0 * 0.5, self.y + self.win.1 * 0.7);
        let want = (((a.cursor.0 as f32 - centre.0) / 450.0).clamp(-1.0, 1.0), ((a.cursor.1 as f32 - centre.1) / 450.0).clamp(-1.0, 1.0));
        let k = 1.0 - (-8.0 * dt).exp();
        self.gaze = (self.gaze.0 + (want.0 - self.gaze.0) * k, self.gaze.1 + (want.1 - self.gaze.1) * k);
        if a.typing {
            self.typing_for += dt;
            if matches!(self.state, State::Walk(_)) {
                self.state = State::Idle;
                self.timer = 3.0;
            }
        } else {
            if self.typing_for > 45.0 && self.praise_cooldown <= 0.0 && !self.asleep() && a.idle < 2.0 {
                self.speak("Nice work!");
                self.praise_cooldown = 180.0;
            }
            if a.idle > 3.0 || a.cursor_speed > 300.0 {
                self.typing_for = 0.0;
            }
        }
        if a.away(self.sleepy_after) && !self.asleep() && !matches!(self.state, State::Held | State::Fall(_)) {
            self.state = State::Sleep;
            self.timer = 0.0;
            self.away_sleep = true;
            self.menu = 0.0;
        } else if self.away_sleep && a.idle < 1.0 {
            self.away_sleep = false;
            if self.asleep() {
                self.state = State::Hop;
                self.timer = 0.55;
                self.speak("Welcome back!");
            }
        }
    }

    /// Walk to `x` (where the window's left edge should end up), `hurry` times as fast as a stroll.
    pub fn go_to(&mut self, x: f32, hurry: f32) {
        self.goal = Some(x);
        self.hurry = hurry;
        self.arrived = false;
    }

    pub fn hop(&mut self) {
        if !matches!(self.state, State::Held | State::Fall(_)) {
            self.state = State::Hop;
            self.timer = 0.55;
        }
    }

    /// React to a message the widgets posted on the board (see `vexlo::bus`).
    pub fn hear(&mut self, kind: &str) -> Heard {
        match kind {
            "focus-start" => {
                if !self.focus {
                    self.focus_for = 0.0;
                    self.cheer_at = 600.0;
                    self.speak("Focus time. I'll keep quiet.");
                }
                self.focus = true;
                self.goal = None;
                if matches!(self.state, State::Walk(_)) {
                    self.state = State::Idle;
                    self.timer = 3.0;
                }
            }
            "focus-pause" => self.focus = false,
            "focus-done" => {
                self.focus = false;
                self.hop();
                self.speak("Session done! Well done.");
                return Heard::SessionDone;
            }
            "break-start" => {
                self.focus = false;
                self.hop();
                self.speak("Break! Stretch your legs.");
            }
            "break-over" => self.speak("Ready when you are."),
            "timer-done" => {
                self.alert = 6.0;
                self.alert_tick = 0.0;
                self.speak("Time's up!");
            }
            "alarm" => {
                self.alert = 8.0;
                self.alert_tick = 0.0;
                self.speak("Your alarm is ringing!");
            }
            "music-on" => {
                if self.music <= 0.0 && !self.asleep() && !self.focus {
                    self.speak("Ooh, music!");
                }
                self.music = MUSIC_HEARD;
            }
            "music-off" => self.music = 0.0,
            "quit-all" => return Heard::Quit,
            _ => {}
        }
        Heard::Nothing
    }

    pub fn step(&mut self, dt: f32, wander: bool) {
        self.age += dt;
        if self.focus {
            self.focus_for += dt;
            if self.focus_for >= self.cheer_at {
                self.cheer_at += 600.0;
                let m = (self.focus_for / 60.0).round() as u32;
                self.speak(&format!("{m} minutes in. Keep going!"));
            }
        }
        if self.alert > 0.0 {
            self.alert -= dt;
            self.alert_tick -= dt;
            if self.alert_tick <= 0.0 {
                self.alert_tick = 1.3;
                if self.asleep() {
                    self.state = State::Idle;
                }
                self.hop();
            }
        }
        if let Some((_, t)) = &mut self.say {
            *t -= dt;
        }
        if self.say.as_ref().is_some_and(|(_, t)| *t <= 0.0) {
            self.say = None;
        }
        self.menu = (self.menu - dt).max(0.0);
        self.music = (self.music - dt).max(0.0);
        if let Some((trick, left)) = self.trick {
            let interrupted = self.in_the_air() || self.asleep() || self.goal.is_some() || matches!(self.state, State::Walk(_));
            self.trick = (left > dt && !interrupted).then_some((trick, left - dt));
        }
        // no wandering off or nodding off in the middle of a trick or a tune
        if self.state == State::Idle && (self.trick.is_some() || (self.music > 0.0 && !self.focus)) {
            self.timer = self.timer.max(0.5);
        }
        let (left, right) = (self.screen.0, self.screen.0 + self.screen.2 - self.win.0);
        match self.state {
            State::Idle | State::Walk(_) if self.goal.is_some() => {
                let goal = self.goal.unwrap_or(self.x).clamp(left, right.max(left));
                let away = goal - self.x;
                let stride = WALK_SPEED * self.hurry * dt;
                if away.abs() <= stride.max(3.0) {
                    self.x = goal;
                    self.goal = None;
                    self.arrived = true;
                    self.state = State::Idle;
                    self.timer = 2.0;
                } else {
                    self.facing = away.signum();
                    self.x += self.facing * stride;
                    self.state = State::Walk(self.facing);
                    self.timer = 0.3;
                }
            }
            State::Idle => {
                self.timer -= dt;
                if self.timer <= 0.0 {
                    let r = self.roll();
                    if wander && r < 0.65 {
                        self.facing = if self.roll() < 0.5 { -1.0 } else { 1.0 };
                        self.state = State::Walk(self.facing);
                        self.timer = 1.5 + self.roll() * 3.5;
                    } else if r > self.nap_above {
                        self.state = State::Sleep;
                        self.timer = 12.0 + self.roll() * 20.0;
                    } else {
                        self.timer = 2.0 + self.roll() * 4.0;
                    }
                }
            }
            State::Walk(dir) => {
                self.timer -= dt;
                self.x += dir * WALK_SPEED * dt;
                if self.x <= left || self.x >= right {
                    self.x = self.x.clamp(left, right);
                    self.facing = -dir;
                    self.state = State::Walk(-dir);
                }
                if self.timer <= 0.0 {
                    self.state = State::Idle;
                    self.timer = 1.0 + self.roll() * 4.0;
                }
            }
            State::Sleep => {
                self.timer -= dt;
                if self.timer <= 0.0 && self.age > 0.0 && self.say.is_none() {
                    // wakes up by itself eventually (a nap started from the menu has timer 0: it is long)
                    if self.timer < -30.0 {
                        self.state = State::Idle;
                        self.timer = 2.0;
                    }
                }
            }
            State::Hop => {
                self.timer -= dt;
                if self.timer <= 0.0 {
                    self.state = State::Idle;
                    self.timer = 2.0 + self.roll() * 3.0;
                }
            }
            State::Held => {
                self.timer -= dt;
                if self.timer <= 0.0 {
                    let throw = self.swing.throw();
                    self.swing.clear();
                    (self.vx, self.thrown) = (throw.map_or(0.0, |t| t.0), throw.is_some());
                    if self.thrown {
                        self.speak("Wheee!");
                    }
                    self.state = State::Fall(throw.map_or(0.0, |t| t.1));
                }
            }
            State::Fall(v) => {
                let mut v = v + GRAVITY * dt;
                self.y += v * dt;
                self.x += self.vx * dt;
                // thrown pets bounce off the edges of the screen
                if (self.x <= left && self.vx < 0.0) || (self.x >= right && self.vx > 0.0) {
                    self.vx *= -0.7;
                }
                if self.thrown && self.y < self.screen.1 && v < 0.0 {
                    self.y = self.screen.1;
                    v *= -0.5;
                }
                if self.y >= self.ground() {
                    self.y = self.ground();
                    if self.thrown && v > 500.0 {
                        self.vx *= 0.7;
                        self.state = State::Fall(-v * 0.4);
                    } else {
                        self.state = State::Hop;
                        self.timer = 0.4;
                        self.speak(if self.thrown { "Again, again!" } else { "Whee!" });
                        (self.vx, self.thrown) = (0.0, false);
                    }
                } else {
                    self.state = State::Fall(v);
                }
            }
        }
        self.x = self.x.clamp(left, right);
        if !matches!(self.state, State::Held | State::Fall(_)) {
            self.y = self.ground();
        }
    }

    /// 0..1 how high into a hop it is, as a bell.
    pub fn hop_height(&self) -> f32 {
        match self.state {
            State::Hop => (self.timer.max(0.0) / 0.55 * std::f32::consts::PI).sin().max(0.0),
            _ => 0.0,
        }
    }

    pub fn asleep(&self) -> bool {
        self.state == State::Sleep
    }
}

/// The pet's picture for its `look`: a rounded body with ears (or antenna), feet, eyes, and whatever it wears.
/// Returns the scene for a given background key (see the module notes).
fn pet_scene(pet: &Pet, key: f32) -> Scene {
    let look = pet.look;
    let mut s = Scene::default();
    s.sky = Sky { zenith: [key; 3], horizon: [key; 3], ground: [key; 3], sun: v3(0.0, -1.0, 0.0) };
    s.ambient = [0.55, 0.55, 0.6];
    s.lights.push(Light::Directional { dir: v3(0.4, -0.6, -0.7), color: [1.0, 0.95, 0.88] });
    let robot = look.species == Species::Robot;
    let body_mesh = s.add_mesh(if robot { Mesh::cuboid(1.16, 1.06, 1.0) } else { Mesh::sphere(0.7, 24, 16) });
    let small = s.add_mesh(Mesh::sphere(1.0, 12, 8));
    let block = s.add_mesh(Mesh::cuboid(1.0, 1.0, 1.0));
    let rod = s.add_mesh(Mesh::cylinder(1.0, 1.0, 14));
    let cone = s.add_mesh(Mesh::cone(1.0, 1.0, 12));
    let (fur_c, belly_c) = look.colour.fur();
    let fur = s.add_material(Material::color(fur_c[0], fur_c[1], fur_c[2]));
    let belly = s.add_material(Material::color(belly_c[0], belly_c[1], belly_c[2]));
    let dark = s.add_material(Material::color(0.08, 0.07, 0.1));
    let pink = s.add_material(Material::color(1.0, 0.55, 0.6));
    let led = s.add_material(Material::glow(0.35, 0.95, 0.95));
    let t = pet.age;
    let breathe = (t * 2.2).sin() * 0.025;
    let hop = pet.hop_height();
    let (sq, lift) = match pet.state {
        State::Hop => (-0.12 * (1.0 - hop) + 0.1 * hop, hop * 0.55),
        State::Held => (0.12, 0.2 + (t * 9.0).sin() * 0.03),
        State::Fall(_) => (0.14, 0.0),
        State::Sleep => (-0.06 + (t * 1.1).sin() * 0.025, 0.0),
        State::Walk(_) => (((t * 11.0).sin()) * 0.04, ((t * 11.0).sin().abs()) * 0.08),
        State::Idle => (breathe, 0.0),
    };
    let sitting = matches!(pet.trick, Some((Trick::Sit, _)));
    let sq = if sitting { -0.18 } else { sq };
    let sway = if let State::Walk(d) = pet.state { d * 0.35 } else { 0.0 };
    let gaze = if pet.asleep() { (0.0, 0.0) } else { pet.gaze };
    let (sx, sy) = (1.0 - sq * 0.8, 1.0 + sq);
    let y0 = 0.72 * sy + lift;
    let rz = |a: f32| Quat::axis_angle(Vec3::Z, a);
    let face = if robot { 0.52 } else { 0.66 } * sx; // how far forward the eyes sit
    let top = y0 + if robot { 0.53 } else { 0.66 } * sy; // the top of the head
    let glasses = look.accessory == Accessory::Glasses;

    s.add_node(Node::new("body", body_mesh, fur).at(v3(0.0, y0, 0.0)).scaled(v3(sx, sy, sx)).rotated(Quat::axis_angle(Vec3::Y, gaze.0 * 0.3)));
    if robot {
        s.add_node(Node::new("panel", block, belly).at(v3(sway * 0.1, y0 - 0.2 * sy, 0.51 * sx)).scaled(v3(0.62 * sx, 0.34 * sy, 0.05)));
        s.add_node(Node::new("antenna", rod, dark).at(v3(0.0, top + 0.12, 0.0)).scaled(v3(0.03, 0.24, 0.03)));
        let pulse = if pet.focus { 0.5 + 0.5 * (t * 3.0).sin() } else { 1.0 };
        s.add_node(Node::new("bulb", small, led).at(v3(0.0, top + 0.27, 0.0)).scaled(v3(0.07 * pulse.max(0.6), 0.07 * pulse.max(0.6), 0.07 * pulse.max(0.6))));
        for side in [-1.0f32, 1.0] {
            s.add_node(Node::new("bolt", rod, dark).at(v3(side * 0.6 * sx, y0 + 0.1 * sy, 0.0)).scaled(v3(0.07, 0.1, 0.07)).rotated(rz(std::f32::consts::FRAC_PI_2)));
        }
    } else {
        s.add_node(Node::new("belly", small, belly).at(v3(sway * 0.1, y0 - 0.12 * sy, 0.5 * sx)).scaled(v3(0.42 * sx, 0.38 * sy, 0.25)));
    }
    match look.species {
        Species::Blob | Species::Cat => {
            let (r, h, tilt, gap) = if look.species == Species::Cat { (0.17, 0.38, 0.22, 0.4) } else { (0.2, 0.42, 0.3, 0.42) };
            for side in [-1.0f32, 1.0] {
                s.add_node(Node::new("ear", cone, fur).at(v3(side * gap * sx, y0 + 0.62 * sy, 0.0)).scaled(v3(r, h, r)).rotated(rz(-side * tilt)));
            }
        }
        Species::Bunny => {
            for side in [-1.0f32, 1.0] {
                let sway = (t * 1.3 + side).sin() * 0.03;
                s.add_node(Node::new("ear", small, fur).at(v3(side * 0.24 * sx, top + 0.36, 0.0)).scaled(v3(0.13, 0.5, 0.09)).rotated(rz(-side * (0.14 + sway))));
                s.add_node(Node::new("inner", small, pink).at(v3(side * 0.24 * sx - side * 0.02, top + 0.34, 0.07)).scaled(v3(0.07, 0.38, 0.03)).rotated(rz(-side * (0.14 + sway))));
            }
        }
        Species::Bear => {
            for side in [-1.0f32, 1.0] {
                s.add_node(Node::new("ear", small, fur).at(v3(side * 0.5 * sx, y0 + 0.52 * sy, 0.0)).scaled(v3(0.2, 0.2, 0.14)));
                s.add_node(Node::new("inner", small, belly).at(v3(side * 0.5 * sx, y0 + 0.52 * sy, 0.1)).scaled(v3(0.11, 0.11, 0.06)));
            }
            s.add_node(Node::new("muzzle", small, belly).at(v3(0.0, y0 - 0.07 * sy, 0.6 * sx)).scaled(v3(0.26, 0.19, 0.2)));
        }
        Species::Robot => {}
    }
    if look.species == Species::Cat {
        // a tail that curls up at the side and sways
        let wag = (t * 3.0).sin() * 0.05;
        for (i, (dx, dy)) in [(0.62, 0.2), (0.76, 0.32), (0.82, 0.5), (0.78, 0.68)].into_iter().enumerate() {
            let k = i as f32 / 3.0;
            s.add_node(Node::new("tail", small, fur).at(v3((dx + wag * k) * sx, 0.12 + dy * sy + lift * 0.5, 0.0)).scaled(v3(0.08, 0.1, 0.08)));
        }
    }
    for side in [-1.0f32, 1.0] {
        let (fx, fz) = if sitting { (0.45, 0.48) } else { (0.32, 0.25) };
        s.add_node(Node::new("foot", small, fur).at(v3(side * fx * sx, 0.14 + lift * 0.4, fz)).scaled(v3(0.2, 0.14, 0.26)));
        // eyes: closed (a flat line) when asleep or in the middle of a blink
        let blink = (t * 0.7).fract() > 0.96;
        let shut = pet.asleep() || blink;
        let look_x = if matches!(pet.state, State::Walk(_)) { sway * 0.4 } else { gaze.0 * 0.9 };
        let (ey, eh) = if shut { (y0 + 0.1 * sy, 0.02) } else { (y0 + 0.14 * sy - gaze.1 * 0.05, 0.11) };
        let ez = if glasses { face + 0.09 } else { face };
        if robot {
            let ew = if shut { 0.02 } else { 0.1 };
            s.add_node(Node::new("eye", block, led).at(v3(side * 0.27 * sx + look_x * 0.12, y0 + 0.14 * sy, ez)).scaled(v3(0.13, if shut { 0.02 } else { ew }, 0.04)));
        } else {
            s.add_node(Node::new("eye", small, dark).at(v3(side * 0.25 * sx + look_x * 0.15, ey, ez)).scaled(v3(0.09, eh, 0.06)));
            s.add_node(Node::new("cheek", small, pink).at(v3(side * 0.43 * sx, y0 - 0.02 * sy, 0.5 * sx)).scaled(v3(0.1, 0.06, 0.05)));
        }
        if glasses {
            let x = side * 0.25 * sx + look_x * 0.1;
            let turn = Quat::axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
            s.add_node(Node::new("rim", rod, dark).at(v3(x, y0 + 0.12 * sy, face + 0.02)).scaled(v3(0.17, 0.03, 0.17)).rotated(turn));
            s.add_node(Node::new("lens", rod, belly).at(v3(x, y0 + 0.12 * sy, face + 0.045)).scaled(v3(0.125, 0.03, 0.125)).rotated(turn));
        }
    }
    if glasses {
        s.add_node(Node::new("bridge", block, dark).at(v3(0.0, y0 + 0.14 * sy, face + 0.03)).scaled(v3(0.2, 0.03, 0.03)));
    }
    if !robot {
        let nose = if look.species == Species::Bear { 0.84 } else { 0.8 };
        s.add_node(Node::new("nose", small, dark).at(v3(0.0, y0 + 0.04 * sy, nose * sx)).scaled(if look.species == Species::Bear { v3(0.08, 0.055, 0.05) } else { v3(0.05, 0.035, 0.04) }));
    }
    match look.accessory {
        Accessory::Nothing | Accessory::Glasses => {}
        Accessory::Bow => {
            let red = s.add_material(Material::color(0.95, 0.28, 0.45));
            let c = v3(0.3 * sx, top - 0.04 * sy, 0.28 * sx);
            for side in [-1.0f32, 1.0] {
                s.add_node(Node::new("bow", small, red).at(v3(c.x + side * 0.1, c.y, c.z)).scaled(v3(0.12, 0.08, 0.06)).rotated(rz(side * 0.25)));
            }
            s.add_node(Node::new("knot", small, red).at(c).scaled(v3(0.05, 0.05, 0.05)));
        }
        Accessory::Hat => {
            let gold = s.add_material(Material::color(1.0, 0.78, 0.2));
            let violet = s.add_material(Material::color(0.55, 0.3, 0.9));
            s.add_node(Node::new("hat", cone, violet).at(v3(0.0, top - 0.03, 0.0)).scaled(v3(0.26, 0.55, 0.26)).rotated(rz(0.2)));
            s.add_node(Node::new("pom", small, gold).at(v3(-0.109, top - 0.03 + 0.54, 0.0)).scaled(v3(0.07, 0.07, 0.07)));
        }
        Accessory::Scarf => {
            let red = s.add_material(Material::color(0.85, 0.2, 0.28));
            s.add_node(Node::new("scarf", small, red).at(v3(0.0, y0 - 0.4 * sy, 0.04)).scaled(v3(0.63 * sx, 0.1, 0.55 * sx)));
            s.add_node(Node::new("scarf-end", block, red).at(v3(0.25 * sx, y0 - 0.56 * sy, 0.46 * sx)).scaled(v3(0.13, 0.3, 0.05)).rotated(rz(0.12)));
        }
    }
    // spins, dances and tumbles move the whole pet
    let moves = stance(pet);
    if pet.dancing() || pet.thrown || matches!(pet.trick, Some((Trick::Spin, _))) {
        let turn = Quat::axis_angle(Vec3::Z, moves.roll) * Quat::axis_angle(Vec3::Y, moves.yaw);
        let middle = v3(0.0, 0.72, 0.0);
        for n in &mut s.nodes {
            n.pos = middle + turn.rotate(n.pos - middle) + v3(0.0, moves.lift, 0.0);
            n.rot = turn * n.rot;
        }
    }
    aim(&mut s);
    s
}

fn aim(s: &mut Scene) {
    s.camera.pos = v3(0.0, 0.95, 4.0);
    s.camera.yaw = 0.0;
    s.camera.pitch = -0.04;
    s.camera.fov = 44f32.to_radians();
}

/// How the pet is holding itself: which clip a model should play, and how it is turned, leaning and off the ground.
pub fn stance(pet: &Pet) -> Stance {
    let t = pet.age;
    // a model stands a little side on, toward where it last walked: most of them read badly head on
    let look = pet.facing * 0.55 + pet.gaze.0 * 0.45;
    let mut s = Stance { speed: 1.0, yaw: look, ..Default::default() };
    match pet.state {
        State::Idle => {}
        State::Walk(d) => {
            s.motion = if pet.hurry > 1.5 && pet.goal.is_some() { Motion::Run } else { Motion::Walk };
            s.yaw = d * 1.15;
        }
        State::Sleep => {
            s = Stance { speed: 0.15, yaw: pet.facing * 0.9, squash: -0.3 + (t * 1.1).sin() * 0.025, ..s };
        }
        State::Hop => {
            s = Stance { motion: Motion::Attack, lift: pet.hop_height() * 0.45, ..s };
        }
        State::Held => {
            s = Stance { motion: Motion::Walk, speed: 1.8, lift: 0.2, ..s };
        }
        State::Fall(_) => {
            s = Stance { motion: Motion::Walk, speed: 2.0, ..s };
            if pet.thrown {
                s.roll = t * 9.0 * if pet.vx < 0.0 { 1.0 } else { -1.0 };
            }
        }
    }
    if pet.dancing() {
        s = Stance { motion: Motion::Walk, speed: 1.4, yaw: (t * 1.75).sin() * 0.7, roll: (t * 3.5).sin() * 0.16, lift: (t * 7.0).sin().abs() * 0.16, squash: 0.0 };
    }
    match pet.trick {
        Some((Trick::Spin, left)) => s.yaw = (1.0 - left / Trick::Spin.seconds()) * std::f32::consts::TAU,
        Some((Trick::Sit, _)) => s.squash = -0.22,
        _ => {}
    }
    s
}

/// Render the pet with a real alpha channel (see the module notes). Returns straight-alpha RGBA.
pub fn render_rgba(pet: &Pet, renderer: &mut Renderer, black: &mut Framebuffer, white: &mut Framebuffer) -> Vec<u8> {
    renderer.render(&pet_scene(pet, 0.0), black);
    renderer.render(&pet_scene(pet, 1.0), white);
    with_alpha(black, white)
}

/// The same for a pet made from a model file.
pub fn render_model_rgba(model: &mut ModelPet, pet: &Pet, renderer: &mut Renderer, black: &mut Framebuffer, white: &mut Framebuffer) -> Vec<u8> {
    let scene = model.pose(stance(pet), pet.age);
    aim(scene);
    for (key, into) in [(0.0, &mut *black), (1.0, &mut *white)] {
        scene.sky = Sky { zenith: [key; 3], horizon: [key; 3], ground: [key; 3], sun: v3(0.0, -1.0, 0.0) };
        renderer.render(scene, into);
    }
    with_alpha(black, white)
}

/// The straight-alpha picture hidden in a render on black and one on white.
fn with_alpha(black: &Framebuffer, white: &Framebuffer) -> Vec<u8> {
    let mut out = Vec::with_capacity(black.pixels().len() * 4);
    for (b, w) in black.pixels().iter().zip(white.pixels()) {
        let da = [(w.0 as f32 - b.0 as f32), (w.1 as f32 - b.1 as f32), (w.2 as f32 - b.2 as f32)];
        let alpha = (1.0 - (da[0] + da[1] + da[2]) / (3.0 * 255.0)).clamp(0.0, 1.0);
        if alpha < 0.004 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let un = |c: u8| ((c as f32 / alpha).round().clamp(0.0, 255.0)) as u8;
            out.extend_from_slice(&[un(b.0), un(b.1), un(b.2), (alpha * 255.0).round() as u8]);
        }
    }
    out
}

/// The mini game being played.
#[derive(Clone, Debug)]
pub enum Game {
    Catch(Catch),
    Chase(Chase),
    Hide(Hide),
}

/// What it is drawn as, if not its own shapes.
enum Costume {
    Model(Box<ModelPet>),
    Sprites(Box<SpritePet>),
}

impl Costume {
    fn load(path: &Path) -> Result<Costume, String> {
        if SpritePet::is_one(path) {
            SpritePet::load(path).map(|p| Costume::Sprites(Box::new(p)))
        } else {
            ModelPet::load(path).map(|m| Costume::Model(Box::new(m)))
        }
    }

    fn name(&self) -> &str {
        match self {
            Costume::Model(m) => &m.name,
            Costume::Sprites(p) => &p.name,
        }
    }

    fn path(&self) -> &Path {
        match self {
            Costume::Model(m) => &m.path,
            Costume::Sprites(p) => &p.path,
        }
    }
}

/// Which of a sprite sheet's animations suits what the pet is doing.
fn sprite_act(pet: &Pet, thinking: bool, oops: bool, pleased: bool) -> Act {
    match pet.state {
        State::Walk(d) if d > 0.0 => Act::WalkRight,
        State::Walk(_) => Act::WalkLeft,
        State::Hop => Act::Jump,
        State::Held => Act::Held,
        State::Fall(_) => Act::Fall,
        State::Sleep => Act::Sleep,
        State::Idle if pet.dancing() => Act::Wave,
        State::Idle if matches!(pet.trick, Some((Trick::Sit, _))) => Act::Sit,
        State::Idle if thinking => Act::Think,
        State::Idle if oops => Act::Oops,
        State::Idle if pleased => Act::Wave,
        State::Idle => Act::Idle,
    }
}

fn render_sprite(sprites: &SpritePet, pet: &Pet, act: Act, size: (usize, usize)) -> Vec<u8> {
    let s = stance(pet);
    let (cell, flip) = sprites.frame(act, pet.age);
    let turn = if matches!(pet.trick, Some((Trick::Spin, _))) { s.yaw.cos() } else { 1.0 };
    // the sheet has its own sitting and resting, so only a little squash
    let squash = match act {
        Act::Sleep => -0.1 + (pet.age * 1.1).sin() * 0.02,
        Act::Sit => -0.08,
        _ => 0.0,
    };
    sprites.draw(cell, flip, size, squash, turn, s.roll, s.lift * 0.5)
}

/// The picture of a pet wearing a sprite sheet (used by the screenshots).
pub fn render_sprite_rgba(sprites: &SpritePet, pet: &Pet, size: (usize, usize)) -> Vec<u8> {
    render_sprite(sprites, pet, sprite_act(pet, false, false, false), size)
}

/// What the picture was last drawn from; while it is unchanged the picture is used again.
type Pose = (Look, u8, i64, i64, i32, i32, bool, u8, u32);

/// The pet as it is drawn: time moves in steps (more of them when it is moving about) so that a still pet is not
/// drawn again for every frame the screen shows.
fn pose_of(pet: &Pet) -> (Pose, Pet) {
    let (kind, rate) = match pet.state {
        State::Idle => (0, 12.0),
        State::Walk(d) => (if d > 0.0 { 1 } else { 2 }, 20.0),
        State::Sleep => (3, 8.0),
        State::Hop => (4, 24.0),
        State::Held => (5, 20.0),
        State::Fall(_) => (6, 20.0),
    };
    let dancing = pet.dancing();
    let spinning = matches!(pet.trick, Some((Trick::Spin, _)));
    let rate = if dancing || spinning || pet.thrown { 24.0 } else { rate };
    let trick = match pet.trick {
        Some((Trick::Sit, _)) => 1,
        Some((Trick::Spin, _)) => 2,
        _ if dancing => 3,
        _ if pet.thrown => 4,
        _ => 0,
    };
    let age = (pet.age * rate).floor();
    let timer = if pet.state == State::Hop { (pet.timer * rate).floor() } else { 0.0 };
    let gaze = ((pet.gaze.0 * 16.0).round(), (pet.gaze.1 * 16.0).round());
    let mut p = pet.clone();
    p.age = age / rate;
    if pet.state == State::Hop {
        p.timer = timer / rate;
    }
    p.gaze = (gaze.0 / 16.0, gaze.1 / 16.0);
    ((pet.look, kind, age as i64, timer as i64, gaze.0 as i32, gaze.1 as i32, pet.focus, trick, 0), p)
}

/// A white heart to be tinted, with soft edges.
fn heart() -> Image {
    const N: u32 = 48;
    let inside = |px: f32, py: f32| {
        let (x, y) = ((px / N as f32 - 0.5) * 2.5, (0.56 - py / N as f32) * 2.5);
        let a = x * x + y * y - 1.0;
        a * a * a - x * x * y * y * y <= 0.0
    };
    let mut rgba = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let hits = (0..16).filter(|i| inside(x as f32 + (i % 4) as f32 * 0.25 + 0.125, y as f32 + (i / 4) as f32 * 0.25 + 0.125)).count();
            rgba.extend([255, 255, 255, (hits * 255 / 16) as u8]);
        }
    }
    Image { width: N, height: N, rgba }
}

/// Break `text` into lines no wider than `max`.
fn wrap(text: &str, max: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if width(&format!("{l} {word}")) <= max => {
                l.push(' ');
                l.push_str(word);
            }
            _ => {
                // a word wider than a whole line (an address, a path) is cut
                let mut rest = word;
                while width(rest) > max && rest.chars().nth(1).is_some() {
                    let cut = rest.char_indices().map(|(i, _)| i).skip(1).take_while(|&i| width(&rest[..i]) <= max).last();
                    let cut = cut.unwrap_or_else(|| rest.chars().next().map_or(rest.len(), char::len_utf8));
                    lines.push(rest[..cut].to_string());
                    rest = &rest[cut..];
                }
                lines.push(rest.to_string());
            }
        }
    }
    lines
}

/// Whether what was typed is a yes, a no, or neither.
fn confirmation(text: &str) -> Option<bool> {
    match text.trim_end_matches(['!', '.']).to_ascii_lowercase().as_str() {
        "yes" | "y" | "yes please" | "do it" => Some(true),
        "no" | "n" | "no thanks" | "don't" | "cancel" => Some(false),
        _ => None,
    }
}

/// "Mochi, build" is "build".
fn without_name<'a>(typed: &'a str, name: &str) -> &'a str {
    match typed.get(..name.len()) {
        Some(start) if start.eq_ignore_ascii_case(name) && typed[name.len()..].starts_with([',', ':', ' ']) => typed[name.len()..].trim_start_matches([',', ':', ' ']),
        _ => typed,
    }
}

pub struct CompanionApp {
    pub pet: Pet,
    scale: f32,
    wander: bool,
    renderer: Renderer,
    black: Framebuffer,
    white: Framebuffer,
    cmds: Vec<WindowCommand>,
    /// Where we last told the window to be.
    commanded: Option<(i32, i32)>,
    /// The last places we told it to be: the system reports positions a little late.
    recent: std::collections::VecDeque<(i32, i32)>,
    can_move: bool,
    drag_from: Option<(f32, f32)>,
    quit: bool,
    activity: Activity,
    watch: bool,
    tray: bool,
    hidden: bool,
    /// What to run at login (the arguments after the program name); `None` hides the menu item.
    pub login_args: Option<Vec<String>>,
    /// Name, look, counts: kept between runs.
    pub memory: Memory,
    listener: Option<bus::Listener>,
    /// A small pop when it is poked (silent unless the program gives it a sound card).
    pub music: cstlo_audio::Music,
    bus_dir: Option<PathBuf>,
    save_in: f32,
    /// Which of several pets this is (0 for the first): decides where its window opens.
    index: usize,
    /// The mini game in progress, if any.
    pub game: Option<Game>,
    /// The menu is showing the choice of games.
    play_menu: bool,
    /// The menu was asked for (right-click), so it has the row of looks too.
    more_menu: bool,
    /// A long press opened the menu: the finger's release is not a click.
    swallow_click: bool,
    social: Social,
    /// Where it is walking to on account of another pet, and what to do on getting there.
    on_arrival: Option<Plan>,
    /// A greeting to give back shortly.
    reply: Option<(f32, String)>,
    /// Until it next tells the other pets where it is.
    say_where_in: f32,
    notice: Option<Notice>,
    /// Seconds of the snack still to be munched.
    eating: f32,
    stroke_wait: f32,
    complain_in: f32,
    care_save_in: f32,
    /// Unix time, moved on as it runs.
    now_unix: f64,
    drawn: Option<(Pose, Vec<u8>)>,
    /// How many times the picture has really been rendered.
    pub renders: u64,
    /// The model or sprite sheet it is wearing, if any, and how many times that has changed.
    model: Option<Costume>,
    model_serial: u32,
    /// What is being typed to it, and how long that waits before it is forgotten.
    typed: String,
    typed_for: f32,
    stroking: Stroking,
    /// Seconds of hearts still to float up.
    hearts: f32,
    petting_wait: f32,
    /// How much the wheel has been turned over it.
    scratch: f32,
    /// A file is being held over it.
    hovering: bool,
    /// Called over to the pointer and on the way.
    coming: bool,
    /// The folder with `commands.txt`; none means it runs nothing.
    config: Option<PathBuf>,
    ai: Option<Ai>,
    /// Commands that have not reported back yet.
    running: Vec<(Action, Receiver<commands::Outcome>)>,
    /// Something an AI suggested, waiting for a yes, and for how much longer.
    asking: Option<(Action, f32)>,
    oops_for: f32,
}

impl CompanionApp {
    pub fn new(seed: u32, scale: f32, wander: bool) -> CompanionApp {
        let scale = scale.clamp(0.5, 3.0);
        let win = (WIN.0 * scale, WIN.1 * scale);
        let (pw, ph) = ((PIC.0 * scale) as usize, (PIC.1 * scale) as usize);
        CompanionApp {
            pet: Pet::new(seed, win),
            scale,
            wander,
            renderer: Renderer { supersample: 2, ..Default::default() },
            black: Framebuffer::new(pw, ph),
            white: Framebuffer::new(pw, ph),
            cmds: vec![],
            commanded: None,
            recent: Default::default(),
            can_move: false,
            drag_from: None,
            quit: false,
            activity: Activity::default(),
            watch: true,
            tray: true,
            hidden: false,
            login_args: None,
            memory: Memory::load(Settings::in_memory(), "Mochi", Look::variety(0), 0),
            listener: None,
            music: cstlo_audio::Music::silent(),
            bus_dir: None,
            save_in: 5.0,
            index: 0,
            game: None,
            play_menu: false,
            more_menu: false,
            swallow_click: false,
            social: Social::default(),
            on_arrival: None,
            reply: None,
            say_where_in: 0.0,
            notice: None,
            eating: 0.0,
            stroke_wait: 0.0,
            complain_in: 30.0,
            care_save_in: 60.0,
            now_unix: 0.0,
            drawn: None,
            renders: 0,
            model: None,
            model_serial: 0,
            typed: String::new(),
            typed_for: 0.0,
            stroking: Stroking::default(),
            hearts: 0.0,
            petting_wait: 0.0,
            scratch: 0.0,
            hovering: false,
            coming: false,
            config: None,
            ai: None,
            running: vec![],
            asking: None,
            oops_for: 0.0,
        }
    }

    /// Let it run what `commands.txt` in `config_dir` lists, and talk to an AI if one is set up.
    #[must_use]
    pub fn with_commands(mut self, config_dir: Option<PathBuf>, ai: Option<Ai>) -> Self {
        self.config = config_dir;
        self.ai = ai;
        self
    }

    /// Give it a name and a memory: reads `pet-<name>.cfg` from `settings` (first time it uses `Look::variety(index)`),
    /// greets according to how long it has been, and listens to the board in `bus_dir` for the widgets.
    #[must_use]
    pub fn with_identity(mut self, name: &str, index: usize, settings: Settings, bus_dir: Option<PathBuf>, now_unix: i64) -> Self {
        self.memory = Memory::load(settings, name, Look::variety(index), now_unix);
        self.now_unix = now_unix as f64;
        self.pet.look = self.memory.look;
        self.index = index;
        let hello = self.memory.visit(now_unix);
        self.pet.speak(&hello);
        self.listener = bus_dir.as_deref().map(|d| {
            let mut l = bus::Listener::open(d);
            l.ignore_own = false;
            l
        });
        self.bus_dir = bus_dir;
        if let Some(path) = self.memory.model.clone() {
            match Costume::load(&path) {
                Ok(m) => self.put_on(m),
                Err(e) => {
                    eprintln!("could not put the model back on: {e}");
                    self.pet.speak("I can't find my costume.");
                }
            }
        }
        self.memory.save();
        self
    }

    fn put_on(&mut self, model: Costume) {
        self.model = Some(model);
        self.model_serial += 1;
    }

    /// Become the model or sprite pet in this file or folder (and remember it). The error is for the terminal; the pet says its own.
    pub fn wear(&mut self, path: &std::path::Path) -> Result<(), String> {
        match Costume::load(path) {
            Ok(m) => {
                let say = match &m {
                    Costume::Model(m) => format!("Look, I'm a {}!", m.name),
                    Costume::Sprites(p) => format!("Now I look like {}!", p.name),
                };
                self.memory.set_model(Some(m.path().to_path_buf()));
                self.memory.save();
                self.put_on(m);
                self.pet.hop();
                self.pet.speak(&say);
                Ok(())
            }
            Err(e) => {
                self.pet.speak("I can't wear that one.");
                Err(e)
            }
        }
    }

    /// Back to its own shape.
    pub fn take_off(&mut self) {
        self.model = None;
        self.model_serial += 1;
        self.memory.set_model(None);
        self.memory.save();
    }

    pub fn wearing(&self) -> Option<&str> {
        self.model.as_ref().map(Costume::name)
    }

    /// Stroked: hearts, and it likes it.
    fn petted(&mut self, line: Option<&str>) {
        self.hearts = 1.8;
        self.pet.attend(2.5);
        if self.petting_wait > 0.0 {
            return;
        }
        self.petting_wait = 3.0;
        self.memory.care.stroke();
        self.memory.care.stroke();
        let line = if self.pet.asleep() {
            "Mmm..."
        } else if let Some(line) = line {
            line
        } else if self.model.is_some() {
            "Hehe!"
        } else {
            match self.pet.look.species {
                Species::Cat => "Purrrr...",
                Species::Bunny => "*nose wiggle*",
                Species::Bear => "Mmm, nice.",
                Species::Robot => "Bzz-beep!",
                Species::Blob => "Hehe!",
            }
        };
        self.pet.speak(line);
    }

    /// Do what was typed (or picked from a menu).
    pub fn command(&mut self, c: Command) {
        use Command::*;
        if self.pet.asleep() && matches!(c, Sit | Jump | Spin | Dance | Come | Go | Name | Hello) {
            self.wake();
        }
        self.pet.menu = 0.0;
        match c {
            Hello => {
                self.pet.hop();
                self.pet.speak("Hi!");
            }
            Name => {
                self.pet.hop();
                self.pet.speak("Yes?");
            }
            Sit => {
                self.pet.do_trick(Trick::Sit);
                self.pet.speak("Like this?");
            }
            Jump => {
                self.pet.trick = None;
                self.pet.hop();
                self.pet.speak("Hup!");
            }
            Spin => {
                self.pet.do_trick(Trick::Spin);
                self.pet.speak("Wheee!");
            }
            Dance => {
                self.pet.do_trick(Trick::Dance);
                self.pet.speak("Watch this!");
            }
            Sleep => self.pet.sleep(),
            Wake => {
                self.wake();
                self.pet.speak("Morning!");
            }
            Come => {
                if self.activity.available && self.can_move {
                    let x = self.activity.cursor.0 as f32 - self.pet.win.0 * 0.5;
                    self.pet.trick = None;
                    self.pet.go_to(x, 2.0);
                    self.coming = true;
                    self.pet.speak("Coming!");
                } else {
                    self.pet.speak("I can't see where you are.");
                }
            }
            Stay => {
                self.wander = false;
                self.pet.attend(1.0);
                self.pet.speak("Staying.");
            }
            Go => {
                self.wander = true;
                self.pet.trick = None;
                self.pet.speak("Off I go.");
            }
            Feed => self.feed(),
            Catch => self.start_game(Game::Catch(Default::default())),
            Chase => self.start_game(Game::Chase(Default::default())),
            Hide => self.start_game(Game::Hide(Default::default())),
            Praise => {
                self.petting_wait = 0.0;
                self.petted(Some("Yay!"));
                self.pet.hop();
            }
            HowAreYou => self.how_are_you(),
            Bye => self.pet.speak("Bye? I'll be right here."),
            Help => {
                let book = self.book();
                if book.list.is_empty() {
                    self.pet.speak("Try: sit, spin, dance, jump, come, stay");
                } else {
                    let names: Vec<&str> = book.list.iter().take(8).map(|c| c.0.as_str()).collect();
                    let open = if book.allow_open { ", open ..." } else { "" };
                    self.tell(&format!("Tricks: sit, spin, dance. I can run: {}{open}", names.join(", ")));
                }
            }
        }
    }

    /// Enter was pressed on something typed.
    fn submit(&mut self) {
        let typed = std::mem::take(&mut self.typed);
        let typed = typed.trim();
        if let Some((action, _)) = self.asking.take() {
            match confirmation(typed) {
                Some(true) => return self.run(action),
                Some(false) => return self.pet.speak("Okay, I won't."),
                // anything else drops the question and is taken as usual
                None => self.pet.say = None,
            }
        }
        if let Some(c) = tricks::parse(typed, &self.memory.name) {
            return self.command(c);
        }
        let book = self.book();
        match book.read(without_name(typed, &self.memory.name)) {
            Asked::Do(action) => return self.run(action),
            Asked::Refused(why) => return self.tell(&why),
            Asked::Nothing => {}
        }
        if self.ai.is_some() {
            self.ask(typed, &book);
        } else {
            self.pet.speak("I don't know that one. Try 'help'.");
        }
    }

    /// `commands.txt` as it is now, so an edit counts at once.
    fn book(&self) -> Book {
        let Some(dir) = &self.config else { return Book::default() };
        let book = Book::load(&Book::file(dir));
        for p in &book.problems {
            eprintln!("commands.txt {p}");
        }
        book
    }

    /// Say something long enough to be read.
    fn tell(&mut self, text: &str) {
        let secs = (text.chars().count() as f32 * 0.07).clamp(3.5, 12.0);
        self.pet.say = Some((text.to_string(), secs));
    }

    fn run(&mut self, action: Action) {
        if self.running.len() >= 4 {
            return self.pet.speak("One thing at a time!");
        }
        self.wake();
        eprintln!("pet: {}", action.describe());
        match &action {
            Action::Run { name, .. } => self.tell(&format!("On it: {name}")),
            Action::Open(_) => self.pet.speak("Opening..."),
        }
        self.pet.hop();
        let rx = commands::start(&action);
        self.running.push((action, rx));
    }

    fn finished(&mut self, action: &Action, outcome: commands::Outcome) {
        use commands::Outcome::*;
        let say = match (action, outcome) {
            (Action::Run { name, .. }, Done { ok: true, text }) if text.is_empty() => format!("{name}: done!"),
            (Action::Run { name, .. }, Done { ok: true, text }) => format!("{name}: {text}"),
            (Action::Run { name, .. }, Done { ok: false, text }) => {
                self.oops_for = 3.0;
                format!("{name} failed. {text}")
            }
            (Action::Run { name, .. }, StillGoing) => format!("{name} is still going."),
            (Action::Open(_), Done { ok: true, .. }) => "There you go.".into(),
            (Action::Open(_), Done { text, .. }) => {
                self.oops_for = 3.0;
                if text.is_empty() { "That didn't open.".into() } else { text }
            }
            (Action::Open(_), StillGoing) => return,
        };
        self.tell(&say);
    }

    fn ask(&mut self, typed: &str, book: &Book) {
        let names: Vec<String> = book.list.iter().map(|c| c.0.clone()).collect();
        let system = ai::system_prompt(&self.memory.name, &names, book.allow_open);
        let Some(ai) = &mut self.ai else { return };
        if ai.ask(&system, typed) {
            self.pet.say = Some(("Hmm...".into(), 60.0));
        } else {
            self.pet.speak("One moment, still thinking.");
        }
    }

    /// The AI's answer: say it, and if it suggests a command it is allowed to, ask before doing it.
    fn answered(&mut self, got: Result<String, String>) {
        let reply = match got {
            Ok(reply) => reply,
            Err(e) => {
                eprintln!("AI: {e}");
                self.oops_for = 3.0;
                return self.tell(&e);
            }
        };
        let (said, run) = ai::split_run(&reply);
        let action = run.and_then(|r| match self.book().read(&r) {
            Asked::Do(action) => {
                // what is asked about must be readable as it really is: short enough to show whole, and for an
                // address, no letters that only look like other letters
                let unclear = match &action {
                    Action::Open(commands::Target::Web(url)) => !url.is_ascii() || action.describe().len() > SUGGESTED_MAX,
                    Action::Open(_) => action.describe().chars().count() > SUGGESTED_MAX,
                    Action::Run { .. } => false,
                };
                (!unclear).then_some(action)
            }
            _ => None,
        });
        match action {
            Some(action) => {
                self.pet.say = None;
                self.asking = Some((action, ASK_WAITS));
                self.pet.hop();
            }
            None if said.is_empty() => self.pet.speak("I can't do that one."),
            None => self.tell(&said),
        }
    }

    fn type_in(&mut self, text: &str) {
        let room = TYPED_MAX.saturating_sub(self.typed.chars().count());
        self.typed.extend(text.chars().filter(|c| !c.is_control()).take(room));
        if self.typed.trim().is_empty() {
            self.typed.clear();
            return;
        }
        self.typed_for = 8.0;
        self.pet.attend(2.0);
    }

    /// A file was let go on it. Only its name is looked at, unless it is something to wear.
    fn given(&mut self, path: &std::path::Path) {
        self.hovering = false;
        // a sprite pet: its folder, or a .json that reads as one
        if SpritePet::is_one(path) && (path.is_dir() || SpritePet::load(path).is_ok()) {
            if let Err(e) = self.wear(path) {
                eprintln!("could not wear that pet: {e}");
            }
            return;
        }
        let treat = tricks::treat(path, path.is_dir());
        if treat == Treat::Model {
            if let Err(e) = self.wear(path) {
                eprintln!("could not wear that model: {e}");
            }
            return;
        }
        self.wake();
        match treat {
            Treat::Song => {
                self.pet.do_trick(Trick::Dance);
                self.pet.speak("A song! Dance time.");
            }
            Treat::Picture => {
                self.pet.hop();
                self.pet.speak("*sniff* A nice picture!");
            }
            Treat::Folder => {
                self.pet.hop();
                self.pet.speak("A whole folder of smells!");
            }
            Treat::Other(ext) => {
                self.pet.hop();
                let say = if ext.is_empty() { "*sniff sniff* Hmm!".to_string() } else { format!("*sniff* A .{ext} file.") };
                self.pet.speak(&say);
            }
            Treat::Model => {}
        }
    }

    /// Whether a place in the window is on the pet.
    fn on_pet(&self, pos: (f32, f32)) -> bool {
        let (ox, oy) = self.pic_origin();
        let (w, h) = (PIC.0 * self.scale, PIC.1 * self.scale);
        (ox + w * 0.12..ox + w * 0.88).contains(&pos.0) && (oy + h * 0.18..oy + h * 0.96).contains(&pos.1)
    }

    /// Change the look without the pet remarking on it (used for the command line).
    pub fn set_look_quietly(&mut self, look: Look) {
        self.pet.look = look;
        self.memory.set_look(look);
        self.memory.save();
    }

    fn set_look(&mut self, look: Look) {
        self.pet.look = look;
        self.memory.set_look(look);
        self.memory.save();
        let say = format!("Now I'm a {}.", look.describe());
        self.pet.speak(&say);
    }

    /// Remark now and then on the computer being busy or short of memory (Linux).
    #[must_use]
    pub fn with_system_watch(mut self) -> Self {
        self.notice = Some(Notice::default());
        self
    }

    fn wake(&mut self) {
        if self.pet.asleep() {
            self.pet.state = State::Hop;
            self.pet.timer = 0.5;
        }
    }

    pub fn feed(&mut self) {
        self.wake();
        if self.memory.care.feed() {
            self.eating = 2.0;
            self.pet.hop();
            self.pet.speak("Nom nom!");
            self.music.sfx_at("pop", 0.5);
        } else {
            self.pet.speak("No thanks, I'm full.");
        }
        self.save_care();
    }

    fn save_care(&mut self) {
        let care = self.memory.care;
        self.memory.set_care(care, self.now_unix as i64);
    }

    /// Right-click: open the menu (with the looks) or put it away, without bothering the pet. Not during a game.
    fn toggle_menu(&mut self) {
        if self.game.is_some() {
            return;
        }
        if self.pet.menu > 0.0 && self.more_menu {
            self.pet.menu = 0.0;
        } else {
            self.more_menu = true;
            self.play_menu = false;
            self.pet.menu = MENU_STAYS;
            self.pet.goal = None;
        }
    }

    fn how_are_you(&mut self) {
        let c = self.memory.care;
        let say = match c.mood() {
            Mood::Hungry => "I'm hungry!".to_string(),
            Mood::Tired => "So sleepy...".to_string(),
            Mood::Lonely => "A bit lonely. Play?".to_string(),
            m => format!("I'm {}!", m.word()),
        };
        self.pet.speak(&say);
    }

    pub fn start_game(&mut self, game: Game) {
        if self.pet.focus {
            self.pet.speak("After the focus session!");
            return;
        }
        if matches!(game, Game::Chase(_)) && !(self.activity.available && self.can_move) {
            self.pet.speak("I can't chase the pointer here.");
            return;
        }
        if matches!(game, Game::Hide(_)) && !self.can_move {
            self.pet.speak("I can't go and hide here.");
            return;
        }
        if self.memory.care.energy < 20.0 {
            self.pet.speak("Too sleepy to play...");
            return;
        }
        self.wake();
        self.pet.goal = None;
        self.pet.menu = 0.0;
        self.play_menu = false;
        self.on_arrival = None;
        self.pet.speak(match game {
            Game::Catch(_) => "Toss me the ball!",
            Game::Chase(_) => "I'll get your pointer!",
            Game::Hide(_) => "Close your eyes!",
        });
        self.game = Some(game);
    }

    fn end_game(&mut self, say: &str) {
        self.game = None;
        self.pet.goal = None;
        if !say.is_empty() {
            self.pet.speak(say);
        }
        self.save_care();
    }

    fn toss(&mut self) {
        let (r1, r2) = (self.pet.roll(), self.pet.roll());
        if let Some(Game::Catch(c)) = &mut self.game {
            if !c.flying {
                c.toss(r1, r2);
                self.pet.say = None;
            }
        }
    }

    fn found(&mut self) {
        let quick = matches!(&self.game, Some(Game::Hide(h)) if h.time < 10.0);
        self.memory.care.played(12.0);
        self.pet.hop();
        self.end_game(if quick { "You found me! So fast!" } else { "You found me!" });
    }

    fn step_game(&mut self, dt: f32) {
        // picked up, sent to sleep or called to focus: the game is over
        if self.game.is_some() && (matches!(self.pet.state, State::Held | State::Fall(_) | State::Sleep) || self.pet.focus) {
            self.game = None;
            self.pet.goal = None;
            return;
        }
        let (win, x, y) = (self.pet.win, self.pet.x, self.pet.y);
        match &mut self.game {
            None => {}
            Some(Game::Catch(c)) => {
                self.pet.timer = self.pet.timer.max(1.0); // stand still
                match c.step(dt) {
                    Outcome::None => {}
                    Outcome::Caught => {
                        let n = c.score;
                        self.memory.care.played(3.0);
                        let best = self.memory.caught(n);
                        self.pet.hop();
                        if n >= 10 {
                            self.end_game("Ten in a row! I'm amazing.");
                        } else {
                            let say = if best && n > 1 { format!("{n}! A new best!") } else { format!("Got it! {n}") };
                            self.pet.speak(&say);
                        }
                    }
                    Outcome::Missed => self.pet.speak("Aw, missed."),
                    Outcome::Over => self.end_game(""),
                }
            }
            Some(Game::Chase(c)) => {
                let cursor = (self.activity.cursor.0 as f32, self.activity.cursor.1 as f32);
                match c.step(dt, x + win.0 * 0.5, y, cursor) {
                    Outcome::Caught => {
                        self.memory.care.played(5.0);
                        self.pet.goal = None;
                        self.pet.hop();
                        self.pet.speak("Got you!");
                    }
                    Outcome::Over => {
                        let tags = c.tags;
                        self.end_game(if tags > 0 { "Phew! That was fun." } else { "You're too quick!" });
                    }
                    _ if !c.resting() => self.pet.go_to(cursor.0 - win.0 * 0.5, 2.6),
                    _ => self.pet.timer = self.pet.timer.max(0.5),
                }
            }
            Some(Game::Hide(h)) => {
                self.pet.timer = self.pet.timer.max(1.0);
                let before = h.time;
                if h.step(dt) {
                    let (left, width) = (self.pet.screen.0, (self.pet.screen.2 - win.0).max(1.0));
                    self.pet.x = left + self.pet.roll() * width;
                    self.pet.say = None;
                } else if !h.hidden() {
                    let count = |t: f32| (play::COUNT_SECONDS - t).ceil() as u32;
                    if before >= 0.8 && count(h.time) != count(before) {
                        self.pet.speak(&format!("{}...", count(h.time)));
                    }
                } else if h.given_up() {
                    self.memory.care.played(4.0);
                    self.pet.hop();
                    self.end_game("Here I am!");
                } else if (before / 9.0) as u32 != (h.time / 9.0) as u32 {
                    self.pet.speak("*giggle*");
                }
            }
        }
    }

    fn send(&self, kind: &str, text: &str) {
        if let Some(dir) = &self.bus_dir {
            let _ = bus::send(dir, kind, text);
        }
    }

    /// Messages between pets.
    fn hear_pets(&mut self, kind: &str, text: &str) {
        let me = self.memory.name.clone();
        match kind {
            social::AT => self.social.heard_at(&me, text),
            // another program (a Tauri companion, say) asks the pets to say something
            "pet-say" => {
                if !self.pet.asleep() && !self.pet.focus && self.game.is_none() && self.typed.is_empty() && !text.trim().is_empty() {
                    let text: String = text.chars().take(100).collect();
                    self.tell(&text);
                }
            }
            social::HELLO | social::TAG => {
                let Some(from) = text.strip_suffix(&format!(" {me}")) else { return };
                if self.pet.asleep() || self.pet.focus || self.game.is_some() {
                    return;
                }
                if kind == social::HELLO {
                    self.reply = Some((1.0, format!("Hi, {from}!")));
                } else {
                    // tagged: run the other way
                    let other = self.social.friends.get(from).map_or(self.pet.x + 1.0, |f| f.x);
                    let away = if other > self.pet.x { -320.0 } else { 320.0 };
                    let (left, right) = (self.pet.screen.0, self.pet.screen.0 + self.pet.screen.2 - self.pet.win.0);
                    let to = if (left..=right).contains(&(self.pet.x + away)) { self.pet.x + away } else { self.pet.x - away };
                    self.pet.go_to(to, 2.4);
                    self.pet.speak("Eek! Can't catch me!");
                }
            }
            _ => {}
        }
    }

    fn step_social(&mut self, dt: f32) {
        self.social.step(dt);
        self.say_where_in -= dt;
        if self.say_where_in <= 0.0 && self.can_move {
            self.say_where_in = if self.social.friends.is_empty() { 5.0 } else { 2.0 };
            self.send(social::AT, &social::at_text(&self.memory.name, self.pet.x, self.pet.asleep()));
        }
        if let Some((t, say)) = &mut self.reply {
            *t -= dt;
            if *t <= 0.0 {
                let say = say.clone();
                self.reply = None;
                self.pet.hop();
                self.pet.speak(&say);
            }
        }
        if std::mem::take(&mut self.pet.arrived) {
            match self.on_arrival.take() {
                Some(Plan::Snuggle(name, _)) => {
                    self.pet.state = State::Sleep;
                    self.pet.timer = 0.0;
                    self.pet.speak(&format!("*snuggles up to {name}*"));
                }
                Some(Plan::Visit(name, _)) => {
                    self.pet.hop();
                    self.pet.speak(&format!("There you are, {name}!"));
                }
                Some(Plan::Tag(_)) => {
                    self.pet.hop();
                    self.pet.speak("Got you!");
                }
                _ => {}
            }
        }
        let busy = self.pet.trick.is_some() || self.pet.music > 0.0 || !self.typed.is_empty();
        let free = !busy && self.game.is_none() && self.pet.goal.is_none() && !self.pet.focus && self.pet.alert <= 0.0 && self.pet.menu <= 0.0 && self.pet.state == State::Idle;
        if !free || !self.can_move || !self.wander {
            return;
        }
        let roll = self.pet.roll();
        let me = self.memory.name.clone();
        match self.social.decide(self.pet.x, self.pet.win.0, self.memory.care.energy, roll) {
            Some(Plan::Greet(name)) => {
                self.send(social::HELLO, &format!("{me} {name}"));
                self.pet.hop();
                self.pet.speak(&format!("Hi, {name}!"));
            }
            Some(Plan::Tag(name)) => {
                self.send(social::TAG, &format!("{me} {name}"));
                if let Some(f) = self.social.friends.get(&name) {
                    self.pet.go_to(f.x, 1.8);
                    self.pet.speak(&format!("Tag, {name}! You're it!"));
                    self.on_arrival = Some(Plan::Tag(name));
                }
            }
            Some(plan @ (Plan::Visit(_, x) | Plan::Snuggle(_, x))) => {
                self.pet.go_to(x, 1.2);
                if let Plan::Visit(name, _) = &plan {
                    self.pet.speak(&format!("Wait for me, {name}!"));
                }
                self.on_arrival = Some(plan);
            }
            None => {}
        }
    }

    fn step_care(&mut self, dt: f32) {
        self.now_unix += dt as f64;
        self.memory.care.pass(dt, self.pet.asleep());
        self.eating = (self.eating - dt).max(0.0);
        self.stroke_wait = (self.stroke_wait - dt).max(0.0);
        let mood = self.memory.care.mood();
        self.pet.nap_above = if mood == Mood::Tired { 0.55 } else { 0.93 };
        self.care_save_in -= dt;
        if self.care_save_in <= 0.0 || self.quit {
            self.care_save_in = 60.0;
            self.save_care();
        }
        self.complain_in -= dt;
        if self.complain_in <= 0.0 && !self.pet.focus && !self.pet.asleep() && self.game.is_none() && self.pet.say.is_none() {
            self.complain_in = 600.0;
            match mood {
                Mood::Hungry => self.pet.speak("My tummy is rumbling..."),
                Mood::Lonely => self.pet.speak("Play with me?"),
                Mood::Tired => self.pet.speak("*yawn*"),
                _ => {}
            }
        }
    }

    fn poked(&mut self) {
        self.music.sfx_at("pop", 0.6);
        self.memory.poked();
        if self.stroke_wait <= 0.0 {
            self.stroke_wait = 2.0;
            self.memory.care.stroke();
        }
        if self.memory.pokes % 25 == 0 {
            let say = format!("That's poke number {}.", self.memory.pokes);
            self.pet.speak(&say);
        }
    }

    /// Minutes of no input after which it falls asleep (default 5).
    #[must_use]
    pub fn sleepy_after_minutes(mut self, m: f32) -> Self {
        self.pet.sleepy_after = (m * 60.0).max(5.0);
        self
    }

    /// Listen to the desktop (pointer, idleness) and show a tray icon, or not.
    #[must_use]
    pub fn with_desktop(mut self, watch: bool, tray: bool) -> Self {
        self.watch = watch;
        self.tray = tray;
        self
    }

    fn pic_origin(&self) -> (f32, f32) {
        ((WIN.0 - PIC.0) * 0.5 * self.scale, (WIN.1 - PIC.1) * self.scale)
    }
}

impl App for CompanionApp {
    fn ui(&mut self, _frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let s = self.scale;
        let (mut key, posed) = pose_of(&self.pet);
        let act = sprite_act(&posed, self.ai.as_ref().is_some_and(Ai::busy), self.oops_for > 0.0, self.hearts > 0.0);
        key.8 = self.model_serial.wrapping_mul(16) + act as u32;
        if self.drawn.as_ref().is_none_or(|d| d.0 != key) {
            let size = (self.black.width(), self.black.height());
            let rgba = match &mut self.model {
                Some(Costume::Model(m)) => render_model_rgba(m, &posed, &mut self.renderer, &mut self.black, &mut self.white),
                Some(Costume::Sprites(p)) => render_sprite(p, &posed, act, size),
                None => render_rgba(&posed, &mut self.renderer, &mut self.black, &mut self.white),
            };
            self.drawn = Some((key, rgba));
            self.renders += 1;
        }
        let rgba = self.drawn.as_ref().map(|d| d.1.clone()).unwrap_or_default();
        let (pw, ph) = (self.black.width() as u32, self.black.height() as u32);
        let (ox, oy) = self.pic_origin();
        let lift = if matches!(self.pet.state, State::Held) { -6.0 * s } else { 0.0 };
        // where the picture goes, which the games move about
        let (mut dx, mut dy, mut visible) = (0.0, lift, true);
        match &self.game {
            Some(Game::Catch(c)) => dx = c.offset * s,
            Some(Game::Hide(h)) if h.hidden() => dy = PIC.1 * s * h.sunk(),
            Some(Game::Hide(h)) => visible = h.time < 0.8,
            _ => {}
        }
        if visible {
            ov.stream("companion", Image { width: pw, height: ph, rgba }, (ox + dx, oy + dy), (PIC.0 * s, PIC.1 * s), [1.0; 4]);
            let top = oy + dy + PIC.1 * s * 0.18;
            let bottom = (oy + dy + PIC.1 * s * 0.96).min(WIN.1 * s);
            ov.hit(1, (ox + dx + PIC.0 * s * 0.12, top), (PIC.0 * s * 0.76, (bottom - top).max(0.0)));
        }
        let white = [1.0, 1.0, 1.0, 1.0];
        let ink = [0.12, 0.1, 0.16, 1.0];
        if self.eating > 0.0 {
            // a biscuit that gets smaller
            let r = (4.0 + 6.0 * (self.eating / 2.0)) * s;
            let c = (WIN.0 * s * 0.5, WIN.1 * s * 0.8);
            ov.fill_rounded((c.0 - r, c.1 - r), (r * 2.0, r * 2.0), r, [0.78, 0.55, 0.26, 1.0]);
            ov.fill_rounded((c.0 - r * 0.35, c.1 - r * 0.45), (r * 0.3, r * 0.3), r * 0.15, [0.3, 0.18, 0.1, 1.0]);
            ov.fill_rounded((c.0 + r * 0.15, c.1 + r * 0.1), (r * 0.3, r * 0.3), r * 0.15, [0.3, 0.18, 0.1, 1.0]);
        }
        if let Some(Game::Catch(c)) = &self.game {
            let r = play::BALL_R * s;
            let (bx, by) = (c.ball.0 * s, c.ball.1 * s);
            ov.fill_rounded((bx - r, by - r), (r * 2.0, r * 2.0), r, [0.95, 0.3, 0.28, 1.0]);
            ov.fill_rounded((bx - r * 0.45, by - r * 0.55), (r * 0.55, r * 0.55), r * 0.28, [1.0, 0.85, 0.8, 0.9]);
            if !c.flying {
                ov.hit(30, (bx - r * 1.6, by - r * 1.6), (r * 3.2, r * 3.2));
            }
        }
        if self.pet.dancing() && visible {
            // two notes bobbing up on either side
            for i in 0..2 {
                let k = (self.pet.age * 0.7 + i as f32 * 0.5).fract();
                let x = (WIN.0 * (0.18 + 0.64 * i as f32) + (k * 7.0).sin() * 6.0) * s;
                let y = (WIN.1 * 0.58 - k * 55.0) * s;
                let c = [0.55, 0.45, 0.95, 1.0 - k * k];
                ov.fill_rounded((x, y), (9.0 * s, 7.0 * s), 3.5 * s, c);
                ov.fill_rounded((x + 7.0 * s, y - 13.0 * s), (2.5 * s, 17.0 * s), 1.0 * s, c);
                ov.fill_rounded((x + 7.0 * s, y - 13.0 * s), (8.0 * s, 4.0 * s), 2.0 * s, c);
            }
        }
        let px = 15.0 * s;
        let max = (WIN.0 - 30.0) * s;
        // a rounded box of centred lines, starting `y` down; returns where it ends
        let bubble = |ov: &mut Overlay, lines: &[String], y: f32, back: [f32; 4], fore: [f32; 4]| {
            let sizes: Vec<(f32, f32)> = lines.iter().map(|l| ov.text_size(l, px)).collect();
            let tw = sizes.iter().fold(0.0f32, |m, s| m.max(s.0));
            let th = sizes.first().map_or(px, |s| s.1);
            let (bw, bh) = (tw + 22.0 * s, th * lines.len() as f32 + 12.0 * s);
            ov.fill_rounded(((WIN.0 * s - bw) * 0.5, y), (bw, bh), 12.0 * s, back);
            for (i, (line, size)) in lines.iter().zip(&sizes).enumerate() {
                ov.label(((WIN.0 * s - size.0) * 0.5, y + 6.0 * s + th * i as f32), line, px, fore);
            }
            y + bh
        };
        let mut y = 4.0 * s;
        if let Some((action, _)) = &self.asking {
            let question = format!("May I {}? Type yes or no.", action.describe());
            let lines = wrap(&question, max, |l| ov.text_size(l, px).0);
            y = bubble(ov, &lines, y, [1.0, 0.95, 0.75, 0.97], ink) + 3.0 * s;
        }
        if !self.typed.is_empty() {
            let line = format!("{}_", self.typed);
            let lines = wrap(&line, max, |l| ov.text_size(l, px).0);
            // the end of a long line is the part being typed
            bubble(ov, &lines[lines.len().saturating_sub(3)..], y, [0.2, 0.22, 0.32, 0.96], white);
        } else if let Some((text, t)) = self.pet.say.as_ref().filter(|_| self.asking.is_none()) {
            let a = (*t / 0.4).clamp(0.0, 1.0);
            let lines = wrap(text, max, |l| ov.text_size(l, px).0);
            bubble(ov, &lines, y, [white[0], white[1], white[2], 0.95 * a], [ink[0], ink[1], ink[2], a]);
        }
        if self.pet.menu > 0.0 && self.game.is_none() {
            let px = 14.0 * s;
            let button = |ov: &mut Overlay, x: f32, y: f32, w: f32, label: &str, id: u32| {
                let (bw, bh) = (w * s, 26.0 * s);
                ov.fill_rounded((x * s, y * s), (bw, bh), 8.0 * s, [0.2, 0.22, 0.32, 0.92]);
                let (tw, _) = ov.text_size(label, px);
                ov.label((x * s + (bw - tw) * 0.5, y * s + 4.0 * s), label, px, white);
                ov.hit(id, (x * s, y * s), (bw, bh));
            };
            for (i, (label, id)) in [("feed", 22u32), ("play", 23), ("sleep", 20), ("bye", 21)].into_iter().enumerate() {
                button(ov, 5.0 + i as f32 * 53.0, 58.0, 50.0, label, id);
            }
            if self.play_menu {
                for (i, (label, id)) in [("catch", 24u32), ("chase", 25), ("hide", 26)].into_iter().enumerate() {
                    button(ov, 17.0 + i as f32 * 64.0, 88.0, 58.0, label, id);
                }
                for (i, (label, id)) in [("sit", 32u32), ("spin", 33), ("dance", 34), ("come", 35)].into_iter().enumerate() {
                    button(ov, 5.0 + i as f32 * 53.0, 116.0, 50.0, label, id);
                }
            } else {
                let c = self.memory.care;
                ov.fill_rounded((5.0 * s, 88.0 * s), (209.0 * s, 24.0 * s), 8.0 * s, [0.2, 0.22, 0.32, 0.92]);
                for (i, (label, v)) in [("food", c.full), ("rest", c.energy), ("joy", c.happy)].into_iter().enumerate() {
                    let x = (11.0 + i as f32 * 69.0) * s;
                    ov.label((x, 92.0 * s), label, 11.0 * s, white);
                    let bar = (x + 29.0 * s, 98.0 * s);
                    ov.fill_rounded(bar, (32.0 * s, 6.0 * s), 3.0 * s, [1.0, 1.0, 1.0, 0.2]);
                    let colour = if v < 30.0 { [1.0, 0.6, 0.35, 1.0] } else { [0.5, 0.9, 0.6, 1.0] };
                    ov.fill_rounded(bar, ((32.0 * v / 100.0).max(6.0) * s, 6.0 * s), 3.0 * s, colour);
                }
            }
            if self.more_menu {
                for (i, (label, id)) in [("kind", 27u32), ("colour", 28), ("hat", 29), ("how?", 31)].into_iter().enumerate() {
                    button(ov, 5.0 + i as f32 * 53.0, if self.play_menu { 144.0 } else { 116.0 }, 50.0, label, id);
                }
            }
        }
        if self.hearts > 0.0 && visible {
            let fade = (self.hearts / 0.4).min(1.0);
            for i in 0..3 {
                let k = (self.pet.age * 0.9 + i as f32 / 3.0).fract();
                let size = (17.0 + 6.0 * k) * s;
                let x = (WIN.0 * 0.5 + (i as f32 - 1.0) * 38.0 + (k * 6.0 + i as f32 * 2.0).sin() * 8.0) * s - size * 0.5;
                let y = (WIN.1 * 0.52 - k * 60.0) * s;
                ov.picture("pet-heart", || Some(heart()), (x, y), (size, size), [1.0, 0.36, 0.52, (1.0 - k) * fade]);
            }
        }
        if self.pet.asleep() {
            let f = (self.pet.age * 0.8).fract();
            ov.label((WIN.0 * s * 0.66, WIN.1 * s * (0.5 - f * 0.2)), "z", 22.0 * s, [1.0, 1.0, 1.0, 1.0 - f]);
        }
    }

    fn input(&mut self, input: &Input) {
        match input {
            Input::ButtonClick(m) if m.button == Button::Right && m.region.is_some() => self.toggle_menu(),
            Input::LongPress { region: Some(_), .. } => {
                self.drag_from = None;
                self.toggle_menu();
                self.swallow_click = true;
            }
            // a double click: show off
            Input::ButtonClick(m) if m.button == Button::Left && m.clicks == 2 && m.region == Some(1) && self.game.is_none() => {
                self.pet.menu = 0.0;
                self.pet.do_trick(Trick::Spin);
                self.pet.speak("Ta-da!");
            }
            // the wheel scratches behind its ears
            Input::Scroll { dx, dy, region: Some(1), .. } => {
                self.scratch += dx.abs() + dy.abs();
                if self.scratch > 80.0 {
                    self.scratch = 0.0;
                    self.petted(Some("That's the spot!"));
                }
            }
            Input::Text(text) => self.type_in(text),
            Input::FileHover(_) if !self.hovering => {
                self.hovering = true;
                self.wake();
                self.pet.attend(3.0);
                self.pet.hop();
                self.pet.speak("For me?");
            }
            Input::FileHoverEnd if self.hovering => {
                self.hovering = false;
                self.pet.speak("Aww.");
            }
            Input::FileDrop(path) => self.given(path),
            Input::Focus(false) => self.typed.clear(),
            _ => {}
        }
    }

    fn pointer_moved(&mut self, pos: Option<(f32, f32)>) {
        let free = self.drag_from.is_none() && self.game.is_none() && !matches!(self.pet.state, State::Held | State::Fall(_));
        match pos {
            Some(p) if free && self.on_pet(p) => {
                if self.stroking.moved(p.0, self.pet.age, 10.0 * self.scale) {
                    self.petted(None);
                }
            }
            _ => self.stroking.lifted(),
        }
    }

    fn wants_text_input(&self) -> bool {
        true
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press { .. } => self.swallow_click = false,
            UiEvent::Click(_) | UiEvent::Release if std::mem::take(&mut self.swallow_click) => return,
            _ => {}
        }
        match ev {
            UiEvent::Press { id: 1, pos } => self.drag_from = Some(pos),
            UiEvent::Drag { id: 1, pos } => {
                if let Some(from) = self.drag_from {
                    if (pos.0 - from.0).hypot(pos.1 - from.1) > 5.0 && self.can_move {
                        self.drag_from = None;
                        self.pet.pick_up();
                        self.cmds.push(WindowCommand::Drag);
                    }
                }
            }
            UiEvent::Click(1) => {
                self.drag_from = None;
                if matches!(self.game, Some(Game::Hide(_))) {
                    if matches!(&self.game, Some(Game::Hide(h)) if h.hidden()) {
                        self.found();
                    }
                } else if matches!(self.game, Some(Game::Catch(_))) {
                    self.toss();
                } else if self.pet.asleep() {
                    self.pet.state = State::Hop;
                    self.pet.timer = 0.5;
                    self.pet.speak("Mm? I'm up.");
                } else {
                    self.play_menu = false;
                    self.more_menu = false;
                    self.pet.poke();
                    self.poked();
                }
            }
            UiEvent::Click(22) => self.feed(),
            UiEvent::Click(23) => {
                self.play_menu = !self.play_menu;
                self.pet.menu = 5.0;
            }
            UiEvent::Click(24) => self.start_game(Game::Catch(Catch::default())),
            UiEvent::Click(25) => self.start_game(Game::Chase(Chase::default())),
            UiEvent::Click(26) => self.start_game(Game::Hide(Hide::default())),
            UiEvent::Click(id @ (27 | 28 | 29 | 31)) => {
                self.tray_selected(match id {
                    27 => 7,
                    28 => 8,
                    29 => 9,
                    _ => 15,
                });
                self.pet.menu = MENU_STAYS;
            }
            UiEvent::Click(30) => self.toss(),
            UiEvent::Click(32) => self.command(Command::Sit),
            UiEvent::Click(33) => self.command(Command::Spin),
            UiEvent::Click(34) => self.command(Command::Dance),
            UiEvent::Click(35) => self.command(Command::Come),
            UiEvent::Click(20) => self.pet.sleep(),
            UiEvent::Click(21) => {
                self.pet.speak("Bye!");
                self.quit = true;
            }
            UiEvent::Release => self.drag_from = None,
            _ => {}
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if !self.typed.is_empty() {
            match key.code {
                KeyCode::Enter => return self.submit(),
                KeyCode::Backspace => {
                    self.typed.pop();
                    self.typed_for = 8.0;
                    return;
                }
                KeyCode::Esc => return self.typed.clear(),
                _ => {}
            }
        }
        // Esc takes back a question before it closes anything
        if key.code == KeyCode::Esc && self.asking.take().is_some() {
            return self.pet.speak("Okay, I won't.");
        }
        if key.code == KeyCode::Menu || (key.code == KeyCode::F(10) && key.modifiers.contains(KeyModifiers::SHIFT)) {
            self.toggle_menu();
        } else if key.code == KeyCode::Esc {
            if self.pet.menu > 0.0 && self.game.is_none() {
                self.pet.menu = 0.0;
            } else {
                self.quit = true;
            }
        }
    }

    fn window_info(&mut self, info: WindowInfo) {
        if let Some(size) = info.screen_size {
            self.pet.set_screen(info.screen_pos, size);
        }
        let Some(pos) = info.pos else { return };
        if !self.can_move {
            // first report: start on the ground at the horizontal place the window opened
            self.can_move = true;
            self.pet.x = pos.0 as f32;
            self.pet.y = self.pet.ground();
        } else if let Some(c) = self.commanded {
            let near = |c: &(i32, i32)| (pos.0 - c.0).abs() <= 4 && (pos.1 - c.1).abs() <= 4;
            // while carried only the latest place counts; otherwise a late report of an earlier move is still ours
            let ours = near(&c) || (!matches!(self.pet.state, State::Held) && self.recent.iter().any(near));
            if !ours {
                self.recent.clear();
                // somebody moved it
                self.pet.carried_to(pos.0 as f32, pos.1 as f32);
            }
        }
    }

    fn tick(&mut self, dt: f32) {
        let dt = dt.min(0.1);
        let heard = self.listener.as_mut().map(bus::Listener::poll).unwrap_or_default();
        for m in heard {
            match self.pet.hear(&m.kind) {
                Heard::Quit => self.quit = true,
                Heard::SessionDone => {
                    self.memory.focus_done();
                    self.memory.care.played(5.0);
                }
                Heard::Nothing => self.hear_pets(&m.kind, &m.text),
            }
        }
        self.step_care(dt);
        if let Some(line) = self.notice.as_mut().and_then(|n| n.system(dt)) {
            if !self.pet.focus && !self.pet.asleep() && self.game.is_none() {
                self.pet.speak(line);
            }
        }
        self.save_in -= dt;
        if self.save_in <= 0.0 || self.quit {
            self.save_in = 5.0;
            self.memory.save();
        }
        self.pet.react(dt, &self.activity);
        self.typed_for -= dt;
        if self.typed_for <= 0.0 {
            self.typed.clear();
        }
        if !self.typed.is_empty() {
            self.pet.attend(1.0);
        }
        let done: Vec<(Action, commands::Outcome)> = self.running.iter().filter_map(|(a, rx)| rx.try_recv().ok().map(|o| (a.clone(), o))).collect();
        self.running.retain(|(a, _)| !done.iter().any(|d| d.0 == *a));
        for (action, outcome) in done {
            self.finished(&action, outcome);
        }
        if let Some(got) = self.ai.as_mut().and_then(Ai::poll) {
            self.answered(got);
        }
        if let Some((_, left)) = &mut self.asking {
            *left -= dt;
            self.pet.attend(1.0);
            if *left <= 0.0 {
                self.asking = None;
            }
        }
        self.oops_for = (self.oops_for - dt).max(0.0);
        self.hearts = (self.hearts - dt).max(0.0);
        self.petting_wait = (self.petting_wait - dt).max(0.0);
        if self.coming && self.pet.arrived {
            (self.coming, self.pet.arrived) = (false, false);
            self.pet.hop();
            self.pet.speak("Here I am!");
        } else if self.coming && self.pet.goal.is_none() {
            self.coming = false; // picked up or sent to sleep on the way
        }
        self.step_game(dt);
        self.step_social(dt);
        self.pet.step(dt, self.wander && self.can_move && !self.pet.focus && self.game.is_none());
        if self.can_move && !matches!(self.pet.state, State::Held) {
            let want = (self.pet.x.round() as i32, self.pet.y.round() as i32);
            if self.commanded != Some(want) {
                self.commanded = Some(want);
                self.recent.push_back(want);
                if self.recent.len() > 30 {
                    self.recent.pop_front();
                }
                self.cmds.push(WindowCommand::MoveTo(want.0, want.1));
            }
        } else if matches!(self.pet.state, State::Held) {
            // while it is carried, what we think the position is follows the window
            self.commanded = Some((self.pet.x.round() as i32, self.pet.y.round() as i32));
        }
    }

    fn wants_desktop(&self) -> bool {
        self.watch
    }

    fn desktop(&mut self, a: &Activity) {
        self.activity = *a;
    }

    fn tray(&self) -> Option<TraySpec> {
        if !self.tray {
            return None;
        }
        let mut items = vec![(1, "Say hi".to_string()), (2, "Nap / wake".to_string()), (3, "Wander on / off".to_string()), (4, "Hide / show".to_string())];
        if self.login_args.is_some() {
            items.push((5, "Start at login on / off".to_string()));
        }
        items.push((11, "Feed".to_string()));
        items.push((12, "Play: catch".to_string()));
        items.push((13, "Play: chase the pointer".to_string()));
        items.push((14, "Play: hide and seek".to_string()));
        items.push((15, "How are you?".to_string()));
        items.push((16, "Trick: sit".to_string()));
        items.push((17, "Trick: spin".to_string()));
        items.push((18, "Trick: dance".to_string()));
        items.push((19, "Come here".to_string()));
        items.push((7, "Next kind".to_string()));
        items.push((8, "Next colour".to_string()));
        items.push((9, "Next accessory".to_string()));
        items.push((6, "Quit".to_string()));
        items.push((10, "Quit all pets and widgets".to_string()));
        Some(TraySpec { tooltip: self.memory.name.clone(), icon: None, items })
    }

    fn tray_selected(&mut self, id: u32) {
        match id {
            1 => {
                self.pet.poke();
                self.poked();
            }
            2 => {
                if self.pet.asleep() {
                    self.pet.state = State::Hop;
                    self.pet.timer = 0.5;
                    self.pet.speak("Mm? I'm up.");
                } else {
                    self.pet.sleep();
                }
            }
            3 => {
                self.wander = !self.wander;
                self.pet.speak(if self.wander { "Off I go." } else { "I'll stay here." });
            }
            4 => {
                self.hidden = !self.hidden;
                self.cmds.push(WindowCommand::Visible(!self.hidden));
            }
            5 => {
                if let Some(args) = self.login_args.clone() {
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    let msg = match autostart::Entry::current_exe("cstlo-companion", &refs) {
                        Ok(e) if autostart::is_enabled(&e.name) => autostart::disable(&e.name).map(|_| "Won't start at login.".to_string()),
                        Ok(e) => autostart::enable(&e).map(|_| "I'll start at login.".to_string()),
                        Err(e) => Err(e),
                    };
                    self.pet.speak(&msg.unwrap_or_else(|e| format!("Couldn't: {e}")));
                }
            }
            6 => {
                self.pet.speak("Bye!");
                self.quit = true;
            }
            11 => self.feed(),
            12 => self.start_game(Game::Catch(Catch::default())),
            13 => self.start_game(Game::Chase(Chase::default())),
            14 => self.start_game(Game::Hide(Hide::default())),
            15 => self.how_are_you(),
            16 => self.command(Command::Sit),
            17 => self.command(Command::Spin),
            18 => self.command(Command::Dance),
            19 => self.command(Command::Come),
            7 if self.model.is_some() => {
                self.take_off();
                self.pet.speak("Back to being me!");
            }
            8 | 9 if self.model.is_some() => self.pet.speak("This is just how I look!"),
            7 => {
                let mut l = self.pet.look;
                l.species = l.species.next();
                self.set_look(l);
            }
            8 => {
                let mut l = self.pet.look;
                l.colour = l.colour.next();
                self.set_look(l);
            }
            9 => {
                let mut l = self.pet.look;
                l.accessory = l.accessory.next();
                self.set_look(l);
            }
            10 => {
                if let Some(dir) = &self.bus_dir {
                    let _ = bus::send(dir, "quit-all", "");
                }
                self.pet.speak("Bye!");
                self.quit = true;
            }
            _ => {}
        }
        if id != 4 && id != 6 && id != 10 && self.hidden {
            self.hidden = false;
            self.cmds.push(WindowCommand::Visible(true));
        }
    }

    fn window_commands(&mut self) -> Vec<WindowCommand> {
        std::mem::take(&mut self.cmds)
    }

    fn window_style(&self) -> WindowStyle {
        let mut style = WindowStyle::companion(((WIN.0 * self.scale) as u32, (WIN.1 * self.scale) as u32));
        // several pets open side by side instead of on top of each other
        if self.index > 0 {
            style.position = Some((120 + (self.index as i32) * (WIN.0 * self.scale * 0.9) as i32, 300));
        }
        style
    }

    fn should_quit(&self) -> bool {
        self.quit && self.pet.say.as_ref().is_none_or(|(_, t)| *t < 3.0)
    }

    fn title(&self) -> Option<String> {
        Some(self.memory.name.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vexlo::input::Mouse;

    fn pet() -> Pet {
        let mut p = Pet::new(3, (220.0, 270.0));
        p.set_screen((0, 0), (1920, 1080));
        p.x = 500.0;
        p.y = p.ground();
        p
    }

    #[test]
    fn it_stays_on_the_ground_and_inside_the_screen_while_wandering() {
        let mut p = pet();
        let mut walked = false;
        for _ in 0..60 * 120 {
            p.step(1.0 / 60.0, true);
            walked |= matches!(p.state, State::Walk(_));
            assert!(p.x >= 0.0 && p.x <= 1920.0 - 220.0, "x {}", p.x);
            assert!((p.y - p.ground()).abs() < 0.01);
        }
        assert!(walked, "it should walk sometimes");
        let mut q = pet();
        for _ in 0..60 * 60 {
            q.step(1.0 / 60.0, false);
            assert!(!matches!(q.state, State::Walk(_)), "a still pet does not walk");
        }
    }

    #[test]
    fn a_dropped_pet_falls_to_the_ground_and_lands() {
        let mut p = pet();
        p.carried_to(900.0, 100.0);
        assert_eq!(p.state, State::Held);
        // still held while the window keeps moving, then released
        p.step(0.1, true);
        assert_eq!(p.state, State::Held);
        p.carried_to(910.0, 120.0);
        for _ in 0..30 {
            p.step(1.0 / 60.0, true);
        }
        assert!(matches!(p.state, State::Fall(_)), "{:?}", p.state);
        for _ in 0..120 {
            p.step(1.0 / 60.0, true);
        }
        assert!((p.y - p.ground()).abs() < 0.01 && !matches!(p.state, State::Fall(_)));
        assert!((p.x - 910.0).abs() < 1.0, "it lands where it was dropped");
    }

    #[test]
    fn poking_hops_and_talks_and_a_nap_lasts_until_woken() {
        let mut p = pet();
        p.poke();
        assert_eq!(p.state, State::Hop);
        assert!(p.say.is_some() && p.menu > 0.0);
        p.step(0.2, true);
        assert!(p.hop_height() > 0.0);
        p.sleep();
        for _ in 0..60 * 20 {
            p.step(1.0 / 60.0, true);
        }
        assert!(p.asleep(), "a nap from the menu does not end after twenty seconds");
        assert!(p.say.is_none(), "the speech bubble goes away");
    }

    #[test]
    fn the_picture_has_a_real_alpha_channel_see_through_at_the_corners_and_solid_in_the_middle() {
        let p = pet();
        let mut r = Renderer { supersample: 2, ..Default::default() };
        let (mut b, mut w) = (Framebuffer::new(165, 195), Framebuffer::new(165, 195));
        let rgba = render_rgba(&p, &mut r, &mut b, &mut w);
        let a = |x: usize, y: usize| rgba[(y * 165 + x) * 4 + 3];
        for (x, y) in [(0, 0), (164, 0), (0, 194), (164, 194), (5, 100)] {
            assert_eq!(a(x, y), 0, "({x},{y}) should be see-through");
        }
        assert_eq!(a(82, 125), 255, "the middle of the body is solid");
        let solid = (0..165 * 195).filter(|i| rgba[i * 4 + 3] == 255).count();
        let partial = (0..165 * 195).filter(|i| (1..255).contains(&rgba[i * 4 + 3])).count();
        assert!(solid > 4000 && partial > 100, "solid {solid}, soft edge {partial}");
        // the colour of a solid pixel is the fur, not black
        let c = &rgba[(125 * 165 + 82) * 4..][..3];
        assert!(c[0] > 120 && c[0] > c[2], "{c:?}");
    }

    #[test]
    fn the_app_asks_the_window_to_follow_the_pet_and_to_be_dragged_and_quits_from_the_menu() {
        let mut a = CompanionApp::new(1, 1.0, true);
        assert!(a.window_style().transparent && !a.window_style().decorations && a.window_style().always_on_top);
        // before the platform says where the window is, it does not try to move it
        a.tick(0.016);
        assert!(a.window_commands().is_empty());
        a.window_info(WindowInfo { pos: Some((300, 700)), size: (220, 270), screen_pos: (0, 0), screen_size: Some((1920, 1080)) });
        a.tick(0.016);
        assert!(a.window_commands().iter().any(|c| matches!(c, WindowCommand::MoveTo(300, y) if *y == a.pet.ground().round() as i32)));
        // a press and a drag of more than a few pixels starts dragging the window
        a.event(UiEvent::Press { id: 1, pos: (100.0, 150.0) });
        a.event(UiEvent::Drag { id: 1, pos: (101.0, 150.0) });
        assert!(a.window_commands().is_empty(), "a tiny movement is still a click");
        a.event(UiEvent::Drag { id: 1, pos: (130.0, 150.0) });
        assert!(a.window_commands().contains(&WindowCommand::Drag));
        assert_eq!(a.pet.state, State::Held);
        // the window turns up somewhere else: it is being carried
        a.window_info(WindowInfo { pos: Some((600, 300)), size: (220, 270), screen_pos: (0, 0), screen_size: Some((1920, 1080)) });
        assert_eq!(a.pet.x, 600.0);
        // a click pokes; "bye" quits (after saying goodbye)
        a.pet.state = State::Idle;
        a.event(UiEvent::Press { id: 1, pos: (100.0, 150.0) });
        a.event(UiEvent::Click(1));
        assert!(a.pet.say.is_some() && a.pet.menu > 0.0);
        a.event(UiEvent::Click(21));
        assert!(a.quit);
    }

    #[test]
    fn it_looks_at_the_pointer_goes_quiet_while_you_type_and_dozes_off_when_you_leave() {
        let mut p = pet();
        let act = |x: i32, y: i32, idle: f32, typing: bool| {
            let mut a = Activity::default();
            a.available = true;
            a.cursor = (x, y);
            a.idle = idle;
            a.typing = typing;
            a
        };
        // pointer far to the right of the pet: it looks right
        for _ in 0..30 {
            p.react(1.0 / 30.0, &act(1800, p.y as i32 + 200, 0.0, false));
        }
        assert!(p.gaze.0 > 0.8, "{:?}", p.gaze);
        // typing stops a walk and a long stretch of it earns a word when it ends
        p.state = State::Walk(1.0);
        p.react(0.1, &act(10, 10, 0.1, true));
        assert_eq!(p.state, State::Idle);
        for _ in 0..500 {
            p.react(0.1, &act(10, 10, 0.1, true));
        }
        assert!(p.typing_for > 45.0 && p.say.is_none(), "quiet while typing");
        p.react(0.1, &act(10, 10, 0.5, false));
        assert_eq!(p.say.as_ref().map(|s| s.0.as_str()), Some("Nice work!"));
        // away: falls asleep after the threshold, wakes when input returns
        let away = act(10, 10, 301.0, false);
        p.react(0.1, &away);
        assert!(p.asleep());
        p.react(0.1, &act(10, 10, 0.2, false));
        assert!(!p.asleep());
        assert_eq!(p.say.as_ref().map(|s| s.0.as_str()), Some("Welcome back!"));
        // a nap that the user asked for is not undone by their next keystroke
        p.sleep();
        p.react(0.1, &act(10, 10, 0.1, true));
        assert!(p.asleep());
        // with no desktop information it relaxes its gaze and does nothing else
        p.react(0.1, &Activity::default());
        assert!(p.gaze.0.abs() < 1.0);
    }

    #[test]
    fn the_tray_menu_drives_the_pet_and_can_hide_the_window() {
        let mut a = CompanionApp::new(1, 1.0, true);
        let spec = a.tray().unwrap();
        assert_eq!(spec.items.first(), Some(&(1, "Say hi".to_string())));
        assert!(spec.items.iter().any(|(id, l)| *id == 6 && l == "Quit"));
        assert!(!spec.items.iter().any(|(id, _)| *id == 5), "no start-at-login item unless the launcher gave arguments");
        a.login_args = Some(vec![]);
        assert!(a.tray().unwrap().items.iter().any(|(id, _)| *id == 5));
        assert!(a.with_desktop(true, false).tray().is_none());
        let mut a = CompanionApp::new(1, 1.0, true);
        a.tray_selected(1);
        assert!(a.pet.say.is_some());
        a.tray_selected(2);
        assert!(a.pet.asleep());
        a.tray_selected(2);
        assert!(!a.pet.asleep());
        a.tray_selected(3);
        assert!(!a.wander);
        a.tray_selected(4);
        assert_eq!(a.window_commands(), vec![WindowCommand::Visible(false)]);
        a.tray_selected(1); // choosing anything else brings it back
        assert_eq!(a.window_commands(), vec![WindowCommand::Visible(true)]);
        a.tray_selected(6);
        assert!(a.quit);
    }

    #[test]
    fn the_timer_widgets_messages_make_it_quiet_cheerful_and_attentive() {
        let mut p = pet();
        p.state = State::Walk(1.0);
        assert_eq!(p.hear("focus-start"), Heard::Nothing);
        assert!(p.focus && p.state == State::Idle, "it stops walking and keeps quiet");
        assert_eq!(p.say.as_ref().map(|s| s.0.as_str()), Some("Focus time. I'll keep quiet."));
        // it cheers every ten minutes of focus, and a second start message does not restart the count
        p.say = None;
        for _ in 0..5900 {
            p.step(0.1, true);
        }
        assert!(p.say.is_none(), "nothing before ten minutes ({:.0}s)", p.focus_for);
        p.hear("focus-start");
        let mut said = None;
        for _ in 0..200 {
            p.step(0.1, true);
            said = said.or_else(|| p.say.as_ref().map(|s| s.0.clone()));
        }
        assert_eq!(said.as_deref(), Some("10 minutes in. Keep going!"));
        assert_eq!(p.hear("focus-pause"), Heard::Nothing);
        assert!(!p.focus);
        assert_eq!(p.hear("focus-done"), Heard::SessionDone);
        assert_eq!(p.state, State::Hop);
        assert_eq!(p.say.as_ref().map(|s| s.0.as_str()), Some("Session done! Well done."));
        p.hear("break-start");
        assert_eq!(p.say.as_ref().map(|s| s.0.as_str()), Some("Break! Stretch your legs."));
        p.hear("break-over");
        assert_eq!(p.say.as_ref().map(|s| s.0.as_str()), Some("Ready when you are."));
        assert_eq!(p.hear("quit-all"), Heard::Quit);
        assert_eq!(p.hear("something-else"), Heard::Nothing);
    }

    #[test]
    fn a_ringing_timer_makes_it_hop_for_attention_until_poked_even_from_a_nap() {
        let mut p = pet();
        p.sleep();
        p.hear("timer-done");
        let mut hops = 0;
        let mut was_hop = false;
        for _ in 0..70 {
            p.step(0.1, false);
            let h = p.state == State::Hop;
            if h && !was_hop {
                hops += 1;
            }
            was_hop = h;
        }
        assert!(!p.asleep(), "it woke to tell you");
        assert!((4..=6).contains(&hops), "about one hop every 1.3 s for 6 s: {hops}");
        p.hear("timer-done");
        p.poke();
        assert_eq!(p.alert, 0.0, "a poke says you heard it");
    }

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("cstlo-comp-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn it_has_a_name_a_look_and_a_memory_that_survive_a_restart() {
        let d = dir("memory");
        let day = 86_400i64;
        let make = |now: i64| CompanionApp::new(1, 1.0, true).with_identity("Pip", 1, Settings::open_in(&d, "pet-pip"), Some(d.clone()), now);
        let mut a = make(500 * day);
        assert_eq!(a.pet.look, Look::variety(1), "the second pet starts with the second look");
        assert_eq!(a.pet.say.as_ref().map(|s| s.0.as_str()), Some("Hi! I'm Pip."));
        assert_eq!(a.tray().unwrap().tooltip, "Pip");
        // pokes are counted, the 25th is remarked on; the tray changes the look
        for _ in 0..25 {
            a.event(UiEvent::Click(1));
        }
        assert_eq!(a.memory.pokes, 25);
        assert_eq!(a.pet.say.as_ref().map(|s| s.0.as_str()), Some("That's poke number 25."));
        a.tray_selected(7);
        a.tray_selected(8);
        a.tray_selected(9);
        let look = a.pet.look;
        assert_ne!(look, Look::variety(1));
        assert!(a.pet.say.as_ref().unwrap().0.starts_with("Now I'm a "));
        // a session finished is remembered too
        let mut l = bus::Listener::open(&d);
        l.ignore_own = false;
        bus::send(&d, "focus-done", "session 1 done").unwrap();
        a.tick(0.05);
        assert_eq!(a.memory.focus_sessions, 1);
        a.quit = true;
        a.tick(0.05); // quitting saves
        let b = make(501 * day);
        assert_eq!((b.pet.look, b.memory.pokes, b.memory.focus_sessions), (look, 25, 1));
        assert_eq!(b.pet.say.as_ref().map(|s| s.0.as_str()), Some("Hi again. Day 2 together."));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn quit_all_from_the_tray_stops_the_other_pets_and_the_focus_state_keeps_it_from_wandering() {
        let d = dir("quitall");
        let mk = |n: &str, i: usize| CompanionApp::new(i as u32, 1.0, true).with_identity(n, i, Settings::in_memory(), Some(d.clone()), 100);
        let (mut a, mut b) = (mk("A", 0), mk("B", 1));
        a.tray_selected(10);
        assert!(a.quit);
        b.tick(0.05);
        assert!(b.quit, "the other pet heard it on the board");
        assert!(a.window_style().position.is_none() && b.window_style().position.unwrap().0 > 120, "the second pet opens beside the first");
        // while focus is on, wandering is off even if it is allowed
        let mut c = mk("C", 0);
        c.can_move = true;
        c.pet.hear("focus-start");
        let x = c.pet.x;
        for _ in 0..600 {
            c.pet.timer = 0.0;
            c.tick(0.1);
            assert!(matches!(c.pet.state, State::Idle | State::Sleep | State::Hop), "{:?}", c.pet.state);
        }
        assert_eq!(c.pet.x, x);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_look_draws_a_see_through_picture_and_the_kinds_and_accessories_really_differ() {
        let mut r = Renderer { supersample: 1, ..Default::default() };
        let (mut b, mut w) = (Framebuffer::new(66, 78), Framebuffer::new(66, 78));
        let mut shot = |look: Look| {
            let mut p = Pet::new(1, (220.0, 270.0));
            p.look = look;
            let rgba = render_rgba(&p, &mut r, &mut b, &mut w);
            let opaque = rgba.chunks(4).filter(|px| px[3] > 200).count();
            (rgba, opaque)
        };
        let base = Look::variety(0);
        let mut pictures = vec![];
        for s in Species::ALL {
            let (img, opaque) = shot(Look { species: *s, ..base });
            assert!(opaque > 300, "{s}: {opaque}");
            assert_eq!(&img[..4], &[0, 0, 0, 0], "{s}: the corner is see-through");
            assert!(!pictures.contains(&img), "{s} differs from the others");
            pictures.push(img);
        }
        let (plain, _) = shot(base);
        for a in Accessory::ALL.iter().filter(|a| **a != Accessory::Nothing) {
            let (img, _) = shot(Look { accessory: *a, ..base });
            assert_ne!(img, plain, "{a} changes the picture");
        }
        let (mint, _) = shot(Look { colour: Colour::Mint, ..base });
        assert_ne!(mint, plain);
    }

    fn placed(mut a: CompanionApp) -> CompanionApp {
        a.window_info(WindowInfo { pos: Some((500, 700)), size: (220, 270), screen_pos: (0, 0), screen_size: Some((1920, 1080)) });
        a.tick(0.016);
        a
    }

    fn frame(a: &mut CompanionApp) -> std::sync::Arc<vexlo::overlay::Shared> {
        use ratatui::{Terminal, backend::TestBackend};
        let shared = vexlo::overlay::Shared::new();
        let mut term = Terminal::new(TestBackend::new(30, 15)).unwrap();
        vexlo::app::render_frame(a, &mut term, &shared, (8.0, 18.0), REGULAR, 0.0).unwrap();
        shared
    }

    fn said(a: &CompanionApp) -> &str {
        a.pet.say.as_ref().map_or("", |s| s.0.as_str())
    }

    /// Run for a while, telling it the window is wherever it asked to be.
    fn run(a: &mut CompanionApp, seconds: f32) {
        for _ in 0..(seconds * 20.0) as u32 {
            a.tick(0.05);
            for c in a.window_commands() {
                if let WindowCommand::MoveTo(x, y) = c {
                    a.window_info(WindowInfo { pos: Some((x, y)), size: (220, 270), screen_pos: (0, 0), screen_size: Some((1920, 1080)) });
                }
            }
        }
    }

    #[test]
    fn a_still_pet_is_not_rendered_again_for_every_frame() {
        let mut a = placed(CompanionApp::new(1, 0.5, false));
        for _ in 0..60 {
            a.tick(1.0 / 60.0);
            frame(&mut a);
        }
        assert!((8..=40).contains(&a.renders), "{}", a.renders);
    }

    #[test]
    fn the_menu_feeds_it_and_offers_games() {
        let mut a = placed(CompanionApp::new(1, 1.0, false));
        a.memory.care.full = 20.0;
        a.event(UiEvent::Click(1));
        let shared = frame(&mut a);
        assert_eq!(shared.hit_test((30.0, 70.0)), Some(22), "feed");
        assert_eq!(shared.hit_test((83.0, 70.0)), Some(23), "play");
        a.event(UiEvent::Click(22));
        assert_eq!(said(&a), "Nom nom!");
        assert!(a.memory.care.full > 45.0 && a.eating > 0.0);
        a.event(UiEvent::Click(23));
        assert_eq!(frame(&mut a).hit_test((45.0, 100.0)), Some(24), "catch");
        a.memory.care.full = 99.0;
        a.tray_selected(11);
        assert_eq!(said(&a), "No thanks, I'm full.");
        a.tray_selected(15);
        assert!(said(&a).starts_with("I'm "), "{}", said(&a));
    }

    #[test]
    fn right_click_opens_the_menu_with_its_looks_without_poking_it() {
        let mut a = placed(CompanionApp::new(1, 1.0, false));
        let right = Input::ButtonClick(Mouse { button: Button::Right, pos: (110.0, 200.0), region: Some(1), mods: Default::default(), clicks: 1 });
        a.input(&right);
        assert!(a.pet.menu > 0.0 && a.pet.say.is_none(), "a menu, not a word");
        let shared = frame(&mut a);
        assert_eq!(shared.hit_test((30.0, 70.0)), Some(22), "feed");
        assert_eq!(shared.hit_test((30.0, 128.0)), Some(27), "kind, on top of the pet");
        let before = a.memory.look;
        a.event(UiEvent::Click(27));
        assert!(a.memory.look != before, "the next kind");
        a.input(&right);
        assert_eq!(a.pet.menu, 0.0, "right-click again puts it away");
        // an ordinary click still pokes, and its menu is the small one
        a.event(UiEvent::Click(1));
        assert!(a.pet.say.is_some());
        assert_ne!(frame(&mut a).hit_test((30.0, 128.0)), Some(27));
    }

    #[test]
    fn a_long_press_opens_the_menu_and_esc_closes_it_before_it_quits() {
        let mut a = placed(CompanionApp::new(1, 1.0, false));
        a.event(UiEvent::Press { id: 1, pos: (110.0, 200.0) });
        a.input(&Input::LongPress { pos: (110.0, 200.0), region: Some(1) });
        a.event(UiEvent::Click(1));
        assert!(a.more_menu && a.pet.menu > 0.0 && a.pet.say.is_none());
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.pet.menu == 0.0 && !a.should_quit());
        a.key(KeyEvent::new(KeyCode::Menu, KeyModifiers::NONE));
        assert!(a.pet.menu > 0.0);
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.should_quit());
    }

    #[test]
    fn catch_is_played_by_clicking_the_ball() {
        let mut a = placed(CompanionApp::new(5, 1.0, false));
        a.tray_selected(12);
        let ball = match &a.game {
            Some(Game::Catch(c)) => c.ball,
            g => panic!("{g:?}"),
        };
        assert_eq!(frame(&mut a).hit_test(ball), Some(30));
        let mut tosses = 0;
        while a.game.is_some() && tosses < 40 {
            if matches!(&a.game, Some(Game::Catch(c)) if !c.flying) {
                a.event(UiEvent::Click(30));
                tosses += 1;
            }
            run(&mut a, 3.0);
        }
        assert!(a.game.is_none(), "it ends with a miss or ten catches");
        assert!(a.memory.best_catch as u32 <= 10);
    }

    #[test]
    fn hide_and_seek_hides_it_somewhere_else_until_it_is_clicked() {
        let mut a = placed(CompanionApp::new(2, 1.0, true));
        let start = a.pet.x;
        a.tray_selected(14);
        a.event(UiEvent::Click(1));
        assert!(a.game.is_some(), "no finding it before it has hidden");
        run(&mut a, 4.0);
        assert!((a.pet.x - start).abs() > 1.0, "moved from {start}");
        let shared = frame(&mut a);
        assert_eq!(shared.hit_test((110.0, 130.0)), None, "only the top of its head peeks up");
        assert_eq!(shared.hit_test((110.0, 262.0)), Some(1));
        a.event(UiEvent::Click(1));
        assert!(a.game.is_none());
        assert!(said(&a).starts_with("You found me!"));
        a.tray_selected(14);
        run(&mut a, 40.0);
        assert!(a.game.is_none(), "it gives up after half a minute");
    }

    #[test]
    fn it_chases_the_pointer_only_where_it_can_see_it_and_no_games_during_focus() {
        let mut a = placed(CompanionApp::new(1, 1.0, false));
        a.tray_selected(13);
        assert!(a.game.is_none());
        let mut act = Activity::default();
        act.available = true;
        act.cursor = (1500, 900);
        a.desktop(&act);
        a.tray_selected(13);
        run(&mut a, 8.0);
        assert!(matches!(&a.game, Some(Game::Chase(c)) if c.tags > 0), "{:?} {}", a.game, a.pet.x);
        assert!((a.pet.x - (1500.0 - 110.0)).abs() < 45.0, "{}", a.pet.x);
        run(&mut a, 15.0);
        assert!(a.game.is_none());
        a.pet.hear("focus-start");
        a.tray_selected(12);
        assert!(a.game.is_none());
    }

    #[test]
    fn two_pets_find_each_other_and_say_hello() {
        let d = dir("social");
        let mk = |n: &str, i: usize, x: i32| {
            let mut a = CompanionApp::new(i as u32 + 3, 1.0, true).with_identity(n, i, Settings::in_memory(), Some(d.clone()), 100);
            a.window_info(WindowInfo { pos: Some((x, 700)), size: (220, 270), screen_pos: (0, 0), screen_size: Some((1920, 1080)) });
            a.pet.say = None;
            a.pet.state = State::Idle;
            a.pet.timer = 1000.0;
            a
        };
        let (mut a, mut b) = (mk("Ay", 0, 500), mk("Bee", 1, 640));
        let mut lines = vec![];
        for _ in 0..200 {
            for p in [&mut a, &mut b] {
                p.pet.timer = p.pet.timer.max(10.0);
                p.tick(0.05);
                lines.extend(p.pet.say.as_ref().map(|s| s.0.clone()));
            }
        }
        assert!(lines.iter().any(|l| l == "Hi, Bee!"), "{lines:?}");
        assert!(lines.iter().any(|l| l == "Hi, Ay!"), "{lines:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn long_remarks_are_wrapped() {
        let width = |l: &str| l.len() as f32;
        assert_eq!(wrap("one two three four", 9.0, width), ["one two", "three", "four"]);
        assert_eq!(wrap("short", 9.0, width), ["short"]);
        assert!(wrap("", 9.0, width).is_empty());
    }

    // ------------------------------------------------------------------ playing with it

    fn text(a: &mut CompanionApp, words: &str) {
        a.input(&Input::Text(words.into()));
    }

    fn enter(a: &mut CompanionApp) {
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    }

    fn still_pet() -> CompanionApp {
        let mut a = placed(CompanionApp::new(1, 1.0, false));
        a.pet.y = a.pet.ground();
        a.pet.state = State::Idle;
        a.pet.timer = 1000.0;
        a.pet.say = None;
        a
    }

    /// Rub the pointer back and forth across the middle of the pet.
    fn stroke(a: &mut CompanionApp, strokes: usize) {
        for i in 0..strokes {
            for step in 0..4 {
                let x = if i % 2 == 0 { 80.0 + step as f32 * 20.0 } else { 140.0 - step as f32 * 20.0 };
                a.pointer_moved(Some((x, 190.0)));
                a.tick(1.0 / 60.0);
            }
        }
    }

    #[test]
    fn stroking_it_brings_hearts_and_cheers_it_up() {
        let mut a = still_pet();
        a.memory.care.happy = 50.0;
        stroke(&mut a, 6);
        assert!(a.hearts > 0.0 && a.memory.care.happy > 55.0, "{} {}", a.hearts, a.memory.care.happy);
        assert!(!said(&a).is_empty());
        let shared = frame(&mut a);
        assert!(shared.sprites().len() > 1);
        // passing over it once is not petting, nor is rubbing the empty space above it
        let mut b = still_pet();
        stroke(&mut b, 1);
        for i in 0..40 {
            b.pointer_moved(Some((if i % 8 < 4 { 80.0 } else { 140.0 }, 10.0)));
        }
        assert_eq!(b.hearts, 0.0);
        // asleep it stays asleep
        let mut c = still_pet();
        c.pet.sleep();
        stroke(&mut c, 6);
        assert!(c.pet.asleep() && c.hearts > 0.0);
    }

    #[test]
    fn the_wheel_scratches_and_a_double_click_spins_it() {
        let mut a = still_pet();
        for _ in 0..3 {
            a.input(&Input::Scroll { dx: 0.0, dy: 54.0, pos: (110.0, 190.0), region: Some(1), mods: Default::default() });
        }
        assert_eq!(said(&a), "That's the spot!");
        let twice = Input::ButtonClick(Mouse { button: Button::Left, pos: (110.0, 190.0), region: Some(1), mods: Default::default(), clicks: 2 });
        a.input(&twice);
        assert!(matches!(a.pet.trick, Some((Trick::Spin, _))));
        run(&mut a, 2.0);
        assert!(a.pet.trick.is_none());
    }

    #[test]
    fn it_does_what_is_typed_to_it() {
        let mut a = still_pet();
        assert!(a.wants_text_input());
        text(&mut a, "s");
        text(&mut a, "it!");
        assert_eq!(a.typed, "sit!");
        enter(&mut a);
        assert!(a.typed.is_empty() && matches!(a.pet.trick, Some((Trick::Sit, _))));
        run(&mut a, 7.0);
        assert!(a.pet.trick.is_none(), "it gets up again");

        text(&mut a, "dancx");
        a.key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        text(&mut a, "e");
        enter(&mut a);
        assert!(a.pet.dancing());

        text(&mut a, "make me a sandwich");
        enter(&mut a);
        assert!(said(&a).contains("help"), "{}", said(&a));

        // Esc forgets what was typed and does nothing else
        text(&mut a, "bye");
        a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(a.typed.is_empty() && !a.should_quit());
        // left alone it is forgotten, and it is never longer than a short line
        text(&mut a, &"x".repeat(200));
        assert_eq!(a.typed.len(), TYPED_MAX);
        run(&mut a, 9.0);
        assert!(a.typed.is_empty());
        text(&mut a, "   ");
        assert!(a.typed.is_empty());
    }

    #[test]
    fn typing_is_shown_and_words_reach_games_food_and_sleep() {
        let mut a = still_pet();
        text(&mut a, "hel");
        let shared = frame(&mut a);
        assert!(shared.sprites().len() > 1);
        a.typed.clear();
        a.memory.care.full = 20.0;
        a.command(Command::Feed);
        assert!(a.memory.care.full > 20.0);
        a.command(Command::Sleep);
        assert!(a.pet.asleep());
        a.command(Command::Spin);
        assert!(!a.pet.asleep() && a.pet.trick.is_some(), "it wakes for a trick");
        a.command(Command::Stay);
        assert!(!a.wander);
        a.command(Command::Go);
        assert!(a.wander);
        a.activity.available = true;
        a.command(Command::Chase);
        assert!(a.game.is_some());
    }

    #[test]
    fn called_it_walks_over_to_the_pointer() {
        let mut a = still_pet();
        a.command(Command::Come);
        assert!(said(&a).contains("can't see"), "with watching off it says so");
        a.activity.available = true;
        a.activity.cursor = (1500, 900);
        a.command(Command::Come);
        assert!(a.pet.goal.is_some());
        let mut arrived = false;
        for _ in 0..600 {
            run(&mut a, 0.05);
            a.activity.available = true;
            arrived |= said(&a) == "Here I am!";
        }
        assert!(arrived && (a.pet.x - 1390.0).abs() < 30.0, "{}", a.pet.x);
    }

    #[test]
    fn flung_it_flies_bounces_and_lands() {
        let mut p = pet();
        p.pick_up();
        for i in 0..10 {
            p.carried_to(500.0 + i as f32 * 30.0, 400.0 - i as f32 * 12.0);
            p.step(1.0 / 60.0, false);
        }
        let start = p.x;
        let (mut bounces, mut was_down, mut frames, mut furthest) = (0, false, 0, start);
        while frames < 900 && !(p.state == State::Hop && p.y >= p.ground()) {
            p.step(1.0 / 60.0, false);
            frames += 1;
            assert!(p.x >= 0.0 && p.x <= 1920.0 - p.win.0 && p.y >= 0.0 && p.y <= p.ground() + 0.1, "{} {}", p.x, p.y);
            let down = matches!(p.state, State::Fall(v) if v < 0.0) && p.y > p.ground() - 40.0;
            bounces += usize::from(down && !was_down);
            was_down = down;
            furthest = furthest.max(p.x);
        }
        assert!(bounces >= 1, "it bounced");
        assert!(furthest > start + 300.0, "it went sideways: {furthest} from {start}");
        assert!(!p.thrown && p.vx == 0.0 && frames < 900);
        assert_eq!(p.say.as_ref().map(|s| s.0.as_str()), Some("Again, again!"));
    }

    #[test]
    fn a_gentle_put_down_does_not_throw_it() {
        let mut p = pet();
        p.pick_up();
        for i in 0..10 {
            p.carried_to(500.0 + i as f32 * 2.0, 400.0);
            p.step(1.0 / 60.0, false);
        }
        for _ in 0..200 {
            p.step(1.0 / 60.0, false);
        }
        assert!((p.x - 518.0).abs() < 1.0 && !p.thrown, "{}", p.x);
    }

    #[test]
    fn it_dances_while_there_is_music_and_stops_when_it_goes() {
        let mut p = pet();
        p.hear("music-on");
        assert!(p.dancing());
        for _ in 0..(8.0 * 60.0) as usize {
            p.step(1.0 / 60.0, true);
        }
        assert!(p.dancing(), "still dancing, and it has not wandered off");
        p.hear("music-off");
        assert!(!p.dancing());
        // with no more news it stops by itself
        p.hear("music-on");
        for _ in 0..(MUSIC_HEARD * 60.0) as usize + 10 {
            p.step(1.0 / 60.0, false);
        }
        assert!(!p.dancing());
        // not during a focus session, and it is not woken for it
        p.hear("focus-start");
        p.hear("music-on");
        assert!(!p.dancing());
        let mut s = pet();
        s.sleep();
        s.hear("music-on");
        assert!(s.asleep() && !s.dancing());
    }

    #[test]
    fn a_dropped_file_is_only_sniffed() {
        let d = dir("treats");
        std::fs::create_dir_all(&d).unwrap();
        let note = d.join("note.txt");
        std::fs::write(&note, "keep me").unwrap();
        let mut a = still_pet();
        a.input(&Input::FileHover(note.clone()));
        assert_eq!(said(&a), "For me?");
        a.input(&Input::FileDrop(note.clone()));
        assert_eq!(said(&a), "*sniff* A .txt file.");
        assert_eq!(std::fs::read_to_string(&note).unwrap(), "keep me");
        a.input(&Input::FileDrop(d.join("tune.mp3")));
        assert!(a.pet.dancing());
        a.input(&Input::FileHover(note.clone()));
        a.input(&Input::FileHoverEnd);
        assert_eq!(said(&a), "Aww.");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_dropped_model_becomes_its_body_and_is_remembered() {
        let d = dir("costume");
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("wiggly.glb");
        std::fs::write(&file, cstlo_prism::demo::sample_tentacle_glb()).unwrap();
        let make = || CompanionApp::new(1, 1.0, false).with_identity("Pip", 0, Settings::open_in(&d, "pet-pip"), None, 100);
        let mut a = placed(make());
        let plain = {
            frame(&mut a);
            a.drawn.as_ref().unwrap().1.clone()
        };
        a.input(&Input::FileDrop(file.clone()));
        assert_eq!(a.wearing(), Some("wiggly"));
        assert_eq!(said(&a), "Look, I'm a wiggly!");
        frame(&mut a);
        let worn = a.drawn.as_ref().unwrap().1.clone();
        assert_ne!(worn, plain);
        assert!(worn.chunks(4).any(|p| p[3] > 200) && worn.chunks(4).any(|p| p[3] == 0), "solid and see-through");
        // the colour belongs to the built-in shapes
        let look = a.pet.look;
        a.tray_selected(8);
        assert_eq!(a.pet.look, look);

        let mut again = placed(make());
        assert_eq!(again.wearing(), Some("wiggly"), "it keeps it on");
        again.tray_selected(7);
        assert_eq!(again.wearing(), None);
        assert_eq!(make().wearing(), None);

        // a model that has gone, or a broken one, leaves the pet as it was
        again.input(&Input::FileDrop(file.clone()));
        std::fs::remove_file(&file).unwrap();
        let mut gone = placed(make());
        assert_eq!(gone.wearing(), None);
        assert!(said(&gone).contains("costume"), "{}", said(&gone));
        gone.input(&Input::FileDrop(file.clone()));
        assert_eq!(said(&gone), "I can't wear that one.");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Type a line and press Enter.
    fn type_line(a: &mut CompanionApp, text: &str) {
        a.input(&Input::Text(text.to_string()));
        a.key(KeyEvent::from(KeyCode::Enter));
    }

    #[cfg(unix)]
    fn until_said(a: &mut CompanionApp, part: &str) {
        for _ in 0..500 {
            a.tick(1.0 / 60.0);
            if a.pet.say.as_ref().is_some_and(|s| s.0.contains(part)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("never said {part:?}, last: {:?}", a.pet.say);
    }

    #[cfg(unix)]
    fn with_book(tag: &str, book: &str) -> (CompanionApp, PathBuf) {
        let d = dir(tag);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(Book::file(&d), book).unwrap();
        let app = placed(CompanionApp::new(1, 1.0, false).with_identity("Mochi", 0, Settings::in_memory(), None, 100).with_commands(Some(d.clone()), None));
        (app, d)
    }

    #[cfg(unix)]
    #[test]
    fn a_listed_command_is_run_when_typed_and_its_answer_said() {
        let (mut a, d) = with_book("run", "greet = echo hi there\nbreak = exit 2");
        type_line(&mut a, "Mochi, greet");
        assert_eq!(said(&a), "On it: greet");
        until_said(&mut a, "greet: hi there");
        type_line(&mut a, "run break");
        until_said(&mut a, "break failed.");
        type_line(&mut a, "help");
        assert!(said(&a).contains("greet, break"), "{}", said(&a));
        // an edit to the file counts at once
        std::fs::write(Book::file(&d), "other = echo new").unwrap();
        type_line(&mut a, "other");
        until_said(&mut a, "other: new");
        type_line(&mut a, "open https://example.com");
        assert!(said(&a).contains("allow-open"), "{}", said(&a));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn what_an_ai_suggests_waits_for_a_typed_yes() {
        let (mut a, d) = with_book("ask", "greet = echo hi there");
        let suggest = |a: &mut CompanionApp| a.answered(Ok("Sure!\nRUN: greet".into()));
        suggest(&mut a);
        assert!(a.asking.is_some() && a.running.is_empty(), "nothing runs by itself");
        frame(&mut a);
        for _ in 0..30 {
            a.tick(1.0 / 60.0);
        }
        assert!(a.asking.is_some() && a.running.is_empty());
        type_line(&mut a, "no");
        assert!(a.asking.is_none() && a.running.is_empty());
        suggest(&mut a);
        type_line(&mut a, "sit");
        assert!(a.asking.is_none() && a.running.is_empty(), "anything else drops the question");
        type_line(&mut a, "yes");
        assert!(a.running.is_empty(), "a later yes means nothing");
        suggest(&mut a);
        a.key(KeyEvent::from(KeyCode::Esc));
        assert!(a.asking.is_none() && !a.should_quit());
        suggest(&mut a);
        for _ in 0..(ASK_WAITS * 10.0) as usize + 5 {
            a.tick(0.1);
        }
        assert!(a.asking.is_none(), "the question runs out");
        suggest(&mut a);
        type_line(&mut a, "yes");
        until_said(&mut a, "greet: hi there");
        // only what the file allows can even be asked about
        for reply in ["RUN: rm -rf /", "RUN: greet; rm -rf /", "RUN: open https://example.com", "RUN: sit"] {
            a.answered(Ok(reply.into()));
            assert!(a.asking.is_none() && a.running.is_empty(), "{reply}");
        }
        std::fs::write(Book::file(&d), "allow-open = yes").unwrap();
        a.answered(Ok(format!("RUN: open https://example.com/{}", "x".repeat(200))));
        assert!(a.asking.is_none(), "too long to show in full");
        a.answered(Ok("RUN: open https://ex\u{430}mple.com/".into()));
        assert!(a.asking.is_none(), "a look-alike letter");
        a.answered(Ok("RUN: open https://example.com/".into()));
        assert_eq!(a.asking.as_ref().map(|q| q.0.describe()), Some("open https://example.com/".into()));
        a.answered(Err("the AI service said 401: no".into()));
        assert!(said(&a).contains("401"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn another_program_can_make_it_say_something() {
        let mut a = placed(CompanionApp::new(1, 1.0, false));
        a.hear_pets("pet-say", "Hello from the Tauri side");
        assert_eq!(said(&a), "Hello from the Tauri side");
        a.pet.focus = true;
        a.hear_pets("pet-say", "psst");
        assert_ne!(said(&a), "psst", "quiet while you focus");
    }

    #[test]
    fn a_dropped_sprite_pet_becomes_its_body_and_is_remembered() {
        let d = dir("sprites");
        let folder = d.join("sprout");
        crate::sprite_pet::write_sample(&folder).unwrap();
        let make = || CompanionApp::new(1, 1.0, false).with_identity("Pip", 0, Settings::open_in(&d, "pet-pip"), None, 100);
        let mut a = placed(make());
        frame(&mut a);
        let plain = a.drawn.as_ref().unwrap().1.clone();
        a.input(&Input::FileDrop(folder.clone()));
        assert_eq!(a.wearing(), Some("Sprout"));
        assert_eq!(said(&a), "Now I look like Sprout!");
        frame(&mut a);
        let standing = a.drawn.as_ref().unwrap().1.clone();
        assert_ne!(standing, plain);
        type_line(&mut a, "sit");
        a.tick(0.1);
        frame(&mut a);
        assert_ne!(a.drawn.as_ref().unwrap().1, standing);
        assert_eq!(placed(make()).wearing(), Some("Sprout"), "it keeps it on");
        a.tray_selected(7);
        assert_eq!(a.wearing(), None);
        // a .json that is not a pet is just a file
        let other = d.join("package.json");
        std::fs::write(&other, "{\"name\": \"x\"}").unwrap();
        a.input(&Input::FileDrop(other));
        assert_eq!(a.wearing(), None);
        assert!(said(&a).contains(".json"), "{}", said(&a));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn long_words_are_cut_to_fit_the_bubble() {
        let lines = wrap("see https://example.com/a/very/long/path now", 10.0, |l| l.chars().count() as f32);
        assert!(lines.iter().all(|l| l.chars().count() <= 10), "{lines:?}");
        assert_eq!(lines.concat().replace(' ', ""), "seehttps://example.com/a/very/long/pathnow", "nothing is lost");
    }
}
