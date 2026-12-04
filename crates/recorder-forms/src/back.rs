use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use dataset::level::{Held, Population};
use dataset::stream::{Decoder, Kind};
use dataset::keyed::NameKey;
use dataset::{Facts, Instance, Registration, Seed, State};
use recording::{AliveAt, Answers, At, Batch, Carried, CarriedAt, Cell, ColumnAt, ColumnId, Field, Generation, Keys, LogAt, Reader, Refusal, Revision, RunId, Scalar, Slot, Standing, StringId, TableId};
use recording_format::{FormKind, Key};
use recording_format::forms::{total_number, total_status};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as StoredCell, Kind as Stored};
use replay_columnar::store::{Store, Value};
use replay_data::rows::{LOGS, TableId as RecordedTable};
use widget_core::TextValue;
use widget_core::model::{Cell as Shown, Column, RowKey, Table};

use crate::chain::{ATTR_COLUMNS, ATTR_KEY, ATTR_MISSING, ATTR_POPULATION, NAME, ROW, column_id, column_of, row_of};
use crate::decl::{Decl, decl_of, kept};
use crate::drive::{Driver, Folding};
use crate::named::{Columns as NamedColumns, Naming, Shared, naming_of};
use crate::{TABLE, cells, form_name, kind_of};

pub const NOT_IN_FORMAT: &str = "not in this recording format";
pub const NOT_ASSEMBLED: &str = "not assembled at an hour";
pub const NAMES_UNRESOLVED: &str = "names not resolved";

#[derive(Clone, Copy, Debug)]
pub enum Route {
    Rows,
    Form(&'static Decl),
    Unwritten(&'static str),
}

pub fn route(registration: Registration) -> Route {
    match decl_of(registration.name()) {
        Some(decl) => match decl.not_live {
            Some(why) => Route::Unwritten(why),
            None => Route::Form(decl),
        },
        None if registration.seed() == Seed::HourBefore => Route::Rows,
        None => Route::Unwritten("the recorder writes no form for this dataset"),
    }
}

pub fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

pub fn unwritten(registration: Registration, why: &str) -> Refusal {
    refused(NOT_IN_FORMAT, format!("{} is {NOT_IN_FORMAT}: {why}", registration.name()))
}

pub fn assembles(registration: Registration) -> Result<(), Refusal> {
    match registration.inputs().iter().find(|input| LOGS.contains(&input.table)) {
        Some(input) => Err(refused(NOT_ASSEMBLED, format!("{} reads the log {:?}, whose listed rows are not assembled at an hour", registration.name(), input.table))),
        None => Ok(()),
    }
}

pub enum Assembled {
    Table { state: Arc<State>, standing: Standing },
    Readings { held: BTreeMap<u64, Held>, standing: Standing },
    Fault(String),
}

pub(crate) enum TableAsk<'r> {
    Table { alive: Slot<AliveAt<'r>>, columns: Vec<Slot<ColumnAt<'r>>> },
    Log(Slot<LogAt>),
}

pub(crate) enum Read<'r> {
    Table(AliveAt<'r>, Vec<ColumnAt<'r>>),
    Log(LogAt),
}

impl Read<'_> {
    fn standing(&self) -> &Standing {
        match self {
            Read::Table(alive, _) => &alive.standing,
            Read::Log(log) => &log.standing,
        }
    }
}

pub(crate) type Took<'r> = Result<Read<'r>, String>;

pub(crate) fn ask_tables<'r>(batch: &mut Batch<'r>, at: &At, tables: &[(RecordedTable, Vec<usize>, bool)]) -> Vec<TableAsk<'r>> {
    tables
        .iter()
        .map(|(table, columns, _)| {
            let id = TableId::from(*table);
            match LOGS.contains(table) {
                true => TableAsk::Log(batch.appended(at, id)),
                false => TableAsk::Table {
                    alive: batch.alive(at, id, Keys::All),
                    columns: columns.iter().map(|&column| batch.column(at, ColumnId { table: id, field: Field::Value(column as u16) }, Keys::All)).collect(),
                },
            }
        })
        .collect()
}

pub(crate) fn took<'r>(answers: &mut Answers<'r>, asks: Vec<TableAsk<'r>>) -> Result<Vec<Took<'r>>, Refusal> {
    asks.into_iter()
        .map(|ask| {
            let read = match ask {
                TableAsk::Table { alive, columns } => {
                    let alive = answers.take(alive);
                    let columns: Vec<Result<ColumnAt<'r>, Refusal>> = columns.into_iter().map(|slot| answers.take(slot)).collect();
                    alive.and_then(|alive| columns.into_iter().collect::<Result<Vec<_>, _>>().map(|columns| Read::Table(alive, columns)))
                }
                TableAsk::Log(slot) => answers.take(slot).map(Read::Log),
            };
            match read {
                Ok(held) => Ok(Ok(held)),
                Err(Refusal::Refused { name, detail }) => Ok(Err(format!("{name}: {detail}"))),
                Err(refusal) => Err(refusal),
            }
        })
        .collect()
}

pub fn columns_of(registrations: &[Registration]) -> Vec<ColumnId> {
    let mut columns: Vec<ColumnId> = Driver::new(registrations, &Facts::default())
        .tables()
        .iter()
        .flat_map(|(table, fields, _)| {
            let id = TableId::from(*table);
            std::iter::once(ColumnId { table: id, field: Field::Alive }).chain(fields.iter().map(move |&field| ColumnId { table: id, field: Field::Value(field as u16) }))
        })
        .collect();
    columns.sort_unstable();
    columns.dedup();
    columns
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub batches: u64,
    pub built: u64,
    pub stepped: u64,
    pub reused: u64,
    pub hours_fed: u64,
    pub keys_placed: u64,
    pub cells_written: u64,
    pub compared: u64,
}

impl std::ops::AddAssign for Work {
    fn add_assign(&mut self, other: Work) {
        self.batches += other.batches;
        self.built += other.built;
        self.stepped += other.stepped;
        self.reused += other.reused;
        self.hours_fed += other.hours_fed;
        self.keys_placed += other.keys_placed;
        self.cells_written += other.cells_written;
        self.compared += other.compared;
    }
}

const UNPLACED: u32 = u32::MAX;

type RowIndex = HashMap<(Revision, RunId, usize), Arc<[u32]>>;

#[derive(Default)]
pub struct RowSlots {
    held: Mutex<RowIndex>,
}

impl RowSlots {
    fn lock(&self) -> MutexGuard<'_, RowIndex> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn keep(&self, revision: Revision) {
        self.lock().retain(|(held, ..), _| *held == revision);
    }

    pub fn bytes(&self) -> usize {
        self.lock().values().map(|index| index.len() * 4).sum()
    }

    fn index(&self, revision: Revision, run: RunId, table: usize) -> Option<Arc<[u32]>> {
        self.lock().get(&(revision, run, table)).cloned()
    }

    fn table(&self, rows: &ColumnAt<'_>, table: usize) -> Arc<[u32]> {
        let key = (rows.at.revision, rows.values.run(), table);
        if let Some(held) = self.lock().get(&key) {
            return Arc::clone(held);
        }
        let mut index: Vec<u32> = Vec::new();
        for (at, row) in (0u32..).map_while(|at| rows.values.key(at).map(|row| (at, row))) {
            if (row >> 64) as usize != table {
                continue;
            }
            let ordinal = row as u64 as usize;
            if index.len() <= ordinal {
                index.resize(ordinal + 1, UNPLACED);
            }
            index[ordinal] = at;
        }
        let index: Arc<[u32]> = Arc::from(index);
        self.lock().insert(key, Arc::clone(&index));
        index
    }
}

