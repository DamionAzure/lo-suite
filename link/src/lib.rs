//! Join the lo-suite message board from another program, so that a companion built with something else (Tauri,
//! say) can live beside lo-suite's pets and widgets: hear timers, alarms and music, greet the pets and be greeted.
//!
//! The board is a text file, `bus.log`, in the suite's config folder; each line is
//! `time_ms<TAB>pid<TAB>kind<TAB>text`. There are no sockets and nothing to start first. This crate has no
//! dependencies, so it adds nothing to your app but these functions.
//!
//! Any program running as you can write to the board. Treat what you hear as news, never as an order to do
//! something that matters.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_FILE: u64 = 64 * 1024;
const MAX_TEXT: usize = 200;

/// Where lo-suite keeps its files: the same place its own programs look.
pub fn config_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library").join("Application Support")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))?
    };
    Some(base.join("lo-suite"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub time_ms: u64,
    pub pid: u32,
    pub kind: String,
    pub text: String,
}

/// What a message means, so that you need not know the words on the board.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    TimerDone { text: String },
    Alarm { text: String },
    FocusStarted,
    FocusPaused,
    FocusDone,
    BreakStarted,
    BreakOver,
    Music { playing: bool },
    /// Where another pet is (its window's left edge, in screen pixels). Sent every few seconds.
    PetAt { name: String, x: i32, asleep: bool },
    /// A pet says hello to, or tags, another.
    Hello { from: String, to: String },
    Tag { from: String, to: String },
    /// "Quit all" was chosen: close if you want to go with the rest.
    QuitAll,
    Other,
}

impl Message {
    pub fn event(&self) -> Event {
        let text = self.text.clone();
        let pair = || {
            let (from, to) = self.text.split_once(' ')?;
            Some((from.to_string(), to.to_string()))
        };
        match self.kind.as_str() {
            "timer-done" => Event::TimerDone { text },
            "alarm" => Event::Alarm { text },
            "focus-start" => Event::FocusStarted,
            "focus-pause" => Event::FocusPaused,
            "focus-done" => Event::FocusDone,
            "break-start" => Event::BreakStarted,
            "break-over" => Event::BreakOver,
            "music-on" => Event::Music { playing: true },
            "music-off" => Event::Music { playing: false },
            "quit-all" => Event::QuitAll,
            "pet-at" => {
                // "name x asleep", and the name may hold spaces
                let mut parts = self.text.rsplitn(3, ' ');
                match (parts.next(), parts.next().and_then(|x| x.parse().ok()), parts.next()) {
                    (Some(asleep), Some(x), Some(name)) => Event::PetAt { name: name.to_string(), x, asleep: asleep == "1" },
                    _ => Event::Other,
                }
            }
            "pet-hello" => pair().map_or(Event::Other, |(from, to)| Event::Hello { from, to }),
            "pet-tag" => pair().map_or(Event::Other, |(from, to)| Event::Tag { from, to }),
            _ => Event::Other,
        }
    }
}

fn valid_kind(kind: &str) -> bool {
    !kind.is_empty() && kind.len() <= 30 && kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Post to the board in `dir`. `false` for a kind that is not a word.
pub fn send_in(dir: &Path, kind: &str, text: &str) -> io::Result<bool> {
    if !valid_kind(kind) {
        return Ok(false);
    }
    fs::create_dir_all(dir)?;
    let path = dir.join("bus.log");
    if fs::metadata(&path).map(|m| m.len() > MAX_FILE).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_TEXT).collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let line = format!("{now}\t{}\t{kind}\t{}\n", std::process::id(), text.trim());
    // one write in append mode, so two senders cannot mix inside a line
    OpenOptions::new().create(true).append(true).open(path)?.write_all(line.as_bytes())?;
    Ok(true)
}

/// Post to the board lo-suite uses.
pub fn send(kind: &str, text: &str) -> io::Result<bool> {
    let dir = config_dir().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no config folder"))?;
    send_in(&dir, kind, text)
}

