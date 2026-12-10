//! Drawing the editor, and turning keys and mouse clicks into editor actions.
//!
//! [`App`] is the whole front end: `draw(&mut Frame)`, `key(KeyEvent)`, `mouse(MouseEvent)`, `tick(dt)`.
//! It never touches the terminal itself, so `main.rs` runs it in a terminal and a Vexlo app could run it
//! in a window the same way (the tests here render it into a `TestBackend`).
//!
//! Every picture pixel is drawn as two cells side by side (terminal cells are about twice as tall as wide,
//! so that makes it square), which also makes a mouse click map to exactly one pixel.

use crate::editor::{Editor, PromptKind, Tool};
use cstlo::art::hex;
use cstlo::color::Rgb;
use ratatui::{
    buffer::Buffer,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

const BG: Color = Color::Rgb(18, 20, 28);
const PANEL: Color = Color::Rgb(90, 96, 120);
const TEXT: Color = Color::Rgb(215, 222, 234);
const DIM: Color = Color::Rgb(130, 138, 160);
const ACCENT: Color = Color::Rgb(255, 214, 90);
const CHECK_A: Color = Color::Rgb(52, 54, 64);
const CHECK_B: Color = Color::Rgb(70, 72, 84);
const PALETTE_COLS: u16 = 8;
/// Smallest terminal the editor draws in.
pub const MIN_SIZE: (u16, u16) = (64, 22);

fn rgb(c: Rgb) -> Color {
    Color::Rgb(c.0, c.1, c.2)
}

fn luma(c: Rgb) -> u32 {
    (c.0 as u32 * 299 + c.1 as u32 * 587 + c.2 as u32 * 114) / 1000
}

fn contains(r: Rect, x: u16, y: u16) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.width && y < r.y + r.height
}

/// Where things were drawn last frame, so mouse clicks can find them.
#[derive(Default, Clone)]
struct Hit {
    tools: Rect,
    canvas: Rect,
    palette: Rect,
    frames: Vec<(Rect, usize)>,
    origin: (u16, u16),
    zoom: u16,
}

/// What the rows of the tool panel (below the tools themselves) do when clicked.
const BUTTONS: [(&str, char); 6] = [("Mirror", 'm'), ("Grid", 'g'), ("Undo", 'u'), ("Redo", 'y'), ("Play", 'P'), ("Save", 's')];

pub struct App {
    pub ed: Editor,
    hit: Hit,
    view: (i32, i32),
    held: Option<MouseButton>,
}

impl App {
    pub fn new(ed: Editor) -> App {
        App { ed, hit: Hit::default(), view: (0, 0), held: None }
    }

    pub fn tick(&mut self, dt: f32) {
        self.ed.tick(dt);
    }

    // ---- drawing ----------------------------------------------------------------------------------

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        frame.render_widget(Block::new().style(Style::new().bg(BG).fg(TEXT)), area);
        if area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1 {
            let msg = format!("Make the window at least {}x{} (now {}x{})", MIN_SIZE.0, MIN_SIZE.1, area.width, area.height);
            frame.render_widget(Paragraph::new(msg), area);
            return;
        }
        let rows = Layout::vertical([Constraint::Min(8), Constraint::Length(3), Constraint::Length(1), Constraint::Length(1)]).split(area);
        let cols = Layout::horizontal([Constraint::Length(18), Constraint::Min(10), Constraint::Length(20)]).split(rows[0]);
        let pal_rows = (self.ed.art.palette.len() as u16).div_ceil(PALETTE_COLS).max(1);
        let side = Layout::vertical([Constraint::Length((pal_rows + 2).min(cols[2].height.saturating_sub(6))), Constraint::Min(4)]).split(cols[2]);

        self.draw_tools(frame, cols[0]);
        self.draw_canvas(frame, cols[1]);
        self.draw_palette(frame, side[0]);
        self.draw_preview(frame, side[1]);
        self.draw_frames(frame, rows[1]);

