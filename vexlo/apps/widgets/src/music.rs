//! The music widget: a now-playing panel with play/pause, next and previous, volume and a level meter. It plays
//! two things:
//!
//! * your own music files (MP3, FLAC, WAV, M4A, Ogg and so on, and the sound of MP4 and WebM videos): drop files or
//!   folders on it, or choose them from the right-click menu. With them come the title, artist, a place bar to jump
//!   about in, shuffle and repeat;
//! * the built-in cstlo-audio tracks (focus, break, explore, battle), with "energy" (how many layers of a track are
//!   heard) and the place in the bar. These can follow the timer widget: focus music while focusing, break music
//!   in breaks.
//!
//! It does not see or control other players on the computer.
use crate::case_art::{FileSleeve, Sleeve};
use crate::dialog::{self, Pick};
use crate::frame::{ACCENT, BODY_ID, BUTTON, Body, DIM, GOOD, Io, Painter, TEXT, WARM, with_alpha};
use crate::playlist::{self, Playlist, Repeat};
use cstlo_audio::Music;
use cstlo_audio::stream::{self, FileHandle, Info};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MediaKeyCode};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use vexlo::{input::Input, settings::Settings};

pub const TRACKS: [(&str, &str); 4] = [("focus", "Focus"), ("break", "Break"), ("explore", "Explore"), ("battle", "Battle")];

const W: f32 = 260.0;
pub(crate) const PREV: u32 = BODY_ID;
pub(crate) const PLAY: u32 = BODY_ID + 1;
pub(crate) const NEXT: u32 = BODY_ID + 2;
pub(crate) const VOL_DOWN: u32 = BODY_ID + 3;
pub(crate) const VOL_UP: u32 = BODY_ID + 4;
pub(crate) const LESS: u32 = BODY_ID + 5;
pub(crate) const MORE: u32 = BODY_ID + 6;
const T_PLAY: u32 = 100;
const T_NEXT: u32 = 101;
const T_FOLLOW: u32 = 102;
pub(crate) const SEEK: u32 = BODY_ID + 20;
pub(crate) const OPEN: u32 = BODY_ID + 21;
pub(crate) const SOUNDTRACK: u32 = BODY_ID + 22;
pub(crate) const SHUFFLE: u32 = BODY_ID + 23;
pub(crate) const REPEAT: u32 = BODY_ID + 24;
const T_OPEN: u32 = 110;
const T_FOLDER: u32 = 111;
const T_MUSIC_DIR: u32 = 112;
const T_BUILTIN: u32 = 113;
const T_MINE: u32 = 114;
const T_SHUFFLE: u32 = 115;
const T_REPEAT: u32 = 116;

/// Your own music, while it is what is playing.
struct Own {
    list: Playlist,
    /// The file on the engine's deck.
    handle: Option<FileHandle>,
    /// What it says about itself, once that has been read.
    info: Info,
    known: bool,
    /// Files in a row that could not be played.
    failures: usize,
}

fn file_name(p: &Path) -> String {
    p.file_stem().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}

/// A file's name for a list that is already numbered: "02 Low Tide" in second place is just "Low Tide".
fn row_title(p: &Path, number: usize) -> String {
    let name = file_name(p);
    let digits = name.chars().take_while(char::is_ascii_digit).count();
    if name[..digits].parse() == Ok(number) {
        let rest = name[digits..].trim_start_matches([' ', '.', '-', '_', ')']);
        if !rest.is_empty() && rest.len() < name.len() - digits {
            return rest.to_string();
        }
    }
    name
}

/// `3:07`, or `1:02:45`.
pub(crate) fn clock_time(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// As much of `text` as fits in `max` pixels, with dots if that is not all of it.
pub(crate) fn fit(p: &mut Painter, text: &str, px: f32, max: f32) -> String {
    let text: String = text.chars().filter(|c| !c.is_control()).take(120).collect();
    if p.dyn_width(&text, px) <= max {
        return text;
    }
    let mut cut: String = text;
    while !cut.is_empty() && p.dyn_width(&format!("{cut}..."), px) > max {
        cut.pop();
    }
    format!("{}...", cut.trim_end())
}

/// The folder the system keeps music in, if it is there.
fn music_folder() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join("Music")).filter(|p| p.is_dir())
}

fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}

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
    own: Option<Own>,
    /// Where the list of your files is kept between runs.
    list_file: Option<PathBuf>,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Counts the files put on, so that others can tell that there is a new one.
    serial: usize,
    /// Dropped on the window and not yet opened (several arrive one after another).
    dropped: Vec<PathBuf>,
    pub(crate) hovering: bool,
    /// The system's "open" window, while it is up.
    picking: Option<Receiver<Vec<PathBuf>>>,
    /// What the pets were last told (that there is music), and how long until it is said again.
    told: bool,
    tell_in: f32,
    /// Something to say for a few seconds.
    pub(crate) notice: Option<(&'static str, f32)>,
    pressed: (f32, f32),
    /// Where the place bar was last drawn: left and width.
    bar: (f32, f32),
    unsaved: bool,
}

