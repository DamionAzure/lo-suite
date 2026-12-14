//! A tiny message board that separate programs on one computer can share (std only): a text file that every
//! program appends one line to and every program reads from where it last stopped.
//!
//! It lets the widgets and the companions talk (a timer finishing makes the pet hop) without sockets or
//! services. Lines look like `time_ms<TAB>pid<TAB>kind<TAB>text`; `kind` is a word (letters, digits, `-`), `text`
//! is one line of at most 200 characters.
//!
//! A `Listener` only sees messages sent after it was opened. When the file grows past 64 KB the next sender starts
//! it afresh, and a listener that finds the file shorter than where it stopped starts again from the top. Two
//! programs starting a fresh file at the same moment could lose a message; that is acceptable for pet chatter and
//! is why nothing here should be used for anything important.
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_FILE: u64 = 64 * 1024;
const MAX_TEXT: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub time_ms: u64,
    pub pid: u32,
    pub kind: String,
    pub text: String,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

pub fn valid_kind(kind: &str) -> bool {
    !kind.is_empty() && kind.len() <= 30 && kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn file_in(dir: &Path) -> PathBuf {
    dir.join("bus.log")
}

/// The default board: `bus.log` in the suite's config folder (see `settings::config_dir`).
pub fn default_dir() -> Option<PathBuf> {
    crate::settings::config_dir()
}

/// Post a message. Returns `false` (and does nothing) for a bad `kind`; I/O failures are returned.
pub fn send(dir: &Path, kind: &str, text: &str) -> std::io::Result<bool> {
    if !valid_kind(kind) {
        return Ok(false);
    }
    fs::create_dir_all(dir)?;
    let path = file_in(dir);
    if fs::metadata(&path).map(|m| m.len() > MAX_FILE).unwrap_or(false) {
        let _ = fs::remove_file(&path);
    }
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_TEXT).collect();
    let line = format!("{}\t{}\t{}\t{}\n", now_ms(), std::process::id(), kind, text.trim());
    // one write call in append mode, so two senders cannot interleave inside a line
    OpenOptions::new().create(true).append(true).open(path)?.write_all(line.as_bytes())?;
    Ok(true)
}

/// Reads messages that arrive after it was made.
#[derive(Debug)]
pub struct Listener {
    path: PathBuf,
    offset: u64,
    /// Skip messages sent by this very program.
    pub ignore_own: bool,
}

impl Listener {
    pub fn open(dir: &Path) -> Listener {
        let path = file_in(dir);
        let offset = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Listener { path, offset, ignore_own: true }
    }

    /// New messages since the last call, oldest first. Never fails: an unreadable board is an empty one.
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
        // only whole lines: a half-written one is read next time
        let end = bytes.iter().rposition(|&b| b == b'\n').map(|i| i + 1).unwrap_or(0);
        self.offset += end as u64;
        let me = std::process::id();
        String::from_utf8_lossy(&bytes[..end])
            .lines()
            .filter_map(parse_line)
            .filter(|m| !(self.ignore_own && m.pid == me))
            .collect()
    }
}

fn parse_line(line: &str) -> Option<Message> {
    let mut it = line.splitn(4, '\t');
    let time_ms = it.next()?.parse().ok()?;
    let pid = it.next()?.parse().ok()?;
    let kind = it.next()?;
    if !valid_kind(kind) {
        return None;
    }
    Some(Message { time_ms, pid, kind: kind.to_string(), text: it.next().unwrap_or("").to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vexlo-bus-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn a_listener_sees_only_what_is_sent_after_it_opened_and_in_order() {
        let dir = temp("order");
        send(&dir, "old", "before").unwrap();
        let mut l = Listener::open(&dir);
        l.ignore_own = false;
        assert!(l.poll().is_empty());
        send(&dir, "focus-start", "25 minutes").unwrap();
        send(&dir, "timer-done", "tea").unwrap();
        let got = l.poll();
        assert_eq!(got.iter().map(|m| (m.kind.as_str(), m.text.as_str())).collect::<Vec<_>>(), [("focus-start", "25 minutes"), ("timer-done", "tea")]);
        assert_eq!(got[0].pid, std::process::id());
        assert!(l.poll().is_empty(), "each message is delivered once");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_listeners_each_get_everything_and_own_messages_can_be_skipped() {
        let dir = temp("two");
        let (mut a, mut b) = (Listener::open(&dir), Listener::open(&dir));
        b.ignore_own = false;
        send(&dir, "hello", "x").unwrap();
        assert!(a.poll().is_empty(), "ignore_own is on by default and these were sent by this process");
        assert_eq!(b.poll().len(), 1);
        assert!(a.poll().is_empty(), "and skipped messages are not delivered later either");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_kinds_are_refused_and_text_is_made_into_one_short_line() {
        let dir = temp("tame");
        assert!(!send(&dir, "bad kind", "x").unwrap());
        assert!(!send(&dir, "", "x").unwrap());
        assert!(!dir.exists(), "a refused message writes nothing");
        let mut l = Listener::open(&dir);
        l.ignore_own = false;
        send(&dir, "say", &format!("a\tb\nc{}", "z".repeat(500))).unwrap();
        let m = l.poll().remove(0);
        assert!(m.text.starts_with("a b c") && m.text.chars().count() == MAX_TEXT);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_half_written_line_waits_and_a_restarted_file_is_followed() {
        let dir = temp("half");
        fs::create_dir_all(&dir).unwrap();
        let mut l = Listener::open(&dir);
        l.ignore_own = false;
        let path = file_in(&dir);
        fs::write(&path, "1\t2\tping\tpa").unwrap();
        assert!(l.poll().is_empty(), "no newline yet");
        fs::write(&path, "1\t2\tping\tpart\n").unwrap();
        assert_eq!(l.poll()[0].text, "part");
        // the file is started afresh (shorter than where we stopped)
        fs::write(&path, "5\t6\tnew\tx\n").unwrap();
        assert_eq!(l.poll()[0].kind, "new");
        // garbage lines are skipped
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(b"junk\nx\ty\tz\tw\n9\t9\tok\t\n").unwrap();
        let got = l.poll();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, "ok");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_big_file_is_started_afresh_by_the_next_sender() {
        let dir = temp("big");
        fs::create_dir_all(&dir).unwrap();
        fs::write(file_in(&dir), vec![b'x'; MAX_FILE as usize + 10]).unwrap();
        send(&dir, "hi", "").unwrap();
        assert!(fs::metadata(file_in(&dir)).unwrap().len() < 200);
        let _ = fs::remove_dir_all(&dir);
    }
}
