//! Windowing-agnostic pointer logic. A shell (winit desktop, Android touch,
//! web) feeds pixel positions in; the overlay's hit regions decide what was hit.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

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

// ---------------------------------------------------------------------------------------------------------------
// Everything else: `UiEvent` above is the simple left-button (or single finger) story that most apps want. `Input`
// is the full one, delivered to `App::input`.
// ---------------------------------------------------------------------------------------------------------------

/// The modifier keys held down. `logo` is the Windows / Command / Super key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub logo: bool,
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Button {
    Left,
    Right,
    Middle,
    /// The "back" thumb button.
    Back,
    /// The "forward" thumb button.
    Forward,
    Other(u16),
}

/// One mouse button going down, coming up, or clicking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mouse {
    pub button: Button,
    pub pos: (f32, f32),
    /// The hit region under the pointer, if any.
    pub region: Option<u32>,
    pub mods: Mods,
    /// 1 for a single click, 2 for a double click, 3 for a triple click.
    pub clicks: u8,
}

/// Where a finger is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchKind {
    Started,
    Moved,
    Ended,
    Cancelled,
}

/// Every input the shell hears, for `App::input`. The left button, one finger, the wheel and the keyboard also
/// still arrive the old ways (`event`, `wheel`, `key`), so handle each thing in one place only.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Input {
    ButtonDown(Mouse),
    ButtonUp(Mouse),
    /// Pressed and released in the same place.
    ButtonClick(Mouse),
    /// The wheel or trackpad, both directions, in pixels (positive: scrolling right / down).
    Scroll { dx: f32, dy: f32, pos: (f32, f32), region: Option<u32>, mods: Mods },
    /// A modifier key went down or up.
    Modifiers(Mods),
    /// The characters typed, after dead keys and input methods (no control characters). The same key press also
    /// reaches `key`, so take typing from one or the other.
    Text(String),
    /// A file is being dragged over the window (one event per file).
    FileHover(PathBuf),
    /// The drag left without dropping.
    FileHoverEnd,
    /// A file or folder was dropped on the window (one event per item). Not on Wayland.
    FileDrop(PathBuf),
    /// Every finger on a touch screen. `force` is 0..1 where the screen measures it.
    Touch { finger: u64, phase: TouchKind, pos: (f32, f32), force: Option<f32> },
    /// A finger held still for half a second: the touch screen's right click.
    LongPress { pos: (f32, f32), region: Option<u32> },
    /// The window gained or lost the keyboard.
    Focus(bool),
    /// Two-finger pinch on a trackpad (macOS): positive grows.
    Pinch(f32),
    /// Two-finger rotate on a trackpad (macOS), in degrees.
    Rotate(f32),
}

/// A second click this soon, and this close, makes a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
const DOUBLE_CLICK_PX: f32 = 6.0;
/// A finger must hold this long, moving no further than this, to count as a long press.
const LONG_PRESS: Duration = Duration::from_millis(500);
const STILL_PX: f32 = 12.0;

fn near(a: (f32, f32), b: (f32, f32), px: f32) -> bool {
    (a.0 - b.0).abs() <= px && (a.1 - b.1).abs() <= px
}

struct Held {
    button: Button,
    region: Option<u32>,
    pos: (f32, f32),
    clicks: u8,
}

struct Finger {
    id: u64,
    since: Instant,
    pos: (f32, f32),
    /// Could still turn out to be a long press.
    still: bool,
}

/// Turns raw button and finger events into [`Input`]: which region, how many clicks, long presses.
/// Windowing-agnostic, like [`Pointer`].
#[derive(Default)]
pub struct Tracker {
    mods: Mods,
    held: Vec<Held>,
    last_press: Option<(Button, Instant, (f32, f32), u8)>,
    fingers: Vec<Finger>,
}

impl Tracker {
    pub fn mods(&self) -> Mods {
        self.mods
    }

