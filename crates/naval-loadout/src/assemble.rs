use crate::content::{Content, aimed, gathered};
use crate::design::{compose, convoy, crew, helped, offensive, ship_stats, unit, variant_stats, support_need};
use crate::planes::raised;
use crate::spirits::{Held, target};
use crate::units::{StatList, UnitType, stats_in};
use content_reader_key_names::unit_leader::Component;
use content_reader_parser::parser::Item;
use content_reader_parser::tokens::Token;
use content_reader_script::equipment_stats::{category_mask, stat_index};
use content_reader_script::modifiers::{EquipmentBonus, Modifiers};
use content_reader_script::terrain::TerrainCategory;
use game_base::fixed5::SCALE;
use game_naval::air::{Ace, Endurance, Interception, Resilience, Wing, Wings};
use game_naval::battle::{Force, Plan, Support};
use game_naval::command::{Admiral, attended};
use game_naval::damage::Part;
use game_naval::encounter::{self, AirMission, Convoys, Hangar, Posture, Region, SpottingPlanes};
use game_naval::experience::{self, Crews};
use game_naval::factors::{Factor, Factors};
use game_naval::operation::{self, Guidance, Merchants, Operation, Station, Waters};
use game_naval::retreat::Risk;
use game_naval::rivalry::{Against, Rivalries};
use game_naval::rules::{Kind, Rules, authored};
use game_naval::ship::{Course, Lead, Ship, Stat, Stats};
use game_naval::targeting::Role;
use naval_setup::report::Origin;
use naval_setup::setup::{
    self, AirGroup, Attacker, Boldness, Cargo, Commander, Conditions, Design, Doctrine, Edit, Group, Harm, Mission, Nation, Reach, RepairPriority, Setup, Side, TaskForce, Weather,
};
use replay_data::day_night::{self, HourOperands, ProvinceClock};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::Range;
use std::sync::Arc;

const ADMIRAL: i32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub origin: Origin,
    pub key: String,
    pub factors: Factors,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bonuses {
    pub sources: Vec<Source>,
    pub units: Vec<(Origin, String, BTreeMap<String, StatList>)>,
    pub unknown: BTreeSet<String>,
    pub equipment: Vec<EquipmentBonus>,
    pub others: BTreeMap<String, i64>,
    pub rivals: Vec<(String, Against)>,
}

impl Bonuses {
    fn add(&mut self, origin: Origin, key: &str, modifiers: &Modifiers) {
        self.add_others(modifiers);
        self.add_factors(origin, key, gathered(modifiers));
    }

    fn add_others(&mut self, modifiers: &Modifiers) {
        for held in modifiers.values.iter().filter(|held| Factors::named(&held.name).is_none()) {
            self.add_other(&held.name, held.value);
        }
        modifiers.children.iter().for_each(|child| self.add_others(child));
    }

    fn add_other(&mut self, name: &str, value: i64) {
        *self.others.entry(name.to_ascii_lowercase()).or_default() += value;
    }

    fn strength(&self, name: &str) -> i64 {
        self.others.get(name).copied().unwrap_or(0) + SCALE
    }

    fn add_factors(&mut self, origin: Origin, key: &str, factors: Factors) {
        if factors != Factors::default() {
            self.sources.push(Source { origin, key: key.to_owned(), factors });
        }
    }

    fn add_units(&mut self, origin: Origin, key: &str, blocks: &[Item]) {
        let mut held = BTreeMap::new();
        for block in blocks {
            if let (Some(name), Some(items)) = (block.keyword(), block.value.items())
                && let Ok(stats) = stats_in(items)
                && !stats.is_empty()
            {
                held.insert(String::from_utf8_lossy(&name.folded()).into_owned(), stats);
            }
        }
        if !held.is_empty() {
            self.units.push((origin, key.to_owned(), held));
        }
    }

    fn add_doctrine(&mut self, content: &Content, doctrine: &Doctrine) {
        let doctrines = &content.doctrines.tactic_sources;
        let grand = doctrine.grand.as_ref().and_then(|name| Some((name, doctrines.grand.get(&token(name))?)));
        self.unknown.extend(doctrine.grand.iter().filter(|_| grand.is_none()).cloned());
        if let Some((name, grand)) = grand {
            self.add(Origin::GrandDoctrine, name, &grand.benefits.modifiers);
            self.add_units(Origin::GrandDoctrine, name, &grand.benefits.units);
            self.equipment.extend(grand.benefits.equipment.iter().cloned());
        }
        for (track, chosen) in &doctrine.tracks {
            let Some(sub) = doctrines.sub.get(&token(&chosen.subdoctrine)) else {
                self.unknown.insert(chosen.subdoctrine.clone());
                continue;
            };
            let name = &chosen.subdoctrine;
            self.add(Origin::Subdoctrine, name, &sub.benefits.modifiers);
            self.add_units(Origin::Subdoctrine, name, &sub.benefits.units);
            self.equipment.extend(sub.benefits.equipment.iter().cloned());
            for reward in sub.rewards.iter().take(usize::from(chosen.rewards)) {
                let key = String::from_utf8_lossy(&reward.token).into_owned();
                self.add(Origin::Subdoctrine, &key, &reward.benefits.modifiers);
                self.add_units(Origin::Subdoctrine, &key, &reward.benefits.units);
                self.equipment.extend(reward.benefits.equipment.iter().cloned());
            }
            if usize::from(chosen.rewards) >= sub.rewards.len()
                && let Some((name, grand)) = grand
            {
                let track = token(track);
                if let Some((_, milestone)) =
                    grand.tracks.iter().position(|held| *held == track).and_then(|at| grand.milestone_benefits.get(at))
                {
                    self.add(Origin::GrandDoctrine, name, &milestone.modifiers);
                    self.add_units(Origin::GrandDoctrine, name, &milestone.units);
                    self.equipment.extend(milestone.equipment.iter().cloned());
                }
            }
        }
    }

    fn aims(&mut self, held: &Held<'_>) {
        self.equipment.extend(held.equipment.iter().copied().cloned());
        self.rivals.extend(held.targeted.iter().map(|targeted| (target(targeted), aimed(&targeted.modifiers))));
    }

    fn against(&self, nation: &Nation, rivals: &[Nation]) -> Vec<Against> {
        let mut out = vec![Against::default(); rivals.len()];
        for (held, against) in &self.rivals {
            let meant = nation.targets.get(held).unwrap_or(held);
            let at = if meant.contains('.') { Some(0) } else { rivals.iter().position(|rival| rival.tag.eq_ignore_ascii_case(meant)) };
            if let Some(sum) = at.and_then(|at| out.get_mut(at)) {
                sum.add(against);
            }
        }
        out
    }

    pub fn total(&self) -> Factors {
        let mut sum = Factors::default();
        for source in &self.sources {
            sum.add(&source.factors);
        }
        sum
    }

    pub fn of_design(&self, content: &Content, design: &Design) -> Result<Vec<Vec<(usize, i64)>>, String> {
        let mut bonuses = helped(content, &design.hull, &self.equipment)?;
        let own = design.apart.iter().map(|(stat, value)| Ok(stat_index(stat.as_bytes())?.map(|index| (index, *value))));
        bonuses.push(own.collect::<Result<Vec<_>, String>>()?.into_iter().flatten().collect());
        Ok(bonuses)
    }

