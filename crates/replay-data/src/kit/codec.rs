
use std::io;

thread_local! {
    static ERROR_DETAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[must_use = "hold the guard until output work completes"]
pub fn error_details_scope() -> impl Drop {
    struct Restore(bool, std::marker::PhantomData<*mut ()>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ERROR_DETAILS.set(self.0);
        }
    }
    Restore(ERROR_DETAILS.replace(true), std::marker::PhantomData)
}

pub fn with_error_details<T>(work: impl FnOnce() -> T) -> T {
    let _restore = error_details_scope();
    work()
}

pub fn error_context(error: io::Error, context: std::fmt::Arguments<'_>) -> io::Error {
    if error.kind() != io::ErrorKind::InvalidData || !ERROR_DETAILS.get() {
        return error;
    }
    match try_format(format_args!("{context}: {error}")) {
        Ok(message) => invalid(message),
        Err(error) => error,
    }
}

pub fn diagnostic_text(text: &str) -> &str {
    let mut end = text.len().min(1024);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

pub fn try_format(args: std::fmt::Arguments<'_>) -> io::Result<String> {
    struct Writer(String);
    impl std::fmt::Write for Writer {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            engine_allocation::reserve_string(&mut self.0, text.len())
                .map_err(|_| std::fmt::Error)?;
            self.0.push_str(text);
            Ok(())
        }
    }
    let mut writer = Writer(String::new());
    std::fmt::write(&mut writer, args).map_err(|_| engine_allocation::oom())?;
    Ok(writer.0)
}

pub fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn invalid_static(message: &'static str) -> io::Error {
    invalid_for_capture(message, engine_allocation::capture_active())
}

fn invalid_for_capture(message: &'static str, capture_active: bool) -> io::Error {
    if capture_active && !ERROR_DETAILS.get() {
        io::Error::from(io::ErrorKind::InvalidData)
    } else if ERROR_DETAILS.get() {
        match engine_allocation::string(message) {
            Ok(message) => invalid(message),
            Err(error) => error,
        }
    } else {
        invalid(message)
    }
}

#[cfg(test)]
#[test]
fn spool_validation_worker_details_do_not_enable_callback_diagnostics() {
    let growths = engine_allocation::growths();
    assert!(
        invalid_for_capture("callback refusal", true)
            .get_ref()
            .is_none()
    );
    assert_eq!(engine_allocation::growths(), growths);
    let error = {
        let _details = error_details_scope();
        with_error_details(|| with_error_details(|| invalid_for_capture("worker refusal", true)))
    };
    assert_eq!(error.to_string(), "worker refusal");
    assert!(
        invalid_for_capture("callback refusal", true)
            .get_ref()
            .is_none()
    );
}

