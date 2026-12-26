//! Desktop shell: one winit window running any `App`.
//!
//! It draws with the graphics card, or entirely on the CPU (see [`crate::cpu`]). Which one is chosen by
//! [`Render`]: by default the `VEXLO_RENDER` environment variable (`auto`, `gpu` or `cpu`), where `auto` means
//! the graphics card, falling back to the CPU if there is none that works.

use std::{num::NonZeroU32, sync::Arc, time::Instant};

use ratatui::{
    Terminal,
    backend::TestBackend,
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MediaKeyCode},
};
use ratatui_wgpu::{Builder, Dimensions, Font, WgpuBackend};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, ElementState, Force, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{Key, ModifiersState, NamedKey},
    dpi::{PhysicalPosition, PhysicalSize},
    window::{CursorGrabMode, Window, WindowAttributes, WindowId, WindowLevel},
};

use crate::{
    app::{App, Config, WindowCommand, WindowInfo, render_frame},
    cpu::{CpuRenderer, Look, present},
    input::{Button, Input, Mods, Pointer, TouchKind, Tracker, UiEvent},
    overlay::{OverlayProcessor, Shared},
};

type Term = Terminal<WgpuBackend<'static, 'static, OverlayProcessor>>;

/// What draws the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Render {
    /// The graphics card, or the CPU if the graphics card cannot be used.
    #[default]
    Auto,
    /// The graphics card only.
    Gpu,
    /// The CPU only: no graphics API is touched.
    Cpu,
}

impl Render {
    pub fn parse(s: &str) -> Option<Render> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Some(Render::Auto),
            "gpu" => Some(Render::Gpu),
            "cpu" | "software" => Some(Render::Cpu),
            _ => None,
        }
    }

    /// What `VEXLO_RENDER` asks for (`Auto` if unset; a note on stderr if it is something else).
    pub fn from_env() -> Render {
        let v = std::env::var("VEXLO_RENDER").unwrap_or_default();
        Render::parse(&v).unwrap_or_else(|| {
            eprintln!("vexlo: VEXLO_RENDER='{v}' is not auto, gpu or cpu; using auto");
            Render::Auto
        })
    }
}

/// How often a CPU-drawn window is redrawn when nothing happens.
const CPU_FRAME: std::time::Duration = std::time::Duration::from_millis(33);

struct CpuScreen {
    term: Terminal<TestBackend>,
    renderer: CpuRenderer,
    presenter: present::Presenter,
    transparent: bool,
}

enum Screen {
    Gpu(Box<Term>),
    Cpu(Box<CpuScreen>),
}

struct Shell<A: App> {
    cfg: Config,
    app: A,
    window: Option<Arc<Window>>,
    screen: Option<Screen>,
    render: Render,
    /// When a CPU-drawn window is next due.
    next_frame: Instant,
    start: Instant,
    last: Instant,
    shared: Arc<Shared>,
    cell: (f32, f32),
    pointer: Pointer,
    tracker: Tracker,
    /// Are input methods switched on?
    ime: bool,
    /// Last cursor position in pixels.
    cursor: (f32, f32),
    mods: ModifiersState,
    /// The title last given to the window.
    title: String,
    /// Is the mouse currently captured (grabbed and hidden)?
    captured: bool,
    tray: Option<crate::tray::Tray>,
    watcher: Option<crate::desktop::Watcher>,
    activity: crate::desktop::Activity,
    last_watch: Instant,
    visible: bool,
}

impl<A: App> Shell<A> {
    fn dispatch(&mut self, ev: Option<UiEvent>) {
        if let Some(ev) = ev {
            self.app.event(ev);
        }
        self.flush_app_requests();
    }

    /// Tell the app about one thing on the full input stream.
    fn input(&mut self, input: Input) {
        self.app.input(&input);
        self.flush_app_requests();
    }

