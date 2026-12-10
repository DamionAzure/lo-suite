//! The editor's state and behaviour. No terminal code lives here, so all of it is unit-tested.

use crate::command;
use cstlo::art::{hex, parse_hex, Px, SpriteArt};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pencil,
    Eraser,
    Fill,
    Line,
    Rect,
    RectFill,
    Ellipse,
    EllipseFill,
    Picker,
}

impl Tool {
    pub const ALL: [Tool; 9] = [Tool::Pencil, Tool::Eraser, Tool::Fill, Tool::Line, Tool::Rect, Tool::RectFill, Tool::Ellipse, Tool::EllipseFill, Tool::Picker];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Pencil => "Pencil",
            Tool::Eraser => "Eraser",
            Tool::Fill => "Fill",
            Tool::Line => "Line",
            Tool::Rect => "Rect",
            Tool::RectFill => "Rect fill",
            Tool::Ellipse => "Ellipse",
            Tool::EllipseFill => "Ellipse fill",
            Tool::Picker => "Pick colour",
        }
    }

    pub fn key(self) -> char {
        match self {
            Tool::Pencil => 'p',
            Tool::Eraser => 'e',
            Tool::Fill => 'f',
            Tool::Line => 'l',
            Tool::Rect => 'r',
            Tool::RectFill => 'R',
            Tool::Ellipse => 'o',
            Tool::EllipseFill => 'O',
            Tool::Picker => 'i',
        }
    }

    fn is_shape(self) -> bool {
        matches!(self, Tool::Line | Tool::Rect | Tool::RectFill | Tool::Ellipse | Tool::EllipseFill)
    }
}

/// What a text prompt at the bottom of the screen is asking for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PromptKind {
    Command,
    EditColor,
    AddColor,
    Duration,
}

#[derive(Clone, Debug)]
pub struct Prompt {
    pub kind: PromptKind,
    pub text: String,
}

/// A stroke in progress (mouse button held, or a shape anchored with the keyboard).
#[derive(Clone, Copy, Debug)]
struct Stroke {
    start: (i32, i32),
    last: (i32, i32),
    erase: bool,
}

const UNDO_LIMIT: usize = 200;

pub struct Editor {
    pub art: SpriteArt,
    pub path: Option<PathBuf>,
    pub frame: usize,
    /// Selected palette index.
    pub color: u8,
    pub tool: Tool,
    pub cursor: (i32, i32),
    pub mirror: bool,
    pub grid: bool,
    pub dirty: bool,
    pub status: String,
    pub prompt: Option<Prompt>,
    pub show_help: bool,
    pub quit: bool,
    quit_armed: bool,
    pub playing: bool,
    pub play_frame: usize,
    play_clock: f32,
    undo: Vec<SpriteArt>,
    redo: Vec<SpriteArt>,
    stroke: Option<Stroke>,
}

impl Editor {
    pub fn new(art: SpriteArt, path: Option<PathBuf>) -> Editor {
        Editor {
            art,
            path,
            frame: 0,
            color: 3,
            tool: Tool::Pencil,
            cursor: (0, 0),
            mirror: false,
            grid: false,
            dirty: false,
            status: "Welcome. Press ? for keys, : for commands.".into(),
            prompt: None,
            show_help: false,
            quit: false,
            quit_armed: false,
            playing: false,
            play_frame: 0,
            play_clock: 0.0,
            undo: Vec::new(),
            redo: Vec::new(),
            stroke: None,
        }
        .fixed()
    }

    fn fixed(mut self) -> Self {
        self.color = self.color.min(self.art.palette.len().saturating_sub(1) as u8);
        self
    }

