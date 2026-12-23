use crate::air::{Air, Log, Squadron, Wings};
use crate::battle::{Battle, Cause, Escape, Firepower, Member, Phase, Standing};
use crate::dice::Dice;
use crate::encounter::{Contact, Hunt};
use crate::operation::{Opening, Operation};
use crate::rules::Rules;
use crate::ship::Ship;
use crate::targeting::Role;
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fate {
    pub phase: Phase,
    pub strength: i64,
    pub organisation: i64,
    pub dealt: [i64; 6],
    pub received: [i64; 6],
    pub criticals: u32,
    pub sunk_by: Option<(Cause, Option<usize>)>,
    pub sunk_hour: Option<i32>,
    pub rescued: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub seed: u32,
    pub contact: Contact,
    pub fought: bool,
    pub hours: i32,
    pub winner: Option<usize>,
    pub fates: [Vec<Fate>; 2],
    pub lost_cost: [i64; 2],
    pub lost_planes: [i32; 2],
    pub least_cover: [i64; 2],
    pub first_position: [i64; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sight {
    pub phase: Phase,
    pub strength: i64,
    pub maximum_strength: i64,
    pub organisation: i64,
    pub maximum_organisation: i64,
    pub escape: i64,
    pub escapes: Escape,
    pub hidden: bool,
    pub criticals: u32,
    pub dealt: [i64; 6],
    pub received: [i64; 6],
    pub shot_down: Vec<(usize, i32)>,
    pub sunk_by: Option<(Cause, Option<usize>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub hour: i32,
    pub clock: u8,
    pub darkness: i64,
    pub balance: i64,
    pub standing: [Standing; 2],
    pub ships: [Vec<Sight>; 2],
    pub squadrons: [Vec<Squadron>; 2],
    pub logs: [Vec<Log>; 2],
    pub rooms: [(i64, i64); 2],
    pub skills: [[usize; 4]; 2],
    pub commanders: [Option<usize>; 2],
    pub firepower: [Firepower; 2],
}

fn frame(battle: &Battle<'_>) -> Frame {
    Frame {
        hour: battle.hours,
        clock: battle.clock(),
        darkness: battle.darkness(),
        balance: battle.balance(),
        standing: battle.standing.clone(),
        ships: [0, 1].map(|side: usize| {
            battle.members[side]
                .iter()
                .enumerate()
                .map(|(at, member)| Sight {
                    phase: member.phase,
                    strength: member.hull.strength,
                    maximum_strength: member.hull.maximum_strength,
                    organisation: member.hull.organisation,
                    maximum_organisation: member.hull.maximum_organisation,
                    escape: member.escape,
                    escapes: if member.phase == Phase::Escaping { battle.escapes(side, at) } else { Escape::default() },
                    hidden: member.revealed == Some(0),
                    criticals: member.criticals,
                    dealt: member.dealt,
                    received: member.received,
                    shot_down: member.shot_down.clone(),
                    sunk_by: member.sunk_by,
                })
                .collect()
        }),
        squadrons: [0, 1].map(|side: usize| battle.squadrons(side)),
        logs: battle.air.logs.clone(),
        rooms: [0, 1].map(|side: usize| battle.room(side)),
        skills: [0, 1].map(|side: usize| battle.skills(side)),
        commanders: battle.commander,
        firepower: [0, 1].map(|side: usize| battle.firepower(side)),
    }
}

fn strike_period(rules: &Rules) -> i32 {
    (rules.air_delay * 2).max(1)
}

fn phase_of(rules: &Rules, seed: u32) -> i32 {
    let period = strike_period(rules);
    i32::try_from(seed.wrapping_mul(0x9e37_79b9) >> 16).unwrap_or(0).rem_euclid(period)
}

fn finish(battle: &Battle<'_>, contact: Contact, seed: u32, least_cover: [i64; 2], first_position: [i64; 2]) -> Outcome {
    let lost = |member: &Member| member.phase == Phase::Sunk && !member.rescued;
    let sunk = [0, 1].map(|side: usize| battle.members[side].iter().filter(|member| lost(member)).count());
    let cost = |side: usize| -> i64 {
        let ships = battle.members[side].iter().enumerate().filter(|(_, member)| lost(member));
        ships.map(|(at, _)| battle.ship(side, at).stats.cost).sum()
    };
    Outcome {
        seed,
        contact,
        fought: true,
        hours: battle.hours,
        winner: match sunk[0].cmp(&sunk[1]) {
            std::cmp::Ordering::Less => Some(0),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(1),
        },
        fates: [0, 1].map(|side: usize| {
            battle.members[side]
                .iter()
                .map(|member| Fate {
                    phase: if member.rescued { Phase::Escaped } else { member.phase },
                    strength: member.hull.strength,
                    organisation: member.hull.organisation,
                    dealt: member.dealt,
                    received: member.received,
                    criticals: member.criticals,
                    sunk_by: member.sunk_by,
                    sunk_hour: member.sunk_hour,
                    rescued: member.rescued,
                })
                .collect()
        }),
        lost_cost: [cost(0), cost(1)],
        lost_planes: battle.air.lost,
        least_cover,
        first_position,
    }
}

fn unmet(seed: u32, contact: Contact) -> Outcome {
    Outcome {
        seed,
        contact,
        fought: false,
        hours: 0,
        winner: None,
        fates: [Vec::new(), Vec::new()],
        lost_cost: [0; 2],
        lost_planes: [0; 2],
        least_cover: [SCALE; 2],
        first_position: [0; 2],
    }
}

pub struct Trial<'a> {
    pub rules: &'a Rules,
    pub operation: &'a Operation,
    pub wings: &'a Wings,
    hunt: Hunt<'a>,
}

impl<'a> Trial<'a> {
    pub fn new(rules: &'a Rules, operation: &'a Operation, wings: &'a Wings) -> Self {
        let limit = match operation.opening {
            Opening::InBattle(_) => 0,
            Opening::Hunting(hours) => hours,
        };
        Self { rules, operation, wings, hunt: operation.hunt(limit) }
    }

    fn play(&self, seed: u32, mut seen: impl FnMut(&Battle<'_>)) -> Outcome {
        let mut dice = Dice::new(seed);
        let (contact, muster) = self.operation.muster(self.rules, &self.hunt, &mut dice);
        let Some(muster) = muster else { return unmet(seed, contact) };
        let start = contact.engagement.as_ref().map_or(0, |met| met.hours);
        let phase = self.operation.plan.first_strike.map_or_else(|| phase_of(self.rules, seed), |first| (start - first).rem_euclid(strike_period(self.rules)));
        let air = Air::new(self.rules, self.wings, phase, muster.attacker);
        let mut battle = Battle::new(self.rules, &self.operation.plan, muster, air, dice, start);
        let first_position = [0, 1].map(|side: usize| battle.standing[side].position.value);
        let mut least_cover = [0, 1].map(|side: usize| battle.standing[side].cover.capitals);
        seen(&battle);
        loop {
            let more = battle.hour();
            for (least, standing) in least_cover.iter_mut().zip(&battle.standing) {
                if standing.fleet.capitals + standing.fleet.carriers + standing.fleet.convoys > 0 {
                    *least = (*least).min(standing.cover.capitals);
                }
            }
            seen(&battle);
            if !more {
                return finish(&battle, contact, seed, least_cover, first_position);
            }
        }
    }

    pub fn fight(&self, seed: u32) -> Outcome {
        self.play(seed, |_| {})
    }

    pub fn watch(&self, seed: u32) -> (Outcome, Vec<Frame>) {
        let mut frames = Vec::new();
        let outcome = self.play(seed, |battle| frames.push(frame(battle)));
        (outcome, frames)
    }
}

pub fn cost(ships: &[Ship]) -> i64 {
    ships.iter().filter(|ship| ship.role != Role::Convoy).map(|ship| ship.stats.cost).sum()
}
