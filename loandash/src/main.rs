//! Loan default dashboard: a Vexlo window that runs analyze.py on a CSV.
use std::{process::Command, sync::mpsc, thread};

use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    layout::{Constraint, Layout, Rect},
    style::Color,
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use serde::Deserialize;
use vexlo::{
    app::{App, Config},
    overlay::Overlay,
    shell,
};

static FONT: &[u8] = include_bytes!("../../vexlo/assets/CascadiaMono-Regular.ttf");

#[derive(Deserialize)]
struct Report {
    headline: String,
    default_rate: f64,
    sections: Vec<Section>,
    model: String,
}

#[derive(Deserialize)]
struct Section {
    title: String,
    unit: String,
    rows: Vec<(String, u64, f64)>,
    notes: Vec<String>,
}

fn run_python(csv: &str) -> Result<Report, String> {
    let fallback = if cfg!(windows) { "python" } else { "python3" };
    let python = std::env::var("PYTHON").unwrap_or_else(|_| fallback.into());
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/analyze.py");
    let out = Command::new(&python)
        .args([script, csv])
        .output()
        .map_err(|e| format!("Could not start {python}: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(err.lines().last().unwrap_or("Python failed").to_string());
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("Bad output from script: {e}"))
}

const NOTE: Color = Color::Rgb(0xA8, 0xB0, 0xB8);
const BLUE: Color = Color::Rgb(0x6C, 0x8E, 0xBF);

/// Color a default rate by how it compares with the average borrower.
fn risk_color(rate: f64, average: f64) -> Color {
    if rate < average {
        Color::Rgb(0x4C, 0xC3, 0x8A)
    } else if rate <= 2.0 * average {
        Color::Rgb(0xF2, 0xB1, 0x34)
    } else {
        Color::Rgb(0xEF, 0x5B, 0x5B)
    }
}

/// A color on a looping blue, purple, pink, teal gradient; `x` repeats every 1.0.
fn gradient(x: f32) -> Color {
    const STOPS: [[f32; 3]; 4] =
        [[56.0, 128.0, 255.0], [150.0, 90.0, 255.0], [255.0, 90.0, 170.0], [40.0, 210.0, 200.0]];
    let pos = x.rem_euclid(1.0) * STOPS.len() as f32;
    let i = pos as usize % STOPS.len();
    let (a, b, f) = (STOPS[i], STOPS[(i + 1) % STOPS.len()], pos.fract());
    let mix = |c: usize| (a[c] + (b[c] - a[c]) * f) as u8;
    Color::Rgb(mix(0), mix(1), mix(2))
}

/// Flowing gradient waves shown while Python works.
fn draw_loading(frame: &mut Frame, area: Rect, t: f32) {
    let buf = frame.buffer_mut();
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let (fx, fy) = (x as f32, y as f32);
            let wave = (fx * 0.08 + fy * 0.25 - t * 2.0).sin() * 0.08;
            let color = gradient(fx / 90.0 + fy / 60.0 + wave - t * 0.25);
            buf[(x, y)].set_char(' ').set_bg(color);
        }
    }
}

/// Large centered text on the overlay, over the gradient, with a soft shadow.
fn draw_loading_text(ov: &mut Overlay, area: Rect) {
    let (width, height) = ov.cells(area.width as f32, area.height as f32);
    let mut y = height * 0.42;
    for (text, size) in [("Analyzing your data", 48.0), ("Training the risk model...", 24.0)] {
        let (w, h) = ov.text_size(text, size);
        let x = (width - w) / 2.0;
        ov.label((x + 2.0, y + 2.0), text, size, [0.0, 0.0, 0.0, 0.45]);
        ov.label((x, y), text, size, [1.0; 4]);
        y += h + 12.0;
    }
}

#[derive(Default)]
struct Dashboard {
    path: String,
    status: String,
    report: Option<Report>,
    pending: Option<mpsc::Receiver<Result<Report, String>>>,
    quit: bool,
}

