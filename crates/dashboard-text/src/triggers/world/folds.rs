
use crate::triggers::{Failure, refusal::refused};
use replay_data::rows::LexicalTokenRow;
use std::collections::BTreeMap;

const EMPTY: u32 = u32::MAX;
const BUCKETS: usize = 16;

#[cfg(test)]
thread_local! {
    pub(super) static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Copy)]
struct Slot {
    hash: u32,
    row: u32,
}

struct Bucket {
    slots: Box<[Slot]>,
    shift: u32,
    ambiguous: BTreeMap<u32, u32>,
}

impl Bucket {
    fn find(&self, rows: &[LexicalTokenRow], hash: u32, mixed: u64, literal: &[u8]) -> Result<u32, usize> {
        let mask = self.slots.len() - 1;
        let mut slot = ((mixed << 4) >> self.shift) as usize & mask;
        loop {
            let entry = self.slots[slot];
            if entry.row == EMPTY {
                return Err(slot);
            }
            if entry.hash == hash
                && rows[entry.row as usize].literal.eq_ignore_ascii_case(literal)
            {
                return Ok(entry.row);
            }
            slot = (slot + 1) & mask;
        }
    }

    fn insert(&mut self, rows: &[LexicalTokenRow], at: u32, hash: u32, mixed: u64) {
        let literal = &rows[at as usize].literal;
        match self.find(rows, hash, mixed, literal) {
            Ok(first) => {
                self.ambiguous.insert(first, at);
            }
            Err(slot) => {
                self.slots[slot] = Slot { hash, row: at };
            }
        }
    }
}

pub(super) struct Folds {
    buckets: [Bucket; BUCKETS],
}

fn several(literal: &[u8]) -> Failure {
    refused(format!(
        "{} names several lexer tokens",
        String::from_utf8_lossy(literal)
    ))
}

#[inline]
fn hash(literal: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &byte in literal {
        hash = (hash ^ u64::from(byte.to_ascii_lowercase())).wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

#[inline]
fn mix(h: u64) -> u64 {
    h.wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

impl Folds {
    pub(super) fn read(rows: &[LexicalTokenRow]) -> Self {
        #[cfg(test)]
        BUILDS.with(|builds| builds.set(builds.get() + 1));
        if rows.len() < 4096 {
            let mut per_bucket: [Vec<(u32, u32, u64)>; BUCKETS] = std::array::from_fn(|_| Vec::new());
            for (at, row) in rows.iter().enumerate() {
                let h = hash(&row.literal);
                let m = mix(h);
                per_bucket[(m >> 60) as usize].push((at as u32, h as u32, m));
            }
            let buckets = std::array::from_fn(|b| {
                let items = &per_bucket[b];
                let slots = (items.len() * 2).max(2).next_power_of_two();
                let mut bucket = Bucket {
                    slots: vec![Slot { hash: 0, row: EMPTY }; slots].into_boxed_slice(),
                    shift: 64 - slots.trailing_zeros(),
                    ambiguous: BTreeMap::new(),
                };
                for &(at, h32, m) in items {
                    bucket.insert(rows, at, h32, m);
                }
                bucket
            });
            return Self { buckets };
        }
        let chunk_len = rows.len().div_ceil(12).max(2048);
        let chunks: Vec<(usize, &[LexicalTokenRow])> = rows
            .chunks(chunk_len)
            .enumerate()
            .map(|(i, s)| (i * chunk_len, s))
            .collect();
        let hashed_parts: Vec<[Vec<(u32, u32, u64)>; BUCKETS]> =
            content_reader_layers::parallel::map(&chunks, |&(base, slice)| {
                let cap = (slice.len() / BUCKETS).saturating_add(16);
                let mut local: [Vec<(u32, u32, u64)>; BUCKETS] =
                    std::array::from_fn(|_| Vec::with_capacity(cap));
                for (offset, row) in slice.iter().enumerate() {
                    let h = hash(&row.literal);
                    let m = mix(h);
                    local[(m >> 60) as usize].push(((base + offset) as u32, h as u32, m));
                }
                local
            });
        let bucket_ids: [usize; BUCKETS] = std::array::from_fn(|i| i);
        let built: Vec<Bucket> = content_reader_layers::parallel::map(&bucket_ids, |&b| {
            let count: usize = hashed_parts.iter().map(|p| p[b].len()).sum();
            let slots = (count * 2).max(2).next_power_of_two();
            let mut bucket = Bucket {
                slots: vec![Slot { hash: 0, row: EMPTY }; slots].into_boxed_slice(),
                shift: 64 - slots.trailing_zeros(),
                ambiguous: BTreeMap::new(),
            };
            for part in &hashed_parts {
                for &(at, h32, m) in &part[b] {
                    bucket.insert(rows, at, h32, m);
                }
            }
            bucket
        });
        let mut iter = built.into_iter();
        Self {
            buckets: std::array::from_fn(|_| iter.next().expect("all buckets built")),
        }
    }

    pub(super) fn get(&self, rows: &[LexicalTokenRow], name: &[u8]) -> Result<Option<u32>, Failure> {
        let h = hash(name);
        let m = mix(h);
        let bucket = &self.buckets[(m >> 60) as usize];
        let Ok(at) = bucket.find(rows, h as u32, m, name) else {
            return Ok(None);
        };
        match bucket.ambiguous.get(&at) {
            Some(&last) => Err(several(&rows[last as usize].literal)),
            None => Ok(Some(rows[at as usize].token)),
        }
    }
}
