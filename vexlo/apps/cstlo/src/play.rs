//! The three mini games, with no window or drawing in them. Positions for the ball are in the pet window's
//! unscaled pixels; the chase works in screen pixels.

/// The width of the pet's window at scale 1, which the ball bounces about in.
const W: f32 = 220.0;
/// Height at which the pet can catch the ball, and where a missed ball lands.
pub const CATCH_Y: f32 = 150.0;
pub const FLOOR_Y: f32 = 258.0;
const GRAVITY: f32 = 600.0;
/// How far from the middle of its window the pet can shuffle.
pub const REACH: f32 = 30.0;
const SHUFFLE: f32 = 70.0;
pub const BALL_R: f32 = 11.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Still going.
    None,
    Caught,
    Missed,
    /// Nothing more to do: put the game away.
    Over,
}

/// Toss the ball (click it) and the pet shuffles under it to catch it. A miss ends the game.
#[derive(Clone, Debug)]
pub struct Catch {
    pub ball: (f32, f32),
    vel: (f32, f32),
    pub flying: bool,
    /// The pet's shuffle from the middle of the window.
    pub offset: f32,
    pub score: u32,
    idle: f32,
    ending: Option<f32>,
}

impl Default for Catch {
    fn default() -> Self {
        Catch { ball: (W * 0.5, CATCH_Y + 26.0), vel: (0.0, 0.0), flying: false, offset: 0.0, score: 0, idle: 0.0, ending: None }
    }
}

impl Catch {
    /// Throw the held ball; `r1` and `r2` are random numbers in 0..1.
    pub fn toss(&mut self, r1: f32, r2: f32) {
        if self.flying || self.ending.is_some() {
            return;
        }
        let side = if r1 < 0.5 { -1.0 } else { 1.0 };
        self.vel = (side * (20.0 + (r1 * 2.0).fract() * 100.0), -(250.0 + r2 * 80.0));
        self.flying = true;
        self.idle = 0.0;
    }

    pub fn step(&mut self, dt: f32) -> Outcome {
        if let Some(t) = &mut self.ending {
            *t -= dt;
            return if *t <= 0.0 { Outcome::Over } else { Outcome::None };
        }
        if !self.flying {
            self.idle += dt;
            return if self.idle > 15.0 { Outcome::Over } else { Outcome::None };
        }
        // shuffle towards the ball
        let want = (self.ball.0 - W * 0.5).clamp(-REACH, REACH);
        self.offset += (want - self.offset).clamp(-SHUFFLE * dt, SHUFFLE * dt);
        let was = self.ball.1;
        self.vel.1 += GRAVITY * dt;
        self.ball.0 += self.vel.0 * dt;
        self.ball.1 += self.vel.1 * dt;
        if self.ball.0 < BALL_R || self.ball.0 > W - BALL_R {
            self.ball.0 = self.ball.0.clamp(BALL_R, W - BALL_R);
            self.vel.0 = -self.vel.0;
        }
        if self.vel.1 > 0.0 && was < CATCH_Y && self.ball.1 >= CATCH_Y && (self.ball.0 - W * 0.5 - self.offset).abs() < 30.0 {
            self.score += 1;
            self.flying = false;
            self.ball = (W * 0.5 + self.offset, CATCH_Y + 26.0);
            return Outcome::Caught;
        }
        if self.ball.1 >= FLOOR_Y {
            self.ball.1 = FLOOR_Y;
            self.flying = false;
            self.ending = Some(1.5);
            return Outcome::Missed;
        }
        Outcome::None
    }
}

/// The pet runs after the mouse pointer for a while.
#[derive(Clone, Debug, Default)]
pub struct Chase {
    pub time: f32,
    pub tags: u32,
    near: f32,
    rest: f32,
}

pub const CHASE_SECONDS: f32 = 20.0;

impl Chase {
    /// `centre` and `top` are the pet window's middle and top, `cursor` the pointer, all in screen pixels.
    pub fn step(&mut self, dt: f32, centre: f32, top: f32, cursor: (f32, f32)) -> Outcome {
        self.time += dt;
        if self.time >= CHASE_SECONDS {
            return Outcome::Over;
        }
        if self.rest > 0.0 {
            self.rest -= dt;
            return Outcome::None;
        }
        // the pointer has to be over the pet's window to be caught
        if (cursor.0 - centre).abs() < 40.0 && cursor.1 > top {
            self.near += dt;
        } else {
            self.near = 0.0;
        }
        if self.near > 0.2 {
            self.near = 0.0;
            self.rest = 2.0;
            self.tags += 1;
            return Outcome::Caught;
        }
        Outcome::None
    }

