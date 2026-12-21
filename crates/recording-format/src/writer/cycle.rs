use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};

use super::{FileWriter, LOG_BLOCK_ROWS, put};
use crate::bits::{Bytes, Out, check};
use crate::cell::{Cell, ColumnKind};
use crate::codec::{Codec, Compression};
use crate::directory::{AmendEntry, DirectoryPage, EpochEntry, EpochPart, FactRef, KeyBlockEntry, LogBlockEntry, Revision, RunDir, RunRef, Shape, YearPage};
use crate::envelope::{Extent, ReadExtent, SectionKind, footer, open_section, root_digest, section};
use crate::epoch::{encode_epoch_parts, encode_part, head_snapshot_range, stored_run};
use crate::file::RecordingFile;
use crate::header::HEADER_BYTES;
use crate::ids::{Hour, RunId};
use crate::keys::{decode_keys, encode_keys};
use crate::log::{AmendWriter, LogBlockWriter};
use crate::read_at::{ReadAt, Sink, SinkRead};
use crate::refused::Refused;

pub const SETTLED: &str = "format.settled";

pub const PENDING: &str = "format.pending";

pub const STOPPED: &str = "a cycle stopped before it was installed";

pub const WINDOW_A_THREAD: usize = 4;

pub const FREEZE_BLOCK: usize = 16 << 10;

const TAG: u64 = 1 << 62;

const COPY_BYTES: usize = 1 << 20;

const STAGE_RAM_LIMIT: u64 = 4 << 20;

const BUNDLE_MAX_RAW: u64 = 512 << 10;

const SPLIT_MIN_CHANGES: u32 = 200_000;

const PACK_SAME_TABLE_MAX_RAW: u64 = 512 << 10;
const PACK_CROSS_TABLE_MAX_ITEM: u64 = 64 << 10;
const PACK_CROSS_TABLE_MAX_RAW: u64 = 256 << 10;
const PACK_KEY_MAX_ITEM: u64 = 128 << 10;
const PACK_KEY_MAX_RAW: u64 = 256 << 10;
const PACK_LOG_MAX_ITEM: u64 = 64 << 10;
const PACK_LOG_MAX_RAW: u64 = 256 << 10;

static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

struct StagingFile {
    file: Option<File>,
    path: PathBuf,
    len: u64,
}

