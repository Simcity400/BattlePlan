use crate::dice::Dice;
use crate::rules::Rules;
use crate::scaled;
use crate::targeting::Role;
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    DoNotEngage,
    Low,
    Medium,
    High,
    AlwaysEngage,
}

impl Risk {
    pub const ALL: [Self; 5] = [Self::DoNotEngage, Self::Low, Self::Medium, Self::High, Self::AlwaysEngage];

    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Withdrawal {
    pub decision_bonus: i64,
    pub later_decision_bonus: i64,
    pub enemy_factor: i64,
}

pub(crate) fn strength_floor(rules: &Rules, risk: Risk, role: Role) -> i64 {
    let floor = match risk {
        Risk::DoNotEngage | Risk::Low => rules.retreat_strength[0],
        Risk::Medium => rules.retreat_strength[1],
        Risk::High | Risk::AlwaysEngage => rules.retreat_strength[2],
    };
    match role {
        Role::Capital | Role::Carrier => scaled(floor, rules.capital_retreat_factor),
        Role::Screen | Role::Support | Role::Submarine | Role::Convoy => floor,
    }
}

pub fn decides(rules: &Rules, withdrawal: Withdrawal, hours: i32, dice: &mut Dice) -> bool {
    let chance = scaled(withdrawal.decision_bonus + SCALE, rules.retreat_decision_chance);
    let chance = if rules.initial_hours < hours { scaled(withdrawal.later_decision_bonus + SCALE, chance) } else { chance };
    let chance = scaled(withdrawal.enemy_factor + SCALE, chance).clamp(0, SCALE);
    dice.roll() <= chance
}
