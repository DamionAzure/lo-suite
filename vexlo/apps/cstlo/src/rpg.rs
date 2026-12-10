//! LANTERN QUAY in a Vexlo window.
//!
//!   keys:  arrows / WASD walk, Z / Enter / Space talk and confirm, X / Backspace / Esc cancel (Esc in the field opens the menu), Tab / C menu
//!   touch: the on-screen pad walks, A confirms, B cancels, MENU opens the menu
//!
//! The painted world is drawn on the CPU at 480x272 (cheap, so it runs anywhere) and the window stretches it to fit;
//! the text windows are drawn at the window's own resolution on top.

use cstlo::render::Framebuffer;
use cstlo_rpg::{Game, Input, VIEW_H, VIEW_W, ui::UiItem};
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
        title: "LANTERN QUAY",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: 22,
        bg: Color::Black,
        fg: Color::White,
    }
}

const UP: u32 = 1;
const DOWN: u32 = 2;
const LEFT: u32 = 3;
const RIGHT: u32 = 4;
const BTN_OK: u32 = 5;
const BTN_CANCEL: u32 = 6;
const BTN_MENU: u32 = 7;
const TOUCH_WIDTH: f32 = 900.0;

#[derive(Clone, Copy, Default)]
struct Held {
    up: bool,
    down: bool,
    left: bool,
    right: bool,
}

pub struct RpgApp {
    pub game: Game,
    held: Held,
    /// Direction held by the on-screen pad.
    pad: Option<u32>,
    pressed: Input,
    fb: Framebuffer,
    pub fps: u32,
    pub touch: Option<bool>,
    pub controls_shown: bool,
    pub regions: Vec<(u32, [f32; 4])>,
    /// Where the game picture sits in the window: x, y, width, height in pixels.
    pub view_rect: [f32; 4],
    dt_acc: f32,
    pub frames: u64,
}

impl RpgApp {
    pub fn new() -> Self {
        RpgApp {
            game: Game::new(),
            held: Held::default(),
            pad: None,
            pressed: Input::default(),
            fb: Framebuffer::new(VIEW_W, VIEW_H),
            fps: 60,
            touch: None,
            controls_shown: false,
            regions: vec![],
            view_rect: [0.0; 4],
            dt_acc: 0.0,
            frames: 0,
        }
    }

    fn take_input(&mut self) -> Input {
        let mut i = std::mem::take(&mut self.pressed);
        let h = self.held;
        let pad = self.pad;
        i.dx = (h.right || pad == Some(RIGHT)) as i32 - (h.left || pad == Some(LEFT)) as i32;
        i.dy = (h.down || pad == Some(DOWN)) as i32 - (h.up || pad == Some(UP)) as i32;
        i
    }

    fn key_state(&mut self, key: KeyEvent, down: bool) -> Option<Dir> {
        let d = match key.code {
            KeyCode::Up => Dir::Up,
            KeyCode::Down => Dir::Down,
            KeyCode::Left => Dir::Left,
            KeyCode::Right => Dir::Right,
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'w' => Dir::Up,
                's' => Dir::Down,
                'a' => Dir::Left,
                'd' => Dir::Right,
                _ => return None,
            },
            _ => return None,
        };
        match d {
            Dir::Up => self.held.up = down,
            Dir::Down => self.held.down = down,
            Dir::Left => self.held.left = down,
            Dir::Right => self.held.right = down,
        }
        Some(d)
    }

    fn press_dir(&mut self, d: Dir) {
        match d {
            Dir::Up => self.pressed.up = true,
            Dir::Down => self.pressed.down = true,
            Dir::Left => self.pressed.left = true,
            Dir::Right => self.pressed.right = true,
        }
    }
}

impl Default for RpgApp {
    fn default() -> Self {
        RpgApp::new()
    }
}

#[derive(Clone, Copy)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
}

fn col(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], c[3] * a]
}

impl App for RpgApp {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        let (w, h) = ov.cells(area.width as f32, area.height as f32);
        let controls = self.touch.unwrap_or(w < TOUCH_WIDTH || h > w);
        self.controls_shown = controls;
        self.regions.clear();
        // fit the 480x272 picture; in portrait windows it sits at the top with the controls below
        let aspect = VIEW_W as f32 / VIEW_H as f32;
        let avail_h = if h > w * 1.05 {
            (h * 0.55).min(w / aspect)
        } else {
            h
        };
        let (vw, vh) = if w / avail_h > aspect {
            (avail_h * aspect, avail_h)
        } else {
            (w, w / aspect)
        };
        let (ox, oy) = (
            (w - vw) / 2.0,
            if h > w * 1.05 { 0.0 } else { (h - vh) / 2.0 },
        );
        self.view_rect = [ox, oy, vw, vh];
        self.game.render(&mut self.fb);
        let mut rgba = Vec::with_capacity(VIEW_W * VIEW_H * 4);
        for p in self.fb.pixels() {
            rgba.extend_from_slice(&[p.0, p.1, p.2, 255]);
        }
        ov.stream(
            "rpg-view",
            Image {
                width: VIEW_W as u32,
                height: VIEW_H as u32,
                rgba,
            },
            (ox, oy),
            (vw, vh),
            [1.0; 4],
        );
        self.frames += 1;

