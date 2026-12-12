use std::collections::{BTreeMap, BTreeSet};
use std::io;

use recording_format::marks::{READS, TIMINGS, hidden_log, reads_key, reads_spec, scheduled, timings_spec};
use recording_format::{Cell, FormRegistry, Hour, Key, Refresh, RunWriter, TableId};
use replay_columnar::store::Store;

use crate::spec::Recorded;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HourTimings {
    pub flags: u8,
    pub callback_ns: u64,
    pub pool_bytes: u64,
    pub dropped_frames: u64,
}

#[derive(Debug)]
struct Marked {
    store: usize,
    key: Key,
    refresh: Refresh,
}

#[derive(Debug)]
struct Slices {
    store: usize,
    hour: usize,
    owners: BTreeMap<u32, u32>,
}

#[derive(Debug)]
pub struct Marks {
    reads: u32,
    timings: u32,
    tables: Vec<Marked>,
    slices: Option<Slices>,
    pending: Option<HourTimings>,
}

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

fn sliced_table(key: Key) -> u32 {
    (key >> 32) as u32
}

impl Slices {
    fn recount(&mut self, store: &Store) {
        let view = store.view(self.store);
        self.owners.clear();
        for slot in view.rows() {
            if let Some(key) = view.key(slot) {
                *self.owners.entry(sliced_table(key)).or_default() += 1;
            }
        }
    }

    fn whole(&mut self, store: &Store, hour: Hour, first: bool) -> io::Result<BTreeSet<u32>> {
        let view = store.view(self.store);
        let held = store.log().tables.get(self.store).ok_or_else(|| invalid("the recorder holds no slice reads"))?;
        let column = self.hour;
        let read_now = |slot: u32| view.live().get(slot) && view.number(column, slot) == Some(i64::from(hour));
        let mut read: BTreeMap<u32, u32> = BTreeMap::new();
        if first {
            self.recount(store);
            for slot in view.rows() {
                if read_now(slot)
                    && let Some(key) = view.key(slot)
                {
                    *read.entry(sliced_table(key)).or_default() += 1;
                }
            }
        } else if held.present {
            for &(_, key) in &held.deleted {
                if let Some(count) = self.owners.get_mut(&sliced_table(key)) {
                    *count = count.saturating_sub(1);
                }
            }
            let mut slots: Vec<u32> = held.inserted.clone();
            for &slot in &held.inserted {
                if let Some(key) = view.key(slot).filter(|_| view.live().get(slot)) {
                    *self.owners.entry(sliced_table(key)).or_default() += 1;
                }
            }
            slots.extend_from_slice(held.written_col(column));
            slots.sort_unstable();
            slots.dedup();
            for slot in slots {
                if read_now(slot)
                    && let Some(key) = view.key(slot)
                {
                    *read.entry(sliced_table(key)).or_default() += 1;
                }
            }
        }
        Ok(read.into_iter().filter(|&(table, count)| count > 0 && self.owners.get(&table) == Some(&count)).map(|(table, _)| table).collect())
    }
}

impl Marks {
    pub(super) fn inline_tables(&self) -> [u32; 2] {
        [self.reads, self.timings]
    }

    pub fn declare(forms: &mut FormRegistry<'_>, run: &mut RunWriter, tables: &[Recorded]) -> Marks {
        let reads = run.declare(reads_spec(forms.form(hidden_log(READS))));
        let timings = run.declare(timings_spec(forms.form(hidden_log(TIMINGS))));
        let slices_id = TableId::from(replay_data::rows::TableId::SliceReads);
        let slices = tables.iter().find(|table| table.spec.table == slices_id).and_then(|table| {
            let names = replay_data::rows::TableId::SliceReads;
            let hour = (0..names.schema().len()).find(|&column| names.field_name(column) == Some("sample_hour"))?;
            Some(Slices { store: table.store, hour, owners: BTreeMap::new() })
        });
        let tables = tables
            .iter()
            .filter_map(|table| Some(Marked { store: table.store, key: reads_key(table.spec.table)?, refresh: table.spec.refresh }))
            .collect();
        Marks { reads, timings, tables, slices, pending: None }
    }

    pub fn recount(&mut self, store: &Store) {
        if let Some(slices) = &mut self.slices {
            slices.recount(store);
        }
    }

    pub fn timed(&mut self, timings: HourTimings) {
        self.pending = Some(timings);
    }

    pub fn hour(&mut self, store: &Store, run: &mut RunWriter, hour: Hour) -> io::Result<()> {
        let whole = match &mut self.slices {
            Some(slices) => slices.whole(store, hour, hour == run.start().first)?,
            None => BTreeSet::new(),
        };
        let reads = run.log(self.reads).ok_or_else(|| invalid("the recorder's read marks are held as state"))?;
        for table in &self.tables {
            if table.refresh == Refresh::Sliced && whole.contains(&(table.store as u32)) {
                reads.born(table.key, &[Cell::number(1), Cell::number(1)]);
                continue;
            }
            let Some(read) = store.read_this_hour(table.store) else { continue };
            if read != scheduled(table.refresh, hour) {
                reads.born(table.key, &[Cell::number(i64::from(read)), Cell::number(0)]);
            }
        }
        if let Some(timings) = self.pending.take() {
            let log = run.log(self.timings).ok_or_else(|| invalid("the recorder's timings are held as state"))?;
            log.born(
                0,
                &[
                    Cell::number(i64::from(timings.flags)),
                    Cell::number(timings.callback_ns as i64),
                    Cell::number(timings.pool_bytes as i64),
                    Cell::number(timings.dropped_frames as i64),
                ],
            );
        }
        Ok(())
    }
}
