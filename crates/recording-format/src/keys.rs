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
    let mut bytes = open_section(SectionKind::Keys, raw)?;
    let first = bytes.varint_u32()?;
    let count = bytes.count()?;
    let mut keys = Vec::with_capacity(count.min(bytes.remaining()));
    let mut previous = 0u128;
    for _ in 0..count {
        previous = previous.wrapping_add(unzig128(bytes.varint128()?) as u128);
        keys.push(previous);
    }
    bytes.finish("a key block")?;
    Ok((first, keys))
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
        let (first, keys) = decode_keys(raw)?;
        if first as usize != self.keys.len() {
            return Err(Refused::damaged("a key block", format!("starts at ordinal {first}, not {}", self.keys.len())));
        }
        self.keys.extend_from_slice(&keys);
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

    pub fn ordinal(&self, key: Key) -> Option<Ordinal> {
        self.index
            .get_or_init(|| self.keys.iter().enumerate().map(|(at, &key)| (key, at as Ordinal)).collect())
            .get(&key)
            .copied()
    }
}