        let s = vw / VIEW_W as f32;
        for item in self.game.ui() {
            match item {
                UiItem::Window { x, y, w: ww, h: wh } => {
                    let (o, sz) = ((ox + x * s, oy + y * s), (ww * s, wh * s));
                    let r = 6.0 * s;
                    ov.fill_rounded(o, sz, r, [0.03, 0.05, 0.30, 0.93]);
                    ov.fill_rounded(
                        (o.0 + 2.0 * s, o.1 + 2.0 * s),
                        (sz.0 - 4.0 * s, sz.1 * 0.45),
                        r * 0.6,
                        [0.25, 0.34, 0.8, 0.28],
                    );
                    ov.stroke_rounded(o, sz, r, 2.0 * s, [0.92, 0.94, 1.0, 0.95]);
                    ov.stroke_rounded(
                        (o.0 + 3.0 * s, o.1 + 3.0 * s),
                        (sz.0 - 6.0 * s, sz.1 - 6.0 * s),
                        r * 0.6,
                        1.0 * s,
                        [0.35, 0.45, 0.9, 0.7],
                    );
                }
                UiItem::Text {
                    x,
                    y,
                    s: txt,
                    px,
                    col: c,
                } => {
                    // a dark shadow keeps text readable over the picture
                    ov.label(
                        (ox + x * s + 1.0 * s, oy + y * s + 1.0 * s),
                        &txt,
                        px * s,
                        [0.0, 0.0, 0.1, 0.8 * c[3]],
                    );
                    ov.label((ox + x * s, oy + y * s), &txt, px * s, c);
                }
                UiItem::Bar {
                    x,
                    y,
                    w: bw,
                    h: bh,
                    frac,
                    col: c,
                } => {
                    let (o, sz) = ((ox + x * s, oy + y * s), (bw * s, bh * s));
                    ov.fill_rounded(o, sz, sz.1 / 2.0, [0.0, 0.0, 0.1, 0.8]);
                    if frac > 0.0 {
                        ov.fill_rounded(o, (sz.0 * frac.clamp(0.0, 1.0), sz.1), sz.1 / 2.0, c);
                    }
                }
                UiItem::Cursor { x, y } => {
                    ov.label(
                        (ox + x * s + 1.0 * s, oy + y * s + 1.0 * s),
                        ">",
                        13.0 * s,
                        [0.0, 0.0, 0.1, 0.8],
                    );
                    ov.label(
                        (ox + x * s, oy + y * s),
                        ">",
                        13.0 * s,
                        [1.0, 0.9, 0.4, 1.0],
                    );
                }
                UiItem::Fade(a) => ov.fill((0.0, 0.0), (w, h), [0.0, 0.0, 0.0, a.clamp(0.0, 1.0)]),
            }
        }

