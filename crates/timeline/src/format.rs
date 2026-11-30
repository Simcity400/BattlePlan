use crate::Error;

pub const FORMAT_VERSION: u32 = 5;
pub const KEYFRAME_EVERY: u32 = 16;

pub(crate) const MAGIC: [u8; 8] = *b"BPTLINE\x01";
pub(crate) const FIXED_HEADER: usize = 256;
pub(crate) const KIND_AT: usize = 196;
pub(crate) const CREATION_AT: u64 = 228;
pub(crate) const SLOT_OFFSETS: [usize; 2] = [64, 128];
pub(crate) const SLOT_LEN: usize = 64;
const SLOT_BODY: usize = 36;
pub(crate) const DIR_SLOT: usize = 24;
pub(crate) const DIR_ENTRY: usize = 2 * DIR_SLOT;
pub(crate) const INDEX_ENTRY: usize = 12;
pub(crate) const RECORD_HEADER: usize = 32;
pub(crate) const ENTRY: usize = 24;
pub(crate) const RECORD_MAGIC: u32 = u32::from_le_bytes(*b"BPTR");
pub(crate) const MAX_ENTRIES: usize = 64;
pub(crate) const MAX_RECORD: usize = RECORD_HEADER + MAX_ENTRIES * ENTRY;
pub(crate) const NONE: u32 = u32::MAX;
pub(crate) const DAY_BASE: u8 = u8::MAX;
pub(crate) const MAX_KEY_BYTES: usize = 1 << 20;

pub(crate) const READING: u8 = 1;
pub(crate) const DAY: u8 = 4;
pub(crate) const KEY: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Chain,
    Stream,
}

impl Kind {
    fn code(self) -> u32 {
        match self {
            Self::Chain => 1,
            Self::Stream => 2,
        }
    }

    fn of_code(code: u32) -> Option<Self> {
        match code {
            1 => Some(Self::Chain),
            2 => Some(Self::Stream),
            _ => None,
        }
    }

    fn entry_len(self) -> usize {
        match self {
            Self::Chain => DIR_ENTRY,
            Self::Stream => INDEX_ENTRY,
        }
    }

    fn entries(self, span: Span) -> u64 {
        match self {
            Self::Chain => u64::from(span.day_count()),
            Self::Stream => span.hours(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    Coarse,
    Fine,
}

impl Pass {
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Coarse => 1,
            Self::Fine => 2,
        }
    }

    pub(crate) fn slot(self) -> usize {
        match self {
            Self::Coarse => 0,
            Self::Fine => DIR_SLOT,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    first: i32,
    last: i32,
}

impl Span {
    pub fn new(first: i32, last: i32) -> Option<Self> {
        (first <= last).then_some(Self { first, last })
    }

    pub fn first(self) -> i32 {
        self.first
    }

    pub fn last(self) -> i32 {
        self.last
    }

    pub fn contains(self, hour: i32) -> bool {
        (self.first..=self.last).contains(&hour)
    }

    pub fn day_count(self) -> u32 {
        (absolute_day(self.last) - absolute_day(self.first) + 1) as u32
    }

    pub fn day_of(self, hour: i32) -> u32 {
        (absolute_day(hour) - absolute_day(self.first)) as u32
    }

    pub fn day_start(self, day: u32) -> i32 {
        let start = (absolute_day(self.first) + i64::from(day)) * 24;
        start.max(i64::from(self.first)) as i32
    }

    pub fn day_end(self, day: u32) -> i32 {
        let end = (absolute_day(self.first) + i64::from(day)) * 24 + 23;
        end.min(i64::from(self.last)) as i32
    }

    pub(crate) fn hours(self) -> u64 {
        (i64::from(self.last) - i64::from(self.first) + 1) as u64
    }

    pub(crate) fn complete_days(self, frontier: i32) -> u32 {
        let day = self.day_of(frontier);
        if self.day_end(day) == frontier { day + 1 } else { day }
    }
}

fn absolute_day(hour: i32) -> i64 {
    i64::from(hour).div_euclid(24)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ref {
    pub offset: u64,
    pub len: u32,
    pub crc: u32,
}

impl Ref {
    pub(crate) fn end(self) -> Option<u64> {
        self.offset.checked_add(u64::from(self.len))
    }
}

pub(crate) fn crc(parts: &[&[u8]]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize()
}

pub(crate) fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default())
}

pub(crate) fn i32_at(bytes: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default())
}

pub(crate) fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or_default())
}

