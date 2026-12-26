//! The contract between an app and a shell (desktop window now; Android/web later).
//! An app is plain Rust: it draws with Ratatui + the overlay and reacts to events.
//! It never touches windowing, so the same app runs on every shell.

use ratatui::{
    Frame, Terminal,
    backend::Backend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    style::Color,
};

use crate::{
    input::{Input, UiEvent},
    overlay::{Overlay, Shared},
};


pub trait App {
    /// Draw one frame. Ratatui widgets go into `frame`; pixel-level content
    /// (free text sizes, alpha, fractional offsets, hit regions) into `ov`.
    fn ui(&mut self, frame: &mut Frame, ov: &mut Overlay, t: f32);

    /// Pointer/touch events on regions registered with `ov.hit(..)`.
    fn event(&mut self, _ev: UiEvent) {}

    /// The mouse pointer moved over the window (`None`: it left). Unlike `event`, this reports the position
    /// even when no hit region is under it, so an app can track what is under the pointer (hover effects).
    /// Touch does not send it. The default ignores it.
    fn pointer_moved(&mut self, _pos: Option<(f32, f32)>) {}

    /// Does the app want the mouse captured (pointer hidden and locked to the window, raw movement
    /// delivered to `mouse_delta`)? Polled by the shell after every event, so an app can capture on
    /// click and release on Esc. Only the desktop shell supports it; the default is no.
    fn mouse_captured(&self) -> bool {
        false
    }

    /// Raw pointer movement in pixels (right, down), sent while `mouse_captured` is true.
    fn mouse_delta(&mut self, _dx: f64, _dy: f64) {}

    /// A key press. Shells synthesize crossterm `KeyEvent`s (desktop keyboard, or
    /// on-screen buttons on touch devices), so terminal-style apps work unchanged.
    fn key(&mut self, _key: KeyEvent) {}

    /// Everything the shell hears: all the mouse buttons with double clicks and modifiers, both wheel
    /// directions, typed text, dropped files, every finger, long presses, focus and trackpad gestures. See
    /// [`Input`]. The simpler methods (`event`, `wheel`, `key`...) still get what they always did.
    fn input(&mut self, _input: &Input) {}

    /// Return true while a text field is being edited, so input methods (Chinese, Japanese, Korean...) are
    /// switched on. Their text arrives as [`Input::Text`]. Polled by the shell like `mouse_captured`.
    fn wants_text_input(&self) -> bool {
        false
    }

    /// The window lost focus: release anything held (key-up events will never arrive).
    fn focus_lost(&mut self) {}

    /// A key was released (desktop keyboard only). Games that need held keys track this; the default ignores it.
    fn key_up(&mut self, _key: KeyEvent) {}

    /// Text pasted from the clipboard (Ctrl+V, Cmd+V or Shift+Insert on desktop). The app decides
    /// what it means, usually typing it into the focused text field (see `paste_keys`).
    /// The default ignores it.
    fn paste(&mut self, _text: &str) {}

    /// Advance logic/animation; `dt` is seconds since the last frame.
    fn tick(&mut self, _dt: f32) {}

    /// Where to draw a text cursor, if this app has one. A window has no system caret, so an
    /// editor has to ask: return `Some(Cursor)` and the shell paints it over the cell grid (and
    /// blinks it) at the cell you name. The default has no cursor, which is right for most apps.
    fn cursor(&self) -> Option<Cursor> {
        None
    }

    /// The mouse wheel / trackpad scrolled by `dy` pixels (positive = content moves up, like scrolling down).
    /// The default ignores it.
    fn wheel(&mut self, _dy: f32) {}

    /// The window title the app wants now. Checked every frame; the shell updates the window when it changes.
    /// `None` keeps the title from `Config`.
    fn title(&self) -> Option<String> {
        None
    }

    /// Text the app wants put on the system clipboard (Ctrl+C in a viewer, say). Taken (and cleared) after each
    /// event, key and frame. The default copies nothing.
    fn take_copy(&mut self) -> Option<String> {
        None
    }

    /// Return true to close the app.
    fn should_quit(&self) -> bool {
        false
    }

    /// What kind of window this app wants. Read once, when the window is created. The default is an ordinary
    /// opaque window; a desktop companion asks for a transparent, borderless, always-on-top one.
    fn window_style(&self) -> WindowStyle {
        WindowStyle::default()
    }

    /// Does the app want to hear what the user is doing on the desktop (pointer, idleness; see `desktop`)? Asked
    /// once, when the window is created. The default is no, so nothing is polled.
    fn wants_desktop(&self) -> bool {
        false
    }

