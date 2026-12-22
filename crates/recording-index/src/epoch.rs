use std::ops::Range;

use crate::Hour;

pub const CHUNK: usize = 1024;

pub type ChunkRange = Range<u32>;

pub const ALL_CHUNKS: ChunkRange = 0..u32::MAX;

pub fn chunks_of(keys: usize) -> ChunkRange {
    0..keys.div_ceil(CHUNK) as u32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    Packed,
    Lz4,
    Zstd,
    ZstdOn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Extent {
    pub offset: u64,
    pub stored: u32,
    pub raw: u32,
    pub codec: Codec,
    pub check: u64,
}

impl Extent {
    pub const EMPTY: Extent = Extent { offset: 0, stored: 0, raw: 0, codec: Codec::Packed, check: 0 };

    pub fn end(&self) -> u64 {
        self.offset + u64::from(self.stored)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EpochPart {
    pub after: Hour,
    pub through: Hour,
    pub changes: u32,
    pub extent: Extent,
    pub slot: Option<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum EpochParts {
    #[default]
    Empty,
    One(EpochPart),
    Many(Vec<EpochPart>),
}

impl EpochParts {
    pub fn empty() -> Self {
        Self::Empty
    }

    pub fn from_one(part: EpochPart) -> Self {
        Self::One(part)
    }

    pub fn from_vec(mut parts: Vec<EpochPart>) -> Self {
        match parts.len() {
            0 => Self::Empty,
            1 => Self::One(parts.pop().unwrap()),
            _ => Self::Many(parts),
        }
    }

    pub fn push(&mut self, part: EpochPart) {
        match std::mem::take(self) {
            Self::Empty => *self = Self::One(part),
            Self::One(first) => *self = Self::Many(vec![first, part]),
            Self::Many(mut list) => {
                list.push(part);
                *self = Self::Many(list);
            }
        }
    }

    pub fn shrink_to_fit(&mut self) {
        if let Self::Many(list) = self {
            list.shrink_to_fit();
        }
    }

    pub fn split_off(&mut self, at: usize) -> Vec<EpochPart> {
        match std::mem::take(self) {
            Self::Empty => {
                assert_eq!(at, 0);
                Vec::new()
            }
            Self::One(first) => match at {
                0 => vec![first],
                1 => {
                    *self = Self::One(first);
                    Vec::new()
                }
                _ => panic!("split_off index {at} out of bounds for len 1"),
            },
            Self::Many(mut list) => {
                let tail = list.split_off(at);
                *self = Self::from_vec(list);
                tail
            }
        }
    }

    pub fn capacity(&self) -> usize {
        match self {
            Self::Empty | Self::One(_) => 0,
            Self::Many(list) => list.capacity(),
        }
    }
}

impl std::ops::Deref for EpochParts {
    type Target = [EpochPart];

    fn deref(&self) -> &[EpochPart] {
        match self {
            Self::Empty => &[],
            Self::One(part) => std::slice::from_ref(part),
            Self::Many(list) => list,
        }
    }
}

impl std::ops::DerefMut for EpochParts {
    fn deref_mut(&mut self) -> &mut [EpochPart] {
        match self {
            Self::Empty => &mut [],
            Self::One(part) => std::slice::from_mut(part),
            Self::Many(list) => list,
        }
    }
}

impl<'a> IntoIterator for &'a EpochParts {
    type Item = &'a EpochPart;
    type IntoIter = std::slice::Iter<'a, EpochPart>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut EpochParts {
    type Item = &'a mut EpochPart;
    type IntoIter = std::slice::IterMut<'a, EpochPart>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EpochEntry {
    pub first: Hour,
    pub last: Hour,
    pub closed: bool,
    pub keys: u32,
    pub changes: u32,
    pub parts: EpochParts,
}

impl EpochEntry {
    pub fn chunks(&self) -> ChunkRange {
        chunks_of(self.keys as usize)
    }

    pub fn holds(&self, hour: Hour) -> bool {
        self.first <= hour && hour <= self.last
    }

    pub fn continue_with(&mut self, part: Option<EpochPart>, through: Hour, closed: bool) {
        if let Some(part) = part {
            self.changes += part.changes;
            self.parts.push(part);
        }
        self.last = self.last.max(through);
        self.closed = closed;
    }
}
