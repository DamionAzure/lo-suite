//! The music widget: a now-playing panel for the built-in cstlo-audio tracks (focus, break, explore, battle) with
//! play/stop, next and previous, volume, "energy" (how many layers of the track are heard), a level meter and the
//! place in the bar. It can follow the timer widget: focus music while focusing, break music in breaks.
//!
//! It plays only the built-in music; it does not see or control other players on the computer.
use crate::frame::{ACCENT, BODY_ID, BUTTON, Body, DIM, GOOD, Io, Painter, TEXT, WARM, with_alpha};
use cstlo_audio::Music;
use vexlo::settings::Settings;

pub const TRACKS: [(&str, &str); 4] = [("focus", "Focus"), ("break", "Break"), ("explore", "Explore"), ("battle", "Battle")];

const W: f32 = 260.0;
const PREV: u32 = BODY_ID;
const PLAY: u32 = BODY_ID + 1;
const NEXT: u32 = BODY_ID + 2;
const VOL_DOWN: u32 = BODY_ID + 3;
const VOL_UP: u32 = BODY_ID + 4;
const LESS: u32 = BODY_ID + 5;
const MORE: u32 = BODY_ID + 6;
const T_PLAY: u32 = 100;
const T_NEXT: u32 = 101;
const T_FOLLOW: u32 = 102;

pub struct MusicBody {
    music: Music,
    pub track: usize,
    pub on: bool,
    /// Master volume in tenths, 0 to 10.
    pub volume: u8,
    /// Energy in fifths, 0 to 5.
    pub energy: u8,
    pub follow_timer: bool,
    /// The timer says it is playing its own soundtrack for its next event, so following that would play two at once.
    timer_has_music: bool,
    loading: bool,
    levels: Vec<f32>,
    since: f32,
    beat: Option<(u32, u32)>,
    ready: bool,
}

impl MusicBody {
    pub fn new(music: Music) -> MusicBody {
        MusicBody { music, track: 0, on: false, volume: 6, energy: 3, follow_timer: true, timer_has_music: false, loading: false, levels: vec![], since: 0.0, beat: None, ready: false }
    }

    /// Start rendering the built-in tracks (a couple of seconds, on another thread).
    pub fn prepare(&mut self) {
        if !self.loading {
            self.loading = true;
            self.apply_levels();
            self.music.load_builtin_in_background();
        }
    }

    fn apply_levels(&self) {
        let (v, e) = (self.volume as f32 / 10.0, self.energy as f32 / 5.0);
        self.music.with(|engine| {
            engine.set_volume(v);
            engine.set_intensity(e);
        });
    }

    fn start(&mut self) {
        self.on = true;
        self.prepare();
        // if the tracks are still being made, the engine remembers this and starts when they arrive
        self.music.play(TRACKS[self.track].0);
    }

    fn stop(&mut self) {
        self.on = false;
        self.music.stop(2.0);
    }

    fn select(&mut self, track: usize) {
        self.track = track % TRACKS.len();
        if self.on {
            self.music.play(TRACKS[self.track].0);
        }
    }

    fn select_named(&mut self, name: &str) {
        if let Some(i) = TRACKS.iter().position(|t| t.0 == name) {
            self.track = i;
            self.start();
        }
    }

    fn status(&self) -> &'static str {
        if !self.music.is_active() {
            "muted or no sound device"
        } else if !self.on {
            "stopped"
        } else if !self.ready {
            "getting the music ready..."
        } else {
            "playing"
        }
    }
}

