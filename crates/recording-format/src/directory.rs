use crate::bits::{Bytes, Out};
use crate::cell::ColumnKind;
use crate::close::Class;
use crate::envelope::{Extent, SectionKind, open_section, section};
use crate::epoch::{ChunkRange, chunks_of};
use crate::forms::FormDecl;
use crate::ids::{Field, Hour, Ordinal, RunId, TableId, year_of};
use crate::refused::Refused;
use crate::standing::{Standing, Standings};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Revision {
    pub number: u64,
    pub length: u64,
    pub root: [u8; 16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    State,
    Log,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    Birth,
    Spatial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refresh {
    Hourly,
    Daily { slot: u32 },
    Sliced,
    Static,
}

impl Refresh {
    pub fn of(cadence: replay_data::cadence::Cadence) -> Refresh {
        match cadence {
            replay_data::cadence::Cadence::Hourly => Refresh::Hourly,
            replay_data::cadence::Cadence::Daily(slot) => Refresh::Daily { slot },
            replay_data::cadence::Cadence::Sliced => Refresh::Sliced,
            replay_data::cadence::Cadence::Static => Refresh::Static,
        }
    }

    pub fn sampled(self, slot_of_key: u32, hour: Hour) -> Hour {
        let slot = match self {
            Refresh::Hourly | Refresh::Static => return hour,
            Refresh::Daily { slot } => slot,
            Refresh::Sliced => slot_of_key,
        };
        let period = replay_data::cadence::STAGGER_PERIOD;
        let slot = (slot % period as u32) as Hour;
        hour - (hour - slot).rem_euclid(period)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColumnSpec {
    pub field: Field,
    pub kind: ColumnKind,
    pub class: Class,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Capture {
    Full,
    Map,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TableSpec {
    pub table: TableId,
    pub shape: Shape,
    pub order: Order,
    pub refresh: Refresh,
    pub truncatable: bool,
    pub capture: Capture,
    pub owner: Option<u16>,
    pub columns: Vec<ColumnSpec>,
}

impl TableSpec {
    pub fn state(table: TableId, refresh: Refresh, truncatable: bool, fields: &[(ColumnKind, Class)]) -> TableSpec {
        let mut columns = vec![ColumnSpec { field: Field::Alive, kind: ColumnKind::Number, class: Class::Rare }];
        if truncatable {
            columns.push(ColumnSpec { field: Field::Read, kind: ColumnKind::Number, class: Class::Hourly });
        }
        columns.extend(fields.iter().enumerate().map(|(at, &(kind, class))| ColumnSpec {
            field: Field::Value(u16::try_from(at).unwrap_or(u16::MAX)),
            kind,
            class,
        }));
        TableSpec { table, shape: Shape::State, order: Order::Birth, refresh, truncatable, capture: Capture::Full, owner: None, columns }
    }

    pub fn log(table: TableId, fields: &[ColumnKind]) -> TableSpec {
        let columns = fields
            .iter()
            .enumerate()
            .map(|(at, &kind)| ColumnSpec { field: Field::Value(u16::try_from(at).unwrap_or(u16::MAX)), kind, class: Class::Rare })
            .collect();
        TableSpec { table, shape: Shape::Log, order: Order::Birth, refresh: Refresh::Hourly, truncatable: false, capture: Capture::Full, owner: None, columns }
    }

    pub fn slotted(mut self) -> TableSpec {
        let at = self.columns.iter().position(|column| matches!(column.field, Field::Value(_))).unwrap_or(self.columns.len());
        self.columns.insert(at, ColumnSpec { field: Field::Slot, kind: ColumnKind::Number, class: Class::Rare });
        self
    }

    pub fn spatial(mut self) -> TableSpec {
        self.order = Order::Spatial;
        self
    }

    pub fn captured(mut self, capture: Capture) -> TableSpec {
        self.capture = capture;
        self
    }

    pub fn owned_by(mut self, field: u16) -> TableSpec {
        assert!(self.column(Field::Value(field)).is_some_and(|at| self.columns[at].kind == ColumnKind::Number), "an owner field is a declared number field");
        self.owner = Some(field);
        self
    }

    pub fn column(&self, field: Field) -> Option<usize> {
        self.columns.iter().position(|column| column.field == field)
    }

    pub fn fields(&self) -> usize {
        self.columns.iter().filter(|column| matches!(column.field, Field::Value(_))).count()
    }

    fn write(&self, out: &mut Out) {
        let (tag, id) = self.table.tag();
        out.u8(tag);
        out.varint(u64::from(id));
        out.u8(match self.shape {
            Shape::State => 0,
            Shape::Log => 1,
        });
        out.u8(match self.order {
            Order::Birth => 0,
            Order::Spatial => 1,
        });
        match self.refresh {
            Refresh::Hourly => out.u8(0),
            Refresh::Daily { slot } => {
                out.u8(1);
                out.varint(u64::from(slot));
            }
            Refresh::Sliced => out.u8(2),
            Refresh::Static => out.u8(3),
        }
        out.u8(u8::from(self.truncatable));
        out.u8(match self.capture {
            Capture::Full => 0,
            Capture::Map => 1,
        });
        match self.owner {
            None => out.u8(0),
            Some(field) => {
                out.u8(1);
                out.varint(u64::from(field));
            }
        }
        out.varint(self.columns.len() as u64);
        for column in &self.columns {
            match column.field {
                Field::Alive => out.u8(0),
                Field::Read => out.u8(1),
                Field::Slot => out.u8(3),
                Field::Value(at) => {
                    out.u8(2);
                    out.varint(u64::from(at));
                }
            }
            out.u8(column.kind.tag());
            out.u8(column.class.tag());
        }
        write_extensions(out, &[]);
    }

    fn read(bytes: &mut Bytes<'_>) -> Result<TableSpec, Refused> {
        let bad = |detail: &'static str| Refused::damaged("a table's declaration", detail);
        let tag = bytes.u8()?;
        let id = u16::try_from(bytes.varint()?).map_err(|_| bad("names a table out of range"))?;
        let table = TableId::from_tag(tag, id).ok_or_else(|| bad("names an unknown kind of table"))?;
        let shape = match bytes.u8()? {
            0 => Shape::State,
            1 => Shape::Log,
            _ => return Err(bad("names an unknown shape")),
        };
        let order = match bytes.u8()? {
            0 => Order::Birth,
            1 => Order::Spatial,
            _ => return Err(bad("names an unknown key order")),
        };
        let refresh = match bytes.u8()? {
            0 => Refresh::Hourly,
            1 => Refresh::Daily { slot: bytes.varint_u32()? },
            2 => Refresh::Sliced,
            3 => Refresh::Static,
            _ => return Err(bad("names an unknown refresh")),
        };
        let truncatable = bytes.u8()? != 0;
        let capture = match bytes.u8()? {
            0 => Capture::Full,
            1 => Capture::Map,
            _ => return Err(bad("names an unknown capture mode")),
        };
        let owner = match bytes.u8()? {
            0 => None,
            _ => Some(u16::try_from(bytes.varint()?).map_err(|_| bad("names an owner field out of range"))?),
        };
        let count = bytes.count()?;
        let mut columns = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            let field = match bytes.u8()? {
                0 => Field::Alive,
                1 => Field::Read,
                2 => Field::Value(u16::try_from(bytes.varint()?).map_err(|_| bad("names a field out of range"))?),
                3 => Field::Slot,
                _ => return Err(bad("names an unknown field")),
            };
            let kind = ColumnKind::from_tag(bytes.u8()?).ok_or_else(|| bad("names an unknown column kind"))?;
            let class = Class::from_tag(bytes.u8()?).ok_or_else(|| bad("names an unknown column class"))?;
            columns.push(ColumnSpec { field, kind, class });
        }
        skip_extensions(bytes)?;
        Ok(TableSpec { table, shape, order, refresh, truncatable, capture, owner, columns })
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

    pub(crate) fn continue_with(&mut self, part: Option<EpochPart>, through: Hour, closed: bool) {
        if let Some(part) = part {
            self.changes += part.changes;
            self.parts.push(part);
        }
        self.last = self.last.max(through);
        self.closed = closed;
    }

    fn write(&self, out: &mut Out) {
        out.zigzag(i64::from(self.first));
        out.varint(u64::from((self.last - self.first) as u32));
        out.u8(u8::from(self.closed));
        out.varint(u64::from(self.keys));
        out.varint(u64::from(self.changes));
        out.varint(self.parts.len() as u64);
        for part in &self.parts {
            write_part(out, self.first, part);
        }
    }

    fn read(bytes: &mut Bytes<'_>) -> Result<EpochEntry, Refused> {
        let first = bytes.hour()?;
        let last = after_span(bytes, first, "an epoch entry")?;
        let closed = bytes.u8()? != 0;
        let keys = bytes.varint_u32()?;
        let changes = bytes.varint_u32()?;
        let count = bytes.count()?;
        if count == 0 {
            return Err(Refused::damaged("an epoch entry", "names no parts"));
        }
        let parts = if count == 1 {
            EpochParts::One(read_part(bytes, first)?)
        } else {
            let mut parts = Vec::with_capacity(count.min(bytes.remaining()));
            for _ in 0..count {
                parts.push(read_part(bytes, first)?);
            }
            EpochParts::from_vec(parts)
        };
        Ok(EpochEntry { first, last, closed, keys, changes, parts })
    }
}

fn after_span(bytes: &mut Bytes<'_>, from: Hour, what: &'static str) -> Result<Hour, Refused> {
    let span = bytes.varint_u32()?;
    Hour::try_from(i64::from(from) + i64::from(span)).map_err(|_| Refused::damaged(what, "ends out of range"))
}

fn write_part(out: &mut Out, first: Hour, part: &EpochPart) {
    out.varint(u64::from((part.after - first) as u32));
    out.varint(u64::from((part.through - part.after) as u32));
    out.varint(u64::from(part.changes));
    part.extent.write(out);
    out.varint(part.slot.map_or(0, |s| u64::from(s) + 1));
}

fn read_part(bytes: &mut Bytes<'_>, first: Hour) -> Result<EpochPart, Refused> {
    let after = after_span(bytes, first, "an epoch's part")?;
    let through = after_span(bytes, after, "an epoch's part")?;
    let changes = bytes.varint_u32()?;
    let extent = Extent::read(bytes)?;
    let slot = match bytes.varint_u32()? {
        0 => None,
        n => Some(u16::try_from(n - 1).map_err(|_| Refused::damaged("an epoch's part", "names a bundle slot out of range"))?),
    };
    Ok(EpochPart { after, through, changes, extent, slot })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Continued {
    pub column: u32,
    pub first: Hour,
    pub part: Option<EpochPart>,
    pub through: Hour,
    pub closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyBlockEntry {
    pub first: Ordinal,
    pub count: u32,
    pub extent: Extent,
    pub slot: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LogBlockEntry {
    pub first_row: u64,
    pub rows: u32,
    pub first: Hour,
    pub last: Hour,
    pub extent: Extent,
    pub slot: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AmendEntry {
    pub first: Hour,
    pub last: Hour,
    pub low: u64,
    pub high: u64,
    pub count: u32,
    pub extent: Extent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnDir {
    pub years: Vec<Option<Extent>>,
    pub recent: Vec<EpochEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableDir {
    pub spec: TableSpec,
    pub keys: u32,
    pub key_blocks: Vec<KeyBlockEntry>,
    pub standings: Standings,
    pub columns: Vec<ColumnDir>,
    pub log_blocks: Vec<LogBlockEntry>,
    pub amendments: Vec<AmendEntry>,
}
impl TableDir {
    pub fn new(spec: TableSpec) -> TableDir {
        let columns = vec![ColumnDir::default(); spec.columns.len()];
        TableDir { spec, keys: 0, key_blocks: Vec::new(), standings: Standings::default(), columns, log_blocks: Vec::new(), amendments: Vec::new() }
    }

    pub fn rows(&self) -> u64 {
        self.log_blocks.last().map_or(0, |block| block.first_row + u64::from(block.rows))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StartReason {
    Start,
    Load,
    Branch,
    Gap,
    WorldDiscontinuity,
    Continuation,
    RecoveryResume,
}

impl StartReason {
    fn tag(self) -> u8 {
        match self {
            StartReason::Start => 0,
            StartReason::Load => 1,
            StartReason::Branch => 2,
            StartReason::Gap => 3,
            StartReason::WorldDiscontinuity => 4,
            StartReason::Continuation => 5,
            StartReason::RecoveryResume => 6,
        }
    }

    fn from_tag(tag: u8) -> Result<StartReason, Refused> {
        Ok(match tag {
            0 => StartReason::Start,
            1 => StartReason::Load,
            2 => StartReason::Branch,
            3 => StartReason::Gap,
            4 => StartReason::WorldDiscontinuity,
            5 => StartReason::Continuation,
            6 => StartReason::RecoveryResume,
            _ => return Err(Refused::damaged("a run's start", "names an unknown reason")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Evidence {
    Counters,
    Only,
    Process,
    Unrecorded,
    Unconfirmed,
}

impl Evidence {
    fn tag(self) -> u8 {
        match self {
            Evidence::Counters => 0,
            Evidence::Only => 1,
            Evidence::Process => 2,
            Evidence::Unrecorded => 3,
            Evidence::Unconfirmed => 4,
        }
    }

    fn from_tag(tag: u8) -> Result<Evidence, Refused> {
        Ok(match tag {
            0 => Evidence::Counters,
            1 => Evidence::Only,
            2 => Evidence::Process,
            3 => Evidence::Unrecorded,
            4 => Evidence::Unconfirmed,
            _ => return Err(Refused::damaged("a run's start", "names unknown evidence")),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Join {
    pub parent: RunId,
    pub hour: Hour,
    pub evidence: Evidence,
    pub carried: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Candidate {
    pub parent: RunId,
    pub hour: Hour,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RunStart {
    pub first: Hour,
    pub reason: StartReason,
    pub join: Option<Join>,
    pub candidates: Vec<Candidate>,
    pub branch: Option<u64>,
    pub loaded: Option<Hour>,
}

impl RunStart {
    fn write(&self, out: &mut Out) {
        out.zigzag(i64::from(self.first));
        out.u8(self.reason.tag());
        match self.join {
            None => out.u8(0),
            Some(join) => {
                out.u8(1);
                out.varint(u64::from(join.parent.0));
                out.zigzag(i64::from(join.hour));
                out.u8(join.evidence.tag());
                out.u8(u8::from(join.carried));
            }
        }
        out.varint(self.candidates.len() as u64);
        for candidate in &self.candidates {
            out.varint(u64::from(candidate.parent.0));
            out.zigzag(i64::from(candidate.hour));
            out.u8(candidate.evidence.tag());
        }
        match self.branch {
            None => out.u8(0),
            Some(branch) => {
                out.u8(1);
                out.varint(branch);
            }
        }
        match self.loaded {
            None => out.u8(0),
            Some(hour) => {
                out.u8(1);
                out.zigzag(i64::from(hour));
            }
        }
    }

    fn read(bytes: &mut Bytes<'_>) -> Result<RunStart, Refused> {
        let first = bytes.hour()?;
        let reason = StartReason::from_tag(bytes.u8()?)?;
        let join = match bytes.u8()? {
            0 => None,
            _ => Some(Join { parent: RunId(bytes.varint_u32()?), hour: bytes.hour()?, evidence: Evidence::from_tag(bytes.u8()?)?, carried: bytes.u8()? != 0 }),
        };
        let count = bytes.count()?;
        let mut candidates = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            candidates.push(Candidate { parent: RunId(bytes.varint_u32()?), hour: bytes.hour()?, evidence: Evidence::from_tag(bytes.u8()?)? });
        }
        let branch = match bytes.u8()? {
            0 => None,
            _ => Some(bytes.varint()?),
        };
        let loaded = match bytes.u8()? {
            0 => None,
            _ => Some(bytes.hour()?),
        };
        Ok(RunStart { first, reason, join, candidates, branch, loaded })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunDir {
    pub run: RunId,
    pub start: RunStart,
    pub through: Hour,
    pub finished: bool,
    pub lexicon: Vec<Extent>,
    pub tables: Vec<TableDir>,
}

impl RunDir {
    pub fn new(run: RunId, start: RunStart) -> RunDir {
        let through = start.first - 1;
        RunDir { run, start, through, finished: false, lexicon: Vec::new(), tables: Vec::new() }
    }

    pub fn table(&self, table: TableId) -> Option<&TableDir> {
        self.tables.iter().find(|held| held.spec.table == table)
    }

    pub fn year(&self, hour: Hour) -> u32 {
        year_of(self.start.first, hour)
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        out.varint(u64::from(self.run.0));
        self.start.write(&mut out);
        out.zigzag(i64::from(self.through));
        out.u8(u8::from(self.finished));
        out.varint(self.lexicon.len() as u64);
        for extent in &self.lexicon {
            extent.write(&mut out);
        }
        out.varint(self.tables.len() as u64);
        for table in &self.tables {
            table.spec.write(&mut out);
            out.varint(u64::from(table.keys));
            out.varint(table.key_blocks.len() as u64);
            for block in &table.key_blocks {
                write_key_block(&mut out, block);
            }
            table.standings.write(&mut out);
            for column in &table.columns {
                out.varint(column.years.len() as u64);
                for year in &column.years {
                    match year {
                        None => out.u8(0),
                        Some(extent) => {
                            out.u8(1);
                            extent.write(&mut out);
                        }
                    }
                }
                write_epochs(&mut out, &column.recent);
            }
            out.varint(table.log_blocks.len() as u64);
            for block in &table.log_blocks {
                write_log_block(&mut out, block);
            }
            out.varint(table.amendments.len() as u64);
            for amend in &table.amendments {
                write_amend(&mut out, amend);
            }
        }
        write_extensions(&mut out, &[]);
        section(SectionKind::RunDirectory, &out.bytes)
    }

    pub fn decode(raw: &[u8]) -> Result<RunDir, Refused> {
        let mut bytes = open_section(SectionKind::RunDirectory, raw)?;
        let run = RunId(bytes.varint_u32()?);
        let start = RunStart::read(&mut bytes)?;
        let through = bytes.hour()?;
        let finished = bytes.u8()? != 0;
        let count = bytes.count()?;
        let mut lexicon = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            lexicon.push(Extent::read(&mut bytes)?);
        }
        let count = bytes.count()?;
        let mut tables = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            let spec = TableSpec::read(&mut bytes)?;
            let mut table = TableDir::new(spec);
            table.keys = bytes.varint_u32()?;
            let blocks = bytes.count()?;
            table.key_blocks.reserve_exact(blocks.min(bytes.remaining()));
            for _ in 0..blocks {
                table.key_blocks.push(read_key_block(&mut bytes)?);
            }
            table.standings = Standings::read(&mut bytes)?;
            for column in &mut table.columns {
                let years = bytes.count()?;
                column.years.reserve_exact(years.min(bytes.remaining()));
                for _ in 0..years {
                    column.years.push(match bytes.u8()? {
                        0 => None,
                        _ => Some(Extent::read(&mut bytes)?),
                    });
                }
                column.recent = read_epochs(&mut bytes)?;
            }
            let blocks = bytes.count()?;
            table.log_blocks.reserve_exact(blocks.min(bytes.remaining()));
            for _ in 0..blocks {
                table.log_blocks.push(read_log_block(&mut bytes)?);
            }
            let amends = bytes.count()?;
            table.amendments.reserve_exact(amends.min(bytes.remaining()));
            for _ in 0..amends {
                table.amendments.push(read_amend(&mut bytes)?);
            }
            tables.push(table);
        }
        skip_extensions(&mut bytes)?;
        bytes.finish("a run directory")?;
        Ok(RunDir { run, start, through, finished, lexicon, tables })
    }

    pub fn apply(&mut self, page: &DirectoryPage) -> Result<(), Refused> {
        self.through = self.through.max(page.through);
        self.finished |= page.finished;
        self.lexicon.extend(page.lexicon.iter().copied());
        for delta in &page.tables {
            let at = delta.table as usize;
            if at == self.tables.len() {
                let spec = delta.spec.clone().ok_or_else(|| Refused::damaged("a directory page", "adds a table without its declaration"))?;
                self.tables.push(TableDir::new(spec));
            }
            let table = self.tables.get_mut(at).ok_or_else(|| Refused::damaged("a directory page", "names a table it never declared"))?;
            table.keys = table.keys.max(delta.keys);
            table.key_blocks.extend(delta.key_blocks.iter().copied());
            table.standings.extend(&delta.standings);
            for (column, entry) in &delta.epochs {
                let held = table.columns.get_mut(*column as usize).ok_or_else(|| Refused::damaged("a directory page", "names a column out of range"))?;
                held.recent.push(entry.clone());
            }
            for continued in &delta.continued {
                let held = table.columns.get_mut(continued.column as usize).ok_or_else(|| Refused::damaged("a directory page", "names a column out of range"))?;
                let entry = held
                    .recent
                    .iter_mut()
                    .rev()
                    .find(|entry| entry.first == continued.first && !entry.closed)
                    .ok_or_else(|| Refused::damaged("a directory page", format!("continues an epoch of hour {} that is not open", continued.first)))?;
                entry.continue_with(continued.part, continued.through, continued.closed);
            }
            for &(column, year, extent) in &delta.years {
                let held = table.columns.get_mut(column as usize).ok_or_else(|| Refused::damaged("a directory page", "names a column out of range"))?;
                if held.years.len() <= year as usize {
                    held.years.resize(year as usize + 1, None);
                }
                held.years[year as usize] = Some(extent);
                let first = self.start.first;
                held.recent.retain(|entry| year_of(first, entry.first) != year);
            }
            table.log_blocks.extend(delta.log_blocks.iter().copied());
            table.amendments.extend(delta.amendments.iter().copied());
        }
        self.extend_open(self.through);
        Ok(())
    }

    pub(crate) fn extend_open(&mut self, through: Hour) {
        for table in &mut self.tables {
            for column in &mut table.columns {
                if let Some(entry) = column.recent.last_mut()
                    && !entry.closed
                {
                    entry.last = entry.last.max(through);
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableDelta {
    pub table: u32,
    pub spec: Option<TableSpec>,
    pub keys: u32,
    pub key_blocks: Vec<KeyBlockEntry>,
    pub standings: Vec<(Hour, Standing)>,
    pub epochs: Vec<(u32, EpochEntry)>,
    pub continued: Vec<Continued>,
    pub years: Vec<(u32, u32, Extent)>,
    pub log_blocks: Vec<LogBlockEntry>,
    pub amendments: Vec<AmendEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectoryPage {
    pub previous: Option<Extent>,
    pub through: Hour,
    pub finished: bool,
    pub lexicon: Option<Extent>,
    pub tables: Vec<TableDelta>,
}

impl DirectoryPage {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        write_optional(&mut out, self.previous.as_ref());
        out.zigzag(i64::from(self.through));
        out.u8(u8::from(self.finished));
        write_optional(&mut out, self.lexicon.as_ref());
        out.varint(self.tables.len() as u64);
        for delta in &self.tables {
            out.varint(u64::from(delta.table));
            match &delta.spec {
                None => out.u8(0),
                Some(spec) => {
                    out.u8(1);
                    spec.write(&mut out);
                }
            }
            out.varint(u64::from(delta.keys));
            out.varint(delta.key_blocks.len() as u64);
            for block in &delta.key_blocks {
                write_key_block(&mut out, block);
            }
            let mut standings = Standings::default();
            standings.extend(&delta.standings);
            standings.write(&mut out);
            out.varint(delta.epochs.len() as u64);
            for (column, entry) in &delta.epochs {
                out.varint(u64::from(*column));
                entry.write(&mut out);
            }
            out.varint(delta.continued.len() as u64);
            for continued in &delta.continued {
                out.varint(u64::from(continued.column));
                out.zigzag(i64::from(continued.first));
                out.zigzag(i64::from(continued.through));
                out.u8(u8::from(continued.closed));
                match &continued.part {
                    None => out.u8(0),
                    Some(part) => {
                        out.u8(1);
                        write_part(&mut out, continued.first, part);
                    }
                }
            }
            out.varint(delta.years.len() as u64);
            for (column, year, extent) in &delta.years {
                out.varint(u64::from(*column));
                out.varint(u64::from(*year));
                extent.write(&mut out);
            }
            out.varint(delta.log_blocks.len() as u64);
            for block in &delta.log_blocks {
                write_log_block(&mut out, block);
            }
            out.varint(delta.amendments.len() as u64);
            for amend in &delta.amendments {
                write_amend(&mut out, amend);
            }
        }
        section(SectionKind::DirectoryPage, &out.bytes)
    }

    pub fn decode(raw: &[u8]) -> Result<DirectoryPage, Refused> {
        let mut bytes = open_section(SectionKind::DirectoryPage, raw)?;
        let previous = read_optional(&mut bytes)?;
        let through = bytes.hour()?;
        let finished = bytes.u8()? != 0;
        let lexicon = read_optional(&mut bytes)?;
        let count = bytes.count()?;
        let mut tables = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            let table = bytes.varint_u32()?;
            let spec = match bytes.u8()? {
                0 => None,
                _ => Some(TableSpec::read(&mut bytes)?),
            };
            let keys = bytes.varint_u32()?;
            let blocks = bytes.count()?;
            let mut key_blocks = Vec::with_capacity(blocks.min(bytes.remaining()));
            for _ in 0..blocks {
                key_blocks.push(read_key_block(&mut bytes)?);
            }
            let standings = Standings::read(&mut bytes)?.runs().to_vec();
            let count = bytes.count()?;
            let mut epochs = Vec::with_capacity(count.min(bytes.remaining()));
            for _ in 0..count {
                let column = bytes.varint_u32()?;
                epochs.push((column, EpochEntry::read(&mut bytes)?));
            }
            let count = bytes.count()?;
            let mut continued = Vec::with_capacity(count.min(bytes.remaining()));
            for _ in 0..count {
                let column = bytes.varint_u32()?;
                let first = bytes.hour()?;
                let through = bytes.hour()?;
                let closed = bytes.u8()? != 0;
                let part = match bytes.u8()? {
                    0 => None,
                    _ => Some(read_part(&mut bytes, first)?),
                };
                continued.push(Continued { column, first, part, through, closed });
            }
            let count = bytes.count()?;
            let mut years = Vec::with_capacity(count.min(bytes.remaining()));
            for _ in 0..count {
                let column = bytes.varint_u32()?;
                let year = bytes.varint_u32()?;
                years.push((column, year, Extent::read(&mut bytes)?));
            }
            let count = bytes.count()?;
            let mut log_blocks = Vec::with_capacity(count.min(bytes.remaining()));
            for _ in 0..count {
                log_blocks.push(read_log_block(&mut bytes)?);
            }
            let count = bytes.count()?;
            let mut amendments = Vec::with_capacity(count.min(bytes.remaining()));
            for _ in 0..count {
                amendments.push(read_amend(&mut bytes)?);
            }
            tables.push(TableDelta { table, spec, keys, key_blocks, standings, epochs, continued, years, log_blocks, amendments });
        }
        bytes.finish("a directory page")?;
        Ok(DirectoryPage { previous, through, finished, lexicon, tables })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct YearPage {
    pub epochs: Vec<EpochEntry>,
}

impl YearPage {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        write_epochs(&mut out, &self.epochs);
        section(SectionKind::YearPage, &out.bytes)
    }

    pub fn decode(raw: &[u8]) -> Result<YearPage, Refused> {
        let mut bytes = open_section(SectionKind::YearPage, raw)?;
        let epochs = read_epochs(&mut bytes)?;
        bytes.finish("a year page")?;
        Ok(YearPage { epochs })
    }

    pub fn holding(&self, hour: Hour) -> Option<&EpochEntry> {
        let after = self.epochs.partition_point(|entry| entry.first <= hour);
        after.checked_sub(1).map(|at| &self.epochs[at]).filter(|entry| hour <= entry.last)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RunRef {
    pub run: RunId,
    pub first: Hour,
    pub through: Hour,
    pub directory: Option<Extent>,
    pub page: Option<Extent>,
}

impl RunRef {
    fn write(&self, out: &mut Out) {
        out.varint(u64::from(self.run.0));
        out.zigzag(i64::from(self.first));
        out.zigzag(i64::from(self.through));
        write_optional(out, self.directory.as_ref());
        write_optional(out, self.page.as_ref());
    }

    fn read(bytes: &mut Bytes<'_>) -> Result<RunRef, Refused> {
        Ok(RunRef {
            run: RunId(bytes.varint_u32()?),
            first: bytes.hour()?,
            through: bytes.hour()?,
            directory: read_optional(bytes)?,
            page: read_optional(bytes)?,
        })
    }
}

pub fn encode_run_list(runs: &[RunRef]) -> Vec<u8> {
    let mut out = Out::new();
    out.varint(runs.len() as u64);
    for run in runs {
        run.write(&mut out);
    }
    section(SectionKind::RunList, &out.bytes)
}

pub fn decode_run_list(raw: &[u8]) -> Result<Vec<RunRef>, Refused> {
    let mut bytes = open_section(SectionKind::RunList, raw)?;
    let count = bytes.count()?;
    let mut runs = Vec::with_capacity(count.min(bytes.remaining()));
    for _ in 0..count {
        runs.push(RunRef::read(&mut bytes)?);
    }
    bytes.finish("a run list")?;
    Ok(runs)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FactRef {
    pub name: String,
    pub format: u32,
    pub extent: Extent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Root {
    pub revision: u64,
    pub facts: Vec<FactRef>,
    pub forms: Vec<FormDecl>,
    pub finished: Option<Extent>,
    pub open: Vec<RunRef>,
    pub named: Vec<(String, Extent)>,
}

impl Root {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        out.varint(self.revision);
        out.varint(self.facts.len() as u64);
        for fact in &self.facts {
            out.blob(fact.name.as_bytes());
            out.varint(u64::from(fact.format));
            fact.extent.write(&mut out);
        }
        out.varint(self.forms.len() as u64);
        for form in &self.forms {
            form.write(&mut out);
        }
        write_optional(&mut out, self.finished.as_ref());
        out.varint(self.open.len() as u64);
        for run in &self.open {
            run.write(&mut out);
        }
        out.varint(self.named.len() as u64);
        for (name, extent) in &self.named {
            out.blob(name.as_bytes());
            extent.write(&mut out);
        }
        write_extensions(&mut out, &[]);
        section(SectionKind::Root, &out.bytes)
    }

    pub fn decode(raw: &[u8]) -> Result<Root, Refused> {
        let mut bytes = open_section(SectionKind::Root, raw)?;
        let revision = bytes.varint()?;
        let count = bytes.count()?;
        let mut facts = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            let name = String::from_utf8(bytes.blob()?.to_vec()).map_err(|_| Refused::damaged("the root", "names a fact pack in text that is not UTF-8"))?;
            facts.push(FactRef { name, format: bytes.varint_u32()?, extent: Extent::read(&mut bytes)? });
        }
        let count = bytes.count()?;
        let mut forms = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            forms.push(FormDecl::read(&mut bytes)?);
        }
        let finished = read_optional(&mut bytes)?;
        let count = bytes.count()?;
        let mut open = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            open.push(RunRef::read(&mut bytes)?);
        }
        let count = bytes.count()?;
        let mut named = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            let name = String::from_utf8(bytes.blob()?.to_vec()).map_err(|_| Refused::damaged("the root", "names a section in text that is not UTF-8"))?;
            named.push((name, Extent::read(&mut bytes)?));
        }
        skip_extensions(&mut bytes)?;
        bytes.finish("the root")?;
        Ok(Root { revision, facts, forms, finished, open, named })
    }
}

pub(crate) fn write_extensions(out: &mut Out, entries: &[(u8, &[u8])]) {
    out.varint(entries.len() as u64);
    for &(tag, body) in entries {
        out.u8(tag);
        out.blob(body);
    }
}

pub(crate) fn skip_extensions(bytes: &mut Bytes<'_>) -> Result<(), Refused> {
    let count = bytes.count()?;
    for _ in 0..count {
        let _tag = bytes.u8()?;
        let _body = bytes.blob()?;
    }
    Ok(())
}

fn write_optional(out: &mut Out, extent: Option<&Extent>) {
    match extent {
        None => out.u8(0),
        Some(extent) => {
            out.u8(1);
            extent.write(out);
        }
    }
}

fn read_optional(bytes: &mut Bytes<'_>) -> Result<Option<Extent>, Refused> {
    Ok(match bytes.u8()? {
        0 => None,
        _ => Some(Extent::read(bytes)?),
    })
}

fn write_epochs(out: &mut Out, epochs: &[EpochEntry]) {
    out.varint(epochs.len() as u64);
    for entry in epochs {
        entry.write(out);
    }
}

fn read_epochs(bytes: &mut Bytes<'_>) -> Result<Vec<EpochEntry>, Refused> {
    let count = bytes.count()?;
    let mut epochs = Vec::with_capacity(count.min(bytes.remaining()));
    for _ in 0..count {
        epochs.push(EpochEntry::read(bytes)?);
    }
    Ok(epochs)
}

fn write_key_block(out: &mut Out, block: &KeyBlockEntry) {
    out.varint(u64::from(block.first));
    out.varint(u64::from(block.count));
    block.extent.write(out);
    out.varint(block.slot.map_or(0, |s| u64::from(s) + 1));
}

fn read_key_block(bytes: &mut Bytes<'_>) -> Result<KeyBlockEntry, Refused> {
    let first = bytes.varint_u32()?;
    let count = bytes.varint_u32()?;
    let extent = Extent::read(bytes)?;
    let slot = match bytes.varint_u32()? {
        0 => None,
        n => Some(u16::try_from(n - 1).map_err(|_| Refused::damaged("a key block", "names a pack slot out of range"))?),
    };
    Ok(KeyBlockEntry { first, count, extent, slot })
}

fn write_log_block(out: &mut Out, block: &LogBlockEntry) {
    out.varint(block.first_row);
    out.varint(u64::from(block.rows));
    out.zigzag(i64::from(block.first));
    out.zigzag(i64::from(block.last));
    block.extent.write(out);
    out.varint(block.slot.map_or(0, |s| u64::from(s) + 1));
}

fn read_log_block(bytes: &mut Bytes<'_>) -> Result<LogBlockEntry, Refused> {
    let first_row = bytes.varint()?;
    let rows = bytes.varint_u32()?;
    let first = bytes.hour()?;
    let last = bytes.hour()?;
    let extent = Extent::read(bytes)?;
    let slot = match bytes.varint_u32()? {
        0 => None,
        n => Some(u16::try_from(n - 1).map_err(|_| Refused::damaged("a log block", "names a pack slot out of range"))?),
    };
    Ok(LogBlockEntry { first_row, rows, first, last, extent, slot })
}

fn write_amend(out: &mut Out, amend: &AmendEntry) {
    out.zigzag(i64::from(amend.first));
    out.zigzag(i64::from(amend.last));
    out.varint(amend.low);
    out.varint(amend.high);
    out.varint(u64::from(amend.count));
    amend.extent.write(out);
}

fn read_amend(bytes: &mut Bytes<'_>) -> Result<AmendEntry, Refused> {
    Ok(AmendEntry {
        first: bytes.hour()?,
        last: bytes.hour()?,
        low: bytes.varint()?,
        high: bytes.varint()?,
        count: bytes.varint_u32()?,
        extent: Extent::read(bytes)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::Codec;

    fn part(after: Hour) -> EpochPart {
        EpochPart {
            after,
            through: after + 10,
            changes: 1,
            extent: Extent { offset: u64::try_from(after).unwrap_or(0), stored: 8, raw: 16, codec: Codec::Packed, check: 0 },
            slot: None,
        }
    }

    #[test]
    fn epoch_parts_handles_empty_single_and_many_entries() {
        let mut parts = EpochParts::empty();
        assert!(parts.is_empty());
        assert_eq!(parts.len(), 0);

        parts.push(part(1));
        assert!(matches!(parts, EpochParts::One(_)));
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].after, 1);

        parts.push(part(2));
        parts.push(part(3));
        assert!(matches!(parts, EpochParts::Many(_)));
        assert_eq!(parts.len(), 3);

        let tail = parts.split_off(1);
        assert!(matches!(parts, EpochParts::One(_)));
        assert_eq!(parts.len(), 1);
        assert_eq!(tail.len(), 2);
        assert_eq!(tail[0].after, 2);
        assert_eq!(tail[1].after, 3);

        let moved = parts.split_off(0);
        assert!(parts.is_empty());
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].after, 1);
    }
}