impl StagingFile {
    fn create() -> io::Result<StagingFile> {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..64 {
            let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("bp-cycle-{pid}-{seq}.tmp"));
            match OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
                Ok(file) => return Ok(StagingFile { file: Some(file), path, len: 0 }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(io::ErrorKind::AlreadyExists, "could not create a unique compaction staging file"))
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<u64> {
        let offset = self.len;
        let file = self.file.as_mut().expect("staging file open");
        file.write_all(bytes)?;
        self.len += bytes.len() as u64;
        Ok(offset)
    }

    fn read_at(&self, offset: u64, out: &mut [u8]) -> io::Result<()> {
        let file = self.file.as_ref().expect("staging file open");
        ReadAt::read_at(file, offset, out)
    }
}

impl Drop for StagingFile {
    fn drop(&mut self) {
        self.file.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moving {
    pub from: u64,
    pub dead: u64,
    pub image: u64,
    pub finals: u64,
    pub pieces: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settled {
    pub settled: u64,
    pub pieces: u64,
    pub hours: u64,
    pub revision: u64,
    pub moving: Option<Moving>,
}

impl Default for Settled {
    fn default() -> Settled {
        Settled { settled: HEADER_BYTES as u64, pieces: HEADER_BYTES as u64, hours: 0, revision: 0, moving: None }
    }
}

impl Settled {
    fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        out.varint(self.settled);
        out.varint(self.pieces);
        out.varint(self.hours);
        out.varint(self.revision);
        match self.moving {
            None => out.u8(0),
            Some(moving) => {
                out.u8(1);
                for value in [moving.from, moving.dead, moving.image, moving.finals, moving.pieces] {
                    out.varint(value);
                }
            }
        }
        out.bytes
    }

    fn decode(raw: &[u8]) -> Result<Settled, Refused> {
        let mut bytes = Bytes::new(raw);
        let (settled, pieces, hours, revision) = (bytes.varint()?, bytes.varint()?, bytes.varint()?, bytes.varint()?);
        let moving = match bytes.u8()? {
            0 => None,
            _ => Some(Moving { from: bytes.varint()?, dead: bytes.varint()?, image: bytes.varint()?, finals: bytes.varint()?, pieces: bytes.varint()? }),
        };
        bytes.finish("the settled part's record")?;
        Ok(Settled { settled, pieces, hours, revision, moving })
    }

    pub fn of(file: &RecordingFile) -> Result<Settled, Refused> {
        match file.named(SETTLED)? {
            Some(raw) => Settled::decode(&raw),
            None => Ok(Settled::default()),
        }
    }

    pub fn from(&self, end: bool) -> u64 {
        match (self.moving, end) {
            (Some(moving), _) => moving.from,
            (None, true) => self.pieces,
            (None, false) => self.settled,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pending {
    pub length: u64,
    pub from: u64,
}

impl Pending {
    fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        out.varint(self.length);
        out.varint(self.from);
        out.bytes
    }

    fn decode(raw: &[u8]) -> Result<Pending, Refused> {
        let mut bytes = Bytes::new(raw);
        let (length, from) = (bytes.varint()?, bytes.varint()?);
        bytes.finish("a pending cycle's record")?;
        Ok(Pending { length, from })
    }
}

pub fn chained_body(previous: Option<Extent>, chunk: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(26 + chunk.len());
    match previous {
        None => body.push(0),
        Some(extent) => {
            body.push(1);
            body.extend_from_slice(&extent.offset.to_le_bytes());
            body.extend_from_slice(&extent.stored.to_le_bytes());
            body.extend_from_slice(&extent.raw.to_le_bytes());
            body.push(extent.codec.tag());
            body.extend_from_slice(&extent.check.to_le_bytes());
        }
    }
    body.extend_from_slice(chunk);
    body
}

pub fn chain_link(body: &[u8]) -> Result<(Option<Extent>, &[u8]), Refused> {
    let damaged = |detail: &str| Refused::Damaged { what: "a chain of named sections", detail: detail.to_owned() };
    let (&flag, rest) = body.split_first().ok_or_else(|| damaged("holds an empty link"))?;
    if flag == 0 {
        return Ok((None, rest));
    }
    if rest.len() < 25 {
        return Err(damaged("holds a link cut short"));
    }
    let word = |at: usize, bytes: usize| -> u64 {
        let mut held = [0u8; 8];
        held[..bytes].copy_from_slice(&rest[at..at + bytes]);
        u64::from_le_bytes(held)
    };
    let codec = Codec::from_tag(rest[16])?;
    Ok((Some(Extent { offset: word(0, 8), stored: word(8, 4) as u32, raw: word(12, 4) as u32, codec, check: word(17, 8) }), &rest[25..]))
}

#[derive(Debug, Default)]
pub struct Spent {
    pub decoded: AtomicU64,
    pub encoded: AtomicU64,
    pub pieces: AtomicU64,
    pub held: AtomicU64,
}


pub struct Layout<'a> {
    pub codec: Codec,
    pub budget: u64,
    pub threads: usize,
    pub chains: &'a [&'a str],
    pub pace: &'a (dyn Fn() -> bool + Sync),
    pub spent: Option<&'a Spent>,
}

enum Item {
    Data { stored: Vec<u8>, raw: u32, codec: Codec },
    Staged { offset: u64, stored: u32, raw: u32, codec: Codec, check: u64 },
    Copy(Extent),
    Page(YearPage),
    Directory(Box<RunDir>),
    Chunk { previous: Option<Extent>, chunk: Vec<u8> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Final,
    Piece,
    Block,
    Log,
    Tail,
}

pub struct Image {
    snapshot: Revision,
    from: u64,
    hours: u64,
    items: Vec<Option<Item>>,
    roles: Vec<Role>,
    open: Vec<RunDir>,
    finished: Vec<(RunId, Extent)>,
    facts: Vec<(String, Extent)>,
    named: Vec<(String, Extent)>,
    chains: Vec<(String, Extent)>,
    chunks: HashMap<u64, Extent>,
    staging: Option<StagingFile>,
    ram_bytes: u64,
}

impl Image {
    pub fn snapshot(&self) -> Revision {
        self.snapshot
    }

    pub fn from(&self) -> u64 {
        self.from
    }

    pub fn bytes(&self) -> u64 {
        self.items
            .iter()
            .flatten()
            .map(|item| match item {
                Item::Data { stored, .. } => stored.len() as u64,
                Item::Chunk { chunk, .. } => chunk.len() as u64 + 26,
                Item::Staged { .. } | Item::Copy(_) | Item::Page(_) | Item::Directory(_) => 0,
            })
            .sum()
    }

    fn store_item(&mut self, at: usize, item: Item) -> io::Result<()> {
        match item {
            Item::Data { stored, raw, codec } if self.ram_bytes + stored.len() as u64 > STAGE_RAM_LIMIT => {
                let stored_len = u32::try_from(stored.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
                let checksum = check(&stored);
                let staging = match self.staging.as_mut() {
                    Some(staging) => staging,
                    None => self.staging.insert(StagingFile::create()?),
                };
                let offset = staging.append(&stored)?;
                self.items[at] = Some(Item::Staged { offset, stored: stored_len, raw, codec, check: checksum });
            }
            Item::Data { mut stored, raw, codec } => {
                stored.shrink_to_fit();
                self.ram_bytes += stored.len() as u64;
                self.items[at] = Some(Item::Data { stored, raw, codec });
            }
            other => {
                self.items[at] = Some(other);
            }
        }
        Ok(())
    }

    fn slot(&mut self, role: Role, item: Option<Item>) -> Extent {
        self.items.push(item);
        self.roles.push(role);
        Extent { offset: TAG | (self.items.len() - 1) as u64, ..Extent::EMPTY }
    }

    fn order(&self) -> Vec<usize> {
        let of = |wanted: &[Role], kinds: &dyn Fn(&Item) -> bool| -> Vec<usize> {
            (0..self.items.len()).filter(|&at| wanted.contains(&self.roles[at]) && self.items[at].as_ref().is_some_and(kinds)).collect()
        };
        let data = |item: &Item| matches!(item, Item::Data { .. } | Item::Staged { .. } | Item::Copy(_));
        let mut order = of(&[Role::Final], &data);
        order.extend(of(&[Role::Final], &|item| matches!(item, Item::Chunk { .. })));
        order.extend(of(&[Role::Final], &|item| matches!(item, Item::Page(_))));
        order.extend(of(&[Role::Final], &|item| matches!(item, Item::Directory(_))));
        order.extend(of(&[Role::Piece, Role::Block, Role::Log], &data));
        order.extend(of(&[Role::Tail], &data));
        order.extend(of(&[Role::Tail], &|item| matches!(item, Item::Page(_))));
        order
    }
}

fn tagged(extent: &Extent) -> Option<usize> {
    (extent.offset & TAG != 0).then_some((extent.offset & !TAG) as usize)
}

fn visit_extents(dir: &RunDir, include_years: bool, mut each: impl FnMut(&Extent)) {
    for extent in &dir.lexicon {
        each(extent);
    }
    for table in &dir.tables {
        for block in &table.key_blocks {
            each(&block.extent);
        }
        for block in &table.log_blocks {
            each(&block.extent);
        }
        for block in &table.amendments {
            each(&block.extent);
        }
        for column in &table.columns {
            if include_years {
                for extent in column.years.iter().flatten() {
                    each(extent);
                }
            }
            for entry in &column.recent {
                for part in &entry.parts {
                    each(&part.extent);
                }
            }
        }
    }
}

fn each_extent(dir: &mut RunDir, mut each: impl FnMut(&mut Extent)) {
    for extent in &mut dir.lexicon {
        each(extent);
    }
    for table in &mut dir.tables {
        for block in &mut table.key_blocks {
            each(&mut block.extent);
        }
        for block in &mut table.log_blocks {
            each(&mut block.extent);
        }
        for block in &mut table.amendments {
            each(&mut block.extent);
        }
        for column in &mut table.columns {
            for extent in column.years.iter_mut().flatten() {
                each(extent);
            }
            for entry in &mut column.recent {
                for part in &mut entry.parts {
                    each(&mut part.extent);
                }
            }
        }
    }
}

fn page_extents(page: &mut YearPage, mut each: impl FnMut(&mut Extent)) {
    for entry in &mut page.epochs {
        for part in &mut entry.parts {
            each(&mut part.extent);
        }
    }
}

enum PackRawSource {
    Extent(Extent, Option<u16>),
    Raw(Vec<u8>),
}

enum Work {
    Copy(Extent),
    Recompress(Extent),
    ExtractRaw(Extent, u16),
    Merge { kind: ColumnKind, head: bool, first: Hour, keys: u32, parts: Vec<(Extent, Option<u16>)> },
    Bundle { first: Hour, keys: u32, members: Vec<(Hour, Vec<(Extent, Option<u16>)>)> },
    Pack { members: Vec<PackMember> },
    PackRaw { items: Vec<PackRawSource> },
    Raw(Vec<u8>),
}

struct PackMember {
    kind: ColumnKind,
    first: Hour,
    keys: u32,
    parts: Vec<(Extent, Option<u16>)>,
}

fn split_oversized_epoch(
    input: &RecordingFile,
    entry: &EpochEntry,
    kind: ColumnKind,
    rule: crate::close::CloseRule,
) -> Result<Option<Vec<(EpochEntry, Vec<u8>)>>, Refused> {
    if !entry.closed || entry.changes < SPLIT_MIN_CHANGES || entry.parts.is_empty() {
        return Ok(None);
    }
    if i64::from(entry.last) - i64::from(entry.first) < i64::from(rule.floor) {
        return Ok(None);
    }
    let epoch = input.epoch(entry, crate::epoch::ALL_CHUNKS)?;
    let init_keys = epoch.snapshot.len();
    let mut cur_states: Vec<u8> = (0..init_keys).map(|i| epoch.snapshot.state(i)).collect();
    let mut cur_numbers: Vec<i64> = epoch.snapshot.numbers.clone();
    let mut cur_bytes: Vec<Vec<u8>> = if kind == ColumnKind::Bytes {
        (0..init_keys)
            .map(|i| match epoch.snapshot_cell(i as u32) {
                Cell::Value(crate::cell::Value::Bytes(b)) => b.to_vec(),
                _ => Vec::new(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let absent_bits = crate::cell::State::Absent as u8;
    let value_bits = crate::cell::State::Value as u8;
    let mut live_count: u64 = cur_states.iter().filter(|&&s| s != absent_bits).count() as u64;
    let mut held_bytes: u64 = if kind == ColumnKind::Bytes {
        cur_states
            .iter()
            .enumerate()
            .filter(|&(_, &s)| s != absent_bits)
            .map(|(i, &s)| {
                if s == value_bits {
                    (cur_bytes[i].len() as u64).max(crate::close::CloseRule::NUMBER_BYTES)
                } else {
                    crate::close::CloseRule::NUMBER_BYTES
                }
            })
            .sum()
    } else {
        live_count.saturating_mul(crate::close::CloseRule::NUMBER_BYTES)
    };

    let mut sub_first = entry.first;
    let mut sub_snap_states = cur_states.clone();
    let mut sub_snap_numbers = cur_numbers.clone();
    let mut sub_snap_bytes = cur_bytes.clone();
    let mut sub_run = crate::epoch::ChangeRun::new(sub_first);
    let mut sub_applied: u64 = 0;
    let mut out: Vec<(EpochEntry, Vec<u8>)> = Vec::new();

    let chg_len = epoch.changes.len();
    let mut idx = 0usize;
    while idx < chg_len {
        let hour = epoch.changes.hours[idx];
        while idx < chg_len && epoch.changes.hours[idx] == hour {
            let ord = epoch.changes.keys[idx];
            let st = epoch.changes.state(idx);
            let num = epoch.changes.numbers[idx];
            let at = ord as usize;
            if at >= cur_states.len() {
                cur_states.resize(at + 1, absent_bits);
                cur_numbers.resize(at + 1, 0);
                if kind == ColumnKind::Bytes {
                    cur_bytes.resize(at + 1, Vec::new());
                }
            }
            let old_st = cur_states[at];
            let old_num = cur_numbers[at];
            let prior_cell = match crate::cell::State::from_bits(old_st) {
                crate::cell::State::Value => match kind {
                    ColumnKind::Number => Cell::Value(crate::cell::Value::Number(old_num)),
                    ColumnKind::Bytes => Cell::Value(crate::cell::Value::Bytes(&cur_bytes[at])),
                },
                crate::cell::State::Missing => Cell::Missing(crate::cell::reason_of(old_num)),
                crate::cell::State::Unrecorded => Cell::Unrecorded,
                crate::cell::State::Absent => Cell::Absent,
            };
            let new_cell = epoch.cell(st, num);
            let delta_cost = sub_run.push(hour, ord, new_cell, prior_cell);
            sub_applied = sub_applied.saturating_add(delta_cost);

            if kind == ColumnKind::Bytes {
                let old_cost = if old_st == absent_bits {
                    0
                } else if old_st == value_bits {
                    (cur_bytes[at].len() as u64).max(crate::close::CloseRule::NUMBER_BYTES)
                } else {
                    crate::close::CloseRule::NUMBER_BYTES
                };
                cur_states[at] = st;
                cur_numbers[at] = num;
                match new_cell {
                    Cell::Value(crate::cell::Value::Bytes(b)) => {
                        cur_bytes[at].clear();
                        cur_bytes[at].extend_from_slice(b);
                    }
                    _ => cur_bytes[at].clear(),
                }
                let new_cost = if st == absent_bits {
                    0
                } else if st == value_bits {
                    (cur_bytes[at].len() as u64).max(crate::close::CloseRule::NUMBER_BYTES)
                } else {
                    crate::close::CloseRule::NUMBER_BYTES
                };
                held_bytes = held_bytes.saturating_sub(old_cost).saturating_add(new_cost);
            } else {
                if old_st == absent_bits && st != absent_bits {
                    live_count += 1;
                } else if old_st != absent_bits && st == absent_bits {
                    live_count = live_count.saturating_sub(1);
                }
                cur_states[at] = st;
                cur_numbers[at] = num;
                held_bytes = live_count.saturating_mul(crate::close::CloseRule::NUMBER_BYTES);
            }
            idx += 1;
        }

        if hour < entry.last
            && sub_first < hour
            && rule.closes(sub_first, hour, sub_applied, crate::close::CloseRule::held_for(held_bytes))
        {
            let snap = crate::epoch::encode_snapshot(kind, &sub_snap_numbers, &sub_snap_states, &sub_snap_bytes);
            let sub_keys = sub_snap_states.len();
            let raw = crate::epoch::encode_epoch(kind, sub_first, hour, sub_keys, &snap, &sub_run);
            let sub_changes = sub_run.len() as u32;
            let sub_entry = EpochEntry {
                first: sub_first,
                last: hour,
                closed: true,
                keys: sub_keys as u32,
                changes: sub_changes,
                parts: crate::directory::EpochParts::from_one(EpochPart {
                    after: sub_first,
                    through: hour,
                    changes: sub_changes,
                    extent: Extent::EMPTY,
                    slot: None,
                }),
            };
            out.push((sub_entry, raw));
            sub_first = hour;
            sub_snap_states.clone_from(&cur_states);
            sub_snap_numbers.clone_from(&cur_numbers);
            if kind == ColumnKind::Bytes {
                sub_snap_bytes.clone_from(&cur_bytes);
            }
            sub_run = crate::epoch::ChangeRun::new(sub_first);
            sub_applied = 0;
        }
    }

    if out.is_empty() {
        return Ok(None);
    }
    let snap = crate::epoch::encode_snapshot(kind, &sub_snap_numbers, &sub_snap_states, &sub_snap_bytes);
    let sub_keys = sub_snap_states.len();
    let raw = crate::epoch::encode_epoch(kind, sub_first, entry.last, sub_keys, &snap, &sub_run);
    let sub_changes = sub_run.len() as u32;
    let sub_entry = EpochEntry {
        first: sub_first,
        last: entry.last,
        closed: entry.closed,
        keys: sub_keys as u32,
        changes: sub_changes,
        parts: crate::directory::EpochParts::from_one(EpochPart {
            after: sub_first,
            through: entry.last,
            changes: sub_changes,
            extent: Extent::EMPTY,
            slot: None,
        }),
    };
    out.push((sub_entry, raw));
    Ok(Some(out))
}

fn prepared(input: &RecordingFile, codec: Codec, settled: bool, work: Work, spent: Option<&Spent>) -> io::Result<Item> {
    let length = input.revision().length;
    match work {
        Work::Copy(extent) => {
            let mut stored = vec![0; extent.stored as usize];
            extent.read_stored(&**input.reader(), length, &mut stored)?;
            Ok(Item::Data { stored, raw: extent.raw, codec: extent.codec })
        }
        Work::Recompress(extent) => {
            let mut raw = Vec::new();
            extent.read_into(&**input.reader(), length, &mut raw)?;
            if let Some(spent) = spent {
                spent.decoded.fetch_add(raw.len() as u64, Ordering::Relaxed);
                spent.encoded.fetch_add(raw.len() as u64, Ordering::Relaxed);
            }
            let (new_codec, stored) = codec.compress_settled(raw);
            if stored.len() < extent.stored as usize {
                Ok(Item::Data { stored, raw: extent.raw, codec: new_codec })
            } else {
                let mut orig = vec![0; extent.stored as usize];
                extent.read_stored(&**input.reader(), length, &mut orig)?;
                Ok(Item::Data { stored: orig, raw: extent.raw, codec: extent.codec })
            }
        }
        Work::Merge { kind, head, first, keys, parts } => {
            let mut raw = Vec::new();
            let mut joined = None;
            let mut head_raw = None;
            let mut snap_range = 0..0;
            for (at, &(extent, slot)) in parts.iter().enumerate() {
                raw.clear();
                input.read_part_extent_into(&extent, slot, &mut raw)?;
                if let Some(spent) = spent {
                    spent.decoded.fetch_add(raw.len() as u64, Ordering::Relaxed);
                }
                let run = stored_run(&raw)?;
                if at == 0 {
                    if head {
                        snap_range = head_snapshot_range(&raw)?;
                        head_raw = Some(std::mem::take(&mut raw));
                    }
                    joined = Some(run);
                } else if let Some(held) = joined.as_mut() {
                    if run.after != held.through || run.kind != kind {
                        return Err(Refused::damaged("an epoch's part", format!("does not continue its epoch from hour {}", held.through)).into());
                    }
                    held.through = run.through;
                    held.run.append(run.run);
                }
            }
            drop(raw);
            let joined = joined.ok_or_else(|| io::Error::other("a merge of no parts"))?;
            if head {
                let head_bytes = head_raw.take().ok_or_else(|| io::Error::other("a merge of no parts"))?;
                let (header, run_bytes) = encode_epoch_parts(kind, first, joined.through, keys as usize, &head_bytes[snap_range.clone()], &joined.run);
                drop(joined);
                raw_parts_item(codec, settled, &[&header, &head_bytes[snap_range], &run_bytes], spent)
            } else {
                let encoded_raw = encode_part(kind, joined.after, joined.through, &joined.run);
                drop(joined);
                raw_item(codec, settled, encoded_raw, spent)
            }
        }
        Work::Bundle { first, keys, members } => {
            let mut cols = Vec::with_capacity(members.len());
            let mut raw = Vec::new();
            for (col_through, parts) in &members {
                let mut joined = None;
                let mut snap = Vec::new();
                for (at, &(extent, slot)) in parts.iter().enumerate() {
                    raw.clear();
                    input.read_part_extent_into(&extent, slot, &mut raw)?;
                    if let Some(spent) = spent {
                        spent.decoded.fetch_add(raw.len() as u64, Ordering::Relaxed);
                    }
                    let run = stored_run(&raw)?;
                    if at == 0 {
                        let snap_range = head_snapshot_range(&raw)?;
                        snap = raw[snap_range].to_vec();
                        joined = Some(run);
                    } else if let Some(held) = joined.as_mut() {
                        if run.after != held.through || run.kind != ColumnKind::Number {
                            return Err(Refused::damaged("an epoch's part", format!("does not continue its epoch from hour {}", held.through)).into());
                        }
                        held.through = run.through;
                        held.run.append(run.run);
                    }
                }
                let joined = joined.ok_or_else(|| io::Error::other("a bundle of no parts"))?;
                if joined.kind != ColumnKind::Number || joined.after != first || joined.through != *col_through {
                    return Err(Refused::damaged("a table bundle", "combines mismatched epochs").into());
                }
                cols.push((*col_through, snap, joined.run));
            }
            drop(raw);
            let encoded = crate::bundle::encode_bundle(first, keys, &cols);
            drop(cols);
            raw_item(codec, settled, encoded, spent)
        }
        Work::Pack { members } => {
            let mut items: Vec<Vec<u8>> = Vec::with_capacity(members.len());
            let mut raw = Vec::new();
            for member in &members {
                if member.parts.len() == 1 {
                    let (extent, slot) = member.parts[0];
                    let mut buf = Vec::new();
                    input.read_part_extent_into(&extent, slot, &mut buf)?;
                    if let Some(spent) = spent {
                        spent.decoded.fetch_add(buf.len() as u64, Ordering::Relaxed);
                    }
                    items.push(buf);
                } else {
                    let mut joined = None;
                    let mut head_raw = None;
                    let mut snap_range = 0..0;
                    for (at, &(extent, slot)) in member.parts.iter().enumerate() {
                        raw.clear();
                        input.read_part_extent_into(&extent, slot, &mut raw)?;
                        if let Some(spent) = spent {
                            spent.decoded.fetch_add(raw.len() as u64, Ordering::Relaxed);
                        }
                        let run = stored_run(&raw)?;
                        if at == 0 {
                            snap_range = head_snapshot_range(&raw)?;
                            head_raw = Some(std::mem::take(&mut raw));
                            joined = Some(run);
                        } else if let Some(held) = joined.as_mut() {
                            if run.after != held.through || run.kind != member.kind {
                                return Err(Refused::damaged("an epoch's part", format!("does not continue its epoch from hour {}", held.through)).into());
                            }
                            held.through = run.through;
                            held.run.append(run.run);
                        }
                    }
                    let joined = joined.ok_or_else(|| io::Error::other("a pack member of no parts"))?;
                    let head_bytes = head_raw.take().ok_or_else(|| io::Error::other("a pack member of no parts"))?;
                    let (header, run_bytes) = encode_epoch_parts(member.kind, member.first, joined.through, member.keys as usize, &head_bytes[snap_range.clone()], &joined.run);
                    let mut merged = Vec::with_capacity(header.len() + snap_range.len() + run_bytes.len());
                    merged.extend_from_slice(&header);
                    merged.extend_from_slice(&head_bytes[snap_range]);
                    merged.extend_from_slice(&run_bytes);
                    items.push(merged);
                }
            }
            drop(raw);
            let slices: Vec<&[u8]> = items.iter().map(Vec::as_slice).collect();
            let encoded = crate::bundle::encode_pack(&slices);
            drop(items);
            raw_item(codec, settled, encoded, spent)
        }
        Work::ExtractRaw(extent, slot) => {
            let mut buf = Vec::new();
            input.read_part_extent_into(&extent, Some(slot), &mut buf)?;
            if let Some(spent) = spent {
                spent.decoded.fetch_add(buf.len() as u64, Ordering::Relaxed);
            }
            raw_item(codec, settled, buf, spent)
        }
        Work::PackRaw { items } => {
            let mut bufs: Vec<Vec<u8>> = Vec::with_capacity(items.len());
            for src in items {
                match src {
                    PackRawSource::Raw(buf) => bufs.push(buf),
                    PackRawSource::Extent(extent, slot) => {
                        let mut buf = Vec::new();
                        input.read_part_extent_into(&extent, slot, &mut buf)?;
                        if let Some(spent) = spent {
                            spent.decoded.fetch_add(buf.len() as u64, Ordering::Relaxed);
                        }
                        bufs.push(buf);
                    }
                }
            }
            let slices: Vec<&[u8]> = bufs.iter().map(Vec::as_slice).collect();
            let encoded = crate::bundle::encode_pack(&slices);
            drop(bufs);
            raw_item(codec, settled, encoded, spent)
        }
        Work::Raw(raw) => raw_item(codec, settled, raw, spent),
    }
}

fn raw_parts_item(codec: Codec, settled: bool, parts: &[&[u8]], spent: Option<&Spent>) -> io::Result<Item> {
    let total: usize = parts.iter().map(|p| p.len()).sum();
    let length = u32::try_from(total).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
    if let Some(spent) = spent {
        spent.encoded.fetch_add(u64::from(length), Ordering::Relaxed);
    }
    let (codec, stored) = if settled { codec.compress_parts_settled(parts) } else { codec.compress_parts(parts) };
    Ok(Item::Data { stored, raw: length, codec })
}

fn raw_item(codec: Codec, settled: bool, raw: Vec<u8>, spent: Option<&Spent>) -> io::Result<Item> {
    let length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
    if let Some(spent) = spent {
        spent.encoded.fetch_add(u64::from(length), Ordering::Relaxed);
    }
    let (codec, stored) = if settled { codec.compress_settled(raw) } else { codec.compress(raw) };
    Ok(Item::Data { stored, raw: length, codec })
}

struct Gate {
    taken: usize,
    written: usize,
    failed: bool,
}

fn pipeline<T: Send, R: Send>(threads: usize, items: Vec<T>, work: impl Fn(T) -> io::Result<R> + Sync, mut write: impl FnMut(R) -> io::Result<()>) -> io::Result<()> {
    let count = items.len();
    if threads <= 1 || count <= 1 {
        for item in items {
            write(work(item)?)?;
        }
        return Ok(());
    }
    let threads = threads.min(count).max(1);
    let window = threads * WINDOW_A_THREAD;
    let items: Vec<Mutex<Option<T>>> = items.into_iter().map(|item| Mutex::new(Some(item))).collect();
    let gate = (Mutex::new(Gate { taken: 0, written: 0, failed: false }), Condvar::new());
    let lock = || gate.0.lock().unwrap_or_else(PoisonError::into_inner);
    let (items, work, gate, lock) = (&items, &work, &gate, &lock);
    std::thread::scope(|scope| {
        let (tell, told) = mpsc::channel::<(usize, io::Result<R>)>();
        for _ in 0..threads {
            let tell = tell.clone();
            scope.spawn(move || {
                let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("compaction"), engine_allocation::labels::Kind::Seal);
                loop {
                    let at = {
                        let mut held = lock();
                        while !held.failed && held.taken < count && held.taken >= held.written + window {
                            held = gate.1.wait(held).unwrap_or_else(PoisonError::into_inner);
                        }
                        if held.failed || held.taken >= count {
                            return;
                        }
                        held.taken += 1;
                        held.taken - 1
                    };
                    let item = items[at].lock().unwrap_or_else(PoisonError::into_inner).take();
                    let done = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| item.map(work))) {
                        Ok(Some(done)) => done,
                        _ => Err(io::Error::other("a cycle's worker failed")),
                    };
                    if tell.send((at, done)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(tell);
        let mut ready = BTreeMap::new();
        let mut result = Ok(());
        let mut next = 0;
        while next < count && result.is_ok() {
            let Ok((at, done)) = told.recv() else {
                result = Err(io::Error::other("a cycle's worker failed"));
                break;
            };
            ready.insert(at, done);
            while let Some(done) = ready.remove(&next) {
                result = done.and_then(&mut write);
                if result.is_err() {
                    break;
                }
                next += 1;
                lock().written = next;
                gate.1.notify_all();
            }
        }
        if result.is_err() {
            lock().failed = true;
            gate.1.notify_all();
        }
        result
    })
}

struct Laying<'f, 'h> {
    input: &'f RecordingFile,
    from: u64,
    how: &'f Layout<'h>,
    settled: bool,
    image: Image,
    works: Vec<(usize, Work)>,
    copied: HashMap<(Extent, u8), Extent>,
    queued_raw_bytes: u64,
}

impl Laying<'_, '_> {
    fn decoded(&self, bytes: u64) {
        if let Some(spent) = self.how.spent {
            spent.decoded.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    fn work(&mut self, role: Role, work: Work) -> Extent {
        match work {
            Work::Copy(extent) => {
                let key = (extent, role as u8);
                if let Some(&existing) = self.copied.get(&key) {
                    return existing;
                }
                let placed = self.image.slot(role, Some(Item::Copy(extent)));
                self.copied.insert(key, placed);
                return placed;
            }
            Work::Recompress(extent) => {
                let key = (extent, role as u8 | 0x80);
                if let Some(&existing) = self.copied.get(&key) {
                    return existing;
                }
                let placed = self.image.slot(role, None);
                let at = tagged(&placed).expect("a slot just made");
                self.works.push((at, Work::Recompress(extent)));
                self.copied.insert(key, placed);
                return placed;
            }
            other => {
                let extent = self.image.slot(role, None);
                let at = tagged(&extent).expect("a slot just made");
                self.works.push((at, other));
                extent
            }
        }
    }

    fn block(&mut self, role: Role, raw: Vec<u8>) -> Result<Extent, Refused> {
        let role = if role != Role::Tail && raw.len() >= FREEZE_BLOCK { Role::Final } else { role };
        self.raw(role, raw)
    }

    fn copy_or_recompress(&self, role: Role, extent: Extent) -> Work {
        let recompress = self.settled
            && role == Role::Final
            && self.how.codec == Codec::Zstd
            && extent.codec == Codec::Zstd
            && extent.raw >= 256;
        if recompress { Work::Recompress(extent) } else { Work::Copy(extent) }
    }

    fn raw(&mut self, role: Role, raw: Vec<u8>) -> Result<Extent, Refused> {
        let raw_bytes = raw.len() as u64;
        if raw_bytes >= (4 << 20) || self.queued_raw_bytes + raw_bytes > (16 << 20) {
            let item = raw_item(self.how.codec, self.settled, raw, self.how.spent).map_err(Refused::from)?;
            let extent = self.image.slot(role, None);
            let at = tagged(&extent).expect("a slot just made");
            self.image.store_item(at, item).map_err(Refused::from)?;
            return Ok(extent);
        }
        self.queued_raw_bytes += raw_bytes;
        Ok(self.work(role, Work::Raw(raw)))
    }

    fn entry(&mut self, kind: ColumnKind, entry: &mut EpochEntry, role: Role) -> Result<(), Refused> {
        let kept = entry.parts.iter().take_while(|part| part.extent.offset < self.from).count();
        if entry.parts[kept..].iter().any(|part| part.extent.offset < self.from) {
            return Err(Refused::damaged("an epoch", format!("of hour {} names a settled part after a tail part", entry.first)));
        }
        let tail: Vec<EpochPart> = entry.parts.split_off(kept);
        let (Some(first), Some(last)) = (tail.first(), tail.last()) else { return Ok(()) };
        let changes = tail.iter().map(|part| part.changes).sum();
        let (work, slot) = if tail.len() == 1 {
            let work = if first.slot.is_none() {
                self.copy_or_recompress(role, first.extent)
            } else {
                Work::Copy(first.extent)
            };
            (work, first.slot)
        } else {
            (
                Work::Merge {
                    kind,
                    head: kept == 0,
                    first: entry.first,
                    keys: entry.keys,
                    parts: tail.iter().map(|part| (part.extent, part.slot)).collect(),
                },
                None,
            )
        };
        let extent = self.work(role, work);
        entry.parts.push(EpochPart { after: first.after, through: last.through, changes, extent, slot });
        Ok(())
    }

    fn run(&mut self, mut dir: RunDir, finished: bool) -> Result<RunDir, Refused> {
        let from = self.from;
        let forms = &self.input.root().forms;
        let run_rest = if finished { Role::Final } else { Role::Block };
        let mut cross_pack: Vec<(usize, usize, usize, ColumnKind, u32, u64)> = Vec::new();
        let mut key_pack: Vec<(usize, usize, u32, u64, PackRawSource)> = Vec::new();
        let mut log_pack: Vec<(usize, usize, u64, PackRawSource)> = Vec::new();
        for (tidx, table) in dir.tables.iter_mut().enumerate() {
            let recovery = !finished
                && matches!(
                    table.spec.table,
                    crate::ids::TableId::Carry(id)
                        if forms
                            .get(usize::from(id.0))
                            .is_some_and(|decl| matches!(decl.name.as_str(), "recorder.strings" | "recorder.texts"))
                );
            let (closed, open, short, rest) = if recovery {
                (Role::Tail, Role::Tail, Role::Tail, Role::Tail)
            } else if finished {
                (Role::Final, Role::Final, Role::Final, Role::Final)
            } else {
                (Role::Final, Role::Piece, Role::Log, Role::Block)
            };
            let table_truncated = table.spec.shape == Shape::State
                && table
                    .standings
                    .runs()
                    .iter()
                    .any(|(_, s)| matches!(s, crate::standing::Standing::Truncated { .. }));
            if finished && table.spec.shape == Shape::State {
                for c in (0..table.spec.columns.len()).rev() {
                    let field = table.spec.columns[c].field;
                    let drop_col = field == crate::ids::Field::Slot
                        || (field == crate::ids::Field::Read && !table_truncated);
                    if !drop_col {
                        continue;
                    }
                    let held = &table.columns[c];
                    let mut all_above = !held.recent.iter().any(|entry| {
                        entry.parts.iter().any(|part| part.extent.offset < from)
                    });
                    if all_above {
                        for extent in held.years.iter().flatten() {
                            if extent.offset < from {
                                all_above = false;
                                break;
                            }
                            let page = self.input.year_page(extent)?;
                            if page.epochs.iter().any(|entry| {
                                entry.parts.iter().any(|part| part.extent.offset < from)
                            }) {
                                all_above = false;
                                break;
                            }
                        }
                    }
                    if all_above {
                        table.spec.columns.remove(c);
                        table.columns.remove(c);
                        if field == crate::ids::Field::Read {
                            table.spec.truncatable = false;
                        }
                    }
                }
            }
            let kinds: Vec<ColumnKind> = table.spec.columns.iter().map(|column| column.kind).collect();
            match table.spec.shape {
                Shape::State => {
                    let mut pages: Vec<(usize, usize, YearPage)> = Vec::new();
                    for (column, held) in table.columns.iter().enumerate() {
                        for (yidx, year) in held.years.iter().enumerate() {
                            if let Some(extent) = year
                                && extent.offset >= from
                            {
                                pages.push((column, yidx, self.input.year_page(extent)?));
                            }
                        }
                    }

                    let col_tail: Vec<bool> = table
                        .spec
                        .columns
                        .iter()
                        .map(|spec| {
                            recovery
                                || (!finished
                                    && (spec.field == crate::ids::Field::Slot
                                        || (spec.field == crate::ids::Field::Read && !table_truncated)))
                        })
                        .collect();

                    if finished && self.settled {
                        let run_first = dir.start.first;
                        let mut page_lookup: HashMap<(usize, usize), usize> = pages
                            .iter()
                            .enumerate()
                            .map(|(pidx, &(col, yidx, _))| ((col, yidx), pidx))
                            .collect();
                        let mut extra_by_year: Vec<(usize, usize, EpochEntry)> = Vec::new();
                        for pidx in 0..pages.len() {
                            let col = pages[pidx].0;
                            let yidx = pages[pidx].1;
                            if col_tail[col] {
                                continue;
                            }
                            let rule = crate::close::CloseRules::LIVE.of(table.spec.columns[col].class);
                            let kind = kinds[col];
                            let needs_split = pages[pidx].2.epochs.iter().any(|entry| {
                                entry.closed
                                    && entry.changes >= SPLIT_MIN_CHANGES
                                    && !entry.parts.is_empty()
                                    && entry.parts.iter().all(|part| part.extent.offset >= from)
                                    && i64::from(entry.last) - i64::from(entry.first) >= i64::from(rule.floor)
                            });
                            if !needs_split {
                                continue;
                            }
                            let old_epochs = std::mem::take(&mut pages[pidx].2.epochs);
                            let mut kept = Vec::with_capacity(old_epochs.len());
                            for entry in old_epochs {
                                let can_split = entry.closed
                                    && entry.changes >= SPLIT_MIN_CHANGES
                                    && !entry.parts.is_empty()
                                    && entry.parts.iter().all(|part| part.extent.offset >= from)
                                    && i64::from(entry.last) - i64::from(entry.first) >= i64::from(rule.floor)
                                    && {
                                        let y0 = crate::ids::year_of(run_first, entry.first) as usize;
                                        let y1 = crate::ids::year_of(run_first, entry.last) as usize;
                                        (y0..=y1).all(|y| {
                                            table.columns[col]
                                                .years
                                                .get(y)
                                                .and_then(|opt| *opt)
                                                .is_none_or(|ext| ext.offset >= from)
                                        })
                                    };
                                if can_split
                                    && let Some(splits) = split_oversized_epoch(self.input, &entry, kind, rule)?
                                {
                                    for (mut sub, raw_bytes) in splits {
                                        let extent = self.raw(Role::Final, raw_bytes)?;
                                        sub.parts[0].extent = extent;
                                        let sub_y = crate::ids::year_of(run_first, sub.first) as usize;
                                        if sub_y == yidx {
                                            kept.push(sub);
                                        } else {
                                            extra_by_year.push((col, sub_y, sub));
                                        }
                                    }
                                } else {
                                    kept.push(entry);
                                }
                            }
                            pages[pidx].2.epochs = kept;
                        }
                        for (col, held) in table.columns.iter_mut().enumerate() {
                            if col_tail[col] {
                                continue;
                            }
                            let rule = crate::close::CloseRules::LIVE.of(table.spec.columns[col].class);
                            let kind = kinds[col];
                            let needs_split = held.recent.iter().any(|entry| {
                                entry.closed
                                    && entry.changes >= SPLIT_MIN_CHANGES
                                    && !entry.parts.is_empty()
                                    && entry.parts.iter().all(|part| part.extent.offset >= from)
                                    && i64::from(entry.last) - i64::from(entry.first) >= i64::from(rule.floor)
                            });
                            if !needs_split {
                                continue;
                            }
                            let old_recent = std::mem::take(&mut held.recent);
                            let mut kept = Vec::with_capacity(old_recent.len());
                            for entry in old_recent {
                                let can_split = entry.closed
                                    && entry.changes >= SPLIT_MIN_CHANGES
                                    && !entry.parts.is_empty()
                                    && entry.parts.iter().all(|part| part.extent.offset >= from)
                                    && i64::from(entry.last) - i64::from(entry.first) >= i64::from(rule.floor)
                                    && {
                                        let y0 = crate::ids::year_of(run_first, entry.first) as usize;
                                        let y1 = crate::ids::year_of(run_first, entry.last) as usize;
                                        (y0..=y1).all(|y| {
                                            held.years
                                                .get(y)
                                                .and_then(|opt| *opt)
                                                .is_none_or(|ext| ext.offset >= from)
                                        })
                                    };
                                if can_split
                                    && let Some(splits) = split_oversized_epoch(self.input, &entry, kind, rule)?
                                {
                                    for (mut sub, raw_bytes) in splits {
                                        let extent = self.raw(Role::Final, raw_bytes)?;
                                        sub.parts[0].extent = extent;
                                        if held.years.is_empty() {
                                            kept.push(sub);
                                        } else {
                                            let sub_y = crate::ids::year_of(run_first, sub.first) as usize;
                                            extra_by_year.push((col, sub_y, sub));
                                        }
                                    }
                                } else {
                                    kept.push(entry);
                                }
                            }
                            held.recent = kept;
                        }
                        if !extra_by_year.is_empty() {
                            let mut touched_pages: HashSet<usize> = HashSet::new();
                            for (col, sub_y, sub) in extra_by_year {
                                if sub_y >= table.columns[col].years.len() {
                                    table.columns[col].years.resize(sub_y + 1, None);
                                }
                                let pidx = match page_lookup.get(&(col, sub_y)).copied() {
                                    Some(pidx) => pidx,
                                    None => {
                                        let pidx = pages.len();
                                        pages.push((col, sub_y, YearPage::default()));
                                        page_lookup.insert((col, sub_y), pidx);
                                        pidx
                                    }
                                };
                                pages[pidx].2.epochs.push(sub);
                                touched_pages.insert(pidx);
                            }
                            for pidx in touched_pages {
                                pages[pidx].2.epochs.sort_by_key(|e| e.first);
                            }
                        }
                    }

                    #[derive(Clone, Copy)]
                    enum Loc {
                        Page(usize, usize),
                        Recent(usize, usize),
                    }
                    let mut groups: BTreeMap<(Hour, u32), Vec<(u32, usize, Loc, u64, Hour)>> = BTreeMap::new();
                    for (pidx, (col, _, page)) in pages.iter().enumerate() {
                        if col_tail[*col] || kinds[*col] != ColumnKind::Number {
                            continue;
                        }
                        for (eidx, entry) in page.epochs.iter().enumerate() {
                            if !entry.parts.is_empty()
                                && entry.parts.iter().all(|part| part.extent.offset >= from && tagged(&part.extent).is_none())
                                && !(entry.parts.len() == 1 && entry.parts[0].slot.is_some())
                            {
                                let raw_sum: u64 = entry.parts.iter().map(|p| u64::from(p.extent.raw)).sum();
                                if raw_sum <= BUNDLE_MAX_RAW {
                                    let through = entry.parts.last().expect("non-empty").through;
                                    let changes: u32 = entry.parts.iter().map(|p| p.changes).sum();
                                    groups
                                        .entry((entry.first, entry.keys))
                                        .or_default()
                                        .push((changes, *col, Loc::Page(pidx, eidx), raw_sum, through));
                                }
                            }
                        }
                    }
                    for (col, held) in table.columns.iter().enumerate() {
                        if col_tail[col] || kinds[col] != ColumnKind::Number {
                            continue;
                        }
                        for (eidx, entry) in held.recent.iter().enumerate() {
                            let role = if entry.closed { closed } else { open };
                            if role == Role::Final
                                && !entry.parts.is_empty()
                                && entry.parts.iter().all(|part| part.extent.offset >= from && tagged(&part.extent).is_none())
                                && !(entry.parts.len() == 1 && entry.parts[0].slot.is_some())
                            {
                                let raw_sum: u64 = entry.parts.iter().map(|p| u64::from(p.extent.raw)).sum();
                                if raw_sum <= BUNDLE_MAX_RAW {
                                    let through = entry.parts.last().expect("non-empty").through;
                                    let changes: u32 = entry.parts.iter().map(|p| p.changes).sum();
                                    groups
                                        .entry((entry.first, entry.keys))
                                        .or_default()
                                        .push((changes, col, Loc::Recent(col, eidx), raw_sum, through));
                                }
                            }
                        }
                    }

                    let mut bundled_pages = vec![Vec::new(); pages.len()];
                    for (pidx, (_, _, page)) in pages.iter().enumerate() {
                        bundled_pages[pidx].resize(page.epochs.len(), false);
                    }
                    let mut bundled_recent: Vec<Vec<bool>> = table.columns.iter().map(|c| vec![false; c.recent.len()]).collect();

                    for ((first, keys), mut items) in groups {
                        if items.len() < 2 {
                            continue;
                        }
                        items.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                        let mut batches: Vec<Vec<(Loc, Hour)>> = Vec::new();
                        let mut cur_batch: Vec<(Loc, Hour)> = Vec::new();
                        let mut cur_raw = 0u64;
                        for (_, _, loc, raw_sum, through) in items {
                            if !cur_batch.is_empty() && (cur_batch.len() >= crate::bundle::MAX_BUNDLE_COLS || cur_raw + raw_sum > BUNDLE_MAX_RAW) {
                                batches.push(std::mem::take(&mut cur_batch));
                                cur_raw = 0;
                            }
                            cur_batch.push((loc, through));
                            cur_raw += raw_sum;
                        }
                        if !cur_batch.is_empty() {
                            batches.push(cur_batch);
                        }
                        for batch in batches {
                            if batch.len() < 2 {
                                continue;
                            }
                            let mut members = Vec::with_capacity(batch.len());
                            for &(loc, col_through) in &batch {
                                let entry = match loc {
                                    Loc::Page(pidx, eidx) => &pages[pidx].2.epochs[eidx],
                                    Loc::Recent(col, eidx) => &table.columns[col].recent[eidx],
                                };
                                members.push((col_through, entry.parts.iter().map(|p| (p.extent, p.slot)).collect()));
                            }
                            let extent = self.work(Role::Final, Work::Bundle { first, keys, members });
                            for (slot_idx, &(loc, col_through)) in batch.iter().enumerate() {
                                let entry = match loc {
                                    Loc::Page(pidx, eidx) => {
                                        bundled_pages[pidx][eidx] = true;
                                        &mut pages[pidx].2.epochs[eidx]
                                    }
                                    Loc::Recent(col, eidx) => {
                                        bundled_recent[col][eidx] = true;
                                        &mut table.columns[col].recent[eidx]
                                    }
                                };
                                let changes: u32 = entry.parts.iter().map(|p| p.changes).sum();
                                entry.parts = crate::directory::EpochParts::from_one(EpochPart {
                                    after: first,
                                    through: col_through,
                                    changes,
                                    extent,
                                    slot: Some(slot_idx as u16),
                                });
                            }
                        }
                    }

                    let mut pack_items: Vec<(usize, Loc, ColumnKind, u64)> = Vec::new();
                    for (pidx, (col, _, page)) in pages.iter().enumerate() {
                        if col_tail[*col] || closed != Role::Final {
                            continue;
                        }
                        for (eidx, entry) in page.epochs.iter().enumerate() {
                            if !bundled_pages[pidx][eidx]
                                && !entry.parts.is_empty()
                                && entry.parts.iter().all(|part| part.extent.offset >= from && tagged(&part.extent).is_none())
                                && !(entry.parts.len() == 1 && entry.parts[0].slot.is_some())
                            {
                                let raw_sum: u64 = entry.parts.iter().map(|p| u64::from(p.extent.raw)).sum();
                                if raw_sum <= PACK_SAME_TABLE_MAX_RAW {
                                    pack_items.push((*col, Loc::Page(pidx, eidx), kinds[*col], raw_sum));
                                }
                            }
                        }
                    }
                    for (col, held) in table.columns.iter().enumerate() {
                        if col_tail[col] {
                            continue;
                        }
                        for (eidx, entry) in held.recent.iter().enumerate() {
                            let role = if entry.closed { closed } else { open };
                            if !bundled_recent[col][eidx]
                                && role == Role::Final
                                && !entry.parts.is_empty()
                                && entry.parts.iter().all(|part| part.extent.offset >= from && tagged(&part.extent).is_none())
                                && !(entry.parts.len() == 1 && entry.parts[0].slot.is_some())
                            {
                                let raw_sum: u64 = entry.parts.iter().map(|p| u64::from(p.extent.raw)).sum();
                                if raw_sum <= PACK_SAME_TABLE_MAX_RAW {
                                    pack_items.push((col, Loc::Recent(col, eidx), kinds[col], raw_sum));
                                }
                            }
                        }
                    }
                    if pack_items.len() >= 2 {
                        let total_pack_raw: u64 = pack_items.iter().map(|&(_, _, _, r)| r).sum();
                        let any_page = pack_items.iter().any(|&(_, loc, _, _)| matches!(loc, Loc::Page(..)));
                        if total_pack_raw >= PACK_CROSS_TABLE_MAX_ITEM || any_page {
                            pack_items.sort_unstable_by_key(|&(col, _, kind, _)| (kind.tag(), col));
                            let mut batches: Vec<Vec<(Loc, ColumnKind)>> = Vec::new();
                            let mut cur_batch: Vec<(Loc, ColumnKind)> = Vec::new();
                            let mut cur_raw = 0u64;
                            for (_, loc, kind, raw_sum) in pack_items {
                                if !cur_batch.is_empty() && (cur_batch.len() >= crate::bundle::MAX_PACK_SLOTS || cur_raw + raw_sum > PACK_SAME_TABLE_MAX_RAW) {
                                    batches.push(std::mem::take(&mut cur_batch));
                                    cur_raw = 0;
                                }
                                cur_batch.push((loc, kind));
                                cur_raw += raw_sum;
                            }
                            if !cur_batch.is_empty() {
                                batches.push(cur_batch);
                            }
                            for batch in batches {
                                if batch.len() < 2 {
                                    continue;
                                }
                                let mut members = Vec::with_capacity(batch.len());
                                for &(loc, kind) in &batch {
                                    let entry = match loc {
                                        Loc::Page(pidx, eidx) => &pages[pidx].2.epochs[eidx],
                                        Loc::Recent(col, eidx) => &table.columns[col].recent[eidx],
                                    };
                                    members.push(PackMember {
                                        kind,
                                        first: entry.first,
                                        keys: entry.keys,
                                        parts: entry.parts.iter().map(|p| (p.extent, p.slot)).collect(),
                                    });
                                }
                                let extent = self.work(Role::Final, Work::Pack { members });
                                for (slot_idx, &(loc, _)) in batch.iter().enumerate() {
                                    let entry = match loc {
                                        Loc::Page(pidx, eidx) => {
                                            bundled_pages[pidx][eidx] = true;
                                            &mut pages[pidx].2.epochs[eidx]
                                        }
                                        Loc::Recent(col, eidx) => {
                                            bundled_recent[col][eidx] = true;
                                            &mut table.columns[col].recent[eidx]
                                        }
                                    };
                                    let through = entry.parts.last().expect("non-empty").through;
                                    let changes: u32 = entry.parts.iter().map(|p| p.changes).sum();
                                    entry.parts = crate::directory::EpochParts::from_one(EpochPart {
                                        after: entry.first,
                                        through,
                                        changes,
                                        extent,
                                        slot: Some(slot_idx as u16),
                                    });
                                }
                            }
                        }
                    }

                    for (pidx, (col, yidx, mut page)) in pages.into_iter().enumerate() {
                        let kind = kinds[col];
                        let col_role = if col_tail[col] { Role::Tail } else { closed };
                        for (eidx, entry) in page.epochs.iter_mut().enumerate() {
                            if !bundled_pages[pidx][eidx]
                                && !entry.parts.iter().any(|part| tagged(&part.extent).is_some())
                            {
                                self.entry(kind, entry, col_role)?;
                            }
                        }
                        table.columns[col].years[yidx] = Some(self.image.slot(if col_tail[col] { Role::Tail } else { Role::Final }, Some(Item::Page(page))));
                    }
                    for (column, held) in table.columns.iter_mut().enumerate() {
                        let kind = kinds[column];
                        for (eidx, entry) in held.recent.iter_mut().enumerate() {
                            if !bundled_recent[column][eidx]
                                && !entry.parts.iter().any(|part| tagged(&part.extent).is_some())
                            {
                                let role = if col_tail[column] { Role::Tail } else if entry.closed { closed } else { open };
                                if role == Role::Final
                                    && !entry.parts.is_empty()
                                    && entry.parts.iter().all(|part| part.extent.offset >= from)
                                    && !(entry.parts.len() == 1 && entry.parts[0].slot.is_some())
                                {
                                    let raw_sum: u64 = entry.parts.iter().map(|p| u64::from(p.extent.raw)).sum();
                                    if raw_sum <= PACK_CROSS_TABLE_MAX_ITEM {
                                        cross_pack.push((tidx, column, eidx, kind, entry.keys, raw_sum));
                                        continue;
                                    }
                                }
                                self.entry(kind, entry, role)?;
                            }
                        }
                    }
                    let at = table.key_blocks.iter().position(|block| block.extent.offset >= from).unwrap_or(table.key_blocks.len());
                    let tail = table.key_blocks.split_off(at);
                    let chunk_len = super::KEY_CHUNK_LEN as u32;
                    let mut idx = 0usize;
                    while idx < tail.len() {
                        if tail[idx].extent.offset < from {
                            table.key_blocks.push(tail[idx]);
                            idx += 1;
                            continue;
                        }
                        let run_start = idx;
                        while idx < tail.len() && tail[idx].extent.offset >= from {
                            idx += 1;
                        }
                        let has_after = idx < tail.len();
                        let tail_role = if recovery { Role::Tail } else if has_after { Role::Final } else { rest };
                        let mut rest_tail = &tail[run_start..idx];
                        while let Some((first, after)) = rest_tail.split_first() {
                            let aligned_full = first.count == chunk_len && first.first % chunk_len == 0;
                            let sealed_prefix = (!after.is_empty() || has_after) && first.first.saturating_add(first.count) % chunk_len == 0;
                            if aligned_full || sealed_prefix {
                                let role = if recovery { Role::Tail } else { Role::Final };
                                let raw_est = u64::from(first.extent.raw);
                                if finished && role == Role::Final && (first.slot.is_some() || raw_est <= PACK_KEY_MAX_ITEM) {
                                    let bidx = table.key_blocks.len();
                                    table.key_blocks.push(KeyBlockEntry { first: first.first, count: first.count, extent: first.extent, slot: None });
                                    key_pack.push((tidx, bidx, first.count, if first.slot.is_some() { 0 } else { raw_est }, PackRawSource::Extent(first.extent, first.slot)));
                                } else {
                                    let work = match first.slot {
                                        Some(s) => Work::ExtractRaw(first.extent, s),
                                        None => self.copy_or_recompress(role, first.extent),
                                    };
                                    let extent = self.work(role, work);
                                    table.key_blocks.push(KeyBlockEntry { first: first.first, count: first.count, extent, slot: None });
                                }
                                rest_tail = after;
                            } else {
                                break;
                            }
                        }
                        if rest_tail.len() == 1 && rest_tail[0].count <= chunk_len {
                            let first = rest_tail[0];
                            let role = if recovery {
                                Role::Tail
                            } else if has_after || usize::try_from(first.extent.raw).is_ok_and(|raw| raw >= FREEZE_BLOCK) {
                                Role::Final
                            } else {
                                tail_role
                            };
                            let raw_est = u64::from(first.extent.raw);
                            if finished && role == Role::Final && (first.slot.is_some() || raw_est <= PACK_KEY_MAX_ITEM) {
                                let bidx = table.key_blocks.len();
                                table.key_blocks.push(KeyBlockEntry { first: first.first, count: first.count, extent: first.extent, slot: None });
                                key_pack.push((tidx, bidx, first.count, if first.slot.is_some() { 0 } else { raw_est }, PackRawSource::Extent(first.extent, first.slot)));
                            } else {
                                let work = match first.slot {
                                    Some(s) => Work::ExtractRaw(first.extent, s),
                                    None => self.copy_or_recompress(role, first.extent),
                                };
                                let extent = self.work(role, work);
                                table.key_blocks.push(KeyBlockEntry { first: first.first, count: first.count, extent, slot: None });
                            }
                        } else if let Some(first) = rest_tail.first() {
                            let mut base = first.first;
                            let mut keys = Vec::new();
                            let mut raw_buf = Vec::new();
                            for block in rest_tail {
                                self.input.read_part_extent_into(&block.extent, block.slot, &mut raw_buf)?;
                                self.decoded(raw_buf.len() as u64);
                                let (start, held) = decode_keys(&raw_buf)?;
                                if start as usize != base as usize + keys.len() {
                                    return Err(Refused::damaged("a key block", format!("starts at ordinal {start}, not where the one before it ends")));
                                }
                                keys.extend(held);
                                loop {
                                    let take = if base % chunk_len == 0 {
                                        super::KEY_CHUNK_LEN
                                    } else {
                                        (chunk_len - (base % chunk_len)) as usize
                                    };
                                    if keys.len() < take {
                                        break;
                                    }
                                    let raw = encode_keys(base, &keys[..take]);
                                    let role = if recovery { Role::Tail } else { Role::Final };
                                    if finished && role == Role::Final && (raw.len() as u64) <= PACK_KEY_MAX_ITEM {
                                        let bidx = table.key_blocks.len();
                                        let rlen = raw.len() as u64;
                                        table.key_blocks.push(KeyBlockEntry { first: base, count: take as u32, extent: Extent { offset: 0, stored: 0, raw: 0, codec: Codec::Packed, check: 0 }, slot: None });
                                        key_pack.push((tidx, bidx, take as u32, rlen, PackRawSource::Raw(raw)));
                                    } else {
                                        let extent = self.block(role, raw)?;
                                        table.key_blocks.push(KeyBlockEntry { first: base, count: take as u32, extent, slot: None });
                                    }
                                    keys.drain(..take);
                                    base = base.saturating_add(take as u32);
                                }
                            }
                            if !keys.is_empty() {
                                let count = keys.len() as u32;
                                let raw = encode_keys(base, &keys);
                                if finished && tail_role == Role::Final && (raw.len() as u64) <= PACK_KEY_MAX_ITEM {
                                    let bidx = table.key_blocks.len();
                                    let rlen = raw.len() as u64;
                                    table.key_blocks.push(KeyBlockEntry { first: base, count, extent: Extent { offset: 0, stored: 0, raw: 0, codec: Codec::Packed, check: 0 }, slot: None });
                                    key_pack.push((tidx, bidx, count, rlen, PackRawSource::Raw(raw)));
                                } else {
                                    let extent = self.block(tail_role, raw)?;
                                    table.key_blocks.push(KeyBlockEntry { first: base, count, extent, slot: None });
                                }
                            }
                        }
                    }
                }
                Shape::Log => {
                    let at = table.log_blocks.iter().position(|block| block.extent.offset >= from).unwrap_or(table.log_blocks.len());
                    let tail = table.log_blocks.split_off(at);
                    let mut rest_tail = tail.as_slice();
                    while let Some((first, after)) = rest_tail.split_first() {
                        if first.rows == LOG_BLOCK_ROWS as u32 {
                            let raw_est = u64::from(first.extent.raw);
                            if finished && closed == Role::Final && (first.slot.is_some() || raw_est <= PACK_LOG_MAX_ITEM) {
                                let bidx = table.log_blocks.len();
                                table.log_blocks.push(LogBlockEntry { slot: None, ..*first });
                                log_pack.push((tidx, bidx, if first.slot.is_some() { 0 } else { raw_est }, PackRawSource::Extent(first.extent, first.slot)));
                            } else {
                                let work = match first.slot {
                                    Some(s) => Work::ExtractRaw(first.extent, s),
                                    None => self.copy_or_recompress(closed, first.extent),
                                };
                                let extent = self.work(closed, work);
                                table.log_blocks.push(LogBlockEntry { extent, slot: None, ..*first });
                            }
                            rest_tail = after;
                        } else {
                            break;
                        }
                    }
                    if rest_tail.len() == 1 && rest_tail[0].rows <= LOG_BLOCK_ROWS as u32 {
                        let first = rest_tail[0];
                        let role = if first.rows >= LOG_BLOCK_ROWS as u32 { closed } else { short };
                        let raw_est = u64::from(first.extent.raw);
                        if finished && role == Role::Final && (first.slot.is_some() || raw_est <= PACK_LOG_MAX_ITEM) {
                            let bidx = table.log_blocks.len();
                            table.log_blocks.push(LogBlockEntry { slot: None, ..first });
                            log_pack.push((tidx, bidx, if first.slot.is_some() { 0 } else { raw_est }, PackRawSource::Extent(first.extent, first.slot)));
                        } else {
                            let work = match first.slot {
                                Some(s) => Work::ExtractRaw(first.extent, s),
                                None => self.copy_or_recompress(role, first.extent),
                            };
                            let extent = self.work(role, work);
                            table.log_blocks.push(LogBlockEntry { extent, slot: None, ..first });
                        }
                    } else if let Some(first) = rest_tail.first() {
                        let mut block = LogBlockWriter::new(first.first_row, kinds.clone());
                        for entry in rest_tail {
                            let rows = self.input.log_rows(entry)?;
                            for row in 0..rows.rows() {
                                let cells: Vec<Cell<'_>> = (0..kinds.len()).map(|field| rows.cell(row, field)).collect();
                                block.push(rows.born[row], rows.keys[row], &cells);
                                if block.rows() >= LOG_BLOCK_ROWS {
                                    let full = std::mem::replace(&mut block, LogBlockWriter::new(rows.first_row + row as u64 + 1, kinds.clone()));
                                    self.log_block(&mut table.log_blocks, full, closed, finished.then_some((tidx, &mut log_pack)))?;
                                }
                            }
                            self.decoded(u64::from(entry.extent.raw));
                        }
                        if block.rows() > 0 {
                            self.log_block(&mut table.log_blocks, block, short, finished.then_some((tidx, &mut log_pack)))?;
                        }
                    }
                    let at = table.amendments.iter().position(|block| block.extent.offset >= from).unwrap_or(table.amendments.len());
                    let tail = table.amendments.split_off(at);
                    if tail.len() == 1 {
                        let entry = tail[0];
                        let role = if recovery {
                            Role::Tail
                        } else if usize::try_from(entry.extent.raw).is_ok_and(|raw| raw >= FREEZE_BLOCK) {
                            Role::Final
                        } else {
                            rest
                        };
                        let extent = self.work(role, self.copy_or_recompress(role, entry.extent));
                        table.amendments.push(AmendEntry { extent, ..entry });
                    } else if !tail.is_empty() {
                        let mut amend = AmendWriter::default();
                        for entry in &tail {
                            let held = self.input.amendments(entry, &kinds)?;
                            for at in 0..held.len() {
                                amend.push(held.hours[at], held.rows[at], held.fields[at], held.cell(at));
                            }
                        }
                        amend.settle();
                        if let Some((first, last, low, high)) = amend.span() {
                            let count = amend.len() as u32;
                            let raw = amend.encode(&kinds);
                            let extent = self.block(rest, raw)?;
                            table.amendments.push(AmendEntry { first, last, low, high, count, extent });
                        }
                    }
                }
            }
        }
        let at = dir.lexicon.iter().position(|extent| extent.offset >= from).unwrap_or(dir.lexicon.len());
        let tail = dir.lexicon.split_off(at);
        if tail.len() == 1 {
            let entry = tail[0];
            let role = if usize::try_from(entry.raw).is_ok_and(|raw| raw >= FREEZE_BLOCK) { Role::Final } else { run_rest };
            let extent = self.work(role, self.copy_or_recompress(role, entry));
            dir.lexicon.push(extent);
        } else if !tail.is_empty() {
            let mut first = None;
            let mut texts: Vec<Vec<u8>> = Vec::new();
            for extent in &tail {
                let raw = self.input.section(extent)?;
                let mut bytes = open_section(SectionKind::Lexicon, &raw)?;
                let start = bytes.count()?;
                if first.is_some_and(|first: usize| first + texts.len() != start) {
                    return Err(Refused::damaged("a lexicon block", format!("starts at string {start}, not where the one before it ends")));
                }
                first.get_or_insert(start);
                for _ in 0..bytes.count()? {
                    texts.push(bytes.blob()?.to_vec());
                }
                bytes.finish("a lexicon block")?;
            }
            let mut out = Out::new();
            out.varint(first.unwrap_or(0) as u64);
            out.varint(texts.len() as u64);
            for text in &texts {
                out.blob(text);
            }
            let extent = self.block(run_rest, section(SectionKind::Lexicon, &out.bytes))?;
            dir.lexicon.push(extent);
        }
        if !cross_pack.is_empty() {
            cross_pack.sort_unstable_by_key(|&(tidx, col, _, kind, keys, _)| (kind.tag(), keys, tidx, col));
            let mut batches: Vec<Vec<(usize, usize, usize, ColumnKind)>> = Vec::new();
            let mut cur_batch: Vec<(usize, usize, usize, ColumnKind)> = Vec::new();
            let mut cur_raw = 0u64;
            for (tidx, col, eidx, kind, _, raw_sum) in cross_pack {
                if !cur_batch.is_empty() && (cur_batch.len() >= crate::bundle::MAX_PACK_SLOTS || cur_raw + raw_sum > PACK_CROSS_TABLE_MAX_RAW) {
                    batches.push(std::mem::take(&mut cur_batch));
                    cur_raw = 0;
                }
                cur_batch.push((tidx, col, eidx, kind));
                cur_raw += raw_sum;
            }
            if !cur_batch.is_empty() {
                batches.push(cur_batch);
            }
            for batch in batches {
                if batch.len() < 2 {
                    let (tidx, col, eidx, kind) = batch[0];
                    self.entry(kind, &mut dir.tables[tidx].columns[col].recent[eidx], Role::Final)?;
                    continue;
                }
                let mut members = Vec::with_capacity(batch.len());
                for &(tidx, col, eidx, kind) in &batch {
                    let entry = &dir.tables[tidx].columns[col].recent[eidx];
                    members.push(PackMember {
                        kind,
                        first: entry.first,
                        keys: entry.keys,
                        parts: entry.parts.iter().map(|p| (p.extent, p.slot)).collect(),
                    });
                }
                let extent = self.work(Role::Final, Work::Pack { members });
                for (slot_idx, &(tidx, col, eidx, _)) in batch.iter().enumerate() {
                    let entry = &mut dir.tables[tidx].columns[col].recent[eidx];
                    let through = entry.parts.last().expect("non-empty").through;
                    let changes: u32 = entry.parts.iter().map(|p| p.changes).sum();
                    entry.parts = crate::directory::EpochParts::from_one(EpochPart {
                        after: entry.first,
                        through,
                        changes,
                        extent,
                        slot: Some(slot_idx as u16),
                    });
                }
            }
        }
        if !key_pack.is_empty() {
            key_pack.sort_unstable_by_key(|&(tidx, bidx, count, _, _)| (count, tidx, bidx));
            let mut batches: Vec<Vec<(usize, usize, PackRawSource)>> = Vec::new();
            let mut cur_batch: Vec<(usize, usize, PackRawSource)> = Vec::new();
            let mut cur_raw = 0u64;
            for (tidx, bidx, _, raw_est, src) in key_pack {
                if !cur_batch.is_empty() && (cur_batch.len() >= crate::bundle::MAX_PACK_SLOTS || cur_raw + raw_est > PACK_KEY_MAX_RAW) {
                    batches.push(std::mem::take(&mut cur_batch));
                    cur_raw = 0;
                }
                cur_batch.push((tidx, bidx, src));
                cur_raw += raw_est;
            }
            if !cur_batch.is_empty() {
                batches.push(cur_batch);
            }
            for mut batch in batches {
                if batch.len() < 2 {
                    let (tidx, bidx, src) = batch.pop().expect("single");
                    let extent = match src {
                        PackRawSource::Raw(raw) => self.block(Role::Final, raw)?,
                        PackRawSource::Extent(ext, Some(s)) => self.work(Role::Final, Work::ExtractRaw(ext, s)),
                        PackRawSource::Extent(ext, None) => self.work(Role::Final, self.copy_or_recompress(Role::Final, ext)),
                    };
                    dir.tables[tidx].key_blocks[bidx].extent = extent;
                    dir.tables[tidx].key_blocks[bidx].slot = None;
                    continue;
                }
                let mut targets = Vec::with_capacity(batch.len());
                let mut items = Vec::with_capacity(batch.len());
                for (tidx, bidx, src) in batch {
                    targets.push((tidx, bidx));
                    items.push(src);
                }
                let extent = self.work(Role::Final, Work::PackRaw { items });
                for (slot_idx, (tidx, bidx)) in targets.into_iter().enumerate() {
                    dir.tables[tidx].key_blocks[bidx].extent = extent;
                    dir.tables[tidx].key_blocks[bidx].slot = Some(slot_idx as u16);
                }
            }
        }
        if !log_pack.is_empty() {
            log_pack.sort_unstable_by_key(|&(tidx, bidx, _, _)| (tidx, bidx));
            let mut batches: Vec<Vec<(usize, usize, PackRawSource)>> = Vec::new();
            let mut cur_batch: Vec<(usize, usize, PackRawSource)> = Vec::new();
            let mut cur_raw = 0u64;
            for (tidx, bidx, raw_est, src) in log_pack {
                if !cur_batch.is_empty() && (cur_batch.len() >= crate::bundle::MAX_PACK_SLOTS || cur_raw + raw_est > PACK_LOG_MAX_RAW) {
                    batches.push(std::mem::take(&mut cur_batch));
                    cur_raw = 0;
                }
                cur_batch.push((tidx, bidx, src));
                cur_raw += raw_est;
            }
            if !cur_batch.is_empty() {
                batches.push(cur_batch);
            }
            for mut batch in batches {
                if batch.len() < 2 {
                    let (tidx, bidx, src) = batch.pop().expect("single");
                    let extent = match src {
                        PackRawSource::Raw(raw) => self.raw(Role::Final, raw)?,
                        PackRawSource::Extent(ext, Some(s)) => self.work(Role::Final, Work::ExtractRaw(ext, s)),
                        PackRawSource::Extent(ext, None) => self.work(Role::Final, self.copy_or_recompress(Role::Final, ext)),
                    };
                    dir.tables[tidx].log_blocks[bidx].extent = extent;
                    dir.tables[tidx].log_blocks[bidx].slot = None;
                    continue;
                }
                let mut targets = Vec::with_capacity(batch.len());
                let mut items = Vec::with_capacity(batch.len());
                for (tidx, bidx, src) in batch {
                    targets.push((tidx, bidx));
                    items.push(src);
                }
                let extent = self.work(Role::Final, Work::PackRaw { items });
                for (slot_idx, (tidx, bidx)) in targets.into_iter().enumerate() {
                    dir.tables[tidx].log_blocks[bidx].extent = extent;
                    dir.tables[tidx].log_blocks[bidx].slot = Some(slot_idx as u16);
                }
            }
        }
        Ok(dir)
    }


    fn log_block(
        &mut self,
        blocks: &mut Vec<LogBlockEntry>,
        block: LogBlockWriter,
        role: Role,
        pack: Option<(usize, &mut Vec<(usize, usize, u64, PackRawSource)>)>,
    ) -> Result<(), Refused> {
        let (Some(first), Some(last)) = (block.first_hour(), block.last_hour()) else { return Ok(()) };
        let (first_row, rows) = (block.first_row(), block.rows() as u32);
        let raw = block.encode();
        if role == Role::Final
            && (raw.len() as u64) <= PACK_LOG_MAX_ITEM
            && let Some((tidx, log_pack)) = pack
        {
            let bidx = blocks.len();
            let rlen = raw.len() as u64;
            blocks.push(LogBlockEntry { first_row, rows, first, last, extent: Extent { offset: 0, stored: 0, raw: 0, codec: Codec::Packed, check: 0 }, slot: None });
            log_pack.push((tidx, bidx, rlen, PackRawSource::Raw(raw)));
            return Ok(());
        }
        let extent = self.raw(role, raw)?;
        blocks.push(LogBlockEntry { first_row, rows, first, last, extent, slot: None });
        Ok(())
    }
}


pub fn layout_background(input: &RecordingFile, from: u64, how: &Layout<'_>, spare: impl Fn() -> bool) -> io::Result<Image> {
    let mut image = layout(input, from, how)?;
    if how.codec != Codec::Zstd || !spare() {
        return Ok(image);
    }
    let Some(mut compressor) = crate::codec::background_settled_compressor() else { return Ok(image) };
    let mut raw = Vec::new();
    for at in 0..image.items.len() {
        if image.roles[at] != Role::Final {
            continue;
        }
        let (size, previous) = match &image.items[at] {
            Some(Item::Data { raw, stored, codec: Codec::Zstd }) => (*raw, stored.len()),
            Some(Item::Copy(extent)) if extent.codec == Codec::Zstd => (extent.raw, extent.stored as usize),
            _ => continue,
        };
        if !(256..=1 << crate::codec::SETTLED_WINDOW_LOG).contains(&size) || previous >= size as usize {
            continue;
        }
        if !spare() {
            break;
        }
        match &image.items[at] {
            Some(Item::Data { stored, .. }) => Codec::Zstd.decompress_into(stored, size as usize, &mut raw)?,
            Some(Item::Copy(extent)) => extent.read_into(&**input.reader(), input.revision().length, &mut raw)?,
            _ => continue,
        }
        if let Some(spent) = how.spent {
            spent.decoded.fetch_add(u64::from(size), Ordering::Relaxed);
            spent.encoded.fetch_add(u64::from(size), Ordering::Relaxed);
        }
        let mut stored = Vec::with_capacity(previous);
        if compressor.compress_append(&raw, &mut stored).is_err() || stored.len() >= previous {
            continue;
        }
        if matches!(image.items[at], Some(Item::Data { .. })) {
            image.ram_bytes -= previous as u64;
        }
        image.store_item(at, Item::Data { raw: size, stored, codec: Codec::Zstd })?;
    }
    if let Some(spent) = how.spent {
        spent.held.fetch_max(image.bytes(), Ordering::Relaxed);
    }
    Ok(image)
}

pub fn layout(input: &RecordingFile, from: u64, how: &Layout<'_>) -> io::Result<Image> {
    layout_with(input, from, how, false)
}

pub fn layout_settled(input: &RecordingFile, from: u64, how: &Layout<'_>) -> io::Result<Image> {
    layout_with(input, from, how, true)
}

fn layout_with(input: &RecordingFile, from: u64, how: &Layout<'_>, settled: bool) -> io::Result<Image> {
    let from = from.max(HEADER_BYTES as u64);
    let root = input.root();
    let hours = input.runs().iter().map(|run| (i64::from(run.through) - i64::from(run.first) + 1).max(0) as u64).sum();
    let image = Image {
        snapshot: input.revision(),
        from,
        hours,
        items: Vec::new(),
        roles: Vec::new(),
        open: Vec::new(),
        finished: Vec::new(),
        facts: Vec::new(),
        named: Vec::new(),
        chains: Vec::new(),
        chunks: HashMap::new(),
        staging: None,
        ram_bytes: 0,
    };
    let mut laying = Laying { input, from, how, settled, image, works: Vec::new(), copied: HashMap::new(), queued_raw_bytes: 0 };
    let open: HashSet<RunId> = root.open.iter().map(|run| run.run).collect();
    for run in input.runs() {
        let finished = !open.contains(&run.run);
        if finished && run.directory.is_none_or(|extent| extent.offset < from) {
            continue;
        }
        let dir = laying.run(input.run_dir(run.run)?, finished)?;
        if finished {
            let extent = laying.image.slot(Role::Final, Some(Item::Directory(Box::new(dir))));
            laying.image.finished.push((run.run, extent));
        } else {
            laying.image.open.push(dir);
        }
    }
    for fact in &root.facts {
        if fact.extent.offset >= from {
            let extent = laying.work(Role::Final, Work::Copy(fact.extent));
            laying.image.facts.push((fact.name.clone(), extent));
        }
    }
    for (name, extent) in &root.named {
        if extent.offset < from || name == SETTLED || name == PENDING {
            continue;
        }
        if how.chains.contains(&name.as_str()) {
            let mut chunks = Vec::new();
            let mut next = Some(*extent);
            let mut link = None;
            while let Some(at) = next.filter(|at| at.offset >= from) {
                let raw = input.section(&at)?;
                let body = open_section(SectionKind::Named, &raw)?.raw(raw.len() - 1)?;
                let (previous, chunk) = chain_link(body)?;
                chunks.push((at, chunk.to_vec()));
                link = previous;
                next = previous;
            }
            let mut previous = link;
            for (old, chunk) in chunks.into_iter().rev() {
                let extent = laying.image.slot(Role::Final, Some(Item::Chunk { previous, chunk }));
                laying.image.chunks.insert(old.offset, extent);
                previous = Some(extent);
            }
            if let Some(newest) = previous {
                laying.image.chains.push((name.clone(), newest));
            }
        } else {
            let extent = laying.work(Role::Tail, Work::Copy(*extent));
            laying.image.named.push((name.clone(), extent));
        }
    }
    let Laying { image: mut held, works, .. } = laying;
    let (codec, spent) = (how.codec, how.spent);
    let (slots, works): (Vec<usize>, Vec<Work>) = works.into_iter().unzip();
    let mut slots = slots.into_iter();
    pipeline(
        how.threads.max(1),
        works,
        |work| {
            if !(how.pace)() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, STOPPED));
            }
            if let Some(spent) = spent {
                spent.pieces.fetch_add(1, Ordering::Relaxed);
            }
            prepared(input, codec, settled, work, spent)
        },
        |item| {
            let at = slots.next().ok_or_else(|| io::Error::other("a cycle laid more pieces than it took"))?;
            held.store_item(at, item)?;
            Ok(())
        },
    )?;
    freeze(&mut held, how.budget);
    if let Some(spent) = how.spent {
        spent.held.fetch_max(held.bytes(), Ordering::Relaxed);
    }
    Ok(held)
}

fn freeze(image: &mut Image, budget: u64) {
    let size = |item: &Option<Item>| match item {
        Some(Item::Data { stored, .. }) => stored.len() as u64,
        Some(Item::Staged { stored, .. }) => u64::from(*stored),
        Some(Item::Copy(extent)) => u64::from(extent.stored),
        _ => 0,
    };
    let mut tail: Vec<(u64, usize)> = (0..image.items.len()).filter(|&at| matches!(image.roles[at], Role::Piece | Role::Block)).map(|at| (size(&image.items[at]), at)).collect();
    let mut held: u64 = tail.iter().map(|(bytes, _)| bytes).sum();
    if held <= budget {
        return;
    }
    tail.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (bytes, at) in tail {
        if held <= budget / 2 {
            break;
        }
        image.roles[at] = Role::Final;
        held -= bytes;
    }
}

fn resolve(extent: Extent, positions: &[Option<Extent>]) -> io::Result<Extent> {
    match tagged(&extent) {
        Some(at) => positions.get(at).copied().flatten().ok_or_else(|| io::Error::other("a cycle names a piece it did not place")),
        None => Ok(extent),
    }
}

fn resolved_dir(dir: &RunDir, positions: &[Option<Extent>]) -> io::Result<RunDir> {
    let mut dir = dir.clone();
    let mut failed = None;
    each_extent(&mut dir, |extent| match resolve(*extent, positions) {
        Ok(held) => *extent = held,
        Err(error) => failed = Some(error),
    });
    failed.map_or(Ok(dir), Err)
}

fn spliced<T: Clone>(image: &[T], own: &[T], dead: u64, extent: impl Fn(&T) -> Extent, positions: &[Option<Extent>], set: impl Fn(&mut T, Extent)) -> io::Result<Vec<T>> {
    let mut out = Vec::with_capacity(image.len() + own.len());
    for held in image {
        let mut held = held.clone();
        let place = resolve(extent(&held), positions)?;
        set(&mut held, place);
        out.push(held);
    }
    out.extend(own.iter().filter(|held| extent(held).offset >= dead).cloned());
    Ok(out)
}

fn relink(entry: &mut EpochEntry, laid: &[EpochEntry], from: u64, dead: u64, positions: &[Option<Extent>]) -> io::Result<bool> {
    let inside = |part: &EpochPart| part.extent.offset >= from && part.extent.offset < dead;
    if !entry.parts.iter().any(inside) {
        return Ok(false);
    }
    let laid = laid.binary_search_by_key(&entry.first, |laid| laid.first).map(|at| &laid[at]).map_err(|_| io::Error::other("a cycle lost an epoch it laid out"))?;
    let mut parts = Vec::with_capacity(laid.parts.len() + entry.parts.len());
    for part in &laid.parts {
        parts.push(EpochPart { extent: resolve(part.extent, positions)?, ..*part });
    }
    parts.extend(entry.parts.iter().filter(|part| part.extent.offset >= dead).copied());
    if parts.iter().any(inside) {
        return Err(io::Error::other("a cycle left an epoch's part in the part it gives up"));
    }
    entry.parts = crate::directory::EpochParts::from_vec(parts);
    Ok(true)
}

fn splice<S: Sink>(sink: &mut S, codec: Codec, own: &mut RunDir, image: &RunDir, from: u64, dead: u64, positions: &[Option<Extent>]) -> io::Result<()> {
    for table in &mut own.tables {
        let Some(held) = image.tables.iter().find(|held| held.spec.table == table.spec.table) else {
            continue;
        };
        for (cidx, column) in table.columns.iter_mut().enumerate() {
            let field = table.spec.columns[cidx].field;
            let Some(hidx) = held.spec.column(field) else {
                continue;
            };
            let laid = &held.columns[hidx];
            for (year, slot) in column.years.iter_mut().enumerate() {
                let Some(extent) = *slot else { continue };
                if extent.offset >= dead {
                    let mut page = YearPage::decode(&extent.read_from(&SinkRead(&*sink), sink.len())?)?;
                    let mut moved = false;
                    for entry in &mut page.epochs {
                        moved |= relink(entry, &laid.recent, from, dead, positions)?;
                    }
                    if moved {
                        *slot = Some(put(sink, codec, page.encode())?);
                    }
                } else if extent.offset >= from {
                    *slot = match laid.years.get(year).copied().flatten() {
                        Some(placed) => Some(resolve(placed, positions)?),
                        None => return Err(io::Error::other("a cycle lost a year page")),
                    };
                }
            }
            for entry in &mut column.recent {
                relink(entry, &laid.recent, from, dead, positions)?;
            }
        }
        table.key_blocks = spliced(&held.key_blocks, &table.key_blocks, dead, |block| block.extent, positions, |block, extent| block.extent = extent)?;
        table.log_blocks = spliced(&held.log_blocks, &table.log_blocks, dead, |block| block.extent, positions, |block, extent| block.extent = extent)?;
        table.amendments = spliced(&held.amendments, &table.amendments, dead, |block| block.extent, positions, |block, extent| block.extent = extent)?;
    }
    own.lexicon = spliced(&image.lexicon, &own.lexicon, dead, |extent| *extent, positions, |held, extent| *held = extent)?;
    Ok(())
}

fn named_body<S: Sink>(sink: &S, extent: &Extent) -> io::Result<Vec<u8>> {
    let raw = extent.read_from(&SinkRead(sink), sink.len())?;
    Ok(open_section(SectionKind::Named, &raw)?.raw(raw.len() - 1)?.to_vec())
}

fn identical_data(reader: &dyn ReadAt, left: Extent, right: Extent, buffer: &mut Vec<u8>) -> io::Result<bool> {
    if left.stored != right.stored || left.raw != right.raw || left.codec != right.codec {
        return Ok(false);
    }
    let mut offset = 0;
    while offset < u64::from(left.stored) {
        let len = (left.stored as usize - offset as usize).min(COPY_BYTES / 2);
        buffer.resize(len * 2, 0);
        let (a, b) = buffer.split_at_mut(len);
        reader.read_at(left.offset + offset, a)?;
        reader.read_at(right.offset + offset, b)?;
        if a != b {
            return Ok(false);
        }
        offset += len as u64;
    }
    Ok(true)
}

fn encoded(codec: Codec, raw: Vec<u8>) -> io::Result<(Vec<u8>, u32, Codec)> {
    let length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
    let (codec, stored) = codec.compress(raw);
    Ok((stored, length, codec))
}

fn encoded_settled(codec: Codec, raw: Vec<u8>) -> io::Result<(Vec<u8>, u32, Codec)> {
    let length = u32::try_from(raw.len()).map_err(|_| io::Error::other("a recording section of 4 GiB or more"))?;
    let (codec, stored) = codec.compress_settled(raw);
    Ok((stored, length, codec))
}

impl<S: Sink> FileWriter<S> {
    pub fn settled(&self) -> io::Result<Settled> {
        match self.named_extent(SETTLED) {
            Some(extent) => Ok(Settled::decode(&named_body(&self.sink, &extent)?)?),
            None => Ok(Settled::default()),
        }
    }

    pub fn pending(&self) -> io::Result<Option<Pending>> {
        match self.named_extent(PENDING) {
            Some(extent) => Ok(Some(Pending::decode(&named_body(&self.sink, &extent)?)?)),
            None => Ok(None),
        }
    }

    pub fn lay(&mut self, pending: Pending) -> io::Result<()> {
        self.named(PENDING, &pending.encode())
    }

    pub fn unlay(&mut self) {
        self.named.retain(|(name, _)| name != PENDING);
    }

    pub fn unlay_unpublished(&mut self, published: u64) -> io::Result<()> {
        self.unlay();
        if self.sink.len() > published {
            self.sink.set_len(published)?;
        }
        Ok(())
    }

    pub fn hours(&self) -> u64 {
        let span = |first: Hour, through: Hour| (i64::from(through) - i64::from(first) + 1).max(0) as u64;
        self.finished.iter().map(|run| span(run.first, run.through)).sum::<u64>() + self.runs.iter().map(|run| span(run.dir.start.first, run.through())).sum::<u64>()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn at_rest(&self) -> bool {
        !self.finished_dirty && self.runs.iter().all(|run| run.page.tables.is_empty() && run.page.lexicon.is_none())
    }

    fn open_refs(&self) -> Vec<RunRef> {
        self.runs.iter().map(|run| RunRef { run: run.run(), first: run.dir.start.first, through: run.through(), directory: run.directory, page: run.last_page }).collect()
    }

    pub fn install(&mut self, mut image: Image) -> io::Result<Option<Revision>> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("compaction"), engine_allocation::labels::Kind::Seal);
        let (from, dead) = (image.from, image.snapshot.length);
        if !self.at_rest() || self.sink.len() < dead || self.revision < image.snapshot.number {
            return Ok(None);
        }
        for laid in &image.open {
            if self.runs.iter().any(|run| run.run() == laid.run) {
                continue;
            }
            let Some(ended) = self.finished.iter().find(|held| held.run == laid.run) else { return Ok(None) };
            if ended.directory.is_none_or(|directory| directory.offset < dead) {
                return Ok(None);
            }
            if ended.through == laid.through && self.pending()?.is_none_or(|pending| pending.length != dead) {
                return Ok(None);
            }
        }
        if image.finished.iter().any(|(run, _)| self.finished.iter().all(|held| held.run != *run)) {
            return Ok(None);
        }
        let codec = self.codec;
        let mut positions: Vec<Option<Extent>> = vec![None; image.items.len()];
        let order = image.order();
        let image_at = self.sink.len();
        let finals = order.iter().take_while(|&&at| image.roles[at] == Role::Final).count();
        let pieces = order.iter().take_while(|&&at| matches!(image.roles[at], Role::Final | Role::Piece | Role::Block | Role::Log)).count();
        let (mut finals_at, mut pieces_at) = (image_at, image_at);
        let mut copy_buf = Vec::new();
        for (index, &at) in order.iter().enumerate() {
            if index == finals {
                finals_at = self.sink.len();
            }
            if index == pieces {
                pieces_at = self.sink.len();
            }
            let extent = match image.items[at].take() {
                Some(Item::Data { stored, raw, codec }) => {
                    let offset = self.sink.len();
                    self.sink.append(&stored)?;
                    Extent { offset, stored: stored.len() as u32, raw, codec, check: check(&stored) }
                }
                Some(Item::Staged { offset: src_offset, stored, raw, codec, check: checksum }) => {
                    let offset = self.sink.len();
                    let staging = image.staging.as_ref().ok_or_else(|| io::Error::other("a cycle holds staged data without a staging file"))?;
                    let mut done = 0usize;
                    let total = stored as usize;
                    while done < total {
                        let chunk = (total - done).min(COPY_BYTES);
                        copy_buf.resize(chunk, 0);
                        staging.read_at(src_offset + done as u64, &mut copy_buf)?;
                        self.sink.append(&copy_buf)?;
                        done += chunk;
                    }
                    Extent { offset, stored, raw, codec, check: checksum }
                }
                Some(Item::Copy(src)) => {
                    let offset = self.sink.len();
                    copy_buf.resize(src.stored as usize, 0);
                    src.read_stored(&SinkRead(&self.sink), dead, &mut copy_buf)?;
                    self.sink.append(&copy_buf)?;
                    if copy_buf.capacity() > COPY_BYTES {
                        copy_buf = Vec::new();
                    }
                    Extent { offset, ..src }
                }
                Some(Item::Page(mut page)) => {
                    let mut failed = None;
                    page_extents(&mut page, |extent| match resolve(*extent, &positions) {
                        Ok(held) => *extent = held,
                        Err(error) => failed = Some(error),
                    });
                    if let Some(error) = failed {
                        return Err(error);
                    }
                    put(&mut self.sink, codec, page.encode())?
                }
                Some(Item::Directory(dir)) => {
                    let dir = resolved_dir(&dir, &positions)?;
                    put(&mut self.sink, codec, dir.encode())?
                }
                Some(Item::Chunk { previous, chunk }) => {
                    let previous = previous.map(|held| resolve(held, &positions)).transpose()?;
                    put(&mut self.sink, codec, section(SectionKind::Named, &chained_body(previous, &chunk)))?
                }
                None => return Err(io::Error::other("a cycle holds a piece it never laid")),
            };
            positions[at] = Some(extent);
        }
        if finals == order.len() {
            finals_at = self.sink.len();
        }
        if pieces == order.len() {
            pieces_at = self.sink.len();
        }
        for (name, newest) in &image.chains {
            let Some(own) = self.named_extent(name) else { continue };
            let placed = resolve(*newest, &positions)?;
            if own.offset < dead {
                self.set_named(name, placed);
                continue;
            }
            let mut later = Vec::new();
            let mut next = Some(own);
            let mut link = None;
            while let Some(at) = next.filter(|at| at.offset >= dead) {
                let body = named_body(&self.sink, &at)?;
                let (previous, chunk) = chain_link(&body)?;
                later.push(chunk.to_vec());
                link = previous;
                next = previous;
            }
            let mut previous = match link {
                Some(old) if old.offset >= from => Some(resolve(*image.chunks.get(&old.offset).ok_or_else(|| io::Error::other("a chain links to a section its cycle did not move"))?, &positions)?),
                other => other,
            };
            for chunk in later.into_iter().rev() {
                let extent = put(&mut self.sink, codec, section(SectionKind::Named, &chained_body(previous, &chunk)))?;
                previous = Some(extent);
            }
            if let Some(newest) = previous {
                self.set_named(name, newest);
            }
        }
        for laid in &image.open {
            if let Some(run) = self.runs.iter_mut().find(|run| run.run() == laid.run) {
                splice(&mut self.sink, codec, &mut run.dir, laid, from, dead, &positions)?;
                continue;
            }
            let held = self.finished.iter().position(|held| held.run == laid.run).expect("checked above");
            let directory = self.finished[held].directory.expect("checked above");
            let mut dir = RunDir::decode(&directory.read_from(&SinkRead(&self.sink), self.sink.len())?)?;
            splice(&mut self.sink, codec, &mut dir, laid, from, dead, &positions)?;
            let mut inside = false;
            each_extent(&mut dir, |extent| inside |= extent.offset >= from && extent.offset < dead);
            if inside {
                return Err(io::Error::other("a cycle left a section in the part it gives up"));
            }
            self.finished[held].directory = Some(put(&mut self.sink, codec, dir.encode())?);
            self.finished[held].page = None;
            self.finished_dirty = true;
        }
        for (run, extent) in &image.finished {
            let placed = resolve(*extent, &positions)?;
            if let Some(held) = self.finished.iter_mut().find(|held| held.run == *run) {
                held.directory = Some(placed);
                held.page = None;
                self.finished_dirty = true;
            }
        }
        for (name, extent) in &image.facts {
            let placed = resolve(*extent, &positions)?;
            if let Some(held) = self.facts.iter_mut().find(|held| held.name == *name)
                && held.extent.offset >= from
                && held.extent.offset < dead
            {
                held.extent = placed;
            }
        }
        for (name, extent) in &image.named {
            let placed = resolve(*extent, &positions)?;
            if let Some((_, held)) = self.named.iter_mut().find(|(held, _)| held == name)
                && held.offset >= from
                && held.offset < dead
            {
                *held = placed;
            }
        }
        if self.finished_list.is_some_and(|extent| extent.offset >= from && extent.offset < dead) {
            self.finished_dirty = true;
        }
        self.unlay();
        self.left_in(from, dead)?;
        let settled = Settled { settled: from, pieces: from, hours: image.hours, revision: self.revision + 1, moving: Some(Moving { from, dead, image: image_at, finals: finals_at, pieces: pieces_at }) };
        self.named(SETTLED, &settled.encode())?;
        for run in &mut self.runs {
            let extent = put(&mut self.sink, codec, run.dir.encode())?;
            run.directory = Some(extent);
            run.last_page = None;
            run.page = DirectoryPage { through: run.through(), ..DirectoryPage::default() };
        }
        let open = self.open_refs();
        let rev = self.publish(open)?;
        let tight = self.tight_memory;
        for run in &mut self.runs {
            run.sync_disk(false, tight);
        }
        Ok(Some(rev))
    }

    fn set_named(&mut self, name: &str, extent: Extent) {
        match self.named.iter_mut().find(|(held, _)| held == name) {
            Some((_, held)) => *held = extent,
            None => self.named.push((name.to_owned(), extent)),
        }
    }

    fn left_in(&self, from: u64, dead: u64) -> io::Result<()> {
        let inside = |extent: &Extent| extent.offset >= from && extent.offset < dead;
        let mut found = false;
        for run in &self.runs {
            visit_extents(&run.dir, true, |extent| found |= inside(extent));
        }
        found |= self.facts.iter().any(|fact| inside(&fact.extent));
        found |= self.named.iter().any(|(name, extent)| name != SETTLED && inside(extent));
        found |= self.finished.iter().any(|run| run.directory.is_some_and(|extent| inside(&extent)));
        if found {
            return Err(io::Error::other("a cycle left a section in the part it gives up"));
        }
        Ok(())
    }

    fn named_chain(&self, newest: Extent, dead: u64) -> io::Result<Vec<Extent>> {
        let mut chunks = Vec::new();
        let mut next = Some(newest);
        while let Some(at) = next.filter(|at| at.offset >= dead) {
            chunks.push(at);
            next = chain_link(&named_body(&self.sink, &at)?)?.0;
        }
        Ok(chunks)
    }

    pub fn settle(&mut self, chains: &[&str], floor: u64) -> io::Result<Option<Revision>> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("compaction"), engine_allocation::labels::Kind::Seal);
        let settled = self.settled()?;
        let Some(moving) = settled.moving else { return Ok(None) };
        if moving.from < floor || !self.at_rest() || self.named_extent(PENDING).is_some() {
            return Ok(None);
        }
        let (from, dead) = (moving.from, moving.dead);
        self.left_in(from, dead)?;
        let reader = SinkRead(&self.sink);
        let length = self.sink.len();
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Kind {
            Data,
            Page,
            Directory,
            Chunk,
        }
        let mut found: BTreeMap<u64, (Extent, Kind)> = BTreeMap::new();
        let mut note = |extent: &Extent, kind: Kind| {
            if extent.offset >= dead {
                found.entry(extent.offset).or_insert((*extent, kind));
            }
        };
        let mut decoded_pages: HashMap<u64, YearPage> = HashMap::new();
        let mut decoded_dirs: HashMap<u64, RunDir> = HashMap::new();
        let walk = |dir: &RunDir,
                    note: &mut dyn FnMut(&Extent, Kind),
                    decoded_pages: &mut HashMap<u64, YearPage>|
         -> io::Result<()> {
            let mut pages = Vec::new();
            for table in &dir.tables {
                for column in &table.columns {
                    for year in column.years.iter().flatten() {
                        if year.offset >= dead {
                            note(year, Kind::Page);
                            pages.push(*year);
                        }
                    }
                }
            }
            for year in pages {
                let mut page = YearPage::decode(&year.read_from(&reader, length)?)?;
                page_extents(&mut page, |extent| note(extent, Kind::Data));
                if decoded_pages.len() < 256 {
                    decoded_pages.insert(year.offset, page);
                }
            }
            visit_extents(dir, false, |extent| note(extent, Kind::Data));
            Ok(())
        };
        for run in &self.runs {
            walk(&run.dir, &mut note, &mut decoded_pages)?;
        }
        for run in &self.finished {
            if let Some(directory) = run.directory
                && directory.offset >= dead
            {
                note(&directory, Kind::Directory);
                let dir = RunDir::decode(&directory.read_from(&reader, length)?)?;
                walk(&dir, &mut note, &mut decoded_pages)?;
                decoded_dirs.insert(directory.offset, dir);
            }
        }
        for fact in &self.facts {
            note(&fact.extent, Kind::Data);
        }
        for (name, extent) in &self.named {
            if name == SETTLED {
                continue;
            }
            if chains.contains(&name.as_str()) {
                for chunk in self.named_chain(*extent, dead)? {
                    note(&chunk, Kind::Chunk);
                }
            } else {
                note(extent, Kind::Data);
            }
        }
        let region = |extent: &Extent| match extent.offset {
            at if at >= moving.image && at < moving.finals => 0,
            at if at >= moving.finals && at < moving.pieces => 1,
            _ => 2,
        };
        let mut order: Vec<(Extent, Kind)> = found.into_values().collect();
        order.sort_by_key(|(extent, _)| (region(extent), extent.offset));
        let mut candidates = HashMap::new();
        let mut duplicates = HashSet::new();
        let mut buf = Vec::new();
        enum MetaBytes {
            Ram(Vec<u8>),
            Staged { offset: u64, len: usize },
        }
        let mut map: HashMap<u64, Extent> = HashMap::new();
        let mut meta: HashMap<u64, MetaBytes> = HashMap::new();
        let mut meta_staging: Option<StagingFile> = None;
        let mut meta_ram: u64 = 0;
        let store_meta = |key: u64, stored: Vec<u8>, meta: &mut HashMap<u64, MetaBytes>, meta_staging: &mut Option<StagingFile>, meta_ram: &mut u64| -> io::Result<()> {
            if *meta_ram + stored.len() as u64 > STAGE_RAM_LIMIT {
                let staging = match meta_staging.as_mut() {
                    Some(staging) => staging,
                    None => meta_staging.insert(StagingFile::create()?),
                };
                let offset = staging.append(&stored)?;
                meta.insert(key, MetaBytes::Staged { offset, len: stored.len() });
            } else {
                *meta_ram += stored.len() as u64;
                meta.insert(key, MetaBytes::Ram(stored));
            }
            Ok(())
        };
        let mut cursor = 0u64;
        let (mut finals_len, mut pieces_len) = (0u64, 0u64);
        let codec = self.codec;
        let remap = |extent: &mut Extent, map: &HashMap<u64, Extent>| {
            if extent.offset >= dead
                && let Some(placed) = map.get(&extent.offset)
            {
                *extent = *placed;
            }
        };
        let mut idx = 0usize;
        while idx < order.len() {
            if self.parallel_compression
                && codec != Codec::Packed
                && matches!(order[idx].1, Kind::Page)
            {
                let start = idx;
                while idx < order.len() && matches!(order[idx].1, Kind::Page) {
                    idx += 1;
                }
                if idx - start >= 8 {
                    let mut raws = Vec::with_capacity(idx - start);
                    for (extent, _) in &order[start..idx] {
                        let mut page = match decoded_pages.remove(&extent.offset) {
                            Some(page) => page,
                            None => YearPage::decode(&extent.read_from(&reader, length)?)?,
                        };
                        page_extents(&mut page, |held| remap(held, &map));
                        raws.push(Some(page.encode()));
                    }
                    let compressed = super::compress_batch(codec, raws)?;
                    for ((extent, _), ready) in order[start..idx].iter().zip(compressed) {
                        let (raw, used, stored, checksum) = ready.expect("compressed year page");
                        let offset = from + cursor;
                        let placed = Extent { offset, stored: stored.len() as u32, raw, codec: used, check: checksum };
                        cursor += stored.len() as u64;
                        store_meta(extent.offset, stored, &mut meta, &mut meta_staging, &mut meta_ram)?;
                        map.insert(extent.offset, placed);
                        match region(extent) {
                            0 => finals_len = cursor,
                            1 => pieces_len = cursor,
                            _ => {}
                        }
                    }
                    continue;
                }
                idx = start;
            }
            let (extent, kind) = &order[idx];
            idx += 1;
            let offset = from + cursor;
            let placed = match kind {
                Kind::Data => {
                    let area = region(extent);
                    if area < 2 {
                        let prior = *candidates.entry((area, extent.check)).or_insert(*extent);
                        if prior.offset != extent.offset && identical_data(&reader, prior, *extent, &mut buf)? {
                            map.insert(extent.offset, map[&prior.offset]);
                            duplicates.insert(extent.offset);
                            continue;
                        }
                    }
                    cursor += u64::from(extent.stored);
                    Extent { offset, ..*extent }
                }
                Kind::Page => {
                    let mut page = match decoded_pages.remove(&extent.offset) {
                        Some(page) => page,
                        None => YearPage::decode(&extent.read_from(&reader, length)?)?,
                    };
                    page_extents(&mut page, |held| remap(held, &map));
                    let (stored, raw, codec) = encoded(codec, page.encode())?;
                    let placed = Extent { offset, stored: stored.len() as u32, raw, codec, check: check(&stored) };
                    cursor += stored.len() as u64;
                    store_meta(extent.offset, stored, &mut meta, &mut meta_staging, &mut meta_ram)?;
                    placed
                }
                Kind::Directory => {
                    let mut dir = match decoded_dirs.remove(&extent.offset) {
                        Some(dir) => dir,
                        None => RunDir::decode(&extent.read_from(&reader, length)?)?,
                    };
                    each_extent(&mut dir, |held| remap(held, &map));
                    let raw_bytes = dir.encode();
                    let (stored, raw, codec) = if self.runs.is_empty() {
                        encoded_settled(codec, raw_bytes)?
                    } else {
                        encoded(codec, raw_bytes)?
                    };
                    let placed = Extent { offset, stored: stored.len() as u32, raw, codec, check: check(&stored) };
                    cursor += stored.len() as u64;
                    store_meta(extent.offset, stored, &mut meta, &mut meta_staging, &mut meta_ram)?;
                    placed
                }
                Kind::Chunk => {
                    let body = named_body(&self.sink, extent)?;
                    let (previous, chunk) = chain_link(&body)?;
                    let previous = previous.map(|mut held| {
                        remap(&mut held, &map);
                        held
                    });
                    let (stored, raw, codec) = encoded(codec, section(SectionKind::Named, &chained_body(previous, chunk)))?;
                    let placed = Extent { offset, stored: stored.len() as u32, raw, codec, check: check(&stored) };
                    cursor += stored.len() as u64;
                    store_meta(extent.offset, stored, &mut meta, &mut meta_staging, &mut meta_ram)?;
                    placed
                }
            };
            map.insert(extent.offset, placed);
            match region(extent) {
                0 => finals_len = cursor,
                1 => pieces_len = cursor,
                _ => {}
            }
        }
        let pieces_len = pieces_len.max(finals_len);
        let mut runs: Vec<RunDir> = self.runs.iter().map(|run| run.dir.clone()).collect();
        for dir in &mut runs {
            each_extent(dir, |held| remap(held, &map));
        }
        let mut facts: Vec<FactRef> = self.facts.clone();
        for fact in &mut facts {
            remap(&mut fact.extent, &map);
        }
        let mut named: Vec<(String, Extent)> = self.named.iter().filter(|(name, _)| name != SETTLED).cloned().collect();
        for (_, extent) in &mut named {
            remap(extent, &map);
        }
        let mut finished: Vec<RunRef> = self.finished.clone();
        for run in &mut finished {
            if let Some(directory) = &mut run.directory {
                remap(directory, &map);
            }
            run.page = None;
        }
        let new = Settled { settled: from + finals_len, pieces: from + pieces_len, hours: settled.hours, revision: self.revision + 1, moving: None };
        let tail_start = from + cursor;
        let mut tail = Vec::new();
        let all_finished = self.runs.is_empty();
        let put_tail = |raw: Vec<u8>, tail: &mut Vec<u8>| -> io::Result<Extent> {
            let offset = tail_start + tail.len() as u64;
            let (stored, raw, codec) = if all_finished {
                encoded_settled(codec, raw)?
            } else {
                encoded(codec, raw)?
            };
            tail.extend_from_slice(&stored);
            Ok(Extent { offset, stored: stored.len() as u32, raw, codec, check: check(&stored) })
        };
        named.push((SETTLED.to_owned(), put_tail(section(SectionKind::Named, &new.encode()), &mut tail)?));
        let mut directories = Vec::with_capacity(runs.len());
        for dir in &runs {
            directories.push(put_tail(dir.encode(), &mut tail)?);
        }
        let finished_list = if finished.is_empty() { None } else { Some(put_tail(crate::directory::encode_run_list(&finished), &mut tail)?) };
        let open: Vec<RunRef> = self.runs.iter().zip(&directories).map(|(run, directory)| RunRef { run: run.run(), first: run.dir.start.first, through: run.through(), directory: Some(*directory), page: None }).collect();
        let root = crate::directory::Root { revision: self.revision + 1, facts: facts.clone(), forms: self.forms.clone(), finished: finished_list, open, named: named.clone() }.encode();
        let root_at = tail_start + tail.len() as u64;
        let end = root_at + root.len() as u64 + crate::envelope::FOOTER_BYTES as u64;
        if end > dead {
            return Ok(None);
        }
        order.retain(|(extent, _)| !duplicates.contains(&extent.offset));
        let mut i = 0;
        while i < order.len() {
            let (extent, kind) = &order[i];
            let dest = map[&extent.offset].offset;
            match kind {
                Kind::Data => {
                    let src_start = extent.offset;
                    let dest_start = dest;
                    let mut total = extent.stored as usize;
                    i += 1;
                    while i < order.len() {
                        let (next_ext, next_kind) = &order[i];
                        if !matches!(next_kind, Kind::Data) {
                            break;
                        }
                        let next_dest = map[&next_ext.offset].offset;
                        if next_ext.offset != src_start + total as u64
                            || next_dest != dest_start + total as u64
                        {
                            break;
                        }
                        total += next_ext.stored as usize;
                        i += 1;
                    }
                    let mut done = 0usize;
                    while done < total {
                        let chunk = (total - done).min(COPY_BYTES);
                        buf.resize(chunk, 0);
                        self.sink.read_at(src_start + done as u64, &mut buf)?;
                        self.sink.write_at(dest_start + done as u64, &buf)?;
                        done += chunk;
                    }
                }
                Kind::Page | Kind::Directory | Kind::Chunk => {
                    let dest_start = dest;
                    buf.clear();
                    while i < order.len() {
                        let (next_ext, next_kind) = &order[i];
                        if matches!(next_kind, Kind::Data) {
                            break;
                        }
                        let next_dest = map[&next_ext.offset].offset;
                        if !buf.is_empty() && next_dest != dest_start + buf.len() as u64 {
                            break;
                        }
                        let entry = meta.remove(&next_ext.offset).expect("encoded metadata");
                        let stored = match entry {
                            MetaBytes::Ram(bytes) => bytes,
                            MetaBytes::Staged { offset, len } => {
                                let mut bytes = vec![0u8; len];
                                meta_staging.as_ref().expect("meta staging file").read_at(offset, &mut bytes)?;
                                bytes
                            }
                        };
                        if !buf.is_empty() && buf.len() + stored.len() > COPY_BYTES {
                            self.sink.write_at(dest_start, &buf)?;
                            buf.clear();
                            let mut done = 0usize;
                            while done < stored.len() {
                                let chunk = (stored.len() - done).min(COPY_BYTES);
                                self.sink.write_at(next_dest + done as u64, &stored[done..done + chunk])?;
                                done += chunk;
                            }
                            i += 1;
                            break;
                        }
                        buf.extend_from_slice(&stored);
                        i += 1;
                    }
                    if !buf.is_empty() {
                        let mut done = 0usize;
                        while done < buf.len() {
                            let chunk = (buf.len() - done).min(COPY_BYTES);
                            self.sink.write_at(dest_start + done as u64, &buf[done..done + chunk])?;
                            done += chunk;
                        }
                    }
                }
            }
        }
        let mut written = 0;
        while written < tail.len() {
            let chunk = (tail.len() - written).min(COPY_BYTES);
            self.sink.write_at(tail_start + written as u64, &tail[written..written + chunk])?;
            written += chunk;
        }
        self.sink.sync()?;
        self.sink.write_at(root_at, &root)?;
        self.sink.sync()?;
        let digest = root_digest(&root);
        self.sink.write_at(root_at + root.len() as u64, &footer(root_at, root.len() as u64, &digest))?;
        self.sink.sync()?;
        self.sink.set_len(end)?;
        self.sink.sync()?;
        let tight = self.tight_memory;
        for ((run, dir), directory) in self.runs.iter_mut().zip(runs).zip(directories) {
            run.dir = dir;
            run.directory = Some(directory);
            run.last_page = None;
            run.sync_disk(true, tight);
        }
        self.facts = facts;
        self.named = named;
        self.finished = finished;
        self.finished_list = finished_list;
        self.finished_dirty = false;
        self.revision += 1;
        Ok(Some(Revision { number: self.revision, length: end, root: digest }))
    }
}

pub fn open_at(file: &RecordingFile, revision: Revision) -> Result<RecordingFile, Refused> {
    struct Prefix {
        read: Arc<dyn ReadAt + Send + Sync>,
        length: u64,
    }
    impl ReadAt for Prefix {
        fn len(&self) -> io::Result<u64> {
            Ok(self.length)
        }

        fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
            if at.checked_add(out.len() as u64).is_none_or(|end| end > self.length) {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            self.read.read_at(at, out)
        }
    }
    let held = RecordingFile::open(Arc::new(Prefix { read: Arc::clone(file.reader()), length: revision.length }))?;
    if held.revision() != revision {
        return Err(Refused::damaged("a recording", format!("no longer holds its revision {}", revision.number)));
    }
    Ok(held)
}
