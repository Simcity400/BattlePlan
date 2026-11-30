#![allow(dead_code, reason = "each test binary uses part of the shared support")]

use std::collections::BTreeMap;
use timeline::{Codec, CodecError};
use zstd::zstd_safe::{CCtx, DCtx, get_frame_content_size};

const DICT_MAGIC: [u8; 4] = [0x37, 0xA4, 0x30, 0xEC];
const MAX_STATE: u64 = 256 << 20;
const LEVEL: i32 = 3;

pub struct Opaque {
    compress: CCtx<'static>,
    decompress: DCtx<'static>,
    scratch: Vec<u8>,
}

impl Default for Opaque {
    fn default() -> Self {
        Self { compress: CCtx::create(), decompress: DCtx::create(), scratch: Vec::new() }
    }
}

impl Opaque {
    fn unpack(&mut self, bytes: &[u8], base: Option<&[u8]>, out: &mut Vec<u8>) -> Result<(), CodecError> {
        let (&tag, frame) = bytes.split_first().ok_or(CodecError("empty opaque payload"))?;
        let size = match get_frame_content_size(frame) {
            Ok(Some(size)) if size <= MAX_STATE => size as usize,
            _ => return Err(CodecError("opaque frame size")),
        };
        out.clear();
        out.reserve(size);
        let result = match (tag, base) {
            (0, _) => self.decompress.decompress(out, frame),
            (1, Some(base)) => self.decompress.decompress_using_dict(out, frame, base),
            _ => return Err(CodecError("opaque payload tag")),
        };
        match result {
            Ok(written) if written == size => Ok(()),
            _ => Err(CodecError("opaque frame")),
        }
    }

    fn pack(&mut self, base: Option<&[u8]>, new: &[u8], out: &mut Vec<u8>) {
        let base = base.filter(|base| !base.starts_with(&DICT_MAGIC) && !base.is_empty());
        out.push(u8::from(base.is_some()));
        let mut frame = std::mem::take(&mut self.scratch);
        frame.clear();
        frame.reserve(zstd::zstd_safe::compress_bound(new.len()));
        let result = match base {
            Some(base) => self.compress.compress_using_dict(&mut frame, new, base, LEVEL),
            None => self.compress.compress(&mut frame, new, LEVEL),
        };
        result.expect("zstd compresses into a buffer of the bound's size");
        out.extend_from_slice(&frame);
        self.scratch = frame;
    }
}

impl Codec for Opaque {
    type State = Vec<u8>;

    fn encode_full(&mut self, state: &Vec<u8>, out: &mut Vec<u8>) {
        self.pack(None, state, out);
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Vec<u8>, CodecError> {
        let mut out = Vec::new();
        self.unpack(bytes, None, &mut out)?;
        Ok(out)
    }

    fn encode_delta(&mut self, base: &Vec<u8>, new: &Vec<u8>, out: &mut Vec<u8>) {
        self.pack(Some(base), new, out);
    }

    fn apply_delta(&mut self, state: &mut Vec<u8>, delta: &[u8]) -> Result<(), CodecError> {
        let mut out = std::mem::take(&mut self.scratch);
        let result = self.unpack(delta, Some(state), &mut out);
        if result.is_ok() {
            std::mem::swap(state, &mut out);
        }
        self.scratch = out;
        result
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    pub columns: usize,
    pub rows: BTreeMap<u64, Vec<i64>>,
}

impl Table {
    pub fn heap_bytes(&self) -> usize {
        self.rows.len() * (self.columns * 8 + 24 + 8 + 16)
    }
}

#[derive(Default)]
pub struct Keyed;

fn put(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn put_signed(out: &mut Vec<u8>, value: i64) {
    put(out, ((value << 1) ^ (value >> 63)) as u64);
}

struct Reader<'a> {
    bytes: &'a [u8],
}

impl Reader<'_> {
    fn get(&mut self) -> Result<u64, CodecError> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = self.bytes.split_first().ok_or(CodecError("keyed payload is truncated"))?;
            self.bytes = rest;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(CodecError("keyed varint"))
    }

    fn signed(&mut self) -> Result<i64, CodecError> {
        let value = self.get()?;
        Ok((value >> 1) as i64 ^ -((value & 1) as i64))
    }

