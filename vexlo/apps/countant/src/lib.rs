//! # Countant
//!
//! A native Vexlo window onto a live VarLed region: every variable with its type and current value, a marker on
//! whatever just changed, and a detail pane (full value, change count, a short graph for numbers) for the selected one.
//! It only reads: it never registers or writes a variable. It is an attacher while it runs, so it keeps a region that
//! has an idle-expiry timer alive.
//!
//! Keys: Up/Down/PgUp/PgDn/Home/End select, `/` filters by name (Enter keeps, Esc clears), `[` `]` or Tab switch region,
//! `p` pauses, `r` rescans for regions, `q`/Esc quits. Click a row to select it; the wheel moves the selection.

pub mod model;
pub mod varled;

use model::{Model, Raw, Row, Source, Status};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Constraint, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row as TRow, Sparkline, Table, TableState, Wrap},
};
use vexlo::{
    app::{App, Config, Cursor},
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::Overlay,
};

pub const FONT_PX: u32 = 17;
/// Hit-region ids: row `i` of the visible table is `ROW_BASE + i`.
pub const ROW_BASE: u32 = 1000;

const BG: Color = Color::Rgb(0x10, 0x12, 0x18);
const FG: Color = Color::Rgb(0xD7, 0xDE, 0xEA);
const DIM: Color = Color::Rgb(0x6B, 0x76, 0x8A);
const ACCENT: Color = Color::Rgb(0x7F, 0xDB, 0xFF);

pub fn config() -> Config {
    Config { title: "Countant — VarLed", regular: REGULAR, bold: Some(BOLD), font_px: FONT_PX, bg: BG, fg: FG }
}

type Connect = Box<dyn Fn(&str) -> Box<dyn Source>>;
type Discover = Box<dyn Fn() -> Vec<String>>;

pub struct Countant {
    pub model: Model,
    source: Box<dyn Source>,
    connect: Connect,
    discover: Discover,
    pub regions: Vec<String>,
    pub region_idx: usize,
    pub paused: bool,
    pub filtering: bool,
    pub quit: bool,
    /// Hosted inside another app (the menu): leaving goes back there.
    pub embedded: bool,
    pub poll_secs: f32,
    since_poll: f32,
    since_discover: f32,
    table_state: TableState,
    /// (screen row y, first visible index) of the table body as drawn last frame, for mapping clicks.
    rows_drawn: Vec<u16>,
    cursor_cell: Option<(u16, u16)>,
    t: f32,
}

impl Countant {
    /// Watch `initial` if given, otherwise the first region `discover` finds. `connect` makes a source for a name.
    pub fn new(initial: Option<String>, connect: Connect, discover: Discover) -> Countant {
        let mut regions = discover();
        if let Some(n) = &initial
            && !regions.contains(n) {
                regions.insert(0, n.clone());
            }
        let name = initial.or_else(|| regions.first().cloned()).unwrap_or_default();
        let region_idx = regions.iter().position(|r| *r == name).unwrap_or(0);
        let source = connect(&name);
        let mut app = Countant {
            model: Model::new(&name),
            source,
            connect,
            discover,
            regions,
            region_idx,
            paused: false,
            filtering: false,
            quit: false,
            embedded: false,
            poll_secs: 0.1,
            since_poll: 0.0,
            since_discover: 0.0,
            table_state: TableState::default(),
            rows_drawn: Vec::new(),
            cursor_cell: None,
            t: 0.0,
        };
        app.poll();
        app
    }

    /// One fixed source, no discovery (tests, or a caller that already knows what to watch).
    pub fn with_source(label: &str, source: Box<dyn Source>) -> Countant {
        let l = label.to_string();
        let mut app = Countant::new(Some(l.clone()), Box::new(|_| Box::new(Idle)), Box::new(Vec::new));
        app.source = source;
        app.model = Model::new(&l);
        app.poll();
        app
    }

    fn poll(&mut self) {
        self.model.refresh(self.source.as_mut());
        self.since_poll = 0.0;
    }

    pub fn switch_region(&mut self, idx: usize) {
        if self.regions.is_empty() {
            return;
        }
        self.region_idx = idx % self.regions.len();
        let name = self.regions[self.region_idx].clone();
        self.source = (self.connect)(&name);
        self.model = Model::new(&name);
        self.poll();
    }

