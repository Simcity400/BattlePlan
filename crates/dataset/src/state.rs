use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Debug;
use std::hash::{BuildHasher, Hasher};
use std::sync::{Arc, OnceLock, mpsc};

#[derive(Clone, Default)]
pub(crate) struct FastHash;

pub(crate) struct FastHasher(u64);

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let v = u64::from_ne_bytes(chunk.try_into().unwrap());
            h = (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        for &b in chunks.remainder() {
            h = (h.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }
}

impl BuildHasher for FastHash {
    type Hasher = FastHasher;

    #[inline]
    fn build_hasher(&self) -> FastHasher {
        FastHasher(0)
    }
}

#[inline]
pub fn chain_row_id(key: &str) -> u128 {
    let hash = *blake3::hash(key.as_bytes()).as_bytes();
    u128::from_le_bytes(hash[..16].try_into().expect("sixteen bytes")) << 32
}

#[inline]
fn key_hash(key: &str) -> u64 {
    let mut hasher = FastHash.build_hasher();
    hasher.write(key.as_bytes());
    let mut h = hasher.finish();
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^ (h >> 33)
}

#[derive(Default)]
struct KeyBloom {
    words: Vec<u64>,
    inserted: usize,
}

impl KeyBloom {
    #[inline]
    fn mask(h: u64) -> u64 {
        (1u64 << (h & 63))
            | (1u64 << ((h >> 6) & 63))
            | (1u64 << ((h >> 12) & 63))
            | (1u64 << ((h >> 18) & 63))
    }

    #[inline]
    fn contains(&self, h: u64) -> bool {
        let len = self.words.len();
        if len == 0 {
            return false;
        }
        let idx = ((h >> 24) as usize) & (len - 1);
        let m = Self::mask(h);
        (self.words[idx] & m) == m
    }

    #[inline]
    fn insert(&mut self, h: u64) {
        let len = self.words.len();
        if len == 0 {
            self.words = vec![0u64; 8];
        }
        let mask_len = self.words.len() - 1;
        let idx = ((h >> 24) as usize) & mask_len;
        self.words[idx] |= Self::mask(h);
        self.inserted += 1;
    }

    #[inline]
    fn needs_rebuild(&self, live_len: usize) -> bool {
        let cap_keys = self.words.len() * 4;
        self.inserted > cap_keys || (cap_keys >= 256 && live_len * 4 < cap_keys)
    }

    fn clear_for(&mut self, live_len: usize) {
        self.inserted = 0;
        if live_len == 0 {
            self.words = Vec::new();
            return;
        }
        let want_words = live_len.div_ceil(4).next_power_of_two().max(8);
        if self.words.len() == want_words {
            self.words.fill(0);
        } else {
            self.words = vec![0u64; want_words];
        }
    }

    fn rebuild_compact(&mut self, store: &CompactStore) {
        self.clear_for(store.len());
        store.for_each_key(|k| self.insert(key_hash(k)));
    }

    fn rebuild_rows(&mut self, rows: &[Row]) {
        self.clear_for(rows.len());
        for r in rows {
            self.insert(key_hash(r.key.as_str()));
        }
    }
}

fn retire_state(state: Arc<State>) {
    if state.table.len() < 4096 || Arc::strong_count(&state) > 1 {
        drop(state);
        return;
    }
    static TX: OnceLock<mpsc::Sender<Arc<State>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Arc<State>>();
        let _ = std::thread::Builder::new().name("dataset-retire".into()).spawn(move || {
            for s in rx {
                drop(s);
            }
        });
        tx
    });
    let _ = tx.send(state);
}

use widget_data::model::{Cell, Codec, CodecError, Column, Model as _, Paint, Reader, Row, RowKey, Table, TableDelta, Writer};
use widget_data::missing::Missing;
use widget_data::{Fixed, Format, NumberFormat, Reason, Value};

use crate::{ColumnSpec, Descriptor};

use crate::compact::{CompactStore, ShownView, compare_compact_rows};
use crate::handover::{self, StateKey};
use crate::rows::Population;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub table: Table,
    pub missing: Option<Missing>,
    pub population: Population,
}

impl State {
    pub fn new(table: Table) -> Self {
        Self { table, missing: None, population: Population::default() }
    }

    pub fn refused(columns: &Table, reason: impl Into<Missing>) -> Self {
        Self { table: Table::new(columns.columns().to_vec()), missing: Some(reason.into()), population: Population::default() }
    }

    pub fn with_missing(table: Table, reason: impl Into<Missing>) -> Self {
        Self { table, missing: Some(reason.into()), population: Population::default() }
    }

    pub fn memory_bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(self.table.memory_bytes())
            .saturating_add(self.missing.as_ref().map_or(0, Missing::memory_bytes))
            .saturating_add(self.population.memory_bytes())
    }
}

const MISSING: u8 = 1;
const POPULATION: u8 = 4;
const RESET: u8 = 2;

type Seen<'a> = HashMap<&'a Cell, usize, FastHash>;

fn put_cell<'a>(w: &mut Writer, seen: &mut Seen<'a>, cell: &'a Cell) {
    match cell {
        Cell::Value(Value::Zero) => w.u64(0),
        Cell::Value(Value::Known(n)) if n.get().scale() == 0 && i64::try_from(n.get().units()).is_ok() => {
            let units = i64::try_from(n.get().units()).unwrap_or(0);
            w.uv((u128::from(zigzag(units)) << 2) | 1);
        }
        other => match seen.get(other) {
            Some(&at) => w.uv((u128::try_from(at + 1).unwrap_or(u128::MAX) << 2) | 2),
            None => {
                w.u64(2);
                other.encode(w);
                let next = seen.len();
                seen.insert(other, next);
            }
        },
    }
}

fn integer(cell: &Cell) -> Option<i64> {
    match cell {
        Cell::Value(Value::Zero) => Some(0),
        Cell::Value(Value::Known(n)) if n.get().scale() == 0 => i64::try_from(n.get().units()).ok(),
        _ => None,
    }
}

fn zigzag(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

fn unzigzag(z: u64) -> i64 {
    ((z >> 1) as i64) ^ -((z & 1) as i64)
}

fn put_change<'a>(w: &mut Writer, seen: &mut Seen<'a>, old: &Cell, new: &'a Cell) {
    match (integer(old), integer(new)) {
        (Some(a), Some(b)) if b.checked_sub(a).is_some() => w.uv((u128::from(zigzag(b - a)) << 2) | 3),
        _ => put_cell(w, seen, new),
    }
}

fn take_change(r: &mut Reader<'_>, known: &mut Vec<Cell>, old: &Cell) -> Result<Cell, CodecError> {
    let v = r.uv()?;
    if v & 3 != 3 {
        return cell_from(v, r, known);
    }
    let step = unzigzag(u64::try_from(v >> 2).map_err(|_| CodecError::BadNumber)?);
    let base = integer(old).ok_or(CodecError::BadNumber)?;
    Ok(Cell::Value(Value::known(Fixed::from(base.checked_add(step).ok_or(CodecError::BadNumber)?))))
}

fn take_cell(r: &mut Reader<'_>, known: &mut Vec<Cell>) -> Result<Cell, CodecError> {
    let v = r.uv()?;
    cell_from(v, r, known)
}

fn cell_from(v: u128, r: &mut Reader<'_>, known: &mut Vec<Cell>) -> Result<Cell, CodecError> {
    match v {
        0 => Ok(Cell::Value(Value::Zero)),
        2 => {
            let cell = Cell::decode(r)?;
            known.push(cell.clone());
            Ok(cell)
        }
        v if v & 3 == 2 => usize::try_from((v >> 2) - 1).ok().and_then(|at| known.get(at)).cloned().ok_or(CodecError::BadNumber),
        v if v & 3 == 1 => {
            let units = unzigzag(u64::try_from(v >> 2).map_err(|_| CodecError::BadNumber)?);
            Ok(Cell::Value(Value::known(Fixed::integer(i128::from(units)))))
        }
        _ => Err(CodecError::BadNumber),
    }
}

fn put_row<'a>(w: &mut Writer, seen: &mut Seen<'a>, key: &RowKey, cells: &'a [Cell]) {
    w.str(key.as_str());
    for cell in cells {
        put_cell(w, seen, cell);
    }
}

fn take_row(r: &mut Reader<'_>, known: &mut Vec<Cell>, width: usize) -> Result<Row, CodecError> {
    let key = RowKey::new(r.str()?);
    let cells: Vec<Cell> = (0..width).map(|_| take_cell(r, known)).collect::<Result<_, _>>()?;
    Ok(Row::new(key, cells))
}

const WORDED: u8 = 1;
const SPEC_UNIT: u8 = 2;

fn put_column(w: &mut Writer, spec: Option<&ColumnSpec>, column: &Column) {
    let worded = spec.and_then(|spec| spec.worded(&column.key)).is_some_and(|label| *label == *column.label);
    let unit = match (&column.format, spec.and_then(|spec| spec.unit)) {
        (Format::Number(number), Some(unit)) if number.unit.as_deref() == Some(unit) => Some(Format::Number(NumberFormat { unit: None, ..number.clone() })),
        _ => None,
    };
    w.str(&column.key);
    w.u8(if worded { WORDED } else { 0 } | if unit.is_some() { SPEC_UNIT } else { 0 });
    if !worded {
        w.str(&column.label);
    }
    unit.as_ref().unwrap_or(&column.format).encode(w);
    w.opt(&column.paint, |w, paint| paint.encode(w));
}

fn take_column(r: &mut Reader<'_>, specs: &[ColumnSpec]) -> Result<Column, CodecError> {
    let key = r.str()?;
    let flags = r.u8()?;
    if flags & !(WORDED | SPEC_UNIT) != 0 {
        return Err(CodecError::BadTag(flags));
    }
    let spec = specs.iter().find(|spec| spec.matches(&key));
    let label = if flags & WORDED != 0 { spec.and_then(|spec| spec.worded(&key)).map_or_else(|| Arc::clone(&key), Arc::from) } else { r.str()? };
    let format = match (Format::decode(r)?, flags & SPEC_UNIT != 0) {
        (Format::Number(number), true) => Format::Number(NumberFormat { unit: spec.and_then(|spec| spec.unit).map(Arc::from), ..number }),
        (_, true) => return Err(CodecError::BadNumber),
        (format, false) => format,
    };
    let paint = r.opt(Paint::decode)?;
    Ok(Column { key, label, format, paint })
}

fn put_full(w: &mut Writer, specs: &[ColumnSpec], state: &State) {
    let mut seen: Seen<'_> = HashMap::with_capacity_and_hasher(state.table.len().min(4096), FastHash);
    w.list(state.table.columns(), |w, c| put_column(w, specs.iter().find(|spec| spec.matches(&c.key)), c));
    w.usize(state.table.len());
    for row in state.table.rows() {
        put_row(w, &mut seen, &row.key, &row.cells);
    }
    put_missing(w, state.missing.as_ref());
    put_population(w, &state.population);
}

pub fn put_missing(w: &mut Writer, missing: Option<&Missing>) {
    match missing {
        None => w.u8(0),
        Some(m) if !m.in_part() && m.why().end() == widget_data::body::End::Open => {
            w.u8(1);
            w.str(m);
        }
        Some(m) => {
            w.u8(2);
            m.encode(w);
        }
    }
}