impl Dashboard {
    fn start(&mut self) {
        // Ignore the quotes that "Copy as path" adds
        let path = self.path.trim().trim_matches('"').to_string();
        if path.is_empty() || self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || tx.send(run_python(&path)));
        self.pending = Some(rx);
        self.report = None;
        self.status = "Analyzing and training the model...".into();
    }

    fn poll(&mut self) {
        let Some(result) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.pending = None;
        match result {
            Ok(r) => {
                self.status = format!(
                    "{}\n{}\nColor: green below average, amber up to 2x, red over 2x",
                    r.headline, r.model
                );
                self.report = Some(r);
            }
            Err(e) => self.status = e,
        }
    }

    fn draw(&self, frame: &mut Frame, t: f32) {
        // While Python works, the gradient takes over the whole window
        if self.pending.is_some() {
            draw_loading(frame, frame.area(), t);
            return;
        }
        let [input, status, body] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Min(0),
        ])
        .areas(frame.area());
        let help = " CSV path (type or paste, Enter runs, Esc quits) ";
        frame.render_widget(
            Paragraph::new(self.path.as_str()).block(Block::bordered().title(help)),
            input,
        );
        frame.render_widget(Paragraph::new(self.status.as_str()), status);

        let Some(report) = &self.report else { return };
        let areas = Layout::vertical(
            report.sections.iter().map(|s| Constraint::Length((s.rows.len() + s.notes.len()) as u16 + 2)),
        )
        .split(body);
        // One scale for every chart, so bar lengths compare across them
        let max = report
            .sections
            .iter()
            .flat_map(|s| s.rows.iter().map(|r| r.2))
            .fold(0.0, f64::max);
        for (section, area) in report.sections.iter().zip(areas.iter()) {
            let width = area.width.saturating_sub(44) as f64;
            let mut lines: Vec<Line> = section
                .rows
                .iter()
                .map(|(label, count, rate)| {
                    let bar = if max > 0.0 { (rate / max * width).round() as usize } else { 0 };
                    let color = risk_color(*rate, report.default_rate);
                    Line::from(vec![
                        Span::raw(format!("{label:<20}{count:>8}  ")),
                        Span::styled(format!("{rate:>6.2}%  {}", "█".repeat(bar)), color),
                    ])
                })
                .collect();
            lines.extend(section.notes.iter().map(|n| Line::styled(n.as_str(), NOTE)));
            let title = format!(" {} (group, borrowers, {}) ", section.title, section.unit);
            frame.render_widget(
                Paragraph::new(lines)
                    .block(Block::bordered().border_style(BLUE).title(title)),
                *area,
            );
        }
    }
}

impl App for Dashboard {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32) {
        self.draw(frame, t);
        if self.pending.is_some() {
            draw_loading_text(ov, frame.area());
        }
    }
    fn tick(&mut self, _dt: f32) {
        self.poll();
    }
    fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char(c) => self.path.push(c),
            KeyCode::Backspace => {
                self.path.pop();
            }
            KeyCode::Enter => self.start(),
            KeyCode::Esc => self.quit = true,
            _ => {}
        }
    }
    // Keep spaces in paths exactly as pasted
    fn paste(&mut self, text: &str) {
        self.path.extend(text.chars().filter(|c| !c.is_control()));
    }
    fn should_quit(&self) -> bool {
        self.quit
    }
}

fn main() {
    let mut app = Dashboard {
        path: std::env::args().nth(1).unwrap_or_default(),
        ..Default::default()
    };
    app.start();
    shell::run(
        Config {
            title: "Loan default dashboard",
            regular: FONT,
            bold: None,
            font_px: 18,
            bg: Color::Rgb(0x1E, 0x23, 0x26),
            fg: Color::White,
        },
        app,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    // LOANDASH_CSV=path cargo test -- --nocapture
    #[test]
    fn runs_python_and_draws_the_result() {
        let Ok(csv) = std::env::var("LOANDASH_CSV") else { return };
        let mut app = Dashboard { path: csv, ..Default::default() };
        app.start();
        while app.pending.is_some() {
            app.poll();
            thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(app.report.is_some(), "{}", app.status);
        let mut term = Terminal::new(TestBackend::new(110, 45)).unwrap();
        term.draw(|f| app.draw(f, 0.0)).unwrap();
        println!("{}", term.backend());
    }
}