impl Body for MusicBody {
    fn name(&self) -> &'static str {
        "music"
    }

    fn size(&self) -> (u32, u32) {
        (W as u32, 226)
    }

    fn default_pos(&self) -> (i32, i32) {
        (330, 60)
    }

    fn tick(&mut self, dt: f32, _io: &mut Io) {
        self.since += dt;
        if self.since < 0.05 {
            return;
        }
        self.since = 0.0;
        let now = self.music.with(|e| (e.level(), e.position(), !e.track_names().is_empty()));
        let (level, position, ready) = now.unwrap_or((0.0, None, false));
        self.ready = ready;
        self.beat = position.map(|(_, beat, _)| (beat, 4));
        self.levels.push(if self.on { level } else { level * 0.5 });
        if self.levels.len() > 60 {
            self.levels.remove(0);
        }
    }

    fn draw(&mut self, p: &mut Painter) {
        p.text(18.0, 10.0, "NOW PLAYING", 12.0, DIM);
        let name = TRACKS[self.track].1;
        p.dyn_text(18.0, 28.0, name, 28.0, if self.on { TEXT } else { with_alpha(TEXT, 0.6) });
        p.dyn_text(18.0, 62.0, self.status(), 13.0, if self.on && self.ready { GOOD } else { DIM });
        // the beat of the bar, top right
        if let (true, Some((beat, of))) = (self.on, self.beat) {
            for i in 0..of {
                p.rect(W - 74.0 + i as f32 * 15.0, 34.0, 9.0, 9.0, 4.5, if i == beat % of { ACCENT } else { [1.0, 1.0, 1.0, 0.15] });
            }
        }
        p.rect(18.0, 82.0, W - 36.0, 38.0, 6.0, [1.0, 1.0, 1.0, 0.06]);
        p.spark(20.0, 84.0, W - 40.0, 34.0, &self.levels, with_alpha(ACCENT, 0.9));
        p.button(PREV, 18.0, 128.0, 62.0, 30.0, "Prev", BUTTON);
        p.button(PLAY, 86.0, 128.0, 88.0, 30.0, if self.on { "Stop" } else { "Play" }, with_alpha(if self.on { WARM } else { ACCENT }, 0.7));
        p.button(NEXT, 180.0, 128.0, 62.0, 30.0, "Next", BUTTON);
        for (row, label, value, down, up) in [(0, "Volume", format!("{}%", self.volume as u32 * 10), VOL_DOWN, VOL_UP), (1, "Energy", format!("{} / 5", self.energy), LESS, MORE)] {
            let y = 168.0 + row as f32 * 26.0;
            p.text(18.0, y + 2.0, label, 13.0, DIM);
            p.button(down, 92.0, y, 34.0, 22.0, "-", BUTTON);
            p.dyn_centered(167.0, y + 2.0, &value, 14.0, TEXT);
            p.button(up, 208.0, y, 34.0, 22.0, "+", BUTTON);
        }
    }

    fn click(&mut self, id: u32, _io: &mut Io) {
        match id {
            PREV => self.select(self.track + TRACKS.len() - 1),
            NEXT => self.select(self.track + 1),
            PLAY if self.on => self.stop(),
            PLAY => self.start(),
            VOL_DOWN => self.volume = self.volume.saturating_sub(1),
            VOL_UP => self.volume = (self.volume + 1).min(10),
            LESS => self.energy = self.energy.saturating_sub(1),
            MORE => self.energy = (self.energy + 1).min(5),
            _ => return,
        }
        if (VOL_DOWN..=MORE).contains(&id) {
            self.apply_levels();
        }
    }

    fn heard(&mut self, kind: &str, _text: &str, _io: &mut Io) {
        if kind == "timer-soundtrack" {
            // sent just before an event the timer is making its own music for
            self.timer_has_music = true;
            if self.on && self.follow_timer {
                self.stop();
            }
            return;
        }
        if !matches!(kind, "focus-start" | "break-start" | "focus-pause" | "break-over") {
            return;
        }
        if std::mem::take(&mut self.timer_has_music) || !self.follow_timer {
            return;
        }
        match kind {
            "focus-start" => self.select_named("focus"),
            "break-start" => self.select_named("break"),
            "focus-pause" | "break-over" => self.stop(),
            _ => {}
        }
    }

    fn tray_items(&self) -> Vec<(u32, String)> {
        vec![(T_PLAY, "Play / stop".into()), (T_NEXT, "Next track".into()), (T_FOLLOW, format!("Follow the timer: {}", if self.follow_timer { "on" } else { "off" }))]
    }

    fn tray_selected(&mut self, id: u32, io: &mut Io) {
        match id {
            T_PLAY => self.click(PLAY, io),
            T_NEXT => self.click(NEXT, io),
            T_FOLLOW => self.follow_timer = !self.follow_timer,
            _ => {}
        }
    }

    fn load(&mut self, s: &Settings) {
        self.track = s.get("track").and_then(|n| TRACKS.iter().position(|t| t.0 == n)).unwrap_or(0);
        self.volume = s.get_i64("volume").filter(|v| (0..=10).contains(v)).unwrap_or(6) as u8;
        self.energy = s.get_i64("energy").filter(|v| (0..=5).contains(v)).unwrap_or(3) as u8;
        self.follow_timer = s.get_bool("follow_timer").unwrap_or(true);
        // never starts playing by itself
    }

    fn store(&self, s: &mut Settings) {
        s.set("track", TRACKS[self.track].0);
        s.set("volume", self.volume);
        s.set("energy", self.energy);
        s.set("follow_timer", self.follow_timer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{clock::Now, frame::{WidgetApp, test_support::*}};
    use vexlo::app::App;

    fn io() -> Io {
        Io { now: Now { year: 2026, month: 1, day: 1, hour: 0, minute: 0, second: 0 }, out: vec![] }
    }

    fn render(m: &Music, seconds: f32) {
        m.with(|e| e.render(&mut vec![0.0; (seconds * e.rate() as f32) as usize * 2]));
    }

    fn ready() -> (MusicBody, Music) {
        let m = Music::from_engine(cstlo_audio::Engine::with_builtin(8000));
        let mut b = MusicBody::new(m.clone());
        b.loading = true; // already loaded
        (b, m)
    }

    #[test]
    fn play_next_and_stop_drive_the_engine_and_the_meter_moves() {
        let (mut b, m) = ready();
        let mut io = io();
        b.click(PLAY, &mut io);
        render(&m, 4.0);
        assert_eq!(m.playing().as_deref(), Some("focus"));
        b.tick(0.1, &mut io);
        assert_eq!(b.status(), "playing");
        assert!(b.levels.last().copied().unwrap() > 0.01, "{:?}", b.levels);
        b.click(NEXT, &mut io);
        render(&m, 12.0);
        assert_eq!(m.playing().as_deref(), Some("break"));
        b.click(PREV, &mut io);
        b.click(PREV, &mut io);
        assert_eq!(TRACKS[b.track].0, "battle", "previous wraps round");
        b.click(PLAY, &mut io);
        render(&m, 12.0);
        assert_eq!(m.playing(), None);
    }

    #[test]
    fn volume_and_energy_stay_in_range_and_are_remembered() {
        let (mut b, m) = ready();
        let mut io = io();
        for _ in 0..20 {
            b.click(VOL_UP, &mut io);
            b.click(LESS, &mut io);
        }
        assert_eq!((b.volume, b.energy), (10, 0));
        b.click(MORE, &mut io);
        render(&m, 3.0);
        assert!((m.with(|e| e.intensity()).unwrap() - 0.2).abs() < 1e-6);
        let mut s = Settings::in_memory();
        b.store(&mut s);
        let mut c = MusicBody::new(Music::silent());
        c.load(&s);
        assert_eq!((c.volume, c.energy, c.on), (10, 1, false));
    }

    #[test]
    fn it_follows_the_timer_unless_the_timer_has_its_own_music_or_it_is_told_not_to() {
        let (mut b, _m) = ready();
        let mut io = io();
        b.heard("focus-start", "", &mut io);
        assert!(b.on && TRACKS[b.track].0 == "focus");
        b.heard("break-start", "", &mut io);
        assert!(b.on && TRACKS[b.track].0 == "break");
        b.heard("break-over", "", &mut io);
        assert!(!b.on);
        b.heard("timer-soundtrack", "on", &mut io);
        b.heard("focus-start", "", &mut io);
        assert!(!b.on);
        b.heard("focus-start", "", &mut io);
        assert!(b.on, "the note was for one event only");
        b.click(PLAY, &mut io);
        b.tray_selected(T_FOLLOW, &mut io);
        b.heard("focus-start", "", &mut io);
        assert!(!b.on);
    }

    #[test]
    fn a_silent_widget_draws_says_so_and_accepts_every_click() {
        let mut a = WidgetApp::new(Box::new(MusicBody::new(Music::silent())), 1.0, Settings::in_memory(), None);
        let (sprites, shared) = frame_of(&mut a);
        assert!(sprites.len() > 30);
        assert_eq!(click_at(&shared, (130.0, 143.0)), Some(PLAY));
        a.event(vexlo::input::UiEvent::Click(PLAY));
        a.tick(0.2);
    }
}
