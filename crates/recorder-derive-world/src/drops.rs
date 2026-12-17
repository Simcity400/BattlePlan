
use recorder_derive_framework::framework::{Columns, Hour, Output, Read, Rows, Value, Watch, Writer};
use replay_columnar::{
    leaf::Writer as Bytes,
    state::Kind,
    store::{TableView, Value as Held},
};
use replay_data::rows::TableId;
use std::{collections::HashMap, io};

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

const BALANCES: [usize; 2] = [2, 3];

const READS: &[Read] = &[Read { table: TableId::Countries, columns: Columns::These(&BALANCES), watch: Watch::Changed, required: false }];

#[derive(Default)]
pub struct Drops {
    held: HashMap<u32, [Option<i64>; 2]>,
    last: Option<i32>,
    living: Vec<u128>,
}

fn balance(table: &TableView<'_>, column: usize, slot: u32) -> Option<i64> {
    match (table.kinds().get(column)?, table.value(column, slot)) {
        (Kind::I64 | Kind::OptionalI64, Held::Number(bits)) => Some(bits as i64),
        _ => None,
    }
}

impl Writer for Drops {
    fn name(&self) -> &'static str {
        "Drops"
    }

    fn version(&self) -> u32 {
        1
    }

    fn tables(&self) -> &'static [Output] {
        &[Output::State(TableId::BalanceDrops)]
    }

    fn reads(&self) -> &'static [Read] {
        READS
    }

    fn hourly(&self) -> bool {
        true
    }

    fn start(&mut self) {
        *self = Self::default();
    }

    fn hour(&mut self, hour: &Hour<'_>, out: &mut Rows) -> io::Result<()> {
        for key in self.living.drain(..) {
            out.delete(TableId::BalanceDrops, key);
        }
        let countries = hour.table(TableId::Countries);
        let consecutive = !hour.fresh && self.last.is_some_and(|last| last + 1 == hour.hour);
        if !hour.complete(TableId::Countries) {
            self.held.clear();
            self.last = None;
            return Ok(());
        }
        self.last = Some(hour.hour);
        if !consecutive {
            self.held.clear();
            for slot in countries.rows() {
                let Some(key) = countries.key(slot) else { continue };
                self.held.insert(key as u32, BALANCES.map(|column| balance(&countries, column, slot)));
            }
            return Ok(());
        }
        for key in hour.deleted_keys(TableId::Countries) {
            self.held.remove(&(key as u32));
        }
        for slot in hour.written_rows(TableId::Countries, Columns::These(&BALANCES)) {
            let Some(key) = countries.key(slot) else { continue };
            let id = key as u32;
            let now = BALANCES.map(|column| balance(&countries, column, slot));
            if let Some(before) = self.held.insert(id, now) {
                for kind in 0..2 {
                    if let (Some(before), Some(after)) = (before[kind], now[kind])
                        && after < before
                    {
                        let row = (kind as u128) << 64 | u128::from(id) << 32 | u128::from(hour.hour as u32);
                        out.set(TableId::BalanceDrops, row, vec![Value::I64(before), Value::I64(after)]);
                        self.living.push(row);
                    }
                }
            }
        }
        Ok(())
    }

    fn prime(&mut self, hour: &Hour<'_>) {
        let drops = hour.table(TableId::BalanceDrops);
        self.living = drops.rows().filter_map(|slot| drops.key(slot)).collect();
        self.held.clear();
        if !hour.complete(TableId::Countries) {
            self.last = None;
            return;
        }
        self.last = Some(hour.hour);
        let countries = hour.table(TableId::Countries);
        for slot in countries.rows() {
            let Some(key) = countries.key(slot) else { continue };
            self.held.insert(key as u32, BALANCES.map(|column| balance(&countries, column, slot)));
        }
    }

    fn save(&self, _blob: &mut Bytes) -> io::Result<()> {
        Ok(())
    }

    fn load(&mut self, blob: &[u8]) -> io::Result<()> {
        if !blob.is_empty() {
            return Err(invalid("Drops' state holds nothing"));
        }
        *self = Self::default();
        Ok(())
    }
}
