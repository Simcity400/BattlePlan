use std::collections::HashMap;
use std::io;

use recording_format::cell::OPTIONAL_NONE;
use recording_format::scan::column_at;
use recording_format::{Field, FormId, Hour, Key, OwnedCell, RecordingFile, RunDir, RunId, Shape, Standing, TableId};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell as Put, Kind as Held};
use replay_columnar::store::{Listed, Store};
use replay_columnar::unit::Discard;

use crate::spec::Recorded;
use crate::texts::{REASON, TEXTS, text_key};
use crate::transpose::STRINGS;

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub sampled: Option<i32>,
    pub last: KeptLast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeptLast {
    #[default]
    None,
    Held(Option<i32>),
    Apart { read: Option<i32>, hour: Option<Hour>, sampled: Option<i32> },
}

struct Cursor<'r> {
    raw: &'r [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let end = self.at.checked_add(N).filter(|&end| end <= self.raw.len()).ok_or_else(|| invalid("the recorder's table state ends early"))?;
        let bytes = self.raw[self.at..end].try_into().expect("N bytes");
        self.at = end;
        Ok(bytes)
    }

    fn word(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take::<4>()?))
    }

    fn wide(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take::<8>()?))
    }

    fn optional(&mut self) -> io::Result<Option<i32>> {
        let [some] = self.take::<1>()?;
        let value = i32::from_le_bytes(self.take::<4>()?);
        Ok((some != 0).then_some(value))
    }
}

#[derive(Debug, Default)]
pub struct Extras {
    pub kept: HashMap<usize, Kept>,
    pub listed: HashMap<usize, Listed>,
    pub bases: HashMap<usize, u64>,
}

pub(crate) fn read_extras(raw: &[u8]) -> io::Result<Extras> {
    let mut kept = HashMap::new();
    let mut listed = HashMap::new();
    let mut bases = HashMap::new();
    if raw.is_empty() {
        return Ok(Extras { kept, listed, bases });
    }
    let mut cursor = Cursor { raw, at: 0 };
    for _ in 0..cursor.word()? {
        let table = cursor.word()? as usize;
        let sampled = cursor.optional()?;
        let [tag] = cursor.take::<1>()?;
        let last = match tag {
            0 => KeptLast::None,
            1 => KeptLast::Held(cursor.optional()?),
            _ => KeptLast::Apart { read: cursor.optional()?, hour: cursor.optional()?, sampled: cursor.optional()? },
        };
        kept.insert(table, Kept { sampled, last });
    }
    for _ in 0..cursor.word()? {
        let table = cursor.word()? as usize;
        let mut rows = Listed::default();
        let mut after = 0;
        for _ in 0..cursor.wide()? {
            let (first, end) = (cursor.wide()?, cursor.wide()?);
            if end <= first || first < after {
                return Err(invalid(format!("log table {table} lists its rows out of order")));
            }
            for row in first..end {
                rows.append(row);
            }
            after = end;
        }
        listed.insert(table, rows);
    }
    if cursor.at != raw.len() {
        for _ in 0..cursor.word()? {
            let table = cursor.word()? as usize;
            bases.insert(table, cursor.wide()?);
        }
    }
    if cursor.at != raw.len() {
        return Err(invalid("the recorder's table state holds bytes past its end"));
    }
    Ok(Extras { kept, listed, bases })
}

fn form(file: &RecordingFile, name: &str) -> io::Result<FormId> {
    let at = file.root().forms.iter().position(|decl| decl.name == name).ok_or_else(|| invalid(format!("the recording holds no {name}")))?;
    Ok(FormId(u16::try_from(at).map_err(|_| invalid("a form past 65,535"))?))
}

fn table_at(dir: &RunDir, table: TableId) -> io::Result<usize> {
    dir.tables.iter().position(|held| held.spec.table == table).ok_or_else(|| invalid(format!("the run holds no {table:?}")))
}