pub(crate) enum Placing<'a, 'r> {
    Column { rows: &'a ColumnAt<'r>, index: Arc<[u32]> },
    Listed(HashMap<u32, u32>),
}

impl Placing<'_, '_> {
    fn slot(&self, ordinal: u32) -> Option<u32> {
        match self {
            Placing::Column { rows, index } => {
                let at = *index.get(ordinal as usize)?;
                if at == UNPLACED {
                    return None;
                }
                number_of(&rows.values.at(at)).and_then(|slot| u32::try_from(slot).ok())
            }
            Placing::Listed(slots) => slots.get(&ordinal).copied(),
        }
    }
}

type Births = Vec<(i32, usize, Vec<u32>)>;

fn births_of(chain: &Chain, reads: &Reads<'_>) -> Births {
    let mut out = Vec::new();
    for (target, moves) in chain {
        for (at, step) in moves.iter().enumerate() {
            let ordinals: Vec<u32> = match step {
                Move::Status => continue,
                Move::Delta { born, reborn, .. } => born.iter().chain(reborn).copied().collect(),
                Move::Place => match reads_at(reads, *target).and_then(|dst| dst.get(at)) {
                    Some(Ok(Read::Table(alive, _))) => (0..alive.keys.ordinals() as u32).filter(|&ordinal| alive.keys.born(ordinal).is_some()).collect(),
                    _ => Vec::new(),
                },
            };
            if !ordinals.is_empty() {
                out.push((*target, at, ordinals));
            }
        }
    }
    out
}

fn slot_at(slots: &[u32], ordinal: u32) -> Option<u32> {
    slots.get(ordinal as usize).copied().filter(|&slot| slot != UNPLACED)
}

