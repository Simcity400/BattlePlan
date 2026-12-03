use std::io;

use recording_format::cell::OPTIONAL_NONE;
use recording_format::{Cell, LexiconWriter, Ordinal, RunWriter, Shape, Standing};
use replay_columnar::manifest::Status;
use replay_columnar::state::Kind as Held;
use replay_columnar::store::{Store, Strings, TableView, Value};

use crate::spec::Recorded;

pub const NOT_READ: &str = "the collector did not read this table this hour";

const NONE: Ordinal = Ordinal::MAX;

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub fn cell<'a>(kind: Held, value: Value<'a>, strings: &'a Strings) -> io::Result<Cell<'a>> {
    Ok(match value {
        Value::Unrecorded => Cell::Unrecorded,
        Value::Missing => match kind {
            Held::OptionalI64 | Held::OptionalU64 => Cell::bytes(&[]),
            _ => Cell::number(OPTIONAL_NONE),
        },
        Value::Number(bits) => match kind {
            Held::U8 => Cell::number(i64::from(bits as u8)),
            Held::I8 => Cell::number(i64::from(bits as u8 as i8)),
            Held::U16 => Cell::number(i64::from(bits as u16)),
            Held::I16 => Cell::number(i64::from(bits as u16 as i16)),
            Held::U32 | Held::OptionalU32 => Cell::number(i64::from(bits as u32)),
            Held::I32 | Held::OptionalI32 => Cell::number(i64::from(bits as u32 as i32)),
            Held::Bool => Cell::number(i64::from(bits != 0)),
            Held::U64 | Held::I64 => Cell::number(bits as i64),
            Held::OptionalI64 | Held::OptionalU64 => return Err(invalid("an optional 64-bit cell is written as bytes")),
            Held::Bytes | Held::U32List | Held::U64List | Held::Opaque => return Err(invalid(format!("a number held in a {kind:?} column"))),
        },
        Value::Text(id) => Cell::bytes(strings.get(id).ok_or_else(|| invalid(format!("string {id} is not held by the recorder")))?),
        Value::List(bytes) => Cell::bytes(bytes),
    })
}

fn wide<'a>(kind: Held, value: Value<'a>, strings: &'a Strings, scratch: &'a mut [u8; 8]) -> io::Result<Cell<'a>> {
    match (kind, value) {
        (Held::OptionalI64 | Held::OptionalU64, Value::Number(bits)) => {
            *scratch = bits.to_le_bytes();
            Ok(Cell::bytes(&scratch[..]))
        }
        _ => cell(kind, value, strings),
    }
}

pub fn standing(status: Status, strings: &Strings, lexicon: &mut LexiconWriter) -> Standing {
    match status {
        Status::Complete => Standing::Complete,
        Status::Truncated { missing } => Standing::Truncated { missing },
        Status::Unavailable { reason } => Standing::Unavailable(lexicon.id(&String::from_utf8_lossy(strings.get(reason).unwrap_or_default()))),
        Status::NotRecorded => Standing::NotRecorded(lexicon.id(NOT_READ)),
    }
}

#[derive(Debug)]
struct Place {
    store: usize,
    index: u32,
    shape: Shape,
    ordinals: Vec<Ordinal>,
    read: Vec<Ordinal>,
}

impl Place {
    fn put(&mut self, slot: u32, ordinal: Ordinal) {
        let at = slot as usize;
        if self.ordinals.len() <= at {
            self.ordinals.resize(at + 1, NONE);
        }
        self.ordinals[at] = ordinal;
    }

    fn get(&self, slot: u32) -> Option<Ordinal> {
        self.ordinals.get(slot as usize).copied().filter(|&ordinal| ordinal != NONE)
    }

    fn clear(&mut self, slot: u32) {
        if let Some(held) = self.ordinals.get_mut(slot as usize) {
            *held = NONE;
        }
    }
}

#[derive(Debug)]
pub struct Transposer {
    places: Vec<Place>,
}

fn row<'v>(view: &TableView<'v>, kinds: &[Held], strings: &'v Strings, slot: u32, scratch: &'v mut [[u8; 8]]) -> io::Result<Vec<Cell<'v>>> {
    let mut cells = Vec::with_capacity(kinds.len());
    for ((column, &kind), scratch) in kinds.iter().enumerate().zip(scratch) {
        cells.push(wide(kind, view.value(column, slot), strings, scratch)?);
    }
    Ok(cells)
}

impl Transposer {
    pub fn declare(run: &mut RunWriter, tables: &[Recorded]) -> Transposer {
        let places = tables
            .iter()
            .map(|table| Place { store: table.store, index: run.declare(table.spec.clone()), shape: table.spec.shape, ordinals: Vec::new(), read: Vec::new() })
            .collect();
        Transposer { places }
    }