    pub(crate) fn of_unit(&self, unit: &UnitType) -> StatList {
        self.of_units(|name| name == unit.key || unit.categories.contains(name))
    }

    pub(crate) fn of_units(&self, meant: impl Fn(&str) -> bool) -> StatList {
        let mut sum = StatList::new();
        for (_, _, blocks) in &self.units {
            for (name, stats) in blocks {
                if meant(name) {
                    for (&index, &value) in stats {
                        *sum.entry(index).or_default() += value;
                    }
                }
            }
        }
        sum
    }
}

pub fn nation_bonuses(content: &Content, nation: &Nation) -> Bonuses {
    let mut bonuses = Bonuses::default();
    if let Some(catalog) = &content.doctrines.technologies {
        for technology in &nation.technologies {
            if let Ok(Some(definition)) = catalog.get(technology.as_bytes()) {
                bonuses.add(Origin::Research, technology, &definition.modifiers);
                bonuses.add_units(Origin::Research, technology, &definition.unit_bonus);
            } else if !content.projects.contains(&technology.to_ascii_lowercase()) {
                bonuses.unknown.insert(technology.clone());
            }
        }
    }
    for doctrine in std::iter::once(&nation.doctrine).chain(&nation.other_doctrines) {
        bonuses.add_doctrine(content, doctrine);
    }
    for token in nation.ideas.iter().filter(|token| !nation.bonuses.contains_key(*token)) {
        let Some(held) = content.officials.spirit(&content.ideas, token) else {
            bonuses.unknown.insert(token.clone());
            continue;
        };
        let mut sum = Factors::default();
        for block in &held.modifiers {
            sum.add(&gathered(block));
            bonuses.add_others(block);
        }
        bonuses.aims(&held);
        bonuses.add_factors(Origin::Spirit, token, sum);
    }
    for (token, values) in &nation.bonuses {
        if let Some(held) = content.officials.spirit(&content.ideas, token) {
            bonuses.aims(&held);
        }
        let mut sum = Factors::default();
        for (name, &value) in values {
            match Factors::named(name) {
                Some(factor) => sum[factor] += value,
                None => bonuses.add_other(name, value),
            }
        }
        bonuses.add_factors(Origin::Spirit, token, sum);
    }
    bonuses
}

fn token(name: &str) -> Token {
    Token::c_str(name.as_bytes())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Adjusted {
    attack: i64,
    defence: i64,
}

struct Leading {
    bonuses: Bonuses,
    total: Factors,
    attack: i64,
    night_attack: i64,
    units: Vec<(String, Factors, i64)>,
    task_forces: i64,
    rests: i32,
}

impl Leading {
    fn general(&self) -> Lead {
        Lead { factors: self.total, attack: self.attack, night_attack: self.night_attack, rests: self.rests }
    }

    fn over(&self, kind: &UnitType) -> Lead {
        let mut lead = self.general();
        for (name, block, attack) in &self.units {
            if *name == kind.key || kind.categories.contains(name) {
                lead.factors.add(block);
                lead.attack += attack;
            }
        }
        lead
    }
}

const ADMIRALS_OWN: [Factor; 2] = [Factor::EnemyRetreatChance, Factor::ShipsAtStart];

fn leading(scenery: &Scenery<'_>, side: &Side, commander: &Commander) -> Leading {
    let (content, terrain) = (scenery.content, scenery.setup.conditions.terrain.as_str());
    let mut bonuses = Bonuses::default();
    let (mut attack, mut night_attack) = (0, 0);
    let mut units = Vec::new();
    for (component, key, level) in [
        (Component::Attack, "attack_skill", commander.attack),
        (Component::Defense, "defense_skill", commander.defence),
        (Component::Maneuvering, "maneuvering_skill", commander.maneuvering),
        (Component::Coordination, "coordination_skill", commander.coordination),
    ] {
        if let Ok(Some(modifiers)) = content.leaders.skills.component_modifiers(component, level, ADMIRAL) {
            bonuses.add(Origin::AdmiralSkill, key, modifiers);
        }
    }
    for token in &commander.traits {
        let Some(held) = content.leaders.traits.get(token) else {
            bonuses.unknown.insert(token.clone());
            continue;
        };
        for block in held.blocks.iter().take(2) {
            bonuses.add(Origin::AdmiralTrait, token, block);
        }
        for adjuster in &held.adjusters {
            if adjuster.key.eq_ignore_ascii_case("night") {
                night_attack += adjuster.attack;
            } else if adjuster.key.eq_ignore_ascii_case(terrain) {
                attack += adjuster.attack;
            }
        }
        for unit in &held.sub_units {
            units.push((unit.adjuster.key.to_ascii_lowercase(), gathered(&unit.block), unit.adjuster.attack));
        }
    }
    let led = side.nations.iter().enumerate().flat_map(|(at, nation)| nation.forces.iter().enumerate().map(move |(force, held)| (at, force, held)));
    let led = led.filter(|(.., force)| side.commands(force) == Some(commander)).map(|(at, force, held)| (at, held.identity.unwrap_or(force as u64)));
    let led = i64::try_from(led.collect::<BTreeSet<_>>().len()).unwrap_or(i64::MAX);
    let task_forces = i64::from(commander.fleet_task_forces).max(led);
    let own = bonuses.others.get("skill_bonus_factor").copied().unwrap_or(0);
    let share = (attended(scenery.rules, task_forces) + own).max(0);
    let part = |value: i64| value * share / SCALE;
    let through = |factors: &Factors| {
        let mut held = Factors::default();
        held.add_scaled(factors, share);
        for factor in ADMIRALS_OWN {
            held[factor] = factors[factor];
        }
        held
    };
    for source in &mut bonuses.sources {
        source.factors = through(&source.factors);
    }
    for (_, factors, attack) in &mut units {
        (*factors, *attack) = (through(factors), part(*attack));
    }
    Leading {
        total: bonuses.total(),
        bonuses,
        attack: part(attack),
        night_attack: part(night_attack),
        units,
        task_forces,
        rests: i32::try_from(commander.rests).unwrap_or(i32::MAX),
    }
}

fn admiral(content: &Content, commander: &Commander, leading: &Leading) -> Admiral {
    let skills = &content.leaders.skills;
    let costs = (commander.level..).map_while(|level| skills.next_required_experience(level, ADMIRAL).flatten()).map(|cost| i64::from(cost) * SCALE).collect();
    let grades = [Component::Attack, Component::Defense, Component::Maneuvering, Component::Coordination].map(|component| {
        let grade = |level: i32| skills.component_modifiers(component, level, ADMIRAL).ok().flatten().map(gathered);
        std::iter::once(Factors::default()).chain((1..).map_while(grade)).collect::<Vec<_>>()
    });
    let mut weights = [0; 4];
    for held in commander.traits.iter().filter_map(|token| content.leaders.traits.get(token)) {
        let [attack, defence, _, _, maneuvering, coordination] = held.skill_weights;
        for (sum, more) in weights.iter_mut().zip([attack, defence, maneuvering, coordination]) {
            *sum += more;
        }
    }
    let held = [commander.attack, commander.defence, commander.maneuvering, commander.coordination];
    Admiral {
        level: commander.level,
        effect: leading.total,
        gained: Factors::default(),
        experience: commander.experience,
        costs,
        skills: held.map(|level| usize::try_from(level).unwrap_or(0)),
        grades,
        weights,
        ships: i64::from(commander.fleet_ships),
        task_forces: leading.task_forces,
        rests: leading.rests,
    }
}

fn headquarters(content: &Content, nation: &Nation) -> Factors {
    let mut best = Factors::default();
    for held in &nation.headquarters {
        let mut sum = Factors::default();
        for (component, level) in [
            (Component::Attack, held.attack),
            (Component::Defense, held.defence),
            (Component::Maneuvering, held.maneuvering),
            (Component::Coordination, held.coordination),
        ] {
            if let Some(modifiers) = content.leaders.skills.headquarters_modifiers(component, level, ADMIRAL) {
                sum.add(&gathered(modifiers));
            }
        }
        for (factor, value) in sum.iter() {
            best[factor] = best[factor].max(value);
        }
    }
    best
}

fn terrain<'a>(content: &'a Content, name: &str) -> Option<&'a TerrainCategory> {
    content.terrain.categories.iter().find(|held| held.name.eq_ignore_ascii_case(name.as_bytes()))
}

