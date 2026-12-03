use std::io;

use recording_format::marks::{READS, TIMINGS, hidden_log, reads_key, reads_spec, scheduled, timings_spec};
use recording_format::{Cell, FormRegistry, Hour, Key, Refresh, RunWriter};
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
pub struct Marks {
    reads: u32,
    timings: u32,
    tables: Vec<Marked>,
    pending: Option<HourTimings>,
}

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

impl Marks {
    pub fn declare(forms: &mut FormRegistry<'_>, run: &mut RunWriter, tables: &[Recorded]) -> Marks {
        let reads = run.declare(reads_spec(forms.form(hidden_log(READS))));
        let timings = run.declare(timings_spec(forms.form(hidden_log(TIMINGS))));
        let tables = tables
            .iter()
            .filter_map(|table| Some(Marked { store: table.store, key: reads_key(table.spec.table)?, refresh: table.spec.refresh }))
            .collect();
        Marks { reads, timings, tables, pending: None }
    }

    pub fn timed(&mut self, timings: HourTimings) {
        self.pending = Some(timings);
    }

    pub fn hour(&mut self, store: &Store, run: &mut RunWriter, hour: Hour) -> io::Result<()> {
        let reads = run.log(self.reads).ok_or_else(|| invalid("the recorder's read marks are held as state"))?;
        for table in &self.tables {
            let Some(read) = store.read_this_hour(table.store) else { continue };
            if read != scheduled(table.refresh, hour) {
                reads.born(table.key, &[Cell::number(i64::from(read))]);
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
