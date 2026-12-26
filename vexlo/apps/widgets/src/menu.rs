//! The right-click menu. A widget is a window of its own and a menu cannot leave its window, so the window grows
//! to make room while the menu is open. Near the right or bottom of the screen it grows the other way: the window
//! moves and the widget is drawn further in, so that it stays where it was on screen.
use crate::frame::{ACCENT, EDGE, Painter, TEXT, with_alpha};

/// Region ids of the rows are `ROW + index`; `BACK` is the menu behind them.
pub(crate) const ROW: u32 = 100_000;
pub(crate) const BACK: u32 = ROW - 1;

const ROW_H: f32 = 22.0;
const PAD: f32 = 6.0;
const FONT: f32 = 13.0;
const MIN_COL: f32 = 150.0;
/// A longer list goes into two columns.
const ONE_COLUMN: usize = 10;
const FILL: [f32; 4] = [0.09, 0.10, 0.15, 1.0];

pub(crate) struct Menu {
    pub items: Vec<(u32, String)>,
    /// Where the pointer asked for it, in the widget's own pixels (scaled).
    pub at: (f32, f32),
    /// The highlighted row.
    pub hover: Option<usize>,
    /// How far the widget is drawn in from the window's corner, in pixels.
    pub offset: (f32, f32),
    /// Where the window was before it moved for the menu.
    pub home: Option<(i32, i32)>,
    /// Seconds since the pointer left the window, once it has.
    pub away: Option<f32>,
}

impl Menu {
    pub fn new(items: Vec<(u32, String)>, at: (f32, f32)) -> Menu {
        Menu { items, at, hover: None, offset: (0.0, 0.0), home: None, away: None }
    }

    fn columns(&self) -> usize {
        if self.items.len() > ONE_COLUMN { 2 } else { 1 }
    }

    fn rows(&self) -> usize {
        self.items.len().div_ceil(self.columns())
    }

    /// Width of a column at scale 1. Labels are short English, so their length is a good enough measure (the window
    /// has to be sized before the text can be measured).
    fn column(&self) -> f32 {
        let longest = self.items.iter().map(|i| i.1.chars().count()).max().unwrap_or(0);
        (longest as f32 * FONT * 0.6 + 24.0).max(MIN_COL)
    }

    /// Size at scale 1.
    pub fn size(&self) -> (f32, f32) {
        (self.column() * self.columns() as f32 + 2.0 * PAD, self.rows() as f32 * ROW_H + 2.0 * PAD)
    }

    /// Move the highlight up or down, wrapping.
    pub fn step(&mut self, by: isize) {
        let n = self.items.len() as isize;
        if n > 0 {
            let from = self.hover.map_or(if by > 0 { -1 } else { 0 }, |h| h as isize);
            self.hover = Some((from + by).rem_euclid(n) as usize);
        }
    }

    /// Draw it over the widget. `window` is the window's size in pixels.
    pub fn draw(&self, p: &mut Painter, window: (f32, f32)) {
        let s = p.s;
        let (w, h) = self.size();
        let at = (self.at.0 + self.offset.0, self.at.1 + self.offset.1);
        let x = at.0.min(window.0 - w * s).max(0.0) / s;
        let y = at.1.min(window.1 - h * s).max(0.0) / s;
        p.rect(x, y, w, h, 10.0, FILL);
        p.ring(x, y, w, h, 10.0, 1.0, with_alpha(EDGE, 2.0));
        p.ov.hit(BACK, (x * s, y * s), (w * s, h * s));
        let (col, rows) = (self.column(), self.rows());
        for (i, (_, label)) in self.items.iter().enumerate() {
            let (cx, cy) = (x + PAD + (i / rows) as f32 * col, y + PAD + (i % rows) as f32 * ROW_H);
            if self.hover == Some(i) {
                p.rect(cx, cy, col, ROW_H, 6.0, with_alpha(ACCENT, 0.35));
            }
            p.text(cx + 8.0, cy + 3.0, label, FONT, TEXT);
            p.ov.hit(ROW + i as u32, (cx * s, cy * s), (col * s, ROW_H * s));
        }
    }
}
