use crate::battle::{Battle, Cause, Member, Phase};
use crate::damage::Blow;
use crate::factors::{Factor, Factors};
use crate::gunnery::Hit;
use crate::rules::{Resisting, Rules};
use crate::ship::Ship;
use crate::targeting::Role;
use crate::{ratio, rounded, scaled};
use game_base::fixed5::{SCALE, power, square_root};
use std::cmp::Reverse;

const LEAST_CHANCE: i64 = 1_000;
const SORTIES: [Factor; 2] = [Factor::SortieEfficiency, Factor::FighterSortieEfficiency];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wing {
    pub name: String,
    pub identity: Option<u64>,
    pub design: u32,
    pub country: u32,
    pub kind: u32,
    pub flight: Option<u32>,
    pub planes: i32,
    pub carrier: Option<usize>,
    pub fighter: bool,
    pub crowding: i64,
    pub weather: i64,
    pub night: i64,
    pub strike_weather: i64,
    pub strike_night: i64,
    pub strike_attack: i64,
    pub strike_targeting: i64,
    pub strike_agility: i64,
    pub let_in: i64,
    pub through: i64,
    pub aboard_attack: i64,
    pub resilience: Resilience,
    pub intercepted: Vec<Interception>,
    pub air_attack: i64,
    pub air_defence: i64,
    pub agility: i64,
    pub speed: i64,
    pub search: [i64; 4],
    pub stance: usize,
    pub night_flying: i64,
    pub joins: Option<i32>,
    pub leaves: Option<i32>,
    pub idle: Vec<[i32; 2]>,
    pub base: Option<usize>,
    pub ace: Option<Ace>,
    pub ace_chance: i64,
    pub ace_kinds: Vec<(i64, Ace)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resilience {
    pub stats: [i64; 3],
    pub bonus: [i64; 2],
    pub weather: [i64; 2],
    pub night: [i64; 2],
    pub hardened: [i64; 2],
}

impl Resilience {
    fn at(&self, own: Endurance, dark: i64, change: [i64; 2], half_dark: i64) -> [i64; 2] {
        let [weather, night] = [(self.hardened[0], own.weather), (self.hardened[1], own.night)].map(|(country, own)| (SCALE + country + own).clamp(0, 2 * SCALE));
        let own = [own.attack, own.defence];
        [0, 1].map(|at| {
            let dark = if dark > half_dark { scaled(scaled(self.night[at], dark), night) } else { 0 };
            self.bonus[at] + own[at] + scaled(self.weather[at] + change[at], weather) + dark
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Endurance {
    pub attack: i64,
    pub defence: i64,
    pub night: i64,
    pub weather: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interception {
    pub hour: i32,
    pub disruption: i64,
    pub own: Endurance,
    pub places: i32,
    pub free: i32,
}

const STOPS_ALL: i64 = 316_200;
const LEAST_THROUGH: i64 = 100;

impl Interception {
    pub fn getting_through(&self, resisting: &Resisting, stats: [i64; 3], bonus: [i64; 2], planes: i64) -> i64 {
        if self.disruption <= 0 || planes < 1 || stats[1] < 1 {
            return SCALE;
        }
        let [attack, defence] = [0, 1].map(|at| scaled(SCALE + bonus[at], stats[at]));
        let grown = |value: i64, at: usize| SCALE + scaled(ratio(value, resisting.most[at]), resisting.worth[at]);
        let sturdy = scaled(scaled(grown(defence, 1), grown(attack, 0)), grown(stats[2], 2));
        let stopped = square_root(ratio(self.disruption, sturdy * planes));
        (SCALE - stopped * SCALE / STOPS_ALL).clamp(LEAST_THROUGH, SCALE)
    }
}

impl Wing {
    fn interception(&self, hours: i32) -> Option<&Interception> {
        self.intercepted.iter().find(|held| held.hour == hours)
    }

    fn told(&self, hours: i32) -> Option<bool> {
        self.joins.map(|joins| hours >= joins && self.leaves.is_none_or(|leaves| hours < leaves))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ace {
    pub attack: i64,
    pub targeting: i64,
    pub agility: i64,
    pub speed: i64,
    pub wing_speed: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pilot {
    Unproven,
    Ace(Ace),
    Fallen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wings {
    pub sides: [Vec<Wing>; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Flight {
    wings: Vec<usize>,
    carrier: Option<usize>,
    joined: Option<i32>,
    entered: Option<i32>,
    places: i32,
    readiness: i64,
    let_in: i64,
}

fn flights(wings: &[Wing]) -> Vec<Flight> {
    let mut flights: Vec<Flight> = Vec::new();
    for (at, wing) in wings.iter().enumerate() {
        let together = |flight: &&mut Flight| {
            let first = &wings[flight.wings[0]];
            wing.carrier.is_some() && (first.carrier, first.country, first.kind, first.flight) == (wing.carrier, wing.country, wing.kind, wing.flight)
        };
        match flights.iter_mut().find(together) {
            Some(flight) => flight.wings.push(at),
            None => flights.push(Flight { wings: vec![at], carrier: wing.carrier, joined: None, entered: None, places: i32::MAX, readiness: 0, let_in: wing.let_in }),
        }
    }
    flights
}

impl Wings {
    pub fn flights(&self, side: usize) -> Vec<Vec<usize>> {
        flights(&self.sides[side]).into_iter().map(|flight| flight.wings).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Squadron {
    pub planes: i32,
    pub aloft: bool,
    pub grounded: bool,
    pub joined: Option<i32>,
    pub sortie: Sortie,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sortie {
    pub base: i64,
    pub bonus: i64,
    pub fighter_bonus: i64,
    pub crowding: i64,
    pub weather: i64,
    pub night: i64,
    pub organisation: i64,
    pub flown: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    pub lost: i32,
    pub kills: Vec<(usize, i32)>,
    pub hits: Vec<(usize, i64, bool)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Air<'a> {
    rules: &'a Rules,
    wings: &'a Wings,
    phase: i32,
    attacker: usize,
    hours: i32,
    darkness: i64,
    traffic_change: i64,
    strike_change: i64,
    fight_change: [i64; 2],
    planes: [Vec<i32>; 2],
    pilots: [Vec<Pilot>; 2],
    flights: [Vec<Flight>; 2],
    searched: [i64; 2],
    pub lost: [i32; 2],
    pub logs: [Vec<Log>; 2],
}

impl<'a> Air<'a> {
    pub fn new(rules: &'a Rules, wings: &'a Wings, phase: i32, attacker: usize) -> Self {
        let planes = [0, 1].map(|side: usize| wings.sides[side].iter().map(|wing| wing.planes).collect());
        let pilots = [0, 1].map(|side: usize| wings.sides[side].iter().map(|wing| wing.ace.map_or(Pilot::Unproven, Pilot::Ace)).collect());
        let flights = [0, 1].map(|side: usize| flights(&wings.sides[side]));
        Self { rules, wings, phase, attacker, hours: 0, darkness: 0, traffic_change: 0, strike_change: 0, fight_change: [0; 2], planes, pilots, flights, searched: [0; 2], lost: [0; 2], logs: [0, 1].map(|side: usize| vec![Log::default(); wings.sides[side].len()]) }
    }

    fn embarked(&self, side: usize, ship: usize) -> i64 {
        let held = self.wings.sides[side].iter().zip(&self.planes[side]);
        held.filter(|(wing, _)| wing.carrier == Some(ship)).map(|(_, &planes)| i64::from(planes)).sum()
    }

    fn flying(&self, side: usize, at: usize) -> i32 {
        self.flights[side][at].wings.iter().map(|&wing| self.planes[side][wing]).sum()
    }

    fn here(&self, side: usize, at: usize) -> bool {
        let flight = &self.flights[side][at];
        self.wings.sides[side][flight.wings[0]].told(self.hours).unwrap_or(flight.joined.is_some())
    }

    fn strikes(&self, side: usize, at: usize) -> bool {
        !self.wings.sides[side][self.flights[side][at].wings[0]].fighter
    }

    fn led(&self, side: usize, wing: usize, value: impl Fn(&Wing, Ace) -> (i64, i64)) -> i64 {
        let ace = if let Pilot::Ace(ace) = self.pilots[side][wing] { ace } else { Ace::default() };
        let (own, led) = value(&self.wings.sides[side][wing], ace);
        let planes = i64::from(self.planes[side][wing]);
        let most = self.rules.most_ace_effect;
        own + scaled(led, if planes > 0 { (self.rules.ace_wing / planes).min(most) } else { most })
    }

    fn each(&self, side: usize, chosen: &[usize], value: impl Fn(&Wing, Ace) -> (i64, i64)) -> i64 {
        let sum: i64 = chosen.iter().map(|&wing| self.led(side, wing, &value)).sum();
        ratio(sum, i64::try_from(chosen.len()).unwrap_or(1) * SCALE)
    }

    fn crews(&self, side: usize, at: usize) -> Vec<(usize, i64)> {
        self.flights[side][at].wings.iter().map(|&wing| (wing, i64::from(self.planes[side][wing]))).collect()
    }

    fn strikers(&self, side: usize, at: usize, room: i64) -> Vec<(usize, i64)> {
        let mut crews = self.crews(side, at);
        let wings = rounded(i64::try_from(crews.len()).unwrap_or(1) * room).max(1);
        crews.truncate(usize::try_from(wings).unwrap_or(1));
        crews.retain(|&(wing, _)| !self.wings.sides[side][wing].idle.iter().any(|&[from, to]| (from..to).contains(&self.hours)));
        let (flying, chosen) = (i64::from(self.flying(side, at)), crews.iter().map(|(_, planes)| planes * SCALE).sum::<i64>());
        crews.into_iter().map(|(wing, planes)| (wing, if chosen > 0 { rounded(ratio(planes * flying * SCALE, chosen)) } else { 0 })).collect()
    }

    fn mean(&self, side: usize, crews: &[(usize, i64)], value: impl Fn(&Wing, Ace) -> (i64, i64)) -> i64 {
        let count: i64 = crews.iter().map(|(_, planes)| planes).sum();
        if count <= 0 {
            return 0;
        }
        crews.iter().map(|&(wing, planes)| planes * self.led(side, wing, &value)).sum::<i64>() / count
    }

    pub(crate) fn aboard(&self, side: usize, at: usize, ship: &Ship) -> i64 {
        let deck = ship.stats.carrier_size / SCALE * self.rules.deck_planes;
        if ship.role != Role::Carrier || deck <= 0 {
            return 0;
        }
        (self.embarked(side, at) * SCALE / deck).clamp(0, SCALE)
    }

    pub(crate) fn submarine_search(&mut self, side: usize, members: &[Member], bonuses: &[[i64; 2]]) -> i64 {
        let search = self.rules.air_search;
        if search.factor <= 0 {
            return 0;
        }
        let (mut stats, mut planes) = ([0; 4], 0);
        for (at, flight) in self.flights[side].iter().enumerate() {
            let share = match flight.carrier {
                None => if self.here(side, at) { search.external } else { 0 },
                Some(carrier) if members[carrier].phase.fighting() => {
                    scaled(self.sortie(side, at, &members[carrier], bonuses[at]).clamp(0, SCALE), search.sortie).max(0)
                }
                Some(_) => 0,
            }
            .min(SCALE);
            if self.strikes(side, at) {
                for (index, sum) in stats.iter_mut().enumerate() {
                    *sum += scaled(self.mean(side, &self.crews(side, at), |wing, _| (wing.search[index], 0)), share);
                }
            }
            planes += scaled(i64::from(self.flying(side, at)) * SCALE, share);
        }
        let found = stats.iter().zip(search.weights).map(|(&sum, weight)| scaled(sum, weight)).sum::<i64>() + scaled(planes, search.planes);
        let found = if search.slope + found > 0 { scaled(ratio(found, search.slope + found), search.most) } else { 0 };
        let kept = scaled(SCALE - search.decay, self.searched[side]);
        self.searched[side] = scaled(search.factor, found.max(kept));
        self.searched[side]
    }

    fn stance(&self, stance: usize) -> i64 {
        self.rules.stance_ratios.get(stance).copied().unwrap_or(SCALE / 2)
    }

    fn sortie(&self, side: usize, at: usize, member: &Member, bonuses: [i64; 2]) -> i64 {
        let sortie = self.sorted(side, at, member, bonuses);
        scaled(sortie.organisation, sortie.flown).max(0)
    }

    fn sorted(&self, side: usize, at: usize, member: &Member, [bonus, fighter_bonus]: [i64; 2]) -> Sortie {
        let wing = &self.wings.sides[side][self.flights[side][at].wings[0]];
        let base = if self.hours < self.rules.stance_from {
            if side == self.attacker { self.stance(wing.stance) } else { SCALE - self.stance(wing.stance) }
        } else {
            self.rules.base_sortie
        };
        let fighter_bonus = if wing.fighter { fighter_bonus } else { 0 };
        let weather = (SCALE + wing.weather + self.traffic_change).clamp(0, SCALE);
        let night = (SCALE + scaled(wing.night, self.darkness)).clamp(0, SCALE);
        let flown = scaled(night, scaled(weather, scaled(base + bonus + fighter_bonus, wing.crowding))).max(0);
        Sortie { base, bonus, fighter_bonus, crowding: wing.crowding, weather, night, organisation: ratio(member.hull.organisation, member.hull.maximum_organisation), flown }
    }

    pub(crate) fn presence(&mut self, side: usize, members: &[Member], bonuses: &[[i64; 2]]) -> (i64, i64) {
        let (mut planes, mut fill, mut flights) = (0, 0, 0_i64);
        for at in 0..self.flights[side].len() {
            let Some(carrier) = self.flights[side][at].carrier else { continue };
            let member = &members[carrier];
            if member.phase != Phase::Away {
                self.flights[side][at].entered.get_or_insert(self.hours);
            }
            if !member.phase.fighting() {
                self.flights[side][at].readiness = 0;
                continue;
            }
            let readiness = self.sortie(side, at, member, bonuses[at]);
            self.flights[side][at].readiness = readiness;
            planes += i64::from(self.flying(side, at)) * readiness;
            let aboard = self.embarked(side, carrier) * SCALE;
            fill += scaled(ratio(aboard, self.rules.full_carrier_planes).min(SCALE), readiness);
            flights += 1;
        }
        (planes, if flights > 0 { ratio(fill, flights * SCALE) } else { 0 })
    }

    fn by_entry(&self, side: usize) -> Vec<usize> {
        let flights = &self.flights[side];
        let entered = |at: &usize| {
            let flight = &flights[*at];
            let wing = &self.wings.sides[side][flight.wings[0]];
            let hour = if flight.carrier.is_some() { flight.entered } else { wing.joins.or(flight.joined) };
            let untold = flight.carrier.is_none() && wing.joins.is_none();
            (hour.unwrap_or(i32::MAX).max(0), untold, wing.country, wing.design)
        };
        let mut order: Vec<usize> = (0..flights.len()).collect();
        order.sort_by_key(entered);
        order
    }

    pub(crate) fn sorties(&self, side: usize, ship: usize) -> i64 {
        let flights = self.flights[side].iter().filter(|flight| flight.carrier == Some(ship));
        let (sum, count) = flights.fold((0, 0), |(sum, count), flight| (sum + flight.readiness, count + 1));
        if count > 0 { sum / count } else { 0 }
    }

    pub(crate) fn tick(&mut self, hours: i32, darkness: i64, weather: Option<&Factors>) {
        self.hours = hours;
        self.darkness = darkness;
        let change = |factor: Factor| weather.map_or(0, |change| change[factor]);
        (self.traffic_change, self.strike_change) = (change(Factor::CarrierTraffic), change(Factor::NavalStrike));
        self.fight_change = [change(Factor::AirAttack), change(Factor::AirDefence)];
    }

    fn getting_through(&self, side: usize, at: usize, planes: i64) -> Option<i64> {
        let wing = &self.wings.sides[side][at];
        let held = wing.interception(self.hours)?;
        let bonus = wing.resilience.at(held.own, self.darkness, self.fight_change, self.rules.half_dark);
        Some(held.getting_through(&self.rules.resisting, wing.resilience.stats, bonus, planes))
    }

    fn lose(&mut self, side: usize, at: usize, planes: i32) -> i32 {
        let mut left = planes.max(0);
        for &wing in &self.flights[side][at].wings {
            let gone = left.min(self.planes[side][wing]).min(self.flights[side][at].places);
            self.logs[side][wing].lost += gone;
            left -= gone;
            let wings = &self.wings.sides[side];
            let twice = |at: usize| wings[at].carrier.is_none() || wings[wing].carrier.is_none();
            let same = |at: usize| at == wing || (wings[wing].identity.is_some() && wings[at].identity == wings[wing].identity && twice(at));
            for at in (0..wings.len()).filter(|&at| same(at)) {
                self.planes[side][at] = (self.planes[side][at] - gone).max(0);
            }
        }
        let gone = planes.max(0) - left;
        self.lost[side] += gone;
        gone
    }

    fn may_join(&self, strength: i64) -> i32 {
        let daily = i64::from(self.hours / 24) * self.rules.joining_planes_daily + SCALE;
        let grown = scaled(daily, scaled(strength, self.rules.joining_planes)) / SCALE;
        i32::try_from(grown).unwrap_or(i32::MAX).max(self.rules.least_joining_planes)
    }
}

fn tally(held: &mut Vec<(usize, i32)>, key: usize, more: i32) {
    match held.iter_mut().find(|(held, _)| *held == key) {
        Some((_, count)) => *count += more,
        None => held.push((key, more)),
    }
}

fn better_agility(rules: &Rules, attacker: i64, defender: i64, damage: i64) -> i64 {
    if defender >= attacker {
        return 0;
    }
    let gap = ratio(attacker, defender).min(rules.most_agility_gap);
    scaled(gap - SCALE, scaled(damage, rules.agility_reduction))
}

fn better_speed(rules: &Rules, target: i64, attacker: i64, damage: i64) -> i64 {
    if target >= attacker || target <= 0 {
        return 0;
    }
    let gap = ratio(ratio(attacker, rules.top_speed), ratio(target, rules.top_speed)).min(rules.most_speed_gap);
    scaled(scaled(attacker / 100, rules.top_speed_bonus), damage) + scaled(gap - SCALE, scaled(damage, rules.speed_increase))
}

impl Battle<'_> {
    fn intercepted(&mut self, side: usize, at: usize, target: usize) -> i32 {
        let foe = 1 - side;
        let rules = self.rules();
        let wings = &self.air.wings.sides[foe];
        let defenders: Vec<usize> = (0..wings.len())
            .filter(|&index| {
                let wing = &wings[index];
                wing.fighter
                    && self.air.planes[foe][index] > 0
                    && wing.carrier.is_some_and(|carrier| self.members[foe][carrier].phase.fighting())
            })
            .collect();
        if defenders.is_empty() {
            return 0;
        }
        let mean = |value: fn(&Wing, Ace) -> (i64, i64)| self.air.each(foe, &defenders, value);
        let planes = |held: &dyn Fn(&Wing) -> bool| -> i64 {
            defenders.iter().filter(|&&index| held(&wings[index])).map(|&index| i64::from(self.air.planes[foe][index])).sum()
        };
        let guarded = if self.ship(foe, target).role == Role::Convoy {
            let hosts = defenders.iter().filter_map(|&index| wings[index].carrier);
            hosts.max_by_key(|&host| (planes(&|wing| wing.carrier == Some(host)), Reverse(host))).unwrap_or(target)
        } else {
            target
        };
        let kept = SCALE - self.air.stance(self.ship(foe, guarded).stance);
        let up = scaled(planes(&|_| true) * kept, rules.carrier_defenders);
        let raid = |value: fn(&Wing, Ace) -> (i64, i64)| self.air.each(side, &self.air.flights[side][at].wings, value);
        let raiders = i64::from(self.air.flying(side, at)) * SCALE;
        let paired = up.min(scaled(raiders, rules.planes_on_one));
        let damage = scaled(scaled(paired, rules.carrier_air_damage), mean(|wing, _| (wing.air_attack, 0)));
        let slower = better_agility(rules, raid(|wing, _| (wing.agility, 0)), mean(|wing, _| (wing.agility, 0)), damage);
        let speed = |wing: &Wing, ace: Ace| (wing.speed + ace.wing_speed, ace.speed);
        let faster = better_speed(rules, raid(speed), mean(speed), damage);
        let sturdy = raid(|wing, _| (wing.air_defence, 0));
        let roll = self.dice().roll();
        let shot_down = if sturdy > 0 {
            ratio(scaled(faster + damage - slower, 1_000), sturdy).max(100)
        } else {
            raiders.min(up)
        };
        let whole = i32::try_from(shot_down / SCALE).unwrap_or(i32::MAX);
        let planes = whole.saturating_add(i32::from(roll < shot_down % SCALE));
        let gone = self.air.lose(side, at, planes);
        let raider = self.air.flights[side][at].wings[0];
        if gone > 0 {
            tally(&mut self.air.logs[foe][defenders[0]].kills, raider, gone);
        }
        gone
    }

    fn picks_from_the_air(&mut self, foe: usize) -> Option<usize> {
        let rules = self.rules();
        let cover = self.standing[foe].cover.capitals;
        let mut weights = Vec::with_capacity(self.members[foe].len());
        for (at, member) in self.members[foe].iter().enumerate() {
            let ship = self.ship(foe, at);
            if !member.phase.fighting() || member.revealed == Some(0) {
                weights.push(0);
                continue;
            }
            let lane = match ship.role {
                Role::Submarine => Some(0),
                Role::Screen => Some(1),
                Role::Capital => Some(2),
                Role::Carrier => Some(3),
                Role::Convoy => Some(4),
                Role::Support => None,
            };
            let mut weight = member.hull.maximum_strength;
            if let Some(lane) = lane {
                let [base, scale] = rules.air_targets[lane];
                weight = scaled(scaled(cover, base) + scaled(SCALE - cover, scale), weight);
            }
            weight = scaled(scaled(SCALE - member.hull.strength_ratio(), rules.air_strength_score) + SCALE, weight);
            let guns = if ship.role == Role::Convoy { ship.stats.anti_air } else { ship.anti_air(&member.stats, &member.now) };
            weights.push(weight + scaled((5 * SCALE - guns).clamp(0, 5 * SCALE), rules.air_low_anti_air_score));
        }
        self.dice().choose(&weights)
    }

    fn flak(&mut self, side: usize, (at, strikers): (usize, &[(usize, i64)]), target: usize, exposed: i32) -> i32 {
        let foe = 1 - side;
        let rules = self.rules();
        let ship = self.ship(foe, target);
        let guns = if ship.role == Role::Convoy { ship.stats.anti_air } else { ship.anti_air(&self.members[foe][target].stats, &self.members[foe][target].now) };
        let aim = rules.anti_air_targeting;
        if guns <= 0 || aim <= 0 {
            return 0;
        }
        let nimble = self.air.mean(side, strikers, |wing, ace| (wing.strike_agility, ace.agility));
        let chance = scaled((aim + (aim - nimble) / 2).max(1_000), rules.anti_air_chance);
        if self.dice().roll() > chance {
            return 0;
        }
        let share = scaled(guns, rules.anti_air_amount).clamp(0, SCALE);
        let hit = i64::from(exposed) * share;
        let part = hit % SCALE;
        let planes = i32::try_from(hit / SCALE).unwrap_or(i32::MAX);
        let planes = planes.saturating_add(i32::from(self.dice().roll() < part));
        let gone = self.air.lose(side, at, planes);
        if gone > 0 {
            let raider = self.air.flights[side][at].wings[0];
            tally(&mut self.members[foe][target].shot_down, raider, gone);
        }
        gone
    }

    fn punch(&self, side: usize, at: usize, strikers: &[(usize, i64)]) -> i64 {
        let (attack, flown) = strikers.iter().fold((0, 0), |(attack, flown), &(at, planes)| {
            let own = self.air.led(side, at, |wing, ace| (wing.strike_attack, ace.attack));
            (attack + scaled(own * planes, self.air.getting_through(side, at, planes).unwrap_or(self.air.wings.sides[side][at].through)), flown + planes)
        });
        let flight = &self.air.flights[side][at];
        let lead = &self.air.wings.sides[side][flight.wings[0]];
        let attack = scaled(attack / flown.max(1), lead.aboard_attack + SCALE);
        if lead.carrier.is_some() { attack } else { scaled(attack, flight.let_in) }
    }

    fn bombs(&mut self, side: usize, (at, strikers): (usize, &[(usize, i64)]), target: usize, (planes, attack): (i32, i64)) -> i64 {
        let foe = 1 - side;
        let rules = self.rules();
        let mean = |value: fn(&Wing, Ace) -> (i64, i64)| self.air.mean(side, strikers, value);
        let crews = self.air.crews(side, at);
        let whole = |value: fn(&Wing, Ace) -> (i64, i64)| self.air.mean(side, &crews, value);
        let clear = SCALE + whole(|wing, _| (wing.strike_weather, 0)) + self.air.strike_change + scaled(whole(|wing, _| (wing.strike_night, 0)), self.air.darkness);
        let (targeting, carrier) = (scaled(mean(|wing, ace| (wing.strike_targeting, ace.targeting)), clear), self.home(side, at));
        let attack = if carrier.is_some() { scaled(attack, rules.carrier_strike) } else { attack };
        let aim = scaled(targeting, rules.strike_amount).clamp(0, SCALE);
        let hits = rounded(scaled(i64::from(planes) * aim, self.dice().roll()));
        if hits < 1 {
            return 0;
        }
        let ship = self.ship(foe, target);
        let own = if ship.role == Role::Convoy { ship.stats.anti_air } else { ship.anti_air(&self.members[foe][target].stats, self.members[foe][target].own()) };
        let guns = self.standing[foe].anti_air + own;
        let stopped = if guns > 0 {
            let effect = power(guns, rules.anti_air_power);
            scaled(effect, rules.anti_air_multiplier).clamp(0, rules.most_anti_air_reduction)
        } else {
            0
        };
        let weight = scaled(hits * SCALE, scaled(SCALE - stopped, attack));
        let mut blow = Blow { strength: scaled(weight, rules.strike_strength), organisation: scaled(weight, rules.strike_organisation) };
        let frailty = SCALE - self.members[foe][target].hull.reliability.min(SCALE);
        let base = scaled(frailty, scaled(rules.piercing_critical_bonus + SCALE, rules.base_critical_chance));
        let resisted = (SCALE - self.valued(foe, target, Factor::CriticalReceived)).max(0);
        let chance = scaled(resisted, base);
        let chance = if base > 0 { chance.max(100) } else { chance };
        let multiplier = ratio(scaled(frailty, rules.critical_damage), hits * SCALE) + SCALE;
        let critical = self.dice().roll() < chance && multiplier > SCALE;
        let flying: Vec<i64> = crews.iter().map(|(_, planes)| *planes).collect();
        let lead = crews[self.dice().choose(&flying).unwrap_or(0)].0;
        let mut part = None;
        if critical {
            let mut dice = *self.dice();
            part = self.members[foe][target].hull.strike_part(rules.air_part_chance, &mut blow, &mut dice);
            *self.dice() = dice;
            if part.is_none() {
                blow = Blow { strength: scaled(multiplier, blow.strength), organisation: scaled(multiplier, blow.organisation) };
            }
        }
        let lost = self.members[foe][target].hull.take(rules, blow);
        self.wound(foe, target, (Cause::Aircraft, carrier), &Hit { blow, critical, part, lost });
        let sunk = self.members[foe][target].phase == Phase::Sunk;
        let hits = &mut self.air.logs[side][lead].hits;
        match hits.iter_mut().find(|(held, ..)| *held == target) {
            Some((_, sum, last)) => (*sum, *last) = (*sum + lost, sunk),
            None => hits.push((target, lost, sunk)),
        }
        lost
    }

    fn proves(&mut self, side: usize, at: usize, gone: i32, dealt: i64) {
        let rules = self.rules();
        let wings = self.air.wings;
        for wing in self.air.flights[side][at].wings.clone() {
            let held = self.air.pilots[side][wing];
            let chance = |[base, each]: [i64; 2], count: i64| scaled(count * each, SCALE / 10) + base;
            if self.air.planes[side][wing] < 1 {
                continue;
            }
            if matches!(held, Pilot::Ace(_)) {
                if gone > 0 && self.dice().roll() <= chance(rules.ace_dies, i64::from(gone)) {
                    self.air.pilots[side][wing] = Pilot::Fallen;
                }
                continue;
            }
            let made = &wings.sides[side][wing];
            if dealt / SCALE > i64::from(gone) && self.dice().roll() <= scaled(made.ace_chance, chance(rules.ace_earned, dealt / SCALE)) {
                let weights: Vec<i64> = made.ace_kinds.iter().map(|(weight, _)| *weight).collect();
                if let (Some(kind), Pilot::Unproven) = (self.dice().choose(&weights), held) {
                    self.air.pilots[side][wing] = Pilot::Ace(made.ace_kinds[kind].1);
                }
            }
        }
    }

    fn home(&self, side: usize, at: usize) -> Option<usize> {
        let flight = &self.air.flights[side][at];
        let here = |ship: &usize| !matches!(self.members[side][*ship].phase, Phase::Away | Phase::Arriving(_));
        flight.carrier.or_else(|| self.air.wings.sides[side][flight.wings[0]].base.filter(here))
    }

    fn joins_from_land(&mut self, side: usize, at: usize, places: &mut i32) -> bool {
        let wings = self.air.wings;
        let wing = &wings.sides[side][self.air.flights[side][at].wings[0]];
        let told = wing.told(self.hours);
        if told == Some(false) {
            return false;
        }
        let found = (SCALE + scaled(wing.night_flying, self.air.darkness)).clamp(LEAST_CHANCE, SCALE);
        let (first_wing, hours) = (self.air.flights[side][at].wings[0], self.air.hours);
        let room = *places;
        let met = wing.interception(hours);
        let free = met.map_or_else(|| self.air.flying(side, at), |held| if room > held.places { held.places } else { held.free });
        let first = self.air.flights[side][at].joined.is_none();
        let admitted = self.dice().roll() <= found && room > 0;
        if admitted || (first && told.is_some()) {
            let taken = room.min(free);
            let let_in = self.air.getting_through(side, first_wing, free.into()).unwrap_or(wing.let_in);
            *places -= taken;
            let flight = &mut self.air.flights[side][at];
            flight.joined.get_or_insert(self.hours);
            flight.places = if taken > 0 { taken } else { i32::MAX };
            flight.let_in = let_in;
        }
        self.air.flights[side][at].joined.is_some()
    }

    pub(crate) fn sortie_bonuses(&self, side: usize) -> Vec<[i64; 2]> {
        let bonuses = |ship: usize| SORTIES.map(|factor| self.value(side, ship, factor));
        self.air.flights[side].iter().map(|flight| flight.carrier.map_or([0; 2], bonuses)).collect()
    }

    pub(crate) fn squadrons(&self, side: usize) -> Vec<Squadron> {
        let mut air = self.air.clone();
        air.tick(self.hours, self.darkness(), self.plan().weather_change(self.hours));
        let bonuses = self.sortie_bonuses(side);
        let mut squadrons: Vec<_> = air.planes[side].iter().map(|&planes| Squadron { planes, aloft: false, grounded: false, joined: None, sortie: Sortie::default() }).collect();
        for (at, flight) in air.flights[side].iter().enumerate() {
            let (aloft, sortie) = match flight.carrier.map(|ship| &self.members[side][ship]) {
                Some(carrier) => (carrier.phase.fighting(), air.sorted(side, at, carrier, bonuses[at])),
                None => (air.here(side, at), Sortie { organisation: SCALE, flown: SCALE, ..Sortie::default() }),
            };
            let grounded = scaled(sortie.organisation, sortie.flown) < SCALE / 2;
            let joined = self.air.wings.sides[side][flight.wings[0]].joins.filter(|_| aloft).or(flight.joined);
            for &wing in &flight.wings {
                squadrons[wing] = Squadron { aloft, grounded, joined, sortie, ..squadrons[wing] };
            }
        }
        squadrons
    }

    pub(crate) fn room(&self, side: usize) -> (i64, i64) {
        let rules = self.rules();
        let foe = 1 - side;
        let aloft: i32 = (0..self.air.flights[side].len())
            .filter(|&at| self.air.flights[side][at].carrier.is_some_and(|ship| self.members[side][ship].phase.fighting()))
            .map(|at| self.air.flying(side, at))
            .sum();
        let silhouette = self.silhouette(foe);
        let most = i32::try_from(silhouette).unwrap_or(i32::MAX).max(rules.uncrowded_planes);
        let room = if most < aloft { ratio(SCALE, i64::from(aloft - most) * rules.crowded_sky_penalty + SCALE) } else { SCALE };
        (room, silhouette)
    }

    pub(crate) fn strikes(&mut self, side: usize) -> bool {
        let rules = self.rules();
        let period = (rules.air_delay * 2).max(1);
        if (self.hours + self.air.phase).rem_euclid(period) != 0 {
            return false;
        }
        let foe = 1 - side;
        let (room, _) = self.room(side);
        let strength: i64 = self.members[foe]
            .iter()
            .zip(&self.plan().sides[foe].ships)
            .filter(|(member, ship)| ship.role != Role::Convoy && !matches!(member.phase, Phase::Away | Phase::Escaped | Phase::Sunk))
            .map(|(member, _)| member.hull.strength)
            .sum();
        let mut places = self.air.may_join(strength);
        let mut struck = false;
        for at in self.air.by_entry(side) {
            let flying = self.air.flying(side, at);
            let strikers = self.air.strikers(side, at, room);
            let armed = |value: fn(&Wing, Ace) -> (i64, i64)| self.air.mean(side, &strikers, value) > 0;
            if flying < 1 || !self.air.strikes(side, at) || !armed(|wing, _| (wing.strike_attack, 0)) || !armed(|wing, _| (wing.strike_targeting, 0)) {
                continue;
            }
            if self.home(side, at).is_some_and(|ship| !self.members[side][ship].phase.fighting()) {
                continue;
            }
            let carrier = self.air.flights[side][at].carrier;
            let planes = match carrier {
                Some(carrier) => {
                    let bonuses = SORTIES.map(|factor| self.value(side, carrier, factor));
                    let readiness = self.air.sortie(side, at, &self.members[side][carrier], bonuses).clamp(0, SCALE);
                    i32::try_from(rounded(i64::from(flying) * readiness)).unwrap_or(0)
                }
                None if self.joins_from_land(side, at, &mut places) => flying,
                None => continue,
            };
            let attack = self.punch(side, at, &strikers);
            if planes < 1 || attack < 1 {
                continue;
            }
            let Some(target) = self.picks_from_the_air(foe) else { continue };
            struck = true;
            let intercepted = self.intercepted(side, at, target);
            let exposed = i64::from(planes - intercepted) * room;
            let exposed = i32::try_from(exposed / SCALE).unwrap_or(0) + i32::from(exposed % SCALE > 0);
            let shot = self.flak(side, (at, &strikers), target, exposed);
            let left = planes - intercepted - shot;
            let dealt = if left > 0 { self.bombs(side, (at, &strikers), target, (left, attack)) } else { 0 };
            self.proves(side, at, intercepted + shot, dealt);
        }
        struck
    }

    fn silhouette(&self, side: usize) -> i64 {
        let rules = self.rules();
        let (mut capitals, mut screens, mut others) = (0, 0, 0);
        for (ship, member) in self.plan().sides[side].ships.iter().zip(&self.members[side]) {
            if !member.phase.fighting() || member.revealed == Some(0) {
                continue;
            }
            match ship.role {
                Role::Capital => capitals += rules.silhouettes[0],
                Role::Screen => screens += rules.silhouettes[1],
                Role::Carrier => others += rules.silhouettes[2],
                Role::Support => others += rules.silhouettes[3],
                Role::Convoy => others += rules.silhouettes[4],
                Role::Submarine => others += rules.silhouettes[5],
            }
        }
        let screened = screens * ratio(SCALE, capitals * rules.screen_silhouette_reduction + SCALE);
        screened / SCALE + i64::from(screened % SCALE > 0) + capitals + others
    }
}
