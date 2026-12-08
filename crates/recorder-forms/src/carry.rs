use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hasher};

use recording_format::scan::{column_at, spans_at};
use recording_format::{Cell as FileCell, Field, FormId, Hour, Join, OwnedCell, RecordingFile, Refused, RunDir, RunId, Standing, TableId};
use recording_writer::FormTables;

use crate::chain::FastHash;

pub const RECORD: u16 = 0;
pub const NO_STATE: &str = "This dataset's fold keeps no state it can hand over, so a later session cannot carry it";
pub const NOT_CARRIED: &str = "This session's value is its own: the session that came before it was not known for certain when it began";
const KEPT: u128 = u128::MAX;
const KEPT_LAW: u8 = 2;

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
    reach: Option<u32>,
    scratch_bytes: Vec<u8>,
    scratch_entries: Vec<(u128, Option<(usize, usize)>)>,
}

impl CarryWriter {
    pub(crate) fn new(table: u32) -> CarryWriter {
        CarryWriter { table, held: HashMap::with_hasher(FastHash), blind: false, reach: None, scratch_bytes: Vec::new(), scratch_entries: Vec::new() }
    }

    pub(crate) fn reaches(&mut self, reach: Option<u32>) {
        self.reach = reach;
    }

    pub(crate) fn table(&self) -> u32 {
        self.table
    }

