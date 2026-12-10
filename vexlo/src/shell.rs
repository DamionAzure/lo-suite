//! Desktop shell: one winit window running any `App` on the GPU backend.

use std::{num::NonZeroU32, sync::Arc, time::Instant};

use ratatui::{
    Terminal,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
};
use ratatui_wgpu::{Builder, Dimensions, Font, WgpuBackend};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{Key, ModifiersState, NamedKey},
    window::{CursorGrabMode, Window, WindowAttributes, WindowId},
};

use crate::{
    app::{App, Config, render_frame},
    input::{Pointer, UiEvent},
    overlay::{OverlayProcessor, Shared},
};

type Term = Terminal<WgpuBackend<'static, 'static, OverlayProcessor>>;

struct Shell<A: App> {
    cfg: Config,
    app: A,
    window: Option<Arc<Window>>,
    terminal: Option<Term>,
    start: Instant,
    last: Instant,
    shared: Arc<Shared>,
    cell: (f32, f32),
    pointer: Pointer,
    /// Last cursor position in pixels.
    cursor: (f32, f32),
    mods: ModifiersState,
    /// The title last given to the window.
    title: String,
    /// Is the mouse currently captured (grabbed and hidden)?
    captured: bool,
}

impl<A: App> Shell<A> {
    fn dispatch(&mut self, ev: Option<UiEvent>) {
        if let Some(ev) = ev {
            self.app.event(ev);
        }
        self.flush_app_requests();
    }

    /// Grab or release the mouse to match what the app wants.
    fn sync_mouse(&mut self) {
        let want = self.app.mouse_captured();
        if want == self.captured {
            return;
        }
        let Some(w) = &self.window else { return };
        if want {
            // Locked is best (raw, endless movement); some platforms only offer Confined.
            let ok = w.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| w.set_cursor_grab(CursorGrabMode::Confined)).is_ok();
            if !ok {
                return;
            }
            w.set_cursor_visible(false);
        } else {
            let _ = w.set_cursor_grab(CursorGrabMode::None);
            w.set_cursor_visible(true);
        }
        self.captured = want;
    }

    /// Things the app asked for: clipboard text and a new window title.
    fn flush_app_requests(&mut self) {
        if let Some(text) = self.app.take_copy() {
            set_clipboard_text(&text);
        }
        if let (Some(t), Some(w)) = (self.app.title(), &self.window) {
            if t != self.title {
                w.set_title(&t);
                self.title = t;
            }
        }
    }
}

impl<A: App> ApplicationHandler for Shell<A> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let window = Arc::new(
            event_loop
                .create_window(WindowAttributes::default().with_title(self.cfg.title))
                .expect("create window"),
        );
        let size = window.inner_size();

        let mut builder = Builder::<OverlayProcessor>::from_font_and_user_data(
            Font::new(self.cfg.regular).expect("regular font"),
            self.shared.clone(),
        );
        if let Some(bold) = self.cfg.bold {
            // Bold text is drawn with a different font family.
            builder = builder.with_bold_fonts([Font::new(bold).expect("bold font")]);
        }
        let backend = pollster::block_on(
            builder
                .with_font_size_px(self.cfg.font_px)
                .with_bg_color(self.cfg.bg)
                .with_fg_color(self.cfg.fg)
                .with_width_and_height(Dimensions {
                    width: NonZeroU32::new(size.width.max(1)).unwrap(),
                    height: NonZeroU32::new(size.height.max(1)).unwrap(),
                })
                .build_with_target(window.clone()),
        )
        .expect("build wgpu backend");

        self.terminal = Some(Terminal::new(backend).expect("create terminal"));
        window.request_redraw();
        self.window = Some(window);
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            if self.captured {
                self.app.mouse_delta(delta.0, delta.1);
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.window_event_inner(event_loop, id, event);
        self.sync_mouse();
    }
}

impl<A: App> Shell<A> {
    fn window_event_inner(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                if let Some(t) = self.terminal.as_mut() {
                    t.backend_mut().resize(size.width.max(1), size.height.max(1));
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                let ev = self.pointer.moved(&self.shared, self.cursor);
                self.dispatch(ev);
                self.app.pointer_moved(Some(self.cursor));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                use winit::event::MouseScrollDelta;
                // A wheel notch is three text rows; trackpads report pixels directly. Down = positive.
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.0 * self.cell.1,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32),
                };
                self.app.wheel(dy);
            }
            WindowEvent::CursorLeft { .. } => {
                let ev = self.pointer.leave();
                self.dispatch(ev);
                self.app.pointer_moved(None);
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let ev = match state {
                    ElementState::Pressed => self.pointer.down(&self.shared, self.cursor),
                    ElementState::Released => self.pointer.up(&self.shared, self.cursor),
                };
                self.dispatch(ev);
            }
            // Touch uses the same Pointer (single finger; multi-touch is ignored).
            WindowEvent::Touch(touch) => {
                let pos = (touch.location.x as f32, touch.location.y as f32);
                let ev = match touch.phase {
                    TouchPhase::Started => self.pointer.down(&self.shared, pos),
                    TouchPhase::Moved => self.pointer.moved(&self.shared, pos),
                    TouchPhase::Ended => self.pointer.up(&self.shared, pos),
                    TouchPhase::Cancelled => self.pointer.cancel(),
                };
                self.dispatch(ev);
                if matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    let ev = self.pointer.leave();
                    self.dispatch(ev);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                if is_paste_chord(&event.logical_key, self.mods) {
                    // (a held key repeats: paste once)
                    if !event.repeat {
                        if let Some(text) = clipboard_text() {
                            self.app.paste(&text);
                            self.flush_app_requests();
                        }
                    }
                } else if let Some(key) = map_key(&event.logical_key, self.mods) {
                    self.app.key(key);
                    self.flush_app_requests();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(key) = map_key(&event.logical_key, self.mods) {
                    self.app.key_up(key);
                }
            }
            WindowEvent::Focused(false) => self.app.focus_lost(),
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = now.duration_since(self.last).as_secs_f32();
                self.last = now;
                self.app.tick(dt);
                if let Some(term) = self.terminal.as_mut() {
                    let t = self.start.elapsed().as_secs_f32();
                    // the grid is stretched over the window: place overlays on the stretched cells
                    let cell = match &self.window {
                        Some(w) => {
                            let s = w.inner_size();
                            crate::app::fit_cell(self.cell, (s.width, s.height))
                        }
                        None => self.cell,
                    };
                    render_frame(&mut self.app, term, &self.shared, cell, self.cfg.regular, t)
                        .expect("draw");
                }
                self.flush_app_requests();
                if self.app.should_quit() {
                    event_loop.exit();
                    return;
                }
                // Continuous redraw (an `animating()` hook would save battery later).
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}

