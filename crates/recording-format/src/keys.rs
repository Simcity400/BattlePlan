use std::collections::HashMap;
use std::sync::OnceLock;

use crate::bits::Out;
use crate::envelope::{SectionKind, open_section, section};
use crate::ids::{Key, Ordinal};
use crate::refused::Refused;

pub(crate) fn write_keys_split(keys: &[Key], out: &mut Out) {
    let mut mask = 0u8;
    for &key in keys {
        if (key as u32) != 0 {
            mask |= 1;
        }
        if ((key >> 32) as u32) != 0 {
            mask |= 2;
        }
        if ((key >> 64) as u32) != 0 {
            mask |= 4;
        }
        if ((key >> 96) as u32) != 0 {
            mask |= 8;
        }
        if mask == 0x0F {
            break;
        }
    }
    out.u8(mask);
    let mut deltas = Vec::with_capacity(keys.len());
    for lane in 0..4u32 {
        if (mask & (1u8 << lane)) == 0 {
            continue;
        }
        let shift = lane * 32;
        deltas.clear();
        let mut prev = 0u32;
        for &key in keys {
            let word = (key >> shift) as u32;
            deltas.push(i64::from(word.wrapping_sub(prev) as i32));
            prev = word;
        }
        out.pack_zigzag_varint(&deltas);
    }
}

pub(crate) fn read_keys_split(
    bytes: &mut crate::bits::Bytes<'_>,
    count: usize,
    unique: bool,
    keys: &mut Vec<Key>,
    what: &'static str,
) -> Result<(), Refused> {
    let mask = bytes.u8()?;
    if (mask & !0x0F) != 0 {
        return Err(Refused::damaged(what, "holds an unknown key lane mask"));
    }
    if mask == 0 {
        if unique && count > 1 {
            return Err(Refused::damaged(what, "holds duplicate zero keys"));
        }
        if count > (1 << 24) {
            return Err(Refused::damaged(what, "counts more keys than a block may hold"));
        }
    } else if count > bytes.remaining().saturating_mul(8) {
        return Err(Refused::damaged(what, "counts more keys than its bytes can hold"));
    }
    let start = keys.len();
    keys.resize(start + count, 0);
    let mut deltas = Vec::new();
    for lane in 0..4u32 {
        if (mask & (1u8 << lane)) == 0 {
            continue;
        }
        let shift = lane * 32;
        deltas.clear();
        bytes.unpack_zigzag_varint(count, &mut deltas)?;
        let mut prev = 0u32;
        for (dst, &delta) in keys[start..].iter_mut().zip(&deltas) {
            let step = i32::try_from(delta).map_err(|_| Refused::damaged(what, "holds a key lane delta out of range"))?;
            let word = prev.wrapping_add(step as u32);
            prev = word;
            *dst |= u128::from(word) << shift;
        }
    }
    Ok(())
}

pub fn encode_keys(first: Ordinal, keys: &[Key]) -> Vec<u8> {
    let mut out = Out::new();
    out.varint(u64::from(first));
    out.varint(keys.len() as u64);
    write_keys_split(keys, &mut out);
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
    read_keys_split(&mut bytes, count, true, keys, "a key block")?;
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
