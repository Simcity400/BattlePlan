use super::*;

pub fn encode_changes_at<T: RowCodec>(
    changed: &[T],
    previous: &[T],
    keys: &[u128],
    rows: usize,
    output: &mut Vec<u8>,
    deleted: &mut Vec<u8>,
) -> io::Result<bool> {
    encode_at(changed, previous, keys, rows, output, deleted, None)
}

pub fn encode_changes_at_noted<T: RowCodec>(
    changed: &[T],
    previous: &[T],
    keys: &[u128],
    rows: usize,
    output: &mut Vec<u8>,
    deleted: &mut Vec<u8>,
    written: &mut Vec<(usize, usize)>,
    gone: &mut Vec<u128>,
) -> io::Result<bool> {
    written.clear();
    gone.clear();
    encode_at(
        changed,
        previous,
        keys,
        rows,
        output,
        deleted,
        Some((written, gone)),
    )
}

pub fn delta_rows(
    table: TableId,
    format: u16,
    output: &[u8],
    written: &[(usize, usize)],
) -> io::Result<Vec<DeltaRow>> {
    let fields = table.field_count();
    let width = fields.div_ceil(8);
    let mut rows = allocation::vec(written.len())?;
    let mut previous_key = 0;
    for &(start, end) in written {
        let mut input = Decoder::new(&output[start..end]);
        input.format = format;
        input.recorded_fields = fields;
        let key = table.decode_key(previous_key, &mut input)?;
        let mut mask = [0; 8];
        mask[..width].copy_from_slice(input.take(width)?);
        previous_key = key;
        rows.push(DeltaRow {
            format,
            key,
            mask: u64::from_le_bytes(mask),
            recorded_fields: fields,
            values: allocation::copy_vec(input.rest())?,
        });
    }
    Ok(rows)
}

type Notes<'a> = (&'a mut Vec<(usize, usize)>, &'a mut Vec<u128>);

fn encode_at<T: RowCodec>(
    changed: &[T],
    previous: &[T],
    keys: &[u128],
    rows: usize,
    output: &mut Vec<u8>,
    deleted: &mut Vec<u8>,
    mut notes: Option<Notes<'_>>,
) -> io::Result<bool> {
    u32::try_from(rows).map_err(|_| invalid("too many rows"))?;
    u32::try_from(previous.len()).map_err(|_| invalid("too many rows"))?;
    allocation::reserve(output, 8)?;
    let count_at = output.len();
    output.extend_from_slice(&0_u32.to_le_bytes());
    let mut changed_count = 0_u32;
    let mut changed_key = 0_u128;
    deleted.clear();
    let mut deleted_count = 0_u32;
    let mut deleted_key = 0_u128;
    let mut delete = |key| -> io::Result<()> {
        allocation::reserve(deleted, (T::KEY_BITS as usize).div_ceil(7).max(1))?;
        put_varint(deleted, key - deleted_key);
        deleted_key = key;
        deleted_count += 1;
        Ok(())
    };
    let mut rows_at = changed.iter().peekable();
    let mut from = 0;
    for &key in keys {
        let row = rows_at.next_if(|row| row.key() == key);
        let baseline = match previous[from..].binary_search_by_key(&key, |row| row.key()) {
            Ok(at) => {
                from += at + 1;
                Some(&previous[from - 1])
            }
            Err(at) => {
                from += at;
                None
            }
        };
        match (row, baseline) {
            (Some(row), baseline) => {
                if baseline == Some(row) {
                    continue;
                }
                let start = output.len();
                if row.encode_change(baseline, changed_key, output)? {
                    changed_count += 1;
                    changed_key = key;
                    if let Some((written, _)) = &mut notes {
                        allocation::reserve(written, 1)?;
                        written.push((start, output.len()));
                    }
                }
            }
            (None, Some(_)) => {
                delete(key)?;
                if let Some((_, gone)) = &mut notes {
                    allocation::reserve(gone, 1)?;
                    gone.push(key);
                }
            }
            (None, None) => {}
        }
    }
    if rows_at.next().is_some() {
        return Err(invalid("changed rows outside their keys"));
    }
    output[count_at..count_at + 4].copy_from_slice(&changed_count.to_le_bytes());
    allocation::reserve(output, allocation::add(4, deleted.len())?)?;
    output.extend_from_slice(&deleted_count.to_le_bytes());
    output.extend_from_slice(deleted);
    Ok(changed_count != 0 || deleted_count != 0)
}
