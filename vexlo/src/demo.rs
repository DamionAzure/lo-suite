//! The demo UI: pure Ratatui + overlay code with no windowing dependency, so
//! any shell (desktop winit, Android, web) can drive it.

use ratatui::{prelude::*, widgets::*};

use ratatui::crossterm::event::{KeyCode, KeyEvent};

use crate::{
    app::{App, Config},
    input::UiEvent,
    overlay::Overlay,
};

pub static REGULAR: &[u8] = include_bytes!("../assets/CascadiaMono-Regular.ttf");
pub static BOLD: &[u8] = include_bytes!("../assets/Fairfax.ttf");
pub const FONT_PX: u32 = 22;

/// Hit-region ids.
pub const BTN: u32 = 1;
pub const TRACK: u32 = 2;

/// Interactive state of the demo (survives across frames).
pub struct State {
    pub clicks: u32,
    pub hover: Option<u32>,
    /// 0..=1
    pub knob: f32,
    /// Track x and width in pixels from the last frame (to map drags).
    track: (f32, f32),
}

impl State {
    pub fn new() -> Self {
        Self { clicks: 0, hover: None, knob: 0.3, track: (0.0, 1.0) }
    }

    pub fn handle(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Hover(h) => self.hover = h,
            UiEvent::Click(BTN) => self.clicks += 1,
            UiEvent::Press { id: TRACK, pos } | UiEvent::Drag { id: TRACK, pos } => {
                self.knob = ((pos.0 - self.track.0) / self.track.1).clamp(0.0, 1.0);
            }
            _ => {}
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

fn draw(f: &mut Frame, t: f32, ov: &mut Overlay, state: &mut State) {
    let rows = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(0),
        Constraint::Length(3),
    ])
    .split(f.area());

    // Header: per-character animated gradient.
    let title: Vec<Span> = " GPU-ACCELERATED TUI "
        .chars()
        .enumerate()
        .map(|(i, ch)| {
            Span::styled(
                ch.to_string(),
                Style::new()
                    .fg(hsv(t * 60.0 + i as f32 * 14.0, 0.75, 1.0))
                    .add_modifier(Modifier::BOLD),
            )
        })
        .collect();
    f.render_widget(
        Paragraph::new(Line::from(title))
            .alignment(Alignment::Center)
            .block(Block::bordered().border_style(Style::new().fg(hsv(t * 60.0, 0.5, 0.9)))),
        rows[0],
    );

    let cols = Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)])
        .split(rows[1]);

    // Left: typography panel (two font families).
    let text = vec![
        Line::from("Regular  → Cascadia Mono"),
        Line::from(vec![
            Span::raw("Bold     → "),
            Span::styled("Fairfax", Style::new().add_modifier(Modifier::BOLD)),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::raw("24-bit: "),
            Span::styled("█▉▊▋▌▍▎▏", Style::new().fg(Color::Rgb(255, 120, 60))),
            Span::styled(" smooth", Style::new().fg(Color::Rgb(90, 200, 255))),
        ]),
        Line::from(""),
        Line::from("Overlay panel (on the right) is drawn in"),
        Line::from("pixel space: +0.5 cell offset, 36px/14px"),
        Line::from("text, alpha blending, smooth motion."),
        Line::from(""),
        Line::from("press q to quit".dim()),
    ];
    f.render_widget(
        Paragraph::new(text).block(Block::bordered().title(" Typography ")),
        cols[0],
    );

    // Right: half-block plasma = 2 "pixels" per cell vertically.
    let block = Block::bordered().title(" Half-block plasma (2x vertical res) ");
    let inner = block.inner(cols[1]);
    f.render_widget(block, cols[1]);
    f.render_widget(Plasma { t }, inner);

    // Pixel-space overlay, anchored 0.5 cell off the grid.
    overlay_sprites(ov, cols[1], state);

    // Footer gauge.
    let ratio = ((t * 0.2).sin() * 0.5 + 0.5) as f64;
    f.render_widget(
        Gauge::default()
            .block(Block::bordered().title(" Gauge "))
            .gauge_style(Style::new().fg(hsv(t * 40.0 + 120.0, 0.7, 1.0)))
            .use_unicode(true)
            .ratio(ratio),
        rows[2],
    );
}