    pub fn modifiers(&mut self, mods: Mods) -> Option<Input> {
        (mods != self.mods).then(|| {
            self.mods = mods;
            Input::Modifiers(mods)
        })
    }

    pub fn button_down(&mut self, shared: &Shared, button: Button, pos: (f32, f32), now: Instant) -> Input {
        let clicks = match self.last_press {
            Some((b, at, p, n)) if b == button && now.saturating_duration_since(at) <= DOUBLE_CLICK && near(p, pos, DOUBLE_CLICK_PX) => n % 3 + 1,
            _ => 1,
        };
        self.last_press = Some((button, now, pos, clicks));
        let region = shared.hit_test(pos);
        self.held.retain(|h| h.button != button);
        self.held.push(Held { button, region, pos, clicks });
        Input::ButtonDown(Mouse { button, pos, region, mods: self.mods, clicks })
    }

    /// The release, and the click if it was one.
    pub fn button_up(&mut self, shared: &Shared, button: Button, pos: (f32, f32)) -> (Input, Option<Input>) {
        let held = self.held.iter().position(|h| h.button == button).map(|i| self.held.remove(i));
        let region = shared.hit_test(pos);
        let mut mouse = Mouse { button, pos, region, mods: self.mods, clicks: 1 };
        let mut click = false;
        if let Some(h) = held {
            mouse.clicks = h.clicks;
            // on a region, anywhere inside it; on bare window, without wandering off
            click = h.region == region && (region.is_some() || near(h.pos, pos, STILL_PX));
            if !click {
                self.last_press = None;
            }
        }
        (Input::ButtonUp(mouse), click.then_some(Input::ButtonClick(mouse)))
    }

    pub fn scroll(&self, shared: &Shared, dx: f32, dy: f32, pos: (f32, f32)) -> Input {
        Input::Scroll { dx, dy, pos, region: shared.hit_test(pos), mods: self.mods }
    }

    pub fn touch(&mut self, id: u64, phase: TouchKind, pos: (f32, f32), force: Option<f32>, now: Instant) -> Input {
        match phase {
            TouchKind::Started => {
                self.fingers.retain(|f| f.id != id);
                // a second finger makes it a gesture, not a press
                let alone = self.fingers.is_empty();
                self.fingers.iter_mut().for_each(|f| f.still = false);
                self.fingers.push(Finger { id, since: now, pos, still: alone });
            }
            TouchKind::Moved => {
                if let Some(f) = self.fingers.iter_mut().find(|f| f.id == id) {
                    f.still &= near(f.pos, pos, STILL_PX);
                }
            }
            TouchKind::Ended | TouchKind::Cancelled => self.fingers.retain(|f| f.id != id),
        }
        Input::Touch { finger: id, phase, pos, force }
    }

    /// Call every frame: a long press is something that happens by nothing happening.
    pub fn poll(&mut self, shared: &Shared, now: Instant) -> Option<Input> {
        let f = self.fingers.iter_mut().find(|f| f.still && now.saturating_duration_since(f.since) >= LONG_PRESS)?;
        f.still = false;
        Some(Input::LongPress { pos: f.pos, region: shared.hit_test(f.pos) })
    }