    fn rescan(&mut self) {
        let nothing_watched = self.regions.is_empty();
        let current = self.regions.get(self.region_idx).cloned();
        let mut found = (self.discover)();
        if let Some(c) = &current
            && !found.contains(c) {
                found.insert(0, c.clone()); // keep showing the one we are on, even if it vanished
            }
        self.region_idx = current.and_then(|c| found.iter().position(|r| *r == c)).unwrap_or(0);
        self.regions = found;
        self.since_discover = 0.0;
        if nothing_watched && !self.regions.is_empty() {
            self.switch_region(0); // started with no region: take the first that appears
        }
    }
}

struct Idle;
impl Source for Idle {
    fn label(&self) -> String {
        String::new()
    }
    fn read(&mut self) -> Result<Vec<model::RawRow>, model::SourceError> {
        Err(model::SourceError::Gone)
    }
}

fn type_color(ty: u8) -> Color {
    match ty {
        1 => Color::Rgb(0x7F, 0xDB, 0xFF),
        2 => Color::Rgb(0x8C, 0xE0, 0x8C),
        3 => Color::Rgb(0xD8, 0x9B, 0xF0),
        _ => Color::Rgb(0xF2, 0xD0, 0x6B),
    }
}

/// Scale a history of numbers to 0..=100 for a sparkline (a flat line sits in the middle).
pub fn scale_history(h: &std::collections::VecDeque<f64>) -> Vec<u64> {
    let (lo, hi) = h.iter().fold((f64::MAX, f64::MIN), |(l, u), &x| (l.min(x), u.max(x)));
    h.iter().map(|&x| if hi > lo { (((x - lo) / (hi - lo)) * 100.0).round() as u64 } else { 50 }).collect()
}

