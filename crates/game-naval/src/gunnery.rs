use crate::damage::{Blow, Hull};
use crate::dice::Dice;
use crate::rules::Rules;
use crate::targeting::Role;
use crate::{Weapon, ratio, scaled};
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shooter {
    pub weapon: Weapon,
    pub attack: i64,
    pub piercing: i64,
    pub anti_submarine_attack: i64,
    pub rivalry: i64,
    pub hit_chance_bonus: i64,
    pub damage_bonus: i64,
    pub critical_bonus: i64,
    pub organisation_ratio: i64,
    pub crew_ratio: Option<i64>,
    pub positioning: i64,
    pub cooldown: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Defence {
    pub role: Role,
    pub profile: i64,
    pub armour: i64,
    pub damage_resistance: i64,
    pub critical_vulnerability: i64,
    pub torpedo_critical_vulnerability: i64,
    pub torpedo_damage_reduction: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot {
    pub damage: i64,
    pub hit_chance: i64,
    pub critical_chance: i64,
    pub critical_damage: i64,
    pub reduction: Option<i64>,
    pub cooldown: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub blow: Blow,
    pub critical: bool,
    pub part: Option<usize>,
    pub lost: i64,
}

pub fn cooldown(rules: &Rules, weapon: Weapon, torpedo_cooldown_bonus: i64) -> i64 {
    let hours = rules.gun_cooldowns[weapon.index()];
    let hours = if weapon == Weapon::Torpedoes { scaled(hours, torpedo_cooldown_bonus + SCALE) } else { hours };
    hours.max(rules.minimum_cooldown)
}

pub fn reload(charge: &mut i64, cooldown: i64) -> bool {
    let part = cooldown % SCALE;
    let full = if part > 0 { cooldown - part + SCALE } else { cooldown - part };
    *charge = (*charge + SCALE).min(full);
    *charge >= cooldown
}

pub fn pierced(rules: &Rules, values: &[i64], armour: i64, piercing: i64) -> i64 {
    let share = if armour == 0 { 100 * SCALE } else { ratio(piercing, armour) };
    rules
        .piercing_thresholds
        .iter()
        .zip(values)
        .find_map(|(&threshold, &value)| (threshold <= share).then_some(value))
        .unwrap_or_else(|| values.first().copied().unwrap_or_default() + SCALE)
}

fn hit_chance(rules: &Rules, shooter: &Shooter, target: &Defence) -> i64 {
    let submarine = target.role == Role::Submarine;
    let base = scaled(rules.base_hit_chance, 100 * SCALE);
    let base = if submarine { scaled(base, rules.depth_charge_hit_chance) } else { base };
    let gun = if submarine { rules.depth_charge_profile } else { rules.gun_profiles[shooter.weapon.index()] };
    let exposed = ratio(target.profile, gun);
    let exposed = scaled(exposed, exposed);
    let exposed = if exposed < rules.minimum_profile_factor { rules.minimum_profile_factor } else { exposed.min(SCALE) };
    let order = scaled(SCALE - shooter.organisation_ratio, rules.low_organisation_hit_penalty) + SCALE;
    let crew = shooter.crew_ratio.map_or(0, |crew| scaled(SCALE - crew, rules.low_manpower_hit_penalty));
    let chance = scaled((order + crew).max(0), scaled(exposed, base));
    scaled(chance, shooter.hit_chance_bonus + SCALE).max(scaled(rules.minimum_hit_chance, 100 * SCALE))
}

pub fn shot(rules: &Rules, shooter: &Shooter, target: &Defence, reliability: i64) -> Option<Shot> {
    let submarine = target.role == Role::Submarine;
    let frailty = SCALE - reliability.min(SCALE);
    let (attack, critical_chance, critical_damage, reduction) = if shooter.weapon == Weapon::Torpedoes {
        let attack = scaled(shooter.attack, shooter.rivalry);
        if submarine || attack < 1 {
            return None;
        }
        let chance = scaled(rules.torpedo_critical_chance, target.torpedo_critical_vulnerability + SCALE).max(0);
        (attack, chance, rules.torpedo_critical_damage, Some(SCALE - target.torpedo_damage_reduction))
    } else {
        let attack = match (submarine, shooter.weapon) {
            (true, Weapon::LightGuns) if shooter.anti_submarine_attack > 0 => {
                scaled(shooter.anti_submarine_attack, rules.depth_charge_damage)
            }
            (true, _) => return None,
            (false, _) => shooter.attack,
        };
        let attack = scaled(scaled(attack, shooter.rivalry), pierced(rules, &rules.piercing_damage, target.armour, shooter.piercing));
        let chance = scaled(frailty, rules.base_critical_chance);
        let chance = scaled(chance, pierced(rules, &rules.piercing_critical, target.armour, shooter.piercing)).max(0);
        let reduction = (target.armour >= shooter.piercing).then(|| {
            let shortfall = if target.armour > 0 { SCALE - ratio(shooter.piercing, target.armour) } else { SCALE };
            (scaled(shortfall, rules.armour_damage_reduction) + SCALE).clamp(0, SCALE)
        });
        (attack, chance, scaled(frailty, rules.critical_damage) + SCALE, reduction)
    };
    if attack < 1 {
        return None;
    }
    let lost_position = rules.positioning_damage_penalty - scaled(rules.positioning_damage_penalty, shooter.positioning);
    let strength = SCALE - lost_position + shooter.damage_bonus - target.damage_resistance;
    Some(Shot {
        damage: scaled(attack, strength).max(0),
        hit_chance: hit_chance(rules, shooter, target),
        critical_chance: scaled(critical_chance, SCALE + shooter.critical_bonus + target.critical_vulnerability),
        critical_damage,
        reduction,
        cooldown: shooter.cooldown,
    })
}

pub fn fire(rules: &Rules, shot: &Shot, charge: &mut i64, target: &mut Hull, dice: &mut Dice) -> Vec<Hit> {
    let mut hits = Vec::new();
    while shot.cooldown <= *charge && !target.sunk() {
        *charge -= shot.cooldown;
        if dice.roll() * 100 >= shot.hit_chance {
            continue;
        }
        let spread = scaled(dice.roll() - 5_000, rules.damage_randomness) + SCALE;
        let damage = scaled(spread, shot.damage);
        if damage < 1 {
            continue;
        }
        let critical = shot.critical_chance > 0 && dice.roll() <= shot.critical_chance;
        let damage = shot.reduction.map_or(damage, |kept| scaled(damage, kept));
        let mut blow = Blow {
            strength: scaled(rules.damage_to_strength, damage),
            organisation: scaled(scaled(SCALE - target.strength_ratio(), damage), rules.damage_to_organisation),
        };
        let part = if critical { target.strike_part(rules.critical_part_chance, &mut blow, dice) } else { None };
        if critical && part.is_none() {
            blow = Blow {
                strength: scaled(shot.critical_damage, blow.strength),
                organisation: scaled(shot.critical_damage, blow.organisation),
            };
        }
        let lost = target.take(rules, blow);
        hits.push(Hit { blow, critical, part, lost });
    }
    hits
}
