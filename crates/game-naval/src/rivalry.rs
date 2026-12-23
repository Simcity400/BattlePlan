use crate::targeting::Role;
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Against {
    pub spotting: i64,
    pub hit_chance: i64,
    pub critical_chance: i64,
    pub attack: [i64; 3],
    pub armour: [i64; 3],
}

const fn kind(role: Role) -> Option<usize> {
    match role {
        Role::Submarine => Some(0),
        Role::Capital => Some(1),
        Role::Screen => Some(2),
        Role::Carrier | Role::Convoy | Role::Support => None,
    }
}

fn share(held: &[i64; 3], role: Role) -> i64 {
    kind(role).map_or(SCALE, |at| held[at].wrapping_add(SCALE).max(0))
}

impl Against {
    pub fn named(&mut self, name: &str) -> Option<&mut i64> {
        Some(match name {
            "spotting_chance_against" => &mut self.spotting,
            "naval_hit_chance_against" => &mut self.hit_chance,
            "naval_critical_score_chance_factor_against" => &mut self.critical_chance,
            "navy_submarine_attack_factor_against" => &mut self.attack[0],
            "navy_submarine_defence_factor_against" => &mut self.armour[0],
            "navy_capital_ship_attack_factor_against" => &mut self.attack[1],
            "navy_capital_ship_defence_factor_against" => &mut self.armour[1],
            "navy_screen_attack_factor_against" => &mut self.attack[2],
            "navy_screen_defence_factor_against" => &mut self.armour[2],
            _ => return None,
        })
    }

    pub fn add(&mut self, other: &Self) {
        let more = [other.spotting, other.hit_chance, other.critical_chance].into_iter().chain(other.attack).chain(other.armour);
        let held = [&mut self.spotting, &mut self.hit_chance, &mut self.critical_chance].into_iter().chain(&mut self.attack).chain(&mut self.armour);
        for (held, more) in held.zip(more) {
            *held = held.wrapping_add(more);
        }
    }

    pub fn attack(&self, role: Role) -> i64 {
        share(&self.attack, role)
    }

    pub fn armour(&self, role: Role) -> i64 {
        share(&self.armour, role)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rivalries(Vec<Vec<Against>>);

impl Rivalries {
    pub fn new(held: Vec<Vec<Against>>) -> Self {
        let known = held.iter().flatten().any(|against| *against != Against::default());
        Self(if known { held } else { Vec::new() })
    }

    pub fn of(&self, country: u32, rival: u32) -> Against {
        let at = |index: u32| usize::try_from(index).unwrap_or(usize::MAX);
        self.0.get(at(country)).and_then(|rivals| rivals.get(at(rival))).copied().unwrap_or_default()
    }
}
