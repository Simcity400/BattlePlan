use std::collections::HashMap;
use std::io;

use recording_format::{Carry, Cell, Class, ColumnKind, FormDecl, FormKind, FormRegistry, Key, Refresh, RunWriter, Seed, TableId, TableSpec};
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
    first: HashMap<u64, u32>,
    collisions: Vec<(u64, u32)>,
    next: u32,
}

impl Texts {
    pub fn spec(forms: &mut FormRegistry<'_>) -> TableSpec {
        let form = forms.form(FormDecl { name: TEXTS.to_owned(), kind: FormKind::Points, carry: Carry::None, seed: Seed::Run, carry_table: true });
        TableSpec::state(TableId::Carry(form), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Rare)])
    }

    pub fn declared(table: u32) -> Texts {
        Texts { table, first: HashMap::new(), collisions: Vec::new(), next: 0 }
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
        for id in self.next..next {
            let text = strings.get(id).ok_or_else(|| invalid(format!("string {id} is not held by the recorder")))?;
            let hash = hash_text(text);
            match self.first.get(&hash).copied() {
                None => {
                    self.first.insert(hash, id);
                }
                Some(existing) if strings.get(existing) == Some(text) => {}
                Some(_) => {
                    if !self.collisions.iter().any(|&(collision_hash, collision_id)| collision_hash == hash && strings.get(collision_id) == Some(text)) {
                        self.collisions.push((hash, id));
                    }
                }
            }
        }
        self.next = next;
        Ok(())
    }

    pub fn cell(&self, store: &Store, key: Key, value: Value<'_>) -> (Key, Option<u32>) {
        let Value::Text(id) = value else { return (key, None) };
        let first = store.strings().get(id).and_then(|text| self.find(store, hash_text(text), text));
        (key, (first != Some(id)).then_some(id))
    }

    pub fn apply(&self, run: &mut RunWriter, changes: Vec<(Key, Option<u32>)>) -> io::Result<()> {
        let table = run.state(self.table).ok_or_else(|| invalid("the recorder's text ids are held as a log"))?;
        for (key, id) in changes {
            match id {
                Some(id) => {
                    let ordinal = table.born(key);
                    table.set(ordinal, 0, Cell::number(i64::from(id)));
                }
                None => {
                    if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
            }
        }
        Ok(())
    }
}