    fn count(&mut self) -> Result<usize, CodecError> {
        let count = self.get()?;
        if count > self.bytes.len() as u64 + 1 {
            return Err(CodecError("keyed count"));
        }
        Ok(count as usize)
    }

    fn text(&mut self) -> Result<String, CodecError> {
        let len = self.count()?;
        if len > self.bytes.len() {
            return Err(CodecError("interned text is truncated"));
        }
        let (text, rest) = self.bytes.split_at(len);
        self.bytes = rest;
        String::from_utf8(text.to_vec()).map_err(|_| CodecError("interned text"))
    }

    fn done(&self) -> Result<(), CodecError> {
        if self.bytes.is_empty() { Ok(()) } else { Err(CodecError("keyed payload has trailing bytes")) }
    }
}

const ROW: u64 = 0;
const CELLS: u64 = 1;

impl Keyed {
    fn row(out: &mut Vec<u8>, cells: &[i64]) {
        for &cell in cells {
            put_signed(out, cell);
        }
    }

    fn read_row(reader: &mut Reader<'_>, columns: usize) -> Result<Vec<i64>, CodecError> {
        (0..columns).map(|_| reader.signed()).collect()
    }

    fn walk(delta: &[u8], mut visit: impl FnMut(u64, Change<'_>) -> Result<(), CodecError>) -> Result<(), CodecError> {
        let mut reader = Reader { bytes: delta };
        let removed = reader.count()?;
        let mut key = 0u64;
        for _ in 0..removed {
            key = key.wrapping_add(reader.get()?);
            visit(key, Change::Remove)?;
        }
        let upserts = reader.count()?;
        key = 0;
        for _ in 0..upserts {
            key = key.wrapping_add(reader.get()?);
            match reader.get()? {
                ROW => {
                    let columns = reader.count()?;
                    visit(key, Change::Row(Self::read_row(&mut reader, columns)?))?;
                }
                CELLS => {
                    let cells = reader.count()?;
                    let mut pairs = Vec::with_capacity(cells);
                    for _ in 0..cells {
                        pairs.push((reader.get()? as usize, reader.signed()?));
                    }
                    visit(key, Change::Cells(&pairs))?;
                }
                _ => return Err(CodecError("keyed change kind")),
            }
        }
        reader.done()
    }

    pub fn encode_changes(changes: &BTreeMap<u64, Composed>, out: &mut Vec<u8>) {
        let removed: Vec<u64> = changes.iter().filter(|(_, change)| matches!(change, Composed::Remove)).map(|(key, _)| *key).collect();
        put(out, removed.len() as u64);
        let mut last = 0;
        for key in removed {
            put(out, key - last);
            last = key;
        }
        put(out, changes.values().filter(|change| !matches!(change, Composed::Remove)).count() as u64);
        last = 0;
        for (&key, change) in changes {
            match change {
                Composed::Remove => continue,
                Composed::Row(cells) => {
                    put(out, key - last);
                    put(out, ROW);
                    put(out, cells.len() as u64);
                    Self::row(out, cells);
                }
                Composed::Cells(cells) => {
                    put(out, key - last);
                    put(out, CELLS);
                    put(out, cells.len() as u64);
                    for (&column, &value) in cells {
                        put(out, column as u64);
                        put_signed(out, value);
                    }
                }
            }
            last = key;
        }
    }
}

pub enum Composed {
    Remove,
    Row(Vec<i64>),
    Cells(BTreeMap<usize, i64>),
}

impl Keyed {
    pub fn compose(&mut self, deltas: &[&[u8]], out: &mut Vec<u8>) -> Result<(), CodecError> {
        let mut changes: BTreeMap<u64, Composed> = BTreeMap::new();
        for delta in deltas {
            Self::walk(delta, |key, change| {
                match (change, changes.get_mut(&key)) {
                    (Change::Remove, _) => {
                        changes.insert(key, Composed::Remove);
                    }
                    (Change::Row(cells), _) => {
                        changes.insert(key, Composed::Row(cells));
                    }
                    (Change::Cells(pairs), None) => {
                        changes.insert(key, Composed::Cells(pairs.iter().copied().collect()));
                    }
                    (Change::Cells(pairs), Some(Composed::Cells(cells))) => cells.extend(pairs.iter().copied()),
                    (Change::Cells(pairs), Some(Composed::Row(row))) => {
                        for &(column, value) in pairs {
                            *row.get_mut(column).ok_or(CodecError("keyed column"))? = value;
                        }
                    }
                    (Change::Cells(_), Some(Composed::Remove)) => return Err(CodecError("keyed cells of a removed row")),
                }
                Ok(())
            })?;
        }
        Self::encode_changes(&changes, out);
        Ok(())
    }
}

enum Change<'a> {
    Remove,
    Row(Vec<i64>),
    Cells(&'a [(usize, i64)]),
}

impl Codec for Keyed {
    type State = Table;

