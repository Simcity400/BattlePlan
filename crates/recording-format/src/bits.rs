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

    pub fn zigzag(&mut self, value: i64) {
        self.varint(zig(value));
    }

    pub fn pack(&mut self, values: &[u64]) {
        let width = stored_width(width_of(values.iter().fold(0, |all, &value| all | value)));
        self.u8(width as u8);
        self.bits(values.iter().copied(), width);
    }

    pub(crate) fn pack_signed(&mut self, values: &[i64]) {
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

    pub(crate) fn pack_signed_size(values: &[i64]) -> usize {
        let base = values.iter().copied().min().unwrap_or(0);
        let width = stored_width(width_of(values.iter().fold(0, |all, &value| all | value.wrapping_sub(base) as u64)));
        Self::varint_len(zig(base)) + 1 + packed_bytes(values.len(), width)
    }

    pub(crate) fn zigzag_varint_size(values: &[i64]) -> usize {
        values.iter().map(|&v| Self::varint_len(zig(v))).sum()
    }

    pub(crate) fn pack_varint(&mut self, values: &[u64]) {
        let byte_len: usize = values.iter().map(|&v| Self::varint_len(v)).sum();
        self.varint(byte_len as u64);
        self.bytes.reserve(byte_len);
        for &value in values {
            self.varint(value);
        }
    }

    pub(crate) fn pack_zigzag_varint(&mut self, values: &[i64]) {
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

pub(crate) fn stored_width(width: u32) -> u32 {
    if width == 0 { 0 } else { width.next_power_of_two().max(8) }
}

pub(crate) fn packed_bytes(count: usize, width: u32) -> usize {
    (count * width as usize).div_ceil(8)
}

pub(crate) fn plane_bytes(count: usize) -> usize {
    count.div_ceil(4)
}

#[inline]
pub(crate) fn plane_all_zero(plane: &[u8], start: usize, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    let end = start + len;
    let mut i = start;
    if i & 3 != 0 {
        let b = plane[i >> 2];
        let rem = (4 - (i & 3)).min(end - i);
        let shift = (i & 3) * 2;
        let mask = ((1u16 << (rem * 2)) - 1) as u8;
        if (b >> shift) & mask != 0 {
            return false;
        }
        i += rem;
        if i == end {
            return true;
        }
    }
    let mut byte_idx = i >> 2;
    let full_bytes = end >> 2;
    while byte_idx + 8 <= full_bytes {
        if u64::from_le_bytes(plane[byte_idx..byte_idx + 8].try_into().unwrap()) != 0 {
            return false;
        }
        byte_idx += 8;
    }
    while byte_idx < full_bytes {
        if plane[byte_idx] != 0 {
            return false;
        }
        byte_idx += 1;
    }
    let tail = end & 3;
    if tail != 0 {
        let mask = ((1u16 << (tail * 2)) - 1) as u8;
        if plane[full_bytes] & mask != 0 {
            return false;
        }
    }
    true
}

#[inline]
pub(crate) fn plane_count_carries(plane: &[u8], start: usize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let end = start + len;
    let mut i = start;
    let mut non_carries = 0usize;
    if i & 3 != 0 {
        let b = plane[i >> 2];
        let rem = (4 - (i & 3)).min(end - i);
        let shift = (i & 3) * 2;
        let mask = (((1u16 << (rem * 2)) - 1) as u8) & 0xAA;
        non_carries += ((b >> shift) & mask).count_ones() as usize;
        i += rem;
        if i == end {
            return len - non_carries;
        }
    }
    let mut byte_idx = i >> 2;
    let full_bytes = end >> 2;
    while byte_idx + 8 <= full_bytes {
        let w = u64::from_le_bytes(plane[byte_idx..byte_idx + 8].try_into().unwrap());
        non_carries += (w & 0xAAAA_AAAA_AAAA_AAAA).count_ones() as usize;
        byte_idx += 8;
    }
    while byte_idx < full_bytes {
        non_carries += (plane[byte_idx] & 0xAA).count_ones() as usize;
        byte_idx += 1;
    }
    let tail = end & 3;
    if tail != 0 {
        let mask = (((1u16 << (tail * 2)) - 1) as u8) & 0xAA;
        non_carries += (plane[full_bytes] & mask).count_ones() as usize;
    }
    len - non_carries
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

    #[inline(always)]
    pub fn u8(&mut self) -> Result<u8, Refused> {
        let byte = *self.bytes.get(self.at).ok_or_else(|| Self::short("a byte"))?;
        self.at += 1;
        Ok(byte)
    }

    pub fn u64(&mut self) -> Result<u64, Refused> {
        let raw = self.raw(8)?;
        Ok(u64::from_le_bytes(raw.try_into().map_err(|_| Self::short("a number"))?))
    }

    #[inline(always)]
    pub fn raw(&mut self, count: usize) -> Result<&'a [u8], Refused> {
        let end = self.at.checked_add(count).filter(|&end| end <= self.bytes.len()).ok_or_else(|| Self::short("a byte run"))?;
        let bytes = &self.bytes[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    #[inline(always)]
    pub fn blob(&mut self) -> Result<&'a [u8], Refused> {
        let count = self.count()?;
        self.raw(count)
    }

    #[inline(always)]
    pub fn varint(&mut self) -> Result<u64, Refused> {
        let rest = &self.bytes[self.at..];
        let &first = rest.first().ok_or_else(|| Self::short("a byte"))?;
        if first < 0x80 {
            self.at += 1;
            return Ok(u64::from(first));
        }
        if let Some(&second) = rest.get(1)
            && second < 0x80
        {
            self.at += 2;
            return Ok(u64::from(first & 0x7f) | (u64::from(second) << 7));
        }
        self.at += 1;
        self.varint_slow(first)
    }

    #[inline(always)]
    pub(crate) fn skip_varint(&mut self) -> Result<(), Refused> {
        let rest = &self.bytes[self.at..];
        let &first = rest.first().ok_or_else(|| Self::short("a byte"))?;
        if first < 0x80 {
            self.at += 1;
            return Ok(());
        }
        if let Some(&second) = rest.get(1)
            && second < 0x80
        {
            self.at += 2;
            return Ok(());
        }
        self.at += 1;
        self.skip_varint_slow()
    }

    #[inline]
    pub(crate) fn skip_varints(&mut self, mut count: usize) -> Result<(), Refused> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut pos = self.at;
        while count >= 8 && pos + 8 <= len {
            let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
            let term = !word & 0x8080_8080_8080_8080;
            let done = term.count_ones() as usize;
            if done == 8 {
                pos += 8;
                count -= 8;
                continue;
            }
            if done > 0 && done <= count {
                let last_term_byte = 7 - ((term.leading_zeros() as usize) >> 3);
                pos += last_term_byte + 1;
                count -= done;
                continue;
            }
            let b0 = bytes[pos];
            if b0 < 0x80 {
                pos += 1;
            } else if bytes[pos + 1] < 0x80 {
                pos += 2;
            } else {
                self.at = pos + 1;
                self.skip_varint_slow()?;
                pos = self.at;
            }
            count -= 1;
        }
        while count > 0 {
            if pos + 8 <= len {
                let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
                let term = !word & 0x8080_8080_8080_8080;
                let done = term.count_ones() as usize;
                if done > 0 && done <= count {
                    let last_term_byte = 7 - ((term.leading_zeros() as usize) >> 3);
                    pos += last_term_byte + 1;
                    count -= done;
                    continue;
                }
            }
            let b0 = *bytes.get(pos).ok_or_else(|| Self::short("a byte"))?;
            if b0 < 0x80 {
                pos += 1;
            } else if let Some(&b1) = bytes.get(pos + 1)
                && b1 < 0x80
            {
                pos += 2;
            } else {
                self.at = pos + 1;
                self.skip_varint_slow()?;
                pos = self.at;
            }
            count -= 1;
        }
        self.at = pos;
        Ok(())
    }

    #[inline]
    pub(crate) fn sum_zigzags(&mut self, mut count: usize) -> Result<i64, Refused> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut pos = self.at;
        let mut acc = 0i64;
        while count > 0 {
            if count >= 8 && pos + 8 <= len {
                let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
                if (word & 0x8080_8080_8080_8080) == 0 {
                    if word != 0 {
                        let arr = word.to_le_bytes();
                        acc = acc
                            .wrapping_add(unzig(u64::from(arr[0])))
                            .wrapping_add(unzig(u64::from(arr[1])))
                            .wrapping_add(unzig(u64::from(arr[2])))
                            .wrapping_add(unzig(u64::from(arr[3])))
                            .wrapping_add(unzig(u64::from(arr[4])))
                            .wrapping_add(unzig(u64::from(arr[5])))
                            .wrapping_add(unzig(u64::from(arr[6])))
                            .wrapping_add(unzig(u64::from(arr[7])));
                    }
                    pos += 8;
                    count -= 8;
                    continue;
                }
            }
            let b0 = *bytes.get(pos).ok_or_else(|| Self::short("a byte"))?;
            let raw = if b0 < 0x80 {
                pos += 1;
                u64::from(b0)
            } else if let Some(&b1) = bytes.get(pos + 1)
                && b1 < 0x80
            {
                pos += 2;
                u64::from(b0 & 0x7f) | (u64::from(b1) << 7)
            } else {
                self.at = pos + 1;
                let v = self.varint_slow(b0)?;
                pos = self.at;
                v
            };
            acc = acc.wrapping_add(unzig(raw));
            count -= 1;
        }
        self.at = pos;
        Ok(acc)
    }

    pub(crate) fn sum_d2_zigzags(&mut self, mut count: usize) -> Result<(i64, i64), Refused> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut pos = self.at;
        let mut acc = 0i64;
        let mut prev_d1 = 0i64;
        while count > 0 {
            if count >= 8 && pos + 8 <= len {
                let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
                if (word & 0x8080_8080_8080_8080) == 0 {
                    if word == 0 {
                        acc = acc.wrapping_add(prev_d1.wrapping_mul(8));
                    } else {
                        for b in word.to_le_bytes() {
                            prev_d1 = prev_d1.wrapping_add(unzig(u64::from(b)));
                            acc = acc.wrapping_add(prev_d1);
                        }
                    }
                    pos += 8;
                    count -= 8;
                    continue;
                }
            }
            let b0 = *bytes.get(pos).ok_or_else(|| Self::short("a byte"))?;
            let raw = if b0 < 0x80 {
                pos += 1;
                u64::from(b0)
            } else if let Some(&b1) = bytes.get(pos + 1)
                && b1 < 0x80
            {
                pos += 2;
                u64::from(b0 & 0x7f) | (u64::from(b1) << 7)
            } else {
                self.at = pos + 1;
                let v = self.varint_slow(b0)?;
                pos = self.at;
                v
            };
            prev_d1 = prev_d1.wrapping_add(unzig(raw));
            acc = acc.wrapping_add(prev_d1);
            count -= 1;
        }
        self.at = pos;
        Ok((acc, prev_d1))
    }

    #[inline]
    pub(crate) fn sum_zigzags_scaled(&mut self, mut count: usize, scale: i128, what: &'static str, err: &'static str) -> Result<i64, Refused> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut pos = self.at;
        let mut acc = 0i64;
        let fast_1b = i128::from(i64::MAX) / scale >= 64;
        while count > 0 {
            if fast_1b && count >= 8 && pos + 8 <= len {
                let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
                if (word & 0x8080_8080_8080_8080) == 0 {
                    if word != 0 {
                        let arr = word.to_le_bytes();
                        let s = unzig(u64::from(arr[0]))
                            .wrapping_add(unzig(u64::from(arr[1])))
                            .wrapping_add(unzig(u64::from(arr[2])))
                            .wrapping_add(unzig(u64::from(arr[3])))
                            .wrapping_add(unzig(u64::from(arr[4])))
                            .wrapping_add(unzig(u64::from(arr[5])))
                            .wrapping_add(unzig(u64::from(arr[6])))
                            .wrapping_add(unzig(u64::from(arr[7])));
                        acc = acc.wrapping_add(s);
                    }
                    pos += 8;
                    count -= 8;
                    continue;
                }
            }
            let b0 = *bytes.get(pos).ok_or_else(|| Self::short("a byte"))?;
            let raw = if b0 < 0x80 {
                pos += 1;
                u64::from(b0)
            } else if let Some(&b1) = bytes.get(pos + 1)
                && b1 < 0x80
            {
                pos += 2;
                u64::from(b0 & 0x7f) | (u64::from(b1) << 7)
            } else {
                self.at = pos + 1;
                let v = self.varint_slow(b0)?;
                pos = self.at;
                v
            };
            let v = unzig(raw);
            if !(fast_1b && raw < 0x80) {
                i128::from(v)
                    .checked_mul(scale)
                    .and_then(|p| i64::try_from(p).ok())
                    .ok_or_else(|| Refused::damaged(what, err))?;
            }
            acc = acc.wrapping_add(v);
            count -= 1;
        }
        self.at = pos;
        Ok(acc.wrapping_mul(scale as i64))
    }

    #[inline]
    pub(crate) fn sum_d2_zigzags_scaled(&mut self, mut count: usize, scale: i128, what: &'static str, err: &'static str) -> Result<(i64, i64), Refused> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut pos = self.at;
        let mut acc = 0i64;
        let mut prev_d1 = 0i64;
        let limit = (i128::from(i64::MAX) / scale).min(i128::from(i64::MAX)) as i64;
        let safe_bound = limit.saturating_sub(8 * 64);
        while count > 0 {
            if count >= 8 && pos + 8 <= len {
                let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
                if (word & 0x8080_8080_8080_8080) == 0 {
                    if word == 0 {
                        acc = acc.wrapping_add(prev_d1.wrapping_mul(8));
                        pos += 8;
                        count -= 8;
                        continue;
                    }
                    if prev_d1.unsigned_abs() <= safe_bound as u64 && safe_bound > 0 {
                        for b in word.to_le_bytes() {
                            prev_d1 = prev_d1.wrapping_add(unzig(u64::from(b)));
                            acc = acc.wrapping_add(prev_d1);
                        }
                        pos += 8;
                        count -= 8;
                        continue;
                    }
                }
            }
            let b0 = *bytes.get(pos).ok_or_else(|| Self::short("a byte"))?;
            let raw = if b0 < 0x80 {
                pos += 1;
                u64::from(b0)
            } else if let Some(&b1) = bytes.get(pos + 1)
                && b1 < 0x80
            {
                pos += 2;
                u64::from(b0 & 0x7f) | (u64::from(b1) << 7)
            } else {
                self.at = pos + 1;
                let v = self.varint_slow(b0)?;
                pos = self.at;
                v
            };
            prev_d1 = prev_d1.wrapping_add(unzig(raw));
            i128::from(prev_d1)
                .checked_mul(scale)
                .and_then(|p| i64::try_from(p).ok())
                .ok_or_else(|| Refused::damaged(what, err))?;
            acc = acc.wrapping_add(prev_d1);
            count -= 1;
        }
        self.at = pos;
        Ok((acc.wrapping_mul(scale as i64), prev_d1))
    }

    #[inline]
    pub(crate) fn count_hours_le(
        &mut self,
        mut count: usize,
        base_h: i64,
        max_h: i64,
        upto: i64,
        what: &'static str,
        order_err: &'static str,
    ) -> Result<u32, Refused> {
        let bytes = self.bytes;
        let len = bytes.len();
        let mut pos = self.at;
        let mut prev_h = base_h;
        let mut prev_hd = 1i64;
        let mut apply = 0u32;
        while count > 0 {
            if count >= 8 && pos + 8 <= len {
                let word = u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap());
                if word == 0
                    && prev_hd > 0
                    && let Some(step8) = prev_hd.checked_mul(8)
                    && let Some(end_h) = prev_h.checked_add(step8)
                    && end_h <= max_h
                {
                    if end_h <= upto {
                        apply += 8;
                    } else if prev_h < upto {
                        apply += ((upto - prev_h) / prev_hd) as u32;
                    }
                    prev_h = end_h;
                    pos += 8;
                    count -= 8;
                    continue;
                }
                if (word & 0x8080_8080_8080_8080) == 0 {
                    let (mut end, mut next, mut backward, mut held) = (prev_h, prev_hd, 0i64, 0u32);
                    for b in word.to_le_bytes() {
                        next = next.wrapping_add(unzig(u64::from(b)));
                        backward |= next - 1;
                        end = end.wrapping_add(next);
                        held += u32::from(end <= upto);
                    }
                    if backward < 0 || end > max_h {
                        return Err(Refused::damaged(what, order_err));
                    }
                    apply += held;
                    (prev_h, prev_hd) = (end, next);
                    pos += 8;
                    count -= 8;
                    continue;
                }
            }
            let b0 = *bytes.get(pos).ok_or_else(|| Self::short("a byte"))?;
            let raw = if b0 < 0x80 {
                pos += 1;
                u64::from(b0)
            } else if let Some(&b1) = bytes.get(pos + 1)
                && b1 < 0x80
            {
                pos += 2;
                u64::from(b0 & 0x7f) | (u64::from(b1) << 7)
            } else {
                self.at = pos + 1;
                let v = self.varint_slow(b0)?;
                pos = self.at;
                v
            };
            let hdd = unzig(raw);
            let hd = prev_hd.checked_add(hdd).ok_or_else(|| Refused::damaged(what, "names an hour out of range"))?;
            let h_i64 = prev_h.checked_add(hd).ok_or_else(|| Refused::damaged(what, "names an hour out of range"))?;
            if h_i64 <= prev_h || h_i64 > max_h {
                return Err(Refused::damaged(what, order_err));
            }
            prev_h = h_i64;
            prev_hd = hd;
            apply += u32::from(h_i64 <= upto);
            count -= 1;
        }
        self.at = pos;
        Ok(apply)
    }

    #[expect(clippy::too_many_arguments, reason = "the run's bounds, the two splits, where naming starts and the two texts a damaged run is refused with")]
    pub(crate) fn split_hours(&mut self, mut count: usize, base: i32, last: i32, after: i32, from: i32, through: i32, named: &mut Vec<i32>, what: &'static str, order: &'static str) -> Result<(u32, u32), Refused> {
        let (base, last) = (i64::from(base), i64::from(last));
        if from >= through {
            return Ok((self.count_hours_le(count, base, last, i64::from(after), what, order)?, 0));
        }
        let (after, from, through) = (i64::from(after), i64::from(from), i64::from(through));
        let (mut hour, mut step) = (base, 1i64);
        let (mut early, mut before, mut upto) = (0u32, 0u32, 0u32);
        let mut note = |hour: i64| {
            before += u32::from(hour <= after);
            if hour <= through {
                upto += 1;
                if hour > from {
                    named.push(hour as i32);
                }
            }
        };
        while count > 0 {
            if count >= 8
                && let Some(word) = self.word(self.at)
                && word & 0x8080_8080_8080_8080 == 0
            {
                let (mut end, mut next, mut backward) = (hour, step, 0i64);
                if word == 0 {
                    backward = step - 1;
                    end = end.wrapping_add(step.wrapping_mul(8));
                } else {
                    for byte in word.to_le_bytes() {
                        next = next.wrapping_add(unzig(u64::from(byte)));
                        backward |= next - 1;
                        end = end.wrapping_add(next);
                    }
                }
                if backward >= 0 && end > hour && end <= last {
                    if end <= from.min(after) {
                        early += 8;
                    } else if hour < through {
                        for byte in word.to_le_bytes() {
                            step += unzig(u64::from(byte));
                            hour += step;
                            note(hour);
                        }
                    }
                    (hour, step) = (end, next);
                    self.at += 8;
                    count -= 8;
                    continue;
                }
            }
            step = step.checked_add(self.zigzag()?).ok_or_else(|| Refused::damaged(what, "names an hour out of range"))?;
            let next = hour.checked_add(step).ok_or_else(|| Refused::damaged(what, "names an hour out of range"))?;
            if next <= hour || next > last {
                return Err(Refused::damaged(what, order));
            }
            hour = next;
            note(hour);
            count -= 1;
        }
        Ok((early + before, upto - before))
    }

    fn word(&self, at: usize) -> Option<u64> {
        self.bytes.get(at..at + 8).map(|bytes| u64::from_le_bytes(bytes.try_into().expect("eight bytes")))
    }

    #[inline]
    pub fn repeats(&mut self, length: usize, most: usize) -> usize {
        if !(1..=8).contains(&length) || length > self.at {
            return 0;
        }
        let held = u64::MAX >> (64 - 8 * length);
        let Some(last) = self.word(self.at - length) else { return 0 };
        let mut found = 0;
        while found < most && self.word(self.at).is_some_and(|word| (word ^ last) & held == 0) {
            self.at += length;
            found += 1;
        }
        found
    }

    #[inline(never)]
    fn skip_varint_slow(&mut self) -> Result<(), Refused> {
        let bytes = self.bytes;
        let mut pos = self.at;
        for shift in 1..10u32 {
            let byte = *bytes.get(pos).ok_or_else(|| Self::short("a varint"))?;
            pos += 1;
            if byte < 0x80 {
                if shift == 9 && byte > 1 {
                    return Err(Refused::damaged("a section", "holds a varint past 64 bits"));
                }
                self.at = pos;
                return Ok(());
            }
        }
        Err(Refused::damaged("a section", "holds a varint past 64 bits"))
    }

    #[inline(never)]
    fn varint_slow(&mut self, first: u8) -> Result<u64, Refused> {
        let bytes = self.bytes;
        let mut pos = self.at;
        if let Some(word) = self.word(pos - 1) {
            let ends = !word & 0x8080_8080_8080_8080;
            if ends != 0 {
                let length = ends.trailing_zeros() / 8 + 1;
                self.at = pos - 1 + length as usize;
                return Ok(join_sevens(word & (u64::MAX >> (64 - 8 * length))));
            }
        }
        let mut value = u64::from(first & 0x7f);
        let mut shift = 7u32;
        loop {
            let byte = *bytes.get(pos).ok_or_else(|| Self::short("a byte"))?;
            pos += 1;
            if shift == 63 && byte > 1 {
                return Err(Refused::damaged("a section", "holds a number wider than 64 bits"));
            }
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                self.at = pos;
                return Ok(value);
            }
            shift += 7;
            if shift > 63 {
                return Err(Refused::damaged("a section", "holds a number wider than 64 bits"));
            }
        }
    }

    #[inline(always)]
    pub fn varint_u32(&mut self) -> Result<u32, Refused> {
        u32::try_from(self.varint()?).map_err(|_| Refused::damaged("a section", "holds a count wider than 32 bits"))
    }

    #[inline(always)]
    pub fn count(&mut self) -> Result<usize, Refused> {
        Ok(self.varint_u32()? as usize)
    }

    #[inline(always)]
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

    pub(crate) fn unpack_signed(&mut self, count: usize, out: &mut Vec<i64>) -> Result<(), Refused> {
        let base = self.zigzag()?;
        let width = self.width()?;
        let bytes = self.raw(packed_bytes(count, width))?;
        unpack_range(bytes, width, 0..count, out, |value| base.wrapping_add(value as i64));
        Ok(())
    }

    pub(crate) fn unpack_varint(&mut self, count: usize, out: &mut Vec<u64>) -> Result<(), Refused> {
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

    pub(crate) fn unpack_zigzag_varint(&mut self, count: usize, out: &mut Vec<i64>) -> Result<(), Refused> {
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

fn join_sevens(word: u64) -> u64 {
    let pairs = (word & 0x007f_007f_007f_007f) | ((word & 0x7f00_7f00_7f00_7f00) >> 1);
    let fours = (pairs & 0x0000_3fff_0000_3fff) | ((pairs & 0x3fff_0000_3fff_0000) >> 2);
    (fours & 0x0fff_ffff) | ((fours & 0x0fff_ffff_0000_0000) >> 4)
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

pub(crate) fn unpack_range<T>(bytes: &[u8], width: u32, range: std::ops::Range<usize>, out: &mut Vec<T>, map: impl Fn(u64) -> T) {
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
