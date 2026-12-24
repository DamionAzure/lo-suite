//! A desktop companion: a small 3D pet that lives in a see-through, borderless window on top of your other windows.
//!
//! It wanders along the bottom of the screen, naps, blinks, and falls back down if you pick it up and drop it.
//! Click it for a word and a small menu (sleep / quit); drag it to carry it. Esc also quits.
//!
//! The pet is drawn by the `cstlo-prism` software renderer. To get a *see-through* picture out of a renderer that
//! only outputs opaque colour, each frame is rendered twice, once on black and once on white; the difference gives
//! the exact alpha of every pixel (`alpha = 1 - (white - black) / 255`) and the black render divided by alpha gives
//! the colour, so soft edges blend with whatever is behind the window.
//!
//! Untested on a real desktop: see-through windows depend on the platform and GPU (the shell says on stderr if it
//! cannot make one), and where a window cannot be moved by the program (Wayland) the pet stays where it is.
use cstlo::render::Framebuffer;
use std::path::PathBuf;
use crate::{pet_look::{Accessory, Colour, Look, Species}, pet_memory::Memory};
use cstlo_prism::{Light, Material, Mesh, Node, Quat, Renderer, Scene, Sky, Vec3, v3};
use ratatui::{Frame, crossterm::event::{KeyCode, KeyEvent}, style::Color};
use vexlo::{
    app::{App, Config, TraySpec, WindowCommand, WindowInfo, WindowStyle},
    autostart, bus,
    desktop::Activity,
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::{Image, Overlay},
    settings::Settings,
};

pub fn config() -> Config {
    Config { title: "Companion", regular: REGULAR, bold: Some(BOLD), font_px: 18, bg: Color::Black, fg: Color::White }
}

