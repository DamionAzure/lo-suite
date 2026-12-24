//! # Wakebouy for Vexlo
//!
//! A native window onto the real `ADSEvent` records ADS writes while someone watches (SEND, CONSUMED, RECLAIMED):
//! counters, an events-per-second graph drawn in pixels by the overlay, a scrolling stamp log, and send-to-consume
//! latency paired by `send_seq`. Nothing is simulated: every line comes out of `ADS_ObserverReadEvents`, and events
//! lost because the observer fell behind are counted and shown, never hidden.
//!
//! Attaching as an observer switches event recording on for that region (a ring segment that lives until the region is
//! destroyed). Wakebouy never sends or receives.
//!
//! Keys: `1` `2` `3` hide/show SEND / CONSUMED / RECLAIMED, `/` filter (key, fn, verb or type; Enter keeps, Esc clears),
//! Up/Down/PgUp/PgDn/End scroll the log, `p` pause, `c` clear, `[` `]` or Tab switch region, `r` rescan, `q`/Esc quit.

pub mod ads;
pub mod model;

use model::{Event, Feed, Kind, Model, RATE_SECONDS, Status};
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Rect, Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row as TRow, Table},
};
use vexlo::{
    app::{App, Config, Cursor},
    demo::{BOLD, REGULAR},
    overlay::Overlay,
};

pub const FONT_PX: u32 = 17;
const BG: Color = Color::Rgb(0x0E, 0x11, 0x16);
const FG: Color = Color::Rgb(0xD7, 0xDE, 0xEA);
const DIM: Color = Color::Rgb(0x6B, 0x76, 0x8A);
const ACCENT: Color = Color::Rgb(0x7F, 0xDB, 0xFF);
const SEND: Color = Color::Rgb(0x7F, 0xDB, 0xFF);
const CONSUMED: Color = Color::Rgb(0x8C, 0xE0, 0x8C);
const RECLAIMED: Color = Color::Rgb(0xF0, 0x8A, 0x6B);
const BAD: Color = Color::Rgb(0xE5, 0x6B, 0x6B);

pub fn config() -> Config {
    Config { title: "Wakebouy — ADS observer", regular: REGULAR, bold: Some(BOLD), font_px: FONT_PX, bg: BG, fg: FG }
}

type Connect = Box<dyn Fn(i64) -> Box<dyn Feed>>;
type Discover = Box<dyn Fn() -> Vec<i64>>;

pub struct Wakebouy {
    pub model: Model,
    feed: Box<dyn Feed>,
    connect: Connect,
    discover: Discover,
    pub regions: Vec<i64>,
    pub region_idx: usize,
    pub paused: bool,
    pub filtering: bool,
    pub quit: bool,
    /// Hosted inside another app (the menu): leaving goes back there.
    pub embedded: bool,
    pub poll_secs: f32,
    since_poll: f32,
    since_discover: f32,
    log_height: usize,
    cursor_cell: Option<(u16, u16)>,
}

struct Idle;
impl Feed for Idle {
    fn label(&self) -> String {
        String::new()
    }
    fn read(&mut self, _after: u64, _max: usize) -> Result<(Vec<Event>, u64), model::FeedError> {
        Err(model::FeedError::Gone)
    }
}

impl Wakebouy {
    /// Watch `initial` if given, otherwise the first region `discover` finds.
    pub fn new(initial: Option<i64>, connect: Connect, discover: Discover) -> Wakebouy {
        let mut regions = discover();
        if let Some(n) = initial
            && !regions.contains(&n) {
                regions.insert(0, n);
            }
        let id = initial.or_else(|| regions.first().copied());
        let region_idx = id.and_then(|i| regions.iter().position(|r| *r == i)).unwrap_or(0);
        let feed = match id {
            Some(i) => connect(i),
            None => Box::new(Idle),
        };
        let mut app = Wakebouy {
            model: Model::new(&id.map(|i| i.to_string()).unwrap_or_default()),
            feed,
            connect,
            discover,
            regions,
            region_idx,
            paused: false,
            filtering: false,
            quit: false,
            embedded: false,
            poll_secs: 0.05,
            since_poll: 0.0,
            since_discover: 0.0,
            log_height: 10,
            cursor_cell: None,
        };
        app.poll();
        app
    }