fn crews(content: &Content) -> Crews {
    let of = |ships, carriers| [content.fixed(ships), content.fixed(carriers)];
    Crews {
        raw: of("ship_experience_malus_min", "carrier_experience_malus_min"),
        veteran: of("ship_experience_bonus_max", "carrier_experience_bonus_max"),
    }
}

fn parts(content: &Content, unit: &UnitType, modules: &BTreeMap<String, String>) -> Vec<(Part, Factors, Vec<(Stat, i64)>)> {
    let mut counts: Vec<(String, i64)> = Vec::new();
    let fitted = modules.values().filter_map(|module| content.units.module_parts.get(module)).flatten();
    for key in unit.parts.iter().chain(fitted) {
        let Some(part) = content.units.parts.get(key) else { continue };
        match counts.iter_mut().find(|(held, _)| held == key) {
            None => counts.push((key.clone(), part.base_instances)),
            Some((_, count)) if *count >= 0 => *count += part.instances_per_module,
            Some(_) => {}
        }
    }
    counts
        .into_iter()
        .filter_map(|(key, count)| {
            let part = content.units.parts.get(&key)?;
            let count = if part.most_instances >= 0 && count >= 0 { count.min(part.most_instances) } else { count };
            let penalties = Stat::ALL
                .into_iter()
                .filter_map(|(stat, name)| {
                    let index = stat_index(name.as_bytes()).ok()??;
                    part.penalties.get(&index).map(|&penalty| (stat, penalty))
                })
                .collect();
            Some((
                Part {
                    key,
                    weight: part.weight,
                    limit: u32::try_from(count).ok(),
                    hits: 0,
                    strength_factor: part.strength_factor,
                    strength_loss: part.strength_loss,
                    organisation_factor: part.organisation_factor,
                    organisation_loss: part.organisation_loss,
                },
                gathered(&part.modifiers),
                penalties,
            ))
        })
        .collect()
}

pub fn damaged(content: &Content, bonuses: &Bonuses, design: &Design, harm: &Harm) -> Result<BTreeMap<String, u32>, String> {
    let kind = unit(content, design)?;
    let whole = compose(content, design, &bonuses.of_design(content, design)?)?;
    let whole = ship_stats(&whole.stats, kind, &bonuses.of_unit(kind), 0)?;
    let parts = parts(content, kind, &design.modules);
    let broken: Vec<(u32, Factors)> = harm.parts.iter().map(|(hits, terms)| (*hits, named(terms))).collect();
    let apart = |hits: &[u32]| {
        let mut stats = whole;
        for (&hits, (_, _, penalties)) in hits.iter().zip(&parts) {
            for &(stat, penalty) in penalties {
                *stats.held(stat) = (i64::from(hits) * penalty + SCALE).max(0) * *stats.held(stat) / SCALE;
            }
        }
        let held = [stats.light_attack, stats.heavy_attack, stats.depth_charges, stats.torpedo_attack, stats.armour];
        held.iter().zip(harm.attack).map(|(held, told)| held.abs_diff(told)).fold(0, u64::saturating_add)
    };
    let mut tried = vec![vec![0; parts.len()]];
    for (hits, factors) in &broken {
        let fits = |held: &[u32], at: usize| held[at] == 0 && parts[at].1 == *factors && parts[at].0.limit.is_none_or(|limit| *hits <= limit);
        let more: Vec<Vec<u32>> = tried
            .iter()
            .flat_map(|held| (0..parts.len()).filter(|&at| fits(held, at)).map(|at| held.iter().enumerate().map(|(index, &old)| if index == at { *hits } else { old }).collect()))
            .collect();
        if !more.is_empty() {
            tried = more;
        }
    }
    let found = tried.into_iter().min_by_key(|hits| apart(hits)).unwrap_or_default();
    Ok(parts.into_iter().zip(found).filter(|(_, hits)| *hits > 0).map(|((part, _, _), hits)| (part.key, hits)).collect())
}

