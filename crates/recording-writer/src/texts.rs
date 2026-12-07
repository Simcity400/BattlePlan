use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::io;

#[derive(Default)]
struct FastHash(u64);

impl Hasher for FastHash {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0 ^ 0xcbf29ce484222325u64;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        self.0 = h;
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = i;
    }
    #[inline]
    fn write_u128(&mut self, i: u128) {
        let lo = i as u64;
        let hi = (i >> 64) as u64;
        self.0 = lo.wrapping_mul(0x517c_c1b7_2722_0a95) ^ hi.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type FastBuild = BuildHasherDefault<FastHash>;

use recording_format::{Carry, Cell, Class, ColumnKind, FormDecl, FormKind, FormRegistry, Key, Ordinal, Refresh, RunWriter, Seed, TableId, TableSpec};
use replay_columnar::store::{Store, Value};

pub const TEXTS: &str = "recorder.texts";

pub const REASON: u16 = u16::MAX;

pub fn text_key(table: usize, column: u16, ordinal: u32) -> Key {
    ((table as Key) << 96) | (Key::from(column) << 64) | Key::from(ordinal)
}

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

fn hash_text(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[derive(Debug)]
pub struct Texts {
    table: u32,
    first: HashMap<u64, u32, FastBuild>,
    collisions: Vec<(u64, u32)>,
    duplicate: Vec<bool>,
    known: HashSet<Key, FastBuild>,
    next: u32,
}

impl Texts {
    pub fn spec(forms: &mut FormRegistry<'_>) -> TableSpec {
        let form = forms.form(FormDecl { name: TEXTS.to_owned(), kind: FormKind::Points, carry: Carry::None, seed: Seed::Run, carry_table: true });
        TableSpec::state(TableId::Carry(form), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)])
    }

    pub fn declared(table: u32) -> Texts {
        Texts { table, first: HashMap::default(), collisions: Vec::new(), duplicate: Vec::new(), known: HashSet::default(), next: 0 }
    }

    pub fn seed_known(&mut self, run: &mut RunWriter) -> io::Result<()> {
        let table = run.state(self.table).ok_or_else(|| invalid("the recorder's text ids are held as a log"))?;
        self.known.clear();
        for ordinal in 0..table.keys() as Ordinal {
            if table.is_alive(ordinal)
                && let Some(key) = table.key(ordinal)
            {
                self.known.insert(key);
            }
        }
        Ok(())
    }

    fn find(&self, store: &Store, hash: u64, text: &[u8]) -> Option<u32> {
        let strings = store.strings();
        if let Some(&id) = self.first.get(&hash) {
            if strings.get(id) == Some(text) {
                return Some(id);
            }
            for &(collision_hash, collision_id) in &self.collisions {
                if collision_hash == hash && strings.get(collision_id) == Some(text) {
                    return Some(collision_id);
                }
            }
        }
        None
    }

    pub fn learn(&mut self, store: &Store) -> io::Result<()> {
        let strings = store.strings();
        let next = strings.next();
        if self.duplicate.len() < next as usize {
            self.duplicate.resize(next as usize, false);
        }
        for id in self.next..next {
            let text = strings.get(id).ok_or_else(|| invalid(format!("string {id} is not held by the recorder")))?;
            let hash = hash_text(text);
            let is_dup = match self.first.get(&hash).copied() {
                None => {
                    self.first.insert(hash, id);
                    false
                }
                Some(existing) if strings.get(existing) == Some(text) => true,
                Some(_) => {
                    if self.collisions.iter().any(|&(collision_hash, collision_id)| collision_hash == hash && strings.get(collision_id) == Some(text)) {
                        true
                    } else {
                        self.collisions.push((hash, id));
                        false
                    }
                }
            };
            self.duplicate[id as usize] = is_dup;
        }
        self.next = next;
        Ok(())
    }

    pub fn cell(&self, store: &Store, key: Key, value: Value<'_>) -> (Key, Option<u32>) {
        let Value::Text(id) = value else { return (key, None) };
        if let Some(&is_dup) = self.duplicate.get(id as usize) {
            return (key, is_dup.then_some(id));
        }
        let first = store.strings().get(id).and_then(|text| self.find(store, hash_text(text), text));
        (key, (first != Some(id)).then_some(id))
    }

    pub fn record_cell(&self, store: &Store, key: Key, value: Value<'_>, out: &mut Vec<(Key, Option<u32>)>) {
        let (_, id) = self.cell(store, key, value);
        if id.is_some() || (!self.known.is_empty() && self.known.contains(&key)) {
            out.push((key, id));
        }
    }

    pub fn record_dead(&self, key: Key, out: &mut Vec<(Key, Option<u32>)>) {
        if !self.known.is_empty() && self.known.contains(&key) {
            out.push((key, None));
        }
    }

    pub fn apply(&mut self, run: &mut RunWriter, changes: &[(Key, Option<u32>)]) -> io::Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let table = run.state(self.table).ok_or_else(|| invalid("the recorder's text ids are held as a log"))?;
        for &(key, id) in changes {
            match id {
                Some(id) => {
                    let ordinal = table.born(key);
                    table.set(ordinal, 0, Cell::number(i64::from(id)));
                    self.known.insert(key);
                }
                None => {
                    self.known.remove(&key);
                    if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
            }
        }
        Ok(())
    }
}
