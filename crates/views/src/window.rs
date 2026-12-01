use std::sync::{Arc, PoisonError, RwLock};

use dataset::chart_read::{self, Read};
use dataset::stream::Record;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scope {
    pub trailing: Option<u32>,
    pub px: u32,
    pub zoom: Option<(i32, i32)>,
}

#[derive(Clone, Debug)]
pub enum Base {
    Series(Box<Read>),
    History { from: i32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gain {
    Series(chart_read::Gain),
    History { hour: i32, records: Vec<Record> },
}

#[derive(Debug, Default)]
struct Log {
    through: i32,
    gains: Vec<(i32, Gain)>,
}

#[derive(Debug)]
pub struct Window {
    pub base: Base,
    pub first: i32,
    pub read: i32,
    log: RwLock<Log>,
}

impl Window {
    pub fn new(base: Base, first: i32, read: i32, gains: Vec<(i32, Gain)>) -> Arc<Window> {
        Arc::new(Window { base, first, read, log: RwLock::new(Log { through: read, gains }) })
    }

    pub fn shift(&self) -> u32 {
        match &self.base {
            Base::Series(read) => read.shift,
            Base::History { .. } => 0,
        }
    }

    pub fn through(&self) -> i32 {
        self.log.read().unwrap_or_else(PoisonError::into_inner).through
    }

    pub fn extend(&self, through: i32, gains: Vec<(i32, Gain)>) -> bool {
        let mut log = self.log.write().unwrap_or_else(PoisonError::into_inner);
        if through <= log.through || gains.iter().any(|(hour, _)| *hour <= log.through || *hour > through) {
            return false;
        }
        log.gains.extend(gains);
        log.through = through;
        true
    }

    pub fn gains<R>(&self, after: Option<i32>, through: i32, f: impl FnOnce(&[(i32, Gain)]) -> R) -> R {
        let log = self.log.read().unwrap_or_else(PoisonError::into_inner);
        let from = after.map_or(0, |after| log.gains.partition_point(|(hour, _)| *hour <= after));
        let to = log.gains.partition_point(|(hour, _)| *hour <= through);
        f(&log.gains[from..to.max(from)])
    }

    pub fn memory(&self) -> usize {
        let log = self.log.read().unwrap_or_else(PoisonError::into_inner);
        let gain = |g: &Gain| match g {
            Gain::Series(chart_read::Gain::Hour { changes, .. }) => changes.capacity() * size_of::<(u64, dataset::level::Held)>(),
            Gain::Series(chart_read::Gain::Closed { .. }) => 0,
            Gain::History { records, .. } => records.capacity() * size_of::<Record>(),
        };
        let base = match &self.base {
            Base::Series(read) => read.closed.iter().map(|b| b.len() * (size_of::<u64>() + size_of::<dataset::level::Bucket>()) + size_of::<std::collections::BTreeMap<u64, dataset::level::Bucket>>()).sum::<usize>() + read.entered.len() * (size_of::<u64>() + size_of::<dataset::level::Held>()),
            Base::History { .. } => 0,
        };
        size_of::<Window>() + base + log.gains.capacity() * size_of::<(i32, Gain)>() + log.gains.iter().map(|(_, g)| gain(g)).sum::<usize>()
    }
}

#[derive(Clone, Debug)]
pub struct Slice {
    pub window: Arc<Window>,
    pub through: i32,
}

impl Slice {
    pub fn same(&self, other: &Slice) -> bool {
        Arc::ptr_eq(&self.window, &other.window) && self.through == other.through
    }

    pub fn follows(&self, earlier: &Slice) -> bool {
        Arc::ptr_eq(&self.window, &earlier.window) && earlier.through <= self.through
    }

    pub fn gains<R>(&self, after: i32, f: impl FnOnce(&[(i32, Gain)]) -> R) -> R {
        self.window.gains(Some(after), self.through, f)
    }
}
