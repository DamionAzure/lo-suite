//! What the user is doing on the desktop, as far as it can be known without reading anything private: where the
//! mouse pointer is and how long since the last input (a key or the mouse). Never *which* keys, never which window.
//!
//! * `Watcher` asks the system (Windows: `GetCursorPos` + `GetLastInputInfo`; macOS: Core Graphics; Linux: X11 with
//!   the screensaver extension). On Wayland (which hides the pointer and input from programs on purpose) and on
//!   other systems it reports nothing, and `Activity` says `available == false`, so an app can behave without it.
//! * `Activity` turns the samples into something an app can use: how fast the pointer moves, whether the user seems
//!   to be typing (input recently, pointer still), how long they have been away.
use std::time::Duration;

/// One reading: pointer position in desktop pixels, and seconds since the last keyboard or mouse input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub cursor: (i32, i32),
    pub idle: f32,
}

#[derive(Debug)]
pub struct Watcher {
    inner: imp::Imp,
}

impl Watcher {
    pub fn new() -> Watcher {
        Watcher { inner: imp::Imp::new() }
    }

    /// The current reading, or `None` where the system does not say.
    pub fn poll(&mut self) -> Option<Sample> {
        self.inner.poll()
    }
}

impl Default for Watcher {
    fn default() -> Self {
        Self::new()
    }
}

/// How often it is worth asking the system (it is a system call or an X request each time).
pub const POLL_EVERY: Duration = Duration::from_millis(100);

/// What the readings add up to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Activity {
    /// Did the last `update` have a reading at all?
    pub available: bool,
    pub cursor: (i32, i32),
    /// Pixels per second.
    pub cursor_speed: f32,
    /// Seconds since any input.
    pub idle: f32,
    /// Input in the last couple of seconds with the pointer still for at least a second: keys, most likely.
    pub typing: bool,
    still_for: f32,
    last_cursor: Option<(i32, i32)>,
}

impl Activity {
    /// Feed one reading (or `None`) taken `dt` seconds after the previous one.
    pub fn update(&mut self, dt: f32, sample: Option<Sample>) {
        let Some(s) = sample else {
            *self = Activity { available: false, ..Activity::default() };
            return;
        };
        self.available = true;
        let moved = self.last_cursor.map(|c| ((s.cursor.0 - c.0) as f32).hypot((s.cursor.1 - c.1) as f32)).unwrap_or(0.0);
        self.cursor_speed = if dt > 0.0 { moved / dt } else { 0.0 };
        self.still_for = if moved < 2.0 { self.still_for + dt } else { 0.0 };
        self.cursor = s.cursor;
        self.last_cursor = Some(s.cursor);
        self.idle = s.idle;
        self.typing = s.idle < 2.0 && self.still_for >= 1.0;
    }

