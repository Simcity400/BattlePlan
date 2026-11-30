use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use widget_core::model::{Cell, Codec, CodecError, Column, Model as _, Reader, Row, RowKey, Table, TableDelta, Writer};
use widget_core::{Fixed, Value};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub table: Table,
    pub missing: Option<Arc<str>>,
}

impl State {
    pub fn new(table: Table) -> Self {
        Self { table, missing: None }
    }

    pub fn refused(columns: &Table, reason: impl Into<Arc<str>>) -> Self {
        Self { table: Table::new(columns.columns().to_vec()), missing: Some(reason.into()) }
    }
}

const MISSING: u8 = 1;
const RESET: u8 = 2;

type Seen = HashMap<Cell, usize>;

fn put_cell(w: &mut Writer, seen: &mut Seen, cell: &Cell) {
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
                seen.insert(other.clone(), next);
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

fn put_change(w: &mut Writer, seen: &mut Seen, old: &Cell, new: &Cell) {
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

fn put_row(w: &mut Writer, seen: &mut Seen, key: &RowKey, cells: &[Cell]) {
    w.str(key.as_str());
    for cell in cells {
        put_cell(w, seen, cell);
    }
}

fn take_row(r: &mut Reader<'_>, known: &mut Vec<Cell>, width: usize) -> Result<Row, CodecError> {
    let key = RowKey::new(r.str()?);
    let cells = (0..width).map(|_| take_cell(r, known)).collect::<Result<_, _>>()?;
    Ok(Row { key, cells })
}

fn put_full(w: &mut Writer, state: &State) {
    let mut seen = Seen::new();
    w.list(state.table.columns(), |w, c| c.encode(w));
    w.usize(state.table.len());
    for row in state.table.rows() {
        put_row(w, &mut seen, &row.key, &row.cells);
    }
    w.opt(&state.missing, |w, m| w.str(m));
}

fn take_full(r: &mut Reader<'_>) -> Result<State, CodecError> {
    let columns = r.list(Column::decode)?;
    let width = columns.len();
    let mut table = Table::new(columns);
    let mut known = Vec::new();
    for _ in 0..r.usize()? {
        let row = take_row(r, &mut known, width)?;
        table.push(row.key, row.cells).map_err(|_| CodecError::BadNumber)?;
    }
    Ok(State { table, missing: r.opt(Reader::str)? })
}

struct Delta<'a> {
    missing: Option<Option<&'a Arc<str>>>,
    removed: Vec<usize>,
    inserted: Vec<(&'a RowKey, &'a [Cell])>,
    cells: Vec<(usize, usize, &'a Cell, &'a Cell)>,
}

impl Delta<'_> {
    fn is_empty(&self) -> bool {
        self.missing.is_none() && self.removed.is_empty() && self.inserted.is_empty() && self.cells.is_empty()
    }

    fn encode(&self, w: &mut Writer) {
        let mut seen = Seen::new();
        w.u8(if self.missing.is_some() { MISSING } else { 0 });
        if let Some(missing) = self.missing {
            w.opt(&missing, |w, m| w.str(m));
        }
        w.usize(self.removed.len());
        let mut last = 0;
        for &at in &self.removed {
            w.usize(at - last);
            last = at;
        }
        w.usize(self.inserted.len());
        for (key, cells) in &self.inserted {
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

fn after_removal(removed: &[usize], at: usize) -> usize {
    at - removed.partition_point(|&r| r < at)
}

fn next_cells<'a>(old: &'a [Cell], new: &'a [Cell]) -> impl Iterator<Item = (usize, (&'a Cell, &'a Cell))> {
    old.iter().zip(new).enumerate().filter(|(_, (a, b))| a != b)
}

fn diff<'a>(base: &'a State, next: &'a State) -> Option<Delta<'a>> {
    if base.table.columns() != next.table.columns() {
        return None;
    }
    let mut removed: Vec<usize> = base.table.rows().iter().enumerate().filter(|(_, r)| next.table.position(&r.key).is_none()).map(|(i, _)| i).collect();
    removed.sort_unstable();
    let kept = base.table.len() - removed.len();
    let mut inserted = Vec::new();
    let mut cells = Vec::new();
    for (at, row) in next.table.rows().iter().enumerate() {
        match base.table.position(&row.key) {
            Some(was) if after_removal(&removed, was) == at => {
                for (column, (a, b)) in next_cells(&base.table.rows()[was].cells, &row.cells) {
                    cells.push((at, column, a, b));
                }
            }
            Some(_) => return None,
            None if at >= kept => inserted.push((&row.key, row.cells.as_slice())),
            None => return None,
        }
    }
    let missing = (base.missing != next.missing).then_some(next.missing.as_ref());
    Some(Delta { missing, removed, inserted, cells })
}

fn apply(state: &mut State, bytes: &[u8]) -> Result<(), CodecError> {
    let mut r = Reader::new(bytes);
    let flags = r.u8()?;
    if flags & RESET != 0 {
        *state = take_full(&mut r)?;
        return if r.is_done() { Ok(()) } else { Err(CodecError::BadNumber) };
    }
    if flags & MISSING != 0 {
        state.missing = r.opt(Reader::str)?;
    }
    let width = state.table.columns().len();
    let mut removed = Vec::new();
    let mut at = 0usize;
    for _ in 0..r.usize()? {
        at = at.checked_add(r.usize()?).ok_or(CodecError::BadNumber)?;
        removed.push(state.table.rows().get(at).ok_or(CodecError::BadNumber)?.key.clone());
    }
    let mut known = Vec::new();
    let inserted = (0..r.usize()?).map(|_| take_row(&mut r, &mut known, width)).collect::<Result<Vec<_>, _>>()?;
    let count = r.usize()?;
    let order: Option<Vec<RowKey>> = (!removed.is_empty() || !inserted.is_empty()).then(|| {
        let gone: std::collections::HashSet<&RowKey> = removed.iter().collect();
        state.table.rows().iter().map(|row| &row.key).filter(|k| !gone.contains(k)).chain(inserted.iter().map(|row| &row.key)).cloned().collect()
    });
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
    state.table.change(&TableDelta { reset: None, removed, inserted, cells, moves: Vec::new() }).map_err(|_| CodecError::BadNumber)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StateCodec;

fn codec_error(_: CodecError) -> timeline::CodecError {
    timeline::CodecError("dataset state does not decode")
}

impl timeline::Codec for StateCodec {
    type State = Arc<State>;

    fn encode_full(&mut self, state: &Arc<State>, out: &mut Vec<u8>) {
        let mut w = Writer { bytes: std::mem::take(out) };
        put_full(&mut w, state);
        *out = w.bytes;
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Arc<State>, timeline::CodecError> {
        let mut r = Reader::new(bytes);
        let state = take_full(&mut r).map_err(codec_error)?;
        if r.is_done() { Ok(Arc::new(state)) } else { Err(timeline::CodecError("dataset state has trailing bytes")) }
    }

    fn encode_delta(&mut self, base: &Arc<State>, new: &Arc<State>, out: &mut Vec<u8>) {
        let mut w = Writer { bytes: std::mem::take(out) };
        match diff(base, new) {
            Some(delta) => delta.encode(&mut w),
            None => {
                w.u8(RESET);
                put_full(&mut w, new);
            }
        }
        *out = w.bytes;
    }

    fn apply_delta(&mut self, state: &mut Arc<State>, delta: &[u8]) -> Result<(), timeline::CodecError> {
        apply(Arc::make_mut(state), delta).map_err(|_| timeline::CodecError("dataset state delta does not apply"))
    }
}

pub struct Shown<K> {
    state: State,
    keys: HashMap<K, RowKey>,
    pending: BTreeMap<K, Option<(RowKey, Vec<Cell>)>>,
    missing: Option<Option<Arc<str>>>,
    reset: Option<Vec<Column>>,
}

impl<K: Ord + std::hash::Hash + Copy> Shown<K> {
    pub fn new(columns: Vec<Column>) -> Self {
        Self { state: State::new(Table::new(columns)), keys: HashMap::new(), pending: BTreeMap::new(), missing: None, reset: None }
    }

    pub fn columns(&self) -> &[Column] {
        self.reset.as_deref().unwrap_or(self.state.table.columns())
    }

    pub fn set(&mut self, id: K, key: RowKey, cells: Vec<Cell>) {
        self.pending.insert(id, Some((key, cells)));
    }

    pub fn remove(&mut self, id: K) {
        self.pending.insert(id, None);
    }

    pub fn ids(&self) -> impl Iterator<Item = K> + '_ {
        self.keys.keys().copied()
    }

    pub fn refuse(&mut self, missing: Option<Arc<str>>) {
        let held = self.missing.as_ref().map_or(&self.state.missing, |m| m);
        if *held != missing {
            self.missing = Some(missing);
        }
    }

    pub fn reset(&mut self, columns: Vec<Column>) {
        self.reset = Some(columns);
    }

    pub fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let mut w = Writer { bytes: std::mem::take(out) };
        let changed = match self.reset.take() {
            Some(columns) => self.take_reset(columns, &mut w),
            None => self.take_delta(&mut w),
        };
        *out = w.bytes;
        changed
    }

    fn take_reset(&mut self, columns: Vec<Column>, w: &mut Writer) -> bool {
        let missing = self.missing.take().unwrap_or_else(|| self.state.missing.clone());
        let mut table = Table::new(columns);
        self.keys.clear();
        for (id, row) in std::mem::take(&mut self.pending) {
            if let Some((key, cells)) = row
                && table.push(key.clone(), cells).is_ok()
            {
                self.keys.insert(id, key);
            }
        }
        let next = State { table, missing };
        let changed = next != self.state;
        self.state = next;
        w.u8(RESET);
        put_full(w, &self.state);
        changed
    }

    fn take_delta(&mut self, w: &mut Writer) -> bool {
        let pending = std::mem::take(&mut self.pending);
        let missing = self.missing.take().filter(|m| *m != self.state.missing);
        let table = &self.state.table;
        let mut removed = Vec::new();
        let mut inserted: Vec<(K, &RowKey, &[Cell])> = Vec::new();
        let mut changed: Vec<(usize, usize, &Cell, &Cell)> = Vec::new();
        for (id, want) in &pending {
            let held = self.keys.get(id).and_then(|key| table.position(key));
            match (held, want) {
                (None, None) => {}
                (Some(at), None) => removed.push(at),
                (None, Some((key, cells))) => inserted.push((*id, key, cells)),
                (Some(at), Some((key, cells))) if table.rows()[at].key != *key => {
                    removed.push(at);
                    inserted.push((*id, key, cells));
                }
                (Some(at), Some((_, cells))) => {
                    for (column, (a, b)) in next_cells(&table.rows()[at].cells, cells) {
                        changed.push((at, column, a, b));
                    }
                }
            }
        }
        removed.sort_unstable();
        changed.sort_unstable_by_key(|&(at, column, ..)| (at, column));
        let cells: Vec<(RowKey, u32, Cell)> = changed.iter().map(|&(at, column, _, cell)| (table.rows()[at].key.clone(), u32::try_from(column).unwrap_or(u32::MAX), cell.clone())).collect();
        let positions = changed.iter().map(|&(at, column, old, cell)| (after_removal(&removed, at), column, old, cell)).collect();
        let delta = Delta { missing: missing.as_ref().map(Option::as_ref), removed, inserted: inserted.iter().map(|&(_, k, c)| (k, c)).collect(), cells: positions };
        if delta.is_empty() {
            return false;
        }
        delta.encode(w);
        let removed_keys: Vec<RowKey> = delta.removed.iter().map(|&at| table.rows()[at].key.clone()).collect();
        let inserted_rows: Vec<Row> = inserted.iter().map(|&(_, key, cells)| Row { key: key.clone(), cells: cells.to_vec() }).collect();
        let gone: std::collections::HashSet<&RowKey> = removed_keys.iter().collect();
        let dropped: Vec<K> = self.keys.iter().filter(|(_, key)| gone.contains(key)).map(|(id, _)| *id).collect();
        for id in dropped {
            self.keys.remove(&id);
        }
        for &(id, key, _) in &inserted {
            self.keys.insert(id, key.clone());
        }
        if let Some(missing) = missing {
            self.state.missing = missing;
        }
        let applied = self.state.table.change(&TableDelta { reset: None, removed: removed_keys, inserted: inserted_rows, cells, moves: Vec::new() });
        debug_assert!(applied.is_ok(), "a fold's own delta applies to its shown state");
        true
    }

    pub fn state(&self) -> Arc<State> {
        Arc::new(self.state.clone())
    }

    pub fn shown(&self) -> &State {
        &self.state
    }
}
