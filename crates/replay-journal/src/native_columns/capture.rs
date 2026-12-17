
use replay_columnar::{
    manifest::Status,
    state::{Cell, Kind as Column},
    writer::{
        Batch, Coverage, Evidence, Hour, Input, Prepared, Sample, Strings, Sweep, TableWriter,
    },
};
use replay_data::{
    codec::invalid_static,
    rows::{
        Field, List, Opaque,
        capture::{CaptureRows, Picks},
    },
};
use std::io;

pub use replay_data::rows::capture::Pair;

#[cfg(test)]
use replay_recording::column_kind::columns;

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

const MAX_FIELDS: usize = 64;

#[derive(Clone, Copy)]
enum Entry {
    Cell(Cell<'static>),
    Text(usize, usize),
    Opaque(usize, usize),
    U32s(usize, usize),
    U64s(usize, usize),
    Unrecorded,
}

fn at<T>(values: &[T], (start, len): (usize, usize)) -> &[T] {
    &values[start..start + len]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Staging {
    #[default]
    Columns,
    Rows,
}

#[derive(Default)]
pub struct RowCells {
    staging: Staging,
    batch: Batch,
    keys: Vec<u128>,
    bytes: Vec<u8>,
    u32s: Vec<u32>,
    u64s: Vec<u64>,
}

impl RowCells {
    pub fn new(staging: Staging) -> Self {
        Self {
            staging,
            ..Self::default()
        }
    }

    pub fn staging(&self) -> Staging {
        self.staging
    }

    pub fn release_scratch(&mut self) {
        const LIMIT: usize = 256 * 1024;
        self.batch.release_scratch();
        self.keys.clear();
        if self.keys.capacity().saturating_mul(size_of::<u128>()) > LIMIT {
            self.keys = Vec::new();
        }
        self.bytes.clear();
        if self.bytes.capacity() > LIMIT {
            self.bytes = Vec::new();
        }
        self.u32s.clear();
        if self.u32s.capacity().saturating_mul(size_of::<u32>()) > LIMIT {
            self.u32s = Vec::new();
        }
        self.u64s.clear();
        if self.u64s.capacity().saturating_mul(size_of::<u64>()) > LIMIT {
            self.u64s = Vec::new();
        }
    }

    fn batch_row(&mut self, rows: &dyn CaptureRows, at: usize, key: u128, kept: u64) -> io::Result<()> {
        let batch = &mut self.batch;
        batch.key(key)?;
        if kept == 0 {
            return rows.wire(at, &mut |column, field| put(batch, column, field));
        }
        rows.wire(at, &mut |column, field| {
            if column < MAX_FIELDS && kept >> column & 1 != 0 {
                batch.kept(column)
            } else {
                put(batch, column, field)
            }
        })
    }

    fn take(&mut self, field: Field<'_>) -> io::Result<Entry> {
        Ok(match field {
            Field::Empty => return Err(invalid_static("A row field is missing")),
            Field::NotRecorded => Entry::Unrecorded,
            Field::U8(value) => Entry::Cell(Cell::U8(value)),
            Field::I8(value) => Entry::Cell(Cell::I8(value)),
            Field::U16(value) => Entry::Cell(Cell::U16(value)),
            Field::I16(value) => Entry::Cell(Cell::I16(value)),
            Field::U32(value) => Entry::Cell(Cell::U32(value)),
            Field::I32(value) => Entry::Cell(Cell::I32(value)),
            Field::U64(value) => Entry::Cell(Cell::U64(value)),
            Field::I64(value) => Entry::Cell(Cell::I64(value)),
            Field::Bool(value) => Entry::Cell(Cell::Bool(value)),
            Field::OptionalI32(value) => Entry::Cell(Cell::OptionalI32(value)),
            Field::OptionalU32(value) => Entry::Cell(Cell::OptionalU32(value)),
            Field::OptionalI64(value) => Entry::Cell(Cell::OptionalI64(value)),
            Field::OptionalU64(value) => Entry::Cell(Cell::OptionalU64(value)),
            Field::Bytes(bytes) => {
                let start = self.bytes.len();
                engine_allocation::reserve(&mut self.bytes, bytes.len())?;
                self.bytes.extend_from_slice(bytes);
                Entry::Text(start, bytes.len())
            }
            Field::Opaque(opaque) => {
                let start = self.bytes.len();
                match opaque {
                    Opaque::Native(value) => value.encode_value(&mut self.bytes)?,
                    Opaque::Encoded(bytes, _) => {
                        engine_allocation::reserve(&mut self.bytes, bytes.len())?;
                        self.bytes.extend_from_slice(bytes);
                    }
                }
                Entry::Opaque(start, self.bytes.len() - start)
            }
            Field::U32List(list) => {
                let start = self.u32s.len();
                match list {
                    List::Native(values) => {
                        engine_allocation::reserve(&mut self.u32s, values.len())?;
                        self.u32s.extend_from_slice(values);
                    }
                    List::Encoded(bytes) => {
                        engine_allocation::reserve(&mut self.u32s, bytes.len() / 4)?;
                        self.u32s.extend(
                            bytes
                                .chunks_exact(4)
                                .map(|item| u32::from_le_bytes(item.try_into().expect("4 bytes"))),
                        );
                    }
                }
                Entry::U32s(start, self.u32s.len() - start)
            }
            Field::U64List(list) => {
                let start = self.u64s.len();
                match list {
                    List::Native(values) => {
                        engine_allocation::reserve(&mut self.u64s, values.len())?;
                        self.u64s.extend_from_slice(values);
                    }
                    List::Encoded(bytes) => {
                        engine_allocation::reserve(&mut self.u64s, bytes.len() / 8)?;
                        self.u64s.extend(
                            bytes
                                .chunks_exact(8)
                                .map(|item| u64::from_le_bytes(item.try_into().expect("8 bytes"))),
                        );
                    }
                }
                Entry::U64s(start, self.u64s.len() - start)
            }
        })
    }

    pub fn row(
        &mut self,
        hour: &mut Hour<'_>,
        rows: &dyn CaptureRows,
        row: usize,
        key: u128,
        kept: u64,
    ) -> io::Result<()> {
        let mut entries = [Entry::Unrecorded; MAX_FIELDS];
        let mut entries_len = 0_usize;
        self.bytes.clear();
        self.u32s.clear();
        self.u64s.clear();
        rows.wire(row, &mut |index, field| {
            if index != entries_len || index >= MAX_FIELDS {
                return Err(invalid_static(
                    "Row fields are not visited once each in schema order",
                ));
            }
            entries[entries_len] = self.take(field)?;
            entries_len += 1;
            Ok(())
        })?;
        let mut inputs = [Input::Unrecorded; MAX_FIELDS];
        for (input, &entry) in inputs.iter_mut().zip(&entries[..entries_len]) {
            *input = match entry {
                Entry::Cell(cell) => Input::Value(cell),
                Entry::Text(start, len) => Input::Text(at(&self.bytes, (start, len))),
                Entry::Opaque(start, len) => {
                    Input::Value(Cell::Opaque(at(&self.bytes, (start, len))))
                }
                Entry::U32s(start, len) => {
                    Input::Value(Cell::U32List(at(&self.u32s, (start, len))))
                }
                Entry::U64s(start, len) => {
                    Input::Value(Cell::U64List(at(&self.u64s, (start, len))))
                }
                Entry::Unrecorded => Input::Unrecorded,
            };
        }
        if kept != 0 {
            for (column, input) in inputs.iter_mut().enumerate().take(entries_len) {
                if kept >> column & 1 != 0 {
                    *input = Input::Kept;
                }
            }
        }
        hour.row(key, &inputs[..entries_len])
    }

    fn row_masked(
        &mut self,
        hour: &mut Hour<'_>,
        rows: &dyn CaptureRows,
        row: usize,
        kept: u64,
        columns: usize,
    ) -> io::Result<()> {
        if kept == 0 {
            return self.row(hour, rows, row, rows.key(row), 0);
        }
        if columns > MAX_FIELDS {
            return self.row(hour, rows, row, rows.key(row), kept);
        }
        let mut entries = [Entry::Unrecorded; MAX_FIELDS];
        let mut entries_len = 0_usize;
        self.bytes.clear();
        self.u32s.clear();
        self.u64s.clear();
        let mut inputs = [Input::Kept; MAX_FIELDS];
        let mut present = [false; MAX_FIELDS];
        let diff = !kept & if columns == MAX_FIELDS { u64::MAX } else { (1_u64 << columns) - 1 };
        if diff != 0 {
            rows.wire_masked(row, diff, &mut |index, field| {
                if index >= columns || present[index] {
                    return Err(invalid_static(
                        "Row fields are not visited once each in schema order",
                    ));
                }
                entries[entries_len] = self.take(field)?;
                entries_len += 1;
                present[index] = true;
                Ok(())
            })?;
            let mut next = 0_usize;
            for (column, input) in inputs.iter_mut().enumerate().take(columns) {
                if !present[column] {
                    continue;
                }
                *input = match entries[next] {
                    Entry::Cell(cell) => Input::Value(cell),
                    Entry::Text(start, len) => Input::Text(at(&self.bytes, (start, len))),
                    Entry::Opaque(start, len) => {
                        Input::Value(Cell::Opaque(at(&self.bytes, (start, len))))
                    }
                    Entry::U32s(start, len) => {
                        Input::Value(Cell::U32List(at(&self.u32s, (start, len))))
                    }
                    Entry::U64s(start, len) => {
                        Input::Value(Cell::U64List(at(&self.u64s, (start, len))))
                    }
                    Entry::Unrecorded => Input::Unrecorded,
                };
                next += 1;
            }
        }
        hour.row(rows.key(row), &inputs[..columns])
    }
}

#[inline]
fn put(batch: &mut Batch, column: usize, field: Field<'_>) -> io::Result<()> {
    match field {
        Field::Empty => Err(invalid_static("A row field is missing")),
        Field::NotRecorded => batch.unrecorded(column),
        Field::U8(value) => batch.put_scalar(column, Column::U8, u64::from(value)),
        Field::I8(value) => batch.put_scalar(column, Column::I8, value as i64 as u64),
        Field::U16(value) => batch.put_scalar(column, Column::U16, u64::from(value)),
        Field::I16(value) => batch.put_scalar(column, Column::I16, value as i64 as u64),
        Field::U32(value) => batch.put_scalar(column, Column::U32, u64::from(value)),
        Field::I32(value) => batch.put_scalar(column, Column::I32, value as i64 as u64),
        Field::U64(value) => batch.put_scalar(column, Column::U64, value),
        Field::I64(value) => batch.put_scalar(column, Column::I64, value as u64),
        Field::Bool(value) => batch.put_scalar(column, Column::Bool, u64::from(value)),
        Field::OptionalI32(value) => batch.put_optional(
            column,
            Column::OptionalI32,
            value.map_or(0, |v| v as i64 as u64),
            value.is_some(),
        ),
        Field::OptionalU32(value) => batch.put_optional(
            column,
            Column::OptionalU32,
            value.map_or(0, u64::from),
            value.is_some(),
        ),
        Field::OptionalI64(value) => batch.put_optional(
            column,
            Column::OptionalI64,
            value.map_or(0, |v| v as u64),
            value.is_some(),
        ),
        Field::OptionalU64(value) => batch.put_optional(
            column,
            Column::OptionalU64,
            value.unwrap_or(0),
            value.is_some(),
        ),
        Field::Bytes(bytes) => batch.text(column, bytes),
        Field::Opaque(Opaque::Native(value)) => {
            batch.opaque_with(column, |bytes| value.encode_value(bytes))
        }
        Field::Opaque(Opaque::Encoded(bytes, _)) => batch.value(column, Cell::Opaque(bytes)),
        Field::U32List(List::Native(values)) => batch.value(column, Cell::U32List(values)),
        Field::U32List(List::Encoded(bytes)) => batch.u32s_with(column, |items| {
            engine_allocation::reserve(items, bytes.len() / 4)?;
            items.extend(
                bytes
                    .chunks_exact(4)
                    .map(|item| u32::from_le_bytes(item.try_into().expect("4 bytes"))),
            );
            Ok(())
        }),
        Field::U64List(List::Native(values)) => batch.value(column, Cell::U64List(values)),
        Field::U64List(List::Encoded(bytes)) => batch.u64s_with(column, |items| {
            engine_allocation::reserve(items, bytes.len() / 8)?;
            items.extend(
                bytes
                    .chunks_exact(8)
                    .map(|item| u64::from_le_bytes(item.try_into().expect("8 bytes"))),
            );
            Ok(())
        }),
    }
}

pub enum TableInput<'a> {
    Same { read: bool, sample: Sample },
    Changes {
        rows: &'a dyn CaptureRows,
        removed: &'a [u128],
        read: bool,
        sample: Sample,
    },
    ChangesMasked {
        rows: &'a dyn CaptureRows,
        kept_masks: &'a [u64],
        removed: &'a [u128],
        read: bool,
        sample: Sample,
    },
    Keyed {
        rows: &'a dyn CaptureRows,
        keys: &'a [u128],
        removed: &'a [u128],
        read: bool,
        sample: Sample,
    },
    Paired {
        rows: &'a dyn CaptureRows,
        pairs: &'a [Pair],
        removed: &'a [u128],
        uniform_optional_i32: Option<(usize, Option<i32>)>,
        read: bool,
        sample: Sample,
    },
    Aligned {
        rows: &'a dyn CaptureRows,
        read: bool,
        sample: Sample,
    },
    Snapshot {
        rows: &'a dyn CaptureRows,
        partial: Option<u32>,
        read: bool,
        sample: Sample,
    },
    Unavailable { reason: &'a str, read: bool, sample: Sample },
    NotRecorded { read: bool, sample: Sample },
}

pub struct TableHour {
    pub prepared: Option<Prepared>,
    pub evidence: Evidence,
}

fn visit(
    writer: &mut TableWriter,
    dictionary: Strings<'_>,
    cells: &mut RowCells,
    coverage: Coverage<'_>,
    rows: &dyn CaptureRows,
) -> io::Result<Prepared> {
    if cells.staging == Staging::Columns {
        cells.keys.clear();
        rows.keys(&mut cells.keys)?;
        cells.batch.begin(writer.kinds(), rows.len())?;
        let (batch, keys) = (&mut cells.batch, &cells.keys);
        for (at, &key) in keys.iter().enumerate() {
            batch.key(key)?;
            rows.wire(at, &mut |column, field| put(batch, column, field))?;
        }
        return writer.prepare(dictionary, coverage, &cells.batch);
    }
    stage(
        writer,
        dictionary,
        cells,
        coverage,
        rows,
        rows.len(),
        false,
        None,
        (0..rows.len()).map(|at| Ok((at, None, u64::MAX, rows.key(at)))),
    )
}

fn visit_keyed(
    writer: &mut TableWriter,
    dictionary: Strings<'_>,
    cells: &mut RowCells,
    rows: &dyn CaptureRows,
    keys: &[u128],
    removed: &[u128],
) -> io::Result<Prepared> {
    let changed = keys.iter().map(|&key| {
        rows.find(key)
            .map(|at| (at, None, u64::MAX, key))
            .ok_or_else(|| invalid_static("A changed key names no row"))
    });
    stage(
        writer,
        dictionary,
        cells,
        Coverage::Changes { removed },
        rows,
        keys.len(),
        false,
        None,
        changed,
    )
}

fn stage_masked(
    writer: &mut TableWriter,
    dictionary: Strings<'_>,
    cells: &mut RowCells,
    rows: &dyn CaptureRows,
    kept_masks: &[u64],
    removed: &[u128],
) -> io::Result<Prepared> {
    if kept_masks.len() != rows.len() {
        return Err(invalid_static("Kept masks differ in count from rows"));
    }
    let kinds = writer.kinds();
    let coverage = Coverage::Changes { removed };
    match cells.staging {
        Staging::Columns => {
            let wide = kinds.len() > MAX_FIELDS;
            let full_mask = if kinds.len() >= MAX_FIELDS {
                u64::MAX
            } else {
                (1_u64 << kinds.len()) - 1
            };
            cells.batch.begin_sparse(kinds, rows.len())?;
            for (at, &kept) in kept_masks.iter().enumerate() {
                cells.batch.key(rows.key(at))?;
                if kept == 0 {
                    rows.wire(at, &mut |column, field| put(&mut cells.batch, column, field))?;
                } else {
                    let diff = !kept & full_mask;
                    if diff != 0 || wide {
                        rows.wire_masked(at, diff, &mut |column, field| {
                            put(&mut cells.batch, column, field)
                        })?;
                    }
                }
            }
            writer.prepare(dictionary, coverage, &cells.batch)
        }
        Staging::Rows => {
            let columns = kinds.len();
            let mut hour = writer.begin(dictionary, coverage)?;
            for (at, &kept) in kept_masks.iter().enumerate() {
                cells.row_masked(&mut hour, rows, at, kept, columns)?;
            }
            hour.finish()
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "staging takes the writer, its strings and cells, what the hour covers, the rows and which of them it writes"
)]
fn stage(
    writer: &mut TableWriter,
    dictionary: Strings<'_>,
    cells: &mut RowCells,
    coverage: Coverage<'_>,
    rows: &dyn CaptureRows,
    count: usize,
    sparse: bool,
    uniform_optional_i32: Option<(usize, Option<i32>)>,
    picks: impl Iterator<Item = io::Result<(usize, Option<usize>, u64, u128)>>,
) -> io::Result<Prepared> {
    let heavy = heavy(writer.kinds());
    let kept = |at: usize, previous: Option<usize>, precomputed: u64| -> u64 {
        match previous {
            Some(before) if heavy != 0 => {
                let diff = if precomputed != u64::MAX {
                    precomputed
                } else {
                    rows.differing(at, before)
                };
                !diff & heavy
            }
            _ => 0,
        }
    };
    if (cells.staging == Staging::Columns && sparse) || uniform_optional_i32.is_some() {
        let kinds = writer.kinds();
        let wide = kinds.len() > MAX_FIELDS;
        cells.batch.begin_sparse(kinds, count)?;
        if let Some((column, value)) = uniform_optional_i32 {
            cells.batch.fill_optional_i32(column, value)?;
        }
        let uniform_mask = uniform_optional_i32
            .filter(|&(col, _)| col < MAX_FIELDS)
            .map_or(0, |(col, _)| 1_u64 << col);
        for pick in picks {
            let (at, previous, precomputed, key) = pick?;
            cells.batch.key(key)?;
            match previous {
                Some(before) => {
                    let mut diff = if precomputed != u64::MAX {
                        precomputed
                    } else {
                        rows.differing(at, before)
                    };
                    diff &= !uniform_mask;
                    if diff != 0 || wide {
                        rows.wire_masked(at, diff, &mut |column, field| {
                            if uniform_optional_i32.is_some_and(|(col, _)| col == column) {
                                return Ok(());
                            }
                            put(&mut cells.batch, column, field)
                        })?;
                    }
                }
                None => {
                    rows.wire(at, &mut |column, field| put(&mut cells.batch, column, field))?;
                }
            }
        }
        return writer.prepare(dictionary, coverage, &cells.batch);
    }
    match cells.staging {
        Staging::Columns => {
            cells.batch.begin(writer.kinds(), count)?;
            for pick in picks {
                let (at, previous, precomputed, key) = pick?;
                cells.batch_row(rows, at, key, kept(at, previous, precomputed))?;
            }
            writer.prepare(dictionary, coverage, &cells.batch)
        }
        Staging::Rows => {
            let mut hour = writer.begin(dictionary, coverage)?;
            for pick in picks {
                let (at, previous, precomputed, key) = pick?;
                cells.row(&mut hour, rows, at, key, kept(at, previous, precomputed))?;
            }
            hour.finish()
        }
    }
}

fn picked_keys(rows: &dyn CaptureRows, picks: Picks<'_>, cells: &mut RowCells) -> io::Result<Vec<u128>> {
    let mut keys = std::mem::take(&mut cells.keys);
    keys.clear();
    rows.picked_keys(picks, &mut keys)?;
    Ok(keys)
}

fn heavy(kinds: &[Column]) -> u64 {
    kinds
        .iter()
        .take(MAX_FIELDS)
        .enumerate()
        .filter(|(_, kind)| {
            matches!(kind, Column::Bytes | Column::U32List | Column::U64List | Column::Opaque)
        })
        .fold(0, |mask, (column, _)| mask | 1 << column)
}

pub fn table_hour<'d>(
    writer: &mut TableWriter,
    dictionary: impl Into<Strings<'d>>,
    cells: &mut RowCells,
    input: TableInput<'_>,
) -> io::Result<TableHour> {
    let mut dictionary = dictionary.into();
    let evidence = |status, read, sample| Evidence {
        status,
        read,
        sample,
    };
    let unchanged = writer.sweep() == Sweep::Touched
        && match &input {
            TableInput::Changes { rows, removed, .. }
            | TableInput::ChangesMasked { rows, removed, .. } => {
                rows.is_empty() && removed.is_empty()
            }
            TableInput::Keyed { keys, removed, .. } => keys.is_empty() && removed.is_empty(),
            TableInput::Paired {
                pairs,
                removed,
                uniform_optional_i32,
                ..
            } => pairs.is_empty() && removed.is_empty() && uniform_optional_i32.is_none(),
            _ => false,
        };
    Ok(match input {
        TableInput::Same { read, sample } => TableHour {
            prepared: None,
            evidence: evidence(Status::Complete, read, sample),
        },
        TableInput::Changes { read, sample, .. }
        | TableInput::ChangesMasked { read, sample, .. }
        | TableInput::Keyed { read, sample, .. }
        | TableInput::Paired { read, sample, .. }
            if unchanged =>
        {
            TableHour {
                prepared: None,
                evidence: evidence(Status::Complete, read, sample),
            }
        }
        TableInput::Changes {
            rows,
            removed,
            read,
            sample,
        } => TableHour {
            prepared: Some(visit(
                writer,
                dictionary,
                cells,
                Coverage::Changes { removed },
                rows,
            )?),
            evidence: evidence(Status::Complete, read, sample),
        },
        TableInput::ChangesMasked {
            rows,
            kept_masks,
            removed,
            read,
            sample,
        } => TableHour {
            prepared: Some(stage_masked(
                writer,
                dictionary,
                cells,
                rows,
                kept_masks,
                removed,
            )?),
            evidence: evidence(Status::Complete, read, sample),
        },
        TableInput::Keyed {
            rows,
            keys,
            removed,
            read,
            sample,
        } => TableHour {
            prepared: Some(visit_keyed(writer, dictionary, cells, rows, keys, removed)?),
            evidence: evidence(Status::Complete, read, sample),
        },
        TableInput::Paired {
            rows,
            pairs,
            removed,
            uniform_optional_i32,
            read,
            sample,
        } => {
            let keys = picked_keys(rows, Picks::Pairs(pairs), cells)?;
            let changed = pairs.iter().zip(&keys).map(|(&pair, &key)| {
                Ok((pair.row as usize, pair.previous.map(|before| before as usize), pair.diff, key))
            });
            let prepared = stage(
                writer,
                dictionary,
                cells,
                Coverage::Changes { removed },
                rows,
                pairs.len(),
                true,
                uniform_optional_i32,
                changed,
            );
            cells.keys = keys;
            TableHour {
                prepared: Some(prepared?),
                evidence: evidence(Status::Complete, read, sample),
            }
        }
        TableInput::Aligned { rows, read, sample } => {
            if rows.len() != rows.previous_len() {
                return Err(invalid_static(
                    "Aligned rows differ in count from their previous rows",
                ));
            }
            let keys = picked_keys(rows, Picks::Aligned, cells)?;
            let aligned = keys.iter().enumerate().map(|(at, &key)| Ok((at, Some(at), u64::MAX, key)));
            let prepared = stage(
                writer,
                dictionary,
                cells,
                Coverage::Complete,
                rows,
                rows.len(),
                true,
                None,
                aligned,
            );
            cells.keys = keys;
            TableHour {
                prepared: Some(prepared?),
                evidence: evidence(Status::Complete, read, sample),
            }
        }
        TableInput::Snapshot {
            rows,
            partial,
            read,
            sample,
        } => {
            let (coverage, status) = match partial {
                None => (Coverage::Complete, Status::Complete),
                Some(missing) => (Coverage::Partial, Status::Truncated { missing }),
            };
            TableHour {
                prepared: Some(visit(writer, dictionary, cells, coverage, rows)?),
                evidence: evidence(status, read, sample),
            }
        }
        TableInput::Unavailable {
            reason,
            read,
            sample,
        } => TableHour {
            prepared: None,
            evidence: evidence(
                Status::Unavailable {
                    reason: dictionary.intern(reason.as_bytes())?,
                },
                read,
                sample,
            ),
        },
        TableInput::NotRecorded { read, sample } => TableHour {
            prepared: None,
            evidence: evidence(Status::NotRecorded, read, sample),
        },
    })
}
