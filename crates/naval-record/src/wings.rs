use crate::Notes;
use crate::hour::{Held, recorded, text};
use crate::ships::{Afloat, deck};
use naval_setup::SCALE;
use naval_setup::setup::AirGroup;
use replay_data::rows::{AIR_MENU_FIGHTER_FLAGS, Recorded, VariantDefinitionRow, VariantStatsRow, tables};
use std::collections::{BTreeMap, BTreeSet};

const STATS: [&str; 8] = [
    "naval_strike_attack",
    "naval_strike_targetting",
    "air_attack",
    "air_defence",
    "air_agility",
    "maximum_speed",
    "surface_detection",
    "sub_detection",
];

fn indices(held: &Held<'_>) -> [Option<u32>; 8] {
    let definitions = &held.source.facts.definitions;
    let mut found = [None; 8];
    for (index, stat) in (0_u32..).zip(definitions.equipment_stats()) {
        if let Ok(Some(stat)) = stat
            && let Some(at) = STATS.iter().position(|name| *name == stat.keyword)
        {
            found[at] = Some(index);
        }
    }
    found
}

fn stat(held: &Held<'_>, plane: &VariantDefinitionRow, index: u32) -> Option<i64> {
    if let Some(lane) = VariantStatsRow::LANE_STATS.iter().position(|&held| held == index) {
        return held.row::<tables::VariantStats>(u128::from(plane.id))?.values[lane];
    }
    let Recorded::Value(state) = &plane.design else { return None };
    state.stat_cache.iter().find(|entry| entry.index == index).map(|entry| entry.value)
}

pub fn flown(held: &Held<'_>, ships: &[Afloat], landed: &[u64], notes: &mut Notes) -> BTreeMap<u32, Vec<AirGroup>> {
    let decks: BTreeSet<u64> = ships.iter().filter_map(|ship| deck(held, ship.id)).collect();
    let mut flown: BTreeMap<u32, Vec<AirGroup>> = BTreeMap::new();
    if decks.is_empty() && landed.is_empty() {
        return flown;
    }
    let indices = indices(held);
    let equipment = held.noted::<tables::WingEquipment>("the planes in each air wing", notes);
    for wing in held.noted::<tables::AirWings>("air wings", notes) {
        let carrier = decks.contains(&wing.air_base);
        if wing.planes <= 0 || !(carrier || landed.contains(&wing.id)) {
            continue;
        }
        let Some(slot) = held.slot(wing.owner) else {
            notes.add("Some air wings are left out because the recording does not name their country.");
            continue;
        };
        let flying: Vec<_> = equipment.iter().filter(|row| row.wing == wing.id && row.amount_raw > 0).collect();
        if flying.is_empty() {
            notes.add("Some air wings are left out because the recording does not hold their planes.");
        }
        for row in &flying {
            let Some(plane) = held.row::<tables::VariantDefinitions>(u128::from(row.variant)) else {
                notes.add("Some air wings are left out because the recording does not hold their design.");
                continue;
            };
            let values = indices.map(|index| index.and_then(|index| stat(held, plane, index)));
            if values.contains(&None) {
                notes.add("The recording does not hold some planes' stats, so those stats are zero.");
            }
            let [strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection] =
                values.map(Option::unwrap_or_default);
            let name = recorded(&wing.name).and_then(|name| text(&name)).or_else(|| held.design_name(plane));
            flown.entry(slot).or_default().push(AirGroup {
                name: name.unwrap_or_else(|| "Unnamed air wing".into()),
                planes: if flying.len() == 1 { wing.planes } else { i32::try_from(row.amount_raw / SCALE).unwrap_or(i32::MAX) },
                fighter: plane.classifier_flags & AIR_MENU_FIGHTER_FLAGS != 0,
                carrier,
                patrol: false,
                surface_detection,
                submarine_detection,
                equipment: held.token(plane.equipment_token),
                strike_attack,
                strike_targeting,
                air_attack,
                air_defence,
                agility,
                speed,
            });
        }
    }
    flown
}
