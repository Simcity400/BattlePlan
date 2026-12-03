use recording_format::{Capture, Class, ColumnKind, Refresh, Shape, TableSpec};
use replay_columnar::state::Kind as Held;
use replay_data::rows::{Kind, TableId};
use replay_data::scope::CaptureMode;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub store: usize,
    pub spec: TableSpec,
}

pub fn capture(mode: CaptureMode) -> Capture {
    match mode {
        CaptureMode::Full => Capture::Full,
        CaptureMode::Map => Capture::Map,
    }
}

fn row_kind(kind: Held) -> Kind {
    match kind {
        Held::U8 => Kind::U8,
        Held::I8 => Kind::I8,
        Held::U16 => Kind::U16,
        Held::I16 => Kind::I16,
        Held::U32 => Kind::U32,
        Held::I32 => Kind::I32,
        Held::U64 => Kind::U64,
        Held::I64 => Kind::I64,
        Held::Bool => Kind::Bool,
        Held::OptionalI32 => Kind::OptionalI32,
        Held::OptionalU32 => Kind::OptionalU32,
        Held::OptionalI64 => Kind::OptionalI64,
        Held::OptionalU64 => Kind::OptionalU64,
        Held::Bytes => Kind::Bytes,
        Held::U32List => Kind::U32List,
        Held::U64List => Kind::U64List,
        Held::Opaque => Kind::Opaque,
    }
}

pub fn column_kind(kind: Held) -> ColumnKind {
    ColumnKind::of(row_kind(kind))
}

pub fn table_spec(table: recording_format::TableId, kinds: &[Held], shape: Shape, refresh: Refresh, mode: CaptureMode, summarised: &[u16]) -> TableSpec {
    if shape == Shape::Log {
        let fields: Vec<ColumnKind> = kinds.iter().map(|&kind| column_kind(kind)).collect();
        return TableSpec::log(table, &fields).captured(capture(mode));
    }
    let class = match refresh {
        Refresh::Daily { .. } => Class::Daily,
        Refresh::Static => Class::Rare,
        Refresh::Hourly | Refresh::Sliced => Class::Hourly,
    };
    let fields: Vec<(ColumnKind, Class)> = kinds.iter().map(|&kind| (column_kind(kind), class)).collect();
    let optional: Vec<u16> = kinds
        .iter()
        .enumerate()
        .filter(|&(_, &kind)| matches!(kind, Held::OptionalI32 | Held::OptionalU32 | Held::OptionalI64 | Held::OptionalU64) && column_kind(kind) == ColumnKind::Number)
        .map(|(at, _)| at as u16)
        .collect();
    let mut wanted: Vec<u16> =
        summarised.iter().copied().filter(|&field| kinds.get(usize::from(field)).is_some_and(|&kind| column_kind(kind) == ColumnKind::Number)).collect();
    wanted.sort_unstable();
    wanted.dedup();
    TableSpec::state(table, refresh, true, &fields).captured(capture(mode)).optional(&optional).summarise(&wanted)
}

fn held(kind: Kind) -> Held {
    match kind {
        Kind::U8 => Held::U8,
        Kind::I8 => Held::I8,
        Kind::U16 => Held::U16,
        Kind::I16 => Held::I16,
        Kind::U32 => Held::U32,
        Kind::I32 => Held::I32,
        Kind::U64 => Held::U64,
        Kind::I64 => Held::I64,
        Kind::Bool => Held::Bool,
        Kind::OptionalI32 => Held::OptionalI32,
        Kind::OptionalU32 => Held::OptionalU32,
        Kind::OptionalI64 => Held::OptionalI64,
        Kind::OptionalU64 => Held::OptionalU64,
        Kind::Bytes => Held::Bytes,
        Kind::U32List => Held::U32List,
        Kind::U64List => Held::U64List,
        Kind::Opaque => Held::Opaque,
    }
}

pub fn store_kinds() -> Vec<Vec<Held>> {
    TableId::ALL.into_iter().map(|table| table.schema().iter().map(|&kind| held(kind)).collect()).collect()
}

pub fn recorded_tables(mode: CaptureMode, summarised: &[(usize, Vec<u16>)]) -> Vec<Recorded> {
    TableId::ALL
        .into_iter()
        .map(|table| {
            let kinds: Vec<Held> = table.schema().iter().map(|&kind| held(kind)).collect();
            let fields = summarised.iter().find(|(at, _)| *at == table.index()).map_or(&[][..], |(_, fields)| fields.as_slice());
            let refresh = Refresh::of(replay_data::cadence::cadence(table));
            let spec = table_spec(table.into(), &kinds, recording_format::tables::shape(table), refresh, mode, fields);
            Recorded { store: table.index(), spec }
        })
        .collect()
}
