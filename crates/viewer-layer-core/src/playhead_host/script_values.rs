use super::{at_hour::HourTables, lock, views::{held_fields, prefix, view::{self, HeadFailure}}};
use replay_columnar::{manifest::Status, state::Kind};
use replay_data::{Hour, rows::{Field, List, Opaque, TableId, TableRows}, scope::CaptureMode};
use replay_frame::frame::{KeyedNumber, KeyedNumbers, SharedView, TableView};
use std::{collections::BTreeSet, io, sync::{Arc, Mutex}};

pub(super) const TABLE: TableId = TableId::ScriptVariableValues;

enum CachedNumber {
    Complete { alive: recording::AliveRef<'static>, value: recording::ColumnRef<'static>, has_unrecorded: bool },
    NotRecorded,
    Unavailable(String),
}

struct ReaderScriptValues {
    reader: recording::Reader,
    asker: recording::Asker,
    line: recording::Line,
    kinds: Vec<Kind>,
    capture: Option<CaptureMode>,
    declared: bool,
    cached: Option<(recording::Revision, Hour, CachedNumber)>,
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

pub(super) struct ScriptValues(Mutex<ReaderScriptValues>);

impl ScriptValues {
    pub(super) fn reading(tables: HourTables) -> Self {
        Self(Mutex::new(ReaderScriptValues::new(&tables)))
    }

    pub(super) fn release(&self) {
        lock(&self.0).release();
    }

    pub(super) fn snapshot(&self, hour: Hour, fields: u64, keys: Option<&BTreeSet<u64>>, order: &mut Vec<(u128, u32)>) -> (SharedView, Option<HeadFailure>) {
        lock(&self.0).snapshot(hour, fields, keys, order)
    }
}

impl KeyedNumbers for ScriptValues {
    fn read(&self, hour: Hour, key: Option<u128>) -> KeyedNumber {
        lock(&self.0).read_number(hour, key)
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
