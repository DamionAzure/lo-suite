//! What every widget has in common: the see-through window, drawing helpers, dragging, a remembered position, a
//! tray icon, hide/show, start at login and a way to tell the pets what happened.
//!
//! A widget is a [`Body`]: it says how big it is, draws itself with a [`Painter`] and answers clicks. [`WidgetApp`]
//! wraps one in an `App`.
//!
//! Text that changes (a clock, a counter) is drawn one character at a time (`Painter::dyn_text`), because the
//! overlay keeps every distinct string it has ever drawn; whole-string `Painter::text` is for fixed labels only.
use crate::{
    clock::Now,
    menu::{self, Menu},
};
use ratatui::{Frame, crossterm::event::{KeyCode, KeyEvent, KeyModifiers}, style::Color};
use std::path::PathBuf;
use vexlo::{
    app::{App, Config, TraySpec, WindowCommand, WindowInfo, WindowStyle},
    autostart, bus,
    demo::{BOLD, REGULAR},
    input::{Button, Input, UiEvent},
    overlay::Overlay,
    settings::Settings,
};

pub fn config() -> Config {
    Config { title: "Widget", regular: REGULAR, bold: Some(BOLD), font_px: 18, bg: Color::Black, fg: Color::White }
}

pub const PANEL: [f32; 4] = [0.07, 0.08, 0.12, 0.82];
pub const EDGE: [f32; 4] = [1.0, 1.0, 1.0, 0.13];
pub const TEXT: [f32; 4] = [0.95, 0.96, 1.0, 1.0];
pub const DIM: [f32; 4] = [0.66, 0.70, 0.80, 1.0];
pub const ACCENT: [f32; 4] = [0.45, 0.74, 1.0, 1.0];
pub const WARM: [f32; 4] = [1.0, 0.66, 0.42, 1.0];
pub const GOOD: [f32; 4] = [0.5, 0.88, 0.6, 1.0];
pub const BUTTON: [f32; 4] = [0.22, 0.25, 0.36, 0.95];

pub fn with_alpha(c: [f32; 4], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], c[3] * a]
}

/// Ids below this belong to the frame; a body's own regions use this and above.
pub const BODY_ID: u32 = 10;
const PANEL_ID: u32 = 1;
/// How long an open menu waits for the pointer to come back.
const MENU_PATIENCE: f32 = 4.0;
pub(crate) const CLOSE_ID: u32 = 2;

/// What a body may use while it ticks or is clicked.
pub struct Io {
    pub now: Now,
    /// Messages for the board (kind, text); the app sends them after the call.
    pub out: Vec<(String, String)>,
}

impl Io {
    pub fn send(&mut self, kind: &str, text: &str) {
        self.out.push((kind.to_string(), text.to_string()));
    }
}

pub trait Body {
    /// A short lower-case word: names the saved-settings file (`widget-<name>.cfg`), the window title, the autostart entry.
    fn name(&self) -> &'static str;
    /// Size at scale 1, in pixels. May change (a clock that opens its calendar).
    fn size(&self) -> (u32, u32);
    /// Where the window opens the first time.
    fn default_pos(&self) -> (i32, i32) {
        (60, 60)
    }
    fn tick(&mut self, _dt: f32, _io: &mut Io) {}
    fn draw(&mut self, p: &mut Painter);
    /// True for a widget that is only its own picture: no panel behind it and no close mark from the frame. It
    /// registers its own regions for both.
    fn bare(&self) -> bool {
        false
    }
    /// May the window be dragged by this region? (The panel always drags.)
    fn draggable(&self, _id: u32) -> bool {
        false
    }
    /// Where the pointer is over the window, in unscaled pixels; `None` when it has left.
    fn pointer(&mut self, _pos: Option<(f32, f32)>) {}
    /// A button or finger went down on one of the widget's regions, here (unscaled pixels). Before the click.
    fn press(&mut self, _pos: (f32, f32)) {}
    /// The mouse wheel over the widget, in pixels; positive is down.
    fn wheel(&mut self, _dy: f32) {}
    /// A click on region `id` (1 is a click on the panel itself).
    fn click(&mut self, _id: u32, _io: &mut Io) {}
    /// A message another program (or widget) put on the board.
    fn heard(&mut self, _kind: &str, _text: &str, _io: &mut Io) {}
    /// True once after the body changed something worth saving without being clicked (a finished session, say).
    fn take_unsaved(&mut self) -> bool {
        false
    }
    /// Extra tray menu items; ids from 100.
    fn tray_items(&self) -> Vec<(u32, String)> {
        vec![]
    }
    fn tray_selected(&mut self, _id: u32, _io: &mut Io) {}
    /// The widget's own entries in its right-click menu: the tray's, unless it wants others. Chosen ones arrive
    /// in `tray_selected`.
    fn menu_items(&self) -> Vec<(u32, String)> {
        self.tray_items()
    }
    /// A key the frame did not use. True if the widget used it.
    fn key(&mut self, _key: KeyEvent, _io: &mut Io) -> bool {
        false
    }
    /// The full input stream (dropped files and so on), while no menu is open.
    fn input(&mut self, _input: &Input, _io: &mut Io) {}
    fn load(&mut self, _s: &Settings) {}
    fn store(&self, _s: &mut Settings) {}
}

