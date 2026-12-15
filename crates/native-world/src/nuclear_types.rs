use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::catalogue::PART;
use dataset::factories::columns;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, PAINT, Shape, Shown, State, TAG};
use game_model::nukes::{stockpile_total, type_token};
use replay_data::rows::{NukeRow, TableId};
use views::{Family, Program, Read, View};
use widget_models::bars::{Bind, Parts};
use widget_data::model::{Cell, Column, Paint};
use widget_data::{Format, Reason, TextValue};

use crate::air_force_parts::localised_label;

pub const NUKES: ColumnSpec = ColumnSpec::new("nukes", CellKind::Value, "Nuclear weapons the country holds across all recorded weapon types, added with signed 32-bit wrapping as the top bar counts them")
    .label("Nuclear Weapons")
    .unit("Nukes");

pub static NUCLEAR_TYPES: Descriptor = Descriptor {
    name: "world.nuclear-types",
    version: 1,
    title: "Nuclear arsenal mix by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a country that has nuclear stockpile rows at the hour; a country id no slot holds is not shown and is counted as not placed",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        NUKES,
        COMPOSITION,
        ColumnSpec::new(PART, CellKind::Value, "Whole nuclear weapons of one weapon type ordinal, labelled from the recording's own localisation through its lexical token; columns are ordered by ordinal")
            .unit("Nukes")
            .family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An unrecorded weapon amount leaves that type and the country's total not recorded, never zero; a country without stockpile rows has no row; a weapon type ordinal the game does not name or whose spelling or localisation is absent remains visible as unnamed; the hour is refused, naming why, while Nukes is not complete or who holds each tag is not known",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &NUCLEAR_TYPES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::Nukes, columns: &["amount_raw"], keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(NuclearTypes::new(facts), facts, DATASET.inputs),
};

const MIX_OPTIONS: &[views::OptionSpec] = &[views::common::TOP, views::common::FOLLOW, views::common::COUNTRIES, views::chart::MIX_CHART[0], views::chart::MIX_CHART[1]];

pub static MIX: View = View {
    kind: "nuclear-arsenal",
    view: "mix",
    title: "Nuclear Arsenal",
    group: "Research",
    label: "Mix",
    family: Family::Bars,
    reads: &[Read { dataset: &NUCLEAR_TYPES, params: &[] }],
    options: MIX_OPTIONS,
    choose: None,
    program: Program::Bars(|o| views::common::mixed(Bind::shares(NUKES.key, Parts::Prefix(PART.into())), o)),
};

const NO_TOTAL: &str = "The nuclear weapon count was not recorded at this hour";
const NOT_COUNTED: &str = "The count of a nuclear weapon type was not recorded at this hour";
pub(crate) const NOT_RECONCILED: &str = "Weapon type breakdown does not reconcile with the recorded total at this hour";
const UNPLACED_WHY: &str = "Some nuclear stockpiles could not be placed on a country at this hour";
pub(crate) const UNAVAILABLE: &str = "Nuclear weapon type name unavailable";
pub(crate) const UNNAMED: &str = "Unnamed nuclear type";
const FIGURES: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
struct NukePart {
    ordinal: u32,
    label: String,
}

fn decode_nuke_key(key: u128) -> (u32, u32) {
    ((key >> 32) as u32, key as u32)
}

pub struct NuclearTypes {
    names: Arc<Names>,
    seen: u64,
    shown: Shown<u32>,
    stocks: HashMap<u32, BTreeMap<u32, Option<i32>>>,
    labels: HashMap<u32, String>,
    parts: Vec<NukePart>,
    index: HashMap<u32, usize>,
    amount_raw: usize,
    literal: usize,
    refused: bool,
    mix_refused: Option<String>,
    unplaced: Option<(u32, Option<Reason>)>,
    incomplete: BTreeMap<u32, Arc<str>>,
}

impl NuclearTypes {
    pub fn new(facts: &Facts) -> Self {
        Self::with_names(Arc::clone(&facts.names))
    }

