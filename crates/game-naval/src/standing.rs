use crate::factors::{Factor, Factors};
use crate::rules::Rules;
use crate::{ratio, scaled};
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fleet {
    pub ships: u32,
    pub capitals: u32,
    pub screens: u32,
    pub carriers: u32,
    pub convoys: u32,
    pub submarines: u32,
    pub surface_detection: i64,
    pub carrier_planes: i64,
    pub carrier_fill: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Position {
    pub value: i64,
    pub base: i64,
    pub command: i64,
    pub initial_defence: i64,
    pub escort: i64,
    pub detection: i64,
    pub larger_fleet: i64,
    pub carrier_air: i64,
    pub late_arrivals: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct Situation<'a> {
    pub own: &'a Fleet,
    pub enemy: &'a Fleet,
    pub command: &'a Factors,
    pub setting: &'a Factors,
    pub enemy_leader: &'a Factors,
    pub defender: bool,
    pub hours: i32,
    pub escort: i64,
    pub late_arrivals: i64,
}

pub fn position(rules: &Rules, at: &Situation<'_>) -> Position {
    let command = at.command[Factor::Positioning];
    let initial_defence = if at.defender && at.hours < rules.initial_hours {
        at.setting[Factor::EnemyInitialPositioning] + at.enemy_leader[Factor::EnemyInitialPositioning]
    } else {
        0
    };
    let detection = scaled(
        ratio(at.own.surface_detection - at.enemy.surface_detection, 100 * SCALE),
        rules.detection_to_positioning,
    );
    let detection = detection.min(rules.most_detection_positioning).max(0);
    let larger_fleet = if at.enemy.ships == 0 || i64::from(at.own.ships) < i64::from(rules.larger_fleet_from) {
        0
    } else {
        let share = ratio(i64::from(at.own.ships) * SCALE, i64::from(at.enemy.ships) * SCALE);
        let penalty = scaled(share - SCALE, rules.larger_fleet_penalty);
        scaled(at.enemy_leader[Factor::FleetSizePenalty] + SCALE, penalty).min(rules.most_larger_fleet_penalty).max(0)
    };
    let carrier_air = if at.enemy.carrier_planes <= 0 {
        0
    } else {
        let share = ratio(at.own.carrier_planes, at.enemy.carrier_planes);
        scaled(scaled(SCALE - share, rules.carrier_air_penalty), at.enemy.carrier_fill)
            .min(rules.most_carrier_air_penalty)
            .max(0)
    };
    let late_arrivals = at.late_arrivals.max(0);
    let value = rules.base_positioning + command + initial_defence + at.escort + detection
        - larger_fleet
        - carrier_air
        - late_arrivals;
    Position {
        value: value.clamp(0, SCALE),
        base: rules.base_positioning,
        command,
        initial_defence,
        escort: at.escort,
        detection,
        larger_fleet,
        carrier_air,
        late_arrivals,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cover {
    pub capitals: i64,
    pub rear: i64,
}

impl Cover {
    pub fn combined(self) -> i64 {
        SCALE - scaled(SCALE - self.rear, SCALE - self.capitals)
    }
}

fn needed(convoys: u32, per_convoy: i64, others: u32, per_other: i64) -> i64 {
    let demand = i64::from(convoys) * per_convoy + i64::from(others) * per_other;
    demand / SCALE + i64::from(demand > 0 && demand % SCALE != 0)
}

fn covered(held: u32, demand: i64, factor: i64) -> i64 {
    if held == 0 && demand == 0 {
        return SCALE;
    }
    scaled(ratio(i64::from(held) * SCALE, demand * SCALE), factor).clamp(0, SCALE)
}

pub fn cover(rules: &Rules, fleet: &Fleet, command: &Factors, country: &Factors, positioning: i64) -> Cover {
    let lost = rules.screening_positioning_penalty - scaled(positioning, rules.screening_positioning_penalty);
    let factor = (SCALE + command[Factor::ScreeningEfficiency] - lost).max(1_000);
    let screens = needed(fleet.convoys, rules.screens_per_convoy, fleet.capitals + fleet.carriers, rules.screens_per_capital);
    let mut capitals = covered(fleet.screens, screens, factor);
    if capitals == 0 && fleet.submarines == 0 {
        capitals += country[Factor::ScreeningWithoutScreens].max(0);
    }
    let escorts = needed(fleet.convoys, rules.capitals_per_convoy, fleet.carriers, rules.capitals_per_carrier);
    Cover { capitals, rear: covered(fleet.capitals, escorts, factor) }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Might {
    pub ships: i64,
    pub screens: i64,
    pub submarines: i64,
    pub light: i64,
    pub heavy: i64,
    pub depth_charges: i64,
    pub torpedoes: i64,
    pub strength: i64,
    pub full_strength: i64,
    pub organisation: i64,
    pub full_organisation: i64,
}

fn force(rules: &Rules, own: &Might, enemy: &Might) -> i64 {
    if own.ships == own.submarines && enemy.depth_charges == 0 {
        return 1_000 * SCALE;
    }
    if enemy.ships == enemy.submarines && own.depth_charges == 0 {
        return 0;
    }
    let heavy = own.ships - own.screens - own.submarines;
    let screened = if heavy > 0 && rules.screens_per_capital != 0 {
        ratio(ratio(own.screens * SCALE, heavy * SCALE), rules.screens_per_capital).clamp(0, SCALE)
    } else {
        SCALE
    };
    let part = |held: i64, full: i64| if full == 0 { 0 } else { ratio(held, full) };
    let guns = scaled(own.light, rules.odds_light_on_heavy)
        + scaled(own.light, rules.odds_light_on_light)
        + scaled(own.heavy, rules.odds_heavy_on_heavy)
        + scaled(own.heavy, rules.odds_heavy_on_light)
        + scaled(own.torpedoes, rules.odds_torpedo_on_heavy)
        + scaled(own.torpedoes, rules.odds_torpedo_on_light);
    let health = scaled(part(own.strength, own.full_strength), 40_000)
        + scaled(part(own.organisation, own.full_organisation), 60_000);
    scaled(scaled(guns, scaled(screened, 25_000) + 75_000), scaled(health, 75_000) + 25_000)
}

pub(crate) fn odds(rules: &Rules, own: &Might, enemy: &Might) -> i64 {
    ratio(force(rules, own, enemy), force(rules, enemy, own).max(10_000)).min(10 * SCALE)
}

pub fn balance(rules: &Rules, own: &Might, enemy: &Might) -> i64 {
    let (ours, theirs) = (force(rules, own, enemy), force(rules, enemy, own));
    if ours + theirs == 0 { SCALE / 2 } else { ratio(ours, ours + theirs).clamp(0, SCALE) }
}

pub fn accepts(rules: &Rules, risk: crate::retreat::Risk, odds: i64) -> bool {
    rules.risk_values[risk.index()].saturating_mul(odds) / SCALE >= SCALE
}