fn set_slot(slots: &mut Vec<u32>, ordinal: u32, slot: u32) {
    let at = ordinal as usize;
    if slots.len() <= at {
        slots.resize(at + 1, UNPLACED);
    }
    slots[at] = slot;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Write {
    Always,
    IfChanged,
}

#[expect(clippy::too_many_arguments, reason = "one cell's table, column and row, its value, and how it is written, each borrowed once")]
fn put(store: &mut Store, index: usize, column: usize, kind: Stored, slot: u32, cell: &Cell<'_>, write: Write, work: &mut Work) -> io::Result<()> {
    let Some(value) = stored(store, kind, cell)? else { return Ok(()) };
    if write == Write::IfChanged && store.table_state(index).is_some_and(|state| state.value(column, slot) == value) {
        return Ok(());
    }
    store.table(index)?.put_value(slot, column, value)?;
    work.cells_written += 1;
    Ok(())
}

fn status_of(store: &mut Store, read: &Took<'_>) -> io::Result<Status> {
    Ok(match read {
        Err(reason) => Status::Unavailable { reason: store.intern(reason.as_bytes())? },
        Ok(held) => match held.standing() {
            Standing::Complete => Status::Complete,
            Standing::Truncated { missing } => Status::Truncated { missing: *missing },
            Standing::NotRecorded(_) => Status::NotRecorded,
            Standing::Unavailable(reason) | Standing::Withheld(reason) => Status::Unavailable { reason: store.intern(reason.as_bytes())? },
        },
    })
}

fn standing_at(registration: Registration, tables: &[(RecordedTable, Vec<usize>, bool)], now: &[Took<'_>]) -> Standing {
    standing_of(registration.inputs().iter().filter_map(|input| tables.iter().position(|(table, ..)| *table == input.table)).filter_map(|at| now.get(at).map(|read| (tables[at].0, read))))
}

enum Move {
    Status,
    Place,
    Delta { died: Vec<u32>, born: Vec<u32>, reborn: Vec<u32>, cells: Vec<Vec<u32>> },
}

pub struct Followed {
    registration: Registration,
    instance: Instance,
    revision: Revision,
    run: RunId,
    built: i32,
    hour: i32,
    driver: Driver,
    fold: Folding,
    settled: Settled,
    store: Store,
    slots: Vec<Vec<u32>>,
    held: Vec<Option<i32>>,
    seen: Vec<bool>,
    steppable: bool,
    standing: Standing,
}

fn has_rows(read: &Took<'_>) -> Option<bool> {
    match read {
        Err(_) => Some(false),
        Ok(Read::Log(_)) => None,
        Ok(Read::Table(alive, _)) => match alive.standing {
            Standing::Complete => Some(true),
            Standing::Truncated { .. } => None,
            _ => Some(false),
        },
    }
}

impl Followed {
    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    pub fn hour(&self) -> i32 {
        self.hour
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn bytes(&self) -> usize {
        let tables: usize = self.driver.tables().iter().filter_map(|(table, ..)| self.store.table_state(table.index())).map(|state| state.bytes().total()).sum();
        tables + self.store.strings().bytes() + self.slots.iter().map(|slots| slots.capacity() * 4).sum::<usize>()
    }

    pub fn assembled(&self) -> Assembled {
        let standing = self.standing.clone();
        match &self.fold {
            Folding::Chain(fold) => match fold.fault() {
                Some(why) => Assembled::Fault(why.to_owned()),
                None => Assembled::Table { state: fold.state(), standing },
            },
            Folding::Stream(_) => match &self.settled.fault {
                Some(why) => Assembled::Fault(why.clone()),
                None => Assembled::Readings { held: self.settled.population.state.iter().filter(|(_, held)| **held != Held::Absent).map(|(key, held)| (*key, held.clone())).collect(), standing },
            },
            Folding::Off => Assembled::Fault(format!("{} was not opened", self.registration.name())),
        }
    }

    fn logged(self) -> Result<Vec<dataset::log::Entry>, String> {
        match (&self.fold, self.settled.fault) {
            (_, Some(why)) => Err(why),
            (Folding::Stream(_), None) if self.registration.streams() == Some(Kind::Log) => Ok(self.settled.entries),
            _ => Err(format!("{} is not a log", self.registration.name())),
        }
    }

    fn feed(&mut self, hour: i32, first: bool, work: &mut Work) -> io::Result<()> {
        self.store.settle();
        let mut folds = [&mut self.fold];
        self.driver.hour(hour, first, &self.store, &mut folds)?;
        self.settled.hour(&mut self.fold, hour, first)?;
        work.hours_fed += 1;
        Ok(())
    }

    #[expect(clippy::too_many_arguments, reason = "a fresh build's dataset, its stamp, the hours it reads and the slots it places rows at")]
    fn build<'a, 'r: 'a>(registration: Registration, instance: Instance, facts: &Facts, (revision, run): (Revision, RunId), before: Option<i32>, hour: i32, reads: &Reads<'r>, placing: &dyn Fn(i32) -> Vec<Option<Placing<'a, 'r>>>, work: &mut Work) -> io::Result<Followed> {
        let driver = Driver::new(&[registration], facts);
        let tables = driver.tables().to_vec();
        let first = before.unwrap_or(hour);
        let mut store = store()?;
        store.begin_run(first);
        let mut followed = Followed {
            fold: Folding::open(registration, &instance, facts),
            settled: Settled { log: registration.streams() == Some(Kind::Log), ..Settled::default() },
            registration,
            instance,
            revision,
            run,
            built: first,
            hour,
            driver,
            store,
            slots: vec![Vec::new(); tables.len()],
            held: vec![None; tables.len()],
            seen: vec![false; tables.len()],
            steppable: true,
            standing: Standing::Complete,
        };
        let steps: Vec<(i32, bool)> = match before {
            Some(before) => vec![(before, true), (hour, false)],
            None => vec![(hour, true)],
        };
        for (step, whole) in steps {
            let read = reads_at(reads, step).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("the hour {step} was not read")))?;
            let placing = placing(step);
            followed.store.begin_hour(step, &[])?;
            for (at, ((table, declared, _), took)) in tables.iter().zip(read).enumerate() {
                let filled = fill(&mut followed.store, table.index(), declared, took, &mut followed.slots[at], placing.get(at).and_then(Option::as_ref), whole, work)?;
                if filled.rows {
                    followed.held[at] = Some(step);
                    followed.seen[at] = true;
                }
                followed.steppable &= filled.exact;
            }
            followed.feed(step, whole, work)?;
        }
        followed.standing = standing_at(registration, &tables, reads_at(reads, hour).unwrap_or(&[]));
        work.built += 1;
        Ok(followed)
    }

    #[expect(clippy::too_many_arguments, reason = "the step's two hours and their reads, the rows the store holds and has held per table, and whether it seeds the hour before")]
    fn analyse(&self, (from, to): (i32, i32), src: &[Took<'_>], dst: &[Took<'_>], held: &[Option<i32>], seen: &[bool], seed: bool, work: &mut Work) -> Option<Vec<Move>> {
        let mut moves = Vec::with_capacity(dst.len());
        for (((after, before), held), &seen) in dst.iter().zip(src).zip(held).zip(seen) {
            let (had, has) = (has_rows(before)?, has_rows(after)?);
            if seen && !(had && has) {
                return None;
            }
            let rows = match after {
                Ok(Read::Table(alive, columns)) if has => Some((alive, columns)),
                _ => None,
            };
            let Some((alive, columns)) = rows else {
                if seed && held.is_some() {
                    return None;
                }
                moves.push(Move::Status);
                continue;
            };
            match *held {
                None => moves.push(Move::Place),
                Some(hour) if hour == from => {
                    let Ok(Read::Table(alive_before, columns_before)) = before else { return None };
                    let keys = alive.keys.delta(&alive_before.keys, from, to)?;
                    work.compared += keys.compared as u64;
                    let (mut died, mut born, mut reborn) = (Vec::new(), Vec::new(), Vec::new());
                    for &ordinal in &keys.ordinals {
                        match (alive_before.keys.born(ordinal).is_some(), alive.keys.born(ordinal).is_some()) {
                            (true, false) => died.push(ordinal),
                            (false, true) => born.push(ordinal),
                            (true, true) if seed => reborn.push(ordinal),
                            _ => {}
                        }
                    }
                    let mut cells = Vec::with_capacity(columns.len());
                    for (now, then) in columns.iter().zip(columns_before) {
                        let changed = now.values.delta(&then.values, from, to)?;
                        work.compared += changed.compared as u64;
                        cells.push(changed.ordinals);
                    }
                    moves.push(Move::Delta { died, born, reborn, cells });
                }
                Some(_) => return None,
            }
        }
        Some(moves)
    }

    fn placeable(moves: &[Move], dst: &[Took<'_>], placing: &[Option<Placing<'_, '_>>]) -> bool {
        moves.iter().zip(dst).zip(placing).all(|((step, read), placing)| match (step, read) {
            (Move::Status, _) => true,
            (Move::Delta { born, reborn, .. }, _) => (born.is_empty() && reborn.is_empty()) || placing.as_ref().is_some_and(|placing| born.iter().chain(reborn).all(|&ordinal| placing.slot(ordinal).is_some())),
            (Move::Place, Ok(Read::Table(alive, _))) => placing.as_ref().is_some_and(|placing| (0..alive.keys.ordinals() as u32).filter(|&ordinal| alive.keys.born(ordinal).is_some()).all(|ordinal| placing.slot(ordinal).is_some())),
            (Move::Place, _) => false,
        })
    }

    fn step(&mut self, hour: i32, moves: &[Move], dst: &[Took<'_>], placing: &[Option<Placing<'_, '_>>], work: &mut Work) -> io::Result<()> {
        self.store.begin_hour(hour, &[])?;
        let tables = self.driver.tables().to_vec();
        for (at, (((table, declared, _), step), read)) in tables.iter().zip(moves).zip(dst).enumerate() {
            let index = table.index();
            match step {
                Move::Status => {
                    let status = status_of(&mut self.store, read)?;
                    self.store.status(index, status, true, None, false)?;
                }
                Move::Place => {
                    let placing = placing.get(at).and_then(Option::as_ref);
                    fill(&mut self.store, index, declared, read, &mut self.slots[at], placing, false, work)?;
                    self.held[at] = Some(hour);
                    self.seen[at] = true;
                }
                Move::Delta { died, born, reborn, cells } => {
                    let status = status_of(&mut self.store, read)?;
                    self.store.status(index, status, true, None, false)?;
                    let (Ok(Read::Table(alive, columns)), Some(placing)) = (read, placing.get(at)) else { return Err(io::Error::new(io::ErrorKind::InvalidData, "a stepped table read no rows")) };
                    let slots = &mut self.slots[at];
                    let moved: Vec<u32> = reborn.iter().copied().filter(|&ordinal| slot_at(slots, ordinal) != placing.as_ref().and_then(|placing| placing.slot(ordinal))).collect();
                    for &ordinal in died.iter().chain(&moved) {
                        if let Some(slot) = slot_at(slots, ordinal) {
                            self.store.table(index)?.delete(slot)?;
                            set_slot(slots, ordinal, UNPLACED);
                            work.keys_placed += 1;
                        }
                    }
                    let born: Vec<u32> = born.iter().chain(&moved).copied().collect();
                    let mut placed: Vec<u32> = Vec::with_capacity(born.len());
                    for &ordinal in &born {
                        let (Some(key), Some(slot)) = (alive.keys.key(ordinal), placing.as_ref().and_then(|placing| placing.slot(ordinal))) else {
                            return Err(io::Error::new(io::ErrorKind::InvalidData, "a row born while following has no recorded slot"));
                        };
                        self.store.table(index)?.insert_at(slot, key)?;
                        set_slot(slots, ordinal, slot);
                        placed.push(slot);
                        work.keys_placed += 1;
                    }
                    placed.sort_unstable();
                    for ((&column, answer), changed) in declared.iter().zip(columns).zip(cells) {
                        let kind = self.store.kinds(index)[column];
                        for &ordinal in &born {
                            if let Some(slot) = slot_at(slots, ordinal) {
                                put(&mut self.store, index, column, kind, slot, &answer.values.at(ordinal), Write::Always, work)?;
                            }
                        }
                        for &ordinal in changed {
                            if let Some(slot) = slot_at(slots, ordinal).filter(|slot| placed.binary_search(slot).is_err()) {
                                put(&mut self.store, index, column, kind, slot, &answer.values.at(ordinal), Write::IfChanged, work)?;
                            }
                        }
                    }
                    self.held[at] = Some(hour);
                    self.seen[at] = true;
                }
            }
        }
        self.feed(hour, false, work)
    }
}

enum Way {
    Reuse,
    Step { from: i32 },
    Fresh,
}

pub struct Asked {
    pub registration: Registration,
    pub instance: Instance,
    pub kept: Option<Followed>,
}

struct Plan<'r> {
    registration: Registration,
    instance: Instance,
    kept: Option<Followed>,
    way: Way,
    tables: Vec<(RecordedTable, Vec<usize>, bool)>,
    hours: Vec<(i32, Vec<TableAsk<'r>>)>,
    rows: Vec<(i32, Slot<ColumnAt<'r>>)>,
}

pub struct Rows<'r> {
    plans: Vec<Plan<'r>>,
    form: Option<recording::FormId>,
    revision: Revision,
    line: recording::LineId,
    run: RunId,
    before: Option<i32>,
    hour: i32,
}

type Reads<'r> = Vec<(i32, Vec<Took<'r>>)>;

fn reads_at<'a, 'r>(reads: &'a Reads<'r>, hour: i32) -> Option<&'a [Took<'r>]> {
    reads.iter().find(|(at, _)| *at == hour).map(|(_, held)| held.as_slice())
}