    fn with_names(names: Arc<Names>) -> Self {
        Self {
            names,
            seen: u64::MAX,
            shown: Shown::new(columns(&NUCLEAR_TYPES)),
            stocks: HashMap::new(),
            labels: HashMap::new(),
            parts: Vec::new(),
            index: HashMap::new(),
            amount_raw: fold::column(TableId::Nukes, "amount_raw"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
            mix_refused: None,
            unplaced: None,
            incomplete: BTreeMap::new(),
        }
    }

    fn label_of(&mut self, ordinal: u32, tokens: &In<'_>) -> String {
        if let Some(label) = self.labels.get(&ordinal) {
            return label.clone();
        }
        let label = match type_token(ordinal) {
            None => UNNAMED.to_owned(),
            Some(token) => {
                let spelling = tokens
                    .find(u128::from(token.id()))
                    .and_then(|slot| tokens.text(self.literal, slot))
                    .filter(|bytes| !bytes.is_empty())
                    .and_then(|bytes| std::str::from_utf8(bytes).ok());
                match spelling.map(|spelling| token.verify(spelling.as_bytes()).map(|()| spelling)) {
                    Some(Ok(spelling)) => localised_label(&self.names, spelling, UNAVAILABLE),
                    Some(Err(refusal)) => refusal.to_owned(),
                    None => UNAVAILABLE.to_owned(),
                }
            }
        };
        self.labels.insert(ordinal, label.clone());
        label
    }

    fn placed_ids(&self, holding: &Holding) -> BTreeSet<u32> {
        let mut placed: BTreeSet<u32> = BTreeSet::new();
        for &id in self.stocks.keys() {
            for slot in holding.slots_of_id(id).filter(|&slot| holding.held(slot)) {
                placed.extend(holding.ids_of_slot(slot).find(|id| self.stocks.contains_key(id)));
            }
        }
        placed
    }

    fn part_set(&mut self, holding: &Holding, tokens: &In<'_>) -> Vec<NukePart> {
        let mut ordinals: BTreeSet<u32> = BTreeSet::new();
        for id in self.placed_ids(holding) {
            if let Some(entries) = self.stocks.get(&id) {
                ordinals.extend(entries.keys().copied());
            }
        }
        ordinals
            .into_iter()
            .map(|ordinal| NukePart { ordinal, label: self.label_of(ordinal, tokens) })
            .collect()
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = columns(&NUCLEAR_TYPES);
        for part in &self.parts {
            out.push(
                Column::new(format!("{PART}{}", part.ordinal), part.label.as_str())
                    .format(Format::Integer)
                    .paint(Paint::Series(u8::try_from(part.ordinal % 256).unwrap_or(0))),
            );
        }
        out
    }

    fn unplaced(&self, holding: &Holding) -> (u32, Option<Reason>) {
        let placed = self.placed_ids(holding);
        let unplaced = u32::try_from(self.stocks.len() - placed.len()).unwrap_or(u32::MAX);
        (unplaced, holding.unresolved().map(|_| reason(UNPLACED_WHY)))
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

    fn row(&mut self, slot: u32, whole: bool, held: &Holders) {
        let entries = held.holding().ids_of_slot(slot).find_map(|id| self.stocks.get(&id));
        let (Some(entries), Some(country)) = (entries, held.country(slot)) else {
            self.shown.remove(slot);
            self.incomplete.remove(&slot);
            return;
        };
        let has_missing = entries.values().any(Option::is_none);
        let total = if has_missing { None } else { Some(i64::from(stockpile_total(entries.values().flatten().copied()))) };
        let missing = total.is_none().then_some(NO_TOTAL);
        let groups = self.parts.len();
        let (values, parts_missing): (Vec<Option<i64>>, Option<&str>) = match &self.mix_refused {
            Some(why) => (Vec::new(), total.map(|_| why.as_str())),
            None if has_missing => {
                let mut out = vec![Some(0i64); groups];
                for (&ordinal, &value) in entries {
                    if let Some(&at) = self.index.get(&ordinal) {
                        out[at] = value.map(i64::from);
                    }
                }
                (out, Some(NOT_COUNTED))
            }
            None => {
                let exact_sum: i128 = entries.values().flatten().map(|&v| i128::from(v)).sum();
                if total.is_some_and(|t| exact_sum != i128::from(t)) {
                    (vec![None; groups], Some(NOT_RECONCILED))
                } else {
                    let mut out = vec![Some(0i64); groups];
                    for (&ordinal, &value) in entries {
                        if let Some(&at) = self.index.get(&ordinal) {
                            out[at] = value.map(i64::from);
                        }
                    }
                    (out, None)
                }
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

impl Fold for NuclearTypes {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let (nukes, tokens) = (at.input(2), at.input(3));
        let rekeyed = held.changed();
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = holding.version() != self.seen;
        self.seen = holding.version();
        let mut all = nukes.whole || nukes.moved || held.renamed();
        let mut shape = holders_moved || nukes.whole || nukes.moved;
        if nukes.complete() {
            if self.refused || nukes.whole || nukes.moved {
                self.stocks.clear();
                for (slot, key) in nukes.rows() {
                    let (country, ordinal) = decode_nuke_key(key);
                    let value = nukes.number(self.amount_raw, slot).map(NukeRow::shown);
                    self.stocks.entry(country).or_default().insert(ordinal, value);
                }
            } else {
                for &(_, key) in nukes.deleted() {
                    let (country, ordinal) = decode_nuke_key(key);
                    if let Some(entries) = self.stocks.get_mut(&country) {
                        entries.remove(&ordinal);
                        if entries.is_empty() {
                            self.stocks.remove(&country);
                        }
                    }
                    ids.insert(country);
                    shape = true;
                }
                for (slot, key) in nukes.touched() {
                    let (country, ordinal) = decode_nuke_key(key);
                    let value = nukes.number(self.amount_raw, slot).map(NukeRow::shown);
                    match self.stocks.entry(country).or_default().insert(ordinal, value) {
                        Some(old) if old == value => continue,
                        None => shape = true,
                        Some(_) => {}
                    }
                    ids.insert(country);
                }
            }
        }
        if tokens.whole || tokens.moved || !tokens.quiet() {
            self.labels.clear();
            shape = true;
            all = true;
        }
        let why = holding.refused().cloned().or_else(|| (!nukes.complete()).then(|| nukes.refused("Nuclear stockpiles are")));
        if let Some(why) = why {
            if !self.refused || self.shown.missing() != Some(why.as_str()) {
                self.shown.clear();
                self.shown.reset(columns(&NUCLEAR_TYPES));
                self.shown.populate(Population::default());
                self.parts.clear();
                self.index.clear();
                self.incomplete.clear();
                self.unplaced = None;
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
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
        let mix_refused = (!tokens.complete()).then(|| tokens.refusal());
        if mix_refused.as_ref().map(|m| m.as_str()) != self.mix_refused.as_deref() {
            self.mix_refused = mix_refused.map(String::from);
            all = true;
            shape = true;
        }
        if shape {
            let parts = if self.mix_refused.is_some() { Vec::new() } else { self.part_set(holding, &tokens) };
            if parts != self.parts {
                self.index = parts.iter().enumerate().map(|(i, p)| (p.ordinal, i)).collect();
                self.parts = parts;
                self.shown.clear();
                self.shown.reset(self.columns());
                all = true;
            }
        }
        if shape || holders_moved || self.unplaced.is_none() {
            self.unplaced = Some(self.unplaced(holding));
        }
        let mut slots: BTreeSet<u32> = rekeyed.clone();
        if all {
            slots.extend(self.shown.ids());
            slots.extend(self.stocks.keys().flat_map(|&id| holding.slots_of_id(id)));
        } else {
            slots.extend(ids.iter().flat_map(|&id| holding.slots_of_id(id)));
        }
        for slot in slots {
            self.row(slot, all || rekeyed.contains(&slot), held);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = NuclearTypes::with_names(Arc::clone(&self.names));
        shown.clear();
        shown.reset(columns(&NUCLEAR_TYPES));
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
