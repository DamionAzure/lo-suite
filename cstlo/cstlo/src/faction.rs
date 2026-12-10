//! Who is on whose side.
//!
//! Every unit in a level and every [`Projectile`](crate::projectile::Projectile) belongs to a
//! faction. Factions form two sides, and things only hurt the other side:
//!
//! | faction | who it is | side |
//! |---|---|---|
//! | `Origin` | the player (and anything the player fires) | player's side |
//! | `Ally` | friendly units, and what they fire | player's side |
//! | `Enemy` | ordinary hostile units | hostile side |
//! | `Boss` | boss units | hostile side |
//!
//! So an `Origin` BigBall can never hurt you or your allies, and an `Enemy` fireball
//! never hurts other enemies or bosses, while `Boss` and `Enemy` both hurt `Origin` and `Ally`.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Faction {
    /// The player.
    Origin,
    Ally,
    Enemy,
    Boss,
}

impl Faction {
    /// Which of the two sides this faction is on (`true` = the player's side).
    pub fn is_players_side(self) -> bool {
        matches!(self, Faction::Origin | Faction::Ally)
    }

    /// Does something of this faction hurt something of `other`?
    pub fn hostile_to(self, other: Faction) -> bool {
        self.is_players_side() != other.is_players_side()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_sides() {
        use Faction::*;
        for (a, b, hostile) in [
            (Origin, Ally, false),
            (Origin, Enemy, true),
            (Origin, Boss, true),
            (Ally, Enemy, true),
            (Ally, Boss, true),
            (Enemy, Boss, false),
            (Enemy, Enemy, false),
            (Origin, Origin, false),
        ] {
            assert_eq!(a.hostile_to(b), hostile, "{a:?} vs {b:?}");
            assert_eq!(b.hostile_to(a), hostile, "{b:?} vs {a:?}");
        }
    }
}
