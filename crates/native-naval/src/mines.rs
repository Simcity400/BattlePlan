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

#[cfg(test)]
mod tests {
    use dataset::definitions::{Decision, DefinitionSource, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
    use dataset::testing::{Campaign, recording, snapshot};
    use dataset::Registration;
    use replay_data::rows::{CountryLinkRow, NavalRegionalMineRow};
    use timeline::Span;

    use super::*;

    struct TestDefs;

    impl DefinitionSource for TestDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            Ok((10..=15).contains(&id).then(|| StrategicRegion {
                name_key: format!("ZZ_MINE_SEA_{id}"),
                sea: Ok(true),
                naval_terrain: None,
            }))
        }

        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"naval-mines-test-defs/v1");
        }
    }

    fn test_facts() -> Facts {
        let mut names = Names::default();
        for id in 10..=14 {
            names.insert(format!("ZZ_MINE_SEA_{id}"), format!("Bexholm Reach {id}"));
        }
        Facts {
            names: Arc::new(names),
            definitions: Arc::new(Definitions::with_source(Arc::new(TestDefs))),
            ..Facts::default()
        }
    }

    fn mine_row(country: u32, kind: u8, region: u32, amount: i64) -> NavalRegionalMineRow {
        NavalRegionalMineRow { country, kind, region, amount }
    }

    #[test]
    fn mines_fold_records_proven_totals_short_extents_unlinked_owners_refusals_and_gaps() {
        let rec = recording(1, |s, h| {
            match h {
                0 => {
                    snapshot(s, TableId::CountryLinks, &[
                        CountryLinkRow { id: 100, canonical_slot: 1 },
                        CountryLinkRow { id: 200, canonical_slot: 2 },
                    ]);
                    snapshot(s, TableId::NavalRegionalMines, &[
                        mine_row(100, 0, 20, 0),
                        mine_row(100, 1, 10, 250_000),
                        mine_row(100, 1, 12, 100_000),
                        mine_row(200, 0, 12, 0),
                        mine_row(200, 1, 10, 150_000),
                    ]);
                }
                1 => {
                    snapshot(s, TableId::CountryLinks, &[
                        CountryLinkRow { id: 100, canonical_slot: 1 },
                        CountryLinkRow { id: 200, canonical_slot: 2 },
                    ]);
                    snapshot(s, TableId::NavalRegionalMines, &[
                        mine_row(100, 0, 20, 0),
                        mine_row(100, 1, 10, 300_000),
                        mine_row(200, 0, 20, 0),
                        mine_row(200, 1, 10, 150_000),
                        mine_row(200, 1, 15, 50_000),
                        mine_row(300, 0, 20, 0),
                    ]);
                }
                2 => {
                    snapshot(s, TableId::CountryLinks, &[
                        CountryLinkRow { id: 100, canonical_slot: 1 },
                    ]);
                    snapshot(s, TableId::NavalRegionalMines, &[
                        mine_row(100, 0, 20, 0),
                        mine_row(100, 1, 10, -50_000),
                    ]);
                }
                3 => {
                    snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 1 }]);
                }
                4 => {
                    snapshot(s, TableId::NavalRegionalMines, &[
                        mine_row(100, 0, 20, 0),
                        mine_row(100, 1, 10, 100_000),
                    ]);
                }
                5 => {
                    snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 1 }]);
                    snapshot::<NavalRegionalMineRow>(s, TableId::NavalRegionalMines, &[]);
                }
                6 => {
                    snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 1 }]);
                    snapshot(s, TableId::NavalRegionalMines, &[
                        mine_row(100, 0, 25, 0),
                        mine_row(100, 1, 11, 425_000),
                    ]);
                }
                7 => {
                    snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 1 }]);
                    dataset::testing::snapshot_in_part(s, TableId::NavalRegionalMines, &[mine_row(100, 0, 25, 0)]);
                }
                _ => {}
            }
        });
        let campaign = Campaign {
            facts: test_facts(),
            recording: rec,
            stretches: vec![(0, 0, 4), (0, 6, 7)],
            span: Span::new(0, 7).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let reg = Registration::Chain(&DATASET);
        let instance = MINES.instance(MINES.defaults());
        let states = dataset_fixtures::states(&campaign, reg, &instance);

        let h0 = &states[&0];
        assert!(h0.missing.is_none());
        let r10 = h0.table.position(&RowKey::from("10")).expect("region 10");
        let r12 = h0.table.position(&RowKey::from("12")).expect("region 12");
        assert_eq!(h0.table.cell(r10, h0.table.column(COL_NAME).unwrap()), &Cell::Text(TextValue::Known(Text::new("Bexholm Reach 10").unwrap())));
        assert_eq!(h0.table.cell(r10, h0.table.column(COL_TOTAL).unwrap()), &Cell::Value(Value::known(Fixed::from_i64(400_000, FIXED5).unwrap())));
        assert_eq!(h0.table.cell(r10, h0.table.column(COL_UNKNOWN_OWNERS).unwrap()), &count(Some(0), None, None));
        assert_eq!(h0.table.cell(r10, h0.table.column("part:1").unwrap()), &Cell::Value(Value::known(Fixed::from_i64(250_000, FIXED5).unwrap())));
        assert_eq!(h0.table.cell(r10, h0.table.column("part:2").unwrap()), &Cell::Value(Value::known(Fixed::from_i64(150_000, FIXED5).unwrap())));
        assert!(matches!(h0.table.cell(r12, h0.table.column(COL_TOTAL).unwrap()), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("1 country")));
        assert_eq!(h0.table.cell(r12, h0.table.column(COL_UNKNOWN_OWNERS).unwrap()), &count(Some(1), None, None));
        assert!(matches!(h0.table.cell(r12, h0.table.column("part:2").unwrap()), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("extent")));

        let h1 = &states[&1];
        let r10 = h1.table.position(&RowKey::from("10")).expect("region 10 at h1");
        let r15 = h1.table.position(&RowKey::from("15")).expect("region 15 at h1");
        assert!(matches!(h1.table.cell(r10, h1.table.column(COL_TOTAL).unwrap()), Cell::Value(Value::NotRecorded(_))));
        assert_eq!(h1.table.cell(r10, h1.table.column(COL_UNKNOWN_OWNERS).unwrap()), &count(Some(1), None, None));
        assert_eq!(h1.table.cell(r15, h1.table.column(COL_NAME).unwrap()), &Cell::Text(TextValue::Known(Text::new("ZZ_MINE_SEA_15").unwrap())));
        assert_eq!(h1.table.cell(r15, h1.table.column("part:1").unwrap()), &Cell::Value(Value::Zero));

        let h2 = &states[&2];
        let r10 = h2.table.position(&RowKey::from("10")).expect("region 10 at h2");
        assert!(matches!(h2.table.cell(r10, h2.table.column(COL_TOTAL).unwrap()), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("negative")));

        let h3 = &states[&3];
        assert!(h3.missing.as_deref().is_some_and(|why| why.ends_with("at this hour")));
        assert_eq!(h3.table.len(), 0);

        let h4 = &states[&4];
        assert!(h4.missing.as_deref().is_some_and(|why| why.ends_with("at this hour")));
        assert_eq!(h4.table.len(), 0);

        let h5 = &states[&5];
        assert!(h5.missing.is_some());
        assert_eq!(h5.table.len(), 0);

        let h6 = &states[&6];
        assert!(h6.missing.is_none());
        assert!(states[&7].missing.as_ref().is_some_and(|why| why.in_part()), "minefields read in part refuse in part: {:?}", states[&7].missing);
        assert!(!h4.missing.as_ref().is_some_and(|why| why.in_part()), "and minefields not read refuse whole");
        let r11 = h6.table.position(&RowKey::from("11")).expect("region 11 at h6");
        assert_eq!(h6.table.cell(r11, h6.table.column(COL_TOTAL).unwrap()), &Cell::Value(Value::known(Fixed::from_i64(425_000, FIXED5).unwrap())));
    }

    #[test]
    fn a_country_recorded_with_two_extents_is_unproven_whatever_order_they_change_in() {
        let rec = recording(1, |s, h| {
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 1 }, CountryLinkRow { id: 200, canonical_slot: 2 }]);
            let mut rows = vec![mine_row(100, 0, 25, 0), mine_row(100, 1, 10, 250_000), mine_row(200, 0, 20, 0), mine_row(200, 1, 11, 70_000), mine_row(200, 1, 14, 50_000)];
            if h != 1 {
                rows.push(mine_row(100, 0, 13, 0));
            }
            snapshot(s, TableId::NavalRegionalMines, &rows);
        });
        let campaign = Campaign { facts: test_facts(), recording: rec, stretches: vec![(0, 0, 2)], span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() };
        let states = dataset_fixtures::states(&campaign, Registration::Chain(&DATASET), &MINES.instance(MINES.defaults()));
        let at = |hour: i32, region: &str, column: &str| {
            let state = &states[&hour];
            state.table.cell(state.table.position(&RowKey::from(region)).expect("a mined region"), state.table.column(column).unwrap()).clone()
        };
        for hour in [0, 2] {
            for region in ["11", "14"] {
                assert_eq!(at(hour, region, COL_UNKNOWN_OWNERS), count(Some(1), None, None), "extents 13 and 25 prove nothing for country 100 in region {region} at hour {hour}");
                assert_eq!(at(hour, region, "part:1"), Cell::Value(Value::NotRecorded(reason(OWNER_EXTENTS_DISAGREE))));
            }
            assert_eq!(at(hour, "10", "part:1"), Cell::Value(Value::known(Fixed::from_i64(250_000, FIXED5).unwrap())), "a recorded amount stands");
        }
        assert_eq!(at(1, "11", COL_UNKNOWN_OWNERS), count(Some(0), None, None), "with extent 13 gone, extent 25 covers region 11");
        assert_eq!(at(1, "14", COL_TOTAL), Cell::Value(Value::known(Fixed::from_i64(50_000, FIXED5).unwrap())));
    }

}
