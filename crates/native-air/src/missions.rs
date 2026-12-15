use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use game_model::air_missions::{MISSION_KEYS, MISSIONS as MISSION_COUNT};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

pub const WINGS: ColumnSpec = ColumnSpec::new("wings", CellKind::Value, "Registered air wings of this country flying in this strategic region").label("Wings").unit("Wings");

const MISSION_SPECS: [ColumnSpec; MISSION_COUNT] = [
    ColumnSpec::new("m0", CellKind::Value, "Aircraft flying air mission 1 in this region").label("Air Mission 1").unit("Aircraft"),
    ColumnSpec::new("m1", CellKind::Value, "Aircraft flying air mission 2 in this region").label("Air Mission 2").unit("Aircraft"),
    ColumnSpec::new("m2", CellKind::Value, "Aircraft flying air mission 3 in this region").label("Air Mission 3").unit("Aircraft"),
    ColumnSpec::new("m3", CellKind::Value, "Aircraft flying air mission 4 in this region").label("Air Mission 4").unit("Aircraft"),
    ColumnSpec::new("m4", CellKind::Value, "Aircraft flying air mission 5 in this region").label("Air Mission 5").unit("Aircraft"),
    ColumnSpec::new("m5", CellKind::Value, "Aircraft flying air mission 6 in this region").label("Air Mission 6").unit("Aircraft"),
    ColumnSpec::new("m6", CellKind::Value, "Aircraft flying air mission 7 in this region").label("Air Mission 7").unit("Aircraft"),
    ColumnSpec::new("m7", CellKind::Value, "Aircraft flying air mission 8 in this region").label("Air Mission 8").unit("Aircraft"),
    ColumnSpec::new("m8", CellKind::Value, "Aircraft flying air mission 9 in this region").label("Air Mission 9").unit("Aircraft"),
    ColumnSpec::new("m9", CellKind::Value, "Aircraft flying air mission 10 in this region").label("Air Mission 10").unit("Aircraft"),
    ColumnSpec::new("m10", CellKind::Value, "Aircraft flying air mission 11 in this region").label("Air Mission 11").unit("Aircraft"),
    ColumnSpec::new("m11", CellKind::Value, "Aircraft flying air mission 12 in this region").label("Air Mission 12").unit("Aircraft"),
    ColumnSpec::new("m12", CellKind::Value, "Aircraft flying air mission 13 in this region").label("Air Mission 13").unit("Aircraft"),
    ColumnSpec::new("m13", CellKind::Value, "Aircraft flying air mission 14 in this region").label("Air Mission 14").unit("Aircraft"),
    ColumnSpec::new("m14", CellKind::Value, "Aircraft flying air mission 15 in this region").label("Air Mission 15").unit("Aircraft"),
    ColumnSpec::new("m15", CellKind::Value, "Aircraft flying air mission 16 in this region").label("Air Mission 16").unit("Aircraft"),
    ColumnSpec::new("m16", CellKind::Value, "Aircraft flying air mission 17 in this region").label("Air Mission 17").unit("Aircraft"),
    ColumnSpec::new("m17", CellKind::Value, "Aircraft flying air mission 18 in this region").label("Air Mission 18").unit("Aircraft"),
];

pub const COLUMNS: [ColumnSpec; 2 + MISSION_COUNT] = [
    NAME,
    WINGS,
    MISSION_SPECS[0],
    MISSION_SPECS[1],
    MISSION_SPECS[2],
    MISSION_SPECS[3],
    MISSION_SPECS[4],
    MISSION_SPECS[5],
    MISSION_SPECS[6],
    MISSION_SPECS[7],
    MISSION_SPECS[8],
    MISSION_SPECS[9],
    MISSION_SPECS[10],
    MISSION_SPECS[11],
    MISSION_SPECS[12],
    MISSION_SPECS[13],
    MISSION_SPECS[14],
    MISSION_SPECS[15],
    MISSION_SPECS[16],
    MISSION_SPECS[17],
];

pub static MISSIONS: Descriptor = Descriptor {
    name: "air.missions",
    version: 1,
    title: "Air missions",
    shape: Shape::Table,
    key: "One row per (country, strategic region) with registered air wings (TAG#slot/<region>)",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while TagHolders or AirMissionCounts is not complete; strategic region names come from the recording's strategic region definitions and names, falling back to Region <id> as partial with why when missing; a mission no wing in the region flies holds zero aircraft; rows whose slot has no holder are counted as unplaced",
};

const COUNT_FIELDS: [&str; 1 + MISSION_COUNT] = [
    "wings",
    "mission_0",
    "mission_1",
    "mission_2",
    "mission_3",
    "mission_4",
    "mission_5",
    "mission_6",
    "mission_7",
    "mission_8",
    "mission_9",
    "mission_10",
    "mission_11",
    "mission_12",
    "mission_13",
    "mission_14",
    "mission_15",
    "mission_16",
    "mission_17",
];

