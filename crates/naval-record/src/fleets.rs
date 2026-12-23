use crate::hour::{self, Held, recorded, text};
use crate::ships::{Afloat, Battle, nations};
use crate::{Notes, Read, Source, commander};
use naval_setup::setup::{Mission, Side};
use replay_data::rows::{TaskForceRow, tables};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetChoice {
    pub id: u64,
    pub tag: String,
    pub country: String,
    pub name: String,
    pub fleet: Option<String>,
    pub mission: Option<Mission>,
    pub ships: Vec<(String, u32)>,
    pub region: Option<String>,
}

pub fn mission(recorded: u32) -> Option<Mission> {
    match recorded {
        1 => Some(Mission::Patrol),
        2 => Some(Mission::StrikeForce),
        3 => Some(Mission::ConvoyRaiding),
        4 => Some(Mission::ConvoyEscort),
        _ => None,
    }
}

pub fn force_name(held: &Held<'_>, force: u64) -> Option<String> {
    recorded(&held.row::<tables::TaskForceCounterInputs>(u128::from(force))?.name).and_then(|name| text(&name))
}

fn region(held: &Held<'_>, force: &TaskForceRow) -> Option<String> {
    let recorded = held.row::<tables::TaskForceMissions>(u128::from(force.id)).map(|row| row.current_region).filter(|&region| region != 0);
    let region = recorded.or_else(|| {
        let province = Some(force.province).filter(|&province| province != 0)?;
        held.source.facts.definitions.province_strategic_region(province).ok().flatten()
    })?;
    Some(held.region_name(region))
}

pub fn fleets(source: &Source<'_>, hour: i32) -> Read<Vec<FleetChoice>> {
    let mut notes = Notes::default();
    let held = match Held::read(*source, hour, &[hour::FLEETS]) {
        Ok(held) => held,
        Err(refusal) => {
            notes.add(hour::unread(&refusal));
            return notes.with(Vec::new());
        }
    };
    let mut classes: BTreeMap<u64, BTreeMap<String, u32>> = BTreeMap::new();
    let mut names: BTreeMap<u64, String> = BTreeMap::new();
    for ship in held.noted::<tables::Ships>("ships", &mut notes) {
        let variant = held.model(ship.id).map_or(0, |model| model.variant);
        let name = names.entry(variant).or_insert_with(|| {
            let design = held.row::<tables::VariantDefinitions>(u128::from(variant)).and_then(|row| held.design_name(row));
            design.unwrap_or_else(|| "Unknown design".into())
        });
        *classes.entry(ship.task_force).or_default().entry(name.clone()).or_default() += 1;
    }
    let mut choices = Vec::new();
    for force in held.noted::<tables::TaskForces>("task forces", &mut notes) {
        let Some(ships) = classes.remove(&force.id) else { continue };
        let Some((slot, tag)) = held.slot(force.roster_owner).and_then(|slot| Some((slot, held.tag(slot)?))) else {
            notes.add("Some task forces are left out because the recording does not name their country.");
            continue;
        };
        let mut ships: Vec<(String, u32)> = ships.into_iter().collect();
        ships.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let fleet = held.row::<tables::Fleets>(u128::from(force.fleet));
        choices.push(FleetChoice {
            id: force.id,
            country: held.country_name(slot, &tag),
            tag,
            name: force_name(&held, force.id).unwrap_or_else(|| "Unnamed task force".into()),
            fleet: fleet.and_then(|row| recorded(&row.name)).and_then(|name| text(&name)),
            mission: mission(force.mission),
            ships,
            region: region(&held, force),
        });
    }
    choices.sort_by(|a, b| (&a.country, &a.fleet, &a.name, a.id).cmp(&(&b.country, &b.fleet, &b.name, b.id)));
    notes.with(choices)
}

pub fn side(source: &Source<'_>, hour: i32, ids: &[u64]) -> Read<Side> {
    let mut notes = Notes::default();
    let held = match Held::read(*source, hour, &[hour::SIDE]) {
        Ok(held) => held,
        Err(refusal) => {
            notes.add(hour::unread(&refusal));
            return notes.with(Side::default());
        }
    };
    let wanted: BTreeSet<u64> = ids.iter().copied().collect();
    if wanted.iter().any(|&force| held.row::<tables::TaskForces>(u128::from(force)).is_none()) {
        notes.add("Some of these task forces do not exist at this hour, so they are left out.");
    }
    let ships: Vec<Afloat> = held
        .noted::<tables::Ships>("ships", &mut notes)
        .iter()
        .filter(|ship| wanted.contains(&ship.task_force))
        .filter_map(|ship| Afloat::of(&held, ship, &mut notes))
        .collect();
    let leaders = ids.iter().filter_map(|&force| {
        let fleet = held.row::<tables::TaskForces>(u128::from(force))?.fleet;
        recorded(&held.row::<tables::Fleets>(u128::from(fleet))?.leader).filter(|&leader| leader != 0)
    });
    let leaders: Vec<u64> = leaders.collect();
    if leaders.iter().any(|leader| Some(leader) != leaders.first()) {
        notes.add("These task forces have different admirals, so the first task force's admiral commands.");
    }
    let commander = commander::read(&held, leaders.first().copied(), &mut notes);
    let nations = nations(&held, &ships, &Battle::default(), leaders.first().copied(), &mut notes);
    let admirals = commander::roster(&held, &ships.iter().map(|ship| ship.slot).collect(), &mut notes);
    unmeasured(&mut notes);
    notes.with(Side { nations, commander, admirals, ..Side::default() })
}

pub fn unmeasured(notes: &mut Notes) {
    notes.add("The recording has no single radar, decryption, mine, air superiority or dominance figure for a side, so they start at their usual values.");
    notes.add("The recording has no mission efficiency for a task force, so it starts at full.");
}
