use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;
use std::time::Instant;

use dataset::level::{Held, Population};
use dataset::stream::{Decoder, Kind};
use dataset::keyed::NameKey;
use dataset::{Facts, Instance, Registration, Seed, State};
use recording::{AliveAt, Answers, At, Batch, CarriedView, Cell, ColumnAt, ColumnId, Field, Generation, Keys, LogAt, Reader, Refusal, Revision, RunId, SampledAt, Scalar, Slot, Standing, StringId, TableId};
use recording_format::{FormKind, Key};
use recording_format::forms::{total_number, total_status};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as StoredCell, Kind as Stored};
use replay_columnar::store::{Store, Value};
use replay_data::rows::{LOGS, TableId as RecordedTable};
use widget_data::TextValue;
use widget_data::model::{Cell as Shown, Column, RowKey, Table};

use crate::chain::{ATTR_COLUMNS, ATTR_IN_PART, ATTR_KEY, ATTR_LABELS, ATTR_MISSING, ATTR_POPULATION, NAME, PACKED_RANK, PACKED_ROW, ROW, cell_key, column_id, column_of, row_of};
use crate::decl::{Decl, decl_of, kept};
use crate::drive::{Driver, Folding};
use crate::named::{Columns as NamedColumns, Naming, Shared, naming_of};
use crate::{TABLE, cells, form_name, kind_of};

pub const NOT_IN_FORMAT: &str = "not in this recording format";
pub const NOT_ASSEMBLED: &str = "not assembled at an hour";
pub const NAMES_UNRESOLVED: &str = "names not resolved";
pub const NOT_CURRENT: &str = "analytics not up to date";
pub const UPDATES_WHEN_FINISHED: &str = "This recording's analytics update once the recorder has finished it";
pub const NOT_UPDATED: &str = "This recording's analytics could not be updated, and opening it again tries once more";

#[derive(Clone, Copy, Debug)]
pub enum Route {
    Rows,
    Form(&'static Decl),
    Walked,
    Unwritten(&'static str),
}

pub fn route(registration: Registration) -> Route {
    match decl_of(registration.name()) {
        Some(decl) if decl.walked && registration.chain() && registration.inputs().is_empty() => Route::Walked,
        Some(decl) => match decl.not_live {
            Some(why) => Route::Unwritten(why),
            None => Route::Form(decl),
        },
        None if matches!(registration.seed(), Seed::Hour | Seed::HourBefore | Seed::RunCarried) => Route::Rows,
        None if registration.name() == native_land::detail::land_battle::BATTLE_DETAILS.name || crate::monthly::is_monthly(registration.name()) => Route::Rows,
        None => Route::Unwritten("the recorder writes no form for this dataset"),
    }
}

pub fn refused(name: &'static str, detail: String) -> Refusal {
    Refusal::Refused { name, detail: Arc::from(detail) }
}

pub fn unwritten(registration: Registration, why: &str) -> Refusal {
    refused(NOT_IN_FORMAT, format!("{} is {NOT_IN_FORMAT}: {why}", registration.name()))
}

pub fn not_current(reader: &Reader) -> Refusal {
    let recording = reader.file().is_some_and(|file| !file.root().open.is_empty());
    refused(NOT_CURRENT, (if recording { UPDATES_WHEN_FINISHED } else { NOT_UPDATED }).to_owned())
}

pub fn form_of(reader: &Reader, registration: Registration, name: &str) -> Result<recording::FormId, Refusal> {
    match crate::cache::stored(reader, name) {
        recording::Stored::Current(form) => Ok(form),
        recording::Stored::Stale | recording::Stored::Undeclared => Err(not_current(reader)),
        recording::Stored::Absent => Err(unwritten(registration, &format!("the recording holds no form named {name}"))),
    }
}

pub fn companion_of(reader: &Reader, name: &str) -> Result<Option<recording::FormId>, Refusal> {
    match crate::cache::stored(reader, name) {
        recording::Stored::Current(form) => Ok(Some(form)),
        recording::Stored::Stale => Err(not_current(reader)),
        recording::Stored::Undeclared | recording::Stored::Absent => Ok(None),
    }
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
    Table { alive: Slot<AliveAt<'r>>, slots: Slot<ColumnAt<'r>>, columns: Vec<Slot<ColumnAt<'r>>>, sampled: Slot<SampledAt> },
    Log(Slot<LogAt>),
}

pub(crate) struct Rowed<'r> {
    alive: AliveAt<'r>,
    slots: Option<ColumnAt<'r>>,
    slots_are_ordinals: bool,
    columns: Vec<ColumnAt<'r>>,
    sampled: Option<i32>,
}

impl Rowed<'_> {
    fn slot(&self, ordinal: u32) -> Option<u32> {
        if self.slots_are_ordinals {
            return Some(ordinal);
        }
        number_of(&self.slots.as_ref()?.values.at(ordinal)).and_then(|slot| u32::try_from(slot).ok())
    }
}

pub(crate) enum Read<'r> {
    Table(Box<Rowed<'r>>),
    Log(LogAt),
}

impl Read<'_> {
    fn standing(&self) -> &Standing {
        match self {
            Read::Table(rowed) => &rowed.alive.standing,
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
                    slots: batch.column(at, ColumnId { table: id, field: Field::Slot }, Keys::All),
                    columns: columns.iter().map(|&column| batch.column(at, ColumnId { table: id, field: Field::Value(column as u16) }, Keys::All)).collect(),
                    sampled: batch.sampled(at, id),
                },
            }
        })
        .collect()
}

