use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use dataset::chart_read::{self, Read};
use dataset::level::{Held, RECORDED};
use dataset::stream::Record;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Scope {
    pub trailing: Option<u32>,
    pub px: u32,
    pub zoom: Option<(i32, i32)>,
    pub log: Option<LogAsk>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LogAsk {
    pub offset: u32,
    pub limit: u32,
    pub filter: Option<dataset::log::Filter>,
}

impl LogAsk {
    pub fn ask(&self) -> dataset::log_read::Ask {
        dataset::log_read::Ask { offset: u64::from(self.offset), limit: self.limit, filter: self.filter.clone() }
    }
}

#[derive(Clone, Debug)]
pub enum Base {
    Series(Box<Read>),
    History { from: i32 },
    Log(Box<dataset::log_read::Page>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gain {
    Series(chart_read::Gain),
    History { hour: i32, records: Vec<Record> },
    Log { hour: i32, entries: Vec<dataset::log::Entry> },
}

pub type Values = Arc<BTreeMap<u64, i64>>;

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
    values: Mutex<Vec<(i32, Values)>>,
}

impl Window {
    pub fn new(base: Base, first: i32, read: i32, gains: Vec<(i32, Gain)>) -> Arc<Window> {
        Arc::new(Window { base, first, read, log: RwLock::new(Log { through: read, gains }), values: Mutex::new(Vec::new()) })
    }

    pub fn shift(&self) -> u32 {
        match &self.base {
            Base::Series(read) => read.shift,
            Base::History { .. } | Base::Log(_) => 0,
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

    pub fn values_at(&self, hour: i32) -> Option<Values> {
        let Base::Series(read) = &self.base else { return None };
        let log = self.log.read().unwrap_or_else(PoisonError::into_inner);
        let hour = hour.min(log.through);
        let mut memo = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let (from, values) = match memo.iter().filter(|(at, _)| *at <= hour).max_by_key(|(at, _)| *at) {
            Some((at, values)) => (Some(*at), Arc::clone(values)),
            None => (None, Arc::new(read.entered.iter().filter_map(|(key, held)| ranked(*key, held)).collect())),
        };
        let start = from.map_or(0, |at| log.gains.partition_point(|(h, _)| *h <= at));
        let end = log.gains.partition_point(|(h, _)| *h <= hour);
        let values = advanced(values, log.gains[start..end.max(start)].iter());
        kept(&mut memo, hour, &values);
        Some(values)
    }

    pub fn values_after(&self, base: i32, gains: &[(i32, Gain)], hour: i32) -> Option<Values> {
        let mut memo = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let values = memo.iter().find(|(at, _)| *at == base).map(|(_, values)| Arc::clone(values))?;
        let values = advanced(values, gains.iter().filter(|(h, _)| *h > base && *h <= hour));
        kept(&mut memo, hour, &values);
        Some(values)
    }

    #[cfg(test)]
    pub(crate) fn idle(&self) -> bool {
        self.log.try_write().is_ok() && self.values.try_lock().is_ok()
    }

    pub fn memory(&self) -> usize {
        let log = self.log.read().unwrap_or_else(PoisonError::into_inner);
        let gain = |g: &Gain| match g {
            Gain::Series(chart_read::Gain::Hour { changes, .. }) => changes.capacity() * size_of::<(u64, dataset::level::Held)>(),
            Gain::Series(chart_read::Gain::Closed { .. }) => 0,
            Gain::History { records, .. } => records.capacity() * size_of::<Record>(),
            Gain::Log { entries, .. } => entries.capacity() * size_of::<dataset::log::Entry>(),
        };
        let base = match &self.base {
            Base::Series(read) => read.closed.iter().map(|b| b.len() * (size_of::<u64>() + size_of::<dataset::level::Bucket>()) + size_of::<std::collections::BTreeMap<u64, dataset::level::Bucket>>()).sum::<usize>() + read.entered.len() * (size_of::<u64>() + size_of::<dataset::level::Held>()),
            Base::History { .. } => 0,
            Base::Log(page) => page.rows.capacity() * size_of::<dataset::log_read::Row>(),
        };
        size_of::<Window>() + base + log.gains.capacity() * size_of::<(i32, Gain)>() + log.gains.iter().map(|(_, g)| gain(g)).sum::<usize>()
    }
}

const KEPT: usize = 4;

fn kept(memo: &mut Vec<(i32, Values)>, hour: i32, values: &Values) {
    memo.retain(|(at, _)| *at != hour);
    memo.push((hour, Arc::clone(values)));
    if memo.len() > KEPT {
        memo.remove(0);
    }
}

fn advanced<'g>(mut values: Values, gains: impl Iterator<Item = &'g (i32, Gain)>) -> Values {
    for (_, gain) in gains {
        let Gain::Series(chart_read::Gain::Hour { changes, .. }) = gain else { continue };
        if let Some((_, coverage)) = changes.iter().find(|(key, _)| *key == RECORDED) {
            let dark = matches!(coverage, Held::Dark(_));
            if dark != values.contains_key(&RECORDED) {
                let map = Arc::make_mut(&mut values);
                if dark {
                    map.insert(RECORDED, 0);
                } else {
                    map.remove(&RECORDED);
                }
            }
        }
        let dark = values.contains_key(&RECORDED);
        for (key, held) in changes.iter().filter(|(key, _)| *key != RECORDED) {
            match held {
                Held::Value(v) | Held::AtLeast(v, _) => {
                    Arc::make_mut(&mut values).insert(*key, *v);
                }
                Held::Dark(_) => {}
                Held::Absent if dark => {}
                Held::Missing(_) | Held::Absent => {
                    if values.contains_key(key) {
                        Arc::make_mut(&mut values).remove(key);
                    }
                }
            }
        }
    }
    values
}

fn ranked(key: u64, held: &Held) -> Option<(u64, i64)> {
    match (key, held) {
        (RECORDED, Held::Dark(_)) => Some((RECORDED, 0)),
        (RECORDED, _) => None,
        (_, Held::Value(v) | Held::AtLeast(v, _)) => Some((key, *v)),
        _ => None,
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
