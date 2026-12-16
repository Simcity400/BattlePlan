use std::collections::HashMap;
use std::sync::OnceLock;

use crate::bits::Out;
use crate::envelope::{SectionKind, open_section, section};
use crate::ids::{Key, Ordinal};
use crate::refused::Refused;

pub(crate) fn zig128(value: i128) -> u128 {
    ((value << 1) ^ (value >> 127)) as u128
}

pub(crate) fn unzig128(value: u128) -> i128 {
    ((value >> 1) as i128) ^ -((value & 1) as i128)
}

pub fn encode_keys(first: Ordinal, keys: &[Key]) -> Vec<u8> {
    let mut out = Out::new();
    out.varint(u64::from(first));
    out.varint(keys.len() as u64);
    let mut previous = 0u128;
    for &key in keys {
        out.varint128(zig128(key.wrapping_sub(previous) as i128));
        previous = key;
    }
    section(SectionKind::Keys, &out.bytes)
}

pub fn decode_keys(raw: &[u8]) -> Result<(Ordinal, Vec<Key>), Refused> {
    let mut keys = Vec::new();
    let first = decode_keys_into(raw, &mut keys)?;
    Ok((first, keys))
}

fn decode_keys_into(raw: &[u8], keys: &mut Vec<Key>) -> Result<Ordinal, Refused> {
    let mut bytes = open_section(SectionKind::Keys, raw)?;
    let first = bytes.varint_u32()?;
    let count = bytes.count()?;
    keys.reserve(count.min(bytes.remaining()));
    let mut previous = 0u128;
    for _ in 0..count {
        previous = previous.wrapping_add(unzig128(bytes.varint128()?) as u128);
        keys.push(previous);
    }
    bytes.finish("a key block")?;
    Ok(first)
}

#[derive(Debug, Default)]
pub struct KeyMap {
    keys: Vec<Key>,
    index: OnceLock<HashMap<Key, Ordinal>>,
}

impl KeyMap {
    pub fn new() -> KeyMap {
        KeyMap::default()
    }

    pub fn add_block(&mut self, raw: &[u8]) -> Result<(), Refused> {
        let before = self.keys.len();
        let first = decode_keys_into(raw, &mut self.keys)?;
        if first as usize != before {
            self.keys.truncate(before);
            return Err(Refused::damaged("a key block", format!("starts at ordinal {first}, not {before}")));
        }
        self.index = OnceLock::new();
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn key(&self, ordinal: Ordinal) -> Option<Key> {
        self.keys.get(ordinal as usize).copied()
    }

    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    pub fn into_keys(self) -> Vec<Key> {
        self.keys
    }

    pub fn ordinal(&self, key: Key) -> Option<Ordinal> {
        self.index
            .get_or_init(|| self.keys.iter().enumerate().map(|(at, &key)| (key, at as Ordinal)).collect())
            .get(&key)
            .copied()
    }
}