    fn encode_full(&mut self, state: &Table, out: &mut Vec<u8>) {
        put(out, state.columns as u64);
        put(out, state.rows.len() as u64);
        let mut last = 0;
        for (&key, cells) in &state.rows {
            put(out, key - last);
            last = key;
            Self::row(out, cells);
        }
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Table, CodecError> {
        let mut reader = Reader { bytes };
        let columns = reader.get()?;
        if columns > 1024 {
            return Err(CodecError("keyed column count"));
        }
        let columns = columns as usize;
        let rows = reader.count()?;
        let mut table = Table { columns, rows: BTreeMap::new() };
        let mut key = 0u64;
        for _ in 0..rows {
            key = key.wrapping_add(reader.get()?);
            table.rows.insert(key, Self::read_row(&mut reader, columns)?);
        }
        reader.done()?;
        Ok(table)
    }

    fn encode_delta(&mut self, base: &Table, new: &Table, out: &mut Vec<u8>) {
        let removed: Vec<u64> = base.rows.keys().filter(|key| !new.rows.contains_key(key)).copied().collect();
        put(out, removed.len() as u64);
        let mut last = 0;
        for key in removed {
            put(out, key - last);
            last = key;
        }
        let mut body = Vec::new();
        let mut upserts = 0u64;
        last = 0;
        for (&key, cells) in &new.rows {
            let old = base.rows.get(&key);
            if old == Some(cells) {
                continue;
            }
            upserts += 1;
            put(&mut body, key - last);
            last = key;
            match old {
                Some(old) if old.len() == cells.len() => {
                    put(&mut body, CELLS);
                    let changed: Vec<(usize, i64)> =
                        cells.iter().zip(old).enumerate().filter(|(_, (a, b))| a != b).map(|(c, (a, _))| (c, *a)).collect();
                    put(&mut body, changed.len() as u64);
                    for (column, value) in changed {
                        put(&mut body, column as u64);
                        put_signed(&mut body, value);
                    }
                }
                _ => {
                    put(&mut body, ROW);
                    put(&mut body, cells.len() as u64);
                    Self::row(&mut body, cells);
                }
            }
        }
        put(out, upserts);
        out.extend_from_slice(&body);
    }

    fn apply_delta(&mut self, state: &mut Table, delta: &[u8]) -> Result<(), CodecError> {
        let columns = state.columns;
        Self::walk(delta, |key, change| {
            match change {
                Change::Remove => {
                    state.rows.remove(&key);
                }
                Change::Row(cells) if cells.len() == columns => {
                    state.rows.insert(key, cells);
                }
                Change::Row(_) => return Err(CodecError("keyed row length")),
                Change::Cells(pairs) => {
                    let row = state.rows.get_mut(&key).ok_or(CodecError("keyed cells of a missing row"))?;
                    for &(column, value) in pairs {
                        *row.get_mut(column).ok_or(CodecError("keyed column"))? = value;
                    }
                }
            }
            Ok(())
        })
    }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 { 0 } else { self.next() % bound }
    }

