use std::collections::HashMap;
use std::sync::Arc;

use widget_core::model::{CodecError, Reader, RowKey, Writer};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NameKey {
    Code(u8),
    Hour(i32),
    Id(u64),
    Spelling(Arc<str>),
    Recorded(Arc<str>),
    List(Vec<NameKey>),
}

const CODE: u8 = 0;
const HOUR: u8 = 1;
const ID: u8 = 2;
const SPELLING: u8 = 3;
const RECORDED: u8 = 4;
const LIST: u8 = 5;

impl NameKey {
    pub fn put(&self, w: &mut Writer) {
        match self {
            NameKey::Code(code) => {
                w.u8(CODE);
                w.u8(*code);
            }
            NameKey::Hour(hour) => {
                w.u8(HOUR);
                w.i64(i64::from(*hour));
            }
            NameKey::Id(id) => {
                w.u8(ID);
                w.u64(*id);
            }
            NameKey::Spelling(text) => {
                w.u8(SPELLING);
                w.str(text);
            }
            NameKey::Recorded(text) => {
                w.u8(RECORDED);
                w.str(text);
            }
            NameKey::List(keys) => {
                w.u8(LIST);
                w.list(keys, |w, key| key.put(w));
            }
        }
    }

    pub fn take(r: &mut Reader<'_>) -> Result<NameKey, CodecError> {
        Ok(match r.u8()? {
            CODE => NameKey::Code(r.u8()?),
            HOUR => NameKey::Hour(i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?),
            ID => NameKey::Id(r.u64()?),
            SPELLING => NameKey::Spelling(r.str()?),
            RECORDED => NameKey::Recorded(r.str()?),
            LIST => NameKey::List(r.list(NameKey::take)?),
            tag => return Err(CodecError::BadTag(tag)),
        })
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        self.put(&mut w);
        w.bytes
    }

    pub fn of(bytes: &[u8]) -> Result<NameKey, CodecError> {
        let mut r = Reader::new(bytes);
        let key = NameKey::take(&mut r)?;
        if r.is_done() { Ok(key) } else { Err(CodecError::BadNumber) }
    }

    pub fn code(&self) -> Option<u8> {
        match self {
            NameKey::Code(code) => Some(*code),
            _ => None,
        }
    }

    pub fn hour(&self) -> Option<i32> {
        match self {
            NameKey::Hour(hour) => Some(*hour),
            _ => None,
        }
    }

    pub fn id(&self) -> Option<u64> {
        match self {
            NameKey::Id(id) => Some(*id),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            NameKey::Spelling(text) | NameKey::Recorded(text) => Some(text),
            _ => None,
        }
    }

    pub fn list(&self) -> &[NameKey] {
        match self {
            NameKey::List(keys) => keys,
            other => std::slice::from_ref(other),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    Cells(Vec<widget_core::model::Cell>),
    Country,
    CountryAt { part: String, hour: i32 },
}

#[derive(Default)]
pub struct Keyed {
    keys: HashMap<RowKey, NameKey>,
    changed: Vec<RowKey>,
}

impl Keyed {
    pub fn set(&mut self, row: &RowKey, key: NameKey) {
        if self.keys.get(row) == Some(&key) {
            return;
        }
        self.keys.insert(row.clone(), key);
        self.changed.push(row.clone());
    }

    pub fn get(&self, row: &RowKey) -> Option<&NameKey> {
        self.keys.get(row)
    }

    pub fn take_changed(&mut self) -> Vec<RowKey> {
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable();
        changed.dedup();
        changed
    }

    pub fn forget(&mut self, row: &RowKey) {
        self.keys.remove(row);
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.changed.clear();
    }
}
