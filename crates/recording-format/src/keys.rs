use std::collections::HashMap;
use std::sync::OnceLock;

use crate::bits::Out;
use crate::envelope::{SectionKind, open_section, section};
use crate::ids::{Key, Ordinal};
use crate::refused::Refused;

const KEY_ROTS: [u32; 5] = [0, 1, 8, 16, 24];

fn split_lane_mask(keys: &[Key], rot: u32) -> u8 {
    let mut mask = 0u8;
    for &raw in keys {
        let key = raw.rotate_right(rot);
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
    mask
}

fn split_encoded_size(keys: &[Key], rot: u32, mask: u8) -> usize {
    let mut total = 0usize;
    for lane in 0..4u32 {
        if (mask & (1u8 << lane)) == 0 {
            continue;
        }
        let shift = lane * 32;
        let mut prev = 0u32;
        let mut lane_bytes = 0usize;
        for &raw in keys {
            let word = (raw.rotate_right(rot) >> shift) as u32;
            let d = i64::from(word.wrapping_sub(prev) as i32);
            prev = word;
            let zz = ((d << 1) ^ (d >> 63)) as u64;
            lane_bytes += Out::varint_len(zz);
        }
        total += lane_bytes + Out::varint_len(lane_bytes as u64);
    }
    total
}

pub(crate) fn write_keys_split(keys: &[Key], out: &mut Out) {
    let mut best_rot_idx = 0u8;
    let mut best_mask = split_lane_mask(keys, 0);
    if keys.len() >= 4 && (best_mask & !1u8) != 0 {
        let mut best_size = split_encoded_size(keys, 0, best_mask);
        for (idx, &rot) in KEY_ROTS.iter().enumerate().skip(1) {
            let mask = split_lane_mask(keys, rot);
            let size = split_encoded_size(keys, rot, mask);
            if size < best_size {
                best_size = size;
                best_rot_idx = idx as u8;
                best_mask = mask;
            }
        }
    }
    let rot = KEY_ROTS[usize::from(best_rot_idx)];
    out.u8((best_rot_idx << 4) | best_mask);
    let mut deltas = Vec::with_capacity(keys.len());
    for lane in 0..4u32 {
        if (best_mask & (1u8 << lane)) == 0 {
            continue;
        }
        let shift = lane * 32;
        deltas.clear();
        let mut prev = 0u32;
        for &raw in keys {
            let word = (raw.rotate_right(rot) >> shift) as u32;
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
    let header = bytes.u8()?;
    let rot_idx = usize::from(header >> 4);
    if rot_idx >= KEY_ROTS.len() {
        return Err(Refused::damaged(what, "holds an unknown key lane mask"));
    }
    let rot = KEY_ROTS[rot_idx];
    let mask = header & 0x0F;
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
    if rot != 0 {
        for dst in &mut keys[start..] {
            *dst = dst.rotate_left(rot);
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
