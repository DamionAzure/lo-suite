//! Pets noticing each other. Every couple of seconds each pet says where it is on the board (`vexlo::bus`), and
//! from what the others say it decides whether to greet one, go to it, nap beside it or start a game of tag.
//! Plain data and decisions; the walking and talking is done by the pet.
use std::collections::BTreeMap;

/// Board message kinds: "name x asleep", "from to".
pub const AT: &str = "pet-at";
pub const HELLO: &str = "pet-hello";
pub const TAG: &str = "pet-tag";

/// Forget a pet that has said nothing for this long.
const GONE: f32 = 7.0;
const NEAR: f32 = 260.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Friend {
    pub x: f32,
    pub asleep: bool,
    age: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Say hello to a pet nearby.
    Greet(String),
    /// Walk over to a pet, stopping beside it at this x.
    Visit(String, f32),
    /// Go and nap beside a sleeping pet.
    Snuggle(String, f32),
    /// Start a game of tag.
    Tag(String),
}

#[derive(Clone, Debug, Default)]
pub struct Social {
    pub friends: BTreeMap<String, Friend>,
    greeted: BTreeMap<String, f32>,
    wait: f32,
}

pub fn at_text(name: &str, x: f32, asleep: bool) -> String {
    format!("{name} {} {}", x.round() as i32, u8::from(asleep))
}

fn parse_at(text: &str) -> Option<(&str, f32, bool)> {
    let mut it = text.rsplitn(3, ' ');
    let asleep = it.next()? == "1";
    let x = it.next()?.parse::<i32>().ok()? as f32;
    Some((it.next()?, x, asleep))
}

impl Social {
    pub fn heard_at(&mut self, me: &str, text: &str) {
        if let Some((name, x, asleep)) = parse_at(text) {
            if name != me {
                self.friends.insert(name.to_string(), Friend { x, asleep, age: 0.0 });
            }
        }
    }

    pub fn step(&mut self, dt: f32) {
        for f in self.friends.values_mut() {
            f.age += dt;
        }
        self.friends.retain(|_, f| f.age < GONE);
        for t in self.greeted.values_mut() {
            *t -= dt;
        }
        self.greeted.retain(|_, t| *t > 0.0);
        self.wait -= dt;
    }

    /// Something to do with a friend, at most every so often. `x` is where this pet is, `width` its window,
    /// `energy` 0..100 and `roll` a random number in 0..1.
    pub fn decide(&mut self, x: f32, width: f32, energy: f32, roll: f32) -> Option<Plan> {
        if self.wait > 0.0 {
            return None;
        }
        let beside = |fx: f32| if x < fx { fx - width * 0.7 } else { fx + width * 0.7 };
        let (name, f) = self.friends.iter().min_by(|a, b| (a.1.x - x).abs().total_cmp(&(b.1.x - x).abs()))?;
        let (name, f) = (name.clone(), *f);
        let near = (f.x - x).abs() < NEAR;
        let plan = if f.asleep {
            if energy < 70.0 && roll < 0.5 { Plan::Snuggle(name.clone(), beside(f.x)) } else { return None }
        } else if near && !self.greeted.contains_key(&name) {
            self.greeted.insert(name.clone(), 150.0);
            Plan::Greet(name)
        } else if near && energy > 40.0 && roll < 0.12 {
            Plan::Tag(name)
        } else if !near && roll < 0.15 {
            Plan::Visit(name.clone(), beside(f.x))
        } else {
            self.wait = 4.0;
            return None;
        };
        self.wait = 15.0;
        Some(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friends_are_heard_and_forgotten_and_oneself_is_ignored() {
        let mut s = Social::default();
        s.heard_at("Mochi", &at_text("Mochi", 10.0, false));
        s.heard_at("Mochi", &at_text("Big Pip", -40.4, true));
        s.heard_at("Mochi", "rubbish");
        assert_eq!(s.friends.len(), 1);
        assert_eq!(s.friends["Big Pip"], Friend { x: -40.0, asleep: true, age: 0.0 });
        s.step(8.0);
        assert!(s.friends.is_empty());
    }

    #[test]
    fn it_greets_once_then_visits_tags_or_snuggles() {
        let mut s = Social::default();
        assert_eq!(s.decide(0.0, 220.0, 80.0, 0.0), None, "nobody about");
        s.heard_at("a", &at_text("b", 200.0, false));
        assert_eq!(s.decide(0.0, 220.0, 80.0, 0.9), Some(Plan::Greet("b".into())));
        assert_eq!(s.decide(0.0, 220.0, 80.0, 0.0), None, "not again straight away");
        s.wait = 0.0;
        assert_eq!(s.decide(0.0, 220.0, 80.0, 0.0), Some(Plan::Tag("b".into())));
        s.wait = 0.0;
        s.heard_at("a", &at_text("b", 900.0, false));
        assert_eq!(s.decide(0.0, 220.0, 80.0, 0.1), Some(Plan::Visit("b".into(), 900.0 - 154.0)));
        s.wait = 0.0;
        s.heard_at("a", &at_text("b", 900.0, true));
        assert_eq!(s.decide(0.0, 220.0, 90.0, 0.1), None, "wide awake pets leave a sleeper be");
        assert_eq!(s.decide(0.0, 220.0, 50.0, 0.1), Some(Plan::Snuggle("b".into(), 746.0)));
    }
}
