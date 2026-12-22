use crate::fleets::{force_name, mission};
use crate::hour::{Held, recorded, text};
use crate::{Notes, Source, country, wings};
use content_reader_defines::defines;
use naval_setup::SCALE;
use naval_setup::setup::{Boldness, Design, Group, Nation, RepairPriority, TRAINED, TaskForce};
use recorded_content::RecordedStack;
use replay_data::rows::{ShipRow, tables};
use replay_derive::naval_mission_derive::fuel_fraction;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

const BALANCED: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Afloat {
    pub id: u64,
    pub force: u64,
    pub slot: u32,
    pub arrives: i32,
    pub name: Option<String>,
    variant: u64,
    strength: i64,
    organisation: i64,
    experience: i64,
    pride: bool,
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
        if model.and_then(|model| recorded(&model.has_criticals)).is_some_and(|held| held != 0) {
            notes.add("Some ships have critical damage, but the recording does not hold which parts, so none are marked.");
        }
        let countries = held.rows::<tables::CountryCounterInputs>();
        Some(Self {
            id: ship.id,
            force: ship.task_force,
            slot,
            arrives: 0,
            variant,
            name: recorded(&ship.name).and_then(|name| text(&name)),
            strength: most.map_or(SCALE, |most| share(ship.strength, most.maximum_strength.max(100))),
            organisation: most.map_or(SCALE, |most| share(ship.organisation, most.maximum_organisation.max(100))),
            experience: ship.experience,
            pride: countries.iter().any(|row| row.pride_of_the_fleet == ship.id),
        })
    }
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

fn groups(ships: &[&Afloat], designs: &BTreeMap<u64, usize>, most: Option<i64>, notes: &mut Notes) -> Vec<Group> {
    let mut groups: BTreeMap<_, Vec<Option<String>>> = BTreeMap::new();
    for ship in ships {
        let Some(&design) = designs.get(&ship.variant) else { continue };
        if ship.name.is_none() {
            notes.add("The recording does not hold some ships' own names, so they are numbered by design.");
        }
        let experience = most.map_or(TRAINED, |most| share(ship.experience, most));
        let key = (design, Reverse((ship.pride, ship.strength, ship.organisation, experience)));
        groups.entry(key).or_default().push(ship.name.clone());
    }
    let made = groups.into_iter().map(|((design, Reverse((pride, strength, organisation, experience))), names)| {
        let count = u32::try_from(names.len()).unwrap_or(u32::MAX);
        let mut names: Vec<String> = names.into_iter().flatten().collect();
        names.sort();
        Group { design, count, strength, organisation, experience, names, damage: BTreeMap::new(), pride }
    });
    made.collect()
}

fn force(held: &Held<'_>, id: u64, ships: &[&Afloat], designs: &BTreeMap<u64, usize>, most: Option<i64>, notes: &mut Notes) -> TaskForce {
    let row = held.row::<tables::TaskForces>(u128::from(id));
    let orders = held.row::<tables::TaskForceCounterInputs>(u128::from(id));
    let sailing = held.row::<tables::NavalMissionTaskForces>(u128::from(id));
    let repairs = held.row::<tables::NavalRepairTaskForces>(u128::from(id)).and_then(|row| repair(row.repair_mode));
    let name = force_name(held, id).unwrap_or_else(|| "Unnamed task force".into());
    let task = row.and_then(|row| mission(row.mission));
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
    if sailing.is_none() {
        notes.add(format!("The recording does not hold {name}'s fuel, so it is full."));
    }
    if orders.is_none() {
        notes.add(format!("The recording does not hold {name}'s supply, so it is full."));
    }
    TaskForce {
        mission: task.unwrap_or_default(),
        risk: risk.unwrap_or_default(),
        stance: stance(held, ships, notes),
        fuel: sailing.map_or(SCALE, |row| fuel_fraction(row.fuel, row.fuel_requested)),
        supply: orders.map_or(SCALE, |row| row.received_supply_ratio),
        arrives: ships.first().map_or(0, |ship| ship.arrives),
        repair: repairs.unwrap_or_default(),
        efficiency: SCALE,
        ships: groups(ships, designs, most, notes),
        name,
    }
}

pub fn nations(held: &Held<'_>, ships: &[Afloat], convoys: &BTreeSet<u32>, landed: &[u64], notes: &mut Notes) -> Vec<Nation> {
    let flown = wings::flown(held, ships, landed, notes);
    let mut slots: Vec<u32> = Vec::new();
    for slot in ships.iter().map(|ship| ship.slot).chain(convoys.iter().copied()).chain(flown.keys().copied()) {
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
        let mut made = Nation {
            technologies: country::technologies(held, slot, notes),
            doctrine: country::doctrine(held, slot, notes),
            ideas: country::ideas(held, slot, notes),
            bonuses: country::bonuses(held, slot, notes),
            designs: Vec::new(),
            forces: Vec::new(),
            planes: flown.get(&slot).cloned().unwrap_or_default(),
            tag,
        };
        let mut known: BTreeMap<u64, usize> = BTreeMap::new();
        let mut forces: Vec<((u64, i32), Vec<&Afloat>)> = Vec::new();
        for ship in ships.iter().filter(|ship| ship.slot == slot) {
            if !known.contains_key(&ship.variant)
                && let Some(design) = country::design(held, ship.variant, notes)
            {
                known.insert(ship.variant, made.designs.len());
                made.designs.push(Design { name: made.unused_name(&design.name), ..design });
            }
            let key = (ship.force, ship.arrives);
            match forces.iter_mut().find(|(held, _)| *held == key) {
                Some((_, sailing)) => sailing.push(ship),
                None => forces.push((key, vec![ship])),
            }
        }
        made.forces = forces.iter().map(|((id, _), ships)| force(held, *id, ships, &known, most, notes)).collect();
        nations.push(made);
    }
    nations
}