/// Window size at scale 1, in pixels; the picture is the lower part, the speech bubble the upper.
pub const WIN: (f32, f32) = (220.0, 270.0);
const PIC: (f32, f32) = (165.0, 195.0);
const GROUND_MARGIN: f32 = 4.0;
const WALK_SPEED: f32 = 55.0;
const GRAVITY: f32 = 2200.0;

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
        Pet { x: 200.0, y: 0.0, state: State::Idle, timer: 2.0, facing: 1.0, say: None, menu: 0.0, age: 0.0, rng: seed ^ 0x9E37_79B9, win, screen: (0.0, 0.0, 1920.0, 1080.0), gaze: (0.0, 0.0), typing_for: 0.0, praise_cooldown: 0.0, away_sleep: false, sleepy_after: 300.0, look: Look::default(), focus: false, focus_for: 0.0, cheer_at: 600.0, alert: 0.0, alert_tick: 0.0 }
    }

    fn roll(&mut self) -> f32 {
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
    }

    pub fn pick_up(&mut self) {
        self.state = State::Held;
        self.timer = 0.0;
        self.menu = 0.0;
    }

    /// The window was seen somewhere other than where we put it: someone is carrying it.
    pub fn carried_to(&mut self, x: f32, y: f32) {
        self.x = x;
        self.y = y;
        self.state = State::Held;
        self.timer = 0.3; // dropped once it has been still this long
    }

    pub fn sleep(&mut self) {
        self.state = State::Sleep;
        self.menu = 0.0;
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

    fn hop(&mut self) {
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
        let (left, right) = (self.screen.0, self.screen.0 + self.screen.2 - self.win.0);
        match self.state {
            State::Idle => {
                self.timer -= dt;
                if self.timer <= 0.0 {
                    let r = self.roll();
                    if wander && r < 0.65 {
                        self.facing = if self.roll() < 0.5 { -1.0 } else { 1.0 };
                        self.state = State::Walk(self.facing);
                        self.timer = 1.5 + self.roll() * 3.5;
                    } else if r > 0.93 {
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
                    self.state = State::Fall(0.0);
                }
            }
            State::Fall(v) => {
                let v = v + GRAVITY * dt;
                self.y += v * dt;
                if self.y >= self.ground() {
                    self.y = self.ground();
                    self.state = State::Hop;
                    self.timer = 0.4;
                    self.speak("Whee!");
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
        s.add_node(Node::new("foot", small, fur).at(v3(side * 0.32 * sx, 0.14 + lift * 0.4, 0.25)).scaled(v3(0.2, 0.14, 0.26)));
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
    s.camera.pos = v3(0.0, 0.95, 4.0);
    s.camera.yaw = 0.0;
    s.camera.pitch = -0.04;
    s.camera.fov = 44f32.to_radians();
    s
}

/// Render the pet with a real alpha channel (see the module notes). Returns straight-alpha RGBA.
pub fn render_rgba(pet: &Pet, renderer: &mut Renderer, black: &mut Framebuffer, white: &mut Framebuffer) -> Vec<u8> {
    renderer.render(&pet_scene(pet, 0.0), black);
    renderer.render(&pet_scene(pet, 1.0), white);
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
        }
    }

    /// Give it a name and a memory: reads `pet-<name>.cfg` from `settings` (first time it uses `Look::variety(index)`),
    /// greets according to how long it has been, and listens to the board in `bus_dir` for the widgets.
    #[must_use]
    pub fn with_identity(mut self, name: &str, index: usize, settings: Settings, bus_dir: Option<PathBuf>, now_unix: i64) -> Self {
        self.memory = Memory::load(settings, name, Look::variety(index), now_unix);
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
        self.memory.save();
        self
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

    fn poked(&mut self) {
        self.music.sfx_at("pop", 0.6);
        self.memory.poked();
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
        let rgba = render_rgba(&self.pet, &mut self.renderer, &mut self.black, &mut self.white);
        let (pw, ph) = (self.black.width() as u32, self.black.height() as u32);
        let (ox, oy) = self.pic_origin();
        let lift = if matches!(self.pet.state, State::Held) { -6.0 * s } else { 0.0 };
        ov.stream("companion", Image { width: pw, height: ph, rgba }, (ox, oy + lift), (PIC.0 * s, PIC.1 * s), [1.0; 4]);
        ov.hit(1, (ox + PIC.0 * s * 0.12, oy + PIC.1 * s * 0.18), (PIC.0 * s * 0.76, PIC.1 * s * 0.78));
        let white = [1.0, 1.0, 1.0, 1.0];
        let ink = [0.12, 0.1, 0.16, 1.0];
        if let Some((text, t)) = &self.pet.say {
            let a = (*t / 0.4).clamp(0.0, 1.0);
            let px = 15.0 * s;
            let (tw, th) = ov.text_size(text, px);
            let (bw, bh) = (tw + 22.0 * s, th + 14.0 * s);
            let (bx, by) = ((WIN.0 * s - bw) * 0.5, 6.0 * s);
            ov.fill_rounded((bx, by), (bw, bh), 12.0 * s, [white[0], white[1], white[2], 0.95 * a]);
            ov.label((bx + 11.0 * s, by + 7.0 * s), text, px, [ink[0], ink[1], ink[2], a]);
        }
        if self.pet.menu > 0.0 {
            let px = 14.0 * s;
            let (bw, bh) = (62.0 * s, 26.0 * s);
            let y = 44.0 * s;
            for (i, (label, id)) in [("sleep", 20u32), ("bye", 21u32)].into_iter().enumerate() {
                let x = WIN.0 * s * 0.5 + (i as f32 - 1.0) * (bw + 6.0 * s) + 3.0 * s;
                ov.fill_rounded((x, y), (bw, bh), 8.0 * s, [0.2, 0.22, 0.32, 0.92]);
                let (tw, _) = ov.text_size(label, px);
                ov.label((x + (bw - tw) * 0.5, y + 4.0 * s), label, px, white);
                ov.hit(id, (x, y), (bw, bh));
            }
        }
        if self.pet.asleep() {
            let f = (self.pet.age * 0.8).fract();
            ov.label((WIN.0 * s * 0.66, WIN.1 * s * (0.5 - f * 0.2)), "z", 22.0 * s, [1.0, 1.0, 1.0, 1.0 - f]);
        }
    }

    fn event(&mut self, ev: UiEvent) {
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
                if self.pet.asleep() {
                    self.pet.state = State::Hop;
                    self.pet.timer = 0.5;
                    self.pet.speak("Mm? I'm up.");
                } else {
                    self.pet.poke();
                    self.poked();
                }
            }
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
        if key.code == KeyCode::Esc {
            self.quit = true;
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
            if (pos.0 - c.0).abs() > 4 || (pos.1 - c.1).abs() > 4 {
                // somebody moved it
                self.pet.carried_to(pos.0 as f32, pos.1 as f32);
            }
        }
    }

    fn tick(&mut self, dt: f32) {
        let dt = dt.min(0.1);
        if let Some(l) = &mut self.listener {
            for m in l.poll() {
                match self.pet.hear(&m.kind) {
                    Heard::Quit => self.quit = true,
                    Heard::SessionDone => self.memory.focus_done(),
                    Heard::Nothing => {}
                }
            }
        }
        self.save_in -= dt;
        if self.save_in <= 0.0 || self.quit {
            self.save_in = 5.0;
            self.memory.save();
        }
        self.pet.react(dt, &self.activity);
        self.pet.step(dt, self.wander && self.can_move && !self.pet.focus);
        if self.can_move && !matches!(self.pet.state, State::Held) {
            let want = (self.pet.x.round() as i32, self.pet.y.round() as i32);
            if self.commanded != Some(want) {
                self.commanded = Some(want);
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
}