/// Drawing in unscaled pixels; everything is multiplied by the window scale here.
pub struct Painter<'a, 'b> {
    pub ov: &'a mut Overlay<'b>,
    pub s: f32,
    pub size: (f32, f32),
}

impl Painter<'_, '_> {
    pub fn panel(&mut self) {
        let (w, h) = (self.size.0 * self.s, self.size.1 * self.s);
        self.ov.fill_rounded((0.0, 0.0), (w, h), 16.0 * self.s, PANEL);
        self.ov.stroke_rounded((0.0, 0.0), (w, h), 16.0 * self.s, 1.0 * self.s.max(1.0), EDGE);
        self.ov.hit(PANEL_ID, (0.0, 0.0), (w, h));
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: [f32; 4]) {
        let s = self.s;
        self.ov.fill_rounded((x * s, y * s), (w * s, h * s), radius * s, color);
    }

    pub fn ring(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, thick: f32, color: [f32; 4]) {
        let s = self.s;
        self.ov.stroke_rounded((x * s, y * s), (w * s, h * s), radius * s, thick * s, color);
    }

    /// A fixed label (the same string every frame). Returns its width in unscaled pixels.
    pub fn text(&mut self, x: f32, y: f32, text: &str, px: f32, color: [f32; 4]) -> f32 {
        let s = self.s;
        self.ov.label((x * s, y * s), text, px * s, color).0 / s
    }

    pub fn text_width(&self, text: &str, px: f32) -> f32 {
        self.ov.text_size(text, px * self.s).0 / self.s
    }

    /// Width of one character as `dyn_text` lays it out (digits all as wide as the widest digit).
    fn glyph_advance(&self, c: char, px: f32) -> f32 {
        let c = if c.is_ascii_digit() { '0' } else { c };
        (self.ov.text_size(&c.to_string(), px * self.s).0 - 2.0).max(1.0) / self.s
    }

    pub fn dyn_width(&self, text: &str, px: f32) -> f32 {
        text.chars().map(|c| self.glyph_advance(c, px)).sum()
    }

    /// Text that changes: one sprite per character, so the overlay only ever sees single characters.
    pub fn dyn_text(&mut self, x: f32, y: f32, text: &str, px: f32, color: [f32; 4]) -> f32 {
        let s = self.s;
        let mut cx = x;
        for c in text.chars() {
            let adv = self.glyph_advance(c, px);
            if c != ' ' {
                // the glyph image has one pixel of padding on the left
                let (w, _) = self.ov.text_size(&c.to_string(), px * s);
                let centre = ((adv * s + 2.0) - w) * 0.5; // centre digits narrower than the widest one
                self.ov.label(((cx * s) + centre.max(0.0) - 1.0, y * s), &c.to_string(), px * s, color);
            }
            cx += adv;
        }
        cx - x
    }

    pub fn dyn_centered(&mut self, cx: f32, y: f32, text: &str, px: f32, color: [f32; 4]) {
        let w = self.dyn_width(text, px);
        self.dyn_text(cx - w * 0.5, y, text, px, color);
    }

    /// A rounded button with a centred fixed label and a click region.
    pub fn button(&mut self, id: u32, x: f32, y: f32, w: f32, h: f32, label: &str, fill: [f32; 4]) {
        self.rect(x, y, w, h, 9.0, fill);
        let tw = self.text_width(label, 14.0);
        self.text(x + (w - tw) * 0.5, y + (h - 18.0) * 0.5, label, 14.0, TEXT);
        let s = self.s;
        self.ov.hit(id, (x * s, y * s), (w * s, h * s));
    }

    /// A horizontal bar `frac` (0..1) full.
    pub fn bar(&mut self, x: f32, y: f32, w: f32, h: f32, frac: f32, color: [f32; 4]) {
        self.rect(x, y, w, h, h * 0.5, [1.0, 1.0, 1.0, 0.12]);
        let f = frac.clamp(0.0, 1.0);
        if f > 0.0 {
            self.rect(x, y, (w * f).max(h), h, h * 0.5, color);
        }
    }

    /// Little vertical bars for the last values (each 0..1), newest on the right.
    pub fn spark(&mut self, x: f32, y: f32, w: f32, h: f32, values: &[f32], color: [f32; 4]) {
        let n = values.len().min(60);
        if n == 0 {
            return;
        }
        let slot = w / 60.0;
        for (i, v) in values[values.len() - n..].iter().enumerate() {
            let bh = (v.clamp(0.0, 1.0) * h).max(1.5);
            let bx = x + w - slot * (n - i) as f32;
            self.rect(bx, y + h - bh, (slot - 1.0).max(1.0), bh, 1.0, color);
        }
    }
}

