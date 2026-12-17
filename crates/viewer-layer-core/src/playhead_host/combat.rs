use super::views;
use crate::layers::Settling;
use replay_data::{BranchId, Hour, rows::TableId};
use replay_frame::frame::DecodedFrame;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use viewer_runtime::{landed::Landed, reads::Reads};
use viewer_engagements::engagement_history::History;

const WHOLE: Duration = Duration::from_secs(120);

const LOOK: Duration = Duration::from_millis(2);

pub trait Asking: Clone + Send + 'static {
    type Key: Clone + PartialEq + std::fmt::Debug + Send + 'static;
    type Made: Send + 'static;
    fn key(&self) -> Self::Key;
    fn read(&self, branch: BranchId, hour: Hour, seek: u64, rows: Arc<DecodedFrame>, engaged: Option<Arc<History>>) -> Self::Made;
}

#[derive(Clone)]
pub enum NoCombat {}

impl Asking for NoCombat {
    type Key = std::convert::Infallible;
    type Made = std::convert::Infallible;

    fn key(&self) -> Self::Key {
        match *self {}
    }

    fn read(&self, _: BranchId, _: Hour, _: u64, _: Arc<DecodedFrame>, _: Option<Arc<History>>) -> Self::Made {
        match *self {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Joined {
    pub answered: bool,
    pub made: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Key<K> {
    generation: u64,
    branch: BranchId,
    hour: Hour,
    epoch: u64,
    covered: bool,
    read: K,
}

#[derive(Debug, PartialEq, Eq)]
enum RowsError {
    Passed(String),
    TimedOut(String),
}

struct Maker<A: Asking> {
    reads: Reads<Key<A::Key>, Result<A::Made, RowsError>>,
    rows: Arc<views::Reader>,
    declared: Vec<TableId>,
    last: Option<Key<A::Key>>,
    newest: Arc<AtomicU64>,
    took: Arc<AtomicU64>,
}

pub struct Combat<A: Asking> {
    asking: Option<A>,
    maker: Option<Maker<A>>,
    learned: Vec<TableId>,
    generation: u64,
    asked: Option<Key<A::Key>>,
    handed: Option<Key<A::Key>>,
    made: Option<Landed<A::Made>>,
    loading: Vec<String>,
}

impl<A: Asking> Default for Combat<A> {
    fn default() -> Self {
        Self { asking: None, maker: None, learned: Vec::new(), generation: 0, asked: None, handed: None, made: None, loading: Vec::new() }
    }
}

impl<A: Asking> Combat<A> {
    pub fn ask(&mut self, asking: Option<A>) {
        if asking.is_none() {
            (self.maker, self.asked, self.handed, self.made) = (None, None, None, None);
            self.loading.clear();
        }
        self.asking = asking;
    }

    pub fn reset(&mut self) {
        self.generation += 1;
        (self.asked, self.handed, self.made) = (None, None, None);
    }

    pub fn ask_step(&mut self, store: &views::Store, applied: Option<Hour>, branch: Option<BranchId>, epoch: u64, engaged: Option<Arc<History>>) -> bool {
        self.asked = None;
        let (Some(asking), Some(hour), Some(branch)) = (self.asking.clone(), applied, branch) else { return false };
        let covered = engaged.as_deref().is_some_and(|index| index.covers(branch, hour));
        let key = Key { generation: self.generation, branch, hour, epoch, covered, read: asking.key() };
        if self.handed.as_ref() == Some(&key) {
            return false;
        }
        self.loading.clear();
        let learned = &self.learned;
        let maker = self.maker.get_or_insert_with(|| Maker::open(store, learned));
        if maker.last.as_ref() != Some(&key) {
            maker.last = Some(key.clone());
            maker.newest.fetch_add(1, Ordering::AcqRel);
        }
        let (rows, newest, took) = (Arc::clone(&maker.rows), Arc::clone(&maker.newest), Arc::clone(&maker.took));
        let stamp = newest.load(Ordering::Acquire);
        maker.reads.ask(
            key.clone(),
            move || {
                let started = Instant::now();
                let made = rows_at(&rows, hour, epoch, &newest, stamp).map(|frame| asking.read(branch, hour, epoch, frame, engaged));
                took.store(started.elapsed().as_nanos() as u64, Ordering::Release);
                made
            },
            || {},
        );
        self.asked = Some(key);
        true
    }

    pub fn join(&mut self, settling: Settling, interval: Duration) -> Joined {
        let (Some(key), Some(maker)) = (self.asked.take(), self.maker.as_mut()) else { return Joined { answered: true, made: false } };
        if maker.rows.newest_seek().is_none_or(|(frame, _, epoch)| epoch != key.epoch || frame.hour < key.hour) {
            return Joined { answered: false, made: false };
        }
        let limit = if settling.waits() {
            WHOLE
        } else if Duration::from_nanos(maker.took.load(Ordering::Acquire)) <= interval {
            interval
        } else {
            Duration::ZERO
        };
        maker.reads.wait(|done| *done == key, limit);
        let missed = maker.reads.take_missed();
        let answered = missed.is_empty();
        if !answered {
            self.loading.push(format!("{missed:?}"));
            self.learned.extend(missed);
            self.learned.sort_unstable_by_key(|table| table.index());
            self.learned.dedup();
            maker.declare(&self.learned);
        }
        let mut made = false;
        match maker.reads.take(|done| *done == key).map(|(_, read)| read.transpose()) {
            Some(Ok(read)) => {
                (self.made, self.handed) = (Some(read), Some(key));
                made = true;
            }
            Some(Err(RowsError::Passed(why))) => {
                self.loading.push(why);
                self.handed = Some(key);
            }
            Some(Err(RowsError::TimedOut(why))) => self.loading.push(why),
            None if answered => self.loading.push(format!("its read of hour {}", key.hour)),
            None => {}
        }
        Joined { answered, made }
    }

    pub fn take(&mut self) -> Option<Landed<A::Made>> {
        self.made.take()
    }

    pub fn loading(&self) -> &[String] {
        &self.loading
    }

    pub fn open(&self) -> bool {
        self.asking.is_some()
    }

    pub fn learned(&self) -> usize {
        self.learned.len()
    }
}

impl<A: Asking> Maker<A> {
    fn open(store: &views::Store, learned: &[TableId]) -> Self {
        let declared = Self::tables(learned);
        let rows = Arc::new(store.reader("combat window", &declared.iter().copied().map(views::Need::every).collect::<Vec<_>>()));
        rows.set_lagging(true);
        Self { reads: Reads::new("combat window reads"), rows, declared, last: None, newest: Arc::default(), took: Arc::default() }
    }

    fn tables(learned: &[TableId]) -> Vec<TableId> {
        let mut tables: Vec<TableId> = viewer_foundation::perspective::VISION_TABLES.iter().chain(learned).copied().collect();
        tables.sort_unstable_by_key(|table| table.index());
        tables.dedup();
        tables
    }

    fn declare(&mut self, learned: &[TableId]) {
        let tables = Self::tables(learned);
        if tables != self.declared {
            self.rows.declare_only(&tables);
            self.declared = tables;
        }
    }
}

impl<A: Asking> Drop for Maker<A> {
    fn drop(&mut self) {
        self.newest.fetch_add(1, Ordering::AcqRel);
    }
}

fn rows_at(rows: &views::Reader, hour: Hour, epoch: u64, newest: &AtomicU64, stamp: u64) -> Result<Arc<DecodedFrame>, RowsError> {
    rows_at_within(rows, hour, epoch, newest, stamp, WHOLE)
}

fn rows_at_within(rows: &views::Reader, hour: Hour, epoch: u64, newest: &AtomicU64, stamp: u64, limit: Duration) -> Result<Arc<DecodedFrame>, RowsError> {
    let until = Instant::now() + limit;
    loop {
        let seen = rows.published();
        if let Some((frame, _, seek)) = rows.newest_seek()
            && seek == epoch
        {
            if frame.hour == hour {
                return Ok(frame);
            }
            if frame.hour > hour {
                return Err(RowsError::Passed(format!("its rows of hour {hour}, which the side's steps have passed")));
            }
        }
        if newest.load(Ordering::Acquire) != stamp {
            return Err(RowsError::TimedOut(format!("its rows of hour {hour}, passed over for a newer hour")));
        }
        if Instant::now() >= until {
            return Err(RowsError::TimedOut(format!("its rows of hour {hour}, which did not come (waiting for {:?})", rows.arriving())));
        }
        rows.wait_newer(seen, LOOK);
    }
}