    /// Switch input methods on or off to match what the app wants.
    fn sync_ime(&mut self) {
        let want = self.app.wants_text_input();
        if want == self.ime {
            return;
        }
        if let Some(w) = &self.window {
            w.set_ime_allowed(want);
            self.ime = want;
        }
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
        for c in self.app.window_commands() {
            let Some(w) = &self.window else { break };
            match c {
                WindowCommand::Drag => {
                    let _ = w.drag_window();
                }
                WindowCommand::MoveTo(x, y) => w.set_outer_position(PhysicalPosition::new(x, y)),
                WindowCommand::Resize(x, y) => {
                    let _ = w.request_inner_size(PhysicalSize::new(x.max(1), y.max(1)));
                }
                WindowCommand::ClickThrough(on) => {
                    let _ = w.set_cursor_hittest(!on);
                }
                WindowCommand::AlwaysOnTop(on) => w.set_window_level(if on { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }),
                WindowCommand::Visible(on) => {
                    w.set_visible(on);
                    self.visible = on;
                    if on {
                        w.request_redraw();
                    }
                }
            }
        }
        if let (Some(t), Some(w)) = (self.app.title(), &self.window) {
            if t != self.title {
                w.set_title(&t);
                self.title = t;
            }
        }
    }
}

impl<A: App> Shell<A> {
    /// Ask the system what the user is doing (a few times a second) and let the app know; handle tray choices.
    fn watch(&mut self, dt: f32) {
        if let Some(t) = self.tray.as_mut() {
            for id in t.poll() {
                self.app.tray_selected(id);
            }
            self.flush_app_requests();
        }
        if let Some(w) = self.watcher.as_mut() {
            if self.last_watch.elapsed() >= crate::desktop::POLL_EVERY {
                let waited = self.last_watch.elapsed().as_secs_f32().max(dt);
                self.last_watch = Instant::now();
                self.activity.update(waited, w.poll());
                self.app.desktop(&self.activity);
                self.flush_app_requests();
            }
        }
    }
}

/// Whole cells that fit a window, at least one each way.
fn grid_size(cell: (f32, f32), size: (u32, u32)) -> (u16, u16) {
    let fit = |px: u32, cell: f32| ((px as f32 / cell.max(1.0)) as u32).clamp(1, 1000) as u16;
    (fit(size.0, cell.0), fit(size.1, cell.1))
}

/// Whether this window should be made see-through the Windows way: drawn on the CPU into a layered window. The
/// graphics card's own see-through mode cannot be relied on there, so only `Render::Gpu` insists on it.
fn wants_layered(windows: bool, render: Render, transparent: bool, decorations: bool) -> bool {
    windows && transparent && !decorations && render != Render::Gpu
}

/// Ask the system to keep this window out of the taskbar, where there is a way.
fn skip_taskbar(attrs: WindowAttributes, skip: bool) -> WindowAttributes {
    if !skip {
        return attrs;
    }
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        return attrs.with_skip_taskbar(true);
    }
    #[cfg(target_os = "linux")]
    {
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};
        return attrs.with_x11_window_type(vec![WindowType::Utility]);
    }
    #[allow(unreachable_code)]
    attrs
}

impl<A: App> ApplicationHandler for Shell<A> {
    /// A hidden window gets no redraws, so keep the loop awake enough to hear the tray menu.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if !self.visible {
            self.watch(0.1);
            event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(Instant::now() + std::time::Duration::from_millis(100)));
        } else if matches!(self.screen, Some(Screen::Cpu(_))) {
            // pace the CPU renderer instead of redrawing as fast as it can
            if matches!(&self.screen, Some(Screen::Cpu(c)) if c.presenter.is_layered()) {
                // Windows never asks a layered window to redraw: draw it from here
                if Instant::now() >= self.next_frame {
                    self.frame(event_loop);
                    self.sync_mouse();
                }
                event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(self.next_frame));
            } else if Instant::now() >= self.next_frame {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            } else {
                event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(self.next_frame));
            }
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let style = self.app.window_style();
        let mut attrs = WindowAttributes::default()
            .with_title(self.cfg.title)
            // a layered window brings its own alpha; winit's transparency is for swapchains
            .with_transparent(style.transparent && !wants_layered(cfg!(windows), self.render, style.transparent, style.decorations))
            .with_decorations(style.decorations)
            .with_resizable(style.resizable)
            .with_window_level(if style.always_on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal });
        if let Some((w, h)) = style.size {
            attrs = attrs.with_inner_size(PhysicalSize::new(w, h));
        }
        if let Some((x, y)) = style.position {
            attrs = attrs.with_position(PhysicalPosition::new(x, y));
        }
        attrs = skip_taskbar(attrs, style.skip_taskbar);
        let window = Arc::new(event_loop.create_window(attrs).expect("create window"));
        if self.app.wants_desktop() {
            self.watcher = Some(crate::desktop::Watcher::new());
        }
        if let Some(mut spec) = self.app.tray() {
            if spec.icon.is_none() {
                spec.icon = Some((crate::tray::dot_icon(32, [230, 140, 100]), 32, 32));
            }
            match crate::tray::start(&spec) {
                Ok(t) => self.tray = Some(t),
                Err(e) => eprintln!("vexlo: no tray icon: {e}"),
            }
        }
        let screen = self.open_screen(window.clone(), style.transparent);
        self.screen = Some(screen);
        window.request_redraw();
        self.window = Some(window);
        self.next_frame = Instant::now();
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
        self.sync_ime();
    }
}