fn column(file: &RecordingFile, dir: &RunDir, table: usize, field: Field, hour: Hour) -> io::Result<Vec<OwnedCell>> {
    let at = dir.tables[table].spec.column(field).ok_or_else(|| invalid(format!("{:?} has no {field:?} column", dir.tables[table].spec.table)))?;
    Ok(column_at(file, dir, table, at, hour)?.unwrap_or_default())
}

fn alive(cells: &[OwnedCell], ordinal: usize) -> bool {
    matches!(cells.get(ordinal), Some(OwnedCell::Number(_)))
}

struct Place<'f> {
    file: &'f RecordingFile,
    dir: &'f RunDir,
    texts: usize,
    texts_keys: Vec<Key>,
    ids: HashMap<&'f [u8], u32>,
}

struct Ids {
    texts: HashMap<Key, u32>,
}

impl Place<'_> {
    fn ids(&self, hour: Hour) -> io::Result<Ids> {
        let alive_cells = column(self.file, self.dir, self.texts, Field::Alive, hour)?;
        let values = column(self.file, self.dir, self.texts, Field::Value(0), hour)?;
        let mut texts = HashMap::new();
        for (ordinal, &key) in self.texts_keys.iter().enumerate() {
            if !alive(&alive_cells, ordinal) {
                continue;
            }
            match values.get(ordinal) {
                Some(&OwnedCell::Number(id)) => {
                    texts.insert(key, u32::try_from(id).map_err(|_| invalid("a recorded text id past 32 bits"))?);
                }
                _ => return Err(invalid("a recorded text without its id")),
            }
        }
        Ok(Ids { texts })
    }

    fn id(&self, text: &[u8]) -> io::Result<u32> {
        self.ids.get(text).copied().ok_or_else(|| invalid("a recorded text the recorder's strings do not hold"))
    }

    fn status(&self, standing: Option<Standing>, lexicon: &recording_format::Lexicon, reason: Option<u32>) -> io::Result<Status> {
        Ok(match standing {
            None | Some(Standing::NotRecorded(_) | Standing::Withheld(_)) => Status::NotRecorded,
            Some(Standing::Complete) => Status::Complete,
            Some(Standing::Truncated { missing }) => Status::Truncated { missing },
            Some(Standing::Unavailable(text)) => Status::Unavailable {
                reason: match reason {
                    Some(id) => id,
                    None => self.id(lexicon.get(text).unwrap_or_default().as_bytes())?,
                },
            },
        })
    }

    fn fill(&self, store: &mut Store, at: usize, table: usize, hour: Hour, (status, sampled): (Status, Option<i32>), ids: &Ids) -> io::Result<()> {
        store.status(table, status, true, sampled, false)?;
        let held = &self.dir.tables[at];
        let keys = self.file.keys(held)?;
        let kinds: Vec<Held> = store.kinds(table).to_vec();
        let alive_cells = column(self.file, self.dir, at, Field::Alive, hour)?;
        let slots = column(self.file, self.dir, at, Field::Slot, hour)?;
        let mut live_rows: Vec<(usize, u32)> = Vec::new();
        {
            let mut changes = store.table(table)?;
            for (ordinal, &key) in keys.keys().iter().enumerate() {
                if !alive(&alive_cells, ordinal) {
                    continue;
                }
                let slot = match slots.get(ordinal) {
                    Some(&OwnedCell::Number(slot)) => u32::try_from(slot).map_err(|_| invalid(format!("table {table} holds a row slot past 32 bits")))?,
                    _ => return Err(invalid(format!("table {table} holds a live row without its slot"))),
                };
                changes.insert_given_at(slot, key)?;
                live_rows.push((ordinal, slot));
            }
        }
        drop(keys);
        drop(alive_cells);
        drop(slots);
        for (field, &kind) in kinds.iter().enumerate() {
            let col = column(self.file, self.dir, at, Field::Value(field as u16), hour)?;
            let mut changes = store.table(table)?;
            for &(ordinal, slot) in &live_rows {
                let cell = col.get(ordinal).unwrap_or(&OwnedCell::Unrecorded);
                match cell {
                    OwnedCell::Unrecorded | OwnedCell::Absent => changes.unrecord(slot, field)?,
                    OwnedCell::Missing(_) if kind == Held::OptionalI64 => changes.write(slot, field, Put::OptionalI64(None))?,
                    OwnedCell::Missing(_) if kind == Held::OptionalU64 => changes.write(slot, field, Put::OptionalU64(None))?,
                    OwnedCell::Missing(_) if kind == Held::OptionalI32 => changes.write(slot, field, Put::OptionalI32(None))?,
                    OwnedCell::Missing(_) if kind == Held::OptionalU32 => changes.write(slot, field, Put::OptionalU32(None))?,
                    OwnedCell::Missing(_) => return Err(invalid(format!("table {table} holds a missing cell the recorder never writes"))),
                    &OwnedCell::Number(number) => {
                        let put = match kind {
                            Held::U8 => Put::U8(number as u8),
                            Held::I8 => Put::I8(number as i8),
                            Held::U16 => Put::U16(number as u16),
                            Held::I16 => Put::I16(number as i16),
                            Held::U32 => Put::U32(number as u32),
                            Held::I32 => Put::I32(number as i32),
                            Held::U64 => Put::U64(number as u64),
                            Held::I64 => Put::I64(number),
                            Held::Bool => Put::Bool(number != 0),
                            Held::OptionalI32 => Put::OptionalI32((number != OPTIONAL_NONE).then_some(number as i32)),
                            Held::OptionalU32 => Put::OptionalU32((number != OPTIONAL_NONE).then_some(number as u32)),
                            Held::OptionalI64 => Put::OptionalI64(Some(number)),
                            Held::OptionalU64 => Put::OptionalU64(Some(number as u64)),
                            other => return Err(invalid(format!("a number recorded in a {other:?} column"))),
                        };
                        changes.write(slot, field, put)?;
                    }
                    OwnedCell::Bytes(bytes) => match kind {
                        Held::Bytes => {
                            let id = match ids.texts.get(&text_key(table, field as u16, ordinal as u32)) {
                                Some(&id) => id,
                                None => self.id(bytes)?,
                            };
                            changes.write(slot, field, Put::Bytes(id))?;
                        }
                        Held::Opaque => changes.write(slot, field, Put::Opaque(bytes))?,
                        Held::U32List => {
                            let items: Vec<u32> = bytes.chunks_exact(4).map(|item| u32::from_le_bytes(item.try_into().expect("four bytes"))).collect();
                            changes.write(slot, field, Put::U32List(&items))?;
                        }
                        Held::U64List => {
                            let items: Vec<u64> = bytes.chunks_exact(8).map(|item| u64::from_le_bytes(item.try_into().expect("eight bytes"))).collect();
                            changes.write(slot, field, Put::U64List(&items))?;
                        }
                        Held::OptionalI64 | Held::OptionalU64 => {
                            let value = match bytes.len() {
                                0 => None,
                                8 => Some(u64::from_le_bytes(bytes[..].try_into().expect("eight bytes"))),
                                other => return Err(invalid(format!("an optional 64-bit value of {other} bytes"))),
                            };
                            let put = if kind == Held::OptionalI64 { Put::OptionalI64(value.map(|value| value as i64)) } else { Put::OptionalU64(value) };
                            changes.write(slot, field, put)?;
                        }
                        other => return Err(invalid(format!("bytes recorded in a {other:?} column"))),
                    },
                }
            }
        }
        if matches!(status, Status::Truncated { .. }) {
            let reads = match held.spec.column(Field::Read) {
                Some(_) => column(self.file, self.dir, at, Field::Read, hour)?,
                None => Vec::new(),
            };
            let mut read = Vec::new();
            for &(ordinal, slot) in &live_rows {
                if matches!(reads.get(ordinal), Some(OwnedCell::Number(1))) {
                    read.push(slot);
                }
            }
            read.sort_unstable();
            store.table(table)?.read_rows(&read)?;
        }
        Ok(())
    }
}

