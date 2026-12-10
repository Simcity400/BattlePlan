use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock, RwLock};

use widget_data::model::{Cell, Column, RowKey, Table};
use widget_data::{Bound, Fixed, Format, Reason, Value};

use crate::{Descriptor, Identities, State};

const NOT_RECORDED: &str = "not recorded";
const MAX_INTERNED_REASONS: usize = 4096;

pub fn reason(text: &str) -> Reason {
    static INTERNED: OnceLock<RwLock<HashMap<Box<str>, Reason>>> = OnceLock::new();
    let cache = INTERNED.get_or_init(|| RwLock::new(HashMap::new()));
    if text.len() <= 256 {
        if let Some(held) = cache.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(text) {
            return held.clone();
        }
    }
    let created = Reason::new(text).unwrap_or_else(|_| Reason::new(NOT_RECORDED).expect("fixed reason"));
    if text.len() <= 256 {
        let mut guard = cache.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.len() < MAX_INTERNED_REASONS {
            return guard.entry(Box::<str>::from(text)).or_insert(created).clone();
        }
    }
    created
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
        let identity = self.identities.at(&tag, self.hour);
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

pub fn population(state: &State) -> Population {
    state.population.clone()
}
