//! # InputLab
//!
//! A Vexlo test app that answers "what did the shell actually send me?". It logs
//!
//! * every **key** (code and modifiers) as the app's `key()` receives it,
//! * every **paste** (length and a preview),
//! * every **pointer event** (`Hover`, `Press`, `Drag`, `Click`, `Release`) with its region id,
//!
//! next to a few widgets to poke at: a 3x3 pad of buttons (clicks and hover), a draggable slider
//! (drag events keep arriving outside the track), and a counter driven by `tick`.
//!
//! `Esc` clears the log, `Ctrl+C` quits.

use std::collections::VecDeque;

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Constraint, Layout},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use vexlo::{
    app::{App, Config},
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::Overlay,
};

pub const FONT_PX: u32 = 20;
pub const LOG_LEN: usize = 200;
/// Pad button ids are `PAD + 0..9`.
pub const PAD: u32 = 100;
pub const SLIDER: u32 = 200;

pub fn config() -> Config {
    Config {
        title: "InputLab — Vexlo input test",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: FONT_PX,
        bg: Color::Rgb(0x12, 0x14, 0x1C),
        fg: Color::Rgb(0xD7, 0xDE, 0xEA),
    }
}

pub struct InputLab {
    /// Newest last.
    pub log: VecDeque<String>,
    /// How many times each pad button was clicked.
    pub pad: [u32; 9],
    pub hover: Option<u32>,
    pub held: Option<u32>,
    /// Slider position, 0..=1.
    pub slider: f32,
    /// Where the slider track was drawn last frame: `(x, width)` in pixels.
    track: (f32, f32),
    pub ticks: u32,
    pub seconds: f32,
    pub quit: bool,
}

impl InputLab {
    pub fn new() -> Self {
        InputLab { log: VecDeque::new(), pad: [0; 9], hover: None, held: None, slider: 0.5, track: (0.0, 1.0), ticks: 0, seconds: 0.0, quit: false }
    }

    fn note(&mut self, s: String) {
        if self.log.len() == LOG_LEN {
            self.log.pop_front();
        }
        self.log.push_back(s);
    }

    /// `Ctrl+Shift+F5`, `a`, `Enter`, ...
    pub fn describe_key(key: &KeyEvent) -> String {
        let mut s = String::new();
        for (m, name) in [(KeyModifiers::CONTROL, "Ctrl+"), (KeyModifiers::ALT, "Alt+"), (KeyModifiers::SHIFT, "Shift+"), (KeyModifiers::SUPER, "Super+")] {
            if key.modifiers.contains(m) {
                s.push_str(name);
            }
        }
        match key.code {
            KeyCode::Char(' ') => s.push_str("Space"),
            KeyCode::Char(c) => s.push(c),
            KeyCode::F(n) => s.push_str(&format!("F{n}")),
            other => s.push_str(&format!("{other:?}")),
        }
        s
    }
}

impl Default for InputLab {
    fn default() -> Self {
        Self::new()
    }
}

impl App for InputLab {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let area = frame.area();
        let [left, right] = Layout::horizontal([Constraint::Length(34), Constraint::Min(10)]).areas(area);

        // ---- log
        let height = right.height.saturating_sub(2) as usize;
        let skip = self.log.len().saturating_sub(height);
        let lines: Vec<Line> = self.log.iter().skip(skip).map(|l| Line::from(l.as_str())).collect();
        frame.render_widget(Paragraph::new(lines).block(Block::bordered().title(" events (Esc clears) ")), right);

        // ---- status + pad + slider on the left
        let status = Line::from(vec![
            Span::styled("hover ", Style::new().fg(Color::DarkGray)),
            Span::raw(format!("{:?}", self.hover)),
            Span::styled("  held ", Style::new().fg(Color::DarkGray)),
            Span::raw(format!("{:?}", self.held)),
        ]);
        let counters = Line::from(format!("ticks {}  {:.1}s", self.ticks, self.seconds));
        frame.render_widget(Paragraph::new(vec![status, counters]), left);

        let (cw, ch) = ov.cells(1.0, 1.0);
        let pad_top = 3.0 * ch;
        let (bw, bh) = (cw * 9.0, ch * 2.0);
        for i in 0..9u32 {
            let (cx, cy) = (i % 3, i / 3);
            let origin = (cw + cx as f32 * (bw + cw), pad_top + cy as f32 * (bh + ch * 0.5));
            let id = PAD + i;
            let color = if self.held == Some(id) { [0.9, 0.7, 0.2, 1.0] } else if self.hover == Some(id) { [0.35, 0.5, 0.8, 1.0] } else { [0.2, 0.25, 0.35, 1.0] };
            ov.fill_rounded(origin, (bw, bh), 6.0, color);
            ov.label((origin.0 + 8.0, origin.1 + 4.0), &format!("{} · {}", i + 1, self.pad[i as usize]), 14.0, [1.0, 1.0, 1.0, 1.0]);
            ov.hit(id, origin, (bw, bh));
        }
        let slider_y = pad_top + 3.0 * (bh + ch * 0.5) + ch;
        self.track = (cw, 30.0 * cw);
        ov.fill_rounded((self.track.0, slider_y + 8.0), (self.track.1, 4.0), 2.0, [0.3, 0.35, 0.45, 1.0]);
        let knob_x = self.track.0 + self.slider * self.track.1;
        ov.fill_rounded((knob_x - 8.0, slider_y), (16.0, 20.0), 8.0, if self.held == Some(SLIDER) { [0.9, 0.7, 0.2, 1.0] } else { [0.7, 0.8, 0.95, 1.0] });
        ov.hit(SLIDER, (self.track.0 - 8.0, slider_y - 4.0), (self.track.1 + 16.0, 28.0));
        ov.label((self.track.0, slider_y + 28.0), &format!("slider {:.0}%", self.slider * 100.0), 14.0, [0.8, 0.85, 0.95, 1.0]);
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Hover(h) => {
                self.hover = h;
                self.note(format!("Hover {h:?}"));
            }
            UiEvent::Press { id, pos } => {
                self.held = Some(id);
                self.note(format!("Press {id} at ({:.0},{:.0})", pos.0, pos.1));
                if id == SLIDER {
                    self.slider = ((pos.0 - self.track.0) / self.track.1).clamp(0.0, 1.0);
                }
            }
            UiEvent::Drag { id, pos } => {
                self.note(format!("Drag {id} at ({:.0},{:.0})", pos.0, pos.1));
                if id == SLIDER {
                    self.slider = ((pos.0 - self.track.0) / self.track.1).clamp(0.0, 1.0);
                }
            }
            UiEvent::Click(id) => {
                self.held = None;
                if (PAD..PAD + 9).contains(&id) {
                    self.pad[(id - PAD) as usize] += 1;
                }
                self.note(format!("Click {id}"));
            }
            UiEvent::Release => {
                self.held = None;
                self.note("Release".into());
            }
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
        } else if key.code == KeyCode::Esc {
            self.log.clear();
            return;
        }
        self.note(format!("Key {}", Self::describe_key(&key)));
    }

    fn paste(&mut self, text: &str) {
        let preview: String = text.chars().take(24).map(|c| if c.is_control() { '␤' } else { c }).collect();
        self.note(format!("Paste {} chars: {preview}", text.chars().count()));
    }

    fn tick(&mut self, dt: f32) {
        self.ticks += 1;
        self.seconds += dt;
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}
