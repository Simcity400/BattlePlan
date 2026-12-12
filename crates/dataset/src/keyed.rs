use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use widget_data::model::{Cell, CodecError, Reader, RowKey, Writer};

use crate::handover::{self, Kept};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NameKey {
    Code(u8),
    Hour(i32),
    Id(u64),
    Spelling(Arc<str>),
    Recorded(Arc<str>),
    List(Vec<NameKey>),
    Bytes(Arc<[u8]>),
}

const CODE: u8 = 0;
const HOUR: u8 = 1;
const ID: u8 = 2;
const SPELLING: u8 = 3;
const RECORDED: u8 = 4;
const LIST: u8 = 5;
const BYTES: u8 = 6;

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
            NameKey::Bytes(bytes) => {
                w.u8(BYTES);
                w.list(bytes, |w, byte| w.u8(*byte));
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
            BYTES => NameKey::Bytes(r.list(|r| r.u8())?.into()),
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

    pub fn bytes_of(&self) -> Option<&[u8]> {
        match self {
            NameKey::Bytes(bytes) => Some(bytes),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spelled<'k> {
    Spelling(&'k str),
    Unspelled(u64),
    Unread(&'k str),
}

const UNSPELLED: u8 = 0;
const UNREAD: u8 = 1;

impl<'k> Spelled<'k> {
    pub fn of(found: &'k Result<Option<&'k str>, String>, token: u32) -> Spelled<'k> {
        match found {
            Ok(Some(spelling)) => Spelled::Spelling(spelling),
            Ok(None) => Spelled::Unspelled(u64::from(token)),
            Err(why) => Spelled::Unread(why),
        }
    }

    pub fn key(&self) -> NameKey {
        match self {
            Spelled::Spelling(spelling) => NameKey::Spelling(Arc::from(*spelling)),
            Spelled::Unspelled(token) => NameKey::List(vec![NameKey::Code(UNSPELLED), NameKey::Id(*token)]),
            Spelled::Unread(why) => NameKey::List(vec![NameKey::Code(UNREAD), NameKey::Recorded(Arc::from(*why))]),
        }
    }
}

impl NameKey {
    pub fn spelled(&self) -> Option<Spelled<'_>> {
        match self {
            NameKey::Spelling(spelling) => Some(Spelled::Spelling(spelling)),
            NameKey::List(keys) => match keys.as_slice() {
                [NameKey::Code(UNSPELLED), NameKey::Id(token)] => Some(Spelled::Unspelled(*token)),
                [NameKey::Code(UNREAD), NameKey::Recorded(why)] => Some(Spelled::Unread(why)),
                _ => None,
            },
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    Cells(Vec<widget_data::model::Cell>),
    Country,
    CountryAt { part: String, hour: i32, cells: Vec<widget_data::model::Cell> },
}

#[derive(Debug)]
pub struct SharedKey {
    key: NameKey,
    bytes: OnceLock<Box<[u8]>>,
}

impl PartialEq for SharedKey {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for SharedKey {}

impl SharedKey {
    pub fn new(key: NameKey) -> Arc<Self> {
        Arc::new(Self { key, bytes: OnceLock::new() })
    }

    pub fn key(&self) -> &NameKey {
        &self.key
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes.get_or_init(|| self.key.bytes().into_boxed_slice())
    }
}

#[derive(Clone, Debug)]
struct HeldKey(Arc<SharedKey>);

impl PartialEq for HeldKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.key == other.0.key
    }
}

impl Eq for HeldKey {}

const MAX_INTERNED_KEYS: usize = 2_048;

#[derive(Default)]
pub struct Keyed {
    keys: Kept<u128, (Arc<str>, HeldKey)>,
    changed: BTreeSet<RowKey>,
    intern: HashMap<NameKey, Arc<SharedKey>>,
}

fn row_hash(row: &RowKey) -> u128 {
    let hash = blake3::hash(row.as_str().as_bytes());
    u128::from_le_bytes(hash.as_bytes()[..16].try_into().expect("sixteen bytes"))
}

fn put_keyed((row, key): &(Arc<str>, HeldKey), w: &mut Writer) {
    w.str(row);
    w.bytes.extend_from_slice(key.0.bytes());
}

fn keyed_of(r: &mut Reader<'_>) -> Result<(Arc<str>, HeldKey), CodecError> {
    Ok((r.str()?, HeldKey(SharedKey::new(NameKey::take(r)?))))
}

impl Keyed {
    pub fn intern(&mut self, key: NameKey) -> Arc<SharedKey> {
        if let Some(held) = self.intern.get(&key) {
            return Arc::clone(held);
        }
        if self.intern.len() >= MAX_INTERNED_KEYS {
            self.intern.clear();
        }
        let shared = SharedKey::new(key.clone());
        self.intern.insert(key, Arc::clone(&shared));
        shared
    }

    pub fn set(&mut self, row: &RowKey, key: NameKey) {
        let hash = row_hash(row);
        if self.keys.get(&hash).is_some_and(|(held, was)| **held == *row.as_str() && was.0.key == key) {
            return;
        }
        let shared = self.intern(key);
        self.keys.insert(hash, (Arc::clone(&row.0), HeldKey(shared)));
        self.changed.insert(row.clone());
    }

    pub fn set_shared(&mut self, row: &RowKey, key: &Arc<SharedKey>) {
        let hash = row_hash(row);
        if self.keys.get(&hash).is_some_and(|(held, was)| **held == *row.as_str() && (Arc::ptr_eq(&was.0, key) || was.0.key == key.key)) {
            return;
        }
        self.keys.insert(hash, (Arc::clone(&row.0), HeldKey(Arc::clone(key))));
        self.changed.insert(row.clone());
    }

    pub fn get(&self, row: &RowKey) -> Option<&NameKey> {
        self.keys.get(&row_hash(row)).filter(|(held, _)| **held == *row.as_str()).map(|(_, key)| &key.0.key)
    }

    pub fn get_bytes(&self, row: &RowKey) -> Option<&[u8]> {
        self.keys.get(&row_hash(row)).filter(|(held, _)| **held == *row.as_str()).map(|(_, key)| key.0.bytes())
    }

    pub fn take_changed(&mut self) -> Vec<RowKey> {
        std::mem::take(&mut self.changed).into_iter().collect()
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.changed.clear();
        self.intern.clear();
    }

    pub fn forget(&mut self, row: &RowKey) {
        let hash = row_hash(row);
        if self.keys.get(&hash).is_some_and(|(held, _)| **held == *row.as_str()) {
            self.keys.remove(&hash);
        }
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.keys.retain(|_, (row, _)| keep(row));
    }

    pub fn settle(&mut self) {
        self.keys.settle();
    }

    pub fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.keys.export(handover::KEYS, out, put_keyed)
    }

    pub fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if handover::of(records, handover::KEYS).next().is_none() {
            return Ok(());
        }
        self.keys.import(handover::KEYS, records, keyed_of)
    }

    pub fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.keys.changed(handover::KEYS, out, put_keyed)
    }

    pub fn export_by_key(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.keys.export_by_key(handover::KEYS, out, put_keyed)
    }

    pub fn export_by_key_where(&self, out: &mut dyn FnMut(u128, &[u8]), keep: impl Fn(&str) -> bool) -> bool {
        self.keys.export_by_key_where(handover::KEYS, out, put_keyed, |_, (row, _)| keep(row))
    }

    pub fn import_by_key(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.keys.import_by_key(handover::KEYS, records, keyed_of)
    }

    pub fn changed_by_key(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.keys.changed_by_key(handover::KEYS, out, put_keyed)
    }

    pub fn changed_by_key_where(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>), keep: impl Fn(&str) -> bool) -> bool {
        self.keys.changed_by_key_where(handover::KEYS, out, put_keyed, |_, (row, _)| keep(row))
    }
}

