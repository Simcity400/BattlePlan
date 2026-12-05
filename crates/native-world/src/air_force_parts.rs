use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::catalogue::PART;
use dataset::definitions::Definitions;
use dataset::factories::columns;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, Instance, NAME, Names, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::TableId;
use views::{Family, Program, Read, View};
use widget_bars::{Bind, Parts};
use widget_core::model::{Cell, Column, Paint};
use widget_core::{Format, Reason, TextValue};

use crate::air_force::{MEASURE_PARAM, OWNERSHIP_PARAM, PARAMS, TOTAL_COLUMNS, counted, counted_by};

pub const PLANES: ColumnSpec = crate::air_force::PLANES;

pub static AIR_FORCE_PARTS: Descriptor = Descriptor {
    name: "air.force-parts",
    version: 2,
    title: "Air force mix by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that the recording holds air force totals for at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        PLANES,
        COMPOSITION,
        ColumnSpec::new(PART, CellKind::Value, "Aircraft of one equipment archetype, or air wings whose recorded composition is of one archetype (a wing of several archetypes is a Mixed types part), labelled from the recording's own localisation; unidentified aircraft, unresolved variants and unresolved wing compositions remain separate; columns are ordered by the recording's sub-unit content order")
            .unit("aircraft")
            .family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[MEASURE_PARAM, OWNERSHIP_PARAM],
    missing: "An aircraft count the recording does not hold is not recorded, never zero; a country whose breakdown is absent, incomplete or does not reconcile with its total keeps its total and holds why in its composition cell; a variant without a recorded archetype or spelling stays separate; the hour is refused, naming why, while AirForceTotals is not complete or who holds each tag is not known",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &AIR_FORCE_PARTS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::AirForceTotals, columns: &TOTAL_COLUMNS, keyed: false },
        Input { table: TableId::AirForceParts, columns: &["planes"], keyed: false },
        Input { table: TableId::VariantDefinitions, columns: &["archetype_token"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
        Input { table: TableId::AirForceWingKinds, columns: &["wings"], keyed: false },
        Input { table: TableId::AirForceWingSignatures, columns: &["variants"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |instance, facts| fold::lent(AirForceParts::new(facts, instance), facts, DATASET.inputs),
};

pub static MIX: View = View {
    kind: "air-force-size",
    view: "mix",
    title: "Air force size",
    group: "Air",
    label: "Mix",
    family: Family::Bars,
    reads: &[Read { dataset: &AIR_FORCE_PARTS, params: PARAMS }],
    options: crate::air_force::OPTIONS,
    choose: None,
    program: Program::Bars(|o| Bind { unit: Some(Arc::from(counted_by(o).unit)), ..views::common::countries(Bind::shares(PLANES.key, Parts::Prefix(PART.into())), o) }),
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Part {
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) order: Option<u32>,
}

pub(crate) fn sort_parts(parts: &mut [Arc<Part>]) {
    parts.sort_by(|a, b| (a.key.starts_with(':'), a.order.is_none(), a.order, &a.key).cmp(&(b.key.starts_with(':'), b.order.is_none(), b.order, &b.key)));
}

pub(crate) const NOT_SPLIT: &str = "Part breakdown was not recorded at this hour";
pub(crate) const NOT_RECONCILED: &str = "Part breakdown does not reconcile with the recorded total at this hour";
const NOT_COUNTED: &str = "The aircraft of a type were not recorded at this hour";
const NO_TOTAL: &str = "The aircraft count was not recorded at this hour";
const UNPLACED_WHY: &str = "Some air force totals could not be placed on a country because who holds a tag is not known at this hour";
pub(crate) const UNAVAILABLE: &str = "Aircraft type name unavailable";
pub(crate) const UNIDENTIFIED_KEY: &str = ":not-identified";
pub(crate) const UNIDENTIFIED_LABEL: &str = "Other / not identified";
pub(crate) const MIXED_KEY: &str = ":mixed/";
pub(crate) const MIXED_LABEL: &str = "Mixed types: ";
const FIGURES: usize = 4;

struct Lookups<'a> {
    definitions: In<'a>,
    tokens: In<'a>,
    signatures: In<'a>,
}

pub(crate) fn split(total: Option<i64>, held: &[(usize, Option<i64>)], groups: usize, not_counted: &'static str) -> (Vec<Option<i64>>, Option<&'static str>) {
    if held.is_empty() && total != Some(0) {
        return (vec![None; groups], Some(NOT_SPLIT));
    }
    let mut out = vec![Some(0i64); groups];
    let mut missing = false;
    for &(group, value) in held {
        if value.is_none() {
            missing = true;
        }
        out[group] = out[group].zip(value).and_then(|(sum, value)| sum.checked_add(value));
    }
    if missing || out.iter().any(Option::is_none) {
        return (out, Some(not_counted));
    }
    let known: i128 = out.iter().flatten().map(|&value| i128::from(value)).sum();
    if total.is_some_and(|total| known != i128::from(total)) {
        return (vec![None; groups], Some(NOT_RECONCILED));
    }
    (out, None)
}

fn decode_part_key(key: u128) -> (u32, u8, Option<u64>) {
    let slot = (key >> 73) as u32;
    let ownership = (key >> 65) as u8;
    let variant = ((key >> 64) & 1 == 1).then_some(key as u64);
    (slot, ownership, variant)
}

fn decode_wing_key(key: u128) -> (u32, u8, Option<u64>) {
    ((key >> 40) as u32, (key >> 32) as u8, Some(u64::from(key as u32)))
}

pub(crate) fn localised_label(names: &Names, key: &str, unavailable: &str) -> String {
    match names.text(key) {
        TextValue::Known(name) => name.as_str().to_owned(),
        _ => unavailable.to_owned(),
    }
}

pub struct AirForceParts {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    seen: u64,
    shown: Shown<u32>,
    totals: HashMap<u32, Option<i64>>,
    mix: HashMap<u32, BTreeMap<Option<u64>, Option<i64>>>,
    resolved: HashMap<Option<u64>, Arc<Part>>,
    variants: HashMap<Option<u64>, Arc<Part>>,
    used_variants: HashSet<u64>,
    used_tokens: HashSet<u32>,
    parts: Vec<Arc<Part>>,
    index: HashMap<String, usize>,
    total: usize,
    planes: usize,
    archetype: usize,
    literal: usize,
    wing_count: usize,
    signature: usize,
    owner: u8,
    wings: bool,
    refused: bool,
    mix_refused: Option<String>,
    unplaced: Option<(u32, Option<Reason>)>,
    incomplete: BTreeMap<u32, Arc<str>>,
}

impl AirForceParts {
    pub fn new(facts: &Facts, instance: &Instance) -> Self {
        let measure = instance.params.get(MEASURE_PARAM.name).unwrap_or(MEASURE_PARAM.default);
        let ownership = instance.params.get(OWNERSHIP_PARAM.name).unwrap_or(OWNERSHIP_PARAM.default);
        Self::with_facts(Arc::clone(&facts.names), Arc::clone(&facts.definitions), measure == "wings", ownership == "effective")
    }

    fn with_facts(names: Arc<Names>, definitions: Arc<Definitions>, wings: bool, effective: bool) -> Self {
        Self {
            names,
            definitions,
            seen: u64::MAX,
            shown: Shown::new(columns(&AIR_FORCE_PARTS)),
            totals: HashMap::new(),
            mix: HashMap::new(),
            resolved: HashMap::new(),
            variants: HashMap::new(),
            used_variants: HashSet::new(),
            used_tokens: HashSet::new(),
            parts: Vec::new(),
            index: HashMap::new(),
            total: fold::column(TableId::AirForceTotals, counted(if wings { "wings" } else { "planes" }, if effective { "effective" } else { "roster" }).field),
            planes: fold::column(TableId::AirForceParts, "planes"),
            archetype: fold::column(TableId::VariantDefinitions, "archetype_token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            wing_count: fold::column(TableId::AirForceWingKinds, "wings"),
            signature: fold::column(TableId::AirForceWingSignatures, "variants"),
            owner: u8::from(effective),
            wings,
            refused: false,
            mix_refused: None,
            unplaced: None,
            incomplete: BTreeMap::new(),
        }
    }

    fn part(&mut self, unit: Option<u64>, inputs: &Lookups<'_>) -> Arc<Part> {
        if let Some(part) = self.resolved.get(&unit) {
            return Arc::clone(part);
        }
        let part = match (self.wings, unit) {
            (true, Some(signature)) => self.wing_part(signature, inputs),
            _ => self.variant_part(unit, &inputs.definitions, &inputs.tokens),
        };
        self.resolved.insert(unit, Arc::clone(&part));
        part
    }

    fn wing_part(&mut self, signature: u64, inputs: &Lookups<'_>) -> Arc<Part> {
        let listed = inputs.signatures.find(u128::from(signature)).and_then(|slot| inputs.signatures.text(self.signature, slot));
        let Some(bytes) = listed.filter(|bytes| bytes.len() % 8 == 0) else {
            return Arc::new(Part { key: format!(":composition/{signature}"), label: UNAVAILABLE.to_owned(), order: None });
        };
        let mut kinds: BTreeMap<String, Arc<Part>> = BTreeMap::new();
        for chunk in bytes.chunks_exact(8) {
            let mut word = [0_u8; 8];
            word.copy_from_slice(chunk);
            let part = self.variant_part(Some(u64::from_le_bytes(word)), &inputs.definitions, &inputs.tokens);
            kinds.entry(part.key.clone()).or_insert(part);
        }
        let mut kinds: Vec<Arc<Part>> = kinds.into_values().collect();
        match kinds.len() {
            0 => self.variant_part(None, &inputs.definitions, &inputs.tokens),
            1 => kinds.remove(0),
            _ => {
                sort_parts(&mut kinds);
                let key = format!("{MIXED_KEY}{}", kinds.iter().map(|kind| kind.key.as_str()).collect::<Vec<_>>().join("+"));
                let label = format!("{MIXED_LABEL}{}", kinds.iter().map(|kind| kind.label.as_str()).collect::<Vec<_>>().join(" / "));
                Arc::new(Part { key, label, order: None })
            }
        }
    }

    fn variant_part(&mut self, variant: Option<u64>, definitions: &In<'_>, tokens: &In<'_>) -> Arc<Part> {
        if let Some(part) = self.variants.get(&variant) {
            return Arc::clone(part);
        }
        let part = match variant {
            None => Part { key: UNIDENTIFIED_KEY.to_owned(), label: UNIDENTIFIED_LABEL.to_owned(), order: None },
            Some(id) => {
                self.used_variants.insert(id);
                let token = definitions
                    .find(u128::from(id))
                    .and_then(|slot| definitions.number(self.archetype, slot))
                    .and_then(|token| u32::try_from(token).ok())
                    .filter(|&token| token > 0);
                if let Some(tok) = token {
                    self.used_tokens.insert(tok);
                }
                let spelling = token
                    .and_then(|token| tokens.find(u128::from(token)))
                    .and_then(|slot| tokens.text(self.literal, slot))
                    .filter(|bytes| !bytes.is_empty())
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .filter(|spelling| !spelling.starts_with(':'));
                match spelling {
                    Some(spelling) => Part {
                        key: spelling.to_owned(),
                        label: localised_label(&self.names, spelling, UNAVAILABLE),
                        order: self.definitions.air_archetype_order(spelling).ok().flatten(),
                    },
                    None => Part { key: format!(":variant/{id}"), label: UNAVAILABLE.to_owned(), order: None },
                }
            }
        };
        let part = Arc::new(part);
        self.variants.insert(variant, Arc::clone(&part));
        part
    }

    fn part_set(&mut self, holders: &Holders, inputs: &Lookups<'_>) -> Vec<Arc<Part>> {
        let variants: Vec<Option<u64>> = self
            .mix
            .iter()
            .filter(|(slot, _)| self.totals.contains_key(slot) && holders.holding().held(**slot))
            .flat_map(|(_, held)| held.keys().copied())
            .collect();
        let mut keys: BTreeMap<String, Arc<Part>> = BTreeMap::new();
        for variant in variants {
            let part = self.part(variant, inputs);
            keys.entry(part.key.clone()).or_insert(part);
        }
        let mut out: Vec<Arc<Part>> = keys.into_values().collect();
        sort_parts(&mut out);
        out
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = columns(&AIR_FORCE_PARTS);
        for (i, part) in self.parts.iter().enumerate() {
            let slot = part.order.unwrap_or(i as u32);
            out.push(Column::new(format!("{PART}{}", part.key), part.label.as_str()).format(Format::Integer).paint(Paint::Series(u8::try_from(slot % 256).unwrap_or(0))));
        }
        out
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        let count = u32::try_from(self.totals.keys().filter(|&&slot| !holders.holding().held(slot)).count()).unwrap_or(u32::MAX);
        (count, holders.holding().unresolved().map(|_| reason(UNPLACED_WHY)))
    }

    fn population(&self) -> Population {
        let (unplaced, refused) = self.unplaced.clone().unwrap_or_default();
        let breakdown = match (&self.mix_refused, self.parts.is_empty()) {
            (Some(why), _) => Some(reason(why)),
            (None, true) => self.incomplete.values().next().map(|why| reason(why)),
            (None, false) => None,
        };
        Population { refused, unplaced, breakdown }
    }

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders, inputs: &Lookups<'_>) {
        let total = self.totals.get(&slot).copied();
        let (Some(total), Some(country)) = (total, holders.country(slot)) else {
            self.shown.remove(slot);
            self.incomplete.remove(&slot);
            return;
        };
        let missing = total.is_none().then_some(NO_TOTAL);
        let groups = self.parts.len();
        let (values, parts_missing): (Vec<Option<i64>>, Option<&str>) = match &self.mix_refused {
            Some(why) => (Vec::new(), total.map(|_| why.as_str())),
            None => {
                let mix: Vec<(Option<u64>, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&variant, &value)| (variant, value)).collect();
                let mut held = Vec::with_capacity(mix.len());
                for (variant, value) in mix {
                    let part = self.part(variant, inputs);
                    if let Some(&at) = self.index.get(&part.key) {
                        held.push((at, value));
                    }
                }
                split(total, &held, groups, NOT_COUNTED)
            }
        };
        let mut cells: Vec<Cell> = Vec::with_capacity(FIGURES + 2 + groups);
        cells.push(count(total, missing, None));
        cells.push(parts_missing.map_or(Cell::Empty, |why| Cell::Text(TextValue::NotRecorded(reason(why)))));
        for i in 0..groups {
            cells.push(count(values.get(i).copied().flatten(), parts_missing.or(missing), None));
        }
        match parts_missing {
            Some(why) => {
                self.incomplete.insert(slot, Arc::from(why));
            }
            None => {
                self.incomplete.remove(&slot);
            }
        }
        if whole || !self.shown.has(slot) {
            cells.splice(0..0, country.cells.iter().cloned());
            self.shown.set(slot, country.key.clone(), cells);
        } else {
            for (column, cell) in (FIGURES..).zip(cells) {
                self.shown.set_cell(slot, column, cell);
            }
        }
    }
}

impl Fold for AirForceParts {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (totals, definitions, tokens, signatures) = (at.input(2), at.input(4), at.input(5), at.input(7));
        let (parts_in, parts_table, decode, value_at) = if self.wings {
            (at.input(6), TableId::AirForceWingKinds, decode_wing_key as fn(u128) -> (u32, u8, Option<u64>), self.wing_count)
        } else {
            (at.input(3), TableId::AirForceParts, decode_part_key as fn(u128) -> (u32, u8, Option<u64>), self.planes)
        };
        let owner = self.owner;
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = held.holding().version() != self.seen;
        self.seen = held.holding().version();
        let mut all = totals.whole || parts_in.whole || totals.moved || parts_in.moved || held.renamed();
        let mut shape = holders_moved || totals.whole || parts_in.whole || totals.moved || parts_in.moved;
        if totals.complete() {
            if self.refused || totals.whole || totals.moved {
                self.totals = totals.rows().into_iter().map(|(slot, key)| (key as u32, totals.number(self.total, slot))).collect();
            } else {
                for &(_, key) in totals.deleted() {
                    self.totals.remove(&(key as u32));
                    touched.insert(key as u32);
                    shape = true;
                }
                for (slot, key) in totals.touched() {
                    let value = totals.number(self.total, slot);
                    match self.totals.insert(key as u32, value) {
                        Some(old) if old == value => continue,
                        None => shape = true,
                        Some(_) => {}
                    }
                    touched.insert(key as u32);
                }
            }
        }
        if parts_in.complete() {
            if self.refused || self.mix_refused.is_some() || parts_in.whole || parts_in.moved {
                self.mix.clear();
                for (slot, key) in parts_in.rows() {
                    let (holder, ownership, unit) = decode(key);
                    if ownership != owner {
                        continue;
                    }
                    let value = parts_in.number(value_at, slot);
                    self.mix.entry(holder).or_default().insert(unit, value);
                }
            } else {
                for &(_, key) in parts_in.deleted() {
                    let (holder, ownership, unit) = decode(key);
                    if ownership != owner {
                        continue;
                    }
                    if let Some(entries) = self.mix.get_mut(&holder) {
                        entries.remove(&unit);
                        if entries.is_empty() {
                            self.mix.remove(&holder);
                        }
                    }
                    touched.insert(holder);
                    shape = true;
                }
                for (slot, key) in parts_in.touched() {
                    let (holder, ownership, unit) = decode(key);
                    if ownership != owner {
                        continue;
                    }
                    let value = parts_in.number(value_at, slot);
                    match self.mix.entry(holder).or_default().insert(unit, value) {
                        Some(old) if old == value => continue,
                        None => shape = true,
                        Some(_) => {}
                    }
                    touched.insert(holder);
                }
            }
        }
        let defs_dirty = definitions.whole
            || definitions.moved
            || (!definitions.quiet()
                && definitions
                    .deleted()
                    .iter()
                    .copied()
                    .chain(definitions.touched())
                    .any(|(_, key)| u64::try_from(key).is_ok_and(|id| self.used_variants.contains(&id))));
        let tokens_dirty = tokens.whole
            || tokens.moved
            || (!tokens.quiet()
                && tokens
                    .deleted()
                    .iter()
                    .copied()
                    .chain(tokens.touched())
                    .any(|(_, key)| u32::try_from(key).is_ok_and(|tok| self.used_tokens.contains(&tok))));
        if defs_dirty || tokens_dirty {
            self.resolved.clear();
            self.variants.clear();
            self.used_variants.clear();
            self.used_tokens.clear();
            shape = true;
            all = true;
        }
        if self.wings && (signatures.whole || signatures.moved || !signatures.quiet()) {
            self.resolved.clear();
            shape = true;
            all = true;
        }
        let why = held.holding().refused().map(str::to_owned).or_else(|| (!totals.complete()).then(|| format!("Air force totals are not known at this hour: {}", totals.refusal(TableId::AirForceTotals))));
        if let Some(why) = why {
            if !self.refused || self.shown.shown().missing.as_deref() != Some(why.as_str()) {
                self.shown.clear();
                self.shown.reset(columns(&AIR_FORCE_PARTS));
                self.shown.populate(Population::default());
                self.parts.clear();
                self.index.clear();
                self.incomplete.clear();
                self.unplaced = None;
                self.shown.refuse(Some(Arc::from(why)));
                self.refused = true;
            }
            return;
        }
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
            shape = true;
        }
        let mix_refused = (!parts_in.complete())
            .then(|| parts_in.refusal(parts_table))
            .or_else(|| (self.wings && !signatures.complete()).then(|| signatures.refusal(TableId::AirForceWingSignatures)))
            .or_else(|| (!definitions.complete()).then(|| definitions.refusal(TableId::VariantDefinitions)))
            .or_else(|| (!tokens.complete()).then(|| tokens.refusal(TableId::LexicalTokens)));
        let lookups = Lookups { definitions, tokens, signatures };
        if mix_refused != self.mix_refused {
            self.mix_refused = mix_refused;
            all = true;
            shape = true;
        }
        if shape {
            let parts = if self.mix_refused.is_some() { Vec::new() } else { self.part_set(held, &lookups) };
            if parts != self.parts {
                self.index = parts.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect();
                self.parts = parts;
                self.shown.clear();
                self.shown.reset(self.columns());
                all = true;
            }
        }
        if shape || holders_moved || self.unplaced.is_none() {
            self.unplaced = Some(self.unplaced(held));
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.totals.keys().copied());
        }
        touched.extend(rekeyed);
        for slot in touched {
            self.row(slot, all || rekeyed.contains(&slot), held, &lookups);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = AirForceParts::with_facts(Arc::clone(&self.names), Arc::clone(&self.definitions), self.wings, self.owner == 1);
        shown.clear();
        shown.reset(columns(&AIR_FORCE_PARTS));
        shown.populate(Population::default());
        shown.refuse(Some(Arc::from(why)));
        self.shown = shown;
        self.refused = true;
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