    /// What the user is doing, about ten times a second, if `wants_desktop` said yes.
    fn desktop(&mut self, _activity: &crate::desktop::Activity) {}

    /// A tray icon and menu for this app, asked once at start. `None` (the default) means no tray icon.
    fn tray(&self) -> Option<TraySpec> {
        None
    }

    /// The user chose the tray menu item with this id.
    fn tray_selected(&mut self, _id: u32) {}

    /// Where the window and its screen are, told to the app before every frame (desktop shell only, and only
    /// where the platform says: Wayland, for one, does not tell a window where it is).
    fn window_info(&mut self, _info: WindowInfo) {}

    /// Things the app wants done to its window (move it, resize it, let clicks through...). Taken after every
    /// event and frame. The default asks for nothing.
    fn window_commands(&mut self) -> Vec<WindowCommand> {
        vec![]
    }
}

/// The kind of window an app wants (see [`App::window_style`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowStyle {
    /// See-through where nothing is drawn. Needs a platform and GPU that can composite alpha; if not, the shell
    /// falls back to an opaque window and says so on stderr.
    pub transparent: bool,
    /// A title bar and border.
    pub decorations: bool,
    /// Stays above other windows.
    pub always_on_top: bool,
    /// Can the user resize it?
    pub resizable: bool,
    /// Keep it out of the taskbar / dock where the system lets a program ask (Windows: yes; X11: it is made a
    /// utility window, which most desktops leave out; macOS: the app becomes an accessory with no Dock icon;
    /// Wayland: no way to ask).
    pub skip_taskbar: bool,
    /// Inner size in pixels, if not the platform default.
    pub size: Option<(u32, u32)>,
    /// Outer position in pixels from the top left of the desktop, if not the platform default.
    pub position: Option<(i32, i32)>,
}

impl Default for WindowStyle {
    fn default() -> Self {
        WindowStyle { transparent: false, decorations: true, always_on_top: false, resizable: true, skip_taskbar: false, size: None, position: None }
    }
}

impl WindowStyle {
    /// A small see-through borderless window that floats above the others: what a desktop companion wants.
    pub fn companion(size: (u32, u32)) -> WindowStyle {
        WindowStyle { transparent: true, decorations: false, always_on_top: true, resizable: false, skip_taskbar: true, size: Some(size), position: None }
    }
}

/// Where the window and its screen are (see [`App::window_info`]); everything in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowInfo {
    /// Top-left corner of the window, if the platform says.
    pub pos: Option<(i32, i32)>,
    pub size: (u32, u32),
    /// Top-left corner and size of the screen the window is on, if the platform says.
    pub screen_pos: (i32, i32),
    pub screen_size: Option<(u32, u32)>,
}

/// Something an app asks its window to do (see [`App::window_commands`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WindowCommand {
    /// Let the user drag the window by the mouse. Only works if sent while a mouse button is held down, so send
    /// it from the handler of the press.
    Drag,
    /// Move the window's top-left corner to this desktop position (ignored where the platform forbids it).
    MoveTo(i32, i32),
    /// Resize the window's inner area.
    Resize(u32, u32),
    /// `true`: mouse clicks go to whatever is under the window. Where the platform supports it. Note that on
    /// some platforms the window then stops hearing the mouse at all, so turn it back on from a key.
    ClickThrough(bool),
    AlwaysOnTop(bool),
    /// Show or hide the window (a hidden app keeps running, and can still be reached from its tray icon).
    Visible(bool),
}

/// A tray icon (see `tray`).
#[derive(Clone, Debug, PartialEq)]
pub struct TraySpec {
    pub tooltip: String,
    /// Straight RGBA, width, height. `None` uses `tray::dot_icon`.
    pub icon: Option<(Vec<u8>, u32, u32)>,
    /// Menu: `(id, label)` in order.
    pub items: Vec<(u32, String)>,
}

/// Turn pasted text into key presses for a text field. Every run of whitespace (spaces, tabs, line
/// breaks) becomes one space and the ends are trimmed. `accept` drops the characters the field
/// would not take, so pasted text can never trigger the app's shortcuts.
pub fn paste_keys(text: &str, accept: impl Fn(char) -> bool) -> Vec<KeyEvent> {
    let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
    let mut out = Vec::new();
    let mut space_pending = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space_pending = !out.is_empty();
        } else if accept(c) {
            if space_pending {
                out.push(key(' '));
                space_pending = false;
            }
            out.push(key(c));
        }
    }
    out
}