    /// One fixed feed, no discovery (tests, or a caller that already knows what to watch).
    pub fn with_feed(label: &str, feed: Box<dyn Feed>) -> Wakebouy {
        let mut app = Wakebouy::new(None, Box::new(|_| Box::new(Idle)), Box::new(Vec::new));
        app.feed = feed;
        app.model = Model::new(label);
        app.poll();
        app
    }

    fn poll(&mut self) {
        self.model.poll(self.feed.as_mut());
        self.since_poll = 0.0;
    }

    pub fn switch_region(&mut self, idx: usize) {
        if self.regions.is_empty() {
            return;
        }
        self.region_idx = idx % self.regions.len();
        let id = self.regions[self.region_idx];
        self.feed = (self.connect)(id);
        self.model = Model::new(&id.to_string());
        self.poll();
    }

    fn rescan(&mut self) {
        let nothing_watched = self.regions.is_empty();
        let current = self.regions.get(self.region_idx).copied();
        let mut found = (self.discover)();
        if let Some(c) = current
            && !found.contains(&c) {
                found.insert(0, c); // keep showing the one we are on, even if it vanished
            }
        self.region_idx = current.and_then(|c| found.iter().position(|r| *r == c)).unwrap_or(0);
        self.regions = found;
        self.since_discover = 0.0;
        if nothing_watched && !self.regions.is_empty() {
            self.switch_region(0); // started with no region: take the first that appears
        }
    }
}

fn kind_color(k: Kind) -> Color {
    match k {
        Kind::Send => SEND,
        Kind::Consumed => CONSUMED,
        Kind::Reclaimed => RECLAIMED,
        Kind::Other(_) => DIM,
    }
}

/// 1 234 567 ns -> "1.23ms"
pub fn fmt_ns(ns: i64) -> String {
    match ns {
        n if n < 1_000 => format!("{n}ns"),
        n if n < 1_000_000 => format!("{:.1}µs", n as f64 / 1e3),
        n if n < 1_000_000_000 => format!("{:.2}ms", n as f64 / 1e6),
        n => format!("{:.2}s", n as f64 / 1e9),
    }
}