impl<A: App> Shell<A> {
    fn open_screen(&self, window: Arc<Window>, transparent: bool) -> Screen {
        let layered = wants_layered(cfg!(windows), self.render, transparent, window.is_decorated());
        if self.render != Render::Cpu && !layered {
            match self.open_gpu(window.clone(), transparent) {
                Ok(t) => return Screen::Gpu(Box::new(t)),
                Err(e) if self.render == Render::Gpu => panic!("vexlo: the graphics card could not be used: {e}"),
                Err(e) => eprintln!("vexlo: the graphics card could not be used ({e}); drawing on the CPU instead"),
            }
        }
        let see_through = transparent && present::can_be_transparent(&window);
        if transparent && !see_through {
            eprintln!("vexlo: CPU drawing cannot make a see-through window on this system; the window will be opaque");
        }
        let s = window.inner_size();
        let (cols, rows) = grid_size(self.cell, (s.width, s.height));
        Screen::Cpu(Box::new(CpuScreen {
            term: Terminal::new(TestBackend::new(cols, rows)).expect("create terminal"),
            renderer: CpuRenderer::new(self.cfg.regular, self.cfg.bold),
            presenter: present::Presenter::new(window, see_through).expect("vexlo: could not draw to this window"),
            transparent: see_through,
        }))
    }

    fn open_gpu(&self, window: Arc<Window>, transparent: bool) -> Result<Term, String> {
        let size = window.inner_size();
        let mut builder = Builder::<OverlayProcessor>::from_font_and_user_data(Font::new(self.cfg.regular).ok_or("bad regular font")?, self.shared.clone());
        if let Some(bold) = self.cfg.bold {
            // Bold text is drawn with a different font family.
            builder = builder.with_bold_fonts([Font::new(bold).ok_or("bad bold font")?]);
        }
        builder = builder
            .with_font_size_px(self.cfg.font_px)
            .with_bg_color(self.cfg.bg)
            .with_fg_color(self.cfg.fg)
            .with_width_and_height(Dimensions { width: NonZeroU32::new(size.width.max(1)).unwrap(), height: NonZeroU32::new(size.height.max(1)).unwrap() });
        let backend = if transparent {
            pollster::block_on(build_transparent(builder, window))?
        } else {
            pollster::block_on(builder.build_with_target(window)).map_err(|e| e.to_string())?
        };
        Terminal::new(backend).map_err(|e| e.to_string())
    }

