
use crate::playhead_host::mirror::{Cell, Mirror, Resolved};
use replay_columnar::{manifest::Status, state::Kind};
use replay_data::{rows::{Field, List, Opaque, RowChanges, TableId, TableRows}, scope::CaptureMode};
use replay_frame::frame::TableView;
use std::io;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadFailureKind {
    BuildError(String),
    Panicked(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadFailure {
    pub table: TableId,
    pub kind: HeadFailureKind,
}

impl HeadFailure {
    pub fn format(&self) -> String {
        match &self.kind {
            HeadFailureKind::BuildError(error) => {
                format!("{:?}'s rows at the head could not be made: {error}", self.table)
            }
            HeadFailureKind::Panicked(detail) => {
                format!("{:?}'s rows at the head could not be made ({detail})", self.table)
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Made {
    pub rows: usize,
    pub untold: u64,
    pub failure: Option<HeadFailureKind>,
}

pub fn make(table: TableId, mirror: &Mirror, held: (&[Kind], u64), gap: bool, order: &mut Vec<(u128, u32)>) -> (TableView, Made) {
    make_of(table, mirror, held, gap, |_| true, order)
}

pub fn make_of(table: TableId, mirror: &Mirror, (kinds, declared): (&[Kind], u64), gap: bool, keep: impl Fn(u128) -> bool, order: &mut Vec<(u128, u32)>) -> (TableView, Made) {
    let mut made = Made::default();
    let status = if gap { Status::NotRecorded } else { mirror.status().unwrap_or(Status::NotRecorded) };
    let (view, failure) = make_rows(table, status, mirror.capture(), |_| mirror.reason().unwrap_or("unavailable for a reason the mirror does not hold").to_owned(), || rows(table, mirror, (kinds, declared), &keep, order, &mut made));
    made.failure = failure.map(|failure| failure.kind);
    (view, made)
}

pub(crate) fn make_rows(table: TableId, status: Status, capture: Option<CaptureMode>, reason: impl FnOnce(u32) -> String, rows: impl FnOnce() -> io::Result<TableRows>) -> (TableView, Option<HeadFailure>) {
    let view = match status {
        Status::NotRecorded => match capture {
            Some(mode) => TableView::NotRecorded { mode },
            None => TableView::Unavailable { reason: format!("{table:?} is not recorded here, in a recording whose capture mode the playhead was not given") },
        },
        Status::Unavailable { reason: id } => TableView::Unavailable { reason: reason(id) },
        Status::Complete | Status::Truncated { .. } => match rows() {
            Ok(rows) => match status {
                Status::Truncated { missing } => TableView::Truncated { rows, missing },
                _ => TableView::Complete(rows),
            },
            Err(error) => return failed_rows(table, error),
        },
    };
    (view, None)
}

pub(crate) fn failed_rows(table: TableId, error: io::Error) -> (TableView, Option<HeadFailure>) {
    let failure = HeadFailure { table, kind: HeadFailureKind::BuildError(error.to_string()) };
    (TableView::Unavailable { reason: failure.format() }, Some(failure))
}

fn merge_sorted(a: &[(u128, u32)], b: &[(u128, u32)], out: &mut Vec<(u128, u32)>) {
    out.clear();
    out.reserve(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] <= b[j] {
            out.push(a[i]);
            i += 1;
        } else {
            out.push(b[j]);
            j += 1;
        }
    }
    out.extend_from_slice(&a[i..]);
    out.extend_from_slice(&b[j..]);
}

fn sort_order(order: &mut Vec<(u128, u32)>) {
    if order.len() <= 1 || order.is_sorted() {
        return;
    }
    if order.len() < 131_072 || job_priority::usable_processors() < 4 {
        order.sort_unstable();
        return;
    }
    let len = order.len();
    let q1 = len / 4;
    let q2 = len / 2;
    let q3 = (len * 3) / 4;
    let (left, right) = order.split_at_mut(q2);
    let (s0, s1) = left.split_at_mut(q1);
    let (s2, s3) = right.split_at_mut(q3 - q2);
    std::thread::scope(|scope| {
        let h0 = job_priority::spawn_in(scope, || s0.sort_unstable());
        let h1 = job_priority::spawn_in(scope, || s1.sort_unstable());
        let h2 = job_priority::spawn_in(scope, || s2.sort_unstable());
        s3.sort_unstable();
        let _ = h0.join();
        let _ = h1.join();
        let _ = h2.join();
    });
    let (m01, m23) = std::thread::scope(|scope| {
        let h_left = job_priority::spawn_in(scope, || {
            let mut out = Vec::with_capacity(s0.len() + s1.len());
            merge_sorted(s0, s1, &mut out);
            out
        });
        let mut right_out = Vec::with_capacity(s2.len() + s3.len());
        merge_sorted(s2, s3, &mut right_out);
        (h_left.join().unwrap_or_default(), right_out)
    });
    merge_sorted(&m01, &m23, order);
}

fn can_merge_parallel(table: TableId) -> bool {
    matches!(
        table,
        TableId::ResearchTechnologies
            | TableId::DivisionEquipment
            | TableId::LexicalTokens
            | TableId::WeatherProvinces
            | TableId::Provinces
            | TableId::Characters
            | TableId::CharacterPortraits
            | TableId::CharacterRoleTraits
            | TableId::VariantDefinitions
            | TableId::DivisionStatus
            | TableId::DivisionPanelStats
            | TableId::DivisionModelInputs
            | TableId::DivisionTemplateIcons
            | TableId::CountryCounterInputs
            | TableId::StateBuildings
            | TableId::ProvinceBuildings
            | TableId::AirWings
            | TableId::Ships
            | TableId::TaskForces
            | TableId::UnitLeaders
            | TableId::States
            | TableId::Countries
            | TableId::Projects
    )
}

fn merge_table_chunks(chunks: Vec<TableRows>, total: usize) -> Option<TableRows> {
    let mut iter = chunks.into_iter();
    let first = iter.next()?;
    macro_rules! merge_variant {
        ($var:ident) => {{
            if let TableRows::$var(mut out) = first {
                out.reserve(total.saturating_sub(out.len()));
                for chunk in iter {
                    if let TableRows::$var(more) = chunk {
                        out.extend(more);
                    }
                }
                return Some(TableRows::$var(out));
            }
        }};
    }
    merge_variant!(ResearchTechnologies);
    merge_variant!(DivisionEquipment);
    merge_variant!(LexicalTokens);
    merge_variant!(WeatherProvinces);
    merge_variant!(Provinces);
    merge_variant!(Characters);
    merge_variant!(CharacterPortraits);
    merge_variant!(CharacterRoleTraits);
    merge_variant!(VariantDefinitions);
    merge_variant!(DivisionStatus);
    merge_variant!(DivisionPanelStats);
    merge_variant!(DivisionModelInputs);
    merge_variant!(DivisionTemplateIcons);
    merge_variant!(CountryCounterInputs);
    merge_variant!(StateBuildings);
    merge_variant!(ProvinceBuildings);
    merge_variant!(AirWings);
    merge_variant!(Ships);
    merge_variant!(TaskForces);
    merge_variant!(UnitLeaders);
    merge_variant!(States);
    merge_variant!(Countries);
    merge_variant!(Projects);
    None
}

fn direct_fast_rows(
    table: TableId,
    mirror: &Mirror,
    declared: u64,
    order: &[(u128, u32)],
    made: &mut Made,
) -> Option<TableRows> {
    use replay_data::rows::{LexicalTokenRow, ProjectRow, ResearchTechnologyRow};
    match table {
        TableId::ResearchTechnologies if declared == 1 => {
            let col0 = mirror.resolve(0);
            let mut rows = vec![ResearchTechnologyRow::default(); order.len()];
            let workers = job_priority::usable_processors().min(8).min(order.len() / 8_192);
            if workers > 1 {
                let chunk = order.len().div_ceil(workers);
                std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(workers);
                    for (ord_slice, out_slice) in order.chunks(chunk).zip(rows.chunks_mut(chunk)) {
                        handles.push(job_priority::spawn_in(scope, move || {
                            for (&(key, slot), out) in ord_slice.iter().zip(out_slice.iter_mut()) {
                                out.country = (key >> 32) as u32;
                                out.database_index = key as u32 as i32;
                                out.classifier = match col0.bits(slot) {
                                    Cell::Value(bits) => bits as u32,
                                    _ => 0,
                                };
                            }
                        }));
                    }
                    for h in handles {
                        let _ = h.join();
                    }
                });
            } else {
                for (&(key, slot), out) in order.iter().zip(rows.iter_mut()) {
                    out.country = (key >> 32) as u32;
                    out.database_index = key as u32 as i32;
                    out.classifier = match col0.bits(slot) {
                        Cell::Value(bits) => bits as u32,
                        _ => 0,
                    };
                }
            }
            Some(TableRows::ResearchTechnologies(rows))
        }
        TableId::LexicalTokens if declared == 1 => {
            let col0 = mirror.resolve(0);
            let workers = job_priority::usable_processors().min(8).min(order.len() / 4_096);
            if workers > 1 {
                let chunk = order.len().div_ceil(workers);
                let parts: Vec<(Vec<LexicalTokenRow>, u64)> = std::thread::scope(|scope| {
                    let mut handles = Vec::with_capacity(workers);
                    for ord_slice in order.chunks(chunk) {
                        handles.push(job_priority::spawn_in(scope, move || {
                            let mut part = Vec::with_capacity(ord_slice.len());
                            let mut local_untold = 0u64;
                            for &(key, slot) in ord_slice {
                                let literal = match col0.bits(slot) {
                                    Cell::Value(id) => match mirror.string(id as u32) {
                                        Some(text) => text.to_vec(),
                                        None => {
                                            local_untold += 1;
                                            Vec::new()
                                        }
                                    },
                                    _ => Vec::new(),
                                };
                                part.push(LexicalTokenRow { token: key as u32, literal, ..LexicalTokenRow::default() });
                            }
                            (part, local_untold)
                        }));
                    }
                    handles.into_iter().map(|h| h.join().unwrap_or_default()).collect()
                });
                let mut rows = Vec::with_capacity(order.len());
                for (part, local_untold) in parts {
                    made.untold += local_untold;
                    rows.extend(part);
                }
                Some(TableRows::LexicalTokens(rows))
            } else {
                let mut rows = vec![LexicalTokenRow::default(); order.len()];
                let mut untold = 0u64;
                for (&(key, slot), out) in order.iter().zip(rows.iter_mut()) {
                    out.token = key as u32;
                    out.literal = match col0.bits(slot) {
                        Cell::Value(id) => match mirror.string(id as u32) {
                            Some(text) => text.to_vec(),
                            None => {
                                untold += 1;
                                Vec::new()
                            }
                        },
                        _ => Vec::new(),
                    };
                }
                made.untold += untold;
                Some(TableRows::LexicalTokens(rows))
            }
        }
        TableId::Projects if declared == 0x9 => {
            let col0 = mirror.resolve(0);
            let col3 = mirror.resolve(3);
            let mut rows = vec![ProjectRow::default(); order.len()];
            for (&(key, slot), out) in order.iter().zip(rows.iter_mut()) {
                out.owner = (key >> 32) as u32;
                out.local_id = key as u32;
                out.definition_id = match col0.bits(slot) {
                    Cell::Value(bits) => bits as u32,
                    _ => 0,
                };
                out.completed = match col3.bits(slot) {
                    Cell::Value(bits) => bits as u8,
                    _ => 0,
                };
            }
            Some(TableRows::Projects(rows))
        }
        _ => None,
    }
}

fn rows(table: TableId, mirror: &Mirror, (kinds, declared): (&[Kind], u64), keep: &impl Fn(u128) -> bool, order: &mut Vec<(u128, u32)>, made: &mut Made) -> io::Result<replay_data::rows::TableRows> {
    order.clear();
    let slots = mirror.slots();
    if order.capacity() < slots {
        order.reserve(slots - order.len());
    }
    for slot in mirror.rows() {
        let key = mirror.key(slot).ok_or_else(|| io::Error::other(format!("{table:?} is held without keys")))?;
        if keep(key) {
            order.push((key, slot));
        }
    }
    sort_order(order);
    made.rows = order.len();
    let order = &*order;
    if let Some(fast) = direct_fast_rows(table, mirror, declared, order, made) {
        return Ok(fast);
    }
    let active_cols = (declared & replay_data::rows::full_mask(kinds.len())).count_ones() as usize;
    let work_units = order.len().saturating_mul(active_cols.max(1));
    if (order.len() >= 1_024 || work_units >= 12_000) && can_merge_parallel(table) {
        let workers = job_priority::usable_processors().min(8).min((order.len() / 256).max(1));
        if workers > 1 {
            let chunk_size = order.len().div_ceil(workers);
            let parts: Vec<io::Result<(TableRows, u64)>> = std::thread::scope(|scope| {
                let mut handles = Vec::with_capacity(workers);
                for slice in order.chunks(chunk_size) {
                    handles.push(job_priority::spawn_in(scope, move || {
                        let keys: Vec<u128> = slice.iter().map(|&(key, _)| key).collect();
                        let held = resolve(mirror, kinds, declared);
                        let mut local_untold = 0u64;
                        let rows = table.rows_from_wire_fields(&keys, declared, &mut |row, column| wire(table, mirror, &held, slice[row].1, column, &mut local_untold))?;
                        Ok((rows, local_untold))
                    }));
                }
                handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(io::Error::other("view worker panicked")))).collect()
            });
            let mut decoded = Vec::with_capacity(parts.len());
            for part in parts {
                let (rows, local_untold) = part?;
                made.untold += local_untold;
                decoded.push(rows);
            }
            if let Some(merged) = merge_table_chunks(decoded, order.len()) {
                return Ok(merged);
            }
        }
    }
    let keys: Vec<u128> = order.iter().map(|&(key, _)| key).collect();
    let untold = &mut made.untold;
    let held = resolve(mirror, kinds, declared);
    table.rows_from_wire_fields(&keys, declared, &mut |row, column| wire(table, mirror, &held, order[row].1, column, untold))
}

fn resolve<'m>(mirror: &'m Mirror, kinds: &[Kind], declared: u64) -> Vec<(Kind, bool, Resolved<'m>)> {
    (0..kinds.len()).map(|column| (kinds[column], column >= 64 || declared & (1 << column) != 0, mirror.resolve(column))).collect()
}

