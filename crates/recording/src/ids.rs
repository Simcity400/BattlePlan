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
    Value(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ColumnId {
    pub table: TableId,
    pub field: Field,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Carry {
    None,
    Local,
    Union,
    Add,
    Concatenate,
    Continue,
}

pub const SPAN_FROM: u16 = 0;

pub const SPAN_BEGAN: u16 = 1;

pub const SPAN_VALUES: u16 = 2;
