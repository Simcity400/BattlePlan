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

    pub fn varint_len(mut value: u64) -> usize {
        let mut len = 1;
        while value >= 0x80 {
            value >>= 7;
            len += 1;
        }
        len
    }

    pub fn pack_signed_size(values: &[i64]) -> usize {
        let base = values.iter().copied().min().unwrap_or(0);
        let width = stored_width(width_of(values.iter().fold(0, |all, &value| all | value.wrapping_sub(base) as u64)));
        Self::varint_len(zig(base)) + 1 + packed_bytes(values.len(), width)
    }

    pub fn zigzag_varint_size(values: &[i64]) -> usize {
        values.iter().map(|&v| Self::varint_len(zig(v))).sum()
    }

    pub fn pack_varint(&mut self, values: &[u64]) {
        let byte_len: usize = values.iter().map(|&v| Self::varint_len(v)).sum();
        self.varint(byte_len as u64);
        self.bytes.reserve(byte_len);
        for &value in values {
            self.varint(value);
        }
    }

    pub fn pack_zigzag_varint(&mut self, values: &[i64]) {
        let byte_len = Self::zigzag_varint_size(values);
        self.varint(byte_len as u64);
        self.bytes.reserve(byte_len);
        for &value in values {
            self.zigzag(value);
        }
    }

    pub fn plane(&mut self, states: &[u8]) {
        self.bytes.reserve(states.len().div_ceil(4));
        let chunks = states.chunks_exact(4);
        let rem = chunks.remainder();
        for c in chunks {
            self.bytes.push((c[0] & 3) | ((c[1] & 3) << 2) | ((c[2] & 3) << 4) | ((c[3] & 3) << 6));
        }
        if !rem.is_empty() {
            let mut byte = 0u8;
            for (at, &state) in rem.iter().enumerate() {
                byte |= (state & 3) << (at * 2);
            }
            self.bytes.push(byte);
        }
    }

    fn bits(&mut self, values: impl ExactSizeIterator<Item = u64>, width: u32) {
        match width {
            0 => {}
            8 => {
                self.bytes.reserve(values.len());
                for value in values {
                    self.bytes.push(value as u8);
                }
            }
            16 => {
                self.bytes.reserve(values.len() * 2);
                for value in values {
                    self.bytes.extend_from_slice(&(value as u16).to_le_bytes());
                }
            }
            32 => {
                self.bytes.reserve(values.len() * 4);
                for value in values {
                    self.bytes.extend_from_slice(&(value as u32).to_le_bytes());
                }
            }
            64 => {
                self.bytes.reserve(values.len() * 8);
                for value in values {
                    self.bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
            _ => {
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

    #[inline]
    pub fn varint128(&mut self) -> Result<u128, Refused> {
        let first = self.u8()?;
        if first < 0x80 {
            return Ok(u128::from(first));
        }
        let mut value = u128::from(first & 0x7f);
        let mut shift = 7u32;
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
        unpack_range(bytes, width, 0..count, out, |value| value);
        Ok(())
    }

    pub fn unpack_signed(&mut self, count: usize, out: &mut Vec<i64>) -> Result<(), Refused> {
        let base = self.zigzag()?;
        let width = self.width()?;
        let bytes = self.raw(packed_bytes(count, width))?;
        unpack_range(bytes, width, 0..count, out, |value| base.wrapping_add(value as i64));
        Ok(())
    }

    pub fn unpack_varint(&mut self, count: usize, out: &mut Vec<u64>) -> Result<(), Refused> {
        let byte_len = self.count()?;
        let slice = self.raw(byte_len)?;
        let mut sub = Bytes::new(slice);
        out.reserve(count);
        for _ in 0..count {
            out.push(sub.varint()?);
        }
        sub.finish("a varint run")?;
        Ok(())
    }

    pub fn unpack_zigzag_varint(&mut self, count: usize, out: &mut Vec<i64>) -> Result<(), Refused> {
        let byte_len = self.count()?;
        let slice = self.raw(byte_len)?;
        let mut sub = Bytes::new(slice);
        out.reserve(count);
        for _ in 0..count {
            out.push(sub.zigzag()?);
        }
        sub.finish("a zigzag varint run")?;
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

pub fn unpack_range<T>(bytes: &[u8], width: u32, range: std::ops::Range<usize>, out: &mut Vec<T>, map: impl Fn(u64) -> T) {
    let (start, end) = (range.start, range.end);
    match width {
        0 => out.extend((start..end).map(|_| map(0))),
        8 => out.extend(bytes[start..end].iter().map(|&byte| map(u64::from(byte)))),
        16 => out.extend(bytes[2 * start..2 * end].chunks_exact(2).map(|two| map(u64::from(u16::from_le_bytes([two[0], two[1]]))))),
        32 => out.extend(bytes[4 * start..4 * end].chunks_exact(4).map(|four| map(u64::from(u32::from_le_bytes([four[0], four[1], four[2], four[3]]))))),
        64 => out.extend(
            bytes[8 * start..8 * end].chunks_exact(8).map(|eight| map(u64::from_le_bytes([eight[0], eight[1], eight[2], eight[3], eight[4], eight[5], eight[6], eight[7]]))),
        ),
        _ => out.extend((start..end).map(|at| map(packed(bytes, width, at)))),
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
