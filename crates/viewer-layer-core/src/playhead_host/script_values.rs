use super::{Entry, at_hour::HourTables, lock, views::{held_fields, prefix, view::{self, HeadFailure}}};
use playhead::{changes::Changes, lane::Lane, pages::TableWritten};
use replay_columnar::{manifest::Status, state::Kind, store::{ColumnState, Value}, unit::BLOCK};
use replay_data::{Hour, rows::{Field, List, Opaque, TableId, TableRows}, scope::CaptureMode};
use replay_frame::frame::{KeyedNumber, KeyedNumbers, SharedView, TableView, cells_rows_of};
use std::{collections::BTreeSet, io, sync::{Arc, Mutex}};

#[cfg(test)]
mod tests;

pub(super) const TABLE: TableId = TableId::ScriptVariableValues;

enum Standing<T> {
    Recorded(T),
    NotRecorded,
    Withheld(String),
}

pub(super) struct ExactColumns {
    table: TableId,
    entry: Arc<Entry>,
    written: TableWritten,
    lane: Mutex<Option<Option<Lane>>>,
}

impl ExactColumns {
    pub(super) fn new(entry: &Arc<Entry>, table: TableId, written: TableWritten) -> Self {
        Self { table, entry: Arc::clone(entry), written, lane: Mutex::new(Some(None)) }
    }

    pub(super) fn release(&self) {
        *lock(&self.lane) = None;
    }

    pub(super) fn bytes(&self) -> usize {
        lock(&self.lane).as_ref().and_then(Option::as_ref).map_or(0, |lane| lane.held().total())
    }

    fn at<T>(&self, hour: Hour, columns: &[usize], keep: bool, read: impl FnOnce(&Lane) -> io::Result<T>) -> io::Result<Standing<T>> {
        match &self.written {
            TableWritten::Withheld(reason) => return Ok(Standing::Withheld(reason.clone())),
            TableWritten::Damaged(reason) => return Err(io::Error::other(reason.clone())),
            TableWritten::Unwritten => return Ok(Standing::NotRecorded),
            TableWritten::Written => {}
        }
        let pieces = self.entry.playhead().timeline().pieces();
        let Some(piece) = pieces.get(pieces.partition_point(|piece| piece.last < hour)).filter(|piece| piece.first <= hour) else { return Ok(Standing::NotRecorded) };
        let pages = self.entry.pages();
        let table = self.table.index();
        if let Some(reason) = pages.withheld_at(piece.run, table, hour) {
            return Ok(Standing::Withheld(reason.to_owned()));
        }
        let mut held = lock(&self.lane);
        let held = held.as_mut().ok_or_else(|| io::Error::other("the playback column was released"))?;
        let mut lane = held.take().filter(|lane| lane.run() == piece.run && lane.declared().0 == columns)
            .map_or_else(|| Lane::new(Arc::clone(pages), piece.run, table, columns, true), Ok)?;
        if lane.head() != Some(hour) {
            let first = pages.runs()[piece.run].first_hour;
            let block = |at| (i64::from(at) - i64::from(first)) / i64::from(BLOCK);
            if lane.head().is_some_and(|at| at < hour && block(at) == block(hour)) {
                let mut changes = Changes::default();
                lane.fetch_through(hour)?;
                if lane.step(hour, &mut changes)? != hour {
                    return Err(io::Error::other("the recorded columns did not reach the requested hour"));
                }
                lane.retire_into(&mut Vec::new());
                if keep {
                    changes.inserted().keys().unwrap_or_default().iter().try_for_each(|&key| self.table.check_key(key))?;
                }
            } else {
                lane.seek(hour)?;
                if keep {
                    lane.cells().rows().filter_map(|slot| lane.cells().key(slot)).try_for_each(|key| self.table.check_key(key))?;
                }
            }
        }
        let value = read(&lane);
        *held = keep.then_some(lane);
        value.map(Standing::Recorded)
    }

