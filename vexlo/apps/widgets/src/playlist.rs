//! Your own music: finding the files in whatever was dropped or chosen, their order, and keeping the list between
//! runs. Plain code, no sound.
use cstlo_audio::stream::is_music;
use std::path::{Path, PathBuf};

/// The most files taken in one go, and how far into folders inside folders.
pub const MOST: usize = 5000;
const DEEPEST: usize = 8;

/// The music in `paths`, in the order given: a file as it is, a folder's files (and its folders') in natural order,
/// an `.m3u` playlist's entries. Anything else is left out, as are hidden files inside folders.
pub fn find(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for path in paths {
        if path.is_dir() {
            walk(path, 0, &mut out);
        } else if is_list(path) {
            out.extend(read_list(path).into_iter().take(MOST - out.len().min(MOST)));
        } else if is_music(path) && path.is_file() {
            out.push(path.clone());
        }
        out.truncate(MOST);
    }
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let (mut files, mut folders) = (vec![], vec![]);
    for e in entries.flatten() {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = e.file_type() else { continue };
        let path = e.path();
        // a link to a folder is not followed: it could lead back round
        if kind.is_dir() {
            folders.push(path);
        } else if is_music(&path) && path.is_file() {
            files.push(path);
        }
    }
    files.sort_by(|a, b| natural(a, b));
    folders.sort_by(|a, b| natural(a, b));
    out.extend(files);
    if depth < DEEPEST {
        for f in folders {
            if out.len() >= MOST {
                return;
            }
            walk(&f, depth + 1, out);
        }
    }
}

/// "2 - b" before "10 - a", and no difference between capitals and small letters.
pub fn natural(a: &Path, b: &Path) -> std::cmp::Ordering {
    fn key(p: &Path) -> Vec<(u8, u64, String)> {
        let name = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut out: Vec<(u8, u64, String)> = vec![];
        for c in name.chars() {
            match (c.to_digit(10), out.last_mut()) {
                (Some(d), Some(last)) if last.0 == 0 => last.1 = last.1.saturating_mul(10).saturating_add(d as u64),
                (Some(d), _) => out.push((0, d as u64, String::new())),
                (None, Some(last)) if last.0 == 1 => last.2.push(c),
                (None, _) => out.push((1, 0, c.to_string())),
            }
        }
        out
    }
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}

fn is_list(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("m3u") || e.eq_ignore_ascii_case("m3u8"))
}

/// The files a playlist names, those that are there. Relative names are beside the playlist.
pub fn read_list(list: &Path) -> Vec<PathBuf> {
    let Ok(bytes) = std::fs::read(list) else { return vec![] };
    let base = list.parent().unwrap_or(Path::new(""));
    String::from_utf8_lossy(&bytes)
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| base.join(l))
        .filter(|p| is_music(p) && p.is_file())
        .take(MOST)
        .collect()
}

/// Write the list so that a later run can read it back.
pub fn write_list(list: &Path, tracks: &[PathBuf]) -> std::io::Result<()> {
    if let Some(dir) = list.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = String::from("#EXTM3U\n");
    for t in tracks {
        if let Some(t) = t.to_str().filter(|t| !t.contains(['\n', '\r'])) {
            text.push_str(t);
            text.push('\n');
        }
    }
    let temp = list.with_extension("tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, list)
}

/// What happens after a track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    All,
    One,
    Off,
}

impl Repeat {
    pub fn word(self) -> &'static str {
        match self {
            Repeat::All => "all",
            Repeat::One => "one",
            Repeat::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Repeat {
        match s {
            "one" => Repeat::One,
            "off" => Repeat::Off,
            _ => Repeat::All,
        }
    }

    pub fn next(self) -> Repeat {
        match self {
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
            Repeat::Off => Repeat::All,
        }
    }
}

/// The tracks, the one that is on, and the order to go through them.
#[derive(Default)]
pub struct Playlist {
    tracks: Vec<PathBuf>,
    /// Indexes into `tracks`, in playing order.
    order: Vec<usize>,
    /// Where we are in `order`.
    at: usize,
    shuffle: bool,
    seed: u64,
}

impl Playlist {
    pub fn new(tracks: Vec<PathBuf>, shuffle: bool, seed: u64) -> Playlist {
        let order = (0..tracks.len()).collect();
        let mut p = Playlist { tracks, order, at: 0, shuffle: false, seed: seed | 1 };
        if shuffle {
            p.set_shuffle(true);
            // nothing has been heard yet, so any of them may come first
            if p.order.len() > 1 {
                let first = p.roll(p.order.len());
                p.order.swap(0, first);
            }
        }
        p
    }

