use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::level::RECORDED;
use dataset::rows::{Population, count, reason};
use dataset::sided::{self, Measure};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use game_model::naval_supremacy::{check_roster_ordinals, control, is_idle, mission_ships_for_ledger, share};
use replay_data::rows::{AirCountryRelationRow, NavalRegionControlRow, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COL_VIEWER: &str = "viewer";
pub const COL_REGION: &str = "region";
pub const COL_NAME: &str = "name";
pub const COL_FRIENDLY: &str = "friendly";
pub const COL_ENEMY: &str = "enemy";
pub const COL_RATIO_FRIENDLY: &str = "ratio_friendly";
pub const COL_RATIO_ENEMY: &str = "ratio_enemy";
pub const COL_OWN: &str = "own";
pub const COL_SHARE: &str = "share";
pub const COL_CONTROL: &str = "control";
pub const COL_OWN_SHIPS: &str = "own_ships";
pub const COL_ENEMY_SHIPS: &str = "enemy_ships";

pub const ABSENT: &str = "NavalRegionControl holds no active reading for this country and sea region at this hour";
pub const EVERY_VIEWER_SHIPS: &str = "Mission-registered ships are counted only on a country's own region row";
pub const CONTROL_OPERANDS_MISSING: &str = "Naval region control's operands were not recorded at this hour";
pub const SHARE_OPERANDS_MISSING: &str = "Naval region share operands were not recorded at this hour";
pub const OWN_MISSING: &str = "The viewer's own dominance score was not recorded at this hour";
pub const NO_ACTIVITY: &str = "No naval activity";
pub const UNSCALED: &str = "The recorded figure does not fit a number the table can show";
pub const SHARE_OUT_OF_RANGE: &str = "The computed naval dominance share is outside 0..=100%";
pub const LEDGER_TASK_FORCES_MISSING: &str = "Naval mission ledger task forces were not recorded at this hour";
pub const REFUSAL_NOT_TEXT: &str = "Naval region control recorded a refusal that is not valid text";
pub const ENEMY_TARGET_MISSING: &str = "An enemy relation's target country was not recorded at this hour";

pub static SUPREMACY: Descriptor = Descriptor {
    name: "naval.supremacy",
    version: 3,
    title: "Naval supremacy by sea region",
    shape: Shape::Table,
    key: "The viewer country's canonical slot and the sea region's recorded id (slot>region, or *>region for the fallback row shared by viewers without their own row); the companion series is keyed by (viewer << 32) | (measure << 29) | region (dataset::sided; region ids below 2^29, as the game indexes its region table by id) and holds, for measure 0, the game's naval control state (0 contested, 1 friendly, 2 enemy), for 1 the friendly and for 2 the hostile dominance score in hundred-thousandths",
    columns: &[
        ColumnSpec::new(COL_VIEWER, CellKind::Value, "The viewing country's canonical holder slot (matching #slot in world.countries), or empty on a fallback row for viewers without their own row").label("Viewer"),
        ColumnSpec::new(COL_REGION, CellKind::Value, "The sea region's recorded strategic region id").label("Region"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "The sea region's localised name from the recording's strategic region definitions, or Region <id> as partial with why").label("Region"),
        ColumnSpec::new(COL_FRIENDLY, CellKind::Value, "Friendly naval dominance score in the region for the viewer (hundred-thousandths)").label("Friendly Score").unit("Dominance").decimals(5),
        ColumnSpec::new(COL_ENEMY, CellKind::Value, "Hostile naval dominance score in the region for the viewer (hundred-thousandths)").label("Hostile Score").unit("Dominance").decimals(5),
        ColumnSpec::new(COL_RATIO_FRIENDLY, CellKind::Value, "Friendly dominance score used in the share ratio (hundred-thousandths)").label("Ratio Friendly").unit("Dominance").decimals(5),
        ColumnSpec::new(COL_RATIO_ENEMY, CellKind::Value, "Raw hostile dominance score used in the share ratio before terrain minimum (hundred-thousandths)").label("Ratio Hostile").unit("Dominance").decimals(5),
        ColumnSpec::new(COL_OWN, CellKind::Value, "The viewer's own naval dominance score in the region (hundred-thousandths)").label("Own Score").unit("Dominance").decimals(5),
        ColumnSpec::new(COL_SHARE, CellKind::Value, "Terrain-floored friendly dominance share in percent (0..=100%) using the recording's naval terrain minimum_seazone_dominance").label("Friendly Share").unit("%").decimals(3),
        ColumnSpec::new(COL_CONTROL, CellKind::Value, "Game naval control state (0 contested, 1 friendly, 2 enemy) from the recording's terrain minimum and NNavy.DOMINANCE_CONTROLLED_THRESHOLD_RATIO").label("Control"),
        ColumnSpec::new(COL_OWN_SHIPS, CellKind::Value, "Mission-registered ships of the viewer in the region").label("Friendly Ships").unit("Ships"),
        ColumnSpec::new(COL_ENEMY_SHIPS, CellKind::Value, "Mission-registered ships of the viewer's enemies in the region").label("Hostile Ships").unit("Ships"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused, naming why, while NavalRegionControl is not complete; a recorded control_refusal or share_refusal marks its scores, share and control not recorded with that reason; missing strategic region definitions, terrain minimum or NNavy.DOMINANCE_CONTROLLED_THRESHOLD_RATIO withhold share, control and the series tile by name while keeping recorded scores; idle regions (zero friendly and hostile score) mark share and control not applicable and emit no series tile or scores; missing Ships, NavalMissionLedgers, Countries, CountryLinks, or AirCountryRelations withhold the affected ship counts by name while keeping recorded scores",
};

const CONTROL_FIELDS: [&str; 7] = [
    "friendly",
    "enemy",
    "ratio_friendly",
    "ratio_enemy",
    "own",
    "control_refusal",
    "share_refusal",
];

const CONTROL_AT: usize = 0;
const SHIPS_AT: usize = 1;
const LEDGERS_AT: usize = 2;
const COUNTRIES_AT: usize = 3;
const LINKS_AT: usize = 4;
const RELATIONS_AT: usize = 5;

pub static DATASET: Dataset = Dataset {
    descriptor: &SUPREMACY,
    inputs: &[
        Input { table: TableId::NavalRegionControl, columns: &CONTROL_FIELDS, keyed: false },
        Input { table: TableId::Ships, columns: &["task_force"], keyed: false },
        Input { table: TableId::NavalMissionLedgers, columns: &["task_forces"], keyed: false },
        Input { table: TableId::Countries, columns: &["canonical_slot"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
        Input { table: TableId::AirCountryRelations, columns: &["other"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |_, facts| Box::new(NavalSupremacy::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions))),
};

pub const fn series_key(viewer: u32, region: u32) -> u64 {
    ((viewer as u64) << 32) | (region as u64)
}

pub const fn split_series_key(key: u64) -> (u32, u32) {
    ((key >> 32) as u32, key as u32)
}

pub fn row_key(viewer: u32, region: u32) -> RowKey {
    if viewer == NavalRegionControlRow::EVERY_VIEWER {
        RowKey::new(format!("*>{region}"))
    } else {
        RowKey::new(format!("{viewer}>{region}"))
    }
}

pub fn partial_region_name(region: u32, why: &str) -> TextValue {
    match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(why), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(why)),
    }
}

pub fn table_columns() -> Vec<Column> {
    SUPREMACY
        .columns
        .iter()
        .map(|c| match c.key {
            COL_NAME => Column::new(c.key, c.label),
            COL_SHARE => Column::new(c.key, c.label).format(Format::RecordedPercent),
            COL_FRIENDLY | COL_ENEMY | COL_RATIO_FRIENDLY | COL_RATIO_ENEMY | COL_OWN => Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(1))),
            _ => Column::new(c.key, c.label).format(Format::Integer),
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Fields {
    friendly: usize,
    enemy: usize,
    ratio_friendly: usize,
    ratio_enemy: usize,
    own: usize,
    control_refusal: usize,
    share_refusal: usize,
    ship_tf: usize,
    ledger_tfs: usize,
    country_slot: usize,
    link_slot: usize,
    relation_other: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ControlReading {
    friendly: Option<i64>,
    enemy: Option<i64>,
    ratio_friendly: Option<i64>,
    ratio_enemy: Option<i64>,
    own: Option<i64>,
    control_refusal: Option<String>,
    share_refusal: Option<String>,
}

fn refusal_text(bytes: Option<&[u8]>) -> Option<String> {
    let bytes = bytes?;
    if bytes.is_empty() {
        return None;
    }
    Some(std::str::from_utf8(bytes).map_or_else(|_| REFUSAL_NOT_TEXT.to_owned(), str::to_owned))
}

fn fixed5_cell(value: Option<i64>, refusal: Option<&str>, missing: &str) -> Cell {
    if let Some(why) = refusal {
        return Cell::Value(Value::NotRecorded(reason(why)));
    }
    match value {
        Some(raw) => Cell::Value(Fixed::from_i64(raw, 5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)),
        None => Cell::Value(Value::NotRecorded(reason(missing))),
    }
}

pub(crate) fn resolve_region_name(region: u32, names: &Names, definitions: &Definitions) -> TextValue {
    match definitions.strategic_region(region) {
        Ok(Some(def)) => match names.text(&def.name_key) {
            TextValue::Known(text) => TextValue::Known(text),
            TextValue::Partial { reason, .. }
            | TextValue::NotRecorded(reason)
            | TextValue::NotApplicable(reason)
            | TextValue::Pending(reason) => partial_region_name(region, reason.as_str()),
        },
        Ok(None) => partial_region_name(region, &format!("Strategic region {region} is absent from the recording's content definitions")),
        Err(why) => partial_region_name(region, &why),
    }
}

fn resolve_minimum(region: u32, definitions: &Definitions) -> Result<i64, String> {
    match definitions.strategic_region(region) {
        Ok(Some(def)) => definitions.naval_terrain_minimum(def.naval_terrain.as_deref()),
        Ok(None) => Err(format!("Naval terrain minimum for region {region} is unavailable: strategic region {region} is absent from recorded content")),
        Err(why) => Err(why),
    }
}

fn set_err(slot: &mut Result<(), String>, why: String) -> bool {
    let changed = slot.as_ref().err() != Some(&why);
    *slot = Err(why);
    changed
}

fn dec_tf(tf_ships: &mut HashMap<u64, i32>, tf: u64) {
    if let Some(count) = tf_ships.get_mut(&tf) {
        *count -= 1;
        if *count <= 0 {
            tf_ships.remove(&tf);
        }
    }
}

fn read_ledger(table: &In<'_>, col: usize, slot: u32) -> Result<Vec<u64>, String> {
    match table.u64s(col, slot) {
        Some(Ok(list)) => Ok(list),
        Some(Err(e)) => Err(format!("Naval mission ledgers do not decode: {e}")),
        None => Err(LEDGER_TASK_FORCES_MISSING.to_owned()),
    }
}

pub struct NavalSupremacy {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    region_names: HashMap<u32, TextValue>,
    region_minima: HashMap<u32, Result<i64, String>>,
    control_ratio: Option<Result<i64, String>>,
    shown: Shown<u64>,
    series: SeriesOut,
    fields: Fields,
    control: HashMap<u64, ControlReading>,
    ships_ok: Result<(), String>,
    ship_tf: HashMap<u64, u64>,
    tf_ships: HashMap<u64, i32>,
    ledgers_ok: Result<(), String>,
    ledgers: HashMap<(u32, u32), Result<Vec<u64>, String>>,
    countries_ok: Result<(), String>,
    country_slots: BTreeMap<u32, u32>,
    slot_to_raw: HashMap<u32, u32>,
    links_ok: Result<(), String>,
    raw_to_slot: HashMap<u32, u32>,
    relations_ok: Result<(), String>,
    enemy_relations: HashMap<u32, BTreeMap<u32, Option<u32>>>,
    needs_sync: bool,
    refused: bool,
}

impl Default for NavalSupremacy {
    fn default() -> Self {
        Self::new(Arc::new(Names::default()), Arc::new(Definitions::default()))
    }
}

impl NavalSupremacy {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let control_table = TableId::NavalRegionControl;
        let fields = Fields {
            friendly: fold::column(control_table, "friendly"),
            enemy: fold::column(control_table, "enemy"),
            ratio_friendly: fold::column(control_table, "ratio_friendly"),
            ratio_enemy: fold::column(control_table, "ratio_enemy"),
            own: fold::column(control_table, "own"),
            control_refusal: fold::column(control_table, "control_refusal"),
            share_refusal: fold::column(control_table, "share_refusal"),
            ship_tf: fold::column(TableId::Ships, "task_force"),
            ledger_tfs: fold::column(TableId::NavalMissionLedgers, "task_forces"),
            country_slot: fold::column(TableId::Countries, "canonical_slot"),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            relation_other: fold::column(TableId::AirCountryRelations, "other"),
        };
        Self {
            names,
            definitions,
            region_names: HashMap::new(),
            region_minima: HashMap::new(),
            control_ratio: None,
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            fields,
            control: HashMap::new(),
            ships_ok: Ok(()),
            ship_tf: HashMap::new(),
            tf_ships: HashMap::new(),
            ledgers_ok: Ok(()),
            ledgers: HashMap::new(),
            countries_ok: Ok(()),
            country_slots: BTreeMap::new(),
            slot_to_raw: HashMap::new(),
            links_ok: Ok(()),
            raw_to_slot: HashMap::new(),
            relations_ok: Ok(()),
            enemy_relations: HashMap::new(),
            needs_sync: true,
            refused: false,
        }
    }

    fn region_name_for(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = resolve_region_name(region, &self.names, &self.definitions);
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn minimum_for(&mut self, region: u32) -> Result<i64, String> {
        if let Some(cached) = self.region_minima.get(&region) {
            return cached.clone();
        }
        let resolved = resolve_minimum(region, &self.definitions);
        self.region_minima.insert(region, resolved.clone());
        resolved
    }

    fn ratio(&mut self) -> Result<i64, String> {
        self.control_ratio
            .get_or_insert_with(|| self.definitions.define_fixed5("NNavy", "DOMINANCE_CONTROLLED_THRESHOLD_RATIO"))
            .clone()
    }

    fn share_cell(&mut self, region: u32, reading: &ControlReading) -> Cell {
        if let Some(why) = &reading.share_refusal {
            return Cell::Value(Value::NotRecorded(reason(why)));
        }
        let (Some(rf), Some(re)) = (reading.ratio_friendly, reading.ratio_enemy) else {
            return Cell::Value(Value::NotRecorded(reason(SHARE_OPERANDS_MISSING)));
        };
        if reading.control_refusal.is_none()
            && reading.friendly.zip(reading.enemy).is_some_and(|(f, e)| is_idle(f, e))
            && rf == 0
            && re == 0
        {
            return Cell::Value(Value::NotApplicable(reason(NO_ACTIVITY)));
        }
        let minimum = match self.minimum_for(region) {
            Ok(minimum) => minimum,
            Err(why) => return Cell::Value(Value::NotRecorded(reason(&why))),
        };
        match share(rf, re.max(minimum)) {
            Ok(raw) if (0..=100_000).contains(&raw) => {
                Cell::Value(Fixed::from_i64(raw, 3).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known))
            }
            Ok(_) => Cell::Value(Value::NotRecorded(reason(SHARE_OUT_OF_RANGE))),
            Err(why) => Cell::Value(Value::NotRecorded(reason(why))),
        }
    }

    fn control_state(&mut self, region: u32, reading: &ControlReading) -> Result<Option<u8>, String> {
        if let Some(why) = &reading.control_refusal {
            return Err(why.clone());
        }
        let (Some(f), Some(e)) = (reading.friendly, reading.enemy) else {
            return Err(CONTROL_OPERANDS_MISSING.to_owned());
        };
        if is_idle(f, e) {
            return Ok(None);
        }
        let minimum = self.minimum_for(region)?;
        let ratio = self.ratio()?;
        control(f, e, minimum, ratio).map(Some).map_err(str::to_owned)
    }

    fn control_cell(&mut self, region: u32, reading: &ControlReading) -> Cell {
        match self.control_state(region, reading) {
            Ok(Some(state)) => Cell::Value(Value::known(Fixed::from(i64::from(state)))),
            Ok(None) => Cell::Value(Value::NotApplicable(reason(NO_ACTIVITY))),
            Err(why) => Cell::Value(Value::NotRecorded(reason(&why))),
        }
    }

    fn read_control(&self, table: &In<'_>, slot: u32) -> ControlReading {
        let f = self.fields;
        ControlReading {
            friendly: table.number(f.friendly, slot),
            enemy: table.number(f.enemy, slot),
            ratio_friendly: table.number(f.ratio_friendly, slot),
            ratio_enemy: table.number(f.ratio_enemy, slot),
            own: table.number(f.own, slot),
            control_refusal: refusal_text(table.text(f.control_refusal, slot)),
            share_refusal: refusal_text(table.text(f.share_refusal, slot)),
        }
    }

    fn update_ships(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.ship_tf.clear();
            self.tf_ships.clear();
            return set_err(&mut self.ships_ok, format!("Ships table unavailable: {}", table.refusal(TableId::Ships)));
        }
        if self.needs_sync || table.whole || table.moved || self.ships_ok.is_err() {
            self.ship_tf.clear();
            self.tf_ships.clear();
            for (slot, key) in table.rows() {
                if let Some(tf) = table.number(self.fields.ship_tf, slot).map(|v| v as u64) {
                    self.ship_tf.insert(key as u64, tf);
                    *self.tf_ships.entry(tf).or_insert(0) += 1;
                }
            }
            self.ships_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            if let Some(old_tf) = self.ship_tf.remove(&(key as u64)) {
                dec_tf(&mut self.tf_ships, old_tf);
                changed = true;
            }
        }
        for (slot, key) in table.touched() {
            let id = key as u64;
            let next = table.number(self.fields.ship_tf, slot).map(|v| v as u64);
            let prev = self.ship_tf.get(&id).copied();
            if prev != next {
                if let Some(old) = prev {
                    dec_tf(&mut self.tf_ships, old);
                }
                match next {
                    Some(tf) => {
                        self.ship_tf.insert(id, tf);
                        *self.tf_ships.entry(tf).or_insert(0) += 1;
                    }
                    None => {
                        self.ship_tf.remove(&id);
                    }
                }
                changed = true;
            }
        }
        changed
    }

    fn update_ledgers(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.ledgers.clear();
            return set_err(&mut self.ledgers_ok, format!("Naval mission ledgers unavailable: {}", table.refusal(TableId::NavalMissionLedgers)));
        }
        if self.needs_sync || table.whole || table.moved || self.ledgers_ok.is_err() {
            self.ledgers.clear();
            for (slot, key) in table.rows() {
                let owner = (key >> 32) as u32;
                let region = key as u32;
                self.ledgers.insert((owner, region), read_ledger(table, self.fields.ledger_tfs, slot));
            }
            self.ledgers_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            changed |= self.ledgers.remove(&((key >> 32) as u32, key as u32)).is_some();
        }
        for (slot, key) in table.touched() {
            let pair = ((key >> 32) as u32, key as u32);
            let next = read_ledger(table, self.fields.ledger_tfs, slot);
            if self.ledgers.get(&pair) != Some(&next) {
                self.ledgers.insert(pair, next);
                changed = true;
            }
        }
        changed
    }

    fn rebuild_slot_to_raw(&mut self) {
        self.slot_to_raw.clear();
        for (&id, &slot) in &self.country_slots {
            self.slot_to_raw.insert(slot, id);
        }
    }

    fn update_countries(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.country_slots.clear();
            self.slot_to_raw.clear();
            return set_err(&mut self.countries_ok, format!("Countries table unavailable: {}", table.refusal(TableId::Countries)));
        }
        if self.needs_sync || table.whole || table.moved || self.countries_ok.is_err() {
            self.country_slots.clear();
            for (slot, key) in table.rows() {
                if let Some(canonical) = table.number(self.fields.country_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.country_slots.insert(key as u32, canonical);
                }
            }
            self.rebuild_slot_to_raw();
            self.countries_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            changed |= self.country_slots.remove(&(key as u32)).is_some();
        }
        for (slot, key) in table.touched() {
            let id = key as u32;
            match table.number(self.fields.country_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(canonical) => {
                    if self.country_slots.insert(id, canonical) != Some(canonical) {
                        changed = true;
                    }
                }
                None => {
                    changed |= self.country_slots.remove(&id).is_some();
                }
            }
        }
        if changed {
            self.rebuild_slot_to_raw();
        }
        changed
    }

    fn update_links(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.raw_to_slot.clear();
            return set_err(&mut self.links_ok, format!("Country links unavailable: {}", table.refusal(TableId::CountryLinks)));
        }
        if self.needs_sync || table.whole || table.moved || self.links_ok.is_err() {
            self.raw_to_slot.clear();
            for (slot, key) in table.rows() {
                if let Some(canonical) = table.number(self.fields.link_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.raw_to_slot.insert(key as u32, canonical);
                }
            }
            self.links_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            changed |= self.raw_to_slot.remove(&(key as u32)).is_some();
        }
        for (slot, key) in table.touched() {
            let id = key as u32;
            match table.number(self.fields.link_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(canonical) => {
                    if self.raw_to_slot.insert(id, canonical) != Some(canonical) {
                        changed = true;
                    }
                }
                None => {
                    changed |= self.raw_to_slot.remove(&id).is_some();
                }
            }
        }
        changed
    }

    fn update_relations(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            self.enemy_relations.clear();
            return set_err(&mut self.relations_ok, format!("Air country relations unavailable: {}", table.refusal(TableId::AirCountryRelations)));
        }
        if self.needs_sync || table.whole || table.moved || self.relations_ok.is_err() {
            self.enemy_relations.clear();
            for (slot, key) in table.rows() {
                let kind = ((key >> 32) & 3) as u8;
                if kind != AirCountryRelationRow::ENEMY {
                    continue;
                }
                let country = (key >> 34) as u32;
                let ordinal = key as u32;
                let other = table.number(self.fields.relation_other, slot).and_then(|v| u32::try_from(v).ok());
                self.enemy_relations.entry(country).or_default().insert(ordinal, other);
            }
            self.relations_ok = Ok(());
            return true;
        }
        let mut changed = false;
        for &(_, key) in table.deleted() {
            let kind = ((key >> 32) & 3) as u8;
            if kind != AirCountryRelationRow::ENEMY {
                continue;
            }
            let country = (key >> 34) as u32;
            let ordinal = key as u32;
            if let Some(ordinals) = self.enemy_relations.get_mut(&country) {
                if ordinals.remove(&ordinal).is_some() {
                    changed = true;
                }
                if ordinals.is_empty() {
                    self.enemy_relations.remove(&country);
                }
            }
        }
        for (slot, key) in table.touched() {
            let kind = ((key >> 32) & 3) as u8;
            if kind != AirCountryRelationRow::ENEMY {
                continue;
            }
            let country = (key >> 34) as u32;
            let ordinal = key as u32;
            let other = table.number(self.fields.relation_other, slot).and_then(|v| u32::try_from(v).ok());
            let map = self.enemy_relations.entry(country).or_default();
            if map.get(&ordinal) != Some(&other) {
                map.insert(ordinal, other);
                changed = true;
            }
        }
        changed
    }

    fn ledger_ships(&self, owner_id: u32, region: u32) -> Result<i32, String> {
        match self.ledgers.get(&(owner_id, region)) {
            None => Ok(0),
            Some(Ok(task_forces)) => Ok(mission_ships_for_ledger(task_forces, &self.tf_ships)),
            Some(Err(why)) => Err(why.clone()),
        }
    }

    fn ship_cells(&self, viewer: u32, region: u32) -> (Cell, Cell) {
        let missing = |why: &str| Cell::Value(Value::NotRecorded(reason(why)));
        if viewer == NavalRegionControlRow::EVERY_VIEWER {
            return (missing(EVERY_VIEWER_SHIPS), missing(EVERY_VIEWER_SHIPS));
        }
        for shared in [&self.ships_ok, &self.ledgers_ok, &self.countries_ok] {
            if let Err(why) = shared {
                return (missing(why), missing(why));
            }
        }
        let own = match self.slot_to_raw.get(&viewer) {
            Some(&owner_id) => match self.ledger_ships(owner_id, region) {
                Ok(n) => count(Some(i64::from(n)), None, None),
                Err(why) => missing(&why),
            },
            None => count(Some(0), None, None),
        };
        let enemy = match (&self.links_ok, &self.relations_ok) {
            (Err(why), _) | (_, Err(why)) => missing(why),
            (Ok(()), Ok(())) => match self.enemy_ships_count(viewer, region) {
                Ok(n) => count(Some(i64::from(n)), None, None),
                Err(why) => missing(&why),
            },
        };
        (own, enemy)
    }

    fn enemy_ships_count(&self, viewer: u32, region: u32) -> Result<i32, String> {
        let Some(ordinals) = self.enemy_relations.get(&viewer) else {
            return Ok(0);
        };
        let mut entries = Vec::with_capacity(ordinals.len());
        for (&ordinal, &other) in ordinals {
            let raw = other.ok_or_else(|| ENEMY_TARGET_MISSING.to_owned())?;
            entries.push((ordinal, raw));
        }
        let enemy_raws = check_roster_ordinals(&mut entries).map_err(str::to_owned)?;
        let mut total = 0_i32;
        for raw in enemy_raws {
            let slot = if raw == 0 {
                0
            } else {
                *self.raw_to_slot.get(&raw).ok_or_else(|| format!("Enemy {raw} has no CountryLinks row"))?
            };
            if let Some(&owner_id) = self.slot_to_raw.get(&slot) {
                total = total.wrapping_add(self.ledger_ships(owner_id, region)?);
            }
        }
        Ok(total)
    }

    fn write_row(&mut self, key: u64) {
        let Some(reading) = self.control.get(&key).cloned() else {
            self.shown.remove(key);
            return;
        };
        let (viewer, region) = split_series_key(key);
        let viewer_cell = if viewer == NavalRegionControlRow::EVERY_VIEWER {
            Cell::Empty
        } else {
            count(Some(i64::from(viewer)), None, None)
        };
        let name = Cell::Text(self.region_name_for(region));
        let share_cell = self.share_cell(region, &reading);
        let control_cell = self.control_cell(region, &reading);
        let (own_ships, enemy_ships) = self.ship_cells(viewer, region);
        let cells = vec![
            viewer_cell,
            count(Some(i64::from(region)), None, None),
            name,
            fixed5_cell(reading.friendly, reading.control_refusal.as_deref(), CONTROL_OPERANDS_MISSING),
            fixed5_cell(reading.enemy, reading.control_refusal.as_deref(), CONTROL_OPERANDS_MISSING),
            fixed5_cell(reading.ratio_friendly, reading.share_refusal.as_deref(), SHARE_OPERANDS_MISSING),
            fixed5_cell(reading.ratio_enemy, reading.share_refusal.as_deref(), SHARE_OPERANDS_MISSING),
            fixed5_cell(reading.own, None, OWN_MISSING),
            share_cell,
            control_cell,
            own_ships,
            enemy_ships,
        ];
        self.shown.set(key, row_key(viewer, region), cells);
    }

    fn write_series_key(&mut self, key: u64) {
        if key == RECORDED {
            return;
        }
        let Some(reading) = self.control.get(&key).cloned() else {
            let (viewer, region) = split_series_key(key);
            for measure in [Measure::Main, Measure::Friendly, Measure::Enemy] {
                if let Some(gone) = sided::key(viewer, region, measure) {
                    self.series.gone(gone);
                }
            }
            return;
        };
        let (viewer, region) = split_series_key(key);
        let (Some(main), Some(friendly), Some(enemy)) = (sided::key(viewer, region, Measure::Main), sided::key(viewer, region, Measure::Friendly), sided::key(viewer, region, Measure::Enemy)) else { return };
        match self.control_state(region, &reading) {
            Ok(Some(state)) => self.series.set(main, Reading::Value(i64::from(state))),
            Ok(None) => {
                self.series.gone(main);
                self.series.gone(friendly);
                self.series.gone(enemy);
                return;
            }
            Err(why) => self.series.set(main, Reading::Missing(Arc::from(why.as_str()))),
        }
        let score = |value: Option<i64>| match (&reading.control_refusal, value) {
            (Some(why), _) => Reading::Missing(Arc::from(why.as_str())),
            (None, Some(raw)) => Reading::Value(raw),
            (None, None) => Reading::Missing(Arc::from(CONTROL_OPERANDS_MISSING)),
        };
        self.series.set(friendly, score(reading.friendly));
        self.series.set(enemy, score(reading.enemy));
    }
}