    pub(super) fn snapshot(&self, hour: Hour, fields: u64, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) -> (SharedView, Option<HeadFailure>) {
        order.clear();
        let (rows, failure, sampled) = self.snapshot_with(hour, fields, |lane| {
            order_rows(lane, keys, order);
            cells_rows_of(self.table, &lane.view(), order, lane.format(), fields)
        });
        let width = self.entry.kinds()[self.table.index()].len();
        (held_fields(SharedView::from(rows).with_sampled_at(sampled), fields, width), failure)
    }

    fn snapshot_with(&self, hour: Hour, fields: u64, decode: impl FnOnce(&Lane) -> io::Result<TableRows>) -> (TableView, Option<HeadFailure>, Option<Hour>) {
        let width = self.entry.kinds()[self.table.index()].len();
        let columns: Vec<_> = (0..width).filter(|&column| column >= 64 || fields & (1 << column) != 0).collect();
        let capture = self.entry.capture.get().copied();
        let (view, failure, sampled) = match self.at(hour, &columns, false, |lane| {
            let (status, sample) = lane.status();
            let (view, failure) = view::make_rows(self.table, status, capture, |reason| reason_at(lane, reason), || decode(lane));
            Ok((view, failure, sample))
        }) {
            Ok(Standing::Recorded(answer)) => answer,
            Ok(Standing::Withheld(reason)) => (TableView::Unavailable { reason }, None, None),
            Ok(Standing::NotRecorded) => (view::make_rows(self.table, Status::NotRecorded, capture, |_| unreachable!(), || unreachable!()).0, None, None),
            Err(error) => {
                let (view, failure) = view::failed_rows(self.table, error);
                (view, failure, None)
            }
        };
        let sampled = sampled.filter(|_| matches!(view, TableView::Complete(_)));
        (view, failure, sampled)
    }

    pub(super) fn decoded(&self, hour: Hour, fields: u64, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) -> (TableView, view::Made) {
        order.clear();
        let mut untold = 0;
        let (rows, failure, _) = self.snapshot_with(hour, fields, |lane| {
            order_rows(lane, keys, order);
            let keys: Vec<_> = order.iter().map(|&(key, _)| key).collect();
            let columns = lane.view();
            self.table.rows_from_wire(&keys, &mut |at, column| {
                let Some(&kind) = columns.kinds().get(column) else { return Ok(Field::NotRecorded) };
                if column < 64 && fields & (1 << column) == 0 {
                    return Ok(view::zero(kind));
                }
                let value = columns.value(column, order[at].1);
                match value {
                    Value::Missing if !matches!(kind, Kind::OptionalI32 | Kind::OptionalI64 | Kind::OptionalU32 | Kind::OptionalU64) => Ok(Field::NotRecorded),
                    Value::Text(id) => Ok(columns.string(id).map_or_else(|| {
                        untold += 1;
                        Field::NotRecorded
                    }, Field::Bytes)),
                    value => replay_frame::frame::value_field(kind, value, |id| columns.string(id), lane.format()),
                }
            })
        });
        (rows, view::Made { rows: order.len(), failure: failure.map(|failure| failure.kind), untold })
    }
}

fn order_rows(lane: &Lane, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) {
    let add = |slot| {
        if let Some(key) = lane.cells().key(slot).filter(|&key| keys.is_none_or(|keys| keys.contains(&prefix(key)))) {
            order.push((key, slot));
        }
    };
    match lane.read_rows() {
        Some(slots) => slots.iter().copied().for_each(add),
        None => lane.cells().rows().for_each(add),
    }
    order.sort_unstable();
}

enum CachedNumber {
    Complete { alive: recording::AliveRef<'static>, value: recording::ColumnRef<'static>, has_unrecorded: bool },
    NotRecorded,
    Unavailable(String),
}

pub(super) struct ReaderScriptValues {
    reader: recording::Reader,
    asker: recording::Asker,
    line: recording::Line,
    kinds: Vec<Kind>,
    capture: Option<CaptureMode>,
    declared: bool,
    cached: Option<(recording::Revision, Hour, CachedNumber)>,
    #[cfg(test)]
    batches: u64,
}

