//! # Lo menu
//!
//! One Vexlo window with a menu that opens Countant (VarLed viewer) or Wakebouy (ADS observer) in place. The libraries
//! are found by themselves (see `lo_finder`); a missing one is explained, and picked up once it has been built.
//!
//! Menu: Up/Down choose, Enter or click opens, digits type an ADS region id, `r` rescans, `q` quits.
//! Inside a tool: F1 (or `q`/Esc) back to the menu, F2 Countant, F3 Wakebouy. An opened tool keeps running while you
//! are elsewhere, so Wakebouy's log is not lost.

pub mod real;

use countant_vexlo::Countant;
use ratatui::{
    Frame,
    crossterm::event::{KeyCode, KeyEvent},
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph, Wrap},
};
use vexlo::{
    app::{App, Config, Cursor},
    demo::{BOLD, REGULAR},
    input::UiEvent,
    overlay::Overlay,
};
use wakebouy_vexlo::Wakebouy;

/// Hit-region ids: menu card `i` is `CARD_BASE + i`; the top bar's entries follow `BAR_BASE`.
pub const CARD_BASE: u32 = 1;
const BAR_BASE: u32 = 10;

const BG: Color = Color::Rgb(0x10, 0x12, 0x18);
const FG: Color = Color::Rgb(0xD7, 0xDE, 0xEA);
const DIM: Color = Color::Rgb(0x6B, 0x76, 0x8A);
const ACCENT: Color = Color::Rgb(0x7F, 0xDB, 0xFF);
const GOOD: Color = Color::Rgb(0x58, 0xD6, 0x7B);
const BAD: Color = Color::Rgb(0xE5, 0x6B, 0x6B);

pub const TITLE: &str = "Lo — VarLed + ADS";

pub fn config() -> Config {
    Config { title: TITLE, regular: REGULAR, bold: Some(BOLD), font_px: countant_vexlo::FONT_PX, bg: BG, fg: FG }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Countant,
    Wakebouy,
}

pub const TOOLS: [Tool; 2] = [Tool::Countant, Tool::Wakebouy];

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Countant => "Countant",
            Tool::Wakebouy => "Wakebouy",
        }
    }
    fn about(self) -> &'static str {
        match self {
            Tool::Countant => "live values of VarLed variables",
            Tool::Wakebouy => "live ADS message traffic",
        }
    }
    /// How to build this tool's library, run from that project's folder.
    pub fn build_hint(self) -> &'static str {
        match self {
            Tool::Countant => "in the VarLed folder:  cmake -S . -B build && cmake --build build --config Release",
            Tool::Wakebouy if cfg!(windows) => "in the ads folder:  set PATH=C:\\msys64\\ucrt64\\bin;%PATH% && mkdir build && gcc -std=gnu11 -O2 -shared -static -DADS_BUILD_DLL -Iinclude -Isrc src/ads_region.c src/ads_synchronizer.c src/ads_state_table.c src/ads_allocator.c src/ads_dispatcher.c src/ads_api.c -o build\\ads.dll",
            Tool::Wakebouy => "in the ads folder:  mkdir -p build && gcc -std=gnu11 -O2 -shared -fPIC -DADS_BUILD_DLL -Iinclude -Isrc src/ads_*.c -o build/libads.so -lpthread",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Menu,
    Tool(Tool),
}

/// A tool hosted by the menu.
pub trait Child: App {
    fn draw_in(&mut self, frame: &mut Frame, area: Rect, ov: &mut Overlay, t: f32);
    /// Whether the tool asked to close (`q`/Esc); clears the request so it can be entered again.
    fn take_quit(&mut self) -> bool;
}

impl Child for Countant {
    fn draw_in(&mut self, frame: &mut Frame, area: Rect, ov: &mut Overlay, t: f32) {
        self.embedded = true;
        self.draw(frame, area, ov, t);
    }
    fn take_quit(&mut self) -> bool {
        std::mem::take(&mut self.quit)
    }
}

impl Child for Wakebouy {
    fn draw_in(&mut self, frame: &mut Frame, area: Rect, ov: &mut Overlay, t: f32) {
        self.embedded = true;
        self.draw(frame, area, ov, t);
    }
    fn take_quit(&mut self) -> bool {
        std::mem::take(&mut self.quit)
    }
}

/// What the menu needs from the outside world.
pub trait Backend {
    /// The path of the tool's library, loading it if that has not happened yet; or why it cannot be had.
    fn library(&mut self, tool: Tool) -> Result<String, String>;
    fn regions(&mut self, tool: Tool) -> Vec<String>;
    /// Only called once `library` succeeded. `region` is what the user asked for, if anything.
    fn open(&mut self, tool: Tool, region: Option<&str>) -> Box<dyn Child>;
}