pub(crate) fn rebuild_store(
    file: &RecordingFile,
    run: RunId,
    store: &mut Store,
    tables: &[Recorded],
    extras: &[u8],
    pins: &mut dyn FnMut(&mut Store) -> io::Result<()>,
) -> io::Result<Vec<(usize, Hour)>> {
    let held = file.root().open.iter().find(|held| held.run == run).ok_or_else(|| invalid(format!("run {} is not under way in the recording", run.0)))?;
    let (first, through) = (held.first, held.through);
    let dir = file.run_dir(run)?;
    let lexicon = file.lexicon(&dir)?;
    let Extras { kept, mut listed, bases } = read_extras(extras)?;
    let strings_at = table_at(&dir, TableId::Carry(form(file, STRINGS)?))?;
    let mut strings: Vec<Vec<u8>> = Vec::new();
    for entry in &dir.tables[strings_at].log_blocks {
        let block = file.log_rows(entry)?;
        for row in 0..block.rows() {
            match block.cell(row, 0) {
                recording_format::Cell::Value(recording_format::Value::Bytes(text)) => strings.push(text.to_vec()),
                _ => return Err(invalid("a recorder's string that holds no text")),
            }
        }
    }
    store.begin_run(first);
    pins(store)?;
    let mut pinned: Vec<(u32, Vec<u8>)> = store.strings().iter().map(|(id, text)| (id, text.to_vec())).collect();
    pinned.sort_unstable();
    let mut ids = HashMap::with_capacity(strings.len() + pinned.len());
    for (id, text) in strings.iter().enumerate() {
        ids.entry(text.as_slice()).or_insert(id as u32);
    }
    for (id, text) in &pinned {
        ids.entry(text.as_slice()).or_insert(*id);
    }
    let texts = table_at(&dir, TableId::Carry(form(file, TEXTS)?))?;
    let place = Place {
        file,
        dir: &dir,
        texts,
        texts_keys: file.keys(&dir.tables[texts])?.keys().to_vec(),
        ids,
    };
    let now = place.ids(through)?;
    let appends: Vec<&[u8]> = strings.iter().map(Vec::as_slice).collect();
    store.begin_hour(through, &appends)?;
    let mut apart = Vec::new();
    for recorded in tables {
        let table = recorded.store;
        let at = table_at(&dir, recorded.spec.table)?;
        let standing = dir.tables[at].standings.at(through);
        let status = place.status(standing, &lexicon, now.texts.get(&text_key(table, REASON, 0)).copied())?;
        let kept = kept.get(&table).copied().unwrap_or_default();
        if recorded.spec.shape == Shape::Log {
            store.status(table, status, true, kept.sampled, false)?;
            let base = bases.get(&table).copied().unwrap_or(0);
            store.restore_log(table, base + dir.tables[at].rows(), listed.remove(&table).unwrap_or_default())?;
            continue;
        }
        if let KeptLast::Apart { read, hour, sampled } = kept.last {
            let hour = hour.ok_or_else(|| invalid(format!("table {table} keeps its last complete read with no hour")))?;
            place.fill(store, at, table, hour, (Status::Complete, sampled), &place.ids(hour)?)?;
            store.restore_last(table, read, true)?;
            let live: Vec<u32> = store.view(table).rows().collect();
            let mut changes = store.table(table)?;
            for slot in live {
                changes.delete(slot)?;
            }
            apart.push((table, hour));
        }
        place.fill(store, at, table, through, (status, kept.sampled), &now)?;
        if let KeptLast::Held(read) = kept.last {
            store.restore_last(table, read, false)?;
        }
    }
    store.end_hour(&mut Discard)?;
    store.shed();
    Ok(apart)
}
