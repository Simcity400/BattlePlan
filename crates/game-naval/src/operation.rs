use crate::battle::{Arrival, Journey, Muster, Plan, Wound};
use crate::dice::Dice;
use crate::encounter::{
    self, Choice, Contact, Convoys, Decryption, Hangar, Hunt, Mission, Posture, Quarry, Region, RepairPriority, Side,
    SpottingPlanes, TaskForce,
};
use crate::factors::{Factor, Factors};
use crate::retreat::Risk;
use crate::rules::Rules;
use crate::scaled;
use game_base::fixed5::SCALE;
use std::collections::BTreeSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guidance {
    pub command: Factors,
    pub leader: Factors,
    pub mines: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub ships: Range<usize>,
    pub rests: i32,
    pub resting: Guidance,
    pub led: Guidance,
    pub mission: Mission,
    pub risk: Risk,
    pub posture: Posture,
    pub repair_priority: RepairPriority,
    pub supply: i64,
    pub terrain_speed: i64,
    pub hangars: Vec<Hangar>,
    pub efficiency: i64,
    pub hours_away: i32,
    pub lines_up: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merchants {
    pub hunted: Convoys,
    pub arrivals: Vec<(i32, Range<usize>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waters {
    pub stations: Vec<Station>,
    pub convoys: Vec<Merchants>,
    pub radar: i64,
    pub decryption: i64,
    pub dominance: i64,
    pub planes: Vec<SpottingPlanes>,
    pub air_superiority: i64,
}

impl Waters {
    pub const fn controls(dominance: i64) -> bool {
        dominance > SCALE / 2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    InBattle(Option<usize>),
    Hunting(i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub plan: Plan,
    pub waters: [Waters; 2],
    pub region: Region,
    pub opening: Opening,
}

pub fn mine_share(rules: &Rules, laid: i64, ships: &[crate::ship::Ship], country: &Factors) -> i64 {
    if laid <= 0 || ships.is_empty() {
        return 0;
    }
    let sweeping: i64 = ships.iter().map(|ship| ship.condition(&ship.parts).mine_sweeping).sum();
    let cleared = scaled(sweeping, rules.mines.sweeping) / i64::try_from(ships.len()).unwrap_or(1);
    let reduced = SCALE - country[Factor::MineReduction] - cleared;
    scaled(reduced, laid.min(SCALE)).clamp(0, SCALE)
}

impl Operation {
    fn force<'a>(&'a self, side: usize, station: &Station, hour: i32) -> TaskForce<'a> {
        let guidance = if station.rests > hour { &station.resting } else { &station.led };
        let ships = &self.plan.sides[side].ships[station.ships.clone()];
        let hangars = station.hangars.clone();
        TaskForce {
            ships,
            command: guidance.command,
            leader: guidance.leader,
            mission: station.mission,
            risk: station.risk,
            posture: station.posture,
            repair_priority: station.repair_priority,
            supply: station.supply,
            terrain_speed: station.terrain_speed,
            hangars,
            efficiency: station.efficiency,
            hours_away: station.hours_away,
            mine_chance: guidance.mines,
        }
    }

    pub fn hunt(&self, limit: i32) -> Hunt<'_> {
        let rested: BTreeSet<i32> = self.waters.iter().flat_map(|waters| &waters.stations).map(|station| station.rests).filter(|&hour| hour > 0).collect();
        Hunt { later: rested.into_iter().map(|hour| (hour, self.hunt_from(hour, limit))).collect(), ..self.hunt_from(0, limit) }
    }

    fn hunt_from(&self, hour: i32, limit: i32) -> Hunt<'_> {
        Hunt {
            sides: [0, 1].map(|at: usize| {
                let waters = &self.waters[at];
                Side {
                    forces: waters.stations.iter().map(|station| self.force(at, station, hour)).collect(),
                    convoys: waters.convoys.iter().map(|held| held.hunted).collect(),
                    radar: waters.radar,
                    decryption: Decryption::Share(waters.decryption),
                    controls_region: Waters::controls(waters.dominance),
                    planes: waters.planes.clone(),
                    air_reach: SCALE,
                    air_superiority: waters.air_superiority,
                    mine_damage: SCALE + self.plan.sides[1 - at].country[Factor::MineDamage],
                    rivalries: &self.plan.sides[at].rivalries,
                }
            }),
            region: self.region.clone(),
            limit,
            later: Vec::new(),
        }
    }

    fn arrives(&self, rules: &Rules, hunt: &Hunt<'_>, muster: &mut Muster, who: (usize, usize), hour: i32, dice: &mut Dice) {
        let (side, force) = who;
        let station = &self.waters[side].stations[force];
        let waits = encounter::line_up(rules, &hunt.at(muster.hunted + hour).sides[side].forces[force], hour, dice);
        self.joins(rules, muster, who, hour, station.ships.clone().zip(waits).collect());
    }

    fn joins(&self, rules: &Rules, muster: &mut Muster, (side, force): (usize, usize), hour: i32, ships: Vec<(usize, i32)>) {
        let station = &self.waters[side].stations[force];
        let journey = match station.lines_up {
            Some(_) => Journey::Seen,
            None if station.mission == Mission::StrikeForce && station.hours_away > 0 => Journey::Coming,
            None => Journey::Hunting,
        };
        muster.arrivals.push(Arrival { hour, side, ships, journey });
        if station.mission == Mission::ConvoyEscort && hour < 2 && muster.escort[side] == 0 {
            let (own, rival) = (self.waters[side].dominance, self.waters[1 - side].dominance);
            muster.escort[side] = encounter::escort_positioning(rules, own, rival);
        }
    }


    pub fn muster(&self, rules: &Rules, hunt: &Hunt<'_>, dice: &mut Dice) -> (Contact, Option<Muster>) {
        let mut muster = Muster::default();
        if let Opening::InBattle(attacker) = self.opening {
            muster.attacker = attacker.unwrap_or_else(|| usize::from(dice.roll() < SCALE / 2));
            for side in 0..2 {
                for (force, station) in self.waters[side].stations.iter().enumerate() {
                    let hour = station.hours_away.max(0);
                    if let Some(waits) = station.lines_up {
                        self.joins(rules, &mut muster, (side, force), hour, station.ships.clone().map(|ship| (ship, waits)).collect());
                    } else {
                        self.arrives(rules, hunt, &mut muster, (side, force), hour, dice);
                    }
                }
                for (hour, ships) in self.waters[side].convoys.iter().flat_map(|held| held.arrivals.iter().cloned()) {
                    muster.arrivals.push(Arrival { hour, side, ships: ships.map(|ship| (ship, 0)).collect(), journey: Journey::Hunting });
                }
            }
            return (Contact::default(), Some(muster));
        }
        let contact = encounter::hunt(rules, hunt, dice);
        let Some(met) = &contact.engagement else { return (contact, None) };
        muster.attacker = met.attacker;
        muster.hunted = met.hours;
        let foe = 1 - met.attacker;
        let travel = |force: usize| {
            let held = &self.waters[met.attacker].stations[force];
            if held.mission == Mission::StrikeForce { held.hours_away.max(0) } else { 0 }
        };
        let first = met.forces.iter().map(|&force| travel(force)).min().unwrap_or(0);
        muster.sailed = first;
        for &force in &met.forces {
            self.arrives(rules, hunt, &mut muster, (met.attacker, force), travel(force) - first, dice);
        }
        match met.quarry {
            Quarry::TaskForce(prey) => self.arrives(rules, hunt, &mut muster, (foe, prey), 0, dice),
            Quarry::Convoys { group, caught } => {
                let ships = self.waters[foe].convoys[group].arrivals.iter().flat_map(|(_, ships)| ships.clone()).take(usize::try_from(caught).unwrap_or(0));
                muster.arrivals.push(Arrival { hour: 0, side: foe, ships: ships.map(|ship| (ship, 0)).collect(), journey: Journey::Hunting });
                if met.choices[foe] == Choice::Fights {
                    for (force, station) in self.waters[foe].stations.iter().enumerate() {
                        if station.mission == Mission::ConvoyEscort && station.efficiency > 0 {
                            self.arrives(rules, hunt, &mut muster, (foe, force), 0, dice);
                        }
                    }
                }
            }
        }
        for held in &contact.reinforcements {
            self.arrives(rules, hunt, &mut muster, (held.side, held.force), held.hours, dice);
        }
        muster.wounds = contact
            .mined
            .iter()
            .map(|hit| Wound {
                hour: hit.hour.min(met.hours),
                side: hit.side,
                ship: self.waters[hit.side].stations[hit.force].ships.start + hit.ship,
                strength: hit.strength,
                organisation_factor: hit.organisation_factor,
            })
            .collect();
        (contact, Some(muster))
    }
}
