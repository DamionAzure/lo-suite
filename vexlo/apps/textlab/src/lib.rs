//! # TextLab
//!
//! A Vexlo test app for text. Four pages (`Tab`, `←`/`→` or `1`-`4`; `q` quits):
//!
//! 1. **Styles**: bold, italic, dim, underline, strike-through, reverse, and combinations.
//! 2. **Colors**: the 16 ANSI colors, the 256-color cube, and a truecolor ramp.
//! 3. **Unicode**: box drawing, blocks, braille, arrows, accents, wide CJK, emoji, code ligatures.
//! 4. **Overlay text**: free pixel sizes (8-48px), bold face, alpha, and measured widths.
//!
//! Anything that renders as a box, a gap or the wrong width points at a font or width bug.

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use vexlo::{
    app::{App, Config},
    demo::{BOLD, REGULAR},
    overlay::Overlay,
};

pub const FONT_PX: u32 = 20;
pub const PAGES: [&str; 4] = ["styles", "colors", "unicode", "overlay text"];

pub fn config() -> Config {
    Config {
        title: "TextLab — Vexlo text test",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: FONT_PX,
        bg: Color::Rgb(0x14, 0x16, 0x1E),
        fg: Color::Rgb(0xD7, 0xDE, 0xEA),
    }
}

pub struct TextLab {
    pub page: usize,
    pub quit: bool,
}

impl TextLab {
    pub fn new() -> Self {
        TextLab { page: 0, quit: false }
    }
}
impl Default for TextLab {
    fn default() -> Self {
        Self::new()
    }
}

/// Every style the page shows: (label, modifier).
pub const STYLES: [(&str, Modifier); 7] = [
    ("bold", Modifier::BOLD),
    ("italic", Modifier::ITALIC),
    ("dim", Modifier::DIM),
    ("underlined", Modifier::UNDERLINED),
    ("crossed out", Modifier::CROSSED_OUT),
    ("reversed", Modifier::REVERSED),
    ("bold italic underlined", Modifier::BOLD.union(Modifier::ITALIC).union(Modifier::UNDERLINED)),
];

pub const UNICODE_LINES: [&str; 8] = [
    "box   ┌──┬──┐ │  │  │ ├──┼──┤ └──┴──┘ ╔══╗ ║  ║ ╚══╝ ╭─╮ ╰─╯",
    "block ▀▄█▌▐░▒▓ ▁▂▃▄▅▆▇█",
    "brail ⠁⠃⠇⡇⣇⣧⣷⣿ ⢀⣀⣄⣤⣦⣶⣾⣿",
    "arrow ← ↑ → ↓ ↔ ↕ ⇐ ⇒ ➜ ▶ ◀ ▲ ▼ ● ○ ◆ ✓ ✗",
    "latin àéîõü ÀÉÎÕÜ ñç ß ø å æ œ  Ω π Σ √ ∞ ≈ ≠ ≤ ≥",
    "wide  日本語のテスト 한국어 中文 (each takes two cells)",
    "emoji 😀 🚀 ✨ ❤ 👍 (may fall back or draw as boxes)",
    "code  -> => != == <= >= :: |> <> /* */ // ... fn main() {}",
];

impl App for TextLab {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        let title = format!(" TextLab · {} ({}/{}) · Tab/←→/1-4 pages · q quits ", PAGES[self.page], self.page + 1, PAGES.len());
        let block = Block::bordered().title(title);
        let inner = block.inner(area);
        frame.render_widget(block, area);