impl MusicBody {
    pub fn new(music: Music) -> MusicBody {
        MusicBody {
            music,
            track: 0,
            on: false,
            volume: 6,
            energy: 3,
            follow_timer: true,
            timer_has_music: false,
            loading: false,
            levels: vec![],
            since: 0.0,
            beat: None,
            ready: false,
            own: None,
            list_file: None,
            shuffle: false,
            repeat: Repeat::All,
            serial: 0,
            dropped: vec![],
            hovering: false,
            picking: None,
            told: false,
            tell_in: 0.0,
            notice: None,
            pressed: (0.0, 0.0),
            bar: (0.0, 1.0),
            unsaved: false,
        }
    }

    /// Keep the list of your files here between runs.
    pub fn keep_list_in(&mut self, file: PathBuf) {
        self.list_file = Some(file);
    }

    /// Is it your own music, rather than the built-in tracks?
    pub fn is_own(&self) -> bool {
        self.own.is_some()
    }

    /// Open these on the next tick, after whatever was remembered has been loaded.
    pub fn play_soon(&mut self, paths: &[PathBuf]) {
        self.dropped.extend_from_slice(paths);
    }

    /// Play these files, folders and playlists, in place of whatever is playing.
    pub fn open(&mut self, paths: &[PathBuf]) {
        let tracks = playlist::find(paths);
        if tracks.is_empty() {
            self.notice = Some(("no music files there", 4.0));
            return;
        }
        if let Some(file) = &self.list_file {
            let _ = playlist::write_list(file, &tracks);
        }
        if self.own.is_none() {
            self.music.stop(1.0);
        }
        self.own = Some(Own { list: Playlist::new(tracks, self.shuffle, seed()), handle: None, info: Info::default(), known: false, failures: 0 });
        self.on = true;
        self.notice = None;
        self.unsaved = true;
        self.cue();
    }

    /// Put the current file on the deck, playing or held as `on` says.
    fn cue(&mut self) {
        let Some(own) = &mut self.own else { return };
        self.serial += 1;
        (own.handle, own.info, own.known) = (None, Info::default(), false);
        let (Some(path), Some(rate)) = (own.list.current(), self.music.with(|e| e.rate())) else { return };
        let (source, handle) = stream::open(path, rate);
        let paused = !self.on;
        self.music.with(|e| {
            e.play_source(Box::new(source));
            e.pause_source(paused);
        });
        own.handle = Some(handle);
    }

    /// Back to the built-in tracks.
    fn leave_own(&mut self) {
        if self.own.take().is_some() {
            self.music.with(|e| e.stop_source());
            self.on = false;
            self.serial += 1;
            self.unsaved = true;
            self.prepare();
        }
    }

    /// Your files again, as they were left.
    fn return_to_own(&mut self, at: Option<&str>) {
        let tracks = self.list_file.as_deref().map(playlist::read_list).unwrap_or_default();
        if tracks.is_empty() {
            return;
        }
        let mut list = Playlist::new(tracks, self.shuffle, seed());
        if let Some(i) = at.and_then(|at| list.tracks().iter().position(|t| t.to_str() == Some(at))) {
            list.jump(i);
        }
        if self.own.is_none() {
            self.music.stop(1.0);
        }
        self.own = Some(Own { list, handle: None, info: Info::default(), known: false, failures: 0 });
        self.on = false;
        self.cue();
    }

    pub(crate) fn toggle(&mut self) {
        if self.on { self.stop() } else { self.start() }
    }

    pub(crate) fn next(&mut self) {
        match &mut self.own {
            Some(own) => {
                own.list.step(1);
                own.failures = 0;
                self.unsaved = true;
                self.cue();
            }
            None => self.select(self.track + 1),
        }
    }

    pub(crate) fn previous(&mut self) {
        match &mut self.own {
            Some(own) => {
                // part way in, "previous" means from the start of this one
                if let Some(handle) = own.handle.as_ref().filter(|h| h.seconds() > 3.0) {
                    handle.seek(0.0);
                    return;
                }
                own.list.step(-1);
                own.failures = 0;
                self.unsaved = true;
                self.cue();
            }
            None => self.select(self.track + TRACKS.len() - 1),
        }
    }

    pub(crate) fn seek_by(&mut self, seconds: f64) {
        if let Some(h) = self.own.as_ref().and_then(|o| o.handle.as_ref()) {
            h.seek(h.seconds() + seconds);
        }
    }

    /// How far into the file, and how long it is.
    pub(crate) fn place(&self) -> (f64, Option<f64>) {
        match &self.own {
            Some(own) => (own.handle.as_ref().map_or(0.0, FileHandle::seconds), own.info.seconds),
            None => (0.0, None),
        }
    }