pub fn take_missing(r: &mut Reader<'_>) -> Result<Option<Missing>, CodecError> {
    match r.u8()? {
        0 => Ok(None),
        1 => Ok(Some(Missing::whole(r.str()?))),
        2 => Missing::decode(r).map(Some),
        tag => Err(CodecError::BadTag(tag)),
    }
}

fn put_population(w: &mut Writer, population: &Population) {
    w.opt(&population.refused, |w, why| w.str(why.as_str()));
    w.u64(u64::from(population.unplaced));
    w.opt(&population.breakdown, |w, why| w.str(why.as_str()));
}

fn take_population(r: &mut Reader<'_>) -> Result<Population, CodecError> {
    let why = |r: &mut Reader<'_>| r.str().and_then(|text| Reason::new(text).map_err(|_| CodecError::BadNumber));
    let refused = r.opt(why)?;
    let unplaced = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    Ok(Population { refused, unplaced, breakdown: r.opt(why)? })
}

fn take_full(r: &mut Reader<'_>, specs: &[ColumnSpec]) -> Result<State, CodecError> {
    let columns = r.list(|r| take_column(r, specs))?;
    let width = columns.len();
    let mut table = Table::new(columns);
    let mut known = Vec::new();
    for _ in 0..r.usize()? {
        let row = take_row(r, &mut known, width)?;
        table.push(row.key, row.cells).map_err(|_| CodecError::BadNumber)?;
    }
    let missing = take_missing(r)?;
    Ok(State { table, missing, population: take_population(r)? })
}

struct Delta<'a> {
    missing: Option<Option<&'a Missing>>,
    population: Option<&'a Population>,
    removed: Vec<usize>,
    inserted: Vec<(usize, &'a RowKey, &'a [Cell])>,
    cells: Vec<(usize, usize, &'a Cell, &'a Cell)>,
}

impl Delta<'_> {
    fn is_empty(&self) -> bool {
        self.missing.is_none() && self.population.is_none() && self.removed.is_empty() && self.inserted.is_empty() && self.cells.is_empty()
    }

    fn encode(&self, w: &mut Writer) {
        let mut seen: Seen<'_> = HashMap::with_capacity_and_hasher((self.cells.len() + self.inserted.len() * 4).min(4096), FastHash);
        w.u8(if self.missing.is_some() { MISSING } else { 0 } | if self.population.is_some() { POPULATION } else { 0 });
        if let Some(missing) = self.missing {
            put_missing(w, missing);
        }
        if let Some(population) = self.population {
            put_population(w, population);
        }
        w.usize(self.removed.len());
        let mut last = 0;
        for &at in &self.removed {
            w.usize(at - last);
            last = at;
        }
        w.usize(self.inserted.len());
        let mut last = 0;
        for &(at, key, cells) in &self.inserted {
            w.usize(at - last);
            last = at;
            put_row(w, &mut seen, key, cells);
        }
        w.usize(self.cells.len());
        let mut last = 0;
        for &(row, column, old, new) in &self.cells {
            w.usize(row - last);
            last = row;
            w.usize(column);
            put_change(w, &mut seen, old, new);
        }
    }
}

fn next_cells<'a>(old: &'a [Cell], new: &'a [Cell]) -> impl Iterator<Item = (usize, (&'a Cell, &'a Cell))> {
    old.iter().zip(new).enumerate().filter(|(_, (a, b))| a != b)
}

fn diff<'a>(base: &'a State, next: &'a State) -> Option<Delta<'a>> {
    if base.table.columns() != next.table.columns() {
        return None;
    }
    let removed: Vec<usize> = base.table.rows().iter().enumerate().filter(|(_, r)| next.table.position(&r.key).is_none()).map(|(i, _)| i).collect();
    let mut inserted = Vec::new();
    let mut cells = Vec::new();
    let mut kept = None;
    for (at, row) in next.table.rows().iter().enumerate() {
        match base.table.position(&row.key) {
            Some(was) => {
                if kept.is_some_and(|before| was < before) {
                    return None;
                }
                kept = Some(was);
                for (column, (a, b)) in next_cells(&base.table.rows()[was].cells, &row.cells) {
                    cells.push((at, column, a, b));
                }
            }
            None => inserted.push((at, &row.key, row.cells.as_slice())),
        }
    }
    let missing = (base.missing != next.missing).then_some(next.missing.as_ref());
    let population = (base.population != next.population).then_some(&next.population);
    Some(Delta { missing, population, removed, inserted, cells })
}

