use crate::changes::Changes;
use replay_data::Hour;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_DELIVERY_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct Step {
    pub(crate) delivery_id: u64,
    pub(crate) epoch: u64,
    pub(crate) seq: u64,
    pub(crate) restep: u64,
    pub(crate) first: Hour,
    pub(crate) last: Hour,
    pub(crate) piece: Option<usize>,
    pub(crate) reset: bool,
    pub(crate) tables: Vec<Changes>,
    pub(crate) hours: Vec<Changes>,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            delivery_id: Self::next_delivery_id(),
            epoch: 0,
            seq: 0,
            restep: 0,
            first: 0,
            last: 0,
            piece: None,
            reset: false,
            tables: Vec::new(),
            hours: Vec::new(),
        }
    }
}

impl Step {
    fn next_delivery_id() -> u64 {
        NEXT_DELIVERY_ID.fetch_add(1, Ordering::Relaxed)
    }

    pub fn delivery_id(&self) -> u64 {
        self.delivery_id
    }

    pub fn made(epoch: u64, first: Hour, last: Hour, tables: Vec<Changes>, hours: Vec<Changes>) -> Self {
        Self { epoch, first, last, piece: Some(0), tables, hours, ..Self::default() }
    }

    pub fn reset_at(epoch: u64, hour: Hour) -> Self {
        Self { epoch, first: hour, last: hour, piece: Some(0), reset: true, ..Self::default() }
    }

    pub fn first(&self) -> Hour {
        self.first
    }

    pub fn last(&self) -> Hour {
        self.last
    }

    pub fn piece(&self) -> Option<usize> {
        self.piece
    }

    pub fn gap(&self) -> bool {
        self.piece.is_none()
    }

    pub fn reset(&self) -> bool {
        self.reset
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn restep(&self) -> u64 {
        self.restep
    }

    pub fn tables(&self) -> &[Changes] {
        &self.tables
    }

    pub fn table(&self, table: usize) -> Option<&Changes> {
        self.tables.binary_search_by_key(&table, Changes::table).ok().map(|at| &self.tables[at])
    }

    pub fn hours_of(&self, table: usize) -> &[Changes] {
        let from = self.hours.partition_point(|changes| changes.table() < table);
        let to = from + self.hours[from..].partition_point(|changes| changes.table() == table);
        &self.hours[from..to]
    }

    pub fn payload(&self) -> usize {
        self.tables.iter().chain(&self.hours).map(Changes::payload).sum()
    }

}

#[derive(Clone, Copy, Debug, Default)]
pub struct Seeking {
    pub ns: u64,
    pub tables: u32,
    pub restore_ns: u64,
    pub restore_most_ns: u64,
    pub replay_ns: u64,
    pub replay_most_ns: u64,
    pub fetch_ns: u64,
    pub rebuild_ns: u64,
    pub rebuild_most_ns: u64,
    pub states: u32,
    pub state_bytes: u64,
    pub table_most_ns: u64,
    pub waited_ns: u64,
    pub ahead_ns: u64,
    pub threads: u32,
}
