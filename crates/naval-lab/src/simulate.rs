use crate::Lab;
use content_reader_key_names::unit_leader::sub_units;
use content_reader_layers::ResolvedLayers;
use game_base::fixed5::SCALE;
use game_naval::battle::{Cause as Killer, Phase};
use game_naval::encounter::{self, Choice, Mission, Prey};
use game_naval::factors::Factors;
use game_naval::operation::Opening;
use game_naval::outcome::{Frame, Outcome, Trial};
use game_naval::ship::Stat;
use game_naval::targeting::Role as Station;
use naval_loadout::assemble::{Assembled, Class, Source, assemble};
use naval_setup::catalogue::Role;
use naval_setup::report::{
    Aloft as Flown, Cause, ClassReport, Firepower, Flying, Hour, Kite, Meeting, Reason, Report, Roll, Setting, SideHour, SideReport, Sighting, Sinking, Standing, StatLine, Term,
    Token, Vessel, Watch, WingReport,
};
use naval_setup::setup::{AirGroup, Nation, Setup};
use naval_loadout::content::Content;
use naval_loadout::design::convoy;
use rayon::prelude::*;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const FIRST_ROUND: u32 = 256;
pub const MOST_BATTLES: u32 = 4_096;
const STEADY: f64 = 0.02;

pub(crate) fn plain(value: i64) -> f64 {
    value as f64 / SCALE as f64
}

fn fixed(value: f64) -> i64 {
    (value * SCALE as f64).round() as i64
}

pub(crate) const fn role(station: Station) -> Role {
    match station {
        Station::Carrier => Role::Carrier,
        Station::Capital => Role::Capital,
        Station::Screen => Role::Screen,
        Station::Submarine => Role::Submarine,
        Station::Support => Role::Support,
        Station::Convoy => Role::Convoy,
    }
}

const fn cause(killer: Killer) -> Cause {
    match killer {
        Killer::HeavyGuns => Cause::HeavyGuns,
        Killer::LightGuns => Cause::LightGuns,
        Killer::Torpedoes => Cause::Torpedoes,
        Killer::DepthCharges => Cause::DepthCharges,
        Killer::Aircraft => Cause::Aircraft,
        Killer::Damage => Cause::Damage,
    }
}

#[derive(Clone, Copy, Debug)]
struct Fought {
    seed: u32,
    lost: [i64; 2],
    winner: Option<usize>,
}

#[derive(Clone, Debug, Default)]
struct ClassTally {
    sunk: u64,
    dealt: [i64; 6],
    received: [i64; 6],
}

