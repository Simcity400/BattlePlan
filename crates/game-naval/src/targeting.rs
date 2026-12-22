use crate::dice::Dice;
use crate::{Weapon, scaled};
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Screen,
    Capital,
    Carrier,
    Support,
    Submarine,
    Convoy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Line {
    Front = 1,
    Battle = 2,
    Rear = 3,
}

impl Role {
    pub const fn line(self) -> Option<Line> {
        match self {
            Self::Screen => Some(Line::Front),
            Self::Capital => Some(Line::Battle),
            Self::Carrier | Self::Support | Self::Convoy => Some(Line::Rear),
            Self::Submarine => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Engaged,
    Waiting,
    Escaping,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Present {
    pub capitals: u32,
    pub screens: u32,
    pub carriers: u32,
    pub convoys: u32,
    pub support: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screening {
    pub capitals: i64,
    pub rear: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub role: Role,
    pub activity: Activity,
    pub strength_ratio: i64,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aim {
    pub weapon: Weapon,
    pub shooter: Role,
    pub cautious: Caution,
    pub anti_submarine_attack: i64,
    pub torpedo_screen_penetration: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caution {
    PrefersRear,
    PrefersBattleLine,
    TakesAnything,
}

pub fn reach(aim: &Aim, enemy: &Present, screening: Screening, dice: &mut Dice) -> Line {
    match aim.weapon {
        Weapon::HeavyGuns if enemy.capitals == 0 || enemy.screens == 0 => Line::Rear,
        Weapon::HeavyGuns => Line::Battle,
        Weapon::LightGuns if enemy.screens != 0 => Line::Front,
        Weapon::LightGuns if enemy.capitals != 0 => Line::Battle,
        Weapon::LightGuns => Line::Rear,
        Weapon::Torpedoes => {
            let held = |screening: i64| {
                if aim.shooter == Role::Convoy || aim.torpedo_screen_penetration == 0 {
                    return screening;
                }
                (SCALE - scaled((SCALE - screening).max(0), aim.torpedo_screen_penetration + SCALE)).max(0)
            };
            let (capitals, rear) = (held(screening.capitals), held(screening.rear));
            let roll = dice.roll();
            if capitals >= roll {
                Line::Front
            } else if rear < roll {
                Line::Rear
            } else {
                Line::Battle
            }
        }
    }
}

fn nearest(aim: &Aim, enemy: &Present) -> Line {
    let rear = enemy.support + enemy.convoys + enemy.carriers;
    match (aim.shooter, aim.cautious) {
        (Role::Submarine, Caution::PrefersRear) if rear > 0 => Line::Rear,
        (Role::Submarine, Caution::PrefersRear | Caution::PrefersBattleLine) if enemy.capitals + rear > 0 => Line::Battle,
        _ => Line::Front,
    }
}

pub fn weight(aim: &Aim, target: &Candidate) -> i64 {
    let guns_or_torpedoes = matches!(aim.weapon, Weapon::HeavyGuns | Weapon::Torpedoes);
    let (interest, hurt) = match target.role {
        Role::Convoy => {
            let base = if aim.shooter == Role::Submarine { 4_000_000 } else { 400_000 };
            let base = if guns_or_torpedoes { base * 15 } else { base };
            (base, scaled(SCALE - target.strength_ratio, 1_000_000) + SCALE)
        }
        role => {
            let base = match role {
                Role::Capital => 200_000,
                Role::Screen => 300_000,
                Role::Submarine if aim.anti_submarine_attack < 1 => return 0,
                Role::Submarine => 400_000,
                Role::Carrier | Role::Support | Role::Convoy => SCALE,
            };
            let base = match (guns_or_torpedoes, role) {
                (true, Role::Capital | Role::Carrier) => base * 15,
                (false, Role::Screen) => base * 2,
                _ => base,
            };
            (base, 2 * SCALE - target.strength_ratio)
        }
    };
    let weight = scaled(hurt, interest);
    match target.activity {
        Activity::Engaged => scaled(weight, 150_000),
        Activity::Escaping => scaled(weight, 50_000),
        Activity::Waiting => weight,
    }
}

pub fn choose(
    aim: &Aim,
    enemy: &Present,
    screening: Screening,
    candidates: &[Option<Candidate>],
    options: &mut Vec<(usize, i64)>,
    dice: &mut Dice,
) -> Option<usize> {
    let farthest = reach(aim, enemy, screening, dice);
    let closest = nearest(aim, enemy);
    let hunting = aim.shooter == Role::Submarine;
    options.clear();
    let (mut favourite, mut best, mut total) = (0, 0, 0_i64);
    for (index, target) in candidates.iter().enumerate().filter_map(|(index, held)| held.as_ref().map(|target| (index, target))) {
        let out_of_reach = target.role.line().is_some_and(|line| line > farthest || line < closest);
        let submerged = target.role == Role::Submarine
            && aim.weapon != Weapon::LightGuns
            && !(hunting && target.activity == Activity::Escaping);
        if target.hidden || out_of_reach || submerged {
            continue;
        }
        let weight = weight(aim, target);
        if weight > 0 {
            if best < weight {
                (favourite, best) = (options.len(), weight);
            }
            options.push((index, weight));
            total += weight;
        }
    }
    if options.is_empty() {
        return None;
    }
    let drawn = scaled(dice.roll(), total);
    let mut reached = best;
    let picked = if reached < drawn {
        options
            .iter()
            .enumerate()
            .filter(|&(at, _)| at != favourite)
            .find_map(|(_, &(index, weight))| {
                reached += weight;
                (drawn <= reached).then_some(index)
            })
    } else {
        None
    };
    Some(picked.unwrap_or(options[favourite].0))
}
