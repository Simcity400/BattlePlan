use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Debug;
use std::sync::Arc;

use dataset::designs::{self, Design, Designs};
use dataset::fold::{Fold, HOLDER_TABLES, Holders, Hour, In, Input};
use dataset::rows::{Population, reason};
use dataset::definitions::Definitions;
use dataset::{Descriptor, Names, Shown, State};
use replay_data::rows::{MarketPool, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Bound, Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const FIXED5: u8 = 5;

pub const BASE: [Input; 14] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    designs::INPUTS[0],
    designs::INPUTS[1],
    designs::INPUTS[2],
    designs::INPUTS[3],
    designs::INPUTS[4],
    designs::INPUTS[5],
    designs::INPUTS[6],
    designs::INPUTS[7],
    designs::INPUTS[8],
    designs::INPUTS[9],
    designs::INPUTS[10],
    designs::INPUTS[11],
];

pub const OWN: usize = BASE.len();

const DESIGNS: usize = HOLDER_TABLES.len();

pub const NO_COUNTRY: &str = "The recording names no country here";

pub const DETAIL: &str = "economy:market";
pub const CONTRACT_SUBJECT: &str = "contract:";
pub const REQUEST_SUBJECT: &str = "request:";
pub const INVENTORY_SUBJECT: &str = "inventory:";

pub fn text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds blank text here")), TextValue::Known)
}

pub fn not_recorded(why: &str) -> TextValue {
    TextValue::NotRecorded(reason(why))
}

pub fn fixed(raw: i64, scale: u8) -> Value {
    Fixed::from_i64(raw, scale).map_or_else(|_| Value::NotRecorded(reason("The recorded figure is out of range")), Value::known)
}

pub fn columns(descriptor: &Descriptor, amounts: &[&str], counts: &[&str]) -> Vec<Column> {
    descriptor
        .columns
        .iter()
        .map(|spec| {
            let column = Column::new(spec.key, spec.label);
            if amounts.contains(&spec.key) {
                column.format(Format::Number(NumberFormat::new(FIXED5)))
            } else if counts.contains(&spec.key) {
                column.format(Format::Integer)
            } else {
                column
            }
        })
        .collect()
}

pub fn count(value: Option<i64>, why: &str) -> Value {
    value.map_or_else(|| Value::NotRecorded(reason(why)), |value| Value::known(Fixed::from(value)))
}

pub enum Listed {
    None,
    One { variant: u64, amount_raw: i64 },
    Several(usize),
}

impl Listed {
    pub fn figure(&self, one: impl FnOnce(u64, i64) -> Value) -> Value {
        match *self {
            Listed::One { variant, amount_raw } => one(variant, amount_raw),
            Listed::None => Value::NotApplicable(reason(NO_EQUIPMENT)),
            Listed::Several(n) => Value::NotApplicable(reason(&several(n))),
        }
    }

    pub fn text(&self, one: impl FnOnce(u64) -> TextValue) -> TextValue {
        match *self {
            Listed::One { variant, .. } => one(variant),
            Listed::None => TextValue::NotApplicable(reason(NO_EQUIPMENT)),
            Listed::Several(n) => TextValue::NotApplicable(reason(&several(n))),
        }
    }
}

pub const NO_EQUIPMENT: &str = "The recorded terms list no equipment";

fn several(n: usize) -> String {
    format!("The terms list {n} designs, each with its own figures")
}

pub fn listed(cx: &mut Cx<'_, '_>, pool: &MarketPool, variants: &mut Vec<u64>) -> ([Cell; 2], Listed) {
    variants.extend(pool.items.iter().map(|item| item.variant));
    match pool.items.as_slice() {
        [] => ([Cell::Text(TextValue::NotApplicable(reason(NO_EQUIPMENT))), Cell::Empty], Listed::None),
        [one] => {
            let design = cx.design(one.variant);
            ([design.name_cell(), design.art_cell()], Listed::One { variant: one.variant, amount_raw: one.amount_raw })
        }
        [first, ..] => {
            let n = pool.items.len();
            let design = cx.design(first.variant);
            let why = reason(&format!("The terms list {n} designs; the first is shown"));
            let name = match design.name {
                TextValue::Known(text) | TextValue::Partial { text, .. } => TextValue::Partial { text, reason: why, bound: Bound::Partial },
                _ => TextValue::NotRecorded(why),
            };
            ([Cell::Text(name), Cell::Art(design.art)], Listed::Several(n))
        }
    }
}

pub const FUEL_SCALE: u8 = 15;

pub fn fuel(raw: i64) -> Value {
    Fixed::new(i128::from(raw) * 5_i128.pow(u32::from(FUEL_SCALE)), FUEL_SCALE).map_or_else(|_| Value::NotRecorded(reason("The recorded fuel figure is out of range")), Value::known)
}

