/// What the player is asking for this frame. Backends (terminal, tests, …) fill this in;
/// the game logic never sees raw key events.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub forward: bool,
    pub back: bool,
    pub strafe_left: bool,
    pub strafe_right: bool,
    pub turn_left: bool,
    pub turn_right: bool,
    /// One-shot: true only on the frame the map key was pressed.
    pub toggle_map: bool,
    /// One-shot: fire the equipped hitscan weapon.
    pub fire: bool,
    /// One-shot: use / open the thing in front of you (doors), or retry after defeat.
    pub use_: bool,
    /// One-shot: jump (only works while standing on something).
    pub jump: bool,
    /// Hold to move at the configured sprint speed.
    pub sprint: bool,
    /// One-shot number-key selection (0-based slot index).
    pub select_hotbar: Option<usize>,
    /// Pointer movement since the last step, in pixels (right, down). Used when the world's
    /// [`ViewController`] allows the mouse.
    pub look: (f64, f64),
    /// Hold to tilt the view up / down from the keyboard (when the controller allows keys).
    pub pitch_up: bool,
    pub pitch_down: bool,
}

/// How the player aims: with the keyboard, the mouse (or a touch drag), or both. Declared on the
/// world with [`World::view_controller`](crate::world::World::view_controller); backends feed it
/// through [`Input::look`] and the turn / pitch keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewController {
    /// Turn with the turn keys and tilt with the pitch keys.
    pub keyboard: bool,
    /// Turn and tilt by `Input::look` (mouse movement or a drag).
    pub mouse: bool,
    /// Degrees of turn per pixel of pointer movement.
    pub sensitivity: f64,
    /// Moving the pointer up looks down instead of up.
    pub invert_y: bool,
    /// Furthest the view tilts up or down, in degrees.
    pub pitch_limit_deg: f64,
    /// How fast the pitch keys tilt, in degrees per second.
    pub key_pitch_speed_deg: f64,
}

impl ViewController {
    /// Turn keys only (the classic setup, and the default).
    pub fn keyboard() -> Self {
        ViewController { keyboard: true, mouse: false, sensitivity: 0.14, invert_y: false, pitch_limit_deg: 40.0, key_pitch_speed_deg: 60.0 }
    }
    /// Mouse (or touch drag) only: the turn keys do nothing.
    pub fn mouse() -> Self {
        ViewController { keyboard: false, mouse: true, ..Self::keyboard() }
    }
    /// Either works at the same time.
    pub fn both() -> Self {
        ViewController { keyboard: true, mouse: true, ..Self::keyboard() }
    }
    /// Degrees of turn per pixel of pointer movement.
    pub fn sensitivity(mut self, degrees_per_pixel: f64) -> Self {
        self.sensitivity = degrees_per_pixel.max(0.001);
        self
    }
    pub fn invert_y(mut self, on: bool) -> Self {
        self.invert_y = on;
        self
    }
    pub fn pitch_limit(mut self, degrees: f64) -> Self {
        self.pitch_limit_deg = degrees.clamp(0.0, 85.0);
        self
    }
}

impl Default for ViewController {
    fn default() -> Self {
        Self::keyboard()
    }
}

impl Input {
    pub fn forward_axis(&self) -> f64 {
        axis(self.forward, self.back)
    }
    pub fn strafe_axis(&self) -> f64 {
        axis(self.strafe_right, self.strafe_left)
    }
    pub fn pitch_axis(&self) -> f64 {
        axis(self.pitch_up, self.pitch_down)
    }
    pub fn turn_axis(&self) -> f64 {
        axis(self.turn_right, self.turn_left)
    }
}

fn axis(positive: bool, negative: bool) -> f64 {
    (positive as i8 - negative as i8) as f64
}
