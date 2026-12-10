//! Game data: heroes, spells, items and monsters.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Potion,
    Ether,
    Tonic,
}

impl Item {
    pub const ALL: [Item; 3] = [Item::Potion, Item::Ether, Item::Tonic];
    pub fn name(self) -> &'static str {
        match self {
            Item::Potion => "Potion",
            Item::Ether => "Ether",
            Item::Tonic => "Tonic",
        }
    }
    pub fn info(self) -> &'static str {
        match self {
            Item::Potion => "Restores 60 HP",
            Item::Ether => "Restores 20 MP",
            Item::Tonic => "Fully restores one ally's HP",
        }
    }
    pub fn price(self) -> u32 {
        match self {
            Item::Potion => 20,
            Item::Ether => 60,
            Item::Tonic => 150,
        }
    }
    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spell {
    Fire,
    Frost,
    Bolt,
    Cure,
}

impl Spell {
    pub fn name(self) -> &'static str {
        match self {
            Spell::Fire => "Fire",
            Spell::Frost => "Frost",
            Spell::Bolt => "Bolt",
            Spell::Cure => "Cure",
        }
    }
    pub fn mp(self) -> i32 {
        match self {
            Spell::Fire => 4,
            Spell::Frost => 5,
            Spell::Bolt => 9,
            Spell::Cure => 5,
        }
    }
    /// Multiplier of the caster's magic stat.
    pub fn power(self) -> f32 {
        match self {
            Spell::Fire => 2.4,
            Spell::Frost => 2.7,
            Spell::Bolt => 1.9,
            Spell::Cure => 3.4,
        }
    }
    pub fn all_targets(self) -> bool {
        self == Spell::Bolt
    }
    pub fn heals(self) -> bool {
        self == Spell::Cure
    }
}

#[derive(Clone, Debug)]
pub struct HeroDef {
    pub name: &'static str,
    pub title: &'static str,
    pub hp: i32,
    pub mp: i32,
    pub atk: i32,
    pub mag: i32,
    pub def: i32,
    pub spd: i32,
    /// Spells known and the level at which they are learned.
    pub spells: &'static [(Spell, u32)],
    /// Name of the special command shown instead of "Skill" (a unique move for each hero).
    pub skill: &'static str,
}

pub const HEROES: [HeroDef; 3] = [
    HeroDef { name: "Kess", title: "Lamp Knight", hp: 130, mp: 12, atk: 16, mag: 5, def: 7, spd: 9, spells: &[(Spell::Cure, 3)], skill: "Cleave" },
    HeroDef { name: "Odo", title: "Tide Mage", hp: 84, mp: 44, atk: 7, mag: 17, def: 4, spd: 8, spells: &[(Spell::Fire, 1), (Spell::Frost, 1), (Spell::Cure, 2), (Spell::Bolt, 4)], skill: "Focus" },
    HeroDef { name: "Pim", title: "Dock Thief", hp: 98, mp: 20, atk: 12, mag: 8, def: 5, spd: 14, spells: &[(Spell::Cure, 2)], skill: "Flurry" },
];

/// Experience needed to reach the next level from `level`.
pub fn exp_for(level: u32) -> u32 {
    (28.0 * (level as f32).powf(1.55)) as u32
}

/// A hero's stat at a level (they grow steadily).
pub fn grow(base: i32, level: u32, rate: f32) -> i32 {
    (base as f32 * (1.0 + (level as f32 - 1.0) * rate)) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foe {
    DockRat,
    BogSlime,
    Wisp,
    Crab,
    Tidewyrm,
}

#[derive(Clone, Debug)]
pub struct FoeDef {
    pub name: &'static str,
    pub hp: i32,
    pub atk: i32,
    pub mag: i32,
    pub def: i32,
    pub spd: i32,
    pub exp: u32,
    pub gil: u32,
    /// Weak to this spell (double damage) / resists it (half).
    pub weak: Option<Spell>,
    pub resist: Option<Spell>,
}

impl Foe {
    pub fn def(self) -> FoeDef {
        match self {
            Foe::DockRat => FoeDef { name: "Dock Rat", hp: 46, atk: 11, mag: 0, def: 2, spd: 11, exp: 9, gil: 8, weak: Some(Spell::Fire), resist: None },
            Foe::BogSlime => FoeDef { name: "Bog Slime", hp: 70, atk: 10, mag: 0, def: 5, spd: 6, exp: 13, gil: 12, weak: Some(Spell::Bolt), resist: Some(Spell::Frost) },
            Foe::Wisp => FoeDef { name: "Lantern Wisp", hp: 52, atk: 8, mag: 13, def: 3, spd: 10, exp: 16, gil: 15, weak: Some(Spell::Frost), resist: Some(Spell::Fire) },
            Foe::Crab => FoeDef { name: "Rock Crab", hp: 96, atk: 15, mag: 0, def: 11, spd: 5, exp: 22, gil: 20, weak: Some(Spell::Bolt), resist: None },
            Foe::Tidewyrm => FoeDef { name: "Tidewyrm", hp: 620, atk: 22, mag: 18, def: 8, spd: 9, exp: 160, gil: 300, weak: Some(Spell::Bolt), resist: Some(Spell::Frost) },
        }
    }
}

/// Which monsters can turn up on the road (and how many at once, by position along it).
pub const ROAD_FOES: [Foe; 4] = [Foe::DockRat, Foe::BogSlime, Foe::Wisp, Foe::Crab];