fn rows_read<'r>(read: Result<ColumnAt<'r>, Refusal>) -> Result<Option<ColumnAt<'r>>, Refusal> {
    match read {
        Ok(rows) => Ok(Some(rows)),
        Err(Refusal::Refused { .. }) => Ok(None),
        Err(refusal) => Err(refusal),
    }
}

type Chain = Vec<(i32, Vec<Move>)>;

impl<'r> Rows<'r> {
    pub fn plan(batch: &mut Batch<'r>, reader: &Reader, asked: Vec<Asked>, facts: &Facts, run: RunId, before: Option<&At>, at: &At) -> Rows<'r> {
        let form = reader.form(recording_writer::transpose::ROWS);
        let hour = at.hour;
        let before = before.map(|before| before.hour);
        let at_hour = |hour: i32| At { hour, ..*at };
        let rows_column = |form: recording::FormId| ColumnId { table: TableId::Carry(form), field: Field::Value(0) };
        let plans = asked
            .into_iter()
            .map(|Asked { registration, instance, kept }| {
                let same = kept.as_ref().filter(|kept| kept.revision == at.revision && kept.run == run);
                let way = match same {
                    Some(kept) if kept.hour == hour => Way::Reuse,
                    Some(kept) if kept.steppable && before.is_some() && kept.built != hour && Some(kept.built) != before => Way::Step { from: kept.hour },
                    _ => Way::Fresh,
                };
                let kept = match way {
                    Way::Fresh => None,
                    Way::Reuse | Way::Step { .. } => kept,
                };
                let tables = match &kept {
                    Some(kept) => kept.driver.tables().to_vec(),
                    None => Driver::new(&[registration], facts).tables().to_vec(),
                };
                let mut hours: Vec<i32> = match way {
                    Way::Reuse => Vec::new(),
                    Way::Step { from } => [Some(from), before, Some(hour)].into_iter().flatten().collect(),
                    Way::Fresh => [before, Some(hour)].into_iter().flatten().collect(),
                };
                hours.sort_unstable();
                hours.dedup();
                let rows = match (&way, form) {
                    (Way::Fresh, Some(form)) => hours.iter().map(|&read| (read, batch.column(&at_hour(read), rows_column(form), Keys::All))).collect(),
                    _ => Vec::new(),
                };
                let hours = hours.iter().map(|&read| (read, ask_tables(batch, &at_hour(read), &tables))).collect();
                Plan { registration, instance, kept, way, tables, hours, rows }
            })
            .collect();
        Rows { plans, form, revision: at.revision, line: at.line, run, before, hour }
    }

    pub fn hours(&self) -> u64 {
        let mut hours: Vec<i32> = self.plans.iter().flat_map(|plan| plan.hours.iter().map(|(hour, _)| *hour)).collect();
        hours.sort_unstable();
        hours.dedup();
        hours.len() as u64
    }

    pub fn fresh(batch: &mut Batch<'r>, reader: &Reader, asked: &[(Registration, &Instance)], facts: &Facts, run: RunId, before: Option<&At>, at: &At) -> Rows<'r> {
        let asked = asked.iter().map(|(registration, instance)| Asked { registration: *registration, instance: (*instance).clone(), kept: None }).collect();
        Rows::plan(batch, reader, asked, facts, run, before, at)
    }

    #[expect(clippy::too_many_arguments, reason = "the batch's answers, the reader, generation and deadline for the slots asked after it, and the facts and slot index the folds and placement read")]
    pub fn assemble(self, answers: &mut Answers<'r>, reader: &'r Reader, generation: &Generation, deadline: Option<Instant>, facts: &Facts, row_slots: &RowSlots, work: &mut Work) -> Result<Vec<Followed>, Refusal> {
        let Rows { plans, form, revision, line, run, before, hour } = self;
        let mut taken: Vec<(Plan<'r>, Reads<'r>, Vec<(i32, Option<ColumnAt<'r>>)>)> = Vec::with_capacity(plans.len());
        for mut plan in plans {
            let mut reads = Vec::with_capacity(plan.hours.len());
            for (at, asks) in std::mem::take(&mut plan.hours) {
                reads.push((at, took(answers, asks)?));
            }
            let mut rows = Vec::with_capacity(plan.rows.len());
            for (at, slot) in std::mem::take(&mut plan.rows) {
                rows.push((at, rows_read(answers.take(slot))?));
            }
            taken.push((plan, reads, rows));
        }
        let rows_column = form.map(|form| ColumnId { table: TableId::Carry(form), field: Field::Value(0) });
        let mut chains: Vec<Option<(Chain, Vec<(i32, usize, Vec<(u32, u32)>)>)>> = Vec::with_capacity(taken.len());
        let mut wanted: Vec<i32> = Vec::new();
        let mut points: BTreeMap<i32, Vec<u32>> = BTreeMap::new();
        for (plan, reads, rows) in &taken {
            let chain = match (&plan.way, plan.kept.as_ref()) {
                (Way::Step { from }, Some(kept)) => chain(kept, *from, before, hour, reads, work),
                _ => None,
            };
            let placed = chain.and_then(|chain| {
                let mut listed = Vec::new();
                for (target, at, ordinals) in births_of(&chain, reads) {
                    let index = row_slots.index(revision, run, plan.tables.get(at)?.0.index())?;
                    let pairs: Vec<(u32, u32)> = ordinals.iter().map(|&ordinal| index.get(ordinal as usize).copied().filter(|&row| row != UNPLACED).map(|row| (ordinal, row))).collect::<Option<_>>()?;
                    points.entry(target).or_default().extend(pairs.iter().map(|&(_, row)| row));
                    listed.push((target, at, pairs));
                }
                Some((chain, listed))
            });
            if !matches!(plan.way, Way::Reuse) && placed.is_none() {
                wanted.extend(before.into_iter().chain([hour]).filter(|at| !rows.iter().any(|(held, _)| held == at)));
            }
            chains.push(placed);
        }
        wanted.sort_unstable();
        wanted.dedup();
        let mut more: Vec<(i32, Option<ColumnAt<'r>>)> = Vec::new();
        let mut found: Vec<(i32, Vec<u32>, Vec<Cell<'static>>)> = Vec::new();
        if let (false, Some(column)) = (wanted.is_empty() && points.is_empty(), rows_column) {
            let mut batch = reader.batch(generation);
            let whole: Vec<(i32, Slot<ColumnAt<'r>>)> = wanted.iter().map(|&at| (at, batch.column(&At { revision, line, hour: at }, column, Keys::All))).collect();
            let listed: Vec<(i32, Vec<u32>, Slot<recording::CellsAt>)> = points
                .into_iter()
                .map(|(at, mut rows)| {
                    rows.sort_unstable();
                    rows.dedup();
                    let slot = batch.cells(&At { revision, line, hour: at }, column, &rows);
                    (at, rows, slot)
                })
                .collect();
            let mut asked = batch.run(deadline);
            work.batches += 1;
            for (at, slot) in whole {
                more.push((at, rows_read(asked.take(slot))?));
            }
            for (at, rows, slot) in listed {
                match asked.take(slot) {
                    Ok(cells) => found.push((at, rows, cells.cells)),
                    Err(Refusal::Refused { .. }) => {}
                    Err(refusal) => return Err(refusal),
                }
            }
        }
        let slot_at_hour = |at: i32, row: u32| -> Option<u32> {
            let (_, rows, cells) = found.iter().find(|(held, ..)| *held == at)?;
            let cell = cells.get(rows.binary_search(&row).ok()?)?;
            number_of(cell).and_then(|slot| u32::try_from(slot).ok())
        };
        let mut out: Vec<Option<Followed>> = Vec::with_capacity(taken.len());
        let mut retry: Vec<(usize, Registration, Instance, Reads<'r>)> = Vec::new();
        for ((plan, reads, mut rows), placed) in taken.into_iter().zip(chains) {
            rows.extend(more.iter().filter(|(at, _)| !rows.iter().any(|(held, _)| held == at)).map(|(at, read)| (*at, read.clone())).collect::<Vec<_>>());
            let Plan { registration, instance, kept, way, tables, .. } = plan;
            let placing = |at: i32| -> Vec<Option<Placing<'_, 'r>>> {
                let rows = rows.iter().find(|(held, _)| *held == at).and_then(|(_, read)| read.as_ref());
                tables.iter().map(|(table, ..)| rows.map(|rows| Placing::Column { rows, index: row_slots.table(rows, table.index()) })).collect()
            };
            let listed = |target: i32, listed: &[(i32, usize, Vec<(u32, u32)>)]| -> Vec<Option<Placing<'_, 'r>>> {
                (0..tables.len())
                    .map(|at| {
                        let pairs = listed.iter().filter(|(held, table, _)| *held == target && *table == at).flat_map(|(_, _, pairs)| pairs.iter());
                        let slots: HashMap<u32, u32> = pairs.filter_map(|&(ordinal, row)| slot_at_hour(target, row).map(|slot| (ordinal, slot))).collect();
                        Some(Placing::Listed(slots))
                    })
                    .collect()
            };
            let kept = match (way, kept, placed) {
                (Way::Reuse, Some(kept), _) => {
                    work.reused += 1;
                    out.push(Some(kept));
                    continue;
                }
                (Way::Step { .. }, Some(mut kept), Some((chain, births))) if chain.iter().all(|(target, moves)| reads_at(&reads, *target).is_some_and(|dst| Followed::placeable(moves, dst, &listed(*target, &births)))) => {
                    let stepped = chain.iter().try_for_each(|(target, moves)| kept.step(*target, moves, reads_at(&reads, *target).unwrap_or(&[]), &listed(*target, &births), work));
                    stepped.is_ok().then(|| {
                        kept.hour = hour;
                        kept.standing = standing_at(registration, &tables, reads_at(&reads, hour).unwrap_or(&[]));
                        work.stepped += 1;
                        kept
                    })
                }
                _ => None,
            };
            let followed = match kept {
                Some(kept) => Some(kept),
                None if rows_column.is_none() || before.into_iter().chain([hour]).all(|at| rows.iter().any(|(held, _)| *held == at)) => {
                    Some(Followed::build(registration, instance, facts, (revision, run), before, hour, &reads, &placing, work).map_err(|error| refused(NOT_ASSEMBLED, format!("the hour {hour} could not be assembled from its rows: {error}")))?)
                }
                None => {
                    retry.push((out.len(), registration, instance, reads));
                    None
                }
            };
            out.push(followed);
        }
        if let (false, Some(column)) = (retry.is_empty(), rows_column) {
            let mut batch = reader.batch(generation);
            let whole: Vec<(i32, Slot<ColumnAt<'r>>)> = before.into_iter().chain([hour]).map(|at| (at, batch.column(&At { revision, line, hour: at }, column, Keys::All))).collect();
            let mut asked = batch.run(deadline);
            work.batches += 1;
            let mut rows: Vec<(i32, Option<ColumnAt<'r>>)> = Vec::with_capacity(whole.len());
            for (at, slot) in whole {
                rows.push((at, rows_read(asked.take(slot))?));
            }
            for (position, registration, instance, reads) in retry {
                let tables = Driver::new(&[registration], facts).tables().to_vec();
                let placing = |at: i32| -> Vec<Option<Placing<'_, 'r>>> {
                    let rows = rows.iter().find(|(held, _)| *held == at).and_then(|(_, read)| read.as_ref());
                    tables.iter().map(|(table, ..)| rows.map(|rows| Placing::Column { rows, index: row_slots.table(rows, table.index()) })).collect()
                };
                out[position] = Some(Followed::build(registration, instance, facts, (revision, run), before, hour, &reads, &placing, work).map_err(|error| refused(NOT_ASSEMBLED, format!("the hour {hour} could not be assembled from its rows: {error}")))?);
            }
        }
        Ok(out.into_iter().flatten().collect())
    }

    pub fn logged(self, answers: &mut Answers<'r>, reader: &'r Reader, generation: &Generation, facts: &Facts, row_slots: &RowSlots) -> Result<Vec<Result<Vec<dataset::log::Entry>, String>>, Refusal> {
        let mut work = Work::default();
        Ok(self.assemble(answers, reader, generation, None, facts, row_slots, &mut work)?.into_iter().map(Followed::logged).collect())
    }
}

fn chain(kept: &Followed, from: i32, before: Option<i32>, hour: i32, reads: &Reads<'_>, work: &mut Work) -> Option<Chain> {
    let mut held = kept.held.clone();
    let mut seen = kept.seen.clone();
    let mut chain: Chain = Vec::new();
    let mut source = from;
    for (target, seed) in [(before, true), (Some(hour), false)] {
        let Some(target) = target.filter(|&target| target != source) else { continue };
        let moves = kept.analyse((source, target), reads_at(reads, source)?, reads_at(reads, target)?, &held, &seen, seed, work)?;
        for ((held, seen), step) in held.iter_mut().zip(&mut seen).zip(&moves) {
            if !matches!(step, Move::Status) {
                *held = Some(target);
                *seen = true;
            }
        }
        chain.push((target, moves));
        source = target;
    }
    Some(chain)
}

#[derive(Default)]
struct Settled {
    decoder: Decoder,
    population: Population,
    bytes: Vec<u8>,
    fault: Option<String>,
    log: bool,
    entries: Vec<dataset::log::Entry>,
}

impl Settled {
    fn hour(&mut self, fold: &mut Folding, hour: i32, first: bool) -> io::Result<()> {
        match fold {
            Folding::Chain(fold) => {
                fold.settle();
            }
            Folding::Stream(stream) => {
                self.bytes.clear();
                if first {
                    stream.seed(&mut self.bytes);
                } else {
                    stream.take(&mut self.bytes);
                }
                if self.log {
                    match dataset::log::decode(hour, &self.bytes) {
                        Ok(entries) => self.entries = entries,
                        Err(error) => self.fault = Some(format!("the log does not decode at hour {hour}: {error:?}")),
                    }
                    return Ok(());
                }
                match self.decoder.hour(hour, &self.bytes) {
                    Ok(records) => {
                        self.population.hour(hour, &records);
                    }
                    Err(error) => self.fault = Some(format!("the stream does not decode at hour {hour}: {error}")),
                }
            }
            Folding::Off => {}
        }
        Ok(())
    }
}

fn rank(standing: &Standing) -> u8 {
    match standing {
        Standing::Complete => 0,
        Standing::Truncated { .. } => 1,
        Standing::NotRecorded(_) => 2,
        Standing::Unavailable(_) => 3,
        Standing::Withheld(_) => 4,
    }
}

fn shown_standing(table: RecordedTable, read: &Took<'_>) -> Standing {
    match read {
        Err(reason) => Standing::Unavailable(Arc::from(format!("{table:?}: {reason}"))),
        Ok(read) => match read.standing() {
            Standing::NotRecorded(_) => Standing::NotRecorded(Arc::from(format!("{table:?} is not recorded at this hour"))),
            Standing::Unavailable(reason) if reason.is_empty() => Standing::Unavailable(Arc::from(format!("{table:?} is not available at this hour"))),
            Standing::Unavailable(reason) => Standing::Unavailable(Arc::from(format!("{table:?}: {reason}"))),
            other => other.clone(),
        },
    }
}

pub(crate) fn standing_of<'a, 'r: 'a>(reads: impl Iterator<Item = (RecordedTable, &'a Took<'r>)>) -> Standing {
    reads.map(|(table, read)| shown_standing(table, read)).max_by_key(rank).unwrap_or(Standing::Complete)
}

pub(crate) fn store() -> io::Result<Store> {
    let kinds: Vec<Vec<Stored>> = recording_writer::spec::store_kinds();
    let count = kinds.len();
    let mut store = Store::new(kinds, vec![false; count]);
    store.declare_logs(&replay_data::rows::logs())?;
    Ok(store)
}

fn optional(kind: Stored) -> bool {
    matches!(kind, Stored::OptionalI32 | Stored::OptionalU32 | Stored::OptionalI64 | Stored::OptionalU64)
}

fn stored<'c>(store: &mut Store, kind: Stored, cell: &'c Cell<'_>) -> io::Result<Option<Value<'c>>> {
    Ok(Some(match cell {
        Cell::Absent => return Ok(None),
        Cell::Unrecorded => Value::Unrecorded,
        Cell::Missing(_) if optional(kind) => Value::Missing,
        Cell::Missing(_) => Value::Unrecorded,
        Cell::Value(Scalar::Bytes(bytes)) if kind == Stored::Bytes => Value::Text(store.intern(bytes)?),
        Cell::Value(Scalar::Bytes(bytes)) if matches!(kind, Stored::U32List | Stored::U64List | Stored::Opaque) => Value::List(bytes),
        Cell::Value(Scalar::Bytes(_)) => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("bytes read for a {kind:?} column"))),
        Cell::Value(Scalar::Int(value)) => Value::Number(*value as u64),
        Cell::Value(Scalar::Uint(value)) => Value::Number(*value),
        Cell::Value(Scalar::Bool(value)) => Value::Number(u64::from(*value)),
    }))
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Filled {
    rows: bool,
    exact: bool,
}

#[expect(clippy::too_many_arguments, reason = "a table's place in the store, its read, the slots it keeps and the recorded slots it places rows at, each borrowed once")]
pub(crate) fn fill(store: &mut Store, index: usize, declared: &[usize], read: &Took<'_>, slots: &mut Vec<u32>, placing: Option<&Placing<'_, '_>>, whole: bool, work: &mut Work) -> io::Result<Filled> {
    let status = status_of(store, read)?;
    store.status(index, status, true, None, false)?;
    let Ok(read) = read else { return Ok(Filled { rows: false, exact: true }) };
    if !matches!(status, Status::Complete | Status::Truncated { .. }) {
        return Ok(Filled { rows: false, exact: true });
    }
    let (alive, columns) = match read {
        Read::Table(alive, columns) => (alive, columns),
        Read::Log(log) => {
            append(store, index, declared, log)?;
            return Ok(Filled { rows: true, exact: false });
        }
    };
    for ordinal in 0..slots.len() as u32 {
        if let Some(slot) = slot_at(slots, ordinal).filter(|_| alive.keys.born(ordinal).is_none()) {
            store.table(index)?.delete(slot)?;
            set_slot(slots, ordinal, UNPLACED);
            work.keys_placed += 1;
        }
    }
    let mut born: Vec<u32> = Vec::new();
    let mut unplaced: Vec<(u32, u128)> = Vec::new();
    for ordinal in 0..alive.keys.ordinals() as u32 {
        if alive.keys.born(ordinal).is_none() || slot_at(slots, ordinal).is_some() {
            continue;
        }
        let Some(key) = alive.keys.key(ordinal) else { continue };
        match placing.and_then(|placing| placing.slot(ordinal)) {
            Some(slot) => {
                store.table(index)?.insert_at(slot, key)?;
                set_slot(slots, ordinal, slot);
                born.push(slot);
                work.keys_placed += 1;
            }
            None => unplaced.push((ordinal, key)),
        }
    }
    let exact = unplaced.is_empty() && !matches!(status, Status::Truncated { .. });
    for (ordinal, key) in unplaced {
        let slot = store.table(index)?.insert(key)?;
        set_slot(slots, ordinal, slot);
        born.push(slot);
        work.keys_placed += 1;
    }
    born.sort_unstable();
    for (&column, answer) in declared.iter().zip(columns) {
        let kind = store.kinds(index)[column];
        for ordinal in 0..answer.values.ordinals() as u32 {
            let Some(slot) = slot_at(slots, ordinal) else { continue };
            let write = if whole || born.binary_search(&slot).is_ok() { Write::Always } else { Write::IfChanged };
            put(store, index, column, kind, slot, &answer.values.at(ordinal), write, work)?;
        }
    }
    if matches!(status, Status::Truncated { .. }) {
        let mut read: Vec<u32> = match columns.first() {
            Some(first) => (0..slots.len() as u32).filter(|&ordinal| first.values.read(ordinal)).filter_map(|ordinal| slot_at(slots, ordinal)).collect(),
            None => slots.iter().copied().filter(|&slot| slot != UNPLACED).collect(),
        };
        read.sort_unstable();
        let mut table = store.table(index)?;
        table.read_rows(&read)?;
        if !whole {
            table.read_done();
        }
    }
    Ok(Filled { rows: true, exact })
}

enum Owned<'c> {
    Cell(StoredCell<'c>),
    U32s(Vec<u32>),
    U64s(Vec<u64>),
}

fn owned<'c>(store: &mut Store, kind: Stored, cell: &'c Cell<'_>) -> io::Result<Option<Owned<'c>>> {
    let number = match cell {
        Cell::Absent | Cell::Unrecorded => return Ok(None),
        Cell::Missing(_) => {
            return Ok(Some(Owned::Cell(match kind {
                Stored::OptionalI32 => StoredCell::OptionalI32(None),
                Stored::OptionalU32 => StoredCell::OptionalU32(None),
                Stored::OptionalI64 => StoredCell::OptionalI64(None),
                Stored::OptionalU64 => StoredCell::OptionalU64(None),
                _ => return Ok(None),
            })));
        }
        Cell::Value(Scalar::Bytes(bytes)) => {
            let words = |width: usize| bytes.len() % width == 0;
            return Ok(Some(match kind {
                Stored::Bytes => Owned::Cell(StoredCell::Bytes(store.intern(bytes)?)),
                Stored::Opaque => Owned::Cell(StoredCell::Opaque(bytes)),
                Stored::U32List if words(4) => Owned::U32s(bytes.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])).collect()),
                Stored::U64List if words(8) => Owned::U64s(bytes.chunks_exact(8).map(|word| u64::from_le_bytes(std::array::from_fn(|at| word[at]))).collect()),
                _ => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("bytes read for a {kind:?} column"))),
            }));
        }
        Cell::Value(Scalar::Int(value)) => *value as u64,
        Cell::Value(Scalar::Uint(value)) => *value,
        Cell::Value(Scalar::Bool(value)) => u64::from(*value),
    };
    Ok(Some(Owned::Cell(match kind {
        Stored::U8 => StoredCell::U8(number as u8),
        Stored::I8 => StoredCell::I8(number as i8),
        Stored::U16 => StoredCell::U16(number as u16),
        Stored::I16 => StoredCell::I16(number as i16),
        Stored::U32 => StoredCell::U32(number as u32),
        Stored::I32 => StoredCell::I32(number as i32),
        Stored::U64 => StoredCell::U64(number),
        Stored::I64 => StoredCell::I64(number as i64),
        Stored::Bool => StoredCell::Bool(number != 0),
        Stored::OptionalI32 => StoredCell::OptionalI32(Some(number as i32)),
        Stored::OptionalU32 => StoredCell::OptionalU32(Some(number as u32)),
        Stored::OptionalI64 => StoredCell::OptionalI64(Some(number as i64)),
        Stored::OptionalU64 => StoredCell::OptionalU64(Some(number)),
        Stored::Bytes | Stored::U32List | Stored::U64List | Stored::Opaque => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a number read for a {kind:?} column"))),
    })))
}

fn append(store: &mut Store, index: usize, declared: &[usize], log: &LogAt) -> io::Result<()> {
    let kinds = store.kinds(index).to_vec();
    for at in 0..log.rows.len() {
        let Some((row, cells)) = log.row(at) else { continue };
        let mut held: Vec<Option<Owned<'_>>> = (0..kinds.len()).map(|_| None).collect();
        for &column in declared {
            if let (Some(&kind), Some(cell)) = (kinds.get(column), cells.get(column)) {
                held[column] = owned(store, kind, cell)?;
            }
        }
        let cells: Vec<Option<StoredCell<'_>>> = held
            .iter()
            .map(|held| {
                held.as_ref().map(|held| match held {
                    Owned::Cell(cell) => *cell,
                    Owned::U32s(items) => StoredCell::U32List(items),
                    Owned::U64s(items) => StoredCell::U64List(items),
                })
            })
            .collect();
        store.table(index)?.append(row.key, &cells)?;
    }
    Ok(())
}

pub fn gapped(registration: Registration, instance: &Instance, facts: &Facts, hour: i32) -> Option<Arc<State>> {
    match Folding::open(registration, instance, facts) {
        Folding::Chain(mut fold) => {
            fold.gap_at(hour, crate::drive::GAP);
            fold.settle();
            Some(fold.state())
        }
        Folding::Stream(_) | Folding::Off => None,
    }
}

pub fn gapped_readings(registration: Registration, instance: &Instance, facts: &Facts, hour: i32) -> Option<BTreeMap<u64, Held>> {
    let mut folding = match Folding::open(registration, instance, facts) {
        Folding::Stream(mut stream) => {
            stream.gap(hour, crate::drive::GAP);
            Folding::Stream(stream)
        }
        Folding::Chain(_) | Folding::Off => return None,
    };
    let mut settled = Settled::default();
    settled.hour(&mut folding, hour, true).ok()?;
    match settled.fault {
        Some(_) => None,
        None => Some(settled.population.state.into_iter().filter(|(_, held)| *held != Held::Absent).collect()),
    }
}

pub struct Formed {
    registration: Registration,
    decl: &'static Decl,
    naming: Option<&'static Naming>,
    hour: i32,
    totals: bool,
    by_key: bool,
    cells: Slot<CarriedAt>,
    attrs: Slot<CarriedAt>,
}

fn unites_across_a_join(reader: &Reader, line: &recording::Line, decl: &Decl, hour: i32) -> bool {
    decl.carry == recording_format::Carry::Union && place_run(reader, line, hour).is_some_and(|run| line.joins.iter().any(|join| join.child == run))
}

pub fn plan_form<'r>(batch: &mut Batch<'r>, reader: &Reader, line: &recording::Line, at: &At, decl: &'static Decl, registration: Registration, instance: &Instance) -> Result<Formed, Refusal> {
    if !registration.chain() {
        let kind = registration.streams().map_or("table", |kind| match kind {
            Kind::Series => "series",
            Kind::History => "history",
            Kind::Log => "log",
        });
        return Err(refused(NOT_ASSEMBLED, format!("{} is a {kind} stream: its form is read as a window, not at an hour", registration.name())));
    }
    names_resolve(decl, registration)?;
    let name = form_name(instance);
    let form = reader.form(&name).ok_or_else(|| unwritten(registration, &format!("the recording holds no form named {name}")))?;
    let attrs = reader.form(&format!("{name}{TABLE}")).ok_or_else(|| unwritten(registration, &format!("the recording holds no form named {name}{TABLE}")))?;
    Ok(Formed {
        registration,
        decl,
        naming: naming_of(registration.name()),
        hour: at.hour,
        totals: kind_of(decl, registration) == FormKind::Totals,
        by_key: unites_across_a_join(reader, line, decl, at.hour),
        cells: batch.carried(at, form),
        attrs: batch.carried(at, attrs),
    })
}

const COUNTRY_CELLS: [&str; 4] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, dataset::TAG.key];

fn dropped(decl: &Decl, registration: Registration) -> impl Iterator<Item = &'static str> + '_ {
    registration.descriptor().columns.iter().filter(move |column| !kept(decl, column)).map(|column| column.key)
}

pub const COUNTRIES_AT_THE_HOUR: [&str; 2] = ["naval.losses", "naval.sunk-classes"];

pub fn names_resolve(decl: &Decl, registration: Registration) -> Result<(), Refusal> {
    let at_the_hour = COUNTRIES_AT_THE_HOUR.contains(&registration.name());
    let naming = naming_of(registration.name());
    let unresolved: Vec<&str> = dropped(decl, registration).filter(|key| !(at_the_hour && COUNTRY_CELLS.contains(key)) && !naming.is_some_and(|naming| naming.covers(key))).collect();
    if unresolved.is_empty() {
        return Ok(());
    }
    Err(refused(NAMES_UNRESOLVED, format!("{}'s columns {} are names the recording's facts give, and the reader does not resolve them yet", registration.name(), unresolved.join(", "))))
}

pub fn names_refused(decl: &Decl, registration: Registration) -> Vec<&'static str> {
    let Some(naming) = naming_of(registration.name()) else { return Vec::new() };
    registration
        .descriptor()
        .columns
        .iter()
        .map(|column| column.key)
        .filter(|&key| !naming.country_cell(key) && !naming.resolves(key) && (naming.made.contains(&key) || dropped(decl, registration).any(|dropped| dropped == key)))
        .collect()
}

