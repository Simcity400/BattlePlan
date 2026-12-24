use crate::fleets::{force_name, mission};
use crate::interceptions::{Entries, Interceptions};
use crate::sources::Sources;
use game_model::leader_career::KIND_NAVY;
use crate::hour::{Held, recorded, text};
use crate::wings::{self, Losses, Places, Raids};
use crate::commander::{self, Rests};
use crate::{Notes, Source, country};
use content_reader_defines::defines;
use naval_setup::SCALE;
use naval_setup::setup::{Boldness, Commander, Convoys, Design, Group, Harm, Headquarters, Mission, Nation, RepairPriority, TRAINED, TaskForce};
use recorded_content::RecordedStack;
use replay_data::rows::{ShipRow, TaskForceRow, tables};
use replay_derive::naval_mission_derive::fuel_fraction;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

const BALANCED: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Afloat {
    pub id: u64,
    pub force: u64,
    pub slot: u32,
    pub joins: i32,
    pub lines_up: Option<u32>,
    pub name: Option<String>,
    variant: u64,
    class: Option<String>,
    strength: i64,
    organisation: i64,
    crew: i64,
    experience: i64,
    pride: bool,
    damaged: bool,
    pub harm: Option<Harm>,
    pub medals: BTreeMap<String, i64>,
}

fn share(part: i64, whole: i64) -> i64 {
    i64::try_from(i128::from(part.clamp(0, whole)) * i128::from(SCALE) / i128::from(whole)).unwrap_or(SCALE)
}

impl Afloat {
    pub fn of(held: &Held<'_>, ship: &ShipRow, notes: &mut Notes) -> Option<Self> {
        let owner = held.row::<tables::TaskForces>(u128::from(ship.task_force)).and_then(|force| held.slot(force.roster_owner));
        let Some(slot) = owner else {
            notes.add("Some ships are left out because the recording does not name their country.");
            return None;
        };
        let model = held.model(ship.id);
        let Some(variant) = model.map(|model| model.variant).filter(|&variant| variant != 0) else {
            notes.add("Some ships are left out because the recording does not hold their design.");
            return None;
        };
        let most = model.and_then(|model| model.counter.as_ref());
        if most.is_none() {
            notes.add("The recording does not hold some ships' full strength, so they start undamaged.");
        }
        let countries = held.rows::<tables::CountryCounterInputs>();
        Some(Self {
            id: ship.id,
            force: ship.task_force,
            slot,
            joins: 0,
            lines_up: None,
            variant,
            class: class(held, ship, notes),
            name: recorded(&ship.name).and_then(|name| text(&name)),
            strength: most.map_or(SCALE, |most| share(ship.strength, most.maximum_strength.max(100))),
            organisation: most.map_or(SCALE, |most| share(ship.organisation, most.maximum_organisation.max(100))),
            crew: crew(ship, notes),
            experience: ship.experience,
            pride: countries.iter().any(|row| row.pride_of_the_fleet == ship.id),
            damaged: model.and_then(|model| recorded(&model.has_criticals)).is_some_and(|held| held != 0),
            harm: None,
            medals: BTreeMap::new(),
        })
    }
}

fn crew(ship: &ShipRow, notes: &mut Notes) -> i64 {
    let (Some(aboard), Some(needed)) = (recorded(&ship.acquired_manpower), recorded(&ship.required_manpower)) else {
        notes.add("The recording does not hold how many crew some ships had, so they are fully crewed.");
        return SCALE;
    };
    if needed > 0 { share(i64::from(aboard), i64::from(needed)) } else { SCALE }
}

fn class(held: &Held<'_>, ship: &ShipRow, notes: &mut Notes) -> Option<String> {
    let class = u32::try_from(ship.class_id).ok().filter(|&token| token != 0).and_then(|token| held.token(token));
    if class.is_none() {
        notes.add("The recording does not hold which class some ships were built as, so their modules decide.");
    }
    class
}

fn boldness(rule: i32) -> Option<Boldness> {
    usize::try_from(rule).ok().and_then(|rule| Boldness::ALL.get(rule)).copied()
}

fn repair(mode: i32) -> Option<RepairPriority> {
    usize::try_from(mode).ok().and_then(|mode| RepairPriority::ALL.get(mode)).copied()
}

pub fn deck(held: &Held<'_>, ship: u64) -> Option<u64> {
    held.model(ship)?.counter.as_ref().map(|counter| counter.carrier_air_base).filter(|&base| base != 0)
}

fn stance(held: &Held<'_>, ships: &[&Afloat], notes: &mut Notes) -> u8 {
    let decks: Vec<u64> = ships.iter().filter_map(|ship| deck(held, ship.id)).collect();
    if decks.is_empty() {
        return BALANCED;
    }
    let recorded = decks.iter().find_map(|&deck| held.row::<tables::AirSortieSpecialBases>(u128::from(deck))?.carrier_stance);
    recorded.and_then(|stance| u8::try_from(stance).ok()).unwrap_or_else(|| {
        notes.add("The recording does not hold the carriers' sortie stance, so it is balanced.");
        BALANCED
    })
}

