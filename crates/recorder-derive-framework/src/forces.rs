
use crate::framework::{Columns, Hour, Rows, Value};
use replay_columnar::store::TableView;
use replay_data::rows::TableId;
use std::{
    collections::{HashMap, HashSet},
    io,
};

pub fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

#[derive(Default)]
pub struct Owners {
    links: HashMap<u32, u32>,
    countries: HashSet<u32>,
}

impl Owners {
    pub fn read_links(&mut self, hour: &Hour<'_>) {
        self.links.clear();
        let links = hour.table(TableId::CountryLinks);
        for slot in links.rows() {
            let (Some(key), Some(canonical)) = (links.key(slot), links.number(0, slot)) else { continue };
            self.links.insert(key as u32, canonical as u32);
        }
    }

    pub fn read_countries(&mut self, hour: &Hour<'_>) {
        self.countries.clear();
        let countries = hour.table(TableId::Countries);
        self.countries.extend(countries.rows().filter_map(|slot| countries.number(0, slot)).map(|canonical| canonical as u32));
    }

    pub fn slot(&self, raw: u32) -> Option<u32> {
        (raw != 0).then(|| self.links.get(&raw).copied()).flatten()
    }

    pub fn countries(&self) -> &HashSet<u32> {
        &self.countries
    }
}

pub fn links_moved(hour: &Hour<'_>) -> bool {
    hour.wrote(TableId::CountryLinks, Columns::These(&[0]))
}

pub fn countries_moved(hour: &Hour<'_>) -> bool {
    hour.wrote(TableId::Countries, Columns::These(&[0]))
}

pub fn exact(value: i128) -> Value {
    i64::try_from(value).map_or(Value::Unrecorded, Value::I64)
}

pub fn held(out: &Rows<'_>, table: TableId) -> Vec<u128> {
    let view = out.table(table);
    view.rows().filter_map(|slot| view.key(slot)).collect()
}

pub fn forget_listed(hour: &Hour<'_>, out: &mut Rows<'_>, table: TableId) {
    let Some((_, listed)) = hour.listed(table) else { return };
    let mut run: Option<(u64, u64)> = None;
    for ordinal in listed.ones() {
        match &mut run {
            Some((_, end)) if *end == ordinal => *end += 1,
            _ => {
                if let Some((first, end)) = run.replace((ordinal, ordinal + 1)) {
                    out.forget_run(table, first, end - first);
                }
            }
        }
    }
    if let Some((first, end)) = run {
        out.forget_run(table, first, end - first);
    }
}

pub fn write(out: &mut Rows<'_>, table: TableId, keys: impl IntoIterator<Item = u128>, all: bool, mut row: impl FnMut(u128) -> Option<Vec<Value>>) {
    let mut keys: Vec<u128> = keys.into_iter().collect();
    if all {
        keys.extend(held(out, table));
    }
    keys.sort_unstable();
    keys.dedup();
    for key in keys {
        match row(key) {
            Some(cells) => out.set(table, key, cells),
            None if out.table(table).slot(key).is_some() => out.delete(table, key),
            None => {}
        }
    }
}

pub fn written(hour: &Hour<'_>, table: TableId, columns: &'static [usize]) -> Vec<u32> {
    let mut slots = hour.written_rows(table, Columns::These(columns));
    slots.sort_unstable();
    slots.dedup();
    slots
}

pub fn number(view: &TableView<'_>, table: TableId, column: usize, slot: u32) -> io::Result<i64> {
    view.number(column, slot)
        .ok_or_else(|| invalid(format!("{table:?}.{} is not recorded and its row cannot say so", table.field_name(column).unwrap_or("?"))))
}