pub const EVERY: u64 = u64::MAX;

pub fn patch(table: TableId, mirror: &Mirror, (kinds, declared): (&[Kind], u64), previous: TableView, touched: &[(u128, u64)], made: &mut Made) -> io::Result<TableView> {
    let (mut rows, missing) = match previous {
        TableView::Complete(rows) => (rows, None),
        TableView::Truncated { rows, missing } => (rows, Some(missing)),
        _ => return Err(io::Error::other(format!("{table:?} holds no rows to patch"))),
    };
    let (mut written, mut whole, mut deleted) = (Vec::new(), Vec::new(), Vec::new());
    for &(key, columns) in touched {
        match mirror.slot(key) {
            Some(slot) if columns != EVERY && rows.contains_key(key) => written.push((key, columns, slot)),
            Some(slot) => whole.push((key, slot)),
            None if rows.contains_key(key) => deleted.push(key),
            None => {}
        }
    }
    made.rows = written.len() + whole.len();
    let untold = &mut made.untold;
    let held = resolve(mirror, kinds, declared);
    if !written.is_empty() {
        let patches: Vec<(u128, u64)> = written.iter().map(|&(key, columns, _)| (key, columns)).collect();
        rows.patch_from_wire(&patches, &mut |at, column| wire(table, mirror, &held, written[at].2, column, untold))?;
    }
    if !whole.is_empty() || !deleted.is_empty() {
        let keys: Vec<u128> = whole.iter().map(|&(key, _)| key).collect();
        let fresh = table.rows_from_wire(&keys, &mut |at, column| wire(table, mirror, &held, whole[at].1, column, untold))?;
        rows = rows.apply_changes(RowChanges::new(fresh, deleted))?;
    }
    Ok(match missing {
        Some(missing) => TableView::Truncated { rows, missing },
        None => TableView::Complete(rows),
    })
}