fn put(out: &mut [u8], at: usize, bytes: &[u8]) {
    out[at..at + bytes.len()].copy_from_slice(bytes);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub span: Span,
    pub kind: Kind,
    pub header_len: u64,
    pub directory: u64,
    pub data_start: u64,
    pub initial: Ref,
    pub key: Vec<u8>,
    pub creation: u64,
}

impl Header {
    pub(crate) fn new(span: Span, key: Vec<u8>, creation: u64) -> Self {
        Self::of(Kind::Chain, span, key, creation)
    }

    pub(crate) fn of(kind: Kind, span: Span, key: Vec<u8>, creation: u64) -> Self {
        let header_len = round8(FIXED_HEADER as u64 + key.len() as u64);
        let directory = header_len;
        let data_start = round8(directory + kind.entries(span) * kind.entry_len() as u64);
        let initial = Ref { offset: data_start, len: 0, crc: 0 };
        Self { span, kind, header_len, directory, data_start, initial, key, creation }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = vec![0; self.header_len as usize];
        put(&mut out, 0, &MAGIC);
        put(&mut out, 8, &FORMAT_VERSION.to_le_bytes());
        put(&mut out, 12, &(self.header_len as u32).to_le_bytes());
        put(&mut out, 16, &self.span.first.to_le_bytes());
        put(&mut out, 20, &self.span.last.to_le_bytes());
        put(&mut out, 24, &(self.kind.entries(self.span) as u32).to_le_bytes());
        put(&mut out, 28, &(self.kind.entry_len() as u32).to_le_bytes());
        put(&mut out, 32, &self.directory.to_le_bytes());
        put(&mut out, 40, &self.data_start.to_le_bytes());
        put(&mut out, 48, &self.initial.offset.to_le_bytes());
        put(&mut out, 56, &self.initial.len.to_le_bytes());
        put(&mut out, 60, &self.initial.crc.to_le_bytes());
        put(&mut out, 192, &(self.key.len() as u32).to_le_bytes());
        put(&mut out, KIND_AT, &self.kind.code().to_le_bytes());
        put(&mut out, CREATION_AT as usize, &self.creation.to_le_bytes());
        put(&mut out, FIXED_HEADER, &self.key);
        let sum = crc(&[&out[..64], &out[192..252], &self.key]);
        put(&mut out, 252, &sum.to_le_bytes());
        out
    }

    pub(crate) fn decode(fixed: &[u8], key: impl FnOnce(u64, usize) -> Result<Option<Vec<u8>>, Error>) -> Result<Self, Error> {
        if fixed.len() < FIXED_HEADER || fixed[..8] != MAGIC {
            return Err(Error::Mismatch("not a timeline file"));
        }
        if u32_at(fixed, 8) != FORMAT_VERSION {
            return Err(Error::Mismatch("timeline format version"));
        }
        let key_len = u32_at(fixed, 192) as usize;
        if key_len > MAX_KEY_BYTES {
            return Err(Error::Corrupt("header key length"));
        }
        let key = key(FIXED_HEADER as u64, key_len)?.ok_or(Error::Corrupt("header is truncated"))?;
        if crc(&[&fixed[..64], &fixed[192..252], &key]) != u32_at(fixed, 252) {
            return Err(Error::Corrupt("header checksum"));
        }
        let span = Span::new(i32_at(fixed, 16), i32_at(fixed, 20)).ok_or(Error::Corrupt("header span"))?;
        let kind = Kind::of_code(u32_at(fixed, KIND_AT)).ok_or(Error::Corrupt("header kind"))?;
        let mut header = Self::of(kind, span, key, u64_at(fixed, CREATION_AT as usize));
        header.initial = Ref { offset: u64_at(fixed, 48), len: u32_at(fixed, 56), crc: u32_at(fixed, 60) };
        let consistent = u64::from(u32_at(fixed, 12)) == header.header_len
            && u64::from(u32_at(fixed, 24)) == kind.entries(span)
            && u32_at(fixed, 28) == kind.entry_len() as u32
            && u64_at(fixed, 32) == header.directory
            && u64_at(fixed, 40) == header.data_start
            && header.initial.offset == header.data_start;
        if !consistent {
            return Err(Error::Corrupt("header layout"));
        }
        Ok(header)
    }

