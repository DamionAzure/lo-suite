//! What a companion pet looks like: its kind, its colours and what it wears. Plain data with names, so a look can be
//! saved as text (`species=cat colour=mint accessory=bow`) and cycled from a menu.
use std::fmt;

macro_rules! choices {
    ($(#[$m:meta])* $name:ident { $($v:ident => $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
        pub enum $name { #[default] $($v),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),+];
            pub fn name(self) -> &'static str { match self { $($name::$v => $s),+ } }
            pub fn parse(text: &str) -> Option<$name> {
                let t = text.trim().to_ascii_lowercase();
                $name::ALL.iter().copied().find(|c| c.name() == t)
            }
            /// The next one in the list, wrapping round.
            pub fn next(self) -> $name {
                let i = $name::ALL.iter().position(|c| *c == self).unwrap_or(0);
                $name::ALL[(i + 1) % $name::ALL.len()]
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.name()) }
        }
    };
}

choices! {
    /// The shape of the pet.
    Species { Blob => "blob", Cat => "cat", Bunny => "bunny", Bear => "bear", Robot => "robot" }
}
choices! {
    /// Its fur (or paint).
    Colour { Peach => "peach", Grey => "grey", Snow => "snow", Cocoa => "cocoa", Mint => "mint", Lilac => "lilac" }
}
choices! {
    Accessory { Nothing => "none", Bow => "bow", Hat => "hat", Scarf => "scarf", Glasses => "glasses" }
}

impl Colour {
    /// (body, belly and face patch), each linear RGB 0..1.
    pub fn fur(self) -> ([f32; 3], [f32; 3]) {
        match self {
            Colour::Peach => ([0.96, 0.66, 0.50], [1.0, 0.88, 0.78]),
            Colour::Grey => ([0.60, 0.62, 0.68], [0.86, 0.87, 0.91]),
            Colour::Snow => ([0.95, 0.95, 0.97], [1.0, 0.97, 0.95]),
            Colour::Cocoa => ([0.50, 0.33, 0.24], [0.80, 0.64, 0.50]),
            Colour::Mint => ([0.50, 0.82, 0.66], [0.85, 0.97, 0.88]),
            Colour::Lilac => ([0.72, 0.60, 0.90], [0.93, 0.88, 1.0]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Look {
    pub species: Species,
    pub colour: Colour,
    pub accessory: Accessory,
}

impl Look {
    /// The `n`-th of a set of looks that differ from each other (so several pets are easy to tell apart).
    pub fn variety(n: usize) -> Look {
        let species = Species::ALL[n % Species::ALL.len()];
        let colour = Colour::ALL[(n * 2) % Colour::ALL.len()];
        let accessory = if n == 0 { Accessory::Nothing } else { Accessory::ALL[(n + 1) % Accessory::ALL.len()] };
        Look { species, colour, accessory }
    }

    pub fn describe(&self) -> String {
        match self.accessory {
            Accessory::Nothing => format!("{} {}", self.colour, self.species),
            a => format!("{} {} with {} {}", self.colour, self.species, if a == Accessory::Glasses { "" } else { "a" }, a).replace("  ", " "),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_parse_back_and_cycling_visits_everything_once_then_wraps() {
        for s in Species::ALL {
            assert_eq!(Species::parse(s.name()), Some(*s));
        }
        assert_eq!(Colour::parse("  MINT "), Some(Colour::Mint));
        assert_eq!(Accessory::parse("none"), Some(Accessory::Nothing));
        assert_eq!(Species::parse("dragon"), None);
        let mut seen = vec![Species::default()];
        let mut s = Species::default();
        for _ in 0..Species::ALL.len() - 1 {
            s = s.next();
            assert!(!seen.contains(&s));
            seen.push(s);
        }
        assert_eq!(s.next(), Species::default(), "wraps");
    }

    #[test]
    fn the_first_variety_is_the_original_blob_and_the_others_all_differ() {
        assert_eq!(Look::variety(0), Look { species: Species::Blob, colour: Colour::Peach, accessory: Accessory::Nothing });
        let looks: Vec<Look> = (0..5).map(Look::variety).collect();
        for i in 0..looks.len() {
            for j in i + 1..looks.len() {
                assert_ne!(looks[i], looks[j], "{i} and {j}");
            }
        }
    }

    #[test]
    fn colours_are_distinct_and_valid() {
        for c in Colour::ALL {
            let (fur, belly) = c.fur();
            assert!(fur.iter().chain(&belly).all(|v| (0.0..=1.0).contains(v)));
        }
        assert_ne!(Colour::Mint.fur().0, Colour::Lilac.fur().0);
    }

    #[test]
    fn a_look_can_be_described_in_words() {
        assert_eq!(Look::variety(0).describe(), "peach blob");
        let l = Look { species: Species::Cat, colour: Colour::Mint, accessory: Accessory::Bow };
        assert_eq!(l.describe(), "mint cat with a bow");
        let g = Look { accessory: Accessory::Glasses, ..l };
        assert_eq!(g.describe(), "mint cat with glasses");
    }
}