/// A [`Body`] in a window.
pub struct WidgetApp {
    body: Box<dyn Body>,
    scale: f32,
    settings: Settings,
    bus_dir: Option<PathBuf>,
    listener: Option<bus::Listener>,
    pub io: Io,
    /// Where "now" comes from (the real clock unless a test replaces it).
    pub now_source: fn() -> Now,
    cmds: Vec<WindowCommand>,
    can_move: bool,
    drag_from: Option<(f32, f32)>,
    /// The press turned into a window drag, so its release is not a click.
    dragged: bool,
    applied_size: (u32, u32),
    last_pos: Option<(i32, i32)>,
    pos_stable_for: f32,
    saved_pos: Option<(i32, i32)>,
    quit: bool,
    hidden: bool,
    tray: bool,
    /// The right-click menu, while it is open.
    menu: Option<Menu>,
    /// A long press opened the menu: the finger's release is not a click.
    swallow_click: bool,
    screen: Option<((i32, i32), (u32, u32))>,
    /// What to run at login (the arguments after the program name); `None` hides that menu item.
    pub login_args: Option<Vec<String>>,
}

impl WidgetApp {
    pub fn new(mut body: Box<dyn Body>, scale: f32, settings: Settings, bus_dir: Option<PathBuf>) -> WidgetApp {
        body.load(&settings);
        let scale = scale.clamp(0.5, 3.0);
        let size = body.size();
        let listener = bus_dir.as_deref().map(|d| {
            let mut l = bus::Listener::open(d);
            l.ignore_own = false; // the only thing a widget acts on is `quit-all`, which it is happy to hear from itself
            l
        });
        let now = Now::local();
        WidgetApp {
            body,
            scale,
            settings,
            bus_dir,
            listener,
            io: Io { now, out: vec![] },
            now_source: Now::local,
            cmds: vec![],
            can_move: false,
            drag_from: None,
            dragged: false,
            applied_size: Self::scaled(size, scale),
            last_pos: None,
            pos_stable_for: 0.0,
            saved_pos: None,
            quit: false,
            hidden: false,
            tray: true,
            menu: None,
            swallow_click: false,
            screen: None,
            login_args: None,
        }
    }

    /// The usual setup for a program: settings from `widget-<name>.cfg` and the shared board.
    pub fn standard(body: Box<dyn Body>, scale: f32) -> WidgetApp {
        let settings = Settings::open(&format!("widget-{}", body.name()));
        WidgetApp::new(body, scale, settings, bus::default_dir())
    }

    #[must_use]
    pub fn with_tray(mut self, tray: bool) -> Self {
        self.tray = tray;
        self
    }

    fn scaled(size: (u32, u32), scale: f32) -> (u32, u32) {
        ((size.0 as f32 * scale).round() as u32, (size.1 as f32 * scale).round() as u32)
    }

    fn flush(&mut self) {
        let out = std::mem::take(&mut self.io.out);
        if let Some(dir) = &self.bus_dir {
            for (kind, text) in out {
                let _ = bus::send(dir, &kind, &text);
            }
        }
    }

