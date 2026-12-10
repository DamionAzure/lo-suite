//! Wave spawning for arena games. Declare it on the world, point enemies at it from the level:
//!
//! ```ignore
//! World::new("Arena").waves(
//!     Waves::new()
//!         .wave(Wave::new().enemy(EnemyKind::Skeleton, 4))
//!         .wave(Wave::new().enemy(EnemyKind::Skeleton, 4).enemy(EnemyKind::Spider, 3))
//!         .boss_every(5)
//!         .endless(true),
//! )
//! // in the level: .spawner(3, 3).spawner(20, 3)
//! ```
//!
//! The game keeps the variables `wave` (current number), `wave_left` (enemies still to beat) and
//! `wave_timer` (seconds until the next wave, 0 during a wave), and raises
//! `Event::WaveStarted`, `Event::WaveCleared` and `Event::AllWavesCleared`.

use crate::level::EnemyKind;

/// One wave: how many of each kind, and an optional boss that arrives last.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wave {
    pub enemies: Vec<(EnemyKind, u32)>,
    pub boss: Option<EnemyKind>,
}

impl Wave {
    pub fn new() -> Self {
        Wave::default()
    }
    pub fn enemy(mut self, kind: EnemyKind, count: u32) -> Self {
        self.enemies.push((kind, count));
        self
    }
    pub fn boss(mut self, kind: EnemyKind) -> Self {
        self.boss = Some(kind);
        self
    }
    /// Total units, bosses included.
    pub fn size(&self) -> u32 {
        self.enemies.iter().map(|e| e.1).sum::<u32>() + self.boss.is_some() as u32
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Waves {
    pub list: Vec<Wave>,
    /// Seconds between a wave being cleared and the next one starting (also before the first).
    pub intermission: f64,
    /// Seconds between units of the same wave appearing.
    pub stagger: f64,
    /// Keep going after the list ends, each wave a bit bigger than the last.
    pub endless: bool,
    /// In endless play, every n-th wave also brings a boss.
    pub boss_every: Option<u32>,
    /// Finish the level when the list is cleared (ignored when endless).
    pub finish_when_done: bool,
}

impl Waves {
    pub fn new() -> Self {
        Waves { list: Vec::new(), intermission: 5.0, stagger: 0.6, endless: false, boss_every: None, finish_when_done: true }
    }
    pub fn wave(mut self, wave: Wave) -> Self {
        self.list.push(wave);
        self
    }
    pub fn intermission(mut self, secs: f64) -> Self {
        self.intermission = secs.max(0.0);
        self
    }
    pub fn stagger(mut self, secs: f64) -> Self {
        self.stagger = secs.max(0.0);
        self
    }
    pub fn endless(mut self, on: bool) -> Self {
        self.endless = on;
        self
    }
    pub fn boss_every(mut self, n: u32) -> Self {
        self.boss_every = Some(n.max(1));
        self
    }
    pub fn finish_when_done(mut self, on: bool) -> Self {
        self.finish_when_done = on;
        self
    }

    /// The wave for 1-based `number`, or `None` when the list is over and play isn't endless.
    pub fn wave_for(&self, number: u32) -> Option<Wave> {
        let n = number.max(1) as usize;
        if n <= self.list.len() {
            return Some(self.list[n - 1].clone());
        }
        if !self.endless || self.list.is_empty() {
            return None;
        }
        // Beyond the list: repeat the last wave, 25% bigger for every extra wave.
        let extra = (n - self.list.len()) as f64;
        let mut w = self.list[self.list.len() - 1].clone();
        for (_, c) in &mut w.enemies {
            *c = (*c as f64 * (1.0 + 0.25 * extra)).ceil() as u32;
        }
        w.boss = None;
        if let Some(k) = self.boss_every {
            if number % k == 0 {
                w.boss = Some(self.list.iter().flat_map(|w| w.enemies.iter().map(|e| e.0)).last().unwrap_or(EnemyKind::Guard));
            }
        }
        Some(w)
    }
}

impl Default for Waves {
    fn default() -> Self {
        Self::new()
    }
}

/// Where the wave machine is. Private to the game; read it through the `wave*` variables.
#[derive(Clone, Debug)]
pub(crate) enum WavePhase {
    /// Counting down to the next wave.
    Countdown(f64),
    /// Units still waiting to appear: (kind, is boss), and seconds to the next one.
    Spawning { queue: Vec<(EnemyKind, bool)>, timer: f64 },
    /// All spawned; waiting for them to be beaten.
    Fighting,
    Done,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endless_waves_grow_and_bosses_arrive_on_schedule() {
        let w = Waves::new().wave(Wave::new().enemy(EnemyKind::Skeleton, 4)).endless(true).boss_every(3);
        assert_eq!(w.wave_for(1).unwrap().size(), 4);
        assert_eq!(w.wave_for(2).unwrap().size(), 5);
        assert_eq!(w.wave_for(3).unwrap().boss, Some(EnemyKind::Skeleton));
        assert!(w.wave_for(4).unwrap().boss.is_none());
        assert_eq!(Waves::new().wave(Wave::new()).wave_for(2), None);
    }
}
