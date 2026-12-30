//! What a companion pet remembers between runs: its name, its look, how often it was poked, how many days you
//! have spent together and how many focus sessions it has sat through. Kept in `pet-<name>.cfg` in the config folder
//! (see `vexlo::settings`); nothing about what the person does on the computer is stored.
use crate::{care::Care, pet_look::{Accessory, Colour, Look, Species}};
use vexlo::settings::Settings;

#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub name: String,
    pub look: Look,
    pub pokes: u64,
    /// Different days it has been started on.
    pub days: u32,
    pub focus_sessions: u32,
    pub first_seen: i64,
    last_day: i64,
    /// How full, rested and happy it is, as of `seen`.
    pub care: Care,
    /// When (unix seconds) `care` was last brought up to date.
    seen: i64,
    /// Most balls caught in one game.
    pub best_catch: u32,
    /// The 3D model it is wearing instead of its own shape.
    pub model: Option<std::path::PathBuf>,
    settings: Settings,
    dirty: bool,
}

/// A name that can be a file name: letters and digits, lower case, at most 20 characters.
pub fn slug(name: &str) -> String {
    let s: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).take(20).collect::<String>().to_ascii_lowercase();
    if s.is_empty() { "pet".to_string() } else { s }
}

pub fn day_of(unix: i64) -> i64 {
    unix.div_euclid(86_400)
}

impl Memory {
    /// Read (or start) the memory of the pet called `name`. `default_look` is used the first time.
    pub fn load(settings: Settings, name: &str, default_look: Look, now: i64) -> Memory {
        let get = |k: &str| settings.get(k).map(str::to_string);
        let look = Look {
            species: get("species").and_then(|v| Species::parse(&v)).unwrap_or(default_look.species),
            colour: get("colour").and_then(|v| Colour::parse(&v)).unwrap_or(default_look.colour),
            accessory: get("accessory").and_then(|v| Accessory::parse(&v)).unwrap_or(default_look.accessory),
        };
        let nonneg = |k: &str| settings.get_i64(k).filter(|v| *v >= 0).unwrap_or(0);
        let need = |k: &str, d: f32| settings.get_f32(k).map_or(d, |v| v.clamp(crate::care::FLOOR, 100.0));
        let d = Care::default();
        let mut care = Care { full: need("full", d.full), energy: need("energy", d.energy), happy: need("happy", d.happy) };
        let seen = settings.get_i64("seen").unwrap_or(now);
        care.away(now.saturating_sub(seen));
        let model = get("model").filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
        Memory {
            model,
            care,
            seen: now,
            best_catch: nonneg("best_catch") as u32,
            name: name.to_string(),
            look,
            pokes: nonneg("pokes") as u64,
            days: nonneg("days") as u32,
            focus_sessions: nonneg("focus_sessions") as u32,
            first_seen: settings.get_i64("first_seen").filter(|v| *v > 0).unwrap_or(now),
            last_day: settings.get_i64("last_day").unwrap_or(i64::MIN),
            settings,
            dirty: false,
        }
    }

    /// Note that the pet has been started now and say what it should greet the person with.
    pub fn visit(&mut self, now: i64) -> String {
        let today = day_of(now);
        let gap = if self.last_day == i64::MIN { None } else { Some(today - self.last_day) };
        let line = match gap {
            None => format!("Hi! I'm {}.", self.name),
            Some(g) if g <= 0 => "Back again!".to_string(),
            Some(g) if g >= 3 => format!("You're back! {g} days. I missed you."),
            Some(_) => format!("Hi again. Day {} together.", self.days + 1),
        };
        if gap.is_none_or(|g| g != 0) {
            self.days += 1;
        }
        self.last_day = today;
        self.dirty = true;
        line
    }

    pub fn poked(&mut self) {
        self.pokes += 1;
        self.dirty = true;
    }

    pub fn focus_done(&mut self) {
        self.focus_sessions += 1;
        self.dirty = true;
    }

    /// Note how it is doing at `now`, to be written at the next save.
    pub fn set_care(&mut self, care: Care, now: i64) {
        self.care = care;
        self.seen = now;
        self.dirty = true;
    }

    pub fn caught(&mut self, score: u32) -> bool {
        if score <= self.best_catch {
            return false;
        }
        self.best_catch = score;
        self.dirty = true;
        true
    }

    pub fn set_look(&mut self, look: Look) {
        if look != self.look {
            self.look = look;
            self.dirty = true;
        }
    }

