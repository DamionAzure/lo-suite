//! The timer widget: a pomodoro cycle (focus, short break, focus ... a long break every few sessions) and a plain
//! countdown. The timing is plain code (`Pomodoro`, `Countdown`) that is told how much time passed; the pets hear
//! about what happens through board messages (see `Ev::kind`).
use crate::frame::{ACCENT, BODY_ID, BUTTON, Body, DIM, GOOD, Io, Painter, TEXT, WARM, with_alpha};
use vexlo::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Focus,
    Short,
    Long,
}

/// Something the pets (and anything else listening) may want to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    /// A focus stretch is running (started or resumed).
    FocusStart,
    /// A focus stretch was paused.
    FocusPause,
    /// A focus stretch ran its full time.
    FocusDone,
    BreakStart,
    /// A break ran out; the next focus stretch waits to be started.
    BreakOver,
    /// The plain countdown reached zero.
    TimerDone,
}

impl Ev {
    /// The board message kind.
    pub fn kind(self) -> &'static str {
        match self {
            Ev::FocusStart => "focus-start",
            Ev::FocusPause => "focus-pause",
            Ev::FocusDone => "focus-done",
            Ev::BreakStart => "break-start",
            Ev::BreakOver => "break-over",
            Ev::TimerDone => "timer-done",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pomodoro {
    /// Phase lengths in seconds.
    pub focus: f32,
    pub short: f32,
    pub long: f32,
    /// A long break after this many focus stretches.
    pub every: u32,
    pub phase: Phase,
    pub left: f32,
    pub running: bool,
    /// Focus stretches finished so far today (this run).
    pub done: u32,
}

impl Default for Pomodoro {
    fn default() -> Self {
        Pomodoro { focus: 25.0 * 60.0, short: 5.0 * 60.0, long: 15.0 * 60.0, every: 4, phase: Phase::Focus, left: 25.0 * 60.0, running: false, done: 0 }
    }
}

impl Pomodoro {
    pub fn length(&self, phase: Phase) -> f32 {
        match phase {
            Phase::Focus => self.focus,
            Phase::Short => self.short,
            Phase::Long => self.long,
        }
    }

    pub fn total(&self) -> f32 {
        self.length(self.phase)
    }

    /// 0..1 of the current phase that has passed.
    pub fn progress(&self) -> f32 {
        if self.total() <= 0.0 { 1.0 } else { (1.0 - self.left / self.total()).clamp(0.0, 1.0) }
    }

    /// How many focus stretches of the current cycle are finished (0 to `every`); during a break the stretch it
    /// follows counts.
    pub fn filled_in_cycle(&self) -> u32 {
        match self.phase {
            Phase::Focus => self.done % self.every,
            _ if self.done == 0 => 0,
            _ => (self.done - 1) % self.every + 1,
        }
    }

    /// Which focus stretch of the cycle we are in or just finished (1 to `every`).
    pub fn position_in_cycle(&self) -> u32 {
        match self.phase {
            Phase::Focus => self.filled_in_cycle() + 1,
            _ => self.filled_in_cycle().max(1),
        }
    }

    pub fn start_pause(&mut self) -> Vec<Ev> {
        self.running = !self.running;
        match (self.running, self.phase) {
            (true, Phase::Focus) => vec![Ev::FocusStart],
            (false, Phase::Focus) => vec![Ev::FocusPause],
            _ => vec![],
        }
    }

    /// Back to the start of the current phase, stopped.
    pub fn reset(&mut self) -> Vec<Ev> {
        let was = self.running && self.phase == Phase::Focus;
        self.running = false;
        self.left = self.total();
        if was { vec![Ev::FocusPause] } else { vec![] }
    }

    /// Give up the rest of this phase and move on as if it had run out (a skipped focus stretch does not count).
    pub fn skip(&mut self) -> Vec<Ev> {
        match self.phase {
            Phase::Focus => {
                let was = self.running;
                self.phase = Phase::Short;
                self.left = self.short;
                self.running = true;
                let mut ev = vec![];
                if was {
                    ev.push(Ev::FocusPause);
                }
                ev.push(Ev::BreakStart);
                ev
            }
            _ => {
                self.phase = Phase::Focus;
                self.left = self.focus;
                self.running = false;
                vec![Ev::BreakOver]
            }
        }
    }

    pub fn tick(&mut self, dt: f32) -> Vec<Ev> {
        if !self.running {
            return vec![];
        }
        self.left -= dt;
        if self.left > 0.0 {
            return vec![];
        }
        match self.phase {
            Phase::Focus => {
                self.done += 1;
                self.phase = if self.done % self.every == 0 { Phase::Long } else { Phase::Short };
                self.left = self.total();
                self.running = true; // breaks start by themselves
                vec![Ev::FocusDone, Ev::BreakStart]
            }
            _ => {
                self.phase = Phase::Focus;
                self.left = self.focus;
                self.running = false; // the next stretch waits for you
                vec![Ev::BreakOver]
            }
        }
    }
}

/// A plain countdown with a length you set by the minute.
#[derive(Clone, Debug, PartialEq)]
pub struct Countdown {
    pub set: f32,
    pub left: f32,
    pub running: bool,
}

impl Default for Countdown {
    fn default() -> Self {
        Countdown { set: 300.0, left: 300.0, running: false }
    }
}

impl Countdown {
    pub const MAX: f32 = 99.0 * 60.0;

    /// Change the length by `minutes` (only while stopped); 1 minute to 99.
    pub fn adjust(&mut self, minutes: i32) {
        if self.running {
            return;
        }
        self.set = (self.set + minutes as f32 * 60.0).clamp(60.0, Self::MAX);
        self.left = self.set;
    }

    pub fn start_pause(&mut self) {
        if self.left <= 0.0 {
            self.left = self.set;
        }
        self.running = !self.running;
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.left = self.set;
    }

    pub fn tick(&mut self, dt: f32) -> Vec<Ev> {
        if !self.running {
            return vec![];
        }
        self.left -= dt;
        if self.left <= 0.0 {
            self.left = 0.0;
            self.running = false;
            return vec![Ev::TimerDone];
        }
        vec![]
    }
}

/// Days since 1970-01-01 (Howard Hinnant's method), to tell how long ago a date was.
pub fn day_number(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Focus stretches finished on each of the last days.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// (day number, stretches, minutes), oldest first.
    pub days: Vec<(i64, u32, u32)>,
}

impl History {
    pub fn add(&mut self, day: i64, minutes: u32) {
        match self.days.iter_mut().find(|d| d.0 == day) {
            Some(d) => {
                d.1 += 1;
                d.2 += minutes;
            }
            None => self.days.push((day, 1, minutes)),
        }
        self.days.sort_unstable();
        self.days.retain(|d| d.0 > day - 7);
    }

    pub fn today(&self, day: i64) -> (u32, u32) {
        self.days.iter().find(|d| d.0 == day).map_or((0, 0), |d| (d.1, d.2))
    }

    /// Stretches and minutes in the seven days ending today.
    pub fn week(&self, day: i64) -> (u32, u32) {
        self.days.iter().filter(|d| d.0 > day - 7 && d.0 <= day).fold((0, 0), |a, d| (a.0 + d.1, a.1 + d.2))
    }

    pub fn to_text(&self) -> String {
        self.days.iter().map(|d| format!("{}:{}:{}", d.0, d.1, d.2)).collect::<Vec<_>>().join(",")
    }

    pub fn parse(text: &str) -> History {
        let one = |s: &str| {
            let mut it = s.split(':');
            Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
        };
        History { days: text.split(',').filter_map(one).take(7).collect() }
    }
}

fn hours_text(minutes: u32) -> String {
    if minutes >= 60 { format!("{}h {:02}m", minutes / 60, minutes % 60) } else { format!("{minutes}m") }
}

/// "24:07" (or "1:02:03" past an hour), rounding the seconds up so it reads 0:01 until it is over.
pub fn clock_text(seconds: f32) -> String {
    let s = seconds.max(0.0).ceil() as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Pomodoro,
    Countdown,
}

pub struct TimerBody {
    pub mode: Mode,
    pub pomo: Pomodoro,
    pub count: Countdown,
    /// Chimes, and the soundtrack when it is on (silent unless the program gives it a sound card).
    pub music: cstlo_audio::Music,
    /// Play the `focus` track while focusing and the `break` track during breaks.
    pub soundtrack: bool,
    music_loading: bool,
    pub history: History,
    day: i64,
    unsaved: bool,
}

impl Default for TimerBody {
    fn default() -> Self {
        TimerBody { mode: Mode::Pomodoro, pomo: Pomodoro::default(), count: Countdown::default(), music: cstlo_audio::Music::silent(), soundtrack: false, music_loading: false, history: History::default(), day: 0, unsaved: false }
    }
}

const TAB_POMO: u32 = BODY_ID;
const TAB_COUNT: u32 = BODY_ID + 1;
const GO: u32 = BODY_ID + 2;
const RESET: u32 = BODY_ID + 3;
const SKIP: u32 = BODY_ID + 4;
const MINUS5: u32 = BODY_ID + 5;
const MINUS1: u32 = BODY_ID + 6;
const PLUS1: u32 = BODY_ID + 7;
const PLUS5: u32 = BODY_ID + 8;
const FOCUS_LESS: u32 = BODY_ID + 9;
const FOCUS_MORE: u32 = BODY_ID + 10;
const BREAK_LESS: u32 = BODY_ID + 11;
const BREAK_MORE: u32 = BODY_ID + 12;
const T_GO: u32 = 100;
const T_RESET: u32 = 101;
const T_SKIP: u32 = 102;
const T_MUSIC: u32 = 103;
const W: f32 = 260.0;

impl TimerBody {
    /// A timer that chimes (and can play the soundtrack) through `music`.
    pub fn with_music(music: cstlo_audio::Music) -> TimerBody {
        TimerBody { music, ..TimerBody::default() }
    }

    /// Sounds for what just happened: a chime when a session ends, an alarm for the countdown, and (if wanted) the
    /// focus music while focusing and the break music during breaks.
    fn sounds(&mut self, events: &[Ev]) {
        for e in events {
            match e {
                Ev::FocusDone => self.music.sfx("chime"),
                Ev::TimerDone => self.music.sfx("alarm"),
                Ev::BreakOver => self.music.stinger("ping"),
                _ => {}
            }
            if self.soundtrack {
                self.start_music_if_needed();
                match e {
                    Ev::FocusStart => self.music.play("focus"),
                    Ev::BreakStart => self.music.play("break"),
                    Ev::FocusPause | Ev::BreakOver => self.music.stop(4.0),
                    _ => {}
                }
            }
        }
    }

    /// The music is a couple of seconds of work, so it is only prepared once someone asks for the soundtrack.
    fn start_music_if_needed(&mut self) {
        if !self.music_loading {
            self.music_loading = true;
            self.music.load_builtin_in_background();
        }
    }

    fn emit(&mut self, io: &mut Io, events: Vec<Ev>) {
        self.sounds(&events);
        if events.contains(&Ev::FocusDone) {
            self.day = day_number(io.now.year, io.now.month, io.now.day);
            self.history.add(self.day, (self.pomo.focus / 60.0).round() as u32);
            self.unsaved = true;
        }
        let pomo = &self.pomo;
        for e in events {
            // tells the music widget not to play over the timer's own soundtrack
            if self.soundtrack && matches!(e, Ev::FocusStart | Ev::FocusPause | Ev::BreakStart | Ev::BreakOver) {
                io.send("timer-soundtrack", "on");
            }
            let text = match e {
                Ev::FocusStart | Ev::FocusPause => format!("{} min focus", (pomo.focus / 60.0).round()),
                Ev::FocusDone => format!("session {} done", pomo.done),
                Ev::BreakStart => format!("{} min break", (pomo.total() / 60.0).round()),
                Ev::BreakOver | Ev::TimerDone => String::new(),
            };
            io.send(e.kind(), &text);
        }
    }

    fn go(&mut self, io: &mut Io) {
        match self.mode {
            Mode::Pomodoro => {
                let ev = self.pomo.start_pause();
                self.emit(io, ev);
            }
            Mode::Countdown => self.count.start_pause(),
        }
    }

    fn reset(&mut self, io: &mut Io) {
        match self.mode {
            Mode::Pomodoro => {
                let ev = self.pomo.reset();
                self.emit(io, ev);
            }
            Mode::Countdown => self.count.reset(),
        }
    }

    /// Change the focus (by 5) or short break (by 1) length, in minutes. Not while the timer is running.
    fn adjust_length(&mut self, phase: Phase, steps: i32) {
        if self.pomo.running {
            return;
        }
        let untouched = self.pomo.left >= self.pomo.total();
        match phase {
            Phase::Focus => self.pomo.focus = ((self.pomo.focus / 60.0).round() + steps as f32 * 5.0).clamp(5.0, 90.0) * 60.0,
            _ => self.pomo.short = ((self.pomo.short / 60.0).round() + steps as f32).clamp(1.0, 30.0) * 60.0,
        }
        // a phase that is part way through keeps what is left of it
        self.pomo.left = if untouched { self.pomo.total() } else { self.pomo.left.min(self.pomo.total()) };
    }

    fn skip(&mut self, io: &mut Io) {
        if self.mode == Mode::Pomodoro {
            let ev = self.pomo.skip();
            self.emit(io, ev);
        }
    }
}

impl Body for TimerBody {
    fn name(&self) -> &'static str {
        "timer"
    }

    fn size(&self) -> (u32, u32) {
        (W as u32, 244)
    }

    fn default_pos(&self) -> (i32, i32) {
        (60, 200)
    }

    fn tick(&mut self, dt: f32, io: &mut Io) {
        let dt = dt.min(5.0);
        self.day = day_number(io.now.year, io.now.month, io.now.day);
        let ev = self.pomo.tick(dt);
        self.emit(io, ev);
        for e in self.count.tick(dt) {
            self.sounds(&[e]);
            io.send(e.kind(), "");
        }
    }

    fn draw(&mut self, p: &mut Painter) {
        let tab = |p: &mut Painter, id, x, label: &str, on: bool| {
            p.button(id, x, 10.0, 86.0, 24.0, label, if on { with_alpha(ACCENT, 0.55) } else { BUTTON });
        };
        tab(p, TAB_POMO, 14.0, "Pomodoro", self.mode == Mode::Pomodoro);
        tab(p, TAB_COUNT, 106.0, "Timer", self.mode == Mode::Countdown);
        let (left, running) = match self.mode {
            Mode::Pomodoro => (self.pomo.left, self.pomo.running),
            Mode::Countdown => (self.count.left, self.count.running),
        };
        let heading = match self.mode {
            Mode::Pomodoro => match self.pomo.phase {
                Phase::Focus => format!("FOCUS {} of {}", self.pomo.position_in_cycle(), self.pomo.every),
                Phase::Short => "SHORT BREAK".to_string(),
                Phase::Long => "LONG BREAK".to_string(),
            },
            Mode::Countdown => "COUNTDOWN".to_string(),
        };
        let colour = match (self.mode, self.pomo.phase) {
            (Mode::Pomodoro, Phase::Focus) => WARM,
            (Mode::Pomodoro, _) => GOOD,
            _ => ACCENT,
        };
        p.dyn_centered(W * 0.5, 44.0, &heading, 13.0, colour);
        let time = clock_text(left);
        p.dyn_centered(W * 0.5, 60.0, &time, 46.0, if running { TEXT } else { with_alpha(TEXT, 0.7) });
        let frac = match self.mode {
            Mode::Pomodoro => self.pomo.progress(),
            Mode::Countdown => 1.0 - self.count.left / self.count.set.max(1.0),
        };
        p.bar(18.0, 116.0, W - 36.0, 6.0, frac, colour);
        match self.mode {
            Mode::Pomodoro => {
                p.button(GO, 14.0, 138.0, 96.0, 30.0, if running { "Pause" } else { "Start" }, with_alpha(colour, 0.7));
                p.button(RESET, 116.0, 138.0, 62.0, 30.0, "Reset", BUTTON);
                p.button(SKIP, 184.0, 138.0, 62.0, 30.0, "Skip", BUTTON);
                // dots: finished focus stretches in this cycle
                let every = self.pomo.every.max(1);
                let shown = self.pomo.filled_in_cycle();
                for i in 0..every {
                    let x = W * 0.5 - (every as f32 * 14.0) * 0.5 + i as f32 * 14.0 + 3.0;
                    p.rect(x, 178.0, 8.0, 8.0, 4.0, if i < shown { WARM } else { [1.0, 1.0, 1.0, 0.15] });
                }
                if !running {
                    for (x, label, secs, less, more) in [(14.0, "focus", self.pomo.focus, FOCUS_LESS, FOCUS_MORE), (134.0, "break", self.pomo.short, BREAK_LESS, BREAK_MORE)] {
                        p.button(less, x, 192.0, 24.0, 20.0, "-", BUTTON);
                        p.dyn_centered(x + 56.0, 193.0, &format!("{label} {}", (secs / 60.0).round()), 13.0, DIM);
                        p.button(more, x + 88.0, 192.0, 24.0, 20.0, "+", BUTTON);
                    }
                }
            }
            Mode::Countdown => {
                p.button(GO, 14.0, 138.0, 96.0, 30.0, if running { "Pause" } else { "Start" }, with_alpha(ACCENT, 0.7));
                p.button(RESET, 116.0, 138.0, 62.0, 30.0, "Reset", BUTTON);
                if !running {
                    for (i, (id, label)) in [(MINUS5, "-5"), (MINUS1, "-1"), (PLUS1, "+1"), (PLUS5, "+5")].into_iter().enumerate() {
                        p.button(id, 14.0 + i as f32 * 61.0, 172.0, 55.0, 22.0, label, BUTTON);
                    }
                }
            }
        }
        let (n, minutes) = self.history.today(self.day);
        let (week, _) = self.history.week(self.day);
        let tally = format!("today {n} done, {}   7 days: {week}", hours_text(minutes));
        p.dyn_centered(W * 0.5, 220.0, &tally, 13.0, if n > 0 { TEXT } else { DIM });
    }

    fn take_unsaved(&mut self) -> bool {
        std::mem::take(&mut self.unsaved)
    }

    fn click(&mut self, id: u32, io: &mut Io) {
        match id {
            TAB_POMO => self.mode = Mode::Pomodoro,
            TAB_COUNT => self.mode = Mode::Countdown,
            GO => self.go(io),
            RESET => self.reset(io),
            SKIP => self.skip(io),
            MINUS5 => self.count.adjust(-5),
            MINUS1 => self.count.adjust(-1),
            PLUS1 => self.count.adjust(1),
            PLUS5 => self.count.adjust(5),
            FOCUS_LESS => self.adjust_length(Phase::Focus, -1),
            FOCUS_MORE => self.adjust_length(Phase::Focus, 1),
            BREAK_LESS => self.adjust_length(Phase::Short, -1),
            BREAK_MORE => self.adjust_length(Phase::Short, 1),
            _ => {}
        }
    }

    fn tray_items(&self) -> Vec<(u32, String)> {
        vec![(T_GO, "Start / pause".into()), (T_RESET, "Reset".into()), (T_SKIP, "Skip to the next phase".into()), (T_MUSIC, "Focus and break music on / off".into())]
    }

    fn tray_selected(&mut self, id: u32, io: &mut Io) {
        match id {
            T_GO => self.go(io),
            T_RESET => self.reset(io),
            T_SKIP => self.skip(io),
            T_MUSIC => {
                self.soundtrack = !self.soundtrack;
                if self.soundtrack {
                    self.start_music_if_needed();
                    match (self.pomo.running, self.pomo.phase) {
                        (true, Phase::Focus) => self.music.play("focus"),
                        (true, _) => self.music.play("break"),
                        _ => {}
                    }
                    io.send("timer-soundtrack", "on");
                } else {
                    self.music.stop(2.0);
                }
            }
            _ => {}
        }
    }

    fn load(&mut self, s: &Settings) {
        let minutes = |k: &str, d: f32| s.get_f32(k).filter(|m| (1.0..=180.0).contains(m)).unwrap_or(d) * 60.0;
        self.pomo.focus = minutes("focus_min", 25.0);
        self.pomo.short = minutes("short_min", 5.0);
        self.pomo.long = minutes("long_min", 15.0);
        self.pomo.every = s.get_i64("every").filter(|n| (1..=12).contains(n)).unwrap_or(4) as u32;
        if !self.pomo.running && self.pomo.phase == Phase::Focus {
            self.pomo.left = self.pomo.focus;
        }
        if let Some(m) = s.get_f32("countdown_min").filter(|m| (1.0..=99.0).contains(m)) {
            self.count.set = m.round() * 60.0;
            self.count.left = self.count.set;
        }
        self.soundtrack = s.get_bool("soundtrack").unwrap_or(false);
        self.history = s.get("history").map(History::parse).unwrap_or_default();
        if s.get("mode") == Some("countdown") {
            self.mode = Mode::Countdown;
        }
    }

    fn store(&self, s: &mut Settings) {
        s.set("focus_min", self.pomo.focus / 60.0);
        s.set("short_min", self.pomo.short / 60.0);
        s.set("long_min", self.pomo.long / 60.0);
        s.set("every", self.pomo.every);
        s.set("countdown_min", (self.count.set / 60.0).round());
        s.set("soundtrack", self.soundtrack);
        s.set("history", self.history.to_text());
        s.set("mode", if self.mode == Mode::Countdown { "countdown" } else { "pomodoro" });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{clock::Now, frame::{WidgetApp, test_support::*}};
    use vexlo::{app::App, bus, input::UiEvent};

    fn run(p: &mut Pomodoro, seconds: f32) -> Vec<Ev> {
        let mut all = vec![];
        let mut t = 0.0;
        while t < seconds {
            all.extend(p.tick(1.0));
            t += 1.0;
        }
        all
    }

    #[test]
    fn a_focus_stretch_ends_in_a_break_that_starts_by_itself_and_the_next_focus_waits() {
        let mut p = Pomodoro { focus: 10.0, short: 4.0, long: 6.0, every: 2, left: 10.0, ..Default::default() };
        assert!(run(&mut p, 30.0).is_empty(), "nothing happens until it is started");
        assert_eq!(p.start_pause(), vec![Ev::FocusStart]);
        assert!(run(&mut p, 9.0).is_empty());
        assert_eq!(run(&mut p, 1.0), vec![Ev::FocusDone, Ev::BreakStart]);
        assert_eq!((p.phase, p.running, p.done), (Phase::Short, true, 1));
        assert_eq!(run(&mut p, 4.0), vec![Ev::BreakOver]);
        assert_eq!((p.phase, p.running, p.left), (Phase::Focus, false, 10.0), "waiting to be started");
        // the second stretch is followed by the long break
        p.start_pause();
        assert_eq!(run(&mut p, 10.0), vec![Ev::FocusDone, Ev::BreakStart]);
        assert_eq!((p.phase, p.left), (Phase::Long, 6.0));
        assert_eq!(p.position_in_cycle(), 2);
        run(&mut p, 6.0);
        assert_eq!(p.position_in_cycle(), 1, "a new cycle begins");
    }

    #[test]
    fn pausing_resuming_resetting_and_skipping_say_what_they_did() {
        let mut p = Pomodoro { focus: 10.0, left: 10.0, ..Default::default() };
        p.start_pause();
        run(&mut p, 3.0);
        assert_eq!(p.left, 7.0);
        assert_eq!(p.start_pause(), vec![Ev::FocusPause]);
        assert!(run(&mut p, 5.0).is_empty() && p.left == 7.0, "paused time does not pass");
        assert_eq!(p.start_pause(), vec![Ev::FocusStart], "resuming says so, so the pets go quiet again");
        assert_eq!(p.reset(), vec![Ev::FocusPause]);
        assert_eq!((p.left, p.running), (10.0, false));
        assert!(p.reset().is_empty());
        // skipping a focus stretch starts a break but does not count it
        p.start_pause();
        assert_eq!(p.skip(), vec![Ev::FocusPause, Ev::BreakStart]);
        assert_eq!((p.phase, p.done, p.running), (Phase::Short, 0, true));
        assert_eq!(p.skip(), vec![Ev::BreakOver]);
        assert_eq!((p.phase, p.running), (Phase::Focus, false));
    }

    #[test]
    fn the_countdown_is_set_by_the_minute_only_while_stopped_and_rings_once() {
        let mut c = Countdown::default();
        c.adjust(5);
        assert_eq!(c.set, 600.0);
        c.adjust(-20);
        assert_eq!(c.set, 60.0, "never below a minute");
        c.adjust(500);
        assert_eq!(c.set, Countdown::MAX);
        c.set = 3.0;
        c.left = 3.0;
        c.start_pause();
        c.adjust(5);
        assert_eq!(c.set, 3.0, "locked while running");
        assert!(c.tick(2.0).is_empty());
        assert_eq!(c.tick(2.0), vec![Ev::TimerDone]);
        assert!(c.tick(5.0).is_empty(), "it rang once and stopped");
        assert_eq!((c.running, c.left), (false, 0.0));
        c.start_pause();
        assert_eq!(c.left, 3.0, "starting again begins a fresh countdown");
    }

    #[test]
    fn times_read_as_minutes_and_hours_and_round_up() {
        assert_eq!(clock_text(25.0 * 60.0), "25:00");
        assert_eq!(clock_text(0.2), "00:01");
        assert_eq!(clock_text(0.0), "00:00");
        assert_eq!(clock_text(3725.0), "1:02:05");
        assert_eq!(clock_text(-4.0), "00:00");
    }

    fn app(dir: Option<std::path::PathBuf>) -> WidgetApp {
        let mut a = WidgetApp::new(Box::new(TimerBody::default()), 1.0, Settings::in_memory(), dir);
        a.now_source = || Now { year: 2026, month: 12, day: 14, hour: 9, minute: 0, second: 0 };
        a
    }

    #[test]
    fn the_buttons_drive_the_timer_draw_it_and_tell_the_board() {
        let dir = std::env::temp_dir().join(format!("vexlo-timer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut l = bus::Listener::open(&dir);
        l.ignore_own = false;
        let mut a = app(Some(dir.clone()));
        let (_, shared) = frame_of(&mut a);
        assert_eq!(click_at(&shared, (60.0, 150.0)), Some(GO));
        a.event(UiEvent::Click(GO));
        a.tick(1.0);
        a.event(UiEvent::Click(GO));
        a.event(UiEvent::Click(TAB_COUNT));
        a.event(UiEvent::Click(PLUS5));
        a.event(UiEvent::Click(GO));
        a.tick(1.0);
        let kinds: Vec<String> = l.poll().into_iter().map(|m| m.kind).collect();
        assert_eq!(kinds, ["focus-start", "focus-pause"]);
        let (sprites, _) = frame_of(&mut a);
        assert!(sprites.len() > 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn it_remembers_its_lengths_and_ignores_silly_ones() {
        let mut s = Settings::in_memory();
        s.set("focus_min", 50);
        s.set("short_min", 0);
        s.set("every", 3);
        s.set("mode", "countdown");
        s.set("countdown_min", 12);
        let mut b = TimerBody::default();
        b.load(&s);
        assert_eq!((b.pomo.focus, b.pomo.short, b.pomo.every, b.pomo.left), (3000.0, 300.0, 3, 3000.0));
        assert_eq!((b.mode, b.count.set), (Mode::Countdown, 720.0));
        let mut t = Settings::in_memory();
        b.store(&mut t);
        assert_eq!(t.get_f32("focus_min"), Some(50.0));
        assert_eq!(t.get("mode"), Some("countdown"));
    }

    fn new_io() -> Io {
        Io { now: Now { year: 2026, month: 12, day: 14, hour: 9, minute: 0, second: 0 }, out: vec![] }
    }

    fn voices(m: &cstlo_audio::Music) -> usize {
        m.with(|e| {
            e.render(&mut vec![0.0; 2 * 400]);
            e.voice_count()
        })
        .unwrap()
    }

    #[test]
    fn it_chimes_when_a_session_ends_and_rings_the_countdown_and_is_quiet_when_silent() {
        let music = cstlo_audio::Music::from_engine(cstlo_audio::Engine::with_sfx(8000));
        let mut b = TimerBody { music: music.clone(), ..TimerBody::default() };
        b.pomo.focus = 2.0;
        b.pomo.left = 2.0;
        let mut io = new_io();
        b.go(&mut io);
        b.tick(1.0, &mut io);
        assert_eq!(voices(&music), 0, "nothing mid-session");
        b.tick(1.5, &mut io);
        assert_eq!(voices(&music), 1, "the chime");
        b.mode = Mode::Countdown;
        b.count.set = 3.0;
        b.count.left = 3.0;
        b.count.start_pause();
        b.tick(3.5, &mut io);
        assert!(voices(&music) >= 1, "the alarm");
        // a timer without a sound card behaves the same, silently
        let mut q = TimerBody::default();
        q.pomo.focus = 1.0;
        q.pomo.left = 1.0;
        let mut io2 = new_io();
        q.go(&mut io2);
        q.tick(1.5, &mut io2);
        assert!(io2.out.iter().any(|m| m.0 == "focus-done"));
    }

    #[test]
    fn the_soundtrack_is_off_until_asked_for_then_follows_focus_and_breaks_and_is_remembered() {
        let mut b = TimerBody::default();
        let mut s = Settings::in_memory();
        b.load(&s);
        assert!(!b.soundtrack);
        let mut io = new_io();
        b.tray_selected(T_MUSIC, &mut io);
        assert!(b.soundtrack);
        b.store(&mut s);
        let mut again = TimerBody::default();
        again.load(&s);
        assert!(again.soundtrack);
        // with music loaded: starting a session plays the focus track
        let mut m = cstlo_audio::Engine::with_builtin(8000);
        m.set_volume(0.5);
        let music = cstlo_audio::Music::from_engine(m);
        let mut c = TimerBody { music: music.clone(), soundtrack: true, music_loading: true, ..TimerBody::default() };
        c.go(&mut io);
        voices(&music);
        assert_eq!(music.playing().as_deref(), Some("focus"));
        c.skip(&mut io); // pauses, then starts a break
        voices(&music);
        for _ in 0..40 {
            voices(&music);
            music.with(|e| e.render(&mut vec![0.0; 2 * 8000]));
        }
        assert_eq!(music.playing().as_deref(), Some("break"));
        b.tray_selected(T_MUSIC, &mut io);
        assert!(!b.soundtrack);
    }

    #[test]
    fn finished_stretches_are_tallied_by_day_saved_and_forgotten_after_a_week() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2024, 3, 1) - day_number(2024, 2, 28), 2);
        assert_eq!(day_number(2027, 1, 1) - day_number(2026, 12, 31), 1);
        let mut b = TimerBody::default();
        b.pomo.focus = 60.0;
        b.pomo.left = 60.0;
        let mut io = new_io();
        b.go(&mut io);
        for _ in 0..70 {
            b.tick(1.0, &mut io);
        }
        let day = day_number(2026, 12, 14);
        assert_eq!(b.history.today(day), (1, 1));
        assert!(b.take_unsaved() && !b.take_unsaved());
        b.history.add(day - 6, 25);
        b.history.add(day, 25);
        assert_eq!(b.history.week(day), (3, 51));
        let mut s = Settings::in_memory();
        b.store(&mut s);
        let mut c = TimerBody::default();
        c.load(&s);
        assert_eq!(c.history, b.history);
        c.history.add(day + 1, 25);
        assert_eq!(c.history.days.len(), 2, "the day a week back has dropped off");
        assert!(History::parse("junk,1:2,").days.is_empty());
    }

    #[test]
    fn lengths_change_only_while_stopped_and_stay_sensible() {
        let mut b = TimerBody::default();
        let mut io = new_io();
        b.click(FOCUS_MORE, &mut io);
        b.click(BREAK_LESS, &mut io);
        assert_eq!((b.pomo.focus, b.pomo.short, b.pomo.left), (1800.0, 240.0, 1800.0));
        for _ in 0..40 {
            b.click(FOCUS_LESS, &mut io);
            b.click(BREAK_LESS, &mut io);
        }
        assert_eq!((b.pomo.focus, b.pomo.short), (300.0, 60.0));
        b.click(GO, &mut io);
        b.click(FOCUS_MORE, &mut io);
        assert_eq!(b.pomo.focus, 300.0, "locked while running");
        b.tick(5.0, &mut io);
        b.click(GO, &mut io);
        b.click(FOCUS_MORE, &mut io);
        assert_eq!((b.pomo.focus, b.pomo.left), (600.0, 295.0), "a paused stretch keeps what is left");
    }
}