#[derive(Clone, Debug, Default)]
struct SideTally {
    classes: Vec<ClassTally>,
    sunk: u64,
    convoys: u64,
    capitals: u64,
    escaped: u64,
    present: u64,
    planes: i64,
    dealt: [i64; 6],
    least_screening: i64,
    positioning: i64,
    attacked: u32,
    declined: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Tally {
    pub(crate) battles: u32,
    fought: Vec<Fought>,
    hours: i64,
    met_after: i64,
    wins: [u32; 2],
    draws: u32,
    sides: [SideTally; 2],
}

fn add(held: &mut [i64; 6], more: &[i64; 6]) {
    for (held, more) in held.iter_mut().zip(more) {
        *held += more;
    }
}

pub(crate) struct Prepared {
    pub(crate) assembled: Assembled,
    owners: [Vec<Option<usize>>; 2],
    aloft: [Aloft; 2],
    convoy: [String; 2],
    rolls: [Roll; 2],
    gaps: Vec<String>,
}

fn wing_icons(content: &Content, nation: &Nation, group: &AirGroup) -> Vec<String> {
    let database = &content.equipment;
    let Some(plane) = group.equipment.as_deref().and_then(|name| database.named(name)) else { return Vec::new() };
    let frame = plane.archetype.and_then(|at| database.equipment.get(at)).unwrap_or(plane);
    let [frame, sprite] = [&frame.name, &plane.sprite].map(|name| String::from_utf8_lossy(name));
    [format!("{}_{frame}", nation.tag), frame.into_owned(), sprite.into_owned()].map(|name| format!("GFX_navalcombat_air_icon_{name}")).to_vec()
}

const PLANES: u64 = 0x1_0036_fc00;

const WEAPONS: [Killer; 5] = [Killer::LightGuns, Killer::HeavyGuns, Killer::Torpedoes, Killer::DepthCharges, Killer::Aircraft];

fn wing_units(content: &Content, layers: &ResolvedLayers) -> io::Result<BTreeMap<(String, bool), String>> {
    let (units, equipment) = (sub_units(layers)?, &content.equipment);
    let mut found = BTreeMap::new();
    for unit in units.in_content_order() {
        let Some(required) = units.air_wing(unit).ok().and_then(|wing| wing.first_requirement.as_ref()) else { continue };
        let Some(held) = equipment.named(required) else { continue };
        let frame = held.archetype.and_then(|at| equipment.equipment.get(at)).unwrap_or(held);
        let key = (String::from_utf8_lossy(&frame.name).to_ascii_lowercase(), held.carrier_capable);
        found.entry(key).or_insert_with(|| String::from_utf8_lossy(unit).into_owned());
    }
    Ok(found)
}

fn rolls(content: &Content, layers: &ResolvedLayers, setup: &Setup, held: &Prepared) -> io::Result<[Roll; 2]> {
    let Prepared { assembled, aloft, convoy, .. } = held;
    let units = wing_units(content, layers)?;
    Ok([0, 1].map(|side: usize| {
        let nations = &setup.sides[side].nations;
        let ships = assembled.operation.plan.sides[side].ships.iter().zip(&assembled.berths[side]).map(|(ship, berth)| {
            let berth = berth.as_ref();
            let class = berth.and_then(|berth| assembled.classes[side].iter().position(|class| class.nation == berth.nation && class.design == berth.design));
            Vessel {
                name: berth.map_or_else(String::new, |_| ship.name.clone()),
                hull: berth.map_or_else(|| convoy[1].clone(), |berth| nations[berth.nation].designs[berth.design].hull.clone()),
                unit: class.map_or_else(|| "convoy".to_owned(), |class| assembled.classes[side][class].unit.clone()),
                nation: ship.country as usize,
                force: berth.map(|berth| berth.force),
                class,
            }
        });
        let squadrons = assembled.wings.sides[side].iter().zip(&aloft[side].lines).map(|(wing, &line)| {
            let nation = wing.country as usize;
            let plane = nations[nation].planes[wing.design as usize].equipment.as_deref().and_then(|name| content.equipment.named(name));
            let frame = plane.map(|plane| plane.archetype.and_then(|at| content.equipment.equipment.get(at)).unwrap_or(plane));
            let unit = frame.and_then(|frame| {
                let name = String::from_utf8_lossy(&frame.name).to_ascii_lowercase();
                [true, false].iter().find_map(|&carried| units.get(&(name.clone(), carried)))
            });
            Kite {
                line,
                name: wing.name.clone(),
                unit: unit.cloned().unwrap_or_default(),
                nation,
                category: plane.map_or(0, |plane| content.equipment.category(plane) & PLANES),
                from: wing.base,
                carried: wing.carrier.is_some(),
                fighter: wing.fighter,
                planes: wing.planes,
            }
        });
        Roll { ships: ships.collect(), squadrons: squadrons.collect(), flights: assembled.wings.flights(side) }
    }))
}

#[derive(Default)]
pub(crate) struct Aloft {
    wings: Vec<WingReport>,
    lines: Vec<usize>,
}

fn aloft(content: &Content, setup: &Setup, assembled: &Assembled) -> [Aloft; 2] {
    [0, 1].map(|side: usize| {
        let mut out = Aloft::default();
        let mut kinds: Vec<(usize, &str)> = Vec::new();
        let wings = &assembled.wings.sides[side];
        let mut leads: Vec<usize> = (0..wings.len()).collect();
        for flight in assembled.wings.flights(side) {
            for &wing in &flight {
                leads[wing] = flight[0];
            }
        }
        for wing in leads.into_iter().map(|lead| &wings[lead]) {
            let (owner, at) = (wing.country as usize, wing.design as usize);
            let nation = &setup.sides[side].nations[owner];
            let group = &nation.planes[at];
            let kind = (owner, group.equipment.as_deref().unwrap_or(&group.name));
            let line = kinds.iter().position(|held| *held == kind).unwrap_or_else(|| {
                kinds.push(kind);
                out.wings.push(WingReport { name: group.name.clone(), nation: owner, icons: wing_icons(content, nation, group) });
                kinds.len() - 1
            });
            out.lines.push(line);
        }
        let mut order: Vec<usize> = (0..kinds.len()).collect();
        order.sort_by_key(|&at| Reverse(content.equipment.get(kinds[at].1)));
        out.wings = order.iter().map(|&at| out.wings[at].clone()).collect();
        for line in &mut out.lines {
            *line = order.iter().position(|at| at == line).unwrap_or(*line);
        }
        out
    })
}

impl Prepared {
    pub(crate) fn new(assembled: Assembled, aloft: [Aloft; 2], convoy: [String; 2]) -> Self {
        let owners = [0, 1].map(|side: usize| {
            assembled.berths[side]
                .iter()
                .map(|berth| {
                    let berth = berth.as_ref()?;
                    assembled.classes[side].iter().position(|class| class.nation == berth.nation && class.design == berth.design)
                })
                .collect()
        });
        Self { assembled, owners, aloft, convoy, rolls: Default::default(), gaps: Vec::new() }
    }