/// Ask the pets to say something (up to 100 characters are shown).
pub fn say(text: &str) -> io::Result<bool> {
    send("pet-say", text)
}

/// Tell the pets where you are, so they can visit and greet you. Send it every two seconds or so.
pub fn at(name: &str, x: i32, asleep: bool) -> io::Result<bool> {
    send("pet-at", &format!("{name} {x} {}", u8::from(asleep)))
}

/// Say hello to a pet by name; it answers. Both names should be single words.
pub fn hello(from: &str, to: &str) -> io::Result<bool> {
    send("pet-hello", &format!("{from} {to}"))
}

/// Reads what arrives after it was opened.
#[derive(Debug)]
pub struct Listener {
    path: PathBuf,
    offset: u64,
}

impl Listener {
    pub fn open_in(dir: &Path) -> Listener {
        let path = dir.join("bus.log");
        let offset = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Listener { path, offset }
    }

    pub fn open() -> Option<Listener> {
        config_dir().map(|d| Listener::open_in(&d))
    }

    /// New messages from other programs, oldest first. An unreadable board is an empty one.
    pub fn poll(&mut self) -> Vec<Message> {
        let Ok(mut f) = File::open(&self.path) else {
            self.offset = 0;
            return vec![];
        };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.offset {
            self.offset = 0;
        }
        if len == self.offset || f.seek(SeekFrom::Start(self.offset)).is_err() {
            return vec![];
        }
        let mut bytes = Vec::new();
        if f.take(MAX_FILE).read_to_end(&mut bytes).is_err() {
            return vec![];
        }
        // whole lines only: a half-written one is read next time
        let end = bytes.iter().rposition(|&b| b == b'\n').map(|i| i + 1).unwrap_or(0);
        self.offset += end as u64;
        let me = std::process::id();
        String::from_utf8_lossy(&bytes[..end])
            .lines()
            .filter_map(|line| {
                let mut it = line.splitn(4, '\t');
                let time_ms = it.next()?.parse().ok()?;
                let pid = it.next()?.parse().ok()?;
                let kind = it.next().filter(|k| valid_kind(k))?.to_string();
                Some(Message { time_ms, pid, kind, text: it.next().unwrap_or("").to_string() })
            })
            .filter(|m| m.pid != me)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on_the_board_is_understood() {
        let of = |kind: &str, text: &str| Message { time_ms: 0, pid: 0, kind: kind.into(), text: text.into() }.event();
        assert_eq!(of("timer-done", "tea"), Event::TimerDone { text: "tea".into() });
        assert_eq!(of("music-off", ""), Event::Music { playing: false });
        assert_eq!(of("pet-at", "Big Pip -40 1"), Event::PetAt { name: "Big Pip".into(), x: -40, asleep: true });
        assert_eq!(of("pet-at", "rubbish"), Event::Other);
        assert_eq!(of("pet-hello", "Mochi Pixel"), Event::Hello { from: "Mochi".into(), to: "Pixel".into() });
        assert_eq!(of("probe", "x"), Event::Other);
    }

    #[test]
    fn ones_own_messages_are_not_heard() {
        let dir = std::env::temp_dir().join(format!("lo-link-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut l = Listener::open_in(&dir);
        assert!(send_in(&dir, "pet-say", "hi").unwrap());
        assert!(!send_in(&dir, "bad kind", "hi").unwrap());
        assert!(l.poll().is_empty());
        fs::OpenOptions::new().append(true).open(dir.join("bus.log")).unwrap().write_all(b"5\t1\talarm\t07:00\nhalf").unwrap();
        assert_eq!(l.poll(), [Message { time_ms: 5, pid: 1, kind: "alarm".into(), text: "07:00".into() }]);
        let _ = fs::remove_dir_all(&dir);
    }
}
