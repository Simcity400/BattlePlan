use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::{count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COL_REGION: &str = "region";
pub const COL_NAME: &str = "name";
pub const COL_TOTAL: &str = "total";
pub const COL_UNKNOWN_OWNERS: &str = "unknown_owners";
pub const PART_PREFIX: &str = "part:";

pub const FIXED5: u8 = 5;
pub const NEGATIVE_MINES: &str = "Recorded mine count is negative";
pub const OWNER_EXTENT_SHORT: &str = "This country's minefields were not recorded past its extent at this hour";
pub const OWNER_EXTENTS_DISAGREE: &str = "This country's minefields were recorded with more than one extent at this hour";
pub const OVERFLOW_MINES: &str = "Recorded mine count overflows Fixed";
pub const REGION_NOT_IN_DEFINITIONS: &str = "This sea region is not in the recording's game content";
const AMOUNT_MISSING: &str = "This mine amount was not recorded";

pub static MINES: Descriptor = Descriptor {
    name: "naval.mines",
    version: 1,
    title: "Minefields",
    shape: Shape::Table,
    key: "One row per sea region with recorded minefields at the hour, keyed by strategic region id",
    columns: &[
        ColumnSpec::new(COL_REGION, CellKind::Value, "Strategic sea region id").label("Region"),
        ColumnSpec::new(COL_NAME, CellKind::Text, "Sea region name from the recording's strategic region definitions and localisation; partial with the region id and reason when unavailable").label("Sea Region"),
        ColumnSpec::new(COL_TOTAL, CellKind::Value, "Total mines laid in this sea region when every country's extent covers the region and every owner links to a holder slot; not recorded with the reason otherwise").label("Mines").decimals(FIXED5).unit("Mines"),
        ColumnSpec::new(COL_UNKNOWN_OWNERS, CellKind::Value, "Number of countries whose mine count in this sea region is not proven at this hour (missing country link, extent shorter than the region id, or more than one recorded extent)").label("Unrecorded Owners"),
        ColumnSpec::new(PART_PREFIX, CellKind::Value, "Mines laid in this sea region by the canonical holder slot named after 'part:', in fixed-point mines; not recorded when that country's extent did not reach this region").family().decimals(FIXED5).unit("Mines"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose NavalRegionalMines table is not complete, or whose CountryLinks table is not complete while mine rows exist, is refused naming the table's refusal; a region whose total cannot be proven because of unlinked countries or short country extents marks total and affected owner parts as not recorded with the reason; recording gaps clear rows and refuse the hour",
};

const INPUTS: &[Input] = &[
    Input { table: TableId::NavalRegionalMines, columns: &["amount"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &MINES,
    inputs: INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Fold> {
    Box::new(MinesFold::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)))
}

pub fn mines_format() -> Format {
    Format::Number(NumberFormat::new(1))
}

pub fn base_columns() -> Vec<Column> {
    vec![
        Column::new(COL_REGION, "Region").format(Format::Integer),
        Column::new(COL_NAME, "Sea Region"),
        Column::new(COL_TOTAL, "Mines").format(mines_format()),
        Column::new(COL_UNKNOWN_OWNERS, "Unrecorded Owners").format(Format::Integer),
    ]
}

pub fn table_columns(slots: &[u32]) -> Vec<Column> {
    let mut columns = base_columns();
    for &slot in slots {
        columns.push(Column::new(format!("{PART_PREFIX}{slot}"), slot.to_string()).format(mines_format()));
    }
    columns
}

pub fn partial_region_name(region: u32, why: &str) -> TextValue {
    TextValue::Partial {
        text: Text::new(format!("Region {region}")).expect("region id is non-empty"),
        reason: reason(why),
        bound: Bound::Partial,
    }
}

fn fixed5_value(raw: i64) -> Value {
    if raw < 0 {
        return Value::NotRecorded(reason(NEGATIVE_MINES));
    }
    if raw == 0 {
        return Value::Zero;
    }
    match Fixed::from_i64(raw, FIXED5) {
        Ok(value) => Value::known(value),
        Err(_) => Value::NotRecorded(reason(OVERFLOW_MINES)),
    }
}

fn sum_mines_i128(sum: i128) -> Value {
    if sum < 0 {
        return Value::NotRecorded(reason(NEGATIVE_MINES));
    }
    if sum == 0 {
        return Value::Zero;
    }
    match i64::try_from(sum).ok().and_then(|v| Fixed::from_i64(v, FIXED5).ok()) {
        Some(value) => Value::known(value),
        None => Value::NotRecorded(reason(OVERFLOW_MINES)),
    }
}

fn unknown_owners_reason(unknown: u32) -> String {
    format!("{} had unrecorded minefields here", widget_data::format::counted(unknown, "country", "countries"))
}

struct CountryVector {
    extent: Option<u32>,
    disagrees: bool,
    amounts: BTreeMap<u32, Option<i64>>,
}

struct MinesFold {
    shown: Shown<u32>,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    region_names: HashMap<u32, TextValue>,
    extents: HashMap<u32, BTreeSet<u32>>,
    amounts: HashMap<(u32, u32), Option<i64>>,
    links: HashMap<u32, u32>,
    links_synced: bool,
    active_slots: Vec<u32>,
    active_regions: BTreeSet<u32>,
    refused: bool,
    col_amount: usize,
    col_link_slot: usize,
}

impl MinesFold {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            shown: Shown::new(base_columns()),
            names,
            definitions,
            region_names: HashMap::new(),
            extents: HashMap::new(),
            amounts: HashMap::new(),
            links: HashMap::new(),
            links_synced: false,
            active_slots: Vec::new(),
            active_regions: BTreeSet::new(),
            refused: false,
            col_amount: fold::column(TableId::NavalRegionalMines, "amount"),
            col_link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
        }
    }

    fn resolve_region_name(&mut self, region: u32) -> TextValue {
        if let Some(cached) = self.region_names.get(&region) {
            return cached.clone();
        }
        let resolved = match self.definitions.strategic_region(region) {
            Ok(Some(def)) => match self.names.text(&def.name_key) {
                TextValue::Known(text) => TextValue::Known(text),
                TextValue::Partial { reason, .. }
                | TextValue::NotRecorded(reason)
                | TextValue::NotApplicable(reason)
                | TextValue::Pending(reason) => partial_region_name(region, reason.as_str()),
            },
            Ok(None) => partial_region_name(region, REGION_NOT_IN_DEFINITIONS),
            Err(why) => partial_region_name(region, &why),
        };
        self.region_names.insert(region, resolved.clone());
        resolved
    }

    fn clear_mirrors(&mut self) {
        self.extents.clear();
        self.amounts.clear();
        self.links.clear();
        self.links_synced = false;
    }

    fn reset_empty(&mut self, refusal: Option<widget_data::missing::Missing>) {
        self.shown.clear();
        if !self.active_slots.is_empty() {
            self.active_slots.clear();
            self.shown.reset(base_columns());
        }
        self.active_regions.clear();
        self.refused = refusal.is_some();
        self.shown.refuse(refusal);
    }

    fn sync_mines(&mut self, mines: &In<'_>, rebuild: bool) {
        if rebuild || mines.whole || mines.moved {
            self.extents.clear();
            self.amounts.clear();
            for (slot, key) in mines.rows() {
                let raw = (key >> 33) as u32;
                let kind = ((key >> 32) & 1) as u8;
                let region = key as u32;
                match kind {
                    0 => {
                        self.extents.entry(raw).or_default().insert(region);
                    }
                    _ => {
                        self.amounts.insert((raw, region), mines.number(self.col_amount, slot));
                    }
                }
            }
            return;
        }
        for &(_, key) in mines.deleted() {
            let raw = (key >> 33) as u32;
            let kind = ((key >> 32) & 1) as u8;
            let region = key as u32;
            match kind {
                0 => {
                    if let Some(extents) = self.extents.get_mut(&raw) {
                        extents.remove(&region);
                        if extents.is_empty() {
                            self.extents.remove(&raw);
                        }
                    }
                }
                _ => {
                    self.amounts.remove(&(raw, region));
                }
            }
        }
        for (slot, key) in mines.touched() {
            let raw = (key >> 33) as u32;
            let kind = ((key >> 32) & 1) as u8;
            let region = key as u32;
            match kind {
                0 => {
                    self.extents.entry(raw).or_default().insert(region);
                }
                _ => {
                    self.amounts.insert((raw, region), mines.number(self.col_amount, slot));
                }
            }
        }
    }

    fn sync_links(&mut self, links: &In<'_>, rebuild: bool) {
        if rebuild || !self.links_synced || links.whole || links.moved {
            self.links.clear();
            for (slot, key) in links.rows() {
                if let (Ok(raw), Some(canonical)) = (u32::try_from(key), links.number(self.col_link_slot, slot).and_then(|v| u32::try_from(v).ok())) {
                    self.links.insert(raw, canonical);
                }
            }
            self.links_synced = true;
            return;
        }
        for &(_, key) in links.deleted() {
            if let Ok(raw) = u32::try_from(key) {
                self.links.remove(&raw);
            }
        }
        for (slot, key) in links.touched() {
            if let Ok(raw) = u32::try_from(key) {
                match links.number(self.col_link_slot, slot).and_then(|v| u32::try_from(v).ok()) {
                    Some(canonical) => {
                        self.links.insert(raw, canonical);
                    }
                    None => {
                        self.links.remove(&raw);
                    }
                }
            }
        }
    }

    fn publish(&mut self) {
        let mut vectors: BTreeMap<u32, CountryVector> = BTreeMap::new();
        for (&raw, extents) in &self.extents {
            let vector = vectors.entry(raw).or_insert_with(|| CountryVector { extent: None, disagrees: false, amounts: BTreeMap::new() });
            if extents.len() == 1 {
                vector.extent = extents.first().copied();
            } else {
                vector.disagrees = true;
            }
        }
        for (&(raw, region), &amount) in &self.amounts {
            vectors.entry(raw).or_insert_with(|| CountryVector { extent: None, disagrees: false, amounts: BTreeMap::new() }).amounts.insert(region, amount);
        }

        let mut mined_regions: BTreeSet<u32> = BTreeSet::new();
        let mut slot_set: BTreeSet<u32> = BTreeSet::new();
        let mut unnamed: u32 = 0;
        let mut named: Vec<(u32, &CountryVector)> = Vec::new();
        let mut by_slot: BTreeMap<u32, Vec<&CountryVector>> = BTreeMap::new();

        for (raw, vector) in &vectors {
            for &region in vector.amounts.keys() {
                mined_regions.insert(region);
            }
            match self.links.get(raw).copied() {
                Some(slot) => {
                    if !vector.amounts.is_empty() {
                        slot_set.insert(slot);
                    }
                    named.push((slot, vector));
                    by_slot.entry(slot).or_default().push(vector);
                }
                None => {
                    unnamed = unnamed.saturating_add(1);
                }
            }
        }

        if mined_regions.is_empty() {
            self.reset_empty(None);
            return;
        }

        let new_slots: Vec<u32> = slot_set.into_iter().collect();
        let columns_changed = new_slots != self.active_slots;
        if columns_changed {
            self.shown.reset(table_columns(&new_slots));
            self.active_slots = new_slots;
        } else {
            let stale: Vec<u32> = self.active_regions.difference(&mined_regions).copied().collect();
            for region in stale {
                self.shown.remove(region);
            }
        }

        self.refused = false;
        self.shown.refuse(None);

        for &region in &mined_regions {
            let region_name = self.resolve_region_name(region);
            let mut unknown_owners = unnamed;
            for (_, vector) in &named {
                if !vector.amounts.contains_key(&region) && vector.extent.is_none_or(|extent| extent <= region) {
                    unknown_owners = unknown_owners.saturating_add(1);
                }
            }

            let mut total_sum: i128 = 0;
            let mut negative = false;
            let mut missing_amount = false;
            for vector in vectors.values() {
                if let Some(amount) = vector.amounts.get(&region) {
                    match amount {
                        Some(v) if *v < 0 => negative = true,
                        Some(v) => total_sum += i128::from(*v),
                        None => missing_amount = true,
                    }
                }
            }

            let total_value = if negative {
                Value::NotRecorded(reason(NEGATIVE_MINES))
            } else if missing_amount {
                Value::NotRecorded(reason(AMOUNT_MISSING))
            } else if unknown_owners > 0 {
                Value::NotRecorded(reason(&unknown_owners_reason(unknown_owners)))
            } else {
                sum_mines_i128(total_sum)
            };

            let mut cells = Vec::with_capacity(4 + self.active_slots.len());
            cells.push(count(Some(i64::from(region)), None, None));
            cells.push(Cell::Text(region_name));
            cells.push(Cell::Value(total_value));
            cells.push(count(Some(i64::from(unknown_owners)), None, None));

            for &slot in &self.active_slots {
                let part_value = match by_slot.get(&slot) {
                    Some(slot_vectors) => {
                        let mut slot_sum: i128 = 0;
                        let mut slot_neg = false;
                        let mut slot_missing = false;
                        let mut slot_short = false;
                        let mut slot_disagrees = false;
                        for vector in slot_vectors {
                            match vector.amounts.get(&region) {
                                Some(Some(v)) if *v < 0 => slot_neg = true,
                                Some(Some(v)) => slot_sum += i128::from(*v),
                                Some(None) => slot_missing = true,
                                None if vector.disagrees => slot_disagrees = true,
                                None => {
                                    if vector.extent.is_none_or(|extent| extent <= region) {
                                        slot_short = true;
                                    }
                                }
                            }
                        }
                        if slot_neg {
                            Value::NotRecorded(reason(NEGATIVE_MINES))
                        } else if slot_missing {
                            Value::NotRecorded(reason(AMOUNT_MISSING))
                        } else if slot_disagrees {
                            Value::NotRecorded(reason(OWNER_EXTENTS_DISAGREE))
                        } else if slot_short {
                            Value::NotRecorded(reason(OWNER_EXTENT_SHORT))
                        } else if slot_vectors.len() == 1 && slot_sum <= i128::from(i64::MAX) {
                            fixed5_value(slot_sum as i64)
                        } else {
                            sum_mines_i128(slot_sum)
                        }
                    }
                    None => Value::NotRecorded(reason(OWNER_EXTENT_SHORT)),
                };
                cells.push(Cell::Value(part_value));
            }

            self.shown.set(region, RowKey::new(region.to_string()), cells);
        }

        self.active_regions = mined_regions;
    }
}

impl Fold for MinesFold {
    fn hour(&mut self, at: &Hour<'_>) {
        let mines = at.input(0);
        let links = at.input(1);

        if at.fresh {
            self.clear_mirrors();
        }

        if !mines.complete() {
            self.clear_mirrors();
            self.reset_empty(Some(mines.refused("Minefields are")));
            return;
        }

        let need_rebuild = at.fresh || self.refused;
        if !need_rebuild && mines.quiet() && !mines.moved && links.quiet() && !links.moved {
            return;
        }

        self.sync_mines(&mines, need_rebuild);

        if self.amounts.is_empty() && self.extents.is_empty() {
            self.links.clear();
            self.links_synced = false;
            self.reset_empty(None);
            return;
        }

        if !links.complete() {
            self.links.clear();
            self.links_synced = false;
            self.reset_empty(Some(widget_data::missing::Missing::whole("Minefields cannot be placed on a country at this hour")));
            return;
        }

        self.sync_links(&links, need_rebuild);
        self.publish();
    }

    fn gap(&mut self, why: &str) {
        self.clear_mirrors();
        self.reset_empty(Some(why.into()));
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
