use std::collections::BTreeMap;
use std::sync::Arc;

use widget_core::model::{Cell, Column, RowKey, Table};
use widget_core::{Bound, Fixed, Format, Reason, Value};

use crate::{Descriptor, Identities};

const NOT_RECORDED: &str = "not recorded";

pub fn reason(text: &str) -> Reason {
    Reason::new(text).unwrap_or_else(|_| Reason::new(NOT_RECORDED).expect("fixed reason"))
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
    rows: BTreeMap<RowKey, Vec<Cell>>,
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
        let mut key = RowKey::from(tag);
        if self.rows.contains_key(&key) {
            key = RowKey::new(format!("{tag}#{}", slot.map_or_else(|| "?".to_owned(), |s| s.to_string())));
        }
        let identity = self.identities.at(tag, self.hour);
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
        for (key, mut cells) in self.rows {
            cells.resize(width, Cell::Empty);
            let _ = table.push(key, cells);
        }
        table
    }
}