impl ReaderScriptValues {
    fn new(tables: &HourTables) -> Self {
        let reader = tables.reader().clone();
        let asker = reader.kept_asker();
        let line = tables.line().clone();
        let kinds = tables.kinds().get(TABLE.index()).cloned().unwrap_or_default();
        let capture = tables.capture();
        Self {
            reader,
            asker,
            line,
            kinds,
            capture,
            declared: false,
            cached: None,
            #[cfg(test)]
            batches: 0,
        }
    }

    fn declare(&mut self) {
        if self.declared {
            return;
        }
        let table = recording::TableId::from(TABLE);
        let mut interest = vec![recording::Interest { column: recording::ColumnId { table, field: recording::Field::Alive }, keys: recording::Keys::All }];
        if !self.kinds.is_empty() {
            interest.push(recording::Interest { column: recording::ColumnId { table, field: recording::Field::Value(0) }, keys: recording::Keys::All });
        }
        self.asker.declare(&self.line, &interest);
        self.declared = true;
    }

    fn release(&mut self) {
        self.cached = None;
        if self.declared {
            self.asker.declare(&self.line, &[]);
            self.declared = false;
        }
    }

    fn load(&mut self, hour: Hour) -> &CachedNumber {
        let revision = self.reader.revision();
        if !matches!(&self.cached, Some((rev, at, _)) if *rev == revision && *at == hour) {
            self.cached = None;
            self.declare();
            let state = self.fetch(revision, hour);
            self.cached = Some((revision, hour, state));
        }
        &self.cached.as_ref().expect("cached just populated").2
    }

    fn fetch(&mut self, revision: recording::Revision, hour: Hour) -> CachedNumber {
        let table = recording::TableId::from(TABLE);
        let at = recording::At { revision, line: self.line.id, hour };
        let generation = recording::Generation::new(0);
        let mut batch = self.reader.batch(&generation);
        let alive_slot = batch.alive(&at, table, recording::Keys::All);
        let value_slot = (!self.kinds.is_empty()).then(|| batch.column(&at, recording::ColumnId { table, field: recording::Field::Value(0) }, recording::Keys::All));
        #[cfg(test)]
        {
            self.batches += 1;
        }
        let mut answers = batch.run(None);
        let alive = answers.take(alive_slot);
        let value = value_slot.map(|slot| answers.take(slot));
        let alive = match alive {
            Ok(alive) => alive,
            Err(recording::Refusal::Gap(_)) => return CachedNumber::NotRecorded,
            Err(refusal) => return CachedNumber::Unavailable(format!("{refusal:?}")),
        };
        match &alive.standing {
            recording::Standing::NotRecorded(_) => CachedNumber::NotRecorded,
            recording::Standing::Unavailable(why) | recording::Standing::Withheld(why) => CachedNumber::Unavailable(why.to_string()),
            recording::Standing::Truncated { missing } => CachedNumber::Unavailable(format!("truncated ({missing} missing rows)")),
            recording::Standing::Complete => {
                let Some(value) = value else {
                    return CachedNumber::Unavailable("value_raw was not recorded".to_owned());
                };
                match value {
                    Ok(value) => {
                        let has_unrecorded = value.values.any_unrecorded(&alive.keys);
                        CachedNumber::Complete { alive: alive.keys.detach(), value: value.values.detach(), has_unrecorded }
                    }
                    Err(recording::Refusal::Gap(_)) => CachedNumber::NotRecorded,
                    Err(refusal) => CachedNumber::Unavailable(format!("{refusal:?}")),
                }
            }
        }
    }