fn apply(state: &mut State, specs: &[ColumnSpec], bytes: &[u8]) -> Result<(), CodecError> {
    let mut r = Reader::new(bytes);
    let flags = r.u8()?;
    if flags & RESET != 0 {
        let full = take_full(&mut r, specs)?;
        if !r.is_done() {
            return Err(CodecError::BadNumber);
        }
        *state = full;
        return Ok(());
    }
    let missing = if flags & MISSING != 0 { Some(take_missing(&mut r)?) } else { None };
    let population = if flags & POPULATION != 0 { Some(take_population(&mut r)?) } else { None };
    let width = state.table.columns().len();
    let mut removed = Vec::new();
    let mut at = 0usize;
    for _ in 0..r.usize()? {
        at = at.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
        removed.push(state.table.rows().get(at).ok_or(CodecError::BadNumber)?.key.clone());
    }
    let mut known = Vec::new();
    let mut inserted = Vec::new();
    let mut at = 0usize;
    for _ in 0..r.usize()? {
        at = at.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
        inserted.push((at, take_row(&mut r, &mut known, width)?));
    }
    let len = state.table.len().checked_sub(removed.len()).ok_or(CodecError::BadNumber)? + inserted.len();
    if inserted.last().is_some_and(|&(at, _)| at >= len) {
        return Err(CodecError::BadNumber);
    }
    if removed.is_empty() && inserted.is_empty() {
        let count = r.usize()?;
        let mut cells = Vec::with_capacity(count);
        let mut row = 0usize;
        for _ in 0..count {
            row = row.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
            let column = r.usize()?;
            if row >= state.table.len() || column >= width {
                return Err(CodecError::BadNumber);
            }
            let new = take_change(&mut r, &mut known, state.table.cell(row, column))?;
            cells.push((row, column, new));
        }
        if !r.is_done() {
            return Err(CodecError::BadNumber);
        }
        for (row, column, cell) in cells {
            state.table.set(row, column, cell);
        }
        settle(state, missing, population);
        return Ok(());
    }
    let order: Option<Vec<RowKey>> = (!removed.is_empty() || !inserted.is_empty()).then(|| {
        let gone: std::collections::HashSet<&RowKey> = removed.iter().collect();
        let mut kept = state.table.rows().iter().map(|row| &row.key).filter(|k| !gone.contains(k));
        let mut added = inserted.iter().peekable();
        (0..len).filter_map(|at| if added.peek().is_some_and(|(to, _)| *to == at) { added.next().map(|(_, row)| row.key.clone()) } else { kept.next().cloned() }).collect()
    });
    let count = r.usize()?;
    let mut cells = Vec::with_capacity(count);
    let mut row = 0usize;
    for _ in 0..count {
        row = row.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
        let column = u32::try_from(r.usize()?).map_err(|_| CodecError::BadNumber)?;
        let key = match &order {
            Some(order) => order.get(row).cloned(),
            None => state.table.rows().get(row).map(|r| r.key.clone()),
        }
        .ok_or(CodecError::BadNumber)?;
        let old = state.table.position(&key).map_or(&Cell::Empty, |at| state.table.cell(at, column as usize));
        let new = take_change(&mut r, &mut known, old)?;
        cells.push((key, column, new));
    }
    if !r.is_done() {
        return Err(CodecError::BadNumber);
    }
    let moves = inserted.iter().map(|(at, row)| (row.key.clone(), u32::try_from(*at).unwrap_or(u32::MAX))).collect();
    let inserted = inserted.into_iter().map(|(_, row)| row).collect();
    state.table.change(&TableDelta { reset: None, removed, inserted, cells, moves }).map_err(|_| CodecError::BadNumber)?;
    settle(state, missing, population);
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changed {
    pub reset: bool,
    pub missing: bool,
    pub population: bool,
    pub removed: Vec<usize>,
    pub removed_row_ids: Vec<u128>,
    pub inserted: Vec<usize>,
    pub cells: Vec<(usize, usize)>,
}

pub fn changed(bytes: &[u8], width: usize) -> Result<Changed, CodecError> {
    let mut r = Reader::new(bytes);
    let flags = r.u8()?;
    if flags & RESET != 0 {
        return Ok(Changed { reset: true, ..Changed::default() });
    }
    let mut out = Changed { missing: flags & MISSING != 0, population: flags & POPULATION != 0, ..Changed::default() };
    if out.missing {
        take_missing(&mut r)?;
    }
    if out.population {
        take_population(&mut r)?;
    }
    let mut at = 0usize;
    for _ in 0..r.usize()? {
        at = at.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
        out.removed.push(at);
    }
    let mut known = Vec::new();
    let mut at = 0usize;
    for _ in 0..r.usize()? {
        at = at.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
        take_row(&mut r, &mut known, width)?;
        out.inserted.push(at);
    }
    let mut row = 0usize;
    for _ in 0..r.usize()? {
        row = row.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
        let column = r.usize()?;
        let v = r.uv()?;
        if v & 3 != 3 {
            cell_from(v, &mut r, &mut known)?;
        }
        out.cells.push((row, column));
    }
    if !r.is_done() {
        return Err(CodecError::BadNumber);
    }
    Ok(out)
}

fn settle(state: &mut State, missing: Option<Option<Missing>>, population: Option<Population>) {
    if let Some(missing) = missing {
        state.missing = missing;
    }
    if let Some(population) = population {
        state.population = population;
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StateCodec {
    columns: &'static [ColumnSpec],
}

impl StateCodec {
    pub fn of(descriptor: &'static Descriptor) -> Self {
        Self { columns: descriptor.columns }
    }

    pub fn settled<'a>(&self, state: &State, bytes: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        if bytes.first().is_none_or(|flags| flags & RESET == 0) {
            return std::borrow::Cow::Borrowed(bytes);
        }
        let mut w = Writer::default();
        w.u8(RESET);
        put_full(&mut w, self.columns, state);
        std::borrow::Cow::Owned(w.bytes)
    }
}

fn codec_error(_: CodecError) -> timeline::CodecError {
    timeline::CodecError("dataset state does not decode")
}

impl timeline::Codec for StateCodec {
    type State = Arc<State>;

    fn encode_full(&mut self, state: &Arc<State>, out: &mut Vec<u8>) {
        let mut w = Writer { bytes: std::mem::take(out) };
        put_full(&mut w, self.columns, state);
        *out = w.bytes;
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Arc<State>, timeline::CodecError> {
        let mut r = Reader::new(bytes);
        let state = take_full(&mut r, self.columns).map_err(codec_error)?;
        if r.is_done() { Ok(Arc::new(state)) } else { Err(timeline::CodecError("dataset state has trailing bytes")) }
    }

    fn encode_delta(&mut self, base: &Arc<State>, new: &Arc<State>, out: &mut Vec<u8>) {
        let mut w = Writer { bytes: std::mem::take(out) };
        match diff(base, new) {
            Some(delta) => delta.encode(&mut w),
            None => {
                w.u8(RESET);
                put_full(&mut w, self.columns, new);
            }
        }
        *out = w.bytes;
    }

    fn apply_delta(&mut self, state: &mut Arc<State>, delta: &[u8]) -> Result<(), timeline::CodecError> {
        apply(Arc::make_mut(state), self.columns, delta).map_err(|_| timeline::CodecError("dataset state delta does not apply"))
    }
}

type Image = Option<(RowKey, Vec<Cell>)>;

enum Backing {
    Full(Arc<State>),
    Compact(Box<CompactStore>),
}

impl Backing {
    fn columns(&self) -> &[Column] {
        match self {
            Backing::Full(s) => s.table.columns(),
            Backing::Compact(c) => &c.columns,
        }
    }

    fn missing(&self) -> &Option<Missing> {
        match self {
            Backing::Full(s) => &s.missing,
            Backing::Compact(c) => &c.missing,
        }
    }

    fn population(&self) -> &Population {
        match self {
            Backing::Full(s) => &s.population,
            Backing::Compact(c) => &c.population,
        }
    }

    fn memory_bytes(&self) -> usize {
        match self {
            Backing::Full(s) => s.memory_bytes(),
            Backing::Compact(c) => c.memory_bytes(),
        }
    }

    fn view(&self) -> ShownView<'_> {
        match self {
            Backing::Full(s) => ShownView::full(s),
            Backing::Compact(c) => ShownView::compact(c),
        }
    }
}

pub struct Shown<K> {
    backing: Backing,
    materialized: std::sync::OnceLock<State>,
    cached: std::sync::OnceLock<Arc<State>>,
    ids: Vec<K>,
    row_keys: KeyBloom,
    handles: Handles<K>,
    rows: BTreeMap<K, Image>,
    bulk_sorted: Option<Vec<(K, RowKey, Vec<Cell>)>>,
    cells: Vec<(K, u32, Cell)>,
    missing: Option<Option<Missing>>,
    population: Option<Population>,
    reset: Option<Vec<Column>>,
    day: Day<K>,
    fault: Option<String>,
}

struct Handles<K> {
    enabled: bool,
    of: Vec<u64>,
    next: u64,
    told: Option<Told<K>>,
}

struct Told<K> {
    set: Vec<K>,
    gone: Vec<u64>,
    header: bool,
    mark: u64,
    faulted: bool,
}

impl<K: Ord + Copy> Handles<K> {
    fn new() -> Self {
        Self { enabled: false, of: Vec::new(), next: 1, told: None }
    }

    fn ensure(&mut self, len: usize) {
        if self.enabled {
            return;
        }
        self.enabled = true;
        self.of = (1..=len as u64).collect();
        self.next = len as u64 + 1;
    }

    fn fresh(&mut self, count: usize) -> std::ops::Range<u64> {
        if !self.enabled {
            return 0..0;
        }
        let first = self.next;
        self.next += count as u64;
        if count > 0
            && let Some(told) = &mut self.told
        {
            told.header = true;
        }
        first..self.next
    }

    fn set(&mut self, ids: impl IntoIterator<Item = K>) {
        if let Some(told) = &mut self.told {
            told.set.extend(ids);
        }
    }

    fn gone(&mut self, handle: u64) {
        if let Some(told) = self.told.as_mut().filter(|told| handle < told.mark) {
            told.gone.push(handle);
        }
    }

    fn header(&mut self) {
        if let Some(told) = &mut self.told {
            told.header = true;
        }
    }
}

pub const MISPLACED: &str = "the fold set a cell it could not place";

fn misplaced(fault: &mut Option<String>, why: impl FnOnce() -> String) {
    if fault.is_none() {
        *fault = Some(format!("{MISPLACED}: {}", why()));
    }
}

enum Was {
    Zero,
    Integer(i64),
    Fixed(i64, u8),
    Other(Box<Cell>),
}

impl Was {
    fn of(cell: &Cell) -> Self {
        match cell {
            Cell::Value(Value::Zero) => Was::Zero,
            Cell::Value(Value::Known(n)) if n.get().scale() == 0 => i64::try_from(n.get().units()).map_or_else(|_| Was::Other(Box::new(cell.clone())), Was::Integer),
            Cell::Value(Value::Known(n)) => i64::try_from(n.get().units()).map_or_else(|_| Was::Other(Box::new(cell.clone())), |u| Was::Fixed(u, n.get().scale())),
            other => Was::Other(Box::new(other.clone())),
        }
    }

    fn cell(&self) -> Cell {
        match self {
            Was::Zero => Cell::Value(Value::Zero),
            Was::Integer(n) => Cell::Value(Value::known(Fixed::integer(i128::from(*n)))),
            Was::Fixed(u, s) => Cell::Value(Value::known(Fixed::new(i128::from(*u), *s).expect("kept fixed value is valid"))),
            Was::Other(cell) => (**cell).clone(),
        }
    }

    fn same(&self, cell: &Cell) -> bool {
        match (self, cell) {
            (Was::Zero, Cell::Value(Value::Zero)) => true,
            (Was::Integer(n), Cell::Value(Value::Known(v))) => v.get().scale() == 0 && v.get().units() == i128::from(*n),
            (Was::Fixed(u, s), Cell::Value(Value::Known(v))) => v.get().scale() == *s && v.get().units() == i128::from(*u),
            (Was::Other(was), _) => **was == *cell,
            _ => false,
        }
    }
}

struct Day<K> {
    rows: BTreeMap<K, Image>,
    cells: Vec<(K, u32, Was)>,
    marks: Vec<u64>,
    wide: BTreeSet<(K, u32)>,
    missing: Option<Missing>,
    population: Population,
    start: Option<State>,
    reset_day: bool,
}

const MARKED: u32 = u64::BITS;

impl<K: Ord + Copy> Day<K> {
    fn new() -> Self {
        Self { rows: BTreeMap::new(), cells: Vec::new(), marks: Vec::new(), wide: BTreeSet::new(), missing: None, population: Population::default(), start: None, reset_day: false }
    }

    fn arrive(&mut self, id: K) {
        self.rows.entry(id).or_insert(None);
    }

    fn leave(&mut self, leaving: &[(K, usize)], rows: &[Row]) {
        let leaving: Vec<(K, usize)> = leaving.iter().copied().filter(|(id, _)| !self.rows.contains_key(id)).collect();
        if leaving.is_empty() {
            return;
        }
        let touched = !self.wide.is_empty() || leaving.iter().any(|&(_, at)| self.marks.get(at).copied().unwrap_or(0) != 0);
        if touched {
            self.cells.sort_unstable_by_key(|&(id, column, _)| (id, column));
        }
        let mut next = 0;
        for (id, at) in leaving {
            let mut cells = rows[at].cells.to_vec();
            if touched {
                let skipped = self.cells[next..].iter().take_while(|(other, ..)| *other < id).count();
                let own = self.cells[next + skipped..].iter().take_while(|(other, ..)| *other == id).count();
                crate::fold::visit(skipped + own);
                for (_, column, was) in &self.cells[next + skipped..next + skipped + own] {
                    cells[*column as usize] = was.cell();
                }
                next += skipped + own;
            }
            self.rows.insert(id, Some((rows[at].key.clone(), cells)));
        }
    }

    fn leave_compact(&mut self, leaving: &[(K, usize)], store: &CompactStore) {
        let leaving: Vec<(K, usize)> = leaving.iter().copied().filter(|(id, _)| !self.rows.contains_key(id)).collect();
        if leaving.is_empty() {
            return;
        }
        let touched = !self.wide.is_empty() || leaving.iter().any(|&(_, at)| self.marks.get(at).copied().unwrap_or(0) != 0);
        if touched {
            self.cells.sort_unstable_by_key(|&(id, column, _)| (id, column));
        }
        let mut next = 0;
        let mut cells = Vec::with_capacity(store.width());
        for (id, at) in leaving {
            store.decode_row(at, &mut cells);
            if touched {
                let skipped = self.cells[next..].iter().take_while(|(other, ..)| *other < id).count();
                let own = self.cells[next + skipped..].iter().take_while(|(other, ..)| *other == id).count();
                crate::fold::visit(skipped + own);
                for (_, column, was) in &self.cells[next + skipped..next + skipped + own] {
                    cells[*column as usize] = was.cell();
                }
                next += skipped + own;
            }
            let key = RowKey::new(&*store.row_key_str(at).expect("leaving row key"));
            self.rows.insert(id, Some((key, cells.clone())));
        }
    }

    fn cell(&mut self, at: usize, id: K, column: usize, old: &Cell) {
        if !self.rows.is_empty() && self.rows.contains_key(&id) {
            return;
        }
        let column = u32::try_from(column).unwrap_or(u32::MAX);
        let first = if column < MARKED {
            if at >= self.marks.len() {
                self.marks.resize(at + 1, 0);
            }
            let bit = 1u64 << column;
            let first = self.marks[at] & bit == 0;
            self.marks[at] |= bit;
            first
        } else {
            self.wide.insert((id, column))
        };
        if first {
            self.cells.push((id, column, Was::of(old)));
        }
    }

    fn began(&mut self, rows: usize) {
        self.rows.clear();
        self.cells.clear();
        self.wide.clear();
        self.marks.clear();
        self.marks.resize(rows, 0);
    }
}

enum DeltaOut<'a> {
    None,
    Bytes(&'a mut Writer),
    Summary(&'a mut Changed),
}

#[expect(clippy::too_many_arguments, reason = "an hour's take hands over its row changes, its single cells, the refusal, the population, the day's record, the rows' handles and the output together")]
fn advance<K: Ord + Copy + Debug>(base: &mut Arc<State>, ids: &mut Vec<K>, row_keys: &mut KeyBloom, handles: &mut Handles<K>, changes: BTreeMap<K, Image>, bulk_sorted: Option<Vec<(K, RowKey, Vec<Cell>)>>, singles: &mut Vec<(K, u32, Cell)>, missing: Option<Option<Missing>>, population: Option<Population>, mut day: Option<&mut Day<K>>, fault: &mut Option<String>, out: DeltaOut<'_>) -> bool {
    let rows = base.table.rows();
    let width = base.table.columns().len();
    let mut removed: Vec<usize> = Vec::new();
    let mut inserted: Vec<(K, RowKey, Vec<Cell>)> = Vec::new();
    let mut changed: Vec<(usize, usize, Cell)> = Vec::with_capacity(singles.len());
    singles.sort_by_key(|&(id, column, _)| (id, column));
    #[cfg(test)]
    crate::fold::visit(changes.len() + bulk_sorted.as_ref().map_or(0, Vec::len) + singles.chunk_by(|a, b| a.0 == b.0).count());
    let mut found: Option<(K, Result<usize, usize>)> = None;
    let mut cursor = 0usize;
    let mut set = singles.drain(..).peekable();
    while let Some((id, column, mut cell)) = set.next() {
        while let Some((.., later)) = set.next_if(|next| next.0 == id && next.1 == column) {
            cell = later;
        }
        if !changes.is_empty() && changes.contains_key(&id) {
            continue;
        }
        let at = match found {
            Some((last, at)) if last == id => at,
            _ => {
                let res = if ids.get(cursor) == Some(&id) {
                    let pos = cursor;
                    cursor += 1;
                    Ok(pos)
                } else if ids.get(cursor + 1) == Some(&id) {
                    let pos = cursor + 1;
                    cursor += 2;
                    Ok(pos)
                } else {
                    match ids[cursor..].binary_search(&id) {
                        Ok(rel) => {
                            let pos = cursor + rel;
                            cursor = pos + 1;
                            Ok(pos)
                        }
                        Err(rel) => {
                            cursor += rel;
                            Err(cursor)
                        }
                    }
                };
                found.insert((id, res)).1
            }
        };
        let Ok(at) = at else {
            misplaced(fault, || format!("row {id:?} is not shown, so column {column} has nowhere to go"));
            continue;
        };
        let Some(old) = rows[at].cells.get(column as usize) else {
            misplaced(fault, || format!("row {id:?} has {width} columns, so column {column} is past its end"));
            continue;
        };
        if *old != cell {
            if let Some(day) = day.as_deref_mut() {
                day.cell(at, id, column as usize, old);
            }
            changed.push((at, column as usize, cell));
        }
    }
    drop(set);
    let singles_only = changes.is_empty() && bulk_sorted.is_none();
    if let Some(bulk) = bulk_sorted {
        for (id, _, cells) in &bulk {
            if cells.len() != width {
                misplaced(fault, || format!("row {id:?} was set with {} cells for {width} columns", cells.len()));
            }
        }
        if fault.is_none()
            && let Some(day) = day.as_deref_mut()
        {
            for (id, ..) in &bulk {
                day.arrive(*id);
            }
        }
        inserted = bulk;
    }
    if let Some(day) = day.as_deref_mut()
        && !changes.is_empty()
    {
        let leaving: Vec<(K, usize)> = changes
            .iter()
            .filter_map(|(id, want)| match (ids.binary_search(id), want) {
                (Ok(at), None) => Some((*id, at)),
                (Ok(at), Some((key, cells))) if rows[at].key != *key && cells.len() == width => Some((*id, at)),
                _ => None,
            })
            .collect();
        day.leave(&leaving, rows);
    }
    for (id, want) in changes {
        if let Some((_, cells)) = want.as_ref().filter(|(_, cells)| cells.len() != width) {
            misplaced(fault, || format!("row {id:?} was set with {} cells for {width} columns", cells.len()));
            continue;
        }
        match (ids.binary_search(&id), want) {
            (Err(_), None) => {}
            (Ok(at), None) => removed.push(at),
            (Err(_), Some((key, cells))) => {
                if let Some(day) = day.as_deref_mut() {
                    day.arrive(id);
                }
                inserted.push((id, key, cells));
            }
            (Ok(at), Some((key, cells))) if rows[at].key != key => {
                removed.push(at);
                inserted.push((id, key, cells));
            }
            (Ok(at), Some((_, cells))) => {
                for (column, (cell, old)) in cells.into_iter().zip(&rows[at].cells).enumerate() {
                    if *old != cell {
                        if let Some(day) = day.as_deref_mut() {
                            day.cell(at, id, column, old);
                        }
                        changed.push((at, column, cell));
                    }
                }
            }
        }
    }
    if !inserted.is_empty() {
        let mut gone_keys: HashSet<&str, FastHash> = HashSet::with_capacity_and_hasher(removed.len(), FastHash);
        for &at in &removed {
            gone_keys.insert(rows[at].key.as_str());
        }
        let doubled: Vec<K> = {
            let mut taken: HashSet<&str, FastHash> = HashSet::with_capacity_and_hasher(inserted.len(), FastHash);
            inserted
                .iter()
                .filter(|(_, key, _)| {
                    let ks = key.as_str();
                    !taken.insert(ks)
                        || (row_keys.contains(key_hash(ks))
                            && !gone_keys.contains(ks)
                            && rows.iter().any(|r| r.key.as_str() == ks))
                })
                .map(|(id, ..)| *id)
                .collect()
        };
        for id in doubled {
            misplaced(fault, || format!("row {id:?} was set with a key another row already shows"));
        }
    }
    if fault.is_some() {
        return false;
    }
    if missing.is_none() && population.is_none() && removed.is_empty() && inserted.is_empty() && changed.is_empty() {
        return false;
    }
    if !singles_only {
        changed.sort_by_key(|&(at, column, _)| (at, column));
    }
    let gone_before = |at: usize| removed.partition_point(|&r| r < at);
    let new_before = |id: &K| inserted.partition_point(|(other, ..)| other < id);
    let placed: Vec<usize> = if inserted.is_empty() {
        Vec::new()
    } else if ids.is_empty() && removed.is_empty() {
        (0..inserted.len()).collect()
    } else {
        inserted
            .iter()
            .enumerate()
            .map(|(i, (id, ..))| {
                let older = ids.partition_point(|other| other < id);
                older - gone_before(older) + i
            })
            .collect()
    };
    match out {
        DeltaOut::None => {}
        DeltaOut::Bytes(w) => {
            let cells: Vec<(usize, usize, &Cell, &Cell)> = if removed.is_empty() && inserted.is_empty() {
                changed.iter().map(|(at, column, cell)| (*at, *column, &rows[*at].cells[*column], cell)).collect()
            } else {
                changed.iter().map(|(at, column, cell)| (at - gone_before(*at) + new_before(&ids[*at]), *column, &rows[*at].cells[*column], cell)).collect()
            };
            let delta = Delta {
                missing: missing.as_ref().map(Option::as_ref),
                population: population.as_ref(),
                removed: removed.clone(),
                inserted: inserted.iter().zip(&placed).map(|((_, key, cells), &at)| (at, key, cells.as_slice())).collect(),
                cells,
            };
            delta.encode(w);
        }
        DeltaOut::Summary(summary) => {
            summary.reset = false;
            summary.missing = missing.is_some();
            summary.population = population.is_some();
            summary.removed.clear();
            summary.removed.extend_from_slice(&removed);
            summary.removed_row_ids.clear();
            summary.removed_row_ids.extend(removed.iter().map(|&at| chain_row_id(rows[at].key.as_str())));
            summary.inserted.clear();
            summary.inserted.extend_from_slice(&placed);
            summary.cells.clear();
            if removed.is_empty() && inserted.is_empty() {
                summary.cells.extend(changed.iter().map(|&(at, column, _)| (at, column)));
            } else {
                summary.cells.extend(changed.iter().map(|&(at, column, _)| (at - gone_before(at) + new_before(&ids[at]), column)));
            }
        }
    }
    if missing.is_some() || population.is_some() {
        handles.header();
    }
    handles.set(changed.iter().map(|&(at, ..)| ids[at]).chain(inserted.iter().map(|(id, ..)| *id)));
    if ids.is_empty() && removed.is_empty() && !inserted.is_empty() {
        *ids = inserted.iter().map(|(id, ..)| *id).collect();
        if handles.enabled {
            handles.of = handles.fresh(inserted.len()).collect();
        }
        if let Some(day) = day {
            day.marks = vec![0; ids.len()];
        }
        row_keys.clear_for(inserted.len());
        for (_, key, _) in &inserted {
            row_keys.insert(key_hash(key.as_str()));
        }
        let inserted_rows: Vec<(usize, Row)> = inserted.into_iter().enumerate().map(|(at, (_, key, cells))| (at, Row::new(key, cells))).collect();
        if let Some(state) = Arc::get_mut(base) {
            if let Some(missing) = missing {
                state.missing = missing;
            }
            if let Some(population) = population {
                state.population = population;
            }
            state.table.apply_sorted(&[], inserted_rows, changed);
        } else {
            let mut next = State {
                table: Table::new(base.table.columns().to_vec()),
                missing: missing.unwrap_or_else(|| base.missing.clone()),
                population: population.unwrap_or_else(|| base.population.clone()),
            };
            next.table.apply_sorted(&[], inserted_rows, changed);
            retire_state(std::mem::replace(base, Arc::new(next)));
        }
        return true;
    }
    let base = Arc::make_mut(base);
    if let Some(missing) = missing {
        base.missing = missing;
    }
    if let Some(population) = population {
        base.population = population;
    }
    if removed.is_empty() && inserted.is_empty() {
        for (at, column, cell) in changed {
            base.table.set(at, column, cell);
        }
        return true;
    }
    crate::fold::visit(ids.len());
    if handles.enabled {
        for &at in &removed {
            let handle = handles.of[at];
            handles.gone(handle);
        }
    }
    let fresh = handles.fresh(inserted.len());
    if removed.len() + inserted.len() <= 16 {
        let track_marks = day.is_some() || day.as_deref().is_some_and(|d| !d.marks.is_empty());
        for &at in removed.iter().rev() {
            ids.remove(at);
            if handles.enabled {
                handles.of.remove(at);
            }
            if let Some(d) = day.as_deref_mut()
                && at < d.marks.len()
            {
                d.marks.remove(at);
            }
        }
        for (((id, key, _), &pos), handle) in inserted.iter().zip(&placed).zip(fresh.chain(std::iter::repeat(0))) {
            let pos = pos.min(ids.len());
            ids.insert(pos, *id);
            if handles.enabled {
                handles.of.insert(pos, handle);
            }
            row_keys.insert(key_hash(key.as_str()));
            if track_marks && let Some(d) = day.as_deref_mut() {
                if pos <= d.marks.len() {
                    d.marks.insert(pos, 0);
                } else {
                    d.marks.resize(pos + 1, 0);
                }
            }
        }
        let inserted_rows: Vec<(usize, Row)> = inserted.into_iter().zip(placed).map(|((_, key, cells), at)| (at, Row::new(key, cells))).collect();
        base.table.apply_sorted(&removed, inserted_rows, changed);
        if row_keys.needs_rebuild(base.table.len()) {
            row_keys.rebuild_rows(base.table.rows());
        }
        return true;
    }
    let marks = day.as_deref().map(|day| day.marks.as_slice()).unwrap_or_default();
    let of = &handles.of;
    let enabled = handles.enabled;
    let mut gone = removed.iter().peekable();
    let mut kept = ids.iter().enumerate().filter_map(|(at, &id)| if gone.next_if(|&&r| r == at).is_some() { None } else { Some((id, marks.get(at).copied().unwrap_or(0), if enabled { of[at] } else { 0 })) }).peekable();
    let mut added = inserted.iter().zip(fresh.chain(std::iter::repeat(0))).map(|((id, ..), handle)| (*id, 0, handle)).peekable();
    let mut next = Vec::with_capacity(ids.len() - removed.len() + inserted.len());
    let mut next_handles = Vec::with_capacity(if enabled { next.capacity() } else { 0 });
    let mut next_marks = Vec::with_capacity(if marks.is_empty() { 0 } else { next.capacity() });
    loop {
        let (id, mark, handle) = match (kept.peek(), added.peek()) {
            (Some(a), Some(b)) if a.0 < b.0 => kept.next(),
            (Some(_), Some(_)) | (None, Some(_)) => added.next(),
            (Some(_), None) => kept.next(),
            (None, None) => break,
        }
        .unwrap_or_else(|| unreachable!("a peeked row is there to take"));
        next.push(id);
        if enabled {
            next_handles.push(handle);
        }
        if !marks.is_empty() || day.is_some() {
            next_marks.push(mark);
        }
    }
    *ids = next;
    if enabled {
        handles.of = next_handles;
    }
    if let Some(day) = day {
        day.marks = next_marks;
    }
    for (_, key, _) in &inserted {
        row_keys.insert(key_hash(key.as_str()));
    }
    let inserted_rows: Vec<(usize, Row)> = inserted.into_iter().zip(placed).map(|((_, key, cells), at)| (at, Row::new(key, cells))).collect();
    base.table.apply_sorted(&removed, inserted_rows, changed);
    if row_keys.needs_rebuild(base.table.len()) {
        row_keys.rebuild_rows(base.table.rows());
    }
    true
}

#[expect(clippy::too_many_arguments, reason = "an hour's take hands over its row changes, its single cells, the refusal, the population, the day's record, the rows' handles and the output together")]
fn advance_compact<K: Ord + Copy + Debug>(base: &mut CompactStore, ids: &mut Vec<K>, row_keys: &mut KeyBloom, handles: &mut Handles<K>, changes: BTreeMap<K, Image>, bulk_sorted: Option<Vec<(K, RowKey, Vec<Cell>)>>, singles: &mut Vec<(K, u32, Cell)>, missing: Option<Option<Missing>>, population: Option<Population>, mut day: Option<&mut Day<K>>, fault: &mut Option<String>, out: DeltaOut<'_>) -> bool {
    let width = base.width();
    let mut removed: Vec<usize> = Vec::new();
    let mut inserted: Vec<(K, RowKey, Vec<Cell>)> = Vec::new();
    let mut changed: Vec<(usize, usize, Cell)> = Vec::with_capacity(singles.len());
    let mut old_cells_for_bytes: Vec<Cell> = Vec::new();
    let need_old_for_bytes = matches!(out, DeltaOut::Bytes(_));
    singles.sort_by_key(|&(id, column, _)| (id, column));
    #[cfg(test)]
    crate::fold::visit(changes.len() + bulk_sorted.as_ref().map_or(0, Vec::len) + singles.chunk_by(|a, b| a.0 == b.0).count());
    let mut found: Option<(K, Result<usize, usize>)> = None;
    let mut cursor = 0usize;
    let mut row_buf: Vec<Cell> = Vec::with_capacity(width);
    let mut decoded_at: Option<usize> = None;
    let mut set = singles.drain(..).peekable();
    while let Some((id, column, mut cell)) = set.next() {
        while let Some((.., later)) = set.next_if(|next| next.0 == id && next.1 == column) {
            cell = later;
        }
        if !changes.is_empty() && changes.contains_key(&id) {
            continue;
        }
        let at = match found {
            Some((last, at)) if last == id => at,
            _ => {
                let res = if ids.get(cursor) == Some(&id) {
                    let pos = cursor;
                    cursor += 1;
                    Ok(pos)
                } else if ids.get(cursor + 1) == Some(&id) {
                    let pos = cursor + 1;
                    cursor += 2;
                    Ok(pos)
                } else {
                    match ids[cursor..].binary_search(&id) {
                        Ok(rel) => {
                            let pos = cursor + rel;
                            cursor = pos + 1;
                            Ok(pos)
                        }
                        Err(rel) => {
                            cursor += rel;
                            Err(cursor)
                        }
                    }
                };
                found.insert((id, res)).1
            }
        };
        let Ok(at) = at else {
            misplaced(fault, || format!("row {id:?} is not shown, so column {column} has nowhere to go"));
            continue;
        };
        if (column as usize) >= width {
            misplaced(fault, || format!("row {id:?} has {width} columns, so column {column} is past its end"));
            continue;
        }
        if decoded_at != Some(at) {
            base.ensure_live_at(at);
            base.decode_row(at, &mut row_buf);
            decoded_at = Some(at);
        }
        let old = &row_buf[column as usize];
        if *old != cell {
            if let Some(day) = day.as_deref_mut() {
                day.cell(at, id, column as usize, old);
            }
            if need_old_for_bytes {
                old_cells_for_bytes.push(old.clone());
            }
            changed.push((at, column as usize, cell));
        }
    }
    drop(set);
    let singles_only = changes.is_empty() && bulk_sorted.is_none();
    if let Some(bulk) = bulk_sorted {
        for (id, _, cells) in &bulk {
            if cells.len() != width {
                misplaced(fault, || format!("row {id:?} was set with {} cells for {width} columns", cells.len()));
            }
        }
        if fault.is_none()
            && let Some(day) = day.as_deref_mut()
        {
            for (id, ..) in &bulk {
                day.arrive(*id);
            }
        }
        inserted = bulk;
    }
    if let Some(day) = day.as_deref_mut()
        && !changes.is_empty()
    {
        let leaving: Vec<(K, usize)> = changes
            .iter()
            .filter_map(|(id, want)| match (ids.binary_search(id), want) {
                (Ok(at), None) => Some((*id, at)),
                (Ok(at), Some((key, cells))) if cells.len() == width => {
                    base.ensure_live_at(at);
                    (base.row_key_str(at).as_deref() != Some(key.as_str())).then_some((*id, at))
                }
                _ => None,
            })
            .collect();
        day.leave_compact(&leaving, base);
    }
    for (id, want) in changes {
        if let Some((_, cells)) = want.as_ref().filter(|(_, cells)| cells.len() != width) {
            misplaced(fault, || format!("row {id:?} was set with {} cells for {width} columns", cells.len()));
            continue;
        }
        match (ids.binary_search(&id), want) {
            (Err(_), None) => {}
            (Ok(at), None) => {
                base.ensure_live_at(at);
                removed.push(at);
            }
            (Err(_), Some((key, cells))) => {
                if let Some(day) = day.as_deref_mut() {
                    day.arrive(id);
                }
                inserted.push((id, key, cells));
            }
            (Ok(at), Some((key, cells))) => {
                base.ensure_live_at(at);
                if base.row_key_str(at).as_deref() != Some(key.as_str()) {
                    removed.push(at);
                    inserted.push((id, key, cells));
                } else {
                    if decoded_at != Some(at) {
                        base.decode_row(at, &mut row_buf);
                        decoded_at = Some(at);
                    }
                    for (column, (cell, old)) in cells.into_iter().zip(&row_buf).enumerate() {
                        if *old != cell {
                            if let Some(day) = day.as_deref_mut() {
                                day.cell(at, id, column, old);
                            }
                            if need_old_for_bytes {
                                old_cells_for_bytes.push(old.clone());
                            }
                            changed.push((at, column, cell));
                        }
                    }
                }
            }
        }
    }
    if !inserted.is_empty() {
        let mut gone_keys: HashSet<String, FastHash> = HashSet::with_capacity_and_hasher(removed.len(), FastHash);
        for &at in &removed {
            if let Some(k) = base.row_key_str(at) {
                gone_keys.insert(k.into_owned());
            }
        }
        let doubled: Vec<K> = {
            let mut taken: HashSet<&str, FastHash> = HashSet::with_capacity_and_hasher(inserted.len(), FastHash);
            inserted
                .iter()
                .filter(|(_, key, _)| {
                    let ks = key.as_str();
                    !taken.insert(ks)
                        || (row_keys.contains(key_hash(ks))
                            && !gone_keys.contains(ks)
                            && base.contains_key(ks))
                })
                .map(|(id, ..)| *id)
                .collect()
        };
        for id in doubled {
            misplaced(fault, || format!("row {id:?} was set with a key another row already shows"));
        }
    }
    if fault.is_some() {
        return false;
    }
    if missing.is_none() && population.is_none() && removed.is_empty() && inserted.is_empty() && changed.is_empty() {
        return false;
    }
    if !singles_only {
        if need_old_for_bytes {
            let mut paired: Vec<((usize, usize, Cell), Cell)> = changed.into_iter().zip(old_cells_for_bytes).collect();
            paired.sort_by_key(|((at, col, _), _)| (*at, *col));
            changed = Vec::with_capacity(paired.len());
            old_cells_for_bytes = Vec::with_capacity(paired.len());
            for (c, o) in paired {
                changed.push(c);
                old_cells_for_bytes.push(o);
            }
        } else {
            changed.sort_by_key(|&(at, column, _)| (at, column));
        }
    }
    let gone_before = |at: usize| removed.partition_point(|&r| r < at);
    let new_before = |id: &K| inserted.partition_point(|(other, ..)| other < id);
    let placed: Vec<usize> = if inserted.is_empty() {
        Vec::new()
    } else if ids.is_empty() && removed.is_empty() {
        (0..inserted.len()).collect()
    } else {
        inserted
            .iter()
            .enumerate()
            .map(|(i, (id, ..))| {
                let older = ids.partition_point(|other| other < id);
                older - gone_before(older) + i
            })
            .collect()
    };
    match out {
        DeltaOut::None => {}
        DeltaOut::Bytes(w) => {
            let cells: Vec<(usize, usize, &Cell, &Cell)> = if removed.is_empty() && inserted.is_empty() {
                changed.iter().zip(&old_cells_for_bytes).map(|((at, column, cell), old)| (*at, *column, old, cell)).collect()
            } else {
                changed.iter().zip(&old_cells_for_bytes).map(|((at, column, cell), old)| (at - gone_before(*at) + new_before(&ids[*at]), *column, old, cell)).collect()
            };
            let delta = Delta {
                missing: missing.as_ref().map(Option::as_ref),
                population: population.as_ref(),
                removed: removed.clone(),
                inserted: inserted.iter().zip(&placed).map(|((_, key, cells), &at)| (at, key, cells.as_slice())).collect(),
                cells,
            };
            delta.encode(w);
        }
        DeltaOut::Summary(summary) => {
            summary.reset = false;
            summary.missing = missing.is_some();
            summary.population = population.is_some();
            summary.removed.clear();
            summary.removed.extend_from_slice(&removed);
            summary.removed_row_ids.clear();
            summary.removed_row_ids.extend(removed.iter().map(|&at| chain_row_id(&base.row_key_str(at).expect("removed row key"))));
            summary.inserted.clear();
            summary.inserted.extend_from_slice(&placed);
            summary.cells.clear();
            if removed.is_empty() && inserted.is_empty() {
                summary.cells.extend(changed.iter().map(|&(at, column, _)| (at, column)));
            } else {
                summary.cells.extend(changed.iter().map(|&(at, column, _)| (at - gone_before(at) + new_before(&ids[at]), column)));
            }
        }
    }
    if missing.is_some() || population.is_some() {
        handles.header();
    }
    if let Some(missing) = missing {
        base.missing = missing;
    }
    if let Some(population) = population {
        base.population = population;
    }
    handles.set(changed.iter().map(|&(at, ..)| ids[at]).chain(inserted.iter().map(|(id, ..)| *id)));
    if removed.is_empty() && inserted.is_empty() {
        base.apply_sorted(&[], Vec::new(), changed);
        return true;
    }
    crate::fold::visit(ids.len());
    if handles.enabled {
        for &at in &removed {
            let handle = handles.of[at];
            handles.gone(handle);
        }
    }
    let fresh = handles.fresh(inserted.len());
    if ids.is_empty() && removed.is_empty() {
        *ids = inserted.iter().map(|(id, ..)| *id).collect();
        if handles.enabled {
            handles.of = fresh.collect();
        }
        if let Some(day) = day {
            day.marks = vec![0; ids.len()];
        }
        row_keys.clear_for(inserted.len());
        for (_, key, _) in &inserted {
            row_keys.insert(key_hash(key.as_str()));
        }
        let inserted_rows: Vec<(usize, RowKey, Vec<Cell>)> = inserted.into_iter().enumerate().map(|(at, (_, key, cells))| (at, key, cells)).collect();
        base.apply_sorted(&[], inserted_rows, changed);
        return true;
    }
    if removed.len() + inserted.len() <= 16 {
        let track_marks = day.is_some() || day.as_deref().is_some_and(|d| !d.marks.is_empty());
        for &at in removed.iter().rev() {
            ids.remove(at);
            if handles.enabled {
                handles.of.remove(at);
            }
            if let Some(d) = day.as_deref_mut()
                && at < d.marks.len()
            {
                d.marks.remove(at);
            }
        }
        for (((id, key, _), &pos), handle) in inserted.iter().zip(&placed).zip(fresh.chain(std::iter::repeat(0))) {
            let pos = pos.min(ids.len());
            ids.insert(pos, *id);
            if handles.enabled {
                handles.of.insert(pos, handle);
            }
            row_keys.insert(key_hash(key.as_str()));
            if track_marks && let Some(d) = day.as_deref_mut() {
                if pos <= d.marks.len() {
                    d.marks.insert(pos, 0);
                } else {
                    d.marks.resize(pos + 1, 0);
                }
            }
        }
        let inserted_rows: Vec<(usize, RowKey, Vec<Cell>)> = inserted.into_iter().zip(placed).map(|((_, key, cells), at)| (at, key, cells)).collect();
        base.apply_sorted(&removed, inserted_rows, changed);
        if row_keys.needs_rebuild(base.len()) {
            row_keys.rebuild_compact(base);
        }
        return true;
    }
    let marks = day.as_deref().map(|day| day.marks.as_slice()).unwrap_or_default();
    let of = &handles.of;
    let enabled = handles.enabled;
    let mut gone = removed.iter().peekable();
    let mut kept = ids.iter().enumerate().filter_map(|(at, &id)| if gone.next_if(|&&r| r == at).is_some() { None } else { Some((id, marks.get(at).copied().unwrap_or(0), if enabled { of[at] } else { 0 })) }).peekable();
    let mut added = inserted.iter().zip(fresh.chain(std::iter::repeat(0))).map(|((id, ..), handle)| (*id, 0, handle)).peekable();
    let mut next = Vec::with_capacity(ids.len() - removed.len() + inserted.len());
    let mut next_handles = Vec::with_capacity(if enabled { next.capacity() } else { 0 });
    let mut next_marks = Vec::with_capacity(if marks.is_empty() { 0 } else { next.capacity() });
    loop {
        let (id, mark, handle) = match (kept.peek(), added.peek()) {
            (Some(a), Some(b)) if a.0 < b.0 => kept.next(),
            (Some(_), Some(_)) | (None, Some(_)) => added.next(),
            (Some(_), None) => kept.next(),
            (None, None) => break,
        }
        .unwrap_or_else(|| unreachable!("a peeked row is there to take"));
        next.push(id);
        if enabled {
            next_handles.push(handle);
        }
        if !marks.is_empty() || day.is_some() {
            next_marks.push(mark);
        }
    }
    *ids = next;
    if enabled {
        handles.of = next_handles;
    }
    if let Some(day) = day {
        day.marks = next_marks;
    }
    for (_, key, _) in &inserted {
        row_keys.insert(key_hash(key.as_str()));
    }
    let inserted_rows: Vec<(usize, RowKey, Vec<Cell>)> = inserted.into_iter().zip(placed).map(|((_, key, cells), at)| (at, key, cells)).collect();
    base.apply_sorted(&removed, inserted_rows, changed);
    if row_keys.needs_rebuild(base.len()) {
        row_keys.rebuild_compact(base);
    }
    true
}

impl<K: Ord + Copy + Debug> Shown<K> {
    pub fn new(columns: Vec<Column>) -> Self {
        Self::compact(columns)
    }

    pub fn full(columns: Vec<Column>) -> Self {
        Self { backing: Backing::Full(Arc::new(State::new(Table::new(columns)))), materialized: std::sync::OnceLock::new(), cached: std::sync::OnceLock::new(), ids: Vec::new(), row_keys: KeyBloom::default(), handles: Handles::new(), rows: BTreeMap::new(), bulk_sorted: None, cells: Vec::new(), missing: None, population: None, reset: None, day: Day::new(), fault: None }
    }

    pub fn compact(columns: Vec<Column>) -> Self {
        Self { backing: Backing::Compact(Box::new(CompactStore::new(columns))), materialized: std::sync::OnceLock::new(), cached: std::sync::OnceLock::new(), ids: Vec::new(), row_keys: KeyBloom::default(), handles: Handles::new(), rows: BTreeMap::new(), bulk_sorted: None, cells: Vec::new(), missing: None, population: None, reset: None, day: Day::new(), fault: None }
    }

    fn flush_bulk(&mut self) {
        if let Some(bulk) = self.bulk_sorted.take() {
            for (id, key, cells) in bulk {
                self.rows.insert(id, Some((key, cells)));
            }
        }
    }

    pub fn view(&self) -> ShownView<'_> {
        self.backing.view()
    }

    pub fn is_missing(&self) -> bool {
        self.backing.missing().is_some()
    }

    pub fn missing(&self) -> Option<&str> {
        self.backing.missing().as_deref()
    }

    pub fn columns(&self) -> &[Column] {
        self.reset.as_deref().unwrap_or(self.backing.columns())
    }

    pub fn set(&mut self, id: K, key: RowKey, cells: Vec<Cell>) {
        self.flush_bulk();
        self.rows.insert(id, Some((key, cells)));
    }

    pub fn set_sorted(&mut self, rows: Vec<(K, RowKey, Vec<Cell>)>) {
        if rows.is_empty() {
            return;
        }
        if self.ids.is_empty()
            && self.rows.is_empty()
            && self.cells.is_empty()
            && self.bulk_sorted.is_none()
            && rows.windows(2).all(|w| w[0].0 < w[1].0)
        {
            self.bulk_sorted = Some(rows);
            return;
        }
        self.flush_bulk();
        for (id, key, cells) in rows {
            self.rows.insert(id, Some((key, cells)));
        }
    }

    pub fn set_cell(&mut self, id: K, column: usize, cell: Cell) {
        self.flush_bulk();
        match self.rows.get_mut(&id) {
            Some(Some((_, cells))) => match cells.get_mut(column) {
                Some(at) => *at = cell,
                None => {
                    let width = cells.len();
                    misplaced(&mut self.fault, || format!("row {id:?} has {width} cells, so column {column} is past its end"));
                }
            },
            Some(None) => misplaced(&mut self.fault, || format!("row {id:?} was removed or cleared earlier in the hour, so column {column} has nowhere to go")),
            None => self.cells.push((id, u32::try_from(column).unwrap_or(u32::MAX), cell)),
        }
    }

    pub fn fault(&self) -> Option<&str> {
        self.fault.as_deref()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn day_records(&self) -> usize {
        self.day.rows.len() + self.day.cells.len()
    }

    pub fn has(&self, id: K) -> bool {
        if let Some(bulk) = &self.bulk_sorted {
            return bulk.binary_search_by_key(&id, |(k, ..)| *k).is_ok();
        }
        match self.rows.get(&id) {
            Some(row) => row.is_some(),
            None => self.reset.is_none() && self.ids.binary_search(&id).is_ok(),
        }
    }

    pub fn row_key(&self, id: K) -> Option<RowKey> {
        if let Some(bulk) = &self.bulk_sorted {
            return bulk.binary_search_by_key(&id, |(k, ..)| *k).ok().map(|at| bulk[at].1.clone());
        }
        match self.rows.get(&id) {
            Some(Some((key, _))) => Some(key.clone()),
            Some(None) => None,
            None if self.reset.is_some() => None,
            None => self.view().row_key_str(self.ids.binary_search(&id).ok()?).map(|key| RowKey::new(key.as_ref())),
        }
    }

    pub fn ids_in(&self, start: K, end: K) -> Vec<K> {
        if let Some(bulk) = &self.bulk_sorted {
            let lo = bulk.partition_point(|(k, ..)| *k < start);
            let hi = bulk.partition_point(|(k, ..)| *k <= end);
            return bulk[lo..hi].iter().map(|(k, ..)| *k).collect();
        }
        let mut out: Vec<K> = if self.reset.is_none() {
            let lo = self.ids.partition_point(|k| *k < start);
            let hi = self.ids.partition_point(|k| *k <= end);
            self.ids[lo..hi].iter().copied().filter(|id| !matches!(self.rows.get(id), Some(None))).collect()
        } else {
            Vec::new()
        };
        for (&id, change) in self.rows.range(start..=end) {
            if change.is_some() && out.binary_search(&id).is_err() {
                out.push(id);
            }
        }
        out.sort_unstable();
        out
    }

    pub fn remove(&mut self, id: K) {
        self.flush_bulk();
        self.rows.insert(id, None);
    }

    pub fn clear(&mut self) {
        crate::fold::visit(self.ids.len());
        self.cells.clear();
        self.rows.clear();
        self.bulk_sorted = None;
        self.rows.extend(self.ids.iter().map(|&id| (id, None)));
    }

    pub fn ids(&self) -> impl Iterator<Item = K> + '_ {
        self.ids.iter().copied()
    }

    pub fn ids_slice(&self) -> &[K] {
        &self.ids
    }

    pub fn memory_bytes(&self) -> usize {
        let mut total = size_of::<Self>()
            .saturating_add(self.backing.memory_bytes())
            .saturating_add(self.materialized.get().map_or(0, State::memory_bytes))
            .saturating_add(self.ids.capacity().saturating_mul(size_of::<K>()))
            .saturating_add(self.row_keys.words.capacity().saturating_mul(size_of::<u64>()))
            .saturating_add(self.handles.of.capacity().saturating_mul(size_of::<u64>()))
            .saturating_add(self.cells.capacity().saturating_mul(size_of::<(K, u32, Cell)>()));
        if let Some(cached) = self.cached.get() {
            let shared_with_backing = matches!(&self.backing, Backing::Full(full) if Arc::ptr_eq(full, cached));
            if !shared_with_backing {
                total = total.saturating_add(cached.memory_bytes());
            }
        }
        if let Some(told) = &self.handles.told {
            total = total
                .saturating_add(told.set.capacity().saturating_mul(size_of::<K>()))
                .saturating_add(told.gone.capacity().saturating_mul(size_of::<u64>()));
        }
        for (_, image) in &self.rows {
            total = total.saturating_add(size_of::<(K, Image)>());
            if let Some((key, cells)) = image {
                total = total
                    .saturating_add(key.as_str().len())
                    .saturating_add(cells.capacity().saturating_mul(size_of::<Cell>()));
                for cell in cells {
                    total = total.saturating_add(cell.heap_bytes());
                }
            }
        }
        if let Some(bulk) = &self.bulk_sorted {
            total = total.saturating_add(bulk.capacity().saturating_mul(size_of::<(K, RowKey, Vec<Cell>)>()));
            for (_, key, cells) in bulk {
                total = total
                    .saturating_add(key.as_str().len())
                    .saturating_add(cells.capacity().saturating_mul(size_of::<Cell>()));
                for cell in cells {
                    total = total.saturating_add(cell.heap_bytes());
                }
            }
        }
        total = total
            .saturating_add(self.day.cells.capacity().saturating_mul(size_of::<(K, u32, Was)>()))
            .saturating_add(self.day.marks.capacity().saturating_mul(size_of::<u64>()))
            .saturating_add(self.day.wide.len().saturating_mul(size_of::<(K, u32)>()))
            .saturating_add(self.day.start.as_ref().map_or(0, State::memory_bytes));
        for (_, image) in &self.day.rows {
            total = total.saturating_add(size_of::<(K, Image)>());
            if let Some((key, cells)) = image {
                total = total
                    .saturating_add(key.as_str().len())
                    .saturating_add(cells.capacity().saturating_mul(size_of::<Cell>()));
                for cell in cells {
                    total = total.saturating_add(cell.heap_bytes());
                }
            }
        }
        total
    }

    pub fn populate(&mut self, population: Population) {
        let held = self.population.as_ref().unwrap_or(self.backing.population());
        if *held != population {
            self.population = Some(population);
        }
    }

    pub fn refuse(&mut self, missing: Option<Missing>) {
        let held = self.missing.as_ref().map_or(self.backing.missing(), |m| m);
        if *held != missing {
            self.missing = Some(missing);
        }
    }

    pub fn reset(&mut self, columns: Vec<Column>) {
        if self.reset.is_none() && columns == self.backing.columns() {
            return;
        }
        self.reset = Some(columns);
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        if self.fault.is_some() {
            self.rows.clear();
            self.bulk_sorted = None;
            self.cells.clear();
            self.reset = None;
            return false;
        }
        let mut w = Writer { bytes: std::mem::take(out) };
        let changed = match self.reset.take() {
            Some(columns) => self.take_reset(columns, Some(&mut w)),
            None => self.take_delta(DeltaOut::Bytes(&mut w), true),
        };
        *out = w.bytes;
        changed
    }

    pub fn take_changed(&mut self, out: &mut Changed) -> bool {
        out.reset = false;
        out.missing = false;
        out.population = false;
        out.removed.clear();
        out.removed_row_ids.clear();
        out.inserted.clear();
        out.cells.clear();
        if self.fault.is_some() {
            self.rows.clear();
            self.bulk_sorted = None;
            self.cells.clear();
            self.reset = None;
            return false;
        }
        match self.reset.take() {
            Some(columns) => {
                if self.take_reset(columns, None) {
                    out.reset = true;
                    true
                } else {
                    false
                }
            }
            None => self.take_delta(DeltaOut::Summary(out), false),
        }
    }

    pub fn settle(&mut self) -> bool {
        if self.fault.is_some() {
            self.rows.clear();
            self.bulk_sorted = None;
            self.cells.clear();
            self.reset = None;
            return false;
        }
        match self.reset.take() {
            Some(columns) => self.take_reset(columns, None),
            None => self.take_delta(DeltaOut::None, false),
        }
    }

    pub fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        if self.fault.is_some() {
            return false;
        }
        if !self.day.reset_day
            && self.day.start.is_none()
            && self.day.rows.is_empty()
            && self.day.cells.is_empty()
            && self.day.marks.len() == self.ids.len()
            && self.day.missing == *self.backing.missing()
            && self.day.population == *self.backing.population()
        {
            return false;
        }
        let mut w = Writer { bytes: std::mem::take(out) };
        let changed = if self.day.reset_day {
            self.day.reset_day = false;
            self.day.start = None;
            crate::fold::visit(self.ids.len());
            w.u8(RESET);
            let state = self.shown();
            put_full(&mut w, &[], state);
            true
        } else {
            match self.day.start.take() {
                Some(start) => {
                    crate::fold::visit(self.ids.len());
                    w.u8(RESET);
                    let state = self.shown();
                    put_full(&mut w, &[], state);
                    start != *state
                }
                None => {
                    self.day.cells.sort_unstable_by_key(|&(id, column, _)| (id, column));
                    let (changed, lost) = self.day_delta(&mut w);
                    if let Some(id) = lost {
                        misplaced(&mut self.fault, || format!("row {id:?} changed within the day but is not shown at its end"));
                    }
                    changed
                }
            }
        };
        self.day.began(self.ids.len());
        self.day.missing.clone_from(self.backing.missing());
        self.day.population.clone_from(self.backing.population());
        *out = w.bytes;
        changed
    }

    pub fn settle_day(&mut self) {
        if self.fault.is_some() {
            return;
        }
        if self.day.start.is_none()
            && self.day.rows.is_empty()
            && self.day.cells.is_empty()
            && self.day.wide.is_empty()
            && self.day.marks.is_empty()
        {
            self.day.missing.clone_from(self.backing.missing());
            self.day.population.clone_from(self.backing.population());
            return;
        }
        self.day.start = None;
        self.day.reset_day = false;
        self.day.began(0);
        self.day.marks = Vec::new();
        self.day.missing.clone_from(self.backing.missing());
        self.day.population.clone_from(self.backing.population());
        if let Backing::Compact(store) = &mut self.backing {
            store.shrink_excess_daily();
        }
        if self.ids.capacity() > self.ids.len().saturating_mul(2).saturating_add(256) {
            self.ids.shrink_to_fit();
        }
        if self.handles.of.capacity() > self.handles.of.len().saturating_mul(2).saturating_add(256) {
            self.handles.of.shrink_to_fit();
        }
    }

    pub fn shrink_excess(&mut self) {
        if let Backing::Compact(store) = &mut self.backing {
            store.shrink_excess();
        }
        if self.ids.capacity() > self.ids.len().saturating_add(64) {
            self.ids.shrink_to_fit();
        }
        if self.handles.of.capacity() > self.handles.of.len().saturating_add(64) {
            self.handles.of.shrink_to_fit();
        }
    }

    fn day_delta(&self, w: &mut Writer) -> (bool, Option<K>) {
        let mut lost = None;
        crate::fold::visit(self.day.rows.len() + self.day.cells.len());
        let state = self.shown();
        let rows = state.table.rows();
        let mut removed: Vec<usize> = Vec::new();
        let mut inserted: Vec<(usize, &RowKey, &[Cell])> = Vec::new();
        let mut cells: Vec<(usize, usize, &Cell, &Cell)> = Vec::new();
        let (mut came, mut went) = (0usize, 0usize);
        for (id, was) in &self.day.rows {
            match (was, self.ids.binary_search(id)) {
                (None, Err(_)) => {}
                (Some(_), Err(at)) => {
                    removed.push(at + went - came);
                    went += 1;
                }
                (None, Ok(at)) => {
                    inserted.push((at, &rows[at].key, &rows[at].cells));
                    came += 1;
                }
                (Some((key, _)), Ok(at)) if *key != rows[at].key => {
                    removed.push(at + went - came);
                    inserted.push((at, &rows[at].key, &rows[at].cells));
                }
                (Some((_, before)), Ok(at)) => cells.extend(before.iter().zip(&rows[at].cells).enumerate().filter(|(_, (old, new))| old != new).map(|(column, (old, new))| (at, column, old, new))),
            }
        }
        let mut at = 0;
        let mut olds: Vec<(usize, usize, Cell)> = Vec::new();
        for (id, column, was) in self.day.cells.iter().filter(|(id, ..)| self.day.rows.is_empty() || !self.day.rows.contains_key(id)) {
            at += self.ids[at..].iter().take_while(|other| *other < id).count();
            if self.ids.get(at) != Some(id) {
                lost.get_or_insert(*id);
                continue;
            }
            if !was.same(&rows[at].cells[*column as usize]) {
                olds.push((at, *column as usize, was.cell()));
            }
        }
        cells.extend(olds.iter().map(|(at, column, old)| (*at, *column, old, &rows[*at].cells[*column])));
        cells.sort_by_key(|&(at, column, ..)| (at, column));
        let missing = (self.day.missing != state.missing).then_some(state.missing.as_ref());
        let population = (self.day.population != state.population).then_some(&state.population);
        let delta = Delta { missing, population, removed, inserted, cells };
        if delta.is_empty() {
            return (false, lost);
        }
        delta.encode(w);
        (true, lost)
    }

    fn day_start(&self) -> (State, bool) {
        let mut whole = true;
        crate::fold::visit(self.ids.len());
        let state = self.shown();
        let mut table = Table::new(state.table.columns().to_vec());
        let rows = state.table.rows();
        let mut images = self.day.rows.iter().peekable();
        let mut began = self.day.cells.iter().peekable();
        let mut push = |image: &Image| {
            if let Some((key, cells)) = image {
                whole &= table.push(key.clone(), cells.clone()).is_ok();
            }
        };
        for (at, id) in self.ids.iter().enumerate() {
            while let Some((_, image)) = images.next_if(|(other, _)| *other < id) {
                push(image);
            }
            match images.next_if(|(other, _)| *other == id) {
                Some((_, image)) => push(image),
                None => {
                    let mut cells = rows[at].cells.to_vec();
                    while let Some((other, column, was)) = began.next_if(|(other, ..)| other <= id) {
                        if other == id {
                            cells[*column as usize] = was.cell();
                        }
                    }
                    push(&Some((rows[at].key.clone(), cells)));
                }
            }
        }
        images.for_each(|(_, image)| push(image));
        (State { table, missing: self.day.missing.clone(), population: self.day.population.clone() }, whole)
    }

    fn take_reset(&mut self, columns: Vec<Column>, w: Option<&mut Writer>) -> bool {
        self.flush_bulk();
        let width = columns.len();
        let mut table = Table::new(columns);
        let mut ids = Vec::new();
        crate::fold::visit(self.rows.len());
        if let Some(&(id, column, _)) = self.cells.iter().find(|(id, ..)| !self.rows.contains_key(id)) {
            misplaced(&mut self.fault, || format!("the columns changed this hour and row {id:?} was not set whole, so column {column} has nowhere to go"));
        }
        self.cells.clear();
        for (id, row) in std::mem::take(&mut self.rows) {
            let Some((key, cells)) = row else { continue };
            if cells.len() != width {
                misplaced(&mut self.fault, || format!("row {id:?} was set with {} cells for {width} columns", cells.len()));
            } else if table.push(key, cells).is_err() {
                misplaced(&mut self.fault, || format!("row {id:?} was set with a key another row already shows"));
            } else {
                ids.push(id);
            }
        }
        if self.fault.is_some() {
            return false;
        }
        if w.is_some() && self.day.start.is_none() && !self.day.reset_day {
            self.day.cells.sort_unstable_by_key(|&(id, column, _)| (id, column));
            let (start, whole) = self.day_start();
            if !whole {
                misplaced(&mut self.fault, || "the day's starting rows do not rebuild into one table".to_owned());
                return false;
            }
            self.day.start = Some(start);
        }
        self.day.began(0);
        if self.handles.enabled {
            let mut of = Vec::with_capacity(ids.len());
            let mut stays = vec![false; self.ids.len()];
            let mut moved = Vec::new();
            let new = table.rows();
            let same = table.columns() == self.backing.columns();
            let mut old_buf = Vec::new();
            for (row, id) in ids.iter().enumerate() {
                let handle = match self.ids.binary_search(id) {
                    Ok(at) => {
                        stays[at] = true;
                        let row_differs = if !same {
                            true
                        } else {
                            match &self.backing {
                                Backing::Full(s) => {
                                    let old = s.table.rows();
                                    old[at].key != new[row].key || old[at].cells != new[row].cells
                                }
                                Backing::Compact(c) => {
                                    if c.row_key_str(at).as_deref() != Some(new[row].key.as_str()) {
                                        true
                                    } else {
                                        c.decode_row(at, &mut old_buf);
                                        old_buf.as_slice() != new[row].cells.as_slice()
                                    }
                                }
                            }
                        };
                        if row_differs {
                            moved.push(*id);
                        }
                        self.handles.of[at]
                    }
                    Err(_) => {
                        moved.push(*id);
                        self.handles.fresh(1).start
                    }
                };
                of.push(handle);
            }
            for (at, stays) in stays.into_iter().enumerate() {
                if !stays {
                    let handle = self.handles.of[at];
                    self.handles.gone(handle);
                }
            }
            self.handles.set(moved);
            self.handles.of = of;
        }
        table.clear_index();
        self.ids = ids;
        self.row_keys.rebuild_rows(table.rows());
        let missing = self.missing.take().unwrap_or_else(|| self.backing.missing().clone());
        let population = self.population.take().unwrap_or_else(|| self.backing.population().clone());
        let next = State { table, missing, population };
        let header_changed = next.table.columns() != self.backing.columns()
            || next.missing != *self.backing.missing()
            || next.population != *self.backing.population();
        let changed = match &self.backing {
            Backing::Full(s) => next != **s,
            Backing::Compact(c) => !compare_compact_rows(c, &next),
        };
        if header_changed {
            self.handles.header();
        }
        if changed {
            self.materialized.take();
            if let Some(old) = self.cached.take() {
                retire_state(old);
            }
        }
        if let Some(w) = w {
            w.u8(RESET);
            put_full(w, &[], &next);
        }
        match &mut self.backing {
            Backing::Full(s) => retire_state(std::mem::replace(s, Arc::new(next))),
            Backing::Compact(c) => {
                c.reset(next.table.columns().to_vec());
                c.missing = next.missing;
                c.population = next.population;
                let mut scratch = Vec::new();
                for row in next.table.rows() {
                    c.push(row.key.as_str(), &row.cells, &mut scratch);
                }
                c.shrink_excess();
            }
        }
        changed
    }

    fn take_delta(&mut self, out: DeltaOut<'_>, daily: bool) -> bool {
        let changes = std::mem::take(&mut self.rows);
        let bulk_sorted = self.bulk_sorted.take();
        let mut singles = std::mem::take(&mut self.cells);
        let missing = self.missing.take().filter(|m| m != self.backing.missing());
        let population = self.population.take().filter(|p| p != self.backing.population());
        let day = (daily && self.day.start.is_none() && !self.day.reset_day).then_some(&mut self.day);
        let changed = match &mut self.backing {
            Backing::Full(state) => advance(state, &mut self.ids, &mut self.row_keys, &mut self.handles, changes, bulk_sorted, &mut singles, missing, population, day, &mut self.fault, out),
            Backing::Compact(store) => advance_compact(store, &mut self.ids, &mut self.row_keys, &mut self.handles, changes, bulk_sorted, &mut singles, missing, population, day, &mut self.fault, out),
        };
        if changed {
            self.materialized.take();
            if let Some(old) = self.cached.take() {
                retire_state(old);
            }
        } else if let Backing::Compact(store) = &mut self.backing {
            store.tick_quiet();
        }
        self.cells = singles;
        changed
    }

    pub fn state(&self) -> Arc<State> {
        match &self.backing {
            Backing::Full(s) => Arc::clone(s),
            Backing::Compact(_) => Arc::clone(self.cached.get_or_init(|| Arc::new(self.shown().clone()))),
        }
    }

    pub fn shown(&self) -> &State {
        match &self.backing {
            Backing::Full(s) => s,
            Backing::Compact(c) => self.materialized.get_or_init(|| c.materialize()),
        }
    }
}