    /// Has the user been away for at least this many seconds?
    pub fn away(&self, seconds: f32) -> bool {
        self.available && self.idle >= seconds
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use super::Sample;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct LastInput {
        size: u32,
        time: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(p: *mut Point) -> i32;
        fn GetLastInputInfo(p: *mut LastInput) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount() -> u32;
    }

    #[derive(Debug)]
    pub struct Imp;
    impl Imp {
        pub fn new() -> Imp {
            Imp
        }
        pub fn poll(&mut self) -> Option<Sample> {
            let mut p = Point { x: 0, y: 0 };
            let mut li = LastInput { size: std::mem::size_of::<LastInput>() as u32, time: 0 };
            // SAFETY: both structs are valid for the call and `LastInput.size` is set as the API requires.
            unsafe {
                if GetCursorPos(&mut p) == 0 || GetLastInputInfo(&mut li) == 0 {
                    return None;
                }
                let idle_ms = GetTickCount().wrapping_sub(li.time);
                Some(Sample { cursor: (p.x, p.y), idle: idle_ms as f32 / 1000.0 })
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Sample;
    use std::ffi::c_void;

    #[repr(C)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *const c_void) -> CGPoint;
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    #[derive(Debug)]
    pub struct Imp;
    impl Imp {
        pub fn new() -> Imp {
            Imp
        }
        pub fn poll(&mut self) -> Option<Sample> {
            // SAFETY: CGEventCreate(NULL) returns an owned event (or null), which is released after reading it.
            unsafe {
                let e = CGEventCreate(std::ptr::null());
                if e.is_null() {
                    return None;
                }
                let p = CGEventGetLocation(e);
                CFRelease(e);
                // state 0 = combined session; type !0 = any input event
                let idle = CGEventSourceSecondsSinceLastEventType(0, u32::MAX);
                Some(Sample { cursor: (p.x as i32, p.y as i32), idle: idle.max(0.0) as f32 })
            }
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::Sample;
    use x11rb::{
        connection::Connection,
        protocol::{screensaver::ConnectionExt as _, xproto::ConnectionExt as _},
        rust_connection::RustConnection,
    };

    pub struct Imp {
        conn: Option<(RustConnection, u32)>,
    }

    impl std::fmt::Debug for Imp {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "Imp(x11: {})", self.conn.is_some())
        }
    }

    impl Imp {
        pub fn new() -> Imp {
            // A Wayland session hides the pointer and input from programs: do not pretend with stale X data.
            let wayland = std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland");
            let conn = if wayland || std::env::var_os("DISPLAY").is_none() {
                None
            } else {
                RustConnection::connect(None).ok().map(|(c, screen)| {
                    let root = c.setup().roots[screen].root;
                    (c, root)
                })
            };
            Imp { conn }
        }

        pub fn poll(&mut self) -> Option<Sample> {
            let (c, root) = self.conn.as_ref()?;
            let p = c.query_pointer(*root).ok()?.reply().ok()?;
            let idle = c.screensaver_query_info(*root).ok()?.reply().ok()?.ms_since_user_input;
            Some(Sample { cursor: (p.root_x as i32, p.root_y as i32), idle: idle as f32 / 1000.0 })
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
mod imp {
    use super::Sample;
    #[derive(Debug)]
    pub struct Imp;
    impl Imp {
        pub fn new() -> Imp {
            Imp
        }
        pub fn poll(&mut self) -> Option<Sample> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: i32, y: i32, idle: f32) -> Option<Sample> {
        Some(Sample { cursor: (x, y), idle })
    }

    #[test]
    fn pointer_speed_and_stillness_come_from_successive_readings() {
        let mut a = Activity::default();
        a.update(0.1, s(0, 0, 0.0));
        a.update(0.1, s(30, 40, 0.0));
        assert!((a.cursor_speed - 500.0).abs() < 1.0, "{}", a.cursor_speed);
        assert!(!a.typing && a.available);
        a.update(0.1, s(30, 40, 0.0));
        assert_eq!(a.cursor_speed, 0.0);
    }

    #[test]
    fn typing_is_recent_input_with_a_still_pointer_and_away_is_long_idleness() {
        let mut a = Activity::default();
        a.update(0.1, s(5, 5, 0.1));
        for i in 0..12 {
            a.update(0.1, s(5, 5, 0.1 + i as f32 * 0.0));
        }
        assert!(a.typing, "input, pointer still for over a second");
        // the pointer moves: that is the mouse, not typing
        a.update(0.1, s(50, 5, 0.0));
        assert!(!a.typing);
        // no input for a while: not typing, and away after the threshold
        for _ in 0..12 {
            a.update(0.1, s(50, 5, 40.0));
        }
        assert!(!a.typing && a.away(30.0) && !a.away(60.0));
    }

    #[test]
    fn no_reading_means_not_available_and_never_away() {
        let mut a = Activity::default();
        a.update(0.1, s(1, 1, 999.0));
        assert!(a.away(10.0));
        a.update(0.1, None);
        assert!(!a.available && !a.away(10.0) && !a.typing);
    }

    #[test]
    fn the_watcher_can_be_made_and_asked_anywhere() {
        // On a machine with no display it just says nothing; with one it gives a sane reading.
        let mut w = Watcher::new();
        if let Some(r) = w.poll() {
            assert!(r.idle >= 0.0);
        }
    }
}