        if !controls {
            return;
        }
        let unit = (w.min(h) * 0.12).clamp(44.0, 100.0);
        let gap = unit * 0.14;
        let base = h;
        let mut regions = vec![];
        let held = self.pad;
        let mut btn =
            |ov: &mut Overlay, id: u32, o: (f32, f32), sz: (f32, f32), label: &str, lit: bool| {
                ov.fill_rounded(
                    o,
                    sz,
                    sz.1 * 0.28,
                    [0.05, 0.06, 0.09, if lit { 0.7 } else { 0.43 }],
                );
                ov.stroke_rounded(
                    o,
                    sz,
                    sz.1 * 0.28,
                    2.0,
                    [1.0, 1.0, 1.0, if lit { 0.95 } else { 0.55 }],
                );
                let px = (sz.1 * 0.36).clamp(12.0, 34.0);
                let (tw, th) = ov.text_size(label, px);
                ov.label(
                    (o.0 + (sz.0 - tw) / 2.0, o.1 + (sz.1 - th) / 2.0),
                    label,
                    px,
                    [1.0; 4],
                );
                ov.hit(id, o, sz);
                regions.push((id, [o.0, o.1, sz.0, sz.1]));
            };
        // d-pad (left)
        let c = (
            gap * 2.0 + unit * 1.5,
            (base - gap * 2.0 - unit * 1.5)
                .max(if h > w * 1.05 { vh + gap } else { 0.0 } + unit * 1.5),
        );
        let sq = (unit, unit);
        btn(
            ov,
            UP,
            (c.0 - unit / 2.0, c.1 - unit * 1.5 - gap),
            sq,
            "^",
            held == Some(UP),
        );
        btn(
            ov,
            DOWN,
            (c.0 - unit / 2.0, c.1 + unit / 2.0 + gap),
            sq,
            "v",
            held == Some(DOWN),
        );
        btn(
            ov,
            LEFT,
            (c.0 - unit * 1.5 - gap, c.1 - unit / 2.0),
            sq,
            "<",
            held == Some(LEFT),
        );
        btn(
            ov,
            RIGHT,
            (c.0 + unit / 2.0 + gap, c.1 - unit / 2.0),
            sq,
            ">",
            held == Some(RIGHT),
        );
        // buttons (right)
        let big = unit * 1.3;
        let o = (w - big - gap * 2.0, c.1 - big / 2.0);
        btn(ov, BTN_OK, o, (big, big), "A", false);
        btn(
            ov,
            BTN_CANCEL,
            (o.0 - big - gap, o.1 + big * 0.35),
            (big * 0.9, big * 0.9),
            "B",
            false,
        );
        btn(
            ov,
            BTN_MENU,
            (o.0 + big * 0.1, o.1 - big * 0.8 - gap),
            (big * 0.9, big * 0.7),
            "MENU",
            false,
        );
        self.regions = regions;
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press {
                id: id @ (UP | DOWN | LEFT | RIGHT),
                ..
            } => {
                self.pad = Some(id);
                self.press_dir(match id {
                    UP => Dir::Up,
                    DOWN => Dir::Down,
                    LEFT => Dir::Left,
                    _ => Dir::Right,
                });
            }
            UiEvent::Press { id: BTN_OK, .. } => self.pressed.ok = true,
            UiEvent::Press { id: BTN_CANCEL, .. } => self.pressed.cancel = true,
            UiEvent::Press { id: BTN_MENU, .. } => self.pressed.menu = true,
            _ => {}
        }
        if matches!(ev, UiEvent::Click(_) | UiEvent::Release) {
            self.pad = None;
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if let Some(d) = self.key_state(key, true) {
            self.press_dir(d);
            return;
        }
        match key.code {
            KeyCode::Enter | KeyCode::Char(' ') => self.pressed.ok = true,
            KeyCode::Backspace => self.pressed.cancel = true,
            KeyCode::Esc => {
                // in the field Esc opens the menu; everywhere else it backs out
                self.pressed.cancel = true;
                if self.game.scene == cstlo_rpg::Scene::Field {
                    self.pressed.menu = true;
                }
            }
            KeyCode::Tab => self.pressed.menu = true,
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'z' | 'e' => self.pressed.ok = true,
                'x' => self.pressed.cancel = true,
                'c' | 'm' => self.pressed.menu = true,
                't' => self.touch = Some(!self.controls_shown),
                _ => {}
            },
            _ => {}
        }
    }

    fn key_up(&mut self, key: KeyEvent) {
        self.key_state(key, false);
    }

    fn focus_lost(&mut self) {
        self.held = Held::default();
        self.pad = None;
    }

    fn tick(&mut self, dt: f32) {
        self.dt_acc += dt.min(0.25);
        let step = 1.0 / self.fps.clamp(30, 360) as f32;
        while self.dt_acc >= step {
            self.dt_acc -= step;
            let inp = self.take_input();
            self.game.step(step, &inp);
        }
    }

    fn title(&self) -> Option<String> {
        Some(format!("LANTERN QUAY - {}", self.game.map.name))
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
        app: RpgApp,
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
                app: RpgApp::new(),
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
        fn tap(&mut self, id: u32) {
            let p = self.center(id);
            let evs = [
                self.pointer.moved(&self.shared, p),
                self.pointer.down(&self.shared, p),
                self.pointer.up(&self.shared, p),
                self.pointer.leave(),
            ];
            for e in evs.into_iter().flatten() {
                self.app.event(e);
            }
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

    fn press(r: &mut Rig, code: KeyCode) {
        r.app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn renders_at_desktop_and_phone_sizes_and_keeps_the_picture_in_the_window() {
        for px in [(1280, 720), (844, 390), (390, 844), (320, 568)] {
            let mut r = Rig::new(px);
            for _ in 0..60 {
                r.app.tick(0.05);
            }
            r.frame();
            r.dump(&format!("rpg_{}x{}", px.0, px.1));
            let [x, y, w, h] = r.app.view_rect;
            assert!(
                x >= -0.5 && y >= -0.5 && x + w <= px.0 as f32 + 0.5 && y + h <= px.1 as f32 + 0.5,
                "{px:?} {:?}",
                r.app.view_rect
            );
            assert!((w / h - 480.0 / 272.0).abs() < 0.02);
            assert_eq!(r.app.controls_shown, px.0 < 900 || px.1 > px.0);
            if px.1 > px.0 {
                // controls live below the picture on a portrait phone
                assert!(r.center(BTN_OK).1 > y + h, "{px:?}");
            }
        }
    }

    #[test]
    fn keys_walk_and_talk() {
        let mut r = Rig::new((1280, 720));
        // the prologue: Enter skips the typing, a second Enter moves on, and so on until the field
        for _ in 0..30 {
            r.app.tick(1.5);
            press(&mut r, KeyCode::Enter);
            r.app.tick(0.02);
            if r.app.game.scene == cstlo_rpg::Scene::Field {
                break;
            }
        }
        assert_eq!(r.app.game.scene, cstlo_rpg::Scene::Field);
        let x0 = r.app.game.px;
        press(&mut r, KeyCode::Right);
        for _ in 0..30 {
            r.app.tick(1.0 / 60.0);
        }
        assert!(r.app.game.px > x0 + 10.0, "held right walks");
        r.app
            .key_up(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        let x1 = r.app.game.px;
        for _ in 0..30 {
            r.app.tick(1.0 / 60.0);
        }
        assert!((r.app.game.px - x1).abs() < 0.01, "released stops");
        // Esc opens the menu in the field and closes it again
        press(&mut r, KeyCode::Esc);
        r.app.tick(0.02);
        assert_eq!(r.app.game.scene, cstlo_rpg::Scene::Menu);
        press(&mut r, KeyCode::Esc);
        r.app.tick(0.02);
        assert_eq!(r.app.game.scene, cstlo_rpg::Scene::Field);
    }

    #[test]
    fn the_touch_pad_walks_and_the_buttons_work() {
        let mut r = Rig::new((844, 390));
        assert!(r.app.controls_shown);
        for _ in 0..30 {
            r.app.tick(1.5);
            r.tap(BTN_OK);
            r.app.tick(0.02);
            r.frame();
            if r.app.game.scene == cstlo_rpg::Scene::Field {
                break;
            }
        }
        assert_eq!(r.app.game.scene, cstlo_rpg::Scene::Field);
        let y0 = r.app.game.py;
        let p = r.center(DOWN);
        for e in [r.pointer.moved(&r.shared, p), r.pointer.down(&r.shared, p)]
            .into_iter()
            .flatten()
        {
            r.app.event(e);
        }
        for _ in 0..30 {
            r.app.tick(1.0 / 60.0);
        }
        for e in [r.pointer.up(&r.shared, p), r.pointer.leave()]
            .into_iter()
            .flatten()
        {
            r.app.event(e);
        }
        assert!(r.app.game.py > y0 + 10.0, "the pad walked down");
        r.tap(BTN_MENU);
        r.app.tick(0.02);
        assert_eq!(r.app.game.scene, cstlo_rpg::Scene::Menu);
        r.frame();
        r.dump("rpg_menu_touch");
        r.tap(BTN_CANCEL);
        r.app.tick(0.02);
        r.tap(BTN_CANCEL);
        r.app.tick(0.02);
        assert_eq!(r.app.game.scene, cstlo_rpg::Scene::Field);
    }

    #[test]
    fn fps_sets_the_simulation_rate() {
        for fps in [60u32, 144] {
            let mut a = RpgApp::new();
            a.fps = fps;
            a.game.scene = cstlo_rpg::Scene::Field;
            let t0 = a.game.t;
            for _ in 0..fps {
                a.tick(1.0 / fps as f32);
            }
            assert!(
                (a.game.t - t0 - 1.0).abs() < 0.05,
                "{fps}: {}",
                a.game.t - t0
            );
        }
    }

    #[test]
    fn a_battle_shows_windows_over_the_picture() {
        let mut r = Rig::new((1280, 720));
        r.app.game.scene = cstlo_rpg::Scene::Field;
        r.app.game.start_battle(
            vec![cstlo_rpg::data::Foe::Wisp, cstlo_rpg::data::Foe::DockRat],
            false,
        );
        for _ in 0..200 {
            r.app.tick(0.02);
        }
        r.frame();
        r.dump("rpg_battle");
        assert_eq!(r.app.game.scene, cstlo_rpg::Scene::Battle);
        // the command window is up and the sprites include the view plus many text labels
        assert!(
            r.shared.sprites().len() > 30,
            "{} sprites",
            r.shared.sprites().len()
        );
    }
}
