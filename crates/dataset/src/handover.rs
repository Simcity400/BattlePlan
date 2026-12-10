use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use widget_data::model::{CodecError, Reader, Writer};

use crate::stream::{Dark, Reading};
use crate::stream_out::Light;

pub const SHOWN: u8 = 0;
pub const SERIES: u8 = 1;
pub const HISTORY: u8 = 2;
pub const LOG: u8 = 3;
pub const KEYS: u8 = 4;
pub const OWN: u8 = 8;

const SHIFT: u32 = 120;
pub const LOW: u128 = (1 << SHIFT) - 1;

pub fn key(part: u8, low: u128) -> u128 {
    assert!(low <= LOW, "a handed-over record's key {low:#x} is wider than the 120 bits a part holds");
    (u128::from(part) << SHIFT) | low
}

pub fn part(key: u128) -> u8 {
    (key >> SHIFT) as u8
}

pub fn low(key: u128) -> u128 {
    key & LOW
}

pub fn of(records: &[(u128, Vec<u8>)], part: u8) -> impl Iterator<Item = (u128, &[u8])> + '_ {
    records.iter().filter(move |(key, _)| self::part(*key) == part).map(|(key, bytes)| (low(*key), bytes.as_slice()))
}

pub fn claimed(records: &[(u128, Vec<u8>)], parts: &[u8]) -> Result<(), String> {
    match records.iter().find(|(key, _)| !parts.contains(&part(*key))) {
        Some((key, _)) => Err(format!("a handed-over record belongs to part {} of the state, which this fold does not keep", part(*key))),
        None => Ok(()),
    }
}