type Header = (Vec<Column>, Option<Missing>, Population, u64, Option<String>);

impl<K: Ord + Copy + Debug + StateKey> Shown<K> {
    fn pending(&self) -> bool {
        self.fault.is_none() && (!self.rows.is_empty() || self.bulk_sorted.is_some() || !self.cells.is_empty() || self.missing.is_some() || self.population.is_some() || self.reset.is_some())
    }

    fn header(&self) -> Vec<u8> {
        let next = if self.handles.enabled { self.handles.next } else { self.ids.len() as u64 + 1 };
        handover::bytes(|w| {
            w.list(self.backing.columns(), |w, column| column.encode(w));
            put_missing(w, self.backing.missing().as_ref());
            put_population(w, self.backing.population());
            w.u64(next);
            w.opt(&self.fault, |w, fault| w.str(fault));
        })
    }

    fn put_row(&self, at: usize, w: &mut Writer, scratch: &mut Vec<Cell>) {
        self.ids[at].put(w);
        match &self.backing {
            Backing::Full(s) => {
                let row = &s.table.rows()[at];
                w.str(row.key.as_str());
                w.list(&row.cells, |w, cell| cell.encode(w));
            }
            Backing::Compact(c) => {
                w.str(&c.row_key_str(at).expect("row key"));
                c.decode_row(at, scratch);
                w.list(scratch.as_slice(), |w, cell| cell.encode(w));
            }
        }
    }

