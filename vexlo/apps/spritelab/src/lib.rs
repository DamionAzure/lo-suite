//! # SpriteLab
//!
//! A Vexlo test app for the overlay layer, in the spirit of the original demo. Four pages
//! (`Tab`, `←`/`→` or `1`-`4`; `q` quits):
//!
//! 1. **Pictures**: generated images through `Overlay::picture` (stretched, tinted, half-transparent),
//!    plus a picture that fails to load, which must draw nothing and be asked for only once.
//! 2. **Shapes**: rounded fills (radius 0-24), rounded strokes (1-6px), alpha overlap and z-order.
//! 3. **Motion**: sprites driven by the frame clock `t`: orbiting, bouncing and pulsing.
//! 4. **Stress**: `+`/`-` (or the on-screen buttons) add or remove 100 sprites; the count is shown.

use std::cell::Cell;

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    style::Color,
    widgets::Block,
};
use vexlo::{
    app::{App, Config},
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::{Image, Overlay},
};

pub const FONT_PX: u32 = 20;
pub const PAGES: [&str; 4] = ["pictures", "shapes", "motion", "stress"];
pub const PLUS: u32 = 1;
pub const MINUS: u32 = 2;
pub const STEP: usize = 100;
pub const MAX_STRESS: usize = 5000;

pub fn config() -> Config {
    Config {
        title: "SpriteLab — Vexlo overlay test",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: FONT_PX,
        bg: Color::Rgb(0x12, 0x14, 0x1C),
        fg: Color::Rgb(0xD7, 0xDE, 0xEA),
    }
}

pub struct SpriteLab {
    pub page: usize,
    pub stress: usize,
    pub quit: bool,
    /// How many times the picture loaders ran (they should run once per key, ever).
    pub loads: Cell<u32>,
    /// How many times the failing loader was asked.
    pub failed_loads: Cell<u32>,
}

impl SpriteLab {
    pub fn new() -> Self {
        SpriteLab { page: 0, stress: 300, quit: false, loads: Cell::new(0), failed_loads: Cell::new(0) }
    }
}
impl Default for SpriteLab {
    fn default() -> Self {
        Self::new()
    }
}

/// A `w`×`h` checkerboard of two colors (cell size `n`).
pub fn checker(w: u32, h: u32, n: u32, a: [u8; 4], b: [u8; 4]) -> Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(if (x / n + y / n) % 2 == 0 { &a } else { &b });
        }
    }
    Image { width: w, height: h, rgba }
}

/// A horizontal red→blue gradient with a vertical alpha fade.
pub fn gradient(w: u32, h: u32) -> Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let f = x as f32 / (w - 1).max(1) as f32;
            rgba.extend_from_slice(&[(255.0 * (1.0 - f)) as u8, 80, (255.0 * f) as u8, (255.0 * (1.0 - y as f32 / h as f32)) as u8]);
        }
    }
    Image { width: w, height: h, rgba }
}

impl App for SpriteLab {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32) {
        let area = frame.area();
        let title = format!(" SpriteLab · {} ({}/{}) · Tab/←→/1-4 pages · q quits ", PAGES[self.page], self.page + 1, PAGES.len());
        frame.render_widget(Block::bordered().title(title), area);
        let (cw, ch) = ov.cells(1.0, 1.0);
        let (x0, y0) = (2.0 * cw, 2.0 * ch);