/// Builds this frame's overlay and its hit regions. Everything is anchored to
/// a Ratatui `Rect` plus a fractional-cell offset, so it follows the layout.
fn overlay_sprites(ov: &mut Overlay, anchor: Rect, st: &mut State) {
    let cyan = [0.35, 0.9, 1.0, 0.95];

    // Panel: half a cell off the grid, sized in cells.
    let origin = ov.px(anchor, (4.5, 3.5));
    let (w, h) = ov.cells(30.0, 8.0);
    ov.fill(origin, (w, h), [0.04, 0.05, 0.10, 0.58]);
    ov.frame(origin, (w, h), 2.0, cyan);
    let pad = 16.0;
    let (_, th) = ov.label((origin.0 + pad, origin.1 + 12.0), "Overlay layer", 36.0, [1.0; 4]);
    let sub_y = origin.1 + 12.0 + th + 6.0;
    ov.label(
        (origin.0 + pad, sub_y),
        "14px text · alpha 0.58 · +0.5 cell",
        14.0,
        [0.8, 0.9, 1.0, 0.9],
    );

    // Button: hover highlight + click counter.
    let b_o = (origin.0 + pad, sub_y + 26.0);
    let b_s = (190.0, 30.0);
    let hot = st.hover == Some(BTN);
    ov.fill(b_o, b_s, if hot { [0.95, 0.55, 0.15, 0.95] } else { [0.2, 0.45, 0.7, 0.85] });
    ov.frame(b_o, b_s, 1.0, [1.0, 1.0, 1.0, 0.5]);
    ov.label((b_o.0 + 12.0, b_o.1 + 6.0), &format!("Clicked: {}", st.clicks), 16.0, [1.0; 4]);
    ov.hit(BTN, b_o, b_s);

    // Draggable knob on a track (hit area is taller than the visuals).
    let track_x = origin.0 + pad;
    let track_w = w - 2.0 * pad;
    let track_y = origin.1 + h - 30.0;
    ov.label(
        (track_x, track_y - 20.0),
        &format!("Knob: {}%", (st.knob * 100.0).round() as u32),
        14.0,
        [0.8, 0.9, 1.0, 0.9],
    );
    ov.fill((track_x, track_y + 11.0), (track_w, 2.0), [1.0, 1.0, 1.0, 0.3]);
    let kx = track_x + st.knob * track_w - 6.0;
    let knob = if st.hover == Some(TRACK) { [1.0, 0.75, 0.3, 1.0] } else { [1.0, 0.55, 0.15, 1.0] };
    ov.fill((kx, track_y + 6.0), (12.0, 12.0), knob);
    ov.hit(TRACK, (track_x - 8.0, track_y), (track_w + 16.0, 24.0));
    st.track = (track_x, track_w);

    // Pill anchored to the bottom-right of the same Rect.
    let (pw, ph) = ov.cells(24.0, 2.0);
    let pill = ov.px(anchor, (anchor.width as f32 - 24.5, anchor.height as f32 - 2.5));
    ov.fill(pill, (pw, ph), [0.05, 0.05, 0.10, 0.6]);
    ov.label((pill.0 + 12.0, pill.1 + 8.0), "anchored bottom-right", 18.0, [1.0, 1.0, 1.0, 0.95]);

}

/// Draws a plasma using '▀' with fg = top pixel, bg = bottom pixel.
struct Plasma {
    t: f32,
}

impl Widget for Plasma {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area);
        for y in 0..area.height {
            for x in 0..area.width {
                let top = self.pixel(x, y * 2);
                let bot = self.pixel(x, y * 2 + 1);
                if let Some(cell) = buf.cell_mut((area.x + x, area.y + y)) {
                    cell.set_symbol("▀").set_fg(top).set_bg(bot);
                }
            }
        }
    }
}

impl Plasma {
    fn pixel(&self, x: u16, y: u16) -> Color {
        let (x, y, t) = (x as f32, y as f32, self.t);
        let v = (x * 0.18 + t).sin()
            + (y * 0.22 - t * 1.3).sin()
            + ((x + y) * 0.1 + t * 0.7).sin()
            + (((x - 20.0).powi(2) + (y - 10.0).powi(2)).sqrt() * 0.2 - t).sin();
        hsv(v * 45.0 + t * 30.0 + 200.0, 0.8, 0.95)
    }
}

/// h in degrees (any value), s and v in 0..=1.
fn hsv(h: f32, s: f32, v: f32) -> Color {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    Color::Rgb(
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

/// The demo as an `App`: runs on any shell.
pub struct Demo {
    state: State,
    quit: bool,
}

impl Demo {
    pub fn new() -> Self {
        Self { state: State::new(), quit: false }
    }
}

impl Default for Demo {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Demo {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32) {
        draw(frame, t, ov, &mut self.state);
    }

    fn event(&mut self, ev: UiEvent) {
        self.state.handle(ev);
    }

    fn key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('q') {
            self.quit = true;
        }
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}

pub fn config() -> Config {
    Config {
        title: "Vexlo demo",
        regular: REGULAR,
        bold: Some(BOLD),
        font_px: FONT_PX,
        bg: Config::DEFAULT_BG,
        fg: Config::DEFAULT_FG,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::render_frame, input::Pointer, overlay::Shared};
    use ratatui::{Terminal, backend::TestBackend};

    /// Runs the real app through `render_frame` on a test backend (no GPU),
    /// then clicks the button and drags the knob through the hit map.
    #[test]
    fn button_click_and_knob_drag_through_real_layout() {
        let shared = Shared::new();
        let cfg = config();
        let cell = cfg.cell_size();
        let mut app = Demo::new();
        let mut term = Terminal::new(TestBackend::new(160, 45)).unwrap();
        render_frame(&mut app, &mut term, &shared, cell, REGULAR, 0.0).unwrap();

        // Find a pixel on each region by scanning the hit map.
        let find = |id| {
            (0..1900).step_by(4).find_map(|x| {
                (0..990).step_by(4).find_map(|y| {
                    (shared.hit_test((x as f32, y as f32)) == Some(id)).then_some((x as f32, y as f32))
                })
            })
        };
        let btn = find(BTN).expect("button region registered");
        let track = find(TRACK).expect("track region registered");

        let mut p = Pointer::default();
        app.event(p.moved(&shared, btn).unwrap());
        assert_eq!(app.state.hover, Some(BTN));
        app.event(p.down(&shared, btn).unwrap());
        app.event(p.up(&shared, btn).unwrap());
        assert_eq!(app.state.clicks, 1);

        // Drag the knob past the track end: clamps to 1.0.
        render_frame(&mut app, &mut term, &shared, cell, REGULAR, 0.0).unwrap();
        app.event(p.down(&shared, track).unwrap());
        app.event(p.moved(&shared, (5000.0, track.1)).unwrap());
        assert_eq!(app.state.knob, 1.0);

        // 'q' asks the shell to quit.
        assert!(!app.should_quit());
        app.key(KeyEvent::from(KeyCode::Char('q')));
        assert!(app.should_quit());
    }
}