const MAX_RESOLVED_PER_DATASET: usize = 4_096;

#[derive(Debug, Default)]
pub struct Resolved {
    held: RwLock<HashMap<&'static str, HashMap<NameKey, Option<Arc<[Cell]>>>>>,
    raw: RwLock<HashMap<&'static str, HashMap<Box<[u8]>, Option<Arc<[Cell]>>>>>,
}

pub struct RawResolved<'a> {
    guard: std::sync::RwLockReadGuard<'a, HashMap<&'static str, HashMap<Box<[u8]>, Option<Arc<[Cell]>>>>>,
    dataset: &'static str,
}

impl RawResolved<'_> {
    pub fn get(&self, bytes: &[u8]) -> Option<Option<&Arc<[Cell]>>> {
        self.guard.get(self.dataset)?.get(bytes).map(Option::as_ref)
    }
}

impl Resolved {
    pub fn cells(&self, dataset: &'static str, key: &NameKey, resolve: impl FnOnce() -> Option<Vec<Cell>>) -> Option<Arc<[Cell]>> {
        if let Some(held) = self.held.read().unwrap_or_else(PoisonError::into_inner).get(dataset).and_then(|inner| inner.get(key)) {
            return held.clone();
        }
        let made: Option<Arc<[Cell]>> = resolve().map(Arc::from);
        let mut held = self.held.write().unwrap_or_else(PoisonError::into_inner);
        let entries = held.entry(dataset).or_default();
        if entries.len() >= MAX_RESOLVED_PER_DATASET {
            entries.clear();
        }
        entries.insert(key.clone(), made.clone());
        made
    }

    pub fn raw_reader(&self, dataset: &'static str) -> RawResolved<'_> {
        RawResolved { guard: self.raw.read().unwrap_or_else(PoisonError::into_inner), dataset }
    }

    pub fn insert_raw(&self, dataset: &'static str, bytes: &[u8], value: Option<Arc<[Cell]>>) {
        let mut raw = self.raw.write().unwrap_or_else(PoisonError::into_inner);
        let entries = raw.entry(dataset).or_default();
        if entries.len() >= MAX_RESOLVED_PER_DATASET {
            entries.clear();
        }
        entries.insert(bytes.into(), value);
    }

    pub fn clear(&self) {
        self.held.write().unwrap_or_else(PoisonError::into_inner).clear();
        self.raw.write().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn resolved_cells_cache_stays_bounded_and_clears() {
        let cache = Resolved::default();
        let calls = AtomicUsize::new(0);
        for i in 0..(MAX_RESOLVED_PER_DATASET + 32) {
            let key = NameKey::Id(i as u64);
            let got = cache.cells("test", &key, || {
                calls.fetch_add(1, Ordering::Relaxed);
                Some(vec![Cell::Int(i as i64)])
            });
            assert_eq!(got.as_deref(), Some(&[Cell::Int(i as i64)][..]));
        }
        let held_len = cache.held.read().unwrap().get("test").map_or(0, HashMap::len);
        assert!(held_len <= MAX_RESOLVED_PER_DATASET, "resolved cache exceeded bound: {held_len}");
        let last = NameKey::Id((MAX_RESOLVED_PER_DATASET + 31) as u64);
        let before = calls.load(Ordering::Relaxed);
        let _ = cache.cells("test", &last, || {
            calls.fetch_add(1, Ordering::Relaxed);
            Some(vec![Cell::Int(-1)])
        });
        assert_eq!(calls.load(Ordering::Relaxed), before, "recent key is served from cache");
        cache.clear();
        assert!(cache.held.read().unwrap().is_empty());
    }
}