    fn read_number(&mut self, hour: Hour, key: Option<u128>) -> KeyedNumber {
        match self.load(hour) {
            CachedNumber::NotRecorded => KeyedNumber::NotRecorded,
            CachedNumber::Unavailable(why) if why.starts_with("truncated (") => KeyedNumber::Unavailable(format!("hour {hour} {TABLE:?} is {why}")),
            CachedNumber::Unavailable(why) => unavailable(hour, why),
            CachedNumber::Complete { alive, value, has_unrecorded } => {
                let not_recorded = || unavailable(hour, &"value_raw was not recorded");
                if *has_unrecorded {
                    return not_recorded();
                }
                let Some(key) = key else { return KeyedNumber::Value(None) };
                let Some(ordinal) = alive.ordinal(key).filter(|&ord| alive.born(ord).is_some()) else { return KeyedNumber::Value(None) };
                match value.at(ordinal) {
                    recording::Cell::Value(recording::Scalar::Int(bits)) => KeyedNumber::Value(Some(bits)),
                    recording::Cell::Value(recording::Scalar::Uint(bits)) => KeyedNumber::Value(Some(bits as i64)),
                    recording::Cell::Value(recording::Scalar::Bool(flag)) => KeyedNumber::Value(Some(i64::from(flag))),
                    recording::Cell::Value(recording::Scalar::Bytes(_)) | recording::Cell::Missing(_) | recording::Cell::Unrecorded | recording::Cell::Absent => not_recorded(),
                }
            }
        }
    }

    fn snapshot(&mut self, hour: Hour, fields: u64, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) -> (SharedView, Option<HeadFailure>) {
        let width = self.kinds.len();
        let revision = self.reader.revision();
        let reuse_cached = width == 1 && matches!(&self.cached, Some((rev, at, CachedNumber::Complete { .. })) if *rev == revision && *at == hour);
        let (view, failure) = if reuse_cached {
            let Some((_, _, CachedNumber::Complete { alive, value, .. })) = self.cached.as_ref() else { unreachable!() };
            let cols = [value.clone()];
            view::make_rows(TABLE, Status::Complete, self.capture, |_| String::new(), || rows_from_planes(alive, &cols, &self.kinds, fields, keys, order))
        } else {
            self.cached = None;
            let table = recording::TableId::from(TABLE);
            let at = recording::At { revision, line: self.line.id, hour };
            let generation = recording::Generation::new(0);
            let mut batch = self.reader.batch(&generation);
            let alive_slot = batch.alive(&at, table, recording::Keys::All);
            let col_slots: Vec<_> = (0..width)
                .map(|column| {
                    let wanted = column >= 64 || fields & (1 << column) != 0;
                    wanted.then(|| batch.column(&at, recording::ColumnId { table, field: recording::Field::Value(column as u16) }, recording::Keys::All))
                })
                .collect();
            let mut answers = batch.run(None);
            match answers.take(alive_slot) {
                Err(recording::Refusal::Gap(_)) => view::make_rows(TABLE, Status::NotRecorded, self.capture, |_| unreachable!(), || unreachable!()),
                Err(refusal) => (TableView::Unavailable { reason: format!("hour {hour} {TABLE:?} cannot be read: {refusal:?}") }, None),
                Ok(alive) => match &alive.standing {
                    recording::Standing::NotRecorded(_) => view::make_rows(TABLE, Status::NotRecorded, self.capture, |_| unreachable!(), || unreachable!()),
                    recording::Standing::Unavailable(why) | recording::Standing::Withheld(why) => (TableView::Unavailable { reason: why.to_string() }, None),
                    recording::Standing::Complete | recording::Standing::Truncated { .. } => {
                        let mut cols = Vec::with_capacity(width);
                        let mut failed = None;
                        for slot in col_slots {
                            match slot {
                                None => cols.push(None),
                                Some(slot) => match answers.take(slot) {
                                    Ok(col) => cols.push(Some(col.values)),
                                    Err(refusal) => {
                                        failed = Some(refusal);
                                        break;
                                    }
                                },
                            }
                        }
                        if let Some(refusal) = failed {
                            (TableView::Unavailable { reason: format!("hour {hour} {TABLE:?} cannot be read: {refusal:?}") }, None)
                        } else {
                            let status = match alive.standing {
                                recording::Standing::Truncated { missing } => Status::Truncated { missing },
                                _ => Status::Complete,
                            };
                            view::make_rows(TABLE, status, self.capture, |_| String::new(), || rows_from_optional_planes(&alive.keys, &cols, &self.kinds, fields, keys, order))
                        }
                    }
                },
            }
        };
        (held_fields(SharedView::from(view), fields, width), failure)
    }
}