    /// The name of what is on: the file's title (or name), or the built-in track.
    pub(crate) fn title(&self) -> String {
        match &self.own {
            Some(own) => own.info.title.clone().unwrap_or_else(|| own.list.current().map(file_name).unwrap_or_default()),
            None => TRACKS[self.track].1.to_string(),
        }
    }

    pub(crate) fn artist(&self) -> Option<String> {
        self.own.as_ref().and_then(|o| o.info.artist.clone())
    }

    /// `3 / 12`.
    pub(crate) fn number(&self) -> Option<String> {
        self.own.as_ref().map(|o| format!("{} / {}", o.list.index() + 1, o.list.len()))
    }

    /// Which "disc" is on: it changes when there is a different thing to play.
    pub(crate) fn disc_number(&self) -> usize {
        match &self.own {
            Some(_) => TRACKS.len() + self.serial,
            None => self.track,
        }
    }

    /// Has the file been looked at (so that its name and picture are known)?
    pub(crate) fn known(&self) -> bool {
        self.own.as_ref().is_none_or(|o| o.known)
    }

    /// What the jewel case prints. The back lists four tracks around the current one, moved by `scroll`.
    pub(crate) fn sleeve(&self, scroll: isize) -> Sleeve {
        let Some(own) = &self.own else { return Sleeve::Builtin(self.track) };
        let first = self.first_row(scroll);
        let rows = own.list.tracks().iter().enumerate().skip(first).take(4).map(|(i, t)| (i + 1, row_title(t, i + 1))).collect();
        Sleeve::File(Box::new(FileSleeve {
            title: self.title(),
            artist: own.info.artist.clone(),
            album: own.info.album.clone(),
            picture: own.info.picture.clone(),
            number: own.list.index() + 1,
            of: own.list.len(),
            rows,
        }))
    }

    /// The list position of the first track on the back.
    fn first_row(&self, scroll: isize) -> usize {
        let Some(own) = &self.own else { return 0 };
        let last = own.list.len().saturating_sub(4) as isize;
        (own.list.index() as isize - 1 + scroll).clamp(0, last) as usize
    }

    /// Move the back's list by a row, no further than its ends. Takes and gives the scroll.
    pub(crate) fn scroll_list(&self, scroll: isize, by: isize) -> isize {
        let Some(own) = &self.own else { return 0 };
        let first = self.first_row(scroll) as isize;
        let last = own.list.len().saturating_sub(4) as isize;
        (first + by).clamp(0, last) - (own.list.index() as isize - 1)
    }

    /// How many rows the back has.
    pub(crate) fn rows(&self) -> usize {
        self.own.as_ref().map_or(TRACKS.len(), |o| o.list.len().min(4))
    }

    /// The name on a row of the back.
    pub(crate) fn row_name(&self, row: usize, scroll: isize) -> String {
        match &self.own {
            Some(own) => {
                let i = self.first_row(scroll) + row;
                own.list.tracks().get(i).map(|p| row_title(p, i + 1)).unwrap_or_default()
            }
            None => TRACKS[row % TRACKS.len()].1.to_string(),
        }
    }

    /// Play what a row of the back names.
    pub(crate) fn pick_row(&mut self, row: usize, scroll: isize) {
        let index = self.first_row(scroll) + row;
        match &mut self.own {
            Some(own) => {
                own.list.jump(index);
                own.failures = 0;
                self.on = true;
                self.unsaved = true;
                self.cue();
            }
            None => self.pick(row),
        }
    }

    pub(crate) fn choose(&mut self, pick: Pick) {
        if self.picking.is_none() {
            self.picking = dialog::open(pick);
            if self.picking.is_none() {
                self.notice = Some(("no file window here: drop files on me", 5.0));
            }
        }
    }

