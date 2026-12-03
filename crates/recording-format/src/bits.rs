use crate::refused::Refused;

#[derive(Clone, Debug, Default)]
pub struct Out {
    pub bytes: Vec<u8>,
}

impl Out {
    pub fn new() -> Out {
        Out { bytes: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    pub fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    pub fn raw(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    pub fn blob(&mut self, bytes: &[u8]) {
        self.varint(bytes.len() as u64);
        self.raw(bytes);
    }

    pub fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.bytes.push((value as u8) | 0x80);
            value >>= 7;
        }
        self.bytes.push(value as u8);
    }

    pub fn varint128(&mut self, mut value: u128) {
        while value >= 0x80 {
            self.bytes.push((value as u8) | 0x80);
            value >>= 7;
        }
        self.bytes.push(value as u8);
    }

    pub fn zigzag(&mut self, value: i64) {
        self.varint(zig(value));
    }

    pub fn pack(&mut self, values: &[u64]) {
        let width = stored_width(width_of(values.iter().fold(0, |all, &value| all | value)));
        self.u8(width as u8);
        self.bits(values.iter().copied(), width);
    }

    pub fn pack_signed(&mut self, values: &[i64]) {
        let base = values.iter().copied().min().unwrap_or(0);
        let width = stored_width(width_of(values.iter().fold(0, |all, &value| all | value.wrapping_sub(base) as u64)));
        self.zigzag(base);
        self.u8(width as u8);
        self.bits(values.iter().map(|&value| value.wrapping_sub(base) as u64), width);
    }

    pub fn plane(&mut self, states: &[u8]) {
        let mut byte = 0u8;
        for (at, &state) in states.iter().enumerate() {
            byte |= (state & 3) << ((at % 4) * 2);
            if at % 4 == 3 {
                self.bytes.push(byte);
                byte = 0;
            }
        }
        if states.len() % 4 != 0 {
            self.bytes.push(byte);
        }
    }

    fn bits(&mut self, values: impl Iterator<Item = u64>, width: u32) {
        if width == 0 {
            return;
        }
        let mut acc: u128 = 0;
        let mut held = 0u32;
        for value in values {
            acc |= u128::from(value) << held;
            held += width;
            while held >= 8 {
                self.bytes.push(acc as u8);
                acc >>= 8;
                held -= 8;
            }
        }
        if held > 0 {
            self.bytes.push(acc as u8);
        }
    }
}

pub fn zig(value: i64) -> u64 {
    ((value << 1) ^ (value >> 63)) as u64
}

pub fn unzig(value: u64) -> i64 {
    ((value >> 1) as i64) ^ -((value & 1) as i64)
}

pub fn width_of(all: u64) -> u32 {
    64 - all.leading_zeros()
}

pub fn stored_width(width: u32) -> u32 {
    if width == 0 { 0 } else { width.next_power_of_two().max(8) }
}

pub fn packed_bytes(count: usize, width: u32) -> usize {
    (count * width as usize).div_ceil(8)
}

pub fn plane_bytes(count: usize) -> usize {
    count.div_ceil(4)
}

#[derive(Clone, Copy, Debug)]
pub struct Bytes<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    pub fn new(bytes: &'a [u8]) -> Bytes<'a> {
        Bytes { bytes, at: 0 }
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    pub fn finish(&self, what: &'static str) -> Result<(), Refused> {
        if self.at == self.bytes.len() {
            Ok(())
        } else {
            Err(Refused::damaged(what, format!("has {} bytes after its end", self.remaining())))
        }
    }

    fn short(what: &'static str) -> Refused {
        Refused::damaged("a section", format!("ends inside {what}"))
    }

    pub fn u8(&mut self) -> Result<u8, Refused> {
        let byte = *self.bytes.get(self.at).ok_or_else(|| Self::short("a byte"))?;
        self.at += 1;
        Ok(byte)
    }

    pub fn u64(&mut self) -> Result<u64, Refused> {
        let raw = self.raw(8)?;
        Ok(u64::from_le_bytes(raw.try_into().map_err(|_| Self::short("a number"))?))
    }

    pub fn raw(&mut self, count: usize) -> Result<&'a [u8], Refused> {
        let end = self.at.checked_add(count).filter(|&end| end <= self.bytes.len()).ok_or_else(|| Self::short("a byte run"))?;
        let bytes = &self.bytes[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    pub fn blob(&mut self) -> Result<&'a [u8], Refused> {
        let count = self.count()?;
        self.raw(count)
    }

    pub fn varint(&mut self) -> Result<u64, Refused> {
        let mut value = 0u64;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            if shift == 63 && byte > 1 {
                return Err(Refused::damaged("a section", "holds a number wider than 64 bits"));
            }
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
            if shift > 63 {
                return Err(Refused::damaged("a section", "holds a number wider than 64 bits"));
            }
        }
    }

    pub fn varint128(&mut self) -> Result<u128, Refused> {
        let mut value = 0u128;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            if shift > 127 || (shift == 126 && byte > 3) {
                return Err(Refused::damaged("a section", "holds a key wider than 128 bits"));
            }
            value |= u128::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
        }
    }

    pub fn varint_u32(&mut self) -> Result<u32, Refused> {
        u32::try_from(self.varint()?).map_err(|_| Refused::damaged("a section", "holds a count wider than 32 bits"))
    }

    pub fn count(&mut self) -> Result<usize, Refused> {
        Ok(self.varint_u32()? as usize)
    }

    pub fn zigzag(&mut self) -> Result<i64, Refused> {
        Ok(unzig(self.varint()?))
    }

