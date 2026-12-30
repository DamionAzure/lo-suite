//! cstlo on Vexlo: the same game and renderer as the terminal version, shown as a GPU-scaled picture
//! that fills the window, with on-screen touch controls when the window is small or portrait.
//!
//!   aiming (worlds with `ViewController::mouse()/both()`): click the view to capture the mouse, move it to look,
//!   click to fire, Esc to let go; PageUp/PageDown tilt; on touch, drag anywhere outside the buttons to look
//!   desktop: W/S move, A/D strafe, Q/E or arrows turn, Shift sprint, Space fire, F/Enter use, J jump, 1-9 hotbar (projectile items too), M map, Esc quit
//!   touch:   drag the left pad to walk and turn (single finger), buttons for FIRE / USE / JUMP / MAP / hotbar slots
//!
//! The 3D view is rendered at a low internal resolution sized to the window (about 2 window pixels per
//! game pixel), so the HUD is drawn large enough to read on a phone.

use cstlo::{
    game::{Game, Phase},
    input::Input,
    render::Framebuffer,
    world::World,
};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    style::Color,
};
use vexlo::{
    app::{App, Config},
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::{Image, Overlay},
};

pub mod air;
pub mod args;
pub mod audio;
pub mod gpu;
pub mod prism;
pub mod companion;
pub mod music;
pub mod pet_look;
pub mod care;
pub mod ai;
pub mod commands;
pub mod model_pet;
pub mod sprite_pet;
pub mod notice;
pub mod pet_memory;
pub mod play;
pub mod social;
pub mod tricks;
pub mod rpg;
pub mod tactics;
pub use args::launch;

pub fn config() -> Config {
    Config {
        title: "cstlo",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: 22,
        bg: Color::Black,
        fg: Color::White,
    }
}

// Hit-region ids.
const PAD: u32 = 1;
const FIRE: u32 = 2;
const USE: u32 = 3;
const MAP: u32 = 4;
const SPRINT: u32 = 5;
const JUMP: u32 = 6;
/// The whole game view: press-and-drag (touch) or click-to-capture (desktop mouse) to aim.
const LOOK: u32 = 7;
const HOTBAR: u32 = 100; // + slot index

/// Windows narrower than this (px) or taller than wide get the touch controls.
const TOUCH_WIDTH: f32 = 900.0;

#[derive(Clone, Copy, Default)]
struct Held {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    turn_l: bool,
    turn_r: bool,
    sprint: bool,
    pitch_up: bool,
    pitch_down: bool,
}

pub struct CstloApp {
    pub game: Game,
    held: Held,
    fire: bool,
    use_: bool,
    map: bool,
    jump: bool,
    select: Option<usize>,
    /// Touch pad state: centre and current finger position while dragging.
    pad: Option<((f32, f32), (f32, f32))>,
    pad_rect: [f32; 4],
    /// Aim input waiting for the next step: pixels moved (right, down).
    look: (f64, f64),
    /// Last pointer position of a drag-look (touch / uncaptured mouse).
    look_from: Option<(f32, f32)>,
    /// Desktop mouse look: the pointer is grabbed and raw movement aims.
    captured: bool,
    sprint_latched: bool,
    /// Force the touch controls on/off (`None`: automatic from the window shape).
    pub touch: Option<bool>,
    /// Size of the pixel area last drawn into, in window pixels (for tests).
    pub view_px: (f32, f32),
    pub fb_size: (usize, usize),
    pub controls_shown: bool,
    /// Touch regions of the last frame: (id, [x, y, w, h]).
    pub regions: Vec<(u32, [f32; 4])>,
    fb: Framebuffer,
    quit: bool,
    dt_acc: f32,
    pub frames: u64,
}

impl CstloApp {
    pub fn new(world: World) -> std::io::Result<Self> {
        Ok(Self {
            game: Game::new(world)?,
            held: Held::default(),
            fire: false,
            use_: false,
            map: false,
            jump: false,
            select: None,
            pad: None,
            pad_rect: [0.0; 4],
            look: (0.0, 0.0),
            look_from: None,
            captured: false,
            sprint_latched: false,
            touch: None,
            view_px: (0.0, 0.0),
            fb_size: (0, 0),
            controls_shown: false,
            regions: Vec::new(),
            fb: Framebuffer::new(2, 2),
            quit: false,
            dt_acc: 0.0,
            frames: 0,
        })
    }

