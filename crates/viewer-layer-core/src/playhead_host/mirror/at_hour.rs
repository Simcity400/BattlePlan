use std::collections::HashMap;
use std::io;
use std::sync::OnceLock;

use playhead::changes::{Changes, Written};
use recording::{AliveAt, Born, Cell as Read, ColumnAt, Key, LogAt, Sampled, Scalar, Standing};
use replay_columnar::{manifest::Status, state::Kind, store::Value};
use replay_data::{Hour, rows::TableId, scope::CaptureMode};

use super::{ABSENT, Bits, Cells, Column, Keys, Mirror, mark};

#[derive(Debug, Default)]
pub struct Marks {
    words: Vec<u64>,
    rows: Vec<(u32, Key)>,
}

impl Marks {
    fn marked(&self, ordinal: u32) -> bool {
        self.words.get(ordinal as usize / 64).is_some_and(|word| word & (1 << (ordinal % 64)) != 0)
    }

    fn mark(&mut self, ordinal: u32, key: Key) {
        let word = ordinal as usize / 64;
        if word >= self.words.len() {
            self.words.resize(word + 1, 0);
        }
        if self.words[word] & (1 << (ordinal % 64)) == 0 {
            self.words[word] |= 1 << (ordinal % 64);
            self.rows.push((ordinal, key));
        }
    }

    fn clear(&mut self) {
        for &(ordinal, _) in &self.rows {
            self.words[ordinal as usize / 64] &= !(1 << (ordinal % 64));
        }
        self.rows.clear();
    }

    pub fn bytes(&self) -> usize {
        self.words.capacity() * 8 + self.rows.capacity() * 20
    }
}

pub struct Touched<'t> {
    pub alive: Option<&'t [u32]>,
    pub columns: Vec<Option<&'t [u32]>>,
}