    pub fn export(&self, part: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        if self.pending() {
            return false;
        }
        out(handover::key(part, 0), self.header().as_slice());
        let mut w = Writer::default();
        match &self.backing {
            Backing::Full(_) => {
                let mut scratch = Vec::new();
                if self.handles.enabled {
                    for (at, &handle) in self.handles.of.iter().enumerate() {
                        w.bytes.clear();
                        self.put_row(at, &mut w, &mut scratch);
                        out(handover::key(part, u128::from(handle)), w.bytes.as_slice());
                    }
                } else {
                    for at in 0..self.ids.len() {
                        w.bytes.clear();
                        self.put_row(at, &mut w, &mut scratch);
                        out(handover::key(part, (at as u128) + 1), w.bytes.as_slice());
                    }
                }
            }
            Backing::Compact(c) => {
                let ids = &self.ids;
                let handles_enabled = self.handles.enabled;
                let handles_of = &self.handles.of;
                c.for_each_row(|at, key, cells| {
                    w.bytes.clear();
                    ids[at].put(&mut w);
                    w.str(key);
                    w.list(cells, |w, cell| cell.encode(w));
                    let handle = if handles_enabled { u128::from(handles_of[at]) } else { (at as u128) + 1 };
                    out(handover::key(part, handle), w.bytes.as_slice());
                });
            }
        }
        true
    }

