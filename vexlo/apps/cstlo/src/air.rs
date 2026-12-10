//! DOGFIGHT in a Vexlo window.
//!
//!   mouse: click the view to capture it, move to fly (it auto-centres), click to fire, Esc lets go
//!   keys:  W/S pitch, A/D roll, Q/E rudder, R/F throttle, Space fire, Enter/M missile, B bomb, C support call (railgun), V view, N sound on/off, Esc quit
//!   touch: drag the left pad to fly, buttons FIRE / MSL / BOMB / RAIL / THR+ / THR- / VIEW / AUTO / MUTE (auto-fire when on target)

use cstlo::{
    air::{AirGame, AirInput, AirWorld, Fate},
    render::Framebuffer,
};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    style::Color,
};
use vexlo::{
    app::{App, Config},
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::{Image, Overlay},
};

pub fn config() -> Config {
    Config {
        title: "DOGFIGHT",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: 22,
        bg: Color::Black,
        fg: Color::White,
    }
}

const PAD: u32 = 1;
const FIRE: u32 = 2;
const MSL: u32 = 3;
const THR_UP: u32 = 4;
const THR_DN: u32 = 5;
const VIEW: u32 = 6;
const AUTO: u32 = 7;
const LOOK: u32 = 8;
const BOMB: u32 = 9;
const SUPPORT: u32 = 10;
const MUTE: u32 = 11;
const TOUCH_WIDTH: f32 = 900.0;

#[derive(Clone, Copy, Default)]
struct Keys {
    pitch_up: bool,
    pitch_dn: bool,
    roll_l: bool,
    roll_r: bool,
    yaw_l: bool,
    yaw_r: bool,
    thr_up: bool,
    thr_dn: bool,
    fire: bool,
}

pub struct AirApp {
    pub game: AirGame,
    keys: Keys,
    /// Buttons currently held by the pointer.
    held: Option<u32>,
    mouse_fire: bool,
    missile: bool,
    bomb: bool,
    support: bool,
    view_toggle: u8,
    pad: Option<((f32, f32), (f32, f32))>,
    pad_rect: [f32; 4],
    look: (f64, f64),
    captured: bool,
    pub auto_fire: bool,
    /// Sound output (silent until the window app opens a device; see `Sound::open`).
    pub sound: crate::audio::Sound,
    pub touch: Option<bool>,
    pub controls_shown: bool,
    pub fb_size: (usize, usize),
    pub regions: Vec<(u32, [f32; 4])>,
    fb: Framebuffer,
    quit: bool,
    dt_acc: f32,
    /// Simulation and frame-time-budget rate (`--fps 60` or `--fps 144`).
    pub fps: u32,
    pub frames: u64,
    /// Internal resolution tier (0 full, 1 = 75%, 2 = 50%) chosen by the frame-time governor.
    pub tier: usize,
    /// Supersampling (`--aa x4|x16|x64|x256`); the governor still drops resolution first.
    pub aa: cstlo::quality::Aa,
    /// Draw the scene on the GPU (the window default) instead of on the CPU (`--cpu`, and what tests use).
    pub gpu: bool,
    /// Video memory the GPU renderer may use for its supersampling targets, in MB (`--vram`).
    pub vram_mb: u64,
    slow: u32,
    fast: u32,
}

impl AirApp {
    pub fn new(world: AirWorld) -> Self {
        AirApp {
            game: AirGame::new(world),
            keys: Keys::default(),
            held: None,
            mouse_fire: false,
            missile: false,
            bomb: false,
            support: false,
            view_toggle: 0,
            pad: None,
            pad_rect: [0.0; 4],
            look: (0.0, 0.0),
            captured: false,
            auto_fire: false,
            sound: crate::audio::Sound::silent(),
            touch: None,
            controls_shown: false,
            fb_size: (0, 0),
            regions: vec![],
            fb: Framebuffer::new(2, 2),
            quit: false,
            dt_acc: 0.0,
            fps: 60,
            frames: 0,
            tier: 0,
            aa: cstlo::quality::Aa::Off,
            gpu: false,
            vram_mb: 512,
            slow: 0,
            fast: 0,
        }
    }