fn named(terms: &BTreeMap<String, i64>) -> Factors {
    let mut sum = Factors::default();
    for (name, &value) in terms {
        if let Some(factor) = Factors::named(name) {
            sum[factor] += value;
        }
    }
    sum
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Berth {
    pub nation: usize,
    pub force: usize,
    pub group: usize,
    pub design: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pub nation: usize,
    pub design: usize,
    pub unit: String,
    pub sprite: String,
    pub rank: [i32; 2],
    pub role: Role,
    pub designed: Stats,
    pub stats: Stats,
    pub factors: Factors,
    pub sources: Vec<Source>,
    pub edited: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assembled {
    pub rules: Rules,
    pub operation: Operation,
    pub wings: Wings,
    pub berths: [Vec<Option<Berth>>; 2],
    pub classes: [Vec<Class>; 2],
    pub command: [Vec<Source>; 2],
    pub leaders: [Vec<Vec<Source>>; 2],
    pub settings: Vec<(String, String, Vec<i64>)>,
    pub problems: Vec<String>,
    pub unknown: BTreeSet<String>,
}

const fn mission(held: Mission) -> encounter::Mission {
    match held {
        Mission::Patrol => encounter::Mission::Patrol,
        Mission::StrikeForce => encounter::Mission::StrikeForce,
        Mission::ConvoyRaiding => encounter::Mission::ConvoyRaiding,
        Mission::ConvoyEscort => encounter::Mission::ConvoyEscort,
        Mission::NoMission => encounter::Mission::Hold,
    }
}

const fn repair(held: RepairPriority) -> encounter::RepairPriority {
    match held {
        RepairPriority::Never => encounter::RepairPriority::Never,
        RepairPriority::Low => encounter::RepairPriority::Low,
        RepairPriority::Medium => encounter::RepairPriority::Medium,
        RepairPriority::High => encounter::RepairPriority::High,
    }
}

const fn risk(boldness: Boldness) -> Risk {
    match boldness {
        Boldness::DoNotEngage => Risk::DoNotEngage,
        Boldness::Low => Risk::Low,
        Boldness::Medium => Risk::Medium,
        Boldness::High => Risk::High,
        Boldness::AlwaysEngage => Risk::AlwaysEngage,
    }
}

pub fn applies(reach: &Reach, side: usize, tag: &str, design: &str) -> bool {
    match reach {
        Reach::Everyone => true,
        Reach::Side(held) => usize::from(*held) == side,
        Reach::Design(held, country, name) => usize::from(*held) == side && country == tag && name == design,
    }
}

fn edited(edits: &[Edit], (side, tag, design): (usize, &str, &str), factors: &mut Factors, stats: &mut Stats) -> BTreeSet<String> {
    let mut changed = BTreeSet::new();
    for edit in edits {
        match edit {
            Edit::Factor { reach, name, value } if applies(reach, side, tag, design) => {
                if let Some(factor) = Factors::named(name) {
                    factors[factor] = *value;
                    changed.insert(name.clone());
                }
            }
            Edit::Stat { reach, name, value } if applies(reach, side, tag, design) => {
                if let Some((stat, _)) = Stat::ALL.into_iter().find(|(_, held)| held == name) {
                    *stats.held(stat) = *value;
                    changed.insert(name.clone());
                }
            }
            Edit::Setting { .. } | Edit::Factor { .. } | Edit::Stat { .. } => {}
        }
    }
    changed
}

const HOURS_A_YEAR: i32 = 365 * 24;

fn darkness(content: &Content, conditions: &Conditions) -> io::Result<Arc<[i64]>> {
    if let Some((place, hour)) = conditions.place.zip(conditions.game_hour) {
        let defines = &content.defines;
        let defines = day_night::Defines::read(|section, name| defines.int32(section, name), |section, name| defines.fixed5(section, name))?;
        let clock = ProvinceClock::at(place);
        let midnight = day_night::EPOCH + hour - i32::from(conditions.start_hour);
        let dark = |hour: i32| HourOperands::new(hour, &defines).map(|now| clock.update(&now).night_factor).map_err(io::Error::other);
        return (midnight..midnight + HOURS_A_YEAR).map(dark).collect();
    }
    let (sunrise, sunset) = (i64::from(conditions.sunrise.min(23)), i64::from(conditions.sunset.min(24)));
    Ok((0..24).map(|hour| if hour < sunrise || hour >= sunset { SCALE } else { 0 }).collect())
}

fn rules(content: &Content, setup: &Setup) -> io::Result<(Rules, Vec<(String, String, Vec<i64>)>)> {
    let mut asked = Vec::new();
    let rules = Rules::read_with(|section, key, kind: Kind| {
        let held = authored(&content.defines, section, key, kind)?;
        let unit = if kind == Kind::Whole { SCALE } else { 1 };
        asked.push((section.to_owned(), key.to_owned(), held.iter().map(|value| value * unit).collect()));
        let replaced = setup.edits.iter().rev().find_map(|edit| match edit {
            Edit::Setting { section: at, key: name, values } if at == section && name == key && values.len() == held.len() => {
                Some(values.iter().map(|value| value / unit).collect())
            }
            Edit::Setting { .. } | Edit::Factor { .. } | Edit::Stat { .. } => None,
        });
        Ok(replaced.unwrap_or(held))
    })?;
    Ok((rules, asked))
}

struct Built {
    force: Force,
    wings: Vec<Wing>,
    berths: Vec<Option<Berth>>,
    classes: Vec<Class>,
    command: Vec<Source>,
    leaders: Vec<Vec<Source>>,
    waters: Waters,
    unknown: BTreeSet<String>,
}

struct Scenery<'a> {
    content: &'a Content,
    setup: &'a Setup,
    rules: &'a Rules,
    terrain: Option<&'a TerrainCategory>,
    weather: Factors,
    crews: Crews,
    crowding: i64,
    deck: i64,
}

#[derive(Default)]
struct Sea {
    factors: Factors,
    adjusted: Adjusted,
    movement: i64,
}

impl Scenery<'_> {
    fn sea(&self, kind: &UnitType) -> Sea {
        let Some(category) = self.terrain else { return Sea::default() };
        let all = category.common_adjuster;
        let mut sea = Sea {
            factors: gathered(&category.modifiers),
            adjusted: Adjusted { attack: all.attack, defence: all.defence },
            movement: all.movement,
        };
        for ((name, block), adjuster) in category.classes.iter().zip(&category.class_adjusters) {
            let name = String::from_utf8_lossy(name).to_ascii_lowercase();
            if name == kind.key || kind.categories.contains(&name) {
                sea.factors.add(&gathered(block));
                sea.adjusted.attack += adjuster.attack;
                sea.adjusted.defence += adjuster.defence;
                sea.movement += adjuster.movement;
            }
        }
        sea
    }
}

fn kind(group: &AirGroup, at: u32, content: &Content) -> u32 {
    let database = &content.equipment;
    let plane = group.equipment.as_deref().and_then(|name| database.named(name));
    let family = plane.and_then(|plane| plane.archetype.or_else(|| database.equipment.iter().position(|held| held.name == plane.name)));
    family.and_then(|family| u32::try_from(family).ok()).unwrap_or(u32::MAX - at)
}

fn planes_of(group: &AirGroup, content: &Content) -> u64 {
    let made = group.equipment.as_deref().and_then(|name| content.equipment.named(name));
    let usual = || category_mask(if group.fighter { "fighter" } else { "naval_bomber" }).ok().flatten().unwrap_or_default();
    made.map_or_else(usual, |made| content.equipment.category(made))
}

fn resilience(group: &AirGroup, sent: bool, scenery: &Scenery<'_>, country: &Factors) -> Resilience {
    let (factors, night) = ([Factor::AirAttack, Factor::AirDefence], scenery.content.fixed("night"));
    let mut held = Resilience { stats: [group.air_attack, group.air_defence, group.speed], bonus: factors.map(|factor| country[factor]), ..Resilience::default() };
    if sent {
        let base = country[if group.away { Factor::AirDefenceAway } else { Factor::AirDefenceAtHome }];
        held.bonus = held.bonus.map(|bonus| bonus + base + country[Factor::NavalStrikeEfficiency]);
        held.weather = factors.map(|factor| scenery.weather[factor]);
        held.night = factors.map(|factor| night[factor]);
        held.hardened = [country[Factor::AirWeather], country[Factor::AirNight] + group.night_penalty];
    }
    held
}

