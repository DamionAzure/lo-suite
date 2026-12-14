//! The clock and calendar widget, and the date maths it needs (plain code, no time-zone library: `chrono` is only
//! asked for the local time right now).
use crate::frame::{ACCENT, BODY_ID, BUTTON, Body, DIM, Io, Painter, TEXT, WARM, with_alpha};
use chrono::{Datelike, Local, Timelike};
use vexlo::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Now {
    pub fn local() -> Now {
        let t = Local::now();
        Now { year: t.year(), month: t.month(), day: t.day(), hour: t.hour(), minute: t.minute(), second: t.second() }
    }

    pub fn weekday(&self) -> u32 {
        day_of_week(self.year, self.month, self.day)
    }
}

pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        _ => 28,
    }
}

/// 0 = Monday ... 6 = Sunday (Sakamoto's method).
pub fn day_of_week(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let sunday_first = (y + y / 4 - y / 100 + y / 400 + T[(m as usize - 1).min(11)] + d as i32).rem_euclid(7);
    ((sunday_first + 6) % 7) as u32
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// The month as rows of seven days (`None` outside the month). `monday_first` chooses the first column.
pub fn month_grid(year: i32, month: u32, monday_first: bool) -> Vec<[Option<u32>; 7]> {
    let first = day_of_week(year, month, 1);
    let offset = if monday_first { first } else { (first + 1) % 7 } as usize;
    let days = days_in_month(year, month) as usize;
    let rows = (offset + days).div_ceil(7);
    let mut grid = vec![[None; 7]; rows];
    for d in 0..days {
        let i = offset + d;
        grid[i / 7][i % 7] = Some(d as u32 + 1);
    }
    grid
}

/// Month `delta` months away from (year, month).
pub fn shift_month(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let i = year * 12 + month as i32 - 1 + delta;
    (i.div_euclid(12), i.rem_euclid(12) as u32 + 1)
}

/// "14:05" or "2:05" with "PM" kept apart: returns (digits, suffix).
pub fn format_time(now: &Now, h24: bool) -> (String, &'static str) {
    if h24 {
        (format!("{:02}:{:02}", now.hour, now.minute), "")
    } else {
        let h = match now.hour % 12 {
            0 => 12,
            h => h,
        };
        (format!("{h}:{:02}", now.minute), if now.hour < 12 { "AM" } else { "PM" })
    }
}

pub struct ClockBody {
    now: Now,
    pub expanded: bool,
    /// The month the calendar is showing.
    pub view: (i32, u32),
    pub h24: bool,
    pub monday_first: bool,
    pub seconds: bool,
}

impl Default for ClockBody {
    fn default() -> Self {
        let now = Now::local();
        ClockBody { now, expanded: false, view: (now.year, now.month), h24: true, monday_first: true, seconds: true }
    }
}

const W: u32 = 250;
const COLLAPSED: u32 = 112;
const EXPANDED: u32 = 286;
const PREV: u32 = BODY_ID;
const NEXT: u32 = BODY_ID + 1;
const THIS_MONTH: u32 = BODY_ID + 2;
const T_24H: u32 = 100;
const T_WEEK: u32 = 101;
const T_SECONDS: u32 = 102;

impl Body for ClockBody {
    fn name(&self) -> &'static str {
        "clock"
    }

    fn size(&self) -> (u32, u32) {
        (W, if self.expanded { EXPANDED } else { COLLAPSED })
    }

    fn default_pos(&self) -> (i32, i32) {
        (60, 60)
    }

    fn tick(&mut self, _dt: f32, io: &mut Io) {
        let day_changed = (io.now.year, io.now.month, io.now.day) != (self.now.year, self.now.month, self.now.day);
        if day_changed && self.view == (self.now.year, self.now.month) {
            self.view = (io.now.year, io.now.month);
        }
        self.now = io.now;
    }

    fn draw(&mut self, p: &mut Painter) {
        let (time, suffix) = format_time(&self.now, self.h24);
        let big = 46.0;
        let tw = p.dyn_width(&time, big);
        let sec = format!("{:02}", self.now.second);
        let extra = if self.seconds { p.dyn_width(&sec, 20.0) + 6.0 } else { 0.0 } + if suffix.is_empty() { 0.0 } else { p.text_width(suffix, 14.0) + 6.0 };
        let x0 = (W as f32 - (tw + extra)) * 0.5;
        p.dyn_text(x0, 10.0, &time, big, TEXT);
        let mut x = x0 + tw + 6.0;
        if self.seconds {
            x += p.dyn_text(x, 32.0, &sec, 20.0, DIM) + 6.0;
        }
        if !suffix.is_empty() {
            p.text(x, 36.0, suffix, 14.0, DIM);
        }
        let date = format!("{} {} {}", WEEKDAYS[self.now.weekday() as usize], self.now.day, MONTHS[(self.now.month as usize - 1).min(11)]);
        p.dyn_centered(W as f32 * 0.5, 72.0, &date, 17.0, with_alpha(TEXT, 0.9));
        if !self.expanded {
            return;
        }
        // calendar
        let (y, m) = self.view;
        p.button(PREV, 14.0, 104.0, 30.0, 26.0, "<", BUTTON);
        p.button(NEXT, W as f32 - 44.0, 104.0, 30.0, 26.0, ">", BUTTON);
        let title = format!("{} {}", MONTHS[(m as usize - 1).min(11)], y);
        p.dyn_centered(W as f32 * 0.5, 106.0, &title, 17.0, ACCENT);
        let s = p.s;
        let tw = p.dyn_width(&title, 17.0);
        p.ov.hit(THIS_MONTH, ((W as f32 * 0.5 - tw * 0.5) * s, 104.0 * s), (tw * s, 26.0 * s));
        let cw = (W as f32 - 28.0) / 7.0;
        let names: [&str; 7] = if self.monday_first { ["M", "T", "W", "T", "F", "S", "S"] } else { ["S", "M", "T", "W", "T", "F", "S"] };
        for (i, n) in names.iter().enumerate() {
            let tw = p.text_width(n, 13.0);
            p.text(14.0 + cw * i as f32 + (cw - tw) * 0.5, 138.0, n, 13.0, with_alpha(DIM, 0.8));
        }
        let today = (self.now.year, self.now.month);
        for (r, row) in month_grid(y, m, self.monday_first).iter().enumerate() {
            for (c, d) in row.iter().enumerate() {
                let Some(d) = d else { continue };
                let (cx, cy) = (14.0 + cw * c as f32, 160.0 + 20.0 * r as f32);
                let is_today = (y, m) == today && *d == self.now.day;
                let weekend = if self.monday_first { c >= 5 } else { c == 0 || c == 6 };
                if is_today {
                    p.rect(cx + 1.0, cy - 1.0, cw - 2.0, 20.0, 7.0, ACCENT);
                }
                let colour = if is_today { [0.05, 0.07, 0.12, 1.0] } else if weekend { WARM } else { TEXT };
                p.dyn_centered(cx + cw * 0.5, cy, &d.to_string(), 14.0, colour);
            }
        }
    }

    fn click(&mut self, id: u32, _io: &mut Io) {
        match id {
            1 => {
                self.expanded = !self.expanded;
                self.view = (self.now.year, self.now.month);
            }
            PREV => self.view = shift_month(self.view.0, self.view.1, -1),
            NEXT => self.view = shift_month(self.view.0, self.view.1, 1),
            THIS_MONTH => self.view = (self.now.year, self.now.month),
            _ => {}
        }
    }

    fn tray_items(&self) -> Vec<(u32, String)> {
        vec![(T_24H, "12 / 24 hour".into()), (T_WEEK, "Week starts Monday / Sunday".into()), (T_SECONDS, "Show seconds on / off".into())]
    }

    fn tray_selected(&mut self, id: u32, _io: &mut Io) {
        match id {
            T_24H => self.h24 = !self.h24,
            T_WEEK => self.monday_first = !self.monday_first,
            T_SECONDS => self.seconds = !self.seconds,
            _ => {}
        }
    }

    fn load(&mut self, s: &Settings) {
        self.h24 = s.get_bool("h24").unwrap_or(self.h24);
        self.monday_first = s.get_bool("monday_first").unwrap_or(self.monday_first);
        self.seconds = s.get_bool("seconds").unwrap_or(self.seconds);
        self.expanded = s.get_bool("expanded").unwrap_or(self.expanded);
    }

    fn store(&self, s: &mut Settings) {
        s.set("h24", self.h24);
        s.set("monday_first", self.monday_first);
        s.set("seconds", self.seconds);
        s.set("expanded", self.expanded);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{WidgetApp, test_support::*};
    use vexlo::{app::App, input::UiEvent};

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> Now {
        Now { year: y, month: mo, day: d, hour: h, minute: mi, second: 7 }
    }

    #[test]
    fn weekdays_leap_years_and_month_lengths_are_right() {
        // well known dates
        assert_eq!(day_of_week(2000, 1, 1), 5, "Saturday");
        assert_eq!(day_of_week(2024, 2, 29), 3, "Thursday");
        assert_eq!(day_of_week(2026, 12, 14), 0, "Monday");
        assert_eq!(day_of_week(1970, 1, 1), 3, "Thursday");
        assert_eq!(day_of_week(2100, 3, 1), 0);
        assert!(is_leap(2000) && !is_leap(1900) && is_leap(2024) && !is_leap(2026));
        assert_eq!([days_in_month(2024, 2), days_in_month(2026, 2), days_in_month(2026, 4), days_in_month(2026, 12)], [29, 28, 30, 31]);
        // every day of a few years agrees with the one before it
        let mut prev = day_of_week(1999, 12, 31);
        for y in 2000..2030 {
            for m in 1..=12 {
                for d in 1..=days_in_month(y, m) {
                    let w = day_of_week(y, m, d);
                    assert_eq!(w, (prev + 1) % 7, "{y}-{m}-{d}");
                    prev = w;
                }
            }
        }
    }

    #[test]
    fn the_month_grid_starts_in_the_right_column_for_either_week_start() {
        // December 2026 starts on a Tuesday
        let g = month_grid(2026, 12, true);
        assert_eq!(g[0], [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]);
        assert_eq!(g.last().unwrap()[3], Some(31));
        let s = month_grid(2026, 12, false);
        assert_eq!(s[0][2], Some(1), "Sunday first: Tuesday is the third column");
        // all the days are there once, in order
        let flat: Vec<u32> = g.iter().flatten().flatten().copied().collect();
        assert_eq!(flat, (1..=31).collect::<Vec<_>>());
        // a February that starts on Monday and has 28 days fits four rows
        assert_eq!(month_grid(2027, 2, true).len(), 4);
        assert_eq!(month_grid(2026, 8, true).len(), 6);
    }

    #[test]
    fn months_roll_over_years_both_ways() {
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
        assert_eq!(shift_month(2026, 6, -18), (2024, 12));
        assert_eq!(shift_month(2026, 6, 0), (2026, 6));
    }

    #[test]
    fn the_time_reads_as_24_or_12_hour() {
        assert_eq!(format_time(&at(2026, 1, 1, 0, 5), true), ("00:05".into(), ""));
        assert_eq!(format_time(&at(2026, 1, 1, 0, 5), false), ("12:05".into(), "AM"));
        assert_eq!(format_time(&at(2026, 1, 1, 12, 0), false), ("12:00".into(), "PM"));
        assert_eq!(format_time(&at(2026, 1, 1, 15, 45), false), ("3:45".into(), "PM"));
    }

    fn clock_app(now: fn() -> Now) -> WidgetApp {
        let mut a = WidgetApp::new(Box::new(ClockBody::default()), 1.0, Settings::in_memory(), None);
        a.now_source = now;
        a
    }

    #[test]
    fn clicking_opens_the_calendar_browses_months_and_comes_back_to_today() {
        let mut a = clock_app(|| at(2026, 12, 14, 9, 30));
        a.tick(0.1);
        assert_eq!(a.window_style().size, Some((W, COLLAPSED)));
        a.event(UiEvent::Click(1));
        a.tick(0.1);
        assert_eq!(a.window_commands(), vec![vexlo::app::WindowCommand::Resize(W, EXPANDED)]);
        let (sprites, shared) = frame_of(&mut a);
        assert!(sprites.len() > 60, "the grid is drawn: {}", sprites.len());
        assert_eq!(click_at(&shared, (30.0, 115.0)), Some(PREV));
        assert_eq!(click_at(&shared, (W as f32 - 30.0, 115.0)), Some(NEXT));
        a.event(UiEvent::Click(NEXT));
        a.event(UiEvent::Click(NEXT));
        a.event(UiEvent::Click(PREV));
        a.event(UiEvent::Click(THIS_MONTH));
        a.event(UiEvent::Click(PREV));
        a.event(UiEvent::Click(1)); // close and reopen: back on the current month
        a.event(UiEvent::Click(1));
        let (again, _) = frame_of(&mut a);
        assert_eq!(again.len(), sprites.len(), "the same month is shown again");
    }

    #[test]
    fn it_follows_midnight_and_keeps_a_browsed_month() {
        let mut body = ClockBody::default();
        let mut io = Io { now: at(2026, 12, 31, 23, 59), out: vec![] };
        body.tick(1.0, &mut io);
        assert_eq!(body.view, (2026, 12));
        io.now = at(2027, 1, 1, 0, 0);
        body.tick(1.0, &mut io);
        assert_eq!(body.view, (2027, 1), "showing the current month follows the date");
        body.view = (2026, 3);
        io.now = at(2027, 1, 2, 0, 0);
        body.tick(1.0, &mut io);
        assert_eq!(body.view, (2026, 3), "a month the person went looking for stays");
    }

    #[test]
    fn tray_choices_change_the_clock_and_are_saved() {
        let mut b = ClockBody::default();
        let mut io = Io { now: at(2026, 1, 1, 1, 1), out: vec![] };
        b.tray_selected(T_24H, &mut io);
        b.tray_selected(T_WEEK, &mut io);
        b.tray_selected(T_SECONDS, &mut io);
        let mut s = Settings::in_memory();
        b.store(&mut s);
        assert_eq!((s.get_bool("h24"), s.get_bool("monday_first"), s.get_bool("seconds")), (Some(false), Some(false), Some(false)));
        let mut c = ClockBody::default();
        c.load(&s);
        assert!(!c.h24 && !c.monday_first && !c.seconds);
    }
}
