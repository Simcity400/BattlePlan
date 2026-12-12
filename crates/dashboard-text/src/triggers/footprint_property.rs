use super::inputs::{self, Owner, TableRead};
use replay_data::{
    FORMAT_VERSION,
    rows::{Field, List, Opaque, RowCodec, RowsVisit, TableId, TableRows},
};
use replay_frame::frame::{DecodedFrame, TableView};
use std::{cell::Cell, fmt::Debug};

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Empty,
    NotRecorded,
    U8(u8),
    I8(i8),
    U16(u16),
    I16(i16),
    U32(u32),
    I32(i32),
    U64(u64),
    I64(i64),
    Bool(bool),
    OptionalI32(Option<i32>),
    OptionalU32(Option<u32>),
    OptionalI64(Option<i64>),
    OptionalU64(Option<u64>),
    Bytes(Vec<u8>),
    U32List(Vec<u32>),
    U64List(Vec<u64>),
    EncodedU32List(Vec<u8>),
    EncodedU64List(Vec<u8>),
    Opaque(Vec<u8>, u16),
}

impl Value {
    fn of(field: Field<'_>) -> std::io::Result<Self> {
        Ok(match field {
            Field::Empty => Self::Empty,
            Field::NotRecorded => Self::NotRecorded,
            Field::U8(value) => Self::U8(value),
            Field::I8(value) => Self::I8(value),
            Field::U16(value) => Self::U16(value),
            Field::I16(value) => Self::I16(value),
            Field::U32(value) => Self::U32(value),
            Field::I32(value) => Self::I32(value),
            Field::U64(value) => Self::U64(value),
            Field::I64(value) => Self::I64(value),
            Field::Bool(value) => Self::Bool(value),
            Field::OptionalI32(value) => Self::OptionalI32(value),
            Field::OptionalU32(value) => Self::OptionalU32(value),
            Field::OptionalI64(value) => Self::OptionalI64(value),
            Field::OptionalU64(value) => Self::OptionalU64(value),
            Field::Bytes(bytes) => Self::Bytes(bytes.to_vec()),
            Field::U32List(List::Native(values)) => Self::U32List(values.to_vec()),
            Field::U32List(List::Encoded(bytes)) => Self::EncodedU32List(bytes.to_vec()),
            Field::U64List(List::Native(values)) => Self::U64List(values.to_vec()),
            Field::U64List(List::Encoded(bytes)) => Self::EncodedU64List(bytes.to_vec()),
            Field::Opaque(Opaque::Encoded(bytes, version)) => Self::Opaque(bytes.to_vec(), version),
            Field::Opaque(Opaque::Native(value)) => {
                let mut bytes = Vec::new();
                value.encode_value(&mut bytes)?;
                Self::Opaque(bytes, FORMAT_VERSION)
            }
        })
    }

