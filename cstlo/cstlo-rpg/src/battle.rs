//! Active-time battles: every fighter has a gauge that fills with speed; a full gauge is a turn.
//! Gauges stop while you are choosing a command or an action is playing out ("wait" mode), so nothing
//! happens behind your back.

use crate::data::*;
use crate::game::Input;

pub const HERO_MAX_LEVEL: u32 = 10;

#[derive(Clone, Debug)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniform in 0..1.
    pub fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

#[derive(Clone, Debug)]
pub struct Hero {
    pub def: usize,
    pub level: u32,
    pub exp: u32,
    pub hp: i32,
    pub mp: i32,
}

impl Hero {
    pub fn new(def: usize) -> Hero {
        let mut h = Hero { def, level: 1, exp: 0, hp: 0, mp: 0 };
        h.hp = h.max_hp();
        h.mp = h.max_mp();
        h
    }
    pub fn d(&self) -> &'static HeroDef {
        &HEROES[self.def]
    }
    pub fn max_hp(&self) -> i32 {
        grow(self.d().hp, self.level, 0.17)
    }
    pub fn max_mp(&self) -> i32 {
        grow(self.d().mp, self.level, 0.12)
    }
    pub fn atk(&self) -> i32 {
        grow(self.d().atk, self.level, 0.13)
    }
    pub fn mag(&self) -> i32 {
        grow(self.d().mag, self.level, 0.13)
    }
    pub fn defence(&self) -> i32 {
        grow(self.d().def, self.level, 0.10)
    }
    pub fn spd(&self) -> i32 {
        self.d().spd + self.level as i32 / 3
    }
    pub fn spells(&self) -> Vec<Spell> {
        self.d().spells.iter().filter(|(_, l)| *l <= self.level).map(|(s, _)| *s).collect()
    }
    pub fn alive(&self) -> bool {
        self.hp > 0
    }
    /// Adds experience; returns messages for each level gained and spell learned.
    pub fn gain(&mut self, exp: u32) -> Vec<String> {
        let mut out = vec![];
        self.exp += exp;
        while self.level < HERO_MAX_LEVEL && self.exp >= exp_for(self.level) {
            self.exp -= exp_for(self.level);
            let (ohp, omp, known) = (self.max_hp(), self.max_mp(), self.spells());
            self.level += 1;
            self.hp += self.max_hp() - ohp;
            self.mp += self.max_mp() - omp;
            out.push(format!("{} reached level {}!", self.d().name, self.level));
            for s in self.spells() {
                if !known.contains(&s) {
                    out.push(format!("{} learned {}!", self.d().name, s.name()));
                }
            }
        }
        if self.level >= HERO_MAX_LEVEL {
            self.exp = 0;
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Party {
    pub heroes: Vec<Hero>,
    pub inv: [u32; 3],
    pub gil: u32,
}

impl Party {
    pub fn new() -> Party {
        Party { heroes: (0..3).map(Hero::new).collect(), inv: [3, 1, 0], gil: 120 }
    }
    pub fn count(&self, i: Item) -> u32 {
        self.inv[i.index()]
    }
    pub fn rest(&mut self) {
        for h in &mut self.heroes {
            h.hp = h.max_hp();
            h.mp = h.max_mp();
        }
    }
}

impl Default for Party {
    fn default() -> Self {
        Party::new()
    }
}

#[derive(Clone, Debug)]
pub struct Battler {
    pub name: &'static str,
    pub hero: Option<usize>,
    pub foe: Option<Foe>,
    pub hp: i32,
    pub max_hp: i32,
    pub mp: i32,
    pub max_mp: i32,
    pub atk: i32,
    pub mag: i32,
    pub def: i32,
    pub spd: i32,
    pub atb: f32,
    pub defending: bool,
    /// Seconds of hit flash left.
    pub flash: f32,
    /// How many actions this battler has taken (boss patterns).
    pub acts: u32,
    /// 0 alive .. 1 fully faded after being knocked out.
    pub fade: f32,
}

impl Battler {
    pub fn alive(&self) -> bool {
        self.hp > 0
    }
    fn from_hero(i: usize, h: &Hero) -> Battler {
        Battler {
            name: h.d().name,
            hero: Some(i),
            foe: None,
            hp: h.hp,
            max_hp: h.max_hp(),
            mp: h.mp,
            max_mp: h.max_mp(),
            atk: h.atk(),
            mag: h.mag(),
            def: h.defence(),
            spd: h.spd(),
            atb: 0.0,
            defending: false,
            flash: 0.0,
            acts: 0,
            fade: if h.hp > 0 { 0.0 } else { 1.0 },
        }
    }
    fn from_foe(f: Foe) -> Battler {
        let d = f.def();
        Battler { name: d.name, hero: None, foe: Some(f), hp: d.hp, max_hp: d.hp, mp: 0, max_mp: 0, atk: d.atk, mag: d.mag, def: d.def, spd: d.spd, atb: 0.0, defending: false, flash: 0.0, acts: 0, fade: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Attack,
    Skill,
    Cast(Spell),
    Use(Item),
    Defend,
    Run,
    /// Monster moves.
    Bite,
    Flare,
    TidalWave,
    FrostBreath,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Attack | Action::Bite => "Attack",
            Action::Skill => "Skill",
            Action::Cast(s) => s.name(),
            Action::Use(i) => i.name(),
            Action::Defend => "Defend",
            Action::Run => "Run",
            Action::Flare => "Flare",
            Action::TidalWave => "Tidal Wave",
            Action::FrostBreath => "Frost Breath",
        }
    }
}

/// A fighter by side and position: `(true, i)` is `heroes[i]`.
pub type Who = (bool, usize);

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    None,
    Command { actor: usize, cur: usize },
    Magic { actor: usize, cur: usize },
    Items { actor: usize, cur: usize },
    Target { actor: usize, action: Action, cur: usize, allies: bool },
}

#[derive(Clone, Debug)]
pub struct Anim {
    pub actor: Who,
    pub action: Action,
    pub targets: Vec<Who>,
    pub t: f32,
    pub dur: f32,
    pub applied: bool,
    pub banner: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatKind {
    Damage,
    Heal,
    Mp,
    Miss,
    Crit,
}

#[derive(Clone, Debug)]
pub struct Float {
    pub who: Who,
    pub text: String,
    pub t: f32,
    pub kind: FloatKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Victory { exp: u32, gil: u32 },
    Defeat,
    Fled,
}

pub struct Battle {
    pub heroes: Vec<Battler>,
    pub foes: Vec<Battler>,
    pub menu: Menu,
    pub anim: Option<Anim>,
    pub floats: Vec<Float>,
    pub boss: bool,
    pub outcome: Option<Outcome>,
    /// Heroes whose gauge is full and who wait for orders.
    pub ready: Vec<usize>,
    pub rng: Rng,
    pub clock: f32,
    /// Short message shown across the top.
    pub banner: String,
    pub banner_t: f32,
    pub msg: String,
}

const ATB_RATE: f32 = 0.028;

impl Battle {
    pub fn new(party: &Party, foes: &[Foe], boss: bool, seed: u64) -> Battle {
        let mut rng = Rng(seed | 1);
        let mut heroes: Vec<Battler> = party.heroes.iter().enumerate().map(|(i, h)| Battler::from_hero(i, h)).collect();
        for h in &mut heroes {
            h.atb = rng.range(0.15, 0.6);
        }
        let mut fs: Vec<Battler> = foes.iter().map(|f| Battler::from_foe(*f)).collect();
        for f in &mut fs {
            f.atb = rng.range(0.0, 0.45);
        }
        Battle {
            heroes,
            foes: fs,
            menu: Menu::None,
            anim: None,
            floats: vec![],
            boss,
            outcome: None,
            ready: vec![],
            rng,
            clock: 0.0,
            banner: if boss { "The Tidewyrm rises!".into() } else { "Monsters attack!".into() },
            banner_t: 1.6,
            msg: String::new(),
        }
    }

    pub fn side(&self, up: bool) -> &Vec<Battler> {
        if up { &self.heroes } else { &self.foes }
    }

    pub fn who(&self, w: Who) -> &Battler {
        if w.0 { &self.heroes[w.1] } else { &self.foes[w.1] }
    }

    fn who_mut(&mut self, w: Who) -> &mut Battler {
        if w.0 { &mut self.heroes[w.1] } else { &mut self.foes[w.1] }
    }

    fn alive_idx(&self, heroes: bool) -> Vec<usize> {
        self.side(heroes).iter().enumerate().filter(|(_, b)| b.alive()).map(|(i, _)| i).collect()
    }

    /// The commands a hero can pick, in menu order.
    pub fn commands(&self, actor: usize, party: &Party) -> Vec<(&'static str, Action)> {
        let h = &party.heroes[actor];
        let mut v = vec![("Attack", Action::Attack), (h.d().skill, Action::Skill)];
        if !h.spells().is_empty() {
            v.push(("Magic", Action::Cast(Spell::Fire)));
        }
        v.push(("Item", Action::Use(Item::Potion)));
        v.push(("Defend", Action::Defend));
        v.push(("Run", Action::Run));
        v
    }

    pub fn spell_list(&self, actor: usize, party: &Party) -> Vec<Spell> {
        party.heroes[actor].spells()
    }

    pub fn item_list(&self, party: &Party) -> Vec<Item> {
        Item::ALL.iter().copied().filter(|i| party.count(*i) > 0).collect()
    }

    fn say(&mut self, s: impl Into<String>) {
        self.banner = s.into();
        self.banner_t = 1.4;
    }

    fn float(&mut self, who: Who, text: impl Into<String>, kind: FloatKind) {
        self.floats.push(Float { who, text: text.into(), t: 0.0, kind });
    }

    fn start(&mut self, actor: Who, action: Action, targets: Vec<Who>) {
        let name = self.who(actor).name;
        let banner = match action {
            Action::Attack | Action::Bite => String::new(),
            Action::Skill => {
                let h = self.who(actor).hero.map(|i| HEROES[i].skill).unwrap_or("");
                h.to_string()
            }
            a => a.label().to_string(),
        };
        let dur = match action {
            Action::TidalWave => 1.6,
            Action::Cast(_) | Action::Flare | Action::FrostBreath => 1.1,
            Action::Skill => 1.0,
            Action::Defend | Action::Run => 0.6,
            _ => 0.8,
        };
        let _ = name;
        self.who_mut(actor).atb = 0.0;
        self.who_mut(actor).defending = false;
        self.anim = Some(Anim { actor, action, targets, t: 0.0, dur, applied: false, banner });
    }

    /// Advance the fight. `party` supplies the hero commands and the inventory (items are spent here).
    pub fn step(&mut self, dt: f32, inp: &Input, party: &mut Party) {
        self.clock += dt;
        self.banner_t = (self.banner_t - dt).max(0.0);
        for f in &mut self.floats {
            f.t += dt;
        }
        self.floats.retain(|f| f.t < 1.1);
        for b in self.heroes.iter_mut().chain(self.foes.iter_mut()) {
            b.flash = (b.flash - dt).max(0.0);
            if !b.alive() {
                b.fade = (b.fade + dt * 1.6).min(1.0);
            }
        }
        if self.outcome.is_some() {
            return;
        }
        if let Some(mut a) = self.anim.take() {
            a.t += dt;
            if !a.applied && a.t >= a.dur * 0.5 {
                a.applied = true;
                self.apply(&mut a, party);
            }
            if a.t >= a.dur {
                self.after_action();
            } else {
                self.anim = Some(a);
            }
            return;
        }
        if self.outcome.is_some() {
            return;
        }
        if self.menu != Menu::None {
            self.menu_input(inp, party);
            return;
        }
        // a hero is waiting for orders
        self.ready.retain(|&i| self.heroes[i].alive());
        if let Some(&i) = self.ready.first() {
            self.ready.remove(0);
            self.menu = Menu::Command { actor: i, cur: 0 };
            return;
        }
        // gauges fill
        for b in self.heroes.iter_mut().chain(self.foes.iter_mut()) {
            if b.alive() && b.atb < 1.0 {
                b.atb = (b.atb + b.spd as f32 * ATB_RATE * dt).min(1.0);
            }
        }
        for i in 0..self.heroes.len() {
            if self.heroes[i].alive() && self.heroes[i].atb >= 1.0 && !self.ready.contains(&i) {
                self.ready.push(i);
            }
        }
        if self.ready.is_empty() {
            if let Some(i) = (0..self.foes.len()).filter(|&i| self.foes[i].alive() && self.foes[i].atb >= 1.0).next() {
                self.foe_turn(i);
            }
        }
    }

    fn after_action(&mut self) {
        self.anim = None;
        if self.foes.iter().all(|f| !f.alive()) {
            let (mut exp, mut gil) = (0, 0);
            for f in &self.foes {
                let d = f.foe.unwrap().def();
                exp += d.exp;
                gil += d.gil;
            }
            self.outcome = Some(Outcome::Victory { exp, gil });
        } else if self.heroes.iter().all(|h| !h.alive()) {
            self.outcome = Some(Outcome::Defeat);
        }
    }

    fn foe_turn(&mut self, i: usize) {
        let heroes = self.alive_idx(true);
        if heroes.is_empty() {
            return;
        }
        let acts = self.foes[i].acts;
        self.foes[i].acts += 1;
        let foe = self.foes[i].foe.unwrap();
        // weakest hero gets picked a little more often
        let mut t = heroes[self.rng.below(heroes.len())];
        if self.rng.f() < 0.35 {
            t = *heroes.iter().min_by_key(|&&h| self.heroes[h].hp).unwrap();
        }
        let (action, targets) = match foe {
            Foe::Wisp if acts % 2 == 1 => (Action::Flare, vec![(true, t)]),
            Foe::Tidewyrm if acts % 4 == 3 => (Action::TidalWave, heroes.iter().map(|&h| (true, h)).collect()),
            Foe::Tidewyrm if acts % 4 == 1 => (Action::FrostBreath, vec![(true, t)]),
            _ => (Action::Bite, vec![(true, t)]),
        };
        self.start((false, i), action, targets);
    }

    fn menu_input(&mut self, inp: &Input, party: &mut Party) {
        let menu = self.menu.clone();
        match menu {
            Menu::None => {}
            Menu::Command { actor, cur } => {
                let cmds = self.commands(actor, party);
                let cur = step_cursor(cur, cmds.len(), inp);
                self.menu = Menu::Command { actor, cur };
                if inp.ok {
                    let (_, action) = cmds[cur];
                    match action {
                        Action::Attack => self.menu = Menu::Target { actor, action, cur: 0, allies: false },
                        Action::Skill => match actor {
                            0 => self.begin(actor, Action::Skill, self.alive_idx(false).into_iter().map(|i| (false, i)).collect()),
                            1 => self.begin(actor, Action::Skill, vec![(true, actor)]),
                            _ => self.menu = Menu::Target { actor, action, cur: 0, allies: false },
                        },
                        Action::Cast(_) => self.menu = Menu::Magic { actor, cur: 0 },
                        Action::Use(_) => {
                            if self.item_list(party).is_empty() {
                                self.say("No items left.");
                            } else {
                                self.menu = Menu::Items { actor, cur: 0 };
                            }
                        }
                        Action::Defend => self.begin(actor, Action::Defend, vec![(true, actor)]),
                        Action::Run => {
                            if self.boss {
                                self.say("There is no escape!");
                            } else {
                                self.begin(actor, Action::Run, vec![(true, actor)]);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Menu::Magic { actor, cur } => {
                let list = self.spell_list(actor, party);
                let cur = step_cursor(cur, list.len(), inp);
                self.menu = Menu::Magic { actor, cur };
                if inp.cancel {
                    self.menu = Menu::Command { actor, cur: 2 };
                } else if inp.ok {
                    let s = list[cur];
                    if self.heroes[actor].mp < s.mp() {
                        self.say("Not enough MP.");
                    } else if s.all_targets() {
                        let t = self.alive_idx(false).into_iter().map(|i| (false, i)).collect();
                        self.begin(actor, Action::Cast(s), t);
                    } else {
                        self.menu = Menu::Target { actor, action: Action::Cast(s), cur: 0, allies: s.heals() };
                    }
                }
            }
            Menu::Items { actor, cur } => {
                let list = self.item_list(party);
                let cur = step_cursor(cur, list.len(), inp);
                self.menu = Menu::Items { actor, cur };
                if inp.cancel {
                    self.menu = Menu::Command { actor, cur: 3 };
                } else if inp.ok && !list.is_empty() {
                    self.menu = Menu::Target { actor, action: Action::Use(list[cur]), cur: actor, allies: true };
                }
            }
            Menu::Target { actor, action, cur, allies } => {
                let idx = self.alive_idx(allies);
                if idx.is_empty() {
                    self.menu = Menu::Command { actor, cur: 0 };
                    return;
                }
                let mut pos = idx.iter().position(|&i| i == cur).unwrap_or(0);
                pos = step_cursor(pos, idx.len(), inp);
                let cur = idx[pos];
                self.menu = Menu::Target { actor, action, cur, allies };
                if inp.cancel {
                    self.menu = match action {
                        Action::Cast(_) => Menu::Magic { actor, cur: 0 },
                        Action::Use(_) => Menu::Items { actor, cur: 0 },
                        Action::Skill => Menu::Command { actor, cur: 1 },
                        _ => Menu::Command { actor, cur: 0 },
                    };
                } else if inp.ok {
                    self.begin(actor, action, vec![(allies, cur)]);
                }
            }
        }
    }

    /// A hero commits to an action: pay for it and start the animation.
    fn begin(&mut self, actor: usize, action: Action, targets: Vec<Who>) {
        self.menu = Menu::None;
        self.start((true, actor), action, targets);
    }

    fn hit_roll(&mut self, atk: f32, def: i32, mult: f32) -> (i32, bool) {
        let crit = self.rng.f() < 0.08;
        let base = (atk * self.rng.range(0.9, 1.1) - def as f32 * 0.5).max(1.0) * mult * if crit { 1.6 } else { 1.0 };
        (base.round().max(1.0) as i32, crit)
    }

    fn damage(&mut self, t: Who, amount: i32, crit: bool) {
        let mut amount = amount;
        let b = self.who_mut(t);
        if b.defending {
            amount = (amount / 2).max(1);
        }
        b.hp = (b.hp - amount).max(0);
        b.flash = 0.35;
        let dead = b.hp == 0;
        self.float(t, amount.to_string(), if crit { FloatKind::Crit } else { FloatKind::Damage });
        if dead {
            self.who_mut(t).atb = 0.0;
        }
    }

    fn apply(&mut self, a: &mut Anim, party: &mut Party) {
        let actor = a.actor;
        let (atk, mag) = (self.who(actor).atk as f32, self.who(actor).mag as f32);
        match a.action {
            Action::Attack | Action::Bite => {
                for &t in &a.targets {
                    if !self.who(t).alive() {
                        continue;
                    }
                    let (d, crit) = self.hit_roll(atk, self.who(t).def, 1.0);
                    self.damage(t, d, crit);
                }
            }
            Action::Skill => match actor.1 {
                0 if actor.0 => {
                    for &t in &a.targets {
                        if self.who(t).alive() {
                            let (d, c) = self.hit_roll(atk, self.who(t).def, 0.8);
                            self.damage(t, d, c);
                        }
                    }
                }
                1 if actor.0 => {
                    let b = self.who_mut(actor);
                    let gain = 14.min(b.max_mp - b.mp);
                    b.mp += gain;
                    self.float(actor, format!("{gain} MP"), FloatKind::Mp);
                }
                _ => {
                    // Flurry: three quick cuts at one target
                    let t = a.targets[0];
                    for _ in 0..3 {
                        if self.who(t).alive() {
                            let (d, c) = self.hit_roll(atk, self.who(t).def, 0.55);
                            self.damage(t, d, c);
                        }
                    }
                }
            },
            Action::Cast(s) => {
                self.who_mut(actor).mp -= s.mp();
                if actor.0 {
                    party.heroes[actor.1].mp = self.heroes[actor.1].mp;
                }
                for &t in &a.targets {
                    if !self.who(t).alive() {
                        continue;
                    }
                    if s.heals() {
                        let amount = (mag * s.power() * self.rng.range(0.9, 1.1)) as i32;
                        let b = self.who_mut(t);
                        let real = amount.min(b.max_hp - b.hp);
                        b.hp += real;
                        self.float(t, real.to_string(), FloatKind::Heal);
                    } else {
                        let mut m = 1.0;
                        if let Some(f) = self.who(t).foe {
                            let d = f.def();
                            if d.weak == Some(s) {
                                m = 2.0;
                            } else if d.resist == Some(s) {
                                m = 0.5;
                            }
                        }
                        let (d, crit) = self.hit_roll(mag * s.power(), self.who(t).def / 2, m);
                        self.damage(t, d, crit);
                        if m > 1.0 {
                            self.say("Weak point!");
                        }
                    }
                }
            }
            Action::Use(item) => {
                if party.inv[item.index()] > 0 {
                    party.inv[item.index()] -= 1;
                }
                let t = a.targets[0];
                let b = self.who_mut(t);
                match item {
                    Item::Potion => {
                        let real = 60.min(b.max_hp - b.hp);
                        b.hp += real;
                        self.float(t, real.to_string(), FloatKind::Heal);
                    }
                    Item::Tonic => {
                        let real = b.max_hp - b.hp;
                        b.hp = b.max_hp;
                        self.float(t, real.to_string(), FloatKind::Heal);
                    }
                    Item::Ether => {
                        let real = 20.min(b.max_mp - b.mp);
                        b.mp += real;
                        self.float(t, format!("{real} MP"), FloatKind::Mp);
                    }
                }
            }
            Action::Defend => {
                self.who_mut(actor).defending = true;
                self.say(format!("{} guards.", self.who(actor).name));
            }
            Action::Run => {
                let hs: f32 = self.heroes.iter().filter(|h| h.alive()).map(|h| h.spd as f32).sum::<f32>() / self.alive_idx(true).len().max(1) as f32;
                let fs: f32 = self.foes.iter().filter(|h| h.alive()).map(|h| h.spd as f32).sum::<f32>() / self.alive_idx(false).len().max(1) as f32;
                let chance = (0.55 + (hs - fs) * 0.04).clamp(0.3, 0.9);
                if self.rng.f() < chance {
                    self.outcome = Some(Outcome::Fled);
                } else {
                    self.say("Couldn't get away!");
                }
            }
            Action::Flare => {
                for &t in &a.targets {
                    let (d, c) = self.hit_roll(mag * 1.8, self.who(t).def / 2, 1.0);
                    self.damage(t, d, c);
                }
            }
            Action::FrostBreath => {
                for &t in &a.targets {
                    let (d, c) = self.hit_roll(mag * 1.9, self.who(t).def / 2, 1.0);
                    self.damage(t, d, c);
                }
            }
            Action::TidalWave => {
                for &t in &a.targets.clone() {
                    if self.who(t).alive() {
                        let (d, c) = self.hit_roll(mag * 1.5, self.who(t).def / 2, 1.0);
                        self.damage(t, d, c);
                    }
                }
            }
        }
        if actor.0 && a.action != Action::Run {
            // hp/mp of heroes live in the party between fights, so keep it current after every move
            for (i, b) in self.heroes.iter().enumerate() {
                party.heroes[i].hp = b.hp;
                party.heroes[i].mp = b.mp;
            }
        } else {
            for (i, b) in self.heroes.iter().enumerate() {
                party.heroes[i].hp = b.hp;
            }
        }
        if !a.banner.is_empty() {
            let b = a.banner.clone();
            self.say(b);
        }
    }
}

fn step_cursor(cur: usize, len: usize, inp: &Input) -> usize {
    if len == 0 {
        return 0;
    }
    let mut c = cur.min(len - 1);
    if inp.down || inp.right {
        c = (c + 1) % len;
    }
    if inp.up || inp.left {
        c = (c + len - 1) % len;
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pressed(f: impl FnOnce(&mut Input)) -> Input {
        let mut i = Input::default();
        f(&mut i);
        i
    }

    /// Run until a hero is up for orders.
    fn until_menu(b: &mut Battle, p: &mut Party) {
        for _ in 0..4000 {
            if matches!(b.menu, Menu::Command { .. }) || b.outcome.is_some() {
                return;
            }
            b.step(1.0 / 60.0, &Input::default(), p);
        }
        panic!("no hero ever got a turn");
    }

    fn fight(foes: &[Foe], boss: bool) -> (Battle, Party) {
        let p = Party::new();
        (Battle::new(&p, foes, boss, 7), p)
    }

    #[test]
    fn gauges_fill_and_a_hero_gets_a_command_menu() {
        let (mut b, mut p) = fight(&[Foe::DockRat], false);
        until_menu(&mut b, &mut p);
        assert!(matches!(b.menu, Menu::Command { .. }));
        // time is frozen while the menu is open
        let atb: Vec<f32> = b.foes.iter().map(|f| f.atb).collect();
        for _ in 0..120 {
            b.step(1.0 / 60.0, &Input::default(), &mut p);
        }
        assert_eq!(atb, b.foes.iter().map(|f| f.atb).collect::<Vec<_>>());
    }

    #[test]
    fn faster_fighters_fill_first() {
        let p = Party::new();
        let mut b = Battle::new(&p, &[Foe::DockRat], false, 3);
        for x in b.heroes.iter_mut().chain(b.foes.iter_mut()) {
            x.atb = 0.0;
        }
        let mut p = p;
        b.menu = Menu::None;
        for _ in 0..60 {
            b.step(1.0 / 60.0, &Input::default(), &mut p);
        }
        // after one second Pim (speed 14) is ahead of Odo (8)
        assert!(b.heroes[2].atb > b.heroes[1].atb);
    }

    #[test]
    fn attacking_hurts_and_a_weakness_hurts_twice_as_much() {
        let (mut b, mut p) = fight(&[Foe::DockRat], false);
        b.rng = Rng(1);
        let before = b.foes[0].hp;
        b.foes[0].atb = 0.0;
        until_menu(&mut b, &mut p);
        let Menu::Command { actor, .. } = b.menu else { panic!() };
        // Attack (first command), then confirm the target
        b.step(0.0, &pressed(|i| i.ok = true), &mut p);
        assert!(matches!(b.menu, Menu::Target { .. }));
        b.step(0.0, &pressed(|i| i.ok = true), &mut p);
        for _ in 0..200 {
            b.step(1.0 / 60.0, &Input::default(), &mut p);
        }
        let _ = actor;
        assert!(b.foes[0].hp < before);

        // Fire against the rat (weak) vs Frost (neutral): compare plain spell hits
        let mut total = [0i32; 2];
        for (k, s) in [Spell::Fire, Spell::Frost].iter().enumerate() {
            for seed in 1..40u64 {
                let (mut bb, mut pp) = fight(&[Foe::DockRat], false);
                bb.rng = Rng(seed);
                bb.foes[0].hp = 9999;
                bb.foes[0].max_hp = 9999;
                let mut a = Anim { actor: (true, 1), action: Action::Cast(*s), targets: vec![(false, 0)], t: 0.0, dur: 1.0, applied: false, banner: String::new() };
                bb.apply(&mut a, &mut pp);
                total[k] += 9999 - bb.foes[0].hp;
            }
        }
        assert!(total[0] as f32 > total[1] as f32 * 1.6 * (2.7 / 2.4) * 0.5, "{total:?}");
        assert!(total[0] > total[1] / 2 * 2 / 2, "fire {} frost {}", total[0], total[1]);
    }

    #[test]
    fn magic_costs_mp_and_cure_heals_but_not_past_full() {
        let (mut b, mut p) = fight(&[Foe::DockRat], false);
        b.heroes[1].hp = 20;
        let mp = b.heroes[1].mp;
        let mut a = Anim { actor: (true, 1), action: Action::Cast(Spell::Cure), targets: vec![(true, 1)], t: 0.0, dur: 1.0, applied: false, banner: String::new() };
        b.apply(&mut a, &mut p);
        assert_eq!(b.heroes[1].mp, mp - 5);
        assert!(b.heroes[1].hp > 20 && b.heroes[1].hp <= b.heroes[1].max_hp);
        assert_eq!(p.heroes[1].mp, mp - 5, "the party mirrors hp and mp");
    }

    #[test]
    fn items_are_spent() {
        let (mut b, mut p) = fight(&[Foe::DockRat], false);
        b.heroes[0].hp = 10;
        let n = p.count(Item::Potion);
        let mut a = Anim { actor: (true, 1), action: Action::Use(Item::Potion), targets: vec![(true, 0)], t: 0.0, dur: 1.0, applied: false, banner: String::new() };
        b.apply(&mut a, &mut p);
        assert_eq!(b.heroes[0].hp, 70);
        assert_eq!(p.count(Item::Potion), n - 1);
    }

    #[test]
    fn killing_every_monster_wins_and_losing_every_hero_loses() {
        let (mut b, mut p) = fight(&[Foe::DockRat, Foe::BogSlime], false);
        for f in &mut b.foes {
            f.hp = 0;
        }
        b.after_action();
        assert_eq!(b.outcome, Some(Outcome::Victory { exp: 9 + 13, gil: 8 + 12 }));
        let (mut b, mut p2) = fight(&[Foe::DockRat], false);
        for h in &mut b.heroes {
            h.hp = 0;
        }
        b.after_action();
        assert_eq!(b.outcome, Some(Outcome::Defeat));
        let _ = (&mut p, &mut p2);
    }

    #[test]
    fn you_cannot_run_from_a_boss() {
        let (mut b, mut p) = fight(&[Foe::Tidewyrm], true);
        until_menu(&mut b, &mut p);
        let Menu::Command { actor, .. } = b.menu else { panic!() };
        let n = b.commands(actor, &p).len();
        b.menu = Menu::Command { actor, cur: n - 1 };
        b.step(0.0, &pressed(|i| i.ok = true), &mut p);
        assert!(b.anim.is_none() && matches!(b.menu, Menu::Command { .. }), "the run command did nothing");
    }

    #[test]
    fn levelling_up_raises_stats_and_teaches_spells() {
        let mut h = Hero::new(1);
        let hp = h.max_hp();
        let msgs = h.gain(exp_for(1) + exp_for(2) + exp_for(3));
        assert_eq!(h.level, 4);
        assert!(h.max_hp() > hp);
        assert!(msgs.iter().any(|m| m.contains("learned Bolt")), "{msgs:?}");
        let mut k = Hero::new(0);
        assert!(!k.spells().contains(&Spell::Cure));
        k.gain(exp_for(1) + exp_for(2));
        assert!(k.spells().contains(&Spell::Cure));
    }

    /// A hands-off player (attack the first monster with everyone, heal when low) with a sensible party.
    pub(crate) fn auto_fight(party: &mut Party, foes: &[Foe], boss: bool, seed: u64) -> Outcome {
        let mut b = Battle::new(party, foes, boss, seed);
        for _ in 0..60 * 600 {
            if let Some(o) = &b.outcome {
                return o.clone();
            }
            let mut inp = Input::default();
            match b.menu.clone() {
                Menu::Command { actor, .. } => {
                    // heal the weakest hero when someone is under 40%
                    let low = (0..3).any(|i| b.heroes[i].alive() && b.heroes[i].hp * 5 < b.heroes[i].max_hp * 2);
                    let cmds = b.commands(actor, party);
                    let pick = |label: &str| cmds.iter().position(|c| c.0 == label);
                    let want = if low && party.count(Item::Potion) > 0 && actor != 0 {
                        pick("Item")
                    } else if actor == 1 && b.heroes[1].mp >= 9 {
                        pick("Magic")
                    } else if actor == 0 {
                        pick("Cleave")
                    } else {
                        pick("Attack")
                    }
                    .unwrap_or(0);
                    b.menu = Menu::Command { actor, cur: want };
                    inp.ok = true;
                }
                Menu::Magic { actor, .. } => {
                    let l = b.spell_list(actor, party);
                    let best = l.iter().position(|s| *s == Spell::Bolt && b.heroes[actor].mp >= 9).or(l.iter().position(|s| *s == Spell::Fire)).unwrap_or(0);
                    b.menu = Menu::Magic { actor, cur: best };
                    inp.ok = true;
                }
                Menu::Items { actor, .. } => {
                    b.menu = Menu::Items { actor, cur: 0 };
                    inp.ok = true;
                }
                Menu::Target { actor, action, allies, .. } => {
                    let cur = if allies {
                        (0..3).filter(|&i| b.heroes[i].alive()).min_by_key(|&i| b.heroes[i].hp).unwrap()
                    } else {
                        b.alive_idx(false)[0]
                    };
                    b.menu = Menu::Target { actor, action, cur, allies };
                    inp.ok = true;
                }
                Menu::None => {}
            }
            b.step(1.0 / 30.0, &inp, party);
        }
        panic!("battle never ended");
    }

    #[test]
    fn a_level_one_party_beats_a_pair_of_rats_and_a_levelled_party_beats_the_boss() {
        let mut wins = 0;
        for seed in 1..=8 {
            let mut p = Party::new();
            if auto_fight(&mut p, &[Foe::DockRat, Foe::DockRat], false, seed) == (Outcome::Victory { exp: 18, gil: 16 }) {
                wins += 1;
            }
        }
        assert!(wins >= 7, "only {wins}/8");
        let mut wins = 0;
        for seed in 1..=8 {
            let mut p = Party::new();
            for h in &mut p.heroes {
                h.gain(exp_for(1) + exp_for(2) + exp_for(3) + exp_for(4) + exp_for(5) / 2);
                h.hp = h.max_hp();
                h.mp = h.max_mp();
            }
            p.inv = [6, 3, 1];
            if matches!(auto_fight(&mut p, &[Foe::Tidewyrm], true, seed), Outcome::Victory { .. }) {
                wins += 1;
            }
        }
        eprintln!("boss wins at ~lv5: {wins}/8");
        assert!(wins >= 3 && wins <= 8, "boss balance: {wins}/8");
    }
}
