use crate::Notes;
use crate::hour::{Held, recorded, text};
use game_model::leader_career::{KIND_NAVY, portrait_category};
use naval_setup::setup::Commander;
use replay_data::rows::{PORTRAIT_LARGE, Recorded, UnitLeaderRow, portrait_entry, tables};
use std::collections::BTreeSet;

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
    let traits = held.noted::<tables::UnitLeaderTraits>("admiral traits", notes);
    Commander {
        token: character.and_then(|row| text(&row.token)),
        name: name.unwrap_or_else(|| "Unnamed admiral".into()),
        portrait,
        level: if row.skill_valid == 0 { 0 } else { row.skill_level },
        attack,
        defence,
        maneuvering,
        coordination,
        traits: traits.iter().filter(|held| u128::from(held.leader_reference) == row.key()).filter_map(|held| text(&held.token)).collect(),
    }
}

pub fn read(held: &Held<'_>, leader: Option<u64>, notes: &mut Notes) -> Commander {
    let Some(handle) = leader.filter(|&leader| leader != 0) else { return Commander::default() };
    let Some(row) = held.row::<tables::UnitLeaders>(u128::from(handle)) else {
        notes.add("The recording names an admiral it does not describe, so there is no admiral.");
        return Commander::default();
    };
    described(held, row, notes)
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