    fn field(&self) -> Field<'_> {
        match self {
            Self::Empty => Field::Empty,
            Self::NotRecorded => Field::NotRecorded,
            &Self::U8(value) => Field::U8(value),
            &Self::I8(value) => Field::I8(value),
            &Self::U16(value) => Field::U16(value),
            &Self::I16(value) => Field::I16(value),
            &Self::U32(value) => Field::U32(value),
            &Self::I32(value) => Field::I32(value),
            &Self::U64(value) => Field::U64(value),
            &Self::I64(value) => Field::I64(value),
            &Self::Bool(value) => Field::Bool(value),
            &Self::OptionalI32(value) => Field::OptionalI32(value),
            &Self::OptionalU32(value) => Field::OptionalU32(value),
            &Self::OptionalI64(value) => Field::OptionalI64(value),
            &Self::OptionalU64(value) => Field::OptionalU64(value),
            Self::Bytes(bytes) => Field::Bytes(bytes),
            Self::U32List(values) => Field::U32List(List::Native(values)),
            Self::U64List(values) => Field::U64List(List::Native(values)),
            Self::EncodedU32List(bytes) => Field::U32List(List::Encoded(bytes)),
            Self::EncodedU64List(bytes) => Field::U64List(List::Encoded(bytes)),
            Self::Opaque(bytes, version) => Field::Opaque(Opaque::Encoded(bytes, *version)),
        }
    }

    fn changed(&self, change: Change) -> Option<Self> {
        let nudge = matches!(change, Change::Nudge);
        let changed = match self {
            Self::Empty | Self::NotRecorded | Self::Opaque(..) => return None,
            Self::EncodedU32List(_) | Self::EncodedU64List(_) => return None,
            &Self::U8(value) => Self::U8(if nudge { value.wrapping_add(1) } else { u8::from(value == 0) }),
            &Self::I8(value) => Self::I8(if nudge { value.wrapping_add(1) } else { i8::from(value == 0) }),
            &Self::U16(value) => Self::U16(if nudge { value.wrapping_add(1) } else { u16::from(value == 0) }),
            &Self::I16(value) => Self::I16(if nudge { value.wrapping_add(1) } else { i16::from(value == 0) }),
            &Self::U32(value) => Self::U32(if nudge { value.wrapping_add(1) } else { u32::from(value == 0) }),
            &Self::I32(value) => Self::I32(if nudge { value.wrapping_add(1) } else { i32::from(value == 0) }),
            &Self::U64(value) => Self::U64(if nudge { value.wrapping_add(1) } else { u64::from(value == 0) }),
            &Self::I64(value) => Self::I64(if nudge { value.wrapping_add(1) } else { i64::from(value == 0) }),
            &Self::Bool(value) => Self::Bool(!value),
            &Self::OptionalI32(value) => Self::OptionalI32(match value {
                Some(value) if nudge => Some(value.wrapping_add(1)),
                Some(_) => None,
                None => Some(1),
            }),
            &Self::OptionalU32(value) => Self::OptionalU32(match value {
                Some(value) if nudge => Some(value.wrapping_add(1)),
                Some(_) => None,
                None => Some(1),
            }),
            &Self::OptionalI64(value) => Self::OptionalI64(match value {
                Some(value) if nudge => Some(value.wrapping_add(1)),
                Some(_) => None,
                None => Some(1),
            }),
            &Self::OptionalU64(value) => Self::OptionalU64(match value {
                Some(value) if nudge => Some(value.wrapping_add(1)),
                Some(_) => None,
                None => Some(1),
            }),
            Self::Bytes(bytes) if nudge => Self::Bytes([bytes.as_slice(), b"_x"].concat()),
            Self::Bytes(bytes) if bytes.is_empty() => Self::Bytes(b"x".to_vec()),
            Self::Bytes(_) => Self::Bytes(Vec::new()),
            Self::U32List(values) if nudge => Self::U32List([values.as_slice(), &[7]].concat()),
            Self::U32List(values) if values.is_empty() => Self::U32List(vec![1]),
            Self::U32List(_) => Self::U32List(Vec::new()),
            Self::U64List(values) if nudge => Self::U64List([values.as_slice(), &[7]].concat()),
            Self::U64List(values) if values.is_empty() => Self::U64List(vec![1]),
            Self::U64List(_) => Self::U64List(Vec::new()),
        };
        Some(changed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Change {
    Nudge,
    Flip,
}

#[derive(Clone)]
struct Row {
    key: u128,
    fields: Vec<Value>,
}

struct Rows;

impl RowsVisit for Rows {
    type Output = std::io::Result<Vec<Row>>;
    fn rows<R: RowCodec>(self, rows: &[R]) -> Self::Output {
        DECODED.with(|decoded| decoded.set(decoded.get() + rows.len()));
        rows.iter()
            .map(|row| {
                let mut fields = Vec::new();
                row.visit_wire(&mut |index, field| {
                    if fields.len() <= index {
                        fields.resize(index + 1, Value::Empty);
                    }
                    fields[index] = Value::of(field)?;
                    Ok(())
                })?;
                Ok(Row { key: row.key(), fields })
            })
            .collect()
    }
}

fn rebuilt(table: TableId, rows: &[Row]) -> std::io::Result<TableRows> {
    let keys: Vec<u128> = rows.iter().map(|row| row.key).collect();
    table.rows_from_wire(&keys, &mut |row, index| {
        Ok(rows[row].fields.get(index).map_or(Field::Empty, Value::field))
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Fields(Change),
    Presence,
    Named(Change),
}

struct Reads<'a> {
    reads: Vec<TableRead>,
    frame: &'a DecodedFrame,
}

impl Reads<'_> {
    fn of(table: TableId, reads: &[TableRead]) -> Vec<TableRead> {
        let mut held: Vec<TableRead> = reads.iter().filter(|read| read.table == table).copied().collect();
        for read in reads {
            if let Some(owner) = read.owner {
                let resolved = owner_read(owner);
                if resolved.table == table {
                    held.push(resolved);
                }
            }
        }
        held
    }

    fn covers_row(&self, read: &TableRead, row: &Row) -> bool {
        read.rows.is_none_or(|(first, last)| first <= row.key && row.key <= last)
            && read.owner.is_none_or(|owner| {
                owner.by.slots(self.frame).is_none_or(|slots| {
                    slots
                        .of(country(owner, row.key))
                        .is_none_or(|slot| slot == owner.slot)
                })
            })
            && read.named.is_none_or(|_| {
                (0..64).filter(|bit| read.fields & (1_u64 << bit) != 0).any(|bit| {
                    match row.fields.get(bit) {
                        Some(Value::Bytes(text)) => read.names(text),
                        _ => true,
                    }
                })
            })
    }

    fn names_field(&self, row: &Row, field: usize) -> bool {
        self.reads
            .iter()
            .any(|read| read.fields & (1_u64 << field) != 0 && self.covers_row(read, row))
    }

    fn names_row(&self, row: &Row) -> bool {
        self.reads.iter().any(|read| self.covers_row(read, row))
    }
}

fn owner_read(owner: Owner) -> TableRead {
    match owner.by {
        inputs::Resolution::Links => TableRead::fields(TableId::CountryLinks, &["canonical_slot"]),
        inputs::Resolution::Countries => TableRead::fields(TableId::Countries, &["canonical_slot"]),
    }
}

fn country(owner: Owner, key: u128) -> u32 {
    key.checked_shr(owner.shift).unwrap_or(0) as u32
}

fn changed_rows(rows: &[Row], reads: &Reads<'_>, change: Change, named: bool) -> Vec<Row> {
    rows.iter()
        .map(|row| {
            let mut changed = row.clone();
            for (index, value) in row.fields.iter().enumerate() {
                if index < 64
                    && reads.names_field(row, index) == named
                    && let Some(value) = value.changed(change)
                {
                    changed.fields[index] = value;
                }
            }
            changed
        })
        .collect()
}

fn present_rows(table: TableId, rows: &[Row], reads: &Reads<'_>) -> Vec<Row> {
    let mut kept: Vec<Row> = rows.iter().filter(|row| reads.names_row(row)).cloned().collect();
    let model = rows.last().cloned().or_else(|| {
        TableRows::one_default(table).visit(Rows).ok().and_then(|rows| rows.into_iter().next())
    });
    if let Some(model) = model {
        let mut keys = vec![model.key.wrapping_add(1), model.key.wrapping_sub(1), 0];
        let bits = table_key_bits(table);
        keys.retain(|&key| bits >= 128 || key >> bits == 0);
        if let Some(key) = keys.into_iter().find(|&key| {
            !rows.iter().any(|row| row.key == key)
                && !reads.names_row(&Row {
                    key,
                    ..model.clone()
                })
        }) {
            kept.push(Row { key, ..model });
            kept.sort_by_key(|row| row.key);
        }
    }
    kept
}

fn table_key_bits(table: TableId) -> u32 {
    struct Bits;
    impl RowsVisit for Bits {
        type Output = u32;
        fn rows<R: RowCodec>(self, _: &[R]) -> u32 {
            R::KEY_BITS
        }
    }
    TableRows::empty(table).visit(Bits)
}

fn view_rows(view: &TableView) -> Option<&TableRows> {
    match view {
        TableView::Complete(rows) | TableView::Truncated { rows, .. } => Some(rows),
        TableView::Unavailable { .. } | TableView::NotRecorded { .. } => None,
    }
}

fn changed_view(view: &TableView, rows: TableRows) -> TableView {
    match view {
        TableView::Truncated { missing, .. } => TableView::Truncated { rows, missing: *missing },
        _ => TableView::Complete(rows),
    }
}

fn changed_frame(frame: &DecodedFrame, footprint: &[TableRead], scenario: Scenario) -> DecodedFrame {
    let mut changed = frame.clone();
    for table in TableId::ALL {
        let held = Reads::of(table, footprint);
        let named = !held.is_empty();
        let view: &TableView = &frame.tables[table.index()];
        if !named && matches!(scenario, Scenario::Presence) {
            changed.tables[table.index()] = TableView::Unavailable {
                reason: "changed by the footprint property".into(),
            }
            .into();
            continue;
        }
        if matches!(scenario, Scenario::Named(_)) && !named {
            continue;
        }
        let Some(rows) = view_rows(view) else { continue };
        let Ok(decoded) = rows.visit(Rows) else { continue };
        let reads = Reads { reads: held, frame };
        let fresh = match scenario {
            Scenario::Fields(change) => changed_rows(&decoded, &reads, change, false),
            Scenario::Named(change) => changed_rows(&decoded, &reads, change, true),
            Scenario::Presence => present_rows(table, &decoded, &reads),
        };
        if let Some(rows) = rebuilt_or_fewer(table, &decoded, fresh) {
            changed.tables[table.index()] = changed_view(view, rows).into();
        }
    }
    changed
}

fn rebuilt_or_fewer(table: TableId, original: &[Row], fresh: Vec<Row>) -> Option<TableRows> {
    if let Ok(rows) = rebuilt(table, &fresh) {
        return Some(rows);
    }
    if original.len() != fresh.len() {
        return None;
    }
    let fields = fresh.iter().map(|row| row.fields.len()).max().unwrap_or(0);
    let mut kept: Vec<Row> = original.to_vec();
    for index in 0..fields {
        let trial: Vec<Row> = kept
            .iter()
            .zip(&fresh)
            .map(|(row, changed)| {
                let mut row = row.clone();
                if let Some(value) = changed.fields.get(index) {
                    row.fields[index] = value.clone();
                }
                row
            })
            .collect();
        if rebuilt(table, &trial).is_ok() {
            kept = trial;
        }
    }
    rebuilt(table, &kept).ok()
}

thread_local! {
    static CHECKING: Cell<bool> = const { Cell::new(false) };
    static DECODED: Cell<usize> = const { Cell::new(0) };
}

pub(crate) fn decoded_rows() -> usize {
    DECODED.with(Cell::get)
}

#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub(crate) footprint: Option<Vec<TableRead>>,
    pub(crate) named_changes: bool,
}

pub(crate) fn sufficient<R: PartialEq + Debug>(frame: &DecodedFrame, evaluate: impl Fn(&DecodedFrame) -> R) -> Outcome {
    if CHECKING.with(|checking| checking.replace(true)) {
        return Outcome::default();
    }
    struct Leave;
    impl Drop for Leave {
        fn drop(&mut self) {
            CHECKING.with(|checking| checking.set(false));
        }
    }
    let _leave = Leave;
    let run = |frame: &DecodedFrame| {
        let (value, read) = inputs::capture(frame, || evaluate(frame));
        (value, read.footprint().map(<[_]>::to_vec))
    };
    let (value, footprint) = run(frame);
    let Some(reads) = footprint.clone() else {
        return Outcome::default();
    };
    for scenario in [
        Scenario::Fields(Change::Nudge),
        Scenario::Fields(Change::Flip),
        Scenario::Presence,
    ] {
        let changed = changed_frame(frame, &reads, scenario);
        let (again, footprint_again) = run(&changed);
        assert_eq!(
            again, value,
            "changing what the footprint does not name ({}) changed the result; footprint {reads:#?}",
            match scenario {
                Scenario::Fields(Change::Nudge) => "fields nudged",
                Scenario::Fields(Change::Flip) => "fields flipped",
                Scenario::Presence => "rows and tables outside it",
                Scenario::Named(_) => unreachable!(),
            }
        );
        assert_eq!(footprint_again.as_deref(), Some(reads.as_slice()), "the footprint itself changed under {}", match scenario {
            Scenario::Fields(Change::Nudge) => "fields nudged",
            Scenario::Fields(Change::Flip) => "fields flipped",
            _ => "rows and tables outside it",
        });
    }
    let named_changes = [Change::Nudge, Change::Flip]
        .into_iter()
        .any(|change| run(&changed_frame(frame, &reads, Scenario::Named(change))).0 != value);
    Outcome { footprint, named_changes }
}