    pub fn hour(&mut self) -> Result<i32, Refused> {
        i32::try_from(self.zigzag()?).map_err(|_| Refused::damaged("a section", "names an hour out of range"))
    }

    pub fn unpack(&mut self, count: usize, out: &mut Vec<u64>) -> Result<(), Refused> {
        let width = self.width()?;
        let bytes = self.raw(packed_bytes(count, width))?;
        match width {
            0 => out.resize(out.len() + count, 0),
            8 => out.extend(bytes.iter().map(|&byte| u64::from(byte))),
            16 => out.extend(bytes.chunks_exact(2).map(|two| u64::from(u16::from_le_bytes([two[0], two[1]])))),
            32 => out.extend(bytes.chunks_exact(4).map(|four| u64::from(u32::from_le_bytes([four[0], four[1], four[2], four[3]])))),
            64 => out.extend(bytes.chunks_exact(8).map(|eight| u64::from_le_bytes([eight[0], eight[1], eight[2], eight[3], eight[4], eight[5], eight[6], eight[7]]))),
            _ => {
                out.reserve(count);
                unpack_into(bytes, count, width, |value| out.push(value));
            }
        }
        Ok(())
    }

    pub fn unpack_signed(&mut self, count: usize, out: &mut Vec<i64>) -> Result<(), Refused> {
        let base = self.zigzag()?;
        let width = self.width()?;
        let bytes = self.raw(packed_bytes(count, width))?;
        match width {
            0 => out.resize(out.len() + count, base),
            8 => out.extend(bytes.iter().map(|&byte| base.wrapping_add(i64::from(byte)))),
            16 => out.extend(bytes.chunks_exact(2).map(|two| base.wrapping_add(i64::from(u16::from_le_bytes([two[0], two[1]]))))),
            32 => out.extend(bytes.chunks_exact(4).map(|four| base.wrapping_add(i64::from(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))))),
            64 => out.extend(bytes.chunks_exact(8).map(|eight| base.wrapping_add(i64::from_le_bytes([eight[0], eight[1], eight[2], eight[3], eight[4], eight[5], eight[6], eight[7]])))),
            _ => {
                out.reserve(count);
                unpack_into(bytes, count, width, |value| out.push(base.wrapping_add(value as i64)));
            }
        }
        Ok(())
    }

    pub fn plane(&mut self, count: usize, out: &mut Vec<u8>) -> Result<(), Refused> {
        let bytes = self.raw(plane_bytes(count))?;
        out.reserve(count);
        for at in 0..count {
            out.push((bytes[at / 4] >> ((at % 4) * 2)) & 3);
        }
        Ok(())
    }

    pub fn width(&mut self) -> Result<u32, Refused> {
        let width = u32::from(self.u8()?);
        if width > 64 {
            return Err(Refused::damaged("a section", "packs values wider than 64 bits"));
        }
        Ok(width)
    }
}

pub fn packed(bytes: &[u8], width: u32, at: usize) -> u64 {
    match width {
        0 => 0,
        8 => u64::from(bytes[at]),
        16 => u64::from(u16::from_le_bytes([bytes[2 * at], bytes[2 * at + 1]])),
        32 => {
            let four = &bytes[4 * at..4 * at + 4];
            u64::from(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
        }
        64 => {
            let eight = &bytes[8 * at..8 * at + 8];
            u64::from_le_bytes([eight[0], eight[1], eight[2], eight[3], eight[4], eight[5], eight[6], eight[7]])
        }
        _ => {
            let bit = at * width as usize;
            let byte = bit / 8;
            let end = (byte + 16).min(bytes.len());
            let mut window = [0u8; 16];
            window[..end - byte].copy_from_slice(&bytes[byte..end]);
            let wide = u128::from_le_bytes(window) >> (bit % 8);
            (wide as u64) & (u64::MAX >> (64 - width))
        }
    }
}

fn unpack_into(bytes: &[u8], count: usize, width: u32, mut put: impl FnMut(u64)) {
    if width == 0 {
        for _ in 0..count {
            put(0);
        }
        return;
    }
    let mask = if width == 64 { u64::MAX } else { (1u64 << width) - 1 };
    let mut acc: u128 = 0;
    let mut held = 0u32;
    let mut at = 0usize;
    for _ in 0..count {
        while held < width {
            if held <= 64 && at + 8 <= bytes.len() {
                let word = u64::from_le_bytes([
                    bytes[at],
                    bytes[at + 1],
                    bytes[at + 2],
                    bytes[at + 3],
                    bytes[at + 4],
                    bytes[at + 5],
                    bytes[at + 6],
                    bytes[at + 7],
                ]);
                acc |= u128::from(word) << held;
                at += 8;
                held += 64;
            } else {
                acc |= u128::from(bytes[at]) << held;
                at += 1;
                held += 8;
            }
        }
        put((acc as u64) & mask);
        acc >>= width;
        held -= width;
    }
}

pub fn check(bytes: &[u8]) -> u64 {
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut hash = (bytes.len() as u64).wrapping_mul(K);
    let mut words = bytes.chunks_exact(8);
    for word in &mut words {
        let value = u64::from_le_bytes([word[0], word[1], word[2], word[3], word[4], word[5], word[6], word[7]]);
        hash = (hash ^ value).wrapping_mul(K).rotate_left(29);
    }
    let mut tail = [0u8; 8];
    let rest = words.remainder();
    tail[..rest.len()].copy_from_slice(rest);
    hash = (hash ^ u64::from_le_bytes(tail)).wrapping_mul(K).rotate_left(29);
    hash ^ (hash >> 32)
}