    pub fn resting(&self) -> bool {
        self.rest > 0.0
    }
}

/// The pet counts, vanishes, and peeks up from the bottom edge somewhere else; click it to find it.
#[derive(Clone, Debug, Default)]
pub struct Hide {
    pub time: f32,
}

pub const COUNT_SECONDS: f32 = 3.0;
pub const GIVE_UP_SECONDS: f32 = 33.0;

impl Hide {
    /// Returns `true` at the moment it should jump to its hiding place.
    pub fn step(&mut self, dt: f32) -> bool {
        let before = self.time;
        self.time += dt;
        before < COUNT_SECONDS && self.time >= COUNT_SECONDS
    }

    pub fn hidden(&self) -> bool {
        self.time >= COUNT_SECONDS
    }

    pub fn given_up(&self) -> bool {
        self.time >= GIVE_UP_SECONDS
    }

    /// How much of the pet's height is below the bottom of its window (it peeks higher the longer you look).
    pub fn sunk(&self) -> f32 {
        let t = ((self.time - COUNT_SECONDS) / (GIVE_UP_SECONDS - COUNT_SECONDS)).clamp(0.0, 1.0);
        0.62 - 0.22 * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(c: &mut Catch) -> Outcome {
        for _ in 0..600 {
            let o = c.step(1.0 / 60.0);
            if o != Outcome::None {
                return o;
            }
        }
        Outcome::None
    }

    #[test]
    fn gentle_tosses_are_caught_wild_ones_can_be_missed_and_a_miss_ends_it() {
        let (mut caught, mut missed) = (0, 0);
        for i in 0..20 {
            for j in 0..5 {
                let mut c = Catch::default();
                c.toss(i as f32 / 20.0, j as f32 / 5.0);
                match play(&mut c) {
                    Outcome::Caught => caught += 1,
                    Outcome::Missed => {
                        missed += 1;
                        assert_eq!(play(&mut c), Outcome::Over);
                    }
                    o => panic!("{o:?}"),
                }
                assert!(c.ball.0 >= BALL_R && c.ball.0 <= W - BALL_R && c.offset.abs() <= REACH);
            }
        }
        assert!(caught > 20 && missed > 5, "caught {caught}, missed {missed}");
    }

    #[test]
    fn a_ball_nobody_tosses_is_put_away() {
        let mut c = Catch::default();
        for _ in 0..14 {
            assert_eq!(c.step(1.0), Outcome::None);
        }
        c.step(1.0);
        assert_eq!(c.step(1.0), Outcome::Over);
    }

    #[test]
    fn the_chase_counts_a_tag_when_the_pointer_stays_close_and_ends_by_itself() {
        let mut c = Chase::default();
        assert_eq!(c.step(0.1, 500.0, 800.0, (900.0, 900.0)), Outcome::None);
        assert_eq!(c.step(0.15, 500.0, 800.0, (510.0, 900.0)), Outcome::None);
        assert_eq!(c.step(0.15, 500.0, 800.0, (510.0, 900.0)), Outcome::Caught);
        assert!(c.resting() && c.tags == 1);
        assert_eq!(c.step(0.5, 500.0, 800.0, (510.0, 100.0)), Outcome::None);
        for _ in 0..200 {
            if c.step(0.1, 500.0, 800.0, (500.0, 100.0)) == Outcome::Over {
                assert_eq!(c.tags, 1, "a pointer far above is not caught");
                return;
            }
        }
        panic!("never ended");
    }

    #[test]
    fn hiding_counts_first_then_peeks_higher_and_gives_up() {
        let mut h = Hide::default();
        assert!(!h.step(2.9) && !h.hidden());
        assert!(h.step(0.2) && h.hidden());
        assert!(!h.step(0.2), "it jumps once");
        let low = h.sunk();
        h.step(20.0);
        assert!(h.sunk() < low && !h.given_up());
        h.step(20.0);
        assert!(h.given_up());
    }
}