    fn trial(&self) -> Trial<'_> {
        Trial::new(&self.assembled.rules, &self.assembled.operation, &self.assembled.wings)
    }

    fn empty(&self) -> Tally {
        let mut tally = Tally::default();
        for (side, held) in tally.sides.iter_mut().enumerate() {
            held.classes = vec![ClassTally::default(); self.assembled.classes[side].len()];
        }
        tally
    }

    fn count(&self, tally: &mut Tally, outcome: &Outcome) {
        tally.battles += 1;
        for sighting in &outcome.contact.sightings {
            if sighting.choice == Choice::Runs {
                tally.sides[sighting.side].declined += 1;
                break;
            }
        }
        if !outcome.fought {
            tally.draws += 1;
            return;
        }
        if let Some(met) = &outcome.contact.engagement {
            tally.met_after += i64::from(met.hours);
            tally.sides[met.attacker].attacked += 1;
        }
        tally.hours += i64::from(outcome.hours);
        tally.fought.push(Fought { seed: outcome.seed, lost: outcome.lost_cost, winner: outcome.winner });
        match outcome.winner {
            Some(side) => tally.wins[side] += 1,
            None => tally.draws += 1,
        }
        for (side, fates) in outcome.fates.iter().enumerate() {
            for fate in fates {
                add(&mut tally.sides[1 - side].dealt, &fate.received);
            }
        }
        for (side, held) in tally.sides.iter_mut().enumerate() {
            held.planes += i64::from(outcome.lost_planes[side]);
            held.least_screening += outcome.least_cover[side];
            held.positioning += outcome.first_position[side];
            let ships = &self.assembled.operation.plan.sides[side].ships;
            for ((fate, ship), owner) in outcome.fates[side].iter().zip(ships).zip(&self.owners[side]) {
                let sunk = fate.phase == Phase::Sunk;
                if ship.role == Station::Convoy {
                    held.convoys += u64::from(sunk);
                } else {
                    held.sunk += u64::from(sunk);
                    held.capitals += u64::from(sunk && matches!(ship.role, Station::Capital | Station::Carrier));
                    held.escaped += u64::from(fate.phase == Phase::Escaped);
                    held.present += u64::from(fate.phase != Phase::Away);
                }
                if let Some(class) = owner.and_then(|at| held.classes.get_mut(at)) {
                    class.sunk += u64::from(sunk);
                    add(&mut class.dealt, &fate.dealt);
                    add(&mut class.received, &fate.received);
                }
            }
        }
    }

    pub(crate) fn run(&self, seeds: std::ops::Range<u32>, stop: &AtomicBool) -> Tally {
        let trial = self.trial();
        seeds
            .into_par_iter()
            .with_min_len(4)
            .fold(
                || self.empty(),
                |mut tally, seed| {
                    if !stop.load(Ordering::Relaxed) {
                        self.count(&mut tally, &trial.fight(seed));
                    }
                    tally
                },
            )
            .reduce(|| self.empty(), Tally::merge)
    }

    fn typical(&self, tally: &Tally) -> Option<u32> {
        let count = tally.fought.len().max(1) as f64;
        let mean = [0, 1].map(|side: usize| tally.fought.iter().map(|held| plain(held.lost[side])).sum::<f64>() / count);
        let usual = match (tally.wins[0], tally.wins[1], tally.draws) {
            (own, enemy, draws) if own >= enemy && own >= draws => Some(0),
            (_, enemy, draws) if enemy >= draws => Some(1),
            _ => None,
        };
        let distance = |held: &Fought| {
            let off: f64 = (0..2).map(|side| (plain(held.lost[side]) - mean[side]).abs() / (mean[side] + 1.0)).sum();
            if held.winner == usual { off } else { off + 1.0 }
        };
        tally.fought.iter().min_by(|a, b| distance(a).total_cmp(&distance(b)).then(a.seed.cmp(&b.seed))).map(|held| held.seed)
    }
}

impl Tally {
    pub(crate) fn merge(mut self, more: Self) -> Self {
        self.battles += more.battles;
        self.fought.extend(more.fought);
        self.hours += more.hours;
        self.met_after += more.met_after;
        self.draws += more.draws;
        for (held, more) in self.wins.iter_mut().zip(more.wins) {
            *held += more;
        }
        for (held, more) in self.sides.iter_mut().zip(more.sides) {
            held.sunk += more.sunk;
            held.convoys += more.convoys;
            held.capitals += more.capitals;
            held.escaped += more.escaped;
            held.present += more.present;
            held.planes += more.planes;
            held.least_screening += more.least_screening;
            held.positioning += more.positioning;
            held.attacked += more.attacked;
            held.declined += more.declined;
            add(&mut held.dealt, &more.dealt);
            for (held, more) in held.classes.iter_mut().zip(more.classes) {
                held.sunk += more.sunk;
                add(&mut held.dealt, &more.dealt);
                add(&mut held.received, &more.received);
            }
        }
        self
    }