    /// What the player is asking for this frame. One-shots are consumed.
    fn take_input(&mut self) -> Input {
        let h = self.held;
        let mut inp = Input {
            forward: h.forward,
            back: h.back,
            strafe_left: h.left,
            strafe_right: h.right,
            turn_left: h.turn_l,
            turn_right: h.turn_r,
            sprint: h.sprint || self.sprint_latched,
            toggle_map: std::mem::take(&mut self.map),
            fire: std::mem::take(&mut self.fire),
            use_: std::mem::take(&mut self.use_),
            jump: std::mem::take(&mut self.jump),
            look: std::mem::take(&mut self.look),
            pitch_up: self.held.pitch_up,
            pitch_down: self.held.pitch_down,
            select_hotbar: self.select.take(),
        };
        // Touch pad: the finger's offset from where it landed. Up/down walks, left/right turns.
        if let Some((c, p)) = self.pad {
            let r = (self.pad_rect[2].min(self.pad_rect[3]) * 0.5).max(1.0);
            let (dx, dy) = ((p.0 - c.0) / r, (p.1 - c.1) / r);
            const DEAD: f32 = 0.25;
            if dy < -DEAD {
                inp.forward = true;
            }
            if dy > DEAD {
                inp.back = true;
            }
            if dx < -DEAD {
                inp.turn_left = true;
            }
            if dx > DEAD {
                inp.turn_right = true;
            }
            if dy < -1.1 {
                inp.sprint = true;
            }
        }
        inp
    }

    fn key_state(&mut self, key: KeyEvent, down: bool) {
        let KeyCode::Char(c) = key.code else {
            match key.code {
                KeyCode::Up => self.held.forward = down,
                KeyCode::Down => self.held.back = down,
                KeyCode::Left => self.held.turn_l = down,
                KeyCode::Right => self.held.turn_r = down,
                KeyCode::PageUp => self.held.pitch_up = down,
                KeyCode::PageDown => self.held.pitch_down = down,
                _ => {}
            }
            return;
        };
        if down && (c.is_ascii_uppercase() || key.modifiers.contains(KeyModifiers::SHIFT)) {
            self.held.sprint = true;
        }
        match c.to_ascii_lowercase() {
            'w' => self.held.forward = down,
            's' => self.held.back = down,
            'a' => self.held.left = down,
            'd' => self.held.right = down,
            'q' => self.held.turn_l = down,
            'e' => self.held.turn_r = down,
            _ => {}
        }
        if !down && c.is_ascii_uppercase() {
            self.held.sprint = false;
        }
    }

    fn wants_controls(&self, w: f32, h: f32) -> bool {
        self.touch.unwrap_or(w < TOUCH_WIDTH || h > w)
    }
}

impl App for CstloApp {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        let (w, h) = ov.cells(area.width as f32, area.height as f32);
        let controls = self.wants_controls(w, h);
        self.controls_shown = controls;
        self.regions.clear();
        let portrait = h > w * 1.05;

        // The game view: the whole window, or (portrait) a 4:3 picture on top with the pad below.
        let (vw, vh) = if portrait {
            (w, (w * 0.9).min(h * 0.55))
        } else {
            (w, h)
        };
        self.view_px = (vw, vh);

        // Internal resolution: about 2 window px per game px, kept in a range that renders quickly.
        let gw = ((vw / 2.0).round() as usize).clamp(128, 480);
        let gh = ((gw as f32 * vh / vw).round() as usize).clamp(54, 300);
        // Quantize so a window drag doesn't allocate a new GPU image per pixel of resize.
        let (gw, gh) = (gw / 8 * 8, gh / 4 * 4);
        if self.fb.width() != gw || self.fb.height() != gh {
            self.fb.resize(gw, gh);
        }
        self.fb_size = (gw, gh);
        let t0 = std::time::Instant::now();
        self.game.render(&mut self.fb);
        // feed the frame-time governor (drops AA / resolution when the budget is blown)
        self.game.report_frame_time(t0.elapsed().as_secs_f64());