    pub fn paint_px(&self) -> Px {
        (!self.art.palette.is_empty()).then_some(self.color)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn stroking(&self) -> bool {
        self.stroke.is_some()
    }
    /// The anchor of a shape being drawn, if any.
    pub fn anchor(&self) -> Option<(i32, i32)> {
        self.stroke.filter(|_| self.tool.is_shape()).map(|s| s.start)
    }

    // ---- history ----------------------------------------------------------------------------------

    fn push_undo(&mut self) {
        self.undo.push(self.art.clone());
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn restore(&mut self, art: SpriteArt) {
        self.art = art;
        self.frame = self.frame.min(self.art.frames.len() - 1);
        self.color = self.color.min(self.art.palette.len().saturating_sub(1) as u8);
        self.cursor = (self.cursor.0.clamp(0, self.art.w as i32 - 1), self.cursor.1.clamp(0, self.art.h as i32 - 1));
        self.dirty = true;
    }

    pub fn undo(&mut self) {
        self.cancel_stroke();
        match self.undo.pop() {
            Some(prev) => {
                self.redo.push(std::mem::replace(&mut self.art, prev.clone()));
                self.restore(prev);
                self.status = "Undid one step".into();
            }
            None => self.status = "Nothing to undo".into(),
        }
    }

    pub fn redo(&mut self) {
        self.cancel_stroke();
        match self.redo.pop() {
            Some(next) => {
                self.undo.push(std::mem::replace(&mut self.art, next.clone()));
                self.restore(next);
                self.status = "Redid one step".into();
            }
            None => self.status = "Nothing to redo".into(),
        }
    }

    // ---- painting ---------------------------------------------------------------------------------

    fn mx(&self, x: i32) -> i32 {
        self.art.w as i32 - 1 - x
    }

    fn dot(&mut self, x: i32, y: i32, px: Px) {
        let f = self.frame;
        self.art.set(f, x, y, px);
        if self.mirror {
            let m = self.mx(x);
            self.art.set(f, m, y, px);
        }
    }

    /// Start a stroke at `(x, y)`. `erase` paints see-through (right mouse button).
    pub fn begin(&mut self, x: i32, y: i32, erase: bool) {
        self.cancel_stroke();
        self.cursor = (x.clamp(0, self.art.w as i32 - 1), y.clamp(0, self.art.h as i32 - 1));
        if self.tool == Tool::Picker {
            match self.art.get(self.frame, x, y) {
                Some(c) => {
                    self.color = c;
                    self.status = format!("Picked colour {c} ({})", hex(self.art.palette[c as usize]));
                }
                None => self.status = "That pixel is see-through".into(),
            }
            return;
        }
        if self.art.palette.is_empty() && !erase && self.tool != Tool::Eraser {
            self.status = "The palette is empty: press a to add a colour".into();
            return;
        }
        self.push_undo();
        self.stroke = Some(Stroke { start: (x, y), last: (x, y), erase });
        let px = self.stroke_px();
        match self.tool {
            Tool::Pencil | Tool::Eraser => self.dot(x, y, px),
            Tool::Fill => {
                let f = self.frame;
                self.art.flood_fill(f, x, y, px);
                if self.mirror {
                    let m = self.mx(x);
                    self.art.flood_fill(f, m, y, px);
                }
                self.finish();
            }
            _ => self.preview(x, y),
        }
    }

    fn stroke_px(&self) -> Px {
        match self.stroke {
            Some(s) if s.erase => None,
            _ if self.tool == Tool::Eraser => None,
            _ => self.paint_px(),
        }
    }

    /// Move to `(x, y)` with the stroke still going.
    pub fn drag(&mut self, x: i32, y: i32) {
        let Some(mut s) = self.stroke else { return };
        let px = self.stroke_px();
        match self.tool {
            Tool::Pencil | Tool::Eraser => {
                let f = self.frame;
                self.art.line(f, s.last, (x, y), px);
                if self.mirror {
                    let (a, b) = ((self.mx(s.last.0), s.last.1), (self.mx(x), y));
                    self.art.line(f, a, b, px);
                }
            }
            _ => self.preview(x, y),
        }
        self.cursor = (x.clamp(0, self.art.w as i32 - 1), y.clamp(0, self.art.h as i32 - 1));
        s.last = (x, y);
        self.stroke = Some(s);
    }

    /// Draw the shape from the stroke's start to `(x, y)` over the picture as it was before the stroke.
    fn preview(&mut self, x: i32, y: i32) {
        let Some(s) = self.stroke else { return };
        let (f, px) = (self.frame, self.stroke_px());
        if let Some(base) = self.undo.last() {
            self.art.frames[f].px = base.frames[f].px.clone();
        }
        let draw = |a: &mut SpriteArt, p0: (i32, i32), p1: (i32, i32)| match self.tool {
            Tool::Line => a.line(f, p0, p1, px),
            Tool::Rect => a.rect(f, p0, p1, false, px),
            Tool::RectFill => a.rect(f, p0, p1, true, px),
            Tool::Ellipse => a.ellipse(f, p0, p1, false, px),
            Tool::EllipseFill => a.ellipse(f, p0, p1, true, px),
            _ => {}
        };
        draw(&mut self.art, s.start, (x, y));
        if self.mirror {
            let w = self.art.w as i32;
            draw(&mut self.art, (w - 1 - s.start.0, s.start.1), (w - 1 - x, y));
        }
        let mut s = s;
        s.last = (x, y);
        self.stroke = Some(s);
    }

    /// End the stroke. If nothing changed, the undo step is dropped again.
    pub fn finish(&mut self) {
        if self.stroke.take().is_none() {
            return;
        }
        if self.undo.last() == Some(&self.art) {
            self.undo.pop();
        } else {
            self.dirty = true;
            self.quit_armed = false;
        }
    }

    pub fn cancel_stroke(&mut self) {
        if self.stroke.take().is_some() {
            if let Some(prev) = self.undo.pop() {
                self.art = prev;
            }
        }
    }

    /// Keyboard painting at the cursor. Freehand tools paint a pixel; shape tools anchor on the first
    /// press and draw on the second.
    pub fn press_at_cursor(&mut self) {
        let (x, y) = self.cursor;
        if self.tool.is_shape() {
            if self.stroke.is_some() {
                self.preview(x, y);
                self.finish();
            } else {
                self.begin(x, y, false);
                self.status = "Move to the other corner, then press Space again (Esc cancels)".into();
            }
        } else {
            self.begin(x, y, false);
            self.finish();
        }
    }

    pub fn move_cursor(&mut self, dx: i32, dy: i32) {
        let (x, y) = ((self.cursor.0 + dx).clamp(0, self.art.w as i32 - 1), (self.cursor.1 + dy).clamp(0, self.art.h as i32 - 1));
        if self.stroke.is_some() && self.tool.is_shape() {
            self.drag(x, y);
        }
        self.cursor = (x, y);
    }

    // ---- colours ----------------------------------------------------------------------------------

    pub fn select_color(&mut self, i: usize) {
        if i < self.art.palette.len() {
            self.color = i as u8;
            self.status = format!("Colour {i}: {}", hex(self.art.palette[i]));
        }
    }

    pub fn step_color(&mut self, by: i32) {
        let n = self.art.palette.len() as i32;
        if n > 0 {
            self.select_color((self.color as i32 + by).rem_euclid(n) as usize);
        }
    }

    fn set_color_hex(&mut self, text: &str, add: bool) {
        let Some(c) = parse_hex(text) else {
            self.status = format!("'{text}' is not a colour: try #d6a830");
            return;
        };
        self.push_undo();
        if add {
            match self.art.add_color(c) {
                Some(i) => {
                    self.color = i;
                    self.status = format!("Added {} as colour {i}", hex(c));
                }
                None => {
                    self.undo.pop();
                    self.status = format!("The palette is full ({} colours)", cstlo::art::MAX_COLORS);
                    return;
                }
            }
        } else if let Some(slot) = self.art.palette.get_mut(self.color as usize) {
            *slot = c;
            self.status = format!("Colour {} is now {}", self.color, hex(c));
        }
        self.dirty = true;
    }

    // ---- frames -----------------------------------------------------------------------------------

    pub fn goto_frame(&mut self, f: usize) {
        self.cancel_stroke();
        self.frame = f.min(self.art.frames.len() - 1);
    }

    pub fn step_frame(&mut self, by: i32) {
        let n = self.art.frames.len() as i32;
        self.goto_frame((self.frame as i32 + by).rem_euclid(n) as usize);
    }

    pub fn new_frame(&mut self, copy: bool) {
        self.cancel_stroke();
        self.push_undo();
        match self.art.add_frame(self.frame, copy) {
            Some(i) => {
                self.frame = i;
                self.dirty = true;
                self.status = format!("Frame {i} added ({})", if copy { "a copy" } else { "blank" });
            }
            None => {
                self.undo.pop();
                self.status = "Too many frames".into();
            }
        }
    }

    pub fn delete_frame(&mut self) {
        self.cancel_stroke();
        self.push_undo();
        if self.art.remove_frame(self.frame) {
            self.frame = self.frame.min(self.art.frames.len() - 1);
            self.dirty = true;
            self.status = "Frame deleted (u undoes it)".into();
        } else {
            self.undo.pop();
            self.status = "A picture needs at least one frame".into();
        }
    }

    /// Advance the animation preview by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        if !self.playing {
            return;
        }
        self.play_clock += dt * 1000.0;
        loop {
            let ms = self.art.frames.get(self.play_frame).map_or(100, |f| f.ms.max(1)) as f32;
            if self.play_clock < ms {
                break;
            }
            self.play_clock -= ms;
            self.play_frame = (self.play_frame + 1) % self.art.frames.len();
        }
    }

