use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::army::{Groups, Part};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, ParamSpec, Shape, Shown, State};
use replay_data::rows::TableId;
use views::series::part_key;
use widget_core::model::{Cell, Column, Paint, RowKey};
use widget_core::{Bound, Text, TextValue};

pub const UNATTRIBUTED_PART: u32 = 0;

pub fn part_of(key: &str) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    for &byte in key.as_bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    if hash == UNATTRIBUTED_PART { 1 } else { hash }
}

pub const ABSENT: &str = "ArmyTotals holds no row for this slot at this hour";
const NO_TOTAL: &str = "Battalions were not recorded at this hour";
const NOT_SPLIT: &str = "Part breakdown was not recorded at this hour";
const NOT_COUNTED: &str = "The battalions of a unit group were not recorded at this hour";
const NEGATIVE_COUNT: &str = "A unit group's battalion count is negative at this hour";
const NOT_RECONCILED: &str = "Part breakdown exceeds the recorded battalion total at this hour";
const UNATTRIBUTED_LABEL: &str = "Unattributed";
const UNRESOLVED_GROUP: &str = "The sub-unit group was not resolved from the recording's content";
const UNNAMED_GROUP: &str = "Unnamed unit group";

pub const KEY_COL: ColumnSpec = ColumnSpec::new("key", CellKind::Text, "The unit group's recorded key").label("Key");

pub static ARMY_PARTS: Descriptor = Descriptor {
    name: "land.army-parts",
    version: 3,
    title: "Army battalions by unit group",
    shape: Shape::Table,
    key: "Table rows are keyed by #<part> (one row per active unit group with its localised name and paint from the recording's content, plus #0 for Unattributed battalions when ArmyTotals exceeds the recorded ArmyMix sum); the series is keyed by (slot << 32) | part where slot is the holder slot and part is the unit group's deterministic hash",
    columns: &[NAME, PAINT, ART, KEY_COL],
    cadence: Cadence::Hourly,
    content: true,
    params: &[ParamSpec {
        name: "count",
        choices: &["owner", "host"],
        default: "owner",
        meaning: "Whether expeditionary battalions count for the country that owns them or the one hosting them",
    }],
    missing: "The hour is refused (and the series dark) while TagHolders, ArmyTotals or ArmyMix is not complete; a slot whose total or unit-group breakdown is not recorded, negative or exceeds the total emits not recorded with its reason; when ArmyTotals exceeds the recorded unit-group sum, the difference is shown as Unattributed (#0); an unresolved sub-unit token shows as partial with its token number",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &ARMY_PARTS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ArmyTotals, columns: &["owner_battalions", "host_battalions"], keyed: false },
        Input { table: TableId::ArmyMix, columns: &["battalions"], keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |instance, facts| fold::lent(ArmyParts::new(facts, instance.params.get("count") == Some("host")), facts, DATASET.inputs),
};

