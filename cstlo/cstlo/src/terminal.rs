//! Terminal backend: puts the framebuffer on screen and turns key presses into `Input`.
//!
//! Every terminal cell shows two stacked pixels using the "upper half block" character `▀`:
//! its foreground colour is the top pixel and its background colour is the bottom pixel.
//! So an 80×24 terminal gives an 80×46 picture (the last row is the status line).
//!
//! Needs a truecolor terminal (Windows Terminal, iTerm2, kitty, WezTerm, most Linux terminals).

use crate::color::Rgb;
use crate::game::Game;
use crate::input::Input;
use crate::render::Framebuffer;
use crossterm::{
    cursor,
    event::{
        self, DisableFocusChange, EnableFocusChange, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
        KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use std::io::{self, Write};
use std::time::{Duration, Instant};

/// Run the interactive game loop until the player quits.
pub fn run(game: &mut Game) -> io::Result<()> {
    install_panic_hook();
    let guard = TerminalGuard::enter()?;
    let mut keys = Keys::new(guard.enhanced);
    let mut fb = Framebuffer::new(1, 2);
    let mut presenter = Presenter::new();
    let frame_time = Duration::from_secs_f64(1.0 / game.fps() as f64);
    let mut last = Instant::now();

    loop {
        let frame_start = Instant::now();
        while event::poll(Duration::ZERO)? {
            keys.handle(event::read()?, Instant::now());
        }
        if keys.quit {
            return Ok(());
        }

        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f64();
        last = now;
        game.step(dt, &keys.input(now));

        let (term_cols, term_rows) = terminal::size()?;
        let (max_cols, max_rows) = game.max_cells();
        let cols = (term_cols as usize).min(max_cols);
        let reserved = if game.status_line() { 1 } else { 0 }; // last row = status line, if enabled
        let rows = (term_rows as usize).saturating_sub(reserved).min(max_rows);
        if cols >= 8 && rows >= 3 {
            fb.resize(cols, rows * 2);
            let drawing = Instant::now();
            game.render(&mut fb);
            game.report_frame_time(drawing.elapsed().as_secs_f64()); // feeds the quality governor, if on
            let status = if game.status_line() { game.status() } else { String::new() };
            presenter.present(&fb, &status, term_cols as usize, term_rows as usize, reserved == 1)?;
        }

        // Sleep until the next frame, but wake immediately for key events.
        loop {
            let now = Instant::now();
            let deadline = frame_start + frame_time;
            if now >= deadline {
                break;
            }
            if event::poll(deadline - now)? {
                keys.handle(event::read()?, Instant::now());
            }
        }
    }
}

// ---------------------------------------------------------------------------- terminal setup

/// Restores the terminal when dropped, even on early return.
struct TerminalGuard {
    enhanced: bool,
}

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut out = io::stdout();
        execute!(out, EnterAlternateScreen, cursor::Hide, EnableFocusChange)?;
        // Terminals that speak the kitty keyboard protocol can report key *releases*,
        // which gives proper "held key" movement. Others fall back to a timeout (see `Keys`).
        let enhanced = terminal::supports_keyboard_enhancement().unwrap_or(false);
        if enhanced {
            execute!(
                out,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                )
            )?;
        }
        Ok(TerminalGuard { enhanced })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut out = io::stdout();
        if self.enhanced {
            let _ = execute!(out, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(out, DisableFocusChange, cursor::Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}

/// If we panic while in the alternate screen the message would vanish; restore first, then print it.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(io::stdout(), DisableFocusChange, cursor::Show, LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
        previous(info);
    }));
}

// ---------------------------------------------------------------------------- keyboard

#[derive(Clone, Copy)]
enum Held {
    Forward,
    Back,
    StrafeLeft,
    StrafeRight,
    TurnLeft,
    TurnRight,
    Sprint,
}

const HELD_COUNT: usize = 7;

/// Tracks which movement keys are down.
///
/// With real release events (kitty protocol terminals, Windows) a key is "down" until released.
/// Elsewhere, terminals only send presses (plus auto-repeat), so a key counts as down for
/// `FALLBACK_HOLD` after its last press. Expect one small hitch between the first press and the
/// start of auto-repeat in that mode.
struct Keys {
    held: [Option<Instant>; HELD_COUNT],
    releases_reported: bool,
    toggle_map: bool,
    fire: bool,
    use_: bool,
    jump: bool,
    select_hotbar: Option<usize>,
    quit: bool,
}

const FALLBACK_HOLD: Duration = Duration::from_millis(130);

impl Keys {
    fn new(releases_reported: bool) -> Self {
        Keys { held: [None; HELD_COUNT], releases_reported, toggle_map: false, fire: false, use_: false, jump: false, select_hotbar: None, quit: false }
    }

    fn handle(&mut self, ev: Event, now: Instant) {
        match ev {
            Event::Key(k) => self.handle_key(k, now),
            Event::FocusLost => self.held = [None; HELD_COUNT], // never get stuck walking
            _ => {}
        }
    }