    pub fn toggle_play(&mut self) {
        self.playing = !self.playing;
        self.play_frame = self.frame;
        self.play_clock = 0.0;
        self.status = if self.playing { "Playing the animation in the preview (P stops)".into() } else { "Stopped".into() };
    }

    /// The frame the preview shows.
    pub fn preview_frame(&self) -> usize {
        if self.playing { self.play_frame.min(self.art.frames.len() - 1) } else { self.frame }
    }

    // ---- prompt and commands ----------------------------------------------------------------------

    pub fn open_prompt(&mut self, kind: PromptKind) {
        let text = match kind {
            PromptKind::EditColor => hex(self.art.palette.get(self.color as usize).copied().unwrap_or_default()),
            PromptKind::Duration => self.art.frames[self.frame].ms.to_string(),
            _ => String::new(),
        };
        self.prompt = Some(Prompt { kind, text });
    }

    pub fn submit_prompt(&mut self) {
        let Some(p) = self.prompt.take() else { return };
        let text = p.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        match p.kind {
            PromptKind::Command => self.run(&text),
            PromptKind::EditColor => self.set_color_hex(&text, false),
            PromptKind::AddColor => self.set_color_hex(&text, true),
            PromptKind::Duration => self.run(&format!("ms {text}")),
        }
    }