fn most_experience(source: &Source<'_>) -> Option<i64> {
    let stack = RecordedStack::of(&source.facts.definitions)?;
    let read = || defines::read(&stack.content.layers)?.fixed5("NNavy", "NAVY_MAX_XP");
    engine_executable::executable_tables::scope(stack.tables, read).ok().filter(|&most| most > 0)
}

type Designs = BTreeMap<(u64, Option<String>), usize>;

fn groups(ships: &[&Afloat], designs: &Designs, most: Option<i64>, notes: &mut Notes) -> Vec<Group> {
    let mut groups: BTreeMap<_, Vec<Option<String>>> = BTreeMap::new();
    for ship in ships {
        let Some(&design) = designs.get(&(ship.variant, ship.class.clone())) else { continue };
        if ship.name.is_none() {
            notes.add("The recording does not hold some ships' own names, so they are numbered by design.");
        }
        if ship.damaged && ship.harm.is_none() {
            notes.add("Some ships have critical damage, but the recording holds the damaged parts only for ships in a battle, so none are marked.");
        }
        let experience = most.map_or(TRAINED, |most| share(ship.experience, most));
        let key = (design, Reverse((ship.pride, ship.strength, ship.organisation, ship.crew, experience)), ship.harm.clone(), ship.medals.clone());
        groups.entry(key).or_default().push(ship.name.clone());
    }
    let made = groups.into_iter().map(|((design, Reverse((pride, strength, organisation, crew, experience)), harm, medal_bonuses), names)| {
        let count = u32::try_from(names.len()).unwrap_or(u32::MAX);
        let mut names: Vec<String> = names.into_iter().flatten().collect();
        names.sort();
        Group { strength, organisation, crew, names, pride, medal_bonuses, harm, ..Group::fresh(design, count, experience) }
    });
    made.collect()
}

fn leaving(held: &Held<'_>, force: &TaskForceRow) -> bool {
    if force.route_count <= 0 {
        return false;
    }
    let sent = held.row::<tables::TaskForceMissions>(u128::from(force.id)).map_or(0, |row| row.current_region);
    let here = held.source.facts.definitions.province_strategic_region(force.province).ok().flatten();
    force.mission == 0 || (sent != 0 && here.is_some_and(|here| here != sent))
}

fn admiral(held: &Held<'_>, (name, force): (&str, u64), side: Option<u64>, rests: &Rests, notes: &mut Notes) -> Option<Commander> {
    let fleet = held.row::<tables::TaskForces>(u128::from(force)).and_then(|row| held.row::<tables::Fleets>(u128::from(row.fleet)));
    let Some(leader) = fleet.and_then(|row| recorded(&row.leader)) else {
        notes.add(format!("The recording does not hold {name}'s admiral, so it is under its side's."));
        return None;
    };
    (Some(leader).filter(|&leader| leader != 0) != side).then(|| commander::read(held, Some(leader), rests, notes))
}

fn force(held: &Held<'_>, id: u64, ships: &[&Afloat], (designs, commander, battle): (&Designs, Option<u64>, &Battle<'_>), most: Option<i64>, notes: &mut Notes) -> TaskForce {
    let first = ships.first();
    let held = battle.seen(held, first.map_or(0, |ship| ship.joins));
    let row = held.row::<tables::TaskForces>(u128::from(id));
    let orders = held.row::<tables::TaskForceCounterInputs>(u128::from(id));
    let sailing = held.row::<tables::NavalMissionTaskForces>(u128::from(id));
    let repairs = held.row::<tables::NavalRepairTaskForces>(u128::from(id)).and_then(|row| repair(row.repair_mode));
    let name = force_name(held, id).unwrap_or_else(|| "Unnamed task force".into());
    let leaving = row.is_some_and(|row| leaving(held, row));
    let task = row.and_then(|row| mission(row.mission)).or(leaving.then_some(Mission::NoMission));
    if task.is_none() {
        notes.add(format!("{name} is on no combat mission at this hour, so it starts on patrol."));
    }
    let risk = orders.and_then(|row| boldness(row.engagement_rule));
    if risk.is_none() {
        notes.add(format!("The recording does not hold {name}'s engagement risk, so it is medium."));
    }
    if repairs.is_none() {
        notes.add(format!("The recording does not hold {name}'s repair priority, so it is low."));
    }
    let fuel = battle.sources.and_then(|sources| ships.iter().find_map(|ship| sources.fuel(ship.id)));
    let fuel = fuel.or_else(|| sailing.map(|row| fuel_fraction(row.fuel, row.fuel_requested)));
    if fuel.is_none() {
        notes.add(format!("The recording does not hold {name}'s fuel, so it is full."));
    }
    if orders.is_none() {
        notes.add(format!("The recording does not hold {name}'s supply, so it is full."));
    }
    TaskForce {
        mission: task.unwrap_or_default(),
        risk: risk.unwrap_or_default(),
        stance: stance(held, ships, notes),
        fuel: fuel.unwrap_or(SCALE),
        supply: orders.map_or(SCALE, |row| row.received_supply_ratio),
        arrives: first.map_or(0, |ship| ship.joins),
        lines_up: first.and_then(|ship| ship.lines_up),
        repair: repairs.unwrap_or_default(),
        efficiency: SCALE,
        admiral: admiral(held, (&name, id), commander, &battle.rests, notes),
        leaving,
        ordered_out: battle.ordered_out.get(&id).copied(),
        identity: Some(id),
        ships: groups(ships, designs, most, notes),
        name,
    }
}

