pub mod air;
pub mod battle;
pub mod command;
pub mod concealment;
pub mod damage;
pub mod dice;
pub mod encounter;
pub mod experience;
pub mod factors;
pub mod gunnery;
pub mod operation;
pub mod outcome;
pub mod retreat;
pub mod rivalry;
pub mod rules;
pub mod ship;
pub mod standing;
pub mod targeting;

use game_base::fixed5::SCALE;

pub(crate) const fn scaled(value: i64, factor: i64) -> i64 {
    value.wrapping_mul(factor) / SCALE
}

pub(crate) fn ratio(numerator: i64, denominator: i64) -> i64 {
    game_base::fixed5::fraction(numerator, denominator).unwrap_or(0xffff_ffff)
}

pub(crate) const fn rounded(value: i64) -> i64 {
    let whole = value / SCALE;
    match value % SCALE {
        50_000.. => whole + 1,
        i64::MIN..=-50_000 => whole - 1,
        _ => whole,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weapon {
    HeavyGuns,
    Torpedoes,
    LightGuns,
}

impl Weapon {
    pub const ALL: [Self; 3] = [Self::HeavyGuns, Self::Torpedoes, Self::LightGuns];

    pub const fn index(self) -> usize {
        match self {
            Self::HeavyGuns => 0,
            Self::Torpedoes => 1,
            Self::LightGuns => 2,
        }
    }
}