    /// Take in what has been dropped or chosen, and keep your files going.
    fn follow_files(&mut self, dt: f32) {
        if let Some(n) = &mut self.notice {
            n.1 -= dt;
            if n.1 <= 0.0 {
                self.notice = None;
            }
        }
        if !self.dropped.is_empty() {
            let paths = std::mem::take(&mut self.dropped);
            self.open(&paths);
        }
        if let Some(rx) = &self.picking {
            match rx.try_recv() {
                Ok(paths) => {
                    self.picking = None;
                    if !paths.is_empty() {
                        self.open(&paths);
                    }
                }
                Err(TryRecvError::Disconnected) => self.picking = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some(own) = &mut self.own else { return };
        let Some(handle) = own.handle.clone() else { return };
        if !own.known {
            if let Some(info) = handle.info() {
                (own.info, own.known) = (info, true);
            }
        }
        if !self.on {
            return;
        }
        if handle.error().is_some() {
            own.failures += 1;
            if own.failures >= own.list.len().min(20) {
                self.on = false;
                self.notice = Some(("these files cannot be played", 5.0));
            } else {
                own.list.step(1);
                self.cue();
            }
        } else if handle.finished() {
            own.failures = 0;
            self.on = own.list.advance(self.repeat);
            self.unsaved = true;
            self.cue();
        } else if handle.seconds() > 1.0 {
            own.failures = 0;
        }
    }

    /// The place bar, with the time on each side.
    pub(crate) fn draw_place(&mut self, p: &mut Painter, x: f32, y: f32, w: f32) {
        let (at, length) = self.place();
        let (left, right) = (clock_time(at), length.map_or_else(|| "-:--".to_string(), clock_time));
        let (lw, rw) = (p.dyn_width(&left, 12.0), p.dyn_width(&right, 12.0));
        p.dyn_text(x, y + 1.0, &left, 12.0, DIM);
        p.dyn_text(x + w - rw, y + 1.0, &right, 12.0, DIM);
        let (bx, bw) = (x + lw + 8.0, (w - lw - rw - 16.0).max(10.0));
        let frac = length.filter(|l| *l > 0.0).map_or(0.0, |l| (at / l) as f32);
        p.bar(bx, y + 5.0, bw, 6.0, frac, ACCENT);
        self.bar = (bx, bw);
        let s = p.s;
        p.ov.hit(SEEK, (bx * s, y * s), (bw * s, 16.0 * s));
    }

    /// Keys, for all three players. True if it was one of them.
    pub(crate) fn key_press(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return false;
        }
        match key.code {
            KeyCode::Char(' ') | KeyCode::Media(MediaKeyCode::PlayPause) => self.toggle(),
            KeyCode::Media(MediaKeyCode::Play) => {
                if !self.on {
                    self.start();
                }
            }
            KeyCode::Media(MediaKeyCode::Pause | MediaKeyCode::Stop) => {
                if self.on {
                    self.stop();
                }
            }
            KeyCode::Char('n') | KeyCode::Media(MediaKeyCode::TrackNext) => self.next(),
            KeyCode::Char('p') | KeyCode::Media(MediaKeyCode::TrackPrevious) => self.previous(),
            KeyCode::Right => self.seek_by(5.0),
            KeyCode::Left => self.seek_by(-5.0),
            KeyCode::Media(MediaKeyCode::FastForward) => self.seek_by(10.0),
            KeyCode::Media(MediaKeyCode::Rewind) => self.seek_by(-10.0),
            KeyCode::Up => self.set_volume(self.volume.saturating_add(1)),
            KeyCode::Down => self.set_volume(self.volume.saturating_sub(1)),
            KeyCode::Char('o') => self.choose(Pick::Files),
            _ => return false,
        }
        true
    }

    fn set_volume(&mut self, v: u8) {
        self.volume = v.min(10);
        self.apply_levels();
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
        if self.own.is_some() {
            // carry on, or start the file again if it had run out or never got going
            let going = self.own.as_ref().and_then(|o| o.handle.as_ref()).is_some_and(|h| !h.finished() && h.error().is_none());
            if going {
                self.music.with(|e| e.pause_source(false));
            } else {
                self.cue();
            }
            return;
        }
        self.prepare();
        // if the tracks are still being made, the engine remembers this and starts when they arrive
        self.music.play(TRACKS[self.track].0);
    }

    fn stop(&mut self) {
        self.on = false;
        // a file is held where it is; a built-in track fades away
        if self.own.is_some() {
            self.music.with(|e| e.pause_source(true));
        } else {
            self.music.stop(2.0);
        }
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

    /// Play this track (the case's track list).
    pub(crate) fn pick(&mut self, track: usize) {
        self.select(track);
        if !self.on {
            self.start();
        }
    }

    /// Is there a sound device to be heard on?
    pub(crate) fn can_sound(&self) -> bool {
        self.music.is_active()
    }

    pub(crate) fn status(&self) -> &'static str {
        if !self.music.is_active() {
            "muted or no sound device"
        } else if let Some(notice) = self.notice {
            notice.0
        } else if let Some(own) = &self.own {
            if own.handle.as_ref().is_some_and(|h| h.error().is_some()) {
                "cannot play this file"
            } else if !self.on {
                if self.place().0 > 0.05 { "paused" } else { "stopped" }
            } else if !own.known {
                "opening..."
            } else {
                "playing"
            }
        } else if !self.on {
            "stopped"
        } else if !self.ready {
            "getting the music ready..."
        } else {
            "playing"
        }
    }
}

impl MusicBody {
    /// Let the companion pets dance: say there is music every few seconds while it plays, and when it stops.
    fn tell_pets(&mut self, dt: f32, io: &mut Io) {
        self.tell_in -= dt;
        let broken = self.own.as_ref().is_some_and(|o| o.handle.as_ref().is_some_and(|h| h.error().is_some()));
        let playing = self.on && self.music.is_active() && (self.own.is_some() || self.ready) && !broken;
        if playing && (!self.told || self.tell_in <= 0.0) {
            io.send("music-on", "");
            (self.told, self.tell_in) = (true, 4.0);
        } else if !playing && self.told {
            io.send("music-off", "");
            self.told = false;
        }
    }
}

impl Body for MusicBody {
    fn name(&self) -> &'static str {
        "music"
    }