    fn each(&self, total: f64) -> f64 {
        total / f64::from(self.battles.max(1))
    }

    fn margin(&self) -> f64 {
        let count = f64::from(self.battles.max(1));
        let share = f64::from(self.wins[0]) / count;
        1.96 * (share * (1.0 - share) / count).sqrt()
    }

    pub(crate) fn win(&self, side: usize) -> f64 {
        self.each(f64::from(self.wins[side]))
    }

    pub(crate) fn lost(&self, side: usize) -> f64 {
        self.each(self.fought.iter().map(|held| plain(held.lost[side])).sum())
    }

    pub(crate) fn capitals(&self, side: usize) -> f64 {
        self.each(self.sides[side].capitals as f64)
    }

    pub(crate) fn convoys(&self, side: usize) -> f64 {
        self.each(self.sides[side].convoys as f64)
    }
}

fn terms<'a>(total: &Factors, sources: impl IntoIterator<Item = &'a Source>, edited: &dyn Fn(&str) -> bool) -> Vec<Term> {
    let mut terms: BTreeMap<&'static str, Term> = BTreeMap::new();
    let blank = |name: &str| Term { key: name.to_owned(), value: 0, sources: Vec::new(), edited: edited(name) };
    for source in sources {
        for (factor, value) in source.factors.iter() {
            let term = terms.entry(factor.name()).or_insert_with(|| blank(factor.name()));
            term.sources.push((source.origin, source.key.clone(), value));
        }
    }
    for (factor, value) in total.iter() {
        terms.entry(factor.name()).or_insert_with(|| blank(factor.name())).value = value;
    }
    terms.into_values().collect()
}

fn command_terms<'a>(sources: impl Iterator<Item = &'a Source> + Clone) -> Vec<Term> {
    let mut total = Factors::default();
    for source in sources.clone() {
        total.add(&source.factors);
    }
    terms(&total, sources, &|_| false)
}

fn stat_lines(class: &Class) -> Vec<StatLine> {
    Stat::ALL
        .into_iter()
        .map(|(stat, name)| StatLine {
            key: name.to_owned(),
            value: class.stats.of(stat),
            designed: class.designed.of(stat),
            edited: class.edited.contains(name),
        })
        .collect()
}

const fn standing(phase: Phase) -> Option<Standing> {
    match phase {
        Phase::Away => None,
        Phase::Arriving(_) => Some(Standing::Arriving),
        Phase::Waiting => Some(Standing::Waiting),
        Phase::Engaged => Some(Standing::Engaged),
        Phase::Escaping => Some(Standing::Escaping),
        Phase::Escaped => Some(Standing::Escaped),
        Phase::Sunk => Some(Standing::Sunk),
    }
}

fn percentile(sorted: &[f64], share: f64) -> f64 {
    let at = (sorted.len().saturating_sub(1) as f64 * share).round() as usize;
    sorted.get(at).copied().unwrap_or(0.0)
}

impl Prepared {
    fn hour(&self, frame: &Frame) -> Hour {
        let sides = [0, 1].map(|side: usize| {
            let at = &frame.standing[side];
            let ships = &self.assembled.operation.plan.sides[side].ships;
            let mut tokens: Vec<(Token, i64, i64)> = Vec::new();
            for (index, ((sight, ship), &class)) in frame.ships[side].iter().zip(ships).zip(&self.owners[side]).enumerate() {
                let Some(standing) = standing(sight.phase) else { continue };
                let full = (sight.maximum_strength.max(100), sight.maximum_organisation);
                let damaged = standing != Standing::Sunk && sight.strength < full.0;
                let found = tokens.iter_mut().find(|(token, _, _)| {
                    let country = token.ships.first().map(|&at| ships[at].country);
                    token.class == class && country == Some(ship.country) && token.standing == standing && token.hidden == sight.hidden && token.damaged == damaged
                });
                let slot = match found {
                    Some(slot) => slot,
                    None => {
                        let token = Token { class, count: 0, standing, hidden: sight.hidden, damaged, pride: false, strength: 0.0, organisation: 0.0, escape: 0.0, ships: Vec::new() };
                        tokens.push((token, 0, 0));
                        tokens.last_mut().unwrap_or_else(|| unreachable!("a token was just added"))
                    }
                };
                slot.0.count += 1;
                slot.0.ships.push(index);
                slot.0.pride |= ship.pride;
                slot.0.escape += plain(sight.escape);
                slot.0.strength += sight.strength as f64;
                slot.0.organisation += sight.organisation as f64;
                slot.1 += full.0;
                slot.2 += full.1;
            }
            let tokens = tokens
                .into_iter()
                .map(|(token, strength, organisation)| Token {
                    strength: token.strength / strength.max(1) as f64,
                    organisation: token.organisation / organisation.max(1) as f64,
                    escape: token.escape / f64::from(token.count.max(1)),
                    ..token
                })
                .collect();
            SideHour {
                positioning: plain(at.position.value),
                screening: plain(at.cover.capitals),
                rear_screening: plain(at.cover.rear),
                firepower: Firepower {
                    light_guns: plain(frame.firepower[side].light_guns),
                    heavy_guns: plain(frame.firepower[side].heavy_guns),
                    torpedoes: plain(frame.firepower[side].torpedoes),
                    depth_charges: plain(frame.firepower[side].depth_charges),
                    anti_air: plain(frame.firepower[side].anti_air),
                },
                planes: self.flying(side, frame),
                crowded: frame.rooms[side].0 < SCALE,
                watch: Arc::new(self.watch(side, frame)),
                skills: frame.commands[side].as_ref().map_or([0; 4], |held| held.skills.map(|skill| i32::try_from(skill).unwrap_or(0))),
                tokens,
            }
        });
        Hour { hour: frame.hour, clock: frame.clock, night: frame.darkness > SCALE / 2, balance: plain(frame.balance), sides }
    }

