use crate::Notes;
use crate::hour::{Held, recorded, text};
use game_model::leader_career::{KIND_NAVY, portrait_category};
use content_reader_defines::defines;
use naval_setup::setup::Commander;
use recorded_content::RecordedStack;
use replay_data::rows::{NavalMissionCommanderRow, PORTRAIT_LARGE, Recorded, UnitLeaderRow, portrait_entry, tables};
use std::collections::{BTreeMap, BTreeSet};

pub type Rests = BTreeMap<u64, Option<u32>>;

fn command(held: &Held<'_>, leader: u128) -> [u32; 2] {
    let led = |fleet: u64| held.row::<tables::Fleets>(u128::from(fleet)).and_then(|row| recorded(&row.leader)).map(u128::from) == Some(leader);
    let detached = |force: u64| held.row::<tables::TaskForceCounterInputs>(u128::from(force)).is_some_and(|row| row.detached_activity != 0);
    let mut ships: BTreeMap<u64, u32> = held.rows::<tables::TaskForces>().iter().filter(|force| led(force.fleet)).map(|force| (force.id, 0)).collect();
    for ship in held.rows::<tables::Ships>() {
        if let Some(count) = ships.get_mut(&ship.task_force) {
            *count += 1;
        }
    }
    [ships.values().sum(), u32::try_from(ships.iter().filter(|&(&force, &count)| count > 0 && !detached(force)).count()).unwrap_or(u32::MAX)]
}

fn cooldown(held: &Held<'_>) -> Option<u32> {
    let stack = RecordedStack::of(&held.source.facts.definitions)?;
    let days = || defines::read(&stack.content.layers)?.int32("NMilitary", "UNIT_LEADER_MODIFIER_COOLDOWN_ON_GROUP_CHANGE");
    let days = engine_executable::executable_tables::scope(stack.tables, days).ok()?;
    u32::try_from(days).ok()?.checked_mul(24)
}

pub fn resting(rows: &[NavalMissionCommanderRow]) -> impl Iterator<Item = (u64, bool)> + '_ {
    rows.iter().filter(|row| row.source == 0).map(|row| (row.reference, row.coordination == Some(0)))
}

fn rests(held: &Held<'_>, leader: u64, told: &Rests, notes: &mut Notes) -> u32 {
    let now = || resting(held.rows::<tables::NavalMissionCommanders>()).any(|(held, rests)| held == leader && rests);
    let hours = match told.get(&leader) {
        Some(Some(hour)) => Some(*hour),
        Some(None) => cooldown(held),
        None => now().then(|| cooldown(held)).unwrap_or(Some(0)),
    };
    hours.unwrap_or_else(|| {
        notes.add("The recording's settings could not be read, so an admiral who just changed fleets already gives bonuses.");
        0
    })
}

fn described(held: &Held<'_>, row: &UnitLeaderRow, notes: &mut Notes) -> Commander {
    let character = held.row::<tables::Characters>(u128::from(row.character_id));
    let name = character.and_then(|row| text(&row.name).or_else(|| text(&row.token).map(|token| held.spelled(&token))));
    if name.is_none() {
        notes.add("The recording does not hold some admirals' names.");
    }
    if row.skill_valid == 0 {
        notes.add("The recording does not hold some admirals' level, so it is zero.");
    }
    let portraits = held.row::<tables::CharacterPortraits>(u128::from(row.character_id));
    let portrait = portraits
        .and_then(|row| portrait_entry(&row.portraits, portrait_category(KIND_NAVY), PORTRAIT_LARGE))
        .filter(|entry| entry.is_set != 0)
        .and_then(|entry| text(&entry.identity).map(|identity| dataset::art::portrait(entry.kind, &identity, "").handle.to_string()));
    let [attack, defence, maneuvering, coordination] = row.components;
    let [fleet_ships, fleet_task_forces] = command(held, row.key());
    let traits = held.noted::<tables::UnitLeaderTraits>("admiral traits", notes);
    Commander {
        token: character.and_then(|row| text(&row.token)),
        name: name.unwrap_or_else(|| "Unnamed admiral".into()),
        portrait,
        level: if row.skill_valid == 0 { 0 } else { row.skill_level },
        experience: row.experience.max(0),
        fleet_ships,
        fleet_task_forces,
        rests: 0,
        attack,
        defence,
        maneuvering,
        coordination,
        traits: traits.iter().filter(|held| u128::from(held.leader_reference) == row.key()).filter_map(|held| text(&held.token)).collect(),
    }
}

pub fn read(held: &Held<'_>, leader: Option<u64>, told: &Rests, notes: &mut Notes) -> Commander {
    let Some(handle) = leader.filter(|&leader| leader != 0) else { return Commander::default() };
    let Some(row) = held.row::<tables::UnitLeaders>(u128::from(handle)) else {
        notes.add("The recording names an admiral it does not describe, so there is no admiral.");
        return Commander::default();
    };
    Commander { rests: rests(held, handle, told, notes), ..described(held, row, notes) }
}

fn shown(row: &UnitLeaderRow) -> bool {
    matches!(row.visible_state, Recorded::Value(Some(UnitLeaderRow::NO_ROLE | UnitLeaderRow::EMPTY_VISIBLE)))
        || recorded(&row.formation_reference).is_some_and(|formation| formation != 0)
}

pub fn roster(held: &Held<'_>, slots: &BTreeSet<u32>, notes: &mut Notes) -> Vec<Commander> {
    let leaders = held.noted::<tables::UnitLeaders>("admirals", notes).iter();
    let serving = leaders.filter(|row| row.kind == KIND_NAVY && row.captured == 0 && held.slot(row.owner).is_some_and(|slot| slots.contains(&slot)));
    let (serving, hidden): (Vec<_>, Vec<_>) = serving.partition(|row| shown(row));
    if !hidden.is_empty() {
        notes.add("Some admirals are left out because the recording does not settle whether the game shows them.");
    }
    let mut admirals: Vec<Commander> = serving.into_iter().map(|row| described(held, row, notes)).collect();
    admirals.sort_by(|a, b| b.level.cmp(&a.level).then_with(|| a.name.cmp(&b.name)));
    admirals
}
