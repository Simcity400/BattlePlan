use crate::battle::{Battle, Cause, Member};
use crate::damage::Blow;
use crate::factors::Factor;
use crate::gunnery::Hit;
use crate::rules::Rules;
use crate::ship::Ship;
use crate::targeting::Role;
use crate::{ratio, rounded, scaled};
use game_base::fixed5::{SCALE, power};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wing {
    pub name: String,
    pub design: u32,
    pub country: u32,
    pub planes: i32,
    pub carrier: Option<usize>,
    pub fighter: bool,
    pub crowding: i64,
    pub weather: i64,
    pub night: i64,
    pub strike_attack: i64,
    pub strike_targeting: i64,
    pub strike_agility: i64,
    pub air_attack: i64,
    pub air_defence: i64,
    pub agility: i64,
    pub speed: i64,
    pub search: [i64; 4],
    pub stance: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wings {
    pub sides: [Vec<Wing>; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Flight {
    planes: i32,
    waits: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Air<'a> {
    rules: &'a Rules,
    wings: &'a Wings,
    phase: i32,
    attacker: usize,
    hours: i32,
    darkness: i64,
    flights: [Vec<Flight>; 2],
    joined: [i32; 2],
    readiness: [Vec<i64>; 2],
    searched: [i64; 2],
    pub lost: [i32; 2],
}

impl<'a> Air<'a> {
    pub fn new(rules: &'a Rules, wings: &'a Wings, phase: i32, attacker: usize) -> Self {
        let flights = [0, 1].map(|side: usize| wings.sides[side].iter().map(|wing| Flight { planes: wing.planes, waits: 0 }).collect());
        let readiness = [0, 1].map(|side: usize| vec![0; wings.sides[side].len()]);
        Self { rules, wings, phase, attacker, hours: 0, darkness: 0, flights, joined: [0; 2], readiness, searched: [0; 2], lost: [0; 2] }
    }

    pub fn planes(&self, side: usize) -> impl Iterator<Item = i32> + '_ {
        self.flights[side].iter().map(|flight| flight.planes)
    }

    pub(crate) fn aboard(&self, side: usize, at: usize, ship: &Ship) -> i64 {
        let deck = ship.stats.carrier_size / SCALE * self.rules.deck_planes;
        if ship.role != Role::Carrier || deck <= 0 {
            return 0;
        }
        let flights = self.wings.sides[side].iter().zip(&self.flights[side]);
        let planes: i64 = flights.filter(|(wing, _)| wing.carrier == Some(at)).map(|(_, flight)| i64::from(flight.planes)).sum();
        (planes * SCALE / deck).clamp(0, SCALE)
    }

    pub(crate) fn submarine_search(&mut self, side: usize, members: &[Member]) -> i64 {
        let search = self.rules.air_search;
        if search.factor <= 0 {
            return 0;
        }
        let (mut stats, mut planes) = ([0; 4], 0);
        for (at, wing) in self.wings.sides[side].iter().enumerate() {
            let share = match wing.carrier {
                None => search.external,
                Some(carrier) if members[carrier].phase.fighting() => {
                    scaled(self.sortie(side, at, &members[carrier]).clamp(0, SCALE), search.sortie).max(0)
                }
                Some(_) => 0,
            }
            .min(SCALE);
            for (sum, stat) in stats.iter_mut().zip(wing.search) {
                *sum += scaled(stat, share);
            }
            planes += scaled(i64::from(self.flights[side][at].planes) * SCALE, share);
        }
        let found = stats.iter().zip(search.weights).map(|(&sum, weight)| scaled(sum, weight)).sum::<i64>() + scaled(planes, search.planes);
        let found = if search.slope + found > 0 { scaled(ratio(found, search.slope + found), search.most) } else { 0 };
        let kept = scaled(SCALE - search.decay, self.searched[side]);
        self.searched[side] = scaled(search.factor, found.max(kept));
        self.searched[side]
    }

    fn stance(&self, wing: &Wing) -> i64 {
        self.rules.stance_ratios.get(wing.stance).copied().unwrap_or(SCALE / 2)
    }

    fn sortie(&self, side: usize, at: usize, member: &Member) -> i64 {
        let wing = &self.wings.sides[side][at];
        let base = if self.hours < self.rules.stance_from {
            if side == self.attacker { self.stance(wing) } else { SCALE - self.stance(wing) }
        } else {
            self.rules.base_sortie
        };
        let mut base = base + member.now[Factor::SortieEfficiency];
        if wing.fighter {
            base += member.now[Factor::FighterSortieEfficiency];
        }
        let weather = (SCALE + wing.weather).clamp(0, SCALE);
        let night = (SCALE + scaled(wing.night, self.darkness)).clamp(0, SCALE);
        let flown = scaled(night, scaled(weather, scaled(base, wing.crowding))).max(0);
        scaled(ratio(member.hull.organisation, member.hull.maximum_organisation), flown).max(0)
    }

    pub(crate) fn presence(&mut self, side: usize, members: &[Member]) -> (i64, i64) {
        let (mut planes, mut fill, mut wings) = (0, 0, 0_i64);
        for (at, wing) in self.wings.sides[side].iter().enumerate() {
            let Some(carrier) = wing.carrier else { continue };
            let member = &members[carrier];
            if !member.phase.fighting() {
                self.readiness[side][at] = 0;
                continue;
            }
            let readiness = self.sortie(side, at, member);
            self.readiness[side][at] = readiness;
            let count = i64::from(self.flights[side][at].planes);
            planes += count * readiness;
            let aboard: i64 = self.wings.sides[side]
                .iter()
                .zip(&self.flights[side])
                .filter(|(other, _)| other.carrier == Some(carrier))
                .map(|(_, flight)| i64::from(flight.planes))
                .sum();
            fill += scaled(ratio(aboard * SCALE, self.rules.full_carrier_planes).min(SCALE), readiness);
            wings += 1;
        }
        (planes, if wings > 0 { ratio(fill, wings * SCALE) } else { 0 })
    }

    pub(crate) fn sorties(&self, side: usize, ship: usize) -> i64 {
        let wings = self.wings.sides[side].iter().zip(&self.readiness[side]).filter(|(wing, _)| wing.carrier == Some(ship));
        let (sum, count) = wings.fold((0, 0), |(sum, count), (_, readiness)| (sum + readiness, count + 1));
        if count > 0 { sum / count } else { 0 }
    }

    pub(crate) fn tick(&mut self, hours: i32, darkness: i64) {
        self.hours = hours;
        self.darkness = darkness;
    }

    pub(crate) fn grounded(&mut self, side: usize, ship: usize) {
        for (wing, flight) in self.wings.sides[side].iter().zip(&mut self.flights[side]) {
            if wing.carrier == Some(ship) {
                flight.waits = i32::MAX;
            }
        }
    }

    fn lose(&mut self, side: usize, at: usize, planes: i32) -> i32 {
        let flight = &mut self.flights[side][at];
        let gone = planes.clamp(0, flight.planes);
        flight.planes -= gone;
        self.lost[side] += gone;
        gone
    }

    fn may_join(&self, side: usize, strength: i64) -> i32 {
        let daily = i64::from(self.hours / 24) * self.rules.joining_planes_daily + SCALE;
        let grown = scaled(daily, scaled(strength, self.rules.joining_planes)) / SCALE;
        let most = i32::try_from(grown).unwrap_or(i32::MAX).max(self.rules.least_joining_planes);
        (most - self.joined[side]).max(0)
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
    fn intercepted(&mut self, side: usize, at: usize) -> i32 {
        let foe = 1 - side;
        let rules = self.rules();
        let wings = &self.air.wings.sides[foe];
        let defenders: Vec<usize> = (0..wings.len())
            .filter(|&index| {
                let wing = &wings[index];
                wing.fighter
                    && self.air.flights[foe][index].planes > 0
                    && wing.carrier.is_some_and(|carrier| self.members[foe][carrier].phase.fighting())
            })
            .collect();
        if defenders.is_empty() {
            return 0;
        }
        let count = i64::try_from(defenders.len()).unwrap_or(1) * SCALE;
        let mean = |value: fn(&Wing) -> i64| ratio(defenders.iter().map(|&index| value(&wings[index])).sum(), count);
        let up: i64 = defenders.iter().map(|&index| i64::from(self.air.flights[foe][index].planes) * (SCALE - self.air.stance(&wings[index]))).sum();
        let up = scaled(up, rules.carrier_defenders);
        let raid = &self.air.wings.sides[side][at];
        let raiders = i64::from(self.air.flights[side][at].planes) * SCALE;
        let roll = self.dice().roll();
        let paired = up.min(scaled(raiders, rules.planes_on_one));
        let damage = scaled(scaled(paired, rules.carrier_air_damage), mean(|wing| wing.air_attack));
        let slower = better_agility(rules, raid.agility, mean(|wing| wing.agility), damage);
        let faster = better_speed(rules, raid.speed, mean(|wing| wing.speed), damage);
        let shot_down = if raid.air_defence > 0 {
            ratio(scaled(faster + damage - slower, 1_000), raid.air_defence).max(100)
        } else {
            raiders.min(up)
        };
        let whole = i32::try_from(shot_down / SCALE).unwrap_or(i32::MAX);
        let planes = whole.saturating_add(i32::from(roll < shot_down % SCALE));
        self.air.lose(side, at, planes)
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
        let total: i64 = weights.iter().sum();
        if total <= 0 {
            return None;
        }
        let mut drawn = scaled(self.dice().roll(), total);
        weights.iter().position(|&weight| {
            drawn -= weight;
            weight > 0 && drawn < 0
        })
    }

    fn flak(&mut self, side: usize, at: usize, target: usize, exposed: i32) -> i32 {
        let foe = 1 - side;
        let rules = self.rules();
        let ship = self.ship(foe, target);
        let guns = if ship.role == Role::Convoy { ship.stats.anti_air } else { ship.anti_air(&self.members[foe][target].stats, &self.members[foe][target].now) };
        let aim = rules.anti_air_targeting;
        if guns <= 0 || aim <= 0 {
            return 0;
        }
        let nimble = self.air.wings.sides[side][at].strike_agility;
        let chance = scaled((aim + (aim - nimble) / 2).max(1_000), rules.anti_air_chance);
        if self.dice().roll() > chance {
            return 0;
        }
        let share = scaled(guns, rules.anti_air_amount).clamp(0, SCALE);
        let hit = i64::from(exposed) * share;
        let part = hit % SCALE;
        let planes = i32::try_from(hit / SCALE).unwrap_or(i32::MAX);
        let planes = planes.saturating_add(i32::from(self.dice().roll() < part));
        self.air.lose(side, at, planes)
    }

    fn bombs(&mut self, side: usize, at: usize, target: usize, planes: i32) -> bool {
        let foe = 1 - side;
        let rules = self.rules();
        let wing = &self.air.wings.sides[side][at];
        let (attack, targeting, carrier) = (wing.strike_attack, wing.strike_targeting, wing.carrier);
        let attack = if carrier.is_some() { scaled(attack, rules.carrier_strike) } else { attack };
        let aim = scaled(targeting, rules.strike_amount).clamp(0, SCALE);
        let hits = rounded(scaled(i64::from(planes) * aim, self.dice().roll()));
        if hits < 1 {
            return false;
        }
        let ship = self.ship(foe, target);
        let own = if ship.role == Role::Convoy { ship.stats.anti_air } else { ship.anti_air(&self.members[foe][target].stats, &self.members[foe][target].now) };
        let guns = self.standing[foe].anti_air + own;
        let stopped = if guns > 0 {
            let effect = power(guns, rules.anti_air_power).unwrap_or(0);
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
        true
    }

    pub(crate) fn strikes(&mut self, side: usize) -> bool {
        let rules = self.rules();
        let period = (rules.air_delay * 2).max(1);
        for flight in &mut self.air.flights[side] {
            if flight.waits > 0 && flight.waits != i32::MAX {
                flight.waits -= 1;
            }
        }
        if (self.hours + self.air.phase).rem_euclid(period) != 0 {
            return false;
        }
        let foe = 1 - side;
        let aloft: i32 = (0..self.air.flights[side].len())
            .filter(|&at| self.air.wings.sides[side][at].carrier.is_some_and(|ship| self.members[side][ship].phase.fighting()))
            .map(|at| self.air.flights[side][at].planes)
            .sum();
        let silhouette = i32::try_from(self.silhouette(foe)).unwrap_or(i32::MAX).max(rules.uncrowded_planes);
        let room = if silhouette < aloft {
            ratio(SCALE, i64::from(aloft - silhouette) * rules.crowded_sky_penalty + SCALE)
        } else {
            SCALE
        };
        let strength: i64 = self.members[foe]
            .iter()
            .zip(&self.plan().sides[foe].ships)
            .filter(|(_, ship)| ship.role != Role::Convoy)
            .map(|(member, _)| member.hull.strength)
            .sum();
        let mut struck = false;
        for at in 0..self.air.flights[side].len() {
            let flight = self.air.flights[side][at];
            let wing = &self.air.wings.sides[side][at];
            if flight.planes < 1 || flight.waits > 0 || wing.strike_attack <= 0 || wing.strike_targeting <= 0 {
                continue;
            }
            let planes = match wing.carrier {
                Some(ship) if !self.members[side][ship].phase.fighting() => continue,
                Some(_) => {
                    let ready = self.air.readiness[side][at].clamp(0, SCALE);
                    i32::try_from(rounded(i64::from(flight.planes) * ready)).unwrap_or(0)
                }
                None => {
                    let planes = self.air.may_join(side, strength).min(flight.planes);
                    self.air.joined[side] += planes;
                    planes
                }
            };
            if planes < 1 {
                continue;
            }
            let Some(target) = self.picks_from_the_air(foe) else { continue };
            struck = true;
            let intercepted = self.intercepted(side, at);
            let exposed = i64::from(planes - intercepted) * room;
            let exposed = i32::try_from(exposed / SCALE).unwrap_or(0) + i32::from(exposed % SCALE > 0);
            let shot = self.flak(side, at, target, exposed);
            let left = planes - intercepted - shot;
            if left > 0 {
                self.bombs(side, at, target, left);
            }
            if let Some(host) = self.air.wings.sides[side][at].carrier {
                let slower = self.members[side][host].now[Factor::CarrierSortieDelay];
                let more = i32::try_from(slower / SCALE).unwrap_or(0) + i32::from(slower % SCALE > 0);
                self.air.flights[side][at].waits = more + rules.carrier_delay;
            }
        }
        struck
    }

    fn silhouette(&self, side: usize) -> i64 {
        let screened = i64::from(self.standing[side].fleet.capitals);
        let mut total = 0;
        for (ship, member) in self.plan().sides[side].ships.iter().zip(&self.members[side]) {
            if !member.phase.fighting() {
                continue;
            }
            let rules = self.rules();
            total += match ship.role {
                Role::Capital => rules.silhouettes[0] * SCALE,
                Role::Screen => ratio(rules.silhouettes[1] * SCALE, SCALE + screened * rules.screen_silhouette_reduction),
                Role::Carrier => rules.silhouettes[2] * SCALE,
                Role::Support => rules.silhouettes[3] * SCALE,
                Role::Convoy => rules.silhouettes[4] * SCALE,
                Role::Submarine => rules.silhouettes[5] * SCALE,
            };
        }
        total / SCALE
    }
}
