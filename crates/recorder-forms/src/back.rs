use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;

use dataset::level::{Held, Population};
use dataset::stream::{Decoder, Kind};
use dataset::keyed::NameKey;
use dataset::{Facts, Instance, Registration, Seed, State};
use recording::{AliveAt, Answers, At, Batch, Carried, CarriedAt, Cell, ColumnAt, ColumnId, Field, Keys, LogAt, Reader, Refusal, RunId, Scalar, Slot, Standing, StringId, TableId};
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

pub(crate) struct HourAsk<'r> {
    hour: i32,
    tables: Vec<TableAsk<'r>>,
    slots: Option<Slot<ColumnAt<'r>>>,
}

pub(crate) struct HourRead<'r> {
    pub(crate) tables: Vec<Took<'r>>,
    pub(crate) slots: Option<ColumnAt<'r>>,
}

pub(crate) fn ask_hour<'r>(batch: &mut Batch<'r>, at: &At, tables: &[(RecordedTable, Vec<usize>, bool)], slots: Option<recording::FormId>) -> HourAsk<'r> {
    HourAsk { hour: at.hour, tables: ask_tables(batch, at, tables), slots: slots.map(|form| batch.column(at, ColumnId { table: TableId::Carry(form), field: Field::Value(0) }, Keys::All)) }
}

pub(crate) fn took_hour<'r>(answers: &mut Answers<'r>, ask: HourAsk<'r>) -> Result<(i32, HourRead<'r>), Refusal> {
    let tables = took(answers, ask.tables)?;
    let slots = match ask.slots.map(|slot| answers.take(slot)) {
        None | Some(Err(Refusal::Refused { .. })) => None,
        Some(Ok(slots)) => Some(slots),
        Some(Err(refusal)) => return Err(refusal),
    };
    Ok((ask.hour, HourRead { tables, slots }))
}

pub struct Rows<'r> {
    driver: Driver,
    asked: Vec<(Registration, Instance)>,
    before: Option<HourAsk<'r>>,
    at: HourAsk<'r>,
}

