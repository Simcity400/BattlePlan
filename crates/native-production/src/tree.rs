use std::collections::BTreeMap;

use dataset::Shown;
use dataset::fold::Country;
use dataset::parts::{self, Row};
use dataset::rows::reason;
use widget_core::model::{Cell, Column, Paint, RowKey};
use widget_core::{Art, Bound, Fixed, Format, NumberFormat, Reason, Text, TextValue, Value};

pub(crate) const SCALE: u8 = 5;
const TOO_LARGE: &str = "The sum is too large to show";

pub(crate) type Id = (u32, u64, u64, u64);

pub(crate) fn known_text(text: &str) -> TextValue {
    Text::new(text).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds blank text here")), TextValue::Known)
}

pub(crate) fn ic(raw: i128) -> Value {
    Fixed::new(raw, SCALE).map_or_else(|_| Value::NotRecorded(reason(TOO_LARGE)), Value::known)
}

pub(crate) fn not_recorded(why: &str) -> Value {
    Value::NotRecorded(reason(why))
}

pub(crate) fn columns(specs: &[dataset::ColumnSpec]) -> Vec<Column> {
    specs.iter().map(|c| if c.key == parts::VALUE { Column::new(c.key, c.label).format(Format::Number(NumberFormat::new(0))) } else { Column::new(c.key, c.label) }).collect()
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Sum {
    total: Option<Fixed>,
    measured: u32,
    missing: Option<Reason>,
    partial: Option<Reason>,
}

impl Sum {
    pub(crate) fn add(&mut self, value: &Value) {
        let total = self.total.unwrap_or(Fixed::ZERO);
        match value {
            Value::Known(v) => {
                self.total = total.checked_add(v.get()).ok();
                self.measured += 1;
            }
            Value::Zero => {
                self.total.get_or_insert(Fixed::ZERO);
                self.measured += 1;
            }
            Value::Partial { value, reason, bound } => {
                self.total = total.checked_add(*value).ok();
                self.measured += 1;
                match bound {
                    Bound::Partial => self.partial.get_or_insert_with(|| reason.clone()),
                    Bound::AtLeast => self.missing.get_or_insert_with(|| reason.clone()),
                };
            }
            Value::NotRecorded(why) | Value::NotApplicable(why) | Value::Pending(why) => {
                self.missing.get_or_insert_with(|| why.clone());
            }
        }
        if self.total.is_none() && self.measured > 0 {
            self.missing = Some(reason(TOO_LARGE));
        }
    }

    pub(crate) fn qualify(&mut self, why: &str) {
        self.partial.get_or_insert_with(|| reason(why));
    }

    pub(crate) fn value(&self) -> Value {
        let total = self.total.unwrap_or(Fixed::ZERO);
        match (&self.missing, &self.partial) {
            (Some(why), _) if self.measured == 0 || self.total.is_none() => Value::NotRecorded(why.clone()),
            (Some(why), _) => Value::partial(total, why.clone(), Bound::AtLeast),
            (None, Some(why)) => Value::partial(total, why.clone(), Bound::Partial),
            (None, None) => Value::known(total),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Part {
    pub code: u64,
    pub key: String,
    pub name: TextValue,
    pub paint: Option<Paint>,
    pub art: Option<Art>,
}

impl Part {
    pub(crate) fn named(code: u64, key: &str, name: &str, paint: Option<Paint>) -> Part {
        Part { code, key: key.to_owned(), name: known_text(name), paint, art: None }
    }
}

struct Branch {
    part: Part,
    sum: Sum,
    kids: BTreeMap<u64, Branch>,
}

#[derive(Default)]
pub(crate) struct Tree {
    whole: Sum,
    tops: BTreeMap<u64, Branch>,
}

impl Tree {
    pub(crate) fn add(&mut self, path: &[Part], value: &Value) {
        self.whole.add(value);
        let mut level = &mut self.tops;
        for part in path {
            let branch = level.entry(part.code).or_insert_with(|| Branch { part: part.clone(), sum: Sum::default(), kids: BTreeMap::new() });
            branch.sum.add(value);
            level = &mut branch.kids;
        }
    }

    pub(crate) fn qualify(&mut self, why: &str) {
        self.whole.qualify(why);
    }

    pub(crate) fn whole(&self) -> &Sum {
        &self.whole
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.tops.is_empty()
    }
}

pub(crate) struct Whole {
    pub value: Value,
    pub composition: Option<String>,
}

pub(crate) fn emit(shown: &mut Shown<Id>, slot: u32, country: &Country, whole: Whole, tree: &Tree, ids: &mut Vec<Id>) {
    let owner = country.key.as_str();
    let text = |cell: &Cell| match cell {
        Cell::Text(t) => t.clone(),
        _ => TextValue::NotRecorded(reason("The recording holds no name for this country")),
    };
    let paint = match &country.cells[1] {
        Cell::Paint(p) => Some(*p),
        _ => None,
    };
    let art = match &country.cells[2] {
        Cell::Art(a) => Some(a.clone()),
        _ => None,
    };
    let row = Row { owner, parent: None, part: None, name: text(&country.cells[0]), paint, art, value: whole.value, composition: whole.composition.as_deref().map(known_text) };
    put(shown, ids, (slot, 0, 0, 0), row);
    for top in tree.tops.values() {
        let row = Row { owner, parent: None, part: Some(&top.part.key), name: top.part.name.clone(), paint: top.part.paint, art: top.part.art.clone(), value: top.sum.value(), composition: None };
        put(shown, ids, (slot, top.part.code, 0, 0), row);
        for mid in top.kids.values() {
            let row = Row { owner, parent: Some(&top.part.key), part: Some(&mid.part.key), name: mid.part.name.clone(), paint: mid.part.paint, art: mid.part.art.clone(), value: mid.sum.value(), composition: None };
            put(shown, ids, (slot, top.part.code, mid.part.code, 0), row);
            let parent = format!("{}/{}", top.part.key, mid.part.key);
            for leaf in mid.kids.values() {
                let row = Row { owner, parent: Some(&parent), part: Some(&leaf.part.key), name: leaf.part.name.clone(), paint: leaf.part.paint, art: leaf.part.art.clone(), value: leaf.sum.value(), composition: None };
                put(shown, ids, (slot, top.part.code, mid.part.code, leaf.part.code), row);
            }
        }
    }
}

fn put(shown: &mut Shown<Id>, ids: &mut Vec<Id>, id: Id, row: Row<'_>) {
    let key: RowKey = row.key();
    shown.set(id, key, row.cells());
    ids.push(id);
}

pub(crate) fn whole_of(tree: &Tree, nothing: &str) -> Whole {
    let value = tree.whole().value();
    let composition = match &value {
        Value::Zero if tree.is_empty() => Some(nothing.to_owned()),
        Value::NotRecorded(why) if tree.is_empty() => Some(why.as_str().to_owned()),
        _ => None,
    };
    Whole { value, composition }
}