fn rows_from_planes(alive: &recording::AliveRef<'_>, cols: &[recording::ColumnRef<'_>], kinds: &[Kind], fields: u64, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) -> io::Result<TableRows> {
    let wrapped: Vec<Option<recording::ColumnRef<'_>>> = cols.iter().cloned().map(Some).collect();
    rows_from_optional_planes(alive, &wrapped, kinds, fields, keys, order)
}

fn rows_from_optional_planes(alive: &recording::AliveRef<'_>, cols: &[Option<recording::ColumnRef<'_>>], kinds: &[Kind], fields: u64, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) -> io::Result<TableRows> {
    order.clear();
    let read_check = cols.iter().flatten().next();
    for ordinal in 0..alive.ordinals() as u32 {
        if alive.born(ordinal).is_none() || read_check.is_some_and(|col| !col.read(ordinal)) {
            continue;
        }
        let key = alive.key(ordinal).ok_or_else(|| io::Error::other(format!("{TABLE:?} is held without keys")))?;
        if keys.is_none_or(|keys| keys.contains(&prefix(key))) {
            order.push((key, ordinal));
        }
    }
    order.sort_unstable();
    let row_keys: Vec<u128> = order.iter().map(|&(key, _)| key).collect();
    let order = &*order;
    TABLE.rows_from_wire(&row_keys, &mut |row, column| {
        let &kind = kinds.get(column).ok_or_else(|| io::Error::other(format!("{TABLE:?} has no column {column}")))?;
        if column < 64 && fields & (1 << column) == 0 {
            return Ok(view::zero(kind));
        }
        let Some(col) = cols.get(column).and_then(Option::as_ref) else { return Ok(Field::NotRecorded) };
        Ok(plane_field(kind, col.at(order[row].1)))
    })
}

