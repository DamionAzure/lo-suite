//! Putting a [`Canvas`] on a window, through `softbuffer` (no graphics card API involved).

use std::{num::NonZeroU32, sync::Arc, time::Instant};

use winit::{
    raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
    window::Window,
};

use super::Canvas;

/// Can a CPU-drawn window be see-through here? Only on X11, where a transparent window has 32 bits per pixel and
/// the alpha we write is kept (a compositor does the blending). Windows, macOS and Wayland show it opaque.
pub fn can_be_transparent(window: &Window) -> bool {
    matches!(window.window_handle().map(|h| h.as_raw()), Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)))
}

pub struct Presenter {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    /// What is on screen, so an unchanged frame costs no copy.
    shown: Vec<u32>,
    shown_at: Instant,
}

impl Presenter {
    pub fn new(window: Arc<Window>) -> Result<Presenter, String> {
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        Ok(Presenter { window, surface, shown: Vec::new(), shown_at: Instant::now() })
    }

    /// Forget what is on screen, so the next frame is copied whatever it holds.
    pub fn invalidate(&mut self) {
        self.shown.clear();
    }

    pub fn present(&mut self, canvas: &Canvas) -> Result<(), String> {
        // once a second copy anyway: some systems lose the contents when a window is covered
        if self.shown == canvas.pixels && self.shown_at.elapsed().as_secs() < 1 {
            return Ok(());
        }
        let (Some(w), Some(h)) = (NonZeroU32::new(canvas.width()), NonZeroU32::new(canvas.height())) else { return Ok(()) };
        self.surface.resize(w, h).map_err(|e| e.to_string())?;
        let mut buffer = self.surface.buffer_mut().map_err(|e| e.to_string())?;
        if buffer.len() != canvas.pixels.len() {
            return Err(format!("the window buffer has {} pixels, the picture {}", buffer.len(), canvas.pixels.len()));
        }
        buffer.copy_from_slice(&canvas.pixels);
        self.window.pre_present_notify();
        buffer.present().map_err(|e| e.to_string())?;
        self.shown.clone_from(&canvas.pixels);
        self.shown_at = Instant::now();
        Ok(())
    }
}
