pub type Hour = i32;

pub type Key = u128;

pub type Ordinal = u32;

pub const HOURS_A_YEAR: Hour = 8_760;

pub const HOURS_A_DAY: Hour = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FormId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StringId(pub u32);

pub type ReasonId = StringId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TableId {
    Recorded(u16),
    Form(FormId),
    Carry(FormId),
}

impl TableId {
    pub fn recorded(&self) -> Option<replay_data::rows::TableId> {
        match *self {
            TableId::Recorded(id) => replay_data::rows::TableId::try_from(id).ok(),
            TableId::Form(_) | TableId::Carry(_) => None,
        }
    }
}

impl From<replay_data::rows::TableId> for TableId {
    fn from(table: replay_data::rows::TableId) -> Self {
        TableId::Recorded(table as u16)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Alive,
    Read,
    Slot,
    Value(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ColumnId {
    pub table: TableId,
    pub field: Field,
}

pub fn year_of(first: Hour, hour: Hour) -> u32 {
    u32::try_from((hour - first).div_euclid(HOURS_A_YEAR)).unwrap_or(0)
}