    fn watch(&self, side: usize, frame: &Frame) -> Watch {
        let (at, foe) = (&frame.standing[side], 1 - side);
        let share = |held: i64, full: i64| if full > 0 { held * SCALE / full } else { SCALE };
        let plan = &self.assembled.operation.plan.sides;
        let ships = frame.ships[side].iter().map(|sight| Sighting {
            standing: standing(sight.phase),
            hidden: sight.hidden,
            strength: share(sight.strength, sight.maximum_strength.max(100)),
            organisation: share(sight.organisation, sight.maximum_organisation),
            arrives: if let Phase::Arriving(hours) = sight.phase { hours } else { 0 },
            escape: sight.escape,
            escapes: [sight.escapes.base, sight.escapes.duration, sight.escapes.ship_speed, sight.escapes.unseen, sight.escapes.total],
            criticals: sight.criticals,
            received: WEAPONS.map(|weapon| sight.received[weapon as usize]),
            sunk_by: sight.sunk_by.and_then(|(_, by)| by),
            shot_down: sight.shot_down.clone(),
        });
        let mut history = [[0; 6]; 6];
        let mut by_unit: Vec<(String, i64)> = Vec::new();
        for ((sight, ship), vessel) in frame.ships[side].iter().zip(&plan[side].ships).zip(&self.rolls[side].ships) {
            let row = match ship.role {
                Station::Screen => 0,
                Station::Capital | Station::Support => 1,
                Station::Carrier => 2,
                Station::Convoy => 3,
                Station::Submarine => 4,
            };
            let mut dealt = 0;
            for (lane, weapon) in WEAPONS.into_iter().enumerate().take(4) {
                history[row][lane] += sight.dealt[weapon as usize];
                dealt += sight.dealt[weapon as usize];
            }
            if dealt > 0 {
                match by_unit.iter_mut().find(|(unit, _)| *unit == vessel.unit) {
                    Some((_, sum)) => *sum += dealt,
                    None => by_unit.push((vessel.unit.clone(), dealt)),
                }
            }
        }
        history[5][4] = frame.ships[foe].iter().map(|sight| sight.received[Killer::Aircraft as usize]).sum();
        let logs = frame.squadrons[side].iter().zip(&frame.logs[side]);
        let enemies = frame.ships[foe].iter();
        let command = frame.commands[side].as_ref();
        let bonuses = command.and_then(|held| Some((held.admiral, held.bonuses?)));
        let listed = |factors: &Factors| factors.iter().map(|(factor, value)| (factor.name(), value)).collect::<Vec<_>>();
        let lead = |class: usize| {
            let (admiral, (_, gained)) = bonuses?;
            let ship = self.owners[side].iter().position(|owner| *owner == Some(class))?;
            let mut factors = plan[side].ships[ship].leads.get(admiral)?.factors;
            factors.add(&gained);
            Some(listed(&factors))
        };
        Watch {
            commander: command.map(|held| held.admiral),
            level: command.map_or(0, |held| held.level),
            command: bonuses.map_or_else(Vec::new, |(_, (effect, _))| listed(&effect)),
            leads: (0..self.assembled.classes[side].len()).map(|class| lead(class).unwrap_or_default()).collect(),
            ships: ships.collect(),
            wings: logs
                .map(|(squadron, log)| Flown {
                    aloft: squadron.aloft,
                    joined: squadron.joined,
                    now: squadron.planes,
                    lost: log.lost,
                    kills: log.kills.clone(),
                    hits: log.hits.iter().map(|&(target, lost, last)| (target, share(lost, frame.ships[foe][target].maximum_strength.max(100)), last)).collect(),
                    sortie: {
                        let held = squadron.sortie;
                        [held.base, held.bonus, held.fighter_bonus, held.crowding, held.weather, held.night, held.organisation, held.flown]
                    },
                })
                .collect(),
            history,
            by_unit,
            enemy_health: enemies.filter(|sight| sight.phase != Phase::Away).map(|sight| sight.maximum_strength).sum(),
            census: [at.fleet.screens, at.fleet.capitals, at.fleet.carriers, at.fleet.convoys, at.fleet.submarines],
            cover: [at.cover.capitals, at.cover.rear],
            position: {
                let held = at.position;
                [held.value, held.base, held.command, held.initial_defence, held.escort, held.detection, held.larger_fleet, held.carrier_air, held.late_arrivals]
            },
            room: [frame.rooms[side].0, frame.rooms[side].1],
            darkness: frame.darkness,
            settled: self.assembled.rules.initial_hours < frame.hour,
        }
    }

