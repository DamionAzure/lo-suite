//! # GridLab
//!
//! A Vexlo test app for one question: *does everything drawn in pixels land on the cell it names?*
//!
//! The text grid is drawn by Ratatui; the caret, the rulers and the cell outline are drawn by the
//! overlay from `Overlay::cells`. If the two ever disagree (a window that isn't a multiple of the
//! cell size, a DPI change, a font change) the outline stops hugging its character, and the drift
//! grows toward the bottom/right of the window.
//!
//! Keys: arrows move the marker, `Home`/`End` jump to the row's ends, `PgUp`/`PgDn` move 10 rows,
//! `g` toggles the cell grid lines, `r` toggles rulers, `b` toggles caret blinking, `q` quits.
//! Click anywhere on the lab to move the marker there (this tests hit regions against cells).

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use vexlo::{
    app::{App, Config, Cursor},
    demo::{BOLD, REGULAR},
    input::{UiEvent, px_to_cell},
    overlay::Overlay,
};

pub const FONT_PX: u32 = 17;
/// The hit region covering the whole lab.
pub const LAB: u32 = 1;

pub fn config() -> Config {
    Config {
        title: "GridLab — Vexlo alignment test",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: FONT_PX,
        bg: Color::Rgb(0x10, 0x12, 0x18),
        fg: Color::Rgb(0xD7, 0xDE, 0xEA),
    }
}

pub struct GridLab {
    /// Marker cell (column, row), in terminal cells.
    pub marker: (u16, u16),
    pub grid_lines: bool,
    pub rulers: bool,
    pub blink: bool,
    pub quit: bool,
    /// The area drawn last frame, so keys can clamp and clicks can map to cells.
    pub area: Rect,
    /// Pixel size of a cell as of the last frame (this is what the shell passed in).
    pub cell: (f32, f32),
}

impl GridLab {
    pub fn new() -> Self {
        GridLab { marker: (10, 5), grid_lines: false, rulers: true, blink: true, quit: false, area: Rect::new(0, 0, 80, 24), cell: (9.0, 17.0) }
    }

    fn clamp(&mut self) {
        self.marker.0 = self.marker.0.min(self.area.width.saturating_sub(1));
        self.marker.1 = self.marker.1.min(self.area.height.saturating_sub(1));
    }

    /// The character shown in a cell: a repeating digit pattern so a column and row can be read off
    /// the screen (`0` every 10th column, the row number's last digit down the left edge).
    pub fn glyph(col: u16, row: u16) -> char {
        if col == 0 {
            char::from_digit((row % 10) as u32, 10).unwrap()
        } else if row == 0 {
            char::from_digit((col % 10) as u32, 10).unwrap()
        } else if (col + row) % 2 == 0 {
            '·'
        } else {
            ' '
        }
    }
}

impl Default for GridLab {
    fn default() -> Self {
        Self::new()
    }
}

impl App for GridLab {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        self.area = area;
        self.cell = ov.cells(1.0, 1.0);
        self.clamp();

        // the digit field
        let lines: Vec<Line> = (0..area.height)
            .map(|r| {
                let spans: Vec<Span> = (0..area.width)
                    .map(|c| {
                        let on = (c, r) == self.marker;
                        let style = if on { Style::new().fg(Color::Black).bg(Color::Rgb(0xFF, 0xD0, 0x4A)).add_modifier(Modifier::BOLD) } else if c == 0 || r == 0 { Style::new().fg(Color::Rgb(0x7F, 0xDB, 0xFF)) } else { Style::new().fg(Color::Rgb(0x3A, 0x44, 0x55)) };
                        Span::styled(Self::glyph(c, r).to_string(), style)
                    })
                    .collect();
                Line::from(spans)
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), area);

        // overlay: a thin outline around the marker cell, exactly where the cell is
        let (cw, ch) = ov.cells(1.0, 1.0);
        let origin = ov.px(Rect::new(self.marker.0, self.marker.1, 1, 1), (0.0, 0.0));
        ov.frame(origin, (cw, ch), 1.0, [0.2, 0.9, 0.4, 0.9]);

        if self.grid_lines {
            for c in (0..=area.width).step_by(5) {
                ov.fill((c as f32 * cw, 0.0), (1.0, area.height as f32 * ch), [1.0, 1.0, 1.0, 0.10]);
            }
            for r in (0..=area.height).step_by(5) {
                ov.fill((0.0, r as f32 * ch), (area.width as f32 * cw, 1.0), [1.0, 1.0, 1.0, 0.10]);
            }
        }
        if self.rulers {
            // ticks at the last row and last column: they must touch the window's edges
            ov.fill((0.0, area.height as f32 * ch - 2.0), (area.width as f32 * cw, 2.0), [0.9, 0.3, 0.3, 0.8]);
            ov.fill((area.width as f32 * cw - 2.0, 0.0), (2.0, area.height as f32 * ch), [0.9, 0.3, 0.3, 0.8]);
        }

        // readout (drawn over the grid, bottom-left but one row up)
        let info = format!(" cell {:.2}x{:.2}px  grid {}x{}  marker {},{} ", cw, ch, area.width, area.height, self.marker.0, self.marker.1);
        let y = area.height.saturating_sub(3);
        let w = info.chars().count() as u16;
        frame.render_widget(Paragraph::new(info).style(Style::new().fg(Color::Black).bg(Color::Rgb(0xD7, 0xDE, 0xEA))), Rect::new(1, y, w.min(area.width.saturating_sub(1)), 1));

        ov.hit(LAB, (0.0, 0.0), (area.width as f32 * cw, area.height as f32 * ch));
    }

    fn event(&mut self, ev: UiEvent) {
        let pos = match ev {
            UiEvent::Press { pos, .. } | UiEvent::Drag { pos, .. } => pos,
            _ => return,
        };
        self.marker = px_to_cell(pos, self.cell);
        self.clamp();
    }

    fn key(&mut self, key: KeyEvent) {
        let (w, h) = (self.area.width.max(1), self.area.height.max(1));
        let (c, r) = &mut self.marker;
        match key.code {
            KeyCode::Left => *c = c.saturating_sub(1),
            KeyCode::Right => *c = (*c + 1).min(w - 1),
            KeyCode::Up => *r = r.saturating_sub(1),
            KeyCode::Down => *r = (*r + 1).min(h - 1),
            KeyCode::Home => *c = 0,
            KeyCode::End => *c = w - 1,
            KeyCode::PageUp => *r = r.saturating_sub(10),
            KeyCode::PageDown => *r = (*r + 10).min(h - 1),
            KeyCode::Char('g') => self.grid_lines = !self.grid_lines,
            KeyCode::Char('r') => self.rulers = !self.rulers,
            KeyCode::Char('b') => self.blink = !self.blink,
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => self.quit = true,
            _ => {}
        }
    }

    fn cursor(&self) -> Option<Cursor> {
        let mut c = Cursor::at(self.marker).color([0.2, 0.9, 0.4, 0.95]);
        c.blink = self.blink;
        Some(c)
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}