    pub fn chance(&mut self, per_mille: u64) -> bool {
        self.below(1000) < per_mille
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub rows: usize,
    pub columns: usize,
    pub change_per_mille: u64,
    pub rows_per_change: usize,
    pub churn_per_mille: u64,
}

pub fn table_states(seed: u64, profile: Profile, hours: usize) -> Vec<Table> {
    let mut rng = Rng(seed);
    let mut table = Table { columns: profile.columns, rows: BTreeMap::new() };
    let mut next_key = 0u64;
    for _ in 0..profile.rows {
        table.rows.insert(next_key, (0..profile.columns).map(|_| rng.below(1000) as i64).collect());
        next_key += 1 + rng.below(3);
    }
    let mut states = Vec::with_capacity(hours);
    for _ in 0..hours {
        if rng.chance(profile.change_per_mille) && !table.rows.is_empty() {
            for _ in 0..profile.rows_per_change.max(1) {
                let nth = rng.below(table.rows.len() as u64) as usize;
                let key = *table.rows.keys().nth(nth).expect("row exists");
                let row = table.rows.get_mut(&key).expect("row exists");
                let column = rng.below(profile.columns as u64) as usize;
                row[column] += rng.below(50) as i64 - 10;
            }
            if rng.chance(profile.churn_per_mille) {
                let nth = rng.below(table.rows.len() as u64) as usize;
                let key = *table.rows.keys().nth(nth).expect("row exists");
                table.rows.remove(&key);
                table.rows.insert(next_key, (0..profile.columns).map(|_| rng.below(1000) as i64).collect());
                next_key += 1 + rng.below(3);
            }
        }
        states.push(table.clone());
    }
    states
}

pub fn opaque_states(seed: u64, hours: usize, size: usize, change_per_mille: u64) -> Vec<Vec<u8>> {
    let mut rng = Rng(seed);
    let mut bytes: Vec<u8> = (0..size).map(|_| b'a' + rng.below(4) as u8).collect();
    let mut states = Vec::with_capacity(hours);
    for _ in 0..hours {
        if rng.chance(change_per_mille) {
            match rng.below(3) {
                0 if !bytes.is_empty() => {
                    let at = rng.below(bytes.len() as u64) as usize;
                    bytes[at] = b'a' + rng.below(26) as u8;
                }
                1 => bytes.extend((0..1 + rng.below(40)).map(|_| b'0' + rng.below(10) as u8)),
                _ => {
                    let cut = rng.below(bytes.len() as u64 / 8 + 1) as usize;
                    bytes.drain(..cut);
                }
            }
        }
        states.push(bytes.clone());
    }
    states
}

pub struct Scratch(pub std::path::PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join("timeline-tests").join(format!("{name}-{}-{count}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch directory");
        Self(dir)
    }

    pub fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn key(name: &str) -> timeline::CacheKey {
    timeline::CacheKey::new(b"recording".to_vec(), 1, timeline::ViewKey::new(name).param("country", "JAP"), 1)
}

pub fn bake_fine<C: Codec>(writer: &mut timeline::Writer<C>, states: &[C::State], until: i32, rng: &mut Rng, commit_per_mille: u64) {
    let first = writer.span().first();
    while let Some(hour) = writer.next_hour().filter(|&hour| hour <= until) {
        let state = &states[(hour - first) as usize];
        let quiet = rng.chance(300) && hour > first && *state == states[(hour - first - 1) as usize];
        writer.append_hour(hour, if quiet { None } else { Some(state) }).expect("append hour");
        if rng.chance(commit_per_mille) {
            writer.commit().expect("commit");
        }
    }
}

pub fn bake_coarse<C: Codec>(writer: &mut timeline::Writer<C>, states: &[C::State], days: u32, rng: &mut Rng, commit_per_mille: u64) {
    let span = writer.span();
    while let Some(day) = writer.next_day().filter(|&day| day < days) {
        let state = &states[(span.day_end(day) - span.first()) as usize];
        writer.append_day(day, Some(state)).expect("append day");
        if rng.chance(commit_per_mille) {
            writer.commit().expect("commit");
        }
    }
}

pub fn known_hour(span: timeline::Span, frontier: timeline::Frontier, hour: i32) -> i32 {
    if hour <= frontier.fine_through {
        return hour;
    }
    let mut best = frontier.fine_through;
    if let Some(coarse) = frontier.coarse_through {
        let mut day = span.day_of(hour.min(coarse));
        loop {
            let end = span.day_end(day);
            if end <= hour && end <= coarse {
                best = best.max(end);
                break;
            }
            if day == 0 {
                break;
            }
            day -= 1;
        }
    }
    best
}

pub fn bake_fine_deltas<C: Codec>(
    writer: &mut timeline::Writer<C>,
    encoder: &mut C,
    states: &[C::State],
    until: i32,
    rng: &mut Rng,
    commit_per_mille: u64,
) {
    let first = writer.span().first();
    while let Some(hour) = writer.next_hour().filter(|&hour| hour <= until) {
        let at = (hour - first) as usize;
        let (previous, state) = (&states[at - 1], &states[at]);
        let delta = (state != previous || rng.chance(300)).then(|| {
            let mut out = Vec::new();
            encoder.encode_delta(previous, state, &mut out);
            out
        });
        writer.append_hour_delta(hour, delta.as_deref(), || state.clone()).expect("append hour delta");
        if rng.chance(commit_per_mille) {
            writer.commit().expect("commit");
        }
    }
}

pub fn bake_coarse_deltas<C: Codec>(
    writer: &mut timeline::Writer<C>,
    encoder: &mut C,
    states: &[C::State],
    days: u32,
    rng: &mut Rng,
    commit_per_mille: u64,
) {
    let span = writer.span();
    while let Some(day) = writer.next_day().filter(|&day| day < days) {
        let previous = &states[day.checked_sub(1).map_or(0, |day| (span.day_end(day) - span.first()) as usize)];
        let state = &states[(span.day_end(day) - span.first()) as usize];
        let delta = (state != previous).then(|| {
            let mut out = Vec::new();
            encoder.encode_delta(previous, state, &mut out);
            out
        });
        writer.append_day_delta(day, delta.as_deref(), || state.clone()).expect("append day delta");
        if rng.chance(commit_per_mille) {
            writer.commit().expect("commit");
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Named {
    pub values: BTreeMap<String, i64>,
    pub keys: Vec<String>,
}

impl PartialEq for Named {
    fn eq(&self, other: &Self) -> bool {
        self.values == other.values
    }
}

pub struct Interned;

fn put_text(out: &mut Vec<u8>, text: &str) {
    put(out, text.len() as u64);
    out.extend_from_slice(text.as_bytes());
}

impl Interned {
    pub fn delta(keys: &mut Vec<String>, changes: impl IntoIterator<Item = (String, i64)>, out: &mut Vec<u8>) {
        let known = keys.len();
        let mut indexed = Vec::new();
        for (key, value) in changes {
            let index = keys.iter().position(|held| *held == key).unwrap_or_else(|| {
                keys.push(key);
                keys.len() - 1
            });
            indexed.push((index, value));
        }
        Self::write(known, &keys[known..], &indexed, out);
    }

    fn write(known: usize, added: &[String], changes: &[(usize, i64)], out: &mut Vec<u8>) {
        put(out, known as u64);
        put(out, added.len() as u64);
        for key in added {
            put_text(out, key);
        }
        put(out, changes.len() as u64);
        for &(index, value) in changes {
            put(out, index as u64);
            put_signed(out, value);
        }
    }

    fn read(delta: &[u8]) -> Result<(usize, Vec<String>, Vec<(usize, i64)>), CodecError> {
        let mut reader = Reader { bytes: delta };
        let known = reader.get()? as usize;
        let added = (0..reader.count()?).map(|_| reader.text()).collect::<Result<_, _>>()?;
        let changes = (0..reader.count()?).map(|_| Ok((reader.get()? as usize, reader.signed()?))).collect::<Result<_, CodecError>>()?;
        reader.done()?;
        Ok((known, added, changes))
    }
}

impl Codec for Interned {
    type State = Named;

    fn encode_full(&mut self, state: &Named, out: &mut Vec<u8>) {
        let changes: Vec<(usize, i64)> =
            state.values.iter().map(|(key, &value)| (state.keys.iter().position(|held| held == key).expect("an interned key"), value)).collect();
        Self::write(0, &state.keys, &changes, out);
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Named, CodecError> {
        let mut state = Named::default();
        self.apply_delta(&mut state, bytes)?;
        Ok(state)
    }

    fn encode_delta(&mut self, base: &Named, new: &Named, out: &mut Vec<u8>) {
        let mut keys = base.keys.clone();
        let changes = new.values.iter().filter(|(key, value)| base.values.get(*key) != Some(value)).map(|(key, &value)| (key.clone(), value));
        Self::delta(&mut keys, changes.collect::<Vec<_>>(), out);
    }

    fn apply_delta(&mut self, state: &mut Named, delta: &[u8]) -> Result<(), CodecError> {
        let (known, added, changes) = Self::read(delta)?;
        if known != state.keys.len() || changes.iter().any(|&(index, _)| index >= known + added.len()) {
            return Err(CodecError("the delta was encoded against another key table"));
        }
        state.keys.extend(added);
        for (index, value) in changes {
            state.values.insert(state.keys[index].clone(), value);
        }
        Ok(())
    }
}