impl<'r> Rows<'r> {
    pub fn plan(batch: &mut Batch<'r>, reader: &Reader, asked: &[(Registration, &Instance)], facts: &Facts, before: Option<&At>, at: &At) -> Rows<'r> {
        let registrations: Vec<Registration> = asked.iter().map(|(registration, _)| *registration).collect();
        let driver = Driver::new(&registrations, facts);
        let slots = reader.form(recording_writer::transpose::ROWS);
        let before = before.map(|before| ask_hour(batch, before, driver.tables(), slots));
        let now = ask_hour(batch, at, driver.tables(), slots);
        Rows { driver, asked: asked.iter().map(|(registration, instance)| (*registration, (*instance).clone())).collect(), before, at: now }
    }

    pub fn hours(&self) -> u32 {
        1 + u32::from(self.before.is_some())
    }

    pub fn assemble(self, answers: &mut Answers<'r>, facts: &Facts) -> Result<Vec<Assembled>, Refusal> {
        let asked: Vec<Registration> = self.asked.iter().map(|(registration, _)| *registration).collect();
        let (folds, settled, standings) = self.settle(answers, facts)?;
        Ok(folds
            .into_iter()
            .zip(settled)
            .zip(standings)
            .zip(&asked)
            .map(|(((fold, settled), standing), registration)| match fold {
                Folding::Chain(fold) => match fold.fault() {
                    Some(why) => Assembled::Fault(why.to_owned()),
                    None => Assembled::Table { state: fold.state(), standing },
                },
                Folding::Stream(_) => match settled.fault {
                    Some(why) => Assembled::Fault(why),
                    None => Assembled::Readings { held: settled.population.state.into_iter().filter(|(_, held)| *held != Held::Absent).collect(), standing },
                },
                Folding::Off => Assembled::Fault(format!("{} was not opened", registration.name())),
            })
            .collect())
    }

    pub fn logged(self, answers: &mut Answers<'r>, facts: &Facts) -> Result<Vec<Result<Vec<dataset::log::Entry>, String>>, Refusal> {
        let asked: Vec<Registration> = self.asked.iter().map(|(registration, _)| *registration).collect();
        let (folds, settled, _) = self.settle(answers, facts)?;
        Ok(folds
            .into_iter()
            .zip(settled)
            .zip(&asked)
            .map(|((fold, settled), registration)| match (fold, settled.fault) {
                (_, Some(why)) => Err(why),
                (Folding::Stream(_), None) if registration.streams() == Some(Kind::Log) => Ok(settled.entries),
                _ => Err(format!("{} is not a log", registration.name())),
            })
            .collect())
    }

    fn settle(self, answers: &mut Answers<'r>, facts: &Facts) -> Result<(Vec<Folding>, Vec<Settled>, Vec<Standing>), Refusal> {
        let Rows { mut driver, asked, before, at } = self;
        let tables = driver.tables().to_vec();
        let before = match before {
            Some(ask) => Some(took_hour(answers, ask)?),
            None => None,
        };
        let (hour, now) = took_hour(answers, at)?;
        let mut store = store().map_err(|error| refused(NOT_ASSEMBLED, error.to_string()))?;
        let mut folds: Vec<Folding> = asked.iter().map(|(registration, instance)| Folding::open(*registration, instance, facts)).collect();
        let mut settled: Vec<Settled> = asked.iter().map(|(registration, _)| Settled { log: registration.streams() == Some(Kind::Log), ..Settled::default() }).collect();
        let mut slots: Vec<HashMap<u128, u32>> = vec![HashMap::new(); tables.len()];
        store.begin_run(before.as_ref().map_or(hour, |(first, _)| *first));
        let mut fed = |store: &mut Store, step: i32, read: &HourRead<'r>, first: bool| -> io::Result<()> {
            store.begin_hour(step, &[])?;
            for (((table, columns, _), held), slots) in tables.iter().zip(&read.tables).zip(&mut slots) {
                fill(store, table.index(), columns, held, slots, read.slots.as_ref(), first)?;
            }
            store.settle();
            let mut refs: Vec<&mut Folding> = folds.iter_mut().collect();
            driver.hour(step, first, store, &mut refs)?;
            for (fold, settled) in folds.iter_mut().zip(&mut settled) {
                settled.hour(fold, step, first)?;
            }
            Ok(())
        };
        let mut steps = Vec::with_capacity(2);
        if let Some((step, read)) = &before {
            steps.push((*step, read, true));
        }
        steps.push((hour, &now, before.is_none()));
        for (step, read, first) in steps {
            fed(&mut store, step, read, first).map_err(|error| refused(NOT_ASSEMBLED, format!("the hour {step} could not be assembled from its rows: {error}")))?;
        }
        let standings = asked.iter().map(|(registration, _)| standing_of(registration.inputs().iter().filter_map(|input| tables.iter().position(|(table, ..)| *table == input.table)).map(|at| (tables[at].0, &now.tables[at])))).collect();
        Ok((folds, settled, standings))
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

fn recorded_slot(recorded: &ColumnAt<'_>, alive: &AliveAt<'_>, table: usize, key: u128) -> Option<u32> {
    let ordinal = alive.keys.ordinal(key)?;
    number_of(&recorded.values.get(recording_writer::transpose::row_key(table, u64::from(ordinal)))).and_then(|slot| u32::try_from(slot).ok())
}

pub(crate) fn fill(store: &mut Store, index: usize, declared: &[usize], read: &Took<'_>, slots: &mut HashMap<u128, u32>, recorded: Option<&ColumnAt<'_>>, whole: bool) -> io::Result<()> {
    let read = match read {
        Err(reason) => {
            let reason = store.intern(reason.as_bytes())?;
            return store.status(index, Status::Unavailable { reason }, true, None, false);
        }
        Ok(held) => held,
    };
    let status = match read.standing() {
        Standing::Complete => Status::Complete,
        Standing::Truncated { missing } => Status::Truncated { missing: *missing },
        Standing::NotRecorded(_) => Status::NotRecorded,
        Standing::Unavailable(reason) | Standing::Withheld(reason) => Status::Unavailable { reason: store.intern(reason.as_bytes())? },
    };
    store.status(index, status, true, None, false)?;
    if !matches!(status, Status::Complete | Status::Truncated { .. }) {
        return Ok(());
    }
    let (alive, columns) = match read {
        Read::Table(alive, columns) => (alive, columns),
        Read::Log(log) => return append(store, index, declared, log),
    };
    let gone: Vec<(u128, u32)> = slots.iter().filter(|(key, _)| alive.keys.get(**key).is_none()).map(|(&key, &slot)| (key, slot)).collect();
    for (key, slot) in gone {
        store.table(index)?.delete(slot)?;
        slots.remove(&key);
    }
    let mut born: Vec<u32> = Vec::new();
    let mut unplaced: Vec<u128> = Vec::new();
    for (key, _) in alive.keys.iter() {
        if slots.contains_key(&key) {
            continue;
        }
        match recorded.and_then(|recorded| recorded_slot(recorded, alive, index, key)) {
            Some(slot) => {
                store.table(index)?.insert_at(slot, key)?;
                slots.insert(key, slot);
                born.push(slot);
            }
            None => unplaced.push(key),
        }
    }
    for key in unplaced {
        let slot = store.table(index)?.insert(key)?;
        slots.insert(key, slot);
        born.push(slot);
    }
    born.sort_unstable();
    for (&column, answer) in declared.iter().zip(columns) {
        let kind = store.kinds(index)[column];
        for (key, cell) in answer.values.iter() {
            let Some(&slot) = slots.get(&key) else { continue };
            let Some(value) = stored(store, kind, &cell)? else { continue };
            if !whole && born.binary_search(&slot).is_err() && store.table_state(index).is_some_and(|state| state.value(column, slot) == value) {
                continue;
            }
            store.table(index)?.put_value(slot, column, value)?;
        }
    }
    if matches!(status, Status::Truncated { .. }) {
        let mut read: Vec<u32> = match columns.first() {
            Some(first) => slots.iter().filter(|(key, _)| first.values.ordinal(**key).is_some_and(|ordinal| first.values.read(ordinal))).map(|(_, &slot)| slot).collect(),
            None => slots.values().copied().collect(),
        };
        read.sort_unstable();
        let mut table = store.table(index)?;
        table.read_rows(&read)?;
        if !whole {
            table.read_done();
        }
    }
    Ok(())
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
        let name_key = self.naming.and_then(Naming::key).map(column_id);
        let key_field = usize::from(if self.totals { total_status(0) } else { 0 });
        let mut rows: BTreeMap<Key, (u64, Option<RowKey>, Vec<Shown>, Option<NameKey>)> = BTreeMap::new();
        for at in 0.. {
            let Some((key, held)) = cells.body.row(at) else { break };
            let row = rows.entry(row_of(key)).or_insert_with(|| (0, None, vec![Shown::Empty; columns.len()], None));
            let column = column_of(key);
            if Some(column) == name_key {
                let bytes = bytes_of(&held[key_field]).ok_or_else(|| damaged(name, "a name key with no bytes"))?;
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