/// The menu's status as plain text, for `--check` (a GPU window's text cannot be selected and copied).
pub fn report(backend: &mut dyn Backend) -> String {
    let mut out = String::new();
    for tool in TOOLS {
        match backend.library(tool) {
            Ok(path) => out.push_str(&format!("{}: {path}\n", tool.name())),
            Err(why) => out.push_str(&format!("{}: {why}\n  build: {}\n", tool.name(), tool.build_hint())),
        }
        let regions = backend.regions(tool);
        out.push_str(&format!("  regions: {}\n", if regions.is_empty() { "none seen".to_string() } else { regions.join(", ") }));
    }
    out
}

struct Opened {
    region: Option<String>,
    app: Box<dyn Child>,
}

pub struct Menu {
    backend: Box<dyn Backend>,
    pub screen: Screen,
    pub selected: Tool,
    /// An ADS region id being typed on the menu.
    pub typed_id: String,
    libs: [Result<String, String>; 2],
    regions: [Vec<String>; 2],
    opened: [Option<Opened>; 2],
    since_refresh: f32,
    quit: bool,
}

impl Menu {
    pub fn new(backend: Box<dyn Backend>) -> Menu {
        let mut m = Menu {
            backend,
            screen: Screen::Menu,
            selected: Tool::Countant,
            typed_id: String::new(),
            libs: [Err(String::new()), Err(String::new())],
            regions: [Vec::new(), Vec::new()],
            opened: [None, None],
            since_refresh: 0.0,
            quit: false,
        };
        m.refresh();
        m
    }

    /// Look again for missing libraries and for regions.
    pub fn refresh(&mut self) {
        for tool in TOOLS {
            self.libs[tool as usize] = self.backend.library(tool);
            self.regions[tool as usize] = self.backend.regions(tool);
        }
        self.since_refresh = 0.0;
    }

    fn open(&mut self, tool: Tool) {
        self.selected = tool;
        if self.libs[tool as usize].is_err() {
            self.screen = Screen::Menu; // the card says why
            return;
        }
        let wanted = (tool == Tool::Wakebouy && !self.typed_id.is_empty()).then(|| std::mem::take(&mut self.typed_id));
        let slot = tool as usize;
        let reopen = match &self.opened[slot] {
            None => true,
            Some(o) => wanted.is_some() && o.region != wanted,
        };
        if reopen {
            self.opened[slot] = None; // let go of the old region before attaching to the new one
            self.opened[slot] = Some(Opened { app: self.backend.open(tool, wanted.as_deref()), region: wanted });
        }
        self.screen = Screen::Tool(tool);
    }

    fn show_menu(&mut self) {
        self.screen = Screen::Menu;
        self.refresh();
    }

    fn current(&mut self) -> Option<&mut Box<dyn Child>> {
        match self.screen {
            Screen::Tool(t) => self.opened[t as usize].as_mut().map(|o| &mut o.app),
            Screen::Menu => None,
        }
    }

    fn draw_bar(&self, frame: &mut Frame, area: Rect, ov: &mut Overlay, here: Tool) {
        let entries = [(" F1 menu ", false), (" F2 Countant ", here == Tool::Countant), (" F3 Wakebouy ", here == Tool::Wakebouy)];
        let mut x = area.x;
        let mut spans = Vec::new();
        for (i, (label, on)) in entries.into_iter().enumerate() {
            let w = label.len() as u16;
            let style = if on { Style::new().fg(Color::Black).bg(ACCENT).add_modifier(Modifier::BOLD) } else { Style::new().fg(FG) };
            spans.push(Span::styled(label, style));
            let origin = ov.px(Rect::new(x, area.y, w, 1), (0.0, 0.0));
            ov.hit(BAR_BASE + i as u32, origin, ov.cells(f32::from(w), 1.0));
            x += w;
        }
        frame.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    fn card(&self, tool: Tool) -> Vec<Line<'static>> {
        let label = |s: &str| Span::styled(format!("{s:<9}"), Style::new().fg(DIM));
        let mut out = vec![Line::from(Span::styled(tool.about().to_string(), Style::new().fg(FG)))];
        match &self.libs[tool as usize] {
            Ok(path) => out.push(Line::from(vec![label("library"), Span::styled("✓ ", Style::new().fg(GOOD)), Span::raw(path.clone())])),
            Err(why) => {
                out.push(Line::from(vec![label("library"), Span::styled("× ", Style::new().fg(BAD)), Span::styled(why.clone(), Style::new().fg(BAD))]));
                out.push(Line::from(vec![label("build"), Span::raw(tool.build_hint())]));
            }
        }
        let regions = &self.regions[tool as usize];
        let list = if regions.is_empty() { "none seen yet".to_string() } else { regions.join(", ") };
        out.push(Line::from(vec![label("regions"), Span::raw(list)]));
        if tool == Tool::Wakebouy {
            let typed = if self.typed_id.is_empty() { Span::styled("type a number to pick one", Style::new().fg(DIM)) } else { Span::styled(format!("{}_", self.typed_id), Style::new().fg(ACCENT)) };
            out.push(Line::from(vec![label("id:"), typed]));
        }
        out
    }

