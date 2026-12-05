use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, Paint};
use widget_core::{Fixed, Format, Reason, TextValue, Value};

use crate::descriptor::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, ParamSpec, Shape, TAG};
use crate::factories::columns;
use crate::later::Later;
use crate::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use crate::rows::{Population, count, reason};
use crate::state::{Shown, State};

pub const PART: &str = "part:";
pub const UNORDERED: Paint = Paint::Role(scene_style::ColourRole::Missing);
pub const PART_BATTALIONS: u32 = 0;
pub const PART_DIVISIONS: u32 = 1;
pub const PART_MANPOWER: u32 = 2;
pub const PART_STRENGTH: u32 = 3;

const fn part_key(slot: u32, part: u32) -> u64 {
    ((slot as u64) << 32) | part as u64
}

pub static ARMY: Descriptor = Descriptor {
    name: "land.army",
    version: 10,
    title: "Army size by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that the recording holds army totals for at the hour; the companion series keys each measure by (slot << 32) | measure (0 battalions, 1 divisions, 2 manpower, 3 strength)",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new("battalions", CellKind::Value, "Battalions counted for the country").label("Battalions").unit("battalions"),
        ColumnSpec::new("divisions", CellKind::Value, "Divisions counted for the country").label("Divisions").unit("divisions"),
        ColumnSpec::new("manpower", CellKind::Value, "Fielded manpower counted for the country").label("Fielded manpower").unit("people"),
        ColumnSpec::new("strength", CellKind::Value, "Army strength (HP) counted for the country; the recording holds hundred-thousandths").label("Strength").unit("strength").decimals(5),
        COMPOSITION,
        ColumnSpec::new(PART, CellKind::Value, "Battalions of one unit group, labelled with the recorded content's group name; the groups are stored in the order of their keys and painted at their recorded content ordinal").unit("battalions").family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[ParamSpec {
        name: "count",
        choices: &["owner", "host"],
        default: "owner",
        meaning: "Whether expeditionary forces count for the country that owns them or the one hosting them",
    }],
    missing: "A measure the recording does not hold is not recorded, never zero; a unit group without a recorded split is not recorded for that row, and why is kept in its composition cell",
};

const TOTAL_COLUMNS: [&str; 8] = [
    "owner_battalions",
    "host_battalions",
    "owner_divisions",
    "host_divisions",
    "owner_manpower",
    "host_manpower",
    "owner_strength_raw",
    "host_strength_raw",
];