impl Countant {
    /// Draw into `area` of the frame (the whole frame when the app runs on its own).
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, ov: &mut Overlay, t: f32) {
        self.t = t;
        let [head, body, foot] = Layout::vertical([Constraint::Length(3), Constraint::Min(4), Constraint::Length(2)]).areas(area);

        // header: title, live/stale state, region tabs
        let (dot, state, dot_color) = match &self.model.status {
            Status::Live if self.paused => ("||", "paused".to_string(), Color::Rgb(0xF2, 0xD0, 0x6B)),
            Status::Live => ("●", "live".to_string(), Color::Rgb(0x58, 0xD6, 0x7B)),
            Status::Stale(w) => ("●", format!("stale — {w}"), Color::Rgb(0xE5, 0x6B, 0x6B)),
            Status::Waiting(w) => ("○", format!("waiting — {w}"), DIM),
        };
        let mut tabs: Vec<Span> = vec![Span::styled("regions ", Style::new().fg(DIM))];
        if self.regions.is_empty() {
            tabs.push(Span::styled("(none found; start a program that creates one)", Style::new().fg(DIM)));
        }
        for (i, r) in self.regions.iter().enumerate() {
            let on = i == self.region_idx;
            tabs.push(Span::styled(format!(" {r} "), if on { Style::new().fg(Color::Black).bg(ACCENT).add_modifier(Modifier::BOLD) } else { Style::new().fg(FG) }));
            tabs.push(Span::raw(" "));
        }
        let vis = self.model.visible();
        let title = Line::from(vec![
            Span::styled("Countant ", Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)),
            Span::styled(format!("· {}  ", self.model.label), Style::new().fg(FG)),
            Span::styled(dot, Style::new().fg(dot_color)),
            Span::styled(format!(" {state}  "), Style::new().fg(dot_color)),
            Span::styled(format!("{} variable{}", self.model.rows.len(), if self.model.rows.len() == 1 { "" } else { "s" }), Style::new().fg(DIM)),
        ]);
        frame.render_widget(Paragraph::new(vec![title, Line::from(tabs)]), head);

        // body: table | detail
        let [left, right] = Layout::horizontal([Constraint::Percentage(64), Constraint::Percentage(36)]).areas(body);
        let selected_idx = self.model.selected.and_then(|a| vis.iter().position(|r| r.addr == a));
        let rows: Vec<TRow> = vis
            .iter()
            .map(|r| {
                TRow::new(vec![
                    Cell::from(r.addr.to_string()).style(Style::new().fg(DIM)),
                    Cell::from(r.name.clone()).style(Style::new().fg(FG)),
                    Cell::from(r.type_name()).style(Style::new().fg(type_color(r.ty))),
                    Cell::from(r.text.clone()).style(Style::new().fg(FG)),
                    Cell::from(if r.changes > 0 { r.changes.to_string() } else { String::new() }).style(Style::new().fg(DIM)),
                ])
            })
            .collect();
        let widths = [Constraint::Length(4), Constraint::Length(18), Constraint::Length(6), Constraint::Min(10), Constraint::Length(3)];
        let block = Block::default().borders(Borders::ALL).border_style(Style::new().fg(DIM)).title(if self.model.filter.is_empty() { " variables ".to_string() } else { format!(" variables · filter “{}” ", self.model.filter) });
        let table = Table::new(rows, widths)
            .header(TRow::new(vec!["addr", "name", "type", "value", "Δ"]).style(Style::new().fg(DIM).add_modifier(Modifier::BOLD)))
            .block(block)
            .row_highlight_style(Style::new().bg(Color::Rgb(0x24, 0x2C, 0x3C)).add_modifier(Modifier::BOLD));
        self.table_state.select(selected_idx);
        frame.render_stateful_widget(table, left, &mut self.table_state);

        // pixel layer: fade a marker over rows that just changed, and register a hit region for every drawn row
        let inner = left.inner(Margin::new(1, 1));
        let offset = self.table_state.offset();
        self.rows_drawn.clear();
        let body_rows = inner.height.saturating_sub(1) as usize; // one line is the header
        let (cw, ch) = ov.cells(1.0, 1.0);
        for (k, r) in vis.iter().skip(offset).take(body_rows).enumerate() {
            let rect = Rect::new(inner.x, inner.y + 1 + k as u16, inner.width, 1);
            let origin = ov.px(rect, (0.0, 0.0));
            let size = (rect.width as f32 * cw, ch);
            let f = r.flash(self.model.clock);
            if f > 0.0 {
                ov.fill(origin, size, [1.0, 0.75, 0.2, 0.34 * f]);
            }
            ov.hit(ROW_BASE + (offset + k) as u32, origin, size);
            self.rows_drawn.push(rect.y);
        }

        // detail pane
        let dblock = Block::default().borders(Borders::ALL).border_style(Style::new().fg(DIM)).title(" selected ");
        let dinner = dblock.inner(right);
        frame.render_widget(dblock, right);
        match self.model.selected_row() {
            None => frame.render_widget(Paragraph::new(Span::styled("nothing selected", Style::new().fg(DIM))), dinner),
            Some(r) => draw_detail(frame, dinner, r, self.model.clock),
        }

        // footer
        let hint = if self.filtering {
            Line::from(vec![Span::styled("filter: ", Style::new().fg(ACCENT)), Span::styled(self.model.filter.clone(), Style::new().fg(FG)), Span::styled("   Enter keep · Esc clear", Style::new().fg(DIM))])
        } else {
            Line::from(Span::styled(format!("↑↓ select · / filter · [ ] region · p pause · r rescan · q {}", if self.embedded { "menu" } else { "quit" }), Style::new().fg(DIM)))
        };
        let shown = format!("{} of {} shown · {} polls", vis.len(), self.model.rows.len(), self.model.polls);
        frame.render_widget(Paragraph::new(vec![hint, Line::from(Span::styled(shown, Style::new().fg(DIM)))]), foot);
        self.cursor_cell = if self.filtering { Some((foot.x + 8 + self.model.filter.chars().count() as u16, foot.y)) } else { None };
    }
}