    fn save(&mut self) {
        self.body.store(&mut self.settings);
        if let Some((x, y)) = self.saved_pos {
            self.settings.set("x", x);
            self.settings.set("y", y);
        }
        let _ = self.settings.save();
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The window size wanted now: the body's, or more while a menu needs it.
    fn window_size(&self) -> (u32, u32) {
        let body = Self::scaled(self.body.size(), self.scale);
        let Some(menu) = &self.menu else { return body };
        let (w, h) = menu.size();
        let menu = Self::scaled((w.ceil() as u32, h.ceil() as u32), self.scale);
        (body.0.max(menu.0), body.1.max(menu.1))
    }

    fn resize_if_needed(&mut self) {
        let want = self.window_size();
        if want != self.applied_size {
            self.applied_size = want;
            self.cmds.push(WindowCommand::Resize(want.0, want.1));
        }
    }

    /// The menu's entries: the widget's own, then what every widget can do.
    fn menu_entries(&self) -> Vec<(u32, String)> {
        let mut items = self.body.menu_items();
        if self.login_args.is_some() {
            items.push((5, "Start at login on / off".to_string()));
        }
        items.push((6, "Close".to_string()));
        items.push((7, "Close all widgets and pets".to_string()));
        items
    }

    /// Open the menu at `at`, a position in the window.
    pub fn open_menu(&mut self, at: (f32, f32)) {
        // reopening elsewhere: the click is measured from where the widget is drawn
        let offset = self.menu.as_ref().map_or((0.0, 0.0), |m| m.offset);
        let at = (at.0 - offset.0, at.1 - offset.1);
        self.close_menu();
        self.body.pointer(None);
        let mut menu = Menu::new(self.menu_entries(), at);
        // grow towards the screen's inside: if that means moving the window, draw the body as much further in
        let body = Self::scaled(self.body.size(), self.scale);
        if let (true, Some(pos), Some((from, size))) = (self.can_move, self.last_pos, self.screen) {
            let (mw, mh) = menu.size();
            let grown = ((body.0 as f32).max(mw * self.scale), (body.1 as f32).max(mh * self.scale));
            let over = |pos: i32, len: f32, from: i32, size: u32, room: f32| (pos as f32 + len - (from as f32 + size as f32)).clamp(0.0, room).round();
            menu.offset = (over(pos.0, grown.0, from.0, size.0, grown.0 - body.0 as f32), over(pos.1, grown.1, from.1, size.1, grown.1 - body.1 as f32));
            if menu.offset != (0.0, 0.0) {
                menu.home = Some(pos);
                self.cmds.push(WindowCommand::MoveTo(pos.0 - menu.offset.0 as i32, pos.1 - menu.offset.1 as i32));
            }
        }
        self.menu = Some(menu);
        self.resize_if_needed();
    }

    pub fn menu_is_open(&self) -> bool {
        self.menu.is_some()
    }

    fn close_menu(&mut self) {
        let Some(menu) = self.menu.take() else { return };
        if let Some((x, y)) = menu.home {
            self.cmds.push(WindowCommand::MoveTo(x, y));
        }
        self.resize_if_needed();
    }

    fn pick(&mut self, row: usize) {
        let id = self.menu.as_ref().and_then(|m| m.items.get(row)).map(|i| i.0);
        self.close_menu();
        if let Some(id) = id {
            self.tray_selected(id);
        }
    }

    fn toggle_hidden(&mut self) {
        self.hidden = !self.hidden;
        self.cmds.push(WindowCommand::Visible(!self.hidden));
    }
}

impl WidgetApp {
    fn draw_widget(&mut self, p: &mut Painter) {
        if self.body.bare() {
            self.body.draw(p);
            return;
        }
        p.panel();
        self.body.draw(p);
        // a faint close mark in the corner, drawn last so it is on top
        let (w, _) = (p.size.0, p.size.1);
        let tw = p.text_width("x", 15.0);
        p.text(w - 22.0 + (10.0 - tw) * 0.5, 4.0, "x", 15.0, with_alpha(DIM, 0.55));
        let s = p.s;
        p.ov.hit(CLOSE_ID, ((w - 24.0) * s, 4.0 * s), (20.0 * s, 20.0 * s));
    }

    /// A pointer event with no menu in the way.
    fn body_event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press { id, pos } => {
                self.body.press((pos.0 / self.scale, pos.1 / self.scale));
                self.dragged = false;
                self.drag_from = (id == PANEL_ID || (id >= BODY_ID && self.body.draggable(id))).then_some(pos);
            }
            UiEvent::Drag { pos, .. } => {
                if let Some(from) = self.drag_from {
                    if (pos.0 - from.0).hypot(pos.1 - from.1) > 5.0 && self.can_move {
                        self.drag_from = None;
                        self.dragged = true;
                        self.cmds.push(WindowCommand::Drag);
                    }
                }
            }
            UiEvent::Click(id) => {
                self.drag_from = None;
                if std::mem::take(&mut self.dragged) {
                    return;
                }
                match id {
                    CLOSE_ID => self.quit = true,
                    id if id == PANEL_ID || id >= BODY_ID => self.body.click(id, &mut self.io),
                    _ => {}
                }
            }
            UiEvent::Release => self.drag_from = None,
            UiEvent::Hover(_) => {}
        }
        self.flush();
        // a click may have changed settings the body keeps (24-hour clock, the timer length)
        if matches!(ev, UiEvent::Click(_)) {
            self.save();
        }
    }

    fn update_position(&mut self, info: WindowInfo) {
        let Some(pos) = info.pos else { return };
        if !self.can_move {
            self.can_move = true;
            // a position that has drifted off the screen (a monitor was unplugged) is pulled back in
            if let Some(sz) = info.screen_size {
                let (w, h) = (info.size.0 as i32, info.size.1 as i32);
                let x = pos.0.clamp(info.screen_pos.0, (info.screen_pos.0 + sz.0 as i32 - w).max(info.screen_pos.0));
                let y = pos.1.clamp(info.screen_pos.1, (info.screen_pos.1 + sz.1 as i32 - h).max(info.screen_pos.1));
                if (x, y) != pos {
                    self.cmds.push(WindowCommand::MoveTo(x, y));
                }
            }
            self.saved_pos = Some(pos);
        }
        if self.last_pos != Some(pos) {
            self.last_pos = Some(pos);
            self.pos_stable_for = 0.0;
        }
    }
}

impl App for WidgetApp {
    fn ui(&mut self, _frame: &mut Frame, ov: &mut Overlay, _t: f32) {
        let size = self.body.size();
        let window = self.window_size();
        let mark = ov.mark();
        let mut p = Painter { ov, s: self.scale, size: (size.0 as f32, size.1 as f32) };
        self.draw_widget(&mut p);
        if let Some(menu) = &self.menu {
            p.ov.shift_since(mark, menu.offset);
            menu.draw(&mut p, (window.0 as f32, window.1 as f32));
        }
    }