    /// The window lost focus: releases will never arrive, so forget what is held.
    pub fn reset(&mut self) {
        self.held.clear();
        self.fingers.clear();
        self.last_press = None;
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
    fn right_button_reports_region_modifiers_and_click() {
        let s = setup();
        let mut t = Tracker::default();
        let ctrl = Mods { ctrl: true, ..Mods::default() };
        assert_eq!(t.modifiers(ctrl), Some(Input::Modifiers(ctrl)));
        assert_eq!(t.modifiers(ctrl), None, "only on change");
        let now = Instant::now();
        let want = Mouse { button: Button::Right, pos: (20.0, 15.0), region: Some(1), mods: ctrl, clicks: 1 };
        assert_eq!(t.button_down(&s, Button::Right, (20.0, 15.0), now), Input::ButtonDown(want));
        assert_eq!(t.button_up(&s, Button::Right, (20.0, 15.0)), (Input::ButtonUp(want), Some(Input::ButtonClick(want))));
    }

    #[test]
    fn releasing_elsewhere_is_not_a_click() {
        let s = setup();
        let mut t = Tracker::default();
        let now = Instant::now();
        t.button_down(&s, Button::Middle, (20.0, 15.0), now);
        assert_eq!(t.button_up(&s, Button::Middle, (80.0, 15.0)).1, None);
        t.button_down(&s, Button::Right, (300.0, 300.0), now);
        assert_eq!(t.button_up(&s, Button::Right, (340.0, 300.0)).1, None, "dragged across bare window");
        t.button_down(&s, Button::Right, (300.0, 300.0), now);
        assert!(t.button_up(&s, Button::Right, (303.0, 300.0)).1.is_some(), "a click on bare window counts");
        assert_eq!(t.button_up(&s, Button::Back, (20.0, 15.0)).1, None, "never pressed here");
    }

    #[test]
    fn double_and_triple_clicks() {
        let s = setup();
        let mut t = Tracker::default();
        let t0 = Instant::now();
        let press = |t: &mut Tracker, button, x, ms| match t.button_down(&s, button, (x, 15.0), t0 + Duration::from_millis(ms)) {
            Input::ButtonDown(m) => m.clicks,
            _ => unreachable!(),
        };
        assert_eq!(press(&mut t, Button::Left, 20.0, 0), 1);
        assert_eq!(press(&mut t, Button::Left, 22.0, 200), 2);
        assert_eq!(press(&mut t, Button::Left, 22.0, 400), 3);
        assert_eq!(press(&mut t, Button::Left, 22.0, 600), 1, "a fourth starts again");
        assert_eq!(press(&mut t, Button::Left, 22.0, 1200), 1, "too slow");
        assert_eq!(press(&mut t, Button::Right, 22.0, 1300), 1, "another button");
        assert_eq!(press(&mut t, Button::Right, 58.0, 1400), 1, "too far");
    }

    #[test]
    fn long_press_needs_one_still_finger() {
        let s = setup();
        let t0 = Instant::now();
        let later = t0 + Duration::from_millis(600);

        let mut t = Tracker::default();
        t.touch(7, TouchKind::Started, (20.0, 15.0), None, t0);
        assert_eq!(t.poll(&s, t0 + Duration::from_millis(100)), None);
        t.touch(7, TouchKind::Moved, (23.0, 15.0), None, t0);
        assert_eq!(t.poll(&s, later), Some(Input::LongPress { pos: (20.0, 15.0), region: Some(1) }));
        assert_eq!(t.poll(&s, later), None, "once");

        let mut moved = Tracker::default();
        moved.touch(1, TouchKind::Started, (20.0, 15.0), None, t0);
        moved.touch(1, TouchKind::Moved, (60.0, 15.0), None, t0);
        assert_eq!(moved.poll(&s, later), None);

        let mut two = Tracker::default();
        two.touch(1, TouchKind::Started, (20.0, 15.0), None, t0);
        two.touch(2, TouchKind::Started, (80.0, 15.0), None, t0);
        assert_eq!(two.poll(&s, later), None);

        let mut lifted = Tracker::default();
        lifted.touch(1, TouchKind::Started, (20.0, 15.0), None, t0);
        lifted.touch(1, TouchKind::Ended, (20.0, 15.0), None, t0);
        assert_eq!(lifted.poll(&s, later), None);
    }

    #[test]
    fn pixel_to_cell() {
        assert_eq!(px_to_cell((25.0, 45.0), (12.0, 22.0)), (2, 2));
        assert_eq!(px_to_cell((-5.0, 0.0), (12.0, 22.0)), (0, 0));
    }
}
