use crate::Notes;
use crate::country::design;
use crate::hour::{Held, recorded, text};
use crate::ships::{Afloat, deck};
use content_reader_defines::defines::{self, Defines};
use content_reader_key_names::equipment::Database;
use naval_loadout::planes;
use naval_setup::SCALE;
use naval_setup::setup::AirGroup;
use recorded_content::RecordedStack;
use replay_data::rows::{AIR_MENU_FIGHTER_FLAGS, Recorded, VariantDefinitionRow, VariantStatsRow, tables};
use std::collections::BTreeMap;
use std::sync::Arc;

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

struct Works {
    stack: Arc<RecordedStack>,
    parts: (Arc<Database>, Defines),
}

impl Works {
    fn of(held: &Held<'_>) -> Option<Self> {
        let stack = RecordedStack::of(&held.source.facts.definitions)?;
        let layers = &stack.content.layers;
        let read = || Ok::<_, std::io::Error>((Database::shared_complete(layers, defines::read)?, defines::read(layers)?));
        let parts = engine_executable::executable_tables::scope(stack.tables, read).ok()?;
        Some(Self { stack, parts })
    }

    fn build(&self, held: &Held<'_>, variant: u64, notes: &mut Notes) -> Option<AirGroup> {
        let made = design(held, variant, notes)?;
        let (database, defines) = &self.parts;
        let build = || planes::group(database, defines, &made.name, &made.hull, &made.modules, &made.upgrades);
        engine_executable::executable_tables::scope(self.stack.tables, build).ok()
    }
}

pub fn flown(held: &Held<'_>, ships: &[Afloat], landed: &[u64], notes: &mut Notes) -> BTreeMap<u32, Vec<AirGroup>> {
    let decks: BTreeMap<u64, Option<&String>> = ships.iter().filter_map(|ship| Some((deck(held, ship.id)?, ship.name.as_ref()))).collect();
    let mut flown: BTreeMap<u32, Vec<AirGroup>> = BTreeMap::new();
    if decks.is_empty() && landed.is_empty() {
        return flown;
    }
    let indices = indices(held);
    let works = Works::of(held);
    let mut built: BTreeMap<u64, Option<AirGroup>> = BTreeMap::new();
    let equipment = held.noted::<tables::WingEquipment>("the planes in each air wing", notes);
    for wing in held.noted::<tables::AirWings>("air wings", notes) {
        let deck = decks.get(&wing.air_base);
        if wing.planes <= 0 || !(deck.is_some() || landed.contains(&wing.id)) {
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
            let fighter = plane.classifier_flags & AIR_MENU_FIGHTER_FLAGS != 0;
            let made = built.entry(plane.id).or_insert_with(|| works.as_ref()?.build(held, plane.id, notes)).as_ref();
            let made = made.map(|made| {
                let AirGroup { strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection, .. } = made;
                [strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection].map(|value| *value)
            });
            let mut values = indices.map(|index| index.and_then(|index| stat(held, plane, index)));
            for (at, value) in values.iter_mut().enumerate() {
                let worked = made.map(|made| made[at]);
                *value = if fighter { value.or(worked) } else { worked.or(*value) };
            }
            if values.contains(&None) {
                notes.add("Some planes' stats are neither in the recording nor in these files, so those stats are zero.");
            }
            if made.is_some() && !fighter {
                notes.add("Naval strike stats are worked out from each plane's modules, without its designer's improvements.");
            }
            let [strike_attack, strike_targeting, air_attack, air_defence, agility, speed, surface_detection, submarine_detection] =
                values.map(Option::unwrap_or_default);
            let name = recorded(&wing.name).and_then(|name| text(&name)).or_else(|| held.design_name(plane));
            flown.entry(slot).or_default().push(AirGroup {
                name: name.unwrap_or_else(|| "Unnamed air wing".into()),
                planes: if flying.len() == 1 { wing.planes } else { i32::try_from(row.amount_raw / SCALE).unwrap_or(i32::MAX) },
                fighter,
                carrier: deck.is_some(),
                aboard: deck.copied().flatten().cloned(),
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