    pub fn resumed(run: &mut RunWriter, tables: &[Recorded], store: &Store) -> io::Result<Transposer> {
        let mut transposer = Transposer::declare(run, tables);
        for place in &mut transposer.places {
            if place.shape == Shape::Log {
                let rows = run.log(place.index).ok_or_else(|| invalid("a log table is held as state"))?.rows();
                let count = store.table_state(place.store).and_then(|table| table.count()).unwrap_or(0);
                if rows != count {
                    return Err(invalid(format!("table {} holds {count} log rows in the recorder and {rows} in the recording", place.store)));
                }
                continue;
            }
            let view = store.view(place.store);
            let table = run.state(place.index).ok_or_else(|| invalid("a state table is held as a log"))?;
            for slot in view.rows() {
                let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                let ordinal = table
                    .ordinal(key)
                    .filter(|&ordinal| table.is_alive(ordinal))
                    .ok_or_else(|| invalid(format!("table {} holds a row the recording does not hold alive", place.store)))?;
                place.put(slot, ordinal);
            }
            if matches!(view.status(), Status::Truncated { .. }) {
                let mut read: Vec<Ordinal> = view.view().unwrap_or_default().iter().filter_map(|&slot| place.get(slot)).collect();
                read.sort_unstable();
                read.dedup();
                place.read = read;
            }
        }
        Ok(transposer)
    }

    pub fn hour(&mut self, store: &Store, run: &mut RunWriter) -> io::Result<()> {
        let whole = store.first_of_run();
        let log = store.log();
        let strings = store.strings();
        for place in &mut self.places {
            let held = log.tables.get(place.store).ok_or_else(|| invalid(format!("the recorder holds no table {}", place.store)))?;
            if !whole && !held.present {
                continue;
            }
            let view = store.view(place.store);
            let kinds = store.kinds(place.store);
            let standing = (whole || held.status_changed).then(|| standing(view.status(), strings, run.lexicon()));
            let mut scratch = vec![[0u8; 8]; kinds.len()];
            if place.shape == Shape::Log {
                let table = run.log(place.index).ok_or_else(|| invalid("a log table is held as state"))?;
                if let Some(standing) = standing {
                    table.standing(standing);
                }
                let first = view.appended_from().unwrap_or(table.rows());
                for slot in 0..held.appended {
                    let key = view.key(slot).ok_or_else(|| invalid(format!("log table {} appended a row with no key", place.store)))?;
                    let cells = row(&view, kinds, strings, slot, &mut scratch)?;
                    let at = table.born(key, &cells);
                    if at != first + u64::from(slot) {
                        return Err(invalid(format!("log table {} appended row {} where the recording holds row {at}", place.store, first + u64::from(slot))));
                    }
                }
                continue;
            }
            let table = run.state(place.index).ok_or_else(|| invalid("a state table is held as a log"))?;
            if let Some(standing) = standing {
                table.standing(standing);
            }
            if whole {
                for slot in view.rows() {
                    let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                    let ordinal = table.born(key);
                    place.put(slot, ordinal);
                    for (field, cell) in row(&view, kinds, strings, slot, &mut scratch)?.into_iter().enumerate() {
                        table.set(ordinal, field as u16, cell);
                    }
                }
            } else {
                for &(slot, key) in &held.deleted {
                    place.clear(slot);
                    if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
                for &slot in &held.inserted {
                    if !view.live().get(slot) {
                        continue;
                    }
                    let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                    let ordinal = table.born(key);
                    place.put(slot, ordinal);
                    for (field, cell) in row(&view, kinds, strings, slot, &mut scratch)?.into_iter().enumerate() {
                        table.set(ordinal, field as u16, cell);
                    }
                }
                for &(slot, column) in &held.written {
                    if held.inserted.binary_search(&slot).is_ok() || !view.live().get(slot) {
                        continue;
                    }
                    let ordinal = place.get(slot).ok_or_else(|| invalid(format!("table {} wrote slot {slot}, which the recording never saw born", place.store)))?;
                    let at = usize::from(column);
                    let kind = *kinds.get(at).ok_or_else(|| invalid(format!("table {} wrote column {column}, which it does not have", place.store)))?;
                    let mut wide_scratch = [0u8; 8];
                    table.set(ordinal, column, wide(kind, view.value(at, slot), strings, &mut wide_scratch)?);
                }
            }
            let truncated = matches!(view.status(), Status::Truncated { .. });
            if truncated || !place.read.is_empty() {
                let mut read: Vec<Ordinal> = match view.view().filter(|_| truncated) {
                    Some(slots) => slots.iter().filter_map(|&slot| place.get(slot)).collect(),
                    None => Vec::new(),
                };
                read.sort_unstable();
                read.dedup();
                for &ordinal in &read {
                    if table.is_alive(ordinal) {
                        table.read(ordinal, true);
                    }
                }
                for &ordinal in &place.read {
                    if read.binary_search(&ordinal).is_err() && table.is_alive(ordinal) {
                        table.read(ordinal, false);
                    }
                }
                place.read = read;
            }
        }
        Ok(())
    }
}