        let mut rgba = Vec::with_capacity(gw * gh * 4);
        for y in 0..gh {
            for x in 0..gw {
                let c = self.fb.get(x, y);
                rgba.extend_from_slice(&[c.0, c.1, c.2, 255]);
            }
        }
        ov.stream(
            "cstlo-view",
            Image {
                width: gw as u32,
                height: gh as u32,
                rgba,
            },
            (0.0, 0.0),
            (vw, vh),
            [1.0; 4],
        );
        self.frames += 1;
        if self.game.view_controller().mouse {
            ov.hit(LOOK, (0.0, 0.0), (vw, vh)); // underneath the buttons: they are declared later
        }

        if !controls {
            return;
        }

        // ---- touch controls ----
        let unit = (w.min(h) * 0.12).clamp(44.0, 110.0);
        let gap = unit * 0.18;
        let on_view = !portrait; // landscape: controls float over the picture
        let base_y = if on_view { h } else { vh + (h - vh) };
        let ctrl_top = if on_view { 0.0 } else { vh };
        let mut regions: Vec<(u32, [f32; 4])> = Vec::new();
        let mut btn =
            |ov: &mut Overlay, id: u32, o: (f32, f32), s: (f32, f32), label: &str, lit: bool| {
                let a = if lit { 0.55 } else { 0.28 };
                ov.fill_rounded(o, s, s.1 * 0.28, [0.05, 0.06, 0.09, a + 0.15]);
                ov.stroke_rounded(
                    o,
                    s,
                    s.1 * 0.28,
                    2.0,
                    [1.0, 1.0, 1.0, if lit { 0.95 } else { 0.55 }],
                );
                let px = (s.1 * 0.34).clamp(12.0, 34.0);
                let (tw, th) = ov.text_size(label, px);
                ov.label(
                    (o.0 + (s.0 - tw) / 2.0, o.1 + (s.1 - th) / 2.0),
                    label,
                    px,
                    [1.0; 4],
                );
                ov.hit(id, o, s);
                regions.push((id, [o.0, o.1, s.0, s.1]));
            };

        let pad_region;
        // Pad (left): a big circle-ish region; drag from where you touch.
        let pad = unit * 2.4;
        let pad_o = (gap * 2.0, base_y - pad - gap * 2.0);
        let pad_o = if on_view {
            pad_o
        } else {
            (pad_o.0, pad_o.1.max(ctrl_top + gap))
        };
        self.pad_rect = [pad_o.0, pad_o.1, pad, pad];
        ov.fill_rounded(pad_o, (pad, pad), pad / 2.0, [0.05, 0.06, 0.09, 0.30]);
        ov.stroke_rounded(pad_o, (pad, pad), pad / 2.0, 2.0, [1.0, 1.0, 1.0, 0.35]);
        let (cx, cy) = (pad_o.0 + pad / 2.0, pad_o.1 + pad / 2.0);
        for (label, dx, dy) in [
            ("^", 0.0, -0.36),
            ("v", 0.0, 0.36),
            ("<", -0.36, 0.0),
            (">", 0.36, 0.0),
        ] {
            let px = unit * 0.5;
            let (tw, th) = ov.text_size(label, px);
            ov.label(
                (cx + dx * pad - tw / 2.0, cy + dy * pad - th / 2.0),
                label,
                px,
                [1.0, 1.0, 1.0, 0.45],
            );
        }
        let knob = unit * 0.9;
        let kp = self.pad.map(|(c, p)| {
            let r = pad / 2.0 - knob / 2.0;
            let (dx, dy) = (p.0 - c.0, p.1 - c.1);
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            let k = (len.min(r)) / len;
            (cx + dx * k, cy + dy * k)
        });
        let (kx, ky) = kp.unwrap_or((cx, cy));
        ov.fill_rounded(
            (kx - knob / 2.0, ky - knob / 2.0),
            (knob, knob),
            knob / 2.0,
            [1.0, 1.0, 1.0, if kp.is_some() { 0.55 } else { 0.30 }],
        );
        ov.hit(PAD, pad_o, (pad, pad));
        pad_region = [pad_o.0, pad_o.1, pad, pad];

