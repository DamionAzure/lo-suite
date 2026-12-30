//! The translation layer between Tauri and lo-suite's message board. Copy this file into your own app, add
//! `lo-link` to its Cargo.toml, and make the three calls shown in `main.rs`.
//!
//! * board -> page: every message arrives as the Tauri event `lo-suite`, already worked out into a name and fields.
//! * page -> board: the commands `lo_say`, `lo_at` and `lo_hello`.
use lo_link::{Event, Listener, Message};
use serde::Serialize;
use std::{thread, time::Duration};
use tauri::{AppHandle, Emitter, Runtime};

#[derive(Clone, Serialize, Default)]
struct News {
    /// "timer-done", "music", "pet-at" and so on.
    event: &'static str,
    text: String,
    name: String,
    to: String,
    x: i32,
    /// Asleep, for `pet-at`; playing, for `music`.
    on: bool,
}

fn news(m: &Message) -> Option<News> {
    let n = |event| News { event, ..Default::default() };
    Some(match m.event() {
        Event::TimerDone { text } => News { text, ..n("timer-done") },
        Event::Alarm { text } => News { text, ..n("alarm") },
        Event::FocusStarted => n("focus-start"),
        Event::FocusPaused => n("focus-pause"),
        Event::FocusDone => n("focus-done"),
        Event::BreakStarted => n("break-start"),
        Event::BreakOver => n("break-over"),
        Event::Music { playing } => News { on: playing, ..n("music") },
        Event::PetAt { name, x, asleep } => News { name, x, on: asleep, ..n("pet-at") },
        Event::Hello { from, to } => News { name: from, to, ..n("hello") },
        Event::Tag { from, to } => News { name: from, to, ..n("tag") },
        Event::QuitAll => n("quit-all"),
        Event::Other => return None,
    })
}

/// Pass what lo-suite says on to the page. Call once, from `setup`.
pub fn listen<R: Runtime>(app: AppHandle<R>) {
    let Some(mut board) = Listener::open() else { return };
    thread::spawn(move || loop {
        for m in board.poll() {
            if let Some(n) = news(&m) {
                if n.event == "quit-all" {
                    app.exit(0);
                }
                let _ = app.emit("lo-suite", n);
            }
        }
        thread::sleep(Duration::from_millis(200));
    });
}

#[tauri::command]
pub fn lo_say(text: String) -> Result<(), String> {
    lo_link::say(&text).map(drop).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn lo_at(name: String, x: i32, asleep: bool) -> Result<(), String> {
    lo_link::at(&name, x, asleep).map(drop).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn lo_hello(from: String, to: String) -> Result<(), String> {
    lo_link::hello(&from, &to).map(drop).map_err(|e| e.to_string())
}
