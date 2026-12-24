use crate::battle::dark;
use crate::dice::Dice;
use crate::factors::{Factor, Factors};
use crate::retreat::Risk;
use crate::rivalry::Rivalries;
use crate::rules::{Hunting, Rules};
use crate::ship::{Ship, Stats};
use crate::standing::{self, Might};
use crate::targeting::Role;
use crate::{Weapon, gunnery, ratio, rounded, scaled};
use game_base::fixed5::SCALE;
use std::sync::Arc;

pub(crate) const FULLY_SPOTTED: i64 = 100 * SCALE;
const NIGHT_FROM: i64 = 80_000;
const EXPONENTIALS: [i64; 44] = [
    2,
    5,
    12,
    34,
    91,
    248,
    674,
    1_832,
    4_979,
    13_534,
    36_788,
    100_000,
    271_828,
    738_906,
    2_008_554,
    5_459_815,
    14_841_316,
    40_342_879,
    109_663_316,
    298_095_799,
    810_308_393,
    2_202_646_579,
    5_987_414_172,
    16_275_479_142,
    44_241_339_219,
    120_260_428_418,
    326_944_668_009,
    888_611_052_051,
    2_415_495_275_360,
    6_565_996_913_740,
    17_848_230_096_300,
    48_516_519_541_100,
    131_881_573_448_000,
    358_491_284_613_000,
    974_480_344_625_000,
    2_648_912_212_980_000,
    7_200_489_933_740_000,
    19_572_960_942_880_000,
    53_204_824_060_180_000,
    144_625_706_429_150_000,
    393_133_429_714_400_000,
    1_068_647_458_152_450_000,
    2_904_884_966_524_740_000,
    7_896_296_018_268_070_000,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mission {
    Hold,
    Patrol,
    StrikeForce,
    ConvoyRaiding,
    ConvoyEscort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Posture {
    OnMission,
    RunningAway,
    ReturningForRepair,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepairPriority {
    Never,
    Low,
    Medium,
    High,
    OnOrder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hangar {
    pub ship: usize,
    pub fill: i64,
    pub surface_detection: i64,
    pub submarine_detection: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskForce<'a> {
    pub ships: &'a [Ship],
    pub command: Factors,
    pub leader: Factors,
    pub mission: Mission,
    pub risk: Risk,
    pub posture: Posture,
    pub repair_priority: RepairPriority,
    pub supply: i64,
    pub terrain_speed: i64,
    pub hangars: Vec<Hangar>,
    pub efficiency: i64,
    pub hours_away: i32,
    pub mine_chance: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AirMission {
    AirSuperiority,
    CloseAirSupport,
    Interception,
    StrategicBombing,
    NavalStrike,
    DropNuke,
    Paradrop,
    Kamikaze,
    PortStrike,
    LogisticsStrike,
    AirSupply,
    Training,
    MinePlanting,
    MineSweeping,
    Recon,
    NavalPatrol,
    Barrage,
    SurfaceToAir,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpottingPlanes {
    pub planes: i32,
    pub mission: AirMission,
    pub efficiency: i64,
    pub surface_detection: i64,
    pub submarine_detection: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decryption {
    Share(i64),
    IntelLead(i64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cargo {
    #[default]
    Trade,
    Troops,
    Invasion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Convoys {
    pub cargo: Cargo,
    pub country: u32,
    pub count: i32,
    pub route_regions: i32,
    pub surface_visibility: i64,
    pub surface_detection: i64,
    pub submarine_detection: i64,
    pub speed: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Side<'a> {
    pub forces: Vec<TaskForce<'a>>,
    pub convoys: Vec<Convoys>,
    pub radar: i64,
    pub decryption: Decryption,
    pub controls_region: bool,
    pub planes: Vec<SpottingPlanes>,
    pub air_reach: i64,
    pub air_superiority: i64,
    pub mine_damage: i64,
    pub rivalries: &'a Rivalries,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    pub weather_detection: i64,
    pub darkness: Arc<[i64]>,
    pub start_hour: u8,
}

#[derive(Clone, Copy, Debug)]
pub enum Prey<'a> {
    TaskForce(&'a TaskForce<'a>),
    Convoys(&'a Convoys),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BaseSpotting {
    pub base: i64,
    pub control: i64,
    pub ships: i64,
    pub air: i64,
    pub radar: i64,
    pub decryption: i64,
    pub weather_factor: i64,
    pub total: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pursuit {
    pub base: i64,
    pub surface: i64,
    pub submarine: i64,
    pub speed: i64,
    pub coordination_factor: i64,
    pub chance_factor: i64,
    pub total: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening {
    pub gate: i64,
    pub efficiency: i64,
    pub chance: i64,
}

impl Opening {
    pub fn hourly(&self) -> i64 {
        let gate = (self.gate / 100).clamp(0, SCALE);
        let chance = (self.chance / 100).clamp(0, SCALE);
        scaled(scaled(gate, self.efficiency.clamp(0, SCALE)), chance)
    }

    fn looks(&self, dice: &mut Dice) -> bool {
        percent(dice) <= self.gate && (self.efficiency >= SCALE || dice.roll() <= self.efficiency)
    }

    fn sees(&self, dice: &mut Dice) -> bool {
        percent(dice) <= self.chance
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spotting {
    pub base: BaseSpotting,
    pub hourly: Pursuit,
    pub opening: Option<Opening>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quarry {
    TaskForce(usize),
    Convoys { group: usize, caught: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Fights,
    Runs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sighting {
    pub side: usize,
    pub force: usize,
    pub quarry: Quarry,
    pub hours: i32,
    pub choice: Choice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engagement {
    pub hours: i32,
    pub attacker: usize,
    pub forces: Vec<usize>,
    pub quarry: Quarry,
    pub choices: [Choice; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reinforcement {
    pub side: usize,
    pub force: usize,
    pub hours: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mined {
    pub hour: i32,
    pub side: usize,
    pub force: usize,
    pub ship: usize,
    pub strength: i64,
    pub organisation_factor: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    pub sightings: Vec<Sighting>,
    pub engagement: Option<Engagement>,
    pub reinforcements: Vec<Reinforcement>,
    pub mined: Vec<Mined>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunt<'a> {
    pub sides: [Side<'a>; 2],
    pub region: Region,
    pub limit: i32,
    pub later: Vec<(i32, Hunt<'a>)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Levels {
    surface: i64,
    submarine: i64,
}

fn percent(dice: &mut Dice) -> i64 {
    dice.roll() * 100
}

fn logarithm(value: i64) -> i64 {
    if value < 1 {
        return 0;
    }
    let mut reduced = if value < SCALE { SCALE * SCALE / value } else { value };
    let mut doublings = 0;
    for shift in [32, 16, 8, 4, 2, 1] {
        if reduced >= SCALE << shift {
            reduced >>= shift;
            doublings += shift * SCALE;
        }
    }
    for (root, part) in [(141_421, 50_000), (118_921, 25_000), (109_051, 12_500), (104_427, 6_250)] {
        if reduced >= root {
            reduced = ratio(reduced, root);
            doublings += part;
        }
    }
    let excess = reduced - SCALE;
    let curve = scaled(scaled(excess, 33_333) - 50_000, scaled(excess, excess));
    let result = curve + excess + scaled(doublings, 69_315);
    if value < SCALE { -result } else { result }
}

fn exponential(value: i64) -> i64 {
    let whole = value.div_euclid(SCALE) + 11;
    if whole < 0 {
        return 0;
    }
    let Some(&power) = usize::try_from(whole).ok().and_then(|at| EXPONENTIALS.get(at)) else {
        return i64::MAX;
    };
    let mut rest = value.rem_euclid(SCALE);
    let mut product = SCALE;
    for (part, factor) in [(50_000, 164_872), (25_000, 128_403), (12_500, 113_315), (6_250, 106_449), (3_125, 103_174)] {
        if rest >= part {
            rest -= part;
            product = scaled(product, factor);
        }
    }
    let curve = scaled(scaled(rest, 16_666) + 50_000, scaled(rest, rest));
    let product = scaled(product, rest + SCALE + curve);
    i64::try_from(i128::from(product) * i128::from(power) / i128::from(SCALE)).unwrap_or(i64::MAX)
}

fn power(base: i64, exponent: i64) -> i64 {
    exponential(scaled(logarithm(base.wrapping_abs()), exponent))
}

fn diminishing(value: i64) -> i64 {
    if value < 10 * SCALE { SCALE - ratio(SCALE, power(2 * SCALE, value)) } else { SCALE }
}

fn condition(ship: &Ship) -> Stats {
    ship.condition(&ship.parts)
}

fn count(ships: usize) -> i64 {
    i64::try_from(ships).unwrap_or(i64::MAX / SCALE)
}

impl TaskForce<'_> {
    fn average(&self, stat: impl Fn(&Stats) -> i64) -> i64 {
        if self.ships.is_empty() {
            return 0;
        }
        let total = self.ships.iter().map(|ship| stat(&condition(ship))).sum();
        ratio(total, count(self.ships.len()) * SCALE)
    }

    fn detection(&self, factor: i64) -> Levels {
        let fill: i64 = self.hangars.iter().map(|hangar| hangar.fill.clamp(0, SCALE)).sum();
        let surface: i64 = self.hangars.iter().map(|hangar| hangar.surface_detection).sum();
        let submarine: i64 = self.hangars.iter().map(|hangar| hangar.submarine_detection).sum();
        let seen = |average: i64, carried: i64| scaled(average + scaled(fill, carried), factor).max(0);
        Levels {
            surface: seen(self.average(|stats| stats.surface_detection), surface),
            submarine: seen(self.average(|stats| stats.submarine_detection), submarine),
        }
    }

    fn detection_factor(&self) -> i64 {
        self.command[Factor::Detection] + SCALE
    }

    fn visibility(&self, hunting: &Hunting) -> Levels {
        let repair = if self.posture == Posture::ReturningForRepair { hunting.repair_visibility } else { SCALE };
        let factor = self.command[Factor::Visibility] + SCALE;
        let shown = |average: i64| scaled(scaled(scaled(average, hunting.visibility), repair), factor).max(0);
        Levels {
            surface: shown(self.average(|stats| stats.surface_visibility)),
            submarine: shown(self.average(|stats| stats.submarine_visibility)),
        }
    }

    fn speed(&self, rules: &Rules) -> i64 {
        let slowest = self.ships.iter().map(|ship| condition(ship).speed).fold(0, |slowest, speed| {
            if speed < slowest || slowest == 0 { speed } else { slowest }
        });
        let fuel = self.ships.first().map_or(SCALE, |ship| ship.fuel);
        let empty = if fuel < SCALE { scaled(SCALE - fuel, rules.no_fuel_speed) } else { 0 };
        let factor = (self.command[Factor::Speed] + self.terrain_speed + empty + SCALE).max(10_000);
        scaled(scaled(factor, slowest), rules.hunting.naval_speed)
    }

    fn only_submarines(&self) -> bool {
        self.ships.iter().all(|ship| ship.role == Role::Submarine)
    }

    fn country(&self) -> u32 {
        self.ships.first().map_or(0, |ship| ship.country)
    }

    pub fn at_sea(&self) -> bool {
        !self.ships.is_empty() && (self.mission != Mission::StrikeForce || self.posture != Posture::OnMission)
    }

    fn eager(&self, rules: &Rules) -> bool {
        !self.ships.is_empty() && self.posture == Posture::OnMission && rules.risk_values[self.risk.index()] > 0
    }

    fn repaired(&self, rules: &Rules) -> bool {
        let might = self.might(rules);
        let levels = &rules.hunting.least_repair;
        let least = levels.get(self.repair_priority as usize).or(levels.last()).copied().unwrap_or(0);
        let held = if might.full_strength > 0 { ratio(might.strength, might.full_strength) } else { 0 };
        least < held
    }

    pub fn might(&self, rules: &Rules) -> Might {
        let mut might = Might::default();
        for ship in self.ships {
            let stats = condition(ship);
            let rate = |weapon| ratio(SCALE, gunnery::cooldown(rules, weapon, ship.factors[Factor::TorpedoCooldown]));
            let (full_strength, full_organisation) = full_health(ship, &stats);
            might.ships += 1;
            might.screens += i64::from(ship.role == Role::Screen);
            might.submarines += i64::from(ship.role == Role::Submarine);
            might.light += scaled(rate(Weapon::LightGuns), stats.light_attack);
            might.heavy += scaled(rate(Weapon::HeavyGuns), stats.heavy_attack);
            might.depth_charges += scaled(rate(Weapon::LightGuns), stats.depth_charges);
            might.torpedoes += scaled(rate(Weapon::Torpedoes), stats.torpedo_attack);
            might.strength += scaled(full_strength, ship.strength_ratio);
            might.full_strength += full_strength;
            might.organisation += scaled(full_organisation, ship.organisation_ratio);
            might.full_organisation += full_organisation;
        }
        might
    }

    fn weight(&self) -> i64 {
        self.ships
            .iter()
            .map(|ship| {
                let (strength, organisation) = full_health(ship, &condition(ship));
                let organised = scaled(organisation, ship.organisation_ratio) + SCALE;
                ratio(scaled(organised, scaled(strength, ship.strength_ratio)), 10 * SCALE)
            })
            .sum()
    }
}

fn full_health(ship: &Ship, stats: &Stats) -> (i64, i64) {
    (stats.strength.max(100), ship.maximum_organisation(stats, &ship.factors))
}

fn gather(total: &mut Might, more: &Might) {
    total.ships += more.ships;
    total.screens += more.screens;
    total.submarines += more.submarines;
    total.light += more.light;
    total.heavy += more.heavy;
    total.depth_charges += more.depth_charges;
    total.torpedoes += more.torpedoes;
    total.strength += more.strength;
    total.full_strength += more.full_strength;
    total.organisation += more.organisation;
    total.full_organisation += more.full_organisation;
}

pub fn decryption_bonus(rules: &Rules, decryption: Decryption) -> i64 {
    let hunting = &rules.hunting;
    match decryption {
        Decryption::Share(share) => scaled(share.clamp(-SCALE, SCALE), hunting.from_decryption),
        Decryption::IntelLead(lead) => {
            let above = lead.wrapping_abs() - hunting.least_intel;
            let span = hunting.full_intel - hunting.least_intel;
            if above < 0 || span == 0 {
                return 0;
            }
            let bonus = ratio(scaled(above.min(span), hunting.from_decryption), span);
            if lead < 1 { -bonus } else { bonus }
        }
    }
}

fn air_spotting(hunting: &Hunting, side: &Side<'_>, visible: Levels) -> i64 {
    let per_plane = ratio(SCALE, i64::from(hunting.air_wing_size) * SCALE);
    let (mut surface, mut submarine) = (0, 0);
    for wing in &side.planes {
        let share = scaled(i64::from(wing.planes) * per_plane, hunting.air_missions[wing.mission as usize]);
        let share = scaled(share, wing.efficiency);
        surface += scaled(share, wing.surface_detection);
        submarine += scaled(share, wing.submarine_detection);
    }
    let seen = scaled(submarine, visible.submarine) + scaled(surface, visible.surface);
    scaled(diminishing(scaled(scaled(seen, side.air_reach), hunting.air_detection)), hunting.from_air)
}

pub(crate) fn base_spotting(rules: &Rules, region: &Region, side: &Side<'_>, prey: Prey<'_>) -> BaseSpotting {
    let hunting = &rules.hunting;
    let visible = match prey {
        Prey::TaskForce(force) => force.visibility(hunting),
        Prey::Convoys(convoys) => {
            Levels { surface: scaled(convoys.surface_visibility, hunting.visibility), submarine: 0 }
        }
    };
    let mut watch = Levels::default();
    for force in side.forces.iter().filter(|force| force.posture == Posture::OnMission) {
        let seen = force.detection(force.detection_factor());
        watch.surface += seen.surface;
        watch.submarine += seen.submarine;
    }
    let seen = scaled(visible.surface, watch.surface) + scaled(visible.submarine, watch.submarine);
    let seen = scaled(seen, hunting.navy_detection);
    let (seen, control) = if side.controls_region && matches!(prey, Prey::TaskForce(_)) {
        (scaled(seen, hunting.control_bonus + SCALE), hunting.control_bonus * 100)
    } else {
        (seen, 0)
    };
    let ships = scaled(diminishing(seen), hunting.from_navy);
    let air = air_spotting(hunting, side, visible);
    let radar = scaled(side.radar.clamp(0, SCALE), hunting.from_radar);
    let decryption = decryption_bonus(rules, side.decryption);
    let weather_factor = (region.weather_detection + SCALE).max(0);
    let total = hunting.base + control + ships + air + radar + decryption;
    BaseSpotting {
        base: hunting.base,
        control,
        ships,
        air,
        radar,
        decryption,
        weather_factor,
        total: scaled(weather_factor, total).max(0),
    }
}

fn search_factor(hunting: &Hunting, side: &Side<'_>, force: &TaskForce<'_>) -> i64 {
    let radar = scaled(side.radar.clamp(0, SCALE), hunting.search_radar);
    let factor = hunting.search_base + radar + scaled(side.air_superiority, hunting.search_air);
    let factor = factor * 1_000;
    if force.supply < SCALE { scaled(factor, force.supply) } else { factor }
}

pub(crate) fn pursuit(rules: &Rules, side: &Side<'_>, force: &TaskForce<'_>, prey: Prey<'_>, darkness: i64) -> Pursuit {
    let hunting = &rules.hunting;
    let search = search_factor(hunting, side, force);
    let own_factor = force.detection_factor();
    let eyes = force.detection(own_factor);
    let shown = force.visibility(hunting);
    let evaded = |shown: i64, seen: i64| scaled(scaled(shown, seen).max(0), hunting.evasion);
    let part = |value: i64| value * 100 / SCALE;
    let (base, surface, submarine, gap, haste, least) = match prey {
        Prey::TaskForce(target) => {
            let visible = target.visibility(hunting);
            let hunter = scaled(eyes.submarine, force.command[Factor::SubmarineDetection] + SCALE);
            let found = Levels {
                surface: scaled(visible.surface, scaled(search, eyes.surface)).max(0),
                submarine: scaled(visible.submarine, scaled(search, hunter)).max(0),
            };
            let theirs = target.detection(own_factor);
            let wary = scaled(target.command[Factor::SubmarineDetection] + SCALE, theirs.submarine);
            let lost = Levels {
                surface: evaded(shown.surface, scaled(search, theirs.surface)),
                submarine: evaded(shown.submarine, scaled(search, wary)),
            };
            (
                hunting.speed_base,
                part(scaled(found.surface - lost.surface, hunting.surface)),
                part(scaled(found.submarine - lost.submarine, hunting.submarine)),
                force.speed(rules) - target.speed(rules),
                SCALE,
                hunting.least_progress,
            )
        }
        Prey::Convoys(convoys) => {
            let sought = hunting.cargo[convoys.cargo as usize];
            let haste = scaled(sought.speed, hunting.surface);
            let crowd = power(i64::from(convoys.count) * SCALE, hunting.convoy_count_power);
            let visible = scaled(scaled(convoys.surface_visibility, hunting.visibility), crowd).max(0);
            let found = scaled(visible, scaled(search, eyes.surface)).max(0);
            let theirs = |detection: i64| detection * hunting.search_base * 1_000 / SCALE;
            let lost = Levels {
                surface: evaded(shown.surface, theirs(convoys.surface_detection)),
                submarine: evaded(shown.submarine, theirs(convoys.submarine_detection)),
            };
            let surface = scaled(found - lost.surface, haste);
            let submarine = scaled(-lost.submarine, hunting.submarine);
            let submarine_share = part(submarine + surface) - part(surface);
            (
                sought.speed_base,
                part(surface),
                submarine_share,
                force.speed(rules) - scaled(convoys.speed, hunting.naval_speed),
                haste,
                i64::MIN,
            )
        }
    };
    let chase = if gap < 0 { hunting.falling_behind } else { hunting.catching_up };
    let speed = scaled(scaled(gap, chase), haste);
    let coordination_factor = scaled(force.command[Factor::Coordination], hunting.coordination) + SCALE;
    let total = scaled(coordination_factor, base + surface + submarine + speed);
    let rival = match prey {
        Prey::TaskForce(target) => target.country(),
        Prey::Convoys(convoys) => convoys.country,
    };
    let chance_factor = force.command[Factor::SpottingChance] + side.rivalries.of(force.country(), rival).spotting + SCALE;
    let night_factor = if darkness > NIGHT_FROM { force.command[Factor::NightSpottingChance] + SCALE } else { SCALE };
    let total = if total > 0 { scaled(night_factor, scaled(chance_factor, total)) } else { total };
    Pursuit {
        base,
        surface,
        submarine,
        speed,
        coordination_factor,
        chance_factor: scaled(night_factor, chance_factor),
        total: total.max(least),
    }
}

pub fn spotting(
    rules: &Rules,
    region: &Region,
    side: &Side<'_>,
    force: &TaskForce<'_>,
    prey: Prey<'_>,
    darkness: i64,
) -> Spotting {
    let hunting = &rules.hunting;
    let base = base_spotting(rules, region, side, prey);
    let hourly = pursuit(rules, side, force, prey, darkness);
    let opening = match prey {
        Prey::TaskForce(target) if target.only_submarines() => Some(Opening {
            gate: hunting.submarine_chance,
            efficiency: SCALE,
            chance: if hourly.total > 0 {
                scaled(hourly.total, hunting.submarine_speed_effect)
                    + scaled(power(base.total, hunting.submarine_base_power), hunting.submarine_base_effect)
            } else {
                -1
            },
        }),
        Prey::TaskForce(_) => None,
        Prey::Convoys(convoys) => {
            let sought = hunting.cargo[convoys.cargo as usize];
            Some(Opening {
                gate: sought.chance,
                efficiency: force.efficiency,
                chance: scaled(base.total, sought.base_effect) + scaled(hourly.total, sought.speed_effect),
            })
        }
    };
    Spotting { base, hourly, opening }
}

pub fn volunteers(rules: &Rules, side: &Side<'_>, spotter: usize, enemy: &Might) -> Vec<usize> {
    let mights: Vec<Might> = side.forces.iter().map(|force| force.might(rules)).collect();
    let bold = |level: usize, own: &Might| level == 4 || standing::odds(rules, enemy, own) < rules.risk_values[level];
    let mut sums = [Might::default(); 5];
    let mut groups: [Vec<usize>; 5] = Default::default();
    for level in 1..5 {
        let mut called: Vec<usize> = side
            .forces
            .iter()
            .enumerate()
            .filter(|(at, force)| {
                let summoned = force.mission == Mission::StrikeForce || (force.mission == Mission::Patrol && *at == spotter);
                summoned && force.eager(rules) && force.risk.index() == level
            })
            .map(|(at, _)| at)
            .collect();
        called.sort_by_key(|&at| side.forces[at].hours_away);
        for at in called {
            for step in (1..=level).rev() {
                gather(&mut sums[step], &mights[at]);
                groups[step].push(at);
                if !bold(step, &sums[step]) {
                    continue;
                }
                let mut group = std::mem::take(&mut groups[step]);
                group.sort_by_key(|&at| std::cmp::Reverse(side.forces[at].weight()));
                let mut sent = Might::default();
                let mut needed = 0;
                for &at in &group {
                    gather(&mut sent, &mights[at]);
                    needed += 1;
                    if bold(step, &sent) {
                        break;
                    }
                }
                group.truncate(needed);
                group.retain(|&at| side.forces[at].repaired(rules));
                return group;
            }
        }
    }
    Vec::new()
}

pub fn stands(rules: &Rules, force: &TaskForce<'_>, enemy: &Might) -> Choice {
    if !force.eager(rules) {
        return Choice::Runs;
    }
    let bold = scaled(rules.risk_values[force.risk.index()], rules.risk_in_battle);
    let odds = standing::odds(rules, &force.might(rules), enemy);
    if force.risk == Risk::AlwaysEngage || bold.saturating_mul(odds) >= SCALE * SCALE { Choice::Fights } else { Choice::Runs }
}

pub(crate) fn convoys_caught(rules: &Rules, force: &TaskForce<'_>, convoys: &Convoys, dice: &mut Dice) -> i32 {
    if convoys.cargo != Cargo::Trade {
        return convoys.count;
    }
    let hunting = &rules.hunting;
    let seen = force.detection(force.detection_factor()).surface;
    let share = scaled(seen, hunting.convoys_found) + scaled(dice.roll() - 50_000, hunting.convoys_found_luck);
    let route = scaled(i64::from(convoys.route_regions) * SCALE, hunting.route_size).max(SCALE);
    let caught = rounded(i64::from(convoys.count) * ratio(share.min(SCALE), route)).max(1);
    i32::try_from(caught).unwrap_or(convoys.count)
}

pub(crate) fn escort_positioning(rules: &Rules, own_dominance: i64, rival_dominance: i64) -> i64 {
    let hunting = &rules.hunting;
    let needed = if hunting.control_threshold < SCALE {
        ratio(scaled(hunting.control_threshold, rival_dominance), SCALE - hunting.control_threshold)
    } else {
        ratio(scaled(rival_dominance, 99_000), 1_000)
    };
    if own_dominance < needed {
        return 0;
    }
    let lead = if needed == 0 { SCALE } else { ratio(own_dominance, needed) };
    let share = if hunting.escort_positioning_ratio == 0 { 0 } else { ratio(lead - SCALE, hunting.escort_positioning_ratio) };
    scaled(share.min(SCALE), hunting.escort_positioning)
}

pub(crate) fn ships_at_start(rules: &Rules, force: &TaskForce<'_>, battle_hours: i32) -> usize {
    let hunting = &rules.hunting;
    if force.ships.is_empty() || battle_hours >= 2 {
        return 0;
    }
    let spread = hunting.mission_spreads[force.mission as usize] + scaled(SCALE - force.efficiency, hunting.efficiency_spread);
    let share = SCALE - scaled(spread.clamp(0, SCALE), hunting.spread_base);
    let share = scaled(share, force.leader[Factor::ShipsAtStart] + SCALE);
    let present = count(force.ships.len()) * share / SCALE;
    usize::try_from(present).unwrap_or(1).clamp(1, force.ships.len())
}

pub fn arrival_hours(rules: &Rules, force: &TaskForce<'_>) -> i32 {
    let hunting = &rules.hunting;
    let might = force.might(rules);
    let mut hours = i64::from(hunting.join_hours) * SCALE;
    if might.full_organisation > 0 {
        let organised = ratio(might.organisation, might.full_organisation).clamp(0, SCALE);
        let slowed = scaled(-hunting.low_organisation_delay, organised) + hunting.low_organisation_delay + SCALE;
        hours = scaled(slowed, hours);
    }
    hours += scaled(SCALE - force.efficiency, hunting.efficiency_delay);
    let coordination = scaled(force.command[Factor::Coordination], hunting.coordination_delay) + SCALE;
    i32::try_from(rounded(ratio(hours, coordination))).unwrap_or(i32::MAX)
}

pub(crate) fn line_up(rules: &Rules, force: &TaskForce<'_>, battle_hours: i32, dice: &mut Dice) -> Vec<i32> {
    let present = ships_at_start(rules, force, battle_hours);
    if present == force.ships.len() {
        return vec![0; present];
    }
    let mut arrivals = vec![arrival_hours(rules, force); force.ships.len()];
    if present == 0 {
        return arrivals;
    }
    let mut waiting: Vec<(usize, i64)> = force
        .ships
        .iter()
        .enumerate()
        .map(|(at, ship)| {
            let stats = condition(ship);
            let (surface, submarine) = force.hangars.iter().filter(|hangar| hangar.ship == at).fold((0, 0), |held, hangar| {
                let fill = hangar.fill.clamp(0, SCALE);
                (held.0 + scaled(fill, hangar.surface_detection), held.1 + scaled(fill, hangar.submarine_detection))
            });
            let factor = ship.factors[Factor::Detection] + SCALE;
            let surface = (scaled(factor, stats.surface_detection) + surface).max(0);
            let factor = factor + ship.factors[Factor::SubmarineDetection];
            let submarine = (scaled(factor, stats.submarine_detection) + submarine).max(0);
            (at, surface + submarine + 1_000)
        })
        .collect();
    let total: i64 = waiting.iter().map(|&(_, weight)| weight).sum();
    for _ in 0..present {
        let aim = scaled(dice.roll(), total);
        let mut passed = 0;
        let picked = waiting
            .iter()
            .position(|&(_, weight)| {
                passed += weight;
                aim <= passed
            })
            .unwrap_or(waiting.len().saturating_sub(1));
        let (at, _) = waiting.swap_remove(picked);
        arrivals[at] = 0;
    }
    arrivals
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trail {
    Cold,
    Warm(i64),
    Found,
}

struct Chase {
    side: usize,
    force: usize,
    prey: Option<usize>,
    group: usize,
    cargo: Cargo,
    outlook: [Spotting; 2],
    trail: Trail,
    answer: Vec<usize>,
}

impl Hunt<'_> {
    pub(crate) fn at(&self, hour: i32) -> &Self {
        self.later.iter().rev().find(|(from, _)| *from <= hour).map_or(self, |(_, later)| later)
    }

    fn rested(&self, rules: &Rules, hour: i32, chases: &mut [Chase]) -> &Self {
        let now = self.at(hour);
        if self.later.iter().any(|(from, _)| *from == hour) {
            for (chase, fresh) in chases.iter_mut().zip(now.chases(rules)) {
                chase.outlook = fresh.outlook;
            }
        }
        now
    }

    fn night(&self, hour: i32) -> usize {
        usize::from(dark(&self.region.darkness, i32::from(self.region.start_hour) + hour) > NIGHT_FROM)
    }

    fn chases(&self, rules: &Rules) -> Vec<Chase> {
        let mut chases = Vec::new();
        for (at, side) in self.sides.iter().enumerate() {
            let enemy = &self.sides[1 - at];
            for (force, hunter) in side.forces.iter().enumerate() {
                if hunter.ships.is_empty() || hunter.posture != Posture::OnMission {
                    continue;
                }
                let mut follow = |prey: Option<usize>, group: usize, target: Prey<'_>| {
                    let outlook = [0, SCALE].map(|darkness| spotting(rules, &self.region, side, hunter, target, darkness));
                    let cargo = if let Prey::Convoys(convoys) = target { convoys.cargo } else { Cargo::Trade };
                    chases.push(Chase { side: at, force, prey, group, cargo, outlook, trail: Trail::Cold, answer: Vec::new() });
                };
                match hunter.mission {
                    Mission::Patrol => {
                        for (prey, target) in enemy.forces.iter().enumerate().filter(|(_, target)| target.at_sea()) {
                            follow(Some(prey), 0, Prey::TaskForce(target));
                        }
                    }
                    Mission::ConvoyRaiding if hunter.eager(rules) => {
                        for (group, convoys) in enemy.convoys.iter().enumerate() {
                            follow(None, group, Prey::Convoys(convoys));
                        }
                    }
                    _ => {}
                }
            }
        }
        chases
    }

    fn attack(&self, rules: &Rules, chase: &Chase, hour: i32) -> Option<Engagement> {
        let prey = chase.prey?;
        let side = &self.sides[chase.side];
        let travel = |at: usize| if side.forces[at].mission == Mission::StrikeForce { side.forces[at].hours_away.max(0) } else { 0 };
        let first = chase.answer.iter().map(|&at| travel(at)).min()?;
        let mut might = Might::default();
        for &at in &chase.answer {
            gather(&mut might, &side.forces[at].might(rules));
        }
        let mut choices = [Choice::Fights; 2];
        choices[1 - chase.side] = stands(rules, &self.sides[1 - chase.side].forces[prey], &might);
        Some(Engagement {
            hours: hour + first,
            attacker: chase.side,
            forces: chase.answer.clone(),
            quarry: Quarry::TaskForce(prey),
            choices,
        })
    }

    fn raid(&self, rules: &Rules, chase: &Chase, hour: i32, dice: &mut Dice) -> Option<Engagement> {
        let enemy = &self.sides[1 - chase.side];
        let raider = &self.sides[chase.side].forces[chase.force];
        let caught = convoys_caught(rules, raider, enemy.convoys.get(chase.group)?, dice);
        let mut choices = [Choice::Fights; 2];
        let might = raider.might(rules);
        let escorted = enemy
            .forces
            .iter()
            .filter(|force| force.mission == Mission::ConvoyEscort && force.efficiency > 0)
            .any(|force| stands(rules, force, &might) == Choice::Fights);
        choices[1 - chase.side] = if escorted { Choice::Fights } else { Choice::Runs };
        Some(Engagement {
            hours: hour,
            attacker: chase.side,
            forces: vec![chase.force],
            quarry: Quarry::Convoys { group: chase.group, caught },
            choices,
        })
    }
}

fn picks_up(chases: &mut [Chase], side: usize, force: usize, night: usize, dice: &mut Dice) {
    let own = |chase: &Chase| chase.side == side && chase.force == force;
    if chases.iter().any(|chase| own(chase) && chase.trail != Trail::Cold) {
        return;
    }
    let mut picked = None;
    for at in 0..chases.len() {
        if !own(&chases[at]) {
            continue;
        }
        let followed = |other: &Chase| {
            other.side == side && other.prey.is_some() && other.prey == chases[at].prey && other.trail != Trail::Cold
        };
        if chases.iter().any(followed) {
            continue;
        }
        let noticed = chases[at].outlook[night].opening.is_none_or(|opening| opening.looks(dice) && opening.sees(dice));
        if noticed && picked.is_none() {
            picked = Some(at);
        }
    }
    if let Some(at) = picked {
        chases[at].trail = Trail::Warm(0);
    }
}

fn finds_convoys(chases: &[Chase], (side, force): (usize, usize), current: Option<usize>, night: usize, dice: &mut Dice) -> Option<usize> {
    let least = current.map_or(0, |at| chases[at].cargo as usize + 1);
    let taken = |chase: &Chase| chases.iter().any(|other| other.side == side && other.prey.is_none() && other.group == chase.group && other.trail != Trail::Cold);
    for trade in [false, true] {
        let mut looks = None;
        for (at, chase) in chases.iter().enumerate() {
            let sought = (chase.cargo == Cargo::Trade) == trade && chase.cargo as usize >= least;
            if chase.side != side || chase.force != force || !sought || taken(chase) {
                continue;
            }
            let Some(opening) = chase.outlook[night].opening else { continue };
            if *looks.get_or_insert_with(|| opening.looks(dice)) && opening.sees(dice) {
                return Some(at);
            }
        }
    }
    None
}

fn raids(chases: &mut [Chase], (side, force): (usize, usize), night: usize, dice: &mut Dice) -> Option<usize> {
    let current = chases.iter().position(|chase| chase.side == side && chase.force == force && chase.trail != Trail::Cold);
    let found = finds_convoys(chases, (side, force), current, night, dice);
    let Some(at) = current else {
        if let Some(found) = found {
            chases[found].trail = Trail::Warm(0);
        }
        return None;
    };
    let outlook = &chases[at].outlook[night];
    let begun = if let (Trail::Warm(progress), None) = (chases[at].trail, found) { progress } else { 0 };
    let progress = begun.max(outlook.base.total) + outlook.hourly.total;
    if progress >= FULLY_SPOTTED {
        return Some(at);
    }
    chases[at].trail = Trail::Cold;
    chases[found.unwrap_or(at)].trail = Trail::Warm(progress);
    None
}

const FOLLOWED: i32 = 24 * 14;

impl Hunt<'_> {
    fn mines(&self, rules: &Rules, hour: i32, mined: &mut Vec<Mined>, dice: &mut Dice) {
        let mines = &rules.mines;
        for (at, side) in self.sides.iter().enumerate() {
            for (force, sailing) in side.forces.iter().enumerate() {
                if sailing.mine_chance <= 0 || !sailing.at_sea() || sailing.posture != Posture::OnMission {
                    continue;
                }
                let ship = usize::try_from(dice.roll()).unwrap_or(0) * sailing.ships.len() / 100_000;
                let pride = sailing.ships[ship].pride;
                let eased = |chance: i64, share: i64| if pride { scaled(chance, share) } else { chance };
                if dice.roll() > eased(sailing.mine_chance, mines.pride_chance) {
                    continue;
                }
                let critical = eased(mines.critical_chance, mines.pride_critical);
                let critical = critical > 0 && dice.roll() <= critical;
                let strength = scaled(mines.strength, side.mine_damage);
                let organisation = scaled(mines.organisation, side.mine_damage);
                mined.push(Mined {
                    hour,
                    side: at,
                    force,
                    ship,
                    strength: if critical { scaled(strength, mines.critical_scale) } else { strength },
                    organisation_factor: if critical { organisation * 2 } else { organisation },
                });
            }
        }
    }

    fn follows(&self, rules: &Rules, chase: &mut Chase, night: usize, dice: &mut Dice) -> bool {
        let (Trail::Warm(progress), Some(prey)) = (chase.trail, chase.prey) else { return false };
        let outlook = &chase.outlook[night];
        let progress = progress + outlook.hourly.total;
        let lucky = percent(dice) <= outlook.hourly.total;
        let progress = progress.max(outlook.base.total);
        if progress < FULLY_SPOTTED && !lucky {
            chase.trail = Trail::Warm(progress);
            return false;
        }
        let enemy = self.sides[1 - chase.side].forces[prey].might(rules);
        chase.trail = Trail::Found;
        chase.answer = volunteers(rules, &self.sides[chase.side], chase.force, &enemy);
        true
    }

    fn reinforced(&self, rules: &Rules, chases: &mut [Chase], from: i32, contact: &mut Contact, dice: &mut Dice) {
        let Some(engagement) = &contact.engagement else { return };
        let mut fighting = [Vec::new(), Vec::new()];
        fighting[engagement.attacker].clone_from(&engagement.forces);
        if let Quarry::TaskForce(prey) = engagement.quarry {
            fighting[1 - engagement.attacker].push(prey);
        }
        let began = engagement.hours;
        for hour in from + 1..=from + FOLLOWED {
            let now = self.rested(rules, hour, chases);
            let night = self.night(hour);
            for side in 0..2 {
                for force in 0..self.sides[side].forces.len() {
                    if fighting[side].contains(&force) || self.sides[side].forces[force].mission == Mission::ConvoyRaiding {
                        continue;
                    }
                    picks_up(chases, side, force, night, dice);
                    for at in 0..chases.len() {
                        let chase = &mut chases[at];
                        let known = chase.prey.is_some_and(|prey| fighting[1 - side].contains(&prey));
                        if chase.side != side || chase.force != force || !known || !now.follows(rules, chase, night, dice) {
                            continue;
                        }
                        for force in std::mem::take(&mut chase.answer) {
                            if !fighting[side].contains(&force) {
                                let away = if self.sides[side].forces[force].mission == Mission::StrikeForce {
                                    self.sides[side].forces[force].hours_away.max(0)
                                } else {
                                    0
                                };
                                contact.reinforcements.push(Reinforcement { side, force, hours: (hour + 1 + away - began).max(1) });
                                fighting[side].push(force);
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn hunt(rules: &Rules, hunt: &Hunt<'_>, dice: &mut Dice) -> Contact {
    let mut chases = hunt.chases(rules);
    let mut contact = Contact::default();
    for hour in 1..=hunt.limit {
        let whole = hunt;
        let hunt = whole.rested(rules, hour, &mut chases);
        let night = hunt.night(hour);
        hunt.mines(rules, hour, &mut contact.mined, dice);
        for side in 0..2 {
            let ready = chases.iter().filter(|chase| chase.side == side && chase.trail == Trail::Found);
            let first = ready.filter_map(|chase| hunt.attack(rules, chase, hour)).min_by_key(|found| found.hours);
            if first.is_some() {
                contact.engagement = first;
                whole.reinforced(rules, &mut chases, hour, &mut contact, dice);
                return contact;
            }
            for force in 0..hunt.sides[side].forces.len() {
                if hunt.sides[side].forces[force].mission == Mission::ConvoyRaiding {
                    let Some(at) = raids(&mut chases, (side, force), night, dice) else { continue };
                    contact.engagement = hunt.raid(rules, &chases[at], hour, dice);
                    if let Some(engagement) = &contact.engagement {
                        let quarry = engagement.quarry;
                        contact.sightings.push(Sighting { side, force, quarry, hours: hour, choice: Choice::Fights });
                    }
                    whole.reinforced(rules, &mut chases, hour, &mut contact, dice);
                    return contact;
                }
                picks_up(&mut chases, side, force, night, dice);
                for at in 0..chases.len() {
                    if chases[at].side != side || chases[at].force != force || !hunt.follows(rules, &mut chases[at], night, dice) {
                        continue;
                    }
                    let chase = &chases[at];
                    let choice = if chase.answer.is_empty() { Choice::Runs } else { Choice::Fights };
                    let quarry = Quarry::TaskForce(chase.prey.unwrap_or(0));
                    contact.sightings.push(Sighting { side, force, quarry, hours: hour, choice });
                }
            }
        }
    }
    contact
}