impl Fold for NavalSupremacy {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let control = at.input(CONTROL_AT);
        let ships_changed = self.update_ships(&at.input(SHIPS_AT));
        let ledgers_changed = self.update_ledgers(&at.input(LEDGERS_AT));
        let countries_changed = self.update_countries(&at.input(COUNTRIES_AT));
        let links_changed = self.update_links(&at.input(LINKS_AT));
        let relations_changed = self.update_relations(&at.input(RELATIONS_AT));
        let ship_inputs_changed = ships_changed || ledgers_changed || countries_changed || links_changed || relations_changed;

        if !control.complete() {
            self.control.clear();
            let refusal = control.refusal(TableId::NavalRegionControl);
            let why = format!("Naval supremacy is not known at this hour: {refusal}");
            self.series.dark(Dark::Blind(Arc::from(why.as_str())));
            if !self.refused || control.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(Arc::from(why)));
                self.refused = true;
            }
            self.needs_sync = false;
            return;
        }

        let mut all_control = self.needs_sync || self.refused || control.whole || control.moved;
        let mut control_touched: BTreeSet<u64> = BTreeSet::new();
        if all_control {
            self.control = control
                .rows()
                .into_iter()
                .map(|(slot, key)| (series_key((key >> 32) as u32, key as u32), self.read_control(&control, slot)))
                .collect();
        } else {
            for &(_, key) in control.deleted() {
                let packed = series_key((key >> 32) as u32, key as u32);
                if self.control.remove(&packed).is_some() {
                    control_touched.insert(packed);
                }
            }
            for (slot, key) in control.touched() {
                let packed = series_key((key >> 32) as u32, key as u32);
                let reading = self.read_control(&control, slot);
                if self.control.get(&packed) != Some(&reading) {
                    self.control.insert(packed, reading);
                    control_touched.insert(packed);
                }
            }
        }

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all_control = true;
        }
        self.needs_sync = false;

        if all_control || ship_inputs_changed {
            let mut keys: BTreeSet<u64> = self.shown.ids().collect();
            keys.extend(self.control.keys().copied());
            for key in keys {
                self.write_row(key);
            }
        } else {
            for &key in &control_touched {
                self.write_row(key);
            }
        }

        if self.series.lit() || all_control {
            let live: BTreeSet<u64> = self.control.keys().copied().filter(|&k| k != RECORDED).collect();
            let stale: Vec<u64> = self.series.keys().filter(|&k| {
                let (viewer, region, _) = sided::split(k);
                !live.contains(&series_key(viewer, region))
            }).collect();
            for key in stale {
                self.series.gone(key);
            }
            for key in live {
                self.write_series_key(key);
            }
        } else {
            for key in control_touched {
                self.write_series_key(key);
            }
        }
    }

    fn gap(&mut self, why: &str) {
        let names = Arc::clone(&self.names);
        let definitions = Arc::clone(&self.definitions);
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Self::new(names, definitions);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.series)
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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dataset_fixtures::{Dark as ReadDark, Held};
    use dataset::sided::{self, Measure};
    use dataset::definitions::{Decision, DefinitionSource, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, Terrain, TokenOf};
    use dataset::{Facts, Registration};
    use dataset::testing::{Campaign, recording, snapshot};
    use game_model::naval_supremacy::{CONTROL_CONTESTED, CONTROL_ENEMY, CONTROL_FRIENDLY};
    use replay_data::rows::{
        AirCountryRelationRow, CountryLinkRow, CountryRow, NavalMissionLedgerRow, NavalRegionControlRow, Recorded, ShipRow, TableId,
    };
    use timeline::Span;
    use widget_core::{Fixed, Value};

    struct SeaStub;

    impl DefinitionSource for SeaStub {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            Ok(match id {
                7 => Some(StrategicRegion { name_key: "ZZ_SEA_7".to_owned(), sea: Ok(true), naval_terrain: Some("zz_shoals".to_owned()) }),
                9 => Some(StrategicRegion { name_key: "ZZ_SEA_9".to_owned(), sea: Ok(true), naval_terrain: None }),
                12 => Some(StrategicRegion { name_key: "ZZ_SEA_12".to_owned(), sea: Ok(true), naval_terrain: None }),
                19 => Some(StrategicRegion { name_key: "ZZ_SEA_19".to_owned(), sea: Ok(true), naval_terrain: None }),
                _ => None,
            })
        }

        fn terrain(&self, name: &str) -> Result<Option<Terrain>, String> {
            Ok(match name {
                "zz_shoals" => Some(Terrain { minimum_seazone_dominance: 61_000 }),
                "ocean" => Some(Terrain { minimum_seazone_dominance: 137_000 }),
                _ => None,
            })
        }

        fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
            if section == "NNavy" && name == "DOMINANCE_CONTROLLED_THRESHOLD_RATIO" {
                Ok(73_000)
            } else {
                Err(format!("NDefines.{section}.{name} is not in stub"))
            }
        }

        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"sea-stub/v1");
        }
    }

    fn sea_facts() -> Facts {
        let mut names = Names::default();
        names.insert("ZZ_SEA_7", "Outer Reef");
        names.insert("ZZ_SEA_9", "Glass Bight");
        names.insert("ZZ_SEA_19", "Quiet Sound");
        Facts {
            names: Arc::new(names),
            definitions: Arc::new(Definitions::with_source(Arc::new(SeaStub))),
            ..Facts::default()
        }
    }

    fn synthetic_campaign() -> Campaign {
        let every = NavalRegionControlRow::EVERY_VIEWER;
        let rec = recording(6, |s, h| match h {
            0 => {
                snapshot(s, TableId::Countries, &[
                    CountryRow { id: 40, canonical_slot: 4, tag: b"KQA".to_vec(), ..Default::default() },
                    CountryRow { id: 50, canonical_slot: 5, tag: b"KQB".to_vec(), ..Default::default() },
                ]);
                snapshot(s, TableId::CountryLinks, &[
                    CountryLinkRow { id: 40, canonical_slot: 4 },
                    CountryLinkRow { id: 50, canonical_slot: 5 },
                ]);
                snapshot(s, TableId::AirCountryRelations, &[
                    AirCountryRelationRow { country: 4, kind: AirCountryRelationRow::ENEMY, ordinal: 0, other: 50 },
                ]);
                snapshot(s, TableId::Ships, &[
                    ShipRow { id: 1, task_force: 100, ..Default::default() },
                    ShipRow { id: 2, task_force: 100, ..Default::default() },
                    ShipRow { id: 3, task_force: 200, ..Default::default() },
                    ShipRow { id: 4, task_force: 300, ..Default::default() },
                ]);
                snapshot(s, TableId::NavalMissionLedgers, &[
                    NavalMissionLedgerRow { owner: 40, region: 7, task_forces: vec![100, 200, 100, 0], ..Default::default() },
                    NavalMissionLedgerRow { owner: 50, region: 7, task_forces: vec![300], ..Default::default() },
                ]);
                snapshot(s, TableId::NavalRegionControl, &[
                    NavalRegionControlRow {
                        viewer: 4,
                        region: 7,
                        friendly: Recorded::Value(300_000),
                        enemy: Recorded::Value(100_000),
                        ratio_friendly: Recorded::Value(300_000),
                        ratio_enemy: Recorded::Value(100_000),
                        own: Recorded::Value(200_000),
                        control_refusal: Vec::new(),
                        share_refusal: Vec::new(),
                    },
                    NavalRegionControlRow {
                        viewer: every,
                        region: 9,
                        friendly: Recorded::Value(0),
                        enemy: Recorded::Value(200_000),
                        ratio_friendly: Recorded::Value(0),
                        ratio_enemy: Recorded::Value(200_000),
                        own: Recorded::Value(0),
                        control_refusal: Vec::new(),
                        share_refusal: Vec::new(),
                    },
                    NavalRegionControlRow {
                        viewer: 4,
                        region: 12,
                        friendly: Recorded::NotRecorded,
                        enemy: Recorded::NotRecorded,
                        ratio_friendly: Recorded::Value(50_000),
                        ratio_enemy: Recorded::Value(50_000),
                        own: Recorded::Value(50_000),
                        control_refusal: b"Dominance owner unresolved".to_vec(),
                        share_refusal: Vec::new(),
                    },
                    NavalRegionControlRow {
                        viewer: 4,
                        region: 15,
                        friendly: Recorded::Value(-10_000),
                        enemy: Recorded::Value(50_000),
                        ratio_friendly: Recorded::Value(0),
                        ratio_enemy: Recorded::Value(0),
                        own: Recorded::NotRecorded,
                        control_refusal: Vec::new(),
                        share_refusal: b"Share roster incomplete".to_vec(),
                    },
                ]);
            }
            1 => {
                snapshot(s, TableId::Countries, &[
                    CountryRow { id: 40, canonical_slot: 4, tag: b"KQA".to_vec(), ..Default::default() },
                    CountryRow { id: 50, canonical_slot: 5, tag: b"KQB".to_vec(), ..Default::default() },
                ]);
                snapshot(s, TableId::CountryLinks, &[
                    CountryLinkRow { id: 40, canonical_slot: 4 },
                    CountryLinkRow { id: 50, canonical_slot: 5 },
                ]);
                snapshot(s, TableId::Ships, &[
                    ShipRow { id: 1, task_force: 100, ..Default::default() },
                    ShipRow { id: 2, task_force: 100, ..Default::default() },
                    ShipRow { id: 3, task_force: 200, ..Default::default() },
                ]);
                snapshot(s, TableId::NavalMissionLedgers, &[
                    NavalMissionLedgerRow { owner: 40, region: 7, task_forces: vec![100, 200], ..Default::default() },
                ]);
                snapshot(s, TableId::NavalRegionControl, &[
                    NavalRegionControlRow {
                        viewer: 4,
                        region: 7,
                        friendly: Recorded::Value(100_000),
                        enemy: Recorded::Value(300_000),
                        ratio_friendly: Recorded::Value(100_000),
                        ratio_enemy: Recorded::Value(300_000),
                        own: Recorded::Value(100_000),
                        control_refusal: Vec::new(),
                        share_refusal: Vec::new(),
                    },
                    NavalRegionControlRow {
                        viewer: 4,
                        region: 19,
                        friendly: Recorded::Value(0),
                        enemy: Recorded::Value(0),
                        ratio_friendly: Recorded::Value(0),
                        ratio_enemy: Recorded::Value(0),
                        own: Recorded::Value(0),
                        control_refusal: Vec::new(),
                        share_refusal: Vec::new(),
                    },
                ]);
            }
            2 => {
                snapshot(s, TableId::Countries, &[
                    CountryRow { id: 40, canonical_slot: 4, tag: b"KQA".to_vec(), ..Default::default() },
                ]);
                snapshot(s, TableId::CountryLinks, &[
                    CountryLinkRow { id: 40, canonical_slot: 4 },
                ]);
                snapshot(s, TableId::Ships, &[
                    ShipRow { id: 1, task_force: 100, ..Default::default() },
                ]);
                snapshot(s, TableId::NavalMissionLedgers, &[
                    NavalMissionLedgerRow { owner: 40, region: 7, task_forces: vec![100], ..Default::default() },
                ]);
            }
            3 => {
                snapshot(s, TableId::Countries, &[
                    CountryRow { id: 40, canonical_slot: 4, tag: b"KQA".to_vec(), ..Default::default() },
                    CountryRow { id: 50, canonical_slot: 5, tag: b"KQB".to_vec(), ..Default::default() },
                ]);
                snapshot(s, TableId::CountryLinks, &[
                    CountryLinkRow { id: 40, canonical_slot: 4 },
                ]);
                snapshot(s, TableId::AirCountryRelations, &[
                    AirCountryRelationRow { country: 4, kind: AirCountryRelationRow::ENEMY, ordinal: 0, other: 50 },
                ]);
                snapshot(s, TableId::Ships, &[
                    ShipRow { id: 1, task_force: 100, ..Default::default() },
                ]);
                snapshot(s, TableId::NavalMissionLedgers, &[
                    NavalMissionLedgerRow { owner: 40, region: 7, task_forces: vec![100], ..Default::default() },
                ]);
                snapshot(s, TableId::NavalRegionControl, &[
                    NavalRegionControlRow {
                        viewer: 4,
                        region: 7,
                        friendly: Recorded::Value(200_000),
                        enemy: Recorded::Value(0),
                        ratio_friendly: Recorded::Value(200_000),
                        ratio_enemy: Recorded::Value(0),
                        own: Recorded::Value(200_000),
                        control_refusal: Vec::new(),
                        share_refusal: Vec::new(),
                    },
                ]);
            }
            5 => {
                snapshot(s, TableId::Countries, &[
                    CountryRow { id: 40, canonical_slot: 4, tag: b"KQA".to_vec(), ..Default::default() },
                    CountryRow { id: 50, canonical_slot: 5, tag: b"KQB".to_vec(), ..Default::default() },
                ]);
                snapshot(s, TableId::CountryLinks, &[
                    CountryLinkRow { id: 40, canonical_slot: 4 },
                    CountryLinkRow { id: 50, canonical_slot: 5 },
                ]);
                snapshot(s, TableId::AirCountryRelations, &[
                    AirCountryRelationRow { country: 4, kind: AirCountryRelationRow::ENEMY, ordinal: 0, other: 50 },
                ]);
                snapshot(s, TableId::Ships, &[
                    ShipRow { id: 1, task_force: 100, ..Default::default() },
                    ShipRow { id: 4, task_force: 300, ..Default::default() },
                ]);
                snapshot(s, TableId::NavalMissionLedgers, &[
                    NavalMissionLedgerRow { owner: 40, region: 7, task_forces: vec![100], ..Default::default() },
                    NavalMissionLedgerRow { owner: 50, region: 7, task_forces: vec![300], ..Default::default() },
                ]);
                snapshot(s, TableId::NavalRegionControl, &[
                    NavalRegionControlRow {
                        viewer: 4,
                        region: 7,
                        friendly: Recorded::Value(150_000),
                        enemy: Recorded::Value(150_000),
                        ratio_friendly: Recorded::Value(150_000),
                        ratio_enemy: Recorded::Value(150_000),
                        own: Recorded::Value(150_000),
                        control_refusal: Vec::new(),
                        share_refusal: Vec::new(),
                    },
                ]);
            }
            _ => {}
        });
        Campaign {
            facts: sea_facts(),
            recording: rec,
            stretches: vec![(0, 0, 3), (0, 5, 5)],
            span: Span::new(0, 5).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn supremacy_fold_records_scores_ships_refusals_series_and_gaps() {
        let campaign = synthetic_campaign();
        let reg = Registration::Chain(&DATASET);
        let instance = SUPREMACY.instance(SUPREMACY.defaults());
        let by_hour = dataset_fixtures::states(&campaign, reg, &instance);
        let series = dataset_fixtures::series(&campaign, reg, &instance);

        let h0 = &by_hour[&0];
        assert_eq!(h0.missing, None);
        let col = |name: &str| h0.table.column(name).unwrap();
        let r_4_7 = h0.table.position(&RowKey::from("4>7")).expect("4>7 row");
        assert_eq!(h0.table.cell(r_4_7, col(COL_NAME)), &Cell::Text(TextValue::Known(Text::new("Outer Reef").unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_FRIENDLY)), &Cell::Value(Value::known(Fixed::from_i64(300_000, 5).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_ENEMY)), &Cell::Value(Value::known(Fixed::from_i64(100_000, 5).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_OWN)), &Cell::Value(Value::known(Fixed::from_i64(200_000, 5).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_SHARE)), &Cell::Value(Value::known(Fixed::from_i64(75_000, 3).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_CONTROL)), &Cell::Value(Value::known(Fixed::from(i64::from(CONTROL_FRIENDLY)))));
        assert_eq!(h0.table.cell(r_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(5))));
        assert_eq!(h0.table.cell(r_4_7, col(COL_ENEMY_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));

        let r_every_9 = h0.table.position(&RowKey::from("*>9")).expect("*>9 row");
        assert_eq!(h0.table.cell(r_every_9, col(COL_VIEWER)), &Cell::Empty);
        assert_eq!(h0.table.cell(r_every_9, col(COL_NAME)), &Cell::Text(TextValue::Known(Text::new("Glass Bight").unwrap())));
        assert_eq!(h0.table.cell(r_every_9, col(COL_SHARE)), &Cell::Value(Value::known(Fixed::from_i64(0, 3).unwrap())));
        assert_eq!(h0.table.cell(r_every_9, col(COL_CONTROL)), &Cell::Value(Value::known(Fixed::from(i64::from(CONTROL_CONTESTED)))));
        assert!(matches!(h0.table.cell(r_every_9, col(COL_OWN_SHIPS)), Cell::Value(Value::NotRecorded(r)) if r.as_str() == EVERY_VIEWER_SHIPS));

        let r_4_12 = h0.table.position(&RowKey::from("4>12")).expect("4>12 row");
        assert_eq!(h0.table.cell(r_4_12, col(COL_NAME)), &Cell::Text(TextValue::Known(Text::new("ZZ_SEA_12").unwrap())), "a region whose name key has no entry is its key, as the game shows it");
        assert!(matches!(h0.table.cell(r_4_12, col(COL_FRIENDLY)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Dominance owner unresolved")));
        assert!(matches!(h0.table.cell(r_4_12, col(COL_CONTROL)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Dominance owner unresolved")));

        let r_4_15 = h0.table.position(&RowKey::from("4>15")).expect("4>15 row");
        assert!(matches!(h0.table.cell(r_4_15, col(COL_NAME)), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Region 15" && reason.as_str().contains("absent")));
        assert!(matches!(h0.table.cell(r_4_15, col(COL_SHARE)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Share roster incomplete")));
        assert!(matches!(h0.table.cell(r_4_15, col(COL_CONTROL)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("absent")));
        assert!(matches!(h0.table.cell(r_4_15, col(COL_RATIO_FRIENDLY)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Share roster incomplete")));
        assert!(matches!(h0.table.cell(r_4_15, col(COL_OWN)), Cell::Value(Value::NotRecorded(r)) if r.as_str() == OWN_MISSING));

        let h1 = &by_hour[&1];
        assert_eq!(h1.missing, None);
        let r1_4_7 = h1.table.position(&RowKey::from("4>7")).expect("h1 4>7");
        assert_eq!(h1.table.cell(r1_4_7, col(COL_CONTROL)), &Cell::Value(Value::known(Fixed::from(i64::from(CONTROL_ENEMY)))));
        assert_eq!(h1.table.cell(r1_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(3))));
        assert!(matches!(h1.table.cell(r1_4_7, col(COL_ENEMY_SHIPS)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("AirCountryRelations") || r.as_str().contains("Air country relations")));
        let r1_4_19 = h1.table.position(&RowKey::from("4>19")).expect("h1 idle 4>19");
        assert!(matches!(h1.table.cell(r1_4_19, col(COL_SHARE)), Cell::Value(Value::NotApplicable(r)) if r.as_str() == NO_ACTIVITY));
        assert!(matches!(h1.table.cell(r1_4_19, col(COL_CONTROL)), Cell::Value(Value::NotApplicable(r)) if r.as_str() == NO_ACTIVITY));

        let h2 = &by_hour[&2];
        assert!(h2.missing.as_deref().is_some_and(|why| why.contains("Naval region control")));

        let h3 = &by_hour[&3];
        assert_eq!(h3.missing, None);
        let r3_4_7 = h3.table.position(&RowKey::from("4>7")).expect("h3 4>7");
        assert_eq!(h3.table.cell(r3_4_7, col(COL_SHARE)), &Cell::Value(Value::known(Fixed::from_i64(76_628, 3).unwrap())), "zero raw enemy is floored by zz_shoals minimum 61_000");
        assert_eq!(h3.table.cell(r3_4_7, col(COL_CONTROL)), &Cell::Value(Value::known(Fixed::from(i64::from(CONTROL_FRIENDLY)))));
        assert_eq!(h3.table.cell(r3_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));
        assert!(matches!(h3.table.cell(r3_4_7, col(COL_ENEMY_SHIPS)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Enemy 50")));

        let h4 = &by_hour[&4];
        assert!(h4.missing.is_some());

        let h5 = &by_hour[&5];
        assert_eq!(h5.missing, None);
        let r5_4_7 = h5.table.position(&RowKey::from("4>7")).expect("h5 4>7");
        assert_eq!(h5.table.cell(r5_4_7, col(COL_NAME)), &Cell::Text(TextValue::Known(Text::new("Outer Reef").unwrap())), "definitions survive a gap");
        assert_eq!(h5.table.cell(r5_4_7, col(COL_SHARE)), &Cell::Value(Value::known(Fixed::from_i64(50_000, 3).unwrap())));
        assert_eq!(h5.table.cell(r5_4_7, col(COL_CONTROL)), &Cell::Value(Value::known(Fixed::from(i64::from(CONTROL_CONTESTED)))));
        assert_eq!(h5.table.cell(r5_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));
        assert_eq!(h5.table.cell(r5_4_7, col(COL_ENEMY_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));

        assert_eq!(series.at(0, series_key(4, 7)), Held::Value(i64::from(CONTROL_FRIENDLY)));
        assert_eq!(series.at(0, series_key(NavalRegionControlRow::EVERY_VIEWER, 9)), Held::Value(i64::from(CONTROL_CONTESTED)));
        assert!(matches!(series.at(0, series_key(4, 12)), Held::Missing(why) if why.contains("Dominance owner unresolved")));
        assert!(matches!(series.at(0, series_key(4, 15)), Held::Missing(why) if why.contains("absent")));
        assert_eq!(series.at(1, series_key(4, 7)), Held::Value(i64::from(CONTROL_ENEMY)));
        assert_eq!(series.at(1, series_key(4, 19)), Held::Absent);
        assert_eq!(series.at(1, series_key(NavalRegionControlRow::EVERY_VIEWER, 9)), Held::Absent);
        assert!(matches!(series.dark(2), Some(ReadDark::Blind(_))));
        assert_eq!(series.at(3, series_key(4, 7)), Held::Value(i64::from(CONTROL_FRIENDLY)));
        assert!(matches!(series.dark(4), Some(ReadDark::Gap(_))));
        assert_eq!(series.at(5, series_key(4, 7)), Held::Value(i64::from(CONTROL_CONTESTED)));

        let scored = |viewer: u32, region: u32, measure: Measure| sided::key(viewer, region, measure).unwrap();
        assert_eq!(SUPREMACY.version, 3, "the series holds both dominance scores beside the control state");
        assert_eq!(scored(4, 7, Measure::Main), series_key(4, 7), "the control state keeps its key");
        assert_eq!(series.at(0, scored(4, 7, Measure::Friendly)), Held::Value(300_000), "each side's dominance is held in hundred-thousandths");
        assert_eq!(series.at(0, scored(4, 7, Measure::Enemy)), Held::Value(100_000));
        assert_eq!(series.at(0, scored(NavalRegionControlRow::EVERY_VIEWER, 9, Measure::Enemy)), Held::Value(200_000), "the shared row holds its scores as it holds its control");
        assert!(matches!(series.at(0, scored(4, 12, Measure::Friendly)), Held::Missing(why) if why.contains("Dominance owner unresolved")), "a refused control reading refuses its scores by the same reason");
        assert_eq!(series.at(0, scored(4, 15, Measure::Friendly)), Held::Value(-10_000), "scores stand when only the terrain minimum is missing");
        assert_eq!(series.at(1, scored(4, 7, Measure::Friendly)), Held::Value(100_000));
        assert_eq!(series.at(1, scored(4, 7, Measure::Enemy)), Held::Value(300_000));
        assert_eq!(series.at(1, scored(4, 19, Measure::Friendly)), Held::Absent, "an idle region holds no scores");
        assert_eq!(series.at(1, scored(4, 15, Measure::Enemy)), Held::Absent, "a region with no row drops its scores");
        assert_eq!(series.at(3, scored(4, 7, Measure::Enemy)), Held::Value(0));
        assert_eq!(series.at(5, scored(4, 7, Measure::Friendly)), Held::Value(150_000));

        let unopened = Campaign { facts: Facts::default(), ..campaign };
        let refused_h0 = &dataset_fixtures::states(&unopened, reg, &instance)[&0];
        let u_4_7 = refused_h0.table.position(&RowKey::from("4>7")).unwrap();
        assert!(matches!(refused_h0.table.cell(u_4_7, col(COL_NAME)), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Region 7" && reason.as_str().contains("not opened")));
        assert!(matches!(refused_h0.table.cell(u_4_7, col(COL_SHARE)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("not opened")));
        assert!(matches!(refused_h0.table.cell(u_4_7, col(COL_CONTROL)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("not opened")));

    }
}
