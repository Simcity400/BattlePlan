use std::io;

use recording_format::cell::OPTIONAL_NONE;
use recording_format::{
    Carry, Cell, ColumnKind, FileWriter, FormDecl, FormKind, FormRegistry, Hour, Key, LexiconWriter, Ordinal, RunId, RunWriter, Seed, Shape, Sink, Staging, Standing, TableId,
    TableSpec,
};
use replay_columnar::manifest::Status;
use replay_columnar::state::Kind as Held;
use replay_columnar::store::{Last, Listed, Store, Strings, TableView, Value};
use replay_columnar::store::Value as StoreValue;

use crate::spec::Recorded;
use crate::texts::{REASON, Texts, text_key};

pub const NOT_READ: &str = "the collector did not read this table this hour";

pub const STRINGS: &str = "recorder.strings";

pub const NOT_CONTINUED: &str = "This recording was made by a BattlePlan that records its tables differently, so this one cannot continue it";

const NONE: Ordinal = Ordinal::MAX;

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub fn cell<'a>(kind: Held, value: Value<'a>, strings: &'a Strings) -> io::Result<Cell<'a>> {
    Ok(match value {
        Value::Unrecorded => Cell::Unrecorded,
        Value::Missing => match kind {
            Held::OptionalI64 | Held::OptionalU64 | Held::OptionalI32 | Held::OptionalU32 => {
                Cell::Missing(recording_format::cell::NONE)
            }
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
    appended_before: u64,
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

    fn take(&mut self, slot: u32) -> Option<Ordinal> {
        let held = self.ordinals.get_mut(slot as usize)?;
        let prev = *held;
        *held = NONE;
        (prev != NONE).then_some(prev)
    }
}

#[derive(Debug)]
pub struct Transposer {
    places: Vec<Place>,
    store_to_place: Vec<Option<usize>>,
    strings: u32,
    strings_next: u32,
    apart: Vec<(usize, Hour)>,
    texts: Texts,
    begun: bool,
    scratch: Vec<[u8; 8]>,
    text_changes: Vec<(Key, Option<u32>)>,
    staging: Staging,
}

#[derive(Debug)]
pub enum NotContinued {
    Table(TableId),
    Forms(String),
}

impl std::fmt::Display for NotContinued {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotContinued::Table(table) => write!(out, "{NOT_CONTINUED}: it records {table:?} with other columns than this build does"),
            NotContinued::Forms(why) => write!(out, "{NOT_CONTINUED}: its history datasets were saved in a state this build does not take up: {why}"),
        }
    }
}

impl std::error::Error for NotContinued {}

pub fn not_continued(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<NotContinued>())
}

fn only_in<'a>(sorted: &'a [Ordinal], other: &'a [Ordinal]) -> impl Iterator<Item = Ordinal> + 'a {
    let mut at = 0;
    sorted.iter().copied().filter(move |ordinal| {
        while other.get(at).is_some_and(|held| held < ordinal) {
            at += 1;
        }
        other.get(at) != Some(ordinal)
    })
}

fn hidden(forms: &mut FormRegistry<'_>) -> TableSpec {
    let strings = forms.form(FormDecl::fact(STRINGS.to_owned(), FormKind::Log, Carry::None, Seed::Run, true));
    TableSpec::log(TableId::Carry(strings), &[ColumnKind::Bytes])
}

fn row<'v>(view: &TableView<'v>, kinds: &[Held], strings: &'v Strings, slot: u32, scratch: &'v mut [[u8; 8]]) -> io::Result<Vec<Cell<'v>>> {
    let mut cells = Vec::with_capacity(kinds.len());
    for ((column, &kind), scratch) in kinds.iter().enumerate().zip(scratch) {
        cells.push(wide(kind, view.value(column, slot), strings, scratch)?);
    }
    Ok(cells)
}

impl Transposer {
    pub(super) fn inline_tables(&self) -> [u32; 2] {
        [self.strings, self.texts.table]
    }