        // Buttons (right): FIRE big, USE and MAP beside it.
        let fire = unit * 1.6;
        let fo = (w - fire - gap * 2.0, base_y - fire - gap * 2.0);
        btn(ov, FIRE, fo, (fire, fire), "FIRE", self.fire);
        let small = (unit * 1.15, unit * 0.9);
        btn(
            ov,
            USE,
            (fo.0 - small.0 - gap, fo.1 + fire - small.1),
            small,
            "USE",
            self.use_,
        );
        btn(
            ov,
            SPRINT,
            (fo.0 - small.0 - gap, fo.1 + fire - small.1 * 2.0 - gap),
            small,
            "RUN",
            self.sprint_latched,
        );
        btn(
            ov,
            MAP,
            (
                fo.0 - small.0 - gap,
                fo.1 + fire - small.1 * 3.0 - gap * 2.0,
            ),
            small,
            "MAP",
            false,
        );
        btn(
            ov,
            JUMP,
            (
                fo.0 - small.0 - gap,
                fo.1 + fire - small.1 * 4.0 - gap * 3.0,
            ),
            small,
            "JUMP",
            self.jump,
        );

        // Hotbar slots along the top-right, only as wide as they need to be.
        let n = self.game.hotbar_len();
        if n > 0 {
            let s = unit * 0.7;
            // Landscape: columns down the right edge, between the minimap and FIRE (as many columns as it takes).
            let y0 = (h * 0.30).max(gap);
            let rows = (((fo.1 - gap - y0 + gap) / (s + gap)).floor() as usize).max(1);
            for i in 0..n {
                let label = format!("{}", i + 1);
                let (o, size) = if on_view {
                    let (col, row) = (i / rows, i % rows);
                    (
                        (
                            w - (s + gap) * (col as f32 + 1.0),
                            y0 + row as f32 * (s + gap),
                        ),
                        s,
                    )
                } else {
                    let s2 = s.min((w - gap * 2.0) / n as f32 - gap);
                    ((gap + i as f32 * (s2 + gap), vh + gap), s2)
                };
                btn(
                    ov,
                    HOTBAR + i as u32,
                    o,
                    (size, size),
                    &label,
                    i == self.game.selected_hotbar(),
                );
            }
        }
        // Defeat / win: tapping the view retries or restarts (same as USE).
        if self.game.phase() != Phase::Playing {
            ov.hit(USE, (0.0, 0.0), (vw, vh));
        }
        regions.push((PAD, pad_region));
        self.regions = regions;
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press { id: LOOK, pos } => {
                if self.controls_shown {
                    self.look_from = Some(pos); // touch: drag to look
                } else if self.captured {
                    self.fire = true; // mouse already captured: a click shoots
                } else {
                    self.captured = true; // first click grabs the mouse
                }
            }
            UiEvent::Drag { id: LOOK, pos } => {
                if let Some(from) = self.look_from {
                    self.look.0 += (pos.0 - from.0) as f64;
                    self.look.1 += (pos.1 - from.1) as f64;
                    self.look_from = Some(pos);
                }
            }
            UiEvent::Press { id: PAD, pos } => self.pad = Some((pos, pos)),
            UiEvent::Drag { id: PAD, pos } => {
                if let Some((c, _)) = self.pad {
                    self.pad = Some((c, pos));
                }
            }
            UiEvent::Press { id: FIRE, .. } | UiEvent::Click(FIRE) => {
                if matches!(ev, UiEvent::Press { .. }) {
                    self.fire = true;
                }
            }
            UiEvent::Click(USE) => self.use_ = true,
            UiEvent::Click(MAP) => self.map = true,
            UiEvent::Click(JUMP) => self.jump = true,
            UiEvent::Click(SPRINT) => self.sprint_latched = !self.sprint_latched,
            UiEvent::Click(id) if id >= HOTBAR => self.select = Some((id - HOTBAR) as usize),
            UiEvent::Click(PAD) | UiEvent::Release => self.pad = None,
            _ => {}
        }
        // A pad press that ends in a click also lands here as Click(PAD); any end of touch lets go.
        if matches!(ev, UiEvent::Click(_) | UiEvent::Release) {
            self.pad = None;
            self.look_from = None;
        }
    }

    fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                // Esc first lets go of a captured mouse; a second press quits.
                if self.captured {
                    self.captured = false;
                } else {
                    self.quit = true;
                }
            }
            KeyCode::Char(' ') => self.fire = true,
            KeyCode::Enter => self.use_ = true,
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'f' => self.use_ = true,
                'm' => self.map = true,
                'j' => self.jump = true,
                '1'..='9' => self.select = Some(c as usize - '1' as usize),
                't' => self.touch = Some(!self.controls_shown),
                _ => self.key_state(key, true),
            },
            _ => self.key_state(key, true),
        }
    }

    fn key_up(&mut self, key: KeyEvent) {
        self.key_state(key, false);
    }

    fn focus_lost(&mut self) {
        self.captured = false;
        self.held = Held::default();
        self.pad = None;
    }

    fn mouse_captured(&self) -> bool {
        self.captured && self.game.view_controller().mouse
    }

    fn mouse_delta(&mut self, dx: f64, dy: f64) {
        self.look.0 += dx;
        self.look.1 += dy;
    }

    fn tick(&mut self, dt: f32) {
        // Step in fixed slices so a slow frame doesn't skip through walls.
        self.dt_acc += dt.min(0.25);
        let step = 1.0 / 60.0;
        while self.dt_acc >= step {
            self.dt_acc -= step;
            let inp = self.take_input();
            self.game.step(step as f64, &inp);
        }
    }

    fn title(&self) -> Option<String> {
        Some(format!("cstlo — {}", self.game.level().name()))
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    use std::sync::Arc;
    use vexlo::{app::render_frame, input::Pointer, overlay::Shared};

    struct Rig {
        app: CstloApp,
        term: Terminal<TestBackend>,
        shared: Arc<Shared>,
        pointer: Pointer,
        cell: (f32, f32),
    }

    impl Rig {
        fn new(px: (u32, u32)) -> Rig {
            Rig::with_world(px, cstlo_fps::world::world())
        }
        fn with_world(px: (u32, u32), world: World) -> Rig {
            let cell = config().cell_size();
            let (cols, rows) = ((px.0 as f32 / cell.0) as u16, (px.1 as f32 / cell.1) as u16);
            let cell = vexlo::app::fit_cell(cell, px);
            let mut r = Rig {
                app: CstloApp::new(world).unwrap(),
                term: Terminal::new(TestBackend::new(cols, rows)).unwrap(),
                shared: Shared::new(),
                pointer: Pointer::default(),
                cell,
            };
            r.frame();
            r
        }
        fn frame(&mut self) {
            render_frame(
                &mut self.app,
                &mut self.term,
                &self.shared,
                self.cell,
                REGULAR,
                0.0,
            )
            .unwrap();
        }
        fn region(&self, id: u32) -> [f32; 4] {
            self.app
                .regions
                .iter()
                .rev()
                .find(|r| r.0 == id)
                .unwrap_or_else(|| panic!("no region {id}"))
                .1
        }
        fn center(&self, id: u32) -> (f32, f32) {
            let r = self.region(id);
            (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
        }
        fn send(&mut self, evs: Vec<Option<UiEvent>>) {
            for ev in evs.into_iter().flatten() {
                self.app.event(ev);
            }
        }
        fn tap(&mut self, id: u32) {
            let p = self.center(id);
            let evs = vec![
                self.pointer.moved(&self.shared, p),
                self.pointer.down(&self.shared, p),
                self.pointer.up(&self.shared, p),
                self.pointer.leave(),
            ];
            self.send(evs);
            self.app.tick(0.1);
            self.frame();
        }
        /// Press on the pad and drag by (dx, dy) pixels; hold for `secs` while the finger stays down.
        fn drag_pad(&mut self, d: (f32, f32), secs: f32) {
            let c = self.center(PAD);
            let evs = vec![
                self.pointer.moved(&self.shared, c),
                self.pointer.down(&self.shared, c),
                self.pointer.moved(&self.shared, (c.0 + d.0, c.1 + d.1)),
            ];
            self.send(evs);
            let mut t = 0.0;
            while t < secs {
                self.app.tick(1.0 / 30.0);
                self.frame();
                t += 1.0 / 30.0;
            }
            let c2 = (c.0 + d.0, c.1 + d.1);
            let evs = vec![self.pointer.up(&self.shared, c2), self.pointer.leave()];
            self.send(evs);
        }
        /// Composite the last frame (nearest sampling, tint, alpha; square corners) to a PPM for eyeballing.
        fn dump(&self, name: &str) {
            let Ok(dir) = std::env::var("VEXLO_DUMP") else {
                return;
            };
            let (w, h) = (
                self.term.backend().buffer().area.width as f32 * self.cell.0,
                self.term.backend().buffer().area.height as f32 * self.cell.1,
            );
            let (w, h) = (w as usize, h as usize);
            let mut px = vec![[0f32; 3]; w * h];
            for s in self.shared.sprites() {
                let Some(img) = self.shared.image(s.image) else {
                    continue;
                };
                let [x, y, sw, sh] = s.rect;
                for yy in (y.max(0.0) as usize)..((y + sh).min(h as f32) as usize) {
                    for xx in (x.max(0.0) as usize)..((x + sw).min(w as f32) as usize) {
                        let u = ((xx as f32 - x) / sw * img.width as f32) as usize;
                        let v = ((yy as f32 - y) / sh * img.height as f32) as usize;
                        let i = (v.min(img.height as usize - 1) * img.width as usize
                            + u.min(img.width as usize - 1))
                            * 4;
                        let a = img.rgba[i + 3] as f32 / 255.0 * s.tint[3];
                        for c in 0..3 {
                            let col = img.rgba[i + c] as f32 / 255.0 * s.tint[c];
                            px[yy * w + xx][c] = px[yy * w + xx][c] * (1.0 - a) + col * a;
                        }
                    }
                }
            }
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in px {
                out.extend(p.iter().map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8));
            }
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
        }
    }

    const SIZES: [(u32, u32); 4] = [(1280, 720), (844, 390), (390, 844), (320, 568)];

    #[test]
    fn renders_at_desktop_and_phone_sizes() {
        for px in SIZES {
            let r = Rig::new(px);
            r.dump(&format!("{}x{}", px.0, px.1));
            assert!(
                r.app.fb_size.0 >= 96 && r.app.fb_size.1 >= 54,
                "{px:?} {:?}",
                r.app.fb_size
            );
            assert_eq!(r.app.controls_shown, px.0 < 900 || px.1 > px.0, "{px:?}");
        }
    }

    #[test]
    fn pad_walks_and_turns() {
        let mut r = Rig::new((390, 844));
        let (p0, a0) = (r.app.game.position(), r.app.game.angle_deg());
        r.drag_pad((0.0, -60.0), 1.0);
        let p1 = r.app.game.position();
        assert!(
            ((p1.x - p0.x).powi(2) + (p1.y - p0.y).powi(2)).sqrt() > 0.5,
            "walked forward: {p0:?} -> {p1:?}"
        );
        r.drag_pad((60.0, 0.0), 0.5);
        assert!((r.app.game.angle_deg() - a0).abs() > 20.0, "turned right");
        let a = r.app.game.angle_deg();
        r.app.tick(0.5); // finger lifted: nothing keeps moving
        assert!((r.app.game.angle_deg() - a).abs() < 0.01);
    }

    #[test]
    fn buttons_fire_use_hotbar_map() {
        let mut r = Rig::new((844, 390));
        assert!(r.app.game.hotbar_len() >= 3);
        r.tap(HOTBAR + 1);
        assert_eq!(r.app.game.selected_hotbar(), 1);
        r.tap(HOTBAR);
        assert_eq!(r.app.game.selected_hotbar(), 0);
        let ammo = r.app.game.var_num("ammo");
        r.tap(FIRE);
        assert!(r.app.game.var_num("ammo") < ammo, "fire used ammo");
        r.tap(MAP);
        r.tap(USE);
        r.tap(SPRINT);
        r.tap(JUMP);
        assert!(r.app.sprint_latched);
    }

    #[test]
    fn keyboard_holds_and_releases() {
        let mut r = Rig::new((1280, 720));
        let p0 = r.app.game.position();
        let k = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        r.app.key(k('w'));
        r.app.tick(0.5);
        let p1 = r.app.game.position();
        assert!(
            (p1.x - p0.x).abs() + (p1.y - p0.y).abs() > 0.3,
            "moved while held"
        );
        r.app.key_up(k('w'));
        r.app.tick(0.5);
        let p2 = r.app.game.position();
        assert!(
            (p2.x - p1.x).abs() + (p2.y - p1.y).abs() < 0.01,
            "stopped on release"
        );
        r.app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(r.app.should_quit());
    }

    #[test]
    fn controls_stay_on_screen_and_apart() {
        for px in SIZES {
            let r = Rig::new(px);
            if !r.app.controls_shown {
                continue;
            }
            let regs = &r.app.regions;
            for (id, a) in regs {
                assert!(
                    a[0] >= 0.0
                        && a[1] >= 0.0
                        && a[0] + a[2] <= px.0 as f32 + 1.0
                        && a[1] + a[3] <= px.1 as f32 + 1.0,
                    "{px:?} region {id} {a:?}"
                );
                if *id != PAD {
                    assert!(
                        a[2] >= 28.0 && a[3] >= 28.0,
                        "{px:?} region {id} too small {a:?}"
                    );
                }
            }
            for (i, (ia, a)) in regs.iter().enumerate() {
                for (ib, b) in regs.iter().skip(i + 1) {
                    let hit = a[0] < b[0] + b[2]
                        && b[0] < a[0] + a[2]
                        && a[1] < b[1] + b[3]
                        && b[1] < a[1] + a[3];
                    assert!(!hit, "{px:?}: regions {ia} and {ib} overlap: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn the_melee_ring_runs_in_the_window_too() {
        let mut r = Rig::with_world((1280, 720), cstlo_ring::world::world());
        for _ in 0..140 {
            r.app.tick(0.05);
        }
        r.frame();
        r.dump("ring_1280x720");
        assert!(r.app.frames > 1);
    }

    #[test]
    fn the_third_person_arena_runs_in_the_window_too() {
        for px in [(1280, 720), (390, 844)] {
            let mut r = Rig::with_world(px, cstlo_tps::world::world());
            for _ in 0..140 {
                r.app.tick(0.05); // past the first countdown: the wave spawns
            }
            r.frame();
            r.dump(&format!("tps_{}x{}", px.0, px.1));
            assert_eq!(r.app.game.var_num("wave"), 1.0);
            assert!(r.app.game.enemies_alive() > 0);
        }
    }

    #[test]
    fn mouse_look_captures_on_click_turns_fires_and_esc_releases() {
        let mut r = Rig::with_world((1280, 720), cstlo_tps::world::world());
        assert!(!r.app.mouse_captured());
        let mid = (640.0, 300.0);
        let click = |r: &mut Rig| {
            let evs = vec![
                r.pointer.moved(&r.shared, mid),
                r.pointer.down(&r.shared, mid),
                r.pointer.up(&r.shared, mid),
            ];
            r.send(evs);
        };
        click(&mut r);
        assert!(r.app.mouse_captured(), "first click grabs the mouse");
        let (a0, p0) = (r.app.game.view().yaw, r.app.game.pitch());
        r.app.mouse_delta(120.0, 40.0);
        r.app.tick(0.05);
        assert!(r.app.game.view().yaw > a0 + 0.1, "turned right");
        assert!(r.app.game.pitch() < p0, "pointer down looks down");
        let ammo = r.app.game.var_num("ammo");
        click(&mut r);
        r.app.tick(0.1);
        assert!(
            r.app.game.var_num("ammo") < ammo,
            "a click while captured fires"
        );
        r.app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(
            !r.app.mouse_captured() && !r.app.should_quit(),
            "Esc releases first"
        );
        r.app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(r.app.should_quit(), "then quits");
    }

    #[test]
    fn touch_drag_outside_the_buttons_looks_around() {
        let mut r = Rig::with_world((844, 390), cstlo_tps::world::world());
        assert!(r.app.controls_shown);
        let (a, b) = ((420.0, 120.0), (500.0, 120.0)); // an empty spot of the picture
        let evs = vec![
            r.pointer.moved(&r.shared, a),
            r.pointer.down(&r.shared, a),
            r.pointer.moved(&r.shared, b),
            r.pointer.up(&r.shared, b),
            r.pointer.leave(),
        ];
        r.send(evs);
        let a0 = r.app.game.view().yaw;
        r.app.tick(0.05);
        assert!(
            r.app.game.view().yaw > a0 + 0.1,
            "dragged right: turned right"
        );
        assert!(!r.app.mouse_captured(), "touch never captures");
    }
}