pub(crate) fn took<'r>(answers: &mut Answers<'r>, asks: Vec<TableAsk<'r>>) -> Result<Vec<Took<'r>>, Refusal> {
    asks.into_iter()
        .map(|ask| {
            let read = match ask {
                TableAsk::Table { alive, slots, columns, sampled } => {
                    let sampled = answers.take(sampled).ok().and_then(|sampled| sampled.last);
                    let alive = answers.take(alive);
                    let slots = match answers.take(slots) {
                        Ok(slots) => Ok((Some(slots), false)),
                        Err(Refusal::Refused { name, .. }) => Ok((None, name == "no such column")),
                        Err(refusal) => Err(refusal),
                    };
                    let columns: Vec<Result<ColumnAt<'r>, Refusal>> = columns.into_iter().map(|slot| answers.take(slot)).collect();
                    alive.and_then(|alive| {
                        let (slots, slots_are_ordinals) = slots?;
                        Ok(Read::Table(Box::new(Rowed { alive, slots, slots_are_ordinals, columns: columns.into_iter().collect::<Result<Vec<_>, _>>()?, sampled })))
                    })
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
    let mut columns: Vec<ColumnId> = Driver::new_serial(registrations, &Facts::default())
        .tables()
        .iter()
        .flat_map(|(table, fields, _)| {
            let id = TableId::from(*table);
            let hidden: &[Field] = if LOGS.contains(table) { &[Field::Alive] } else { &[Field::Alive, Field::Slot] };
            hidden.iter().map(move |&field| ColumnId { table: id, field }).chain(fields.iter().map(move |&field| ColumnId { table: id, field: Field::Value(field as u16) }))
        })
        .collect();
    columns.sort_unstable();
    columns.dedup();
    columns
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub batches: u64,
    pub tables_read: u64,
    pub built: u64,
    pub rebuilt: u64,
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
        self.tables_read += other.tables_read;
        self.built += other.built;
        self.rebuilt += other.rebuilt;
        self.stepped += other.stepped;
        self.reused += other.reused;
        self.hours_fed += other.hours_fed;
        self.keys_placed += other.keys_placed;
        self.cells_written += other.cells_written;
        self.compared += other.compared;
    }
}

const UNPLACED: u32 = u32::MAX;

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

pub(crate) fn apply_move_cell(store: &mut Store, index: usize, column: usize, kind: Stored, slot: u32, cell: &Cell<'_>) -> io::Result<()> {
    let value = match cell {
        Cell::Absent => match kind {
            Stored::OptionalI32 | Stored::OptionalU32 | Stored::OptionalI64 | Stored::OptionalU64 => Value::Missing,
            Stored::Bytes => Value::Text(store.intern(b"")?),
            Stored::U32List | Stored::U64List | Stored::Opaque => Value::List(&[]),
            _ => Value::Number(0),
        },
        _ => match stored(store, kind, cell)? {
            Some(value) => value,
            None => return Ok(()),
        },
    };
    store.table(index)?.put_value(slot, column, value)?;
    Ok(())
}

fn put(store: &mut Store, index: usize, column: usize, kind: Stored, slot: u32, cell: &Cell<'_>, work: &mut Work) -> io::Result<()> {
    let Some(value) = stored(store, kind, cell)? else { return Ok(()) };
    store.table(index)?.put_value(slot, column, value)?;
    work.cells_written += 1;
    Ok(())
}

fn same(store: &Store, index: usize, column: usize, kind: Stored, slot: u32, cell: &Cell<'_>) -> io::Result<bool> {
    let Some(state) = store.table_state(index) else { return Ok(false) };
    let held = state.value(column, slot);
    Ok(match wanted(kind, cell)? {
        Wanted::Nothing => true,
        Wanted::Value(value) => value == held,
        Wanted::Text(bytes) => matches!(held, Value::Text(id) if store.strings().get(id) == Some(bytes)),
    })
}

fn put_changed(store: &mut Store, index: usize, column: usize, kind: Stored, slot: u32, cell: &Cell<'_>, work: &mut Work) -> io::Result<()> {
    if same(store, index, column, kind, slot, cell)? {
        return Ok(());
    }
    put(store, index, column, kind, slot, cell, work)
}

pub(crate) fn sampled_of(read: &Took<'_>) -> Option<i32> {
    match read {
        Ok(Read::Table(rowed)) => rowed.sampled,
        _ => None,
    }
}

pub(crate) fn status_of(store: &mut Store, read: &Took<'_>) -> io::Result<Status> {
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

fn standings_of(tables: &[(RecordedTable, Vec<usize>, bool)], now: &[Took<'_>]) -> Vec<Standing> {
    tables.iter().zip(now).map(|((table, ..), read)| shown_standing(*table, read)).collect()
}

fn standing_at(registration: Registration, tables: &[(RecordedTable, Vec<usize>, bool)], now: &[Took<'_>]) -> Standing {
    standing_of(registration.inputs().iter().filter_map(|input| tables.iter().position(|(table, ..)| *table == input.table)).filter_map(|at| now.get(at).map(|read| (tables[at].0, read))))
}

enum Move {
    Status,
    Place,
    Delta { touched: Option<Vec<u32>>, cells: Vec<Option<Vec<u32>>>, seed: bool },
}

fn cached_store_kinds() -> &'static [Vec<Stored>] {
    static KINDS: std::sync::OnceLock<Vec<Vec<Stored>>> = std::sync::OnceLock::new();
    KINDS.get_or_init(recording_writer::spec::store_kinds)
}

pub(crate) struct DirectRead<'a, 'r> {
    table: RecordedTable,
    declared: &'a [usize],
    col_map: Vec<u16>,
    kinds: &'a [Stored],
    status: Status,
    reason: Option<&'a str>,
    sampled: Option<i32>,
    rowed: Option<&'a Rowed<'r>>,
}

impl<'a, 'r> DirectRead<'a, 'r> {
    pub(crate) fn new(table: RecordedTable, declared: &'a [usize], read: &'a Took<'r>) -> Self {
        let kinds = &cached_store_kinds()[table.index()];
        let max_col = declared.iter().copied().max().map_or(0, |c| c + 1);
        let mut col_map = vec![u16::MAX; max_col];
        for (pos, &col) in declared.iter().enumerate() {
            col_map[col] = pos as u16;
        }
        let sampled = sampled_of(read);
        let (status, reason, rowed) = match read {
            Err(why) => (Status::Unavailable { reason: 0 }, Some(why.as_str()), None),
            Ok(Read::Log(log)) => match &log.standing {
                Standing::Complete => (Status::Complete, None, None),
                Standing::Truncated { missing } => (Status::Truncated { missing: *missing }, None, None),
                Standing::NotRecorded(_) => (Status::NotRecorded, None, None),
                Standing::Unavailable(why) | Standing::Withheld(why) => (Status::Unavailable { reason: 0 }, Some(why.as_ref()), None),
            },
            Ok(Read::Table(rowed)) => match &rowed.alive.standing {
                Standing::Complete => (Status::Complete, None, Some(&**rowed)),
                Standing::Truncated { missing } => (Status::Truncated { missing: *missing }, None, Some(&**rowed)),
                Standing::NotRecorded(_) => (Status::NotRecorded, None, None),
                Standing::Unavailable(why) | Standing::Withheld(why) => (Status::Unavailable { reason: 0 }, Some(why.as_ref()), None),
            },
        };
        Self { table, declared, col_map, kinds, status, reason, sampled, rowed }
    }

    #[inline]
    fn col(&self, column: usize) -> Option<&ColumnAt<'r>> {
        let pos = *self.col_map.get(column)?;
        if pos == u16::MAX {
            return None;
        }
        self.rowed?.columns.get(usize::from(pos))
    }
}

impl dataset::source::DirectTable for DirectRead<'_, '_> {
    fn table(&self) -> RecordedTable {
        self.table
    }

    fn status(&self) -> Status {
        self.status
    }

    fn reason(&self) -> Option<&str> {
        self.reason
    }

    fn columns(&self) -> &[usize] {
        self.declared
    }

    fn kinds(&self) -> &[Stored] {
        self.kinds
    }

    fn sampled(&self) -> Option<i32> {
        self.sampled
    }

    fn rows(&self) -> Vec<(u32, u128)> {
        let Some(rowed) = self.rowed else { return Vec::new() };
        let n = rowed.alive.keys.ordinals() as u32;
        let mut out = Vec::new();
        for ordinal in 0..n {
            if rowed.alive.keys.born(ordinal).is_some()
                && let Some(key) = rowed.alive.keys.key(ordinal)
            {
                out.push((ordinal, key));
            }
        }
        out
    }

    fn slot(&self, key: u128) -> Option<u32> {
        let rowed = self.rowed?;
        let ordinal = rowed.alive.keys.ordinal(key)?;
        rowed.alive.keys.born(ordinal).is_some().then_some(ordinal)
    }

    fn key(&self, slot: u32) -> Option<u128> {
        let rowed = self.rowed?;
        rowed.alive.keys.born(slot)?;
        rowed.alive.keys.key(slot)
    }

    fn read_row(&self, slot: u32) -> bool {
        let Some(rowed) = self.rowed else { return false };
        if rowed.alive.keys.born(slot).is_none() {
            return false;
        }
        match rowed.columns.first() {
            Some(first) => first.values.read(slot),
            None => true,
        }
    }

    fn number(&self, column: usize, slot: u32) -> Option<i64> {
        let kind = *self.kinds.get(column)?;
        if matches!(kind, Stored::Bytes | Stored::U32List | Stored::U64List | Stored::Opaque) {
            return None;
        }
        let rowed = self.rowed?;
        rowed.alive.keys.born(slot)?;
        let col = self.col(column)?;
        match col.values.at(slot) {
            Cell::Value(Scalar::Int(v)) => Some(v),
            Cell::Value(Scalar::Uint(v)) => Some(v as i64),
            Cell::Value(Scalar::Bool(v)) => Some(i64::from(v)),
            Cell::Absent => (!optional(kind)).then_some(0),
            Cell::Missing(_) | Cell::Unrecorded | Cell::Value(Scalar::Bytes(_)) => None,
        }
    }

    fn recorded(&self, column: usize, slot: u32) -> bool {
        let Some(&kind) = self.kinds.get(column) else { return false };
        let Some(rowed) = self.rowed else { return false };
        if rowed.alive.keys.born(slot).is_none() {
            return false;
        }
        let Some(col) = self.col(column) else { return false };
        match col.values.at(slot) {
            Cell::Unrecorded => false,
            Cell::Missing(_) => optional(kind),
            Cell::Absent | Cell::Value(_) => true,
        }
    }

    fn text(&self, column: usize, slot: u32) -> Option<&[u8]> {
        if self.kinds.get(column).copied() != Some(Stored::Bytes) {
            return None;
        }
        let rowed = self.rowed?;
        rowed.alive.keys.born(slot)?;
        let col = self.col(column)?;
        match col.values.at(slot) {
            Cell::Value(Scalar::Bytes(std::borrow::Cow::Borrowed(bytes))) => Some(bytes),
            Cell::Absent => Some(&[]),
            _ => None,
        }
    }

    fn list(&self, column: usize, slot: u32) -> Option<&[u8]> {
        if !matches!(self.kinds.get(column).copied(), Some(Stored::U32List | Stored::U64List | Stored::Opaque)) {
            return None;
        }
        let rowed = self.rowed?;
        rowed.alive.keys.born(slot)?;
        let col = self.col(column)?;
        match col.values.at(slot) {
            Cell::Value(Scalar::Bytes(std::borrow::Cow::Borrowed(bytes))) => Some(bytes),
            Cell::Absent => Some(&[]),
            _ => None,
        }
    }

    fn find_text_icase_keys(&self, column: usize, targets: &[&[u8]]) -> Vec<u128> {
        if self.kinds.get(column).copied() != Some(Stored::Bytes) || targets.is_empty() {
            return Vec::new();
        }
        let Some(rowed) = self.rowed else { return Vec::new() };
        let Some(col) = self.col(column) else { return Vec::new() };
        col.values.find_text_icase_keys(&rowed.alive.keys, targets)
    }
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
    store: Option<Store>,
    slots: Vec<Vec<u32>>,
    held: Vec<Option<i32>>,
    seen: Vec<bool>,
    rows: Vec<Option<bool>>,
    steppable: bool,
    standing: Standing,
    standings: Vec<Standing>,
}

fn has_rows(read: &Took<'_>) -> Option<bool> {
    match read {
        Err(_) => Some(false),
        Ok(Read::Log(_)) => None,
        Ok(Read::Table(rowed)) => match rowed.alive.standing {
            Standing::Complete => Some(true),
            Standing::Truncated { .. } => None,
            _ => Some(false),
        },
    }
}

pub fn state_bytes(state: &State) -> usize {
    state.memory_bytes()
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

    pub fn run(&self) -> RunId {
        self.run
    }

    pub fn pure_snapshot(&self) -> bool {
        matches!(self.registration, Registration::Chain(ds) if matches!(ds.seed, Seed::Hour | Seed::RunCarried))
            && matches!(&self.fold, Folding::Chain(fold) if fold.fault().is_none() && fold.pure_snapshot())
    }

    pub fn watched_columns(&self) -> Option<(Vec<(TableId, u64)>, bool)> {
        let Registration::Chain(ds) = self.registration else { return None };
        if !matches!(ds.seed, Seed::Hour | Seed::RunCarried) {
            return None;
        }
        let mut watched: Vec<(TableId, u64)> = Vec::new();
        let mut uses_identities = false;
        for input in ds.inputs {
            if input.table == RecordedTable::TagHolders {
                uses_identities = true;
            }
            let mut mask = 0u64;
            for &name in input.columns {
                let col = dataset::fold::column(input.table, name);
                if col >= 64 {
                    return None;
                }
                mask |= 1u64 << col;
            }
            let table = TableId::from(input.table);
            if let Some((_, held)) = watched.iter_mut().find(|(t, _)| *t == table) {
                *held |= mask;
            } else {
                watched.push((table, mask));
            }
        }
        Some((watched, uses_identities))
    }

    pub fn bytes(&self) -> usize {
        let (tables, strings) = match &self.store {
            Some(store) => (
                self.driver.tables().iter().filter_map(|(table, ..)| store.table_state(table.index())).map(|state| state.bytes().total()).sum(),
                store.strings().bytes(),
            ),
            None => (0, 0),
        };
        let fold_bytes = match &self.fold {
            Folding::Chain(fold) if fold.fault().is_none() => fold.retained_bytes(),
            Folding::Stream(_) => {
                self.settled
                    .population
                    .state
                    .len()
                    .saturating_mul(size_of::<u64>() + size_of::<Held>() + 32)
                    .saturating_add(self.settled.entries.capacity().saturating_mul(size_of::<dataset::log::Entry>()))
            }
            _ => 0,
        };
        tables
            .saturating_add(strings)
            .saturating_add(self.slots.iter().map(|slots| slots.capacity().saturating_mul(size_of::<u32>())).sum::<usize>())
            .saturating_add(fold_bytes)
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
            Folding::Frozen { .. } | Folding::Off => Assembled::Fault(format!("{} was not opened", self.registration.name())),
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
        let store = self.store.as_mut().expect("store-backed fold");
        store.settle();
        let mut folds = [&mut self.fold];
        self.driver.hour(hour, first, store, &mut folds)?;
        self.settled.hour(&mut self.fold, hour, first)?;
        work.hours_fed += 1;
        Ok(())
    }

    fn feed_direct(&mut self, hour: i32, read: &[Took<'_>], work: &mut Work) -> io::Result<()> {
        let tables = self.driver.tables().to_vec();
        let direct_owned: Vec<DirectRead<'_, '_>> = tables
            .iter()
            .zip(read)
            .map(|((table, declared, _), took)| DirectRead::new(*table, declared, took))
            .collect();
        let direct_refs: Vec<&dyn dataset::source::DirectTable> = direct_owned.iter().map(|d| d as &dyn dataset::source::DirectTable).collect();
        let mut folds = [&mut self.fold];
        self.driver.hour_direct(hour, &direct_refs, &mut folds);
        self.settled.hour(&mut self.fold, hour, true)?;
        work.hours_fed += 1;
        self.hour = hour;
        self.standing = standing_at(self.registration, &tables, read);
        self.standings = standings_of(&tables, read);
        self.rows = read.iter().map(has_rows).collect();
        Ok(())
    }

    fn build(
        registration: Registration,
        instance: Instance,
        facts: &Facts,
        (revision, run): (Revision, RunId),
        hour: i32,
        read: &[Took<'_>],
        carry: Option<&[(u128, Vec<u8>)]>,
        sparse_ctx: Option<(&Reader, &crate::run_carry::RunCarryContext<'_>, &Generation)>,
        work: &mut Work,
    ) -> Result<Followed, Refusal> {
        let mut fold = Folding::open(registration, &instance, facts);
        if let Some(records) = carry {
            fold.import_kept(records).map_err(|e| refused(NOT_ASSEMBLED, e))?;
        }
        let sparse_tables = fold.sparse_run_tables();
        if !sparse_tables.is_empty()
            && let Some((reader, ctx, generation)) = sparse_ctx
            && let Some(stretch) = ctx.line.stretches.iter().find(|s| s.run == run)
        {
            if carry.is_some() {
                fold.reset_for_run();
            }
            let mut sparse_driver = Driver::new(&[registration], facts);
            crate::run_carry::feed_run_sparse(reader, ctx.line, &mut sparse_driver, &mut fold, sparse_tables, stretch.first, hour, true, generation)?;
        }
        Followed::build_with((fold, true), registration, instance, facts, (revision, run), hour, read, work)
            .map_err(|e| refused(NOT_ASSEMBLED, format!("the hour {hour} could not be assembled from its rows: {e}")))
    }

    #[expect(clippy::too_many_arguments, reason = "the fold it begins from and whether its first hour begins a run, the dataset it folds, the facts, where it reads, the hour, its rows and the work it counts")]
    fn build_with((fold, fresh): (Folding, bool), registration: Registration, instance: Instance, facts: &Facts, (revision, run): (Revision, RunId), hour: i32, read: &[Took<'_>], work: &mut Work) -> io::Result<Followed> {
        let driver = Driver::new(&[registration], facts);
        let tables = driver.tables().len();
        let is_direct = fresh
            && matches!(registration, Registration::Chain(ds) if matches!(ds.seed, Seed::Hour | Seed::RunCarried))
            && matches!(&fold, Folding::Chain(f) if f.direct_snapshot())
            && !driver.tables().iter().any(|(table, ..)| LOGS.contains(table));
        if is_direct {
            let mut followed = Followed {
                fold,
                settled: Settled { log: false, ..Settled::default() },
                registration,
                instance,
                revision,
                run,
                built: hour,
                hour,
                driver,
                store: None,
                slots: Vec::new(),
                held: Vec::new(),
                seen: Vec::new(),
                rows: vec![None; tables],
                steppable: true,
                standing: Standing::Complete,
                standings: Vec::new(),
            };
            followed.feed_direct(hour, read, work)?;
            work.built += 1;
            return Ok(followed);
        }
        let mut store = store()?;
        store.begin_run(hour);
        for table in driver.keyed() {
            store.index(table.index());
        }
        let mut followed = Followed {
            fold,
            settled: Settled { log: registration.streams() == Some(Kind::Log), ..Settled::default() },
            registration,
            instance,
            revision,
            run,
            built: hour,
            hour,
            driver,
            store: Some(store),
            slots: vec![Vec::new(); tables],
            held: vec![None; tables],
            seen: vec![false; tables],
            rows: vec![None; tables],
            steppable: true,
            standing: Standing::Complete,
            standings: Vec::new(),
        };
        followed.fill_hour_fed(hour, read, (true, fresh), work)?;
        if let Some(store) = &mut followed.store {
            store.clear_run_first();
        }
        work.built += 1;
        Ok(followed)
    }

    fn fill_hour(&mut self, hour: i32, read: &[Took<'_>], whole: bool, work: &mut Work) -> io::Result<()> {
        if self.store.is_none() {
            return self.feed_direct(hour, read, work);
        }
        self.fill_hour_fed(hour, read, (whole, whole), work)
    }

    fn fill_hour_fed(&mut self, hour: i32, read: &[Took<'_>], (whole, fresh): (bool, bool), work: &mut Work) -> io::Result<()> {
        let tables = self.driver.tables().to_vec();
        let store = self.store.as_mut().expect("store-backed fold");
        store.begin_hour(hour, &[])?;
        for (at, ((table, declared, _), took)) in tables.iter().zip(read).enumerate() {
            let filled = fill(store, table.index(), declared, took, &mut self.slots[at], whole, work)?;
            if filled.rows {
                self.held[at] = Some(hour);
                self.seen[at] = true;
            }
            self.steppable &= filled.exact;
        }
        self.feed(hour, fresh, work)?;
        self.hour = hour;
        self.standing = standing_at(self.registration, &tables, read);
        self.rows = read.iter().map(has_rows).collect();
        Ok(())
    }

    fn seeded(kept: Option<Followed>, (registration, instance): (Registration, Instance), facts: &Facts, (revision, run): (Revision, RunId), before: i32, read: &[Took<'_>], work: &mut Work) -> Result<(Followed, bool), Refusal> {
        if let Some(mut kept) = kept {
            match kept.step_to(before, read, true, work) {
                Ok(true) => return Ok((kept, false)),
                Ok(false) => work.rebuilt += 1,
                Err(error) => return Err(refused(NOT_ASSEMBLED, format!("the hour {before} could not be stepped to: {error}"))),
            }
        }
        let built = Followed::build(registration, instance, facts, (revision, run), before, read, None, None, work)?;
        Ok((built, true))
    }

    fn step_to(&mut self, hour: i32, read: &[Took<'_>], seed: bool, work: &mut Work) -> io::Result<bool> {
        if self.store.is_none() {
            let prev = self.hour;
            let unchanged = !seed
                && hour > prev
                && self.pure_snapshot()
                && !self.driver.identities_changed(prev, hour)
                && standings_of(self.driver.tables(), read) == self.standings
                && self.rows.len() == read.len()
                && self.rows.iter().zip(read).all(|(had, took)| match (had, took) {
                    (Some(true), Ok(Read::Table(rowed))) => {
                        rowed.alive.standing == Standing::Complete
                            && rowed.alive.keys.touched_since(prev) == Some(&[][..])
                            && rowed.columns.iter().all(|c| c.values.touched_since(prev) == Some(&[][..]))
                    }
                    (Some(false), Err(_)) => true,
                    (Some(false), Ok(Read::Table(rowed))) => !matches!(rowed.alive.standing, Standing::Complete | Standing::Truncated { .. }),
                    _ => false,
                });
            if unchanged {
                self.hour = hour;
                work.stepped += 1;
                return Ok(true);
            }
            self.feed_direct(hour, read, work)?;
            work.stepped += 1;
            return Ok(true);
        }
        let multi = seed || hour != self.hour + 1;
        let Some(moves) = Followed::analyse(self.hour, &self.rows, read, &self.held, &self.seen, multi, work).filter(|moves| Followed::placeable(moves, read)) else { return Ok(false) };
        self.step(hour, &moves, read, work)?;
        self.hour = hour;
        self.standing = standing_at(self.registration, self.driver.tables(), read);
        work.stepped += 1;
        Ok(true)
    }

    fn analyse(from: i32, had: &[Option<bool>], dst: &[Took<'_>], held: &[Option<i32>], seen: &[bool], seed: bool, work: &mut Work) -> Option<Vec<Move>> {
        let mut moves = Vec::with_capacity(dst.len());
        for (((after, had), held), &seen) in dst.iter().zip(had).zip(held).zip(seen) {
            let (had, has) = ((*had)?, has_rows(after)?);
            if seen && !(had && has) {
                return None;
            }
            let rows = match after {
                Ok(Read::Table(rowed)) if has => Some(rowed),
                _ => None,
            };
            let Some(Rowed { alive, columns, .. }) = rows.map(|rowed| &**rowed) else {
                if seed && held.is_some() {
                    return None;
                }
                moves.push(Move::Status);
                continue;
            };
            match *held {
                None => moves.push(Move::Place),
                Some(hour) if hour == from => {
                    let mut listed = |touched: Option<&[u32]>, len: usize| {
                        touched.filter(|touched| touched.len() < len).map(|touched| {
                            work.compared += touched.len() as u64;
                            touched.to_vec()
                        })
                    };
                    let touched = listed(alive.keys.touched_since(from), alive.keys.ordinals());
                    let cells = columns.iter().map(|column| listed(column.values.touched_since(from), column.values.ordinals())).collect();
                    moves.push(Move::Delta { touched, cells, seed });
                }
                Some(_) => return None,
            }
        }
        Some(moves)
    }

    fn placeable(moves: &[Move], dst: &[Took<'_>]) -> bool {
        moves.iter().zip(dst).all(|(step, read)| match (step, read) {
            (Move::Status, _) => true,
            (Move::Delta { touched: Some(touched), .. }, Ok(Read::Table(rowed))) => touched.iter().filter(|&&ordinal| rowed.alive.keys.born(ordinal).is_some()).all(|&ordinal| rowed.slot(ordinal).is_some()),
            (Move::Delta { touched: None, .. } | Move::Place, Ok(Read::Table(rowed))) => (0..rowed.alive.keys.ordinals() as u32).filter(|&ordinal| rowed.alive.keys.born(ordinal).is_some()).all(|ordinal| rowed.slot(ordinal).is_some()),
            (Move::Delta { touched, .. }, _) => touched.as_ref().is_some_and(Vec::is_empty),
            (Move::Place, _) => false,
        })
    }

    fn step(&mut self, hour: i32, moves: &[Move], dst: &[Took<'_>], work: &mut Work) -> io::Result<()> {
        let tables = self.driver.tables().to_vec();
        let store = self.store.as_mut().expect("store-backed fold");
        step_store(store, &tables, &mut self.slots, &mut self.held, &mut self.seen, hour, moves, dst, work)?;
        self.rows = dst.iter().map(has_rows).collect();
        self.feed(hour, false, work)
    }
}

#[expect(clippy::too_many_arguments, reason = "the store, its tables and per-table tracking, the hour, planned moves, reads and work counter")]
fn step_store(
    store: &mut Store,
    tables: &[(RecordedTable, Vec<usize>, bool)],
    all_slots: &mut [Vec<u32>],
    held: &mut [Option<i32>],
    seen: &mut [bool],
    hour: i32,
    moves: &[Move],
    dst: &[Took<'_>],
    work: &mut Work,
) -> io::Result<()> {
    store.begin_hour(hour, &[])?;
    for (at, (((table, declared, _), step), read)) in tables.iter().zip(moves).zip(dst).enumerate() {
        let index = table.index();
        match step {
            Move::Status => {
                let status = status_of(store, read)?;
                store.status(index, status, true, sampled_of(read), false)?;
            }
            Move::Place => {
                fill(store, index, declared, read, &mut all_slots[at], false, work)?;
                held[at] = Some(hour);
                seen[at] = true;
            }
            Move::Delta { touched, cells, seed } => {
                let status = status_of(store, read)?;
                store.status(index, status, true, sampled_of(read), false)?;
                let Ok(Read::Table(rowed)) = read else { return Err(io::Error::new(io::ErrorKind::InvalidData, "a stepped table read no rows")) };
                let Rowed { alive, columns, .. } = &**rowed;
                let slots = &mut all_slots[at];
                let whole = |len: usize, work: &mut Work| -> Vec<u32> {
                    work.compared += len as u64;
                    (0..len as u32).collect()
                };
                let touched = match touched {
                    Some(touched) => std::borrow::Cow::Borrowed(touched),
                    None => std::borrow::Cow::Owned(whole(alive.keys.ordinals().max(slots.len()), work)),
                };
                let (mut died, mut born, mut reborn) = (Vec::new(), Vec::new(), Vec::new());
                for &ordinal in touched.iter() {
                    match (slot_at(slots, ordinal).is_some(), alive.keys.born(ordinal).is_some()) {
                        (true, false) => died.push(ordinal),
                        (false, true) => born.push(ordinal),
                        (true, true) if *seed => reborn.push(ordinal),
                        _ => {}
                    }
                }
                let moved: Vec<u32> = reborn.iter().copied().filter(|&ordinal| slot_at(slots, ordinal) != rowed.slot(ordinal)).collect();
                for &ordinal in died.iter().chain(&moved) {
                    if let Some(slot) = slot_at(slots, ordinal) {
                        store.table(index)?.delete(slot)?;
                        set_slot(slots, ordinal, UNPLACED);
                        work.keys_placed += 1;
                    }
                }
                let born: Vec<u32> = born.iter().chain(&moved).copied().collect();
                let mut placed: Vec<u32> = Vec::with_capacity(born.len());
                for &ordinal in &born {
                    let (Some(key), Some(slot)) = (alive.keys.key(ordinal), rowed.slot(ordinal)) else {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "a row born while following has no recorded slot"));
                    };
                    store.table(index)?.insert_at(slot, key)?;
                    set_slot(slots, ordinal, slot);
                    placed.push(slot);
                    work.keys_placed += 1;
                }
                placed.sort_unstable();
                for ((&column, answer), changed) in declared.iter().zip(columns).zip(cells) {
                    let kind = store.kinds(index)[column];
                    let changed = match changed {
                        Some(changed) => std::borrow::Cow::Borrowed(changed),
                        None => std::borrow::Cow::Owned(whole(answer.values.ordinals().min(slots.len()), work)),
                    };
                    for &ordinal in &born {
                        if let Some(slot) = slot_at(slots, ordinal) {
                            put(store, index, column, kind, slot, &answer.values.at(ordinal), work)?;
                        }
                    }
                    for &ordinal in changed.iter() {
                        if let Some(slot) = slot_at(slots, ordinal).filter(|slot| placed.binary_search(slot).is_err()) {
                            put_changed(store, index, column, kind, slot, &answer.values.at(ordinal), work)?;
                        }
                    }
                }
                held[at] = Some(hour);
                seen[at] = true;
            }
        }
    }
    Ok(())
}

#[derive(Debug)]
enum Way {
    Reuse,
    Step { from: i32 },
    Fresh,
}

struct Seeding<'r> {
    at: usize,
    before: i32,
    read: Vec<Took<'r>>,
    kept: Option<Followed>,
    registration: Registration,
    instance: Instance,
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
    held: bool,
    way: Way,
    before: Option<(i32, Vec<TableAsk<'r>>)>,
    at: Option<Vec<TableAsk<'r>>>,
}

pub struct Rows<'r> {
    plans: Vec<Plan<'r>>,
    revision: Revision,
    line: recording::LineId,
    run: RunId,
    before: Option<i32>,
    hour: i32,
}

impl<'r> Rows<'r> {
    pub fn plan(pre: &mut Batch<'r>, batch: &mut Batch<'r>, asked: Vec<Asked>, facts: &Facts, run: RunId, before: Option<&At>, at: &At) -> Rows<'r> {
        Rows::planned(Some(pre), batch, asked, facts, run, before, at)
    }

    fn planned(mut pre: Option<&mut Batch<'r>>, batch: &mut Batch<'r>, asked: Vec<Asked>, facts: &Facts, run: RunId, before: Option<&At>, at: &At) -> Rows<'r> {
        let hour = at.hour;
        let before = before.map(|before| before.hour).filter(|_| pre.is_some());
        let plans = asked
            .into_iter()
            .map(|Asked { registration, instance, kept }| {
                let needs_before = match registration {
                    Registration::Chain(dataset) => dataset.seed == Seed::HourBefore,
                    Registration::Stream(dataset) => dataset.kind != Kind::Series,
                };
                let sparse_carried = kept.as_ref().is_some_and(|k| !k.fold.sparse_run_tables().is_empty());
                let forward_only = !matches!(registration.seed(), Seed::Hour | Seed::RunCarried) || sparse_carried;
                let same = kept.as_ref().filter(|kept| kept.revision == at.revision && kept.run == run);
                let way = match same {
                    Some(kept) if kept.hour == hour => Way::Reuse,
                    Some(kept) if kept.store.is_none() && !needs_before && (!sparse_carried || hour > kept.hour) => Way::Step { from: kept.hour },
                    Some(kept) if kept.steppable && (!forward_only || hour > kept.hour) && (!needs_before || before.is_some()) && (!needs_before || Some(kept.built) != before) => Way::Step { from: kept.hour },
                    _ => Way::Fresh,
                };
                let held = matches!(way, Way::Fresh) && same.is_some_and(|kept| kept.hour < hour && kept.store.is_some());
                let kept = match way {
                    Way::Fresh => kept.filter(|kept| kept.revision == at.revision && kept.store.is_none() && !needs_before && registration.seed() != Seed::RunCarried),
                    Way::Reuse | Way::Step { .. } => kept,
                };
                let tables = match &kept {
                    Some(kept) => kept.driver.tables().to_vec(),
                    None => Driver::new(&[registration], facts).tables().to_vec(),
                };
                let seeds = if needs_before {
                    match way {
                        Way::Reuse => None,
                        Way::Step { from } => before.filter(|&before| before != from),
                        Way::Fresh => before,
                    }
                } else {
                    None
                };
                let before = match (seeds, pre.as_deref_mut()) {
                    (Some(seed), Some(pre)) => Some((seed, ask_tables(pre, &At { hour: seed, ..*at }, &tables))),
                    _ => None,
                };
                let at = (!matches!(way, Way::Reuse)).then(|| ask_tables(batch, at, &tables));
                Plan { registration, instance, kept, held, way, before, at }
            })
            .collect();
        Rows { plans, revision: at.revision, line: at.line, run, before, hour }
    }

    pub fn has_seeds(&self) -> bool {
        self.plans.iter().any(|plan| plan.before.is_some())
    }

    pub fn tables_planned(&self) -> u64 {
        let mut distinct: Vec<(i32, usize)> = Vec::new();
        for plan in &self.plans {
            if let Some((before_hour, asks)) = &plan.before {
                for (index, _) in asks.iter().enumerate() {
                    let _ = index;
                }
                for input in plan.registration.inputs() {
                    distinct.push((*before_hour, input.table.index()));
                }
            }
            if plan.at.is_some() {
                for input in plan.registration.inputs() {
                    distinct.push((self.hour, input.table.index()));
                }
            }
        }
        distinct.sort_unstable();
        distinct.dedup();
        distinct.len() as u64
    }

    pub fn hours(&self) -> u64 {
        let mut hours: Vec<i32> = self.plans.iter().flat_map(|plan| plan.before.iter().map(|(hour, _)| *hour).chain(plan.at.as_ref().map(|_| self.hour))).collect();
        hours.sort_unstable();
        hours.dedup();
        hours.len() as u64
    }

    pub fn fresh(batch: &mut Batch<'r>, asked: &[(Registration, &Instance)], facts: &Facts, run: RunId, at: &At) -> Rows<'r> {
        let asked = asked.iter().map(|(registration, instance)| Asked { registration: *registration, instance: (*instance).clone(), kept: None }).collect();
        Rows::planned(None, batch, asked, facts, run, None, at)
    }

    pub fn seed(&mut self, answers: &mut Answers<'r>, reader: &Reader, facts: &Facts, work: &mut Work) -> Result<(), Refusal> {
        let (revision, run) = (self.revision, self.run);
        let mut reads: Vec<(usize, i32, Vec<Took<'r>>)> = Vec::new();
        for (at, plan) in self.plans.iter_mut().enumerate() {
            let Some((before, asks)) = plan.before.take() else { continue };
            reads.push((at, before, took(answers, asks)?));
        }
        let jobs: Vec<Seeding<'r>> = reads
            .into_iter()
            .map(|(at, before, read)| {
                let plan = &mut self.plans[at];
                Seeding { at, before, read, kept: plan.kept.take(), registration: plan.registration, instance: plan.instance.clone() }
            })
            .collect();
        let seeded = reader.spread(jobs, |job| {
            let mut spent = Work::default();
            let made = Followed::seeded(job.kept, (job.registration, job.instance), facts, (revision, run), job.before, &job.read, &mut spent);
            (job.at, made, spent)
        });
        let mut first: Option<Refusal> = None;
        for (at, made, spent) in seeded {
            *work += spent;
            match made {
                Ok((followed, fresh)) => {
                    self.plans[at].kept = Some(followed);
                    if fresh {
                        self.plans[at].way = Way::Fresh;
                    }
                }
                Err(refusal) => {
                    first.get_or_insert(refusal);
                }
            }
        }
        first.map_or(Ok(()), Err)
    }

    pub fn kept(self) -> Vec<Followed> {
        self.plans.into_iter().filter_map(|plan| plan.kept).collect()
    }

    pub fn take(self, answers: &mut Answers<'r>) -> Result<ReadyRows<'r>, (Refusal, Vec<Followed>)> {
        let Rows { mut plans, revision, line, run, before, hour } = self;
        let mut reads: Vec<Vec<Took<'r>>> = Vec::with_capacity(plans.len());
        let mut refused_here: Option<Refusal> = None;
        for plan in &mut plans {
            match plan.at.take().map(|asks| took(answers, asks)) {
                Some(Ok(read)) => reads.push(read),
                Some(Err(refusal)) => {
                    refused_here = Some(refusal);
                    break;
                }
                None => reads.push(Vec::new()),
            }
        }
        if let Some(refusal) = refused_here {
            return Err((refusal, plans.into_iter().filter_map(|plan| plan.kept).collect()));
        }
        let jobs: Vec<(Plan<'r>, Vec<Took<'r>>)> = plans.into_iter().zip(reads).collect();
        Ok(ReadyRows { jobs, revision, line, run, before, hour })
    }

    pub fn assemble(self, answers: &mut Answers<'r>, reader: &'r Reader, generation: &Generation, deadline: Option<Instant>, facts: &Facts, work: &mut Work) -> Result<Vec<Followed>, (Refusal, Vec<Followed>)> {
        self.take(answers)?.run(reader, generation, deadline, facts, work)
    }
}

pub struct ReadyRows<'r> {
    jobs: Vec<(Plan<'r>, Vec<Took<'r>>)>,
    revision: Revision,
    line: recording::LineId,
    run: RunId,
    before: Option<i32>,
    hour: i32,
}

impl<'r> ReadyRows<'r> {
    pub fn run(self, reader: &'r Reader, generation: &Generation, deadline: Option<Instant>, facts: &Facts, work: &mut Work) -> Result<Vec<Followed>, (Refusal, Vec<Followed>)> {
        self.run_with(reader, generation, deadline, facts, None, work)
    }

    pub fn run_with(
        self,
        reader: &'r Reader,
        generation: &Generation,
        deadline: Option<Instant>,
        facts: &Facts,
        carries: Option<&crate::run_carry::RunCarryContext<'_>>,
        work: &mut Work,
    ) -> Result<Vec<Followed>, (Refusal, Vec<Followed>)> {
        let ReadyRows { jobs, revision, line, run, before, hour } = self;
        let made = reader.spread(jobs, |(plan, read)| {
            let mut spent = Work::default();
            let Plan { registration, instance, kept, held, way, .. } = plan;
            spent.rebuilt += u64::from(held);
            let made = Rows::made(reader, generation, deadline, facts, carries, (revision, line, run, before, hour), (registration, instance, kept, way), &read, &mut spent);
            if let Ok(ref followed) = made {
                if let Folding::Chain(fold) = &followed.fold
                    && fold.fault().is_none()
                {
                    let _ = fold.state();
                }
            }
            (made, spent)
        });
        let mut out: Vec<Followed> = Vec::with_capacity(made.len());
        let mut first: Option<Refusal> = None;
        for (made, spent) in made {
            *work += spent;
            match made {
                Ok(followed) => out.push(followed),
                Err(refusal) => {
                    first.get_or_insert(refusal);
                }
            }
        }
        match first {
            Some(refusal) => Err((refusal, out)),
            None => Ok(out),
        }
    }
}

impl<'r> Rows<'r> {

    #[expect(clippy::too_many_arguments, reason = "the reader, generation and deadline a step that cannot be taken rebuilds with, the facts, the carries, the hours, the dataset and its kept state, the hour's read and the work it counts")]
    fn made(
        reader: &'r Reader,
        generation: &Generation,
        deadline: Option<Instant>,
        facts: &Facts,
        carries: Option<&crate::run_carry::RunCarryContext<'_>>,
        (revision, line, run, before, hour): (Revision, recording::LineId, RunId, Option<i32>, i32),
        (registration, instance, kept, way): (Registration, Instance, Option<Followed>, Way),
        read: &[Took<'_>],
        work: &mut Work,
    ) -> Result<Followed, Refusal> {
        let assembled = |error: io::Error| refused(NOT_ASSEMBLED, format!("the hour {hour} could not be assembled from its rows: {error}"));
        let build_fresh = |work: &mut Work| -> Result<Followed, Refusal> {
            let carry = if registration.seed() == Seed::RunCarried
                && let Some(ctx) = carries
            {
                crate::run_carry::carry_for(reader, ctx, facts, registration, &instance, run, generation)?
            } else {
                None
            };
            let sparse_ctx = carries.map(|ctx| (reader, ctx, generation));
            Followed::build(registration, instance.clone(), facts, (revision, run), hour, read, carry.as_deref().map(Vec::as_slice), sparse_ctx, work)
        };
        Ok(match (way, kept) {
            (Way::Reuse, Some(kept)) => {
                work.reused += 1;
                kept
            }
            (Way::Step { .. }, Some(mut kept)) => {
                let sparse_tables = kept.fold.sparse_run_tables();
                if !sparse_tables.is_empty() && hour > kept.hour
                    && let Some(ctx) = carries
                {
                    let prev_hour = kept.hour;
                    crate::run_carry::feed_run_sparse(reader, ctx.line, &mut kept.driver, &mut kept.fold, sparse_tables, prev_hour + 1, hour, false, generation)?;
                }
                match kept.step_to(hour, read, false, work).map_err(assembled)? {
                    true => kept,
                    false => {
                        work.rebuilt += 1;
                        let needs_before = match registration {
                            Registration::Chain(dataset) => dataset.seed == Seed::HourBefore,
                            Registration::Stream(dataset) => dataset.kind != Kind::Series,
                        };
                        if !needs_before || before.is_none() {
                            build_fresh(work)?
                        } else {
                            let at = |hour: i32| At { revision, line, hour };
                            Rows::rebuilt(reader, generation, deadline, (registration, instance), facts, (run, before.map(at), at(hour)), read, work)?
                        }
                    }
                }
            }
            (Way::Fresh, Some(mut kept)) => {
                if kept.store.is_none() {
                    kept.run = run;
                    kept.built = hour;
                }
                kept.fill_hour(hour, read, false, work).map_err(assembled)?;
                kept
            }
            _ => build_fresh(work)?,
        })
    }

    fn rebuilt(reader: &'r Reader, generation: &Generation, deadline: Option<Instant>, (registration, instance): (Registration, Instance), facts: &Facts, (run, before, hour): (RunId, Option<At>, At), read: &[Took<'_>], work: &mut Work) -> Result<Followed, Refusal> {
        let Some(before) = before else {
            return Followed::build(registration, instance, facts, (hour.revision, run), hour.hour, read, None, None, work);
        };
        let tables = Driver::new(&[registration], facts).tables().to_vec();
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let asks = ask_tables(&mut batch, &before, &tables);
        let mut answers = batch.run(deadline);
        work.batches += 1;
        work.tables_read += tables.len() as u64;
        let before_read = took(&mut answers, asks)?;
        let assembled_hour = |error: io::Error| refused(NOT_ASSEMBLED, format!("the hour {} could not be assembled from its rows: {error}", hour.hour));
        let mut followed = Followed::build(registration, instance, facts, (hour.revision, run), before.hour, &before_read, None, None, work)?;
        followed.fill_hour(hour.hour, read, false, work).map_err(assembled_hour)?;
        Ok(followed)
    }

    pub fn logged(self, answers: &mut Answers<'r>, reader: &'r Reader, generation: &Generation, facts: &Facts) -> Result<Vec<Result<Vec<dataset::log::Entry>, String>>, Refusal> {
        let mut work = Work::default();
        Ok(self.assemble(answers, reader, generation, None, facts, &mut work).map_err(|(refusal, _)| refusal)?.into_iter().map(Followed::logged).collect())
    }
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
            Folding::Chain(_) => settle_replayed(fold, &mut self.bytes),
            Folding::Stream(stream) => {
                self.bytes.clear();
                if first {
                    stream.seed(&mut self.bytes);
                } else {
                    stream.take(&mut self.bytes);
                }
                if let Some(keys) = stream.keys_mut() {
                    let _ = keys.take_changed();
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
            Folding::Frozen { .. } | Folding::Off => {}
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

enum Wanted<'c> {
    Nothing,
    Value(Value<'c>),
    Text(&'c [u8]),
}

fn wanted<'c>(kind: Stored, cell: &'c Cell<'_>) -> io::Result<Wanted<'c>> {
    Ok(Wanted::Value(match cell {
        Cell::Absent => return Ok(Wanted::Nothing),
        Cell::Unrecorded => Value::Unrecorded,
        Cell::Missing(_) if optional(kind) => Value::Missing,
        Cell::Missing(_) => Value::Unrecorded,
        Cell::Value(Scalar::Bytes(bytes)) if kind == Stored::Bytes => return Ok(Wanted::Text(bytes)),
        Cell::Value(Scalar::Bytes(bytes)) if matches!(kind, Stored::U32List | Stored::U64List | Stored::Opaque) => Value::List(bytes),
        Cell::Value(Scalar::Bytes(_)) => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("bytes read for a {kind:?} column"))),
        Cell::Value(Scalar::Int(value)) => Value::Number(*value as u64),
        Cell::Value(Scalar::Uint(value)) => Value::Number(*value),
        Cell::Value(Scalar::Bool(value)) => Value::Number(u64::from(*value)),
    }))
}

fn stored<'c>(store: &mut Store, kind: Stored, cell: &'c Cell<'_>) -> io::Result<Option<Value<'c>>> {
    Ok(match wanted(kind, cell)? {
        Wanted::Nothing => None,
        Wanted::Value(value) => Some(value),
        Wanted::Text(bytes) => Some(Value::Text(store.intern(bytes)?)),
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Filled {
    rows: bool,
    exact: bool,
}

pub(crate) fn fill(store: &mut Store, index: usize, declared: &[usize], read: &Took<'_>, slots: &mut Vec<u32>, whole: bool, work: &mut Work) -> io::Result<Filled> {
    let status = status_of(store, read)?;
    store.status(index, status, true, sampled_of(read), false)?;
    let Ok(read) = read else { return Ok(Filled { rows: false, exact: true }) };
    if !matches!(status, Status::Complete | Status::Truncated { .. }) {
        return Ok(Filled { rows: false, exact: true });
    }
    let (rowed, alive, columns) = match read {
        Read::Table(rowed) => (rowed, &rowed.alive, &rowed.columns),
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
        match rowed.slot(ordinal) {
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
            let cell = answer.values.at(ordinal);
            if whole || born.binary_search(&slot).is_ok() {
                put(store, index, column, kind, slot, &cell, work)?;
            } else {
                put_changed(store, index, column, kind, slot, &cell, work)?;
            }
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

enum Cells<Whole> {
    Whole(Whole),
    Picked(Arc<crate::rows::Prefixed>),
}

pub struct Formed {
    registration: Registration,
    decl: &'static Decl,
    naming: Option<&'static Naming>,
    hour: i32,
    totals: bool,
    by_key: bool,
    cells: Cells<Slot<CarriedView>>,
    attrs: Slot<CarriedView>,
}

pub struct FormedRead {
    registration: Registration,
    decl: &'static Decl,
    naming: Option<&'static Naming>,
    hour: i32,
    totals: bool,
    by_key: bool,
    cells: Cells<CarriedView>,
    attrs: CarriedView,
}

fn unites_across_a_join(reader: &Reader, line: &recording::Line, decl: &Decl, hour: i32) -> bool {
    decl.carry == recording_format::Carry::Union && place_run(reader, line, hour).is_some_and(|run| line.joins.iter().any(|join| join.child == run))
}

pub fn form_ids(reader: &Reader, registration: Registration, name: &str) -> Result<(recording::FormId, recording::FormId), Refusal> {
    Ok((form_of(reader, registration, name)?, form_of(reader, registration, &format!("{name}{TABLE}"))?))
}

pub fn plan_form<'r>(batch: &mut Batch<'r>, reader: &Reader, line: &recording::Line, at: &At, decl: &'static Decl, registration: Registration, instance: &Instance, picked: Option<Arc<crate::rows::Prefixed>>) -> Result<Formed, Refusal> {
    if !registration.chain() {
        let kind = registration.streams().map_or("table", |kind| match kind {
            Kind::Series => "series",
            Kind::History => "history",
            Kind::Log => "log",
        });
        return Err(refused(NOT_ASSEMBLED, format!("{} is a {kind} stream: its form is read as a window, not at an hour", registration.name())));
    }
    names_resolve(decl, registration)?;
    let (form, attrs) = form_ids(reader, registration, &form_name(instance))?;
    Ok(Formed {
        registration,
        decl,
        naming: naming_of(registration.name()),
        hour: at.hour,
        totals: kind_of(decl, registration) == FormKind::Totals,
        by_key: unites_across_a_join(reader, line, decl, at.hour),
        cells: match picked {
            Some(picked) => Cells::Picked(picked),
            None => Cells::Whole(batch.carried_view(at, form)),
        },
        attrs: batch.carried_view(at, attrs),
    })
}

pub(crate) fn with_resolved_columns(mut columns: Vec<Column>, decl: &Decl, registration: Registration, naming: Option<&Naming>) -> Vec<Column> {
    let Some(naming) = naming else { return columns };
    for spec in registration.descriptor().columns {
        if !kept(decl, spec) && naming.resolves(spec.key) && !columns.iter().any(|column| &*column.key == spec.key) {
            columns.push(Column::new(spec.key, spec.label));
        }
    }
    columns
}

const COUNTRY_CELLS: [&str; 4] = [dataset::NAME.key, dataset::PAINT.key, dataset::ART.key, dataset::TAG.key];

fn dropped(decl: &Decl, registration: Registration) -> impl Iterator<Item = &'static str> + '_ {
    registration.descriptor().columns.iter().filter(move |column| !kept(decl, column)).map(|column| column.key)
}

pub const COUNTRIES_AT_THE_HOUR: [&str; 5] = ["naval.losses", "naval.sunk-classes", "air.losses", "air.bombing-totals", "wars.scoreboard"];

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
        .filter(|&key| !naming.country_cell(key) && !naming.resolves(key) && dropped(decl, registration).any(|dropped| dropped == key))
        .collect()
}

fn copies_countries(decl: &Decl, registration: Registration) -> bool {
    COUNTRIES_AT_THE_HOUR.contains(&registration.name()) && dropped(decl, registration).next().is_some()
}

pub fn needs_countries(decl: &Decl, registration: Registration) -> bool {
    copies_countries(decl, registration) || naming_of(registration.name()).is_some_and(Naming::needs_countries)
}

pub(crate) fn bytes_of<'c>(cell: &'c Cell<'_>) -> Option<&'c [u8]> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) => Some(&**bytes),
        _ => None,
    }
}

pub(crate) fn number_of(cell: &Cell<'_>) -> Option<i64> {
    match *cell {
        Cell::Value(Scalar::Int(value)) => Some(value),
        Cell::Value(Scalar::Uint(value)) => i64::try_from(value).ok(),
        _ => None,
    }
}

fn damaged(name: &str, what: impl std::fmt::Display) -> Refusal {
    refused("damaged", format!("{name}'s form does not read back: {what}"))
}

type FormRowRaw = (u64, Option<RowKey>, Vec<Shown>, Option<crate::chain::RawNameKey>);

type RowVisit<'v> = &'v mut dyn FnMut(Key, &[Cell<'_>]) -> Result<(), Refusal>;

impl Formed {
    pub fn take(self, answers: &mut Answers<'_>) -> Result<FormedRead, Refusal> {
        let cells = match self.cells {
            Cells::Whole(cells) => Cells::Whole(answers.take(cells)?),
            Cells::Picked(picked) => Cells::Picked(picked),
        };
        let attrs = answers.take(self.attrs)?;
        Ok(FormedRead {
            registration: self.registration,
            decl: self.decl,
            naming: self.naming,
            hour: self.hour,
            totals: self.totals,
            by_key: self.by_key,
            cells,
            attrs,
        })
    }

    pub fn assemble(self, answers: &mut Answers<'_>, reader: &Reader, run: RunId, countries: Option<&State>, facts: &Facts) -> Result<(Arc<State>, Standing), Refusal> {
        self.take(answers)?.assemble(reader, run, countries, facts)
    }
}

pub struct FormCache {
    by_key: HashMap<Key, (u64, usize), crate::chain::FastHash>,
    slots: Vec<(Key, u64)>,
    varying: Vec<Key>,
    incremental: bool,
    always_varying: bool,
    last_incremental: bool,
    last_rows_resolved: u64,
}

impl FormCache {
    pub fn bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(self.by_key.capacity().saturating_mul(size_of::<Key>() + size_of::<(u64, usize)>() + 1))
            .saturating_add(self.slots.capacity().saturating_mul(size_of::<(Key, u64)>()))
            .saturating_add(self.varying.capacity().saturating_mul(size_of::<Key>()))
    }

    pub fn has_varying(&self) -> bool {
        self.always_varying || !self.varying.is_empty()
    }

    pub fn last_incremental(&self) -> bool {
        self.last_incremental
    }

    pub fn last_rows_resolved(&self) -> u64 {
        self.last_rows_resolved
    }
}

type FormKeyRowRaw = (Key, u64, Option<RowKey>, Vec<Shown>, Option<crate::chain::RawNameKey>);

#[expect(clippy::too_many_arguments, reason = "the form's name, declaration, registration and naming, whether it holds totals, its width and its rows are one form read")]
fn form_rows_keyed(
    name: &str,
    decl: &Decl,
    registration: Registration,
    naming: Option<&Naming>,
    totals: bool,
    width: usize,
    rows: impl FnOnce(RowVisit<'_>) -> Result<(), Refusal>,
    columns: &[Column],
) -> Result<Vec<FormKeyRowRaw>, Refusal> {
    if width != 2 {
        return Err(damaged(name, format!("a chain row has {width} fields, expected two")));
    }
    if !totals {
        let descriptor = registration.descriptor();
        let kept_columns: Vec<usize> = columns.iter().enumerate().filter(|(_, column)| descriptor.column(&column.key).is_none_or(|spec| kept(decl, spec))).map(|(at, _)| at).collect();
        let mut out = Vec::new();
        rows(&mut |form_key, held| {
            let rank = held.get(usize::from(PACKED_RANK)).and_then(number_of).ok_or_else(|| damaged(name, "a rank with no number"))? as u64;
            let bytes = held.get(usize::from(PACKED_ROW)).and_then(bytes_of).ok_or_else(|| damaged(name, "a packed row with no bytes"))?;
            let (key, cells, name_key) = crate::chain::unpack_row_raw(bytes, &kept_columns, columns.len()).map_err(|why| damaged(name, format!("a packed row that does not read: {why:?}")))?;
            out.push((form_key, rank, Some(key), cells, name_key));
            Ok(())
        })?;
        return Ok(out);
    }
    let by_id: HashMap<u32, usize, crate::chain::FastHash> = columns.iter().enumerate().map(|(at, column)| (column_id(&column.key), at)).collect();
    let name_key = naming.and_then(Naming::key).map(column_id);
    let mut out: HashMap<Key, FormRowRaw, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
    rows(&mut |key, held| {
        let row = out.entry(row_of(key)).or_insert_with(|| (0, None, vec![Shown::Empty; columns.len()], None));
        let column = column_of(key);
        if Some(column) == name_key {
            let bytes = held.get(usize::from(total_status(0))).and_then(bytes_of).ok_or_else(|| damaged(name, "a name key with no bytes"))?;
            row.3 = Some(crate::chain::RawNameKey::from_slice(bytes));
            return Ok(());
        }
        if column == ROW {
            row.0 = held.get(usize::from(total_number(0))).and_then(number_of).ok_or_else(|| damaged(name, "a rank with no number"))? as u64;
            return Ok(());
        }
        let target = match column {
            NAME => None,
            column => match by_id.get(&column) {
                Some(&at) => Some(at),
                None => return Ok(()),
            },
        };
        let status = held.get(usize::from(total_status(0))).and_then(bytes_of).ok_or_else(|| damaged(name, "a total with no status"))?;
        let cell = cells::joined(held.get(usize::from(total_number(0))).and_then(number_of), status).map_err(|why| damaged(name, format!("{why:?}")))?;
        match (target, cell) {
            (Some(at), cell) => row.2[at] = cell,
            (None, Shown::Key(text)) => row.1 = Some(text),
            (None, _) => return Err(damaged(name, "a row's name that is not its key")),
        }
        Ok(())
    })?;
    Ok(out.into_iter().map(|(form_key, (rank, key, cells, raw_name))| (form_key, rank, key, cells, raw_name)).collect())
}

const FOCUS_STATIC_CACHE: &str = "politics.focus.static";
const ACTIVE_IDEAS_STATIC_CACHE: &str = native_politics::ideas::ACTIVE_IDEAS_STATIC_CACHE;
const IDEA_NAMES_STATIC_CACHE: &str = "politics.idea-names.static";
const FACTION_NAMES_STATIC_CACHE: &str = "wars.faction-names.static";
const LEADER_CAREER_STATIC_CACHE: &str = "land.leader-career.static";
const PRODUCTION_LINES_STATIC_CACHE: &str = "production.lines.static";

#[derive(Clone, Copy, PartialEq, Eq)]
enum RawCacheMode {
    None,
    Pure,
    Focus,
    ActiveIdeas,
    IdeaNames,
    FactionNames,
    LeaderCareer,
    ProductionLines,
}

impl RawCacheMode {
    fn of(name: &str, naming: Option<&'static Naming>) -> (Self, Option<&'static str>) {
        if name == "politics.focus" {
            (Self::Focus, Some(FOCUS_STATIC_CACHE))
        } else if name == "politics.active-ideas" {
            (Self::ActiveIdeas, Some(ACTIVE_IDEAS_STATIC_CACHE))
        } else if name == "politics.idea-names" {
            (Self::IdeaNames, Some(IDEA_NAMES_STATIC_CACHE))
        } else if name == "wars.faction-names" {
            (Self::FactionNames, Some(FACTION_NAMES_STATIC_CACHE))
        } else if name == "land.leader-career" {
            (Self::LeaderCareer, Some(LEADER_CAREER_STATIC_CACHE))
        } else if name == "production.lines" {
            (Self::ProductionLines, Some(PRODUCTION_LINES_STATIC_CACHE))
        } else if let Some(ds) = naming.filter(|n| n.hides.is_none()).and_then(|n| n.resolver.filter(|r| r.pure).map(|_| n.dataset)) {
            (Self::Pure, Some(ds))
        } else {
            (Self::None, None)
        }
    }
}

#[derive(Clone, Copy)]
struct ResolveCtx<'a> {
    name: &'a str,
    hour: i32,
    naming: Option<&'static Naming>,
    named: &'a [Option<usize>],
    lookup: Option<&'a Countries<'a>>,
    filled: Option<&'a (&'static Naming, NamedColumns)>,
    facts: &'a Facts,
    cache_mode: RawCacheMode,
}

enum RowUpdate {
    Alive { rank: u64, key: RowKey, cells: Vec<Shown>, varying: bool },
    Dead,
}

#[derive(Clone, Copy)]
pub enum CountriesSource<'a> {
    Ready(Option<&'a State>),
    Lazy(&'a (dyn Fn() -> Option<Arc<State>> + Sync)),
}

impl FormedRead {
    pub fn unchanged_since(&self, hour: i32) -> bool {
        let cells = match &self.cells {
            Cells::Whole(cells) => cells.unchanged_since(hour),
            Cells::Picked(picked) => picked.unchanged(hour, self.hour),
        };
        (self.hour == hour) || (cells && self.attrs.unchanged_since(hour))
    }

    pub fn picked(&self) -> Option<Arc<crate::rows::Prefixed>> {
        match &self.cells {
            Cells::Whole(_) => None,
            Cells::Picked(picked) => Some(Arc::clone(picked)),
        }
    }

    pub fn attrs_unchanged_since(&self, hour: i32) -> bool {
        (self.hour == hour) || self.attrs.unchanged_since(hour)
    }

    pub fn needs_countries(&self) -> bool {
        needs_countries(self.decl, self.registration)
    }

    pub fn uses_identities(&self) -> bool {
        self.naming.is_some_and(|naming| {
            naming.country.is_some()
                || (naming.resolver.is_some_and(|resolver| resolver.varies)
                    && !matches!(
                        RawCacheMode::of(self.registration.name(), self.naming).0,
                        RawCacheMode::Focus | RawCacheMode::ActiveIdeas | RawCacheMode::ProductionLines
                    ))
        })
    }

    pub fn standing(&self) -> Standing {
        let (standing, note) = match &self.cells {
            Cells::Whole(cells) => (&cells.standing, cells.note.as_ref()),
            Cells::Picked(picked) => picked.stood(self.hour).unwrap_or((&self.attrs.standing, None)),
        };
        match (standing, note.or(self.attrs.note.as_ref())) {
            (Standing::Complete, Some(note)) => Standing::NotRecorded(Arc::clone(note)),
            (standing, _) => standing.clone(),
        }
    }

    pub fn assemble(self, reader: &Reader, run: RunId, countries: Option<&State>, facts: &Facts) -> Result<(Arc<State>, Standing), Refusal> {
        let (state, _, standing) = self.assemble_with_cache(reader, run, countries, facts)?;
        Ok((state, standing))
    }

    pub fn assemble_with_cache(self, reader: &Reader, run: RunId, countries: Option<&State>, facts: &Facts) -> Result<(Arc<State>, FormCache, Standing), Refusal> {
        self.assemble_with_cache_lazy(reader, run, CountriesSource::Ready(countries), facts)
    }

    pub fn assemble_with_cache_lazy(self, reader: &Reader, run: RunId, countries: CountriesSource<'_>, facts: &Facts) -> Result<(Arc<State>, FormCache, Standing), Refusal> {
        let name = self.registration.name();
        let text = |id: u32| reader.text(run, StringId(id));
        if self.attrs.is_log() {
            return Err(damaged(name, "its attributes are a log"));
        }
        let attr_row = self.attrs.find_row(ATTR_KEY).ok_or_else(|| damaged(name, "no attributes row"))?;
        let columns: Vec<Column> = bytes_of(&attr_row[usize::from(ATTR_COLUMNS)]).ok_or_else(|| damaged(name, "no columns")).and_then(|bytes| cells::columns_of(bytes).map_err(|why| damaged(name, format!("{why:?}"))))?;
        let mut columns = crate::named::labelled(name, columns, attr_row.get(usize::from(ATTR_LABELS)).and_then(bytes_of).unwrap_or_default(), facts).map_err(|why| damaged(name, why))?;
        self.registration.descriptor().word(&mut columns);
        let columns = with_resolved_columns(columns, self.decl, self.registration, self.naming);
        let missing = match &attr_row[usize::from(ATTR_MISSING)] {
            Cell::Missing(id) => Some(refusal(text(id.0).ok_or_else(|| damaged(name, "a refusal with no text"))?, attr_row.get(usize::from(ATTR_IN_PART)))),
            _ => None,
        };
        let population = bytes_of(&attr_row[usize::from(ATTR_POPULATION)]).ok_or_else(|| damaged(name, "no population")).and_then(|bytes| cells::population_of(bytes).map_err(|why| damaged(name, format!("{why:?}"))))?;
        let kept_columns = || -> Vec<usize> {
            let descriptor = self.registration.descriptor();
            columns.iter().enumerate().filter(|(_, column)| descriptor.column(&column.key).is_none_or(|spec| kept(self.decl, spec))).map(|(at, _)| at).collect()
        };
        let cells = match &self.cells {
            Cells::Whole(cells) => cells,
            Cells::Picked(picked) => return self.resolved(picked.at(self.hour, &kept_columns(), columns.len())?, columns, (missing, population), reader, countries, facts),
        };
        let ordered = if !self.totals && cells.width() == 2 {
            let kept_columns = kept_columns();
            let col_count = columns.len();
            if let Some(unpacked) = cells.par_map_packed_rows(
                reader,
                usize::from(PACKED_RANK),
                usize::from(PACKED_ROW),
                |form_key, rank, bytes| -> Result<FormKeyRowRaw, Refusal> {
                    let (key, cells, name_key) = crate::chain::unpack_row_raw(bytes, &kept_columns, col_count)
                        .map_err(|why| damaged(name, format!("a packed row that does not read: {why:?}")))?;
                    Ok((form_key, rank, Some(key), cells, name_key))
                },
            )? {
                unpacked
            } else {
                let mut out = Vec::with_capacity(256);
                cells.for_each_row(|form_key, held: &[Cell<'_>]| {
                    let rank = held.get(usize::from(PACKED_RANK)).and_then(number_of).ok_or_else(|| damaged(name, "a rank with no number"))? as u64;
                    let bytes = held.get(usize::from(PACKED_ROW)).and_then(bytes_of).ok_or_else(|| damaged(name, "a packed row with no bytes"))?;
                    let (key, cells, name_key) = crate::chain::unpack_row_raw(bytes, &kept_columns, col_count).map_err(|why| damaged(name, format!("a packed row that does not read: {why:?}")))?;
                    out.push((form_key, rank, Some(key), cells, name_key));
                    Ok::<(), Refusal>(())
                })?;
                out
            }
        } else {
            form_rows_keyed(name, self.decl, self.registration, self.naming, self.totals, cells.width(), |row| cells.for_each_row(row), &columns)?
        };
        self.resolved(ordered, columns, (missing, population), reader, countries, facts)
    }

    fn resolved(&self, mut ordered: Vec<FormKeyRowRaw>, columns: Vec<Column>, (missing, population): (Option<widget_data::missing::Missing>, dataset::rows::Population), reader: &Reader, countries: CountriesSource<'_>, facts: &Facts) -> Result<(Arc<State>, FormCache, Standing), Refusal> {
        let name = self.registration.name();
        let at_column: HashMap<&str, usize> = columns.iter().enumerate().map(|(at, column)| (&*column.key, at)).collect();
        let nrows = ordered.len();
        if self.by_key {
            ordered.sort_by(|(_, _, a, ..), (_, _, b, ..)| a.as_ref().map(RowKey::as_str).cmp(&b.as_ref().map(RowKey::as_str)));
        } else {
            ordered.sort_by_key(|(_, rank, ..)| *rank);
        }
        let named: Vec<Option<usize>> = COUNTRY_CELLS.iter().map(|key| at_column.get(key).copied().filter(|_| copies_countries(self.decl, self.registration))).collect();
        let keys: Vec<&str> = columns.iter().map(|column| &*column.key).collect();
        let filled = self.naming.map(|naming| (naming, NamedColumns::of(naming, self.registration.descriptor(), &keys, |key| self.registration.descriptor().column(key).is_some_and(|spec| !kept(self.decl, spec)))));
        let (cache_mode, raw_cache_ds) = RawCacheMode::of(name, self.naming);
        let raw_shard = raw_cache_ds.map(|ds| facts.resolved.raw_shard(ds));
        let last_rows_resolved = ordered.len() as u64;
        let sample_indices: Vec<usize> = if ordered.len() >= 64
            && let Some(shard) = &raw_shard
            && cache_mode != RawCacheMode::None
        {
            let is_lc = cache_mode == RawCacheMode::LeaderCareer;
            let sample_indices: Vec<usize> = if ordered.len() >= 4_096 {
                let ordered_ref = &ordered;
                let scan_chunk = ordered.len().div_ceil(12).max(512);
                let ranges: Vec<(usize, usize)> = (0..ordered.len())
                    .step_by(scan_chunk)
                    .map(|s| (s, (s + scan_chunk).min(ordered.len())))
                    .collect();
                let per_chunk = reader.spread(ranges, |(start, end)| {
                    let guard = shard.read();
                    let mut local_seen: std::collections::HashSet<&[u8], crate::chain::FastHash> =
                        std::collections::HashSet::with_hasher(crate::chain::FastHash);
                    let mut out: Vec<usize> = Vec::new();
                    for idx in start..end {
                        if let Some(raw) = ordered_ref[idx].4.as_deref()
                            && !(is_lc
                                && raw.len() >= 4
                                && raw[0] == 5
                                && raw[1] < 128
                                && raw[2] == 0
                                && raw[3] == 0)
                            && local_seen.insert(raw)
                            && guard.get(raw).is_none()
                        {
                            out.push(idx);
                        }
                    }
                    out
                });
                let mut seen: std::collections::HashSet<&[u8], crate::chain::FastHash> =
                    std::collections::HashSet::with_hasher(crate::chain::FastHash);
                let mut merged: Vec<usize> = Vec::new();
                for chunk in per_chunk {
                    for idx in chunk {
                        if let Some(raw) = ordered[idx].4.as_deref() && seen.insert(raw) {
                            merged.push(idx);
                        }
                    }
                }
                merged
            } else {
                let mut seen: std::collections::HashSet<&[u8], crate::chain::FastHash> =
                    std::collections::HashSet::with_hasher(crate::chain::FastHash);
                let mut sample_indices: Vec<usize> = Vec::new();
                let guard = shard.read();
                for (idx, (_, _, _, _, raw_name_key)) in ordered.iter().enumerate() {
                    if let Some(raw) = raw_name_key.as_deref()
                        && !(is_lc
                            && raw.len() >= 4
                            && raw[0] == 5
                            && raw[1] < 128
                            && raw[2] == 0
                            && raw[3] == 0)
                        && seen.insert(raw)
                        && guard.get(raw).is_none()
                    {
                        sample_indices.push(idx);
                    }
                }
                sample_indices
            };
            if !sample_indices.is_empty() && matches!(name, "production.lines" | "production.produced-models" | "economy.licence-totals") {
                let mut design_keys: Vec<NameKey> = Vec::with_capacity(sample_indices.len());
                let mut mio_keys: Vec<NameKey> = Vec::new();
                let mut seen_mio: std::collections::HashSet<NameKey, crate::chain::FastHash> = std::collections::HashSet::with_hasher(crate::chain::FastHash);
                for &idx in &sample_indices {
                    if let Some(raw) = ordered[idx].4.as_deref()
                        && let Ok(decoded) = NameKey::of(raw)
                    {
                        match name {
                            "production.lines" => {
                                if let [design, mio] = decoded.list() {
                                    design_keys.push(design.clone());
                                    if !matches!(mio, NameKey::Code(_)) && seen_mio.insert(mio.clone()) {
                                        mio_keys.push(mio.clone());
                                    }
                                }
                            }
                            "production.produced-models" => {
                                if let [design, _, ..] = decoded.list() {
                                    design_keys.push(design.clone());
                                }
                            }
                            "economy.licence-totals" => {
                                design_keys.push(decoded);
                            }
                            _ => {}
                        }
                    }
                }
                if mio_keys.is_empty() {
                    dataset::designs::warm_design_keys(&facts.names, &facts.definitions, &design_keys);
                } else {
                    std::thread::scope(|scope| {
                        let hour = self.hour;
                        let mio_ref = &mio_keys;
                        let t_mio = scope.spawn(move || {
                            native_production::lines::warm_mio_keys(facts, mio_ref, hour);
                        });
                        dataset::designs::warm_design_keys(&facts.names, &facts.definitions, &design_keys);
                        let _ = t_mio.join();
                    });
                }
            }
            sample_indices
        } else {
            Vec::new()
        };
        let needs_lookup = named.iter().any(Option::is_some) || self.naming.is_some_and(Naming::needs_countries);
        let lazy_countries_arc: Option<Arc<State>> = match (needs_lookup, countries) {
            (true, CountriesSource::Lazy(get)) => get(),
            _ => None,
        };
        let countries_ref: Option<&State> = match countries {
            CountriesSource::Ready(c) => c,
            CountriesSource::Lazy(_) => lazy_countries_arc.as_deref(),
        };
        let lookup = match (needs_lookup, countries_ref) {
            (false, _) => None,
            (true, Some(countries)) => Some(Countries::of(countries)),
            (true, None) => return Err(refused(NAMES_UNRESOLVED, format!("{name}: who held each country at the hour was not read"))),
        };
        let ctx = ResolveCtx {
            name,
            hour: self.hour,
            naming: self.naming,
            named: &named,
            lookup: lookup.as_ref(),
            filled: filled.as_ref(),
            facts,
            cache_mode,
        };
        let finish = crate::named::finish_of(name);
        let has_finish = finish.is_some();
        let (rows_out_plain, rows_out_arc, varying) = if ordered.len() >= 64 {
            if let Some(shard) = &raw_shard
                && !sample_indices.is_empty()
                && sample_indices.len() * 2 <= ordered.len()
            {
                let ordered_ref = &ordered;
                let warm_chunk = sample_indices.len().div_ceil(12).max(16);
                let warm_chunks: Vec<Vec<usize>> = sample_indices.chunks(warm_chunk).map(|c| c.to_vec()).collect();
                let warmed = reader.spread(warm_chunks, |idxs| -> Result<Vec<(Box<[u8]>, Option<Arc<[Shown]>>)>, Refusal> {
                    let raw_guard = Some(shard.read());
                    let mut local_cache: HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
                    let mut pending: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::with_capacity(idxs.len());
                    for idx in idxs {
                        let (_, _, key_opt, held, raw_name_key) = &ordered_ref[idx];
                        if let Some(key) = key_opt.as_ref() {
                            let mut cells = held.clone();
                            let _ = resolve_one_row(&ctx, key, &mut cells, raw_name_key.as_deref(), raw_guard.as_ref(), &mut local_cache, &mut pending)?;
                        }
                    }
                    Ok(pending)
                });
                let mut all_warmed: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
                for part in warmed {
                    all_warmed.extend(part?);
                }
                shard.insert_batch(all_warmed);
            }
            let chunk_size = ordered.len().div_ceil(12).max(32);
            let n_chunks = ordered.len().div_ceil(chunk_size);
            let mut chunks: Vec<Vec<FormKeyRowRaw>> = Vec::with_capacity(n_chunks);
            while ordered.len() > chunk_size {
                let at = ordered.len() - chunk_size;
                chunks.push(ordered.split_off(at));
            }
            if !ordered.is_empty() {
                chunks.push(ordered);
            }
            chunks.reverse();
            if has_finish {
                let parts = reader.spread(chunks, |chunk| -> Result<_, Refusal> {
                    let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
                    let mut local_cache: HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
                    let mut pending: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
                    let mut rows_out: Vec<(RowKey, Vec<Shown>)> = Vec::with_capacity(chunk.len());
                    let mut varying: Vec<Key> = Vec::new();
                    for (form_key, _, key, mut held, raw_name_key) in chunk {
                        let key = key.ok_or_else(|| damaged(name, "a row with no key"))?;
                        if let Some(is_varying) = resolve_one_row(&ctx, &key, &mut held, raw_name_key.as_deref(), raw_guard.as_ref(), &mut local_cache, &mut pending)? {
                            if is_varying {
                                varying.push(form_key);
                            }
                            rows_out.push((key, held));
                        }
                    }
                    Ok((rows_out, varying, pending))
                });
                let mut all_rows: Vec<(RowKey, Vec<Shown>)> = Vec::new();
                let mut all_varying: Vec<Key> = Vec::new();
                let mut all_pending: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
                for part in parts {
                    let (rows_part, var_part, pend_part) = part?;
                    all_rows.extend(rows_part);
                    all_varying.extend(var_part);
                    all_pending.extend(pend_part);
                }
                if let Some(shard) = &raw_shard {
                    shard.insert_batch(all_pending);
                }
                (all_rows, Vec::new(), all_varying)
            } else {
                let parts = reader.spread(chunks, |chunk| -> Result<_, Refusal> {
                    let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
                    let mut local_cache: HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
                    let mut pending: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
                    let mut rows_out: Vec<(Key, u64, RowKey, widget_data::model::RowCells<Shown>)> = Vec::with_capacity(chunk.len());
                    let mut varying: Vec<Key> = Vec::new();
                    for (form_key, rank, key, mut held, raw_name_key) in chunk {
                        let key = key.ok_or_else(|| damaged(name, "a row with no key"))?;
                        if let Some(is_varying) = resolve_one_row(&ctx, &key, &mut held, raw_name_key.as_deref(), raw_guard.as_ref(), &mut local_cache, &mut pending)? {
                            if is_varying {
                                varying.push(form_key);
                            }
                            rows_out.push((form_key, rank, key, widget_data::model::RowCells::from(held)));
                        }
                    }
                    Ok((rows_out, varying, pending))
                });
                let mut all_rows: Vec<(Key, u64, RowKey, widget_data::model::RowCells<Shown>)> = Vec::with_capacity(nrows);
                let mut all_varying: Vec<Key> = Vec::new();
                let mut all_pending: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
                for part in parts {
                    let (rows_part, var_part, pend_part) = part?;
                    all_rows.extend(rows_part);
                    all_varying.extend(var_part);
                    all_pending.extend(pend_part);
                }
                if let Some(shard) = &raw_shard {
                    shard.insert_batch(all_pending);
                }
                (Vec::new(), all_rows, all_varying)
            }
        } else {
            let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
            let mut local_cache: HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
            let mut pending: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
            let mut rows_plain: Vec<(RowKey, Vec<Shown>)> = Vec::new();
            let mut rows_arc: Vec<(Key, u64, RowKey, widget_data::model::RowCells<Shown>)> = Vec::new();
            let mut varying: Vec<Key> = Vec::new();
            if has_finish {
                rows_plain.reserve(ordered.len());
            } else {
                rows_arc.reserve(ordered.len());
            }
            for (form_key, rank, key, mut held, raw_name_key) in ordered {
                let key = key.ok_or_else(|| damaged(name, "a row with no key"))?;
                if let Some(is_varying) = resolve_one_row(&ctx, &key, &mut held, raw_name_key.as_deref(), raw_guard.as_ref(), &mut local_cache, &mut pending)? {
                    if is_varying {
                        varying.push(form_key);
                    }
                    if has_finish {
                        rows_plain.push((key, held));
                    } else {
                        rows_arc.push((form_key, rank, key, widget_data::model::RowCells::from(held)));
                    }
                }
            }
            drop(raw_guard);
            if let Some(shard) = &raw_shard {
                shard.insert_batch(pending);
            }
            (rows_plain, rows_arc, varying)
        };
        let mut table = Table::new(columns);
        let (by_key, slots) = if let Some(finish) = finish {
            let mut plain = rows_out_plain;
            finish(table.columns(), &mut plain);
            for (key, held) in plain {
                table.push(key, held).map_err(|why| damaged(name, format!("{why:?}")))?;
            }
            (HashMap::with_hasher(crate::chain::FastHash), Vec::new())
        } else if rows_out_arc.len() >= 2048 {
            let mut slots: Vec<(Key, u64)> = Vec::with_capacity(rows_out_arc.len());
            for &(form_key, rank, ..) in &rows_out_arc {
                slots.push((form_key, rank));
            }
            let slots_ref = &slots;
            let (mut by_key, table_res) = std::thread::scope(|scope| {
                let t_keys = scope.spawn(move || {
                    let mut map: HashMap<Key, (u64, usize), crate::chain::FastHash> =
                        HashMap::with_capacity_and_hasher(slots_ref.len(), crate::chain::FastHash);
                    for (at, &(form_key, rank)) in slots_ref.iter().enumerate() {
                        map.insert(form_key, (rank, at));
                    }
                    map
                });
                let mut pushed_ats: Vec<usize> = Vec::new();
                let mut dense_ok = true;
                for (expected, (_, _, key, held)) in rows_out_arc.into_iter().enumerate() {
                    let at = match table.push(key, held) {
                        Ok(at) => at,
                        Err(why) => {
                            let _ = t_keys.join();
                            return (HashMap::with_hasher(crate::chain::FastHash), Err(damaged(name, format!("{why:?}"))));
                        }
                    };
                    if at != expected {
                        if dense_ok {
                            dense_ok = false;
                            pushed_ats.reserve(slots_ref.len());
                            pushed_ats.extend(0..expected);
                        }
                    }
                    if !dense_ok {
                        pushed_ats.push(at);
                    }
                }
                let map = t_keys.join().expect("form by_key worker");
                (map, Ok((dense_ok, pushed_ats)))
            });
            let (dense_ok, pushed_ats) = table_res?;
            if !dense_ok {
                by_key.clear();
                for (&(form_key, rank), at) in slots.iter().zip(pushed_ats) {
                    by_key.insert(form_key, (rank, at));
                }
            }
            (by_key, slots)
        } else {
            let mut by_key: HashMap<Key, (u64, usize), crate::chain::FastHash> =
                HashMap::with_capacity_and_hasher(rows_out_arc.len(), crate::chain::FastHash);
            let mut slots: Vec<(Key, u64)> = Vec::with_capacity(rows_out_arc.len());
            for (form_key, rank, key, held) in rows_out_arc {
                let at = table.push(key, held).map_err(|why| damaged(name, format!("{why:?}")))?;
                by_key.insert(form_key, (rank, at));
                slots.push((form_key, rank));
            }
            (by_key, slots)
        };
        let incremental = !has_finish
            && (matches!(cache_mode, RawCacheMode::Focus | RawCacheMode::ActiveIdeas | RawCacheMode::LeaderCareer | RawCacheMode::ProductionLines)
                || self.naming.is_none_or(|n| n.resolver.is_none_or(|r| !r.varies)));
        let always_varying = self.naming.is_some_and(|n| n.resolver.is_some_and(|r| r.varies))
            && matches!(cache_mode, RawCacheMode::None);
        let cache = FormCache { by_key, slots, varying, incremental, always_varying, last_incremental: false, last_rows_resolved };
        let standing = self.standing();
        Ok((Arc::new(State { table, missing, population }), cache, standing))
    }

    #[expect(clippy::too_many_arguments, reason = "incremental form assembly takes previous state, cache, hour, reader, run, countries and facts")]
    pub fn assemble_incremental(
        self,
        prev_state: &Arc<State>,
        mut prev_cache: FormCache,
        prev_hour: i32,
        reader: &Reader,
        run: RunId,
        countries: Option<&State>,
        facts: &Facts,
    ) -> Result<(Arc<State>, FormCache, Standing), Refusal> {
        if matches!(self.cells, Cells::Picked(_)) {
            return self.assemble_with_cache_lazy(reader, run, CountriesSource::Ready(countries), facts);
        }
        let Cells::Whole(stored) = &self.cells else { unreachable!("a read by rows was assembled whole above") };
        let name = self.registration.name();
        if !prev_cache.incremental
            || self.attrs.is_log()
            || stored.width() != 2
            || (self.uses_identities() && facts.identities.changes_in(prev_hour.min(self.hour), prev_hour.max(self.hour)))
        {
            return self.assemble_with_cache(reader, run, countries, facts);
        }
        let (next_missing, next_population, attrs_changed) = if self.attrs_unchanged_since(prev_hour) {
            (prev_state.missing.clone(), prev_state.population.clone(), false)
        } else {
            let text = |id: u32| reader.text(run, StringId(id));
            let attr_row = self.attrs.find_row(ATTR_KEY).ok_or_else(|| damaged(name, "no attributes row"))?;
            let columns: Vec<Column> = bytes_of(&attr_row[usize::from(ATTR_COLUMNS)])
                .ok_or_else(|| damaged(name, "no columns"))
                .and_then(|bytes| cells::columns_of(bytes).map_err(|why| damaged(name, format!("{why:?}"))))?;
            let mut columns = crate::named::labelled(name, columns, attr_row.get(usize::from(ATTR_LABELS)).and_then(bytes_of).unwrap_or_default(), facts).map_err(|why| damaged(name, why))?;
            self.registration.descriptor().word(&mut columns);
            let columns = with_resolved_columns(columns, self.decl, self.registration, self.naming);
            if columns != prev_state.table.columns() {
                return self.assemble_with_cache(reader, run, countries, facts);
            }
            let missing = match &attr_row[usize::from(ATTR_MISSING)] {
                Cell::Missing(id) => Some(refusal(text(id.0).ok_or_else(|| damaged(name, "a refusal with no text"))?, attr_row.get(usize::from(ATTR_IN_PART)))),
                _ => None,
            };
            let population = bytes_of(&attr_row[usize::from(ATTR_POPULATION)])
                .ok_or_else(|| damaged(name, "no population"))
                .and_then(|bytes| cells::population_of(bytes).map_err(|why| damaged(name, format!("{why:?}"))))?;
            let changed = missing != prev_state.missing || population != prev_state.population;
            (missing, population, changed)
        };
        let skip_rank = (!self.totals).then_some(usize::from(PACKED_RANK));
        let Some(mut dirty) = stored.touched_keys_excluding(prev_hour, skip_rank) else {
            return self.assemble_with_cache(reader, run, countries, facts);
        };
        let rank_changed = !self.totals && stored.column_changed_since(prev_hour, usize::from(PACKED_RANK)).unwrap_or(true);
        if rank_changed {
            let Some(rank_keys) = stored.column_touched_keys_since(prev_hour, usize::from(PACKED_RANK)) else {
                return self.assemble_with_cache(reader, run, countries, facts);
            };
            for form_key in rank_keys {
                if stored.is_live(form_key) && stored.column_number(form_key, usize::from(PACKED_RANK)).is_none() {
                    return Err(damaged(name, "a rank with no number"));
                }
            }
        }
        let rank_moved = rank_changed && !self.by_key;
        if !prev_cache.varying.is_empty() {
            dirty.extend_from_slice(&prev_cache.varying);
        }
        dirty.sort_unstable();
        dirty.dedup();
        if dirty.is_empty() && !rank_moved {
            let standing = self.standing();
            prev_cache.last_incremental = true;
            prev_cache.last_rows_resolved = 0;
            if !attrs_changed {
                return Ok((Arc::clone(prev_state), prev_cache, standing));
            }
            return Ok((
                Arc::new(State { table: prev_state.table.clone(), missing: next_missing, population: next_population }),
                prev_cache,
                standing,
            ));
        }
        let prev_len = prev_state.table.len();
        let mut by_row: HashMap<Key, Vec<u32>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
        if self.totals {
            for k in &dirty {
                by_row.entry(row_of(*k)).or_default().push(column_of(*k));
            }
            if by_row.len() >= prev_len.max(64) {
                return self.assemble_with_cache(reader, run, countries, facts);
            }
        } else if dirty.len().saturating_mul(2) >= prev_len.max(64) {
            return self.assemble_with_cache(reader, run, countries, facts);
        }
        let columns = prev_state.table.columns();
        let at_column: HashMap<&str, usize> = columns.iter().enumerate().map(|(at, column)| (&*column.key, at)).collect();
        let named: Vec<Option<usize>> = COUNTRY_CELLS.iter().map(|key| at_column.get(key).copied().filter(|_| copies_countries(self.decl, self.registration))).collect();
        let lookup = match (named.iter().any(Option::is_some) || self.naming.is_some_and(Naming::needs_countries), countries) {
            (false, _) => None,
            (true, Some(countries)) => Some(Countries::of(countries)),
            (true, None) => return Err(refused(NAMES_UNRESOLVED, format!("{name}: who held each country at the hour was not read"))),
        };
        let keys: Vec<&str> = columns.iter().map(|column| &*column.key).collect();
        let filled = self.naming.map(|naming| (naming, NamedColumns::of(naming, self.registration.descriptor(), &keys, |key| self.registration.descriptor().column(key).is_some_and(|spec| !kept(self.decl, spec)))));
        let (cache_mode, raw_cache_ds) = RawCacheMode::of(name, self.naming);
        let raw_shard = raw_cache_ds.map(|ds| facts.resolved.raw_shard(ds));
        let ctx = ResolveCtx {
            name,
            hour: self.hour,
            naming: self.naming,
            named: &named,
            lookup: lookup.as_ref(),
            filled: filled.as_ref(),
            facts,
            cache_mode,
        };
        let raw_guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
        let mut local_cache: HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
        let mut pending: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
        let mut updates: HashMap<Key, RowUpdate, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
        let mut rows_resolved: u64 = 0;
        if !self.totals {
            let descriptor = self.registration.descriptor();
            let kept_columns: Vec<usize> = columns.iter().enumerate().filter(|(_, column)| descriptor.column(&column.key).is_none_or(|spec| kept(self.decl, spec))).map(|(at, _)| at).collect();
            let mut unpacked_rows: Vec<(Key, Option<(u64, RowKey, Vec<Shown>, Option<crate::chain::RawNameKey>)>)> = Vec::with_capacity(dirty.len());
            for form_key in dirty {
                rows_resolved += 1;
                let mut unpacked: Option<(u64, RowKey, Vec<Shown>, Option<crate::chain::RawNameKey>)> = None;
                stored.visit_row(form_key, |held| -> Result<(), Refusal> {
                    let rank = held.get(usize::from(PACKED_RANK)).and_then(number_of).ok_or_else(|| damaged(name, "a rank with no number"))? as u64;
                    let bytes = held.get(usize::from(PACKED_ROW)).and_then(bytes_of).ok_or_else(|| damaged(name, "a packed row with no bytes"))?;
                    let (key, cells, name_key) = crate::chain::unpack_row_raw(bytes, &kept_columns, columns.len()).map_err(|why| damaged(name, format!("a packed row that does not read: {why:?}")))?;
                    unpacked = Some((rank, key, cells, name_key));
                    Ok(())
                })?;
                unpacked_rows.push((form_key, unpacked));
            }
            if unpacked_rows.len() > 64 {
                drop(raw_guard);
                let chunk_size = unpacked_rows.len().div_ceil(8).max(32);
                let mut chunks = Vec::with_capacity(unpacked_rows.len().div_ceil(chunk_size));
                let mut rest = unpacked_rows;
                while !rest.is_empty() {
                    let take = rest.len().min(chunk_size);
                    let tail = rest.split_off(take);
                    chunks.push(rest);
                    rest = tail;
                }
                let parts = reader.spread(chunks, |chunk| -> Result<_, Refusal> {
                    let guard = raw_shard.as_ref().map(dataset::keyed::RawShard::read);
                    let mut local: HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash> = HashMap::with_hasher(crate::chain::FastHash);
                    let mut pend: Vec<(Box<[u8]>, Option<Arc<[Shown]>>)> = Vec::new();
                    let mut out: Vec<(Key, RowUpdate)> = Vec::with_capacity(chunk.len());
                    for (form_key, unpacked) in chunk {
                        let update = match unpacked {
                            Some((rank, key, mut held, raw_name_key)) => {
                                match resolve_one_row(&ctx, &key, &mut held, raw_name_key.as_deref(), guard.as_ref(), &mut local, &mut pend)? {
                                    Some(varying) => RowUpdate::Alive { rank, key, cells: held, varying },
                                    None => RowUpdate::Dead,
                                }
                            }
                            None => RowUpdate::Dead,
                        };
                        out.push((form_key, update));
                    }
                    Ok((out, pend))
                });
                for part in parts {
                    let (out, pend) = part?;
                    updates.extend(out);
                    pending.extend(pend);
                }
            } else {
                for (form_key, unpacked) in unpacked_rows {
                    let update = match unpacked {
                        Some((rank, key, mut held, raw_name_key)) => {
                            match resolve_one_row(&ctx, &key, &mut held, raw_name_key.as_deref(), raw_guard.as_ref(), &mut local_cache, &mut pending)? {
                                Some(varying) => RowUpdate::Alive { rank, key, cells: held, varying },
                                None => RowUpdate::Dead,
                            }
                        }
                        None => RowUpdate::Dead,
                    };
                    updates.insert(form_key, update);
                }
                drop(raw_guard);
            }
        } else {
            let by_id: HashMap<u32, usize, crate::chain::FastHash> = columns.iter().enumerate().map(|(at, column)| (column_id(&column.key), at)).collect();
            let name_key_col = self.naming.and_then(Naming::key).map(column_id);
            let cell_part_country = self.naming.is_some_and(|n| matches!(n.country.map(|c| c.part), Some(crate::named::Part::Cell(_))));
            for (rid, dirty_cols) in by_row {
                rows_resolved += 1;
                let can_patch_cells = !cell_part_country
                    && prev_cache.by_key.contains_key(&rid)
                    && !prev_cache.varying.contains(&rid)
                    && dirty_cols.iter().all(|&c| c != ROW && c != NAME && Some(c) != name_key_col);
                if can_patch_cells {
                    let (prev_rank, prev_idx) = prev_cache.by_key[&rid];
                    let prev_row = &prev_state.table.rows()[prev_idx];
                    let mut cells = prev_row.cells.as_slice().to_vec();
                    for col in dirty_cols {
                        let Some(&at) = by_id.get(&col) else { continue };
                        let mut cell_out = Shown::Empty;
                        stored.visit_row(cell_key(rid, col), |held| -> Result<(), Refusal> {
                            let status = held.get(usize::from(total_status(0))).and_then(bytes_of).ok_or_else(|| damaged(name, "a total with no status"))?;
                            cell_out = cells::joined(held.get(usize::from(total_number(0))).and_then(number_of), status).map_err(|why| damaged(name, format!("{why:?}")))?;
                            Ok(())
                        })?;
                        cells[at] = cell_out;
                    }
                    updates.insert(rid, RowUpdate::Alive { rank: prev_rank, key: prev_row.key.clone(), cells, varying: false });
                    continue;
                }
                let mut rank: u64 = 0;
                let mut any_live = false;
                let mut row_key: Option<RowKey> = None;
                let mut raw_name_key: Option<Vec<u8>> = None;
                let mut cells = vec![Shown::Empty; columns.len()];
                any_live |= stored.visit_row(cell_key(rid, ROW), |held| -> Result<(), Refusal> {
                    rank = held.get(usize::from(total_number(0))).and_then(number_of).ok_or_else(|| damaged(name, "a rank with no number"))? as u64;
                    Ok(())
                })?;
                any_live |= stored.visit_row(cell_key(rid, NAME), |held| -> Result<(), Refusal> {
                    let status = held.get(usize::from(total_status(0))).and_then(bytes_of).ok_or_else(|| damaged(name, "a total with no status"))?;
                    match cells::joined(held.get(usize::from(total_number(0))).and_then(number_of), status).map_err(|why| damaged(name, format!("{why:?}")))? {
                        Shown::Key(text) => row_key = Some(text),
                        _ => return Err(damaged(name, "a row's name that is not its key")),
                    }
                    Ok(())
                })?;
                if let Some(nk_col) = name_key_col {
                    any_live |= stored.visit_row(cell_key(rid, nk_col), |held| -> Result<(), Refusal> {
                        let bytes = held.get(usize::from(total_status(0))).and_then(bytes_of).ok_or_else(|| damaged(name, "a name key with no bytes"))?;
                        raw_name_key = Some(bytes.to_vec());
                        Ok(())
                    })?;
                }
                for (&col_id, &at) in by_id.iter().filter(|&(&col_id, _)| Some(col_id) != name_key_col) {
                    any_live |= stored.visit_row(cell_key(rid, col_id), |held| -> Result<(), Refusal> {
                        let status = held.get(usize::from(total_status(0))).and_then(bytes_of).ok_or_else(|| damaged(name, "a total with no status"))?;
                        cells[at] = cells::joined(held.get(usize::from(total_number(0))).and_then(number_of), status).map_err(|why| damaged(name, format!("{why:?}")))?;
                        Ok(())
                    })?;
                }
                let update = if !any_live {
                    RowUpdate::Dead
                } else {
                    let key = row_key.ok_or_else(|| damaged(name, "a row with no key"))?;
                    match resolve_one_row(&ctx, &key, &mut cells, raw_name_key.as_deref(), raw_guard.as_ref(), &mut local_cache, &mut pending)? {
                        Some(varying) => RowUpdate::Alive { rank, key, cells, varying },
                        None => RowUpdate::Dead,
                    }
                };
                updates.insert(rid, update);
            }
            drop(raw_guard);
        }
        if let Some(shard) = &raw_shard {
            shard.insert_batch(pending);
        }
        prev_cache.last_incremental = true;
        prev_cache.last_rows_resolved = rows_resolved;
        let in_place = !rank_moved
            && updates.iter().all(|(form_key, upd)| match (upd, prev_cache.by_key.get(form_key)) {
                (RowUpdate::Alive { rank, key, .. }, Some(&(prev_rank, prev_idx))) => {
                    if self.by_key {
                        prev_state.table.rows()[prev_idx].key == *key
                    } else {
                        *rank == prev_rank && prev_state.table.rows()[prev_idx].key == *key
                    }
                }
                (RowUpdate::Dead, None) => true,
                _ => false,
            });
        if in_place {
            let mut table = prev_state.table.clone();
            for (form_key, upd) in updates {
                match upd {
                    RowUpdate::Alive { cells, varying, .. } => {
                        let (_, idx) = prev_cache.by_key[&form_key];
                        table.replace_cells(idx, cells).map_err(|why| damaged(name, format!("{why:?}")))?;
                        if varying && !prev_cache.varying.contains(&form_key) {
                            prev_cache.varying.push(form_key);
                        } else if !varying {
                            prev_cache.varying.retain(|k| *k != form_key);
                        }
                    }
                    RowUpdate::Dead => {
                        prev_cache.varying.retain(|k| *k != form_key);
                    }
                }
            }
            let standing = self.standing();
            return Ok((
                Arc::new(State { table, missing: next_missing, population: next_population }),
                prev_cache,
                standing,
            ));
        }
        let mut combined: Vec<(Key, u64, widget_data::model::Row)> = Vec::with_capacity(prev_len + updates.len());
        for (idx, &(form_key, prev_rank)) in prev_cache.slots.iter().enumerate() {
            if !updates.contains_key(&form_key) {
                let rank = if rank_moved {
                    stored.column_number(form_key, usize::from(PACKED_RANK)).ok_or_else(|| damaged(name, "a rank with no number"))? as u64
                } else {
                    prev_rank
                };
                combined.push((form_key, rank, prev_state.table.rows()[idx].clone()));
            }
        }
        prev_cache.varying.retain(|k| !updates.contains_key(k));
        for (form_key, upd) in updates {
            if let RowUpdate::Alive { rank, key, cells, varying } = upd {
                if varying {
                    prev_cache.varying.push(form_key);
                }
                combined.push((form_key, rank, widget_data::model::Row::new(key, cells)));
            }
        }
        if self.by_key {
            combined.sort_by(|(_, _, a), (_, _, b)| a.key.as_str().cmp(b.key.as_str()));
        } else {
            combined.sort_by_key(|(_, rank, _)| *rank);
        }
        let mut table = Table::new(columns.to_vec());
        prev_cache.by_key.clear();
        prev_cache.by_key.reserve(combined.len());
        prev_cache.slots.clear();
        prev_cache.slots.reserve(combined.len());
        for (form_key, rank, row) in combined {
            let at = table.push(row.key, row.cells).map_err(|why| damaged(name, format!("{why:?}")))?;
            prev_cache.by_key.insert(form_key, (rank, at));
            prev_cache.slots.push((form_key, rank));
        }
        let standing = self.standing();
        Ok((
            Arc::new(State { table, missing: next_missing, population: next_population }),
            prev_cache,
            standing,
        ))
    }

}

fn lookup_raw_cache<'a>(
    raw_guard: Option<&'a dataset::keyed::RawResolved<'_>>,
    local_cache: &'a HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash>,
    bytes: &[u8],
) -> Option<Option<&'a Arc<[Shown]>>> {
    if let Some(hit) = raw_guard.and_then(|cache| cache.get(bytes)) {
        return Some(hit);
    }
    local_cache.get(bytes).map(Option::as_ref)
}

fn cache_insert(
    local_cache: &mut HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash>,
    pending: &mut Vec<(Box<[u8]>, Option<Arc<[Shown]>>)>,
    bytes: &[u8],
    value: Option<Arc<[Shown]>>,
) {
    let boxed: Box<[u8]> = bytes.into();
    local_cache.insert(boxed.clone(), value.clone());
    pending.push((boxed, value));
}

fn resolve_one_row(
    ctx: &ResolveCtx<'_>,
    key: &RowKey,
    held: &mut [Shown],
    raw_name_key: Option<&[u8]>,
    raw_guard: Option<&dataset::keyed::RawResolved<'_>>,
    local_cache: &mut HashMap<Box<[u8]>, Option<Arc<[Shown]>>, crate::chain::FastHash>,
    pending: &mut Vec<(Box<[u8]>, Option<Arc<[Shown]>>)>,
) -> Result<Option<bool>, Refusal> {
    let shared = ctx.lookup.map(|lookup| lookup as &dyn Shared);
    if ctx.cache_mode != RawCacheMode::None
        && let (Some(bytes), Some((naming, filled))) = (raw_name_key, ctx.filled)
    {
        if let Some(lookup) = ctx.lookup.filter(|_| ctx.named.iter().any(Option::is_some)) {
            if key.as_str().split('/').next().is_some_and(|part| crate::named::vacant(part, ctx.hour, &ctx.facts.identities)) {
                return Ok(None);
            }
            lookup.into_row(key, ctx.named, held);
        }
        if filled.holds_no_country(naming, key.as_str(), held, ctx.hour, &ctx.facts.identities) {
            return Ok(None);
        }
        if ctx.cache_mode == RawCacheMode::FactionNames {
            let faction: Option<u64> = key
                .as_str()
                .strip_prefix("faction#")
                .and_then(|rest| rest.split('/').next())
                .and_then(|id| id.parse::<u64>().ok());
            if let Some(faction) = faction {
                let mut stack_buf = [0u8; 256];
                let mut heap_buf: Vec<u8> = Vec::new();
                let cache_key: &[u8] = if 8 + bytes.len() <= stack_buf.len() {
                    stack_buf[..8].copy_from_slice(&faction.to_le_bytes());
                    stack_buf[8..8 + bytes.len()].copy_from_slice(bytes);
                    &stack_buf[..8 + bytes.len()]
                } else {
                    heap_buf.reserve(8 + bytes.len());
                    heap_buf.extend_from_slice(&faction.to_le_bytes());
                    heap_buf.extend_from_slice(bytes);
                    &heap_buf
                };
                if let Some(hit) = lookup_raw_cache(raw_guard, local_cache, cache_key) {
                    filled.fill_pure_cached(naming, key.as_str(), hit.map(|arc| &**arc), held, ctx.hour, ctx.facts, shared);
                    return Ok(Some(false));
                }
                let decoded = NameKey::of(bytes).map_err(|why| damaged(ctx.name, format!("a name key that does not read: {why:?}")))?;
                let cells_arc: Option<Arc<[Shown]>> = dataset::faction_names::of_key(&ctx.facts.definitions, faction, &decoded)
                    .map(|text| Arc::from(vec![Shown::Text(text)]));
                cache_insert(local_cache, pending, cache_key, cells_arc.clone());
                filled.fill_pure_cached(naming, key.as_str(), cells_arc.as_deref(), held, ctx.hour, ctx.facts, shared);
                return Ok(Some(false));
            }
        } else {
            let skip_raw_cache = ctx.cache_mode == RawCacheMode::LeaderCareer
                && bytes.len() >= 4
                && bytes[0] == 5
                && bytes[1] < 128
                && bytes[2] == 0
                && bytes[3] == 0;
            if !skip_raw_cache
                && let Some(hit) = lookup_raw_cache(raw_guard, local_cache, bytes)
            {
                if ctx.cache_mode == RawCacheMode::ActiveIdeas && hit.is_none() {
                    if !ctx.facts.show_hidden {
                        return Ok(None);
                    }
                } else {
                    filled.fill_pure_cached(naming, key.as_str(), hit.map(|arc| &**arc), held, ctx.hour, ctx.facts, shared);
                    return Ok(Some(false));
                }
            }
            let decoded = NameKey::of(bytes).map_err(|why| damaged(ctx.name, format!("a name key that does not read: {why:?}")))?;
            let resolver = naming.resolver.expect("cached dataset has resolver");
            match ctx.cache_mode {
                RawCacheMode::Focus => {
                    let (cells_arc, is_scripted) = match native_politics::focus::resolve_focus(ctx.facts, &decoded, ctx.hour) {
                        Some((found, scripted)) => (Some(Arc::from(found)), scripted),
                        None => (None, false),
                    };
                    if !is_scripted {
                        cache_insert(local_cache, pending, bytes, cells_arc.clone());
                    }
                    filled.fill_pure_cached(naming, key.as_str(), cells_arc.as_deref(), held, ctx.hour, ctx.facts, shared);
                    return Ok(Some(is_scripted));
                }
                RawCacheMode::ActiveIdeas => {
                    if naming.hidden(ctx.facts, Some(&decoded)) {
                        if !ctx.facts.show_hidden {
                            cache_insert(local_cache, pending, bytes, None);
                        }
                        return Ok(None);
                    }
                    let (cells_arc, is_scripted) = match native_politics::ideas::resolve_active_idea(ctx.facts, &decoded, ctx.hour) {
                        Some((found, scripted)) => (Some(Arc::from(found)), scripted),
                        None => (None, false),
                    };
                    if !is_scripted && cells_arc.is_some() {
                        cache_insert(local_cache, pending, bytes, cells_arc.clone());
                    }
                    filled.fill_pure_cached(naming, key.as_str(), cells_arc.as_deref(), held, ctx.hour, ctx.facts, shared);
                    return Ok(Some(is_scripted));
                }
                RawCacheMode::IdeaNames => {
                    let cells_arc: Option<Arc<[Shown]>> = native_politics::ideas::resolve_active_idea(ctx.facts, &decoded, ctx.hour)
                        .map(|(found, _)| Arc::from(found));
                    cache_insert(local_cache, pending, bytes, cells_arc.clone());
                    filled.fill_pure_cached(naming, key.as_str(), cells_arc.as_deref(), held, ctx.hour, ctx.facts, shared);
                    return Ok(Some(false));
                }
                RawCacheMode::LeaderCareer => {
                    let out = (resolver.resolve)(ctx.facts, key.as_str(), Some(&decoded), ctx.hour);
                    let pure = native_land::leader_career::is_pure_key(&decoded);
                    if pure {
                        let cells_arc = match out {
                            Some(dataset::keyed::Named::Cells(found)) => Some(Arc::from(found)),
                            _ => None,
                        };
                        cache_insert(local_cache, pending, bytes, cells_arc.clone());
                        filled.fill_pure_cached(naming, key.as_str(), cells_arc.as_deref(), held, ctx.hour, ctx.facts, shared);
                    } else {
                        let slice = match &out {
                            Some(dataset::keyed::Named::Cells(found)) => Some(found.as_slice()),
                            _ => None,
                        };
                        filled.fill_pure_cached(naming, key.as_str(), slice, held, ctx.hour, ctx.facts, shared);
                    }
                    return Ok(Some(false));
                }
                RawCacheMode::ProductionLines => {
                    let (cells_arc, is_scripted) = match native_production::lines::resolve_line(ctx.facts, &decoded, ctx.hour) {
                        Some((found, scripted)) => (Some(Arc::from(found)), scripted),
                        None => (None, false),
                    };
                    if !is_scripted && cells_arc.is_some() {
                        cache_insert(local_cache, pending, bytes, cells_arc.clone());
                    }
                    filled.fill_pure_cached(naming, key.as_str(), cells_arc.as_deref(), held, ctx.hour, ctx.facts, shared);
                    return Ok(Some(is_scripted));
                }
                RawCacheMode::Pure | RawCacheMode::None | RawCacheMode::FactionNames => {
                    let made: Option<Arc<[Shown]>> = match (resolver.resolve)(ctx.facts, key.as_str(), Some(&decoded), ctx.hour) {
                        Some(dataset::keyed::Named::Cells(found)) => Some(Arc::from(found)),
                        _ => None,
                    };
                    cache_insert(local_cache, pending, bytes, made.clone());
                    filled.fill_pure_cached(naming, key.as_str(), made.as_deref(), held, ctx.hour, ctx.facts, shared);
                    return Ok(Some(false));
                }
            }
        }
    }
    let name_key = raw_name_key
        .map(|bytes| NameKey::of(bytes).map_err(|why| damaged(ctx.name, format!("a name key that does not read: {why:?}"))))
        .transpose()?;
    if ctx.naming.is_some_and(|naming| naming.hidden(ctx.facts, name_key.as_ref())) {
        return Ok(None);
    }
    if let Some(lookup) = ctx.lookup.filter(|_| ctx.named.iter().any(Option::is_some)) {
        if key.as_str().split('/').next().is_some_and(|part| crate::named::vacant(part, ctx.hour, &ctx.facts.identities)) {
            return Ok(None);
        }
        lookup.into_row(key, ctx.named, held);
    }
    if let Some((naming, filled)) = ctx.filled {
        if filled.holds_no_country(naming, key.as_str(), held, ctx.hour, &ctx.facts.identities) {
            return Ok(None);
        }
        filled.fill(naming, key.as_str(), name_key.as_ref(), held, ctx.hour, ctx.facts, shared);
    }
    let varying = ctx.naming.is_some_and(|n| n.resolver.is_some_and(|r| r.varies));
    Ok(Some(varying))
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
                    Shown::Text(TextValue::NotRecorded(dataset::fold::reason("This country was not held at this hour, so its name is not known")))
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

pub fn countries_same_identities(a: &State, b: &State) -> bool {
    let ra = a.table.rows();
    let rb = b.table.rows();
    if ra.len() != rb.len() {
        return false;
    }
    let cols_a = a.table.columns();
    let cols_b = b.table.columns();
    let idx_a = COUNTRY_CELLS.map(|spec| cols_a.iter().position(|c| &*c.key == spec));
    let idx_b = COUNTRY_CELLS.map(|spec| cols_b.iter().position(|c| &*c.key == spec));
    ra.iter().zip(rb).all(|(row_a, row_b)| {
        row_a.key == row_b.key
            && idx_a.iter().zip(&idx_b).all(|(&ia, &ib)| match (ia, ib) {
                (Some(ia), Some(ib)) => row_a.cells[ia] == row_b.cells[ib],
                (None, None) => true,
                _ => false,
            })
    })
}

pub fn countries_identity_digest(state: &State) -> [u8; 32] {
    use widget_data::model::{Codec as _, Writer};
    let cols = state.table.columns();
    let indices = COUNTRY_CELLS.map(|spec| cols.iter().position(|c| &*c.key == spec));
    let mut hasher = blake3::Hasher::new();
    let mut mask = 0u8;
    for (bit, idx) in indices.iter().enumerate() {
        if idx.is_some() {
            mask |= 1u8 << bit;
        }
    }
    hasher.update(&[mask]);
    hasher.update(&(state.table.rows().len() as u64).to_le_bytes());
    let mut w = Writer::default();
    for row in state.table.rows() {
        let key_bytes = row.key.as_str().as_bytes();
        hasher.update(&(key_bytes.len() as u32).to_le_bytes());
        hasher.update(key_bytes);
        for idx in indices.into_iter().flatten() {
            w.bytes.clear();
            row.cells[idx].encode(&mut w);
            hasher.update(&(w.bytes.len() as u32).to_le_bytes());
            hasher.update(&w.bytes);
        }
    }
    *hasher.finalize().as_bytes()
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

pub(crate) struct Replayer {
    reader: Reader,
    line: recording::Line,
    own: recording::Line,
    dir: recording_format::RunDir,
}

pub(crate) fn settle_replayed(fold: &mut Folding, bytes: &mut Vec<u8>) {
    match fold {
        Folding::Chain(fold) => {
            fold.settle();
            fold.settle_day();
            if let Some(keys) = fold.keys_mut() {
                let _ = keys.take_changed();
            }
            if let Some(series) = fold.series() {
                bytes.clear();
                series.take(bytes);
            }
        }
        Folding::Stream(stream) => {
            bytes.clear();
            stream.take(bytes);
            if let Some(keys) = stream.keys_mut() {
                let _ = keys.take_changed();
            }
        }
        Folding::Frozen { .. } | Folding::Off => {}
    }
}

pub(crate) struct ReplayJob<'a> {
    pub(crate) registration: Registration,
    pub(crate) fold: &'a mut Folding,
    pub(crate) from: i32,
    pub(crate) through: i32,
}

impl Replayer {
    pub(crate) fn open(file: &recording_format::RecordingFile, run: recording_format::RunId) -> Result<Replayer, String> {
        Self::open_cached(None, file, run)
    }

    pub(crate) fn open_cached(cached: Option<&Reader>, file: &recording_format::RecordingFile, run: recording_format::RunId) -> Result<Replayer, String> {
        let dir = file.run_dir(run).map_err(|why| format!("the earlier session's run directory does not read: {why}"))?;
        let (reader, line) = crate::logs::opened_cached(cached, file, run)?;
        let alone = recording::Choices { parents: BTreeMap::from([(run, None)]) };
        let own = reader.line(u64::from(run.0), &alone).map_err(|why| why.to_string())?;
        Ok(Replayer { reader, line, own, dir })
    }

    pub(crate) fn dir(&self) -> &recording_format::RunDir {
        &self.dir
    }

    pub(crate) fn reader(&self) -> &Reader {
        &self.reader
    }

    pub(crate) fn opened(&self) -> (Reader, recording::Line) {
        (self.reader.clone(), self.line.clone())
    }

    pub(crate) fn replay_batch(&self, facts: &Facts, jobs: Vec<ReplayJob<'_>>) -> Result<(), String> {
        if jobs.is_empty() {
            return Ok(());
        }
        let mut by_end: BTreeMap<(bool, i32), Vec<ReplayJob<'_>>> = BTreeMap::new();
        for job in jobs {
            if job.from <= job.through {
                by_end.entry((job.from == job.through, job.through)).or_default().push(job);
            }
        }
        let generation = Generation::new(0);
        let mut bytes = Vec::new();
        for ((single, through), group) in by_end {
            if single {
                self.replay_single(facts, &generation, through, group, &mut bytes)?;
            } else {
                self.replay_span(facts, &generation, through, group, &mut bytes)?;
            }
        }
        Ok(())
    }

    fn replay_single(&self, facts: &Facts, generation: &Generation, hour: i32, mut jobs: Vec<ReplayJob<'_>>, bytes: &mut Vec<u8>) -> Result<(), String> {
        let registrations: Vec<Registration> = jobs.iter().map(|job| job.registration).collect();
        let mut driver = Driver::new(&registrations, facts);
        let tables = driver.tables().to_vec();
        let at = At { revision: self.reader.revision(), line: self.own.id, hour };
        let mut batch = self.reader.batch(generation);
        let asks = ask_tables(&mut batch, &at, &tables);
        let mut answers = batch.run(None);
        let read = took(&mut answers, asks).map_err(|why| format!("the earlier hour {hour} does not read: {why:?}"))?;
        let failed = |error: io::Error| format!("the earlier hour {hour} could not be folded again: {error}");
        let mut store = store().map_err(failed)?;
        store.begin_run(hour);
        for table in driver.keyed() {
            store.index(table.index());
        }
        store.begin_hour(hour, &[]).map_err(failed)?;
        let mut work = Work::default();
        let mut slots = vec![Vec::new(); tables.len()];
        for (at_table, ((table, declared, _), took)) in tables.iter().zip(&read).enumerate() {
            fill(&mut store, table.index(), declared, took, &mut slots[at_table], true, &mut work).map_err(failed)?;
        }
        store.clear_run_first();
        store.settle();
        driver.hour_with(hour, false, &store, &mut jobs, |job, at| {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner(job.registration.name()), engine_allocation::labels::Kind::Operator);
            job.fold.hour(at);
        }, || ()).map_err(failed)?;
        for job in &mut jobs {
            let _l = engine_allocation::labels::enter(engine_allocation::labels::owner(job.registration.name()), engine_allocation::labels::Kind::Operator);
            settle_replayed(job.fold, bytes);
        }
        Ok(())
    }

    fn replay_span(&self, facts: &Facts, generation: &Generation, through: i32, jobs: Vec<ReplayJob<'_>>, bytes: &mut Vec<u8>) -> Result<(), String> {
        let all_regs: Vec<Registration> = jobs.iter().map(|job| job.registration).collect();
        let all_driver = Driver::new_serial(&all_regs, facts);
        let tables = all_driver.tables().to_vec();
        let min_from = jobs.iter().map(|job| job.from).min().unwrap_or(through);
        let mut by_from: BTreeMap<i32, Vec<ReplayJob<'_>>> = BTreeMap::new();
        for job in jobs {
            by_from.entry(job.from).or_default().push(job);
        }
        let mut cohorts: Vec<(i32, Driver, Vec<ReplayJob<'_>>)> = by_from
            .into_iter()
            .map(|(from, cohort)| {
                let regs: Vec<Registration> = cohort.iter().map(|job| job.registration).collect();
                (from, Driver::new(&regs, facts), cohort)
            })
            .collect();
        let failed = |hour: i32| move |error: io::Error| format!("the earlier hour {hour} could not be folded again: {error}");
        let mut store = store().map_err(failed(min_from))?;
        store.begin_run(min_from);
        for table in all_driver.keyed() {
            store.index(table.index());
        }
        let mut slots = vec![Vec::new(); tables.len()];
        let mut held = vec![None; tables.len()];
        let mut seen = vec![false; tables.len()];
        let mut rows = vec![None; tables.len()];
        let mut prev_hour: Option<i32> = None;
        let mut work = Work::default();
        for hour in min_from..=through {
            let at = At { revision: self.reader.revision(), line: self.own.id, hour };
            let mut batch = self.reader.batch(generation);
            let asks = ask_tables(&mut batch, &at, &tables);
            let mut answers = batch.run(None);
            let read = took(&mut answers, asks).map_err(|why| format!("the earlier hour {hour} does not read: {why:?}"))?;
            let stepped = match prev_hour {
                Some(from) if from + 1 == hour => Followed::analyse(from, &rows, &read, &held, &seen, false, &mut work)
                    .filter(|moves| Followed::placeable(moves, &read))
                    .map(|moves| step_store(&mut store, &tables, &mut slots, &mut held, &mut seen, hour, &moves, &read, &mut work))
                    .transpose()
                    .map_err(failed(hour))?
                    .is_some(),
                _ => false,
            };
            if !stepped {
                let whole = prev_hour.is_none();
                store.begin_hour(hour, &[]).map_err(failed(hour))?;
                for (at_table, ((table, declared, _), took)) in tables.iter().zip(&read).enumerate() {
                    let filled = fill(&mut store, table.index(), declared, took, &mut slots[at_table], whole, &mut work).map_err(failed(hour))?;
                    if filled.rows {
                        held[at_table] = Some(hour);
                        seen[at_table] = true;
                    }
                }
                if whole {
                    store.clear_run_first();
                }
            }
            rows = read.iter().map(has_rows).collect();
            prev_hour = Some(hour);
            store.settle();
            for (from, driver, cohort) in &mut cohorts {
                if *from <= hour {
                    driver.hour_with(hour, false, &store, cohort, |job, at| {
                        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner(job.registration.name()), engine_allocation::labels::Kind::Operator);
                        job.fold.hour(at);
                    }, || ()).map_err(failed(hour))?;
                    for job in cohort.iter_mut() {
                        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner(job.registration.name()), engine_allocation::labels::Kind::Operator);
                        settle_replayed(job.fold, bytes);
                    }
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn refusal(why: &str, in_part: Option<&Cell>) -> widget_data::missing::Missing {
    match in_part {
        Some(Cell::Value(Scalar::Int(1) | Scalar::Uint(1))) => widget_data::missing::Missing::part(why),
        _ => widget_data::missing::Missing::whole(why),
    }
}