pub static DATASET: Dataset = Dataset {
    descriptor: &ARMY,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ArmyTotals, columns: &TOTAL_COLUMNS, keyed: false },
        Input { table: TableId::ArmyMix, columns: &["battalions"], keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: true,
    open: |instance, facts| fold::lent(Army::new(facts, instance.params.get("count") == Some("host")), facts, DATASET.inputs),
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Part {
    pub key: String,
    pub label: String,
    pub missing: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Groups {
    pub parts: BTreeMap<String, Part>,
    pub order: BTreeMap<String, u32>,
    later: Option<Arc<Later<Groups>>>,
}

pub const GROUP_NAME_MISSING: &str = "This unit group's name is not in this recording.";
const UNIT_GROUP_NOT_RECORDED: &str = "Unit group not recorded";

impl PartialEq for Groups {
    fn eq(&self, other: &Self) -> bool {
        let (this, that) = (self.held(), other.held());
        this.parts == that.parts && this.order == that.order
    }
}

impl Eq for Groups {}

impl Groups {
    pub fn new(parts: BTreeMap<String, Part>, order: BTreeMap<String, u32>) -> Self {
        Self { parts, order, later: None }
    }

    pub fn later(make: impl FnOnce() -> Groups + Send + 'static) -> Self {
        Self { later: Some(Arc::new(Later::new(make, Groups::default))), ..Self::default() }
    }

    fn held(&self) -> &Groups {
        match &self.later {
            Some(later) => later.get().held(),
            None => self,
        }
    }

    pub fn made(&self) -> bool {
        self.later.as_ref().is_none_or(|later| later.made())
    }

    pub fn part(&self, name: &str) -> Part {
        self.held().parts.get(name).cloned().unwrap_or_else(|| Part {
            key: format!("unknown:{name}"),
            label: String::new(),
            missing: Some(GROUP_NAME_MISSING.to_owned()),
        })
    }

    pub fn ordinal(&self, key: &str) -> Option<u32> {
        self.held().order.get(key).copied()
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        let this = self.held();
        for (name, part) in &this.parts {
            for text in [name.as_str(), part.key.as_str(), part.label.as_str(), part.missing.as_deref().unwrap_or("")] {
                hash.update(&(text.len() as u64).to_le_bytes());
                hash.update(text.as_bytes());
            }
        }
        for (key, ordinal) in &this.order {
            hash.update(&(key.len() as u64).to_le_bytes());
            hash.update(key.as_bytes());
            hash.update(&ordinal.to_le_bytes());
        }
    }
}

const NOT_SPLIT: &str = "Part breakdown was not recorded at this hour";
const NOT_RECONCILED: &str = "Part breakdown does not reconcile with the recorded total at this hour";
const NOT_COUNTED: &str = "The battalions of a unit group were not recorded at this hour";
const NO_TOTAL: &str = "battalions was not recorded at this hour";
const NO_DIVISIONS: &str = "divisions was not recorded at this hour";
const NO_MANPOWER: &str = "fielded manpower was not recorded at this hour";
const NO_STRENGTH: &str = "army strength was not recorded at this hour";
const UNSCALED_STRENGTH: &str = "The recorded army strength does not fit a number the table can show";
const UNPLACED_WHY: &str = "Some army totals could not be placed on a country because who holds a tag is not known at this hour";

const MEASURE_PARTS: [(u32, &str); 4] = [
    (PART_BATTALIONS, NO_TOTAL),
    (PART_DIVISIONS, NO_DIVISIONS),
    (PART_MANPOWER, NO_MANPOWER),
    (PART_STRENGTH, NO_STRENGTH),
];

pub(crate) fn split(total: Option<i64>, held: &[(usize, Option<i64>)], groups: usize) -> (Vec<Option<i64>>, Option<&'static str>) {
    if held.is_empty() && total != Some(0) {
        return (vec![None; groups], Some(NOT_SPLIT));
    }
    let mut out = vec![Some(0i64); groups];
    for &(group, value) in held {
        out[group] = out[group].zip(value).and_then(|(sum, value)| sum.checked_add(value));
    }
    if held.iter().any(|(_, value)| value.is_none()) {
        return (out, Some(NOT_COUNTED));
    }
    let known: Option<i128> = out.iter().map(|value| value.map(i128::from)).sum();
    (out, total.is_some_and(|total| known != Some(i128::from(total))).then_some(NOT_RECONCILED))
}

pub struct Army {
    groups: Arc<Groups>,
    host: bool,
    seen: u64,
    shown: Shown<u32>,
    totals: HashMap<u32, [Option<i64>; 4]>,
    mix: HashMap<u32, BTreeMap<u32, Option<i64>>>,
    literals: HashMap<u32, Arc<str>>,
    named: HashMap<Arc<str>, Arc<Part>>,
    placed: HashMap<u32, Option<usize>>,
    unresolved: bool,
    parts: Vec<Arc<Part>>,
    index: HashMap<String, usize>,
    total_fields: [usize; 4],
    battalions: usize,
    literal: usize,
    refused: bool,
    mix_refused: Option<String>,
    unplaced: Option<(u32, Option<Reason>)>,
    incomplete: BTreeMap<u32, Arc<str>>,
    series: crate::stream_out::SeriesOut,
}

const FIGURES: usize = 4;

pub const ABSENT: &str = "ArmyTotals holds no row for this slot at this hour";

fn series_reading(total: Option<i64>, missing: &'static str) -> crate::stream::Reading {
    match total {
        Some(value) => crate::stream::Reading::Value(value),
        None => crate::stream::Reading::Missing(Arc::from(missing)),
    }
}

fn strength_cell(value: Option<i64>) -> Cell {
    Cell::Value(match value {
        Some(raw) => Fixed::new(i128::from(raw), 5).map_or_else(|_| Value::NotRecorded(reason(UNSCALED_STRENGTH)), Value::known),
        None => Value::NotRecorded(reason(NO_STRENGTH)),
    })
}

impl Army {
    pub fn new(facts: &Facts, host: bool) -> Self {
        let names = if host {
            ["host_battalions", "host_divisions", "host_manpower", "host_strength_raw"]
        } else {
            ["owner_battalions", "owner_divisions", "owner_manpower", "owner_strength_raw"]
        };
        Self {
            groups: Arc::clone(&facts.groups),
            host,
            seen: u64::MAX,
            shown: Shown::new(columns(&ARMY)),
            totals: HashMap::new(),
            mix: HashMap::new(),
            literals: HashMap::new(),
            named: HashMap::new(),
            placed: HashMap::new(),
            unresolved: false,
            parts: Vec::new(),
            index: HashMap::new(),
            total_fields: names.map(|name| fold::column(TableId::ArmyTotals, name)),
            battalions: fold::column(TableId::ArmyMix, "battalions"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
            mix_refused: None,
            unplaced: None,
            incomplete: BTreeMap::new(),
            series: crate::stream_out::SeriesOut::new(ABSENT),
        }
    }

    fn read_totals(&self, table: &fold::In<'_>, slot: u32) -> [Option<i64>; 4] {
        self.total_fields.map(|field| table.number(field, slot))
    }

    fn series_hour(&mut self, totals: &fold::In<'_>, changed: &[u32], gone: &[u32]) {
        if !totals.complete() {
            self.series.dark(crate::stream::Dark::Blind(Arc::from(totals.refusal(TableId::ArmyTotals))));
            return;
        }
        if self.series.lit() || totals.whole || totals.moved {
            let held: Vec<u64> = self.series.keys().filter(|key| !self.totals.contains_key(&((*key >> 32) as u32))).collect();
            for key in held {
                self.series.gone(key);
            }
            let mut listed: Vec<(u32, [Option<i64>; 4])> = self.totals.iter().map(|(&slot, &total)| (slot, total)).collect();
            listed.sort_unstable_by_key(|&(slot, _)| slot);
            for (slot, values) in listed {
                for (at, &(part, missing)) in MEASURE_PARTS.iter().enumerate() {
                    self.series.set(part_key(slot, part), series_reading(values[at], missing));
                }
            }
            return;
        }
        for &slot in gone {
            for &(part, _) in &MEASURE_PARTS {
                self.series.gone(part_key(slot, part));
            }
        }
        for &slot in changed {
            if let Some(&values) = self.totals.get(&slot) {
                for (at, &(part, missing)) in MEASURE_PARTS.iter().enumerate() {
                    self.series.set(part_key(slot, part), series_reading(values[at], missing));
                }
            }
        }
    }

    fn literal(&mut self, token: u32, tokens: &fold::In<'_>) -> Option<Arc<str>> {
        if let Some(literal) = self.literals.get(&token) {
            return Some(Arc::clone(literal));
        }
        let slot = tokens.find(u128::from(token)).filter(|&slot| tokens.witnessed(slot))?;
        let literal: Arc<str> = Arc::from(std::str::from_utf8(tokens.text(self.literal, slot)?).ok()?);
        self.literals.insert(token, Arc::clone(&literal));
        Some(literal)
    }

    fn part(&mut self, token: u32, tokens: &fold::In<'_>) -> Arc<Part> {
        let name = self.literal(token, tokens).unwrap_or_else(|| {
            self.unresolved = true;
            Arc::from(format!("Unresolved sub-unit token {token}"))
        });
        let groups = &self.groups;
        Arc::clone(self.named.entry(Arc::clone(&name)).or_insert_with(|| Arc::new(groups.part(&name))))
    }

    fn column_of(&mut self, token: u32, tokens: &fold::In<'_>) -> Option<usize> {
        if let Some(&at) = self.placed.get(&token) {
            return at;
        }
        let part = self.part(token, tokens);
        let at = self.index.get(&part.key).copied();
        self.placed.insert(token, at);
        at
    }

    fn part_set(&mut self, holders: &Holders, tokens: &fold::In<'_>) -> Vec<Arc<Part>> {
        fold::visit(self.mix.len());
        let held: Vec<u32> = self.mix.iter().filter(|(slot, _)| self.totals.contains_key(slot) && holders.holding().held(**slot)).flat_map(|(_, held)| held.keys().copied()).collect();
        let mut keys: BTreeMap<String, Arc<Part>> = BTreeMap::new();
        for token in held {
            let part = self.part(token, tokens);
            keys.entry(part.key.clone()).or_insert(part);
        }
        keys.into_values().collect()
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = columns(&ARMY);
        for part in &self.parts {
            let paint = self.groups.ordinal(&part.key).map_or(UNORDERED, |slot| Paint::Series(u8::try_from(slot % 256).unwrap_or(0)));
            let label = if part.missing.is_some() || part.label.trim().is_empty() { UNIT_GROUP_NOT_RECORDED } else { part.label.as_str() };
            out.push(Column::new(format!("{PART}{}", part.key), label).format(Format::Integer).paint(paint));
        }
        out
    }

    fn unplaced(&self, holders: &Holders) -> (u32, Option<Reason>) {
        fold::visit(self.totals.len());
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

    fn row(&mut self, slot: u32, whole: bool, holders: &Holders, tokens: &fold::In<'_>) {
        let totals = self.totals.get(&slot).copied();
        let (Some(totals), Some(country)) = (totals, holders.country(slot)) else {
            self.shown.remove(slot);
            self.incomplete.remove(&slot);
            return;
        };
        let total = totals[0];
        let missing = total.is_none().then_some(NO_TOTAL);
        let groups = self.parts.len();
        let (values, parts_missing): (Vec<Option<i64>>, Option<&str>) = match &self.mix_refused {
            Some(why) => (Vec::new(), total.map(|_| why.as_str())),
            None => {
                let mix: Vec<(u32, Option<i64>)> = self.mix.get(&slot).into_iter().flatten().map(|(&token, &value)| (token, value)).collect();
                let held: Vec<(usize, Option<i64>)> = mix.into_iter().filter_map(|(token, value)| Some((self.column_of(token, tokens)?, value))).collect();
                split(total, &held, groups)
            }
        };
        let mut cells: Vec<Cell> = Vec::with_capacity(FIGURES + 5 + groups);
        cells.push(count(total, missing, None));
        cells.push(count(totals[1], totals[1].is_none().then_some(NO_DIVISIONS), None));
        cells.push(count(totals[2], totals[2].is_none().then_some(NO_MANPOWER), None));
        cells.push(strength_cell(totals[3]));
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

impl Fold for Army {
    fn hour(&mut self, at: &Hour<'_>) {
        self.series.begin(at.hour);
        let held = at.holders();
        let (holders, totals, mix, tokens) = (at.input(0), at.input(2), at.input(3), at.input(4));
        let mut changed_slots: Vec<u32> = Vec::new();
        let mut gone_slots: Vec<u32> = Vec::new();
        if held.whole() {
            self.literals.clear();
            self.placed.clear();
        }
        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = held.holding().version() != self.seen;
        self.seen = held.holding().version();
        let mut all = totals.whole || mix.whole || totals.moved || mix.moved || held.renamed();
        let mut shape = holders_moved || totals.whole || mix.whole;
        if totals.whole {
            self.totals = totals.rows().into_iter().map(|(slot, key)| (key as u32, self.read_totals(&totals, slot))).collect();
        } else {
            for &(_, key) in totals.deleted() {
                self.totals.remove(&(key as u32));
                gone_slots.push(key as u32);
                touched.insert(key as u32);
                shape = true;
            }
            for (slot, key) in totals.touched() {
                let value = self.read_totals(&totals, slot);
                match self.totals.insert(key as u32, value) {
                    Some(old) if old == value => continue,
                    None => shape = true,
                    Some(_) => {}
                }
                changed_slots.push(key as u32);
                touched.insert(key as u32);
            }
        }
        self.series_hour(&totals, &changed_slots, &gone_slots);
        let code = u128::from(self.host);
        let ours = |key: u128| (key >> 32) & 0xff == code;
        if mix.whole {
            self.mix.clear();
            for (slot, key) in mix.rows().into_iter().filter(|&(_, key)| ours(key)) {
                let value = mix.number(self.battalions, slot);
                self.mix.entry((key >> 40) as u32).or_default().insert(key as u32, value);
            }
        } else {
            for &(_, key) in mix.deleted().iter().filter(|&&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                if let Some(held) = self.mix.get_mut(&owner) {
                    held.remove(&(key as u32));
                    if held.is_empty() {
                        self.mix.remove(&owner);
                    }
                }
                touched.insert(owner);
                shape = true;
            }
            for (slot, key) in mix.touched().into_iter().filter(|&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                let value = mix.number(self.battalions, slot);
                match self.mix.entry(owner).or_default().insert(key as u32, value) {
                    Some(old) if old == value => continue,
                    None => shape = true,
                    Some(_) => {}
                }
                touched.insert(owner);
            }
        }
        let respelled = || tokens.deleted().iter().map(|&(_, key)| key as u32).chain(tokens.touched().into_iter().map(|(_, key)| key as u32)).any(|token| self.literals.contains_key(&token));
        if tokens.whole || tokens.moved || tokens.rewitnessed() || (!tokens.quiet() && (self.unresolved || respelled())) {
            self.literals.clear();
            self.placed.clear();
            self.unresolved = false;
            shape = true;
            all = true;
        }
        let why = held.holding().refused().map(str::to_owned).or_else(|| (!totals.complete()).then(|| totals.refusal(TableId::ArmyTotals)));
        if let Some(why) = why {
            if !self.refused || totals.moved || holders.moved {
                self.shown.clear();
                self.shown.reset(columns(&ARMY));
                self.shown.populate(Population::default());
                self.parts.clear();
                self.index.clear();
                self.placed.clear();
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
        let mix_refused = (!mix.complete()).then(|| mix.refusal(TableId::ArmyMix));
        if mix_refused != self.mix_refused {
            self.mix_refused = mix_refused;
            all = true;
            shape = true;
        }
        if shape {
            let parts = if self.mix_refused.is_some() { Vec::new() } else { self.part_set(held, &tokens) };
            if parts != self.parts {
                self.index = parts.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect();
                self.placed.clear();
                self.parts = parts;
                self.shown.reset(self.columns());
                all = true;
            }
        }
        if shape || holders_moved || self.unplaced.is_none() {
            self.unplaced = Some(self.unplaced(held));
        }
        if all {
            fold::visit(self.totals.len());
            touched.extend(self.shown.ids());
            touched.extend(self.totals.keys().copied());
        }
        touched.extend(rekeyed);
        for slot in touched {
            self.row(slot, all || rekeyed.contains(&slot), held, &tokens);
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        let mut series = std::mem::replace(&mut self.series, crate::stream_out::SeriesOut::new(ABSENT));
        self.gap(why);
        series.begin(hour);
        series.dark(crate::stream::Dark::Gap(Arc::from(why)));
        self.series = series;
    }

    fn series(&mut self) -> Option<&mut crate::stream_out::SeriesOut> {
        Some(&mut self.series)
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        *self = Army::new(&Facts { groups: Arc::clone(&self.groups), ..Facts::default() }, self.host);
        shown.clear();
        shown.reset(columns(&ARMY));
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
