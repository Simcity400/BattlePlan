use std::collections::HashMap;
use std::sync::OnceLock;

use recording::{AliveAt, Cell as Read, ColumnAt, LogAt, Sampled, Scalar, Standing};
use replay_columnar::{manifest::Status, state::Kind};
use replay_data::{Hour, rows::TableId, scope::CaptureMode};

use super::{ABSENT, Bits, Cells, Column, Keys, Mirror, mark};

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
    sampled.map(|sampled| match sampled {
        Sampled::Hour(hour) => hour,
        Sampled::PerOwner { at, .. } => at,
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