    pub fn import(&mut self, part: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        if !self.ids.is_empty() || self.pending() || self.handles.next != 1 {
            return Err("a table's shown rows are handed over only into a freshly opened fold".to_owned());
        }
        let mut header: Option<Header> = None;
        let mut rows: Vec<(K, u64, RowKey, Vec<Cell>)> = Vec::new();
        for (low, bytes) in handover::of(records, part) {
            if low == 0 {
                if header.is_some() {
                    return Err("the handed-over table holds two headers".to_owned());
                }
                header = Some(handover::read("table header", bytes, |r| {
                    let columns = r.list(Column::decode)?;
                    let missing = take_missing(r)?;
                    let population = take_population(r)?;
                    let next = r.u64()?;
                    let fault = r.opt(|r| r.str().map(|fault| fault.to_string()))?;
                    Ok((columns, missing, population, next, fault))
                })?);
                continue;
            }
            let handle = u64::try_from(low).map_err(|_| format!("a handed-over row's handle {low} is out of range"))?;
            let (id, key, cells) = handover::read("table row", bytes, |r| Ok((K::take(r)?, RowKey::new(r.str()?), r.list(Cell::decode)?)))?;
            rows.push((id, handle, key, cells));
        }
        let (mut columns, missing, population, next, fault) = header.ok_or_else(|| "the handed-over table holds no header".to_owned())?;
        for column in &mut columns {
            if let Some(fresh) = self.backing.columns().iter().find(|fresh| fresh.key == column.key) {
                column.label = Arc::clone(&fresh.label);
            }
        }
        rows.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let width = columns.len();
        let mut ids: Vec<K> = Vec::with_capacity(rows.len());
        let mut of = Vec::with_capacity(rows.len());
        let mut handles = std::collections::HashSet::with_capacity(rows.len());
        self.row_keys.clear_for(rows.len());
        let mut seen_keys: HashSet<RowKey, FastHash> = HashSet::with_capacity_and_hasher(rows.len(), FastHash);
        match &mut self.backing {
            Backing::Full(state) => {
                let mut table = Table::new(columns);
                for (id, handle, key, cells) in rows {
                    if ids.last() == Some(&id) {
                        return Err(format!("the handed-over table holds row {id:?} twice"));
                    }
                    if handle >= next || !handles.insert(handle) {
                        return Err(format!("the handed-over row {id:?} has handle {handle}, which is taken or not yet given out"));
                    }
                    if cells.len() != width {
                        return Err(format!("the handed-over row {id:?} holds {} cells for {width} columns", cells.len()));
                    }
                    if !seen_keys.insert(key.clone()) {
                        return Err(format!("the handed-over row {id:?} shows a key another row already shows"));
                    }
                    self.row_keys.insert(key_hash(key.as_str()));
                    table.push(key, cells).map_err(|_| format!("the handed-over row {id:?} shows a key another row already shows"))?;
                    ids.push(id);
                    of.push(handle);
                }
                table.clear_index();
                retire_state(std::mem::replace(state, Arc::new(State { table, missing, population })));
            }
            Backing::Compact(store) => {
                store.reset(columns);
                store.missing = missing;
                store.population = population;
                let mut scratch = Vec::new();
                for (id, handle, key, cells) in rows {
                    if ids.last() == Some(&id) {
                        return Err(format!("the handed-over table holds row {id:?} twice"));
                    }
                    if handle >= next || !handles.insert(handle) {
                        return Err(format!("the handed-over row {id:?} has handle {handle}, which is taken or not yet given out"));
                    }
                    if cells.len() != width {
                        return Err(format!("the handed-over row {id:?} holds {} cells for {width} columns", cells.len()));
                    }
                    if !seen_keys.insert(key.clone()) {
                        return Err(format!("the handed-over row {id:?} shows a key another row already shows"));
                    }
                    self.row_keys.insert(key_hash(key.as_str()));
                    store.push(key.as_str(), &cells, &mut scratch);
                    ids.push(id);
                    of.push(handle);
                }
                store.shrink_excess();
            }
        }
        drop(seen_keys);
        self.materialized = std::sync::OnceLock::new();
        self.cached = std::sync::OnceLock::new();
        self.bulk_sorted = None;
        self.ids = ids;
        self.handles = Handles { enabled: true, of, next, told: None };
        self.fault = fault;
        self.day.began(0);
        self.day.missing.clone_from(self.backing.missing());
        self.day.population.clone_from(self.backing.population());
        self.day.start = None;
        self.day.reset_day = true;
        Ok(())
    }