pub static DATASET: Dataset = Dataset {
    descriptor: &MISSIONS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::AirMissionCounts, columns: &COUNT_FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(AirMissions::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const WINGS_MISSING: &str = "Wing count was not recorded at this hour";
const UNPLACED_WHY: &str = "Some air mission counts could not be placed on a country because who holds a tag is not known at this hour";

fn state_columns(names: &Names) -> Vec<Column> {
    let mut cols = Vec::with_capacity(COLUMNS.len());
    cols.push(Column::new(NAME.key, "Region"));
    cols.push(Column::new(WINGS.key, WINGS.label).format(Format::Integer));
    for (bit, spec) in MISSION_SPECS.iter().enumerate() {
        let label = names
            .get(MISSION_KEYS[bit])
            .ok()
            .flatten()
            .filter(|label| !label.trim().is_empty())
            .unwrap_or_else(|| spec.label.to_owned());
        cols.push(Column::new(spec.key, label).format(Format::Integer));
    }
    cols
}

fn partial_region_name(region: u32, why: &str) -> TextValue {
    let why = reason(why);
    match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: why, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(why),
    }
}

pub fn region_name(region: u32, names: &Names, definitions: &Definitions) -> TextValue {
    match definitions.strategic_region(region) {
        Ok(Some(def)) => match names.text(&def.name_key) {
            TextValue::Known(text) => TextValue::Known(text),
            TextValue::Partial { reason, .. }
            | TextValue::NotRecorded(reason)
            | TextValue::NotApplicable(reason)
            | TextValue::Pending(reason) => partial_region_name(region, reason.as_str()),
        },
        Ok(None) => partial_region_name(region, "This strategic region is not in the recording's game content"),
        Err(why) => partial_region_name(region, &why),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MissionEntry {
    wings: Option<i64>,
    missions: [Option<i64>; MISSION_COUNT],
}

pub struct AirMissions {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    region_names: HashMap<u32, TextValue>,
    shown: Shown<(u32, u32)>,
    rows: BTreeMap<(u32, u32), MissionEntry>,
    fields: [usize; 1 + MISSION_COUNT],
    seen_holders: u64,
    stale: bool,
    refused: bool,
}

impl AirMissions {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let shown = Shown::new(state_columns(&names));
        Self {
            names,
            definitions,
            region_names: HashMap::new(),
            shown,
            rows: BTreeMap::new(),
            fields: COUNT_FIELDS.map(|name| fold::column(TableId::AirMissionCounts, name)),
            seen_holders: u64::MAX,
            stale: true,
            refused: false,
        }
    }

    fn region_name_for(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = region_name(region, &self.names, &self.definitions);
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn read_entry(&self, input: &In<'_>, slot: u32) -> MissionEntry {
        let wings = input.number(self.fields[0], slot);
        let missions = std::array::from_fn(|bit| input.number(self.fields[1 + bit], slot));
        MissionEntry { wings, missions }
    }

    fn emit(&mut self, key: (u32, u32), holders: &Holders) {
        let (slot, region) = key;
        let (Some(&entry), Some(country)) = (self.rows.get(&key), holders.country(slot)) else {
            self.shown.remove(key);
            return;
        };
        let mut cells = Vec::with_capacity(2 + MISSION_COUNT);
        cells.push(Cell::Text(self.region_name_for(region)));
        cells.push(match entry.wings {
            Some(wings) => Cell::Value(Value::known(Fixed::from(wings))),
            None => Cell::Value(Value::NotRecorded(reason(WINGS_MISSING))),
        });
        for count in entry.missions {
            cells.push(match count {
                Some(planes) => Cell::Value(Value::known(Fixed::from(planes))),
                None => Cell::Value(Value::Zero),
            });
        }
        self.shown.set(key, RowKey::new(format!("{}/{region}", country.key.as_str())), cells);
    }

    fn unplaced(&self, holders: &Holders) -> u32 {
        let count = self.rows.keys().filter(|(slot, _)| holders.country(*slot).is_none()).count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = true;
    }
}

impl Fold for AirMissions {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let counts = at.input(2);

        let holders_changed = holding.version() != self.seen_holders || held.renamed() || held.whole();
        self.seen_holders = holding.version();
        let rekeyed = held.changed();

        let mut all = counts.whole || counts.moved || held.renamed() || held.whole();
        let mut touched: BTreeSet<(u32, u32)> = BTreeSet::new();

        if !counts.complete() {
            self.rows.clear();
            self.stale = true;
        } else if counts.whole || self.stale {
            self.rows.clear();
            for (row_slot, raw_key) in counts.rows() {
                let key = ((raw_key >> 32) as u32, raw_key as u32);
                self.rows.insert(key, self.read_entry(&counts, row_slot));
            }
            self.stale = false;
            all = true;
        } else {
            for &(_, raw_key) in counts.deleted() {
                let key = ((raw_key >> 32) as u32, raw_key as u32);
                if self.rows.remove(&key).is_some() {
                    touched.insert(key);
                }
            }
            for (row_slot, raw_key) in counts.touched() {
                let key = ((raw_key >> 32) as u32, raw_key as u32);
                let next = self.read_entry(&counts, row_slot);
                if self.rows.insert(key, next) != Some(next) {
                    touched.insert(key);
                }
            }
        }

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!counts.complete()).then(|| counts.refused("Air missions are")));
        if let Some(why) = why {
            if !self.refused || counts.moved || holders_in.moved {
                self.refuse(&why);
            }
            return;
        }

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
        }

        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.rows.keys().copied());
        } else if !rekeyed.is_empty() {
            for &key in self.rows.keys() {
                if rekeyed.contains(&key.0) {
                    touched.insert(key);
                }
            }
            for key in self.shown.ids() {
                if rekeyed.contains(&key.0) {
                    touched.insert(key);
                }
            }
        }

        if touched.is_empty() && !holders_changed {
            return;
        }

        for key in touched {
            self.emit(key, held);
        }

        let unplaced = self.unplaced(held);
        let refused_pop = if unplaced > 0 { Some(reason(UNPLACED_WHY)) } else { holding.unresolved().map(|why| reason(&why)) };
        self.shown.populate(Population { refused: refused_pop, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        let names = Arc::clone(&self.names);
        let definitions = Arc::clone(&self.definitions);
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = AirMissions::new(names, definitions);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}