    /// One frame: tell the app where its window is, let time pass, draw.
    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f32();
        self.last = now;
        self.watch(dt);
        if let Some(w) = &self.window {
            let (screen_pos, screen_size) = match w.current_monitor() {
                Some(m) => ((m.position().x, m.position().y), Some((m.size().width, m.size().height))),
                None => ((0, 0), None),
            };
            let s = w.inner_size();
            self.app.window_info(WindowInfo { pos: w.outer_position().ok().map(|p| (p.x, p.y)), size: (s.width, s.height), screen_pos, screen_size });
        }
        if let Some(held) = self.tracker.poll(&self.shared, now) {
            self.input(held);
        }
        self.app.tick(dt);
        let t = self.start.elapsed().as_secs_f32();
        if let (Some(screen), Some(w)) = (self.screen.as_mut(), &self.window) {
            // the grid is stretched over the window: place overlays on the stretched cells
            let s = w.inner_size();
            let cell = crate::app::fit_cell(self.cell, (s.width, s.height));
            match screen {
                Screen::Gpu(term) => render_frame(&mut self.app, term, &self.shared, cell, self.cfg.regular, t).expect("draw"),
                Screen::Cpu(c) => {
                    render_frame(&mut self.app, &mut c.term, &self.shared, cell, self.cfg.regular, t).expect("draw");
                    let look = Look { bg: self.cfg.bg, fg: self.cfg.fg, transparent: c.transparent };
                    let canvas = c.renderer.render(c.term.backend().buffer(), &self.shared, (s.width, s.height), look, t);
                    if let Err(e) = c.presenter.present(canvas) {
                        eprintln!("vexlo: could not show the frame: {e}");
                    }
                }
            }
        }
        self.flush_app_requests();
        if self.app.should_quit() {
            event_loop.exit();
            return;
        }
        // Continuous redraw (an `animating()` hook would save battery later). The CPU renderer is
        // paced by `about_to_wait` instead.
        if matches!(self.screen, Some(Screen::Cpu(_))) {
            self.next_frame = now + CPU_FRAME;
        } else if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn window_event_inner(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                match self.screen.as_mut() {
                    Some(Screen::Gpu(t)) => t.backend_mut().resize(size.width.max(1), size.height.max(1)),
                    Some(Screen::Cpu(c)) => {
                        let (cols, rows) = grid_size(self.cell, (size.width, size.height));
                        c.term.backend_mut().resize(cols, rows);
                        c.presenter.invalidate();
                    }
                    None => {}
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                self.mods = m.state();
                if let Some(changed) = self.tracker.modifiers(mods_of(self.mods)) {
                    self.input(changed);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                let ev = self.pointer.moved(&self.shared, self.cursor);
                self.dispatch(ev);
                self.app.pointer_moved(Some(self.cursor));
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // A wheel notch is three text rows; trackpads report pixels directly. Down = positive.
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (0.0 - x * 3.0 * self.cell.1, 0.0 - y * 3.0 * self.cell.1),
                    MouseScrollDelta::PixelDelta(p) => (0.0 - p.x as f32, 0.0 - p.y as f32),
                };
                let scroll = self.tracker.scroll(&self.shared, dx, dy, self.cursor);
                self.app.wheel(dy);
                self.input(scroll);
            }
            WindowEvent::CursorLeft { .. } => {
                let ev = self.pointer.leave();
                self.dispatch(ev);
                self.app.pointer_moved(None);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = button_of(button);
                // `input` hears every button; `event` hears the left one, between the release and the click
                let (first, click) = match state {
                    ElementState::Pressed => (self.tracker.button_down(&self.shared, button, self.cursor, Instant::now()), None),
                    ElementState::Released => self.tracker.button_up(&self.shared, button, self.cursor),
                };
                self.input(first);
                if button == Button::Left {
                    let ev = match state {
                        ElementState::Pressed => self.pointer.down(&self.shared, self.cursor),
                        ElementState::Released => self.pointer.up(&self.shared, self.cursor),
                    };
                    self.dispatch(ev);
                }
                if let Some(click) = click {
                    self.input(click);
                }
            }
            // `event` treats a finger as the pointer; `input` hears every finger.
            WindowEvent::Touch(touch) => {
                let pos = (touch.location.x as f32, touch.location.y as f32);
                let (kind, ev) = match touch.phase {
                    TouchPhase::Started => (TouchKind::Started, self.pointer.down(&self.shared, pos)),
                    TouchPhase::Moved => (TouchKind::Moved, self.pointer.moved(&self.shared, pos)),
                    TouchPhase::Ended => (TouchKind::Ended, self.pointer.up(&self.shared, pos)),
                    TouchPhase::Cancelled => (TouchKind::Cancelled, self.pointer.cancel()),
                };
                let force = touch.force.map(|f| match f {
                    Force::Normalized(v) => v as f32,
                    calibrated => calibrated.normalized() as f32,
                });
                let finger = self.tracker.touch(touch.id, kind, pos, force, Instant::now());
                self.input(finger);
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
                } else {
                    if let Some(key) = map_key(&event.logical_key, self.mods) {
                        self.app.key(key);
                        self.flush_app_requests();
                    }
                    if let Some(text) = event.text.as_ref().filter(|t| is_typing(t, self.mods)) {
                        self.input(Input::Text(text.to_string()));
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(key) = map_key(&event.logical_key, self.mods) {
                    self.app.key_up(key);
                }
            }
            WindowEvent::Ime(Ime::Commit(text)) => self.input(Input::Text(text)),
            WindowEvent::HoveredFile(path) => self.input(Input::FileHover(path)),
            WindowEvent::HoveredFileCancelled => self.input(Input::FileHoverEnd),
            WindowEvent::DroppedFile(path) => self.input(Input::FileDrop(path)),
            WindowEvent::PinchGesture { delta, .. } if delta.is_finite() => self.input(Input::Pinch(delta as f32)),
            WindowEvent::RotationGesture { delta, .. } if delta.is_finite() => self.input(Input::Rotate(delta)),
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.tracker.reset();
                    self.app.focus_lost();
                }
                self.input(Input::Focus(focused));
            }
            WindowEvent::Occluded(false) => {
                if let Some(Screen::Cpu(c)) = self.screen.as_mut() {
                    c.presenter.invalidate();
                }
            }
            WindowEvent::RedrawRequested => self.frame(event_loop),
            _ => {}
        }
    }
}