    pub(crate) fn kept(&self) -> bool {
        self.reach.is_some()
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
        if self.kept() {
            records.push((KEPT, vec![KEPT_LAW]));
        }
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
                    let sum = digest(record);
                    if self.held.insert(key, sum) == Some(sum) {
                        continue;
                    }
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

fn records_at(file: &RecordingFile, dir: &RunDir, table: usize, hour: Hour, name: &str) -> Result<Vec<(u128, Vec<u8>)>, String> {
    let refused = |why: Refused| format!("{name}'s carried state does not read at hour {hour}: {why}");
    let column = dir.tables[table].spec.column(Field::Value(RECORD)).ok_or_else(|| "a carry table lacks its record".to_owned())?;
    let alive = column_at(file, dir, table, 0, hour).map_err(refused)?.unwrap_or_default();
    let records = column_at(file, dir, table, column, hour).map_err(refused)?.unwrap_or_default();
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

fn kept_of(mut records: Vec<(u128, Vec<u8>)>, name: &str) -> Result<Vec<(u128, Vec<u8>)>, String> {
    let law = records.iter().position(|(key, _)| *key == KEPT).map(|at| records.swap_remove(at).1);
    match law.as_deref() {
        Some([KEPT_LAW]) => Ok(records),
        Some([other]) => Err(format!("{name} was carried under an older kept layout (v{other}); this recorder reads v{KEPT_LAW}")),
        _ => Err(format!("{name} was carried by an older recorder, which kept its whole state every hour instead of what a load needs; this recorder does not read it")),
    }
}

pub struct Kept {
    pub records: Vec<(u128, Vec<u8>)>,
    pub from: Hour,
}

pub enum Handed {
    Whole(Vec<(u128, Vec<u8>)>),
    Kept(Kept),
}

pub fn parent_records(file: &RecordingFile, dir: &RunDir, join: &Join, name: &str, reach: Option<u32>) -> Result<(Handed, Hour), String> {
    let form = file.root().forms.iter().position(|decl| decl.name == name).ok_or_else(|| format!("the earlier session wrote no {name}"))?;
    let table = dir.tables.iter().position(|held| held.spec.table == TableId::Carry(FormId(form as u16))).ok_or_else(|| format!("the earlier session holds no carried state of {name}"))?;
    let hour = (join.hour - 1).min(dir.through);
    if dir.tables[table].standings.at(hour) != Some(Standing::Complete) {
        return Err(format!("the earlier session's {name} was not the branch's own at the join, so it cannot be carried on"));
    }
    if hour < dir.start.first {
        return Err(format!("the earlier session began after hour {hour}"));
    }
    let records = records_at(file, dir, table, hour, name)?;
    let handed = match reach {
        None => Handed::Whole(records),
        Some(reach) => Handed::Kept(Kept { records: kept_of(records, name)?, from: reached(dir.start.first, hour, reach) }),
    };
    Ok((handed, hour))
}

fn reached(first: Hour, hour: Hour, reach: u32) -> Hour {
    hour.saturating_sub(i32::try_from(reach.max(1) - 1).unwrap_or(i32::MAX)).max(first)
}

pub struct Open {
    pub run: RunId,
    pub through: Hour,
    pub handed: Handed,
    pub written: Vec<(u128, Vec<u8>)>,
}

pub fn open_records_in(file: &RecordingFile, dir: &RunDir, run: RunId, through: Hour, table: u32, name: &str, reach: Option<u32>) -> Result<Open, String> {
    let table = table as usize;
    if dir.tables.get(table).is_none() {
        return Err(format!("{name}: carry table {table} is missing"));
    }
    let written = records_at(file, dir, table, through, name)?;
    let handed = match reach {
        None => Handed::Whole(written.clone()),
        Some(reach) => Handed::Kept(Kept { records: kept_of(written.clone(), name)?, from: reached(dir.start.first, through, reach) }),
    };
    Ok(Open { run, through, handed, written })
}

pub fn gaps(read: Hour, first: Hour) -> std::ops::Range<Hour> {
    read + 1..first
}

pub fn parent_spans(file: &RecordingFile, dir: &RunDir, name: &str, hour: Hour) -> Result<HashMap<u64, (Hour, u64, i64, bool)>, String> {
    let refused = |why: Refused| format!("the earlier session's {name} does not read: {why}");
    let form = file.root().forms.iter().position(|decl| decl.name == name).ok_or_else(|| format!("the earlier session wrote no {name}"))?;
    let table = dir.tables.iter().position(|held| held.spec.table == TableId::Form(FormId(form as u16))).ok_or_else(|| format!("the earlier session holds no {name}"))?;
    let number = |cell: Option<&OwnedCell>| match cell {
        Some(OwnedCell::Number(number)) => Some(*number),
        _ => None,
    };
    Ok(spans_at(file, dir, table, hour)
        .map_err(refused)?
        .unwrap_or_default()
        .into_iter()
        .filter_map(|span| Some((span.key as u64, (span.from, number(span.values.first())? as u64, number(span.values.get(1))?, number(span.values.get(2))? != 0))))
        .collect())
}

fn lines_from(
    reader: &recording::Reader,
    parent: recording_format::RunId,
    name: &str,
    hour: Hour,
    held: Result<recording::CarriedAt, recording::Refusal>,
) -> Result<(BTreeMap<u64, dataset::stream::Reading>, Option<dataset::stream::Dark>), String> {
    let held = held.map_err(|why| format!("the earlier session's {name} does not read at hour {hour}: {why:?}"))?;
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

pub fn parent_lines((reader, line): (recording::Reader, recording::Line), parent: recording_format::RunId, name: &str, hour: Hour) -> Result<(BTreeMap<u64, dataset::stream::Reading>, Option<dataset::stream::Dark>), String> {
    let form = reader.form(name).ok_or_else(|| format!("the earlier session wrote no {name}"))?;
    let generation = recording::Generation::new(0);
    let mut batch = reader.batch(&generation);
    let slot = batch.carried(&recording::At { revision: reader.revision(), line: line.id, hour }, form);
    let held = batch.run(None).take(slot);
    lines_from(&reader, parent, name, hour, held)
}

pub fn parent_lines_batch(
    (reader, line): &(recording::Reader, recording::Line),
    parent: recording_format::RunId,
    asks: &[(&str, Hour)],
) -> Vec<Result<(BTreeMap<u64, dataset::stream::Reading>, Option<dataset::stream::Dark>), String>> {
    if asks.is_empty() {
        return Vec::new();
    }
    let generation = recording::Generation::new(0);
    let mut batch = reader.batch(&generation);
    let slots: Vec<Result<recording::Slot<recording::CarriedAt>, String>> = asks
        .iter()
        .map(|&(name, hour)| {
            let form = reader.form(name).ok_or_else(|| format!("the earlier session wrote no {name}"))?;
            Ok(batch.carried(&recording::At { revision: reader.revision(), line: line.id, hour }, form))
        })
        .collect();
    let mut answers = batch.run(None);
    asks.iter()
        .zip(slots)
        .map(|(&(name, hour), slot)| lines_from(reader, parent, name, hour, answers.take(slot?)))
        .collect()
}