fn table_columns() -> Vec<Column> {
    ARMY_PARTS.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PartMeta {
    key: String,
    label: String,
    missing: Option<String>,
    paint: Option<u8>,
}

impl PartMeta {
    fn unattributed() -> Self {
        Self { key: "__unattributed__".to_owned(), label: UNATTRIBUTED_LABEL.to_owned(), missing: None, paint: None }
    }

    fn from_part(part: &Part, groups: &Groups) -> Self {
        let missing = part
            .missing
            .clone()
            .or_else(|| part.key.starts_with("unknown:").then(|| UNRESOLVED_GROUP.to_owned()))
            .or_else(|| part.label.trim().is_empty().then(|| UNRESOLVED_GROUP.to_owned()));
        let label = if missing.is_some() { String::new() } else { part.label.clone() };
        Self { key: part.key.clone(), label, missing, paint: groups.ordinal(&part.key).map(|ord| (ord % 256) as u8) }
    }
}

fn known_cell(text: &str) -> Cell {
    match Text::new(text) {
        Ok(text) => Cell::Text(TextValue::Known(text)),
        Err(_) => Cell::Empty,
    }
}

fn unnamed(why: &str) -> Cell {
    match Text::new(UNNAMED_GROUP) {
        Ok(text) => Cell::Text(TextValue::Partial { text, reason: reason(why), bound: Bound::Partial }),
        Err(_) => Cell::Text(TextValue::NotRecorded(reason(why))),
    }
}

fn name_cell(meta: &PartMeta) -> Cell {
    match &meta.missing {
        Some(why) => unnamed(why),
        None => match Text::new(meta.label.as_str()) {
            Ok(text) => Cell::Text(TextValue::Known(text)),
            Err(_) => unnamed(UNRESOLVED_GROUP),
        },
    }
}

pub struct ArmyParts {
    groups: Arc<Groups>,
    host: bool,
    shown: Shown<u32>,
    series: SeriesOut,
    totals: HashMap<u32, Option<i64>>,
    mix: HashMap<u32, BTreeMap<u32, Option<i64>>>,
    literals: HashMap<u32, Arc<str>>,
    unresolved: bool,
    emitted_slot_parts: HashMap<u32, BTreeMap<u32, PartMeta>>,
    label_counts: BTreeMap<u32, BTreeMap<PartMeta, u32>>,
    total_col: usize,
    battalions_col: usize,
    literal_col: usize,
    stale: bool,
    refused: Option<String>,
}

impl ArmyParts {
    pub fn new(facts: &Facts, host: bool) -> Self {
        Self {
            groups: Arc::clone(&facts.groups),
            host,
            shown: Shown::new(table_columns()),
            series: SeriesOut::new(ABSENT),
            totals: HashMap::new(),
            mix: HashMap::new(),
            literals: HashMap::new(),
            unresolved: false,
            emitted_slot_parts: HashMap::new(),
            label_counts: BTreeMap::new(),
            total_col: fold::column(TableId::ArmyTotals, if host { "host_battalions" } else { "owner_battalions" }),
            battalions_col: fold::column(TableId::ArmyMix, "battalions"),
            literal_col: fold::column(TableId::LexicalTokens, "literal"),
            stale: true,
            refused: None,
        }
    }

    fn literal(&mut self, token: u32, tokens: &In<'_>) -> Option<Arc<str>> {
        if let Some(literal) = self.literals.get(&token) {
            return Some(Arc::clone(literal));
        }
        let slot = tokens.find(u128::from(token)).filter(|&slot| tokens.witnessed(slot))?;
        let raw = tokens.text(self.literal_col, slot)?;
        let cut = raw.split(|&b| b == 0).next().unwrap_or_default();
        let literal: Arc<str> = Arc::from(std::str::from_utf8(cut).ok().filter(|s| !s.is_empty())?);
        self.literals.insert(token, Arc::clone(&literal));
        Some(literal)
    }

    fn resolve_slot(&mut self, holders: &Holders, slot: u32, tokens: &In<'_>) -> BTreeMap<u32, (Reading, PartMeta)> {
        if !holders.holding().held(slot) {
            return BTreeMap::new();
        }
        let Some(&total) = self.totals.get(&slot) else {
            return BTreeMap::new();
        };
        let Some(total) = total else {
            let mut out = BTreeMap::new();
            out.insert(UNATTRIBUTED_PART, (Reading::Missing(Arc::from(NO_TOTAL)), PartMeta::unattributed()));
            return out;
        };
        let entries: Vec<(u32, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&t, &v)| (t, v)).collect();
        if entries.is_empty() {
            let mut out = BTreeMap::new();
            if total != 0 {
                out.insert(UNATTRIBUTED_PART, (Reading::Missing(Arc::from(NOT_SPLIT)), PartMeta::unattributed()));
            }
            return out;
        }
        let mut sums: BTreeMap<u32, (i64, PartMeta)> = BTreeMap::new();
        let mut grand: i128 = 0;
        for (token, count) in entries {
            let Some(count) = count else {
                let mut out = BTreeMap::new();
                out.insert(UNATTRIBUTED_PART, (Reading::Missing(Arc::from(NOT_COUNTED)), PartMeta::unattributed()));
                return out;
            };
            if count < 0 {
                let mut out = BTreeMap::new();
                out.insert(UNATTRIBUTED_PART, (Reading::Missing(Arc::from(NEGATIVE_COUNT)), PartMeta::unattributed()));
                return out;
            }
            let name = self.literal(token, tokens).unwrap_or_else(|| {
                self.unresolved = true;
                Arc::from(format!("Unresolved sub-unit token {token}"))
            });
            let part = self.groups.part(&name);
            let id = part_of(&part.key);
            let meta = PartMeta::from_part(&part, &self.groups);
            match sums.entry(id) {
                std::collections::btree_map::Entry::Vacant(slot_entry) => {
                    slot_entry.insert((count, meta));
                }
                std::collections::btree_map::Entry::Occupied(mut slot_entry) => {
                    if slot_entry.get().1.key != meta.key {
                        let mut out = BTreeMap::new();
                        out.insert(
                            UNATTRIBUTED_PART,
                            (Reading::Missing(Arc::from(format!("Two unit groups collide on part id {id}"))), PartMeta::unattributed()),
                        );
                        return out;
                    }
                    let Some(added) = slot_entry.get().0.checked_add(count) else {
                        let mut out = BTreeMap::new();
                        out.insert(UNATTRIBUTED_PART, (Reading::Missing(Arc::from(NOT_RECONCILED)), PartMeta::unattributed()));
                        return out;
                    };
                    slot_entry.get_mut().0 = added;
                }
            }
            grand += i128::from(count);
        }
        if grand > i128::from(total) {
            let mut out = BTreeMap::new();
            out.insert(UNATTRIBUTED_PART, (Reading::Missing(Arc::from(NOT_RECONCILED)), PartMeta::unattributed()));
            return out;
        }
        let mut out: BTreeMap<u32, (Reading, PartMeta)> = sums.into_iter().map(|(id, (v, meta))| (id, (Reading::Value(v), meta))).collect();
        let residual = i128::from(total) - grand;
        if residual > 0 {
            if let Ok(residual) = i64::try_from(residual) {
                out.insert(UNATTRIBUTED_PART, (Reading::Value(residual), PartMeta::unattributed()));
            } else {
                out.insert(UNATTRIBUTED_PART, (Reading::Missing(Arc::from(NOT_RECONCILED)), PartMeta::unattributed()));
            }
        }
        out
    }

    fn bump_label(&mut self, part: u32, meta: PartMeta, up: bool, dirty_parts: &mut BTreeSet<u32>) {
        if up {
            let entry = self.label_counts.entry(part).or_default();
            let count = entry.entry(meta).or_insert(0);
            *count += 1;
            if *count == 1 {
                dirty_parts.insert(part);
            }
        } else if let Some(entry) = self.label_counts.get_mut(&part) {
            if let Some(count) = entry.get_mut(&meta) {
                *count -= 1;
                if *count == 0 {
                    entry.remove(&meta);
                    dirty_parts.insert(part);
                }
            }
            if entry.is_empty() {
                self.label_counts.remove(&part);
                dirty_parts.insert(part);
            }
        }
    }

    fn sync_label(&mut self, part: u32) {
        let Some(entry) = self.label_counts.get(&part) else {
            self.shown.remove(part);
            return;
        };
        if entry.len() > 1 {
            let why = format!("Two unit groups collide on part id {part}");
            let cells = vec![Cell::Text(TextValue::NotRecorded(reason(&why))), Cell::Empty, Cell::Empty, Cell::Empty];
            self.shown.set(part, RowKey::new(format!("#{part}")), cells);
            return;
        }
        let Some(meta) = entry.keys().next() else {
            self.shown.remove(part);
            return;
        };
        let paint = Cell::Paint(meta.paint.map_or(dataset::army::UNORDERED, Paint::Series));
        let cells = vec![name_cell(meta), paint, Cell::Empty, known_cell(&meta.key)];
        self.shown.set(part, RowKey::new(format!("#{part}")), cells);
    }

    fn update_slot(&mut self, holders: &Holders, slot: u32, tokens: &In<'_>, dirty_parts: &mut BTreeSet<u32>) {
        let desired = self.resolve_slot(holders, slot, tokens);
        let prev = self.emitted_slot_parts.remove(&slot).unwrap_or_default();
        for (&part, old_meta) in &prev {
            if !desired.contains_key(&part) {
                self.series.gone(part_key(u64::from(slot), part));
                self.bump_label(part, old_meta.clone(), false, dirty_parts);
            }
        }
        let mut next: BTreeMap<u32, PartMeta> = BTreeMap::new();
        for (part, (reading, meta)) in desired {
            self.series.set(part_key(u64::from(slot), part), reading);
            match prev.get(&part) {
                Some(old) if old == &meta => {}
                Some(old) => {
                    self.bump_label(part, old.clone(), false, dirty_parts);
                    self.bump_label(part, meta.clone(), true, dirty_parts);
                }
                None => {
                    self.bump_label(part, meta.clone(), true, dirty_parts);
                }
            }
            next.insert(part, meta);
        }
        if !next.is_empty() {
            self.emitted_slot_parts.insert(slot, next);
        }
    }

    fn refuse_hour(&mut self, why: String) {
        self.literals.clear();
        self.unresolved = false;
        self.series.dark(Dark::Blind(Arc::from(why.as_str())));
        if self.refused.as_deref() != Some(why.as_str()) {
            self.emitted_slot_parts.clear();
            self.label_counts.clear();
            self.shown.clear();
            self.shown.populate(Population::default());
            self.shown.refuse(Some(Arc::from(why.as_str())));
            self.refused = Some(why);
        }
    }
}