impl Wakebouy {
    /// Draw into `area` of the frame (the whole frame when the app runs on its own).
    pub fn draw(&mut self, frame: &mut Frame, area: Rect, ov: &mut Overlay, _t: f32) {
        let [head, stats, graph, log, foot] = Layout::vertical([Constraint::Length(2), Constraint::Length(2), Constraint::Length(9), Constraint::Min(5), Constraint::Length(2)]).areas(area);
        let m = &self.model;

        // header
        let (dot, state, color) = match &m.status {
            Status::Observing if self.paused => ("||", "paused".to_string(), Color::Rgb(0xF2, 0xD0, 0x6B)),
            Status::Observing => ("●", "observing".to_string(), Color::Rgb(0x58, 0xD6, 0x7B)),
            Status::Lost(w) => ("●", format!("lost — {w}"), BAD),
            Status::Waiting(w) => ("○", format!("waiting — {w}"), DIM),
        };
        let mut tabs: Vec<Span> = vec![Span::styled("regions ", Style::new().fg(DIM))];
        if self.regions.is_empty() {
            tabs.push(Span::styled("(none listed; pass a region id on the command line)", Style::new().fg(DIM)));
        }
        for (i, r) in self.regions.iter().enumerate() {
            let on = i == self.region_idx;
            tabs.push(Span::styled(format!(" {r} "), if on { Style::new().fg(Color::Black).bg(ACCENT).add_modifier(Modifier::BOLD) } else { Style::new().fg(FG) }));
            tabs.push(Span::raw(" "));
        }
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(vec![Span::styled("Wakebouy ", Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)), Span::styled(format!("· region {}  ", m.label), Style::new().fg(FG)), Span::styled(dot, Style::new().fg(color)), Span::styled(format!(" {state}"), Style::new().fg(color))]),
                Line::from(tabs),
            ]),
            head,
        );

        // counters, rate, latency, drops
        let mut l1 = vec![
            Span::styled(format!("SEND {}", m.totals[0]), Style::new().fg(SEND)),
            Span::raw("   "),
            Span::styled(format!("CONSUMED {}", m.totals[1]), Style::new().fg(CONSUMED)),
            Span::raw("   "),
            Span::styled(format!("RECLAIMED {}", m.totals[2]), Style::new().fg(RECLAIMED)),
            Span::raw("   "),
            Span::styled(format!("{}/s", m.rate()), Style::new().fg(FG).add_modifier(Modifier::BOLD)),
            Span::styled(format!("   in flight {}", m.in_flight()), Style::new().fg(DIM)),
        ];
        if m.dropped > 0 {
            l1.push(Span::styled(format!("   ! {} event{} dropped: the observer fell behind, so the log has gaps", m.dropped, if m.dropped == 1 { "" } else { "s" }), Style::new().fg(BAD).add_modifier(Modifier::BOLD)));
        }
        let lat = match m.latency() {
            Some((p50, p99, n)) => format!("send→consume  p50 {}  p99 {}  ({n} paired)", fmt_ns(p50), fmt_ns(p99)),
            None => "send→consume  no paired messages yet".to_string(),
        };
        frame.render_widget(Paragraph::new(vec![Line::from(l1), Line::from(Span::styled(lat, Style::new().fg(DIM)))]), stats);

        // graph: a block from Ratatui, the bars from the overlay (pixels, not cells)
        let rates = m.rates_with_current();
        let top = rates.iter().copied().max().unwrap_or(0).max(1);
        let gblock = Block::default().borders(Borders::ALL).border_style(Style::new().fg(DIM)).title(format!(" events per second · last {RATE_SECONDS} s · peak {top}/s "));
        let ginner = gblock.inner(graph);
        frame.render_widget(gblock, graph);
        let (cw, ch) = ov.cells(1.0, 1.0);
        let origin = ov.px(ginner, (0.0, 0.0));
        let (w, h) = (ginner.width as f32 * cw, ginner.height as f32 * ch);
        let slot = w / rates.len() as f32;
        ov.fill((origin.0, origin.1 + h - 1.0), (w, 1.0), [1.0, 1.0, 1.0, 0.12]);
        for (i, &r) in rates.iter().enumerate() {
            if r == 0 {
                continue;
            }
            let bh = (r as f32 / top as f32 * (h - 4.0)).max(2.0);
            let last = i + 1 == rates.len();
            ov.fill_rounded((origin.0 + i as f32 * slot + 1.0, origin.1 + h - 1.0 - bh), ((slot - 2.0).max(1.0), bh), 2.0, [0.5, 0.86, 1.0, if last { 0.55 } else { 0.9 }]);
        }

        // stamp log
        let lblock = Block::default().borders(Borders::ALL).border_style(Style::new().fg(DIM)).title(format!(
            " stamp log · {} of {} shown{} ",
            m.visible_count(),
            m.log.len(),
            if m.scroll > 0 { format!(" · scrolled up {}", m.scroll) } else { String::new() }
        ));
        let linner = lblock.inner(log);
        self.log_height = linner.height.saturating_sub(1) as usize;
        let rows: Vec<TRow> = m
            .window(self.log_height)
            .into_iter()
            .map(|e| {
                let lat = match (e.kind, e.latency_ns) {
                    (Kind::Reclaimed, Some(n)) => format!("age {}", fmt_ns(n)),
                    (_, Some(n)) => fmt_ns(n),
                    _ => String::new(),
                };
                TRow::new(vec![
                    Cell::from(format!("+{:.3}s", m.rel_secs(e))).style(Style::new().fg(DIM)),
                    Cell::from(e.kind.name()).style(Style::new().fg(kind_color(e.kind)).add_modifier(Modifier::BOLD)),
                    Cell::from(format!("{}←{}", e.to, e.from)).style(Style::new().fg(FG)),
                    Cell::from(format!("{}:{}", e.dbid, e.drid)).style(Style::new().fg(DIM)),
                    Cell::from(e.verb.clone()).style(Style::new().fg(FG)),
                    Cell::from(e.func.clone()).style(Style::new().fg(DIM)),
                    Cell::from(e.type_.clone()).style(Style::new().fg(DIM)),
                    Cell::from(e.key.clone()).style(Style::new().fg(FG)),
                    Cell::from(format!("{}", e.value_len)).style(Style::new().fg(DIM)),
                    Cell::from(e.value_text()).style(Style::new().fg(FG)),
                    Cell::from(lat).style(Style::new().fg(if e.kind == Kind::Reclaimed { RECLAIMED } else { DIM })),
                ])
            })
            .collect();
        let widths = [Constraint::Length(10), Constraint::Length(9), Constraint::Length(7), Constraint::Length(5), Constraint::Length(6), Constraint::Length(8), Constraint::Length(8), Constraint::Length(16), Constraint::Length(5), Constraint::Min(8), Constraint::Length(11)];
        let table = Table::new(rows, widths).header(TRow::new(vec!["time", "kind", "to←from", "addr", "verb", "fn", "type", "key", "len", "value", "latency"]).style(Style::new().fg(DIM).add_modifier(Modifier::BOLD))).block(lblock);
        frame.render_widget(table, log);

        // footer
        let kinds: String = ["SEND", "CONSUMED", "RECLAIMED"].iter().zip(m.show).map(|(n, on)| format!("{}{}", if on { "✓" } else { "×" }, n.to_lowercase())).collect::<Vec<_>>().join(" ");
        let hint = if self.filtering {
            Line::from(vec![Span::styled("filter: ", Style::new().fg(ACCENT)), Span::styled(m.filter.clone(), Style::new().fg(FG)), Span::styled("   Enter keep · Esc clear", Style::new().fg(DIM))])
        } else {
            Line::from(Span::styled(format!("1 2 3 kinds · / filter · ↑↓ scroll · p pause · c clear · [ ] region · r rescan · q {}", if self.embedded { "menu" } else { "quit" }), Style::new().fg(DIM)))
        };
        let second = format!("{kinds}{}", if m.filter.is_empty() { String::new() } else { format!("   filter “{}”", m.filter) });
        frame.render_widget(Paragraph::new(vec![hint, Line::from(Span::styled(second, Style::new().fg(DIM)))]), foot);
        self.cursor_cell = if self.filtering { Some((foot.x + 8 + m.filter.chars().count() as u16, foot.y)) } else { None };
    }
}