/// Ctrl+V, Cmd+V (and Ctrl+Shift+V) or Shift+Insert.
fn is_paste_chord(key: &Key, mods: ModifiersState) -> bool {
    match key {
        // some platforms report Ctrl+V as the control character itself
        Key::Character(s) => {
            (s.eq_ignore_ascii_case("v") && (mods.control_key() || mods.super_key())) || s.as_str() == "\u{16}"
        }
        Key::Named(NamedKey::Insert) => mods.shift_key(),
        _ => false,
    }
}

/// The clipboard's text, or None if it is empty, not text, or unavailable.
fn set_clipboard_text(text: &str) {
    if let Ok(mut c) = arboard::Clipboard::new() {
        let _ = c.set_text(text.to_string());
    }
}

/// The clipboard's text, or None if it is empty, not text, or unavailable.
fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// winit key -> the crossterm `KeyEvent` that terminal-style apps expect.
fn map_key(key: &Key, mods: ModifiersState) -> Option<KeyEvent> {
    let mut m = KeyModifiers::empty();
    if mods.shift_key() {
        m |= KeyModifiers::SHIFT;
    }
    if mods.control_key() {
        m |= KeyModifiers::CONTROL;
    }
    if mods.alt_key() {
        m |= KeyModifiers::ALT;
    }
    let code = match key {
        Key::Character(s) => KeyCode::Char(s.chars().next()?),
        Key::Named(n) => match n {
            NamedKey::Space => KeyCode::Char(' '),
            NamedKey::Enter => KeyCode::Enter,
            NamedKey::Escape => KeyCode::Esc,
            NamedKey::Tab if mods.shift_key() => KeyCode::BackTab,
            NamedKey::Tab => KeyCode::Tab,
            NamedKey::Backspace => KeyCode::Backspace,
            NamedKey::Delete => KeyCode::Delete,
            NamedKey::Insert => KeyCode::Insert,
            NamedKey::ArrowUp => KeyCode::Up,
            NamedKey::ArrowDown => KeyCode::Down,
            NamedKey::ArrowLeft => KeyCode::Left,
            NamedKey::ArrowRight => KeyCode::Right,
            NamedKey::PageUp => KeyCode::PageUp,
            NamedKey::PageDown => KeyCode::PageDown,
            NamedKey::Home => KeyCode::Home,
            NamedKey::End => KeyCode::End,
            NamedKey::F1 => KeyCode::F(1),
            NamedKey::F2 => KeyCode::F(2),
            NamedKey::F3 => KeyCode::F(3),
            NamedKey::F4 => KeyCode::F(4),
            NamedKey::F5 => KeyCode::F(5),
            NamedKey::F6 => KeyCode::F(6),
            NamedKey::F7 => KeyCode::F(7),
            NamedKey::F8 => KeyCode::F(8),
            NamedKey::F9 => KeyCode::F(9),
            NamedKey::F10 => KeyCode::F(10),
            NamedKey::F11 => KeyCode::F(11),
            NamedKey::F12 => KeyCode::F(12),
            _ => return None,
        },
        _ => return None,
    };
    Some(KeyEvent::new(code, m))
}

/// Open a window and run `app` until it asks to quit or the window closes.
pub fn run<A: App>(cfg: Config, app: A) {
    let event_loop = EventLoop::new().expect("event loop");
    let cell = cfg.cell_size();
    let mut shell = Shell {
        cfg,
        app,
        window: None,
        terminal: None,
        start: Instant::now(),
        last: Instant::now(),
        shared: Shared::new(),
        cell,
        pointer: Pointer::default(),
        cursor: (0.0, 0.0),
        mods: ModifiersState::default(),
        title: String::new(),
        captured: false,
    };
    event_loop.run_app(&mut shell).expect("run app");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(s: &str) -> Key {
        Key::Character(s.into())
    }

    #[test]
    fn paste_chords() {
        assert!(is_paste_chord(&ch("v"), ModifiersState::CONTROL));
        assert!(is_paste_chord(&ch("V"), ModifiersState::CONTROL | ModifiersState::SHIFT));
        assert!(is_paste_chord(&ch("v"), ModifiersState::SUPER), "Cmd+V on macOS");
        assert!(is_paste_chord(&Key::Named(NamedKey::Insert), ModifiersState::SHIFT));
        assert!(is_paste_chord(&ch("\u{16}"), ModifiersState::CONTROL));
        // plain keys are not paste
        assert!(!is_paste_chord(&ch("v"), ModifiersState::empty()), "plain v is the View key");
        assert!(!is_paste_chord(&Key::Named(NamedKey::Insert), ModifiersState::empty()));
        assert!(!is_paste_chord(&ch("c"), ModifiersState::CONTROL));
    }
}