    fn size(&self) -> (u32, u32) {
        (W as u32, 256)
    }

    fn default_pos(&self) -> (i32, i32) {
        (330, 60)
    }

    fn tick(&mut self, dt: f32, io: &mut Io) {
        self.follow_files(dt);
        self.tell_pets(dt, io);
        self.since += dt;
        if self.since < 0.05 {
            return;
        }
        self.since = 0.0;
        let now = self.music.with(|e| (e.level(), e.position(), !e.track_names().is_empty()));
        let (level, position, ready) = now.unwrap_or((0.0, None, false));
        self.ready = ready;
        self.beat = position.filter(|_| self.own.is_none()).map(|(_, beat, _)| (beat, 4));
        self.levels.push(if self.on { level } else { level * 0.5 });
        if self.levels.len() > 60 {
            self.levels.remove(0);
        }
    }

    fn draw(&mut self, p: &mut Painter) {
        p.text(18.0, 10.0, "NOW PLAYING", 12.0, DIM);
        let own = self.own.is_some();
        if let Some(n) = self.number() {
            let w = p.dyn_width(&n, 12.0);
            p.dyn_text(W - 30.0 - w, 10.0, &n, 12.0, DIM);
        }
        let name = self.title();
        let name = fit(p, &name, if own { 22.0 } else { 28.0 }, W - 36.0);
        p.dyn_text(18.0, if own { 30.0 } else { 28.0 }, &name, if own { 22.0 } else { 28.0 }, if self.on { TEXT } else { with_alpha(TEXT, 0.6) });
        // under the name: who it is by, or how things are
        let playing = self.on && (own || self.ready) && self.notice.is_none();
        let line = match self.artist().filter(|_| self.status() == "playing" || self.status() == "paused") {
            Some(artist) => fit(p, &artist, 13.0, W - 36.0),
            None => fit(p, if self.hovering { "drop to play" } else { self.status() }, 13.0, W - 36.0),
        };
        p.dyn_text(18.0, 58.0, &line, 13.0, if playing { GOOD } else { DIM });
        // the beat of the bar, top right
        if let (true, Some((beat, of))) = (self.on, self.beat) {
            for i in 0..of {
                p.rect(W - 74.0 + i as f32 * 15.0, 34.0, 9.0, 9.0, 4.5, if i == beat % of { ACCENT } else { [1.0, 1.0, 1.0, 0.15] });
            }
        }
        let tall = if own { 28.0 } else { 38.0 };
        p.rect(18.0, 78.0, W - 36.0, tall, 6.0, [1.0, 1.0, 1.0, 0.06]);
        p.spark(20.0, 80.0, W - 40.0, tall - 4.0, &self.levels, with_alpha(ACCENT, 0.9));
        if own {
            self.draw_place(p, 18.0, 108.0, W - 36.0);
        }
        p.button(PREV, 18.0, 128.0, 62.0, 30.0, "Prev", BUTTON);
        let play = match (self.on, own) {
            (false, _) => "Play",
            (true, false) => "Stop",
            (true, true) => "Pause",
        };
        p.button(PLAY, 86.0, 128.0, 88.0, 30.0, play, with_alpha(if self.on { WARM } else { ACCENT }, 0.7));
        p.button(NEXT, 180.0, 128.0, 62.0, 30.0, "Next", BUTTON);
        let mut rows = vec![("Volume", format!("{}%", self.volume as u32 * 10), VOL_DOWN, VOL_UP)];
        if !own {
            rows.push(("Energy", format!("{} / 5", self.energy), LESS, MORE));
        }
        for (row, (label, value, down, up)) in rows.into_iter().enumerate() {
            let y = 168.0 + row as f32 * 26.0;
            p.text(18.0, y + 2.0, label, 13.0, DIM);
            p.button(down, 92.0, y, 34.0, 22.0, "-", BUTTON);
            p.dyn_centered(167.0, y + 2.0, &value, 14.0, TEXT);
            p.button(up, 208.0, y, 34.0, 22.0, "+", BUTTON);
        }
        if own {
            let shuffle = if self.shuffle { "Shuffle: on" } else { "Shuffle: off" };
            let repeat = match self.repeat {
                Repeat::All => "Repeat: all",
                Repeat::One => "Repeat: one",
                Repeat::Off => "Repeat: off",
            };
            p.button(SHUFFLE, 18.0, 196.0, 108.0, 24.0, shuffle, BUTTON);
            p.button(REPEAT, 134.0, 196.0, 108.0, 24.0, repeat, BUTTON);
            p.button(OPEN, 18.0, 224.0, 108.0, 24.0, "Open...", BUTTON);
            p.button(SOUNDTRACK, 134.0, 224.0, 108.0, 24.0, "Soundtrack", BUTTON);
        } else {
            p.button(OPEN, 18.0, 224.0, W - 36.0, 24.0, "Open your music...", BUTTON);
        }
    }

