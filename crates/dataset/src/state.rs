use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use widget_core::model::{Cell, Codec, CodecError, Column, Model as _, Reader, Row, RowKey, Table, TableDelta, Writer};
use widget_core::{Fixed, Reason, Value};

use crate::rows::Population;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct State {
    pub table: Table,
    pub missing: Option<Arc<str>>,
    pub population: Population,
}

impl State {
    pub fn new(table: Table) -> Self {
        Self { table, missing: None, population: Population::default() }
    }

    pub fn refused(columns: &Table, reason: impl Into<Arc<str>>) -> Self {
        Self { table: Table::new(columns.columns().to_vec()), missing: Some(reason.into()), population: Population::default() }
    }

    pub fn with_missing(table: Table, reason: impl Into<Arc<str>>) -> Self {
        Self { table, missing: Some(reason.into()), population: Population::default() }
    }
}

const MISSING: u8 = 1;
const POPULATION: u8 = 4;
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
    put_population(w, &state.population);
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

fn take_full(r: &mut Reader<'_>) -> Result<State, CodecError> {
    let columns = r.list(Column::decode)?;
    let width = columns.len();
    let mut table = Table::new(columns);
    let mut known = Vec::new();
    for _ in 0..r.usize()? {
        let row = take_row(r, &mut known, width)?;
        table.push(row.key, row.cells).map_err(|_| CodecError::BadNumber)?;
    }
    let missing = r.opt(Reader::str)?;
    Ok(State { table, missing, population: take_population(r)? })
}

struct Delta<'a> {
    missing: Option<Option<&'a Arc<str>>>,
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
        let mut seen = Seen::new();
        w.u8(if self.missing.is_some() { MISSING } else { 0 } | if self.population.is_some() { POPULATION } else { 0 });
        if let Some(missing) = self.missing {
            w.opt(&missing, |w, m| w.str(m));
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
    if flags & POPULATION != 0 {
        state.population = take_population(&mut r)?;
    }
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
    state.table.change(&TableDelta { reset: None, removed, inserted, cells, moves }).map_err(|_| CodecError::BadNumber)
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
    ids: Vec<K>,
    pending: BTreeMap<K, Option<(RowKey, Vec<Cell>)>>,
    missing: Option<Option<Arc<str>>>,
    population: Option<Population>,
    reset: Option<Vec<Column>>,
    day: State,
    day_ids: Vec<K>,
    day_touched: BTreeSet<K>,
    day_reset: bool,
}