pub fn decimal(raw: i64, scale: u8) -> String {
    Fixed::from_i64(raw, scale).map_or_else(|_| raw.to_string(), |value| value.to_string())
}

pub fn fuel_text(raw: i64) -> String {
    Fixed::new(i128::from(raw) * 5_i128.pow(u32::from(FUEL_SCALE)), FUEL_SCALE).map_or_else(|_| raw.to_string(), |value| value.to_string())
}

pub fn price_level(level: i32) -> TextValue {
    match level {
        0 => text("Low"),
        1 => text("Normal"),
        2 => text("High"),
        other => not_recorded(&format!("Price level {other} is not one this app knows")),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Party {
    pub name: Cell,
    pub paint: Cell,
    pub art: Cell,
    pub tag: Cell,
}

impl Party {
    fn unplaced(_raw: u32, why: &str) -> Self {
        let why = reason(why);
        Party { name: Cell::Text(TextValue::NotRecorded(why.clone())), paint: Cell::Empty, art: Cell::Empty, tag: Cell::Text(TextValue::NotRecorded(why)) }
    }

    fn none() -> Self {
        let why = reason(NO_COUNTRY);
        Party { name: Cell::Text(TextValue::NotApplicable(why.clone())), paint: Cell::Empty, art: Cell::Empty, tag: Cell::Text(TextValue::NotApplicable(why)) }
    }

    pub fn cells(self) -> [Cell; 4] {
        [self.name, self.paint, self.art, self.tag]
    }
}

pub struct Cx<'h, 'a> {
    pub hour: &'h Hour<'a>,
    pub holders: &'a Holders,
    pub main: In<'a>,
    pub extra: Option<In<'a>>,
    designs: &'h mut Designs,
    parties: Vec<u32>,
}

impl Cx<'_, '_> {
    pub fn party(&mut self, raw: u32) -> Party {
        if raw == 0 {
            return Party::none();
        }
        self.parties.push(raw);
        let slot = match self.designs.slot(self.hour, raw) {
            Ok(slot) => slot,
            Err(why) => return Party::unplaced(raw, &why),
        };
        match self.holders.country(slot) {
            Some(country) => {
                let [name, paint, art, tag] = country.cells.clone();
                Party { name, paint, art, tag }
            }
            None => Party::unplaced(raw, &format!("No country holds slot {slot} at this hour")),
        }
    }

    pub fn design(&mut self, variant: u64) -> Design {
        self.designs.design(self.hour, self.holders, variant)
    }
}

pub type Built<Id> = Vec<(Id, RowKey, Vec<Cell>)>;

pub trait Rows: Send + 'static {
    type Id: Ord + Copy + Debug + Send + 'static;
    const TABLE: TableId;
    const WHAT: &'static str;
    const EXTRA: Option<TableId> = None;

    fn columns() -> Vec<Column>;

    fn extra_key(_owner: u128) -> Option<u128> {
        None
    }

    fn build(&self, cx: &mut Cx<'_, '_>, slot: u32, key: u128, out: &mut Built<Self::Id>, variants: &mut Vec<u64>) -> Result<(), String>;
}

struct Owner<Id> {
    rows: Vec<Id>,
    variants: Vec<u64>,
    parties: Vec<u32>,
}

pub struct Market<R: Rows> {
    rows: R,
    shown: Shown<R::Id>,
    designs: Designs,
    owners: HashMap<u128, Owner<R::Id>>,
    uses: HashMap<u64, BTreeSet<u128>>,
    named: HashMap<u32, BTreeSet<u128>>,
    links: usize,
    linked: Option<bool>,
    extras: HashMap<u128, BTreeSet<u128>>,
    broken: BTreeMap<u128, String>,
    refused: Option<String>,
    seen: u64,
}

impl<R: Rows> Market<R> {
    pub fn new(rows: R, names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            rows,
            shown: Shown::new(R::columns()),
            designs: Designs::new(names, definitions, DESIGNS),
            owners: HashMap::new(),
            uses: HashMap::new(),
            named: HashMap::new(),
            links: BASE.iter().position(|input| input.table == TableId::CountryLinks).expect("the market reads country links"),
            linked: None,
            extras: HashMap::new(),
            broken: BTreeMap::new(),
            refused: None,
            seen: u64::MAX,
        }
    }

    fn forget(&mut self) {
        self.shown.clear();
        self.owners.clear();
        self.uses.clear();
        self.named.clear();
        self.extras.clear();
        self.broken.clear();
        self.designs.forget();
        self.seen = u64::MAX;
        self.linked = None;
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.forget();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn unlink(&mut self, key: u128, owner: &Owner<R::Id>) {
        for variant in &owner.variants {
            if let Some(owners) = self.uses.get_mut(variant) {
                owners.remove(&key);
                if owners.is_empty() {
                    self.uses.remove(variant);
                }
            }
        }
        for raw in &owner.parties {
            if let Some(owners) = self.named.get_mut(raw) {
                owners.remove(&key);
                if owners.is_empty() {
                    self.named.remove(raw);
                }
            }
        }
        if let Some(extra) = R::extra_key(key)
            && let Some(owners) = self.extras.get_mut(&extra)
        {
            owners.remove(&key);
            if owners.is_empty() {
                self.extras.remove(&extra);
            }
        }
    }

    fn drop_owner(&mut self, key: u128) {
        self.broken.remove(&key);
        if let Some(owner) = self.owners.remove(&key) {
            self.unlink(key, &owner);
            for id in owner.rows {
                self.shown.remove(id);
            }
        }
    }

    fn build<'a>(&mut self, hour: &Hour<'a>, holders: &'a Holders, main: In<'a>, extra: Option<In<'a>>, slot: u32, key: u128) {
        let mut built = Vec::new();
        let mut variants = Vec::new();
        let (result, mut parties) = {
            let mut cx = Cx { hour, holders, main, extra, designs: &mut self.designs, parties: Vec::new() };
            (self.rows.build(&mut cx, slot, key, &mut built, &mut variants), cx.parties)
        };
        let old = self.owners.remove(&key);
        if let Some(old) = &old {
            self.unlink(key, old);
        }
        match result {
            Ok(()) => {
                self.broken.remove(&key);
            }
            Err(why) => {
                self.broken.insert(key, why);
                built.clear();
            }
        }
        let ids: Vec<R::Id> = built.iter().map(|(id, ..)| *id).collect();
        for id in old.into_iter().flat_map(|old| old.rows) {
            if !ids.contains(&id) {
                self.shown.remove(id);
            }
        }
        for (id, row, cells) in built {
            self.shown.set(id, row, cells);
        }
        variants.sort_unstable();
        variants.dedup();
        for &variant in &variants {
            self.uses.entry(variant).or_default().insert(key);
        }
        parties.sort_unstable();
        parties.dedup();
        for &raw in &parties {
            self.named.entry(raw).or_default().insert(key);
        }
        if let Some(extra) = R::extra_key(key) {
            self.extras.entry(extra).or_default().insert(key);
        }
        self.owners.insert(key, Owner { rows: ids, variants, parties });
    }

    fn population(&self) -> Population {
        let refused = self.broken.first_key_value().map(|(_, first)| reason(&format!("{} rows of {} are not listed because they do not read: {first}", self.broken.len(), R::TABLE.words())));
        Population { refused, unplaced: 0, breakdown: None }
    }
}

