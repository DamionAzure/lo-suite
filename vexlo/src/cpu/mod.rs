//! CPU rendering: the whole window drawn without a graphics card.
//!
//! It takes the same two things the GPU renderer takes (the Ratatui cell buffer and the overlay's sprites,
//! including a queued 3D scene) and turns them into pixels in memory. Sprites use the same maths as the overlay
//! shader, so the two renderers look alike. Nothing here needs a window: tests and headless tools use it as it is,
//! and the desktop shell copies the result to the screen (see `present`).
//!
//! What differs from the GPU path: text is drawn one character at a time (no ligatures or complex-script
//! shaping), box-drawing and block characters are drawn as exact shapes, and 3D scenes are supersampled at most
//! 2x per axis.

mod canvas;
mod grid;
mod scene;
#[cfg(feature = "desktop")]
pub mod present;
#[cfg(all(feature = "desktop", windows))]
mod layered;

pub use canvas::Canvas;
pub use grid::Fonts;
pub use scene::render_scene;

use std::collections::HashMap;

use ratatui::{buffer::Buffer, style::Color};

use crate::overlay::Shared;

/// How the cell grid is coloured and placed.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// What `Color::Reset` means as a background and as a foreground.
    pub bg: Color,
    pub fg: Color,
    /// Cells with a `Reset` background are see-through (for companion windows).
    pub transparent: bool,
}

/// Draws frames. Keep one per window: it remembers glyphs and scene pictures.
pub struct CpuRenderer {
    fonts: Fonts,
    canvas: Canvas,
    /// Pictures of 3D scenes, by the sprite image they stand in for.
    scenes: HashMap<usize, crate::overlay::Image>,
}

impl CpuRenderer {
    /// `regular` (and `bold`, if the app has a separate one) are font files.
    pub fn new(regular: &'static [u8], bold: Option<&'static [u8]>) -> CpuRenderer {
        CpuRenderer { fonts: Fonts::new(regular, bold), canvas: Canvas::new(1, 1), scenes: HashMap::new() }
    }

    /// Draw one frame of `size` pixels: the cell buffer stretched over it, then the overlay. `cell` is the
    /// nominal cell size (before stretching) and `t` the time in seconds (for blinking text).
    pub fn render(&mut self, buffer: &Buffer, shared: &Shared, size: (u32, u32), look: Look, t: f32) -> &Canvas {
        let (w, h) = (size.0.max(1), size.1.max(1));
        if self.canvas.width() != w || self.canvas.height() != h {
            self.canvas = Canvas::new(w, h);
        }
        grid::draw(&mut self.canvas, &mut self.fonts, buffer, look, t);
        if let Some((image, frame)) = shared.take_scene_placed() {
            self.scenes.insert(image, render_scene(&frame));
        }
        let scenes = &self.scenes;
        let canvas = &mut self.canvas;
        shared.with_drawing(|sprites, images| {
            for s in sprites {
                if let Some(img) = scenes.get(&s.image).or_else(|| images.get(s.image)) {
                    canvas.sprite(s, img);
                }
            }
        });
        &self.canvas
    }
}

#[cfg(test)]
mod tests;
