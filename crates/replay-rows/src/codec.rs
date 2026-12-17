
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
            format: crate::FORMAT_VERSION,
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
