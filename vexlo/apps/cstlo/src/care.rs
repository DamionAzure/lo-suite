//! How a pet is doing: how full, rested and happy it is (each 0 to 100). Plain numbers with no window or clock in
//! them. Care is gentle on purpose: nothing ever falls below [`FLOOR`], nothing bad happens to a pet that is left
//! alone, and time away counts for at most two days.

/// No need ever falls below this.
pub const FLOOR: f32 = 10.0;
const FULL_PER_HOUR: f32 = 8.0;
const HAPPY_PER_HOUR: f32 = 4.0;
const AWAKE_PER_HOUR: f32 = 6.0;
const SLEEP_PER_HOUR: f32 = 60.0;
const MAX_AWAY_HOURS: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Care {
    pub full: f32,
    pub energy: f32,
    pub happy: f32,
}

impl Default for Care {
    fn default() -> Self {
        Care { full: 80.0, energy: 80.0, happy: 80.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Happy,
    Content,
    Hungry,
    Tired,
    Lonely,
}

impl Mood {
    pub fn word(self) -> &'static str {
        match self {
            Mood::Happy => "happy",
            Mood::Content => "fine",
            Mood::Hungry => "hungry",
            Mood::Tired => "sleepy",
            Mood::Lonely => "lonely",
        }
    }
}

fn keep(v: f32) -> f32 {
    if v.is_finite() { v.clamp(FLOOR, 100.0) } else { FLOOR }
}

impl Care {
    /// Let `seconds` pass while the pet is running.
    pub fn pass(&mut self, seconds: f32, asleep: bool) {
        let h = seconds.max(0.0) / 3600.0;
        self.full = keep(self.full - FULL_PER_HOUR * h);
        self.happy = keep(self.happy - HAPPY_PER_HOUR * h);
        self.energy = keep(self.energy + if asleep { SLEEP_PER_HOUR * h } else { -AWAKE_PER_HOUR * h });
    }

    /// Time the program was not running: it grew hungry and missed you, and had a good long rest.
    pub fn away(&mut self, seconds: i64) {
        let h = (seconds.max(0) as f32 / 3600.0).min(MAX_AWAY_HOURS);
        self.full = keep(self.full - FULL_PER_HOUR * 0.5 * h);
        self.happy = keep(self.happy - HAPPY_PER_HOUR * 0.5 * h);
        self.energy = keep(self.energy + SLEEP_PER_HOUR * 0.5 * h);
    }

    /// A snack. `false` if it is too full to eat.
    pub fn feed(&mut self) -> bool {
        if self.full >= 92.0 {
            return false;
        }
        self.full = keep(self.full + 30.0);
        self.happy = keep(self.happy + 4.0);
        true
    }

    pub fn stroke(&mut self) {
        self.happy = keep(self.happy + 3.0);
    }

    pub fn played(&mut self, fun: f32) {
        self.happy = keep(self.happy + fun);
        self.energy = keep(self.energy - fun * 0.4);
        self.full = keep(self.full - fun * 0.2);
    }

    /// The most pressing thing, or how it feels when nothing is.
    pub fn mood(&self) -> Mood {
        if self.full < 30.0 {
            Mood::Hungry
        } else if self.energy < 25.0 {
            Mood::Tired
        } else if self.happy < 30.0 {
            Mood::Lonely
        } else if self.full > 60.0 && self.energy > 50.0 && self.happy > 65.0 {
            Mood::Happy
        } else {
            Mood::Content
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_fall_slowly_sleep_restores_and_nothing_goes_below_the_floor() {
        let mut c = Care::default();
        c.pass(3600.0, false);
        assert_eq!((c.full, c.energy, c.happy), (72.0, 74.0, 76.0));
        c.pass(1800.0, true);
        assert_eq!(c.energy, 100.0);
        c.pass(1e7, false);
        assert_eq!((c.full, c.energy, c.happy), (FLOOR, FLOOR, FLOOR));
        c.pass(f32::NAN, false);
        assert_eq!(c.full, FLOOR);
    }

    #[test]
    fn time_away_is_capped_at_two_days_and_rests_it() {
        let (mut a, mut b) = (Care::default(), Care::default());
        a.away(48 * 3600);
        b.away(400 * 86_400);
        assert_eq!(a, b);
        assert_eq!((a.full, a.energy, a.happy), (FLOOR, 100.0, FLOOR));
        let mut c = Care::default();
        c.away(-50);
        assert_eq!(c, Care::default(), "a clock that went backwards changes nothing");
    }

    #[test]
    fn feeding_stroking_and_playing_cheer_it_up_and_the_mood_names_the_worst_need() {
        let mut c = Care { full: 20.0, energy: 90.0, happy: 20.0 };
        assert_eq!(c.mood(), Mood::Hungry);
        assert!(c.feed());
        assert_eq!(c.mood(), Mood::Lonely);
        for _ in 0..20 {
            c.stroke();
        }
        assert_eq!(c.mood(), Mood::Content);
        c.played(10.0);
        assert!(c.feed());
        assert_eq!(c.mood(), Mood::Happy);
        c.full = 95.0;
        assert!(!c.feed());
        c.energy = 12.0;
        assert_eq!(c.mood(), Mood::Tired);
    }
}