impl<R: Rows> Fold for Market<R> {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let main = at.input(OWN);
        if let Some(why) = held.holding().refused() {
            return self.refuse(why.to_owned());
        }
        if !main.complete() {
            return self.refuse(format!("{} are not known at this hour: {}", R::WHAT, main.refusal(R::TABLE)));
        }
        let mut all = main.whole || main.moved;
        if self.refused.take().is_some() {
            self.shown.refuse(None);
            all = true;
        }
        let version = held.holding().version();
        let holders_changed = version != self.seen || held.renamed() || held.whole() || !held.changed().is_empty();
        self.seen = version;
        let names = self.designs.changes(at, holders_changed);
        let extra = R::EXTRA.map(|_| at.input(OWN + 1));
        let links = at.input(self.links);
        let linked = links.complete();
        all |= self.linked != Some(linked) || links.whole || links.moved;
        self.linked = Some(linked);
        all |= holders_changed || names.all || extra.as_ref().is_some_and(|extra| extra.whole || extra.moved);
        if all {
            self.shown.clear();
            self.owners.clear();
            self.uses.clear();
            self.named.clear();
            self.extras.clear();
            self.broken.clear();
            for (slot, key) in main.rows() {
                self.build(at, held, main, extra, slot, key);
            }
        } else {
            for &(_, key) in main.deleted() {
                self.drop_owner(key);
            }
            let mut dirty: BTreeSet<u128> = main.touched().into_iter().map(|(_, key)| key).collect();
            for variant in &names.variants {
                dirty.extend(self.uses.get(variant).into_iter().flatten());
            }
            for (_, raw) in links.deleted().iter().copied().chain(links.touched()) {
                if let Ok(raw) = u32::try_from(raw) {
                    dirty.extend(self.named.get(&raw).into_iter().flatten());
                }
            }
            if let Some(extra) = &extra {
                let keys = extra.deleted().iter().map(|&(_, key)| key).chain(extra.touched().into_iter().map(|(_, key)| key));
                for key in keys {
                    dirty.extend(self.extras.get(&key).into_iter().flatten());
                }
            }
            for key in dirty {
                match main.find(key) {
                    Some(slot) => self.build(at, held, main, extra, slot, key),
                    None => self.drop_owner(key),
                }
            }
        }
        let population = self.population();
        self.shown.populate(population);
    }

    fn gap(&mut self, why: &str) {
        self.refused = None;
        self.refuse(why.to_owned());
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
}