fn plane_field(kind: Kind, cell: recording::Cell<'_>) -> Field<'_> {
    match cell {
        recording::Cell::Value(recording::Scalar::Bytes(bytes)) => {
            let slice = match bytes {
                std::borrow::Cow::Borrowed(slice) => slice,
                std::borrow::Cow::Owned(_) => &[],
            };
            match kind {
                Kind::Bytes => Field::Bytes(slice),
                Kind::U32List => Field::U32List(List::Encoded(slice)),
                Kind::U64List => Field::U64List(List::Encoded(slice)),
                Kind::Opaque => Field::Opaque(Opaque::Encoded(slice, replay_data::FORMAT_VERSION)),
                _ => Field::NotRecorded,
            }
        }
        recording::Cell::Value(scalar) => {
            let bits = match scalar {
                recording::Scalar::Int(v) => v as u64,
                recording::Scalar::Uint(v) => v,
                recording::Scalar::Bool(v) => u64::from(v),
                recording::Scalar::Bytes(_) => 0,
            };
            match kind {
                Kind::U8 => Field::U8(bits as u8),
                Kind::I8 => Field::I8(bits as u8 as i8),
                Kind::Bool => Field::Bool(bits != 0),
                Kind::U16 => Field::U16(bits as u16),
                Kind::I16 => Field::I16(bits as u16 as i16),
                Kind::U32 => Field::U32(bits as u32),
                Kind::I32 => Field::I32(bits as u32 as i32),
                Kind::U64 => Field::U64(bits),
                Kind::I64 => Field::I64(bits as i64),
                Kind::OptionalI32 => Field::OptionalI32(Some(bits as u32 as i32)),
                Kind::OptionalU32 => Field::OptionalU32(Some(bits as u32)),
                Kind::OptionalI64 => Field::OptionalI64(Some(bits as i64)),
                Kind::OptionalU64 => Field::OptionalU64(Some(bits)),
                Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => Field::NotRecorded,
            }
        }
        recording::Cell::Missing(_) => match kind {
            Kind::OptionalI32 => Field::OptionalI32(None),
            Kind::OptionalU32 => Field::OptionalU32(None),
            Kind::OptionalI64 => Field::OptionalI64(None),
            Kind::OptionalU64 => Field::OptionalU64(None),
            _ => Field::NotRecorded,
        },
        recording::Cell::Unrecorded | recording::Cell::Absent => Field::NotRecorded,
    }
}

pub(super) enum ScriptValues {
    Playhead(Box<ExactColumns>),
    Reader(Box<Mutex<ReaderScriptValues>>),
}

impl ScriptValues {
    pub(super) fn new(entry: &Arc<Entry>, written: TableWritten) -> Self {
        Self::Playhead(Box::new(ExactColumns::new(entry, TABLE, written)))
    }

    pub(super) fn reading(tables: HourTables) -> Self {
        Self::Reader(Box::new(Mutex::new(ReaderScriptValues::new(&tables))))
    }

    #[cfg(test)]
    pub(super) fn reader_batches(&self) -> u64 {
        match self {
            Self::Playhead(_) => 0,
            Self::Reader(state) => lock(state).batches,
        }
    }

    pub(super) fn bytes(&self) -> usize {
        match self {
            Self::Playhead(columns) => columns.bytes(),
            Self::Reader(_) => 0,
        }
    }

    pub(super) fn release(&self) {
        match self {
            Self::Playhead(columns) => columns.release(),
            Self::Reader(state) => lock(state).release(),
        }
    }

    pub(super) fn snapshot(&self, hour: Hour, fields: u64, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) -> (SharedView, Option<HeadFailure>) {
        match self {
            Self::Playhead(columns) => columns.snapshot(hour, fields, keys, order),
            Self::Reader(state) => lock(state).snapshot(hour, fields, keys, order),
        }
    }
}

impl KeyedNumbers for ScriptValues {
    fn read(&self, hour: Hour, key: Option<u128>) -> KeyedNumber {
        let columns = match self {
            Self::Playhead(columns) => columns,
            Self::Reader(state) => return lock(state).read_number(hour, key),
        };
        match columns.at(hour, &[0], true, |lane| match lane.status().0 {
            Status::NotRecorded => Ok(KeyedNumber::NotRecorded),
            Status::Unavailable { reason } => Err(io::Error::other(reason_at(lane, reason))),
            Status::Truncated { missing } => Ok(KeyedNumber::Unavailable(format!("hour {hour} {TABLE:?} is truncated ({missing} missing rows)"))),
            Status::Complete => number(lane, key),
        }) {
            Ok(Standing::Recorded(answer)) => answer,
            Ok(Standing::NotRecorded) => KeyedNumber::NotRecorded,
            Ok(Standing::Withheld(reason)) => unavailable(hour, &reason),
            Err(error) => unavailable(hour, &error),
        }
    }
}

pub(super) struct RequiredScriptValues(pub(super) Arc<ScriptValues>);

impl KeyedNumbers for RequiredScriptValues {
    fn read(&self, hour: Hour, key: Option<u128>) -> KeyedNumber {
        match self.0.read(hour, key) {
            KeyedNumber::NotRecorded => KeyedNumber::Unavailable(format!("hour {hour} {TABLE:?} is not recorded")),
            value => value,
        }
    }
}

fn unavailable(hour: Hour, reason: &dyn std::fmt::Display) -> KeyedNumber {
    KeyedNumber::Unavailable(format!("hour {hour} {TABLE:?} is unavailable: {reason}"))
}

fn reason_at(lane: &Lane, reason: u32) -> String {
    lane.reason().map_or_else(|| format!("reason {reason}, whose text the recording did not name here"), |text| String::from_utf8_lossy(text).into_owned())
}

fn number(lane: &Lane, key: Option<u128>) -> io::Result<KeyedNumber> {
    let cells = lane.cells();
    let not_recorded = || io::Error::other("value_raw was not recorded");
    let Some(ColumnState::Number { unrecorded, .. }) = cells.column(0).filter(|_| lane.reads() == [0]) else {
        return Err(not_recorded());
    };
    if unrecorded.as_ref().is_some_and(|bits| bits.ones().any(|slot| cells.live().get(slot))) {
        return Err(not_recorded());
    }
    let Some(slot) = key.and_then(|key| cells.find(key)) else { return Ok(KeyedNumber::Value(None)) };
    let Value::Number(value) = cells.value(0, slot) else { return Err(not_recorded()) };
    Ok(KeyedNumber::Value(Some(value as i64)))
}