fn wing(group: &AirGroup, (nation, at): (u32, u32), planes: i32, (carrier, base): (Option<usize>, Option<usize>), stance: usize, scenery: &Scenery<'_>, country: &Factors) -> Wing {
    let percent = |value: i64, bonus: i64| (bonus + SCALE).wrapping_mul(value) / SCALE;
    let mission = if carrier.is_some() { 0 } else { country[Factor::NavalStrikeEfficiency] };
    let strike = |value: i64, bonus: i64, aboard: Factor| {
        let flown = percent(value, bonus);
        if base.is_some() { percent(flown, country[aboard]) } else { flown }
    };
    let after_dark = |factor: Factor| percent(scenery.content.fixed("night")[factor], group.night_penalty);
    let agility = group.agility.wrapping_mul(scenery.rules.strike_agility) / SCALE;
    let led = |held: &Modifiers| {
        let held = gathered(held);
        let led = |factor: Factor| percent(held[factor], country[Factor::AceEffect]) - SCALE;
        Ace {
            attack: percent(group.strike_attack / 10, led(Factor::NavalStrikeAttack)),
            targeting: strike(group.strike_targeting / 10, led(Factor::NavalStrikeTargeting), Factor::CarrierAirTargeting),
            agility: strike(agility, led(Factor::NavalStrikeAgility), Factor::CarrierAirAgility),
            speed: percent(group.speed, led(Factor::AceSpeed)),
            wing_speed: if held[Factor::AceSpeed] == 0 { 0 } else { percent(group.speed, country[Factor::AceBonuses]) - group.speed },
        }
    };
    let aces = &scenery.content.aces;
    let flown = planes_of(group, scenery.content);
    Wing {
        name: group.name.clone(),
        identity: group.identity,
        design: at,
        country: nation,
        kind: kind(group, at, scenery.content),
        flight: group.flight,
        planes,
        carrier,
        fighter: group.fighter,
        crowding: SCALE,
        weather: scenery.weather[Factor::CarrierTraffic],
        night: scenery.content.fixed("night")[Factor::CarrierTraffic] + country[Factor::CarrierNightTraffic],
        strike_weather: scenery.weather[Factor::NavalStrike],
        strike_night: after_dark(Factor::NavalStrike),
        strike_attack: percent(group.strike_attack / 10, country[Factor::NavalStrikeAttack] + mission),
        aboard_attack: if base.is_some() { country[Factor::CarrierAirAttack] } else { 0 },
        strike_targeting: strike(group.strike_targeting / 10, country[Factor::NavalStrikeTargeting], Factor::CarrierAirTargeting),
        strike_agility: strike(agility, country[Factor::NavalStrikeAgility] + mission, Factor::CarrierAirAgility),
        let_in: if carrier.is_some() { SCALE } else { group.let_in.unwrap_or(group.getting_through) },
        through: group.getting_through,
        intercepted: group.intercepted.iter().map(|&setup::Interception { hour, disruption, attack, defence, night, weather, places, free }| Interception { hour, disruption, own: Endurance { attack, defence, night, weather }, places, free }).collect(),
        resilience: resilience(group, carrier.is_none(), scenery, country),
        air_attack: group.air_attack,
        air_defence: group.air_defence,
        agility: group.agility,
        speed: group.speed,
        search: [group.agility, group.strike_attack, group.strike_targeting, group.speed],
        stance,
        night_flying: after_dark(Factor::BombingTargeting),
        joins: group.joins,
        leaves: group.leaves,
        idle: group.idle.clone(),
        base,
        ace: group.ace.as_ref().and_then(|ace| aces.get(ace)).map(|ace| led(&ace.effect)),
        ace_chance: country[Factor::AceChance] + SCALE,
        ace_kinds: aces.values().filter(|ace| ace.planes & flown != 0).map(|ace| (ace.weight, led(&ace.effect))).collect(),
    }
}

struct Deck {
    ship: usize,
    name: String,
    size: i64,
    stance: usize,
}

const LEFT_OUT_FROM_LAND: [Factor; 3] = [Factor::NavalStrikeAttack, Factor::NavalStrikeTargeting, Factor::NavalStrikeAgility];

struct Aloft {
    wings: Vec<Wing>,
    aboard: BTreeMap<usize, i64>,
}

fn launch(groups: &[AirGroup], nation: u32, decks: &[Deck], scenery: &Scenery<'_>, country: &Factors) -> Aloft {
    let room: i64 = decks.iter().map(|deck| deck.size).sum();
    let mut held = Aloft { wings: Vec::new(), aboard: BTreeMap::new() };
    let (mut flying, mut chosen) = (Vec::new(), false);
    for (group, at) in groups.iter().zip(0..).filter(|(group, _)| !group.patrol) {
        let who = (nation, at);
        if !group.carrier {
            let base = group.aboard.as_ref().and_then(|ship| decks.iter().find(|deck| deck.name == *ship)).map(|deck| deck.ship);
            held.wings.push(wing(group, who, group.planes, (None, base), 0, scenery, country));
            continue;
        }
        let mut left = i64::from(group.planes);
        if let Some(deck) = group.aboard.as_ref().and_then(|ship| decks.iter().find(|deck| deck.name == *ship)) {
            chosen = true;
            flying.push((group, who, deck, left));
            continue;
        }
        let mut space = room;
        for deck in decks {
            let share = if space > 0 { left * deck.size / space } else { 0 };
            left -= share;
            space -= deck.size;
            flying.push((group, who, deck, share));
        }
    }
    flying.retain(|(.., planes)| *planes > 0);
    for (_, _, deck, planes) in &flying {
        *held.aboard.entry(deck.ship).or_default() += planes;
    }
    let all: i64 = held.aboard.values().sum();
    for (group, who, deck, planes) in flying {
        let mut flown = wing(group, who, i32::try_from(planes).unwrap_or(0), (Some(deck.ship), Some(deck.ship)), deck.stance, scenery, country);
        let (aboard, room) = if chosen { (held.aboard[&deck.ship], deck.size) } else { (all, room) };
        if aboard > room {
            let over = (aboard - room) * SCALE / room.max(1);
            let harsh = (country[Factor::CarrierCapacityPenalty] + SCALE) * scenery.crowding / SCALE;
            flown.crowding = if over > 90_000 { 0 } else { (SCALE - harsh * over / SCALE).clamp(0, SCALE) };
        }
        held.wings.push(flown);
    }
    held
}

fn spotters(groups: &[AirGroup]) -> impl Iterator<Item = SpottingPlanes> + '_ {
    groups.iter().filter(|group| !group.carrier).map(|group| SpottingPlanes {
        planes: group.planes,
        mission: match (group.patrol, group.fighter) {
            (true, _) => AirMission::NavalPatrol,
            (false, true) => AirMission::AirSuperiority,
            (false, false) => AirMission::NavalStrike,
        },
        efficiency: SCALE,
        surface_detection: group.surface_detection,
        submarine_detection: group.submarine_detection,
    })
}

struct Crewed<'a> {
    kind: &'a UnitType,
    stats: Stats,
    factors: Factors,
    admiral: Option<usize>,
    leads: Arc<[Lead]>,
    adjusted: Adjusted,
    speed_bonus: i64,
    designed: Stats,
    exposure: i64,
    sources: Vec<Source>,
    edited: BTreeSet<String>,
}

struct Aid {
    country: u32,
    squad: usize,
    need: i64,
    supports: Vec<(usize, i64)>,
}

struct Aids {
    known: BTreeMap<(usize, String), usize>,
    given: Vec<Support>,
}

impl Aids {
    fn of(&mut self, content: &Content, nation: usize, bonuses: &Bonuses, hull: &str) -> Vec<(usize, i64)> {
        let supports = content.units.supports.get(&hull.to_ascii_lowercase()).into_iter().flatten();
        let found = supports.map(|(name, amount)| {
            let at = *self.known.entry((nation, name.clone())).or_insert_with(|| {
                let mut effect = Factors::default();
                effect.add_scaled(&content.fixed(name), bonuses.strength(&format!("{name}_factor")));
                self.given.push(Support { effect, growth: bonuses.strength(&format!("{name}_value_factor")) });
                self.given.len() - 1
            });
            (at, *amount)
        });
        found.collect()
    }
}

struct Command<'a> {
    at: usize,
    nation: &'a Nation,
    bonuses: Bonuses,
    country: Factors,
    leaders: &'a [Leading],
    mines: i64,
    headquarters: Factors,
}