    pub fn changed(&mut self, part: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.handles.ensure(self.ids.len());
        let (mark, faulted) = (self.handles.next, self.fault.is_some());
        let Some(told) = self.handles.told.replace(Told { set: Vec::new(), gone: Vec::new(), header: false, mark, faulted }) else {
            return false;
        };
        if told.header || told.faulted != faulted {
            out(handover::key(part, 0), Some(self.header().as_slice()));
        }
        for handle in told.gone {
            out(handover::key(part, u128::from(handle)), None);
        }
        let mut set = told.set;
        if set.len() > 1 {
            set.sort_unstable();
            set.dedup();
        }
        let mut w = Writer::default();
        let mut scratch = Vec::new();
        let mut cursor = 0usize;
        for id in set {
            let hit = if self.ids.get(cursor) == Some(&id) {
                Ok(0)
            } else if self.ids.get(cursor + 1) == Some(&id) {
                Ok(1)
            } else {
                self.ids[cursor..].binary_search(&id)
            };
            if let Ok(rel) = hit {
                let at = cursor + rel;
                cursor = at + 1;
                w.bytes.clear();
                self.put_row(at, &mut w, &mut scratch);
                out(handover::key(part, u128::from(self.handles.of[at])), Some(w.bytes.as_slice()));
            }
        }
        true
    }
}