fn headquarters(held: &Held<'_>, ships: &[Afloat], slot: u32, sources: Option<&Sources>) -> Vec<Headquarters> {
    let forces: BTreeSet<u64> = ships.iter().filter(|ship| ship.slot == slot).map(|ship| ship.force).collect();
    let missions = forces.iter().filter_map(|&force| held.row::<tables::NavalMissionTaskForces>(u128::from(force)));
    let mut admirals: BTreeSet<u32> = missions.flat_map(|row| row.headquarters.iter().filter_map(|reference| u32::try_from(reference >> 32).ok())).collect();
    admirals.extend(sources.map(|sources| sources.headquarters(held, slot)).unwrap_or_default());
    let leaders = held.rows::<tables::UnitLeaders>().iter().filter(|row| row.kind == KIND_NAVY && admirals.contains(&row.character_id));
    leaders
        .map(|row| {
            let [attack, defence, maneuvering, coordination] = row.components;
            Headquarters { attack, defence, maneuvering, coordination }
        })
        .collect()
}

#[derive(Default)]
pub struct Battle<'a> {
    pub countries: Vec<u32>,
    pub convoys: BTreeMap<u32, BTreeMap<u32, u32>>,
    pub region: Option<u32>,
    pub raids: Raids,
    pub places: Option<Places>,
    pub entries: Option<&'a Entries>,
    pub lost: Losses,
    pub interceptions: Option<&'a Interceptions>,
    pub sources: Option<&'a Sources>,
    pub ordered_out: BTreeMap<u64, u32>,
    pub rests: Rests,
    pub joined: Option<&'a BTreeMap<i32, Held<'a>>>,
}

impl Battle<'_> {
    pub fn seen<'h>(&'h self, start: &'h Held<'h>, joins: i32) -> &'h Held<'h> {
        self.joined.and_then(|joined| joined.get(&joins)).unwrap_or(start)
    }
}

pub fn nations(held: &Held<'_>, ships: &[Afloat], battle: &Battle<'_>, admiral: Option<u64>, notes: &mut Notes) -> Vec<Nation> {
    let flown = wings::flown(held, ships, battle, notes);
    let mut slots: Vec<u32> = Vec::new();
    let present = ships.iter().map(|ship| ship.slot).chain(battle.convoys.keys().copied()).chain(flown.keys().copied());
    for slot in battle.countries.iter().copied().chain(present) {
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    let most = most_experience(&held.source);
    if most.is_none() && !ships.is_empty() {
        notes.add("The recording does not hold how experienced a crew can become, so its ships are set to trained.");
    }
    let mut nations = Vec::with_capacity(slots.len());
    for slot in slots {
        let Some(tag) = held.tag(slot) else {
            notes.add("One country is left out because the recording does not hold its tag.");
            continue;
        };
        let (doctrine, other_doctrines) = country::doctrines(held, slot, notes);
        let ideas = country::ideas(held, slot, notes);
        let mut made = Nation {
            technologies: country::technologies(held, slot, notes),
            doctrine,
            other_doctrines,
            targets: country::targets(held, &ideas, notes),
            ideas,
            bonuses: country::bonuses(held, slot, notes),
            designs: Vec::new(),
            forces: Vec::new(),
            planes: flown.get(&slot).cloned().unwrap_or_default(),
            headquarters: headquarters(held, ships, slot, battle.sources),
            convoys: battle.convoys.get(&slot).into_iter().flatten().map(|(&arrives, &count)| Convoys { count, arrives, ..Convoys::default() }).collect(),
            tag,
        };
        let mut known = Designs::new();
        let mut forces: Vec<((u64, i32, Option<u32>), Vec<&Afloat>)> = Vec::new();
        for ship in ships.iter().filter(|ship| ship.slot == slot) {
            let built = (ship.variant, ship.class.clone());
            if !known.contains_key(&built)
                && let Some(design) = country::design(battle.seen(held, ship.joins), ship.variant, notes)
            {
                known.insert(built, made.designs.len());
                made.designs.push(Design { name: made.unused_name(&design.name), built_as: ship.class.clone(), ..design });
            }
            let key = (ship.force, ship.joins, ship.lines_up);
            match forces.iter_mut().find(|(held, _)| *held == key) {
                Some((_, sailing)) => sailing.push(ship),
                None => forces.push((key, vec![ship])),
            }
        }
        made.forces = forces.iter().map(|((id, ..), ships)| force(held, *id, ships, (&known, admiral, battle), most, notes)).collect();
        nations.push(made);
    }
    nations
}