impl<'t> Touched<'t> {
    pub fn of(alive: &'t AliveAt<'_>, columns: &'t [ColumnAt<'_>], since: Hour) -> Self {
        Self { alive: alive.keys.touched_since(since), columns: columns.iter().map(|column| column.values.touched_since(since)).collect() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visited {
    pub rows: u64,
    pub cells: u64,
    pub held: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Number,
    Text,
    List,
}

fn shape(kind: Option<Kind>) -> Shape {
    match kind {
        Some(Kind::Bytes) => Shape::Text,
        Some(Kind::U32List | Kind::U64List | Kind::Opaque) => Shape::List,
        _ => Shape::Number,
    }
}

#[derive(Debug, Default)]
pub struct Names {
    ids: HashMap<Box<[u8]>, u32, Keys>,
}

impl Names {
    pub fn id(&mut self, text: &[u8]) -> u32 {
        if let Some(&id) = self.ids.get(text) {
            return id;
        }
        let id = u32::try_from(self.ids.len()).unwrap_or(u32::MAX);
        self.ids.insert(text.into(), id);
        id
    }

    pub fn bytes(&self) -> usize {
        self.ids.keys().map(|text| text.len() + 40).sum()
    }
}

fn bits(scalar: &Scalar<'_>) -> u64 {
    match *scalar {
        Scalar::Int(value) => value as u64,
        Scalar::Uint(value) => value,
        Scalar::Bool(value) => u64::from(value),
        Scalar::Bytes(_) => 0,
    }
}

fn sampled_hour(sampled: Option<Sampled>) -> Option<Hour> {
    sampled.and_then(|sampled| match sampled {
        Sampled::Hour(hour) => Some(hour),
        Sampled::Unread => None,
        Sampled::PerOwner { at, .. } => Some(at),
    })
}

impl Mirror {
    pub(crate) fn at_hour(table: TableId, kinds: &[Kind], columns: &[usize], watched: &[usize], keyed: bool, capture: Option<CaptureMode>) -> Self {
        let mut position = vec![ABSENT; kinds.len()];
        let mut held = Vec::with_capacity(columns.len());
        for &index in columns.iter().filter(|&&index| index < kinds.len()) {
            if position[index] != ABSENT {
                continue;
            }
            position[index] = held.len() as u16;
            held.push(Column { index, cells: Cells::new(kinds[index]), missing: None, unrecorded: None, lists: 0 });
        }
        let text = held.iter().any(|column| kinds[column.index] == Kind::Bytes);
        let watched = watched.iter().copied().filter(|&column| position.get(column) == Some(&ABSENT)).collect();
        Self {
            table: table.index(),
            columns: held,
            position,
            watched,
            live: Bits::default(),
            keys: keyed.then(Vec::new),
            index: OnceLock::new(),
            text,
            texts: HashMap::default(),
            texts_bytes: 0,
            status: (Status::NotRecorded, None),
            reason: None,
            capture,
            format: replay_data::FORMAT_VERSION,
            head: None,
            gap: false,
            refused: 0,
            #[cfg(any(test, feature = "test-support"))]
            moved: 0,
            listed: None,
            rows_from: None,
        }
    }

    pub(crate) fn held_columns(&self) -> impl Iterator<Item = usize> + '_ {
        self.columns.iter().map(|column| column.index)
    }

    fn empty_rows(&mut self) {
        self.rows_from = None;
        self.live.0.iter_mut().for_each(|word| *word = 0);
        if let Some(index) = self.index.get_mut() {
            index.clear();
        }
    }

    pub(crate) fn fill_gap(&mut self, hour: Hour) {
        self.empty_rows();
        (self.gap, self.head, self.reason) = (true, Some(hour), None);
    }

    pub(crate) fn fill_refused(&mut self, why: &str, hour: Hour, names: &mut Names) {
        self.empty_rows();
        let reason = names.id(why.as_bytes());
        (self.gap, self.head) = (false, Some(hour));
        self.status = (Status::Unavailable { reason }, None);
        self.reason = Some((reason, why.into()));
    }

    fn fill_standing(&mut self, standing: &Standing, sampled: Option<Hour>, names: &mut Names) {
        let status = match standing {
            Standing::Complete => Status::Complete,
            Standing::Truncated { missing } => Status::Truncated { missing: *missing },
            Standing::NotRecorded(_) => Status::NotRecorded,
            Standing::Unavailable(why) | Standing::Withheld(why) => {
                let reason = names.id(why.as_bytes());
                if self.reason.as_ref().is_none_or(|(held, _)| *held != reason) {
                    self.reason = Some((reason, Box::from(&**why)));
                }
                Status::Unavailable { reason }
            }
        };
        if !matches!(status, Status::Unavailable { .. }) {
            self.reason = None;
        }
        self.status = (status, sampled);
    }

    pub(crate) fn fill_standing_in(&mut self, standing: &Standing, hour: Hour, names: &mut Names) -> Option<Hour> {
        let from = self.rows_from.filter(|_| !self.gap);
        if from.is_none() {
            self.empty_rows();
        }
        self.fill_standing(standing, None, names);
        (self.gap, self.head) = (false, Some(hour));
        from
    }

    pub(crate) fn steps_from(&self) -> bool {
        !self.gap && self.head.is_some() && matches!(self.status.0, Status::Complete | Status::NotRecorded | Status::Unavailable { .. })
    }

    pub(crate) fn reached(&mut self, hour: Hour) {
        if !self.gap && self.status.0 == Status::Complete {
            self.rows_from = Some(hour);
        }
    }

    pub(crate) fn stands_as(&self, standing: &Standing, names: &mut Names) -> bool {
        match (standing, self.status.0) {
            (Standing::Complete, Status::Complete) | (Standing::NotRecorded(_), Status::NotRecorded) => true,
            (Standing::Unavailable(why) | Standing::Withheld(why), Status::Unavailable { reason }) => names.id(why.as_bytes()) == reason,
            _ => false,
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the table's kinds, its answers at the hour, what each lane move touched, the span and the shared text and mark tables are one step")]
    pub(crate) fn step(&self, kinds: &[Kind], alive: &AliveAt<'_>, columns: &[ColumnAt<'_>], touched: &Touched<'_>, from: Hour, hour: Hour, names: &mut Names, marks: &mut Marks) -> io::Result<(Changes, Visited)> {
        let mut made = Changes::made(self.table, hour);
        let mut visited = Visited { held: self.live.count() as u64, ..Visited::default() };
        if !matches!(alive.standing, Standing::Complete) {
            return Ok((made, visited));
        }
        if columns.len() != self.columns.len() || touched.columns.len() != columns.len() {
            return Err(io::Error::other(format!("{:?} was answered {} columns for the {} it holds", self.table(), columns.len(), self.columns.len())));
        }
        let sampled = sampled_hour(columns.first().and_then(|column| column.sampled));
        if sampled != self.status.1 {
            made.restate(self.status.0, sampled);
        }
        marks.clear();
        let slots = alive.keys.ordinals().max(self.live.0.len() * 64) as u32;
        let liveness = |ordinal: u32, made: &mut Changes, marks: &mut Marks| {
            let now = alive.keys.born(ordinal);
            let was = self.live.get(ordinal as usize);
            let key = alive.keys.key(ordinal);
            match (was, now, key) {
                (false, Some(_), Some(key)) => {
                    made.born(hour, ordinal, key);
                    marks.mark(ordinal, key);
                }
                (true, None, Some(key)) => made.died(hour, ordinal, key),
                (true, Some(Born::At(at)), Some(key)) if at > from => {
                    made.died(hour, ordinal, key);
                    made.born(hour, ordinal, key);
                    marks.mark(ordinal, key);
                }
                _ => {}
            }
        };
        match touched.alive {
            Some(ordinals) => {
                let mut seen: Vec<u32> = ordinals.to_vec();
                seen.sort_unstable();
                seen.dedup();
                visited.rows += seen.len() as u64;
                for ordinal in seen {
                    liveness(ordinal, &mut made, marks);
                }
            }
            None => {
                visited.rows += u64::from(slots);
                for ordinal in 0..slots {
                    liveness(ordinal, &mut made, marks);
                }
            }
        }
        for ((column, answer), touched) in self.columns.iter().zip(columns).zip(&touched.columns) {
            let shape = shape(kinds.get(column.index).copied());
            let mut written = Written::made(column.index, kinds.get(column.index).copied().unwrap_or(Kind::U64));
            let mut put = |ordinal: u32, compare: bool, made: &mut Changes, visited: &mut Visited| -> io::Result<()> {
                visited.cells += 1;
                let cell = answer.values.at(ordinal);
                let value = match (&cell, shape) {
                    (Read::Value(Scalar::Bytes(bytes)), Shape::Text) => {
                        let id = names.id(bytes);
                        if !self.texts.contains_key(&id) {
                            made.name(id, bytes);
                        }
                        Value::Text(id)
                    }
                    (Read::Value(Scalar::Bytes(bytes)), Shape::List) => Value::List(&bytes[..]),
                    (Read::Value(Scalar::Bytes(_)), Shape::Number) => Value::Unrecorded,
                    (Read::Value(_), Shape::List) => Value::List(&[]),
                    (Read::Value(scalar), _) => Value::Number(bits(scalar)),
                    (Read::Missing(_), _) => Value::Missing,
                    (Read::Unrecorded | Read::Absent, _) => Value::Unrecorded,
                };
                if !(compare && column.holds(ordinal as usize, &value)) {
                    written.put(ordinal, value)?;
                }
                Ok(())
            };
            for &(ordinal, _) in &marks.rows {
                put(ordinal, false, &mut made, &mut visited)?;
            }
            let live = |ordinal: u32| alive.keys.born(ordinal).is_some() && !marks.marked(ordinal);
            match touched {
                Some(ordinals) => {
                    let mut seen: Vec<u32> = ordinals.iter().copied().filter(|&ordinal| live(ordinal)).collect();
                    seen.sort_unstable();
                    seen.dedup();
                    for ordinal in seen {
                        put(ordinal, true, &mut made, &mut visited)?;
                    }
                }
                None => {
                    for ordinal in (0..alive.keys.ordinals() as u32).filter(|&ordinal| live(ordinal)) {
                        put(ordinal, true, &mut made, &mut visited)?;
                    }
                }
            }
            made.written(written);
        }
        Ok((made, visited))
    }

    pub(crate) fn fill(&mut self, kinds: &[Kind], alive: &AliveAt<'_>, columns: &[ColumnAt<'_>], hour: Hour, names: &mut Names) {
        let sampled = sampled_hour(columns.first().and_then(|column| column.sampled));
        self.fill_standing(&alive.standing, sampled, names);
        (self.gap, self.head, self.rows_from) = (false, Some(hour), Some(hour));
        let slots = alive.keys.ordinals();
        let words = slots.div_ceil(64);
        self.live.0.clear();
        self.live.0.resize(words, 0);
        let unread = |ordinal: u32| columns.first().is_some_and(|column| !column.values.read(ordinal));
        for ordinal in 0..slots {
            if alive.keys.born(ordinal as u32).is_some() && !unread(ordinal as u32) {
                self.live.set(ordinal, true);
            }
        }
        if let Some(keys) = &mut self.keys {
            keys.clear();
            keys.resize(slots, 0);
            for ordinal in self.live.ones() {
                keys[ordinal as usize] = alive.keys.key(ordinal).unwrap_or(0);
            }
            if let Some(index) = self.index.get_mut() {
                index.clear();
                index.extend(self.live.ones().map(|slot| (keys[slot as usize], slot)));
            }
        }
        let Mirror { columns: held, live, texts, texts_bytes, .. } = self;
        for (column, answer) in held.iter_mut().zip(columns) {
            let text = kinds.get(column.index) == Some(&Kind::Bytes);
            column.cells.grow(slots);
            for bits in [&mut column.missing, &mut column.unrecorded].into_iter().flatten() {
                bits.0.iter_mut().for_each(|word| *word = 0);
            }
            let mut put = Put { column, text, names: &mut *names, texts: &mut *texts, texts_bytes: &mut *texts_bytes };
            for slot in live.ones() {
                put.cell(slot as usize, &answer.values.at(slot));
            }
        }
    }

    pub(crate) fn fill_log(&mut self, kinds: &[Kind], log: &LogAt, hour: Hour, names: &mut Names) {
        self.fill_standing(&log.standing, None, names);
        (self.gap, self.head, self.rows_from) = (false, Some(hour), Some(hour));
        let slots = log.rows.len();
        self.live.0.clear();
        self.live.0.resize(slots.div_ceil(64), 0);
        for slot in 0..slots {
            self.live.set(slot, true);
        }
        if let Some(keys) = &mut self.keys {
            keys.clear();
            keys.extend(log.rows.iter().map(|row| row.key));
            if let Some(index) = self.index.get_mut() {
                index.clear();
                index.extend(keys.iter().enumerate().map(|(slot, &key)| (key, slot as u32)));
            }
        }
        let Mirror { columns: held, texts, texts_bytes, .. } = self;
        for column in held.iter_mut() {
            let text = kinds.get(column.index) == Some(&Kind::Bytes);
            let at = column.index;
            column.cells.grow(slots);
            for bits in [&mut column.missing, &mut column.unrecorded].into_iter().flatten() {
                bits.0.iter_mut().for_each(|word| *word = 0);
            }
            let mut put = Put { column, text, names: &mut *names, texts: &mut *texts, texts_bytes: &mut *texts_bytes };
            for slot in 0..slots {
                put.cell(slot, log.cells.get(slot * log.columns + at).unwrap_or(&Read::Unrecorded));
            }
        }
    }
}

struct Put<'a> {
    column: &'a mut Column,
    text: bool,
    names: &'a mut Names,
    texts: &'a mut HashMap<u32, Box<[u8]>, Keys>,
    texts_bytes: &'a mut usize,
}

impl Put<'_> {
    fn cell(&mut self, at: usize, read: &Read<'_>) {
        let Column { cells, missing, unrecorded, lists, .. } = &mut *self.column;
        match read {
            Read::Value(scalar) => match (&mut *cells, scalar) {
                (Cells::Lists(held), Scalar::Bytes(bytes)) => {
                    let cell = &mut held[at];
                    *lists -= cell.capacity();
                    cell.clear();
                    cell.extend_from_slice(bytes);
                    *lists += cell.capacity();
                }
                (Cells::Lists(held), _) => held[at].clear(),
                (cells, Scalar::Bytes(bytes)) if self.text => {
                    let id = self.names.id(bytes);
                    cells.put(at, u64::from(id));
                    if let std::collections::hash_map::Entry::Vacant(slot) = self.texts.entry(id) {
                        *self.texts_bytes += bytes.len() + 40;
                        slot.insert(Box::from(&**bytes));
                    }
                }
                (_, Scalar::Bytes(_)) => mark(unrecorded, at, true),
                (cells, scalar) => cells.put(at, bits(scalar)),
            },
            Read::Missing(_) => mark(missing, at, true),
            Read::Unrecorded | Read::Absent => mark(unrecorded, at, true),
        }
    }
}