fn wire<'m>(table: TableId, mirror: &'m Mirror, held: &[(Kind, bool, Resolved<'m>)], slot: u32, column: usize, untold: &mut u64) -> io::Result<Field<'m>> {
    let &(kind, named, resolved) = held.get(column).ok_or_else(|| io::Error::other(format!("{table:?} has no column {column}")))?;
    if !named {
        return Ok(zero(kind));
    }
    Ok(field(mirror, kind, resolved, slot, untold))
}

fn field<'m>(mirror: &'m Mirror, kind: Kind, resolved: Resolved<'m>, slot: u32, untold: &mut u64) -> Field<'m> {
    match kind {
        Kind::U32List | Kind::U64List | Kind::Opaque => match resolved.list(slot) {
            Cell::Value(bytes) => match kind {
                Kind::U32List => Field::U32List(List::Encoded(bytes)),
                Kind::U64List => Field::U64List(List::Encoded(bytes)),
                _ => Field::Opaque(Opaque::Encoded(bytes, mirror.format())),
            },
            Cell::Missing | Cell::Unrecorded => Field::NotRecorded,
        },
        Kind::Bytes => match resolved.bits(slot) {
            Cell::Value(id) => match mirror.string(id as u32) {
                Some(text) => Field::Bytes(text),
                None => {
                    *untold += 1;
                    Field::NotRecorded
                }
            },
            Cell::Missing | Cell::Unrecorded => Field::NotRecorded,
        },
        _ => match resolved.bits(slot) {
            Cell::Value(bits) => number(kind, bits),
            Cell::Missing => match kind {
                Kind::OptionalI32 => Field::OptionalI32(None),
                Kind::OptionalU32 => Field::OptionalU32(None),
                Kind::OptionalI64 => Field::OptionalI64(None),
                Kind::OptionalU64 => Field::OptionalU64(None),
                _ => Field::NotRecorded,
            },
            Cell::Unrecorded => Field::NotRecorded,
        },
    }
}

pub(in crate::playhead_host) fn zero(kind: Kind) -> Field<'static> {
    match kind {
        Kind::Bytes => Field::Bytes(&[]),
        Kind::U32List => Field::U32List(List::Native(&[])),
        Kind::U64List => Field::U64List(List::Native(&[])),
        Kind::Opaque => Field::NotRecorded,
        Kind::OptionalI32 => Field::OptionalI32(None),
        Kind::OptionalU32 => Field::OptionalU32(None),
        Kind::OptionalI64 => Field::OptionalI64(None),
        Kind::OptionalU64 => Field::OptionalU64(None),
        number => self::number(number, 0),
    }
}

fn number(kind: Kind, bits: u64) -> Field<'static> {
    match kind {
        Kind::U8 => Field::U8(bits as u8),
        Kind::I8 => Field::I8(bits as u8 as i8),
        Kind::Bool => Field::Bool(bits != 0),
        Kind::U16 => Field::U16(bits as u16),
        Kind::I16 => Field::I16(bits as u16 as i16),
        Kind::U32 => Field::U32(bits as u32),
        Kind::I32 => Field::I32(bits as u32 as i32),
        Kind::U64 => Field::U64(bits),
        Kind::I64 => Field::I64(bits as i64),
        Kind::OptionalI32 => Field::OptionalI32(Some(bits as u32 as i32)),
        Kind::OptionalU32 => Field::OptionalU32(Some(bits as u32)),
        Kind::OptionalI64 => Field::OptionalI64(Some(bits as i64)),
        Kind::OptionalU64 => Field::OptionalU64(Some(bits)),
        Kind::Bytes | Kind::U32List | Kind::U64List | Kind::Opaque => Field::NotRecorded,
    }
}
