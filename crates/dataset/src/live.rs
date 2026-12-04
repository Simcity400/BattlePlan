use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::sync::Arc;

use replay_columnar::manifest::Status;
use replay_columnar::summary::{Shape as Summarized, Source};
use replay_data::rows::TableId;
use replay_recording::cells::TableReader;
use replay_recording::columnar_frames::Recording;

use crate::country_series::{CountrySeries, Key};
use crate::fold::{HOLDER_TABLES, Holders, Input, column};
use crate::level::{Held, Population};
use crate::stream::{Decoder, Kind, Stream, StreamDataset};
use crate::{Dataset, Facts, Fold, Hour, Instance, Registration, Seed, Shape, State};

pub type Reason = Arc<str>;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Revision {
    pub number: u64,
    pub length: u64,
    pub root: [u8; 16],
}

impl From<replay_columnar::container::Revision> for Revision {
    fn from(revision: replay_columnar::container::Revision) -> Self {
        Self { number: revision.number, length: revision.length, root: revision.root }
    }
}

impl Revision {
    pub fn identity(self) -> Vec<u8> {
        crate::revision_identity(self)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct LineId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct At {
    pub revision: Revision,
    pub line: LineId,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub first: i32,
    pub last: i32,
    pub reason: Reason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frontier {
    pub through: i32,
    pub live: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Recorded { run: u32, ordinal: u32 },
    Gap(Gap),
    Outside { first: i32, last: i32 },
    Beyond { through: i32 },
}

#[derive(Clone, Debug, Default)]
pub struct Generation(Arc<std::sync::atomic::AtomicU64>);

impl Generation {
    pub fn new(value: u64) -> Self {
        Self(Arc::new(std::sync::atomic::AtomicU64::new(value)))
    }

    pub fn load(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn move_to(&self, value: u64) {
        self.0.store(value, std::sync::atomic::Ordering::Release);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Complete,
    Truncated { missing: u32 },
    Unavailable(Reason),
    NotRecorded(Reason),
    Withheld(Reason),
}

impl Standing {
    fn rank(&self) -> u8 {
        match self {
            Standing::Complete => 0,
            Standing::Truncated { .. } => 1,
            Standing::NotRecorded(_) => 2,
            Standing::Unavailable(_) => 3,
            Standing::Withheld(_) => 4,
        }
    }

    fn of(reader: &TableReader) -> Self {
        let title = || format!("{:?}", reader.table());
        match reader.status() {
            Status::Complete => Standing::Complete,
            Status::Truncated { missing } => Standing::Truncated { missing: u32::try_from(missing).unwrap_or(u32::MAX) },
            Status::NotRecorded => Standing::NotRecorded(Arc::from(format!("{} is not recorded at this hour", title()))),
            Status::Unavailable { .. } => Standing::Unavailable(Arc::from(reader.reason().filter(|r| !r.is_empty()).map_or_else(|| format!("{} is not available at this hour", title()), |r| format!("{}: {r}", title())))),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Read {
    pub state: Arc<State>,
    pub standing: Standing,
}

pub fn line_of(branch: u64, tip: u32, stretches: &[(u32, i32, i32)]) -> LineId {
    let grown = stretches.iter().rev().take_while(|&&(run, ..)| run == tip).count();
    let (cut, open) = stretches.split_at(stretches.len() - grown);
    let mut hash = blake3::Hasher::new();
    hash.update(&branch.to_le_bytes());
    hash.update(&u64::try_from(cut.len()).unwrap_or(u64::MAX).to_le_bytes());
    for &(run, first, last) in cut {
        hash.update(&run.to_le_bytes());
        hash.update(&first.to_le_bytes());
        hash.update(&last.to_le_bytes());
    }
    if let Some(&(run, first, _)) = open.first() {
        hash.update(&run.to_le_bytes());
        hash.update(&first.to_le_bytes());
    }
    let digest = hash.finalize();
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest.as_bytes()[..8]);
    LineId(u64::from_le_bytes(bytes))
}

pub trait Recorded: Send + Sync {
    fn recording(&self) -> &Recording;

    fn branch(&self) -> u64;

    fn stretches(&self) -> &[(u32, i32, i32)];

    fn span(&self) -> timeline::Span;

    fn facts(&self) -> &Facts;

    fn scoped(&self, work: &mut dyn FnMut());

    fn revision(&self) -> Revision {
        self.recording().revision().into()
    }

    fn line(&self) -> LineId {
        let stretches = self.stretches();
        line_of(self.branch(), stretches.last().map_or(u32::MAX, |&(run, ..)| run), stretches)
    }

    fn at(&self, hour: i32) -> At {
        At { revision: self.revision(), line: self.line(), hour }
    }

    fn frontier(&self) -> Frontier {
        Frontier { through: self.span().last(), live: false }
    }

    fn place(&self, hour: i32) -> Place {
        let span = self.span();
        if !span.contains(hour) {
            return Place::Outside { first: span.first(), last: span.last() };
        }
        let stretches = self.stretches();
        let at = stretches.partition_point(|&(_, _, last)| last < hour);
        match stretches.get(at) {
            Some(&(run, first, _)) if first <= hour => {
                let opened = self.recording().run(run).map_or(first, |held| held.first_hour);
                Place::Recorded { run, ordinal: u32::try_from(i64::from(hour) - i64::from(opened)).unwrap_or(u32::MAX) }
            }
            next => {
                let first = at.checked_sub(1).and_then(|before| stretches.get(before)).map_or(span.first(), |&(_, _, last)| last + 1);
                let last = next.map_or(span.last(), |&(_, first, _)| first - 1);
                Place::Gap(Gap { first, last, reason: Arc::from(GAP) })
            }
        }
    }
}

pub const GAP: &str = "No session of this branch was recorded at this hour";
const HOURS_KEPT: usize = 4;

pub fn serves(registration: Registration) -> Option<&'static Dataset> {
    match registration {
        Registration::Chain(dataset) if dataset.seed == Seed::HourBefore && dataset.descriptor.shape == Shape::Table => Some(dataset),
        Registration::Chain(_) | Registration::Stream(_) => None,
    }
}

pub fn whole(registration: Registration) -> bool {
    serves(registration).is_some_and(|dataset| !dataset.series)
}

static SUMMARIES: std::sync::LazyLock<Option<Vec<(usize, Summarized)>>> = std::sync::LazyLock::new(|| replay_recording::summaries::registry().ok());

pub fn summarized(table: TableId, column: usize) -> bool {
    SUMMARIES.as_ref().is_some_and(|registry| {
        registry.iter().any(|(held, shape)| *held == table.index() && matches!(shape, Summarized::Values(columns) if columns.iter().any(|summary| matches!(summary.source, Source::Cell(at) if at == column))))
    })
}

pub fn charted(registration: Registration, series: Option<CountrySeries>) -> Option<(&'static StreamDataset, CountrySeries)> {
    let (Registration::Stream(dataset), Some(series)) = (registration, series) else { return None };
    let (table, value) = series.source();
    let declared = std::ptr::eq(series.descriptor, dataset.descriptor) && dataset.kind == Kind::Series && dataset.seed == Seed::HourBefore;
    let linear = matches!(series.parts, [part] if part.reasons.is_none() && part.scale().is_some());
    (declared && series.key == Key::Slot && linear && summarized(table, value)).then_some((dataset, series))
}

#[derive(Clone, Debug)]
pub struct Walked {
    pub first: BTreeMap<u64, Held>,
    pub hours: Vec<(i32, Vec<(u64, Held)>)>,
    pub state: BTreeMap<u64, Held>,
    pub standing: Standing,
}

fn kept(state: &BTreeMap<u64, Held>) -> BTreeMap<u64, Held> {
    state.iter().filter(|(_, held)| **held != Held::Absent).map(|(key, held)| (*key, held.clone())).collect()
}

struct Settling {
    decoder: Decoder,
    population: Population,
    bytes: Vec<u8>,
    seeded: bool,
}

impl Settling {
    fn hour(&mut self, name: &str, hour: i32, stream: &mut dyn Stream, walked: &mut Walked) -> io::Result<()> {
        self.bytes.clear();
        if self.seeded {
            stream.take(&mut self.bytes);
        } else {
            stream.seed(&mut self.bytes);
        }
        let records = self.decoder.hour(hour, &self.bytes).map_err(|error| io::Error::other(format!("{name} does not decode at hour {hour}: {error}")))?;
        let changes = self.population.hour(hour, &records);
        if !self.seeded {
            walked.first = kept(&self.population.state);
            self.seeded = true;
        }
        walked.hours.push((hour, changes));
        Ok(())
    }
}

pub fn walk(recording: &Recording, stretches: &[(u32, i32, i32)], facts: &Facts, dataset: &'static StreamDataset, instance: &Instance, from: i32, through: i32) -> io::Result<Walked> {
    let name = dataset.descriptor.name;
    let mut stream = (dataset.open)(instance, facts);
    let tables = tables_in(dataset.inputs.iter());
    let map: Vec<usize> = dataset.inputs.iter().map(|input| tables.iter().position(|(table, ..)| *table == input.table).unwrap_or(0)).collect();
    let fields: Vec<Vec<usize>> = dataset.inputs.iter().map(declared).collect();
    let mut settling = Settling { decoder: Decoder::default(), population: Population::default(), bytes: Vec::new(), seeded: false };
    let mut walked = Walked { first: BTreeMap::new(), hours: Vec::new(), state: BTreeMap::new(), standing: Standing::Complete };
    let mut hour = from;
    while hour <= through {
        let at = stretches.partition_point(|&(_, _, last)| last < hour);
        match stretches.get(at).copied().filter(|&(_, first, _)| first <= hour) {
            None => {
                let end = stretches.get(at).map_or(through, |&(_, first, _)| first.saturating_sub(1)).min(through);
                for gap in hour..=end {
                    stream.gap(gap, GAP);
                    settling.hour(name, gap, stream.as_mut(), &mut walked)?;
                }
                walked.standing = Standing::NotRecorded(Arc::from(GAP));
                hour = end.saturating_add(1);
            }
            Some((run, _, last)) => {
                let end = last.min(through);
                let mut readers = tables
                    .iter()
                    .map(|(table, columns, keyed)| {
                        let mut reader = TableReader::new(recording, run, *table, Some(columns))?;
                        if *keyed {
                            reader.index_keys();
                        }
                        Ok(reader)
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                let opened = recording.run(run).map_or(hour, |held| held.first_hour);
                let ordinal = u32::try_from(i64::from(hour) - i64::from(opened)).map_err(io::Error::other)?;
                for reader in &mut readers {
                    reader.seek(recording, ordinal)?;
                }
                let mut before: Vec<Option<Status>> = vec![None; readers.len()];
                for step in hour..=end {
                    if step > hour {
                        before = readers.iter().map(|reader| Some(reader.status())).collect();
                        for reader in &mut readers {
                            if !reader.step(recording)? {
                                return Err(io::Error::other(format!("{:?} ended before hour {step}", reader.table())));
                            }
                        }
                    }
                    let at = Hour::new(step, step == hour, &readers, &map, &before).projecting(&fields);
                    stream.hour(&at);
                    settling.hour(name, step, stream.as_mut(), &mut walked)?;
                }
                walked.standing = readers.iter().map(Standing::of).max_by_key(Standing::rank).unwrap_or(Standing::Complete);
                hour = end.saturating_add(1);
            }
        }
    }
    walked.state = kept(&settling.population.state);
    Ok(walked)
}

type Tables = Vec<(TableId, Vec<usize>, bool)>;

struct Folding {
    instance: Instance,
    fold: Box<dyn Fold>,
    map: Vec<usize>,
    fields: Vec<Vec<usize>>,
    lends: bool,
}

pub struct States {
    stretches: Vec<(u32, i32, i32)>,
    facts: Facts,
    readers: Option<(u32, Tables, Vec<TableReader>)>,
    answered: VecDeque<(i32, Vec<(Instance, Read)>)>,
    seeks: u64,
}

fn declared(input: &Input) -> Vec<usize> {
    let mut fields: Vec<usize> = input.columns.iter().map(|name| column(input.table, name)).collect();
    fields.sort_unstable();
    fields
}

fn lends(dataset: &Dataset) -> bool {
    HOLDER_TABLES.iter().all(|holder| dataset.inputs.iter().any(|input| input.table == holder.table && (input.keyed || !holder.keyed) && holder.columns.iter().all(|column| input.columns.contains(column))))
}

fn tables_of(datasets: &[&'static Dataset]) -> Tables {
    tables_in(datasets.iter().flat_map(|dataset| dataset.inputs))
}

fn tables_in<'a>(inputs: impl Iterator<Item = &'a Input>) -> Tables {
    let mut tables: Tables = Vec::new();
    for input in inputs {
        let columns = input.columns.iter().map(|name| column(input.table, name));
        match tables.iter_mut().find(|(table, ..)| *table == input.table) {
            Some((_, held, keyed)) => {
                held.extend(columns);
                *keyed |= input.keyed;
            }
            None => tables.push((input.table, columns.collect(), input.keyed)),
        }
    }
    for (_, columns, _) in &mut tables {
        columns.sort_unstable();
        columns.dedup();
    }
    tables
}

impl States {
    pub fn new(stretches: Vec<(u32, i32, i32)>, facts: Facts) -> Self {
        Self { stretches, facts, readers: None, answered: VecDeque::new(), seeks: 0 }
    }

    pub fn seeks(&self) -> u64 {
        self.seeks
    }

    pub fn at(&mut self, recording: &Recording, asked: &[(&'static Dataset, &Instance)], hour: i32) -> Vec<Result<Read, String>> {
        let mut out: Vec<Option<Result<Read, String>>> = asked.iter().map(|(_, instance)| self.answered(instance, hour).map(Ok)).collect();
        let unanswered: Vec<(&'static Dataset, &Instance)> = asked.iter().zip(&out).filter(|(_, held)| held.is_none()).map(|(&ask, _)| ask).collect();
        if unanswered.is_empty() {
            return out.into_iter().flatten().collect();
        }
        let fresh = match self.state_at(recording, &unanswered, hour) {
            Ok(states) => states,
            Err(_) if unanswered.len() > 1 => unanswered.iter().map(|&one| self.state_at(recording, &[one], hour).map_or_else(|why| Err(unread(hour, &why)), |mut states| states.remove(0))).collect(),
            Err(why) => vec![Err(unread(hour, &why))],
        };
        let kept: Vec<(Instance, Read)> = unanswered.iter().zip(&fresh).filter_map(|((_, instance), read)| Some(((*instance).clone(), read.as_ref().ok()?.clone()))).collect();
        self.keep(hour, kept);
        let mut fresh = fresh.into_iter();
        out.iter_mut().filter(|slot| slot.is_none()).for_each(|slot| *slot = fresh.next());
        out.into_iter().map(|state| state.unwrap_or_else(|| Err(format!("No answer was made at hour {hour}")))).collect()
    }

    fn answered(&self, instance: &Instance, hour: i32) -> Option<Read> {
        self.answered.iter().filter(|(at, _)| *at == hour).flat_map(|(_, held)| held).find(|(held, _)| held == instance).map(|(_, read)| read.clone())
    }

    fn keep(&mut self, hour: i32, states: Vec<(Instance, Read)>) {
        match self.answered.iter_mut().find(|(at, _)| *at == hour) {
            Some((_, held)) => held.extend(states),
            None => {
                self.answered.push_back((hour, states));
                if self.answered.len() > HOURS_KEPT {
                    self.answered.pop_front();
                }
            }
        }
    }

    fn state_at(&mut self, recording: &Recording, asked: &[(&'static Dataset, &Instance)], hour: i32) -> io::Result<Vec<Result<Read, String>>> {
        self.seeks += 1;
        let mut folds: Vec<Folding> = asked.iter().map(|&(dataset, instance)| Folding { instance: instance.clone(), fold: (dataset.open)(instance, &self.facts), map: Vec::new(), fields: dataset.inputs.iter().map(declared).collect(), lends: lends(dataset) }).collect();
        let at = self.stretches.partition_point(|&(_, _, last)| last < hour);
        let Some(&(run, first, _)) = self.stretches.get(at).filter(|&&(_, first, _)| first <= hour) else {
            return Ok(folds
                .into_iter()
                .map(|mut folding| {
                    folding.fold.gap_at(hour, GAP);
                    folding.fold.settle();
                    Ok(Read { state: folding.fold.state(), standing: Standing::NotRecorded(Arc::from(GAP)) })
                })
                .collect());
        };
        let datasets: Vec<&'static Dataset> = asked.iter().map(|(dataset, _)| *dataset).collect();
        let tables = tables_of(&datasets);
        for (folding, dataset) in folds.iter_mut().zip(&datasets) {
            folding.map = dataset.inputs.iter().map(|input| tables.iter().position(|(table, ..)| *table == input.table).unwrap_or(0)).collect();
        }
        let position = |table: TableId| tables.iter().position(|(t, ..)| *t == table);
        let holder_tables = position(TableId::TagHolders).zip(position(TableId::TagNames)).map(|(tags, names)| [tags, names]).filter(|_| folds.iter().any(|folding| folding.lends));
        let holder_fields: Vec<Vec<usize>> = HOLDER_TABLES.iter().map(declared).collect();
        let mut readers = match self.readers.take() {
            Some((held, held_tables, readers)) if held == run && held_tables == tables => readers,
            _ => tables
                .iter()
                .map(|(table, columns, keyed)| {
                    let mut reader = TableReader::new(recording, run, *table, Some(columns))?;
                    if *keyed {
                        reader.index_keys();
                    }
                    Ok(reader)
                })
                .collect::<io::Result<Vec<_>>>()?,
        };
        let start = first.max(hour.saturating_sub(1));
        let opened = recording.run(run).map_or(first, |r| r.first_hour);
        let ordinal = u32::try_from(i64::from(start) - i64::from(opened)).map_err(io::Error::other)?;
        for reader in &mut readers {
            reader.seek(recording, ordinal)?;
        }
        let identities = Arc::clone(&self.facts.identities);
        let mut holders = Holders::default();
        let mut fold = |at: i32, fresh: bool, readers: &[TableReader], before: &[Option<Status>], folds: &mut [Folding]| {
            if let Some(map) = holder_tables {
                let hour = Hour::new(at, fresh, readers, &map, before).projecting(&holder_fields);
                holders.update(&hour.input(0), &hour.input(1), at, &identities);
            }
            for folding in folds.iter_mut() {
                let hour = Hour::new(at, fresh, readers, &folding.map, before).projecting(&folding.fields);
                let hour = if folding.lends { hour.lending(&holders) } else { hour };
                folding.fold.hour(&hour);
                folding.fold.settle();
            }
        };
        fold(start, true, &readers, &vec![None; readers.len()], &mut folds);
        if start < hour {
            let before: Vec<Option<Status>> = readers.iter().map(|reader| Some(reader.status())).collect();
            for reader in &mut readers {
                if !reader.step(recording)? {
                    return Err(io::Error::other(format!("{:?} ended before hour {hour}", reader.table())));
                }
            }
            fold(hour, false, &readers, &before, &mut folds);
        }
        let standings: Vec<Standing> = folds.iter().map(|folding| folding.map.iter().map(|&at| Standing::of(&readers[at])).max_by_key(Standing::rank).unwrap_or(Standing::Complete)).collect();
        self.readers = Some((run, tables, readers));
        Ok(folds
            .into_iter()
            .zip(standings)
            .map(|(folding, standing)| match folding.fold.fault() {
                Some(why) => Err(format!("{} could not be read at hour {hour}: {why}", folding.instance)),
                None => Ok(Read { state: folding.fold.state(), standing }),
            })
            .collect())
    }
}

fn unread(hour: i32, why: &io::Error) -> String {
    format!("The recording could not be read at hour {hour}: {why}")
}

#[cfg(test)]
mod tests {
    use super::line_of;

    #[test]
    fn a_line_keeps_its_id_while_the_recording_grows_and_another_join_is_another_line() {
        let before = line_of(4, 1, &[(0, 0, 19), (1, 20, 30)]);
        assert_eq!(before, line_of(4, 1, &[(0, 0, 19), (1, 20, 47)]), "an append to the last stretch keeps the line");
        assert_eq!(before, line_of(4, 1, &[(0, 0, 19), (1, 20, 30), (1, 35, 47)]), "the same run recorded again after a gap keeps the line");
        assert_ne!(before, line_of(4, 2, &[(0, 0, 9), (2, 10, 47)]), "joined to another run, it is another line");
        assert_ne!(before, line_of(4, 1, &[(0, 0, 19), (1, 25, 47)]), "the same run joined at another hour is another line");
        assert_ne!(before, line_of(5, 1, &[(0, 0, 19), (1, 20, 30)]), "another branch is another line");
        assert_ne!(before, line_of(4, 1, &[(0, 0, 16), (1, 20, 30)]), "the same runs with the parent cut at another hour are another line");
        assert_ne!(line_of(4, 1, &[(0, 0, 19)]), line_of(4, 1, &[(0, 0, 16)]), "a tip with no hour yet still names where its parent is cut");
    }
}