    /// Run a command from the `:` prompt: the processing commands of [`command`], plus `save`, `export`,
    /// `import`, `new`, `quit`.
    pub fn run(&mut self, line: &str) {
        self.cancel_stroke();
        let (op, rest) = line.split_once(char::is_whitespace).map_or((line, ""), |(a, b)| (a, b.trim()));
        match op {
            "w" | "save" => {
                if !rest.is_empty() {
                    self.path = Some(PathBuf::from(rest));
                }
                self.save();
            }
            "q" | "quit" => self.quit = true,
            "export" => {
                let mut parts = rest.split_whitespace();
                let Some(out) = parts.next() else {
                    self.status = "usage: export out.png [columns]".into();
                    return;
                };
                let cols = parts.next().and_then(|c| c.parse().ok()).unwrap_or(0);
                self.status = match std::fs::write(out, self.art.to_png(cols)) {
                    Ok(()) => format!("Exported {} frame(s) to {out}", self.art.frames.len()),
                    Err(e) => format!("Could not write {out}: {e}"),
                };
            }
            "import" => {
                let mut parts = rest.split_whitespace();
                let Some(file) = parts.next() else {
                    self.status = "usage: import sheet.png|file.aseprite|chickxel sheet [WxH frame size, for sheets]".into();
                    return;
                };
                let cell = match parts.next().map(command::parse_size).transpose() {
                    Ok(c) => c,
                    Err(e) => {
                        self.status = e;
                        return;
                    }
                };
                let name = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("sprite").to_string();
                let _ = &name;
                match SpriteArt::from_path(std::path::Path::new(file), cell).map_err(|e| e.to_string()) {
                    Ok(art) => {
                        self.push_undo();
                        self.status = format!("Imported {file}: {}x{}, {} frame(s), {} colours", art.w, art.h, art.frames.len(), art.palette.len());
                        self.restore(art);
                    }
                    Err(e) => self.status = format!("Could not import {file}: {e}"),
                }
            }
            "new" => match command::parse_size(rest) {
                Ok((w, h)) => {
                    self.push_undo();
                    let name = self.art.name.clone();
                    self.restore(SpriteArt::new(name, w, h));
                    self.frame = 0;
                    self.status = format!("New blank {w}x{h} picture (u undoes it)");
                }
                Err(e) => self.status = e,
            },
            "help" => self.show_help = true,
            _ => {
                self.push_undo();
                match command::apply(&mut self.art, line, Some(self.frame)) {
                    Ok(msg) => {
                        self.status = msg;
                        self.dirty = true;
                        self.restore(self.art.clone());
                    }
                    Err(e) => {
                        self.undo.pop();
                        self.status = e;
                    }
                }
            }
        }
    }

    // ---- files ------------------------------------------------------------------------------------

    pub fn save(&mut self) {
        let Some(path) = self.path.clone() else {
            self.status = "No file name yet: use :save name.cspr".into();
            return;
        };
        self.status = match self.art.save(&path) {
            Ok(()) => {
                self.dirty = false;
                format!("Saved {}", path.display())
            }
            Err(e) => format!("Could not save {}: {e}", path.display()),
        };
    }

