use std::io;

pub(crate) fn put_u8(out: &mut Vec<u8>, value: u8) {
    out.push(value);
}

pub(crate) fn put_bool(out: &mut Vec<u8>, value: bool) {
    out.push(u8::from(value));
}

pub fn put_u64(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

pub fn put_len(out: &mut Vec<u8>, len: usize) {
    put_u64(out, len as u64);
}

pub(crate) fn put_u64s(out: &mut Vec<u8>, values: &[u64]) {
    put_len(out, values.len());
    for &value in values {
        put_u64(out, value);
    }
}

pub fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_len(out, bytes.len());
    out.extend_from_slice(bytes);
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the engagement history's handed-over state does not read: {what}"))
}

pub struct Input<'a> {
    bytes: &'a [u8],
}

impl<'a> Input<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn u8(&mut self) -> io::Result<u8> {
        let (&first, rest) = self.bytes.split_first().ok_or_else(|| invalid("it ends early"))?;
        self.bytes = rest;
        Ok(first)
    }

    pub fn bool(&mut self) -> io::Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("a flag is neither 0 nor 1")),
        }
    }

    pub fn u64(&mut self) -> io::Result<u64> {
        let mut value = 0_u64;
        for shift in (0..64).step_by(7) {
            let byte = self.u8()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(invalid("a number runs past 64 bits"))
    }

    pub fn u32(&mut self) -> io::Result<u32> {
        u32::try_from(self.u64()?).map_err(|_| invalid("a country number is wider than 32 bits"))
    }

    pub fn count(&mut self) -> io::Result<usize> {
        let len = usize::try_from(self.u64()?).map_err(|_| invalid("a count does not fit"))?;
        if len > self.bytes.len() {
            return Err(invalid("a count is larger than what is left"));
        }
        Ok(len)
    }

    pub fn u64s(&mut self) -> io::Result<Vec<u64>> {
        let len = self.count()?;
        (0..len).map(|_| self.u64()).collect()
    }

    pub fn bytes(&mut self) -> io::Result<&'a [u8]> {
        let len = self.count()?;
        let (taken, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        Ok(taken)
    }

    pub fn end(&self) -> io::Result<()> {
        if self.bytes.is_empty() { Ok(()) } else { Err(invalid("bytes are left after the state")) }
    }
}