/// Build the backend for a see-through window: ask the GPU which alpha modes the surface can do and use one that
/// blends with the desktop. Falls back to the ordinary (opaque) backend, with a note on stderr, if none does.
async fn build_transparent(builder: Builder<'static, OverlayProcessor>, window: Arc<Window>) -> Result<WgpuBackend<'static, 'static, OverlayProcessor>, String> {
    use ratatui_wgpu::wgpu::{self, CompositeAlphaMode};
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::default(), flags: wgpu::InstanceFlags::default(), ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let surface = instance.create_surface(window).map_err(|e| e.to_string())?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions { compatible_surface: Some(&surface), ..Default::default() })
        .await
        .map_err(|e| e.to_string())?;
    let modes = surface.get_capabilities(&adapter).alpha_modes;
    let pick = [CompositeAlphaMode::PreMultiplied, CompositeAlphaMode::PostMultiplied].into_iter().find(|m| modes.contains(m));
    let mut builder = builder.with_instance(instance);
    match pick {
        Some(mode) => builder = builder.with_alpha_mode(mode).with_transparent_background(true),
        None => eprintln!("vexlo: this graphics setup cannot make a see-through window (alpha modes: {modes:?}); the window will be opaque"),
    }
    builder.build_with_surface(surface).await.map_err(|e| e.to_string())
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

fn mods_of(m: ModifiersState) -> Mods {
    Mods { shift: m.shift_key(), ctrl: m.control_key(), alt: m.alt_key(), logo: m.super_key() }
}

fn button_of(b: MouseButton) -> Button {
    match b {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
        MouseButton::Back => Button::Back,
        MouseButton::Forward => Button::Forward,
        MouseButton::Other(n) => Button::Other(n),
    }
}