pub fn put_fixed(out: &mut Vec<u8>, bytes: &[u8]) -> io::Result<()> {
    engine_allocation::reserve(out, bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(())
}

pub fn put_count64(out: &mut Vec<u8>, count: usize) -> io::Result<()> {
    let count = u64::try_from(count).map_err(|_| invalid_static("count exceeds u64"))?;
    put_fixed(out, &count.to_le_bytes())
}

pub fn put_bytes64(out: &mut Vec<u8>, bytes: &[u8]) -> io::Result<()> {
    put_count64(out, bytes.len())?;
    put_fixed(out, bytes)
}

pub fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> io::Result<()> {
    let length =
        u32::try_from(bytes.len()).map_err(|_| invalid_static("byte field exceeds u32"))?;
    let additional = bytes
        .len()
        .checked_add(4)
        .ok_or_else(engine_allocation::oom)?;
    engine_allocation::reserve(out, additional)?;
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

pub fn put_string(out: &mut Vec<u8>, value: &str) -> io::Result<()> {
    put_bytes(out, value.as_bytes())
}

pub const fn varint_len(value: u128) -> usize {
    let n = (128 - value.leading_zeros() as usize).div_ceil(7);
    if n == 0 { 1 } else { n }
}

pub const fn zigzag_i64(value: i64) -> u64 {
    ((value as u64) << 1) ^ ((value >> 63) as u64)
}

pub const fn unzigzag_i64(value: u64) -> i64 {
    ((value >> 1) as i64) ^ -((value & 1) as i64)
}

pub const fn zigzag_i32(value: i32) -> u32 {
    ((value as u32) << 1) ^ ((value >> 31) as u32)
}

pub const fn unzigzag_i32(value: u32) -> i32 {
    ((value >> 1) as i32) ^ -((value & 1) as i32)
}

pub const fn zigzag_i64_len(value: i64) -> usize {
    varint_len(zigzag_i64(value) as u128)
}

pub const fn zigzag_i32_len(value: i32) -> usize {
    varint_len(zigzag_i32(value) as u128)
}

pub fn put_varint(out: &mut Vec<u8>, mut value: u128) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub fn put_varint_u64(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub fn put_varint_u32(out: &mut Vec<u8>, value: u32) {
    put_varint_u64(out, u64::from(value));
}

pub fn put_varint_usize(out: &mut Vec<u8>, value: usize) -> io::Result<()> {
    let value = u32::try_from(value).map_err(|_| invalid_static("nested collection count exceeds u32"))?;
    put_varint_u32(out, value);
    Ok(())
}

pub fn put_zigzag_i64(out: &mut Vec<u8>, value: i64) {
    put_varint_u64(out, zigzag_i64(value));
}

pub fn put_zigzag_i32(out: &mut Vec<u8>, value: i32) {
    put_varint_u32(out, zigzag_i32(value));
}

pub const fn varint_u32_len(value: u32) -> usize {
    varint_len(value as u128)
}

pub const fn varint_u64_len(value: u64) -> usize {
    varint_len(value as u128)
}

pub fn compact_bytes_len(bytes: &[u8]) -> io::Result<usize> {
    let len = u32::try_from(bytes.len()).map_err(|_| invalid_static("byte field exceeds u32"))?;
    engine_allocation::add(varint_u32_len(len), bytes.len())
}

pub fn put_compact_bytes(out: &mut Vec<u8>, bytes: &[u8]) -> io::Result<()> {
    let len = u32::try_from(bytes.len()).map_err(|_| invalid_static("byte field exceeds u32"))?;
    put_varint_u32(out, len);
    out.extend_from_slice(bytes);
    Ok(())
}

pub const fn handle_u64_len(value: u64) -> usize {
    varint_u32_len((value >> 32) as u32) + varint_u32_len(value as u32)
}

pub fn put_handle_u64(out: &mut Vec<u8>, value: u64) {
    put_varint_u32(out, (value >> 32) as u32);
    put_varint_u32(out, value as u32);
}

pub fn handle_list_len(values: &[u64]) -> io::Result<usize> {
    if values.is_empty() {
        return Ok(1);
    }
    let count = u32::try_from(values.len()).map_err(|_| invalid_static("nested collection count exceeds u32"))?;
    let first_hi = (values[0] >> 32) as u32;
    let same_hi = values.iter().all(|&value| (value >> 32) as u32 == first_hi);
    let header = (u64::from(count) << 1) | u64::from(same_hi);
    let mut size = varint_u64_len(header);
    if same_hi {
        let mut prev = values[0] as u32;
        size = engine_allocation::add(size, varint_u32_len(first_hi) + varint_u32_len(prev))?;
        for &value in &values[1..] {
            let lo = value as u32;
            size = engine_allocation::add(size, zigzag_i64_len(i64::from(lo) - i64::from(prev)))?;
            prev = lo;
        }
    } else {
        for &value in values {
            size = engine_allocation::add(size, handle_u64_len(value))?;
        }
    }
    Ok(size)
}

pub fn put_handle_list(out: &mut Vec<u8>, values: &[u64]) -> io::Result<()> {
    if values.is_empty() {
        out.push(0);
        return Ok(());
    }
    let count = u32::try_from(values.len()).map_err(|_| invalid_static("nested collection count exceeds u32"))?;
    let first_hi = (values[0] >> 32) as u32;
    let same_hi = values.iter().all(|&value| (value >> 32) as u32 == first_hi);
    let header = (u64::from(count) << 1) | u64::from(same_hi);
    put_varint_u64(out, header);
    if same_hi {
        let mut prev = values[0] as u32;
        put_varint_u32(out, first_hi);
        put_varint_u32(out, prev);
        for &value in &values[1..] {
            let lo = value as u32;
            put_zigzag_i64(out, i64::from(lo) - i64::from(prev));
            prev = lo;
        }
    } else {
        for &value in values {
            put_handle_u64(out, value);
        }
    }
    Ok(())
}

pub fn u32_delta_list_len(values: &[u32]) -> io::Result<usize> {
    let count = u32::try_from(values.len()).map_err(|_| invalid_static("nested collection count exceeds u32"))?;
    let mut size = varint_u32_len(count);
    if let Some((&first, rest)) = values.split_first() {
        size = engine_allocation::add(size, varint_u32_len(first))?;
        let mut prev = first;
        for &value in rest {
            size = engine_allocation::add(size, zigzag_i64_len(i64::from(value) - i64::from(prev)))?;
            prev = value;
        }
    }
    Ok(size)
}

pub fn put_u32_delta_list(out: &mut Vec<u8>, values: &[u32]) -> io::Result<()> {
    put_varint_usize(out, values.len())?;
    if let Some((&first, rest)) = values.split_first() {
        put_varint_u32(out, first);
        let mut prev = first;
        for &value in rest {
            put_zigzag_i64(out, i64::from(value) - i64::from(prev));
            prev = value;
        }
    }
    Ok(())
}

pub const MAX_SPARSE_I64_VEC_LEN: usize = 1_048_576;

pub fn sparse_i64_vec_len(values: &[i64]) -> io::Result<usize> {
    let len = u32::try_from(values.len()).map_err(|_| invalid_static("nested collection count exceeds u32"))?;
    let mut size = varint_u32_len(len);
    if len == 0 {
        return Ok(size);
    }
    if values.len() > MAX_SPARSE_I64_VEC_LEN {
        let dense_marker = u64::from(len) + 1;
        size = engine_allocation::add(size, varint_u64_len(dense_marker))?;
        for &value in values {
            size = engine_allocation::add(size, zigzag_i64_len(value))?;
        }
        return Ok(size);
    }
    let nonzero = values.iter().filter(|&&v| v != 0).count() as u32;
    size = engine_allocation::add(size, varint_u32_len(nonzero))?;
    let mut prev = 0_u32;
    let mut first = true;
    for (idx, &value) in values.iter().enumerate() {
        if value != 0 {
            let idx_u32 = idx as u32;
            let delta = if first { idx_u32 } else { idx_u32 - prev - 1 };
            size = engine_allocation::add(size, varint_u32_len(delta) + zigzag_i64_len(value))?;
            prev = idx_u32;
            first = false;
        }
    }
    Ok(size)
}

pub fn put_sparse_i64_vec(out: &mut Vec<u8>, values: &[i64]) -> io::Result<()> {
    let len = u32::try_from(values.len()).map_err(|_| invalid_static("nested collection count exceeds u32"))?;
    put_varint_u32(out, len);
    if len == 0 {
        return Ok(());
    }
    if values.len() > MAX_SPARSE_I64_VEC_LEN {
        put_varint_u64(out, u64::from(len) + 1);
        for &value in values {
            put_zigzag_i64(out, value);
        }
        return Ok(());
    }
    let nonzero = values.iter().filter(|&&v| v != 0).count() as u32;
    put_varint_u32(out, nonzero);
    let mut prev = 0_u32;
    let mut first = true;
    for (idx, &value) in values.iter().enumerate() {
        if value != 0 {
            let idx_u32 = idx as u32;
            let delta = if first { idx_u32 } else { idx_u32 - prev - 1 };
            put_varint_u32(out, delta);
            put_zigzag_i64(out, value);
            prev = idx_u32;
            first = false;
        }
    }
    Ok(())
}

pub struct Decoder<'a> {
    bytes: &'a [u8],
    pub format: u16,
    pub recorded_fields: usize,
}

macro_rules! number {
    ($name:ident, $ty:ty) => {
        pub fn $name(&mut self) -> io::Result<$ty> {
            Ok(<$ty>::from_le_bytes(
                self.take(size_of::<$ty>())?.try_into().unwrap(),
            ))
        }
    };
}

impl<'a> Decoder<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            format: crate::kit::FORMAT_VERSION,
            recorded_fields: usize::MAX,
        }
    }
    pub fn remaining(&self) -> usize {
        self.bytes.len()
    }
    pub fn rest(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn take(&mut self, length: usize) -> io::Result<&'a [u8]> {
        if length > self.bytes.len() {
            return Err(invalid_static("truncated field"));
        }
        let (head, tail) = self.bytes.split_at(length);
        self.bytes = tail;
        Ok(head)
    }
    pub fn finish(self) -> io::Result<()> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(invalid_static("trailing bytes"))
        }
    }
    number!(i8, i8);
    number!(i16, i16);
    number!(u128, u128);
    number!(i128, i128);
    number!(u8, u8);
    number!(u16, u16);
    number!(u32, u32);
    number!(u64, u64);
    number!(i32, i32);
    number!(i64, i64);
    pub fn varint(&mut self) -> io::Result<u128> {
        if let Some((&byte, rest)) = self.bytes.split_first()
            && byte < 0x80
        {
            self.bytes = rest;
            return Ok(u128::from(byte));
        }
        self.varint_groups()
    }

    pub fn varint_u64(&mut self) -> io::Result<u64> {
        u64::try_from(self.varint()?).map_err(|_| invalid_static("varint exceeds u64"))
    }

    pub fn varint_u32(&mut self) -> io::Result<u32> {
        u32::try_from(self.varint()?).map_err(|_| invalid_static("varint exceeds u32"))
    }

    pub fn varint_usize(&mut self) -> io::Result<usize> {
        usize::try_from(self.varint_u32()?)
            .map_err(|_| invalid_static("collection length exceeds address space"))
    }

    pub fn varint_count(&mut self, minimum_item_bytes: usize) -> io::Result<usize> {
        let n = self.varint_usize()?;
        if n != 0 && (minimum_item_bytes == 0 || n > self.remaining() / minimum_item_bytes) {
            return Err(invalid_static(
                "collection length exceeds remaining payload",
            ));
        }
        Ok(n)
    }

    pub fn zigzag_i64(&mut self) -> io::Result<i64> {
        Ok(unzigzag_i64(self.varint_u64()?))
    }

    pub fn zigzag_i32(&mut self) -> io::Result<i32> {
        Ok(unzigzag_i32(self.varint_u32()?))
    }

    pub fn compact_bytes(&mut self) -> io::Result<Vec<u8>> {
        let len = self.varint_count(1)?;
        engine_allocation::copy_vec(self.take(len)?)
    }

    pub fn handle_u64(&mut self) -> io::Result<u64> {
        let hi = self.varint_u32()?;
        let lo = self.varint_u32()?;
        Ok((u64::from(hi) << 32) | u64::from(lo))
    }

    pub fn handle_list(&mut self) -> io::Result<Vec<u64>> {
        let header = self.varint_u64()?;
        if header == 0 {
            return Ok(Vec::new());
        }
        let same_hi = header & 1 != 0;
        let count_u64 = header >> 1;
        if count_u64 == 0 {
            return Err(invalid_static("noncanonical empty handle list"));
        }
        let count_u32 = u32::try_from(count_u64).map_err(|_| invalid_static("nested collection count exceeds u32"))?;
        let count = usize::try_from(count_u32).map_err(|_| invalid_static("collection length exceeds address space"))?;
        let min_item = if same_hi { 1 } else { 2 };
        if count > self.remaining() / min_item {
            return Err(invalid_static("collection length exceeds remaining payload"));
        }
        let mut out = engine_allocation::vec(count)?;
        if same_hi {
            let hi = u64::from(self.varint_u32()?) << 32;
            let mut prev = self.varint_u32()?;
            out.push(hi | u64::from(prev));
            for _ in 1..count {
                let delta = self.zigzag_i64()?;
                let next = i64::from(prev)
                    .checked_add(delta)
                    .and_then(|value| u32::try_from(value).ok())
                    .ok_or_else(|| invalid_static("handle list delta out of u32 range"))?;
                out.push(hi | u64::from(next));
                prev = next;
            }
        } else {
            for _ in 0..count {
                out.push(self.handle_u64()?);
            }
            let first_hi = (out[0] >> 32) as u32;
            if out.iter().all(|&value| (value >> 32) as u32 == first_hi) {
                return Err(invalid_static("noncanonical handle list encoding"));
            }
        }
        Ok(out)
    }

    pub fn u32_delta_list(&mut self) -> io::Result<Vec<u32>> {
        let count = self.varint_count(1)?;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut out = engine_allocation::vec(count)?;
        let mut prev = self.varint_u32()?;
        out.push(prev);
        for _ in 1..count {
            let delta = self.zigzag_i64()?;
            let next = i64::from(prev)
                .checked_add(delta)
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| invalid_static("u32 delta out of range"))?;
            out.push(next);
            prev = next;
        }
        Ok(out)
    }

    pub fn sparse_i64_vec(&mut self) -> io::Result<Vec<i64>> {
        let len = self.varint_usize()?;
        if len == 0 {
            return Ok(Vec::new());
        }
        let nonzero = self.varint_u64()?;
        if nonzero == (len as u64).saturating_add(1) {
            if len <= MAX_SPARSE_I64_VEC_LEN || len > self.bytes.len() {
                return Err(invalid_static("sparse i64 vector length out of range"));
            }
            let mut out = engine_allocation::vec(len)?;
            for _ in 0..len {
                out.push(self.zigzag_i64()?);
            }
            return Ok(out);
        }
        let nonzero = usize::try_from(nonzero).map_err(|_| invalid_static("sparse i64 vector length out of range"))?;
        if nonzero > len || len > MAX_SPARSE_I64_VEC_LEN || nonzero.saturating_mul(2) > self.bytes.len() {
            return Err(invalid_static("sparse i64 vector length out of range"));
        }
        let mut out = engine_allocation::default_vec(len)?;
        let mut prev = 0_usize;
        for at in 0..nonzero {
            let delta = self.varint_usize()?;
            let idx = if at == 0 {
                delta
            } else {
                prev.checked_add(1)
                    .and_then(|next| next.checked_add(delta))
                    .ok_or_else(|| invalid_static("sparse i64 vector index overflow"))?
            };
            if idx >= len {
                return Err(invalid_static("sparse i64 vector index out of range"));
            }
            let value = self.zigzag_i64()?;
            if value == 0 {
                return Err(invalid_static("noncanonical zero sparse i64 vector entry"));
            }
            out[idx] = value;
            prev = idx;
        }
        Ok(out)
    }

    fn varint_groups(&mut self) -> io::Result<u128> {
        let mut value = 0_u128;
        for index in 0..19 {
            let byte = self.u8()?;
            let payload = byte & 0x7f;
            if index == 18 && (payload > 3 || byte & 0x80 != 0) {
                return Err(invalid_static("varint exceeds u128"));
            }
            value |= u128::from(payload) << (index * 7);
            if byte & 0x80 == 0 {
                if index != 0 && payload == 0 {
                    return Err(invalid_static("noncanonical overlong varint"));
                }
                return Ok(value);
            }
        }
        Err(invalid_static("varint exceeds u128"))
    }

    pub fn bool(&mut self) -> io::Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid_static("invalid boolean")),
        }
    }
    pub fn count(&mut self, minimum_item_bytes: usize) -> io::Result<usize> {
        let n = self.u32()? as usize;
        if minimum_item_bytes == 0 || n > self.remaining() / minimum_item_bytes {
            return Err(invalid_static(
                "collection length exceeds remaining payload",
            ));
        }
        Ok(n)
    }
    pub fn count64(&mut self, minimum_item_bytes: usize) -> io::Result<usize> {
        let n = usize::try_from(self.u64()?)
            .map_err(|_| invalid_static("collection length exceeds address space"))?;
        if minimum_item_bytes == 0 || n > self.remaining() / minimum_item_bytes {
            return Err(invalid_static(
                "collection length exceeds remaining payload",
            ));
        }
        Ok(n)
    }
    pub fn bytes64(&mut self) -> io::Result<Vec<u8>> {
        let n = self.count64(1)?;
        engine_allocation::copy_vec(self.take(n)?)
    }
    pub fn string64(&mut self) -> io::Result<String> {
        String::from_utf8(self.bytes64()?).map_err(|_| invalid_static("invalid UTF-8 string"))
    }
    pub fn bytes(&mut self) -> io::Result<Vec<u8>> {
        let n = self.u32()? as usize;
        engine_allocation::copy_vec(self.take(n)?)
    }
    pub fn string(&mut self) -> io::Result<String> {
        String::from_utf8(self.bytes()?).map_err(|_| invalid_static("invalid UTF-8 string"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hostile_lengths_and_tags_fail_before_allocation() {
        assert!(Decoder::new(&u32::MAX.to_le_bytes()).bytes().is_err());
        assert!(Decoder::new(&u32::MAX.to_le_bytes()).count(1).is_err());
        assert!(Decoder::new(&[2]).bool().is_err());
        assert!(Decoder::new(&[0]).finish().is_err());
    }

    #[test]
    fn varints_preserve_full_width_values_with_canonical_bytes() {
        let mut u64_max_bytes = vec![0xff; 9];
        u64_max_bytes.push(1);
        let mut difference_max_bytes = vec![0xff; 9];
        difference_max_bytes.push(3);
        let mut u128_max_bytes = vec![0xff; 18];
        u128_max_bytes.push(3);
        for (value, expected) in [
            (0, vec![0]),
            (127, vec![127]),
            (128, vec![0x80, 1]),
            (u128::from(u64::MAX), u64_max_bytes),
            ((1_u128 << 65) - 1, difference_max_bytes),
            (u128::MAX, u128_max_bytes),
        ] {
            let mut encoded = Vec::new();
            put_varint(&mut encoded, value);
            assert_eq!(encoded, expected);
            encoded.push(0xff);
            let mut decoder = Decoder::new(&encoded);
            assert_eq!(decoder.varint().unwrap(), value);
            assert_eq!(decoder.u8().unwrap(), 0xff);
            decoder.finish().unwrap();
        }
    }

    #[test]
    fn varints_refuse_truncation_overflow_and_redundant_groups() {
        let mut overflow = vec![0xff; 18];
        overflow.push(4);
        let mut continued_final_group = vec![0xff; 18];
        continued_final_group.push(0x83);
        let mut overlong_zero = vec![0x80; 18];
        overlong_zero.push(0);
        for malformed in [
            Vec::new(),
            vec![0x80],
            vec![0xff; 9],
            vec![0x80, 0],
            vec![0x81, 0],
            overflow,
            continued_final_group,
            vec![0x80; 19],
            overlong_zero,
        ] {
            assert_eq!(
                Decoder::new(&malformed).varint().unwrap_err().kind(),
                io::ErrorKind::InvalidData,
                "accepted malformed varint {malformed:02x?}",
            );
        }
    }

    #[test]
    fn single_group_varints_match_the_group_loop_in_value_error_and_position() {
        let mut inputs = vec![Vec::new(), vec![0xff; 9], vec![0x80; 19]];
        for first in 0..=u8::MAX {
            inputs.push(vec![first]);
            for second in [0, 1, 0x7f, 0x80, 0xff] {
                inputs.push(vec![first, second]);
                inputs.push(vec![first, second, 0x7f]);
            }
        }
        for value in [0, 127, 128, 16_383, 16_384, u128::from(u64::MAX), u128::MAX] {
            let mut encoded = Vec::new();
            put_varint(&mut encoded, value);
            encoded.push(5);
            inputs.push(encoded);
        }
        for input in inputs {
            let mut shortcut = Decoder::new(&input);
            let mut groups = Decoder::new(&input);
            let outcome = |result: io::Result<u128>| result.map_err(|e| (e.kind(), e.to_string()));
            assert_eq!(
                outcome(shortcut.varint()),
                outcome(groups.varint_groups()),
                "{input:02x?}"
            );
            assert_eq!(shortcut.remaining(), groups.remaining(), "{input:02x?}");
        }
    }

    #[test]
    fn zigzag_and_varint_helpers_round_trip_extremes_and_reject_hostile_counts() {
        for value in [0_i64, 1, -1, 63, -64, 100_000, -100_000, i64::MIN, i64::MAX] {
            let mut out = Vec::new();
            put_zigzag_i64(&mut out, value);
            assert_eq!(out.len(), zigzag_i64_len(value));
            let mut dec = Decoder::new(&out);
            assert_eq!(dec.zigzag_i64().unwrap(), value);
            dec.finish().unwrap();
        }
        for value in [0_i32, 1, -1, 63, -64, i32::MIN, i32::MAX] {
            let mut out = Vec::new();
            put_zigzag_i32(&mut out, value);
            assert_eq!(out.len(), zigzag_i32_len(value));
            let mut dec = Decoder::new(&out);
            assert_eq!(dec.zigzag_i32().unwrap(), value);
            dec.finish().unwrap();
        }
        let mut huge = Vec::new();
        put_varint_u32(&mut huge, u32::MAX);
        assert!(Decoder::new(&huge).varint_count(1).is_err());
        let mut zero_min = Vec::new();
        put_varint_u32(&mut zero_min, 1);
        assert!(Decoder::new(&zero_min).varint_count(0).is_err());
    }
}