pub fn read<T>(what: &str, bytes: &[u8], f: impl FnOnce(&mut Reader<'_>) -> Result<T, CodecError>) -> Result<T, String> {
    let mut r = Reader::new(bytes);
    let value = f(&mut r).map_err(|why| format!("the handed-over {what} does not read: {why}"))?;
    if r.is_done() { Ok(value) } else { Err(format!("the handed-over {what} has bytes past its end")) }
}

pub fn bytes(f: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::default();
    f(&mut w);
    w.bytes
}

pub trait StateKey: Sized + Copy {
    fn put(self, w: &mut Writer);
    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError>;
}

impl StateKey for u8 {
    fn put(self, w: &mut Writer) {
        w.u8(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.u8()
    }
}

impl StateKey for u32 {
    fn put(self, w: &mut Writer) {
        w.u64(u64::from(self));
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
    }
}

impl StateKey for u64 {
    fn put(self, w: &mut Writer) {
        w.u64(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.u64()
    }
}

impl StateKey for u128 {
    fn put(self, w: &mut Writer) {
        w.uv(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.uv()
    }
}

impl StateKey for i32 {
    fn put(self, w: &mut Writer) {
        w.i64(i64::from(self));
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
    }
}

impl StateKey for i64 {
    fn put(self, w: &mut Writer) {
        w.i64(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.i64()
    }
}

macro_rules! tuple_key {
    ($($name:ident $at:tt),+) => {
        impl<$($name: StateKey),+> StateKey for ($($name,)+) {
            fn put(self, w: &mut Writer) {
                $(self.$at.put(w);)+
            }

            fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
                Ok(($($name::take(r)?,)+))
            }
        }
    };
}

tuple_key!(A 0, B 1);
tuple_key!(A 0, B 1, C 2);
tuple_key!(A 0, B 1, C 2, D 3);
tuple_key!(A 0, B 1, C 2, D 3, E 4);

struct KeptTold<K, V> {
    next: u64,
    was: BTreeMap<K, Option<(u64, V)>>,
}

pub struct Kept<K, V> {
    map: BTreeMap<K, (u64, V)>,
    fresh: BTreeSet<K>,
    gone: BTreeMap<K, u64>,
    next: u64,
    told: Option<KeptTold<K, V>>,
}

impl<K: StateKey + Ord + Debug, V: Clone + PartialEq> Default for Kept<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: StateKey + Ord + Debug, V: Clone + PartialEq> Kept<K, V> {
    pub fn new() -> Self {
        Self { map: BTreeMap::new(), fresh: BTreeSet::new(), gone: BTreeMap::new(), next: 1, told: None }
    }

    fn touch(&mut self, key: K) {
        if let Some(told) = &mut self.told {
            told.was.entry(key).or_insert_with(|| self.map.get(&key).cloned());
        }
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key).map(|(_, value)| value)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.map.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> + '_ {
        self.map.iter().map(|(key, (_, value))| (key, value))
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> + '_ {
        self.map.keys()
    }

    pub fn range<R: std::ops::RangeBounds<K>>(&self, range: R) -> impl DoubleEndedIterator<Item = (&K, &V)> + '_ {
        self.map.range(range).map(|(key, (_, value))| (key, value))
    }

    fn born(&mut self, key: K) -> u64 {
        match self.gone.remove(&key) {
            Some(handle) => handle,
            None => {
                self.fresh.insert(key);
                0
            }
        }
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        match self.map.get_mut(&key) {
            Some((handle, held)) => {
                if *held == value {
                    return Some(value);
                }
                if let Some(told) = &mut self.told {
                    let handle = *handle;
                    told.was.entry(key).or_insert_with(|| Some((handle, held.clone())));
                }
                Some(std::mem::replace(held, value))
            }
            None => {
                if let Some(told) = &mut self.told {
                    told.was.entry(key).or_insert(None);
                }
                let handle = self.born(key);
                self.map.insert(key, (handle, value));
                None
            }
        }
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        if !self.map.contains_key(key) {
            return None;
        }
        self.touch(*key);
        self.map.get_mut(key).map(|(_, value)| value)
    }

    pub fn get_or_insert_with(&mut self, key: K, value: impl FnOnce() -> V) -> &mut V {
        self.touch(key);
        if !self.map.contains_key(&key) {
            let handle = self.born(key);
            self.map.insert(key, (handle, value()));
        }
        &mut self.map.get_mut(&key).expect("held").1
    }

    pub fn remove(&mut self, key: &K) -> Option<V> {
        if !self.map.contains_key(key) {
            return None;
        }
        self.touch(*key);
        self.fresh.remove(key);
        let (handle, value) = self.map.remove(key)?;
        if handle != 0 {
            self.gone.insert(*key, handle);
        }
        Some(value)
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&K, &V) -> bool) {
        let gone: Vec<K> = self.map.iter().filter(|(key, (_, value))| !keep(key, value)).map(|(key, _)| *key).collect();
        for key in gone {
            self.remove(&key);
        }
    }

    pub fn clear(&mut self) {
        let gone: Vec<K> = self.map.keys().copied().collect();
        for key in gone {
            self.remove(&key);
        }
    }

    pub fn settle(&mut self) {
        self.gone.clear();
        for key in std::mem::take(&mut self.fresh) {
            if let Some((handle, _)) = self.map.get_mut(&key)
                && *handle == 0
            {
                *handle = self.next;
                self.next += 1;
            }
        }
    }

    fn put_record(key: &K, value: &V, put: &impl Fn(&V, &mut Writer), w: &mut Writer) {
        w.bytes.clear();
        key.put(w);
        put(value, w);
    }

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8]), put: impl Fn(&V, &mut Writer)) -> bool {
        if !self.fresh.is_empty() {
            return false;
        }
        let mut w = Writer::default();
        w.u64(self.next);
        out(self::key(part, 0), w.bytes.as_slice());
        for (key, (handle, value)) in &self.map {
            Self::put_record(key, value, &put, &mut w);
            out(self::key(part, u128::from(*handle)), w.bytes.as_slice());
        }
        true
    }

    pub fn stable_key(key: &K) -> u128 {
        Self::stable(key)
    }

    fn stable(key: &K) -> u128 {
        let mut hash: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        for byte in bytes(|w| key.put(w)) {
            hash ^= u128::from(byte);
            hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
        }
        hash & LOW
    }

    pub fn export_by_key(&self, part: u8, out: &mut dyn FnMut(u128, &[u8]), put: impl Fn(&V, &mut Writer)) -> bool {
        self.export_by_key_where(part, out, put, |_, _| true)
    }

    pub fn export_by_key_where(&self, part: u8, out: &mut dyn FnMut(u128, &[u8]), put: impl Fn(&V, &mut Writer), keep: impl Fn(&K, &V) -> bool) -> bool {
        if !self.fresh.is_empty() {
            return false;
        }
        let mut w = Writer::default();
        for (key, (_, value)) in self.map.iter().filter(|(key, (_, value))| keep(key, value)) {
            Self::put_record(key, value, &put, &mut w);
            out(self::key(part, Self::stable(key)), w.bytes.as_slice());
        }
        true
    }

    pub fn import_by_key(&mut self, part: u8, records: &[(u128, Vec<u8>)], take: impl Fn(&mut Reader<'_>) -> Result<V, CodecError>) -> Result<(), String> {
        if !self.map.is_empty() || self.next != 1 {
            return Err("a kept map is handed over only into a freshly opened fold".to_owned());
        }
        for (_, record) in of(records, part) {
            let (key, value) = read("kept entry", record, |r| Ok((K::take(r)?, take(r)?)))?;
            if self.map.contains_key(&key) {
                return Err(format!("the handed-over map holds entry {key:?} twice"));
            }
            self.insert(key, value);
        }
        self.settle();
        Ok(())
    }

    pub fn changed_by_key(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>), put: impl Fn(&V, &mut Writer)) -> bool {
        self.changed_by_key_where(part, out, put, |_, _| true)
    }

    pub fn changed_by_key_where(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>), put: impl Fn(&V, &mut Writer), keep: impl Fn(&K, &V) -> bool) -> bool {
        if !self.fresh.is_empty() {
            return false;
        }
        let Some(told) = self.told.replace(KeptTold { next: self.next, was: BTreeMap::new() }) else {
            return false;
        };
        let mut w_now = Writer::default();
        let mut w_before = Writer::default();
        for (key, was) in told.was {
            let before = was.as_ref().map(|(_, value)| value).filter(|value| keep(&key, value));
            let now = self.map.get(&key).map(|(_, value)| value).filter(|value| keep(&key, value));
            if before == now {
                continue;
            }
            match (before, now) {
                (Some(before), Some(now)) => {
                    Self::put_record(&key, before, &put, &mut w_before);
                    Self::put_record(&key, now, &put, &mut w_now);
                    if w_before.bytes != w_now.bytes {
                        out(self::key(part, Self::stable(&key)), Some(w_now.bytes.as_slice()));
                    }
                }
                (None, Some(now)) => {
                    Self::put_record(&key, now, &put, &mut w_now);
                    out(self::key(part, Self::stable(&key)), Some(w_now.bytes.as_slice()));
                }
                (Some(_), None) => out(self::key(part, Self::stable(&key)), None),
                (None, None) => {}
            }
        }
        true
    }

    fn packed(&self, put: &impl Fn(&V, &mut Writer)) -> Vec<u8> {
        bytes(|w| {
            w.usize(self.map.len());
            for (key, (_, value)) in &self.map {
                key.put(w);
                put(value, w);
            }
        })
    }

    pub fn export_packed(&self, part: u8, out: &mut dyn FnMut(u128, &[u8]), put: impl Fn(&V, &mut Writer)) -> bool {
        if !self.fresh.is_empty() {
            return false;
        }
        if !self.map.is_empty() {
            out(self::key(part, 0), self.packed(&put).as_slice());
        }
        true
    }

    pub fn import_packed(&mut self, part: u8, records: &[(u128, Vec<u8>)], take: impl Fn(&mut Reader<'_>) -> Result<V, CodecError>) -> Result<(), String> {
        if !self.map.is_empty() || self.next != 1 {
            return Err("a kept map is handed over only into a freshly opened fold".to_owned());
        }
        let mut seen = false;
        for (low, record) in of(records, part) {
            if low != 0 || seen {
                return Err("the handed-over packed map holds unexpected records".to_owned());
            }
            seen = true;
            let entries = read("packed map", record, |r| {
                let count = r.usize()?;
                let mut entries = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    entries.push((K::take(r)?, take(r)?));
                }
                Ok(entries)
            })?;
            for (key, value) in entries {
                if self.map.contains_key(&key) {
                    return Err(format!("the handed-over map holds entry {key:?} twice"));
                }
                self.insert(key, value);
            }
        }
        self.settle();
        self.told = None;
        Ok(())
    }

    pub fn changed_packed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>), put: impl Fn(&V, &mut Writer)) -> bool {
        if !self.fresh.is_empty() {
            return false;
        }
        let Some(told) = self.told.replace(KeptTold { next: self.next, was: BTreeMap::new() }) else {
            return false;
        };
        let dirty = told.was.iter().any(|(key, was)| was.as_ref().map(|(_, value)| value) != self.map.get(key).map(|(_, value)| value));
        if dirty {
            let packed = (!self.map.is_empty()).then(|| self.packed(&put));
            out(self::key(part, 0), packed.as_deref());
        }
        true
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)], take: impl Fn(&mut Reader<'_>) -> Result<V, CodecError>) -> Result<(), String> {
        if !self.map.is_empty() || self.next != 1 {
            return Err("a kept map is handed over only into a freshly opened fold".to_owned());
        }
        let mut next = None;
        let mut map = BTreeMap::new();
        let mut handles = BTreeSet::new();
        for (low, record) in of(records, part) {
            if low == 0 {
                if next.replace(read("map header", record, |r| r.u64())?).is_some() {
                    return Err("the handed-over map holds two headers".to_owned());
                }
                continue;
            }
            let handle = u64::try_from(low).map_err(|_| format!("a handed-over entry's handle {low} is out of range"))?;
            let (key, value) = read("map entry", record, |r| Ok((K::take(r)?, take(r)?)))?;
            if !handles.insert(handle) || map.insert(key, (handle, value)).is_some() {
                return Err(format!("the handed-over map holds entry {key:?} or handle {handle} twice"));
            }
        }
        let next = next.ok_or_else(|| "the handed-over map holds no header".to_owned())?;
        if handles.last().is_some_and(|&last| last >= next) {
            return Err(format!("the handed-over map gives out handles up to {next}, and holds a later one"));
        }
        self.map = map;
        self.gone.clear();
        self.next = next;
        self.told = None;
        Ok(())
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>), put: impl Fn(&V, &mut Writer)) -> bool {
        if !self.fresh.is_empty() {
            return false;
        }
        let Some(told) = self.told.replace(KeptTold { next: self.next, was: BTreeMap::new() }) else {
            return false;
        };
        let mut w = Writer::default();
        let mut prev = Writer::default();
        if told.next != self.next {
            w.u64(self.next);
            out(self::key(part, 0), Some(w.bytes.as_slice()));
        }
        for (key, was) in told.was {
            let now = self.map.get(&key);
            match (was, now) {
                (Some((before, value)), Some((handle, held))) if before == *handle => {
                    if value != *held {
                        Self::put_record(&key, held, &put, &mut w);
                        Self::put_record(&key, &value, &put, &mut prev);
                        if w.bytes != prev.bytes {
                            out(self::key(part, u128::from(*handle)), Some(w.bytes.as_slice()));
                        }
                    }
                }
                (was, now) => {
                    if let Some((before, _)) = was {
                        out(self::key(part, u128::from(before)), None);
                    }
                    if let Some((handle, held)) = now {
                        Self::put_record(&key, held, &put, &mut w);
                        out(self::key(part, u128::from(*handle)), Some(w.bytes.as_slice()));
                    }
                }
            }
        }
        true
    }
}

