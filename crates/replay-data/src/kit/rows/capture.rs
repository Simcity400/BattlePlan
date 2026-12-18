use super::{Field, RowCodec};
use crate::kit::codec::invalid_static;
use engine_allocation as allocation;
use std::{io, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub row: u32,
    pub previous: Option<u32>,
    pub diff: u64,
}

impl Pair {
    pub const fn new(row: u32, previous: Option<u32>) -> Self {
        Self {
            row,
            previous,
            diff: u64::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Merged {
    Paired,
    Unordered,
    Dense,
}

#[derive(Clone, Copy, Debug)]
pub enum Picks<'a> {
    Aligned,
    Pairs(&'a [Pair]),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Slices<'a> {
    pub ranges: &'a [Range<u128>],
    pub owners: &'a [u32],
    pub keys: &'a [u128],
}

pub type Wire<'v> = dyn FnMut(usize, Field<'_>) -> io::Result<()> + 'v;

pub trait CaptureRows {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn key(&self, at: usize) -> u128;
    fn keys(&self, out: &mut Vec<u128>) -> io::Result<()>;
    fn picked_keys(&self, picks: Picks<'_>, out: &mut Vec<u128>) -> io::Result<()>;
    fn find(&self, key: u128) -> Option<usize>;
    fn wire(&self, at: usize, visit: &mut Wire<'_>) -> io::Result<()>;
    fn wire_masked(&self, at: usize, mask: u64, visit: &mut Wire<'_>) -> io::Result<()>;
    fn previous_len(&self) -> usize;
    fn differing(&self, at: usize, before: usize) -> u64;
    fn aligned(&self) -> bool;
    fn merge(
        &self,
        narrow: bool,
        limit: usize,
        pairs: &mut Vec<Pair>,
        removed: &mut Vec<u128>,
    ) -> io::Result<Merged>;
    fn merge_slices(
        &self,
        slices: Slices<'_>,
        narrow: bool,
        pairs: &mut Vec<Pair>,
        removed: &mut Vec<u128>,
    ) -> io::Result<()>;
}

#[derive(Clone, Copy)]
pub struct Capture<'a, R> {
    rows: &'a [R],
    previous: &'a [R],
}

impl<'a, R> Capture<'a, R> {
    pub const fn new(rows: &'a [R]) -> Self {
        Self { rows, previous: &[] }
    }

    pub const fn paired(rows: &'a [R], previous: &'a [R]) -> Self {
        Self { rows, previous }
    }
}

pub fn capture<R: RowCodec>(rows: &[R], previous: &[R], visit: &mut dyn FnMut(&dyn CaptureRows)) {
    visit(&Capture::paired(rows, previous));
}

impl<R: RowCodec> CaptureRows for Capture<'_, R> {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn key(&self, at: usize) -> u128 {
        self.rows[at].key()
    }

    fn keys(&self, out: &mut Vec<u128>) -> io::Result<()> {
        allocation::reserve(out, self.rows.len())?;
        out.extend(self.rows.iter().map(R::key));
        Ok(())
    }

    fn picked_keys(&self, picks: Picks<'_>, out: &mut Vec<u128>) -> io::Result<()> {
        match picks {
            Picks::Aligned => {
                allocation::reserve(out, self.rows.len())?;
                for (row, last) in self.rows.iter().zip(self.previous) {
                    let key = row.key();
                    if last.key() != key {
                        return Err(invalid_static("A row's previous row has another key"));
                    }
                    out.push(key);
                }
            }
            Picks::Pairs(pairs) => {
                allocation::reserve(out, pairs.len())?;
                for pair in pairs {
                    let key = self
                        .rows
                        .get(pair.row as usize)
                        .ok_or_else(|| invalid_static("A changed row is past the table"))?
                        .key();
                    if let Some(before) = pair.previous {
                        let last = self
                            .previous
                            .get(before as usize)
                            .ok_or_else(|| invalid_static("A previous row is past the table"))?;
                        if last.key() != key {
                            return Err(invalid_static("A row's previous row has another key"));
                        }
                    }
                    out.push(key);
                }
            }
        }
        Ok(())
    }

    fn find(&self, key: u128) -> Option<usize> {
        self.rows.binary_search_by_key(&key, R::key).ok()
    }

    fn wire(&self, at: usize, visit: &mut Wire<'_>) -> io::Result<()> {
        self.rows[at].visit_wire(visit)
    }

    fn wire_masked(&self, at: usize, mask: u64, visit: &mut Wire<'_>) -> io::Result<()> {
        self.rows[at].visit_wire_masked(mask, visit)
    }

    fn previous_len(&self) -> usize {
        self.previous.len()
    }

    fn differing(&self, at: usize, before: usize) -> u64 {
        self.rows[at].differing_fields(&self.previous[before])
    }

    fn aligned(&self) -> bool {
        self.rows.len() == self.previous.len()
            && self
                .rows
                .iter()
                .zip(self.previous)
                .all(|(row, last)| row.key() == last.key())
    }

    fn merge(
        &self,
        narrow: bool,
        limit: usize,
        pairs: &mut Vec<Pair>,
        removed: &mut Vec<u128>,
    ) -> io::Result<Merged> {
        let (rows, last) = (self.rows, self.previous);
        pairs.clear();
        removed.clear();
        let (mut at, mut before) = (0, 0);
        let (mut newest, mut oldest) = (None, None);
        loop {
            let (key, old) = (rows.get(at).map(R::key), last.get(before).map(R::key));
            let (current, held_key) = match (key, old) {
                (None, None) => break,
                (Some(key), Some(old)) => (
                    Some(key).filter(|&key| key <= old),
                    Some(old).filter(|&old| old <= key),
                ),
                (key, old) => (key, old),
            };
            if let Some(key) = current {
                if newest.is_some_and(|newest| newest >= key) {
                    return Ok(Merged::Unordered);
                }
                newest = Some(key);
            }
            if let Some(old) = held_key {
                if oldest.is_some_and(|oldest| oldest >= old) {
                    return Ok(Merged::Unordered);
                }
                oldest = Some(old);
            }
            let (row, previous) = (index(at)?, index(before)?);
            match (current, held_key) {
                (Some(_), Some(_)) => {
                    if let Some(diff) = row_diff(&rows[at], &last[before], narrow) {
                        push_item(
                            pairs,
                            Pair {
                                row,
                                previous: Some(previous),
                                diff,
                            },
                        )?;
                    }
                    at += 1;
                    before += 1;
                }
                (Some(_), None) => {
                    push_item(pairs, Pair::new(row, None))?;
                    at += 1;
                }
                (None, Some(old)) => {
                    push_item(removed, old)?;
                    before += 1;
                }
                (None, None) => unreachable!("one side has a row"),
            }
            if pairs.len() + removed.len() > limit {
                return Ok(Merged::Dense);
            }
        }
        Ok(Merged::Paired)
    }

    fn merge_slices(
        &self,
        slices: Slices<'_>,
        narrow: bool,
        pairs: &mut Vec<Pair>,
        removed: &mut Vec<u128>,
    ) -> io::Result<()> {
        let (rows, last) = (self.rows, self.previous);
        let owner_of = |key: u128| (key >> R::KEY_BITS.saturating_sub(32)) as u32;
        pairs.clear();
        removed.clear();
        if !slices.ranges.is_empty() {
            let (mut old_cursor, mut new_cursor) = (0, 0);
            for range in slices.ranges {
                let old_start = old_cursor + gallop(&last[old_cursor..], |row| row.key() < range.start);
                let old_end = old_start + gallop(&last[old_start..], |row| row.key() < range.end);
                old_cursor = old_end;
                let new_start = new_cursor + gallop(&rows[new_cursor..], |row| row.key() < range.start);
                let new_end = new_start + gallop(&rows[new_start..], |row| row.key() < range.end);
                new_cursor = new_end;
                merge_span(rows, new_start..new_end, last, old_start..old_end, narrow, pairs, removed)?;
            }
        } else if !slices.keys.is_empty() || !slices.owners.is_empty() {
            let (mut old_cursor, mut new_cursor) = (0, 0);
            let (mut owner_at, mut key_at) = (0, 0);
            loop {
                let next_owner = slices.owners.get(owner_at).copied();
                let next_key = slices.keys.get(key_at).copied();
                let take_owner = match (next_owner, next_key) {
                    (None, None) => break,
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (Some(owner), Some(key)) => owner < owner_of(key),
                };
                if take_owner {
                    let owner = slices.owners[owner_at];
                    owner_at += 1;
                    let old_start = old_cursor + gallop(&last[old_cursor..], |row| owner_of(row.key()) < owner);
                    let old_end = old_start + gallop(&last[old_start..], |row| owner_of(row.key()) <= owner);
                    old_cursor = old_end;
                    let new_start = new_cursor + gallop(&rows[new_cursor..], |row| owner_of(row.key()) < owner);
                    let new_end = new_start + gallop(&rows[new_start..], |row| owner_of(row.key()) <= owner);
                    new_cursor = new_end;
                    merge_span(rows, new_start..new_end, last, old_start..old_end, narrow, pairs, removed)?;
                } else {
                    let key = slices.keys[key_at];
                    key_at += 1;
                    old_cursor += gallop(&last[old_cursor..], |row| row.key() < key);
                    let before = (old_cursor < last.len() && last[old_cursor].key() == key).then_some(old_cursor);
                    new_cursor += gallop(&rows[new_cursor..], |row| row.key() < key);
                    let at = (new_cursor < rows.len() && rows[new_cursor].key() == key).then_some(new_cursor);
                    match (at, before) {
                        (Some(at), Some(before)) => {
                            if let Some(diff) = row_diff(&rows[at], &last[before], narrow) {
                                push_item(
                                    pairs,
                                    Pair {
                                        row: index(at)?,
                                        previous: Some(index(before)?),
                                        diff,
                                    },
                                )?;
                            }
                        }
                        (Some(at), None) => push_item(pairs, Pair::new(index(at)?, None))?,
                        (None, Some(_)) => push_item(removed, key)?,
                        (None, None) => {}
                    }
                }
            }
        }
        Ok(())
    }
}

#[inline]
fn row_diff<R: RowCodec>(row: &R, previous: &R, narrow: bool) -> Option<u64> {
    if narrow {
        let diff = row.differing_fields(previous);
        (diff != 0).then_some(diff)
    } else {
        (row != previous).then_some(u64::MAX)
    }
}

fn gallop<R>(rows: &[R], holds: impl Fn(&R) -> bool) -> usize {
    let mut low = 0;
    let mut high = 1;
    while high <= rows.len() && holds(&rows[high - 1]) {
        low = high;
        high = high.saturating_mul(2);
    }
    low + rows[low..high.min(rows.len())].partition_point(holds)
}

fn merge_span<R: RowCodec>(
    rows: &[R],
    new_span: Range<usize>,
    last: &[R],
    old_span: Range<usize>,
    narrow: bool,
    pairs: &mut Vec<Pair>,
    removed: &mut Vec<u128>,
) -> io::Result<()> {
    let mut at = new_span.start;
    let mut before = old_span.start;
    while at < new_span.end && before < old_span.end {
        match rows[at].key().cmp(&last[before].key()) {
            std::cmp::Ordering::Equal => {
                if let Some(diff) = row_diff(&rows[at], &last[before], narrow) {
                    push_item(
                        pairs,
                        Pair {
                            row: index(at)?,
                            previous: Some(index(before)?),
                            diff,
                        },
                    )?;
                }
                at += 1;
                before += 1;
            }
            std::cmp::Ordering::Less => {
                push_item(pairs, Pair::new(index(at)?, None))?;
                at += 1;
            }
            std::cmp::Ordering::Greater => {
                push_item(removed, last[before].key())?;
                before += 1;
            }
        }
    }
    while at < new_span.end {
        push_item(pairs, Pair::new(index(at)?, None))?;
        at += 1;
    }
    while before < old_span.end {
        push_item(removed, last[before].key())?;
        before += 1;
    }
    Ok(())
}

#[inline]
fn push_item<T>(values: &mut Vec<T>, value: T) -> io::Result<()> {
    if values.len() == values.capacity() {
        allocation::reserve(values, 1)?;
    }
    values.push(value);
    Ok(())
}

#[inline]
fn index(at: usize) -> io::Result<u32> {
    u32::try_from(at).map_err(|_| invalid("A table holds more than 2^32 rows"))
}

fn invalid(what: &'static str) -> io::Error {
    if allocation::capture_active() {
        io::Error::from(io::ErrorKind::InvalidData)
    } else {
        io::Error::new(io::ErrorKind::InvalidData, what)
    }
}