impl Fold for ArmyParts {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let (totals, mix, tokens) = (at.input(2), at.input(3), at.input(4));
        if held.whole() {
            self.literals.clear();
        }
        let mut changed_slots: BTreeSet<u32> = BTreeSet::new();
        let mut rebuilt = false;

        if !totals.complete() {
            self.totals.clear();
            self.mix.clear();
            self.stale = true;
            self.refuse_hour(totals.refusal(TableId::ArmyTotals));
            return;
        }
        if !mix.complete() {
            self.totals.clear();
            self.mix.clear();
            self.stale = true;
            self.refuse_hour(mix.refusal(TableId::ArmyMix));
            return;
        }

        let code = u128::from(self.host);
        let ours = |key: u128| (key >> 32) & 0xff == code;

        if totals.whole || self.stale {
            self.totals = totals.rows().into_iter().map(|(row, key)| (key as u32, totals.number(self.total_col, row))).collect();
            rebuilt = true;
        } else {
            for &(_, key) in totals.deleted() {
                self.totals.remove(&(key as u32));
                changed_slots.insert(key as u32);
            }
            for (row, key) in totals.touched() {
                self.totals.insert(key as u32, totals.number(self.total_col, row));
                changed_slots.insert(key as u32);
            }
        }

        if mix.whole || self.stale {
            self.mix.clear();
            for (row, key) in mix.rows().into_iter().filter(|&(_, key)| ours(key)) {
                self.mix.entry((key >> 40) as u32).or_default().insert(key as u32, mix.number(self.battalions_col, row));
            }
            rebuilt = true;
        } else {
            for &(_, key) in mix.deleted().iter().filter(|&&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                if let Some(map) = self.mix.get_mut(&owner) {
                    map.remove(&(key as u32));
                    if map.is_empty() {
                        self.mix.remove(&owner);
                    }
                }
                changed_slots.insert(owner);
            }
            for (row, key) in mix.touched().into_iter().filter(|&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                self.mix.entry(owner).or_default().insert(key as u32, mix.number(self.battalions_col, row));
                changed_slots.insert(owner);
            }
        }
        self.stale = false;

