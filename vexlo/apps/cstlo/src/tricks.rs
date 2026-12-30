//! Playing with a pet: the tricks it can do, the words it understands, noticing that it is being petted and telling
//! a throw from a put-down. Plain code with no window or drawing in it.
use std::collections::VecDeque;

/// Something it keeps doing for a little while.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trick {
    Sit,
    Spin,
    Dance,
}

impl Trick {
    pub fn seconds(self) -> f32 {
        match self {
            Trick::Sit => 6.0,
            Trick::Spin => 0.9,
            Trick::Dance => 5.0,
        }
    }
}

/// What someone typed to it (or picked from the menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Hello,
    /// Its own name.
    Name,
    Sit,
    Jump,
    Spin,
    Dance,
    Sleep,
    Wake,
    Come,
    Stay,
    Go,
    Feed,
    Catch,
    Chase,
    Hide,
    Praise,
    HowAreYou,
    Bye,
    Help,
}

/// The words it knows, as said to a pet called `name`. Case, punctuation and the name itself ("Mochi, sit!")
/// do not matter.
pub fn parse(text: &str, name: &str) -> Option<Command> {
    let clean: String = text.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    let name = name.to_ascii_lowercase();
    let all: Vec<&str> = clean.split_whitespace().collect();
    let words: Vec<&str> = all.iter().copied().filter(|w| *w != name).collect();
    if words.is_empty() {
        return (!all.is_empty()).then_some(Command::Name);
    }
    use Command::*;
    Some(match words.join(" ").as_str() {
        "hi" | "hello" | "hey" | "yo" | "hiya" => Hello,
        "sit" | "sit down" => Sit,
        "jump" | "hop" | "up" => Jump,
        "spin" | "twirl" | "turn around" | "roll" => Spin,
        "dance" => Dance,
        "sleep" | "nap" | "go to sleep" | "bed" | "night" | "good night" | "goodnight" => Sleep,
        "wake" | "wake up" | "morning" | "good morning" => Wake,
        "come" | "come here" | "here" | "heel" => Come,
        "stay" | "stop" | "wait" => Stay,
        "go" | "walk" | "go on" | "free" => Go,
        "feed" | "food" | "snack" | "eat" | "treat" | "cookie" => Feed,
        "catch" | "ball" | "play" | "fetch" => Catch,
        "chase" => Chase,
        "hide" | "hide and seek" => Hide,
        "good" | "good boy" | "good girl" | "good pet" | "good job" | "well done" | "cute" | "love you" | "i love you" => Praise,
        "how are you" | "status" | "ok" | "you ok" | "are you ok" => HowAreYou,
        "bye" | "goodbye" | "see you" => Bye,
        "help" | "tricks" | "commands" => Help,
        _ => return None,
    })
}

/// Notices being stroked: the pointer going back and forth over the pet.
#[derive(Clone, Debug, Default)]
pub struct Stroking {
    /// The furthest point reached in the direction it is going.
    far: Option<f32>,
    dir: f32,
    /// When it last turned round.
    turns: VecDeque<f32>,
}

/// This many changes of direction within [`STROKE_WINDOW`] seconds is petting.
const STROKE_TURNS: usize = 3;
const STROKE_WINDOW: f32 = 1.6;

impl Stroking {
    /// The pointer is over the pet at `x`, at time `now`. `min_run` is how far back it must come to count as a turn
    /// (so a shaky hand does not). True each time enough strokes have added up.
    pub fn moved(&mut self, x: f32, now: f32, min_run: f32) -> bool {
        let Some(far) = self.far else {
            self.far = Some(x);
            return false;
        };
        if self.dir == 0.0 {
            if (x - far).abs() >= min_run {
                self.dir = (x - far).signum();
                self.far = Some(x);
            }
        } else if (x - far) * self.dir > 0.0 {
            self.far = Some(x);
        } else if (far - x) * self.dir >= min_run {
            self.dir = -self.dir;
            self.far = Some(x);
            self.turns.push_back(now);
        }
        while self.turns.front().is_some_and(|t| now - t > STROKE_WINDOW) {
            self.turns.pop_front();
        }
        if self.turns.len() >= STROKE_TURNS {
            self.turns.clear();
            return true;
        }
        false
    }

    /// The pointer left it.
    pub fn lifted(&mut self) {
        *self = Stroking::default();
    }
}

/// The last places a carried pet was seen, to work out how fast it was going when it was let go.
#[derive(Clone, Debug, Default)]
pub struct Swing {
    /// (seconds, x, y)
    seen: VecDeque<(f32, f32, f32)>,
}

/// Only the movement in this last stretch counts, so slowing down before letting go is a put-down.
const SWING_WINDOW: f32 = 0.12;
/// Slower than this (pixels a second) is not a throw.
pub const THROW_SPEED: f32 = 650.0;
const TOP_SPEED: f32 = 2400.0;

