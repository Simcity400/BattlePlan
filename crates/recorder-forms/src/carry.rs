use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher};

use recording_format::scan::{column_at, spans_at};
use recording_format::{Cell as FileCell, Field, FormId, Hour, Join, OwnedCell, RecordingFile, Refused, Standing, TableId};
use recording_writer::FormTables;

use crate::chain::FastHash;

pub const RECORD: u16 = 0;
pub const NO_STATE: &str = "This dataset's fold keeps no state it can hand over, so a later session cannot carry it";
pub const NOT_CARRIED: &str = "This session's value is its own: the session that came before it was not known for certain when it began";

fn digest(record: &[u8]) -> u64 {
    let mut hasher = FastHash.build_hasher();
    hasher.write_usize(record.len());
    hasher.write(record);
    let mut h = hasher.finish();
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h
}

pub(crate) struct CarryWriter {
    table: u32,
    held: HashMap<u128, u64, FastHash>,
    blind: bool,
    scratch_bytes: Vec<u8>,
    scratch_entries: Vec<(u128, Option<(usize, usize)>)>,
}

impl CarryWriter {
    pub(crate) fn new(table: u32) -> CarryWriter {
        CarryWriter { table, held: HashMap::with_hasher(FastHash), blind: false, scratch_bytes: Vec::new(), scratch_entries: Vec::new() }
    }

    pub(crate) fn table(&self) -> u32 {
        self.table
    }

    pub(crate) fn is_blind(&self) -> bool {
        self.blind
    }

    pub(crate) fn hour(&mut self, tables: &mut FormTables<'_>, records: Option<Vec<(u128, Vec<u8>)>>) {
        let Some(mut records) = records else {
            if !self.blind {
                let reason = tables.lexicon().id(NO_STATE);
                tables.state(self.table).standing(Standing::Withheld(reason));
                self.blind = true;
            }
            return;
        };
        records.sort_unstable_by_key(|&(key, _)| key);
        let table = tables.state(self.table);
        let mut now: HashMap<u128, u64, FastHash> = HashMap::with_capacity_and_hasher(records.len(), FastHash);
        for (key, record) in &records {
            let sum = digest(record);
            now.insert(*key, sum);
            if self.held.get(key) != Some(&sum) {
                let ordinal = table.born(*key);
                table.set(ordinal, RECORD, FileCell::bytes(record));
            }
        }
        for key in self.held.keys().filter(|key| !now.contains_key(key)) {
            if let Some(ordinal) = table.ordinal(*key).filter(|&ordinal| table.is_alive(ordinal)) {
                table.died(ordinal);
            }
        }
        self.held = now;
    }

    pub(crate) fn apply_changed(&mut self, tables: &mut FormTables<'_>, feed: impl FnOnce(&mut dyn FnMut(u128, Option<&[u8]>)) -> bool) -> bool {
        self.scratch_bytes.clear();
        self.scratch_entries.clear();
        let bytes = &mut self.scratch_bytes;
        let entries = &mut self.scratch_entries;
        let mut put = |key: u128, record: Option<&[u8]>| {
            let span = record.map(|record| {
                let start = bytes.len();
                bytes.extend_from_slice(record);
                (start, bytes.len())
            });
            entries.push((key, span));
        };
        if !feed(&mut put) {
            self.scratch_bytes.clear();
            self.scratch_entries.clear();
            return false;
        }
        self.scratch_entries.sort_unstable_by_key(|&(key, _)| key);
        let table = tables.state(self.table);
        for &(key, span) in &self.scratch_entries {
            match span {
                Some((start, end)) => {
                    let record = &self.scratch_bytes[start..end];
                    self.held.insert(key, digest(record));
                    let ordinal = table.born(key);
                    table.set(ordinal, RECORD, FileCell::bytes(record));
                }
                None => {
                    self.held.remove(&key);
                    if let Some(ordinal) = table.ordinal(key).filter(|&ordinal| table.is_alive(ordinal)) {
                        table.died(ordinal);
                    }
                }
            }
        }
        true
    }

    pub(crate) fn resume(&mut self, records: Option<&[(u128, Vec<u8>)]>) {
        self.held = match records {
            Some(records) => {
                let mut held = HashMap::with_capacity_and_hasher(records.len(), FastHash);
                for (key, record) in records {
                    held.insert(*key, digest(record));
                }
                held
            }
            None => HashMap::with_hasher(FastHash),
        };
        self.blind = records.is_none();
    }

    pub(crate) fn seeded(&self, tables: &mut FormTables<'_>, outcome: Result<(), String>) {
        let standing = match outcome {
            Ok(()) => Standing::Complete,
            Err(why) => Standing::NotRecorded(tables.lexicon().id(&why)),
        };
        tables.state(self.table).standing(standing);
    }
}