    pub fn set_model(&mut self, model: Option<std::path::PathBuf>) {
        if model != self.model {
            self.model = model;
            self.dirty = true;
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Write the file if anything changed.
    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let s = &mut self.settings;
        s.set("name", &self.name);
        s.set("species", self.look.species);
        s.set("colour", self.look.colour);
        s.set("accessory", self.look.accessory);
        s.set("pokes", self.pokes);
        s.set("days", self.days);
        s.set("focus_sessions", self.focus_sessions);
        s.set("first_seen", self.first_seen);
        s.set("last_day", self.last_day);
        s.set("full", self.care.full);
        s.set("energy", self.care.energy);
        s.set("happy", self.care.happy);
        s.set("seen", self.seen);
        s.set("best_catch", self.best_catch);
        match &self.model {
            Some(m) => {
                s.set("model", m.display());
            }
            None => s.remove("model"),
        }
        if s.save().is_ok() {
            self.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pet_look::Look;
    use std::path::PathBuf;

    const DAY: i64 = 86_400;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("cstlo-pet-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_new_pet_introduces_itself_and_the_look_it_was_given() {
        let mut m = Memory::load(Settings::in_memory(), "Mochi", Look::variety(2), 1000 * DAY);
        assert_eq!(m.look, Look::variety(2));
        assert_eq!(m.visit(1000 * DAY + 5), "Hi! I'm Mochi.");
        assert_eq!(m.days, 1);
        assert_eq!(m.first_seen, 1000 * DAY);
    }

    #[test]
    fn it_remembers_everything_across_runs_and_greets_by_how_long_it_has_been() {
        let d = dir("runs");
        let mut m = Memory::load(Settings::open_in(&d, "pet-mochi"), "Mochi", Look::variety(0), 1000 * DAY);
        m.visit(1000 * DAY + 100);
        for _ in 0..3 {
            m.poked();
        }
        m.focus_done();
        let mut look = m.look;
        look.species = Species::Cat;
        look.accessory = Accessory::Bow;
        m.set_look(look);
        assert!(m.is_dirty());
        m.save();
        assert!(!m.is_dirty());

        // the same day: no new day counted
        let mut again = Memory::load(Settings::open_in(&d, "pet-mochi"), "Mochi", Look::variety(0), 1000 * DAY + 900);
        assert_eq!((again.pokes, again.days, again.focus_sessions, again.look), (3, 1, 1, look));
        assert_eq!(again.visit(1000 * DAY + 900), "Back again!");
        assert_eq!(again.days, 1);
        again.save();
        // next day
        let mut next = Memory::load(Settings::open_in(&d, "pet-mochi"), "Mochi", Look::variety(0), 1001 * DAY);
        assert_eq!(next.visit(1001 * DAY + 1), "Hi again. Day 2 together.");
        next.save();
        // a long time later
        let mut late = Memory::load(Settings::open_in(&d, "pet-mochi"), "Mochi", Look::variety(0), 1010 * DAY);
        assert_eq!(late.visit(1010 * DAY), "You're back! 9 days. I missed you.");
        assert_eq!(late.days, 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn damaged_files_fall_back_to_the_default_look_and_zero_counts() {
        let d = dir("bad");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("pet-x.cfg"), "species=dragon\ncolour=mint\npokes=-5\ndays=lots\nfirst_seen=0\n").unwrap();
        let m = Memory::load(Settings::open_in(&d, "pet-x"), "X", Look::variety(1), 77);
        assert_eq!(m.look.species, Look::variety(1).species, "unknown species is ignored");
        assert_eq!(m.look.colour, Colour::Mint, "valid parts are kept");
        assert_eq!((m.pokes, m.days, m.first_seen), (0, 0, 77));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nothing_is_written_until_something_changed_and_names_become_safe_file_names() {
        let d = dir("quiet");
        let mut m = Memory::load(Settings::open_in(&d, "pet-q"), "Q", Look::variety(0), 5);
        m.save();
        assert!(!d.exists(), "an untouched memory writes nothing");
        assert_eq!(slug("Mochi!"), "mochi");
        assert_eq!(slug("../../etc"), "etc");
        assert_eq!(slug("日本"), "pet");
        assert_eq!(slug(&"a".repeat(50)).len(), 20);
    }

    #[test]
    fn how_it_feels_is_kept_and_time_away_is_taken_into_account() {
        let d = dir("care");
        let mut m = Memory::load(Settings::open_in(&d, "pet-c"), "C", Look::variety(0), 1000);
        m.set_care(Care { full: 90.0, energy: 40.0, happy: 70.0 }, 1000);
        assert!(m.caught(3) && !m.caught(2));
        m.save();
        let soon = Memory::load(Settings::open_in(&d, "pet-c"), "C", Look::variety(0), 1000);
        assert_eq!((soon.care, soon.best_catch), (Care { full: 90.0, energy: 40.0, happy: 70.0 }, 3));
        let later = Memory::load(Settings::open_in(&d, "pet-c"), "C", Look::variety(0), 1000 + 3600);
        assert_eq!(later.care, Care { full: 86.0, energy: 70.0, happy: 68.0 });
        let _ = std::fs::remove_dir_all(&d);
    }
}