    fn flying(&self, side: usize, frame: &Frame) -> Vec<Flying> {
        let held = &self.aloft[side];
        let mut out = vec![Flying::default(); held.wings.len()];
        for ((wing, &line), squadron) in self.assembled.wings.sides[side].iter().zip(&held.lines).zip(&frame.squadrons[side]) {
            if squadron.aloft {
                let [now, full] = [squadron.planes, wing.planes].map(|planes| u32::try_from(planes).unwrap_or(0));
                let line = &mut out[line];
                line.now += now;
                line.full += full;
                line.grounded |= squadron.grounded;
            }
        }
        out
    }

    fn sinkings(&self, outcome: &Outcome) -> Vec<Sinking> {
        let mut sinkings = Vec::new();
        for side in 0..2 {
            let ships = &self.assembled.operation.plan.sides;
            for (at, fate) in outcome.fates[side].iter().enumerate() {
                let (Some(hour), Some((killer, by))) = (fate.sunk_hour, fate.sunk_by) else { continue };
                sinkings.push(Sinking {
                    hour,
                    side: u8::from(side == 1),
                    ship: ships[side].ships[at].name.clone(),
                    class: self.owners[side][at],
                    cause: cause(killer),
                    by: by.and_then(|at| ships[1 - side].ships.get(at)).map(|ship| ship.name.clone()),
                    rescued: fate.rescued,
                });
            }
        }
        sinkings.sort_by_key(|sinking| sinking.hour);
        sinkings
    }

    fn side(&self, setup: &Setup, tally: &Tally, side: usize, frames: &[Frame]) -> SideReport {
        let held = &tally.sides[side];
        let fought = tally.fought.len().max(1) as f64;
        let classes = self.assembled.classes[side]
            .iter()
            .zip(&held.classes)
            .enumerate()
            .map(|(at, (class, counted))| ClassReport {
                nation: class.nation,
                design: class.design,
                name: setup.sides[side].nations[class.nation].designs[class.design].name.clone(),
                sprite: class.sprite.clone(),
                rank: class.rank,
                role: role(class.role),
                count: u32::try_from(self.owners[side].iter().filter(|owner| **owner == Some(at)).count()).unwrap_or(0),
                cost: plain(class.stats.cost),
                mean_sunk: tally.each(counted.sunk as f64),
                dealt: counted.dealt.map(|value| tally.each(plain(value))),
                received: counted.received.map(|value| tally.each(plain(value))),
                stats: stat_lines(class),
                terms: terms(&class.factors, &class.sources, &|name| class.edited.contains(name)),
            })
            .collect();
        let mut losses: Vec<f64> = tally.fought.iter().map(|held| plain(held.lost[side])).collect();
        losses.sort_by(f64::total_cmp);
        let positioning = frames.first().map_or_else(Vec::new, |frame| {
            let at = &frame.standing[side].position;
            [
                ("base", at.base),
                ("command", at.command),
                ("initial_defence", at.initial_defence),
                ("escort", at.escort),
                ("detection", at.detection),
                ("larger_fleet", -at.larger_fleet),
                ("carrier_air", -at.carrier_air),
                ("late_arrivals", -at.late_arrivals),
            ]
            .into_iter()
            .filter(|&(_, value)| value != 0)
            .map(|(name, value)| (name.to_owned(), plain(value)))
            .collect()
        });
        let leaders = &self.assembled.leaders[side];
        let leader = match frames.iter().find_map(|frame| frame.commands[side].as_ref()) {
            Some(held) => leaders.get(held.admiral).filter(|_| held.bonuses.is_some()),
            None => leaders.first().filter(|_| frames.is_empty()),
        };
        SideReport {
            cost: plain(game_naval::outcome::cost(&self.assembled.operation.plan.sides[side].ships)),
            mean_lost: tally.lost(side),
            lost_range: [percentile(&losses, 0.1), percentile(&losses, 0.9)],
            mean_planes_lost: tally.each(held.planes as f64),
            mean_sunk: tally.each(held.sunk as f64),
            mean_convoys_sunk: tally.each(held.convoys as f64),
            classes,
            dealt: held.dealt.map(|value| tally.each(plain(value))),
            command: command_terms(leader.into_iter().flatten().chain(&self.assembled.command[side])),
            positioning,
            least_screening: plain(held.least_screening) / fought,
            first_positioning: plain(held.positioning) / fought,
            wings: self.aloft[side].wings.clone(),
            convoy: self.convoy[0].clone(),
            roll: self.rolls[side].clone(),
        }
    }