    fn handle_key(&mut self, k: KeyEvent, now: Instant) {
        if k.kind == KeyEventKind::Release {
            self.releases_reported = true;
        }
        let pressed = k.kind != KeyEventKind::Release;

        if pressed {
            if k.code == KeyCode::Esc || (k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL)) {
                self.quit = true;
                return;
            }
            if k.kind == KeyEventKind::Press && matches!(k.code, KeyCode::Char('m') | KeyCode::Char('M')) {
                self.toggle_map = true;
                return;
            }
            if k.kind == KeyEventKind::Press && matches!(k.code, KeyCode::Enter | KeyCode::Char('f') | KeyCode::Char('F')) {
                self.use_ = true;
                return;
            }
            if k.kind == KeyEventKind::Press && matches!(k.code, KeyCode::Char('j') | KeyCode::Char('J')) {
                self.jump = true;
                return;
            }
            if k.kind == KeyEventKind::Press && k.code == KeyCode::Char(' ') {
                self.fire = true;
                return;
            }
            if k.kind == KeyEventKind::Press {
                if let KeyCode::Char(c @ '1'..='9') = k.code {
                    self.select_hotbar = Some((c as u8 - b'1') as usize);
                    return;
                }
            }
        }

        let slot = match k.code {
            KeyCode::Up => Held::Forward,
            KeyCode::Down => Held::Back,
            KeyCode::Left => Held::TurnLeft,
            KeyCode::Right => Held::TurnRight,
            KeyCode::Char(c) => {
                let sprinting = c.is_ascii_uppercase();
                let slot = match c.to_ascii_lowercase() {
                'w' => Held::Forward,
                's' => Held::Back,
                'a' => Held::StrafeLeft,
                'd' => Held::StrafeRight,
                'q' => Held::TurnLeft,
                'e' => Held::TurnRight,
                _ => return,
                };
                if sprinting { self.held[Held::Sprint as usize] = if pressed { Some(now) } else { None }; }
                slot
            },
            _ => return,
        };
        self.held[slot as usize] = if pressed { Some(now) } else { None };
    }

    /// Snapshot of what's held right now. Consumes the one-shot map toggle.
    fn input(&mut self, now: Instant) -> Input {
        let releases = self.releases_reported;
        let down = |slot: Held| match self.held[slot as usize] {
            Some(t) => releases || now.duration_since(t) < FALLBACK_HOLD,
            None => false,
        };
        let input = Input {
            forward: down(Held::Forward),
            back: down(Held::Back),
            strafe_left: down(Held::StrafeLeft),
            strafe_right: down(Held::StrafeRight),
            turn_left: down(Held::TurnLeft),
            turn_right: down(Held::TurnRight),
            toggle_map: self.toggle_map,
            fire: self.fire,
            use_: self.use_,
            jump: self.jump,
            sprint: down(Held::Sprint),
            select_hotbar: self.select_hotbar,
            ..Input::default()
        };
        self.toggle_map = false;
        self.fire = false;
        self.use_ = false;
        self.jump = false;
        self.select_hotbar = None;
        input
    }
}

// ---------------------------------------------------------------------------- drawing

/// Writes frames, sending only the cells that changed since the previous frame.
struct Presenter {
    prev: Vec<(Rgb, Rgb)>,
    prev_size: (usize, usize),
    buf: Vec<u8>,
}

impl Presenter {
    fn new() -> Self {
        Presenter { prev: Vec::new(), prev_size: (0, 0), buf: Vec::with_capacity(1 << 16) }
    }

    fn present(&mut self, fb: &Framebuffer, status: &str, term_cols: usize, term_rows: usize, show_status: bool) -> io::Result<()> {
        let (cols, rows) = (fb.width(), fb.height() / 2);
        self.buf.clear();

        let force = self.prev_size != (cols, rows) || self.prev.len() != cols * rows;
        if force {
            self.prev = vec![(Rgb(1, 2, 3), Rgb(3, 2, 1)); cols * rows];
            self.prev_size = (cols, rows);
            self.buf.extend_from_slice(b"\x1b[0m\x1b[2J");
        }

        let (mut fg, mut bg): (Option<Rgb>, Option<Rgb>) = (None, None);
        let mut cursor_at: Option<(usize, usize)> = None;
        for cy in 0..rows {
            for cx in 0..cols {
                let cell = (fb.get(cx, cy * 2), fb.get(cx, cy * 2 + 1));
                let i = cy * cols + cx;
                if self.prev[i] == cell {
                    continue;
                }
                self.prev[i] = cell;
                if cursor_at != Some((cx, cy)) {
                    write!(self.buf, "\x1b[{};{}H", cy + 1, cx + 1)?;
                }
                if fg != Some(cell.0) {
                    write!(self.buf, "\x1b[38;2;{};{};{}m", cell.0 .0, cell.0 .1, cell.0 .2)?;
                    fg = Some(cell.0);
                }
                if bg != Some(cell.1) {
                    write!(self.buf, "\x1b[48;2;{};{};{}m", cell.1 .0, cell.1 .1, cell.1 .2)?;
                    bg = Some(cell.1);
                }
                self.buf.extend_from_slice("▀".as_bytes());
                cursor_at = Some((cx + 1, cy));
            }
        }

        // Status line on the terminal's last row, in plain text.
        let width = term_cols.saturating_sub(1);
        let text: String = status.chars().take(width).collect();
        if show_status {
            write!(self.buf, "\x1b[0m\x1b[{};1H{}\x1b[K", term_rows, text)?;
        }

        let mut out = io::stdout().lock();
        out.write_all(&self.buf)?;
        out.flush()
    }
}