impl Command<'_> {
    fn crewed<'c>(&self, scenery: &Scenery<'c>, group: &Group, admiral: Option<usize>) -> io::Result<Result<Crewed<'c>, String>> {
        let content = scenery.content;
        let Some(design) = self.nation.designs.get(group.design) else {
            return Ok(Err("a ship has no design".into()));
        };
        let made = unit(content, design).and_then(|kind| {
            let composed = compose(content, design, &self.bonuses.of_design(content, design)?)?;
            let mut stats = ship_stats(&composed.stats, kind, &self.bonuses.of_unit(kind), scenery.rules.minimum_speed)?;
            stats.crew = crew(content, design);
            Ok((kind, composed, stats))
        });
        let (kind, composed, mut stats) = match made {
            Ok(made) => made,
            Err(why) => return Ok(Err(format!("{}: {why}", design.name))),
        };
        let mut sources = self.bonuses.sources.clone();
        let leads: Arc<[Lead]> = self.leaders.iter().map(|leading| leading.over(kind)).collect();
        let mut factors = self.country;
        if let Some(admiral) = admiral {
            if leads[admiral].rests == 0 {
                sources.extend(self.leaders[admiral].bonuses.sources.iter().cloned());
                factors.add(&leads[admiral].factors);
            }
        }
        let weather_index = stat_index(b"naval_weather_penalty_factor").map_err(io::Error::other)?;
        let exposure = weather_index.and_then(|index| composed.stats.get(index)).copied().unwrap_or(SCALE) - SCALE + self.exposed();
        let mut weather = Factors::default();
        weather.add_scaled(&scenery.weather, exposure);
        let mut mines = Factors::default();
        mines.add_scaled(&content.fixed("naval_mines_effect"), self.mines);
        let sea = scenery.sea(kind);
        let setup = scenery.setup;
        for (origin, key, block) in [
            (Origin::Experience, "experience", experience::bonus(scenery.rules, &scenery.crews, experience::level(scenery.rules, group.experience), kind.role)),
            (Origin::Weather, setup.conditions.weather.modifier().unwrap_or("weather"), weather),
            (Origin::Terrain, setup.conditions.terrain.as_str(), sea.factors),
            (Origin::Mines, "naval_mines_effect", mines),
            (Origin::Headquarters, "naval_headquarters", self.headquarters),
        ] {
            if block != Factors::default() {
                factors.add(&block);
                sources.push(Source { origin, key: key.to_owned(), factors: block });
            }
        }
        let designed = stats;
        let edited = edited(&setup.edits, (self.at, &self.nation.tag, &design.name), &mut factors, &mut stats);
        Ok(Ok(Crewed { kind, stats, factors, admiral, leads, adjusted: sea.adjusted, speed_bonus: sea.movement, designed, exposure, sources, edited }))
    }

    fn exposed(&self) -> i64 {
        (self.country[Factor::WeatherPenalty] + SCALE).clamp(0, SCALE)
    }

    fn ships(&self, scenery: &Scenery<'_>, (force_at, group_at): (usize, usize), crewed: &Crewed<'_>, aid: &Aid) -> Vec<Ship> {
        let content = scenery.content;
        let task_force = &self.nation.forces[force_at];
        let group = &task_force.ships[group_at];
        let design = &self.nation.designs[group.design];
        let mut critical = parts(content, crewed.kind, &design.modules);
        let rescue = |factor: Factor| if crewed.edited.contains(factor.name()) { crewed.factors[factor] } else { self.country[factor] };
        for (part, _, _) in &mut critical {
            part.hits = group.damage.get(&part.key).copied().unwrap_or(0).min(part.limit.unwrap_or(u32::MAX));
        }
        self.nation
            .ship_names(force_at, group_at)
            .into_iter()
            .enumerate()
            .map(|(number, name)| {
                let pride = group.pride && number == 0;
                let mut factors = crewed.factors;
                if pride {
                    factors.add(&content.fixed("pride_of_the_fleet"));
                }
                for medal in group.medals.iter().filter_map(|medal| content.medals.get(medal)) {
                    factors.add_scaled(&gathered(&medal.ship), self.bonuses.strength("unit_medal_effectiveness"));
                }
                factors.add(&named(&group.medal_bonuses));
                Ship {
                    name,
                    design: u32::try_from(group.design).unwrap_or(0),
                    country: aid.country,
                    role: crewed.kind.role,
                    pride,
                    stats: crewed.stats,
                    factors,
                    attack_bonus: crewed.adjusted.attack,
                    defence_bonus: crewed.adjusted.defence,
                    speed_bonus: crewed.speed_bonus,
                    fuel: task_force.fuel,
                    strength_ratio: group.strength,
                    organisation_ratio: group.organisation,
                    crew_ratio: group.crew,
                    experience: group.experience,
                    parts: critical.iter().map(|(part, _, _)| part.clone()).collect(),
                    part_factors: critical.iter().map(|(_, factors, _)| *factors).collect(),
                    part_penalties: critical.iter().map(|(_, _, penalties)| penalties.clone()).collect(),
                    part_vulnerability: crewed.kind.part_vulnerability,
                    offensive: offensive(content, design),
                    risk: risk(task_force.risk),
                    convoy_raider: task_force.mission == Mission::ConvoyRaiding,
                    stance: usize::from(task_force.stance),
                    exposure: crewed.exposure,
                    admiral: crewed.admiral,
                    leads: Arc::clone(&crewed.leads),
                    course: Course::of(&scenery.rules.sailing, mission(task_force.mission), task_force.leaving, &self.country),
                    ordered_out: task_force.ordered_out.and_then(|hours| i32::try_from(hours).ok()),
                    squad: aid.squad,
                    support_need: aid.need,
                    supports: aid.supports.clone(),
                    rescue_chance: rescue(Factor::Rescue),
                    rescue_factor: rescue(Factor::RescueFactor),
                }
            })
            .collect()
    }

    fn station(&self, scenery: &Scenery<'_>, task_force: &TaskForce, ships: &[Ship], range: Range<usize>, seas: &[Factors]) -> Station {
        let content = scenery.content;
        let mines = operation::mine_share(scenery.rules, self.mines, ships, &self.country);
        let leading = ships.first().and_then(|ship| ship.admiral).map(|admiral| &self.leaders[admiral]);
        let guidance = |leader: Factors| {
            let mut command = self.country;
            command.add(&leader);
            command.add(&self.headquarters);
            command.add_scaled(&scenery.weather, self.exposed());
            command.add_scaled(&content.fixed("naval_mines_effect"), mines);
            let count = i64::try_from(ships.len().max(1)).unwrap_or(1);
            for sea in seas {
                command.add_scaled(sea, SCALE / count);
            }
            let hit = SCALE + self.country[Factor::MineHitChance] + leader[Factor::MineHitChance];
            let accidents = command[Factor::Accidents].max(0) * hit / SCALE;
            Guidance { command, mines: if mines > 0 { accidents * scenery.rules.mines.balance / SCALE } else { 0 } }
        };
        let leader = leading.map_or_else(Factors::default, |leading| leading.total);
        Station {
            ships: range,
            leader,
            rests: leading.map_or(0, |leading| leading.rests),
            resting: guidance(Factors::default()),
            led: guidance(leader),
            mission: mission(task_force.mission),
            risk: risk(task_force.risk),
            posture: Posture::OnMission,
            repair_priority: repair(task_force.repair),
            supply: task_force.supply,
            terrain_speed: scenery.terrain.map_or(0, |sea| sea.common_adjuster.movement),
            hangars: Vec::new(),
            efficiency: task_force.efficiency,
            hours_away: task_force.arrives,
            lines_up: task_force.lines_up.and_then(|hours| i32::try_from(hours).ok()),
        }
    }
}

