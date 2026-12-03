use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dataset::chart_read::{self, Read};
use dataset::level::{Held, RECORDED};
use dataset::stream::Record;

use crate::series::Kept;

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

type Gains = Arc<Vec<(i32, Gain)>>;

#[derive(Debug)]
struct Log {
    through: i32,
    gains: Gains,
    later: Vec<(i32, Gain)>,
}

impl Log {
    fn settle(&mut self, through: i32) {
        let Some(&(next, _)) = self.later.first() else { return };
        if next <= through || Arc::get_mut(&mut self.gains).is_some() {
            Arc::make_mut(&mut self.gains).append(&mut self.later);
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Opened {
    through: Option<i32>,
    entered: Vec<u64>,
    keys: BTreeMap<u64, Vec<(i32, Held)>>,
    recorded: Vec<(i32, Held)>,
}

impl Opened {
    pub(crate) fn of(read: &Read, gains: &[(i32, Gain)]) -> Opened {
        let mut opened = Opened::default();
        opened.enter(read);
        opened.fold(gains);
        opened
    }

    fn enter(&mut self, read: &Read) -> u64 {
        self.entered = read.entered.keys().copied().filter(|key| *key != RECORDED).collect();
        read.entered.len() as u64
    }

    fn fold(&mut self, gains: &[(i32, Gain)]) -> u64 {
        let mut rows = 0;
        for (_, gain) in gains {
            let Gain::Series(chart_read::Gain::Hour { hour, changes }) = gain else { continue };
            rows += changes.len() as u64;
            if let Some((_, held)) = changes.iter().find(|(key, _)| *key == RECORDED) {
                self.recorded.push((*hour, held.clone()));
            }
            for (key, held) in changes.iter().filter(|(key, _)| *key != RECORDED) {
                self.keys.entry(*key).or_default().push((*hour, held.clone()));
            }
        }
        rows
    }

    pub(crate) fn entered(&self) -> &[u64] {
        &self.entered
    }

    pub(crate) fn changed(&self, hour: i32) -> impl Iterator<Item = u64> + '_ {
        self.keys.iter().filter(move |(_, changes)| changes.first().is_some_and(|(at, _)| *at <= hour)).map(|(key, _)| *key)
    }

    pub(crate) fn changes(&self, key: u64, hour: i32) -> &[(i32, Held)] {
        self.keys.get(&key).map_or(&[][..], |changes| &changes[..changes.partition_point(|(at, _)| *at <= hour)])
    }

    pub(crate) fn recorded(&self, hour: i32) -> &[(i32, Held)] {
        &self.recorded[..self.recorded.partition_point(|(at, _)| *at <= hour)]
    }
}

#[derive(Debug)]
pub struct Window {
    pub base: Base,
    pub first: i32,
    pub read: i32,
    log: Mutex<Log>,
    values: Mutex<Vec<(i32, Values)>>,
    kept: Option<Arc<Kept>>,
    opened: Mutex<Opened>,
}

impl Window {
    pub fn new(base: Base, first: i32, read: i32, gains: Vec<(i32, Gain)>) -> Arc<Window> {
        Arc::new(Window::made(base, first, read, gains, None))
    }

    pub fn keeping(base: Base, first: i32, read: i32, gains: Vec<(i32, Gain)>, kept: Arc<Kept>) -> Arc<Window> {
        Arc::new(Window::made(base, first, read, gains, Some(kept)))
    }

    fn made(base: Base, first: i32, read: i32, gains: Vec<(i32, Gain)>, kept: Option<Arc<Kept>>) -> Window {
        Window { base, first, read, log: Mutex::new(Log { through: read, gains: Arc::new(gains), later: Vec::new() }), values: Mutex::new(Vec::new()), kept, opened: Mutex::new(Opened::default()) }
    }

    pub fn kept(&self) -> Option<&Arc<Kept>> {
        self.kept.as_ref()
    }

    pub(crate) fn opened<R>(&self, read: &Read, hour: i32, f: impl FnOnce(&Opened) -> R) -> R {
        let mut opened = self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        let (through, gains) = self.snapshot(hour);
        let mut rows = 0;
        if opened.through.is_none() {
            rows += opened.enter(read);
        }
        let (after, reach) = (opened.through, hour.min(through));
        if after.is_none_or(|at| at < reach) {
            rows += opened.fold(between(&gains, after, reach));
            opened.through = Some(reach);
        }
        if let Some(kept) = &self.kept {
            kept.count(rows);
        }
        f(&*opened)
    }

    pub fn shift(&self) -> u32 {
        match &self.base {
            Base::Series(read) => read.shift,
            Base::History { .. } | Base::Log(_) => 0,
        }
    }

    fn log(&self) -> MutexGuard<'_, Log> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot(&self, through: i32) -> (i32, Gains) {
        let mut log = self.log();
        log.settle(through);
        (log.through, Arc::clone(&log.gains))
    }

    pub fn through(&self) -> i32 {
        self.log().through
    }

    pub fn extend(&self, through: i32, gains: Vec<(i32, Gain)>) -> bool {
        let mut log = self.log();
        if through <= log.through || gains.iter().any(|(hour, _)| *hour <= log.through || *hour > through) {
            return false;
        }
        log.later.extend(gains);
        log.through = through;
        log.settle(i32::MIN);
        true
    }

    pub fn gains<R>(&self, after: Option<i32>, through: i32, f: impl FnOnce(&[(i32, Gain)]) -> R) -> R {
        let (_, gains) = self.snapshot(through);
        f(between(&gains, after, through))
    }

    pub fn values_at(&self, hour: i32) -> Option<Values> {
        let Base::Series(read) = &self.base else { return None };
        let (through, gains) = self.snapshot(hour);
        let hour = hour.min(through);
        let mut memo = self.values.lock().unwrap_or_else(PoisonError::into_inner);
        let (from, values) = match memo.iter().filter(|(at, _)| *at <= hour).max_by_key(|(at, _)| *at) {
            Some((at, values)) => (Some(*at), Arc::clone(values)),
            None => (None, Arc::new(read.entered.iter().filter_map(|(key, held)| ranked(*key, held)).collect())),
        };
        let values = advanced(values, between(&gains, from, hour).iter());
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
        self.log.try_lock().is_ok() && self.values.try_lock().is_ok()
    }

    pub fn memory(&self) -> usize {
        let log = self.log();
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
        let held = (log.gains.capacity() + log.later.capacity()) * size_of::<(i32, Gain)>();
        size_of::<Window>() + base + held + log.gains.iter().chain(&log.later).map(|(_, g)| gain(g)).sum::<usize>()
    }
}

const KEPT: usize = 4;

fn between(gains: &[(i32, Gain)], after: Option<i32>, through: i32) -> &[(i32, Gain)] {
    let from = after.map_or(0, |after| gains.partition_point(|(hour, _)| *hour <= after));
    let to = gains.partition_point(|(hour, _)| *hour <= through);
    &gains[from..to.max(from)]
}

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