fn copies_countries(decl: &Decl, registration: Registration) -> bool {
    COUNTRIES_AT_THE_HOUR.contains(&registration.name()) && dropped(decl, registration).next().is_some()
}

pub fn needs_countries(decl: &Decl, registration: Registration) -> bool {
    copies_countries(decl, registration) || naming_of(registration.name()).is_some_and(Naming::needs_countries)
}

fn bytes_of<'c>(cell: &'c Cell<'_>) -> Option<&'c [u8]> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => Some(&**bytes),
        _ => None,
    }
}

fn number_of(cell: &Cell<'_>) -> Option<i64> {
    match *cell {
        Cell::Value(Scalar::Int(value)) => Some(value),
        Cell::Value(Scalar::Uint(value)) => i64::try_from(value).ok(),
        _ => None,
    }
}

fn damaged(name: &str, what: impl std::fmt::Display) -> Refusal {
    refused("damaged", format!("{name}'s form does not read back: {what}"))
}

impl Formed {
    pub fn assemble(self, answers: &mut Answers<'_>, reader: &Reader, run: RunId, countries: Option<&State>, facts: &Facts) -> Result<(Arc<State>, Standing), Refusal> {
        let name = self.registration.name();
        let cells = answers.take(self.cells)?;
        let attrs = answers.take(self.attrs)?;
        let text = |id: u32| reader.text(run, StringId(id));
        let Carried::Table { .. } = &attrs.body else { return Err(damaged(name, "its attributes are a log")) };
        let attr_row = (0..).map_while(|at| attrs.body.row(at)).find(|(key, _)| *key == ATTR_KEY).ok_or_else(|| damaged(name, "no attributes row"))?.1;
        let columns: Vec<Column> = bytes_of(&attr_row[usize::from(ATTR_COLUMNS)]).ok_or_else(|| damaged(name, "no columns")).and_then(|bytes| cells::columns_of(bytes).map_err(|why| damaged(name, format!("{why:?}"))))?;
        let missing = match &attr_row[usize::from(ATTR_MISSING)] {
            Cell::Missing(id) => Some(Arc::from(text(id.0).ok_or_else(|| damaged(name, "a refusal with no text"))?)),
            _ => None,
        };
        let population = bytes_of(&attr_row[usize::from(ATTR_POPULATION)]).ok_or_else(|| damaged(name, "no population")).and_then(|bytes| cells::population_of(bytes).map_err(|why| damaged(name, format!("{why:?}"))))?;
        let at_column: HashMap<&str, usize> = columns.iter().enumerate().map(|(at, column)| (&*column.key, at)).collect();
        let by_id: HashMap<u32, usize> = columns.iter().enumerate().map(|(at, column)| (column_id(&column.key), at)).collect();
        let name_key = self.naming.and_then(Naming::key).filter(|_| !self.totals).map(column_id);
        let mut rows: BTreeMap<Key, (u64, Option<RowKey>, Vec<Shown>, Option<NameKey>)> = BTreeMap::new();
        for at in 0.. {
            let Some((key, held)) = cells.body.row(at) else { break };
            let row = rows.entry(row_of(key)).or_insert_with(|| (0, None, vec![Shown::Empty; columns.len()], None));
            let column = column_of(key);
            if Some(column) == name_key {
                let bytes = bytes_of(&held[0]).ok_or_else(|| damaged(name, "a name key with no bytes"))?;
                row.3 = Some(NameKey::of(bytes).map_err(|why| damaged(name, format!("a name key that does not read: {why:?}")))?);
                continue;
            }
            if column == ROW {
                row.0 = if self.totals {
                    number_of(&held[usize::from(total_number(0))]).ok_or_else(|| damaged(name, "a rank with no number"))? as u64
                } else {
                    let bytes = bytes_of(&held[0]).ok_or_else(|| damaged(name, "a rank with no bytes"))?;
                    i64::from_le_bytes(bytes.try_into().map_err(|_| damaged(name, "a rank of other than eight bytes"))?) as u64
                };
                continue;
            }
            let target = match column {
                NAME => None,
                column => match by_id.get(&column) {
                    Some(&at) => Some(at),
                    None => continue,
                },
            };
            let cell = if self.totals {
                let status = bytes_of(&held[usize::from(total_status(0))]).ok_or_else(|| damaged(name, "a total with no status"))?;
                cells::joined(number_of(&held[usize::from(total_number(0))]), status)
            } else {
                cells::cell(bytes_of(&held[0]).ok_or_else(|| damaged(name, "a cell with no bytes"))?)
            };
            let cell = cell.map_err(|why| damaged(name, format!("{why:?}")))?;
            match (target, cell) {
                (Some(at), cell) => row.2[at] = cell,
                (None, Shown::Key(text)) => row.1 = Some(text),
                (None, _) => return Err(damaged(name, "a row's name that is not its key")),
            }
        }
        let mut ordered: Vec<(u64, Option<RowKey>, Vec<Shown>, Option<NameKey>)> = rows.into_values().collect();
        if self.by_key {
            ordered.sort_by(|(_, a, ..), (_, b, ..)| a.as_ref().map(RowKey::as_str).cmp(&b.as_ref().map(RowKey::as_str)));
        } else {
            ordered.sort_by_key(|(rank, ..)| *rank);
        }
        let named: Vec<Option<usize>> = COUNTRY_CELLS.iter().map(|key| at_column.get(key).copied().filter(|_| copies_countries(self.decl, self.registration))).collect();
        let lookup = match (named.iter().any(Option::is_some) || self.naming.is_some_and(Naming::needs_countries), countries) {
            (false, _) => None,
            (true, Some(countries)) => Some(Countries::of(countries)),
            (true, None) => return Err(refused(NAMES_UNRESOLVED, format!("{name}: who held each country at the hour was not read"))),
        };
        let keys: Vec<&str> = columns.iter().map(|column| &*column.key).collect();
        let filled = self.naming.map(|naming| (naming, NamedColumns::of(naming, self.registration.descriptor(), &keys, |key| self.registration.descriptor().column(key).is_some_and(|spec| !kept(self.decl, spec)))));
        let shared = lookup.as_ref().map(|lookup| lookup as &dyn Shared);
        let mut rows_out: Vec<(RowKey, Vec<Shown>)> = Vec::with_capacity(ordered.len());
        for (_, key, mut held, name_key) in ordered {
            let key = key.ok_or_else(|| damaged(name, "a row with no key"))?;
            if let Some(lookup) = lookup.as_ref().filter(|_| named.iter().any(Option::is_some)) {
                lookup.into_row(&key, &named, &mut held);
            }
            if let Some((naming, filled)) = &filled {
                filled.fill(naming, key.as_str(), name_key.as_ref(), &mut held, self.hour, facts, shared);
            }
            rows_out.push((key, held));
        }
        let mut table = Table::new(columns);
        for (key, held) in rows_out {
            table.push(key, held).map_err(|why| damaged(name, format!("{why:?}")))?;
        }
        let standing = match (cells.standing, cells.note.or(attrs.note)) {
            (Standing::Complete, Some(note)) => Standing::NotRecorded(note),
            (standing, _) => standing,
        };
        Ok((Arc::new(State { table, missing, population }), standing))
    }
}