        let respelled = || {
            tokens
                .deleted()
                .iter()
                .map(|&(_, key)| key as u32)
                .chain(tokens.touched().into_iter().map(|(_, key)| key as u32))
                .any(|token| self.literals.contains_key(&token))
        };
        if tokens.whole || tokens.moved || tokens.rewitnessed() || (!tokens.quiet() && (self.unresolved || respelled())) {
            self.literals.clear();
            self.unresolved = false;
            rebuilt = true;
        }

        if let Some(why) = held.holding().refused() {
            self.refuse_hour(why.to_owned());
            return;
        }

        let unrefused = self.refused.take().is_some();
        if unrefused {
            self.shown.refuse(None);
        }

        let lit = self.series.lit();
        let mut dirty_parts: BTreeSet<u32> = BTreeSet::new();
        if lit || rebuilt || unrefused || held.whole() {
            let mut slots: BTreeSet<u32> = self.emitted_slot_parts.keys().copied().collect();
            slots.extend(self.totals.keys().copied().filter(|&slot| held.holding().held(slot)));
            let gone: Vec<u64> = self
                .series
                .keys()
                .filter(|&key| {
                    let (slot, _) = views::series::split(key);
                    u32::try_from(slot).is_ok_and(|s| !slots.contains(&s))
                })
                .collect();
            for key in gone {
                self.series.gone(key);
            }
            for slot in slots {
                self.update_slot(held, slot, &tokens, &mut dirty_parts);
            }
            dirty_parts.extend(self.shown.ids());
            dirty_parts.extend(self.label_counts.keys().copied());
        } else {
            let slots: BTreeSet<u32> = changed_slots.into_iter().chain(held.changed().iter().copied()).collect();
            for slot in slots {
                self.update_slot(held, slot, &tokens, &mut dirty_parts);
            }
        }

        for part in dirty_parts {
            self.sync_label(part);
        }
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

    fn gap(&mut self, why: &str) {
        self.totals.clear();
        self.mix.clear();
        self.literals.clear();
        self.unresolved = false;
        self.emitted_slot_parts.clear();
        self.label_counts.clear();
        self.stale = true;
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = Some(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_unit_group_name_is_not_recorded_never_raw_key() {
        let groups = Groups::default();
        let unknown = groups.part("zz_spec_ops");
        let meta = PartMeta::from_part(&unknown, &groups);
        let cell = name_cell(&meta);
        assert!(matches!(&cell, Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Unnamed unit group" && !reason.as_str().contains("zz_spec_ops")), "a group the recording does not name is one plain entry, never \"Name not recorded\" and never its key: {cell:?}");
    }
}