impl Swing {
    pub fn seen(&mut self, t: f32, x: f32, y: f32) {
        self.seen.push_back((t, x, y));
        while self.seen.len() > 16 {
            self.seen.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.seen.clear();
    }

    /// Where it was heading when it was last seen moving, if fast enough to be a throw: (right, down) in pixels a
    /// second.
    pub fn throw(&self) -> Option<(f32, f32)> {
        let &(t1, x1, y1) = self.seen.back()?;
        let &(t0, x0, y0) = self.seen.iter().find(|s| t1 - s.0 <= SWING_WINDOW)?;
        let dt = t1 - t0;
        if dt < 0.03 {
            return None;
        }
        let (vx, vy) = ((x1 - x0) / dt, (y1 - y0) / dt);
        let speed = vx.hypot(vy);
        if speed < THROW_SPEED {
            return None;
        }
        let k = (TOP_SPEED / speed).min(1.0);
        Some((vx * k, vy * k))
    }
}

/// What it makes of a file dropped on it, judged by the name only. The file is never opened, moved or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Treat {
    /// A 3D model it can wear.
    Model,
    Song,
    Picture,
    Folder,
    /// Anything else, with its ending (may be empty).
    Other(String),
}

pub fn treat(path: &std::path::Path, is_dir: bool) -> Treat {
    if is_dir {
        return Treat::Folder;
    }
    let ext: String = path.extension().and_then(|e| e.to_str()).unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect::<String>().to_ascii_lowercase();
    match ext.as_str() {
        "glb" | "gltf" => Treat::Model,
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "aiff" | "mp4" | "webm" | "mid" | "midi" => Treat::Song,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => Treat::Picture,
        _ => Treat::Other(ext),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn it_understands_words_however_they_are_typed() {
        assert_eq!(parse("sit", "Mochi"), Some(Command::Sit));
        assert_eq!(parse("  Mochi, SIT!  ", "Mochi"), Some(Command::Sit));
        assert_eq!(parse("come here", "Pip"), Some(Command::Come));
        assert_eq!(parse("Good boy, Pip!", "Pip"), Some(Command::Praise));
        assert_eq!(parse("how are you?", "Pip"), Some(Command::HowAreYou));
        assert_eq!(parse("Mochi", "Mochi"), Some(Command::Name));
        assert_eq!(parse("Mochi?", "mochi"), Some(Command::Name));
        assert_eq!(parse("please fetch my taxes", "Mochi"), None);
        assert_eq!(parse("", "Mochi"), None);
        assert_eq!(parse("!!!", "Mochi"), None);
    }

    /// Back and forth over `width` pixels, `n` half-strokes of 0.1 s each; how often it counted as petting.
    fn rub(s: &mut Stroking, from: f32, n: usize, width: f32) -> usize {
        let mut t = from;
        let mut hits = 0;
        for i in 0..n {
            for step in 0..=4 {
                let k = step as f32 / 4.0;
                let x = if i % 2 == 0 { 100.0 + width * k } else { 100.0 + width * (1.0 - k) };
                hits += usize::from(s.moved(x, t, 10.0));
                t += 0.025;
            }
        }
        hits
    }

    #[test]
    fn going_back_and_forth_is_petting_but_passing_over_or_shaking_is_not() {
        assert_eq!(rub(&mut Stroking::default(), 0.0, 4, 40.0), 1);
        assert_eq!(rub(&mut Stroking::default(), 0.0, 10, 40.0), 3);
        assert_eq!(rub(&mut Stroking::default(), 0.0, 1, 200.0), 0, "one pass");
        assert_eq!(rub(&mut Stroking::default(), 0.0, 12, 6.0), 0, "a shaky hand");
        // too slow: the turns are too far apart to add up
        let mut s = Stroking::default();
        for (i, x) in [100.0, 140.0, 100.0, 140.0, 100.0, 140.0, 100.0].into_iter().enumerate() {
            assert!(!s.moved(x, i as f32 * 2.0, 10.0));
        }
    }

    #[test]
    fn a_fast_let_go_is_a_throw_and_a_gentle_or_slowing_one_is_not() {
        let mut s = Swing::default();
        for i in 0..8 {
            let t = i as f32 / 60.0;
            s.seen(t, 1200.0 * t, -600.0 * t);
        }
        let (vx, vy) = s.throw().expect("a throw");
        assert!((vx - 1200.0).abs() < 1.0 && (vy + 600.0).abs() < 1.0, "{vx} {vy}");

        let mut gentle = Swing::default();
        for i in 0..8 {
            gentle.seen(i as f32 / 60.0, i as f32 * 3.0, 0.0);
        }
        assert_eq!(gentle.throw(), None);

        let mut stopping = Swing::default();
        let mut x = 0.0;
        for i in 0..30 {
            x += if i < 15 { 30.0 } else { 2.0 };
            stopping.seen(i as f32 / 60.0, x, 0.0);
        }
        assert_eq!(stopping.throw(), None, "slowed down first");

        let mut wild = Swing::default();
        for i in 0..8 {
            wild.seen(i as f32 / 60.0, i as f32 * 500.0, 0.0);
        }
        assert!(wild.throw().unwrap().0 <= TOP_SPEED + 1.0);
        assert_eq!(Swing::default().throw(), None);
    }

    #[test]
    fn dropped_files_are_told_apart_by_their_names() {
        let t = |p: &str| treat(Path::new(p), false);
        assert_eq!(t("a/fox.GLB"), Treat::Model);
        assert_eq!(t("song.flac"), Treat::Song);
        assert_eq!(t("cat.jpeg"), Treat::Picture);
        assert_eq!(t("notes.txt"), Treat::Other("txt".into()));
        assert_eq!(t("Makefile"), Treat::Other(String::new()));
        assert_eq!(t("x.abcdefghijklmnop"), Treat::Other("abcdefgh".into()));
        assert_eq!(treat(Path::new("stuff.glb"), true), Treat::Folder);
    }
}