        let buf = frame.buffer_mut();
        buf.set_string(rows[2].x, rows[2].y, truncate(&self.ed.status, rows[2].width as usize), Style::new().fg(ACCENT));
        match &self.ed.prompt {
            Some(p) => {
                let label = match p.kind {
                    PromptKind::Command => ":",
                    PromptKind::EditColor => "colour (#rrggbb): ",
                    PromptKind::AddColor => "new colour (#rrggbb): ",
                    PromptKind::Duration => "frame length (ms): ",
                };
                let line = format!("{label}{}", p.text);
                buf.set_string(rows[3].x, rows[3].y, truncate(&line, rows[3].width as usize), Style::new().fg(TEXT).add_modifier(Modifier::BOLD));
                let cx = rows[3].x + line.chars().count() as u16;
                if cx < rows[3].x + rows[3].width {
                    buf.set_string(cx, rows[3].y, "▏", Style::new().fg(ACCENT));
                }
            }
            None => {
                let hint = "Space paint · arrows move · p e f l r o i tools · [ ] colour · , . frame · n new · u undo · : command · ? help · q quit";
                buf.set_string(rows[3].x, rows[3].y, truncate(hint, rows[3].width as usize), Style::new().fg(DIM));
            }
        }
        if self.ed.show_help {
            draw_help(frame, area);
        }
    }

    fn draw_tools(&mut self, frame: &mut Frame, area: Rect) {
        let block = Block::bordered().title(" Tools ").border_style(Style::new().fg(PANEL));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        self.hit.tools = inner;
        let buf = frame.buffer_mut();
        for (i, t) in Tool::ALL.iter().enumerate() {
            let on = *t == self.ed.tool;
            let style = if on { Style::new().fg(BG).bg(ACCENT) } else { Style::new().fg(TEXT) };
            let line = format!("{} {}", t.key(), t.label());
            put(buf, inner, inner.x, inner.y + i as u16, &format!("{line:<width$}", width = inner.width as usize), style);
        }
        let base = Tool::ALL.len() as u16 + 1;
        for (i, (label, key)) in BUTTONS.iter().enumerate() {
            let state = match key {
                'm' => on_off(self.ed.mirror),
                'g' => on_off(self.ed.grid),
                'u' if !self.ed.can_undo() => " -",
                'y' if !self.ed.can_redo() => " -",
                'P' => on_off(self.ed.playing),
                's' if self.ed.dirty => " *",
                _ => "",
            };
            let style = Style::new().fg(if matches!(*key, 'u' | 'y') && state == " -" { DIM } else { TEXT });
            put(buf, inner, inner.x, inner.y + base + i as u16, &format!("{key} {label}{state}"), style);
        }
    }

    fn draw_canvas(&mut self, frame: &mut Frame, area: Rect) {
        let art = &self.ed.art;
        let cur = self.ed.art.color_at(self.ed.frame, self.ed.cursor.0, self.ed.cursor.1);
        let title = format!(
            " {} {}x{} · ({},{}){} · frame {}/{} · {} {} ",
            art.name.trim().chars().take(24).collect::<String>(),
            art.w,
            art.h,
            self.ed.cursor.0,
            self.ed.cursor.1,
            if self.ed.mirror { " · mirror" } else { "" },
            self.ed.frame + 1,
            art.frames.len(),
            if self.ed.dirty { "*" } else { "" },
            cur.map(hex).unwrap_or_default(),
        );
        let block = Block::bordered().title(title).border_style(Style::new().fg(if self.ed.stroking() { ACCENT } else { PANEL }));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        self.hit.canvas = inner;

        let (w, h) = (art.w as i32, art.h as i32);
        // Small pictures are magnified by a whole number so they fill the canvas; big ones scroll at 1x.
        let zoom = ((inner.width as i32 / 2 / w).min(inner.height as i32 / h)).clamp(1, 8);
        let (zc, zr) = (zoom * 2, zoom); // cells per pixel, across and down
        let (vw, vh) = (inner.width as i32 / zc, inner.height as i32 / zr);
        // Keep the cursor in view; small pictures are centred.
        let (cx, cy) = self.ed.cursor;
        let follow = |v: i32, c: i32, span: i32, total: i32| {
            if total <= span {
                return 0;
            }
            let v = if c < v { c } else if c >= v + span { c - span + 1 } else { v };
            v.clamp(0, total - span)
        };
        self.view = (follow(self.view.0, cx, vw, w), follow(self.view.1, cy, vh, h));
        let (shown_w, shown_h) = (w.min(vw), h.min(vh));
        let ox = inner.x + (inner.width.saturating_sub((shown_w * zc) as u16)) / 2;
        let oy = inner.y + (inner.height.saturating_sub((shown_h * zr) as u16)) / 2;
        self.hit.origin = (ox, oy);
        self.hit.zoom = zoom as u16;

        let buf = frame.buffer_mut();
        for sy in 0..shown_h {
            for sx in 0..shown_w {
                let (px, py) = (self.view.0 + sx, self.view.1 + sy);
                let color = art.color_at(self.ed.frame, px, py);
                let bg = match color {
                    Some(c) => rgb(c),
                    None if (px + py) % 2 == 0 => CHECK_A,
                    None => CHECK_B,
                };
                let on_cursor = (px, py) == self.ed.cursor;
                let ink = if color.map_or(60, luma) > 128 { Color::Rgb(0, 0, 0) } else { Color::Rgb(255, 255, 255) };
                // The mirror line runs down the middle of the picture: on a cell edge when the width is even,
                // through the middle cells of the centre column when it is odd.
                let mid_col = if !self.ed.mirror {
                    None
                } else if w % 2 == 0 {
                    match px * 2 {
                        v if v == w - 1 => Some(zc - 1),
                        v if v == w => Some(0),
                        _ => None,
                    }
                } else if px * 2 + 1 == w {
                    Some(zoom)
                } else {
                    None
                };
                for ry in 0..zr {
                    for rx in 0..zc {
                        let (x, y) = (ox + (sx * zc + rx) as u16, oy + (sy * zr + ry) as u16);
                        let sym = if on_cursor && ry == 0 && rx == 0 {
                            "["
                        } else if on_cursor && ry == 0 && rx == zc - 1 {
                            "]"
                        } else if mid_col == Some(rx) {
                            "┆"
                        } else if self.ed.grid && rx == 0 {
                            "▏"
                        } else {
                            " "
                        };
                        let fg = if on_cursor { ink } else if sym == "┆" { ACCENT } else if sym == "▏" { dim(bg) } else { Color::Rgb(0, 0, 0) };
                        if let Some(c) = buf.cell_mut((x, y)) {
                            c.set_symbol(sym).set_style(Style::new().bg(bg).fg(fg));
                        }
                    }
                }
            }
        }
    }

    fn draw_palette(&mut self, frame: &mut Frame, area: Rect) {
        let n = self.ed.art.palette.len();
        let block = Block::bordered().title(format!(" Palette {}/{} ", self.ed.color, n)).border_style(Style::new().fg(PANEL));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        self.hit.palette = inner;
        let buf = frame.buffer_mut();
        for (i, c) in self.ed.art.palette.iter().enumerate() {
            let (x, y) = (inner.x + (i as u16 % PALETTE_COLS) * 2, inner.y + i as u16 / PALETTE_COLS);
            let sel = i == self.ed.color as usize;
            let ink = if luma(*c) > 128 { Color::Rgb(0, 0, 0) } else { Color::Rgb(255, 255, 255) };
            for (k, sym) in (if sel { ["[", "]"] } else { [" ", " "] }).iter().enumerate() {
                if contains(inner, x + k as u16, y) {
                    if let Some(cell) = buf.cell_mut((x + k as u16, y)) {
                        cell.set_symbol(sym).set_style(Style::new().bg(rgb(*c)).fg(ink));
                    }
                }
            }
        }
    }

    fn draw_preview(&self, frame: &mut Frame, area: Rect) {
        let f = self.ed.preview_frame();
        let block = Block::bordered().title(if self.ed.playing { format!(" Preview ▶ {} ", f + 1) } else { " Preview ".into() }).border_style(Style::new().fg(PANEL));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        let art = &self.ed.art;
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        // Half-block pixels: one cell is one column wide and two picture rows tall. Whole-number zoom when it
        // fits; otherwise sample the picture down.
        let (iw, ih2) = (inner.width as usize, inner.height as usize * 2);
        let zoom = (iw / art.w).min(ih2 / art.h).max(1);
        let (mut pw, mut ph) = (art.w * zoom, art.h * zoom);
        if pw > iw || ph > ih2 {
            let div = art.w.div_ceil(iw).max(art.h.div_ceil(ih2)).max(1);
            (pw, ph) = ((art.w / div).max(1), (art.h / div).max(1));
        }
        let sample = |x: usize, y: usize| -> Color {
            let c = art.color_at(f, (x * art.w / pw) as i32, (y * art.h / ph) as i32);
            match c {
                Some(c) => rgb(c),
                None if (x / 2 + y / 2) % 2 == 0 => CHECK_A,
                None => CHECK_B,
            }
        };
        let (ox, oy) = (inner.x + (iw - pw) as u16 / 2, inner.y + ((ih2 - ph) / 2 / 2) as u16);
        let buf = frame.buffer_mut();
        for cy in 0..ph.div_ceil(2) {
            for x in 0..pw {
                let (top, bot) = (sample(x, cy * 2), if cy * 2 + 1 < ph { sample(x, cy * 2 + 1) } else { BG });
                if let Some(c) = buf.cell_mut((ox + x as u16, oy + cy as u16)) {
                    c.set_symbol("▀").set_style(Style::new().fg(top).bg(bot));
                }
            }
        }
    }

    fn draw_frames(&mut self, frame: &mut Frame, area: Rect) {
        let ms = self.ed.art.frames[self.ed.frame].ms;
        let title = format!(" Frames · {ms} ms · , . step · n copy · N blank · X delete · d length · P play ");
        let block = Block::bordered().title(title).border_style(Style::new().fg(PANEL));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        self.hit.frames.clear();
        let n = self.ed.art.frames.len();
        let label = |i: usize| format!(" {} ", i + 1);
        // Scroll so the current frame is visible.
        let mut first = 0;
        let width_of = |a: usize, b: usize| (a..=b).map(|i| label(i).len() + 1).sum::<usize>();
        while first < self.ed.frame && width_of(first, self.ed.frame) > inner.width as usize {
            first += 1;
        }
        let buf = frame.buffer_mut();
        let mut x = inner.x;
        for i in first..n {
            let text = label(i);
            if x + text.len() as u16 > inner.x + inner.width {
                break;
            }
            let style = if i == self.ed.frame {
                Style::new().fg(BG).bg(ACCENT)
            } else if self.ed.playing && i == self.ed.preview_frame() {
                Style::new().fg(BG).bg(TEXT)
            } else {
                Style::new().fg(TEXT)
            };
            buf.set_string(x, inner.y, &text, style);
            self.hit.frames.push((Rect::new(x, inner.y, text.len() as u16, 1), i));
            x += text.len() as u16 + 1;
        }
    }

    // ---- keys -------------------------------------------------------------------------------------

    pub fn key(&mut self, k: KeyEvent) {
        let ed = &mut self.ed;
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ed.show_help {
            ed.show_help = false;
            return;
        }
        if let Some(p) = ed.prompt.as_mut() {
            match k.code {
                KeyCode::Esc => ed.prompt = None,
                KeyCode::Enter => ed.submit_prompt(),
                KeyCode::Backspace => {
                    p.text.pop();
                }
                KeyCode::Char(c) if !ctrl => p.text.push(c),
                _ => {}
            }
            return;
        }
        let quit_key = matches!(k.code, KeyCode::Char('q')) || (ctrl && matches!(k.code, KeyCode::Char('c')));
        if !quit_key {
            ed.disarm_quit();
        }
        let step = if k.modifiers.contains(KeyModifiers::SHIFT) { 4 } else { 1 };
        match k.code {
            KeyCode::Left => ed.move_cursor(-step, 0),
            KeyCode::Right => ed.move_cursor(step, 0),
            KeyCode::Up => ed.move_cursor(0, -step),
            KeyCode::Down => ed.move_cursor(0, step),
            KeyCode::Home => ed.move_cursor(-9999, 0),
            KeyCode::End => ed.move_cursor(9999, 0),
            KeyCode::Char(' ') | KeyCode::Enter => ed.press_at_cursor(),
            KeyCode::Esc => {
                ed.cancel_stroke();
                ed.status = "Cancelled".into();
            }
            KeyCode::Char('r') if ctrl => ed.redo(),
            KeyCode::Char('s') if ctrl => ed.save(),
            KeyCode::Char('z') if ctrl => ed.undo(),
            KeyCode::Char('y') if ctrl => ed.redo(),
            KeyCode::Char(c) if !ctrl => self.char_key(c),
            KeyCode::Char('c') => ed.request_quit(),
            _ => {}
        }
    }

    fn char_key(&mut self, c: char) {
        let ed = &mut self.ed;
        if let Some(t) = Tool::ALL.iter().find(|t| t.key() == c) {
            ed.cancel_stroke();
            ed.tool = *t;
            ed.status = format!("{} tool", t.label());
            return;
        }
        match c {
            'q' => ed.request_quit(),
            's' => ed.save(),
            'u' => ed.undo(),
            'y' => ed.redo(),
            'm' => {
                ed.mirror = !ed.mirror;
                ed.status = format!("Mirror {}", if ed.mirror { "on: everything you draw is copied to the other side" } else { "off" });
            }
            'g' => ed.grid = !ed.grid,
            '[' => ed.step_color(-1),
            ']' => ed.step_color(1),
            '1'..='9' => ed.select_color(c as usize - '1' as usize),
            '0' => ed.select_color(9),
            'c' => ed.open_prompt(PromptKind::EditColor),
            'a' => ed.open_prompt(PromptKind::AddColor),
            'd' => ed.open_prompt(PromptKind::Duration),
            ':' => ed.open_prompt(PromptKind::Command),
            ',' | '<' => ed.step_frame(-1),
            '.' | '>' => ed.step_frame(1),
            'n' => ed.new_frame(true),
            'N' => ed.new_frame(false),
            'X' => ed.delete_frame(),
            'P' => ed.toggle_play(),
            'H' => ed.run("flip-h"),
            'V' => ed.run("flip-v"),
            'T' => ed.run("rotate-cw"),
            '?' => ed.show_help = true,
            _ => {}
        }
    }

    // ---- mouse ------------------------------------------------------------------------------------

    /// The picture pixel under a screen cell (may be outside the picture).
    fn pixel_at(&self, col: u16, row: u16) -> (i32, i32) {
        let (ox, oy) = self.hit.origin;
        let z = self.hit.zoom.max(1) as i32;
        ((col as i32 - ox as i32).div_euclid(2 * z) + self.view.0, (row as i32 - oy as i32).div_euclid(z) + self.view.1)
    }

    pub fn mouse(&mut self, m: MouseEvent) {
        let (col, row) = (m.column, m.row);
        match m.kind {
            MouseEventKind::Down(btn @ (MouseButton::Left | MouseButton::Right)) => {
                if self.ed.show_help {
                    self.ed.show_help = false;
                    return;
                }
                self.ed.disarm_quit();
                if contains(self.hit.canvas, col, row) {
                    let (x, y) = self.pixel_at(col, row);
                    if (0..self.ed.art.w as i32).contains(&x) && (0..self.ed.art.h as i32).contains(&y) {
                        self.ed.begin(x, y, btn == MouseButton::Right);
                        self.held = Some(btn);
                    }
                } else if contains(self.hit.tools, col, row) {
                    self.click_tools((row - self.hit.tools.y) as usize);
                } else if contains(self.hit.palette, col, row) {
                    let i = (row - self.hit.palette.y) as usize * PALETTE_COLS as usize + (col - self.hit.palette.x) as usize / 2;
                    self.ed.select_color(i);
                } else if let Some((_, i)) = self.hit.frames.iter().find(|(r, _)| contains(*r, col, row)) {
                    self.ed.goto_frame(*i);
                }
            }
            MouseEventKind::Drag(_) if self.held.is_some() => {
                let (x, y) = self.pixel_at(col, row);
                self.ed.drag(x, y);
            }
            MouseEventKind::Up(_) if self.held.is_some() => {
                self.ed.finish();
                self.held = None;
            }
            MouseEventKind::Moved if contains(self.hit.canvas, col, row) && !self.ed.stroking() => {
                let (x, y) = self.pixel_at(col, row);
                if (0..self.ed.art.w as i32).contains(&x) && (0..self.ed.art.h as i32).contains(&y) {
                    self.ed.cursor = (x, y);
                }
            }
            MouseEventKind::ScrollUp if !self.ed.show_help => self.ed.step_color(-1),
            MouseEventKind::ScrollDown if !self.ed.show_help => self.ed.step_color(1),
            _ => {}
        }
    }

    fn click_tools(&mut self, row: usize) {
        let n = Tool::ALL.len();
        if row < n {
            self.ed.cancel_stroke();
            self.ed.tool = Tool::ALL[row];
            self.ed.status = format!("{} tool", Tool::ALL[row].label());
        } else if row > n {
            if let Some((_, key)) = BUTTONS.get(row - n - 1) {
                self.char_key(*key);
            }
        }
    }
}