    fn press(&mut self, pos: (f32, f32)) {
        self.pressed = pos;
    }

    fn click(&mut self, id: u32, _io: &mut Io) {
        match id {
            PREV => self.previous(),
            NEXT => self.next(),
            PLAY => self.toggle(),
            VOL_DOWN => self.set_volume(self.volume.saturating_sub(1)),
            VOL_UP => self.set_volume(self.volume + 1),
            LESS => self.energy = self.energy.saturating_sub(1),
            MORE => self.energy = (self.energy + 1).min(5),
            SEEK => {
                let frac = ((self.pressed.0 - self.bar.0) / self.bar.1).clamp(0.0, 1.0) as f64;
                if let (Some(h), Some(length)) = (self.own.as_ref().and_then(|o| o.handle.as_ref()), self.place().1) {
                    h.seek(frac * length);
                }
            }
            OPEN => self.choose(Pick::Files),
            SOUNDTRACK => self.leave_own(),
            SHUFFLE => {
                self.shuffle = !self.shuffle;
                if let Some(own) = &mut self.own {
                    own.list.set_shuffle(self.shuffle);
                }
            }
            REPEAT => self.repeat = self.repeat.next(),
            _ => return,
        }
        if id == LESS || id == MORE {
            self.apply_levels();
        }
    }

    fn key(&mut self, key: KeyEvent, _io: &mut Io) -> bool {
        self.key_press(key)
    }

    fn input(&mut self, input: &Input, _io: &mut Io) {
        match input {
            Input::FileHover(_) => self.hovering = true,
            Input::FileHoverEnd => self.hovering = false,
            Input::FileDrop(path) => {
                self.hovering = false;
                self.dropped.push(path.clone());
            }
            _ => {}
        }
    }

