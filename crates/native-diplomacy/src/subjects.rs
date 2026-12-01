use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Facts, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Instance, Shape};
use replay_data::rows::TableId;

pub static SUBJECTS: Descriptor = Descriptor {
    name: "diplomacy.subjects",
    version: 2,
    title: "Subject relations",
    shape: Shape::History,
    key: "The overlord's and the subject's own country ids, as Subjects holds them; a run lasts while the recording holds the pair as a relation that is not cancelled and not past its recorded end, and a relation recorded with a new start is a run of its own",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with Subjects not complete, ends every run unseen and is a gap in the history; a run already held when the recording first sees it is marked held before",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &SUBJECTS,
    inputs: &[Input { table: TableId::Subjects, columns: &["start_hour", "end_hour", "cancel"], keyed: false }],
    kind: Kind::History,
    seed: Seed::HourBefore,
    open,
};

pub const UNREADABLE: &str = "Subjects holds a relation whose start, end or cancellation is not recorded at this hour";

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(Subjects::default())
}

pub fn overlord(key: u64) -> u64 {
    key >> 32
}

pub fn subject(key: u64) -> u64 {
    key & u64::from(u32::MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Relation {
    start: i64,
    end: i64,
    cancel: i64,
}

impl Relation {
    fn ends(&self) -> Option<i64> {
        (self.end > self.start).then_some(self.end)
    }

    fn active(&self, hour: i32) -> bool {
        self.cancel == 0 && self.ends().is_none_or(|end| i64::from(hour) < end)
    }
}

pub struct Subjects {
    out: HistoryOut,
    columns: [usize; 3],
    open: BTreeMap<u64, Relation>,
    ending: BTreeSet<(i64, u64)>,
}

impl Default for Subjects {
    fn default() -> Self {
        let column = |name| fold::column(TableId::Subjects, name);
        Self { out: HistoryOut::new(), columns: [column("start_hour"), column("end_hour"), column("cancel")], open: BTreeMap::new(), ending: BTreeSet::new() }
    }
}

impl Subjects {
    fn relation(&self, pairs: &In<'_>, slot: u32) -> Option<Relation> {
        let [start, end, cancel] = self.columns.map(|column| pairs.number(column, slot));
        Some(Relation { start: start?, end: end?, cancel: cancel? })
    }

    fn close(&mut self, key: u64) {
        if let Some(held) = self.open.remove(&key) {
            if let Some(end) = held.ends() {
                self.ending.remove(&(end, key));
            }
            self.out.absent(key);
        }
    }

    fn hold(&mut self, key: u64, relation: Relation, hour: i32) {
        match self.open.get(&key) {
            Some(held) if held.start == relation.start && relation.active(hour) => {
                if let Some(end) = held.ends() {
                    self.ending.remove(&(end, key));
                }
            }
            Some(_) => self.close(key),
            None => {}
        }
        if !relation.active(hour) {
            return;
        }
        if !self.open.contains_key(&key) {
            if relation.start == i64::from(hour) {
                self.out.began(key, overlord(key));
            } else {
                self.out.present(key, overlord(key));
            }
        }
        if let Some(end) = relation.ends() {
            self.ending.insert((end, key));
        }
        self.open.insert(key, relation);
    }

    fn dark(&mut self, dark: Dark) {
        self.open.clear();
        self.ending.clear();
        self.out.dark(dark);
    }
}

impl Stream for Subjects {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour, at.fresh);
        let pairs = at.input(0);
        if !pairs.complete() {
            self.dark(Dark::Blind(Arc::from(pairs.refusal(TableId::Subjects))));
            return;
        }
        let listing = self.out.lit() || pairs.whole;
        let rows = if listing { pairs.rows() } else { pairs.touched() };
        let mut read = Vec::with_capacity(rows.len());
        for (slot, key) in rows {
            let Some(relation) = self.relation(&pairs, slot) else {
                self.dark(Dark::Blind(Arc::from(UNREADABLE)));
                return;
            };
            read.push((key as u64, relation));
        }
        if listing {
            read.sort_unstable_by_key(|&(key, _)| key);
            let present: BTreeSet<u64> = read.iter().map(|&(key, _)| key).collect();
            let gone: Vec<u64> = self.open.keys().copied().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.close(key);
            }
        } else {
            for &(_, key) in pairs.deleted() {
                self.close(key as u64);
            }
        }
        for (key, relation) in read {
            self.hold(key, relation, at.hour);
        }
        while let Some(&(end, key)) = self.ending.first() {
            if end > i64::from(at.hour) {
                break;
            }
            self.close(key);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour, false);
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}