    /// Frame-time governor: drop resolution quickly when over budget, climb back slowly.
    pub fn adapt(&mut self, render_secs: f64) {
        let budget = 1.0 / self.fps.max(1) as f64 * 0.6;
        if render_secs > budget {
            self.slow += 1;
            self.fast = 0;
            if self.slow >= 8 && self.tier < 2 {
                self.tier += 1;
                self.slow = 0;
            }
        } else {
            self.slow = 0;
            // would the next tier up still fit? (cost grows with the pixel count)
            let up = [1.0, 0.75, 0.5][self.tier.saturating_sub(1)] / [1.0, 0.75, 0.5][self.tier];
            if self.tier > 0 && render_secs * up * up < budget * 0.8 {
                self.fast += 1;
                if self.fast >= 90 {
                    self.tier -= 1;
                    self.fast = 0;
                }
            } else {
                self.fast = 0;
            }
        }
    }

    fn axis(neg: bool, pos: bool) -> f64 {
        (pos as i32 - neg as i32) as f64
    }

    fn take_input(&mut self) -> AirInput {
        let k = self.keys;
        let mut inp = AirInput {
            pitch: Self::axis(k.pitch_dn, k.pitch_up),
            roll: Self::axis(k.roll_l, k.roll_r),
            yaw: Self::axis(k.yaw_l, k.yaw_r),
            throttle: Self::axis(k.thr_dn, k.thr_up),
            fire: k.fire || self.mouse_fire,
            look: std::mem::take(&mut self.look),
            ..Default::default()
        };
        match self.held {
            Some(FIRE) => inp.fire = true,
            Some(THR_UP) => inp.throttle = 1.0,
            Some(THR_DN) => inp.throttle = -1.0,
            _ => {}
        }
        if self.missile {
            inp.missile = true;
            self.missile = false;
        }
        if self.support {
            inp.support = true;
            self.support = false;
        }
        if self.bomb {
            inp.bomb = true;
            self.bomb = false;
        }
        if self.view_toggle > 0 {
            inp.view = self.view_toggle % 2 == 1;
            self.view_toggle -= 1;
        }
        if let Some((c, p)) = self.pad {
            let r = (self.pad_rect[2].min(self.pad_rect[3]) * 0.5).max(1.0);
            let shape = |v: f32| {
                let v = (v / r).clamp(-1.0, 1.0);
                if v.abs() < 0.12 { 0.0 } else { v as f64 }
            };
            inp.roll += shape(p.0 - c.0);
            inp.pitch -= shape(p.1 - c.1) * if self.game.world.invert_y { -1.0 } else { 1.0 };
        }
        if self.auto_fire && !self.game.is_dead() {
            let g = &self.game;
            let (pp, f) = (g.player.pos, g.player.att.fwd);
            if g.enemies.iter().any(|e| {
                let to = e.pos - pp;
                let d = to.len();
                d < 650.0 && f.dot(to * (1.0 / d)) > 0.995
            }) {
                inp.fire = true;
            }
        }
        if matches!(self.game.fate, Fate::Dead { .. }) && self.held == Some(FIRE) {
            inp.restart = true;
        }
        inp
    }

    fn key_state(&mut self, key: KeyEvent, down: bool) {
        let k = &mut self.keys;
        match key.code {
            KeyCode::Up => k.pitch_up = down,
            KeyCode::Down => k.pitch_dn = down,
            KeyCode::Left => k.roll_l = down,
            KeyCode::Right => k.roll_r = down,
            KeyCode::Char(' ') => k.fire = down,
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'w' => k.pitch_up = down,
                's' => k.pitch_dn = down,
                'a' => k.roll_l = down,
                'd' => k.roll_r = down,
                'q' => k.yaw_l = down,
                'e' => k.yaw_r = down,
                'r' => k.thr_up = down,
                'f' => k.thr_dn = down,
                _ => {}
            },
            _ => {}
        }
    }
}

