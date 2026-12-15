use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use widget_data::model::{Cell, Column, RowKey, Table};
use widget_data::value::Wording;
use widget_data::{Bound, Fixed, Format, Reason, Value};

use crate::{Descriptor, Identities, State};

const NOT_RECORDED: &str = "not recorded";
const MAX_CACHED_REASONS: usize = 256;

thread_local! {
    static REASONS: RefCell<[HashMap<Arc<str>, Reason>; 2]> = RefCell::new([HashMap::new(), HashMap::new()]);
}

pub fn reason(text: &str) -> Reason {
    worded(text, Wording::Explanation)
}

pub fn label(text: &str) -> Reason {
    worded(text, Wording::Label)
}

fn worded(text: &str, wording: Wording) -> Reason {
    let make = || Reason::worded(text, wording).unwrap_or_else(|_| Reason::new(NOT_RECORDED).expect("fixed reason"));
    let cached = REASONS.try_with(|cache| {
        let mut maps = cache.borrow_mut();
        let map = &mut maps[usize::from(wording == Wording::Label)];
        if let Some(reason) = map.get(text) {
            return reason.clone();
        }
        let made = make();
        if map.len() >= MAX_CACHED_REASONS {
            map.clear();
        }
        map.insert(Arc::from(text), made.clone());
        made
    });
    cached.unwrap_or_else(|_| make())
}

pub fn count(value: Option<i64>, missing: Option<&str>, partial: Option<&str>) -> Cell {
    Cell::Value(match (value, partial) {
        (None, _) => Value::NotRecorded(reason(missing.unwrap_or(NOT_RECORDED))),
        (Some(v), Some(why)) => Value::partial(Fixed::from(v), reason(why), Bound::Partial),
        (Some(v), None) => Value::known(Fixed::from(v)),
    })
}

pub struct CountryRows<'a> {
    columns: Vec<Column>,
    rows: BTreeMap<(Arc<str>, Option<u32>, u32), Vec<Cell>>,
    identities: &'a Identities,
    hour: i32,
}

impl<'a> CountryRows<'a> {
    pub fn new(descriptor: &Descriptor, identities: &'a Identities, hour: i32) -> Self {
        let columns = descriptor
            .columns
            .iter()
            .filter(|c| !c.family)
            .map(|c| {
                let column = Column::new(c.key, c.label);
                match c.kind {
                    crate::CellKind::Value => column.format(Format::Integer),
                    _ => column,
                }
            })
            .collect();
        Self { columns, rows: BTreeMap::new(), identities, hour }
    }

    pub fn label(&mut self, key: &str, label: impl Into<Arc<str>>) {
        if let Some(column) = self.columns.iter_mut().find(|c| &*c.key == key) {
            column.label = label.into();
        }
    }

    pub fn column(&mut self, column: Column) -> usize {
        self.columns.push(column);
        self.columns.len() - 1
    }

    pub fn width(&self) -> usize {
        self.columns.len()
    }

    pub fn at(&self, key: &str) -> usize {
        self.columns.iter().position(|c| &*c.key == key).expect("declared column")
    }

    pub fn row(&mut self, tag: &str, slot: Option<u32>) -> &mut Vec<Cell> {
        let tag: Arc<str> = Arc::from(tag);
        let held = self.rows.range((Arc::clone(&tag), slot, 0)..=(Arc::clone(&tag), slot, u32::MAX)).count();
        let key = (Arc::clone(&tag), slot, u32::try_from(held).unwrap_or(u32::MAX));
        let identity = match slot {
            Some(slot) => self.identities.at_slot(&tag, slot, self.hour),
            None => self.identities.at(&tag, self.hour),
        };
        let mut cells = vec![Cell::Empty; self.columns.len()];
        for (key, cell) in ["name", "paint", "art"].into_iter().zip(identity.cells()) {
            if let Some(at) = self.columns.iter().position(|c| &*c.key == key) {
                cells[at] = cell;
            }
        }
        self.rows.entry(key).or_insert(cells)
    }

    pub fn finish(self) -> Table {
        let mut table = Table::new(self.columns);
        let width = table.columns().len();
        let mut holders: BTreeMap<Arc<str>, usize> = BTreeMap::new();
        for (tag, _, _) in self.rows.keys() {
            *holders.entry(Arc::clone(tag)).or_default() += 1;
        }
        for ((tag, slot, again), mut cells) in self.rows {
            let key = match (holders[&tag], again) {
                (1, _) => RowKey::new(tag),
                (_, 0) => RowKey::new(format!("{tag}#{}", slot.map_or_else(|| "?".to_owned(), |s| s.to_string()))),
                (_, again) => RowKey::new(format!("{tag}#{}.{}", slot.map_or_else(|| "?".to_owned(), |s| s.to_string()), again + 1)),
            };
            cells.resize(width, Cell::Empty);
            let _ = table.push(key, cells);
        }
        table
    }
}

pub fn country_slot(part: &str) -> Option<u32> {
    let (tag, rest) = part.split_once('#')?;
    if tag.is_empty() {
        return None;
    }
    rest.split(['@', '.']).next()?.parse().ok()
}

pub fn holders<'t>(table: &'t Table, tag: &str) -> impl Iterator<Item = &'t RowKey> {
    let qualified = format!("{tag}#");
    table.rows().iter().map(|row| &row.key).filter(move |key| key.as_str() == tag || key.as_str().starts_with(&qualified))
}

pub fn holder(table: &Table, tag: &str) -> Result<Option<usize>, String> {
    if let Some(at) = table.position(&RowKey::from(tag)) {
        return Ok(Some(at));
    }
    let held: Vec<&RowKey> = holders(table, tag).collect();
    match held.as_slice() {
        [] => Ok(None),
        [one] => Ok(table.position(one)),
        many => Err(format!("{tag} is held by {} countries at this hour ({}); choose one of them", many.len(), many.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(", "))),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Population {
    pub refused: Option<Reason>,
    pub unplaced: u32,
    pub breakdown: Option<Reason>,
}

impl Population {
    pub fn memory_bytes(&self) -> usize {
        self.refused.as_deref().map_or(0, str::len)
            .saturating_add(self.breakdown.as_deref().map_or(0, str::len))
    }
}

pub fn population(state: &State) -> Population {
    state.population.clone()
}