struct Countries<'s> {
    state: &'s State,
    rows: HashMap<&'s str, usize>,
    sources: [Option<usize>; 4],
}

impl<'s> Countries<'s> {
    fn of(state: &'s State) -> Countries<'s> {
        let rows = state.table.rows().iter().enumerate().map(|(at, row)| (row.key.as_str(), at)).collect();
        let columns = state.table.columns();
        let sources = COUNTRY_CELLS.map(|spec| columns.iter().position(|column| &*column.key == spec));
        Countries { state, rows, sources }
    }

    fn shared(&self, key: &str) -> Option<[Shown; 3]> {
        let row = &self.state.table.rows()[*self.rows.get(key)?];
        let cell = |source: Option<usize>| source.map_or(Shown::Empty, |source| row.cells[source].clone());
        Some([cell(self.sources[0]), cell(self.sources[1]), cell(self.sources[2])])
    }

    fn into_row(&self, key: &RowKey, named: &[Option<usize>], held: &mut [Shown]) {
        let row = self.rows.get(key.as_str()).map(|&at| &self.state.table.rows()[at]);
        for ((at, source), spec) in named.iter().zip(self.sources).zip(COUNTRY_CELLS) {
            let Some(at) = *at else { continue };
            held[at] = match (row, source) {
                (Some(row), Some(source)) => row.cells[source].clone(),
                _ if spec == dataset::NAME.key || spec == dataset::TAG.key => {
                    Shown::Text(TextValue::NotRecorded(dataset::fold::reason(&format!("No country holds {} at this hour, so its name is not known", key.as_str()))))
                }
                _ => Shown::Empty,
            };
        }
    }
}

impl Shared for Countries<'_> {
    fn cells(&self, key: &str) -> Option<[Shown; 3]> {
        self.shared(key)
    }
}

pub fn countries() -> Registration {
    Registration::Chain(&dataset::countries::DATASET)
}

pub fn place_run(reader: &Reader, line: &recording::Line, hour: i32) -> Option<RunId> {
    match reader.place(line, hour) {
        recording::Place::Recorded { run, .. } => Some(RunId(run)),
        _ => None,
    }
}