    pub(crate) fn initial_end(&self) -> u64 {
        self.initial.offset.saturating_add(u64::from(self.initial.len))
    }

    pub(crate) fn index_offset(&self, hour: i32) -> u64 {
        self.directory + (i64::from(hour) - i64::from(self.span.first)) as u64 * INDEX_ENTRY as u64
    }

    pub(crate) fn dir_offset(&self, pass: Pass, day: u32) -> u64 {
        self.directory + u64::from(day) * DIR_ENTRY as u64 + pass.slot() as u64
    }
}

fn round8(value: u64) -> u64 {
    value.div_ceil(8) * 8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Commit {
    pub seq: u64,
    pub fine_frontier: i32,
    pub coarse_days: u32,
    pub data_end: u64,
    pub open: Option<(u64, u32)>,
}

fn slot_digest(creation: u64, body: &[u8]) -> [u8; SLOT_LEN - SLOT_BODY] {
    let mut digest = [0; SLOT_LEN - SLOT_BODY];
    digest.copy_from_slice(&blake3::Hasher::new().update(&creation.to_le_bytes()).update(body).finalize().as_bytes()[..SLOT_LEN - SLOT_BODY]);
    digest
}

impl Commit {
    pub(crate) fn encode(&self, creation: u64) -> [u8; SLOT_LEN] {
        let mut out = [0; SLOT_LEN];
        put(&mut out, 0, &self.seq.to_le_bytes());
        put(&mut out, 8, &self.fine_frontier.to_le_bytes());
        put(&mut out, 12, &self.coarse_days.to_le_bytes());
        put(&mut out, 16, &self.data_end.to_le_bytes());
        let (offset, len) = self.open.unwrap_or((0, 0));
        put(&mut out, 24, &offset.to_le_bytes());
        put(&mut out, 32, &len.to_le_bytes());
        let digest = slot_digest(creation, &out[..SLOT_BODY]);
        put(&mut out, SLOT_BODY, &digest);
        out
    }

    pub(crate) fn decode(bytes: &[u8; SLOT_LEN], creation: u64) -> Option<Self> {
        if bytes[SLOT_BODY..] != slot_digest(creation, &bytes[..SLOT_BODY]) {
            return None;
        }
        let (offset, len) = (u64_at(bytes, 24), u32_at(bytes, 32));
        Some(Self {
            seq: u64_at(bytes, 0),
            fine_frontier: i32_at(bytes, 8),
            coarse_days: u32_at(bytes, 12),
            data_end: u64_at(bytes, 16),
            open: (len != 0).then_some((offset, len)),
        })
    }

    pub(crate) fn slot(&self) -> usize {
        SLOT_OFFSETS[(self.seq % 2) as usize]
    }

    pub(crate) fn fits(&self, header: &Header, file_len: u64) -> bool {
        let initial_end = header.initial_end();
        header.span.contains(self.fine_frontier)
            && (header.kind == Kind::Chain || (self.coarse_days == 0 && self.open.is_none()))
            && self.coarse_days <= header.span.day_count()
            && self.data_end >= initial_end
            && self.data_end <= file_len
            && self.open.is_none_or(|(offset, len)| {
                offset >= initial_end && offset.saturating_add(u64::from(len)) <= self.data_end
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DirSlot {
    pub record: Option<(u64, u32)>,
    pub last_change: u32,
}

impl DirSlot {
    fn sum(bytes: &[u8], pass: Pass, day: u32, creation: u64) -> u32 {
        crc(&[&creation.to_le_bytes(), &[pass.code()], &day.to_le_bytes(), &bytes[..20]])
    }

    pub(crate) fn encode(&self, pass: Pass, day: u32, creation: u64) -> [u8; DIR_SLOT] {
        let mut out = [0; DIR_SLOT];
        let (offset, len) = self.record.unwrap_or((0, 0));
        put(&mut out, 0, &offset.to_le_bytes());
        put(&mut out, 8, &len.to_le_bytes());
        put(&mut out, 12, &self.last_change.to_le_bytes());
        let sum = Self::sum(&out, pass, day, creation);
        put(&mut out, 20, &sum.to_le_bytes());
        out
    }

    pub(crate) fn decode(bytes: &[u8], pass: Pass, day: u32, creation: u64) -> Option<Self> {
        if bytes.len() != DIR_SLOT || Self::sum(bytes, pass, day, creation) != u32_at(bytes, 20) {
            return None;
        }
        let (offset, len) = (u64_at(bytes, 0), u32_at(bytes, 8));
        Some(Self { record: (len != 0).then_some((offset, len)), last_change: u32_at(bytes, 12) })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RecordHeader {
    pub pass: Pass,
    pub partial: bool,
    pub count: usize,
    pub day: u32,
    pub prev: u32,
    pub key: u32,
    pub last_hour: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub hour: i32,
    pub role: u8,
    pub base: u8,
    pub payload: Ref,
}

impl Entry {
    pub(crate) fn is(&self, role: u8) -> bool {
        self.role & role != 0
    }

    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.hour.to_le_bytes());
        out.extend_from_slice(&[self.role, self.base, 0, 0]);
        out.extend_from_slice(&self.payload.offset.to_le_bytes());
        out.extend_from_slice(&self.payload.len.to_le_bytes());
        out.extend_from_slice(&self.payload.crc.to_le_bytes());
    }

    pub(crate) fn decode(bytes: &[u8]) -> Self {
        Self {
            hour: i32_at(bytes, 0),
            role: bytes[4],
            base: bytes[5],
            payload: Ref { offset: u64_at(bytes, 8), len: u32_at(bytes, 16), crc: u32_at(bytes, 20) },
        }
    }
}

pub(crate) fn encode_record(header: &RecordHeader, entries: &[Entry], out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&RECORD_MAGIC.to_le_bytes());
    out.extend_from_slice(&[header.pass.code(), u8::from(header.partial)]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&header.day.to_le_bytes());
    out.extend_from_slice(&header.prev.to_le_bytes());
    out.extend_from_slice(&header.key.to_le_bytes());
    out.extend_from_slice(&header.last_hour.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    let crc_at = out.len();
    out.extend_from_slice(&[0; 4]);
    for entry in entries {
        entry.encode(out);
    }
    let sum = crc(&[&out[start..crc_at], &out[crc_at + 4..]]);
    out[crc_at..crc_at + 4].copy_from_slice(&sum.to_le_bytes());
}

pub(crate) fn decode_record(bytes: &[u8]) -> Result<RecordHeader, Error> {
    if bytes.len() < RECORD_HEADER || u32_at(bytes, 0) != RECORD_MAGIC {
        return Err(Error::Corrupt("record magic"));
    }
    let count = usize::from(u16::from_le_bytes([bytes[6], bytes[7]]));
    if count > MAX_ENTRIES || bytes.len() != RECORD_HEADER + count * ENTRY {
        return Err(Error::Corrupt("record length"));
    }
    if crc(&[&bytes[..28], &bytes[RECORD_HEADER..]]) != u32_at(bytes, 28) {
        return Err(Error::Corrupt("record checksum"));
    }
    let pass = match bytes[4] {
        1 => Pass::Coarse,
        2 => Pass::Fine,
        _ => return Err(Error::Corrupt("record pass")),
    };
    Ok(RecordHeader {
        pass,
        partial: bytes[5] == 1,
        count,
        day: u32_at(bytes, 8),
        prev: u32_at(bytes, 12),
        key: u32_at(bytes, 16),
        last_hour: i32_at(bytes, 20),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn commit() -> impl Strategy<Value = Commit> {
        (any::<u64>(), any::<i32>(), any::<u32>(), any::<u64>(), proptest::option::of((any::<u64>(), 1u32..))).prop_map(
            |(seq, fine_frontier, coarse_days, data_end, open)| Commit { seq, fine_frontier, coarse_days, data_end, open },
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4096))]

        #[test]
        fn a_slot_write_torn_at_any_set_of_bytes_decodes_only_as_the_old_or_the_new_commit(
            old in commit(),
            new in commit(),
            landed in any::<u64>(),
            creation in any::<u64>(),
        ) {
            let before = old.encode(creation);
            let after = new.encode(creation);
            let hybrid: [u8; SLOT_LEN] = std::array::from_fn(|at| if landed >> at & 1 == 1 { after[at] } else { before[at] });
            match Commit::decode(&hybrid, creation) {
                None => {}
                Some(decoded) if decoded == new => prop_assert_eq!(hybrid, after),
                Some(decoded) if decoded == old => prop_assert_eq!(hybrid, before),
                Some(decoded) => prop_assert!(false, "a torn write validated as a third commit {:?}", decoded),
            }
        }
    }
}
