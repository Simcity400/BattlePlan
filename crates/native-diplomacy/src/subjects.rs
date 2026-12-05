use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Facts, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Instance, Shape, handover};
use replay_data::rows::TableId;

pub static SUBJECTS: Descriptor = Descriptor {
    name: "diplomacy.subjects",
    version: 7,
    title: "Subject relations",
    shape: Shape::History,
    key: "The overlord's and the subject's holder slots as world.countries keys them (overlord << 32 | subject), resolved from the country ids Subjects holds through who holds each tag at the hour; a run lasts while the recording holds the pair as a relation that is not cancelled and not past its recorded end, and a relation recorded with a new start is a run of its own",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with Subjects or who holds each tag not complete, ends every run unseen and is a gap in the history; a run already held when the recording first sees it is marked held before; a relation whose overlord or subject no held slot holds at the hour has no run then",
};

const INPUTS: [Input; 3] = [HOLDER_TABLES[0], HOLDER_TABLES[1], Input { table: TableId::Subjects, columns: &["start_hour", "end_hour", "cancel"], keyed: false }];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &SUBJECTS, inputs: &INPUTS, kind: Kind::History, seed: Seed::HourBefore, open };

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

fn pair(overlord: u32, subject: u32) -> u64 {
    (u64::from(overlord) << 32) | u64::from(subject)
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
    holding: Holding,
    seen: u64,
    open: BTreeMap<u64, Relation>,
    ending: BTreeSet<(i64, u64)>,
    placed: BTreeSet<u64>,
}

impl Default for Subjects {
    fn default() -> Self {
        let column = |name| fold::column(TableId::Subjects, name);
        Self {
            out: HistoryOut::new(),
            columns: [column("start_hour"), column("end_hour"), column("cancel")],
            holding: Holding::default(),
            seen: u64::MAX,
            open: BTreeMap::new(),
            ending: BTreeSet::new(),
            placed: BTreeSet::new(),
        }
    }
}

impl Subjects {
    fn relation(&self, pairs: &In<'_>, slot: u32) -> Option<Relation> {
        let [start, end, cancel] = self.columns.map(|column| pairs.number(column, slot));
        Some(Relation { start: start?, end: end?, cancel: cancel? })
    }

    fn close(&mut self, key: u64) -> bool {
        let Some(held) = self.open.remove(&key) else {
            return false;
        };
        if let Some(end) = held.ends() {
            self.ending.remove(&(end, key));
        }
        true
    }

    fn hold(&mut self, key: u64, relation: Relation, hour: i32) -> bool {
        if !relation.active(hour) {
            return self.close(key);
        }
        let before = self.open.insert(key, relation);
        if let Some(end) = before.and_then(|held| held.ends()) {
            self.ending.remove(&(end, key));
        }
        if let Some(end) = relation.ends() {
            self.ending.insert((end, key));
        }
        before != Some(relation)
    }

    fn slots(&self, id: u64) -> impl Iterator<Item = u32> + '_ {
        let id = u32::try_from(id).unwrap_or(u32::MAX);
        self.holding.slots_of_id(id).filter(|&slot| self.holding.held(slot))
    }

    fn place(&mut self, hour: i32) {
        let mut next: BTreeMap<u64, (u32, i64)> = BTreeMap::new();
        for (&key, relation) in &self.open {
            for from in self.slots(overlord(key)) {
                for to in self.slots(subject(key)) {
                    next.entry(pair(from, to)).or_insert((from, relation.start));
                }
            }
        }
        for &gone in self.placed.iter().filter(|key| !next.contains_key(key)) {
            self.out.absent(gone);
        }
        for (&key, &(lane, start)) in &next {
            self.out.present(key, u64::from(lane), start, start == i64::from(hour));
        }
        self.placed = next.into_keys().collect();
    }

    fn dark(&mut self, dark: Dark) {
        self.open.clear();
        self.ending.clear();
        self.placed.clear();
        self.out.dark(dark);
    }
}

impl Stream for Subjects {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let pairs = at.input(2);
        if !pairs.complete() {
            self.dark(Dark::Blind(Arc::from(pairs.refusal(TableId::Subjects))));
            return;
        }
        if let Some(why) = self.holding.refused() {
            let why: Arc<str> = Arc::from(why);
            self.dark(Dark::Blind(why));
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
        let mut changed = listing || self.holding.version() != self.seen;
        self.seen = self.holding.version();
        if listing {
            let present: BTreeSet<u64> = read.iter().map(|&(key, _)| key).collect();
            let gone: Vec<u64> = self.open.keys().copied().filter(|key| !present.contains(key)).collect();
            for key in gone {
                self.close(key);
            }
        } else {
            for &(_, key) in pairs.deleted() {
                changed |= self.close(key as u64);
            }
        }
        for (key, relation) in read {
            changed |= self.hold(key, relation, at.hour);
        }
        while let Some(&(end, key)) = self.ending.first() {
            if end > i64::from(at.hour) {
                break;
            }
            changed |= self.close(key);
        }
        if changed {
            self.place(at.hour);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.seen = u64::MAX;
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::HISTORY])?;
        self.out.import(handover::HISTORY, records)?;
        self.placed = self.out.open().map(|(key, _)| key).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }
}