fn side(scenery: &Scenery<'_>, at: usize, problems: &mut Vec<String>) -> io::Result<Built> {
    let content = scenery.content;
    let conditions = &scenery.setup.conditions;
    let held: &Side = &scenery.setup.sides[at];
    let commanders = held.commanders();
    let leaders: Vec<Leading> = commanders.iter().map(|commander| leading(scenery, held, commander)).collect();
    let admirals = commanders.iter().zip(&leaders).map(|(commander, leading)| admiral(content, commander, leading)).collect();
    let (toward, dominance) = if at == 0 { (1, conditions.dominance) } else { (-1, SCALE - conditions.dominance) };
    let mut force = Force { admirals, disengages: held.disengages.iter().filter_map(|&hour| i32::try_from(hour).ok()).collect(), controls_region: Waters::controls(dominance), ..Force::default() };
    let (mut wings, mut berths, mut classes) = (Vec::new(), Vec::new(), Vec::new());
    let mut aids = Aids { known: BTreeMap::new(), given: Vec::new() };
    let mut rivalries = Vec::with_capacity(held.nations.len());
    let mut command = Vec::new();
    let mut unknown: BTreeSet<String> = leaders.iter().flat_map(|leading| &leading.bonuses.unknown).cloned().collect();
    let mut waters = Waters {
        stations: Vec::new(),
        convoys: Vec::new(),
        radar: held.radar,
        decryption: conditions.decryption * toward,
        dominance,
        planes: Vec::new(),
        air_superiority: held.air_superiority,
    };
    force.setting.add(&scenery.weather);
    if let Some(category) = scenery.terrain {
        let factors = gathered(&category.modifiers);
        force.setting.add(&factors);
        command.push(Source { origin: Origin::Terrain, key: conditions.terrain.clone(), factors });
    }
    for (index, nation) in held.nations.iter().enumerate() {
        let bonuses = nation_bonuses(content, nation);
        let country = bonuses.total();
        rivalries.push(bonuses.against(nation, &scenery.setup.sides[1 - at].nations));
        unknown.extend(bonuses.unknown.iter().cloned());
        unknown.extend(nation.planes.iter().filter_map(|group| group.ace.clone()).filter(|ace| !content.aces.contains_key(ace)));
        let medals = nation.forces.iter().flat_map(|force| &force.ships).flat_map(|group| &group.medals);
        unknown.extend(medals.filter(|&medal| !content.medals.contains_key(medal)).cloned());
        if index == 0 {
            force.country = country;
            command.extend(bonuses.sources.iter().cloned());
        }
        let mines = scenery.setup.sides[1 - at].mines;
        let headquarters = headquarters(content, nation);
        let commanded = Command { at, nation, bonuses, country, leaders: &leaders, mines, headquarters };
        let mut decks = Vec::new();
        let first_station = waters.stations.len();
        for (force_at, task_force) in nation.forces.iter().enumerate() {
            let first = force.ships.len();
            let mut seas = Vec::new();
            let whole = |other: &TaskForce| task_force.identity.is_some() && other.identity == task_force.identity;
            let squad = first_station + nation.forces.iter().position(whole).unwrap_or(force_at);
            let hull = |group: &Group| nation.designs.get(group.design).map_or("", |design| design.hull.as_str());
            let together = nation.forces.iter().enumerate().filter(|&(at, other)| at == force_at || whole(other)).flat_map(|(_, other)| &other.ships);
            let aided = together.into_iter().any(|group| content.units.supports.contains_key(&hull(group).to_ascii_lowercase()));
            let admiral = held.commands(task_force).and_then(|admiral| commanders.iter().position(|&held| held == admiral));
            for (group_at, group) in task_force.ships.iter().enumerate() {
                let crewed = match commanded.crewed(scenery, group, admiral)? {
                    Ok(crewed) => crewed,
                    Err(why) => {
                        problems.push(format!("{}: {why}", task_force.name));
                        continue;
                    }
                };
                let sea = scenery.sea(crewed.kind).factors;
                let supports = aids.of(content, index, &commanded.bonuses, hull(group));
                let need = if aided && crewed.kind.role != Role::Support { support_need(content, scenery.rules, &nation.designs[group.design], crewed.kind).unwrap_or(0) } else { 0 };
                let aid = Aid { country: u32::try_from(index).unwrap_or(0), squad, need, supports };
                for ship in commanded.ships(scenery, (force_at, group_at), &crewed, &aid) {
                    if ship.role == Role::Carrier && ship.stats.carrier_size > 0 {
                        let size = ship.stats.carrier_size / SCALE * scenery.deck;
                        decks.push(Deck { ship: force.ships.len(), name: ship.name.clone(), size, stance: usize::from(task_force.stance) });
                    }
                    seas.push(sea);
                    force.ships.push(ship);
                    berths.push(Some(Berth { nation: index, force: force_at, group: group_at, design: group.design }));
                }
                if !classes.iter().any(|class: &Class| class.nation == index && class.design == group.design) {
                    classes.push(Class {
                        nation: index,
                        design: group.design,
                        unit: crewed.kind.key.clone(),
                        sprite: crewed.kind.sprite.clone(),
                        rank: crewed.kind.rank,
                        role: crewed.kind.role,
                        designed: crewed.designed,
                        stats: crewed.stats,
                        factors: crewed.factors,
                        sources: crewed.sources,
                        edited: crewed.edited,
                    });
                }
            }
            let range = first..force.ships.len();
            let ships = &force.ships[range.clone()];
            waters.stations.push(commanded.station(scenery, task_force, ships, range, &seas));
        }
        let sent = nation.planes.iter().any(|group| !group.carrier && !group.fighter && !group.patrol);
        let skies = [scenery.weather, content.fixed("night")];
        if let Some(factor) = LEFT_OUT_FROM_LAND.into_iter().find(|factor| sent && skies.iter().any(|sky| sky[*factor] != 0)) {
            problems.push(format!("Weather or night changes {} in these files, which does not count here for planes from land", factor.name()));
        }
        let planes: Vec<AirGroup> = nation.planes.iter().map(|group| raised(content, group, &commanded.bonuses)).collect();
        let aloft = launch(&planes, u32::try_from(index).unwrap_or(0), &decks, scenery, &country);
        for (&ship, &planes) in &aloft.aboard {
            let Some(deck) = decks.iter().find(|deck| deck.ship == ship) else { continue };
            let Some(station) = waters.stations[first_station..].iter_mut().find(|station| station.ships.contains(&ship)) else { continue };
            station.hangars.push(Hangar {
                ship: ship - station.ships.start,
                fill: planes * SCALE / deck.size.max(1),
                surface_detection: force.ships[ship].stats.carrier_surface_detection,
                submarine_detection: force.ships[ship].stats.carrier_submarine_detection,
            });
        }
        wings.extend(aloft.wings);
        waters.planes.extend(spotters(&planes));
    }
    force.supports = aids.given;
    force.rivalries = Rivalries::new(rivalries);
    let leads: Arc<[Lead]> = leaders.iter().map(|leading| Lead { attack: 0, night_attack: 0, ..leading.general() }).collect();
    for (index, nation) in held.nations.iter().enumerate().filter(|(_, nation)| nation.merchants().next().is_some()) {
        convoys(scenery, (index, nation), &leads, &mut force, &mut berths, &mut waters, problems)?;
    }
    let leaders = leaders.into_iter().map(|leading| leading.bonuses.sources).collect();
    Ok(Built { force, wings, berths, classes, command, leaders, waters, unknown })
}

