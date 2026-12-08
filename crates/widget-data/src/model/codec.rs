use std::fmt;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodecError {
    Truncated,
    BadTag(u8),
    BadText,
    BadNumber,
    MissingBlock(u64),
    Refused(super::Refusal),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodecError::Truncated => f.write_str("the encoded model ends early"),
            CodecError::BadTag(t) => write!(f, "unknown tag {t} in the encoded model"),
            CodecError::BadText => f.write_str("text in the encoded model is not UTF-8 or is blank"),
            CodecError::BadNumber => f.write_str("a number in the encoded model is out of range"),
            CodecError::MissingBlock(id) => write!(f, "the encoded model names history block {id:016x}, which the store does not hold"),
            CodecError::Refused(r) => write!(f, "the encoded model is refused: {r}"),
        }
    }
}

impl std::error::Error for CodecError {}

pub trait Codec: Sized {
    fn encode(&self, w: &mut Writer);
    fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError>;

    fn to_bytes(&self) -> Vec<u8> {
        let mut w = Writer::default();
        self.encode(&mut w);
        w.bytes
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, CodecError> {
        let mut r = Reader::new(bytes);
        let v = Self::decode(&mut r)?;
        if r.at != bytes.len() {
            return Err(CodecError::BadNumber);
        }
        Ok(v)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Writer {
    pub bytes: Vec<u8>,
}

const LOW: u8 = i8::MAX as u8;
const MORE: u8 = LOW + 1;
const SEVEN: u32 = LOW.count_ones();

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.bytes.push(v);
    }

    pub fn bool(&mut self, v: bool) {
        self.bytes.push(u8::from(v));
    }

    pub fn uv(&mut self, mut v: u128) {
        loop {
            let low = (v & u128::from(LOW)) as u8;
            v >>= SEVEN;
            if v == 0 {
                self.bytes.push(low);
                return;
            }
            self.bytes.push(low | MORE);
        }
    }

    pub fn u64(&mut self, v: u64) {
        self.uv(u128::from(v));
    }

    pub fn usize(&mut self, v: usize) {
        self.uv(v as u128);
    }

    pub fn i128(&mut self, v: i128) {
        self.uv(((v << 1) ^ (v >> (i128::BITS - 1))) as u128);
    }

    pub fn i64(&mut self, v: i64) {
        self.i128(i128::from(v));
    }

    pub fn f32(&mut self, v: f32) {
        self.bytes.extend_from_slice(&v.to_bits().to_le_bytes());
    }

    pub fn str(&mut self, v: &str) {
        self.usize(v.len());
        self.bytes.extend_from_slice(v.as_bytes());
    }

    pub fn opt<T>(&mut self, v: &Option<T>, f: impl FnOnce(&mut Self, &T)) {
        match v {
            Some(x) => {
                self.u8(1);
                f(self, x);
            }
            None => self.u8(0),
        }
    }

    pub fn list<T>(&mut self, v: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.usize(v.len());
        for x in v {
            f(self, x);
        }
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub fn is_done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    pub fn u8(&mut self) -> Result<u8, CodecError> {
        let b = *self.bytes.get(self.at).ok_or(CodecError::Truncated)?;
        self.at += 1;
        Ok(b)
    }

    pub fn bool(&mut self) -> Result<bool, CodecError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            t => Err(CodecError::BadTag(t)),
        }
    }

    pub fn uv(&mut self) -> Result<u128, CodecError> {
        let mut v = 0u128;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            let payload = u128::from(b & LOW);
            if shift >= u128::BITS || (shift > u128::BITS - SEVEN && payload >> (u128::BITS - shift) != 0) {
                return Err(CodecError::BadNumber);
            }
            v |= payload << shift;
            if b & MORE == 0 {
                return Ok(v);
            }
            shift += SEVEN;
        }
    }

    pub fn u64(&mut self) -> Result<u64, CodecError> {
        u64::try_from(self.uv()?).map_err(|_| CodecError::BadNumber)
    }

    pub fn usize(&mut self) -> Result<usize, CodecError> {
        usize::try_from(self.uv()?).map_err(|_| CodecError::BadNumber)
    }

    pub fn i128(&mut self) -> Result<i128, CodecError> {
        let u = self.uv()?;
        Ok(((u >> 1) as i128) ^ -((u & 1) as i128))
    }

    pub fn i64(&mut self) -> Result<i64, CodecError> {
        i64::try_from(self.i128()?).map_err(|_| CodecError::BadNumber)
    }

    pub fn f32(&mut self) -> Result<f32, CodecError> {
        let mut b = [0u8; size_of::<u32>()];
        for x in &mut b {
            *x = self.u8()?;
        }
        Ok(f32::from_bits(u32::from_le_bytes(b)))
    }

    pub fn raw(&mut self, n: usize) -> Result<&'a [u8], CodecError> {
        let end = self.at.checked_add(n).ok_or(CodecError::Truncated)?;
        let s = self.bytes.get(self.at..end).ok_or(CodecError::Truncated)?;
        self.at = end;
        Ok(s)
    }

    pub fn str(&mut self) -> Result<Arc<str>, CodecError> {
        let n = self.usize()?;
        let s = self.raw(n)?;
        std::str::from_utf8(s).map(Arc::from).map_err(|_| CodecError::BadText)
    }

    pub fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, CodecError>) -> Result<Option<T>, CodecError> {
        if self.bool()? { f(self).map(Some) } else { Ok(None) }
    }

    pub fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T, CodecError>) -> Result<Vec<T>, CodecError> {
        let n = self.usize()?;
        let mut out = Vec::with_capacity(n.min(self.bytes.len() - self.at.min(self.bytes.len())));
        for _ in 0..n {
            out.push(f(self)?);
        }
        Ok(out)
    }
}