/// A text cursor painted by the shell, because a window has no system caret. Return one from
/// [`App::cursor`] for as long as it should show.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cursor {
    /// Cell of the insertion point: `(0, 0)` is the window's top-left cell.
    pub cell: (u16, u16),
    /// Bar width in pixels; `2.0` is a hairline at any font size.
    pub width: f32,
    /// Straight-alpha RGBA.
    pub color: [f32; 4],
    /// Blink. Turn it off for a block caret or a steady underline.
    pub blink: bool,
}

impl Cursor {
    /// What a cursor looks like unless you say otherwise: a 2px, soft-blink bar in near-white.
    pub const DEFAULT_COLOR: [f32; 4] = [0.87, 0.91, 0.97, 0.95];

    /// A default-looking cursor at `cell`.
    pub fn at(cell: (u16, u16)) -> Cursor {
        Cursor { cell, width: 2.0, color: Self::DEFAULT_COLOR, blink: true }
    }

    /// Recolor it (straight-alpha RGBA, 0..1), e.g. to match your theme.
    #[must_use]
    pub fn color(mut self, color: [f32; 4]) -> Self {
        self.color = color;
        self
    }

    /// Bar width in pixels.
    #[must_use]
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// No blink: always visible.
    #[must_use]
    pub fn steady(mut self) -> Self {
        self.blink = false;
        self
    }

    /// Draw it. The shell calls this once per frame, after the app's own content.
    pub fn paint(&self, ov: &mut Overlay, t: f32) {
        let (cw, ch) = ov.cells(1.0, 1.0);
        let width = self.width.max(1.0);
        let origin = (
            self.cell.0 as f32 * cw + 1.0,
            self.cell.1 as f32 * ch + (ch * 0.14).floor(),
        );
        let height = (ch * 0.72).max(6.0);
        let mut color = self.color;
        // Dim between blinks rather than vanishing, so the eye keeps the position.
        if self.blink && (t * 1.6).fract() >= 0.62 {
            color[3] *= 0.22;
        }
        ov.fill_rounded(origin, (width, height), (width * 0.5).min(2.0), color);
    }
}

/// Per-app setup the shell needs.
pub struct Config {
    pub title: &'static str,
    pub regular: &'static [u8],
    /// Optional separate font used for bold text.
    pub bold: Option<&'static [u8]>,
    pub font_px: u32,
    /// Window background: what every cell with `Color::Reset` as its background
    /// (i.e. anything you didn't give an explicit `.bg(..)`) is drawn as.
    pub bg: Color,
    /// Default text color: what `Color::Reset` foregrounds are drawn as.
    pub fg: Color,
}

impl Config {
    /// Ratatui-wgpu's own defaults, which is what Vexlo used before `bg`/`fg` existed.
    pub const DEFAULT_BG: Color = Color::White;
    pub const DEFAULT_FG: Color = Color::Black;

    /// Builder-style override for the background color, e.g.
    /// `config().with_bg(Color::Rgb(0x1E, 0x23, 0x26))`.
    #[must_use]
    pub fn with_bg(mut self, bg: Color) -> Self {
        self.bg = bg;
        self
    }

    /// Builder-style override for the default text color.
    #[must_use]
    pub fn with_fg(mut self, fg: Color) -> Self {
        self.fg = fg;
        self
    }

    /// Size of one terminal cell in pixels, computed the same way ratatui-wgpu
    /// does (minimum advance of 'm' across the fonts, scaled to `font_px`).
    pub fn cell_size(&self) -> (f32, f32) {
        let width = |data: &[u8]| {
            let face = rustybuzz::Face::from_slice(data, 0).expect("font");
            let adv = face
                .glyph_hor_advance(face.glyph_index('m').unwrap_or_default())
                .unwrap_or_default() as f32;
            (adv * (self.font_px as f32 / face.height() as f32)) as u32
        };
        let mut w = width(self.regular);
        if let Some(b) = self.bold {
            w = w.min(width(b));
        }
        (w as f32, self.font_px as f32)
    }
}

/// The size one cell really has on screen. The text grid is whole cells (`surface / cell` rounded
/// down) but ratatui-wgpu stretches it over the whole surface, so with a window that isn't a
/// multiple of the cell size each cell is a little bigger than [`Config::cell_size`]. Anything the
/// shell places in pixels (the caret, overlay sprites, hit regions) must use this, or it drifts
/// from the text by a fraction of a row per row.
pub fn fit_cell(cell: (f32, f32), surface: (u32, u32)) -> (f32, f32) {
    let cols = (surface.0 as f32 / cell.0).floor().max(1.0);
    let rows = (surface.1 as f32 / cell.1).floor().max(1.0);
    (surface.0 as f32 / cols, surface.1 as f32 / rows)
}

