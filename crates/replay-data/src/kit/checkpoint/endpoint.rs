use super::rows::Row;
use crate::kit::{
    codec::{Decoder, invalid_static as invalid},
    rows::{
        Fields, RowCodec,
        edit::{Rows, Table},
    },
};
use engine_allocation as allocation;
use std::io;

pub fn full_mask(fields: usize) -> u64 {
    u64::MAX
        .checked_shr((64usize.saturating_sub(fields)) as u32)
        .unwrap_or(0)
}
fn check<T: Row + Fields>(key: u128, mask: u64, replace: bool) -> io::Result<()> {
    check_width(T::KEY_BITS, T::SCHEMA.len(), key, mask, replace)
}
fn check_width(bits: u32, fields: usize, key: u128, mask: u64, replace: bool) -> io::Result<()> {
    if bits < 128 && key >> bits != 0 {
        return Err(invalid("endpoint key exceeds table width"));
    }
    let full = full_mask(fields);
    if mask == 0 || mask & !full != 0 {
        return Err(invalid("endpoint field mask is empty or has unknown bits"));
    }
    if replace && mask != full {
        return Err(invalid("endpoint insertion requires every field"));
    }
    Ok(())
}

pub struct Edit {
    pub key: u128,
    pub mask: u64,
    pub replace: bool,
}

#[inline(never)]
pub fn encode<T: Row + Fields>(
    rows: &[T],
    edits: &[(u128, u64, bool)],
    out: &mut Vec<u8>,
) -> io::Result<()> {
    allocation::reserve(out, 4)?;
    out.extend_from_slice(
        &u32::try_from(edits.len())
            .map_err(|_| invalid("endpoint row count exceeds u32"))?
            .to_le_bytes(),
    );
    let mut previous = None;
    for &(key, mask, replace) in edits {
        check::<T>(key, mask, replace)?;
        if previous.is_some_and(|old| key <= old) {
            return Err(invalid("endpoint keys must be unique and ascending"));
        }
        let at = rows
            .binary_search_by_key(&key, RowCodec::key)
            .map_err(|_| invalid("endpoint changed key is absent"))?;
        let row = &rows[at];
        row.check_key_fields()?;
        allocation::reserve(out, 25)?;
        out.extend_from_slice(&key.to_le_bytes());
        out.extend_from_slice(&mask.to_le_bytes());
        out.push(u8::from(replace));
        row.encode_endpoint_fields(mask, out)?;
        previous = Some(key);
    }
    Ok(())
}

#[inline(never)]
pub fn decode<T: Row + Fields>(input: &mut Decoder<'_>) -> io::Result<(Vec<T>, Vec<Edit>)> {
    let count = input.count(25)?;
    let mut rows = allocation::vec(count)?;
    let mut edits = allocation::vec(count)?;
    let mut previous = None;
    for _ in 0..count {
        let key = u128::from_le_bytes(input.take(16)?.try_into().unwrap());
        let mask = input.u64()?;
        let replace = input.bool()?;
        check::<T>(key, mask, replace)?;
        if previous.is_some_and(|old| key <= old) {
            return Err(invalid("endpoint keys must be unique and ascending"));
        }
        rows.push(T::decode_endpoint_fields(key, mask, input)?);
        edits.push(Edit { key, mask, replace });
        previous = Some(key);
    }
    Ok((rows, edits))
}

#[inline(never)]
pub fn apply<T: Row + Fields>(
    previous: Vec<T>,
    rows: Vec<T>,
    edits: Vec<Edit>,
    deleted: &[u128],
) -> io::Result<Vec<T>> {
    let mut table = Table::new(previous, rows, &[], None);
    apply_rows(&mut table, T::KEY_BITS, T::SCHEMA.len(), edits, deleted)?;
    Ok(std::mem::take(&mut table.rows))
}

trait Patches: Rows {
    fn patch(&mut self, from: usize, key: u128, mask: u64) -> io::Result<Option<(usize, u128)>>;
    fn keep_below(&mut self, key: Option<u128>, deleted: &[u128]) -> usize;
    fn edit(&mut self, key: u128, mask: u64, replace: bool) -> io::Result<Option<u128>>;
}