impl App for Wakebouy {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32) {
        let area = frame.area();
        self.draw(frame, area, ov, t);
    }

    fn key(&mut self, key: KeyEvent) {
        if self.filtering {
            match key.code {
                KeyCode::Esc => {
                    self.model.filter.clear();
                    self.filtering = false;
                }
                KeyCode::Enter => self.filtering = false,
                KeyCode::Backspace => {
                    self.model.filter.pop();
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) && !c.is_control() => self.model.filter.push(c),
                _ => {}
            }
            self.model.scroll_by(0);
            return;
        }
        let page = self.log_height.max(1) as i32;
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            KeyCode::Up => self.model.scroll_by(1),
            KeyCode::Down => self.model.scroll_by(-1),
            KeyCode::PageUp => self.model.scroll_by(page),
            KeyCode::PageDown => self.model.scroll_by(-page),
            KeyCode::End => self.model.scroll = 0,
            KeyCode::Char('1') => self.model.show[0] = !self.model.show[0],
            KeyCode::Char('2') => self.model.show[1] = !self.model.show[1],
            KeyCode::Char('3') => self.model.show[2] = !self.model.show[2],
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Char('p') => self.paused = !self.paused,
            KeyCode::Char('c') => self.model.clear(),
            KeyCode::Char('r') => self.rescan(),
            KeyCode::Char(']') | KeyCode::Tab => self.switch_region(self.region_idx + 1),
            KeyCode::Char('[') | KeyCode::BackTab => self.switch_region(self.region_idx + self.regions.len().saturating_sub(1)),
            _ => {}
        }
    }

    fn wheel(&mut self, dy: f32) {
        if dy != 0.0 {
            self.model.scroll_by(if dy > 0.0 { -3 } else { 3 });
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
        Some(format!("Wakebouy — region {} ({}/s)", self.model.label, self.model.rate()))
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}