        match self.page {
            0 => {
                let loads = &self.loads;
                ov.picture("checker", || { loads.set(loads.get() + 1); Some(checker(8, 8, 2, [255, 255, 255, 255], [40, 40, 40, 255])) }, (x0, y0), (160.0, 160.0), [1.0; 4]);
                ov.picture("checker", || None, (x0 + 180.0, y0), (80.0, 160.0), [1.0, 0.6, 0.6, 1.0]);
                ov.picture("checker", || None, (x0 + 280.0, y0), (160.0, 80.0), [0.6, 1.0, 0.6, 0.5]);
                ov.picture("gradient", || { loads.set(loads.get() + 1); Some(gradient(64, 32)) }, (x0, y0 + 180.0), (300.0, 100.0), [1.0; 4]);
                let failed = &self.failed_loads;
                let ok = ov.picture("missing", || { failed.set(failed.get() + 1); None }, (x0 + 320.0, y0 + 180.0), (100.0, 100.0), [1.0; 4]);
                ov.frame((x0 + 320.0, y0 + 180.0), (100.0, 100.0), 1.0, if ok { [0.3, 0.9, 0.5, 1.0] } else { [0.9, 0.4, 0.4, 1.0] });
                ov.label((x0, y0 + 290.0), if ok { "missing: drew (unexpected)" } else { "missing: drew nothing (correct)" }, 14.0, [1.0; 4]);
            }
            1 => {
                for (i, r) in [0.0, 4.0, 8.0, 12.0, 18.0, 24.0].into_iter().enumerate() {
                    let x = x0 + i as f32 * 90.0;
                    ov.fill_rounded((x, y0), (80.0, 60.0), r, [0.3, 0.55, 0.9, 1.0]);
                    ov.label((x + 4.0, y0 + 64.0), &format!("r={r:.0}"), 12.0, [1.0; 4]);
                }
                for (i, w) in [1.0, 2.0, 3.0, 4.0, 6.0].into_iter().enumerate() {
                    let x = x0 + i as f32 * 90.0;
                    ov.stroke_rounded((x, y0 + 100.0), (80.0, 60.0), 14.0, w, [0.95, 0.75, 0.3, 1.0]);
                    ov.label((x + 4.0, y0 + 164.0), &format!("w={w:.0}"), 12.0, [1.0; 4]);
                }
                // overlap: later sprites sit on top
                let o = (x0, y0 + 210.0);
                ov.fill_rounded((o.0, o.1), (100.0, 80.0), 10.0, [0.9, 0.2, 0.2, 0.7]);
                ov.fill_rounded((o.0 + 50.0, o.1 + 20.0), (100.0, 80.0), 10.0, [0.2, 0.9, 0.2, 0.7]);
                ov.fill_rounded((o.0 + 100.0, o.1 + 40.0), (100.0, 80.0), 10.0, [0.2, 0.3, 0.9, 0.7]);
            }
            2 => {
                let (cx, cy) = (x0 + 200.0, y0 + 150.0);
                for i in 0..8 {
                    let a = t * 1.2 + i as f32 * std::f32::consts::TAU / 8.0;
                    ov.fill_rounded((cx + a.cos() * 120.0 - 12.0, cy + a.sin() * 120.0 - 12.0), (24.0, 24.0), 12.0, [0.4 + 0.07 * i as f32, 0.5, 0.9 - 0.08 * i as f32, 1.0]);
                }
                let bounce = (t * 2.0).sin().abs();
                ov.fill_rounded((x0 + 420.0, y0 + 280.0 - bounce * 200.0), (30.0, 30.0), 15.0, [0.95, 0.7, 0.2, 1.0]);
                let pulse = 0.5 + 0.5 * (t * 3.0).sin();
                ov.fill_rounded((cx - 30.0, cy - 30.0), (60.0, 60.0), 8.0 + 22.0 * pulse, [0.9, 0.3, 0.5, 0.4 + 0.5 * pulse]);
                ov.label((x0, y0 + 320.0), &format!("t = {t:.2}s"), 14.0, [1.0; 4]);
            }
            _ => {
                let n = self.stress;
                for i in 0..n {
                    let (c, r) = ((i % 50) as f32, (i / 50) as f32);
                    let a = t * 0.5 + i as f32 * 0.01;
                    ov.fill_rounded((x0 + c * 14.0, y0 + 50.0 + r * 14.0 + (a.sin() * 3.0)), (10.0, 10.0), 3.0, [0.3 + 0.7 * c / 50.0, 0.5, 0.9 - 0.5 * (r / 100.0).min(1.0), 0.9]);
                }
                for (id, label, dx) in [(MINUS, "  -100  ", 0.0), (PLUS, "  +100  ", 90.0)] {
                    ov.fill_rounded((x0 + dx, y0), (80.0, 28.0), 8.0, [0.25, 0.4, 0.65, 1.0]);
                    ov.label((x0 + dx + 6.0, y0 + 5.0), label, 16.0, [1.0; 4]);
                    ov.hit(id, (x0 + dx, y0), (80.0, 28.0));
                }
                ov.label((x0 + 190.0, y0 + 5.0), &format!("{n} sprites"), 16.0, [1.0; 4]);
            }
        }
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Click(PLUS) => self.stress = (self.stress + STEP).min(MAX_STRESS),
            UiEvent::Click(MINUS) => self.stress = self.stress.saturating_sub(STEP),
            _ => {}
        }
    }

    fn key(&mut self, key: KeyEvent) {
        let n = PAGES.len();
        match key.code {
            KeyCode::Tab | KeyCode::Right => self.page = (self.page + 1) % n,
            KeyCode::BackTab | KeyCode::Left => self.page = (self.page + n - 1) % n,
            KeyCode::Char(c @ '1'..='4') => self.page = c as usize - '1' as usize,
            KeyCode::Char('+') | KeyCode::Char('=') => self.event(UiEvent::Click(PLUS)),
            KeyCode::Char('-') => self.event(UiEvent::Click(MINUS)),
            KeyCode::Char('q') => self.quit = true,
            _ => {}
        }
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}