impl App for Countant {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32) {
        let area = frame.area();
        self.draw(frame, area, ov, t);
    }

    fn event(&mut self, ev: UiEvent) {
        if let UiEvent::Press { id, .. } | UiEvent::Click(id) = ev
            && id >= ROW_BASE {
                let idx = (id - ROW_BASE) as usize;
                let addr = self.model.visible().get(idx).map(|r| r.addr);
                if let Some(a) = addr {
                    self.model.select_addr(a);
                }
            }
    }

    fn key(&mut self, key: KeyEvent) {
        if self.filtering {
            match key.code {
                KeyCode::Esc => {
                    self.model.set_filter(String::new());
                    self.filtering = false;
                }
                KeyCode::Enter => self.filtering = false,
                KeyCode::Backspace => {
                    let mut f = self.model.filter.clone();
                    f.pop();
                    self.model.set_filter(f);
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) && !c.is_control() => {
                    let mut f = self.model.filter.clone();
                    f.push(c);
                    self.model.set_filter(f);
                }
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Up => self.model.select_by(-1),
            KeyCode::Down => self.model.select_by(1),
            KeyCode::PageUp => self.model.select_by(-10),
            KeyCode::PageDown => self.model.select_by(10),
            KeyCode::Home => self.model.select_by(i32::MIN / 2),
            KeyCode::End => self.model.select_by(i32::MAX / 2),
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Char('p') => self.paused = !self.paused,
            KeyCode::Char('r') => self.rescan(),
            KeyCode::Char(']') | KeyCode::Tab => self.switch_region(self.region_idx + 1),
            KeyCode::Char('[') | KeyCode::BackTab => self.switch_region(self.region_idx + self.regions.len().saturating_sub(1)),
            _ => {}
        }
    }

    fn wheel(&mut self, dy: f32) {
        if dy != 0.0 {
            self.model.select_by(if dy > 0.0 { 3 } else { -3 });
        }
    }

    fn tick(&mut self, dt: f32) {
        self.model.tick(dt);
        self.since_poll += dt;
        self.since_discover += dt;
        if !self.paused && self.since_poll >= self.poll_secs {
            self.poll();
        }
        if self.since_discover >= 2.0 {
            self.rescan();
        }
    }

    fn cursor(&self) -> Option<Cursor> {
        self.cursor_cell.map(Cursor::at)
    }

    fn title(&self) -> Option<String> {
        Some(format!("Countant — {} ({} variables)", self.model.label, self.model.rows.len()))
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}

fn draw_detail(frame: &mut Frame, area: Rect, r: &Row, now: f32) {
    let graph_h = if r.is_numeric() && area.height > 12 { 6 } else { 0 };
    let [info, graph] = Layout::vertical([Constraint::Min(3), Constraint::Length(graph_h)]).areas(area);
    let label = |k: &str| Span::styled(format!("{k:<8}"), Style::new().fg(DIM));
    let mut lines = vec![
        Line::from(vec![label("name"), Span::styled(r.name.clone(), Style::new().fg(FG).add_modifier(Modifier::BOLD))]),
        Line::from(vec![label("address"), Span::styled(r.addr.to_string(), Style::new().fg(FG))]),
        Line::from(vec![label("type"), Span::styled(r.type_name(), Style::new().fg(type_color(r.ty)))]),
        Line::from(vec![label("changes"), Span::styled(r.changes.to_string(), Style::new().fg(FG)), Span::styled(r.changed_at.map(|t| format!("  last {:.1}s ago", (now - t).max(0.0))).unwrap_or_default(), Style::new().fg(DIM))]),
        Line::from(""),
        Line::from(label("value")),
    ];
    lines.push(Line::from(Span::styled(r.text.clone(), Style::new().fg(FG))));
    if let Raw::Text(s) = &r.raw {
        lines.push(Line::from(Span::styled(format!("({} bytes)", s.len()), Style::new().fg(DIM))));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), info);
    if graph_h > 0 {
        let data = scale_history(&r.history);
        let (lo, hi) = r.history.iter().fold((f64::MAX, f64::MIN), |(l, u), &x| (l.min(x), u.max(x)));
        let block = Block::default().borders(Borders::TOP).border_style(Style::new().fg(DIM)).title(format!(" {} samples · {lo:.1} … {hi:.1} ", data.len()));
        frame.render_widget(Sparkline::default().block(block).data(&data).max(100).style(Style::new().fg(type_color(r.ty))), graph);
    }
}