fn convoys(
    scenery: &Scenery<'_>,
    (index, nation): (usize, &Nation),
    leads: &Arc<[Lead]>,
    force: &mut Force,
    berths: &mut Vec<Option<Berth>>,
    waters: &mut Waters,
    problems: &mut Vec<String>,
) -> io::Result<()> {
    let content = scenery.content;
    let Some(hull) = convoy(content).map_err(io::Error::other)? else {
        problems.push("These files define no convoys".into());
        return Ok(());
    };
    let design = Design {
        name: String::new(),
        hull: String::from_utf8_lossy(&hull.name).into_owned(),
        modules: BTreeMap::new(),
        upgrades: BTreeMap::new(),
        maker: None,
        built_as: None,
        apart: BTreeMap::new(),
        drawn: Vec::new(),
    };
    let composed = nation_bonuses(content, nation).of_design(content, &design).and_then(|bonuses| compose(content, &design, &bonuses)).map_err(io::Error::other)?;
    let stats = variant_stats(&composed.stats, scenery.rules.minimum_speed).map_err(io::Error::other)?;
    let country = u32::try_from(index).unwrap_or(0);
    let named = force.ships.iter().filter(|ship| ship.role == Role::Convoy).count();
    let mut factors = force.country;
    factors.add(&force.setting);
    let before = force.ships.len();
    for cargo in Cargo::ALL {
        let first = force.ships.len();
        let mut arrivals = Vec::new();
        for group in nation.merchants().filter(|group| group.cargo == cargo) {
            let from = force.ships.len();
            arrivals.push((i32::try_from(group.arrives).unwrap_or(i32::MAX), from..from + group.count as usize));
            force.ships.extend((from..from + group.count as usize).map(|at| Ship {
                name: format!("Convoy {}", named + at - before + 1),
                design: u32::MAX,
                country,
                role: Role::Convoy,
                pride: false,
                stats,
                factors,
                attack_bonus: 0,
                defence_bonus: 0,
                speed_bonus: 0,
                fuel: SCALE,
                strength_ratio: SCALE,
                organisation_ratio: SCALE,
                crew_ratio: SCALE,
                experience: 0,
                parts: Vec::new(),
                part_factors: Vec::new(),
                part_penalties: Vec::new(),
                part_vulnerability: 0,
                offensive: offensive(content, &design),
                risk: Risk::Low,
                convoy_raider: false,
                stance: 0,
                exposure: SCALE,
                admiral: None,
                leads: Arc::clone(leads),
                course: Course::default(),
                ordered_out: None,
                squad: 0,
                support_need: 0,
                supports: Vec::new(),
                rescue_chance: 0,
                rescue_factor: 0,
            }));
        }
        if arrivals.is_empty() {
            continue;
        }
        let hunted = Convoys {
            cargo: match cargo {
                Cargo::Trade => encounter::Cargo::Trade,
                Cargo::Troops => encounter::Cargo::Troops,
                Cargo::Invasion => encounter::Cargo::Invasion,
            },
            country,
            count: i32::try_from(force.ships.len() - first).unwrap_or(i32::MAX),
            route_regions: 1,
            surface_visibility: stats.surface_visibility,
            surface_detection: stats.surface_detection,
            submarine_detection: stats.submarine_detection,
            speed: stats.speed,
        };
        waters.convoys.push(Merchants { hunted, arrivals });
    }
    berths.resize_with(force.ships.len(), || None);
    Ok(())
}

fn first_strike(rules: &Rules, conditions: &Conditions) -> Option<i32> {
    let (region, hour) = (i32::try_from(conditions.region?).ok()?, conditions.game_hour?);
    let period = (rules.air_delay * 2).max(1);
    Some((region - hour).rem_euclid(period))
}

fn weather_changes(content: &Content, conditions: &Conditions) -> Vec<(i32, Factors)> {
    let of = |weather: Weather| weather.modifier().map(|name| content.fixed(name)).unwrap_or_default();
    let start = of(conditions.weather);
    let mut changes: Vec<(i32, Factors)> = Vec::with_capacity(conditions.weather_changes.len());
    for &(after, weather) in &conditions.weather_changes {
        let mut change = of(weather);
        change.add_scaled(&start, -SCALE);
        changes.push((after, change));
    }
    changes.sort_by_key(|(after, _)| *after);
    changes
}

pub fn assemble(content: &Content, setup: &Setup) -> io::Result<Assembled> {
    let (rules, settings) = rules(content, setup)?;
    let conditions = &setup.conditions;
    let mut weather = conditions.weather.modifier().map(|name| content.fixed(name)).unwrap_or_default();
    if conditions.arctic_water {
        weather.add(&content.fixed("weather_arctic_water"));
    }
    let scenery = Scenery {
        content,
        setup,
        rules: &rules,
        terrain: terrain(content, &conditions.terrain),
        weather,
        crews: crews(content),
        crowding: content.defines.fixed5("NAir", "CAPACITY_PENALTY")?,
        deck: rules.deck_planes,
    };
    let mut problems = Vec::new();
    if scenery.terrain.is_none() {
        problems.push(format!("{} is not a terrain in these files", conditions.terrain));
    }
    let first = side(&scenery, 0, &mut problems)?;
    let second = side(&scenery, 1, &mut problems)?;
    let darkness = darkness(content, conditions)?;
    let opening = match conditions.opening {
        setup::Opening::InBattle => operation::Opening::InBattle(match conditions.attacker {
            Attacker::Either => None,
            Attacker::Own => Some(0),
            Attacker::Enemy => Some(1),
        }),
        setup::Opening::Hunting => operation::Opening::Hunting(i32::from(conditions.search_days) * 24),
    };
    let start_hour = conditions.start_hour % 24;
    let plan = Plan {
        sides: [first.force, second.force],
        darkness: Arc::clone(&darkness),
        start_hour,
        night: content.fixed("night"),
        screening_bonus: content.fixed("screening_bonus"),
        rear_screening_bonus: content.fixed("capital_screening_bonus"),
        weather_changes: weather_changes(content, conditions),
        first_strike: first_strike(&rules, conditions),
        crews: scenery.crews,
    };
    Ok(Assembled {
        operation: Operation {
            plan,
            waters: [first.waters, second.waters],
            region: Region { weather_detection: weather[Factor::Detection], darkness, start_hour },
            opening,
        },
        wings: Wings { sides: [first.wings, second.wings] },
        berths: [first.berths, second.berths],
        classes: [first.classes, second.classes],
        command: [first.command, second.command],
        leaders: [first.leaders, second.leaders],
        rules,
        settings,
        problems,
        unknown: first.unknown.into_iter().chain(second.unknown).collect(),
    })
}
