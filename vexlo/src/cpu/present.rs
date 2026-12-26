//! Putting a [`Canvas`] on a window, through `softbuffer` (no graphics card API involved).

use std::{num::NonZeroU32, sync::Arc, time::Instant};

use winit::{
    raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
    window::Window,
};

use super::Canvas;

/// Can a CPU-drawn window be see-through here? On X11, where a transparent window has 32 bits per pixel and the
/// alpha we write is kept (a compositor does the blending), and on Windows, as a borderless layered window. macOS
/// and Wayland show it opaque.
pub fn can_be_transparent(window: &Window) -> bool {
    match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => true,
        Ok(RawWindowHandle::Win32(_)) => cfg!(windows) && !window.is_decorated(),
        _ => false,
    }
}

/// How pixels get to the window.
enum Target {
    Buffer(softbuffer::Surface<Arc<Window>, Arc<Window>>),
    #[cfg(windows)]
    Layered(super::layered::Layered),
}

pub struct Presenter {
    window: Arc<Window>,
    target: Target,
    /// What is on screen, so an unchanged frame costs no copy.
    shown: Vec<u32>,
    shown_at: Instant,
}

impl Presenter {
    /// `see_through` asks for the alpha in the picture to be kept (see [`can_be_transparent`]).
    pub fn new(window: Arc<Window>, see_through: bool) -> Result<Presenter, String> {
        #[cfg(windows)]
        if see_through {
            if let Ok(RawWindowHandle::Win32(h)) = window.window_handle().map(|h| h.as_raw()) {
                let layered = super::layered::Layered::new(h.hwnd.get());
                layered.ensure();
                return Ok(Presenter {
                    window,
                    target: Target::Layered(layered),
                    shown: Vec::new(),
                    shown_at: Instant::now(),
                });
            }
        }
        #[cfg(not(windows))]
        let _ = see_through;
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        Ok(Presenter { window, target: Target::Buffer(surface), shown: Vec::new(), shown_at: Instant::now() })
    }

    /// Forget what is on screen, so the next frame is copied whatever it holds.
    pub fn invalidate(&mut self) {
        self.shown.clear();
    }

    /// Whether frames must be drawn without waiting for the system to ask (a layered window is never asked).
    pub fn is_layered(&self) -> bool {
        #[cfg(windows)]
        if matches!(self.target, Target::Layered(_)) {
            return true;
        }
        false
    }

    pub fn present(&mut self, canvas: &Canvas) -> Result<(), String> {
        #[cfg(windows)]
        if let Target::Layered(l) = &self.target {
            if l.ensure() {
                self.shown.clear();
            }
        }
        // once a second copy anyway: some systems lose the contents when a window is covered
        if self.shown == canvas.pixels && self.shown_at.elapsed().as_secs() < 1 {
            return Ok(());
        }
        let (Some(w), Some(h)) = (NonZeroU32::new(canvas.width()), NonZeroU32::new(canvas.height())) else {
            return Ok(());
        };
        match &mut self.target {
            Target::Buffer(surface) => {
                surface.resize(w, h).map_err(|e| e.to_string())?;
                let mut buffer = surface.buffer_mut().map_err(|e| e.to_string())?;
                if buffer.len() != canvas.pixels.len() {
                    return Err(format!(
                        "the window buffer has {} pixels, the picture {}",
                        buffer.len(),
                        canvas.pixels.len()
                    ));
                }
                buffer.copy_from_slice(&canvas.pixels);
                self.window.pre_present_notify();
                buffer.present().map_err(|e| e.to_string())?;
            }
            #[cfg(windows)]
            Target::Layered(l) => l.show(w.get(), h.get(), &canvas.pixels)?,
        }
        self.shown.clone_from(&canvas.pixels);
        self.shown_at = Instant::now();
        Ok(())
    }
}