fn advance<K: Ord + Copy>(base: &mut State, ids: &mut Vec<K>, changes: impl IntoIterator<Item = (K, Option<(RowKey, Vec<Cell>)>)>, missing: Option<Option<Arc<str>>>, population: Option<Population>, w: &mut Writer) -> bool {
    let rows = base.table.rows();
    let mut removed: Vec<usize> = Vec::new();
    let mut inserted: Vec<(K, RowKey, Vec<Cell>)> = Vec::new();
    let mut changed: Vec<(usize, usize, Cell)> = Vec::new();
    for (id, want) in changes {
        match (ids.binary_search(&id), want) {
            (Err(_), None) => {}
            (Ok(at), None) => removed.push(at),
            (Err(_), Some((key, cells))) => inserted.push((id, key, cells)),
            (Ok(at), Some((key, cells))) if rows[at].key != key => {
                removed.push(at);
                inserted.push((id, key, cells));
            }
            (Ok(at), Some((_, cells))) => {
                for (column, (cell, old)) in cells.into_iter().zip(&rows[at].cells).enumerate() {
                    if *old != cell {
                        changed.push((at, column, cell));
                    }
                }
            }
        }
    }
    let gone_before = |at: usize| removed.partition_point(|&r| r < at);
    let new_before = |id: &K| inserted.partition_point(|(other, ..)| other < id);
    let placed: Vec<usize> = inserted
        .iter()
        .enumerate()
        .map(|(i, (id, ..))| {
            let older = ids.partition_point(|other| other < id);
            older - gone_before(older) + i
        })
        .collect();
    let cells: Vec<(usize, usize, &Cell, &Cell)> = changed.iter().map(|(at, column, cell)| (at - gone_before(*at) + new_before(&ids[*at]), *column, &rows[*at].cells[*column], cell)).collect();
    let delta = Delta {
        missing: missing.as_ref().map(Option::as_ref),
        population: population.as_ref(),
        removed: removed.clone(),
        inserted: inserted.iter().zip(&placed).map(|((_, key, cells), &at)| (at, key, cells.as_slice())).collect(),
        cells,
    };
    if delta.is_empty() {
        return false;
    }
    delta.encode(w);
    if removed.is_empty() && inserted.is_empty() {
        if let Some(missing) = missing {
            base.missing = missing;
        }
        if let Some(population) = population {
            base.population = population;
        }
        for (at, column, cell) in changed {
            base.table.set(at, column, cell);
        }
        return true;
    }
    let table = TableDelta {
        reset: None,
        removed: removed.iter().map(|&at| rows[at].key.clone()).collect(),
        inserted: inserted.iter().map(|(_, key, cells)| Row { key: key.clone(), cells: cells.clone() }).collect(),
        cells: changed.iter().map(|(at, column, cell)| (rows[*at].key.clone(), u32::try_from(*column).unwrap_or(u32::MAX), cell.clone())).collect(),
        moves: inserted.iter().zip(&placed).map(|((_, key, _), &at)| (key.clone(), u32::try_from(at).unwrap_or(u32::MAX))).collect(),
    };
    if !removed.is_empty() || !inserted.is_empty() {
        crate::fold::visit(ids.len());
        let mut gone = removed.iter().peekable();
        let mut kept = ids.iter().enumerate().filter_map(|(at, &id)| if gone.next_if(|&&r| r == at).is_some() { None } else { Some(id) }).peekable();
        let mut added = inserted.iter().map(|(id, ..)| *id).peekable();
        let mut next = Vec::with_capacity(ids.len() - removed.len() + inserted.len());
        loop {
            match (kept.peek(), added.peek()) {
                (Some(a), Some(b)) if a < b => next.extend(kept.next()),
                (Some(_), Some(_)) | (None, Some(_)) => next.extend(added.next()),
                (Some(_), None) => next.extend(kept.next()),
                (None, None) => break,
            }
        }
        *ids = next;
    }
    if let Some(missing) = missing {
        base.missing = missing;
    }
    if let Some(population) = population {
        base.population = population;
    }
    let applied = base.table.change(&table);
    debug_assert!(applied.is_ok(), "a fold's own delta applies to its shown state");
    true
}

impl<K: Ord + Copy> Shown<K> {
    pub fn new(columns: Vec<Column>) -> Self {
        let state = State::new(Table::new(columns));
        Self { day: state.clone(), state, ids: Vec::new(), pending: BTreeMap::new(), missing: None, population: None, reset: None, day_ids: Vec::new(), day_touched: BTreeSet::new(), day_reset: false }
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

    pub fn clear(&mut self) {
        crate::fold::visit(self.ids.len());
        self.pending.clear();
        self.pending.extend(self.ids.iter().map(|&id| (id, None)));
    }

    pub fn ids(&self) -> impl Iterator<Item = K> + '_ {
        self.ids.iter().copied()
    }

    pub fn populate(&mut self, population: Population) {
        let held = self.population.as_ref().unwrap_or(&self.state.population);
        if *held != population {
            self.population = Some(population);
        }
    }

    pub fn refuse(&mut self, missing: Option<Arc<str>>) {
        let held = self.missing.as_ref().map_or(&self.state.missing, |m| m);
        if *held != missing {
            self.missing = Some(missing);
        }
    }