#[derive(Default)]
pub struct Scalars {
    told: Option<Vec<u8>>,
}

impl Scalars {
    pub fn import(&mut self) {
        self.told = None;
    }

    pub fn changed(&mut self, key: u128, now: Vec<u8>, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let Some(was) = self.told.as_mut() else {
            self.told = Some(now);
            return false;
        };
        if was.as_slice() != now.as_slice() {
            out(key, Some(now.as_slice()));
            *was = now;
        }
        true
    }
}

pub fn light(w: &mut Writer, light: &Light) {
    match light {
        Light::Never => w.u8(0),
        Light::Lit => w.u8(1),
        Light::Dark(dark) => {
            w.u8(if matches!(dark, Dark::Gap(_)) { 2 } else { 3 });
            w.str(dark.reason());
        }
    }
}

pub fn light_of(r: &mut Reader<'_>) -> Result<Light, CodecError> {
    Ok(match r.u8()? {
        0 => Light::Never,
        1 => Light::Lit,
        2 => Light::Dark(Dark::Gap(r.str()?)),
        3 => Light::Dark(Dark::Blind(r.str()?)),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

pub fn reading(w: &mut Writer, reading: &Reading) {
    match reading {
        Reading::Value(value) => {
            w.u8(0);
            w.i64(*value);
        }
        Reading::AtLeast(value, why) => {
            w.u8(1);
            w.i64(*value);
            w.str(why);
        }
        Reading::Missing(why) => {
            w.u8(2);
            w.str(why);
        }
    }
}

pub fn reading_of(r: &mut Reader<'_>) -> Result<Reading, CodecError> {
    Ok(match r.u8()? {
        0 => Reading::Value(r.i64()?),
        1 => Reading::AtLeast(r.i64()?, r.str()?),
        2 => Reading::Missing(r.str()?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}
