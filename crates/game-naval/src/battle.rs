use crate::command::{Admiral, Lessons};
use crate::concealment::Search;
use crate::damage::Hull;
use crate::dice::Dice;
use crate::experience::{self, Crews};
use crate::factors::{Factor, Factors};
use crate::gunnery::{self, Defence, Shooter};
use crate::retreat::{self, Risk, Withdrawal};
use crate::rivalry::{Against, Rivalries};
use crate::rules::Rules;
use crate::ship::{Scene, Ship, Stat, Stats};
use crate::standing::{self, Cover, Fleet, Might, Position, Situation};
use crate::targeting::{self, Activity, Aim, Candidate, Caution, Line, Present, Role, Screening};
use crate::{Weapon, ratio, rounded, scaled};
use game_base::fixed5::SCALE;
use std::collections::BTreeSet;
use std::sync::Arc;

pub(crate) const LONGEST_BATTLE: i32 = 24 * 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Support {
    pub effect: Factors,
    pub growth: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Force {
    pub ships: Vec<Ship>,
    pub country: Factors,
    pub setting: Factors,
    pub admirals: Vec<Admiral>,
    pub controls_region: bool,
    pub disengages: Vec<i32>,
    pub supports: Vec<Support>,
    pub rivalries: Rivalries,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub sides: [Force; 2],
    pub darkness: Arc<[i64]>,
    pub start_hour: u8,
    pub night: Factors,
    pub screening_bonus: Factors,
    pub rear_screening_bonus: Factors,
    pub weather_changes: Vec<(i32, Factors)>,
    pub first_strike: Option<i32>,
    pub crews: Crews,
}

pub(crate) fn dark(hours: &[i64], hour: i32) -> i64 {
    i32::try_from(hours.len()).ok().and_then(|day| hours.get(usize::try_from(hour.rem_euclid(day)).ok()?)).copied().unwrap_or_default()
}

impl Plan {
    pub(crate) fn weather_change(&self, hours: i32) -> Option<&Factors> {
        self.weather_changes.iter().take_while(|(from, _)| *from <= hours).last().map(|(_, change)| change)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Away,
    Arriving(i32),
    Waiting,
    Engaged,
    Escaping,
    Escaped,
    Sunk,
}

impl Phase {
    pub const fn fighting(self) -> bool {
        matches!(self, Self::Waiting | Self::Engaged | Self::Escaping)
    }

    const fn activity(self) -> Option<Activity> {
        match self {
            Self::Waiting => Some(Activity::Waiting),
            Self::Engaged => Some(Activity::Engaged),
            Self::Escaping => Some(Activity::Escaping),
            Self::Away | Self::Arriving(_) | Self::Escaped | Self::Sunk => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Journey {
    Hunting,
    Coming,
    Seen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub hour: i32,
    pub side: usize,
    pub ships: Vec<(usize, i32)>,
    pub journey: Journey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wound {
    pub hour: i32,
    pub side: usize,
    pub ship: usize,
    pub strength: i64,
    pub organisation_factor: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Muster {
    pub attacker: usize,
    pub escort: [i64; 2],
    pub arrivals: Vec<Arrival>,
    pub wounds: Vec<Wound>,
    pub hunted: i32,
    pub sailed: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Cause {
    HeavyGuns,
    LightGuns,
    Torpedoes,
    DepthCharges,
    Aircraft,
    Damage,
}

impl Cause {
    pub const ALL: [Self; 6] =
        [Self::HeavyGuns, Self::LightGuns, Self::Torpedoes, Self::DepthCharges, Self::Aircraft, Self::Damage];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub phase: Phase,
    pub hull: Hull,
    pub escape: i64,
    pub revealed: Option<i32>,
    pub dealt: [i64; 6],
    pub received: [i64; 6],
    pub criticals: u32,
    pub shot_down: Vec<(usize, i32)>,
    pub sunk_by: Option<(Cause, Option<usize>)>,
    pub sunk_hour: Option<i32>,
    pub rescued: bool,
    charge: [i64; 3],
    fired_at_convoy: Option<bool>,
    level: i64,
    base: Factors,
    harm: Factors,
    aid: Factors,
    pub now: Factors,
    own: Option<Factors>,
    pub stats: Stats,
}

impl Member {
    fn serves(&mut self, battle: &Factors, own: Option<&Factors>) {
        let under = |admiral: &Factors| {
            let mut sum = self.base;
            sum.add(&self.aid);
            sum.add(admiral);
            sum.add_scaled(&self.harm, SCALE + sum[Factor::CriticalEffect]);
            sum
        };
        (self.now, self.own) = (under(battle), own.map(under));
    }

    fn feels(&mut self, change: &Factors, share: i64) {
        for held in std::iter::once(&mut self.now).chain(&mut self.own) {
            held.add_scaled(change, share);
        }
    }

    fn breaks(&mut self, harm: &Factors) {
        self.harm.add(harm);
        for held in std::iter::once(&mut self.now).chain(&mut self.own) {
            held.add_scaled(harm, SCALE + held[Factor::CriticalEffect]);
        }
    }

    pub fn own(&self) -> &Factors {
        self.own.as_ref().unwrap_or(&self.now)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub admiral: usize,
    pub level: i32,
    pub skills: [usize; 4],
    pub bonuses: Option<(Factors, Factors)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Escape {
    pub base: i64,
    pub duration: i64,
    pub ship_speed: i64,
    pub unseen: i64,
    pub total: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    pub position: Position,
    pub cover: Cover,
    pub odds: i64,
    pub fleet: Fleet,
    pub anti_air: i64,
    might: Might,
    search: i64,
    late_arrivals: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Firepower {
    pub light_guns: i64,
    pub heavy_guns: i64,
    pub torpedoes: i64,
    pub depth_charges: i64,
    pub anti_air: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battle<'a> {
    rules: &'a Rules,
    plan: &'a Plan,
    pub attacker: usize,
    start: i32,
    searched: i32,
    escort: [i64; 2],
    arrivals: Vec<Arrival>,
    dice: Dice,
    pub hours: i32,
    pub members: [Vec<Member>; 2],
    pub standing: [Standing; 2],
    admirals: [Vec<Admiral>; 2],
    forces: [BTreeSet<(Option<usize>, usize)>; 2],
    present: [Vec<usize>; 2],
    pub commander: [Option<usize>; 2],
    candidates: [Vec<Option<Candidate>>; 2],
    options: Vec<(usize, i64)>,
    pub air: crate::air::Air<'a>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sighting {
    present: Present,
    submarines: u32,
    hunters: u32,
    engaged: u32,
}

fn hull(rules: &Rules, ship: &Ship) -> Hull {
    let stats = ship.condition(&ship.parts);
    let maximum_strength = stats.strength.max(100);
    let maximum_organisation = ship.maximum_organisation(&stats, &ship.factors);
    let crew = i64::from(ship.stats.crew) * SCALE;
    Hull {
        strength: scaled(maximum_strength, ship.strength_ratio),
        maximum_strength,
        organisation: scaled(maximum_organisation, ship.organisation_ratio),
        maximum_organisation,
        reliability: ship.stats.reliability,
        part_vulnerability: ship.part_vulnerability,
        experience: scaled(ship.experience, rules.learning.most),
        crew: i32::try_from(rounded(scaled(crew, ship.crew_ratio))).unwrap_or(ship.stats.crew),
        full_crew: ship.stats.crew,
        crew_loss_bonus: ship.factors[Factor::CrewLoss],
        parts: ship.parts.clone(),
    }
}

fn member(rules: &Rules, ship: &Ship) -> Member {
    let hull = hull(rules, ship);
    let mut harm = Factors::default();
    for (part, effect) in hull.parts.iter().zip(&ship.part_factors) {
        harm.add_scaled(effect, i64::from(part.hits) * SCALE);
    }
    Member {
        phase: Phase::Away,
        level: experience::reached(rules, hull.experience),
        hull,
        escape: 0,
        revealed: (ship.role == Role::Submarine).then_some(0),
        dealt: [0; 6],
        received: [0; 6],
        criticals: 0,
        shot_down: Vec::new(),
        sunk_by: None,
        sunk_hour: None,
        rescued: false,
        charge: [0; 3],
        fired_at_convoy: None,
        base: ship.unled(),
        harm,
        aid: Factors::default(),
        now: ship.factors,
        own: None,
        stats: ship.condition(&ship.parts),
    }
}

impl<'a> Battle<'a> {
    pub fn new(
        rules: &'a Rules,
        plan: &'a Plan,
        muster: Muster,
        air: crate::air::Air<'a>,
        dice: Dice,
        start: i32,
    ) -> Self {
        let members = [0, 1].map(|side: usize| plan.sides[side].ships.iter().map(|ship| member(rules, ship)).collect::<Vec<_>>());
        let candidates = [0, 1].map(|side: usize| vec![None; plan.sides[side].ships.len()]);
        let mut battle = Self {
            rules,
            plan,
            attacker: muster.attacker,
            start: start + i32::from(plan.start_hour),
            searched: start,
            escort: muster.escort,
            arrivals: Vec::new(),
            dice,
            hours: 0,
            members,
            admirals: [0, 1].map(|side: usize| plan.sides[side].admirals.clone()),
            forces: Default::default(),
            present: Default::default(),
            commander: [None; 2],
            standing: Default::default(),
            candidates,
            options: Vec::new(),
            air,
        };
        for side in 0..2 {
            battle.supports(side);
            for at in 0..plan.sides[side].ships.len() {
                let ship = &plan.sides[side].ships[at];
                let lead = battle.lead(side, at, ship.admiral);
                let member = &mut battle.members[side][at];
                member.serves(&lead, None);
                member.hull.maximum_organisation = ship.maximum_organisation(&member.stats, member.own());
                member.hull.organisation = scaled(member.hull.maximum_organisation, ship.organisation_ratio);
            }
        }
        battle.hunts(&muster);
        battle.arrivals = muster.arrivals;
        battle.joins();
        battle.survey();
        battle
    }

    fn supports(&mut self, side: usize) {
        let force = &self.plan.sides[side];
        if force.supports.is_empty() {
            return;
        }
        let squads = force.ships.iter().map(|ship| ship.squad + 1).max().unwrap_or(0);
        let mut needs = vec![0; squads];
        let mut given = vec![0; squads * force.supports.len()];
        for (ship, _) in force.ships.iter().zip(&self.members[side]).filter(|(_, member)| member.phase != Phase::Sunk) {
            needs[ship.squad] += ship.support_need;
            for &(support, amount) in &ship.supports {
                given[ship.squad * force.supports.len() + support] += amount;
            }
        }
        for (ship, member) in force.ships.iter().zip(&mut self.members[side]) {
            member.aid = Factors::default();
            if ship.role == Role::Convoy || needs[ship.squad] == 0 {
                continue;
            }
            for (at, support) in force.supports.iter().enumerate() {
                let held = given[ship.squad * force.supports.len() + at] * support.growth;
                if held > 0 {
                    member.aid.add_scaled(&support.effect, ratio(held, needs[ship.squad] * SCALE).clamp(0, SCALE));
                }
            }
        }
    }

    fn hunts(&mut self, muster: &Muster) {
        for side in 0..2 {
            for at in 0..self.members[side].len() {
                let distant = muster.arrivals.iter().any(|arrival| {
                    arrival.journey == Journey::Coming && arrival.side == side && arrival.ships.iter().any(|&(ship, _)| ship == at)
                });
                let sets_sail = if distant { muster.hunted - muster.sailed } else { muster.hunted };
                let mut passed = 0;
                for wound in muster.wounds.iter().filter(|wound| (wound.side, wound.ship) == (side, at)) {
                    self.roams(side, at, passed..wound.hour, sets_sail);
                    passed = wound.hour;
                    let hull = &mut self.members[side][at].hull;
                    hull.strength = (hull.strength - wound.strength).max(0);
                    hull.organisation -= scaled(hull.organisation, wound.organisation_factor.min(SCALE));
                }
                self.roams(side, at, passed..muster.hunted, sets_sail);
            }
        }
    }

    fn roams(&mut self, side: usize, at: usize, hours: std::ops::Range<i32>, sets_sail: i32) {
        let ship = self.ship(side, at);
        if ship.role == Role::Convoy {
            return;
        }
        for hour in hours {
            self.sails(side, at, if hour < sets_sail { ship.course.hunting } else { ship.course.coming });
            self.wears(side, at);
        }
    }

    fn sails(&mut self, side: usize, at: usize, cost: i64) {
        let rules = &self.rules.sailing;
        let control = if self.plan.sides[side].controls_region { rules.control_recovery } else { 0 };
        let member = &mut self.members[side][at];
        let gained = if member.phase == Phase::Engaged {
            0
        } else {
            let share = SCALE + member.stats.morale + control + member.own()[Factor::MoraleFactor];
            scaled(rules.recovery + member.own()[Factor::Morale], share).max(0)
        };
        member.hull.sails(gained, cost, rules.least_organisation);
    }

    fn obeys(&mut self) {
        for side in 0..2 {
            if self.plan.sides[side].disengages.contains(&self.hours) {
                for member in &mut self.members[side] {
                    member.phase = match member.phase {
                        Phase::Waiting | Phase::Engaged => Phase::Escaping,
                        Phase::Arriving(_) => Phase::Escaped,
                        phase => phase,
                    };
                }
            }
            for at in 0..self.members[side].len() {
                let ordered = self.ship(side, at).ordered_out == Some(self.hours);
                if ordered && matches!(self.members[side][at].phase, Phase::Arriving(_) | Phase::Waiting | Phase::Engaged) {
                    self.members[side][at].phase = Phase::Escaping;
                }
            }
        }
    }

    fn passes(&mut self) {
        for side in 0..2 {
            for at in 0..self.members[side].len() {
                let ship = self.ship(side, at);
                if ship.role != Role::Convoy && matches!(self.members[side][at].phase, Phase::Arriving(_) | Phase::Waiting | Phase::Engaged | Phase::Escaping) {
                    let ordered_out = ship.ordered_out.is_some_and(|hour| hour <= self.hours);
                    self.sails(side, at, if ordered_out { ship.course.ordered_out } else { ship.course.fighting });
                    self.wears(side, at);
                }
            }
        }
        for arrival in 0..self.arrivals.len() {
            let Arrival { side, journey, .. } = self.arrivals[arrival];
            if journey == Journey::Seen {
                continue;
            }
            for place in 0..self.arrivals[arrival].ships.len() {
                let (at, _) = self.arrivals[arrival].ships[place];
                let ship = self.ship(side, at);
                if ship.role != Role::Convoy {
                    self.sails(side, at, if journey == Journey::Coming { ship.course.coming } else { ship.course.hunting });
                }
            }
        }
    }

    fn joins(&mut self) {
        for at in 0..self.arrivals.len() {
            if self.arrivals[at].hour != self.hours {
                continue;
            }
            let side = self.arrivals[at].side;
            let ships = std::mem::take(&mut self.arrivals[at].ships);
            if self.hours > 0 {
                let joining = ships.iter().filter(|&&(ship, _)| self.ship(side, ship).role != Role::Convoy).count();
                let joining = i64::try_from(joining).unwrap_or(0);
                let standing = &mut self.standing[side];
                standing.late_arrivals = (standing.late_arrivals + joining * self.rules.late_join_penalty)
                    .min(self.rules.most_late_join_penalty);
            }
            for (ship, wait) in ships {
                let member = &mut self.members[side][ship];
                member.phase = if member.hull.sunk() {
                    Phase::Sunk
                } else if wait > 0 {
                    Phase::Arriving(wait)
                } else {
                    Phase::Waiting
                };
            }
        }
    }

    pub fn command(&self, side: usize) -> Option<Command> {
        let at = self.commander[side]?;
        let admiral = &self.admirals[side][at];
        let bonuses = self.heeded(side, Some(at)).map(|_| (admiral.effect, admiral.gained));
        Some(Command { admiral: at, level: admiral.level, skills: admiral.skills, bonuses })
    }

    fn heeded(&self, side: usize, admiral: Option<usize>) -> Option<usize> {
        admiral.filter(|&at| self.admirals[side][at].rests <= self.searched + self.hours)
    }

    fn effect(&self, side: usize) -> Factors {
        self.heeded(side, self.commander[side]).map_or_else(Factors::default, |at| self.admirals[side][at].effect)
    }

    fn lead(&self, side: usize, at: usize, admiral: Option<usize>) -> Factors {
        let mut sum = Factors::default();
        if let Some(admiral) = self.heeded(side, admiral) {
            sum.add(&self.ship(side, at).leads[admiral].factors);
            sum.add(&self.admirals[side][admiral].gained);
        }
        sum
    }

    fn takes_command(&mut self, side: usize) {
        let ships = self.plan.sides[side].ships.iter().zip(&self.members[side]);
        let there = ships.filter(|(ship, member)| ship.role != Role::Convoy && !matches!(member.phase, Phase::Away | Phase::Sunk));
        let there: BTreeSet<(Option<usize>, usize)> = there.map(|(ship, _)| (ship.admiral, ship.squad)).collect();
        if there.is_empty() || there == self.forces[side] {
            return;
        }
        let led: BTreeSet<usize> = there.iter().filter_map(|&(admiral, _)| admiral).collect();
        self.forces[side] = there;
        let present = &mut self.present[side];
        let mut at = 0;
        while let Some(held) = present.get(at) {
            if led.contains(held) {
                at += 1;
            } else {
                present.swap_remove(at);
            }
        }
        for admiral in led {
            if !present.contains(&admiral) {
                present.push(admiral);
            }
        }
        let level = |at: usize| self.admirals[side][at].level;
        self.commander[side] = present.iter().copied().reduce(|best, next| if level(next) > level(best) { next } else { best });
    }

    pub fn darkness(&self) -> i64 {
        dark(&self.plan.darkness, self.start + self.hours)
    }

    pub fn balance(&self) -> i64 {
        standing::balance(self.rules, &self.standing[0].might, &self.standing[1].might)
    }

    pub fn clock(&self) -> u8 {
        u8::try_from((self.start + self.hours).rem_euclid(24)).unwrap_or(0)
    }

    pub fn ship(&self, side: usize, at: usize) -> &'a Ship {
        &self.plan.sides[side].ships[at]
    }

    fn candidate(&self, side: usize, at: usize) -> Option<Candidate> {
        let member = &self.members[side][at];
        let activity = member.phase.activity()?;
        Some(Candidate {
            role: self.ship(side, at).role,
            activity,
            strength_ratio: member.hull.strength_ratio(),
            hidden: member.revealed == Some(0),
        })
    }

    fn refresh(&mut self, side: usize, at: usize) {
        self.candidates[side][at] = self.candidate(side, at);
    }

    fn fleet_anti_air(&self, side: usize) -> i64 {
        let ships = self.plan.sides[side].ships.iter().zip(&self.members[side]);
        let guns = ships
            .filter(|(ship, member)| ship.role != Role::Convoy && (member.rescued || !matches!(member.phase, Phase::Sunk | Phase::Away)))
            .map(|(ship, member)| ship.anti_air(&member.stats, member.own()))
            .sum();
        scaled(guns, self.rules.fleet_anti_air)
    }

    pub fn firepower(&self, side: usize) -> Firepower {
        let scene = self.scene(side);
        let mut sum = Firepower { anti_air: scaled(self.fleet_anti_air(side), self.standing[side].position.value), ..Firepower::default() };
        let shooting = |member: &Member| matches!(member.phase, Phase::Engaged | Phase::Escaping);
        for (ship, member) in self.plan.sides[side].ships.iter().zip(&self.members[side]).filter(|(_, member)| shooting(member)) {
            let scene = self.led(side, ship, &scene);
            let attack = |weapon| ship.attack(self.rules, &member.stats, &member.now, weapon, &scene);
            sum.light_guns += attack(Weapon::LightGuns);
            sum.heavy_guns += attack(Weapon::HeavyGuns);
            sum.torpedoes += attack(Weapon::Torpedoes);
            sum.depth_charges += ship.depth_charges(self.rules, &member.stats, &member.now, &scene);
        }
        sum
    }

    fn scene(&self, side: usize) -> Scene {
        let force = &self.plan.sides[side];
        let pride = force.ships.iter().zip(&self.members[side]).any(|(ship, member)| ship.pride && member.phase.fighting());
        Scene {
            darkness: self.darkness(),
            admiral_attack: 0,
            pride_attack: if pride { self.effect(side)[Factor::PrideAttack] } else { 0 },
            pride_defence: if pride { self.effect(side)[Factor::PrideDefence] } else { 0 },
        }
    }

    fn led(&self, side: usize, ship: &Ship, scene: &Scene) -> Scene {
        let lead = self.heeded(side, self.commander[side]).and_then(|at| ship.leads.get(at));
        Scene { admiral_attack: lead.map_or(0, |lead| lead.attack + scaled(lead.night_attack, scene.darkness)), ..*scene }
    }

    fn survey(&mut self) {
        let darkness = self.darkness();
        let weather = self.plan.weather_change(self.hours);
        for side in 0..2 {
            self.supports(side);
            self.takes_command(side);
            for at in 0..self.members[side].len() {
                let ship = self.ship(side, at);
                let commander = self.commander[side];
                let battle = self.lead(side, at, commander);
                let own = (ship.role != Role::Convoy && ship.admiral != commander).then(|| self.lead(side, at, ship.admiral));
                let member = &mut self.members[side][at];
                member.serves(&battle, own.as_ref());
                if let Some(weather) = weather {
                    member.feels(weather, ship.exposure);
                }
                if ship.role != Role::Convoy {
                    member.feels(&self.plan.night, darkness);
                    member.hull.maximum_organisation = ship.maximum_organisation(&member.stats, member.own());
                    member.hull.organisation = member.hull.organisation.min(member.hull.maximum_organisation);
                }
            }
            let mut might = Might::default();
            let mut fleet = Fleet::default();
            for (at, ship) in self.plan.sides[side].ships.iter().enumerate() {
                let member = &self.members[side][at];
                if !member.phase.fighting() {
                    continue;
                }
                fleet.ships += 1;
                match ship.role {
                    Role::Capital => fleet.capitals += 1,
                    Role::Screen => fleet.screens += 1,
                    Role::Carrier => fleet.carriers += 1,
                    Role::Convoy => fleet.convoys += 1,
                    Role::Submarine => fleet.submarines += 1,
                    Role::Support => {}
                }
                if ship.role != Role::Convoy {
                    let planes = self.air.aboard(side, at, ship);
                    fleet.surface_detection += ship.surface_detection(&member.stats, member.own())
                        + scaled(planes, member.stats.carrier_surface_detection);
                }
                let rate = |weapon| {
                    let bonus = if ship.role == Role::Convoy { 0 } else { member.now[Factor::TorpedoCooldown] };
                    ratio(SCALE, gunnery::cooldown(self.rules, weapon, bonus))
                };
                might.ships += 1;
                might.screens += i64::from(ship.role == Role::Screen);
                might.submarines += i64::from(ship.role == Role::Submarine);
                might.light += scaled(rate(Weapon::LightGuns), member.stats.light_attack);
                might.heavy += scaled(rate(Weapon::HeavyGuns), member.stats.heavy_attack);
                might.depth_charges += scaled(rate(Weapon::LightGuns), member.stats.depth_charges);
                might.torpedoes += scaled(rate(Weapon::Torpedoes), member.stats.torpedo_attack);
                might.strength += member.hull.strength;
                might.full_strength += member.hull.maximum_strength;
                might.organisation += member.hull.organisation;
                might.full_organisation += member.hull.maximum_organisation;
            }
            let bonuses = self.sortie_bonuses(side);
            let (planes, fill) = self.air.presence(side, &self.members[side], &bonuses);
            fleet.carrier_planes = planes;
            fleet.carrier_fill = fill;
            let standing = &mut self.standing[side];
            standing.late_arrivals = (standing.late_arrivals - self.rules.late_join_decay).max(0);
            standing.might = might;
            standing.fleet = fleet;
        }
        let effects = [self.effect(0), self.effect(1)];
        for side in 0..2 {
            let enemy = 1 - side;
            let force = &self.plan.sides[side];
            let mut setting = force.country;
            setting.add(&force.setting);
            if let Some(weather) = weather {
                setting.add(weather);
            }
            let mut command = setting;
            command.add(&effects[side]);
            let position = standing::position(
                self.rules,
                &Situation {
                    own: &self.standing[side].fleet,
                    enemy: &self.standing[enemy].fleet,
                    command: &command,
                    setting: &setting,
                    enemy_leader: &effects[enemy],
                    defender: side != self.attacker,
                    hours: self.hours,
                    escort: self.escort[side],
                    late_arrivals: self.standing[side].late_arrivals,
                },
            );
            let cover = standing::cover(self.rules, &self.standing[side].fleet, &command, &force.country, position.value);
            let anti_air = scaled(self.fleet_anti_air(side), position.value);
            let standing = &mut self.standing[side];
            standing.position = position;
            standing.cover = cover;
            standing.anti_air = anti_air;
        }
        for side in 0..2 {
            for at in 0..self.members[side].len() {
                self.refresh(side, at);
            }
        }
    }

    pub(crate) fn value(&self, side: usize, at: usize, factor: Factor) -> i64 {
        let member = &self.members[side][at];
        let cover = self.standing[side].cover;
        let line = if member.phase.fighting() { self.ship(side, at).role.line() } else { None };
        let mut value = member.now[factor];
        if matches!(line, Some(Line::Battle | Line::Rear)) && cover.capitals > 0 {
            value += scaled(cover.capitals, self.plan.screening_bonus[factor]);
        }
        if line == Some(Line::Rear) && cover.combined() > 0 {
            value += scaled(self.plan.rear_screening_bonus[factor], cover.combined());
        }
        value
    }

    fn sighting(&self, side: usize, scene: &Scene) -> Sighting {
        let mut seen = Sighting { present: Present::default(), submarines: 0, hunters: 0, engaged: 0 };
        for (at, held) in self.candidates[side].iter().enumerate() {
            let Some(target) = held else { continue };
            let ship = self.ship(side, at);
            let hunter = ship.role != Role::Convoy && ship.depth_charges(self.rules, &self.members[side][at].stats, &self.members[side][at].now, scene) > 0;
            seen.hunters += u32::from(hunter);
            if target.hidden {
                continue;
            }
            seen.engaged += u32::from(target.activity != Activity::Escaping);
            match target.role {
                Role::Capital => seen.present.capitals += 1,
                Role::Screen => seen.present.screens += 1,
                Role::Carrier => seen.present.carriers += 1,
                Role::Convoy => seen.present.convoys += 1,
                Role::Support => seen.present.support += 1,
                Role::Submarine => seen.submarines += 1,
            }
        }
        seen
    }

    fn opens_fire(&self, side: usize, at: usize) -> bool {
        let rules = self.rules;
        if rules.all_open_fire < self.hours {
            return true;
        }
        let [ours, theirs] = [0, 1].map(|side: usize| {
            let mut counts = [0_u32; 2];
            for (ship, member) in self.plan.sides[side].ships.iter().zip(&self.members[side]) {
                if member.phase.fighting() && member.revealed != Some(0) {
                    match ship.role {
                        Role::Carrier | Role::Support => counts[0] += 1,
                        Role::Capital | Role::Submarine => counts[1] += 1,
                        Role::Screen | Role::Convoy => {}
                    }
                }
            }
            counts
        });
        let (mut capitals, mut all) = (rules.capitals_open_fire, rules.all_open_fire);
        if ours[0] + theirs[0] == 0 {
            all += rules.carriers_open_fire - rules.capitals_open_fire;
            capitals = rules.carriers_open_fire;
            if ours[1] + theirs[1] == 0 {
                all = rules.carriers_open_fire;
            }
        }
        let from = match self.ship(side, at).role {
            Role::Carrier | Role::Support => rules.carriers_open_fire,
            Role::Capital | Role::Submarine => capitals,
            Role::Screen | Role::Convoy => all,
        };
        self.hours > from
    }

    fn breaks_off(&mut self, side: usize, at: usize, enemy: &Sighting) -> bool {
        let ship = self.ship(side, at);
        let own_submarines = self.plan.sides[side]
            .ships
            .iter()
            .zip(&self.members[side])
            .filter(|(ship, member)| ship.role == Role::Submarine && !matches!(member.phase, Phase::Away | Phase::Sunk))
            .count();
        let convoy = ship.role == Role::Convoy;
        let submarine = ship.role == Role::Submarine;
        if submarine && ship.convoy_raider {
            let bearable = i64::from(enemy.hunters) * self.rules.submarine_escape_ratios[ship.risk.index()];
            if i64::try_from(own_submarines).unwrap_or(i64::MAX) <= rounded(bearable) {
                return true;
            }
        }
        let floor = if convoy {
            self.rules.retreat_strength[2]
        } else {
            retreat::strength_floor(self.rules, ship.risk, ship.role)
        };
        if self.members[side][at].hull.strength_ratio() < floor && self.decides(side, at) {
            return true;
        }
        if convoy {
            let escorted = self.plan.sides[side]
                .ships
                .iter()
                .zip(&self.members[side])
                .any(|(ship, member)| ship.role != Role::Convoy && matches!(member.phase, Phase::Waiting | Phase::Engaged));
            let armed = ship.stats.light_attack > 0 || ship.stats.heavy_attack > 0 || ship.stats.torpedo_attack > 0;
            return enemy.engaged > 0 && !(escorted && armed);
        }
        if ship.risk != Risk::DoNotEngage {
            if submarine && enemy.hunters == 0 {
                return false;
            }
            let bold = scaled(self.rules.risk_values[ship.risk.index()], self.rules.risk_in_battle);
            if ship.risk == Risk::AlwaysEngage || bold.saturating_mul(self.standing[side].odds) >= SCALE * SCALE {
                return false;
            }
        }
        self.decides(side, at)
    }

    fn decides(&mut self, side: usize, at: usize) -> bool {
        let convoy = self.ship(side, at).role == Role::Convoy;
        let withdrawal = Withdrawal {
            decision_bonus: if convoy { 0 } else { self.value(side, at, Factor::RetreatChance) },
            later_decision_bonus: if convoy { 0 } else { self.value(side, at, Factor::LaterRetreatChance) },
            enemy_factor: self.commander[1 - side].map_or(0, |at| self.admirals[1 - side][at].effect[Factor::EnemyRetreatChance]),
        };
        retreat::decides(self.rules, withdrawal, self.hours, &mut self.dice)
    }

    pub(crate) fn escape_speed(&self, side: usize, at: usize) -> i64 {
        self.escapes(side, at).total
    }

    pub(crate) fn escapes(&self, side: usize, at: usize) -> Escape {
        let (rules, ship, member) = (self.rules, self.ship(side, at), &self.members[side][at]);
        let lasted = ratio(scaled(i64::from(self.hours) * SCALE, rules.escape_per_day), 24 * SCALE);
        let (base, duration) = (rules.base_escape_speed, lasted.min(rules.escape_from_duration));
        let mut speed = base + duration;
        let knots = if ship.role == Role::Convoy {
            speed += self.value(side, at, Factor::ConvoyRetreatSpeed);
            ship.stats.speed
        } else {
            if ship.role == Role::Submarine {
                speed += self.value(side, at, Factor::SubmarineRetreatSpeed);
            } else {
                speed += self.value(side, at, Factor::RetreatSpeed);
                if rules.initial_hours < self.hours {
                    speed += self.value(side, at, Factor::LaterRetreatSpeed);
                }
            }
            ship.speed(rules, &member.stats, member.own())
        };
        let ship_speed = scaled(knots, rules.speed_to_escape) / 100;
        let unseen = match member.revealed {
            Some(0) => rules.escape_hidden_submarine,
            Some(_) => rules.escape_submarine,
            None => 0,
        };
        Escape { base, duration, ship_speed, unseen, total: (speed + ship_speed + unseen).max(0) }
    }

    fn sink(&mut self, side: usize, at: usize, cause: Cause, by: Option<usize>) {
        let member = &mut self.members[side][at];
        member.phase = Phase::Sunk;
        member.sunk_by = Some((cause, by));
        member.sunk_hour = Some(self.hours);
        self.rescues(side, at);
    }

    fn rescues(&mut self, side: usize, at: usize) {
        let (ship, rules) = (self.ship(side, at), &self.rules.sailing);
        if ship.role == Role::Convoy {
            return;
        }
        let control = if self.plan.sides[side].controls_region { rules.control_rescue } else { 0 };
        let chance = self.members[side][at].aid[Factor::Rescue] + ship.rescue_chance + control;
        if chance > 0 && self.dice.roll() < scaled(chance, ship.rescue_factor + SCALE) {
            let member = &mut self.members[side][at];
            member.rescued = true;
            member.hull.strength = scaled(member.hull.maximum_strength, rules.rescued_strength);
        }
    }

    fn against(&self, side: usize, at: usize, foe: usize) -> Against {
        self.plan.sides[side].rivalries.of(self.ship(side, at).country, self.ship(1 - side, foe).country)
    }

    pub(crate) fn wound(&mut self, side: usize, at: usize, by: (Cause, Option<usize>), hit: &gunnery::Hit) {
        let ship = self.ship(side, at);
        let (cause, shooter) = by;
        let member = &mut self.members[side][at];
        member.received[cause as usize] += hit.lost;
        member.criticals += u32::from(hit.critical);
        if let Some(part) = hit.part {
            if let Some(harm) = ship.part_factors.get(part) {
                member.breaks(harm);
            }
            member.stats = ship.condition(&member.hull.parts);
            member.hull.rebuilt(member.stats.of(Stat::Strength), member.stats.reliability, ship.maximum_organisation(&member.stats, member.own()));
        }
        let sunk = member.hull.sunk();
        if let Some(shooter) = shooter {
            self.members[1 - side][shooter].dealt[cause as usize] += hit.lost;
        }
        if sunk {
            self.sink(side, at, cause, shooter);
        }
        self.refresh(side, at);
    }

    fn fires(&mut self, side: usize, at: usize, enemy: &Sighting, scene: &Scene) {
        let ship = self.ship(side, at);
        let scene = &self.led(side, ship, scene);
        let foe = 1 - side;
        for weapon in Weapon::ALL {
            let (stats, now) = (self.members[side][at].stats, self.members[side][at].now);
            let attack = ship.attack(self.rules, &stats, &now, weapon, scene);
            let depth = if ship.role == Role::Convoy { 0 } else { ship.depth_charges(self.rules, &stats, &now, scene) };
            if attack < 1 && !(weapon == Weapon::LightGuns && depth > 0) {
                continue;
            }
            let hurried = if ship.role == Role::Convoy { 0 } else { now[Factor::TorpedoCooldown] };
            let cooldown = gunnery::cooldown(self.rules, weapon, hurried);
            if !gunnery::reload(&mut self.members[side][at].charge[weapon.index()], cooldown) {
                continue;
            }
            let aim = Aim {
                weapon,
                shooter: ship.role,
                cautious: match ship.risk {
                    Risk::DoNotEngage | Risk::Low => Caution::PrefersRear,
                    Risk::Medium => Caution::PrefersBattleLine,
                    Risk::High | Risk::AlwaysEngage => Caution::TakesAnything,
                },
                anti_submarine_attack: depth,
                torpedo_screen_penetration: self.value(side, at, Factor::TorpedoPenetration),
            };
            let cover = self.standing[foe].cover;
            let screening = Screening { capitals: cover.capitals, rear: cover.rear };
            let mut options = std::mem::take(&mut self.options);
            let target = targeting::choose(&aim, &enemy.present, screening, &self.candidates[foe], &mut options, &mut self.dice);
            self.options = options;
            let Some(target) = target else { continue };
            self.members[side][at].fired_at_convoy = Some(self.ship(foe, target).role == Role::Convoy);
            self.volley(side, at, target, weapon, (attack, depth, cooldown));
            self.gives_itself_away(side, at);
        }
    }

    fn volley(&mut self, side: usize, at: usize, target: usize, weapon: Weapon, (attack, depth, cooldown): (i64, i64, i64)) {
        let (ship, foe) = (self.ship(side, at), 1 - side);
        let victim = self.ship(foe, target);
        let member = &self.members[side][at];
        let (piercing, built_in, trained) = match weapon {
            Weapon::HeavyGuns => (member.stats.heavy_piercing, member.stats.heavy_hit_chance, Factor::HeavyHitChance),
            Weapon::LightGuns => (member.stats.light_piercing, member.stats.light_hit_chance, Factor::LightHitChance),
            Weapon::Torpedoes => (0, member.stats.torpedo_hit_chance, Factor::TorpedoHitChance),
        };
        let against = self.against(side, at, target);
        let ships = ship.role != Role::Convoy && victim.role != Role::Convoy;
        let between = |bonus: i64| if ships { bonus } else { 0 };
        let shooter = Shooter {
            weapon,
            attack,
            piercing,
            anti_submarine_attack: depth,
            rivalry: against.attack(ship.role),
            hit_chance_bonus: self.value(side, at, Factor::HitChance) + between(against.hit_chance) + built_in + self.value(side, at, trained),
            damage_bonus: self.value(side, at, Factor::Damage),
            critical_bonus: self.value(side, at, Factor::CriticalChance) + between(against.critical_chance),
            organisation_ratio: ratio(member.hull.organisation, member.hull.maximum_organisation),
            crew_ratio: (ship.role != Role::Convoy && member.hull.full_crew > 0)
                .then(|| ratio(i64::from(member.hull.crew) * SCALE, i64::from(member.hull.full_crew) * SCALE).clamp(0, SCALE)),
            positioning: self.standing[side].position.value,
            cooldown,
        };
        let held = &self.members[foe][target];
        let scene = self.scene(foe);
        let defence = Defence {
            role: victim.role,
            profile: victim.profile(self.rules, &held.stats, held.own()),
            armour: scaled(victim.armour(&held.stats, held.own(), &scene), self.against(foe, target, at).armour(victim.role)),
            damage_resistance: self.value(foe, target, Factor::Defence),
            critical_vulnerability: self.value(foe, target, Factor::CriticalReceived),
            torpedo_critical_vulnerability: self.value(foe, target, Factor::TorpedoCriticalReceived) + held.stats.torpedo_critical,
            torpedo_damage_reduction: self.value(foe, target, Factor::TorpedoReduction) + held.stats.torpedo_reduction,
        };
        let Some(shot) = gunnery::shot(self.rules, &shooter, &defence, held.hull.reliability) else {
            return;
        };
        let mut charge = self.members[side][at].charge[weapon.index()];
        let hits = gunnery::fire(self.rules, &shot, &mut charge, &mut self.members[foe][target].hull, &mut self.dice);
        self.members[side][at].charge[weapon.index()] = charge;
        let cause = match (weapon, victim.role) {
            (Weapon::LightGuns, Role::Submarine) => Cause::DepthCharges,
            (Weapon::LightGuns, _) => Cause::LightGuns,
            (Weapon::HeavyGuns, _) => Cause::HeavyGuns,
            (Weapon::Torpedoes, _) => Cause::Torpedoes,
        };
        for hit in &hits {
            self.wound(foe, target, (cause, Some(at)), hit);
        }
    }

    fn search(&self, side: usize, at: usize) -> Search {
        Search {
            enemy_detection: self.standing[1 - side].search,
            visibility: self.ship(side, at).visibility(&self.members[side][at].stats, self.members[side][at].own()),
            positioning: self.standing[side].position.value,
        }
    }

    fn gives_itself_away(&mut self, side: usize, at: usize) {
        if self.members[side][at].revealed.is_some() {
            let bonus = self.value(side, at, Factor::TorpedoReveal);
            if self.search(side, at).betrayed_by_torpedoes(self.rules, bonus, &mut self.dice) {
                self.members[side][at].revealed = Some(self.rules.hide_hours);
                self.refresh(side, at);
            }
        }
    }

    fn hides(&mut self, side: usize, at: usize) {
        let Some(hours) = self.members[side][at].revealed else { return };
        if !self.members[side][at].phase.fighting() {
            return;
        }
        let mut hours = (hours - 1).max(0);
        if hours == 0 && self.search(side, at).spotted(self.rules, &mut self.dice) {
            hours = self.rules.hide_hours;
        }
        self.members[side][at].revealed = Some(hours);
        self.refresh(side, at);
    }

    fn learns(&mut self) {
        let crowd = [0, 1].map(|side: usize| self.members[side].iter().filter(|member| member.phase != Phase::Away).count());
        for side in 0..2 {
            let mut lessons = vec![Lessons::default(); self.admirals[side].len()];
            for at in 0..self.members[side].len() {
                let (role, admiral) = (self.ship(side, at).role, self.ship(side, at).admiral);
                let phase = self.members[side][at].phase;
                if let Some(admiral) = admiral {
                    lessons[admiral].fighting += i64::from(!matches!(phase, Phase::Away | Phase::Sunk));
                    lessons[admiral].lost += i64::from(phase == Phase::Sunk);
                }
                if role == Role::Convoy || !phase.fighting() {
                    continue;
                }
                let sorties = self.air.sorties(side, at);
                let member = &mut self.members[side][at];
                let gained = match member.fired_at_convoy.take() {
                    Some(convoy) => experience::fired(self.rules, (crowd[side], crowd[1 - side]), convoy, &member.base),
                    None => experience::flown(self.rules, sorties, &member.base),
                };
                if let Some(admiral) = admiral {
                    lessons[admiral].from_ships += gained.admiral;
                }
                member.hull.experience = (member.hull.experience + gained.crew).min(self.rules.learning.most);
                let level = experience::reached(self.rules, member.hull.experience);
                if level != member.level {
                    let bonus = |level| experience::bonus(self.rules, &self.plan.crews, level, role);
                    member.base.add_scaled(&bonus(member.level), -SCALE);
                    member.base.add(&bonus(level));
                    member.level = level;
                }
            }
            for &admiral in &self.present[side] {
                self.admirals[side][admiral].learns(self.rules, lessons[admiral], &self.plan.sides[side].country, &mut self.dice);
            }
        }
    }

    fn wears(&mut self, side: usize, at: usize) {
        let member = &mut self.members[side][at];
        let attrition = member.own()[Factor::Attrition];
        if attrition <= 0 {
            return;
        }
        let rules = &self.rules.attrition;
        let attrition = scaled(attrition, rules.moving);
        let hull = &mut member.hull;
        hull.organisation = (hull.organisation - scaled(scaled(attrition, rules.organisation), hull.maximum_organisation)).max(0);
        if self.dice.roll() < scaled(attrition, rules.strength_chance) {
            hull.strength = (hull.strength - scaled(scaled(attrition, rules.strength), hull.maximum_strength)).max(1);
        }
    }

    fn acts(&mut self, side: usize, at: usize, enemy: &Sighting, scene: &Scene) {
        self.hides(side, at);
        let convoy = self.ship(side, at).role == Role::Convoy;
        match self.members[side][at].phase {
            Phase::Waiting => {
                if self.opens_fire(side, at) {
                    self.members[side][at].phase = if convoy { Phase::Escaping } else { Phase::Engaged };
                }
            }
            Phase::Engaged => {
                self.members[side][at].escape = 0;
                if self.hours >= self.rules.shortest_battle && self.breaks_off(side, at, enemy) {
                    self.members[side][at].phase = Phase::Escaping;
                } else if self.ship(side, at).offensive {
                    self.fires(side, at, enemy, scene);
                }
            }
            Phase::Escaping => {
                if self.opens_fire(side, at) {
                    self.fires(side, at, enemy, scene);
                }
                let gained = ratio(self.escape_speed(side, at), 24 * SCALE);
                let member = &mut self.members[side][at];
                member.escape += gained;
                if member.escape >= SCALE {
                    member.phase = Phase::Escaped;
                }
            }
            Phase::Arriving(hours) => {
                let member = &mut self.members[side][at];
                member.phase = match hours {
                    _ if self.plan.sides[side].ships[at].risk == Risk::DoNotEngage && !convoy => Phase::Escaped,
                    2.. => Phase::Arriving(hours - 1),
                    _ => Phase::Waiting,
                };
            }
            Phase::Away | Phase::Escaped | Phase::Sunk => return,
        }
        self.refresh(side, at);
    }

    fn round(&mut self, side: usize) {
        let foe = 1 - side;
        let enemy_scene = self.scene(foe);
        let scene = self.scene(side);
        let enemy = self.sighting(foe, &enemy_scene);
        self.standing[side].odds = standing::odds(self.rules, &self.standing[side].might, &self.standing[foe].might);
        let (mut total, mut searchers) = (0, 0_i64);
        for (at, (ship, member)) in self.plan.sides[side].ships.iter().zip(&self.members[side]).enumerate() {
            if member.phase.fighting() && ship.role != Role::Convoy {
                let planes = self.air.aboard(side, at, ship);
                let found = ship.submarine_detection(&member.stats, member.own())
                    + scaled(planes, member.stats.carrier_submarine_detection);
                if found > 0 {
                    total += found;
                    searchers += 1;
                }
            }
        }
        let average = if searchers > 0 { ratio(total, searchers * SCALE) } else { 0 };
        let average =
            if self.rules.submarine_search_factor > 0 { scaled(self.rules.submarine_search_factor, average) } else { average };
        let bonuses = self.sortie_bonuses(side);
        self.standing[side].search = average + self.air.submarine_search(side, &self.members[side], &bonuses);
        for at in 0..self.members[side].len() {
            self.acts(side, at, &enemy, &scene);
        }
        if self.hours == 0 && side != self.attacker {
            let only_submarines = self.plan.sides[side]
                .ships
                .iter()
                .zip(&self.members[side])
                .filter(|(ship, member)| member.phase.fighting() && ship.role != Role::Convoy)
                .all(|(ship, _)| ship.role == Role::Submarine);
            if only_submarines {
                for at in 0..self.members[side].len() {
                    if self.members[side][at].revealed.is_some() {
                        self.members[side][at].revealed = Some(self.rules.revealed_hours);
                        self.refresh(side, at);
                    }
                }
            }
        }
        if self.strikes(side) {
            return;
        }
        self.gives_up_on_submarines(side, &scene);
    }

    fn gives_up_on_submarines(&mut self, side: usize, scene: &Scene) {
        let can_hunt = self.plan.sides[side].ships.iter().zip(&self.members[side]).any(|(ship, member)| {
            !matches!(member.phase, Phase::Sunk | Phase::Away) && ship.depth_charges(self.rules, &member.stats, &member.now, scene) > 0
        });
        let foe = 1 - side;
        let hunted = || self.plan.sides[foe].ships.iter().zip(&self.members[foe]).filter(|(_, member)| member.phase.fighting());
        if can_hunt || hunted().next().is_none() || hunted().any(|(ship, _)| ship.role != Role::Submarine) {
            return;
        }
        let engaged = |member: &Member| matches!(member.phase, Phase::Waiting | Phase::Engaged) && member.revealed != Some(0);
        if !self.members[foe].iter().any(engaged) && self.members[side].iter().any(engaged) {
            return;
        }
        for at in 0..self.members[side].len() {
            if !matches!(self.members[side][at].phase, Phase::Away | Phase::Escaping | Phase::Escaped | Phase::Sunk) {
                self.members[side][at].phase = Phase::Escaping;
                self.refresh(side, at);
            }
        }
    }

    fn stands(&self, side: usize) -> bool {
        self.members[side].iter().any(|member| {
            member.hull.strength > 0
                && (member.phase.fighting()
                    || (matches!(member.phase, Phase::Arriving(_)) && self.hours < self.rules.shortest_wait))
        })
    }

    pub fn hour(&mut self) -> bool {
        if self.hours > 0 {
            self.joins();
        }
        self.obeys();
        self.air.tick(self.hours, self.darkness(), self.plan.weather_change(self.hours));
        self.survey();
        self.round(self.attacker);
        self.round(1 - self.attacker);
        self.learns();
        self.passes();
        self.hours += 1;
        let over = self.hours >= LONGEST_BATTLE || !(self.stands(0) && self.stands(1));
        if over {
            for side in 0..2 {
                self.founders(side);
            }
        }
        !over
    }

    fn founders(&mut self, side: usize) {
        let afloat: Vec<usize> = (0..self.members[side].len())
            .filter(|&at| self.ship(side, at).role == Role::Convoy && !matches!(self.members[side][at].phase, Phase::Away | Phase::Sunk | Phase::Escaped))
            .collect();
        let count = i64::try_from(afloat.len()).unwrap_or(i64::MAX);
        let held: i64 = afloat.iter().map(|&at| self.members[side][at].hull.strength_ratio()).sum();
        if count == 0 {
            return;
        }
        let harmed = SCALE - ratio(held, count * SCALE);
        if harmed <= 0 {
            return;
        }
        let chance = scaled(harmed, self.rules.convoy_spillover);
        if self.dice.roll() < chance {
            let mut losses = (chance / SCALE).max(1);
            for at in afloat.into_iter().rev() {
                if self.members[side][at].hull.strength_ratio() < SCALE {
                    self.sink(side, at, Cause::Damage, None);
                    losses -= 1;
                    if losses < 1 {
                        return;
                    }
                }
            }
        }
    }

    pub(crate) const fn rules(&self) -> &'a Rules {
        self.rules
    }

    pub(crate) const fn plan(&self) -> &'a Plan {
        self.plan
    }

    pub(crate) const fn dice(&mut self) -> &mut Dice {
        &mut self.dice
    }

    pub(crate) fn valued(&self, side: usize, at: usize, factor: Factor) -> i64 {
        self.value(side, at, factor)
    }
}