    fn take_unsaved(&mut self) -> bool {
        std::mem::take(&mut self.unsaved)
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
        // your own music is left alone: following the timer is for the built-in tracks
        if std::mem::take(&mut self.timer_has_music) || !self.follow_timer || self.own.is_some() {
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
        let own = self.own.is_some();
        let on_off = |b: bool| if b { "on" } else { "off" };
        let mut items = vec![
            (T_PLAY, if own { "Play / pause" } else { "Play / stop" }.to_string()),
            (T_NEXT, "Next track".into()),
            (T_OPEN, "Open music files...".into()),
            (T_FOLDER, "Open a folder...".into()),
        ];
        if music_folder().is_some() {
            items.push((T_MUSIC_DIR, "Play my Music folder".into()));
        }
        if own {
            items.push((T_SHUFFLE, format!("Shuffle: {}", on_off(self.shuffle))));
            items.push((T_REPEAT, format!("Repeat: {}", self.repeat.word())));
            items.push((T_BUILTIN, "Built-in soundtrack".into()));
        } else {
            if self.list_file.as_deref().is_some_and(Path::is_file) {
                items.push((T_MINE, "Back to my music".into()));
            }
            items.push((T_FOLLOW, format!("Follow the timer: {}", on_off(self.follow_timer))));
        }
        items
    }

    fn tray_selected(&mut self, id: u32, io: &mut Io) {
        match id {
            T_PLAY => self.toggle(),
            T_NEXT => self.next(),
            T_FOLLOW => self.follow_timer = !self.follow_timer,
            T_OPEN => self.choose(Pick::Files),
            T_FOLDER => self.choose(Pick::Folder),
            T_MUSIC_DIR => {
                if let Some(dir) = music_folder() {
                    self.open(&[dir]);
                }
            }
            T_BUILTIN => self.leave_own(),
            T_MINE => self.return_to_own(None),
            T_SHUFFLE => self.click(SHUFFLE, io),
            T_REPEAT => self.click(REPEAT, io),
            _ => {}
        }
    }

    fn load(&mut self, s: &Settings) {
        self.track = s.get("track").and_then(|n| TRACKS.iter().position(|t| t.0 == n)).unwrap_or(0);
        self.volume = s.get_i64("volume").filter(|v| (0..=10).contains(v)).unwrap_or(6) as u8;
        self.energy = s.get_i64("energy").filter(|v| (0..=5).contains(v)).unwrap_or(3) as u8;
        self.follow_timer = s.get_bool("follow_timer").unwrap_or(true);
        self.shuffle = s.get_bool("shuffle").unwrap_or(false);
        self.repeat = Repeat::parse(s.get("repeat").unwrap_or("all"));
        self.apply_levels();
        // never starts playing by itself
        if s.get("source") == Some("files") {
            self.return_to_own(s.get("file"));
        }
    }

    fn store(&self, s: &mut Settings) {
        s.set("track", TRACKS[self.track].0);
        s.set("volume", self.volume);
        s.set("energy", self.energy);
        s.set("follow_timer", self.follow_timer);
        s.set("shuffle", self.shuffle);
        s.set("repeat", self.repeat.word());
        s.set("source", if self.own.is_some() { "files" } else { "builtin" });
        if let Some(file) = self.own.as_ref().and_then(|o| o.list.current()).and_then(Path::to_str) {
            s.set("file", file);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{clock::Now, frame::{WidgetApp, test_support::*}};
    use vexlo::app::App;
    use std::path::{Path, PathBuf};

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

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../cstlo/cstlo-audio/tests/fixtures");

    /// A folder of its own holding copies of these fixtures under these names.
    pub(crate) fn folder(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vexlo-music-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for (from, to) in files {
            if from.is_empty() {
                std::fs::write(d.join(to), b"this is not music at all").unwrap();
            } else {
                std::fs::copy(Path::new(FIXTURES).join(from), d.join(to)).unwrap();
            }
        }
        d
    }

    fn player() -> (MusicBody, Music) {
        let m = Music::from_engine(cstlo_audio::Engine::new(8000));
        let mut b = MusicBody::new(m.clone());
        b.loading = true;
        (b, m)
    }

    /// Let the sound card and the clock run until `done`, or give up.
    pub(crate) fn run_until(b: &mut MusicBody, m: &Music, what: &str, done: impl Fn(&MusicBody) -> bool) {
        let mut io = io();
        for _ in 0..1000 {
            if done(b) {
                return;
            }
            render(m, 0.05);
            b.tick(0.05, &mut io);
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        panic!("{what}: never happened (status {}, at {:?})", b.status(), b.place());
    }

    #[test]
    fn a_numbered_list_does_not_say_the_number_twice() {
        let t = |n: &str, at| row_title(Path::new(n), at);
        assert_eq!(t("02 Low Tide.flac", 2), "Low Tide");
        assert_eq!(t("3 - Second Wind.mp3", 3), "Second Wind");
        assert_eq!(t("1999.mp3", 1999), "1999", "nothing left without it");
        assert_eq!(t("7 Rings.mp3", 2), "7 Rings", "not its place: part of the name");
        assert_eq!(t("2Pac.mp3", 2), "2Pac", "no separator: part of the name");
    }

    #[test]
    fn your_files_play_with_their_names_and_move_on_by_themselves() {
        let d = folder("play", &[("tagged.mp3", "1 first.mp3"), ("two.flac", "2 second.flac")]);
        let (mut b, m) = player();
        b.open(std::slice::from_ref(&d));
        assert!(b.on && b.is_own());
        run_until(&mut b, &m, "the tags", |b| b.known());
        assert_eq!((b.title().as_str(), b.artist().as_deref(), b.number().as_deref()), ("Night Drive", Some("The Tones"), Some("1 / 2")));
        assert_eq!(b.status(), "playing");
        // the short first file runs out and the second starts
        run_until(&mut b, &m, "the next file", |b| b.number().as_deref() == Some("2 / 2") && b.known());
        assert_eq!(b.title(), "2 second", "no tags: the file's name");
        run_until(&mut b, &m, "some of it", |b| b.place().0 > 0.3);
        // pause holds the place
        b.toggle();
        render(&m, 0.2);
        let held = b.place().0;
        render(&m, 0.5);
        assert!(!b.on && (b.place().0 - held).abs() < 1e-9);
        assert_eq!(b.status(), "paused");
        b.toggle();
        run_until(&mut b, &m, "carrying on", |b| b.place().0 > held + 0.2);
        b.previous();
        assert_eq!(b.number().as_deref(), Some("1 / 2"), "near the start, previous is the one before");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn at_the_end_of_the_list_repeat_decides() {
        let d = folder("repeat", &[("tagged.mp3", "a.mp3")]);
        let (mut b, m) = player();
        b.repeat = Repeat::Off;
        b.open(std::slice::from_ref(&d));
        run_until(&mut b, &m, "the end", |b| !b.on);
        assert_eq!(b.status(), "stopped");
        b.repeat = Repeat::One;
        b.toggle();
        let serial = b.disc_number();
        run_until(&mut b, &m, "round again", |b| b.disc_number() >= serial + 2);
        assert!(b.on);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clicking_the_place_bar_jumps_there() {
        let d = folder("seek", &[("two.mp3", "two.mp3")]);
        let (mut b, m) = player();
        b.open(std::slice::from_ref(&d));
        run_until(&mut b, &m, "the length", |b| b.place().1.is_some());
        b.toggle();
        b.bar = (50.0, 100.0);
        b.press((125.0, 110.0));
        b.click(SEEK, &mut io());
        let (at, length) = b.place();
        assert!((at - 0.75 * length.unwrap()).abs() < 0.05, "{at} of {length:?}");
        b.seek_by(-100.0);
        assert_eq!(b.place().0, 0.0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_broken_file_is_passed_over_and_a_list_of_them_stops() {
        let d = folder("broken", &[("", "1.mp3"), ("tagged.flac", "2.flac")]);
        let (mut b, m) = player();
        b.open(std::slice::from_ref(&d));
        run_until(&mut b, &m, "past the bad one", |b| b.number().as_deref() == Some("2 / 2") && b.known());
        let bad = folder("bad", &[("", "1.mp3"), ("", "2.ogg")]);
        b.open(std::slice::from_ref(&bad));
        run_until(&mut b, &m, "giving up", |b| !b.on);
        assert_eq!(b.status(), "these files cannot be played");
        // a folder with no music leaves things as they were
        let none = folder("none", &[("", "notes.txt")]);
        b.open(std::slice::from_ref(&none));
        assert_eq!((b.status(), b.number().is_some()), ("no music files there", true));
        for d in [d, bad, none] {
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn your_list_comes_back_next_time_but_does_not_start_by_itself() {
        let d = folder("keep", &[("tagged.mp3", "a.mp3"), ("two.flac", "b.flac")]);
        let list = d.join("kept/player.m3u");
        let mut s = Settings::in_memory();
        let (mut b, _m) = player();
        b.keep_list_in(list.clone());
        b.open(std::slice::from_ref(&d));
        b.next();
        b.shuffle = true;
        b.repeat = Repeat::One;
        b.store(&mut s);

        let (mut again, m) = player();
        again.keep_list_in(list.clone());
        again.load(&s);
        assert!(again.is_own() && !again.on && again.shuffle);
        assert_eq!((again.title().as_str(), again.repeat), ("b", Repeat::One));
        render(&m, 0.5);
        assert_eq!(again.place().0, 0.0, "held until asked");

        // over to the built-in tracks and back
        again.tray_selected(T_BUILTIN, &mut io());
        assert!(!again.is_own() && again.tray_items().iter().any(|i| i.0 == T_MINE));
        again.tray_selected(T_MINE, &mut io());
        assert!(again.is_own() && !again.on);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_dropped_folder_plays_the_keys_work_and_the_timer_leaves_your_music_alone() {
        let d = folder("drop", &[("two.mp3", "a.mp3"), ("two.flac", "b.flac")]);
        let (b, m) = player();
        let mut a = WidgetApp::new(Box::new(b), 1.0, Settings::in_memory(), None);
        a.input(&Input::FileHover(d.join("a.mp3")));
        a.input(&Input::FileDrop(d.join("a.mp3")));
        a.input(&Input::FileDrop(d.join("b.flac")));
        a.tick(0.1);
        let playing = |m: &Music| m.with(|e| e.has_source()).unwrap();
        assert!(playing(&m));
        let (_, shared) = frame_of(&mut a);
        let hit = |id| (0..256).any(|y| (0..260).step_by(3).any(|x| shared.hit_test((x as f32, y as f32)) == Some(id)));
        for id in [PREV, PLAY, NEXT, VOL_UP, SEEK, SHUFFLE, REPEAT, OPEN, SOUNDTRACK] {
            assert!(hit(id), "{id}");
        }
        assert!(!hit(LESS), "energy is for the built-in tracks");

        let (mut b, _m) = player();
        b.open(std::slice::from_ref(&d));
        let none = KeyModifiers::NONE;
        for (code, on) in [(KeyCode::Char(' '), false), (KeyCode::Media(MediaKeyCode::PlayPause), true), (KeyCode::Media(MediaKeyCode::Pause), false), (KeyCode::Media(MediaKeyCode::Play), true)] {
            assert!(b.key_press(KeyEvent::new(code, none)));
            assert_eq!(b.on, on, "{code:?}");
        }
        b.key_press(KeyEvent::new(KeyCode::Char('n'), none));
        assert_eq!(b.number().as_deref(), Some("2 / 2"));
        b.key_press(KeyEvent::new(KeyCode::Down, none));
        assert_eq!(b.volume, 5);
        assert!(!b.key_press(KeyEvent::new(KeyCode::Esc, none)), "Esc is the window's");
        assert!(!b.key_press(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL)));
        b.heard("focus-start", "", &mut io());
        b.heard("break-over", "", &mut io());
        assert!(b.on && b.is_own());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_saved_volume_is_applied_when_the_widget_starts() {
        let m = Music::from_engine(cstlo_audio::Engine::new(8000));
        let mut b = MusicBody::new(m.clone());
        b.prepare();
        let mut s = Settings::in_memory();
        s.set("volume", 0);
        b.load(&s);
        // a file at volume 0 makes no sound
        let d = folder("volume", &[("two.flac", "a.flac")]);
        b.open(std::slice::from_ref(&d));
        run_until(&mut b, &m, "playing", |b| b.place().0 > 0.3);
        let mut out = vec![0.0f32; 8000];
        m.with(|e| e.render(&mut out));
        assert!(out.iter().all(|v| v.abs() < 1e-6));
        let _ = std::fs::remove_dir_all(&d);
    }
}