pub fn parent_records(file: &RecordingFile, join: &Join, name: &str) -> Result<(Vec<(u128, Vec<u8>)>, Hour), String> {
    let refused = |why: Refused| format!("the earlier session's carried state does not read: {why}");
    let form = file.root().forms.iter().position(|decl| decl.name == name).ok_or_else(|| format!("the earlier session wrote no {name}"))?;
    let dir = file.run_dir(join.parent).map_err(refused)?;
    let table = dir.tables.iter().position(|held| held.spec.table == TableId::Carry(FormId(form as u16))).ok_or_else(|| format!("the earlier session holds no carried state of {name}"))?;
    let hour = (join.hour - 1).min(dir.through);
    if dir.tables[table].standings.at(hour) != Some(Standing::Complete) {
        return Err(format!("the earlier session's {name} was not the branch's own at the join, so it cannot be carried on"));
    }
    if hour < dir.start.first {
        return Err(format!("the earlier session began after hour {hour}"));
    }
    let column = dir.tables[table].spec.column(Field::Value(RECORD)).ok_or_else(|| "a carry table lacks its record".to_owned())?;
    let alive = column_at(file, &dir, table, 0, hour).map_err(refused)?.unwrap_or_default();
    let records = column_at(file, &dir, table, column, hour).map_err(refused)?.unwrap_or_default();
    let keys = file.keys(&dir.tables[table]).map_err(refused)?;
    let mut out = Vec::new();
    for (ordinal, living) in alive.iter().enumerate() {
        if !matches!(living, OwnedCell::Number(_)) {
            continue;
        }
        let key = keys.key(ordinal as u32).ok_or_else(|| "a carry table lacks a key".to_owned())?;
        match records.get(ordinal) {
            Some(OwnedCell::Bytes(record)) => out.push((key, record.clone())),
            _ => return Err(format!("{name}'s carried record {key} is not recorded")),
        }
    }
    Ok((out, hour))
}

pub fn open_records(file: &RecordingFile, table: u32, name: &str) -> Result<Vec<(u128, Vec<u8>)>, String> {
    let refused = |why: Refused| format!("the open session's carried state for {name} does not read: {why}");
    let open = file.root().open.first().ok_or_else(|| format!("{name}: no open run holds carried state"))?;
    let dir = file.run_dir(open.run).map_err(refused)?;
    let table = table as usize;
    let spec = &dir.tables.get(table).ok_or_else(|| format!("{name}: carry table {table} is missing"))?.spec;
    let column = spec.column(Field::Value(RECORD)).ok_or_else(|| "a carry table lacks its record".to_owned())?;
    let hour = open.through;
    let alive = column_at(file, &dir, table, 0, hour).map_err(refused)?.unwrap_or_default();
    let records = column_at(file, &dir, table, column, hour).map_err(refused)?.unwrap_or_default();
    let keys = file.keys(&dir.tables[table]).map_err(refused)?;
    let mut out = Vec::new();
    for (ordinal, living) in alive.iter().enumerate() {
        if !matches!(living, OwnedCell::Number(_)) {
            continue;
        }
        let key = keys.key(ordinal as u32).ok_or_else(|| "a carry table lacks a key".to_owned())?;
        match records.get(ordinal) {
            Some(OwnedCell::Bytes(record)) => out.push((key, record.clone())),
            _ => return Err(format!("{name}'s carried record {key} is not recorded")),
        }
    }
    Ok(out)
}

pub fn gaps(read: Hour, first: Hour) -> std::ops::Range<Hour> {
    read + 1..first
}

pub fn parent_spans(file: &RecordingFile, join: &Join, name: &str, hour: Hour) -> Result<HashMap<u64, (Hour, u64, i64, bool)>, String> {
    let refused = |why: Refused| format!("the earlier session's {name} does not read: {why}");
    let form = file.root().forms.iter().position(|decl| decl.name == name).ok_or_else(|| format!("the earlier session wrote no {name}"))?;
    let dir = file.run_dir(join.parent).map_err(refused)?;
    let table = dir.tables.iter().position(|held| held.spec.table == TableId::Form(FormId(form as u16))).ok_or_else(|| format!("the earlier session holds no {name}"))?;
    let number = |cell: Option<&OwnedCell>| match cell {
        Some(OwnedCell::Number(number)) => Some(*number),
        _ => None,
    };
    Ok(spans_at(file, &dir, table, hour)
        .map_err(refused)?
        .unwrap_or_default()
        .into_iter()
        .filter_map(|span| Some((span.key as u64, (span.from, number(span.values.first())? as u64, number(span.values.get(1))?, number(span.values.get(2))? != 0))))
        .collect())
}

pub fn parent_lines(file: &RecordingFile, parent: recording_format::RunId, name: &str, hour: Hour) -> Result<(BTreeMap<u64, dataset::stream::Reading>, Option<dataset::stream::Dark>), String> {
    let (reader, line) = crate::logs::opened(file, parent)?;
    let form = reader.form(name).ok_or_else(|| format!("the earlier session wrote no {name}"))?;
    let generation = recording::Generation::new(0);
    let mut batch = reader.batch(&generation);
    let slot = batch.carried(&recording::At { revision: reader.revision(), line: line.id, hour }, form);
    let held = batch.run(None).take(slot).map_err(|why| format!("the earlier session's {name} does not read at hour {hour}: {why:?}"))?;
    let recording::Carried::Table { columns, keys, cells } = &held.body else { return Err(format!("the earlier session's {name} is not a table of lines")) };
    let mut lines = BTreeMap::new();
    let text = |id: recording_format::StringId| reader.text(parent, id).map(std::sync::Arc::from);
    for (at, &key) in keys.iter().enumerate() {
        let row = &cells[at * columns..(at + 1) * columns];
        let (number, mark) = crate::streams::held(row);
        let reading = crate::streams::reading_of(number, mark, &text).map_err(|why| format!("the earlier session's {name} holds a line {key} that does not read: {why}"))?;
        lines.insert(key as u64, reading);
    }
    let dark = match held.standing {
        recording::Standing::NotRecorded(why) => Some(dataset::stream::Dark::Gap(why)),
        recording::Standing::Unavailable(why) => Some(dataset::stream::Dark::Blind(why)),
        recording::Standing::Complete | recording::Standing::Truncated { .. } | recording::Standing::Withheld(_) => None,
    };
    Ok((lines, dark))
}