impl<R: Row> Patches for Table<'_, R> {
    fn patch(&mut self, from: usize, key: u128, mask: u64) -> io::Result<Option<(usize, u128)>> {
        let next = self.take_fresh();
        let at = from + self.rows[from..].partition_point(|row| row.key() < key);
        let Some(row) = self.rows.get_mut(at).filter(|row| row.key() == key) else {
            return Ok(None);
        };
        row.install_endpoint_fields(next, mask)?;
        row.check_key_fields()?;
        Ok(Some((at, row.key())))
    }

    fn keep_below(&mut self, key: Option<u128>, deleted: &[u128]) -> usize {
        let mut removed = 0;
        while let Some(row) = self.source.as_slice().first()
            && key.is_none_or(|key| row.key() < key)
        {
            let row = self.source.next().unwrap();
            if deleted.binary_search(&row.key()).is_err() {
                self.out.push(row);
            } else {
                removed += 1;
            }
        }
        removed
    }

    fn edit(&mut self, key: u128, mask: u64, replace: bool) -> io::Result<Option<u128>> {
        let next = self.take_fresh();
        let old = if self
            .source
            .as_slice()
            .first()
            .is_some_and(|row| row.key() == key)
        {
            self.source.next()
        } else {
            None
        };
        let row = if replace {
            next
        } else {
            let Some(mut row) = old else {
                return Ok(None);
            };
            row.install_endpoint_fields(next, mask)?;
            row
        };
        row.check_key_fields()?;
        let key = row.key();
        self.out.push(row);
        Ok(Some(key))
    }
}

fn apply_rows(
    table: &mut dyn Patches,
    bits: u32,
    fields: usize,
    edits: Vec<Edit>,
    deleted: &[u128],
) -> io::Result<()> {
    if table.fresh_len() != edits.len() {
        return Err(invalid("endpoint row and edit counts differ"));
    }
    if deleted.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(invalid(
            "endpoint deleted keys must be unique and ascending",
        ));
    }
    for &key in deleted {
        if bits < 128 && key >> bits != 0 {
            return Err(invalid("endpoint deleted key exceeds table width"));
        }
    }
    if edits.windows(2).any(|pair| pair[0].key >= pair[1].key) {
        return Err(invalid("endpoint keys must be unique and ascending"));
    }
    if deleted.is_empty() && edits.iter().all(|edit| !edit.replace) {
        let mut from = 0;
        for edit in edits {
            check_width(bits, fields, edit.key, edit.mask, edit.replace)?;
            let (at, key) = table
                .patch(from, edit.key, edit.mask)?
                .ok_or_else(|| invalid("endpoint patch has no row baseline"))?;
            if key != edit.key {
                return Err(invalid("endpoint row key differs from edit key"));
            }
            from = at + 1;
        }
        return Ok(());
    }
    table.start_merge(edits.len())?;
    let mut removed = 0;
    for edit in edits {
        check_width(bits, fields, edit.key, edit.mask, edit.replace)?;
        if deleted.binary_search(&edit.key).is_ok() {
            return Err(invalid("endpoint changed and deleted keys overlap"));
        }
        removed += table.keep_below(Some(edit.key), deleted);
        let key = table
            .edit(edit.key, edit.mask, edit.replace)?
            .ok_or_else(|| invalid("endpoint patch has no row baseline"))?;
        if key != edit.key {
            return Err(invalid("endpoint row key differs from edit key"));
        }
    }
    table.release_fresh();
    removed += table.keep_below(None, deleted);
    table.release_source();
    if removed != deleted.len() {
        return Err(invalid("endpoint deletes an absent key"));
    }
    table.finish()
}

#[cfg(any(test, feature = "test-support"))]
#[inline(never)]
pub fn field_round_trip<T: Row + Fields>(source: &T, mask: u64) -> io::Result<bool> {
    let mut expected = Vec::new();
    source.encode_endpoint_fields(mask, &mut expected)?;
    let mut input = Decoder::new(&expected);
    let decoded = T::decode_endpoint_fields(source.key(), mask, &mut input)?;
    input.finish()?;
    let mut empty = Decoder::new(&[]);
    let mut installed = T::decode_endpoint_fields(source.key(), 0, &mut empty)?;
    installed.install_endpoint_fields(decoded, mask)?;
    let mut actual = Vec::new();
    installed.encode_endpoint_fields(mask, &mut actual)?;
    Ok(actual == expected)
}

#[cfg(any(test, feature = "test-support"))]
pub mod sparse;