        match self.page {
            0 => {
                let mut lines = vec![Line::from("plain text, for comparison"), Line::default()];
                for (label, m) in STYLES {
                    lines.push(Line::from(Span::styled(format!("{label:<24} The quick brown fox jumps over the lazy dog"), Style::new().add_modifier(m))));
                }
                lines.push(Line::default());
                lines.push(Line::from(vec![
                    Span::styled(" on color ", Style::new().fg(Color::Black).bg(Color::Yellow)),
                    Span::styled(" bold on color ", Style::new().fg(Color::White).bg(Color::Blue).add_modifier(Modifier::BOLD)),
                    Span::styled(" reversed color ", Style::new().fg(Color::Green).bg(Color::Black).add_modifier(Modifier::REVERSED)),
                ]));
                frame.render_widget(Paragraph::new(lines), inner);
            }
            1 => {
                let mut lines = vec![Line::from("ANSI 16:")];
                lines.push(Line::from((0..16u8).map(|i| Span::styled("  ██  ", Style::new().fg(Color::Indexed(i)))).collect::<Vec<_>>()));
                lines.push(Line::default());
                lines.push(Line::from("256-color cube (16..231), 36 per row:"));
                for r in 0..6u8 {
                    lines.push(Line::from((0..36u8).map(|c| Span::styled("█", Style::new().fg(Color::Indexed(16 + r * 36 + c)))).collect::<Vec<_>>()));
                }
                lines.push(Line::from("grays (232..255):"));
                lines.push(Line::from((232..=255u8).map(|i| Span::styled("██", Style::new().fg(Color::Indexed(i)))).collect::<Vec<_>>()));
                lines.push(Line::default());
                lines.push(Line::from("truecolor ramp (background):"));
                let w = inner.width.min(96) as u32;
                lines.push(Line::from((0..w).map(|x| {
                    let f = x as f32 / w.max(1) as f32;
                    let (r, g, b) = hsv_rgb(f * 360.0);
                    Span::styled(" ", Style::new().bg(Color::Rgb(r, g, b)))
                }).collect::<Vec<_>>()));
                frame.render_widget(Paragraph::new(lines), inner);
            }
            2 => {
                let lines: Vec<Line> = UNICODE_LINES.iter().map(|l| Line::from(*l)).collect();
                frame.render_widget(Paragraph::new(lines), inner);
            }
            _ => {
                // overlay text: sizes, bold face, alpha, measured width
                let mut y = inner.y as f32 * ov.cells(1.0, 1.0).1 + 4.0;
                let x = (inner.x as f32 + 1.0) * ov.cells(1.0, 1.0).0;
                for px in [8.0, 10.0, 12.0, 14.0, 18.0, 24.0, 32.0, 48.0] {
                    let (_, h) = ov.label((x, y), &format!("{px:.0}px  Sphinx of black quartz, judge my vow"), px, [1.0, 1.0, 1.0, 1.0]);
                    y += h + 2.0;
                }
                ov.label_with(BOLD, (x, y), "bold face (Fairfax) 0123456789", 20.0, [1.0, 0.8, 0.4, 1.0]);
                y += 26.0;
                for a in [1.0, 0.75, 0.5, 0.25] {
                    ov.label((x, y), &format!("alpha {a:.2}"), 18.0, [1.0, 1.0, 1.0, a]);
                    y += 22.0;
                }
                let (w, _) = ov.text_size("measured", 24.0);
                ov.frame((x, y), (w, 28.0), 1.0, [0.3, 0.9, 0.5, 1.0]);
                ov.label((x, y + 2.0), "measured", 24.0, [1.0, 1.0, 1.0, 1.0]);
            }
        }
    }

    fn key(&mut self, key: KeyEvent) {
        let n = PAGES.len();
        match key.code {
            KeyCode::Tab | KeyCode::Right => self.page = (self.page + 1) % n,
            KeyCode::BackTab | KeyCode::Left => self.page = (self.page + n - 1) % n,
            KeyCode::Char(c @ '1'..='4') => self.page = c as usize - '1' as usize,
            KeyCode::Char('q') => self.quit = true,
            _ => {}
        }
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}

/// Hue (degrees) at full saturation/value.
pub fn hsv_rgb(h: f32) -> (u8, u8, u8) {
    let x = 1.0 - ((h / 60.0) % 2.0 - 1.0).abs();
    let (r, g, b) = match (h / 60.0) as u32 % 6 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}
