use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Facts, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Instance, Shape, handover};
use replay_data::rows::TableId;

pub static SUBJECTS: Descriptor = Descriptor {
    name: "diplomacy.subjects",
    version: 3,
    title: "Subject relations",
    shape: Shape::History,
    key: "The overlord's and the subject's holder slots as world.countries keys them (overlord << 32 | subject), resolved from the country ids Subjects holds through who holds each tag at the hour; a run lasts while the recording holds the pair as a relation that is not cancelled and not past its recorded end, and a relation recorded with a new start is a run of its own; a run's id holds the relation's recorded start hour in its low 32 bits and the subject's autonomy level in its high 32 bits, numbered as diplomacy.autonomy-tiers numbers it, so a changed level is a run of its own",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with Subjects or who holds each tag not complete, ends every run unseen and is a gap in the history; a run already held when the recording first sees it is marked held before; a relation whose overlord or subject no held slot holds at the hour has no run then; while Autonomy is not complete, or holds no readable level for the subject, the run's level is the not-recorded level, and a subject the complete Autonomy holds no row for has the no-level level",
};

const INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::Subjects, columns: &["start_hour", "end_hour", "cancel"], keyed: false },
    Input { table: TableId::Autonomy, columns: &["state"], keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &SUBJECTS, inputs: &INPUTS, kind: Kind::History, seed: Seed::HourBefore, open, stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Spans, dataset::form::Carry::Local, dataset::form::Served::Windows)) };

pub const UNREADABLE: &str = "When a subject relation began or ended was not recorded at this hour";

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(Subjects::new(Arc::clone(&facts.definitions)))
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

pub fn run_id(level: u32, start: i64) -> i64 {
    (i64::from(level) << 32) | i64::from(start as u32)
}

pub fn level(id: i64) -> u32 {
    (id >> 32) as u32
}

pub fn since(id: i64) -> i32 {
    id as u32 as i32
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
    definitions: Arc<Definitions>,
    out: HistoryOut,
    columns: [usize; 3],
    state: usize,
    holding: Holding,
    seen: u64,
    open: BTreeMap<u64, Relation>,
    ending: BTreeSet<(i64, u64)>,
    levels: Option<HashMap<u32, u32>>,
    placed: BTreeMap<u64, i64>,
}

impl Subjects {
    pub fn new(definitions: Arc<Definitions>) -> Self {
        let column = |name| fold::column(TableId::Subjects, name);
        Self {
            definitions,
            out: HistoryOut::new(),
            columns: [column("start_hour"), column("end_hour"), column("cancel")],
            state: fold::column(TableId::Autonomy, "state"),
            holding: Holding::default(),
            seen: u64::MAX,
            open: BTreeMap::new(),
            ending: BTreeSet::new(),
            levels: None,
            placed: BTreeMap::new(),
        }
    }

    fn level_of(&self, table: &In<'_>, row: u32) -> u32 {
        let token = table.text(self.state, row).and_then(|raw| std::str::from_utf8(raw).ok()).filter(|token| !token.trim().is_empty());
        token.map_or(crate::autonomy_tiers::UNREAD, |token| crate::autonomy_tiers::tier_part(&self.definitions, token))
    }

    fn update_levels(&mut self, table: &In<'_>) -> bool {
        if !table.complete() {
            return self.levels.take().is_some();
        }
        if table.whole || table.moved || self.levels.is_none() {
            let read: HashMap<u32, u32> = table.rows().into_iter().map(|(row, key)| (key as u32, self.level_of(table, row))).collect();
            let changed = self.levels.as_ref() != Some(&read);
            self.levels = Some(read);
            return changed;
        }
        if table.quiet() {
            return false;
        }
        let deleted: Vec<u32> = table.deleted().iter().map(|&(_, key)| key as u32).collect();
        let touched: Vec<(u32, u32)> = table.touched().into_iter().map(|(row, key)| (key as u32, self.level_of(table, row))).collect();
        let Some(levels) = self.levels.as_mut() else { return false };
        let mut changed = false;
        for id in deleted {
            changed |= levels.remove(&id).is_some();
        }
        for (id, part) in touched {
            changed |= levels.insert(id, part) != Some(part);
        }
        changed
    }

    fn level(&self, subject: u32) -> u32 {
        match &self.levels {
            None => crate::autonomy_tiers::UNREAD,
            Some(levels) => levels.get(&subject).copied().unwrap_or(crate::autonomy_tiers::NONE),
        }
    }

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
        let mut next: BTreeMap<u64, (u32, i64, i64)> = BTreeMap::new();
        for (&key, relation) in &self.open {
            let id = run_id(self.level(subject(key) as u32), relation.start);
            for from in self.slots(overlord(key)) {
                for to in self.slots(subject(key)) {
                    next.entry(pair(from, to)).or_insert((from, id, relation.start));
                }
            }
        }
        for &gone in self.placed.keys().filter(|key| !next.contains_key(key)) {
            self.out.absent(gone);
        }
        for (&key, &(lane, id, start)) in &next {
            let split = self.placed.get(&key).is_some_and(|&before| before != id);
            self.out.present(key, u64::from(lane), id, split || start == i64::from(hour));
        }
        self.placed = next.into_iter().map(|(key, (_, id, _))| (key, id)).collect();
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
        let levels_changed = self.update_levels(&at.input(3));
        let pairs = at.input(2);
        if !pairs.complete() {
            self.dark(Dark::Blind(Arc::from(pairs.refusal())));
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
        let mut changed = listing || levels_changed || self.holding.version() != self.seen;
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
        self.levels = None;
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
        self.placed = self.out.open().map(|(key, presence)| (key, presence.id)).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }
}