impl App for AirApp {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        let (w, h) = ov.cells(area.width as f32, area.height as f32);
        let controls = self.touch.unwrap_or(w < TOUCH_WIDTH || h > w);
        self.controls_shown = controls;
        self.regions.clear();
        let portrait = h > w * 1.05;
        let (vw, vh) = if portrait {
            (w, (w * 0.9).min(h * 0.55))
        } else {
            (w, h)
        };

        if self.gpu {
            // The graphics card draws the world at the window's own resolution (anti-aliased in video memory);
            // only the HUD, which is small, is still drawn here and laid over it with its transparency.
            let sw = vw.min(2560.0).max(64.0) as u32;
            let sh = ((sw as f32 * vh / vw) as u32).max(36);
            let hw = ((vw.min(960.0) as usize) / 8 * 8).max(128);
            let hh = (((hw as f32 * vh / vw) as usize) / 4 * 4).max(54);
            let quality = vexlo::scene3d::SceneQuality::for_factor(self.aa.factor().max(2));
            let frame =
                crate::gpu::scene_frame(&mut self.game, sw, sh, quality, self.vram_mb << 20);
            ov.scene("air-scene", frame, (0.0, 0.0), (vw, vh));
            let rgba = self.game.hud_rgba(hw, hh);
            ov.stream(
                "air-hud",
                Image {
                    width: hw as u32,
                    height: hh as u32,
                    rgba,
                },
                (0.0, 0.0),
                (vw, vh),
                [1.0; 4],
            );
            self.fb_size = (hw, hh);
            self.frames += 1;
            ov.hit(LOOK, (0.0, 0.0), (vw, vh));
        } else {
            let scale = [1.0, 0.75, 0.5][self.tier];
            let gw = (((vw / 2.0) * scale).round() as usize).clamp(128, 480);
            let gh = ((gw as f32 * vh / vw).round() as usize).clamp(54, 300);
            let (gw, gh) = (gw / 8 * 8, gh / 4 * 4);
            if self.fb.width() != gw || self.fb.height() != gh {
                self.fb.resize(gw, gh);
            }
            self.fb_size = (gw, gh);
            let t0 = std::time::Instant::now();
            self.game.render_aa(&mut self.fb, self.aa.factor());
            self.adapt(t0.elapsed().as_secs_f64());
            let mut rgba = Vec::with_capacity(gw * gh * 4);
            for y in 0..gh {
                for x in 0..gw {
                    let c = self.fb.get(x, y);
                    rgba.extend_from_slice(&[c.0, c.1, c.2, 255]);
                }
            }
            ov.stream(
                "air-view",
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
            ov.hit(LOOK, (0.0, 0.0), (vw, vh));
        }
        if !controls {
            return;
        }

        let unit = (w.min(h) * 0.12).clamp(44.0, 110.0);
        let gap = unit * 0.18;
        let base_y = h;
        let mut regions = vec![];
        let held = self.held;
        let mut btn =
            |ov: &mut Overlay, id: u32, o: (f32, f32), s: (f32, f32), label: &str, lit: bool| {
                ov.fill_rounded(
                    o,
                    s,
                    s.1 * 0.28,
                    [0.05, 0.06, 0.09, if lit { 0.7 } else { 0.43 }],
                );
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

        // Flight stick (left)
        let pad = unit * 2.2;
        let pad_o = (
            gap * 2.0,
            (base_y - pad - gap * 2.0).max(if portrait { vh + gap } else { 0.0 }),
        );
        self.pad_rect = [pad_o.0, pad_o.1, pad, pad];
        ov.fill_rounded(pad_o, (pad, pad), pad / 2.0, [0.05, 0.06, 0.09, 0.30]);
        ov.stroke_rounded(pad_o, (pad, pad), pad / 2.0, 2.0, [1.0, 1.0, 1.0, 0.35]);
        let (cx, cy) = (pad_o.0 + pad / 2.0, pad_o.1 + pad / 2.0);
        let knob = unit * 0.9;
        let (kx, ky) = self
            .pad
            .map(|(c, p)| {
                let r = pad / 2.0 - knob / 2.0;
                let (dx, dy) = (p.0 - c.0, p.1 - c.1);
                let len = (dx * dx + dy * dy).sqrt().max(0.001);
                let k = len.min(r) / len;
                (cx + dx * k, cy + dy * k)
            })
            .unwrap_or((cx, cy));
        ov.fill_rounded(
            (kx - knob / 2.0, ky - knob / 2.0),
            (knob, knob),
            knob / 2.0,
            [1.0, 1.0, 1.0, if self.pad.is_some() { 0.55 } else { 0.3 }],
        );
        ov.hit(PAD, pad_o, (pad, pad));

        // Buttons (right)
        let fire = unit * 1.6;
        let fo = (w - fire - gap * 2.0, base_y - fire - gap * 2.0);
        btn(ov, FIRE, fo, (fire, fire), "FIRE", held == Some(FIRE));
        let small = (unit * 1.0, unit * 0.9);
        let col = fo.0 - small.0 - gap;
        let bottom = fo.1 + fire - small.1;
        btn(ov, MSL, (col, bottom), small, "MSL", self.missile);
        btn(
            ov,
            AUTO,
            (col, bottom - small.1 - gap),
            small,
            "AUTO",
            self.auto_fire,
        );
        btn(
            ov,
            VIEW,
            (col, bottom - (small.1 + gap) * 2.0),
            small,
            "VIEW",
            false,
        );
        btn(
            ov,
            MUTE,
            (col, bottom - (small.1 + gap) * 3.0),
            small,
            "MUTE",
            self.sound.muted,
        );
        let col2 = col - small.0 - gap;
        btn(
            ov,
            THR_UP,
            (col2, bottom),
            small,
            "THR+",
            held == Some(THR_UP),
        );
        btn(
            ov,
            THR_DN,
            (col2, bottom - small.1 - gap),
            small,
            "THR-",
            held == Some(THR_DN),
        );
        btn(
            ov,
            BOMB,
            (col2, bottom - (small.1 + gap) * 2.0),
            small,
            "BOMB",
            self.bomb,
        );
        btn(
            ov,
            SUPPORT,
            (col2, bottom - (small.1 + gap) * 3.0),
            small,
            "RAIL",
            self.support,
        );
        regions.push((PAD, self.pad_rect));
        self.regions = regions;
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press { id: LOOK, .. } => {
                if self.captured {
                    self.mouse_fire = true;
                } else if !self.controls_shown {
                    self.captured = true;
                }
            }
            UiEvent::Press { id: PAD, pos } => self.pad = Some((pos, pos)),
            UiEvent::Drag { id: PAD, pos } => {
                if let Some((c, _)) = self.pad {
                    self.pad = Some((c, pos));
                }
            }
            UiEvent::Press {
                id: id @ (FIRE | THR_UP | THR_DN),
                ..
            } => self.held = Some(id),
            UiEvent::Press { id: MSL, .. } => self.missile = true,
            UiEvent::Press { id: BOMB, .. } => self.bomb = true,
            UiEvent::Press { id: SUPPORT, .. } => self.support = true,
            UiEvent::Press { id: VIEW, .. } => self.view_toggle = 2,
            UiEvent::Press { id: MUTE, .. } => self.sound.muted = !self.sound.muted,
            UiEvent::Press { id: AUTO, .. } => self.auto_fire = !self.auto_fire,
            _ => {}
        }
        if matches!(ev, UiEvent::Click(_) | UiEvent::Release) {
            self.pad = None;
            self.held = None;
            self.mouse_fire = false;
        }
    }

    fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                if self.captured {
                    self.captured = false;
                } else {
                    self.quit = true;
                }
            }
            KeyCode::Enter => self.missile = true,
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'm' => self.missile = true,
                'b' => self.bomb = true,
                'c' => self.support = true,
                'v' => self.view_toggle = 2,
                'n' => self.sound.muted = !self.sound.muted,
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
        self.keys = Keys::default();
        self.pad = None;
        self.held = None;
        self.mouse_fire = false;
    }

    fn mouse_captured(&self) -> bool {
        self.captured
    }

    fn mouse_delta(&mut self, dx: f64, dy: f64) {
        self.look.0 += dx;
        self.look.1 += dy;
    }

    fn tick(&mut self, dt: f32) {
        self.dt_acc += dt.min(0.25);
        let step = 1.0 / self.fps.clamp(30, 360) as f32;
        while self.dt_acc >= step {
            self.dt_acc -= step;
            let inp = self.take_input();
            self.game.step(step as f64, &inp);
            let ev = self.game.take_sounds();
            self.sound.play(ev, step as f64);
        }
    }

    fn title(&self) -> Option<String> {
        Some(format!(
            "DOGFIGHT - wave {} - score {}",
            self.game.wave, self.game.score
        ))
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;
    use ratatui::{Terminal, backend::TestBackend};
    use std::sync::Arc;
    use vexlo::{app::render_frame, input::Pointer, overlay::Shared};

    struct Rig {
        app: AirApp,
        term: Terminal<TestBackend>,
        shared: Arc<Shared>,
        pointer: Pointer,
        cell: (f32, f32),
    }

    impl Rig {
        fn new(px: (u32, u32)) -> Rig {
            let cell = config().cell_size();
            let (cols, rows) = ((px.0 as f32 / cell.0) as u16, (px.1 as f32 / cell.1) as u16);
            let cell = vexlo::app::fit_cell(cell, px);
            let mut r = Rig {
                app: AirApp::new(cstlo_air::world::world()),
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
        fn center(&self, id: u32) -> (f32, f32) {
            let r = self
                .app
                .regions
                .iter()
                .rev()
                .find(|r| r.0 == id)
                .unwrap_or_else(|| panic!("no region {id}"))
                .1;
            (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
        }
        fn send(&mut self, evs: Vec<Option<UiEvent>>) {
            for ev in evs.into_iter().flatten() {
                self.app.event(ev);
            }
        }
        fn hold(&mut self, id: u32, secs: f32) {
            let p = self.center(id);
            let evs = vec![
                self.pointer.moved(&self.shared, p),
                self.pointer.down(&self.shared, p),
            ];
            self.send(evs);
            let mut t = 0.0;
            while t < secs {
                self.app.tick(1.0 / 30.0);
                t += 1.0 / 30.0;
            }
            let evs = vec![self.pointer.up(&self.shared, p), self.pointer.leave()];
            self.send(evs);
        }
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

    fn press(r: &mut Rig, c: char) {
        r.app
            .key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    #[test]
    fn renders_at_desktop_and_phone_sizes() {
        for px in [(1280, 720), (844, 390), (390, 844), (320, 568)] {
            let mut r = Rig::new(px);
            for _ in 0..200 {
                r.app.tick(0.05);
            }
            r.frame();
            r.dump(&format!("air_{}x{}", px.0, px.1));
            assert!(r.app.fb_size.0 >= 96);
            assert_eq!(r.app.controls_shown, px.0 < 900 || px.1 > px.0);
        }
    }

    #[test]
    fn fps_sets_the_simulation_rate_and_the_governor_budget() {
        for fps in [60u32, 144] {
            let mut a = AirApp::new(cstlo_air::world::world());
            a.fps = fps;
            let t0 = a.game.time;
            for _ in 0..fps {
                a.tick(1.0 / fps as f32);
            }
            // one second of wall time is one second of game time at either rate
            assert!(
                (a.game.time - t0 - 1.0).abs() < 0.05,
                "{fps}: {}",
                a.game.time - t0
            );
        }
        // a 6 ms frame is fine for 60 fps but over budget for 144 fps
        let mut slow = AirApp::new(cstlo_air::world::world());
        slow.fps = 144;
        let mut ok = AirApp::new(cstlo_air::world::world());
        for _ in 0..40 {
            slow.adapt(0.006);
            ok.adapt(0.006);
        }
        assert!(
            slow.tier > 0 && ok.tier == 0,
            "144: {} 60: {}",
            slow.tier,
            ok.tier
        );
    }

    #[test]
    fn governor_drops_resolution_when_slow_and_recovers() {
        let mut a = AirApp::new(cstlo_air::world::world());
        for _ in 0..40 {
            a.adapt(0.02);
        }
        assert_eq!(a.tier, 2, "stays within the lowest tier");
        for _ in 0..400 {
            a.adapt(0.001);
        }
        assert_eq!(a.tier, 0);
        for _ in 0..400 {
            a.adapt(0.012);
        }
        assert!(a.tier >= 1);
    }

    #[test]
    fn keys_fly_and_release() {
        let mut r = Rig::new((1280, 720));
        press(&mut r, 'd');
        for _ in 0..6 {
            r.app.tick(0.05);
        }
        assert!(
            r.app.game.player.att.bank() > 0.4,
            "bank {}",
            r.app.game.player.att.bank()
        );
        r.app
            .key_up(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        press(&mut r, ' ');
        r.app.tick(0.2);
        assert!(!r.app.game.bullets.is_empty(), "space fires");
        r.app
            .key_up(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        let thr = r.app.game.player.throttle;
        press(&mut r, 'r');
        r.app.tick(0.5);
        assert!(r.app.game.player.throttle > thr);
        press(&mut r, 'v');
        r.app.tick(0.1);
        assert!(r.app.game.cockpit);
    }

    #[test]
    fn mouse_captures_flies_and_esc_releases() {
        let mut r = Rig::new((1280, 720));
        let mid = (640.0, 300.0);
        let evs = vec![
            r.pointer.moved(&r.shared, mid),
            r.pointer.down(&r.shared, mid),
            r.pointer.up(&r.shared, mid),
        ];
        r.send(evs);
        assert!(r.app.mouse_captured());
        r.app.mouse_delta(400.0, 0.0);
        r.app.tick(0.1);
        assert!(
            r.app.game.player.att.bank() > 0.05 && r.app.game.stick.0 > 0.2,
            "mouse right banks right"
        );
        r.app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!r.app.mouse_captured() && !r.app.should_quit());
        r.app.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(r.app.should_quit());
    }

    #[test]
    fn touch_buttons_work_and_stay_on_screen() {
        for px in [(844, 390), (390, 844), (320, 568)] {
            let mut r = Rig::new(px);
            assert!(r.app.controls_shown);
            for (id, [x, y, w, h]) in r.app.regions.clone() {
                assert!(
                    x >= -0.5
                        && y >= -0.5
                        && x + w <= px.0 as f32 + 0.5
                        && y + h <= px.1 as f32 + 0.5,
                    "{px:?} region {id} off screen"
                );
            }
            let rs = r.app.regions.clone();
            for (i, a) in rs.iter().enumerate() {
                for b in &rs[i + 1..] {
                    let (a, b) = (a.1, b.1);
                    let overlap = a[0] < b[0] + b[2]
                        && b[0] < a[0] + a[2]
                        && a[1] < b[1] + b[3]
                        && b[1] < a[1] + a[3];
                    assert!(!overlap, "{px:?} overlap {a:?} {b:?}");
                }
            }
            r.hold(FIRE, 0.3);
            assert!(!r.app.game.bullets.is_empty(), "FIRE held shoots");
            let thr = r.app.game.player.throttle;
            r.hold(THR_DN, 0.5);
            assert!(r.app.game.player.throttle < thr);
            let m = r.app.game.missiles_left;
            r.hold(MSL, 0.1);
            assert_eq!(r.app.game.missiles_left, m - 1);
            let b = r.app.game.bombs_left;
            r.hold(BOMB, 0.1);
            assert_eq!(r.app.game.bombs_left, b - 1, "BOMB drops one");
            r.hold(VIEW, 0.1);
            assert!(r.app.game.cockpit);
            r.hold(AUTO, 0.05);
            assert!(r.app.auto_fire);
        }
    }

    #[test]
    fn gpu_mode_hands_the_scene_to_the_gpu_and_overlays_a_transparent_hud() {
        let mut r = Rig::new((844, 390));
        r.app.gpu = true;
        r.app.aa = cstlo::quality::Aa::X4;
        r.hold(FIRE, 0.1);
        r.frame();
        let frame = r
            .shared
            .take_scene()
            .expect("the scene is queued for the GPU");
        assert!(
            frame.size.0 >= 640 && frame.opaque.len() > 100,
            "{:?} {}",
            frame.size,
            frame.opaque.len()
        );
        assert_eq!(
            frame.quality,
            vexlo::scene3d::SceneQuality {
                msaa: 4,
                supersample: 1
            }
        );
        assert_eq!(frame.vram_budget, 512 << 20);
        let hud = r
            .shared
            .picture("air-hud", || None)
            .and_then(|i| r.shared.image(i))
            .expect("the HUD layer");
        let alphas: Vec<u8> = hud.rgba.chunks(4).map(|p| p[3]).collect();
        assert!(
            alphas.iter().any(|&a| a == 0) && alphas.iter().any(|&a| a > 200),
            "the HUD is mostly clear with solid marks"
        );
        assert!(alphas.iter().filter(|&&a| a == 0).count() * 10 > alphas.len() * 8);
        // CPU mode (the default) does not use the GPU path
        let mut c = Rig::new((844, 390));
        c.hold(FIRE, 0.1);
        c.frame();
        assert!(c.shared.take_scene().is_none());
    }

    #[test]
    fn the_game_plays_sounds_and_n_and_the_mute_button_silence_them() {
        use crate::audio::tests::Recorder;
        use std::{cell::RefCell, rc::Rc};
        let mut r = Rig::new((844, 390));
        let log = Rc::new(RefCell::new(vec![]));
        r.app.sound = crate::audio::Sound::with_output(Box::new(Recorder(log.clone())), None);
        r.hold(FIRE, 0.3);
        assert!(!log.borrow().is_empty(), "gunfire is heard");
        let n = log.borrow().len();
        press(&mut r, 'n');
        assert!(r.app.sound.muted);
        r.hold(FIRE, 0.3);
        assert_eq!(log.borrow().len(), n, "muted");
        r.hold(MUTE, 0.1);
        assert!(!r.app.sound.muted, "the MUTE button toggles it back");
        r.hold(FIRE, 0.3);
        assert!(log.borrow().len() > n);
    }

    #[test]
    fn the_rail_button_and_the_c_key_call_the_railgun_on_wave_8() {
        let mut r = Rig::new((844, 390));
        r.app.game.wave = 7;
        r.app.game.enemies.clear();
        r.app.game.phase = cstlo::air::Phase::Intermission(0.0);
        r.hold(AUTO, 0.05); // lets wave 8 start (and its Sky Ship appear)
        assert_eq!(r.app.game.wave, 8);
        assert!(r.app.game.railgun_wave());
        r.hold(SUPPORT, 0.1);
        assert!(r.app.game.support_cd > 100.0, "the RAIL button calls it in");
        let mut r = Rig::new((844, 390));
        r.app.game.wave = 7;
        r.app.game.enemies.clear();
        r.app.game.phase = cstlo::air::Phase::Intermission(0.0);
        r.hold(AUTO, 0.05);
        r.app.support = true; // what the C key does
        r.hold(AUTO, 0.05);
        assert!(r.app.game.support_cd > 100.0);
    }

    #[test]
    fn stick_pad_banks_and_pitches() {
        let mut r = Rig::new((844, 390));
        let c = r.center(PAD);
        let to = (c.0 + 60.0, c.1 - 60.0);
        let evs = vec![
            r.pointer.moved(&r.shared, c),
            r.pointer.down(&r.shared, c),
            r.pointer.moved(&r.shared, to),
        ];
        r.send(evs);
        for _ in 0..20 {
            r.app.tick(0.05);
        }
        let a = &r.app.game.player.att;
        assert!(
            a.bank() > 0.3 && a.elevation() > 0.05,
            "bank {} elev {}",
            a.bank(),
            a.elevation()
        );
    }

    #[test]
    fn auto_fire_shoots_only_with_a_target_in_the_sights() {
        let mut r = Rig::new((1280, 720));
        r.app.auto_fire = true;
        r.app.tick(0.3);
        assert!(r.app.game.bullets.is_empty());
        for _ in 0..70 {
            r.app.tick(0.05); // wave spawns
        }
        let g = &mut r.app.game;
        g.enemies.truncate(1);
        g.enemies[0].pos = g.player.pos + g.player.att.fwd * 300.0;
        r.app.tick(0.1);
        assert!(!r.app.game.bullets.is_empty());
    }
}