    pub fn declare(forms: &mut FormRegistry<'_>, run: &mut RunWriter, tables: &[Recorded]) -> io::Result<Transposer> {
        let strings = hidden(forms);
        let texts = Texts::spec(forms);
        for spec in tables.iter().map(|table| &table.spec).chain([&strings, &texts]) {
            if run.declared(spec.table).is_some_and(|held| held != spec) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, NotContinued::Table(spec.table)));
            }
        }
        let places: Vec<Place> = tables
            .iter()
            .map(|table| Place { store: table.store, index: run.declare(table.spec.clone()), shape: table.spec.shape, ordinals: Vec::new(), read: Vec::new(), appended_before: 0 })
            .collect();
        let max_store = places.iter().map(|p| p.store).max().map_or(0, |m| m + 1);
        let mut store_to_place = vec![None; max_store];
        for (idx, place) in places.iter().enumerate() {
            store_to_place[place.store] = Some(idx);
        }
        let strings = run.declare(strings);
        let texts = Texts::declared(run.declare(texts));
        Ok(Transposer { places, store_to_place, strings, strings_next: 0, apart: Vec::new(), texts, begun: false, scratch: Vec::new(), text_changes: Vec::new(), staging: Staging::default() })
    }

    pub fn resumed(forms: &mut FormRegistry<'_>, run: &mut RunWriter, tables: &[Recorded], store: &Store, apart: Vec<(usize, Hour)>) -> io::Result<Transposer> {
        let mut transposer = Transposer::declare(forms, run, tables)?;
        transposer.begun = true;
        transposer.strings_next = store.strings().next();
        transposer.apart = apart;
        transposer.texts.learn(store)?;
        transposer.texts.seed_known(run)?;
        let held = run.log(transposer.strings).ok_or_else(|| invalid("the recorder's strings are held as state"))?.rows();
        if held != u64::from(transposer.strings_next) {
            return Err(invalid(format!("the recorder holds {} strings and the recording {held}", transposer.strings_next)));
        }
        for place in &mut transposer.places {
            if place.shape == Shape::Log {
                let rows = run.log(place.index).ok_or_else(|| invalid("a log table is held as state"))?.rows();
                let count = store.table_state(place.store).and_then(|table| table.count()).unwrap_or(0);
                place.appended_before = count.checked_sub(rows).ok_or_else(|| invalid(format!("table {} holds {count} log rows in the recorder and {rows} in the recording", place.store)))?;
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

    pub fn extras(&self, store: &Store) -> Vec<u8> {
        let mut out = Vec::new();
        let mut count = 0u32;
        out.extend_from_slice(&count.to_le_bytes());
        for place in &self.places {
            let Some(state) = store.table_state(place.store) else { continue };
            let sampled = state.sampled_at();
            let (read, apart) = match state.last() {
                None => (None, None),
                Some(Last::Held(read)) => (Some(*read), None),
                Some(Last::Apart(kept, read)) => {
                    let hour = self.apart.iter().find(|(table, _)| *table == place.store).map(|&(_, hour)| hour);
                    (Some(*read), Some((hour, kept.sampled_at())))
                }
            };
            if sampled.is_none() && read.is_none() {
                continue;
            }
            count += 1;
            let optional = |out: &mut Vec<u8>, value: Option<i32>| {
                out.push(u8::from(value.is_some()));
                out.extend_from_slice(&value.unwrap_or(0).to_le_bytes());
            };
            out.extend_from_slice(&(place.store as u32).to_le_bytes());
            optional(&mut out, sampled);
            match (read, apart) {
                (None, _) => out.push(0),
                (Some(read), None) => {
                    out.push(1);
                    optional(&mut out, read);
                }
                (Some(read), Some((hour, kept))) => {
                    out.push(2);
                    optional(&mut out, read);
                    optional(&mut out, hour);
                    optional(&mut out, kept);
                }
            }
        }
        out[..4].copy_from_slice(&count.to_le_bytes());
        let logs: Vec<(usize, &Listed)> = self.places.iter().filter_map(|place| Some((place.store, store.table_state(place.store)?.listed()?))).collect();
        out.extend_from_slice(&(logs.len() as u32).to_le_bytes());
        for (table, listed) in logs {
            let mut runs: Vec<(u64, u64)> = Vec::new();
            for row in listed.ones() {
                match runs.last_mut() {
                    Some((_, end)) if *end == row => *end += 1,
                    _ => runs.push((row, row + 1)),
                }
            }
            out.extend_from_slice(&(table as u32).to_le_bytes());
            out.extend_from_slice(&(runs.len() as u64).to_le_bytes());
            for (first, end) in runs {
                out.extend_from_slice(&first.to_le_bytes());
                out.extend_from_slice(&end.to_le_bytes());
            }
        }
        let bases: Vec<&Place> = self.places.iter().filter(|place| place.shape == Shape::Log && place.appended_before > 0).collect();
        if !bases.is_empty() {
            out.extend_from_slice(&(bases.len() as u32).to_le_bytes());
            for place in bases {
                out.extend_from_slice(&(place.store as u32).to_le_bytes());
                out.extend_from_slice(&place.appended_before.to_le_bytes());
            }
        }
        out
    }

    pub fn hour(&mut self, store: &Store, run: &mut RunWriter, hour: Hour) -> io::Result<()> {
        let begins = !std::mem::replace(&mut self.begun, true);
        let whole = store.first_of_run() || begins;
        let strings = store.strings();
        self.text_changes.clear();
        self.texts.learn(store)?;
        for idx in 0..self.places.len() {
            let mut place = std::mem::replace(
                &mut self.places[idx],
                Place { store: 0, index: 0, shape: Shape::State, ordinals: Vec::new(), read: Vec::new(), appended_before: 0 },
            );
            let res = self.place_hour(store, run, hour, whole, strings, &mut place);
            self.places[idx] = place;
            res?;
        }
        self.finish_hour(run, strings)
    }

    pub fn trim(&mut self) {
        self.staging = Staging::default();
    }

    pub fn hour_streaming<S: Sink>(&mut self, store: &Store, file: &mut FileWriter<S>, run_id: RunId, hour: Hour) -> io::Result<()> {
        let begins = !std::mem::replace(&mut self.begun, true);
        let whole = store.first_of_run() || begins;
        let strings = store.strings();
        self.text_changes.clear();
        self.texts.learn(store)?;
        if whole {
            for idx in 0..self.places.len() {
                let table_index = self.places[idx].index;
                let did_whole = {
                    let run = file.run(run_id).ok_or_else(|| invalid("the run under way is not open"))?;
                    let mut place = std::mem::replace(
                        &mut self.places[idx],
                        Place { store: 0, index: 0, shape: Shape::State, ordinals: Vec::new(), read: Vec::new(), appended_before: 0 },
                    );
                    let res = self.place_hour(store, run, hour, true, strings, &mut place);
                    self.places[idx] = place;
                    res?
                };
                if did_whole {
                    file.settle_whole_table(run_id, table_index, hour)?;
                }
            }
        } else {
            let run = file.run(run_id).ok_or_else(|| invalid("the run under way is not open"))?;
            for &store_idx in store.log().present() {
                let Some(idx) = self.store_to_place.get(store_idx).copied().flatten() else {
                    continue;
                };
                let mut place = std::mem::replace(
                    &mut self.places[idx],
                    Place { store: 0, index: 0, shape: Shape::State, ordinals: Vec::new(), read: Vec::new(), appended_before: 0 },
                );
                let res = self.place_hour(store, run, hour, false, strings, &mut place);
                self.places[idx] = place;
                res?;
            }
        }
        let run = file.run(run_id).ok_or_else(|| invalid("the run under way is not open"))?;
        self.finish_hour(run, strings)
    }

    fn finish_hour(&mut self, run: &mut RunWriter, strings: &Strings) -> io::Result<()> {
        self.texts.apply(run, &self.text_changes)?;
        let next = strings.next();
        let held = run.log(self.strings).ok_or_else(|| invalid("the recorder's strings are held as state"))?;
        for id in self.strings_next..next {
            let text = strings.get(id).ok_or_else(|| invalid(format!("string {id} is not held by the recorder")))?;
            let at = held.born(Key::from(id), &[Cell::bytes(text)]);
            if at != u64::from(id) {
                return Err(invalid(format!("string {id} is row {at} of the recorder's strings")));
            }
        }
        self.strings_next = next;
        Ok(())
    }

    fn place_hour(
        &mut self,
        store: &Store,
        run: &mut RunWriter,
        hour: Hour,
        whole: bool,
        strings: &Strings,
        place: &mut Place,
    ) -> io::Result<bool> {
        let log = store.log();
        let held = log.tables.get(place.store).ok_or_else(|| invalid(format!("the recorder holds no table {}", place.store)))?;
        if !whole && !held.present {
            return Ok(false);
        }
        let view = store.view(place.store);
        let kinds = store.kinds(place.store);
        let standing = (whole || held.status_changed).then(|| standing(view.status(), strings, run.lexicon()));
        if standing.is_some() {
            let reason = match view.status() {
                Status::Unavailable { reason } => StoreValue::Text(reason),
                _ => StoreValue::Unrecorded,
            };
            self.texts.record_cell(store, text_key(place.store, REASON, 0), reason, &mut self.text_changes);
        }
        if place.shape == Shape::Log {
            if self.scratch.len() < kinds.len() {
                self.scratch.resize(kinds.len(), [0u8; 8]);
            }
            let scratch = &mut self.scratch[..kinds.len()];
            let table = run.log(place.index).ok_or_else(|| invalid("a log table is held as state"))?;
            if let Some(standing) = standing {
                table.standing(standing);
            }
            if whole {
                let count = store.table_state(place.store).and_then(|table| table.count()).unwrap_or(0);
                place.appended_before = view.appended_from().unwrap_or(count).saturating_sub(table.rows());
            }
            let first = view.appended_from().map_or(table.rows(), |from| from - place.appended_before);
            for slot in 0..held.appended {
                let key = view.key(slot).ok_or_else(|| invalid(format!("log table {} appended a row with no key", place.store)))?;
                let cells = row(&view, kinds, strings, slot, scratch)?;
                let at = table.born(key, &cells);
                if at != first + u64::from(slot) {
                    return Err(invalid(format!("log table {} appended row {} where the recording holds row {at}", place.store, first + u64::from(slot))));
                }
            }
            return Ok(true);
        }
        let table = run.state(place.index).ok_or_else(|| invalid("a state table is held as a log"))?;
        if let Some(standing) = standing {
            table.standing(standing);
        }
        if whole {
            let mut wide_scratch = [0u8; 8];
            let mut born_rows: Vec<(u32, Ordinal)> = Vec::new();
            for slot in view.rows() {
                let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                let ordinal = table.born_for_fill(key);
                table.slot(ordinal, slot);
                place.put(slot, ordinal);
                born_rows.push((slot, ordinal));
            }
            for (field, &kind) in kinds.iter().enumerate() {
                let field_u16 = field as u16;
                for &(slot, ordinal) in &born_rows {
                    let val = view.value(field, slot);
                    table.set(ordinal, field_u16, wide(kind, val, strings, &mut wide_scratch)?);
                    if kind == Held::Bytes {
                        self.texts.record_cell(store, text_key(place.store, field_u16, ordinal), val, &mut self.text_changes);
                    }
                }
            }
        } else {
            table.lend(std::mem::take(&mut self.staging));
            for &(slot, key) in &held.deleted {
                let ordinal = place.take(slot).or_else(|| table.ordinal(key));
                if let Some(ordinal) = ordinal.filter(|&ordinal| table.is_alive(ordinal)) {
                    table.died(ordinal);
                    for (field, _) in kinds.iter().enumerate().filter(|(_, kind)| **kind == Held::Bytes) {
                        self.texts.record_dead(text_key(place.store, field as u16, ordinal), &mut self.text_changes);
                    }
                }
            }
            let mut wide_scratch = [0u8; 8];
            let has_inserted = !held.inserted.is_empty();
            for (column, slots) in held.written_columns() {
                let at = usize::from(column);
                let kind = *kinds.get(at).ok_or_else(|| invalid(format!("table {} wrote column {column}, which it does not have", place.store)))?;
                for &slot in slots {
                    if (has_inserted && held.inserted.binary_search(&slot).is_ok()) || !view.live().get(slot) {
                        continue;
                    }
                    let ordinal = place.get(slot).ok_or_else(|| invalid(format!("table {} wrote slot {slot}, which the recording never saw born", place.store)))?;
                    let val = view.value(at, slot);
                    table.set(ordinal, column, wide(kind, val, strings, &mut wide_scratch)?);
                    if kind == Held::Bytes {
                        self.texts.record_cell(store, text_key(place.store, column, ordinal), val, &mut self.text_changes);
                    }
                }
            }
            if has_inserted {
                let mut born_rows: Vec<(u32, Ordinal)> = Vec::with_capacity(held.inserted.len());
                for &slot in &held.inserted {
                    if !view.live().get(slot) {
                        continue;
                    }
                    let key = view.key(slot).ok_or_else(|| invalid(format!("table {} has a live slot {slot} with no key", place.store)))?;
                    let ordinal = table.born_for_fill(key);
                    table.slot(ordinal, slot);
                    place.put(slot, ordinal);
                    born_rows.push((slot, ordinal));
                }
                for (field, &kind) in kinds.iter().enumerate() {
                    let field_u16 = field as u16;
                    for &(slot, ordinal) in &born_rows {
                        let val = view.value(field, slot);
                        table.set(ordinal, field_u16, wide(kind, val, strings, &mut wide_scratch)?);
                        if kind == Held::Bytes {
                            self.texts.record_cell(store, text_key(place.store, field_u16, ordinal), val, &mut self.text_changes);
                        }
                    }
                }
            }
        }
        let truncated = matches!(view.status(), Status::Truncated { .. });
        let read_as_before = !whole && if truncated { held.view_kept } else { place.read.is_empty() };
        if !read_as_before {
            let ordinals = |slots: &[u32]| -> Vec<Ordinal> {
                let mut ordinals: Vec<Ordinal> = slots.iter().filter_map(|&slot| place.get(slot)).collect();
                ordinals.sort_unstable();
                ordinals.dedup();
                ordinals
            };
            let read = ordinals(view.view().filter(|_| truncated).unwrap_or_default());
            let mut unread = ordinals(&held.inserted);
            unread.extend(only_in(&read, &place.read));
            for ordinal in unread {
                if read.binary_search(&ordinal).is_ok() && table.is_alive(ordinal) {
                    table.read(ordinal, true);
                }
            }
            for ordinal in only_in(&place.read, &read) {
                if table.is_alive(ordinal) {
                    table.read(ordinal, false);
                }
            }
            place.read = read;
        }
        if !whole {
            self.staging = table.apply_staged(hour);
        }
        let apart = matches!(view.state().last(), Some(Last::Apart(..)));
        match self.apart.iter().position(|(table, _)| *table == place.store) {
            None if apart => self.apart.push((place.store, hour - 1)),
            Some(at) if !apart => {
                self.apart.swap_remove(at);
            }
            _ => {}
        }
        Ok(true)
    }
}