/// Is what a key press produced something typed (not Enter, Tab, Ctrl+C or a shortcut)?
fn is_typing(text: &str, mods: ModifiersState) -> bool {
    !mods.super_key() && !text.is_empty() && !text.chars().any(char::is_control)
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
            NamedKey::F13 => KeyCode::F(13),
            NamedKey::F14 => KeyCode::F(14),
            NamedKey::F15 => KeyCode::F(15),
            NamedKey::F16 => KeyCode::F(16),
            NamedKey::F17 => KeyCode::F(17),
            NamedKey::F18 => KeyCode::F(18),
            NamedKey::F19 => KeyCode::F(19),
            NamedKey::F20 => KeyCode::F(20),
            NamedKey::F21 => KeyCode::F(21),
            NamedKey::F22 => KeyCode::F(22),
            NamedKey::F23 => KeyCode::F(23),
            NamedKey::F24 => KeyCode::F(24),
            NamedKey::CapsLock => KeyCode::CapsLock,
            NamedKey::NumLock => KeyCode::NumLock,
            NamedKey::ScrollLock => KeyCode::ScrollLock,
            NamedKey::PrintScreen => KeyCode::PrintScreen,
            NamedKey::Pause => KeyCode::Pause,
            NamedKey::ContextMenu => KeyCode::Menu,
            NamedKey::MediaPlayPause => KeyCode::Media(MediaKeyCode::PlayPause),
            NamedKey::MediaPlay => KeyCode::Media(MediaKeyCode::Play),
            NamedKey::MediaPause => KeyCode::Media(MediaKeyCode::Pause),
            NamedKey::MediaStop => KeyCode::Media(MediaKeyCode::Stop),
            NamedKey::MediaTrackNext => KeyCode::Media(MediaKeyCode::TrackNext),
            NamedKey::MediaTrackPrevious => KeyCode::Media(MediaKeyCode::TrackPrevious),
            NamedKey::MediaFastForward => KeyCode::Media(MediaKeyCode::FastForward),
            NamedKey::MediaRewind => KeyCode::Media(MediaKeyCode::Rewind),
            NamedKey::MediaRecord => KeyCode::Media(MediaKeyCode::Record),
            NamedKey::AudioVolumeUp => KeyCode::Media(MediaKeyCode::RaiseVolume),
            NamedKey::AudioVolumeDown => KeyCode::Media(MediaKeyCode::LowerVolume),
            NamedKey::AudioVolumeMute => KeyCode::Media(MediaKeyCode::MuteVolume),
            _ => return None,
        },
        _ => return None,
    };
    Some(KeyEvent::new(code, m))
}

/// Open a window and run `app` until it asks to quit or the window closes. `VEXLO_RENDER` picks the renderer.
pub fn run<A: App>(cfg: Config, app: A) {
    run_with(cfg, app, Render::from_env());
}

/// [`run`] with the renderer chosen by the program.
pub fn run_with<A: App>(cfg: Config, app: A, render: Render) {
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    if app.window_style().skip_taskbar {
        // no Dock icon and no menu bar of its own
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
    let event_loop = builder.build().expect("event loop");
    let cell = cfg.cell_size();
    let mut shell = Shell {
        cfg,
        app,
        window: None,
        screen: None,
        render,
        next_frame: Instant::now(),
        start: Instant::now(),
        last: Instant::now(),
        shared: Shared::new(),
        cell,
        pointer: Pointer::default(),
        tracker: Tracker::default(),
        ime: false,
        cursor: (0.0, 0.0),
        mods: ModifiersState::default(),
        title: String::new(),
        captured: false,
        tray: None,
        watcher: None,
        activity: Default::default(),
        last_watch: Instant::now(),
        visible: true,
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
    fn see_through_borderless_windows_on_windows_are_layered_unless_the_graphics_card_is_insisted_on() {
        assert!(wants_layered(true, Render::Auto, true, false));
        assert!(wants_layered(true, Render::Cpu, true, false));
        assert!(!wants_layered(true, Render::Gpu, true, false));
        assert!(!wants_layered(true, Render::Auto, false, false), "an ordinary window uses the graphics card");
        assert!(!wants_layered(true, Render::Auto, true, true), "a window with a title bar cannot be layered this way");
        assert!(!wants_layered(false, Render::Auto, true, false), "other systems are as before");
    }

    #[test]
    fn the_extra_keys_reach_the_app() {
        let code = |k| map_key(&Key::Named(k), ModifiersState::empty()).map(|e| e.code);
        assert_eq!(code(NamedKey::F24), Some(KeyCode::F(24)));
        assert_eq!(code(NamedKey::ContextMenu), Some(KeyCode::Menu));
        assert_eq!(code(NamedKey::MediaPlayPause), Some(KeyCode::Media(MediaKeyCode::PlayPause)));
        assert_eq!(code(NamedKey::AudioVolumeUp), Some(KeyCode::Media(MediaKeyCode::RaiseVolume)));
        assert_eq!(code(NamedKey::Shift), None, "a modifier on its own is not a key press");
    }

    #[test]
    fn typed_text_is_not_control_characters() {
        let none = ModifiersState::empty();
        assert!(is_typing("é", none));
        assert!(is_typing("@", ModifiersState::CONTROL | ModifiersState::ALT), "AltGr on Windows");
        assert!(!is_typing("\r", none));
        assert!(!is_typing("\u{3}", ModifiersState::CONTROL));
        assert!(!is_typing("v", ModifiersState::SUPER));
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
