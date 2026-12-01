use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::level::RECORDED;
use dataset::rows::{Population, count, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use game_model::naval_supremacy::{check_roster_ordinals, dominance_share_bps, mission_ships_for_ledger};
use replay_data::rows::{AirCountryRelationRow, NavalRegionControlRow, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COL_VIEWER: &str = "viewer";
pub const COL_REGION: &str = "region";
pub const COL_FRIENDLY: &str = "friendly";
pub const COL_ENEMY: &str = "enemy";
pub const COL_RATIO_FRIENDLY: &str = "ratio_friendly";
pub const COL_RATIO_ENEMY: &str = "ratio_enemy";
pub const COL_OWN: &str = "own";
pub const COL_SCORE_SHARE: &str = "score_share";
pub const COL_OWN_SHIPS: &str = "own_ships";
pub const COL_ENEMY_SHIPS: &str = "enemy_ships";

pub const ABSENT: &str = "NavalRegionControl holds no active reading for this country and sea region at this hour";
pub const EVERY_VIEWER_SHIPS: &str = "Mission-registered ships are counted only on a country's own region row";
pub const REGION_NAME_MISSING: &str = "Strategic region definitions are not yet carried in dataset::Facts, so this region's name key is not known and it is shown by its recorded id";
pub const CONTROL_OPERANDS_MISSING: &str = "Naval region control's operands were not recorded at this hour";
pub const SHARE_OPERANDS_MISSING: &str = "Naval region share operands were not recorded at this hour";
pub const OWN_MISSING: &str = "The viewer's own dominance score was not recorded at this hour";
pub const NO_ACTIVITY: &str = "No naval activity";
pub const UNSCALED: &str = "The recorded figure does not fit a number the table can show";
pub const LEDGER_TASK_FORCES_MISSING: &str = "Naval mission ledger task forces were not recorded at this hour";
pub const REFUSAL_NOT_TEXT: &str = "Naval region control recorded a refusal that is not valid text";
pub const ENEMY_TARGET_MISSING: &str = "An enemy relation's target country was not recorded at this hour";

pub static SUPREMACY: Descriptor = Descriptor {
    name: "naval.supremacy",
    version: 1,
    title: "Naval supremacy by sea region",
    shape: Shape::Table,
    key: "The viewer country's canonical slot and the sea region's recorded id (slot>region, or *>region for the fallback row shared by viewers without their own row); the companion series is keyed by (viewer << 32) | region and holds the friendly share of recorded dominance score in hundredths of a percent (0..=10000)",
    columns: &[
        ColumnSpec::new(COL_VIEWER, CellKind::Value, "The viewing country's canonical holder slot (matching #slot in world.countries), or empty on a fallback row for viewers without their own row").label("Viewer"),
        ColumnSpec::new(COL_REGION, CellKind::Value, "The sea region's recorded strategic region id").label("Region"),
        ColumnSpec::new(COL_FRIENDLY, CellKind::Value, "Friendly naval dominance score in the region for the viewer (hundred-thousandths)").label("Friendly score").unit("dominance").decimals(5),
        ColumnSpec::new(COL_ENEMY, CellKind::Value, "Hostile naval dominance score in the region for the viewer (hundred-thousandths)").label("Hostile score").unit("dominance").decimals(5),
        ColumnSpec::new(COL_RATIO_FRIENDLY, CellKind::Value, "Friendly dominance score used in the share ratio (hundred-thousandths)").label("Ratio friendly").unit("dominance").decimals(5),
        ColumnSpec::new(COL_RATIO_ENEMY, CellKind::Value, "Raw hostile dominance score used in the share ratio before terrain minimum (hundred-thousandths)").label("Ratio hostile").unit("dominance").decimals(5),
        ColumnSpec::new(COL_OWN, CellKind::Value, "The viewer's own naval dominance score in the region (hundred-thousandths)").label("Own score").unit("dominance").decimals(5),
        ColumnSpec::new(COL_SCORE_SHARE, CellKind::Value, "Friendly share of recorded friendly plus hostile dominance score in percent (0..=100%); terrain-floored game share and control thresholds await SeaContent in dataset::Facts").label("Friendly share").unit("%").decimals(2),
        ColumnSpec::new(COL_OWN_SHIPS, CellKind::Value, "Mission-registered ships of the viewer in the region").label("Friendly ships").unit("ships"),
        ColumnSpec::new(COL_ENEMY_SHIPS, CellKind::Value, "Mission-registered ships of the viewer's enemies in the region").label("Hostile ships").unit("ships"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused, naming why, while NavalRegionControl is not complete; a recorded control_refusal or share_refusal marks its scores and share not recorded with that reason; negative dominance scores mark score_share not recorded by name; idle regions (zero friendly and hostile score) mark score_share not applicable and emit no series tile; missing Ships, NavalMissionLedgers, Countries, CountryLinks, or AirCountryRelations withhold the affected ship counts by name while keeping recorded scores",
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
    open: |_, _| Box::new(NavalSupremacy::new()),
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

pub fn region_name(region: u32) -> TextValue {
    match Text::new(format!("Region {region}")) {
        Ok(text) => TextValue::Partial { text, reason: reason(REGION_NAME_MISSING), bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(reason(REGION_NAME_MISSING)),
    }
}

pub fn table_columns() -> Vec<Column> {
    SUPREMACY
        .columns
        .iter()
        .map(|c| match c.key {
            COL_SCORE_SHARE => Column::new(c.key, c.label).format(Format::RecordedPercent),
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

fn score_share_cell(reading: &ControlReading) -> Cell {
    if let Some(why) = &reading.control_refusal {
        return Cell::Value(Value::NotRecorded(reason(why)));
    }
    match (reading.friendly, reading.enemy) {
        (Some(f), Some(e)) => match dominance_share_bps(f, e) {
            Ok(Some(bps)) => Cell::Value(Fixed::from_i64(bps, 2).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known)),
            Ok(None) => Cell::Value(Value::NotApplicable(reason(NO_ACTIVITY))),
            Err(why) => Cell::Value(Value::NotRecorded(reason(why))),
        },
        _ => Cell::Value(Value::NotRecorded(reason(CONTROL_OPERANDS_MISSING))),
    }
}

fn series_reading(reading: &ControlReading) -> Option<Reading> {
    if let Some(why) = &reading.control_refusal {
        return Some(Reading::Missing(Arc::from(why.as_str())));
    }
    match (reading.friendly, reading.enemy) {
        (Some(f), Some(e)) => match dominance_share_bps(f, e) {
            Ok(Some(bps)) => Some(Reading::Value(bps)),
            Ok(None) => None,
            Err(why) => Some(Reading::Missing(Arc::from(why))),
        },
        _ => Some(Reading::Missing(Arc::from(CONTROL_OPERANDS_MISSING))),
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
        Self::new()
    }
}

impl NavalSupremacy {
    pub fn new() -> Self {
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
        let Some(reading) = self.control.get(&key) else {
            self.shown.remove(key);
            return;
        };
        let (viewer, region) = split_series_key(key);
        let viewer_cell = if viewer == NavalRegionControlRow::EVERY_VIEWER {
            Cell::Empty
        } else {
            count(Some(i64::from(viewer)), None, None)
        };
        let (own_ships, enemy_ships) = self.ship_cells(viewer, region);
        let cells = vec![
            viewer_cell,
            count(Some(i64::from(region)), None, None),
            fixed5_cell(reading.friendly, reading.control_refusal.as_deref(), CONTROL_OPERANDS_MISSING),
            fixed5_cell(reading.enemy, reading.control_refusal.as_deref(), CONTROL_OPERANDS_MISSING),
            fixed5_cell(reading.ratio_friendly, reading.share_refusal.as_deref(), SHARE_OPERANDS_MISSING),
            fixed5_cell(reading.ratio_enemy, reading.share_refusal.as_deref(), SHARE_OPERANDS_MISSING),
            fixed5_cell(reading.own, None, OWN_MISSING),
            score_share_cell(reading),
            own_ships,
            enemy_ships,
        ];
        self.shown.set(key, row_key(viewer, region), cells);
    }

    fn write_series_key(&mut self, key: u64) {
        if key == RECORDED {
            return;
        }
        match self.control.get(&key).and_then(series_reading) {
            Some(reading) => self.series.set(key, reading),
            None => self.series.gone(key),
        }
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
            let stale: Vec<u64> = self.series.keys().filter(|k| !live.contains(k)).collect();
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
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Self::new();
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

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bake::testing::{Dark as ReadDark, Held};
    use dataset::Registration;
    use dataset::testing::{Campaign, recording, snapshot};
    use replay_data::rows::{
        AirCountryRelationRow, CountryLinkRow, CountryRow, NavalMissionLedgerRow, NavalRegionControlRow, Recorded, ShipRow, TableId,
    };
    use timeline::Span;
    use widget_core::{Fixed, Value};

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
            facts: dataset::Facts::default(),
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
        let by_hour = bake::testing::states(&campaign, reg, &instance);
        let series = bake::testing::series(&campaign, reg, &instance);

        let h0 = &by_hour[&0];
        assert_eq!(h0.missing, None);
        let col = |name: &str| h0.table.column(name).unwrap();
        let r_4_7 = h0.table.position(&RowKey::from("4>7")).expect("4>7 row");
        assert_eq!(h0.table.cell(r_4_7, col(COL_FRIENDLY)), &Cell::Value(Value::known(Fixed::from_i64(300_000, 5).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_ENEMY)), &Cell::Value(Value::known(Fixed::from_i64(100_000, 5).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_OWN)), &Cell::Value(Value::known(Fixed::from_i64(200_000, 5).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_SCORE_SHARE)), &Cell::Value(Value::known(Fixed::from_i64(7_500, 2).unwrap())));
        assert_eq!(h0.table.cell(r_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(5))));
        assert_eq!(h0.table.cell(r_4_7, col(COL_ENEMY_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));

        let r_every_9 = h0.table.position(&RowKey::from("*>9")).expect("*>9 row");
        assert_eq!(h0.table.cell(r_every_9, col(COL_VIEWER)), &Cell::Empty);
        assert_eq!(h0.table.cell(r_every_9, col(COL_SCORE_SHARE)), &Cell::Value(Value::known(Fixed::from_i64(0, 2).unwrap())));
        assert!(matches!(h0.table.cell(r_every_9, col(COL_OWN_SHIPS)), Cell::Value(Value::NotRecorded(r)) if r.as_str() == EVERY_VIEWER_SHIPS));

        let r_4_12 = h0.table.position(&RowKey::from("4>12")).expect("4>12 row");
        assert!(matches!(h0.table.cell(r_4_12, col(COL_FRIENDLY)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Dominance owner unresolved")));
        assert!(matches!(h0.table.cell(r_4_12, col(COL_SCORE_SHARE)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Dominance owner unresolved")));

        let r_4_15 = h0.table.position(&RowKey::from("4>15")).expect("4>15 row");
        assert!(matches!(h0.table.cell(r_4_15, col(COL_SCORE_SHARE)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("negative")));
        assert!(matches!(h0.table.cell(r_4_15, col(COL_RATIO_FRIENDLY)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Share roster incomplete")));
        assert!(matches!(h0.table.cell(r_4_15, col(COL_OWN)), Cell::Value(Value::NotRecorded(r)) if r.as_str() == OWN_MISSING));

        let h1 = &by_hour[&1];
        assert_eq!(h1.missing, None);
        let r1_4_7 = h1.table.position(&RowKey::from("4>7")).expect("h1 4>7");
        assert_eq!(h1.table.cell(r1_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(3))));
        assert!(matches!(h1.table.cell(r1_4_7, col(COL_ENEMY_SHIPS)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("AirCountryRelations") || r.as_str().contains("Air country relations")));
        let r1_4_19 = h1.table.position(&RowKey::from("4>19")).expect("h1 idle 4>19");
        assert!(matches!(h1.table.cell(r1_4_19, col(COL_SCORE_SHARE)), Cell::Value(Value::NotApplicable(r)) if r.as_str() == NO_ACTIVITY));

        let h2 = &by_hour[&2];
        assert!(h2.missing.as_deref().is_some_and(|why| why.contains("Naval region control")));

        let h3 = &by_hour[&3];
        assert_eq!(h3.missing, None);
        let r3_4_7 = h3.table.position(&RowKey::from("4>7")).expect("h3 4>7");
        assert_eq!(h3.table.cell(r3_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));
        assert!(matches!(h3.table.cell(r3_4_7, col(COL_ENEMY_SHIPS)), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Enemy 50")));

        let h4 = &by_hour[&4];
        assert!(h4.missing.is_some());

        let h5 = &by_hour[&5];
        assert_eq!(h5.missing, None);
        let r5_4_7 = h5.table.position(&RowKey::from("4>7")).expect("h5 4>7");
        assert_eq!(h5.table.cell(r5_4_7, col(COL_SCORE_SHARE)), &Cell::Value(Value::known(Fixed::from_i64(5_000, 2).unwrap())));
        assert_eq!(h5.table.cell(r5_4_7, col(COL_OWN_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));
        assert_eq!(h5.table.cell(r5_4_7, col(COL_ENEMY_SHIPS)), &Cell::Value(Value::known(Fixed::integer(1))));

        assert_eq!(series.at(0, series_key(4, 7)), Held::Value(7_500));
        assert_eq!(series.at(0, series_key(NavalRegionControlRow::EVERY_VIEWER, 9)), Held::Value(0));
        assert!(matches!(series.at(0, series_key(4, 12)), Held::Missing(why) if why.contains("Dominance owner unresolved")));
        assert!(matches!(series.at(0, series_key(4, 15)), Held::Missing(why) if why.contains("negative")));
        assert_eq!(series.at(1, series_key(4, 7)), Held::Value(2_500));
        assert_eq!(series.at(1, series_key(4, 19)), Held::Absent);
        assert_eq!(series.at(1, series_key(NavalRegionControlRow::EVERY_VIEWER, 9)), Held::Absent);
        assert!(matches!(series.dark(2), Some(ReadDark::Blind(_))));
        assert_eq!(series.at(3, series_key(4, 7)), Held::Value(10_000));
        assert!(matches!(series.dark(4), Some(ReadDark::Gap(_))));
        assert_eq!(series.at(5, series_key(4, 7)), Held::Value(5_000));

        bake::testing::check_dataset(&campaign, reg, &instance, &[2, 4]).unwrap();
    }
}