    fn reasons(&self, tally: &Tally, sides: &[SideReport; 2]) -> Vec<Reason> {
        let mut reasons = Vec::new();
        let share = |value: f64| fixed(value);
        for (counted, who) in tally.sides.iter().zip(0..) {
            if counted.declined > 0 {
                reasons.push(Reason::Declined { side: who, share: share(tally.each(f64::from(counted.declined))) });
            }
        }
        if tally.fought.is_empty() {
            return reasons;
        }
        for side in 0..2_usize {
            let who = u8::from(side == 1);
            let (own, enemy) = (&sides[side], &sides[1 - side]);
            let dealt: f64 = own.dealt.iter().sum();
            if let Some((at, most)) = own.dealt.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))
                && dealt > 0.0
            {
                reasons.push(Reason::MainWeapon { side: who, cause: Cause::ALL[at], share: share(most / dealt) });
            }
            let torpedoed = |class: &ClassReport| Cause::ALL.iter().zip(class.received).any(|(cause, received)| *cause == Cause::Torpedoes && received > 0.0);
            let reached = own.classes.iter().any(|class| matches!(class.role, Role::Capital | Role::Carrier) && torpedoed(class));
            if reached && own.least_screening < 0.99 {
                reasons.push(Reason::ThinScreens { side: who, least: share(own.least_screening) });
            }
            let stat = |class: &ClassReport, name: &str| class.stats.iter().find(|line| line.key == name).map_or(0, |line| line.value);
            let gunner = own
                .classes
                .iter()
                .filter(|class| class.role == Role::Capital && stat(class, "hg_attack") > 0)
                .max_by_key(|class| i64::from(class.count) * stat(class, "hg_attack"));
            let target = enemy
                .classes
                .iter()
                .filter(|class| class.role == Role::Capital)
                .max_by(|a, b| (f64::from(a.count) * a.cost).total_cmp(&(f64::from(b.count) * b.cost)));
            if let (Some(gunner), Some(target)) = (gunner, target) {
                let (piercing, armour) = (stat(gunner, "hg_armor_piercing"), stat(target, "armor_value"));
                if piercing < armour {
                    reasons.push(Reason::CannotPierce { side: who, piercing, armour });
                }
            }
            let worst = own.classes.iter().enumerate().max_by(|a, b| (a.1.mean_sunk * a.1.cost).total_cmp(&(b.1.mean_sunk * b.1.cost)));
            if let Some((class, held)) = worst.filter(|(_, held)| held.mean_sunk >= 0.5) {
                reasons.push(Reason::HeaviestLoss { side: who, class, sunk: share(held.mean_sunk), of: held.count });
            }
            if own.mean_planes_lost >= 1.0 {
                reasons.push(Reason::PlanesLost { side: who, planes: share(own.mean_planes_lost) });
            }
            let counted = &tally.sides[side];
            if counted.present > 0 && counted.escaped * 4 > counted.present {
                reasons.push(Reason::GotAway { side: who, share: share(counted.escaped as f64 / counted.present as f64) });
            }
        }
        let positions = [sides[0].first_positioning, sides[1].first_positioning];
        if (positions[0] - positions[1]).abs() >= 0.05 {
            let better = usize::from(positions[1] > positions[0]);
            let gap = |name: &str| {
                let value = |side: usize| sides[side].positioning.iter().find(|(held, _)| held == name).map_or(0.0, |(_, value)| *value);
                value(better) - value(1 - better)
            };
            let part = sides.iter().flat_map(|side| &side.positioning).map(|(name, _)| name).max_by(|a, b| gap(a).total_cmp(&gap(b)));
            reasons.push(Reason::Positioning {
                better: u8::from(better == 1),
                share: positions.map(share),
                part: part.cloned().unwrap_or_default(),
            });
        }
        reasons
    }

    fn spotting(&self, side: usize) -> Vec<(String, f64)> {
        let rules = &self.assembled.rules;
        let hunt = self.assembled.operation.hunt(0);
        let (own, enemy, region) = (&hunt.sides[side], &hunt.sides[1 - side], &hunt.region);
        let prey = || enemy.forces.iter().filter(|force| force.at_sea()).map(Prey::TaskForce);
        let raided = || enemy.convoys.iter().map(Prey::Convoys);
        let best = own
            .forces
            .iter()
            .filter(|force| !force.ships.is_empty())
            .flat_map(|force| {
                let targets: Vec<Prey<'_>> = match force.mission {
                    Mission::Patrol => prey().collect(),
                    Mission::ConvoyRaiding => raided().collect(),
                    _ => Vec::new(),
                };
                targets.into_iter().map(move |target| encounter::spotting(rules, region, own, force, target, 0))
            })
            .max_by_key(|found| found.hourly.total);
        let Some(found) = best else { return Vec::new() };
        let base = &found.base;
        [
            ("base", base.base),
            ("control", base.control),
            ("ships", base.ships),
            ("air", base.air),
            ("radar", base.radar),
            ("decryption", base.decryption),
            ("total", base.total),
            ("hourly", found.hourly.total),
        ]
        .into_iter()
        .filter(|&(name, value)| value != 0 || matches!(name, "total" | "hourly"))
        .map(|(name, value)| (name.to_owned(), plain(value) / 100.0))
        .collect()
    }

    pub(crate) fn report(&self, setup: &Setup, tally: &Tally, finished: bool) -> Report {
        let seen = self.typical(tally).map(|seed| self.trial().watch(seed));
        let frames = seen.as_ref().map_or(&[][..], |(_, frames)| frames.as_slice());
        let sides = [0, 1].map(|side: usize| self.side(setup, tally, side, frames));
        let hunting = matches!(self.assembled.operation.opening, Opening::Hunting(_));
        let fought = tally.fought.len() as f64;
        let meeting = hunting.then(|| Meeting {
            met: tally.each(fought),
            mean_hours: tally.met_after as f64 / fought.max(1.0),
            attacked: [0, 1].map(|side: usize| f64::from(tally.sides[side].attacked) / fought.max(1.0)),
            declined: [0, 1].map(|side: usize| tally.each(f64::from(tally.sides[side].declined))),
            spotting: [0, 1].map(|side: usize| self.spotting(side)),
        });
        Report {
            battles: tally.battles,
            wins: [tally.win(0), tally.win(1)],
            draws: tally.each(f64::from(tally.draws)),
            margin: tally.margin(),
            mean_hours: tally.hours as f64 / fought.max(1.0),
            meeting,
            losses: tally.fought.iter().map(|held| held.lost.map(|value| plain(value) as f32)).collect(),
            reasons: self.reasons(tally, &sides),
            sides,
            hours: seen.as_ref().map_or_else(Vec::new, |(_, frames)| frames.iter().map(|frame| self.hour(frame)).collect()),
            sinkings: seen.as_ref().map_or_else(Vec::new, |(outcome, _)| self.sinkings(outcome)),
            settings: self
                .assembled
                .settings
                .iter()
                .map(|(section, key, values)| Setting { section: section.clone(), key: key.clone(), values: values.clone() })
                .collect(),
            problems: self
                .assembled
                .problems
                .iter()
                .chain(&self.gaps)
                .cloned()
                .chain(self.assembled.unknown.iter().map(|key| format!("{key} is not in your game or mods, so it changes nothing here")))
                .collect(),
            finished,
        }
    }
}