fn on_off(b: bool) -> &'static str {
    if b {
        " on"
    } else {
        ""
    }
}

fn dim(c: Color) -> Color {
    match c {
        Color::Rgb(r, g, b) => Color::Rgb(r / 2, g / 2, b / 2),
        other => other,
    }
}

fn truncate(s: &str, width: usize) -> String {
    s.chars().take(width).collect()
}

/// `set_string` that stays inside `clip`.
fn put(buf: &mut Buffer, clip: Rect, x: u16, y: u16, s: &str, style: Style) {
    if y < clip.y || y >= clip.y + clip.height {
        return;
    }
    let room = (clip.x + clip.width).saturating_sub(x) as usize;
    buf.set_string(x, y, truncate(s, room), style);
}

fn draw_help(frame: &mut Frame, area: Rect) {
    const HELP: &[&str] = &[
        "DRAW      Space / left click  paint        right click  erase",
        "          arrows  move (Shift = 4)         p e f l r R o O i  tools",
        "          shapes: Space to anchor, move, Space again (Esc cancels)",
        "COLOUR    [ ]  or 1-9 0  pick     c  edit hex     a  add colour",
        "          mouse wheel steps through the palette",
        "FRAMES    , .  step    n copy    N blank    X delete",
        "          d  length in ms          P  play the preview",
        "PICTURE   H flip-h   V flip-v   T rotate     m mirror   g grid",
        "HISTORY   u undo      y or Ctrl-R redo        s save",
        "COMMANDS  :  then  resize 32x32 · canvas 24x24 · trim · pad 1",
        "          outline [#hex] · shift 1 0 wrap · shade 120 · compact",
        "          replace #a #b · tag walk 1 4 · name Gem · new 16x16",
        "          export sheet.png [columns] · import file.aseprite|sheet.png [WxH]",
        "          save [file.cspr] · quit",
        "",
        "q quits (asks once if there are unsaved changes). Any key closes this.",
    ];
    let (w, h) = (78.min(area.width), (HELP.len() as u16 + 2).min(area.height));
    let r = Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h);
    frame.render_widget(Clear, r);
    let block = Block::new().borders(Borders::ALL).title(" Sprite Maker ").border_style(Style::new().fg(ACCENT)).style(Style::new().bg(BG).fg(TEXT));
    let inner = block.inner(r);
    frame.render_widget(block, r);
    frame.render_widget(Paragraph::new(HELP.join("\n")), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cstlo::art::SpriteArt;
    use ratatui::{backend::TestBackend, crossterm::event::KeyEventKind, Terminal};

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }
    }

    fn screen(term: &Terminal<TestBackend>) -> String {
        let buf = term.backend().buffer();
        (0..buf.area.height).map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    fn setup(w: u16, h: u16) -> (App, Terminal<TestBackend>) {
        let mut app = App::new(Editor::new(SpriteArt::new("gem", 12, 12), None));
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| app.draw(f)).unwrap();
        (app, term)
    }

    fn redraw(app: &mut App, term: &mut Terminal<TestBackend>) {
        term.draw(|f| app.draw(f)).unwrap();
    }

    #[test]
    fn draws_every_panel() {
        let (_, term) = setup(100, 30);
        let s = screen(&term);
        for want in ["Tools", "Pencil", "Palette", "Preview", "Frames", "gem 12x12", "frame 1/1", "Mirror", "Welcome"] {
            assert!(s.contains(want), "missing {want:?} in:\n{s}");
        }
    }

    #[test]
    fn too_small_a_window_says_so_instead_of_panicking() {
        let (_, term) = setup(30, 10);
        assert!(screen(&term).contains("at least"));
        for (w, h) in [(64, 22), (65, 23), (200, 70)] {
            let (mut app, mut term) = setup(w, h);
            app.key(key(KeyCode::Char('?')));
            redraw(&mut app, &mut term);
        }
    }

    #[test]
    fn mouse_painting_lands_on_the_pixel_under_the_pointer() {
        let (mut app, mut term) = setup(100, 30);
        let (ox, oy) = app.hit.origin;
        // Pixel (3, 2) is cells ox+6 and ox+7 on row oy+2.
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Left), ox + 7, oy + 2));
        app.mouse(mouse(MouseEventKind::Drag(MouseButton::Left), ox + 11, oy + 2));
        app.mouse(mouse(MouseEventKind::Up(MouseButton::Left), ox + 11, oy + 2));
        let c = app.ed.color;
        assert_eq!(app.ed.art.get(0, 3, 2), Some(c));
        assert_eq!(app.ed.art.get(0, 5, 2), Some(c), "the drag painted through to pixel 5");
        assert_eq!(app.ed.art.get(0, 2, 2), None);
        assert_eq!(app.ed.art.get(0, 6, 2), None);
        redraw(&mut app, &mut term);
        let cell = &term.backend().buffer()[(ox + 6, oy + 2)];
        let Color::Rgb(r, g, b) = cell.bg else { panic!("canvas cells have an rgb background") };
        assert_eq!(Rgb(r, g, b), app.ed.art.palette[c as usize], "and the screen shows it");
        // right button erases
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Right), ox + 6, oy + 2));
        app.mouse(mouse(MouseEventKind::Up(MouseButton::Right), ox + 6, oy + 2));
        assert_eq!(app.ed.art.get(0, 3, 2), None);
        // clicks outside the picture draw nothing
        let before = app.ed.art.clone();
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Left), ox + 30, oy + 20));
        app.mouse(mouse(MouseEventKind::Up(MouseButton::Left), ox + 30, oy + 20));
        assert_eq!(app.ed.art, before);
    }

    #[test]
    fn clicking_tools_palette_frames_and_buttons() {
        let (mut app, mut term) = setup(100, 30);
        let t = app.hit.tools;
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Left), t.x + 2, t.y + 2));
        assert_eq!(app.ed.tool, Tool::Fill);
        let p = app.hit.palette;
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Left), p.x + 5, p.y + 1)); // second row, third swatch
        assert_eq!(app.ed.color, 8 + 2);
        // Mirror button
        let mirror_row = Tool::ALL.len() as u16 + 1;
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Left), t.x + 1, t.y + mirror_row));
        assert!(app.ed.mirror);
        app.key(key(KeyCode::Char('n')));
        app.key(key(KeyCode::Char('n')));
        redraw(&mut app, &mut term);
        assert_eq!(app.hit.frames.len(), 3);
        let (r, _) = app.hit.frames[0];
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Left), r.x, r.y));
        assert_eq!(app.ed.frame, 0);
    }

    #[test]
    fn keyboard_flow_and_prompt() {
        let (mut app, mut term) = setup(100, 30);
        for c in "[]".chars() {
            app.key(key(KeyCode::Char(c)));
        }
        app.key(key(KeyCode::Right));
        app.key(key(KeyCode::Down));
        app.key(key(KeyCode::Char(' ')));
        assert_eq!(app.ed.art.get(0, 1, 1), Some(app.ed.color));
        app.key(key(KeyCode::Char(':')));
        redraw(&mut app, &mut term);
        for c in "resize 6x6".chars() {
            app.key(key(KeyCode::Char(c)));
        }
        redraw(&mut app, &mut term);
        assert!(screen(&term).contains(":resize 6x6"));
        app.key(key(KeyCode::Enter));
        assert_eq!((app.ed.art.w, app.ed.art.h), (6, 6));
        app.key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!((app.ed.art.w, app.ed.art.h), (12, 12));
        app.key(key(KeyCode::Char('?')));
        redraw(&mut app, &mut term);
        assert!(screen(&term).contains("COMMANDS"));
        app.key(key(KeyCode::Char('x')));
        assert!(!app.ed.show_help);
        let mut k = key(KeyCode::Char('q'));
        k.kind = KeyEventKind::Press;
        app.key(k);
        assert!(!app.ed.quit, "unsaved changes: the first q only asks");
        app.key(k);
        assert!(app.ed.quit);
    }

    #[test]
    fn big_pictures_scroll_to_follow_the_cursor() {
        let mut app = App::new(Editor::new(SpriteArt::new("big", 64, 64), None));
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| app.draw(f)).unwrap();
        assert_eq!(app.view, (0, 0));
        app.ed.cursor = (60, 60);
        term.draw(|f| app.draw(f)).unwrap();
        assert!(app.view.0 > 0 && app.view.1 > 0);
        let (x, y) = app.pixel_at(app.hit.origin.0 + 2, app.hit.origin.1 + 1);
        assert_eq!((x, y), (app.view.0 + 1, app.view.1 + 1));
        // the cursor is on screen: its brackets are drawn somewhere
        assert!(screen(&term).contains('['));
        app.ed.cursor = (0, 0);
        term.draw(|f| app.draw(f)).unwrap();
        assert_eq!(app.view, (0, 0));
    }

    #[test]
    fn preview_animates_and_many_frames_scroll() {
        let (mut app, mut term) = setup(100, 30);
        for _ in 0..40 {
            app.key(key(KeyCode::Char('n')));
        }
        redraw(&mut app, &mut term);
        let last = app.hit.frames.last().unwrap().1;
        assert_eq!(last, 40, "the strip scrolled so the current frame (41) is the last one shown");
        app.key(key(KeyCode::Char('P')));
        app.tick(0.5);
        redraw(&mut app, &mut term);
        assert!(screen(&term).contains('▶'));
    }

    #[test]
    fn small_pictures_are_magnified_and_clicks_still_hit_the_right_pixel() {
        let mut app = App::new(Editor::new(SpriteArt::new("tiny", 4, 4), None));
        let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
        term.draw(|f| app.draw(f)).unwrap();
        let z = app.hit.zoom;
        assert!(z >= 4, "a 4x4 picture is drawn big, zoom {z}");
        let (ox, oy) = app.hit.origin;
        // The last cell of pixel (2, 1) and the first cell of pixel (3, 2).
        assert_eq!(app.pixel_at(ox + 3 * 2 * z - 1, oy + 2 * z - 1), (2, 1));
        assert_eq!(app.pixel_at(ox + 3 * 2 * z, oy + 2 * z), (3, 2));
        app.mouse(mouse(MouseEventKind::Down(MouseButton::Left), ox + 2 * z, oy + z));
        app.mouse(mouse(MouseEventKind::Up(MouseButton::Left), ox + 2 * z, oy + z));
        assert_eq!(app.ed.art.get(0, 1, 1), Some(app.ed.color));
        assert_eq!(app.ed.art.frames[0].px.iter().flatten().count(), 1);
        // and the whole z-by-2z block is coloured on screen
        let want = app.ed.art.palette[app.ed.color as usize];
        let buf = term.backend().buffer().clone();
        term.draw(|f| app.draw(f)).unwrap();
        let _ = buf;
        let b = term.backend().buffer();
        for dy in 0..z {
            for dx in 0..2 * z {
                let Color::Rgb(r, g, bl) = b[(ox + 2 * z + dx, oy + z + dy)].bg else { panic!() };
                assert_eq!(Rgb(r, g, bl), want, "cell {dx},{dy}");
            }
        }
    }
}