    pub fn tracks(&self) -> &[PathBuf] {
        &self.tracks
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// The place in the list (not in the playing order) of the track that is on.
    pub fn index(&self) -> usize {
        self.order.get(self.at).copied().unwrap_or(0)
    }

    pub fn current(&self) -> Option<&Path> {
        self.tracks.get(self.index()).map(PathBuf::as_path)
    }

    pub fn shuffled(&self) -> bool {
        self.shuffle
    }

    fn roll(&mut self, below: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed % below.max(1) as u64) as usize
    }

    /// Mix up what is still to come, or put the order back; the track that is on stays on.
    pub fn set_shuffle(&mut self, on: bool) {
        let here = self.index();
        self.shuffle = on;
        self.order = (0..self.tracks.len()).collect();
        if on && !self.order.is_empty() {
            self.order.swap(0, here);
            for i in (2..self.order.len()).rev() {
                let j = 1 + self.roll(i);
                self.order.swap(i, j);
            }
            self.at = 0;
        } else {
            self.at = here;
        }
    }

    /// Go to the track at this place in the list.
    pub fn jump(&mut self, index: usize) {
        if let Some(at) = self.order.iter().position(|&i| i == index) {
            self.at = at;
        }
    }

    /// Forwards or back in the playing order, going round.
    pub fn step(&mut self, by: isize) {
        let n = self.order.len() as isize;
        if n > 0 {
            self.at = (self.at as isize + by).rem_euclid(n) as usize;
        }
    }

    /// A track has played out: move to what comes next. False if that is the end and it should stop (it goes back
    /// to the start, ready).
    pub fn advance(&mut self, repeat: Repeat) -> bool {
        if repeat == Repeat::One {
            return !self.is_empty();
        }
        let last = self.at + 1 >= self.order.len();
        self.step(1);
        !(last && repeat == Repeat::Off)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vexlo-playlist-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(v: &[PathBuf]) -> Vec<String> {
        v.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn folders_are_searched_in_natural_order_and_other_files_left_out() {
        let d = scratch("walk");
        for f in ["10 ten.mp3", "2 two.FLAC", "notes.txt", "cover.jpg", ".hidden.mp3", "Sub/b.ogg", "Sub/a.m4a", "Sub/deeper/c.wav", "clip.mp4"] {
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        assert_eq!(names(&find(std::slice::from_ref(&d))), ["2 two.FLAC", "10 ten.mp3", "clip.mp4", "a.m4a", "b.ogg", "c.wav"]);
        assert_eq!(names(&find(&[d.join("10 ten.mp3"), d.join("notes.txt"), d.join("missing.mp3")])), ["10 ten.mp3"]);
        std::fs::write(d.join("mix.m3u8"), "\u{feff}#EXTM3U\r\n#EXTINF:1,x\r\nSub/b.ogg\r\n\r\ngone.mp3\r\n2 two.FLAC\r\n").unwrap();
        assert_eq!(names(&find(&[d.join("mix.m3u8")])), ["b.ogg", "2 two.FLAC"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_written_list_reads_back() {
        let d = scratch("write");
        let tracks: Vec<PathBuf> = ["one.mp3", "two words é.flac"].iter().map(|n| d.join(n)).collect();
        for t in &tracks {
            std::fs::write(t, b"x").unwrap();
        }
        let list = d.join("made/player.m3u");
        write_list(&list, &tracks).unwrap();
        assert_eq!(read_list(&list), tracks);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn list(n: usize) -> Vec<PathBuf> {
        (0..n).map(|i| PathBuf::from(format!("{i}.mp3"))).collect()
    }

    #[test]
    fn stepping_goes_round_and_repeat_decides_the_end() {
        let mut p = Playlist::new(list(3), false, 1);
        p.step(-1);
        assert_eq!(p.index(), 2);
        assert!(!p.advance(Repeat::Off), "that was the last");
        assert_eq!(p.index(), 0);
        assert!(p.advance(Repeat::Off));
        assert_eq!(p.index(), 1);
        assert!(p.advance(Repeat::One) && p.index() == 1);
        p.jump(2);
        assert!(p.advance(Repeat::All) && p.index() == 0);
        assert!(!Playlist::new(vec![], false, 1).advance(Repeat::One));
    }

    #[test]
    fn shuffling_keeps_the_track_that_is_on_and_plays_every_one_once() {
        let mut p = Playlist::new(list(20), false, 7);
        p.jump(5);
        p.set_shuffle(true);
        assert_eq!(p.index(), 5);
        let mut heard = vec![p.index()];
        for _ in 0..19 {
            p.step(1);
            heard.push(p.index());
        }
        assert_ne!(heard[1..5], [6, 7, 8, 9], "mixed up");
        heard.sort_unstable();
        assert_eq!(heard, (0..20).collect::<Vec<_>>());
        p.set_shuffle(false);
        let here = p.index();
        p.step(1);
        assert_eq!(p.index(), (here + 1) % 20);
    }
}