impl Lab {
    pub(crate) fn prepare(&self, setup: &Setup) -> io::Result<Prepared> {
        self.reading(|| {
            let assembled = assemble(&self.content, setup)?;
            let aloft = aloft(&self.content, setup, &assembled);
            let hull = convoy(&self.content).map_err(io::Error::other)?;
            let convoy = [hull.map(|hull| &hull.sprite), hull.map(|hull| &hull.name)].map(|held| held.map(|held| String::from_utf8_lossy(held).into_owned()).unwrap_or_default());
            Ok(Prepared::new(assembled, aloft, convoy))
        })
    }

    pub fn simulate(&self, setup: &Setup, most: u32, stop: &AtomicBool, mut shown: impl FnMut(Report)) -> io::Result<()> {
        let most = most.max(1);
        let mut prepared = self.prepare(setup)?;
        prepared.rolls = self.reading(|| rolls(&self.content, &self.layers, setup, &prepared))?;
        prepared.gaps = setup.sides.iter().flat_map(|side| &side.gaps).cloned().collect();
        let mut tally = prepared.empty();
        let mut next = FIRST_ROUND.min(most);
        loop {
            let from = tally.battles;
            tally = tally.merge(self.working(|| prepared.run(from..next, stop)));
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let finished = tally.battles >= most || (tally.battles >= 1_000 && tally.margin() <= STEADY);
            shown(prepared.report(setup, &tally, finished));
            if finished {
                return Ok(());
            }
            next = (next * 4).min(most);
        }
    }
}