    pub fn reset(&mut self, columns: Vec<Column>) {
        if self.reset.is_none() && columns == self.state.table.columns() {
            return;
        }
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

    pub fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        let mut w = Writer { bytes: std::mem::take(out) };
        let changed = if std::mem::take(&mut self.day_reset) {
            crate::fold::visit(self.ids.len());
            let changed = self.day != self.state;
            self.day = self.state.clone();
            self.day_ids.clone_from(&self.ids);
            self.day_touched.clear();
            w.u8(RESET);
            put_full(&mut w, &self.day);
            changed
        } else {
            let touched = std::mem::take(&mut self.day_touched);
            crate::fold::visit(touched.len());
            match self.day_cells(&touched, &mut w) {
                Some(changed) => changed,
                None => {
                    let rows = self.state.table.rows();
                    let changes: Vec<(K, Option<(RowKey, Vec<Cell>)>)> = touched.into_iter().map(|id| (id, self.ids.binary_search(&id).ok().map(|at| (rows[at].key.clone(), rows[at].cells.clone())))).collect();
                    let missing = (self.day.missing != self.state.missing).then(|| self.state.missing.clone());
                    let population = (self.day.population != self.state.population).then(|| self.state.population.clone());
                    advance(&mut self.day, &mut self.day_ids, changes, missing, population, &mut w)
                }
            }
        };
        *out = w.bytes;
        changed
    }

    fn day_cells(&mut self, touched: &BTreeSet<K>, w: &mut Writer) -> Option<bool> {
        let (rows, day_rows) = (self.state.table.rows(), self.day.table.rows());
        let mut cells: Vec<(usize, usize, &Cell, &Cell)> = Vec::new();
        for id in touched {
            match (self.day_ids.binary_search(id), self.ids.binary_search(id)) {
                (Err(_), Err(_)) => {}
                (Ok(day), Ok(now)) if day_rows[day].key == rows[now].key => {
                    for (column, (old, new)) in day_rows[day].cells.iter().zip(&rows[now].cells).enumerate() {
                        if old != new {
                            cells.push((day, column, old, new));
                        }
                    }
                }
                _ => return None,
            }
        }
        let missing = (self.day.missing != self.state.missing).then_some(self.state.missing.as_ref());
        let population = (self.day.population != self.state.population).then_some(&self.state.population);
        let delta = Delta { missing, population, removed: Vec::new(), inserted: Vec::new(), cells };
        if delta.is_empty() {
            return Some(false);
        }
        delta.encode(w);
        let changed: Vec<(usize, usize, Cell)> = delta.cells.iter().map(|&(at, column, _, new)| (at, column, new.clone())).collect();
        let (missing, population) = (delta.missing.map(|m| m.cloned()), delta.population.cloned());
        if let Some(missing) = missing {
            self.day.missing = missing;
        }
        if let Some(population) = population {
            self.day.population = population;
        }
        for (at, column, cell) in changed {
            self.day.table.set(at, column, cell);
        }
        Some(true)
    }

    fn take_reset(&mut self, columns: Vec<Column>, w: &mut Writer) -> bool {
        let missing = self.missing.take().unwrap_or_else(|| self.state.missing.clone());
        let mut table = Table::new(columns);
        self.ids.clear();
        crate::fold::visit(self.pending.len());
        for (id, row) in std::mem::take(&mut self.pending) {
            if let Some((key, cells)) = row
                && table.push(key, cells).is_ok()
            {
                self.ids.push(id);
            }
        }
        let population = self.population.take().unwrap_or_else(|| self.state.population.clone());
        let next = State { table, missing, population };
        let changed = next != self.state;
        self.state = next;
        self.day_reset = true;
        w.u8(RESET);
        put_full(w, &self.state);
        changed
    }

    fn take_delta(&mut self, w: &mut Writer) -> bool {
        let pending = std::mem::take(&mut self.pending);
        crate::fold::visit(pending.len());
        self.day_touched.extend(pending.keys().copied());
        let missing = self.missing.take().filter(|m| *m != self.state.missing);
        let population = self.population.take().filter(|p| *p != self.state.population);
        advance(&mut self.state, &mut self.ids, pending, missing, population, w)
    }

    pub fn state(&self) -> Arc<State> {
        Arc::new(self.state.clone())
    }

    pub fn shown(&self) -> &State {
        &self.state
    }
}
