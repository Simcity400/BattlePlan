use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, Paint};
use widget_core::{Bound, Fixed, Format, TextValue, Value};

use crate::descriptor::{ART, COMPOSITION, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, ParamSpec, Shape, TAG, UNPLACED};
use crate::factories::columns;
use crate::fold::{self, Countries, Dataset, Facts, Fold, HOLDER_TABLES, Holding, Hour, Input, Seed, Stored};
use crate::rows::{count, reason};
use crate::state::{Shown, State};

pub const PART: &str = "part:";

pub static ARMY: Descriptor = Descriptor {
    name: "land.army",
    version: 4,
    title: "Army size by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row for every slot holding a tag that the recording holds army totals for at the hour",
    columns: &[
        NAME,
        PAINT,
        ART,
        TAG,
        ColumnSpec::new("battalions", CellKind::Value, "Battalions counted for the country").label("Battalions").unit("battalions"),
        COMPOSITION,
        UNPLACED,
        ColumnSpec::new(PART, CellKind::Value, "Battalions of one unit group, labelled with the recorded content's group name, in its content order").unit("battalions").family(),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[ParamSpec {
        name: "count",
        choices: &["owner", "host"],
        default: "owner",
        meaning: "Whether expeditionary battalions count for the country that owns them or the one hosting them",
    }],
    missing: "A battalion count the recording does not hold is not recorded, never zero; a unit group without a recorded split is not recorded for that row, and why is kept in its composition cell",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &ARMY,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::ArmyTotals, columns: &["owner_battalions", "host_battalions"], keyed: false },
        Input { table: TableId::ArmyMix, columns: &["battalions"], keyed: false },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    open: |instance, facts| Box::new(Army::new(facts.clone(), instance.params.get("count") == Some("host"))),
};

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Part {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Groups {
    pub parts: BTreeMap<String, Part>,
    pub order: BTreeMap<String, u32>,
}

const UNAVAILABLE: &str = "Unit group name unavailable";

impl Groups {
    pub fn part(&self, name: &str) -> Part {
        self.parts.get(name).cloned().unwrap_or_else(|| Part { key: format!("unknown:{name}"), label: UNAVAILABLE.to_owned() })
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        for (name, part) in &self.parts {
            for text in [name, &part.key, &part.label] {
                hash.update(&(text.len() as u64).to_le_bytes());
                hash.update(text.as_bytes());
            }
        }
        for (key, ordinal) in &self.order {
            hash.update(&(key.len() as u64).to_le_bytes());
            hash.update(key.as_bytes());
            hash.update(&ordinal.to_le_bytes());
        }
    }
}

const NOT_SPLIT: &str = "Part breakdown was not recorded at this hour";
const NOT_RECONCILED: &str = "Part breakdown does not reconcile with the recorded total at this hour";
const NO_TOTAL: &str = "battalions was not recorded at this hour";
const UNPLACED_WHY: &str = "Some army totals could not be placed on a country because who holds a tag is not known at this hour";

fn split(total: Option<i64>, held: &[(usize, i64)], groups: usize) -> (Vec<Option<i64>>, Option<&'static str>) {
    if held.is_empty() && total != Some(0) {
        return (vec![None; groups], Some(NOT_SPLIT));
    }
    let mut out = vec![Some(0i64); groups];
    for &(group, value) in held {
        out[group] = out[group].and_then(|sum| sum.checked_add(value));
    }
    let known: Option<i128> = out.iter().map(|value| value.map(i128::from)).sum();
    (out, total.is_some_and(|total| known != Some(i128::from(total))).then_some(NOT_RECONCILED))
}

pub struct Army {
    facts: Facts,
    host: bool,
    holding: Holding,
    seen: u64,
    shown: Shown<u32>,
    countries: Countries,
    totals: HashMap<u32, Option<i64>>,
    mix: HashMap<u32, BTreeMap<u32, i64>>,
    tokens: HashMap<u32, Arc<Part>>,
    pending: BTreeSet<u32>,
    parts: Vec<Arc<Part>>,
    index: HashMap<String, usize>,
    total: usize,
    battalions: usize,
    literal: usize,
    refused: bool,
    mix_refused: Option<String>,
    unplaced: Option<Cell>,
    last: Option<i32>,
}

impl Army {
    pub fn new(facts: Facts, host: bool) -> Self {
        Self {
            facts,
            host,
            holding: Holding::default(),
            seen: u64::MAX,
            shown: Shown::new(columns(&ARMY)),
            countries: Countries::default(),
            totals: HashMap::new(),
            mix: HashMap::new(),
            tokens: HashMap::new(),
            pending: BTreeSet::new(),
            parts: Vec::new(),
            index: HashMap::new(),
            total: fold::column(TableId::ArmyTotals, if host { "host_battalions" } else { "owner_battalions" }),
            battalions: fold::column(TableId::ArmyMix, "battalions"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
            refused: false,
            mix_refused: None,
            unplaced: None,
            last: None,
        }
    }

    fn token(&mut self, token: u32, names: &fold::In<'_>) -> Arc<Part> {
        if let Some(part) = self.tokens.get(&token) {
            return Arc::clone(part);
        }
        let literal = names.find(u128::from(token)).and_then(|slot| names.text(self.literal, slot)).and_then(|t| std::str::from_utf8(t).ok());
        let name = match literal {
            Some(name) => name.to_owned(),
            None => {
                self.pending.insert(token);
                format!("Unresolved sub-unit token {token}")
            }
        };
        let part = Arc::new(self.facts.groups.part(&name));
        self.tokens.insert(token, Arc::clone(&part));
        part
    }

    fn placed(&self, slot: u32) -> bool {
        self.totals.contains_key(&slot) && self.holding.held(slot)
    }

    fn part_set(&self) -> Vec<Arc<Part>> {
        let mut keys: BTreeMap<&str, &Arc<Part>> = BTreeMap::new();
        for (&slot, tokens) in &self.mix {
            if !self.placed(slot) {
                continue;
            }
            for token in tokens.keys() {
                if let Some(part) = self.tokens.get(token) {
                    keys.entry(part.key.as_str()).or_insert(part);
                }
            }
        }
        keys.into_values().cloned().collect()
    }

    fn columns(&self) -> Vec<Column> {
        let mut out = columns(&ARMY);
        for (i, part) in self.parts.iter().enumerate() {
            let slot = self.facts.groups.order.get(&part.key).copied().unwrap_or(u32::try_from(i).unwrap_or(0));
            out.push(Column::new(format!("{PART}{}", part.key), part.label.as_str()).format(Format::Integer).paint(Paint::Series(u8::try_from(slot % 256).unwrap_or(0))));
        }
        out
    }

    fn unplaced(&self) -> Cell {
        let count = i64::try_from(self.totals.keys().filter(|&&slot| !self.holding.held(slot)).count()).unwrap_or(i64::MAX);
        Cell::Value(match self.holding.unresolved() {
            Some(_) => Value::partial(Fixed::from(count), reason(UNPLACED_WHY), Bound::AtLeast),
            None => Value::known(Fixed::from(count)),
        })
    }

    fn row(&mut self, slot: u32, hour: i32, unplaced: &Cell) {
        let total = self.totals.get(&slot).copied();
        let (Some(total), Some(country)) = (total, self.countries.get(&self.holding, &self.facts.identities, slot, hour)) else {
            self.shown.remove(slot);
            return;
        };
        let (key, country) = (country.key.clone(), country.cells.clone());
        let missing = total.is_none().then_some(NO_TOTAL);
        let groups = self.parts.len();
        let (values, parts_missing): (Vec<Option<i64>>, Option<&str>) = match &self.mix_refused {
            Some(why) => (Vec::new(), total.map(|_| why.as_str())),
            None => {
                let held: Vec<(usize, i64)> = self.mix.get(&slot).into_iter().flatten().filter_map(|(token, &value)| Some((*self.index.get(&self.tokens.get(token)?.key)?, value))).collect();
                split(total, &held, groups)
            }
        };
        let mut cells: Vec<Cell> = Vec::with_capacity(7 + groups);
        cells.extend(country);
        cells.push(count(total, missing, None));
        cells.push(parts_missing.map_or(Cell::Empty, |why| Cell::Text(TextValue::NotRecorded(reason(why)))));
        cells.push(unplaced.clone());
        for i in 0..groups {
            cells.push(count(values.get(i).copied().flatten(), parts_missing.or(missing), None));
        }
        self.shown.set(slot, key, cells);
    }
}

impl Fold for Army {
    fn hour(&mut self, at: &Hour<'_>) {
        let (holders, names, totals, mix, tokens) = (at.input(0), at.input(1), at.input(2), at.input(3), at.input(4));
        let mut touched = self.holding.update(&holders, &names);
        let holders_moved = self.holding.version() != self.seen;
        self.seen = self.holding.version();
        let renamed = self.last.is_none_or(|last| self.facts.identities.changes_in(last, at.hour));
        self.countries.forget(&touched, renamed || holders.whole);
        let mut all = totals.whole || mix.whole || totals.moved || mix.moved || renamed;
        let mut shape = holders_moved || totals.whole || mix.whole;
        self.last = Some(at.hour);
        if totals.whole {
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
        let code = u128::from(self.host);
        let ours = |key: u128| (key >> 32) & 0xff == code;
        if mix.whole {
            self.mix.clear();
            for (slot, key) in mix.rows().into_iter().filter(|&(_, key)| ours(key)) {
                let value = mix.number(self.battalions, slot).unwrap_or(0);
                self.token(key as u32, &tokens);
                self.mix.entry((key >> 40) as u32).or_default().insert(key as u32, value);
            }
        } else {
            for &(_, key) in mix.deleted().iter().filter(|&&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                if let Some(held) = self.mix.get_mut(&owner) {
                    held.remove(&(key as u32));
                }
                touched.insert(owner);
                shape = true;
            }
            for (slot, key) in mix.touched().into_iter().filter(|&(_, key)| ours(key)) {
                let owner = (key >> 40) as u32;
                let value = mix.number(self.battalions, slot).unwrap_or(0);
                self.token(key as u32, &tokens);
                match self.mix.entry(owner).or_default().insert(key as u32, value) {
                    Some(old) if old == value => continue,
                    None => shape = true,
                    Some(_) => {}
                }
                touched.insert(owner);
            }
        }
        if !self.pending.is_empty() && (tokens.whole || !tokens.touched().is_empty()) {
            for token in std::mem::take(&mut self.pending) {
                self.tokens.remove(&token);
                self.token(token, &tokens);
            }
            shape = true;
            all = true;
        }
        self.mix.retain(|_, held| !held.is_empty());
        if !totals.complete() {
            if !self.refused || totals.moved {
                for slot in self.shown.ids().collect::<Vec<_>>() {
                    self.shown.remove(slot);
                }
                self.shown.refuse(Some(Arc::from(totals.refusal(TableId::ArmyTotals))));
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
        }
        if shape {
            let parts = if self.mix_refused.is_some() { Vec::new() } else { self.part_set() };
            if parts != self.parts {
                self.index = parts.iter().enumerate().map(|(i, p)| (p.key.clone(), i)).collect();
                self.parts = parts;
                self.shown.reset(self.columns());
                all = true;
            }
        }
        if shape || holders_moved || self.unplaced.is_none() {
            let unplaced = self.unplaced();
            all |= self.unplaced.as_ref() != Some(&unplaced);
            self.unplaced = Some(unplaced);
        }
        let unplaced = self.unplaced.clone().unwrap_or_default();
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.totals.keys().copied());
        }
        for slot in touched {
            self.row(slot, at.hour, &unplaced);
        }
    }

    fn gap(&mut self, why: &str) {
        for slot in self.shown.ids().collect::<Vec<_>>() {
            self.shown.remove(slot);
        }
        self.shown.refuse(Some(Arc::from(why)));
        self.totals.clear();
        self.mix.clear();
        self.holding = Holding::default();
        self.countries = Countries::default();
        self.seen = u64::MAX;
        self.refused = true;
        self.unplaced = None;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}
