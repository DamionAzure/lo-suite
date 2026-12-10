//! Windowing-agnostic pointer logic. A shell (winit desktop, Android touch,
//! web) feeds pixel positions in; the overlay's hit regions decide what was hit.

use crate::overlay::Shared;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiEvent {
    /// Pointer is over this region (or none). Only sent when it changes.
    Hover(Option<u32>),
    Press { id: u32, pos: (f32, f32) },
    /// Pointer moved while a region is held; keeps going outside the region.
    Drag { id: u32, pos: (f32, f32) },
    /// Pressed and released on the same region.
    Click(u32),
    /// Released somewhere else (or the press was cancelled).
    Release,
}

#[derive(Default)]
pub struct Pointer {
    pressed: Option<u32>,
    hover: Option<u32>,
}

impl Pointer {
    pub fn moved(&mut self, shared: &Shared, pos: (f32, f32)) -> Option<UiEvent> {
        if let Some(id) = self.pressed {
            return Some(UiEvent::Drag { id, pos });
        }
        let h = shared.hit_test(pos);
        (h != self.hover).then(|| {
            self.hover = h;
            UiEvent::Hover(h)
        })
    }

    pub fn down(&mut self, shared: &Shared, pos: (f32, f32)) -> Option<UiEvent> {
        let id = shared.hit_test(pos)?;
        self.pressed = Some(id);
        Some(UiEvent::Press { id, pos })
    }

    pub fn up(&mut self, shared: &Shared, pos: (f32, f32)) -> Option<UiEvent> {
        let id = self.pressed.take()?;
        Some(if shared.hit_test(pos) == Some(id) { UiEvent::Click(id) } else { UiEvent::Release })
    }

    /// Touch cancelled (e.g. system gesture took over).
    pub fn cancel(&mut self) -> Option<UiEvent> {
        self.pressed.take().map(|_| UiEvent::Release)
    }

    /// Pointer left the window / touch ended: clear hover.
    pub fn leave(&mut self) -> Option<UiEvent> {
        self.hover.take().map(|_| UiEvent::Hover(None))
    }
}

/// Pixel position -> Ratatui cell, for hit-testing normal widgets by `Rect`.
pub fn px_to_cell(pos: (f32, f32), cell: (f32, f32)) -> (u16, u16) {
    ((pos.0 / cell.0).max(0.0) as u16, (pos.1 / cell.1).max(0.0) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::Overlay;
    use std::sync::Arc;

    fn setup() -> Arc<Shared> {
        let s = Shared::new();
        let mut ov = Overlay::new(&s, (12.0, 22.0), &[]);
        ov.hit(1, (10.0, 10.0), (50.0, 20.0)); // x 10..60
        ov.hit(2, (40.0, 10.0), (50.0, 20.0)); // x 40..90, on top
        ov.finish();
        s
    }

    #[test]
    fn topmost_region_wins() {
        let s = setup();
        assert_eq!(s.hit_test((20.0, 15.0)), Some(1));
        assert_eq!(s.hit_test((50.0, 15.0)), Some(2));
        assert_eq!(s.hit_test((200.0, 15.0)), None);
    }

    #[test]
    fn click_needs_press_and_release_on_same_region() {
        let s = setup();
        let mut p = Pointer::default();
        assert_eq!(p.down(&s, (20.0, 15.0)), Some(UiEvent::Press { id: 1, pos: (20.0, 15.0) }));
        assert_eq!(p.up(&s, (25.0, 15.0)), Some(UiEvent::Click(1)));
        p.down(&s, (20.0, 15.0));
        assert_eq!(p.up(&s, (80.0, 15.0)), Some(UiEvent::Release));
        assert_eq!(p.down(&s, (500.0, 500.0)), None);
    }

    #[test]
    fn drag_continues_outside_region_and_hover_only_on_change() {
        let s = setup();
        let mut p = Pointer::default();
        assert_eq!(p.moved(&s, (20.0, 15.0)), Some(UiEvent::Hover(Some(1))));
        assert_eq!(p.moved(&s, (21.0, 15.0)), None);
        p.down(&s, (20.0, 15.0));
        assert_eq!(p.moved(&s, (400.0, 400.0)), Some(UiEvent::Drag { id: 1, pos: (400.0, 400.0) }));
        p.up(&s, (400.0, 400.0));
        assert_eq!(p.leave(), Some(UiEvent::Hover(None)));
    }

    #[test]
    fn pixel_to_cell() {
        assert_eq!(px_to_cell((25.0, 45.0), (12.0, 22.0)), (2, 2));
        assert_eq!(px_to_cell((-5.0, 0.0), (12.0, 22.0)), (0, 0));
    }
}