    fn draw_menu(&mut self, frame: &mut Frame, area: Rect, ov: &mut Overlay) {
        // a missing library needs room for the reason and the build command
        let height = |t: Tool| if self.libs[t as usize].is_ok() { 6 } else { 11 };
        let [head, first, second, _, foot] = Layout::vertical([Constraint::Length(2), Constraint::Length(height(Tool::Countant)), Constraint::Length(height(Tool::Wakebouy)), Constraint::Min(0), Constraint::Length(1)]).areas(area);
        frame.render_widget(Paragraph::new(Line::from(Span::styled(TITLE, Style::new().fg(ACCENT).add_modifier(Modifier::BOLD)))), head);
        for (tool, rect) in TOOLS.into_iter().zip([first, second]) {
            let on = tool == self.selected;
            let edge = if on { Style::new().fg(ACCENT) } else { Style::new().fg(DIM) };
            let title = format!(" {}{} ", if on { "▸ " } else { "" }, tool.name());
            let block = Block::bordered().border_type(BorderType::Rounded).border_style(edge).title(Span::styled(title, edge.add_modifier(Modifier::BOLD)));
            frame.render_widget(Paragraph::new(self.card(tool)).wrap(Wrap { trim: false }).block(block), rect);
            let origin = ov.px(rect, (0.0, 0.0));
            ov.hit(CARD_BASE + tool as u32, origin, ov.cells(f32::from(rect.width), f32::from(rect.height)));
        }
        frame.render_widget(Paragraph::new(Span::styled("↑↓ choose · Enter or click open · digits: ADS region id · r rescan · q quit", Style::new().fg(DIM))), foot);
    }
}

impl App for Menu {
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32) {
        let area = frame.area();
        match self.screen {
            Screen::Menu => self.draw_menu(frame, area, ov),
            Screen::Tool(tool) => {
                let [bar, rest] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
                self.draw_bar(frame, bar, ov, tool);
                if let Some(app) = self.current() {
                    app.draw_in(frame, rest, ov, t);
                }
            }
        }
    }

    fn event(&mut self, ev: UiEvent) {
        if let UiEvent::Click(id) = ev {
            match (self.screen, id) {
                (Screen::Menu, i) if i >= CARD_BASE && ((i - CARD_BASE) as usize) < TOOLS.len() => return self.open(TOOLS[(i - CARD_BASE) as usize]),
                (Screen::Tool(_), BAR_BASE) => return self.show_menu(),
                (Screen::Tool(_), i) if i == BAR_BASE + 1 || i == BAR_BASE + 2 => return self.open(TOOLS[(i - BAR_BASE - 1) as usize]),
                _ => {}
            }
        }
        if let Some(app) = self.current() {
            app.event(ev);
        }
    }

    fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::F(1) => return self.show_menu(),
            KeyCode::F(2) => return self.open(Tool::Countant),
            KeyCode::F(3) => return self.open(Tool::Wakebouy),
            _ => {}
        }
        if let Some(app) = self.current() {
            app.key(key);
            if app.take_quit() {
                self.show_menu();
            }
            return;
        }
        match key.code {
            KeyCode::Up | KeyCode::Down | KeyCode::Tab | KeyCode::BackTab => self.selected = TOOLS[1 - self.selected as usize],
            KeyCode::Enter => self.open(self.selected),
            KeyCode::Char(c) if c.is_ascii_digit() && self.typed_id.len() < 18 => {
                self.selected = Tool::Wakebouy;
                self.typed_id.push(c);
            }
            KeyCode::Backspace => {
                self.typed_id.pop();
            }
            KeyCode::Esc => self.typed_id.clear(), // never exits: one Esc too many after leaving a tool is harmless
            KeyCode::Char('r') => self.refresh(),
            KeyCode::Char('q') => self.quit = true,
            _ => {}
        }
    }

    fn paste(&mut self, text: &str) {
        if let Some(app) = self.current() {
            app.paste(text);
        }
    }

    fn wheel(&mut self, dy: f32) {
        if let Some(app) = self.current() {
            app.wheel(dy);
        }
    }

    fn tick(&mut self, dt: f32) {
        for o in self.opened.iter_mut().flatten() {
            o.app.tick(dt);
        }
        self.since_refresh += dt;
        if self.screen == Screen::Menu && self.since_refresh >= 2.0 {
            self.refresh();
        }
    }

    fn cursor(&self) -> Option<Cursor> {
        match self.screen {
            Screen::Tool(t) => self.opened[t as usize].as_ref().and_then(|o| o.app.cursor()),
            Screen::Menu => None,
        }
    }

    fn title(&self) -> Option<String> {
        let child = match self.screen {
            Screen::Tool(t) => self.opened[t as usize].as_ref().and_then(|o| o.app.title()),
            Screen::Menu => None,
        };
        Some(child.unwrap_or_else(|| TITLE.to_string()))
    }

    fn should_quit(&self) -> bool {
        self.quit
    }
}