    /// `q`: quits at once when nothing is unsaved; otherwise asks once.
    pub fn request_quit(&mut self) {
        if !self.dirty || self.quit_armed {
            self.quit = true;
        } else {
            self.quit_armed = true;
            self.status = "Unsaved changes! Press q again to quit without saving, or s to save.".into();
        }
    }

    pub fn disarm_quit(&mut self) {
        self.quit_armed = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed() -> Editor {
        Editor::new(SpriteArt::new("t", 8, 8), None)
    }

    fn count(e: &Editor) -> usize {
        e.art.frames[e.frame].px.iter().flatten().count()
    }

    #[test]
    fn pencil_strokes_connect_and_undo_as_one_step() {
        let mut e = ed();
        e.begin(0, 0, false);
        e.drag(7, 0); // a fast mouse jumps: the gap is filled
        e.finish();
        assert_eq!(count(&e), 8);
        assert!(e.dirty);
        e.undo();
        assert_eq!(count(&e), 0);
        assert!(!e.can_undo());
        e.redo();
        assert_eq!(count(&e), 8);
        assert_eq!(e.art.get(0, 3, 0), Some(e.color));
    }

    #[test]
    fn right_button_erases_and_eraser_tool_erases() {
        let mut e = ed();
        e.tool = Tool::RectFill;
        e.begin(0, 0, false);
        e.drag(3, 3);
        e.finish();
        assert_eq!(count(&e), 16);
        e.tool = Tool::Pencil;
        e.begin(1, 1, true);
        e.finish();
        assert_eq!(count(&e), 15);
        e.tool = Tool::Eraser;
        e.begin(2, 2, false);
        e.finish();
        assert_eq!(count(&e), 14);
    }

    #[test]
    fn a_stroke_that_changes_nothing_leaves_no_undo_step() {
        let mut e = ed();
        e.tool = Tool::Eraser;
        e.begin(1, 1, false);
        e.finish();
        assert!(!e.can_undo());
        assert!(!e.dirty);
    }

    #[test]
    fn shapes_preview_while_dragging_and_commit_on_release() {
        let mut e = ed();
        e.tool = Tool::Rect;
        e.begin(1, 1, false);
        e.drag(6, 6);
        let big = count(&e);
        e.drag(3, 3); // shrinking again must not leave the big one behind
        assert!(count(&e) < big);
        assert_eq!(count(&e), 8);
        e.finish();
        assert_eq!(count(&e), 8);
        e.undo();
        assert_eq!(count(&e), 0);
    }

    #[test]
    fn mirror_paints_both_sides() {
        let mut e = ed();
        e.mirror = true;
        e.begin(1, 2, false);
        e.finish();
        assert_eq!((e.art.get(0, 1, 2), e.art.get(0, 6, 2)), (Some(e.color), Some(e.color)));
        e.tool = Tool::Line;
        e.begin(0, 5, false);
        e.drag(2, 5);
        e.finish();
        assert_eq!(e.art.get(0, 5, 5), Some(e.color));
        assert_eq!(e.art.get(0, 7, 5), Some(e.color));
    }

    #[test]
    fn fill_and_picker() {
        let mut e = ed();
        e.tool = Tool::Fill;
        e.begin(4, 4, false);
        assert_eq!(count(&e), 64, "fill ends its own stroke");
        assert!(!e.stroking());
        e.select_color(5);
        e.tool = Tool::Picker;
        e.begin(0, 0, false);
        assert_eq!(e.color, 3, "picked the colour under the pointer");
        assert!(!e.stroking());
        assert_eq!(e.undo.len(), 1, "picking changes nothing, so it adds no undo step");
    }

    #[test]
    fn keyboard_shapes_anchor_then_commit_and_escape_cancels() {
        let mut e = ed();
        e.tool = Tool::Line;
        e.cursor = (1, 1);
        e.press_at_cursor();
        assert_eq!(e.anchor(), Some((1, 1)));
        e.move_cursor(3, 0);
        assert_eq!(count(&e), 4, "the line previews as the cursor moves");
        e.press_at_cursor();
        assert!(e.anchor().is_none());
        assert_eq!(count(&e), 4);
        e.cursor = (0, 7);
        e.press_at_cursor();
        e.move_cursor(5, 0);
        e.cancel_stroke();
        assert_eq!(count(&e), 4, "cancelled: only the first line remains");
        e.tool = Tool::Pencil;
        e.press_at_cursor();
        assert_eq!(count(&e), 5);
    }

    #[test]
    fn colour_editing_through_the_prompt() {
        let mut e = ed();
        e.open_prompt(PromptKind::EditColor);
        e.prompt.as_mut().unwrap().text = "#102030".into();
        e.submit_prompt();
        assert_eq!(e.art.palette[3], cstlo::color::Rgb(0x10, 0x20, 0x30));
        e.open_prompt(PromptKind::AddColor);
        e.prompt.as_mut().unwrap().text = "#abcdef".into();
        e.submit_prompt();
        assert_eq!(e.color as usize, e.art.palette.len() - 1);
        e.open_prompt(PromptKind::AddColor);
        e.prompt.as_mut().unwrap().text = "nope".into();
        let n = e.undo.len();
        e.submit_prompt();
        assert!(e.status.contains("not a colour"));
        assert_eq!(e.undo.len(), n);
        e.undo();
        e.undo();
        assert_eq!(e.art.palette, SpriteArt::new("t", 8, 8).palette);
    }

    #[test]
    fn frames_and_playback() {
        let mut e = ed();
        e.begin(0, 0, false);
        e.finish();
        e.new_frame(true);
        assert_eq!((e.frame, e.art.frames.len()), (1, 2));
        assert_eq!(count(&e), 1, "a copy");
        e.new_frame(false);
        assert_eq!(count(&e), 0, "blank");
        e.step_frame(1);
        assert_eq!(e.frame, 0, "wraps around");
        e.run("ms 50");
        e.toggle_play();
        e.tick(0.06);
        assert_eq!(e.preview_frame(), 1);
        e.tick(0.20);
        assert!(e.preview_frame() < 3);
        e.toggle_play();
        assert_eq!(e.preview_frame(), e.frame);
        e.goto_frame(2);
        e.delete_frame();
        assert_eq!(e.art.frames.len(), 2);
        e.delete_frame();
        e.delete_frame();
        assert_eq!(e.art.frames.len(), 1);
        assert!(e.status.contains("at least one"));
        e.undo();
        assert_eq!(e.art.frames.len(), 2, "undo brings back the frame that really was deleted; the refusal left no step");
    }

    #[test]
    fn commands_run_and_undo() {
        let mut e = ed();
        e.run("resize 4x4");
        assert_eq!((e.art.w, e.art.h), (4, 4));
        e.run("resize wat");
        assert_eq!((e.art.w, e.art.h), (4, 4));
        e.undo();
        assert_eq!((e.art.w, e.art.h), (8, 8));
        e.run("new 5x6");
        assert_eq!((e.art.w, e.art.h), (5, 6));
        e.run("quit");
        assert!(e.quit);
    }

    #[test]
    fn saving_exporting_and_importing_use_real_files() {
        let dir = std::env::temp_dir().join(format!("sm-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (cspr, png) = (dir.join("a.cspr"), dir.join("a.png"));
        let mut e = ed();
        e.save();
        assert!(e.status.contains("No file name"));
        e.begin(2, 2, false);
        e.finish();
        e.run(&format!("save {}", cspr.display()));
        assert!(!e.dirty);
        assert_eq!(SpriteArt::load(&cspr).unwrap(), e.art);
        e.new_frame(true);
        e.run(&format!("export {} 0", png.display()));
        let mut e2 = Editor::new(SpriteArt::new("x", 2, 2), None);
        e2.run(&format!("import {} 8x8", png.display()));
        assert_eq!((e2.art.w, e2.art.h, e2.art.frames.len()), (8, 8, 2), "{}", e2.status);
        assert_eq!(e2.art.color_at(0, 2, 2), Some(e.art.palette[e.color as usize]));
        e2.run("import /nonexistent.png");
        assert!(e2.status.contains("Could not import"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn quitting_asks_once_when_unsaved() {
        let mut e = ed();
        e.request_quit();
        assert!(e.quit, "nothing to lose");
        let mut e = ed();
        e.begin(0, 0, false);
        e.finish();
        e.request_quit();
        assert!(!e.quit);
        e.request_quit();
        assert!(e.quit);
    }

    #[test]
    fn importing_an_aseprite_file_brings_frames_and_tags() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../cstlo/tests/data/aseprite/layers_and_tags.aseprite");
        let mut e = ed();
        e.run(&format!("import {file}"));
        assert_eq!((e.art.w, e.art.h, e.art.frames.len(), e.art.tags.len()), (16, 16, 4, 3), "{}", e.status);
        assert!(e.status.contains("Imported"));
        e.undo();
        assert_eq!((e.art.w, e.art.h), (8, 8), "import is one undo step");
    }
}