    fn event(&mut self, ev: UiEvent) {
        match ev {
            UiEvent::Press { .. } => self.swallow_click = false,
            UiEvent::Click(_) | UiEvent::Release if std::mem::take(&mut self.swallow_click) => {
                self.drag_from = None;
                return;
            }
            _ => {}
        }
        // while the menu is open a click chooses a row or puts the menu away, and nothing else happens
        if let Some(menu) = &mut self.menu {
            self.drag_from = None;
            let row = |id: u32| id.checked_sub(menu::ROW).map(|i| i as usize).filter(|&i| i < menu.items.len());
            match ev {
                UiEvent::Hover(id) => menu.hover = id.and_then(row),
                UiEvent::Click(id) => match row(id) {
                    Some(i) => self.pick(i),
                    None if id == menu::BACK => {}
                    None => self.close_menu(),
                },
                _ => {}
            }
            return;
        }
        self.body_event(ev);
    }

    fn input(&mut self, input: &Input) {
        match input {
            Input::ButtonClick(m) if m.button == Button::Right => {
                if m.region.is_some_and(|id| id == menu::BACK || id >= menu::ROW) {
                    return;
                }
                self.open_menu(m.pos);
            }
            Input::LongPress { pos, .. } => {
                self.open_menu(*pos);
                self.swallow_click = true;
                self.drag_from = None;
            }
            // a click on empty window has no region, so `event` never hears of it
            Input::ButtonClick(m) if m.region.is_none() => self.close_menu(),
            Input::Focus(false) => self.close_menu(),
            _ if self.menu.is_none() => {
                self.body.input(input, &mut self.io);
                self.flush();
            }
            _ => {}
        }
    }

    fn pointer_moved(&mut self, pos: Option<(f32, f32)>) {
        match &mut self.menu {
            None => self.body.pointer(pos.map(|(x, y)| (x / self.scale, y / self.scale))),
            // a window that never had the keyboard never hears that it lost it, so also watch the pointer
            Some(menu) => menu.away = pos.is_none().then(|| menu.away.unwrap_or(0.0)),
        }
    }

    fn wheel(&mut self, dy: f32) {
        if self.menu.is_none() {
            self.body.wheel(dy);
        }
    }

