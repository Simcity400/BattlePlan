use crate::ids::ReasonId;
use crate::ids::StringId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum State {
    Value = 0,
    Missing = 1,
    Unrecorded = 2,
    Absent = 3,
}

impl State {
    pub const fn from_bits(bits: u8) -> State {
        match bits & 3 {
            0 => State::Value,
            1 => State::Missing,
            2 => State::Unrecorded,
            _ => State::Absent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColumnKind {
    Number,
    Bytes,
}

impl ColumnKind {
    pub fn of(kind: replay_data::rows::Kind) -> ColumnKind {
        use replay_data::rows::Kind;
        match kind {
            Kind::U8
            | Kind::I8
            | Kind::U16
            | Kind::I16
            | Kind::U32
            | Kind::I32
            | Kind::U64
            | Kind::I64
            | Kind::Bool
            | Kind::OptionalI32
            | Kind::OptionalU32
            | Kind::OptionalI64
            | Kind::OptionalU64 => ColumnKind::Number,
            Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => ColumnKind::Bytes,
        }
    }

    pub(crate) fn tag(self) -> u8 {
        match self {
            ColumnKind::Number => 0,
            ColumnKind::Bytes => 1,
        }
    }

    pub(crate) fn from_tag(tag: u8) -> Option<ColumnKind> {
        match tag {
            0 => Some(ColumnKind::Number),
            1 => Some(ColumnKind::Bytes),
            _ => None,
        }
    }
}

pub const OPTIONAL_NONE: i64 = i64::MIN;

pub const NONE: ReasonId = StringId(u32::MAX);

pub(crate) fn fit(kind: ColumnKind, cell: Cell<'_>) -> Cell<'_> {
    match (kind, cell) {
        (ColumnKind::Number, Cell::Value(Value::Bytes(bytes))) => match <[u8; 8]>::try_from(bytes) {
            Ok(bits) => Cell::Value(Value::Number(i64::from_le_bytes(bits))),
            Err(_) if bytes.is_empty() => Cell::Missing(NONE),
            Err(_) => cell,
        },
        _ => cell,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Value<'a> {
    Number(i64),
    Bytes(&'a [u8]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cell<'a> {
    Value(Value<'a>),
    Missing(ReasonId),
    Unrecorded,
    Absent,
}

impl<'a> Cell<'a> {
    pub fn number(value: i64) -> Cell<'static> {
        Cell::Value(Value::Number(value))
    }

    pub fn bytes(value: &'a [u8]) -> Cell<'a> {
        Cell::Value(Value::Bytes(value))
    }

    pub fn state(&self) -> State {
        match self {
            Cell::Value(_) => State::Value,
            Cell::Missing(_) => State::Missing,
            Cell::Unrecorded => State::Unrecorded,
            Cell::Absent => State::Absent,
        }
    }

    pub fn owned(&self) -> OwnedCell {
        match *self {
            Cell::Value(Value::Number(value)) => OwnedCell::Number(value),
            Cell::Value(Value::Bytes(value)) => OwnedCell::Bytes(value.to_vec()),
            Cell::Missing(reason) => OwnedCell::Missing(reason),
            Cell::Unrecorded => OwnedCell::Unrecorded,
            Cell::Absent => OwnedCell::Absent,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OwnedCell {
    Number(i64),
    Bytes(Vec<u8>),
    Missing(ReasonId),
    Unrecorded,
    Absent,
}

impl OwnedCell {
    pub fn as_cell(&self) -> Cell<'_> {
        match self {
            OwnedCell::Number(value) => Cell::Value(Value::Number(*value)),
            OwnedCell::Bytes(value) => Cell::Value(Value::Bytes(value)),
            OwnedCell::Missing(reason) => Cell::Missing(*reason),
            OwnedCell::Unrecorded => Cell::Unrecorded,
            OwnedCell::Absent => Cell::Absent,
        }
    }

    pub fn state(&self) -> State {
        self.as_cell().state()
    }
}

pub(crate) fn reason_slot(reason: ReasonId) -> i64 {
    i64::from(reason.0)
}

pub(crate) fn reason_of(slot: i64) -> ReasonId {
    StringId(u32::try_from(slot).unwrap_or(u32::MAX))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Birth {
    At(crate::ids::Hour),
    BeforeStretch,
}

impl Birth {
    pub fn alive_value(self, run_first: crate::ids::Hour) -> i64 {
        match self {
            Birth::BeforeStretch => 0,
            Birth::At(hour) => i64::from(hour) - i64::from(run_first) + 1,
        }
    }

    pub fn from_number(value: i64, run_first: crate::ids::Hour) -> Option<Birth> {
        match value {
            0 => Some(Birth::BeforeStretch),
            value if value > 0 => crate::ids::Hour::try_from(i64::from(run_first) + value - 1).ok().map(Birth::At),
            _ => None,
        }
    }

    pub fn of(cell: Cell<'_>, run_first: crate::ids::Hour) -> Option<Birth> {
        match cell {
            Cell::Value(Value::Number(value)) => Birth::from_number(value, run_first),
            _ => None,
        }
    }
}