/// Draw one frame of `app` and publish its overlay + hit regions.
/// Shells call this every redraw; tests call it with a `TestBackend`.
pub fn render_frame<A: App, B: Backend>(
    app: &mut A,
    term: &mut Terminal<B>,
    shared: &Shared,
    cell: (f32, f32),
    font: &[u8],
    t: f32,
) -> Result<(), B::Error> {
    let mut ov = Overlay::new(shared, cell, font);
    term.draw(|f| app.ui(f, &mut ov, t))?;
    // Opted-in apps get a caret over everything they drew, including their own overlay content.
    if let Some(cursor) = app.cursor() {
        cursor.paint(&mut ov, t);
    }
    ov.finish();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::Sprite;

    fn text(keys: &[KeyEvent]) -> String {
        keys.iter()
            .map(|k| match k.code {
                KeyCode::Char(c) => c,
                _ => '?',
            })
            .collect()
    }

    struct Editor {
        cursor: Option<Cursor>,
    }

    impl App for Editor {
        fn ui(&mut self, frame: &mut Frame, _ov: &mut Overlay, _t: f32) {
            let area = frame.area();
            frame.render_widget(ratatui::widgets::Block::new(), area);
        }

        fn cursor(&self) -> Option<Cursor> {
            self.cursor
        }
    }

    fn render_at(cursor: Option<Cursor>, t: f32) -> Vec<Sprite> {
        let shared = Shared::new();
        let mut term = Terminal::new(ratatui::backend::TestBackend::new(40, 10)).unwrap();
        let mut app = Editor { cursor };
        render_frame(&mut app, &mut term, &shared, (12.0, 20.0), &[0u8; 0], t).unwrap();
        shared.sprites()
    }

    #[test]
    fn an_app_without_a_cursor_gets_no_caret() {
        assert!(render_at(None, 0.0).is_empty());
    }

    #[test]
    fn an_opted_in_cursor_is_painted_in_its_cell_and_blinks() {
        let cursor = Cursor::at((3, 2)).width(2.0).color([0.5, 0.8, 1.0, 0.9]);
        let on = render_at(Some(cursor), 0.0);
        assert_eq!(on.len(), 1, "one caret sprite");
        let rect = on[0].rect;
        assert_eq!(rect[0], 3.0 * 12.0 + 1.0, "left edge of the cell");
        assert_eq!(rect[1], 2.0 * 20.0 + (20.0f32 * 0.14).floor());
        assert_eq!((rect[2], rect[3]), (2.0, 20.0 * 0.72));

        // Half way between blinks it dims instead of disappearing.
        let off = render_at(Some(cursor), 0.5);
        assert_eq!(off.len(), 1);
        assert!((off[0].tint[3] - 0.9 * 0.22).abs() < 1e-5, "dimmed alpha: {:?}", off[0].tint);
        assert!(on[0].tint[3] > off[0].tint[3]);

        // A steady cursor never dims.
        let steady = Cursor::at((3, 2)).steady().color([0.5, 0.8, 1.0, 0.9]);
        let a = render_at(Some(steady), 0.0);
        let b = render_at(Some(steady), 0.5);
        assert_eq!(a[0].tint, b[0].tint);
    }

    #[test]
    fn paste_keys_collapses_whitespace_and_filters() {
        let ok = |c: char| c.is_ascii_digit() || matches!(c, '-' | ',');
        assert_eq!(text(&paste_keys("5, 3 9\r\n12\t7", ok)), "5, 3 9 12 7");
        assert_eq!(text(&paste_keys("  \n 4   5 \n", ok)), "4 5", "ends trimmed");
        assert_eq!(text(&paste_keys("a1b2/?c", ok)), "12", "letters and shortcuts dropped");
        assert_eq!(text(&paste_keys("", ok)), "");
        assert_eq!(text(&paste_keys("abc", ok)), "");
    }
}

#[cfg(test)]
mod fit_tests {
    use super::fit_cell;

    #[test]
    fn cells_stretch_to_fill_the_surface() {
        // 1050 px / 17 = 61 rows (rounded down) -> each row is 1050/61 px, not 17
        let (w, h) = fit_cell((9.0, 17.0), (1920, 1050));
        assert!((h - 1050.0 / 61.0).abs() < 1e-4 && h > 17.0, "{h}");
        assert!((w * 213.0 - 1920.0).abs() < 1e-3, "{w}");
        // an exact multiple stays as it is
        assert_eq!(fit_cell((9.0, 17.0), (900, 170)), (9.0, 17.0));
    }
}