    fn key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Menu || (key.code == KeyCode::F(10) && key.modifiers.contains(KeyModifiers::SHIFT)) {
            if self.menu.is_some() {
                self.close_menu();
            } else {
                self.open_menu((12.0 * self.scale, 12.0 * self.scale));
            }
            return;
        }
        if let Some(menu) = &mut self.menu {
            match key.code {
                KeyCode::Up => menu.step(-1),
                KeyCode::Down => menu.step(1),
                KeyCode::Enter => {
                    if let Some(i) = menu.hover {
                        self.pick(i);
                    }
                }
                KeyCode::Esc => self.close_menu(),
                _ => {}
            }
            return;
        }
        if self.body.key(key, &mut self.io) {
            self.flush();
            self.save();
        } else if key.code == KeyCode::Esc {
            self.quit = true;
        }
    }

    fn window_info(&mut self, info: WindowInfo) {
        self.screen = info.screen_size.map(|s| (info.screen_pos, s));
        // while a menu is open the window may have moved to make room; that is not where the widget lives
        if self.menu.is_some() {
            return;
        }
        self.update_position(info);
    }

    fn tick(&mut self, dt: f32) {
        let dt = dt.min(5.0);
        self.io.now = (self.now_source)();
        self.body.tick(dt, &mut self.io);
        if let Some(away) = self.menu.as_mut().and_then(|m| m.away.as_mut()) {
            *away += dt;
            if *away > MENU_PATIENCE {
                self.close_menu();
            }
        }
        // window size follows the body (a clock opening its calendar)
        self.resize_if_needed();
        // remember where it was left, once it has been still for a moment
        self.pos_stable_for += dt;
        if let Some(pos) = self.last_pos {
            if self.pos_stable_for > 1.0 && self.saved_pos != Some(pos) && self.menu.is_none() {
                self.saved_pos = Some(pos);
                self.save();
            }
        }
        if let Some(l) = &mut self.listener {
            for m in l.poll() {
                if m.kind == "quit-all" {
                    self.quit = true;
                } else {
                    self.body.heard(&m.kind, &m.text, &mut self.io);
                }
            }
        }
        self.flush();
        if self.body.take_unsaved() {
            self.save();
        }
    }
    fn tray(&self) -> Option<TraySpec> {
        if !self.tray {
            return None;
        }
        let mut items = vec![(1, "Hide / show".to_string())];
        items.extend(self.body.tray_items());
        if self.login_args.is_some() {
            items.push((5, "Start at login on / off".to_string()));
        }
        items.push((6, "Quit".to_string()));
        items.push((7, "Quit all widgets and pets".to_string()));
        Some(TraySpec { tooltip: format!("lo-suite {}", self.body.name()), icon: None, items })
    }

    fn tray_selected(&mut self, id: u32) {
        match id {
            1 => self.toggle_hidden(),
            5 => {
                if let Some(args) = self.login_args.clone() {
                    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                    let name = format!("lo-widget-{}", self.body.name());
                    if let Ok(e) = autostart::Entry::current_exe(&name, &refs) {
                        let _ = if autostart::is_enabled(&e.name) { autostart::disable(&e.name).map(|_| ()) } else { autostart::enable(&e).map(|_| ()) };
                    }
                }
            }
            6 => self.quit = true,
            7 => {
                self.io.send("quit-all", "");
                self.quit = true;
            }
            id if id >= 100 => self.body.tray_selected(id, &mut self.io),
            _ => {}
        }
        if id != 1 && self.hidden && id != 6 && id != 7 {
            self.toggle_hidden();
        }
        self.flush();
        self.save();
    }

    fn window_commands(&mut self) -> Vec<WindowCommand> {
        std::mem::take(&mut self.cmds)
    }

    fn window_style(&self) -> WindowStyle {
        let size = Self::scaled(self.body.size(), self.scale);
        let mut style = WindowStyle::companion(size);
        let d = self.body.default_pos();
        let pos = match (self.settings.get_i64("x"), self.settings.get_i64("y")) {
            (Some(x), Some(y)) => (x as i32, y as i32),
            _ => d,
        };
        style.position = Some(pos);
        style
    }

    fn should_quit(&self) -> bool {
        self.quit
    }

    fn title(&self) -> Option<String> {
        Some(format!("lo-suite {}", self.body.name()))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use vexlo::overlay::{Shared, Sprite};

    /// Draw one frame headlessly and return what was drawn and the click regions.
    pub fn frame_of(app: &mut WidgetApp) -> (Vec<Sprite>, std::sync::Arc<Shared>) {
        use ratatui::{Terminal, backend::TestBackend};
        let shared = Shared::new();
        let mut term = Terminal::new(TestBackend::new(40, 20)).unwrap();
        vexlo::app::render_frame(app, &mut term, &shared, (12.0, 20.0), REGULAR, 0.0).unwrap();
        (shared.sprites(), shared)
    }

    pub fn click_at(shared: &Shared, pos: (f32, f32)) -> Option<u32> {
        shared.hit_test(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;
    use vexlo::input::Mouse;

    struct Probe {
        clicks: Vec<u32>,
        big: bool,
    }
    impl Body for Probe {
        fn name(&self) -> &'static str {
            "probe"
        }
        fn size(&self) -> (u32, u32) {
            if self.big { (300, 200) } else { (200, 100) }
        }
        fn draw(&mut self, p: &mut Painter) {
            p.button(20, 10.0, 40.0, 60.0, 24.0, "go", BUTTON);
            p.dyn_text(10.0, 10.0, "12:34", 20.0, TEXT);
        }
        fn click(&mut self, id: u32, io: &mut Io) {
            self.clicks.push(id);
            if id == 20 {
                self.big = !self.big;
                io.send("probe", "went");
            }
        }
        fn tray_items(&self) -> Vec<(u32, String)> {
            vec![(100, "Probe thing".into())]
        }
        fn store(&self, s: &mut Settings) {
            s.set("big", self.big);
        }
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vexlo-widget-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn app(dir: Option<PathBuf>, scale: f32) -> WidgetApp {
        let s = match &dir {
            Some(d) => Settings::open_in(d, "widget-probe"),
            None => Settings::in_memory(),
        };
        WidgetApp::new(Box::new(Probe { clicks: vec![], big: false }), scale, s, dir)
    }

    fn right_click(a: &mut WidgetApp, shared: &vexlo::overlay::Shared, pos: (f32, f32)) {
        let mods = Default::default();
        a.input(&Input::ButtonClick(Mouse { button: Button::Right, pos, region: shared.hit_test(pos), mods, clicks: 1 }));
    }

    /// The row of the open menu that reads `label`, and where to click it.
    fn row_of(a: &WidgetApp, shared: &vexlo::overlay::Shared, label: &str) -> (u32, (f32, f32)) {
        let i = a.menu.as_ref().expect("menu").items.iter().position(|i| i.1 == label).expect("row") as u32;
        let (w, h) = a.window_size();
        for y in 0..h {
            for x in (0..w).step_by(4) {
                if shared.hit_test((x as f32, y as f32)) == Some(menu::ROW + i) {
                    return (menu::ROW + i, (x as f32, y as f32));
                }
            }
        }
        panic!("{label} is not on screen");
    }

    #[test]
    fn right_click_opens_a_menu_and_choosing_a_row_does_it() {
        let mut a = app(None, 1.0);
        a.login_args = None;
        let (_, shared) = frame_of(&mut a);
        right_click(&mut a, &shared, (150.0, 80.0));
        assert!(a.menu_is_open());
        let labels: Vec<_> = a.menu.as_ref().unwrap().items.iter().map(|i| i.1.clone()).collect();
        assert_eq!(labels, ["Probe thing", "Close", "Close all widgets and pets"]);
        let (w, h) = a.window_size();
        assert!(w >= 200 && h >= 100, "never smaller than the widget");
        let (_, shared) = frame_of(&mut a);
        let (close, _) = row_of(&a, &shared, "Close");
        a.event(UiEvent::Click(close));
        assert!(a.should_quit() && !a.menu_is_open());
    }

    #[test]
    fn the_menu_goes_away_without_doing_anything() {
        let mut a = app(None, 1.0);
        let (_, shared) = frame_of(&mut a);
        for how in 0..3 {
            right_click(&mut a, &shared, (150.0, 80.0));
            a.window_commands();
            match how {
                0 => a.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
                1 => a.event(UiEvent::Click(20)), // the widget's own button, under no menu row
                _ => a.input(&Input::Focus(false)),
            }
            assert!(!a.menu_is_open(), "{how}");
            assert!(!a.should_quit(), "Esc closed the menu, not the widget");
            assert_eq!(a.window_size(), (200, 100), "back to its own size");
        }
        assert_eq!(a.body.size(), (200, 100), "the button under the menu was not pressed");
    }

    #[test]
    fn a_menu_left_behind_closes_by_itself() {
        let mut a = app(None, 1.0);
        a.open_menu((10.0, 10.0));
        a.tick(5.0);
        assert!(a.menu_is_open(), "opened from the keyboard, the pointer never came: it waits");
        a.pointer_moved(None);
        a.tick(3.0);
        a.pointer_moved(Some((5.0, 5.0)));
        a.tick(3.0);
        assert!(a.menu_is_open(), "it came back in time");
        a.pointer_moved(None);
        a.tick(3.0);
        a.tick(3.0);
        assert!(!a.menu_is_open());
    }

    #[test]
    fn the_menu_key_and_arrows_work_without_a_mouse() {
        let mut a = app(None, 1.0);
        a.key(KeyEvent::new(KeyCode::Menu, KeyModifiers::NONE));
        assert!(a.menu_is_open());
        a.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(a.menu.as_ref().unwrap().hover, Some(2), "up from nothing is the last row");
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(a.should_quit(), "the second row is Close");
    }

    #[test]
    fn a_long_press_opens_the_menu_and_lifting_the_finger_leaves_it_open() {
        let mut a = app(None, 1.0);
        a.event(UiEvent::Press { id: 20, pos: (30.0, 50.0) });
        a.input(&Input::LongPress { pos: (30.0, 50.0), region: Some(20) });
        a.event(UiEvent::Click(20));
        assert!(a.menu_is_open());
        assert_eq!(a.body.size(), (200, 100), "the button was not pressed");
        // the next tap is an ordinary one
        a.event(UiEvent::Press { id: PANEL_ID, pos: (5.0, 5.0) });
        a.event(UiEvent::Click(PANEL_ID));
        assert!(!a.menu_is_open());
    }

    #[test]
    fn near_the_screens_edge_the_window_moves_and_the_widget_stays_put() {
        let mut a = app(None, 1.0);
        // a 200x100 widget in the bottom right corner of a 1000x800 screen
        let info = WindowInfo { pos: Some((800, 700)), size: (200, 100), screen_pos: (0, 0), screen_size: Some((1000, 800)) };
        a.window_info(info);
        a.open_menu((10.0, 10.0));
        let (w, h) = a.window_size();
        let cmds = a.window_commands();
        let menu = a.menu.as_ref().unwrap();
        let (ox, oy) = (menu.offset.0 as i32, menu.offset.1 as i32);
        assert!(800 - ox + w as i32 <= 1000 && 700 - oy + h as i32 <= 800, "the grown window is on screen");
        assert!(ox > 0 && oy == 0 && cmds.contains(&WindowCommand::MoveTo(800 - ox, 700 - oy)), "{cmds:?}");
        // the widget's regions moved by the same amount
        let (_, shared) = frame_of(&mut a);
        assert_eq!(shared.hit_test((ox as f32 + 199.0, 1.0)), Some(PANEL_ID), "the panel's right edge");
        // the move is not remembered, and closing puts the window back
        a.window_info(WindowInfo { pos: Some((800 - ox, 700 - oy)), ..info });
        a.close_menu();
        assert!(a.window_commands().contains(&WindowCommand::MoveTo(800, 700)));
        assert_eq!(a.last_pos, Some((800, 700)));
    }

    #[test]
    fn it_draws_a_panel_text_one_character_at_a_time_and_registers_regions() {
        let mut a = app(None, 1.0);
        let (sprites, shared) = frame_of(&mut a);
        assert!(sprites.len() > 8, "panel, edge, button, label, five characters and the close mark");
        assert_eq!(click_at(&shared, (30.0, 50.0)), Some(20), "the button is on top of the panel");
        assert_eq!(click_at(&shared, (150.0, 80.0)), Some(PANEL_ID));
        assert_eq!(click_at(&shared, (185.0, 10.0)), Some(CLOSE_ID));
        assert_eq!(click_at(&shared, (250.0, 80.0)), None);
        // the digits are single characters, so a different time of day draws the same number of sprites
        let n = sprites.len();
        let mut b = app(None, 1.0);
        let (again, _) = frame_of(&mut b);
        assert_eq!(n, again.len());
    }

    #[test]
    fn scale_multiplies_sizes_and_regions() {
        let mut a = app(None, 2.0);
        assert_eq!(a.window_style().size, Some((400, 200)));
        let (_, shared) = frame_of(&mut a);
        assert_eq!(click_at(&shared, (60.0, 100.0)), Some(20), "10..70 by 40..64 doubled");
    }

    #[test]
    fn a_body_click_reaches_the_body_sends_its_message_resizes_the_window_and_saves() {
        let dir = temp("click");
        let mut a = app(Some(dir.clone()), 1.0);
        let mut listener = bus::Listener::open(&dir);
        listener.ignore_own = false;
        a.event(UiEvent::Click(20));
        let got = listener.poll();
        assert_eq!((got[0].kind.as_str(), got[0].text.as_str()), ("probe", "went"));
        a.tick(0.1);
        assert_eq!(a.window_commands(), vec![WindowCommand::Resize(300, 200)]);
        assert_eq!(Settings::open_in(&dir, "widget-probe").get_bool("big"), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dragging_the_panel_starts_a_window_drag_and_the_resting_place_is_remembered() {
        let dir = temp("drag");
        let mut a = app(Some(dir.clone()), 1.0);
        a.event(UiEvent::Press { id: PANEL_ID, pos: (100.0, 50.0) });
        a.event(UiEvent::Drag { id: PANEL_ID, pos: (103.0, 50.0) });
        assert!(a.window_commands().is_empty(), "a small wobble is not a drag");
        a.event(UiEvent::Drag { id: PANEL_ID, pos: (140.0, 60.0) });
        assert!(!a.window_commands().contains(&WindowCommand::Drag), "no window position known yet, so it cannot be moved");
        let info = |x, y| WindowInfo { pos: Some((x, y)), size: (200, 100), screen_pos: (0, 0), screen_size: Some((1920, 1080)) };
        a.window_info(info(60, 60));
        a.event(UiEvent::Press { id: PANEL_ID, pos: (100.0, 50.0) });
        a.event(UiEvent::Drag { id: PANEL_ID, pos: (140.0, 60.0) });
        assert_eq!(a.window_commands(), vec![WindowCommand::Drag]);
        a.window_info(info(400, 300)); // the system moved it
        a.tick(0.5);
        assert!(Settings::open_in(&dir, "widget-probe").get_i64("x").is_none(), "not saved while it may still be moving");
        a.tick(0.8);
        let s = Settings::open_in(&dir, "widget-probe");
        assert_eq!((s.get_i64("x"), s.get_i64("y")), (Some(400), Some(300)));
        // the next run opens there
        let b = app(Some(dir.clone()), 1.0);
        assert_eq!(b.window_style().position, Some((400, 300)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_window_left_off_the_screen_is_pulled_back() {
        let mut a = app(None, 1.0);
        a.window_info(WindowInfo { pos: Some((5000, -40)), size: (200, 100), screen_pos: (0, 0), screen_size: Some((1920, 1080)) });
        assert_eq!(a.window_commands(), vec![WindowCommand::MoveTo(1720, 0)]);
    }

    #[test]
    fn the_tray_has_the_frame_items_the_bodys_and_both_quits() {
        let mut a = app(None, 1.0);
        let items = a.tray().unwrap().items;
        let ids: Vec<u32> = items.iter().map(|i| i.0).collect();
        assert_eq!(ids, [1, 100, 6, 7], "no start-at-login item without launch arguments");
        a.login_args = Some(vec![]);
        assert!(a.tray().unwrap().items.iter().any(|i| i.0 == 5));
        assert!(a.with_tray_off().tray().is_none());
    }

    impl WidgetApp {
        fn with_tray_off(self) -> WidgetApp {
            self.with_tray(false)
        }
    }

    #[test]
    fn hiding_quitting_everything_and_the_close_mark_work_and_quit_all_is_obeyed() {
        let dir = temp("quit");
        let mut a = app(Some(dir.clone()), 1.0);
        a.tray_selected(1);
        assert_eq!(a.window_commands(), vec![WindowCommand::Visible(false)]);
        a.tray_selected(100); // choosing something else shows it again
        assert_eq!(a.window_commands(), vec![WindowCommand::Visible(true)]);
        assert!(!a.should_quit());
        let mut other = app(Some(dir.clone()), 1.0);
        a.tray_selected(7);
        assert!(a.should_quit());
        other.tick(0.1);
        assert!(other.should_quit(), "another widget hears it on the board");
        let mut c = app(None, 1.0);
        c.event(UiEvent::Click(CLOSE_ID));
        assert!(c.should_quit());
        let mut d = app(None, 1.0);
        d.key(KeyEvent::new(KeyCode::Esc, ratatui::crossterm::event::KeyModifiers::NONE));
        assert!(d.should_quit());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
