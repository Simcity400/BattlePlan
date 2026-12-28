use replay_columnar::{
    envelope,
    manifest::{Manifest, ManifestHeader, SAMPLES, Section, SectionRef, Status},
    state::{Cell, Kind},
    store::{Given, Last, Store, Value, journal::{Journal, Names}},
    unit::Discard,
    writer::{Batch, Coverage, Dictionary, Evidence, Prepared, Sample, TableWriter},
};
use std::{collections::{BTreeMap, BTreeSet}, fmt::Write as _, io, path::Path};

static HELD: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

const KINDS: [Kind; 17] = [
    Kind::U8, Kind::I8, Kind::U16, Kind::I16, Kind::U32, Kind::I32, Kind::U64, Kind::I64, Kind::Bool, Kind::OptionalI32, Kind::OptionalU32, Kind::OptionalI64, Kind::OptionalU64,
    Kind::Bytes, Kind::U32List, Kind::U64List, Kind::Opaque,
];

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ x >> 31
    }
    fn below(&mut self, end: u64) -> u64 { self.next() % end.max(1) }
    fn one_in(&mut self, of: u64) -> bool { self.below(of) == 0 }
    fn wide(&mut self) -> u64 {
        match self.below(11) {
            9 => self.next() >> 48,
            10 => self.next() >> 40,
            0 => u64::MAX,
            1 => 1 << 63,
            2 => self.next(),
            3 => self.next() >> 32,
            4 => (self.next() >> 48).wrapping_neg(),
            5 => 0,
            _ => self.next() >> 57,
        }
    }
}

#[derive(Default)]
struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, value: u8) { self.0.push(value) }
    fn u32(&mut self, value: usize) { self.0.extend_from_slice(&u32::try_from(value).unwrap().to_le_bytes()) }
    fn u64(&mut self, value: u64) { self.0.extend_from_slice(&value.to_le_bytes()) }
    fn i32(&mut self, value: i32) { self.0.extend_from_slice(&value.to_le_bytes()) }
    fn key(&mut self, value: u128) { self.0.extend_from_slice(&value.to_le_bytes()) }
    fn bytes(&mut self, bytes: &[u8]) { self.u32(bytes.len()); self.0.extend_from_slice(bytes) }
    fn option(&mut self, value: Option<i32>) { self.u8(value.is_some().into()); self.i32(value.unwrap_or(0)) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Held { Number(u64), Bytes(Vec<u8>), Missing, Unrecorded }

impl Held {
    fn put(&self, out: &mut Out) {
        match self {
            Held::Number(bits) => { out.u8(0); out.u64(*bits) }
            Held::Bytes(bytes) => { out.u8(1); out.bytes(bytes) }
            Held::Missing => out.u8(2),
            Held::Unrecorded => out.u8(3),
        }
    }
}

const ABSENT: u8 = 4;

fn number(kind: Kind, bits: u64) -> u64 {
    match kind {
        Kind::U8 => bits as u8 as u64,
        Kind::I8 => bits as i8 as i64 as u64,
        Kind::U16 => bits as u16 as u64,
        Kind::I16 => bits as i16 as i64 as u64,
        Kind::U32 | Kind::OptionalU32 => bits as u32 as u64,
        Kind::I32 | Kind::OptionalI32 => bits as i32 as i64 as u64,
        Kind::Bool => bits & 1,
        _ => bits,
    }
}

fn optional(kind: Kind) -> bool { matches!(kind, Kind::OptionalI32 | Kind::OptionalU32 | Kind::OptionalI64 | Kind::OptionalU64) }

fn width(kind: Kind) -> usize { match kind { Kind::U32List => 4, Kind::U64List => 8, _ => 1 } }

fn made(kind: Kind, r: &mut Random) -> Held {
    if r.one_in(17) { return Held::Unrecorded }
    if optional(kind) && r.one_in(3) { return Held::Missing }
    match kind {
        Kind::Bytes => Held::Bytes(format!("text {}", r.below(40)).into_bytes()),
        Kind::U32List | Kind::U64List | Kind::Opaque => {
            let most = if r.one_in(12) { 900 } else { 12 };
            let count = r.below(most) as usize;
            let mut bytes = Vec::new();
            for at in 0..count {
                let item = if r.one_in(3) { r.wide() } else { (at * 3) as u64 };
                bytes.extend_from_slice(&item.to_le_bytes()[..width(kind)]);
            }
            Held::Bytes(bytes)
        }
        _ => Held::Number(number(kind, r.wide())),
    }
}

fn moved(kind: Kind, held: &Held, r: &mut Random) -> Held {
    if r.one_in(6) { return made(kind, r) }
    match held {
        Held::Number(bits) => Held::Number(number(kind, bits.wrapping_add(r.below(9)).wrapping_sub(4))),
        Held::Bytes(bytes) if kind != Kind::Bytes => {
            let width = width(kind);
            let mut items: Vec<Vec<u8>> = bytes.chunks_exact(width).map(<[u8]>::to_vec).collect();
            for _ in 0..1 + r.below(3) {
                let at = r.below(items.len() as u64 + 1) as usize;
                match r.below(5) {
                    0 => { for _ in 0..r.below(40) { let new = r.next().to_le_bytes()[..width].to_vec(); items.insert(at, new) } }
                    1 => { let end = (at + r.below(50) as usize).min(items.len()); items.drain(at..end); }
                    2 if at < items.len() => items[at] = r.next().to_le_bytes()[..width].to_vec(),
                    3 => { let end = (at + 70).min(items.len()); let piece: Vec<_> = items.drain(at..end).collect(); let to = r.below(items.len() as u64 + 1) as usize; items.splice(to..to, piece); }
                    _ => {}
                }
            }
            Held::Bytes(items.concat())
        }
        held => held.clone(),
    }
}

fn list32(bytes: &[u8]) -> Vec<u32> { bytes.chunks_exact(4).map(|item| u32::from_le_bytes(item.try_into().unwrap())).collect() }
fn list64(bytes: &[u8]) -> Vec<u64> { bytes.chunks_exact(8).map(|item| u64::from_le_bytes(item.try_into().unwrap())).collect() }

fn put_cell(batch: &mut Batch, column: usize, kind: Kind, held: &Held) -> io::Result<()> {
    match held {
        Held::Unrecorded => batch.unrecorded(column),
        Held::Missing => batch.put_optional(column, kind, 0, false),
        Held::Number(bits) if optional(kind) => batch.put_optional(column, kind, *bits, true),
        Held::Number(bits) => batch.put_scalar(column, kind, *bits),
        Held::Bytes(bytes) => match kind {
            Kind::Bytes => batch.text(column, bytes),
            Kind::U32List => batch.value(column, Cell::U32List(&list32(bytes))),
            Kind::U64List => batch.value(column, Cell::U64List(&list64(bytes))),
            _ => batch.value(column, Cell::Opaque(bytes)),
        },
    }
}

type Rows = BTreeMap<u128, Vec<Held>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role { State, Log, Own, OwnLog }

struct Made {
    role: Role,
    kinds: Vec<Kind>,
    rows: Rows,
    order: Vec<u128>,
    next_key: u128,
    read: Vec<u128>,
    large: bool,
    halved: Option<(usize, Held)>,
}

fn schema(r: &mut Random, wide: bool) -> Vec<Kind> {
    let count = if wide { 70 } else { 1 + r.below(9) };
    (0..count).map(|_| KINDS[r.below(17) as usize]).collect()
}

fn new_key(table: &mut Made, r: &mut Random) -> u128 {
    if r.one_in(5) && !table.rows.is_empty() { return u128::from(r.wide()) << 64 | u128::from(r.wide()) }
    table.next_key += 1 + u128::from(r.below(3));
    table.next_key
}

fn hour_of(table: &mut Made, writer: &mut TableWriter, dictionary: &mut Dictionary, r: &mut Random, case: &mut Out) -> io::Result<(Option<Prepared>, Evidence)> {
    if matches!(table.role, Role::Own | Role::OwnLog) { return Ok((None, Evidence { status: Status::NotRecorded, read: false, sample: Sample::FromReadBit })) }
    if table.role == Role::Log { return log_hour(table, writer, dictionary, r) }
    let read = !r.one_in(4);
    let sample = match r.below(7) { 0 => Sample::Reset, 1 => Sample::Carried(r.below(900) as i32 - 50), _ => Sample::FromReadBit };
    let choice = if !table.read.is_empty() && r.one_in(2) { 2 } else { r.below(12) };
    let last_read = std::mem::take(&mut table.read);
    case.u8(u8::from(read));
    match sample { Sample::FromReadBit => case.u8(0), Sample::Reset => case.u8(1), Sample::Carried(hour) => { case.u8(2); case.i32(hour) } }
    let evidence = |status| Evidence { status, read, sample };
    if choice == 0 { case.u8(0); return Ok((None, evidence(Status::Complete))) }
    if choice == 1 && r.one_in(3) { case.u8(1); return Ok((None, evidence(Status::NotRecorded))) }
    if choice == 1 {
        let reason = format!("refused for reason {}", r.below(5));
        case.u8(2);
        case.bytes(reason.as_bytes());
        return Ok((None, evidence(Status::Unavailable { reason: dictionary.intern(reason.as_bytes())? })));
    }
    case.u8(3);
    let halved = table.halved.take();
    let coverage = if halved.is_some() { if choice < 7 { 0 } else { 2 } } else if choice == 2 { 1 } else if choice < 7 { 0 } else { 2 };
    let sparse = r.one_in(2);
    let kinds = table.kinds.clone();
    let before = table.rows.clone();
    let mut removed = Vec::new();
    if coverage != 1 && halved.is_none() {
        let from = r.below(4);
        removed = table.rows.keys().copied().filter(|_| from == 0 && r.one_in(3) || r.one_in(30)).collect();
        for key in &removed { table.rows.remove(key); }
    }
    let same_for_all = r.one_in(4);
    let column = r.below(kinds.len() as u64) as usize;
    let value = made(kinds[column], r);
    let rate = 1 + r.below(12);
    let (column, value) = halved.clone().unwrap_or((column, value));
    for row in table.rows.values_mut() {
        if halved.is_some() { row[column] = value.clone(); continue }
        for (cell, &kind) in row.iter_mut().zip(&kinds) { if r.one_in(rate) { *cell = moved(kind, cell, r) } }
        if same_for_all && !r.one_in(20) { row[column] = value.clone() }
    }
    let fill = kinds.iter().position(|&kind| kind == Kind::OptionalI32).filter(|&at| coverage != 1 && sparse && r.one_in(if halved.is_some() { 2 } else { 3 }) && halved.as_ref().is_none_or(|(column, _)| *column == at));
    let filled = match &halved { Some((_, Held::Number(bits))) => Some(*bits as i32), Some(_) => None, None if r.one_in(3) => None, None => Some(r.below(4) as i32 - 1) };
    if let Some(at) = fill { for row in table.rows.values_mut() { row[at] = filled.map_or(Held::Missing, |value| Held::Number(value as i64 as u64)) } }
    let coming = if table.large && table.rows.is_empty() { 3_000 + r.below(2_000) } else if halved.is_some() { 0 } else { match r.below(4) { 0 => r.below(60), 1 => r.below(4), _ => 0 } };
    for _ in 0..coming {
        let key = new_key(table, r);
        if removed.contains(&key) || table.rows.contains_key(&key) || before.contains_key(&key) { continue }
        let row: Vec<Held> = kinds.iter().map(|&kind| made(kind, r)).collect();
        table.rows.insert(key, row);
    }
    if halved.is_none() && coverage != 1 && fill.is_none() && table.rows.len() >= 32 && r.one_in(4) {
        let column = if r.one_in(2) { kinds.iter().position(|&kind| kind == Kind::OptionalI32).unwrap_or(column) } else { column };
        let next = if r.one_in(3) && optional(kinds[column]) { Held::Missing } else { made(kinds[column], r) };
        let mut other = made(kinds[column], r);
        while other == next { other = made(kinds[column], r) }
        if next != Held::Unrecorded {
            for (at, row) in table.rows.values_mut().enumerate() { row[column] = if at % 2 == 0 { next.clone() } else { other.clone() } }
            table.halved = Some((column, next));
        }
    }
    let mut named: Vec<u128> = match coverage {
        0 => table.rows.keys().copied().collect(),
        1 if !last_read.is_empty() && r.one_in(2) => last_read.iter().copied().filter(|key| table.rows.contains_key(key)).collect(),
        1 => table.rows.keys().copied().filter(|_| !r.one_in(3)).collect(),
        _ => table.rows.iter().filter(|&(key, row)| before.get(key) != Some(row) || r.one_in(9)).map(|(&key, _)| key).collect(),
    };
    if coverage == 1 {
        for (key, row) in &mut table.rows { if !named.contains(key) { match before.get(key) { Some(held) => *row = held.clone(), None => named.push(*key) } } }
    }
    match r.below(3) {
        0 => for at in 0..named.len() { let to = r.below(named.len() as u64) as usize; named.swap(at, to) },
        1 if coverage == 0 => {
            let mut held: Vec<u128> = table.order.iter().copied().filter(|key| table.rows.contains_key(key)).collect();
            held.extend(named.iter().copied().filter(|key| !table.order.contains(key)));
            named = held;
        }
        _ => {}
    }
    table.order = named.clone();
    if coverage == 1 { table.read = named.clone() }
    let missing = r.below(500) as u32;
    case.u8(coverage);
    match coverage {
        1 => case.u32(missing as usize),
        2 => { case.u32(removed.len()); for &key in &removed { case.key(key) } }
        _ => {}
    }
    case.u8(sparse.into());
    case.u8(fill.is_some().into());
    if let Some(at) = fill { case.u32(at); case.option(filled) }
    let mut batch = Batch::new();
    if sparse { batch.begin_sparse(&kinds, named.len())? } else { batch.begin(&kinds, named.len())? }
    if let Some(at) = fill { batch.fill_optional_i32(at, filled)? }
    case.u32(named.len());
    for &key in &named {
        batch.key(key)?;
        case.key(key);
        let row = &table.rows[&key];
        let was = before.get(&key);
        for (at, (&kind, cell)) in kinds.iter().zip(row).enumerate() {
            let stays = was.is_some_and(|was| was[at] == *cell) && r.one_in(2) || was.is_some() && fill == Some(at);
            if stays {
                case.u8(ABSENT);
                if !sparse { batch.kept(at)? }
                continue;
            }
            cell.put(case);
            put_cell(&mut batch, at, kind, cell)?;
        }
    }
    let given = match coverage { 0 => Coverage::Complete, 1 => Coverage::Partial, _ => Coverage::Changes { removed: &removed } };
    let prepared = writer.prepare(&mut *dictionary, given, &batch)?;
    Ok((Some(prepared), evidence(if coverage == 1 { Status::Truncated { missing } } else { Status::Complete })))
}

fn log_hour(table: &mut Made, writer: &mut TableWriter, dictionary: &mut Dictionary, r: &mut Random) -> io::Result<(Option<Prepared>, Evidence)> {
    let evidence = |status| Evidence { status, read: true, sample: Sample::FromReadBit };
    if r.one_in(5) { return Ok((None, evidence(Status::Complete))) }
    let kinds = table.kinds.clone();
    let before = table.rows.clone();
    let mut removed: Vec<u128> = Vec::new();
    let gone = if r.one_in(3) { r.below(table.rows.len() as u64 + 1) as usize } else { 0 };
    if r.one_in(6) { removed = table.rows.keys().copied().filter(|_| r.one_in(4)).collect() } else { removed.extend(table.rows.keys().copied().take(gone)) }
    let fill = kinds.iter().position(|&kind| kind == Kind::OptionalI32).filter(|_| r.one_in(12));
    if fill.is_some() && r.one_in(2) { removed = table.rows.keys().copied().collect() }
    let filled = if r.one_in(3) { None } else { Some(r.below(4) as i32 - 1) };
    for key in &removed { table.rows.remove(key); }
    if r.one_in(40) { for row in table.rows.values_mut() { for (cell, &kind) in row.iter_mut().zip(&kinds) { if r.one_in(9) { *cell = moved(kind, cell, r) } } } }
    let most = if r.one_in(9) { 300 } else { 9 };
    for _ in 0..r.below(most) {
        let key = if r.one_in(400) { 1 + u128::from(r.below(table.next_key as u64 + 1)) } else { table.next_key += 1 + u128::from(r.one_in(4)); table.next_key };
        if table.rows.contains_key(&key) || removed.contains(&key) { continue }
        let row = kinds.iter().map(|&kind| made(kind, r)).collect();
        table.rows.insert(key, row);
    }
    let mut batch = Batch::new();
    let partly = r.one_in(30) && !table.rows.is_empty() && fill.is_none();
    if let Some(at) = fill { batch.begin_sparse(&kinds, table.rows.len())?; batch.fill_optional_i32(at, filled)? } else { batch.begin(&kinds, table.rows.len())? }
    for (key, row) in &mut table.rows {
        batch.key(*key)?;
        let old = before.contains_key(key);
        if let Some(at) = fill && (old || r.one_in(2)) { row[at] = filled.map_or(Held::Missing, |value| Held::Number(value as i64 as u64)) }
        for (at, (&kind, cell)) in kinds.iter().zip(row.iter()).enumerate() { if !(old && fill == Some(at)) { put_cell(&mut batch, at, kind, cell)?; } }
    }
    if partly { for (key, row) in before.clone() { table.rows.entry(key).or_insert(row); } }
    let prepared = writer.prepare(&mut *dictionary, if partly { Coverage::Partial } else { Coverage::Complete }, &batch)?;
    Ok((Some(prepared), evidence(if partly { Status::Truncated { missing: 3 } } else { Status::Complete })))
}

struct JournalHour { manifest: Vec<u8>, sections: Vec<(usize, Vec<u8>)>, told: Vec<u8> }

fn shows_rows(at: usize, hours: usize) -> bool { at % 4 == 1 || at + 1 == hours }

fn told(writer: &TableWriter, rows: bool, out: &mut Out) -> io::Result<()> {
    match writer.status() {
        Status::Complete => out.u8(0),
        Status::NotRecorded => out.u8(1),
        Status::Unavailable { reason } => { out.u8(2); out.u32(reason as usize) }
        Status::Truncated { missing } => { out.u8(3); out.u32(missing as usize) }
    }
    out.option(writer.acquisition().last_read);
    out.u8(rows.into());
    if !rows { return Ok(()) }
    let (count, hash) = writer.with_table_ref(|table| {
        let (mut count, mut hash) = (0, 0xcbf2_9ce4_8422_2325_u64);
        let mut mix = |word: u64| hash = (hash ^ word).wrapping_mul(0x0100_0000_01b3);
        for slot in table.live().ones() {
            count += 1;
            let key = table.key(slot).unwrap();
            for word in [u64::from(slot), key as u64, (key >> 64) as u64] { mix(word) }
            for column in 0..writer.kinds().len() {
                if !table.recorded(column, slot) { mix(3); continue }
                let number = |bits: Option<u64>| match bits { Some(bits) => (0, bits), None => (2, 0) };
                let (tag, word) = match table.column(column).unwrap().cell(slot).unwrap() {
                    Cell::U8(value) => (0, value.into()), Cell::I8(value) => (0, value as i64 as u64), Cell::U16(value) => (0, value.into()), Cell::I16(value) => (0, value as i64 as u64),
                    Cell::U32(value) => (0, value.into()), Cell::I32(value) => (0, value as i64 as u64), Cell::U64(value) => (0, value), Cell::I64(value) => (0, value as u64), Cell::Bool(value) => (0, value.into()),
                    Cell::OptionalI32(value) => number(value.map(|value| value as i64 as u64)), Cell::OptionalU32(value) => number(value.map(u64::from)),
                    Cell::OptionalI64(value) => number(value.map(|value| value as u64)), Cell::OptionalU64(value) => number(value),
                    Cell::Bytes(id) => (5, id.into()),
                    Cell::U32List(items) => { mix(1); mix(items.len() as u64 * 4); for item in items { for byte in item.to_le_bytes() { mix(byte.into()) } } continue }
                    Cell::U64List(items) => { mix(1); mix(items.len() as u64 * 8); for item in items { for byte in item.to_le_bytes() { mix(byte.into()) } } continue }
                    Cell::Opaque(bytes) => { mix(1); mix(bytes.len() as u64); for &byte in bytes { mix(byte.into()) } continue }
                };
                mix(tag);
                mix(word);
            }
        }
        Ok((count, hash))
    })?;
    out.u32(count);
    out.u64(hash);
    Ok(())
}

fn schemas(r: &mut Random) -> Vec<(Role, Vec<Kind>)> {
    let wide = r.one_in(20);
    (0..1 + r.below(5)).map(|at| (Role::State, schema(r, wide && at == 0))).collect()
}

fn session(r: &mut Random, case: &mut Out, most_hours: u64, schemas: &[(Role, Vec<Kind>)], large: bool) -> io::Result<(i32, Vec<JournalHour>)> {
    let mut tables: Vec<Made> = schemas.iter().enumerate().map(|(at, (role, kinds))| Made { role: *role, kinds: kinds.clone(), rows: BTreeMap::new(), order: Vec::new(), next_key: 0, read: Vec::new(), large: large && at == 0, halved: None }).collect();
    let kinds: Vec<Vec<Kind>> = tables.iter().map(|table| table.kinds.clone()).collect();
    let columns: Vec<usize> = kinds.iter().map(Vec::len).collect();
    let mut writers = kinds.iter().map(|kinds| TableWriter::new(kinds)).collect::<io::Result<Vec<_>>>()?;
    let mut dictionary = Dictionary::new();
    let first = r.below(5_000) as i32 - 1_000;
    let hours = 2 + r.below(most_hours);
    case.u32(tables.len());
    for kinds in &kinds { case.u32(kinds.len()); for &kind in kinds { case.u8(kind as u8) } }
    case.u32(hours as usize);
    case.i32(first);
    let mut written = Vec::new();
    for at in 0..hours as i32 {
        let hour = first + at;
        let (mut prepared, mut evidences) = (Vec::new(), Vec::new());
        for (table, writer) in tables.iter_mut().zip(&mut writers) {
            let (given, evidence) = hour_of(table, writer, &mut dictionary, r, case)?;
            prepared.push(given);
            evidences.push(evidence);
        }
        let statuses: Vec<Status> = evidences.iter().map(|evidence| evidence.status).collect();
        let mut read = vec![0_u64; tables.len().div_ceil(64)];
        let mut samples = Vec::new();
        for (table, evidence) in evidences.iter().enumerate() {
            read[table / 64] |= u64::from(evidence.read) << (table % 64);
            match evidence.sample { Sample::FromReadBit => {} Sample::Reset => samples.push((table, None)), Sample::Carried(hour) => samples.push((table, Some(hour))) }
        }
        let header = ManifestHeader { branch: r.wide(), hour, flags: if samples.is_empty() { 0 } else { SAMPLES }, total_ns: r.wide(), pool_bytes: r.wide(), dropped_frames: r.below(3) };
        for value in [header.branch, header.total_ns, header.pool_bytes, header.dropped_frames] { case.u64(value) }
        let mut sections = Vec::new();
        for (table, prepared) in prepared.iter().enumerate() {
            if let Some(Prepared { section: Some(bytes), columns, ops, .. }) = prepared { sections.push((table, bytes.clone(), columns.clone(), *ops)) }
        }
        let refs: Vec<SectionRef<'_>> = sections.iter().map(|(table, bytes, columns, ops)| SectionRef { table: *table, bytes: bytes.len() as u64, columns, ops: *ops }).collect();
        let appended = dictionary.take_appended_range();
        let manifest = Manifest::write_parts(header, appended.map(|id| dictionary.get(id).unwrap()), &statuses, &read, &samples, &refs, &columns)?;
        let mut held = Out::default();
        for ((writer, prepared), evidence) in writers.iter_mut().zip(prepared).zip(evidences) {
            writer.commit(prepared, evidence, hour)?;
            told(writer, shows_rows(at as usize, hours as usize), &mut held)?;
        }
        written.push(JournalHour { manifest, sections: sections.into_iter().map(|(table, bytes, ..)| (table, bytes)).collect(), told: held.0 });
    }
    HELD.fetch_add(writers.iter().map(TableWriter::held_bytes).sum(), std::sync::atomic::Ordering::Relaxed);
    Ok((first, written))
}

fn put_journal(out: &mut Out, hours: &[JournalHour]) {
    for hour in hours {
        out.bytes(&hour.manifest);
        out.u32(hour.sections.len());
        for (table, bytes) in &hour.sections { out.u32(*table); out.bytes(bytes) }
        out.0.extend_from_slice(&hour.told);
    }
}

mod records {
    use super::{Out, Random};
    use std::io;
    use replay_data::{codec::Decoder, format::FormatVersion};
    use replay_recording::{branches::*, command_packet::*, control::ControlRecord, identity::*, records::*};

    fn say(out: &mut Vec<u8>, line: &str) { out.extend_from_slice(line.as_bytes()); out.push(b'\n') }

    fn word(r: &mut Random) -> String {
        const WORDS: [&str; 8] = ["ugc_12", "dlc001", "Better Mechanics", "\u{44f}\u{437}\u{44b}\u{43a}", "a, b", "1.17.2", "x", "map \"new\""];
        format!("{}{}", WORDS[r.below(8) as usize], r.below(30))
    }

    fn hash(r: &mut Random) -> [u8; 32] { std::array::from_fn(|_| r.next() as u8) }

    fn some(ids: &[String], of: u64, r: &mut Random) -> Vec<String> { ids.iter().filter(|_| r.one_in(of)).cloned().collect() }

    fn identity(r: &mut Random) -> Identity {
        let dlc: Vec<Dlc> = (0..r.below(5)).map(|at| Dlc { id: format!("dlc{at:03}"), hash: hash(r), declared_checksum: r.one_in(2).then(|| word(r)) }).collect();
        let mods: Vec<Mod> = (0..r.below(6)).map(|at| Mod { id: format!("ugc_{at}{}", r.below(9)), display_name: word(r), declared_version: if r.one_in(3) { String::new() } else { word(r) }, hash: hash(r) }).collect();
        let layers = Roster { dlc: dlc.iter().map(|layer| layer.id.clone()).collect(), mods: mods.iter().map(|layer| layer.id.clone()).collect() };
        let other = |r: &mut Random| Roster { dlc: some(&layers.dlc, 2, r), mods: some(&layers.mods, 2, r) };
        let verification = match r.below(4) {
            0 => Verification::Unchecked,
            1 => Verification::Verified { launcher: layers.clone(), memory: layers.clone() },
            2 => Verification::Unverified { reason: word(r), launcher: other(r), memory: other(r) },
            _ => {
                let absent = Roster { dlc: some(&layers.dlc, 4, r), mods: some(&layers.mods, 4, r) };
                let left = |all: &[String], gone: &[String]| -> Vec<String> { all.iter().filter(|id| !gone.contains(id)).cloned().collect() };
                let unproven = Roster { dlc: some(&left(&layers.dlc, &absent.dlc), 3, r), mods: some(&left(&layers.mods, &absent.mods), 3, r) };
                let shadowed = Roster { dlc: some(&unproven.dlc, 2, r), mods: some(&unproven.mods, 2, r) };
                let mut order = if r.one_in(2) { Roster { dlc: left(&layers.dlc, &absent.dlc), mods: left(&layers.mods, &absent.mods) } } else { Roster::default() };
                order.mods.reverse();
                Verification::Partial { reason: word(r), launcher: other(r), memory: other(r), loaded: Loaded { unproven, absent, order, shadowed } }
            }
        };
        Identity { game_version: word(r), exe_hash: hash(r), exe_size: 1 + r.wide() / 2, vanilla_hash: hash(r), dlc, mods, coverage_policy: r.wide() as u32, language: word(r), recorder_version: word(r), collector_hash: hash(r), verification }
    }

    fn session(r: &mut Random) -> SessionStart {
        SessionStart {
            id: r.wide(), process_id: r.wide() as u32, process_start_time: r.wide(), qpc_frequency: 1 + r.below(10_000_000),
            sample_boundary: if r.one_in(2) { SampleBoundary::AfterHourlyUpdate } else { SampleBoundary::EndOfHour },
            capture_mode: if r.one_in(2) { CaptureMode::Full } else { CaptureMode::Map }, identity: identity(r),
        }
    }

    fn hour(r: &mut Random) -> i32 { if r.one_in(9) { r.wide() as i32 } else { r.below(90_000) as i32 } }

    fn branch(r: &mut Random) -> BranchStart {
        let id = r.wide();
        let loaded_hour = r.one_in(2).then(|| hour(r));
        let parent = match loaded_hour { Some(hour) if r.one_in(2) => Parentage::Probable { branch: id.wrapping_add(1), hour }, _ => Parentage::Unknown };
        let reason = [BranchReason::SessionStart, BranchReason::LoadSignal, BranchReason::HourDiscontinuity][r.below(3) as usize];
        BranchStart { id, session: r.wide(), loaded_hour, first_hour: hour(r), parent, reason }
    }

    fn gap(r: &mut Random) -> Gap { let first = r.below(5_000) as i32; Gap { branch: r.wide(), first_hour: first, last_hour: first + r.below(90) as i32, reason: word(r) } }

    const CATEGORIES: [Category; 19] = [Category::Other, Category::Army, Category::BattlePlans, Category::Navy, Category::Air, Category::Production, Category::Construction, Category::Research, Category::Politics,
        Category::Diplomacy, Category::Intelligence, Category::Logistics, Category::Deployment, Category::Equipment, Category::Selection, Category::Interface, Category::Session, Category::Automatic, Category::System];

    fn batch(from: u64, to: u64, r: &mut Random) -> Batch {
        let size = match r.below(6) { 0 => 0, 1 => 400, _ => 12 };
        let ids: Vec<u64> = (0..1 + r.below(4)).map(|_| r.wide()).collect();
        let who = |r: &mut Random| ids[r.below(ids.len() as u64) as usize];
        let player = |r: &mut Random, actor: u64| if r.one_in(3) { actor as i32 } else { r.wide() as i32 };
        let times = |r: &mut Random, count: u64| -> Vec<u64> { let mut times: Vec<u64> = (0..count).map(|_| from + r.below(to - from + 1)).collect(); times.sort_unstable(); times };
        let alike = r.one_in(3);
        let start = hour(r);
        let count = r.below(size + 1);
        let events: Vec<Event> = times(r, count).into_iter().enumerate().map(|(at, qpc)| {
            let actor = if alike { ids[0] } else { who(r) };
            Event {
                qpc, hour: if r.one_in(50) { hour(r) } else { start.saturating_add(at as i32 / 3) }, actor, player: player(r, actor), kind: r.below(9) as u32,
                command_country: match r.below(3) { 0 => None, 1 => Some(r.wide() as u32), _ => Some(actor as u32) },
                origin: [Origin::Unresolved, Origin::PlayerOrder, Origin::AutonomousCountry][if alike { 1 } else { r.below(3) as usize }], sequence: if r.one_in(30) { r.wide() as u32 } else { at as u32 }, paused: r.one_in(2),
            }
        }).collect();
        let count = r.below(size / 4 + 2);
        let edges = times(r, count * 2);
        let spans = edges.chunks_exact(2).enumerate().map(|(at, edge)| Span { from_qpc: edge[0], to_qpc: edge[1], complete: !r.one_in(5), hour: start.saturating_add(at as i32), paused: r.one_in(4), speed: Some(r.below(5) as i32) }).collect();
        let count = r.below(size / 6 + 2);
        let clock = times(r, count).into_iter().map(|qpc| { let actor = who(r); ClockAction { qpc, control: if r.one_in(2) { Control::Pause } else { Control::Speed }, actor, player: player(r, actor), kind: r.below(9) as u32 } }).collect();
        Batch {
            kinds: (0..r.below(6)).map(|at| Kind { id: at as u32, token: r.wide() as u32, name: if r.one_in(5) { "CPostHotJoinCommand".into() } else { word(r) }, category: CATEGORIES[r.below(19) as usize] }).collect(),
            actors: (0..r.below(4)).map(|_| Actor { id: who(r), player: r.wide() as i32, country: r.wide() as u32, since_qpc: r.wide(), at_qpc: r.wide(), name: if r.one_in(4) { vec![255, 7] } else { word(r).into_bytes() }, tag: b"GER".to_vec() }).collect(),
            departures: (0..r.below(3)).map(|_| (who(r), r.wide())).collect(),
            events, spans, clock,
        }
    }

    fn varint(out: &mut Vec<u8>, mut value: u64) { while value >= 0x80 { out.push(value as u8 | 0x80); value >>= 7 } out.push(value as u8) }

    fn field(out: &mut Vec<u8>, bytes: &[u8]) { out.extend_from_slice(&(bytes.len() as u32).to_le_bytes()); out.extend_from_slice(bytes) }

    fn head(batch: &Batch, platform: Option<&dyn Fn(&Actor) -> Vec<u8>>) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(batch.kinds.len() as u32).to_le_bytes());
        for kind in &batch.kinds { varint(&mut out, kind.id.into()); varint(&mut out, kind.token.into()); out.push(kind.category as u8); field(&mut out, kind.name.as_bytes()) }
        out.extend_from_slice(&(batch.actors.len() as u32).to_le_bytes());
        for actor in &batch.actors {
            varint(&mut out, actor.id);
            varint(&mut out, ((i64::from(actor.player) << 1) ^ (i64::from(actor.player) >> 63)) as u64);
            varint(&mut out, actor.country.into());
            varint(&mut out, actor.since_qpc);
            varint(&mut out, actor.at_qpc);
            field(&mut out, &platform.map_or(Vec::new(), |platform| platform(actor)));
            field(&mut out, &actor.name);
            field(&mut out, &actor.tag);
        }
        out
    }

    fn earlier(batch: &Batch, from: u64, to: u64, named: bool, r: &mut Random) -> io::Result<Vec<u8>> {
        let mut plain = batch.clone();
        plain.clock.clear();
        for span in &mut plain.spans { span.speed = Some(0) }
        let packet = Packet::pack(1, 1, 1, 1, from, to, 0, &plain)?;
        let mut wire = Vec::new();
        ControlRecord::PlayerCommands { session: 0, packet: Box::new(packet) }.encode(&mut wire)?;
        let mut input = Decoder::new(&wire[9..]);
        for _ in 0..7 { input.varint()?; }
        input.u8()?;
        let packed = input.bool()?;
        let raw_length = input.varint()? as usize;
        let length = input.varint()? as usize;
        let data = input.take(length)?;
        let raw = if packed { let mut raw = Vec::with_capacity(raw_length); engine_allocation::zstd::Decompressor::new()?.decompress_append(data, &mut raw).map_err(|_| io::Error::other("unpack"))?; raw } else { data.to_vec() };
        let known = head(&plain, None);
        assert!(raw.starts_with(&known), "the head of a batch");
        let tail = if plain.spans.is_empty() { 4 } else { 6 };
        let platform = |actor: &Actor| if actor.id % 2 == 0 { actor.name.clone() } else { b"platform".to_vec() };
        let mut out = head(&plain, if named { Some(&platform) } else { None });
        out.extend_from_slice(&raw[known.len()..raw.len() - tail]);
        let _ = r;
        Ok(out)
    }

    fn commands(r: &mut Random) -> io::Result<Vec<u8>> {
        let from = r.below(1 << 50);
        let to = from + r.below(1 << 30);
        let batch = batch(from, to, r);
        let branch_start = branch(r);
        let phase = r.one_in(3).then(|| Phase {
            start: branch_start.clone(), campaign: *b"01234567-89ab-CDEF-0123-456789abcdef", qpc: 1 + r.wide() / 2, hour: branch_start.first_hour.saturating_add(r.below(9) as i32), load_signal: r.below(3) as i64 - 1,
        });
        let id = phase.as_ref().map_or_else(|| r.wide(), |phase| phase.start.id);
        let mut out = Vec::new();
        if r.one_in(3) {
            let named = r.one_in(2);
            let raw = earlier(&batch, from, to, named, r)?;
            out.push(9);
            out.extend_from_slice(&r.wide().to_le_bytes());
            for value in [id, 1 + r.below(99), 1 + r.below(99), r.wide(), from, to - from, r.below(3)] { varint(&mut out, value) }
            out.push(0);
            let mut packed = Vec::with_capacity(engine_allocation::zstd::bound(raw.len()));
            engine_allocation::zstd::Compressor::new(1)?.compress_append(&raw, &mut packed).map_err(|_| io::Error::other("pack"))?;
            let packs = r.one_in(2);
            out.push(packs.into());
            varint(&mut out, raw.len() as u64);
            let data = if packs { packed } else { raw };
            varint(&mut out, data.len() as u64);
            out.extend_from_slice(&data);
            return Ok(out);
        }
        let mut packet = Packet::pack(id, 1 + r.below(99), 1 + r.below(99), r.wide(), from, to, r.below(3), &batch)?;
        packet.phase = phase;
        ControlRecord::PlayerCommands { session: r.wide(), packet: Box::new(packet) }.encode(&mut out)?;
        Ok(out)
    }

    fn control(r: &mut Random) -> ControlRecord {
        let session = r.wide();
        match r.below(5) {
            0 => ControlRecord::Detach { session, last_hour: r.one_in(2).then(|| hour(r)) },
            1 => ControlRecord::ClockWitness { session, qpc: r.wide(), hour: hour(r), load_signal: r.one_in(2).then(|| r.wide() as i64) },
            2 => ControlRecord::GapSummary { session, dropped_frames: 1 + r.below(9), reason: word(r) },
            3 => ControlRecord::Partial { session, reason: word(r), failed_hour: r.one_in(2).then(|| hour(r)) },
            _ => { let after_hour = r.below(9_000) as i32; ControlRecord::EventLoss { session, branch: r.wide(), after_hour, hour: after_hour + 1 + r.below(50) as i32 } }
        }
    }

    fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
    fn maybe<T: std::fmt::Display>(value: Option<T>) -> String { value.map_or("-".into(), |value| value.to_string()) }
    fn roster(roster: &Roster) -> String { format!("[{}|{}]", roster.dlc.join(","), roster.mods.join(",")) }

    fn told_identity(identity: &Identity) -> String {
        let dlc: Vec<String> = identity.dlc.iter().map(|layer| format!("{}~{}~{}", layer.id, hex(&layer.hash), layer.declared_checksum.as_deref().unwrap_or("-"))).collect();
        let mods: Vec<String> = identity.mods.iter().map(|layer| format!("{}~{}~{}~{}", layer.id, layer.display_name, layer.declared_version, hex(&layer.hash))).collect();
        let verification = match &identity.verification {
            Verification::Unchecked => "unchecked".to_owned(),
            Verification::Verified { launcher, memory } => format!("verified {} {}", roster(launcher), roster(memory)),
            Verification::Unverified { reason, launcher, memory } => format!("unverified {reason} {} {}", roster(launcher), roster(memory)),
            Verification::Partial { reason, launcher, memory, loaded } => format!("partial {reason} {} {} {} {} {} {}", roster(launcher), roster(memory), roster(&loaded.unproven), roster(&loaded.absent), roster(&loaded.order), roster(&loaded.shadowed)),
        };
        format!("{} {} {} {} dlc {} mods {} {} {} {} {} {verification}", identity.game_version, hex(&identity.exe_hash), identity.exe_size, hex(&identity.vanilla_hash), dlc.join(" "), mods.join(" "),
            identity.coverage_policy, identity.language, identity.recorder_version, hex(&identity.collector_hash))
    }

    fn told_branch(start: &BranchStart) -> String {
        let parent = match start.parent { Parentage::Unknown => "-".to_owned(), Parentage::Probable { branch, hour } => format!("{branch}@{hour}") };
        let reason = match start.reason { BranchReason::SessionStart => "session", BranchReason::LoadSignal => "load", BranchReason::HourDiscontinuity => "jump" };
        format!("branch {} of {} loaded {} first {} parent {parent} {reason}", start.id, start.session, maybe(start.loaded_hour), start.first_hour)
    }

    fn told_batch(batch: &Batch, out: &mut Vec<u8>) {
        for kind in &batch.kinds { say(out, &format!("  kind {} {} {} {} {}{}", kind.id, kind.token, kind.name, kind.category as u8, u8::from(kind.category.counted()), u8::from(kind.is_hotjoin()))) }
        for actor in &batch.actors { say(out, &format!("  actor {} {} {} {} {} {} {}", actor.id, actor.player, actor.country, actor.since_qpc, actor.at_qpc, hex(&actor.name), hex(&actor.tag))) }
        for (actor, qpc) in &batch.departures { say(out, &format!("  left {actor} {qpc}")) }
        for e in &batch.events { say(out, &format!("  event {} {} {} {} {} {} {} {} {}", e.qpc, e.hour, e.actor, e.player, e.kind, maybe(e.command_country), e.origin as u8, e.sequence, u8::from(e.paused))) }
        for s in &batch.spans { say(out, &format!("  span {} {} {} {} {} {}", s.from_qpc, s.to_qpc, u8::from(s.complete), s.hour, u8::from(s.paused), maybe(s.speed))) }
        for a in &batch.clock { say(out, &format!("  clock {} {} {} {} {}", a.qpc, a.control as u8, a.actor, a.player, a.kind)) }
    }

    fn told_control(control: &ControlRecord, out: &mut Vec<u8>) {
        let line = match control {
            ControlRecord::PlayerCommands { packet: p, .. } => {
                let phase = p.phase.as_ref().map_or("-".to_owned(), |phase| format!("({}) {} {} {} {}", told_branch(&phase.start), String::from_utf8_lossy(&phase.campaign), phase.qpc, phase.hour, maybe(phase.load_marker())));
                format!("commands {} {} {} {} {} {} {} {} phase {phase}", u8::from(p.layout() == Layout::Clock), p.branch, p.capture, p.world, p.ordinal, p.from_qpc, p.to_qpc, p.lost)
            }
            ControlRecord::Detach { last_hour, .. } => format!("detach {}", maybe(*last_hour)),
            ControlRecord::ClockWitness { qpc, hour, load_signal, .. } => format!("clock {qpc} {hour} {}", maybe(*load_signal)),
            ControlRecord::GapSummary { dropped_frames, reason, .. } => format!("gaps {dropped_frames} {reason}"),
            ControlRecord::Partial { reason, failed_hour, .. } => format!("partial {reason} {}", maybe(*failed_hour)),
            ControlRecord::EventLoss { branch, after_hour, hour, .. } => format!("loss {branch} {after_hour} {hour}"),
        };
        say(out, &format!(" {} {line}", control.session()));
        if let ControlRecord::PlayerCommands { packet, .. } = control {
            match packet.unpack() { Ok(batch) => told_batch(&batch, out), Err(error) => say(out, &format!("  refused: {error}")) }
        }
    }

    fn told(records: &Records, out: &mut Vec<u8>) {
        for s in &records.sessions { say(out, &format!(" session {} {} {} {} {} {} {}", s.id, s.process_id, s.process_start_time, s.qpc_frequency, s.sample_boundary.byte(), s.capture_mode.byte(), told_identity(&s.identity))) }
        for start in &records.branches { say(out, &format!(" {}", told_branch(start))) }
        for gap in &records.gaps { say(out, &format!(" gap {} {} {} {}", gap.branch, gap.first_hour, gap.last_hour, gap.reason)) }
        for control in &records.controls { told_control(control, out) }
        for note in &records.notes { say(out, &format!(" note {} {} {} {}", maybe(note.session), note.segment, note.valid_bytes, note.reason)) }
        for c in &records.cursors { say(out, &format!(" cursor {} {} {} {} {}", c.source, c.capture, c.session, c.segments, u8::from(c.finished))) }
        for s in &records.stops { say(out, &format!(" stop {} {} {} {} {}", s.spool, s.capture, s.branch, maybe(s.last_hour), s.reason)) }
    }

    fn list(out: &mut Vec<u8>, items: &[Vec<u8>]) { out.extend_from_slice(&(items.len() as u32).to_le_bytes()); for item in items { field(out, item) } }

    pub fn compare(r: &mut Random, case: &mut Out, out: &mut Vec<u8>, number: u64) -> io::Result<()> {
        let few = |r: &mut Random| r.below(3);
        let coded = |encode: &mut dyn FnMut(&mut Vec<u8>) -> io::Result<()>| -> io::Result<Vec<u8>> { let mut out = Vec::new(); encode(&mut out)?; Ok(out) };
        let mut wire = Records::default().encode(FormatVersion::CURRENT)?[..6].to_vec();
        let sessions = (0..few(r)).map(|_| { let item = session(r); coded(&mut |out| item.encode(out)) }).collect::<io::Result<Vec<_>>>()?;
        let branches = (0..few(r)).map(|_| { let item = branch(r); coded(&mut |out| item.encode(out)) }).collect::<io::Result<Vec<_>>>()?;
        let gaps = (0..few(r)).map(|_| { let item = gap(r); coded(&mut |out| item.encode(out)) }).collect::<io::Result<Vec<_>>>()?;
        let controls = (0..r.below(5)).map(|_| if r.one_in(2) { commands(r) } else { let item = control(r); coded(&mut |out| item.encode(out)) }).collect::<io::Result<Vec<_>>>()?;
        for items in [&sessions, &branches, &gaps, &controls] { list(&mut wire, items) }
        let rest = Records {
            notes: (0..few(r)).map(|_| RecoveryNote { session: r.one_in(2).then(|| r.wide()), segment: r.wide() as u32, valid_bytes: r.wide(), reason: word(r) }).collect(),
            cursors: (0..few(r)).map(|_| Cursor { source: word(r), capture: r.wide() as u32, session: r.wide(), segments: r.wide() as u32, finished: r.one_in(2) }).collect(),
            stops: (0..few(r)).map(|_| CaptureStop { spool: word(r), capture: r.wide() as u32, branch: r.wide(), last_hour: r.one_in(2).then(|| hour(r)), reason: word(r) }).collect(),
            ..Records::default()
        }.encode(FormatVersion::CURRENT)?;
        wire.extend_from_slice(&rest[6 + 4 * 4..]);
        if r.one_in(2) {
            for _ in 0..1 + r.below(2) {
                let whole = wire.len() as u64;
                let at = if r.one_in(2) { r.below(whole) } else { (6 + r.below(whole.min(400))).min(whole - 1) } as usize;
                match r.below(6) { 0 => wire.truncate(at.max(1)), 1 => wire.insert(at, r.next() as u8), 2 => { wire.remove(at); } 3 => wire[at] ^= 1 << r.below(8), 4 => wire[at] = r.below(5) as u8, _ => wire[at] = 0xff }
            }
        }
        case.bytes(&wire);
        say(out, &format!("records {number}"));
        let mut records = Records::default();
        match records.decode_into(&wire) {
            Err(error) => say(out, &format!("refused: {error}")),
            Ok(()) => {
                told(&records, out);
                match records.encode(FormatVersion::CURRENT) { Ok(bytes) => say(out, &format!("written {} {}", bytes.len(), hex(&bytes))), Err(error) => say(out, &format!("not written: {error}")) }
                for control in &records.controls {
                    let ControlRecord::PlayerCommands { packet: p, .. } = control else { continue };
                    let Ok(batch) = p.unpack() else { continue };
                    let again = Packet::pack(p.branch, p.capture, p.world, p.ordinal, p.from_qpc, p.to_qpc, p.lost, &batch).and_then(|packet| {
                        let mut bytes = Vec::new();
                        ControlRecord::PlayerCommands { session: 5, packet: Box::new(packet) }.encode(&mut bytes)?;
                        Ok(bytes)
                    });
                    match again { Ok(bytes) => say(out, &format!("packed {}", hex(&bytes))), Err(error) => say(out, &format!("not packed: {error}")) }
                }
            }
        }
        Ok(())
    }

    pub fn follow(r: &mut Random, case: &mut Out, out: &mut Vec<u8>, number: u64) -> io::Result<()> {
        say(out, &format!("campaign {number}"));
        let mut tracker = BranchTracker::new();
        let mut hour = 100;
        let mut signal = 7;
        let steps = 20 + r.below(200);
        case.u32(steps as usize);
        let mut session = 0;
        let mut branches = vec![1_u64, 2];
        let mut queued: Vec<(u64, i32)> = Vec::new();
        let result = |answer: io::Result<String>| match answer { Ok(answer) => answer, Err(error) => format!("refused: {error}") };
        for step in 0..steps {
            let any = branches[r.below(branches.len() as u64) as usize];
            let near = hour - r.below(6) as i32;
            let what = if step < 6 && r.one_in(2) { 0 } else if step < 9 { 1 + r.below(2) } else { 1 + r.below(12) };
            case.u8(what as u8);
            let answer = match what {
                0 => {
                    let mut start = branch(r);
                    start.id = r.below(9);
                    start.session = r.below(4);
                    start.first_hour = 80 + r.below(20) as i32;
                    if let Parentage::Probable { branch, .. } = &mut start.parent { *branch = r.below(9) }
                    let hours: Vec<i32> = { let mut at = start.first_hour - i32::from(r.one_in(9)); (0..r.below(20)).map(|_| { at += r.below(4) as i32 + i32::from(!r.one_in(20)); at }).collect() };
                    case.u64(start.id); case.u64(start.session); case.option(start.loaded_hour); case.i32(start.first_hour);
                    match start.parent { Parentage::Unknown => case.u8(0), Parentage::Probable { branch, hour } => { case.u8(1); case.u64(branch); case.i32(hour) } }
                    case.u32(hours.len());
                    for &hour in &hours { case.i32(hour) }
                    start.reason = BranchReason::LoadSignal;
                    branches.push(start.id);
                    result(tracker.seed_recorded_branch(start, hours).map(|()| "seeded".into()))
                }
                1 => { session += u64::from(!r.one_in(6)); let id = session + 1; case.u64(id); result(tracker.begin_session(id).map(|()| "begun".into())) }
                2 => {
                    let (id, how) = (r.below(5), r.below(3));
                    let at = 80 + r.below(60) as i32;
                    let at = tracker.recorded_hours(any).and_then(|hours| hours.last().copied()).filter(|_| r.one_in(2)).unwrap_or(at);
                    case.u8(how as u8); case.u64(id); case.u64(any); case.i32(at); case.u64(signal);
                    result(match how { 0 => tracker.resume_session(id, any, at, Some(signal as i64)), 1 => tracker.resume_observation(id, any, at, Some(signal as i64)), _ => tracker.resume_commands(id, any, at, Some(signal as i64)) }.map(|()| { hour = at; "resumed".into() }))
                }
                3..=6 => {
                    let missing = if r.one_in(5) { 1 + r.below(5) as i32 } else { 0 };
                    let mut loaded = None;
                    if r.one_in(9) {
                        let near = if queued.is_empty() || r.one_in(2) { near } else { queued[r.below(queued.len() as u64) as usize].1 };
                        signal += 1;
                        loaded = Some(near);
                        hour = near;
                    }
                    if r.one_in(25) { hour += 9 }
                    let first = hour + 1;
                    hour += 1 + missing;
                    if r.one_in(12) { hour -= 1 }
                    let mut gaps = Vec::new();
                    if missing > 0 && !r.one_in(4) {
                        let middle = first + r.below(missing as u64) as i32;
                        let branch = if r.one_in(9) { any } else { tracker.current_branch().unwrap_or(any) };
                        gaps.push(Gap { branch, first_hour: middle, last_hour: first + missing - 1, reason: "lost".into() });
                        if middle > first { gaps.push(Gap { branch, first_hour: first, last_hour: middle - i32::from(!r.one_in(5)), reason: if r.one_in(30) { " ".into() } else { "held".into() } }) }
                    }
                    let seen = (!r.one_in(8)).then_some(signal as i64);
                    case.option(loaded); case.i32(hour); case.u8(seen.is_some().into()); case.u64(signal);
                    case.u32(gaps.len());
                    for gap in &gaps { case.u64(gap.branch); case.i32(gap.first_hour); case.i32(gap.last_hour); case.bytes(gap.reason.as_bytes()) }
                    result(tracker.observe(loaded, hour, seen, &gaps).map(|seen| { if !branches.contains(&seen.branch) { branches.push(seen.branch) } format!("{} {}", seen.branch, seen.start.map_or("-".into(), |start| told_branch(&start))) }))
                }
                7 => { let at = if r.one_in(3) { near } else { hour }; case.i32(at); case.u64(signal); result(tracker.observe_commands(at, Some(signal as i64)).map(|seen| format!("{} {}", seen.branch, seen.start.map_or("-".into(), |start| told_branch(&start))))) }
                8 => { case.i32(near); if r.one_in(3) { case.u8(1); tracker.world_changed(); "other world".into() } else { case.u8(0); result(tracker.past_commands(near).map(|id| format!("past {id}"))) } }
                9 | 10 => { let branch = tracker.current_branch().filter(|_| !r.one_in(4)).unwrap_or(any); case.u64(branch); case.i32(near); result(tracker.record_hour(branch, near).map(|()| "recorded".into())) }
                11 => { let branch = tracker.current_branch().filter(|_| !r.one_in(4)).unwrap_or(any); case.u64(branch); case.i32(near); result(tracker.admit_hour(branch, near).map(|()| { queued.push((branch, near)); "queued".into() })) }
                _ => {
                    let branch = tracker.current_branch().filter(|_| !r.one_in(4)).unwrap_or(any);
                    let (branch, near) = if queued.is_empty() || r.one_in(3) { (branch, near) } else { queued.swap_remove(r.below(queued.len() as u64) as usize) };
                    case.u64(branch); case.i32(near); result(tracker.lose_hour(branch, near).map(|()| "lost".into())) }
            };
            let last = tracker.last_observation().map_or("-".to_owned(), |(branch, hour)| format!("{branch}@{hour}"));
            say(out, &format!("{what} {answer} last {last} signal {} earliest {}", maybe(tracker.last_load_signal()), maybe(tracker.first_recorded_hour())));
        }
        for start in tracker.branches() {
            let hours: Vec<String> = tracker.recorded_hours(start.id).unwrap().iter().map(i32::to_string).collect();
            say(out, &format!("{} hours {}", told_branch(tracker.branch_start(start.id).unwrap()), hours.join(" ")));
        }
        Ok(())
    }
}

mod kept {
    use super::*;
    use recording_format::{Field as Place, Hour, OwnedCell, RecordingFile, Shape, Standing, scan};
    use replay_data::{codec::Decoder, rows::{Field, List, Opaque, TableId, TableRows}};

    struct Hours { kinds: Vec<Vec<Kind>>, logs: Vec<bool>, first: i32, hours: Vec<Vec<Option<Rows>>> }

    pub fn write(command: &str, from: &Path, count: usize, folder: &Path) -> io::Result<()> {
        let mut r = Random(77);
        let (mut asked, mut wrote, mut taken, mut held) = (Out::default(), Out::default(), Out::default(), Vec::new());
        let sets = if command == "grown" { grown(from, count)? } else { vec![recorded(from, count)?] };
        asked.u32(sets.len());
        taken.u32(sets.len());
        for (at, set) in sets.iter().enumerate() {
            let hours = journal(set, &mut asked, &mut r)?;
            put_journal(&mut wrote, &hours);
            store::given(&store::journal_only(set.kinds.clone(), &set.logs), &[(set.first, hours)], &mut r, &mut taken, &mut held, at as u64, false, if command == "grown" { 2 } else { 12 })?;
        }
        let name = from.file_stem().and_then(|name| name.to_str()).unwrap_or(command);
        save(folder, &format!("{command}-writer-{name}"), asked, wrote)?;
        save(folder, &format!("{command}-store-{name}"), taken, Out(held))
    }

    fn journal(set: &Hours, case: &mut Out, r: &mut Random) -> io::Result<Vec<JournalHour>> {
        let mut writers = set.kinds.iter().map(|kinds| TableWriter::new(kinds)).collect::<io::Result<Vec<_>>>()?;
        let columns: Vec<usize> = set.kinds.iter().map(Vec::len).collect();
        let mut dictionary = Dictionary::new();
        case.u32(set.kinds.len());
        for kinds in &set.kinds { case.u32(kinds.len()); for &kind in kinds { case.u8(kind as u8) } }
        case.u32(set.hours.len());
        case.i32(set.first);
        let empty = Rows::new();
        let mut written = Vec::new();
        for (at, tables) in set.hours.iter().enumerate() {
            let hour = set.first + at as i32;
            let mut read = vec![0_u64; tables.len().div_ceil(64)];
            let (mut statuses, mut prepared) = (Vec::new(), Vec::new());
            for (table, rows) in tables.iter().enumerate() {
                case.u8(1);
                case.u8(0);
                read[table / 64] |= 1 << (table % 64);
                let Some(rows) = rows else { case.u8(1); statuses.push(Status::NotRecorded); prepared.push(None); continue };
                statuses.push(Status::Complete);
                let before = if at == 0 { &empty } else { set.hours[..at].iter().rev().find_map(|tables| tables[table].as_ref()).unwrap_or(&empty) };
                let whole = before.is_empty() || r.one_in(6);
                let removed: Vec<u128> = if whole { Vec::new() } else { before.keys().copied().filter(|key| !rows.contains_key(key)).collect() };
                let named: Vec<u128> = rows.iter().filter(|&(key, row)| whole || before.get(key) != Some(row)).map(|(&key, _)| key).collect();
                if named.is_empty() && removed.is_empty() && before.len() == rows.len() { case.u8(0); prepared.push(None); continue }
                case.u8(3);
                case.u8(if whole { 0 } else { 2 });
                if !whole { case.u32(removed.len()); for &key in &removed { case.key(key) } }
                case.u8(0);
                case.u8(0);
                case.u32(named.len());
                let kinds = &set.kinds[table];
                let mut batch = Batch::new();
                batch.begin(kinds, named.len())?;
                for key in named {
                    batch.key(key)?;
                    case.key(key);
                    for (column, (&kind, cell)) in kinds.iter().zip(&rows[&key]).enumerate() { cell.put(case); put_cell(&mut batch, column, kind, cell)?; }
                }
                prepared.push(Some(writers[table].prepare(&mut dictionary, if whole { Coverage::Complete } else { Coverage::Changes { removed: &removed } }, &batch)?));
            }
            let header = ManifestHeader { branch: 3, hour, flags: 0, total_ns: 5, pool_bytes: 7, dropped_frames: 0 };
            for value in [header.branch, header.total_ns, header.pool_bytes, header.dropped_frames] { case.u64(value) }
            let mut sections = Vec::new();
            for (table, prepared) in prepared.iter().enumerate() {
                if let Some(Prepared { section: Some(bytes), columns, ops, .. }) = prepared { sections.push((table, bytes.clone(), columns.clone(), *ops)) }
            }
            let refs: Vec<SectionRef<'_>> = sections.iter().map(|(table, bytes, columns, ops)| SectionRef { table: *table, bytes: bytes.len() as u64, columns, ops: *ops }).collect();
            let appended = dictionary.take_appended_range();
            let manifest = Manifest::write_parts(header, appended.map(|id| dictionary.get(id).unwrap()), &statuses, &read, &[], &refs, &columns)?;
            let mut held = Out::default();
            for ((writer, prepared), status) in writers.iter_mut().zip(prepared).zip(statuses) {
                writer.commit(prepared, Evidence { status, read: true, sample: Sample::FromReadBit }, hour)?;
                told(writer, shows_rows(at, set.hours.len()), &mut held)?;
            }
            written.push(JournalHour { manifest, sections: sections.into_iter().map(|(table, bytes, ..)| (table, bytes)).collect(), told: held.0 });
        }
        println!("writers: {} bytes held at the end", writers.iter().map(TableWriter::held_bytes).sum::<usize>());
        Ok(written)
    }

    fn list(items: impl Iterator<Item = u64>, width: usize) -> Held { Held::Bytes(items.flat_map(|item| item.to_le_bytes().into_iter().take(width)).collect()) }

    fn cell(field: Field<'_>) -> io::Result<Held> {
        let maybe = |bits: Option<u64>| bits.map_or(Held::Missing, Held::Number);
        Ok(match field {
            Field::Empty => return Err(io::Error::other("a field is missing")),
            Field::NotRecorded => Held::Unrecorded,
            Field::U8(value) => Held::Number(value.into()),
            Field::I8(value) => Held::Number(value as i64 as u64),
            Field::U16(value) => Held::Number(value.into()),
            Field::I16(value) => Held::Number(value as i64 as u64),
            Field::U32(value) => Held::Number(value.into()),
            Field::I32(value) => Held::Number(value as i64 as u64),
            Field::U64(value) => Held::Number(value),
            Field::I64(value) => Held::Number(value as u64),
            Field::Bool(value) => Held::Number(value.into()),
            Field::OptionalI32(value) => maybe(value.map(|value| value as i64 as u64)),
            Field::OptionalU32(value) => maybe(value.map(u64::from)),
            Field::OptionalI64(value) => maybe(value.map(|value| value as u64)),
            Field::OptionalU64(value) => maybe(value),
            Field::Bytes(bytes) => Held::Bytes(bytes.to_vec()),
            Field::U32List(List::Native(items)) => list(items.iter().map(|&item| item.into()), 4),
            Field::U64List(List::Native(items)) => list(items.iter().copied(), 8),
            Field::U32List(List::Encoded(bytes)) | Field::U64List(List::Encoded(bytes)) => Held::Bytes(bytes.to_vec()),
            Field::Opaque(Opaque::Encoded(bytes, _)) => Held::Bytes(bytes.to_vec()),
            Field::Opaque(Opaque::Native(value)) => { let mut bytes = Vec::new(); value.encode_value(&mut bytes)?; Held::Bytes(bytes) }
        })
    }

    fn rows_of(rows: &TableRows, columns: usize) -> io::Result<Rows> {
        rows.capture(|rows| {
            let mut all = Rows::new();
            for at in 0..rows.len() {
                let mut cells = vec![Held::Unrecorded; columns];
                rows.wire(at, &mut |column, field| { cells[column] = cell(field)?; Ok(()) })?;
                all.insert(rows.key(at), cells);
            }
            Ok(all)
        })
    }

    fn grown(folder: &Path, most: usize) -> io::Result<Vec<Hours>> {
        let kinds = recording_writer::spec::store_kinds();
        let mut sets = Vec::new();
        for table in TableId::ALL {
            let Ok(file) = std::fs::read(folder.join(format!("{table:?}.rows"))) else { continue };
            let mut input = Decoder::new(&file);
            let mut hours = Vec::new();
            while input.remaining() > 0 && hours.len() < most {
                for _ in 0..2 {
                    let count = input.u32()? as usize;
                    let bytes = input.bytes()?;
                    let rows = table.decode_rows(count, &mut Decoder::new(&bytes))?;
                    hours.push(vec![Some(rows_of(&rows, kinds[table.index()].len())?)]);
                }
                input.bytes()?;
                input.bytes()?;
            }
            sets.push(Hours { kinds: vec![kinds[table.index()].clone()], logs: vec![false], first: 40, hours });
        }
        Ok(sets)
    }

    fn held(kind: Kind, cell: &OwnedCell) -> Held {
        match cell {
            OwnedCell::Unrecorded | OwnedCell::Absent => Held::Unrecorded,
            OwnedCell::Missing(_) => Held::Missing,
            OwnedCell::Number(number) if matches!(kind, Kind::OptionalI32 | Kind::OptionalU32) && *number == recording_format::cell::OPTIONAL_NONE => Held::Missing,
            OwnedCell::Number(value) => Held::Number(number(kind, *value as u64)),
            OwnedCell::Bytes(bytes) if matches!(kind, Kind::OptionalI64 | Kind::OptionalU64) => if bytes.is_empty() { Held::Missing } else { Held::Number(u64::from_le_bytes(bytes[..8].try_into().unwrap())) },
            OwnedCell::Bytes(bytes) => Held::Bytes(bytes.clone()),
        }
    }

    fn recorded(path: &Path, count: usize) -> io::Result<Hours> {
        let file = RecordingFile::open(std::sync::Arc::new(std::fs::File::open(path)?))?;
        let run = file.runs().iter().max_by_key(|run| run.through - run.first).ok_or_else(|| io::Error::other("no run"))?.clone();
        let dir = file.run_dir(run.run)?;
        let tables = recording_writer::spec::recorded_tables(replay_data::scope::CaptureMode::Full);
        let kinds = recording_writer::spec::store_kinds();
        let logs: Vec<bool> = tables.iter().map(|table| table.spec.shape == Shape::Log).collect();
        let first = (run.through - count as Hour + 1).max(run.first);
        let mut hours: Vec<Vec<Option<Rows>>> = (first..=run.through).map(|_| Vec::new()).collect();
        for table in &tables {
            let kinds = &kinds[table.store];
            let Some(at) = dir.tables.iter().position(|held| held.spec.table == table.spec.table && held.spec.shape == table.spec.shape && held.spec.fields() == kinds.len()) else { for hour in &mut hours { hour.push(None) } continue };
            let dir_table = &dir.tables[at];
            let all = if logs[table.store] { scan::log_at(&file, &dir, at, run.through)? } else { Vec::new() };
            let keys = file.keys(dir_table)?;
            for hour in first..=run.through {
                let into = &mut hours[(hour - first) as usize];
                if !matches!(dir_table.standings.at(hour), Some(Standing::Complete | Standing::Truncated { .. })) { into.push(None); continue }
                let mut rows = Rows::new();
                if logs[table.store] {
                    for row in all.iter().filter(|row| row.born <= hour && row.born > hour - 6) { rows.insert(row.key, row.cells.iter().zip(kinds).map(|(cell, &kind)| held(kind, cell)).collect()); }
                } else {
                    let column = |field| -> io::Result<Vec<OwnedCell>> { Ok(match dir_table.spec.column(field) { Some(column) => scan::column_at(&file, &dir, at, column, hour)?.unwrap_or_default(), None => Vec::new() }) };
                    let alive = column(Place::Alive)?;
                    let live: Vec<usize> = (0..alive.len()).filter(|&ordinal| matches!(alive[ordinal], OwnedCell::Number(_))).collect();
                    let mut cells: Vec<Vec<Held>> = live.iter().map(|_| Vec::with_capacity(kinds.len())).collect();
                    for (field, &kind) in kinds.iter().enumerate() {
                        let column = column(Place::Value(field as u16))?;
                        for (row, &ordinal) in cells.iter_mut().zip(&live) { row.push(column.get(ordinal).map_or(Held::Unrecorded, |cell| held(kind, cell))) }
                    }
                    for (row, &ordinal) in cells.into_iter().zip(&live) { rows.insert(keys.key(ordinal as u32).unwrap(), row); }
                }
                into.push(Some(rows));
            }
        }
        Ok(Hours { kinds, logs, first, hours })
    }
}

mod store {
    use super::*;

    const TEXTS: u32 = 1 << 31;

    pub struct Asked { roles: Vec<Role>, kinds: Vec<Vec<Kind>>, keeps_last: Vec<bool>, freezes: Vec<bool>, previous: Vec<bool>, dropped: Vec<bool>, indexed: Vec<bool> }

    fn is_log(role: Role) -> bool { matches!(role, Role::Log | Role::OwnLog) }

    impl Asked {
        fn make(r: &mut Random) -> Self {
            let mut roles = vec![Role::State, Role::Log, Role::Own, Role::OwnLog, Role::Own];
            for _ in 0..r.below(4) { roles.push(match r.below(4) { 0 => Role::Log, 1 => Role::Own, _ => Role::State }) }
            let kinds: Vec<Vec<Kind>> = roles.iter().map(|_| { let wide = r.one_in(40); schema(r, wide) }).collect();
            let some = |r: &mut Random| -> Vec<bool> { roles.iter().map(|_| r.one_in(2)).collect() };
            let keeps_last = roles.iter().map(|role| *role == Role::State && r.one_in(2)).collect();
            Self { keeps_last, freezes: some(r), previous: some(r), dropped: some(r), indexed: some(r), roles, kinds }
        }

        fn put(&self, case: &mut Out) {
            case.u32(self.roles.len());
            for at in 0..self.roles.len() {
                case.u32(self.kinds[at].len());
                for &kind in &self.kinds[at] { case.u8(kind as u8) }
                for flag in [is_log(self.roles[at]), matches!(self.roles[at], Role::Own | Role::OwnLog), self.keeps_last[at], self.freezes[at], self.previous[at], self.dropped[at], self.indexed[at]] { case.u8(flag.into()) }
            }
        }

        fn store(&self) -> io::Result<Store> {
            let mut store = Store::new(self.kinds.clone(), self.keeps_last.clone());
            store.declare_logs(&self.roles.iter().map(|&role| is_log(role)).collect::<Vec<_>>())?;
            store.set_freezeable(self.freezes.clone());
            for at in 0..self.roles.len() {
                if self.previous[at] { store.keep_previous(at) }
                if self.dropped[at] { store.keep_dropped(at) }
            }
            Ok(store)
        }

        fn index(&self, store: &mut Store) { for at in 0..self.roles.len() { if self.indexed[at] { store.index(at) } } }

        fn journal(&self) -> Journal {
            let own: Vec<usize> = (0..self.roles.len()).filter(|&at| matches!(self.roles[at], Role::Own | Role::OwnLog)).collect();
            Journal::leaving(&own, Names { table: |table| format!("table {table}"), column: |table, column| format!("{table}/{column}") })
        }
    }

    fn say(out: &mut Vec<u8>, line: &str) { out.extend_from_slice(line.as_bytes()); out.push(b'\n') }

    fn fnv(bytes: &[u8]) -> u64 { bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)) }

    fn bytes_text(bytes: &[u8]) -> String { format!("[{}:{:x}]", bytes.len(), fnv(bytes)) }

    fn text(value: Value<'_>) -> String {
        match value {
            Value::Unrecorded => "?".into(),
            Value::Missing => "-".into(),
            Value::Number(bits) => format!("{}", bits as i64),
            Value::Text(id) => format!("#{id}"),
            Value::List(bytes) => bytes_text(bytes),
        }
    }

    fn list<T: std::fmt::Display>(items: impl IntoIterator<Item = T>) -> String { items.into_iter().map(|item| item.to_string()).collect::<Vec<_>>().join(" ") }

    fn status_text(status: Status) -> String {
        match status { Status::NotRecorded => "none".into(), Status::Complete => "complete".into(), Status::Truncated { missing } => format!("part-{missing}"), Status::Unavailable { reason } => format!("refused-{reason}") }
    }

    fn option(value: Option<i32>) -> String { value.map_or("-".into(), |value| value.to_string()) }

    fn dump(store: &mut Store, rows: bool, out: &mut Vec<u8>) {
        let mut said = String::new();
        writeln!(said, "hour {} first {} texts {} present {}", store.hour(), u8::from(store.first_of_run()), store.strings().next(), list(store.log().present())).unwrap();
        for at in 0..store.tables().len() {
            let state = store.table_state(at).unwrap();
            let last = match state.last() { None => "never".to_owned(), Some(Last::Held(hour)) => format!("read-{}", option(*hour)), Some(Last::Apart(kept, hour)) => format!("apart-{}-{}", option(*hour), option(kept.sampled_at())) };
            writeln!(said, "t{at} {} at {} read {} view {} last {last} count {} listed {} unwritten {}", status_text(state.status()), option(state.sampled_at()),
                store.read_this_hour(at).map_or("-".into(), |read| u8::from(read).to_string()), state.view().map_or("-".into(), list), state.count().unwrap_or(0),
                state.listed().map_or(String::new(), |listed| list(listed.ones())), store.unwritten()[at]).unwrap();
            let hour = &store.log().tables[at];
            let flags = [hour.status_changed, hour.present, hour.whole, hour.view_kept()].map(|flag| u8::from(flag).to_string()).join("");
            writeln!(said, " {flags} new {} gone {} touched {} seen {} rows {}@{} forgot {}", list(&hour.inserted), list(hour.deleted.iter().map(|(slot, key)| format!("{slot}:{key:#x}"))), list(&hour.touched), list(&hour.witnessed),
                hour.appended, if hour.appended == 0 { 0 } else { hour.appended_from }, list(hour.forgotten.iter().map(|run| format!("{}-{}", run.start, run.end)))).unwrap();
            for (column, slots) in hour.written_columns() { writeln!(said, " w{column} {}", list(slots)).unwrap() }
            for (slot, column, kept) in &hour.previous { writeln!(said, " was {slot}/{column} {}", text(kept.value())).unwrap() }
            for (key, cells) in hour.dropped.iter() { writeln!(said, " dropped {key:#x} {}", list(cells.iter().map(|kept| text(kept.value())))).unwrap() }
        }
        if rows {
            for at in 0..store.tables().len() {
                store.thaw(at);
                let view = store.view(at);
                let columns = view.kinds().len();
                for slot in view.rows() { writeln!(said, "r{at} {slot} {:#x} {}", view.key(slot).unwrap(), list((0..columns).map(|column| text(view.value(column, slot))))).unwrap() }
            }
        }
        out.extend_from_slice(said.as_bytes());
    }

    #[derive(Clone, Debug)]
    enum Own { Held(Held), Text(u32) }

    impl Own {
        fn put(&self, case: &mut Out) { match self { Own::Held(held) => held.put(case), Own::Text(id) => { case.u8(5); case.u32(*id as usize) } } }
        fn with<R>(&self, kind: Kind, f: impl FnOnce(Option<Cell<'_>>) -> R) -> R {
            let bits = match self { Own::Text(id) => return f(Some(Cell::Bytes(*id))), Own::Held(Held::Unrecorded) => return f(None), Own::Held(Held::Number(bits)) => Some(*bits), _ => None };
            if let Own::Held(Held::Bytes(bytes)) = self {
                return match kind { Kind::U32List => f(Some(Cell::U32List(&list32(bytes)))), Kind::U64List => f(Some(Cell::U64List(&list64(bytes)))), _ => f(Some(Cell::Opaque(bytes))) };
            }
            let number = bits.unwrap_or(0);
            f(Some(match kind {
                Kind::U8 => Cell::U8(number as u8), Kind::I8 => Cell::I8(number as i8), Kind::U16 => Cell::U16(number as u16), Kind::I16 => Cell::I16(number as i16),
                Kind::U32 => Cell::U32(number as u32), Kind::I32 => Cell::I32(number as i32), Kind::U64 => Cell::U64(number), Kind::I64 => Cell::I64(number as i64), Kind::Bool => Cell::Bool(number != 0),
                Kind::OptionalI32 => Cell::OptionalI32(bits.map(|bits| bits as i32)), Kind::OptionalU32 => Cell::OptionalU32(bits.map(|bits| bits as u32)),
                Kind::OptionalI64 => Cell::OptionalI64(bits.map(|bits| bits as i64)), Kind::OptionalU64 => Cell::OptionalU64(bits),
                other => panic!("a number for {other:?}"),
            }))
        }
    }

    fn own_cell(kind: Kind, pinned: &[u32], r: &mut Random) -> Own { if kind == Kind::Bytes { if r.one_in(9) { Own::Held(Held::Unrecorded) } else { Own::Text(pinned[r.below(pinned.len() as u64) as usize]) } } else { Own::Held(made(kind, r)) } }

    fn own_row(kinds: &[Kind], pinned: &[u32], case: &mut Out, r: &mut Random) -> Vec<Own> {
        let row: Vec<Own> = kinds.iter().map(|&kind| own_cell(kind, pinned, r)).collect();
        for cell in &row { cell.put(case) }
        row
    }

    fn with_row<R>(kinds: &[Kind], row: &[Own], f: &mut dyn FnMut(&[Option<Cell<'_>>]) -> R) -> R {
        fn go<R>(kinds: &[Kind], row: &[Own], held: Vec<Option<Cell<'_>>>, f: &mut dyn FnMut(&[Option<Cell<'_>>]) -> R) -> R {
            match row.split_first() { None => f(&held), Some((cell, rest)) => cell.with(kinds[0], |cell| { let mut held: Vec<Option<Cell<'_>>> = held.clone(); held.push(cell); go(&kinds[1..], rest, held, f) }) }
        }
        go(kinds, row, Vec::new(), f)
    }

    fn own_work(asked: &Asked, store: &mut Store, hour: i32, pinned: &mut Vec<u32>, case: &mut Out, r: &mut Random) -> io::Result<()> {
        if r.one_in(3) || pinned.is_empty() {
            let id = TEXTS + pinned.len() as u32;
            let text = format!("own {}", r.below(1 << 40));
            case.u8(1);
            case.u32(id as usize);
            case.bytes(text.as_bytes());
            store.pin_string(id, text.as_bytes())?;
            pinned.push(id);
        }
        for table in 0..asked.roles.len() {
            let kinds = &asked.kinds[table];
            match asked.roles[table] {
                Role::OwnLog => {
                    if r.one_in(4) { continue }
                    let most = if r.one_in(20) { 200 } else { 5 };
                    let rows = r.below(most);
                    case.u8(2);
                    case.u32(table);
                    store.status(table, Status::Complete, true, Some(hour), rows > 0)?;
                    case.u32(rows as usize);
                    let mut key = 0;
                    for _ in 0..rows {
                        if key == 0 || !r.one_in(12) { key = u128::from(r.next()) << 40 | 7 }
                        case.key(key);
                        let row = own_row(kinds, pinned, case, r);
                        with_row(kinds, &row, &mut |cells| store.table(table)?.append(key, cells).map(drop))?;
                    }
                    let listed: Vec<u64> = store.table_state(table).unwrap().listed().unwrap().ones().collect();
                    let runs = if listed.is_empty() || r.one_in(2) { 0 } else { 1 + r.below(3) };
                    let mut taken: BTreeSet<u64> = listed.iter().copied().collect();
                    let mut chosen = Vec::new();
                    for _ in 0..runs {
                        let first = if r.one_in(2) { taken.first().copied() } else { taken.iter().copied().nth(r.below(taken.len().max(1) as u64) as usize) };
                        let Some(first) = first else { break };
                        let most = 1 + r.below(90);
                        let mut end = first;
                        while end - first < most && taken.remove(&end) { end += 1 }
                        chosen.push((first, end - first));
                    }
                    case.u32(chosen.len());
                    for (first, count) in chosen { case.u64(first); case.u64(count); store.table(table)?.forget_run(first, count)?; }
                }
                Role::Own if r.one_in(2) => {
                    case.u8(3);
                    case.u32(table);
                    let held: Vec<u128> = { store.thaw(table); let view = store.view(table); view.rows().map(|slot| view.key(slot).unwrap()).collect() };
                    let mut lent = store.lend(table)?;
                    loop {
                    let all = r.one_in(2);
                    let mut asked_rows = Vec::new();
                    for &key in &held { if all && !r.one_in(9) || r.one_in(12) { asked_rows.push(Some(key)) } else if r.one_in(20) { asked_rows.push(None) } }
                    let most = if r.one_in(9) { 400 } else { 12 };
                    let coming = r.below(most);
                    for _ in 0..coming { asked_rows.push(Some(if r.one_in(4) { u128::from(r.wide()) << 64 | u128::from(r.below(99)) } else { u128::from(r.below(3_000)) })) }
                    if r.one_in(2) { for at in 0..asked_rows.len() { let to = r.below(asked_rows.len() as u64) as usize; asked_rows.swap(at, to) } }
                    case.u32(asked_rows.len());
                    for named in asked_rows {
                        let Some(key) = named else {
                            let key = if held.is_empty() { 5 } else { held[r.below(held.len() as u64) as usize] };
                            case.u8(1);
                            case.key(key);
                            lent.delete(key);
                            continue;
                        };
                        case.u8(0);
                        case.key(key);
                        let row = own_row(kinds, pinned, case, r);
                        let new = with_row(kinds, &row, &mut |cells| lent.set(key, cells.iter().copied()))?;
                        case.u8(new.into());
                    }
                    let undone = if r.one_in(6) { 1 + u8::from(r.one_in(2)) } else { 0 };
                    case.u8(undone);
                    if undone != 0 { lent.undo()? }
                    if undone != 2 { break }
                    }
                    let landing = store.take_back(lent);
                    store.status(table, Status::Complete, true, Some(hour), landing.named())?;
                    store.land(landing)?;
                }
                Role::Own => {
                    case.u8(4);
                    case.u32(table);
                    store.table(table)?;
                    for _ in 0..r.below(30) {
                        let live: Vec<u32> = store.table(table)?.held().rows().collect();
                        let column = r.below(kinds.len() as u64) as usize;
                        let slot = if live.is_empty() { 0 } else { live[r.below(live.len() as u64) as usize] };
                        match r.below(8) {
                            0 | 1 => {
                                let key = u128::from(r.next());
                                case.u8(1);
                                case.key(key);
                                let slot = store.table(table)?.insert(key)?;
                                case.u32(slot as usize);
                                let row: Vec<Own> = kinds.iter().map(|&kind| own_cell(kind, pinned, r)).collect();
                                for (column, cell) in row.iter().enumerate() {
                                    if r.one_in(6) { continue }
                                    write(store, table, slot, column, kinds[column], cell, case)?;
                                }
                            }
                            2 => {
                                let key = u128::from(r.next());
                                let slot = (0..).find(|slot| !live.contains(slot)).unwrap() + r.below(3) as u32;
                                if live.contains(&slot) { continue }
                                case.u8(2);
                                case.u32(slot as usize);
                                case.key(key);
                                store.table(table)?.insert_given_at(slot, key)?;
                                for (column, &kind) in kinds.iter().enumerate() { write(store, table, slot, column, kind, &own_cell(kind, pinned, r), case)? }
                            }
                            3 if !live.is_empty() => { case.u8(3); case.u32(slot as usize); store.table(table)?.delete(slot)? }
                            4 if !live.is_empty() => { case.u8(4); case.u32(slot as usize); store.table(table)?.touch(slot)? }
                            5 if !live.is_empty() => { case.u8(5); case.u32(slot as usize); case.u32(column); store.table(table)?.rewrite(slot, column)? }
                            _ if !live.is_empty() => write(store, table, slot, column, kinds[column], &own_cell(kinds[column], pinned, r), case)?,
                            _ => {}
                        }
                    }
                    case.u8(0);
                }
                _ => {}
            }
            if r.one_in(5) { case.u8(5); store.settle() }
        }
        case.u8(0);
        Ok(())
    }

    fn write(store: &mut Store, table: usize, slot: u32, column: usize, kind: Kind, cell: &Own, case: &mut Out) -> io::Result<()> {
        case.u8(6);
        case.u32(slot as usize);
        case.u32(column);
        cell.put(case);
        cell.with(kind, |cell| match cell { Some(cell) => store.table(table)?.write(slot, column, cell), None => store.table(table)?.unrecord(slot, column) })
    }

    fn again(asked: &Asked, store: &mut Store, journal: &Journal, pinned: &[u32]) -> io::Result<(Store, Journal)> {
        store.thaw_all();
        let mut new = asked.store()?;
        let mut other = asked.journal();
        new.begin_run(store.hour());
        other.load(&journal.save())?;
        other.pin_refusals(&mut new)?;
        for &id in pinned { new.pin_string(id, store.strings().get(id).unwrap())? }
        let texts: Vec<&[u8]> = (0..store.strings().next()).map(|id| store.strings().get(id).unwrap()).collect();
        new.begin_hour(store.hour(), &texts)?;
        for at in 0..asked.roles.len() {
            let state = store.table_state(at).unwrap();
            let (status, sampled) = (state.status(), state.sampled_at());
            if is_log(asked.roles[at]) {
                new.status(at, status, true, sampled, false)?;
                new.restore_log(at, state.count().unwrap(), state.listed().unwrap().clone())?;
                continue;
            }
            if let Some(Last::Apart(kept, hour)) = state.last() {
                new.status(at, Status::Complete, true, kept.sampled_at(), false)?;
                new.restore_last(at, *hour, true)?;
            }
            new.status(at, status, true, sampled, false)?;
            let slots: Vec<u32> = state.rows().collect();
            for &slot in &slots { new.table(at)?.insert_given_at(slot, state.key(slot).unwrap())? }
            for column in 0..asked.kinds[at].len() { for &slot in &slots { new.table(at)?.put_value(slot, column, state.value(column, slot))? } }
            if let Some(view) = state.view() { new.table(at)?.read_rows(view)? }
            if let Some(Last::Held(hour)) = state.last() { new.restore_last(at, *hour, false)? }
        }
        new.end_hour(&mut Discard)?;
        new.shed();
        Ok((new, other))
    }

    fn damaged(bytes: &[u8], truncated: bool, r: &mut Random) -> Vec<u8> {
        for _ in 0..40 {
            let mut bytes = bytes.to_vec();
            for _ in 0..1 + r.below(2) {
                let at = r.below(bytes.len().max(1) as u64) as usize;
                if bytes.is_empty() { continue }
                match r.below(5) {
                    0 => { bytes.truncate(at) }
                    1 => { bytes.insert(at, r.next() as u8) }
                    2 => { bytes.remove(at); }
                    3 => bytes[at] ^= 1 << r.below(8),
                    _ => bytes[at] = r.below(5) as u8,
                }
            }
            let mut reader = replay_columnar::leaf::Reader::new(&bytes);
            let mut slots = Vec::new();
            let near = (0..3 + usize::from(truncated)).all(|_| reader.slots(&mut slots).is_err() || slots.iter().all(|&slot| slot < 1 << 16));
            if near { return bytes }
        }
        Vec::new()
    }

    fn wrong(store: &Store, table: usize, truncated: bool, r: &mut Random) -> io::Result<Option<Vec<u8>>> {
        if store.logs()[table] { return Ok(None) }
        let live: Vec<u32> = store.table_state(table).unwrap().rows().collect();
        let mut out = replay_columnar::leaf::Writer::new();
        if !truncated || r.one_in(3) {
            if truncated { out.slots(&[])? }
            out.slots(&[])?;
            out.slots(&[])?;
            let mut inserted: Vec<u32> = (0..r.below(3) as u32).map(|at| 60_000 + at).collect();
            inserted.push(u32::MAX);
            out.slots(&inserted)?;
            return Ok(Some(out.into_bytes()));
        }
        let small = |kind: &Kind| matches!(kind, Kind::U8 | Kind::I8 | Kind::Bool | Kind::U16 | Kind::I16 | Kind::U32 | Kind::I32 | Kind::U64 | Kind::I64);
        let Some(column) = store.kinds(table).iter().position(small) else { return Ok(None) };
        let read: Vec<u32> = live.iter().copied().filter(|_| r.one_in(2)).collect();
        let mut except: Vec<u32> = live.iter().copied().filter(|slot| read.binary_search(slot).is_err() || r.one_in(5)).collect();
        if r.one_in(2) && !except.is_empty() { let at = r.below(except.len() as u64) as usize; except.remove(at); }
        out.slots(&read)?;
        for _ in 0..3 { out.slots(&[])? }
        for value in [1, column as u64] { out.varint(value)? }
        out.u8(3)?;
        out.slots(&except)?;
        out.u8(1)?;
        out.varint(0)?;
        out.slots(&[])?;
        Ok(Some(out.into_bytes()))
    }

    pub fn compare(r: &mut Random, case: &mut Out, out: &mut Vec<u8>, number: u64, damage: bool) -> io::Result<()> {
        let asked = Asked::make(r);
        let schemas: Vec<(Role, Vec<Kind>)> = asked.roles.iter().copied().zip(asked.kinds.iter().cloned()).collect();
        let count = if damage { 1 } else { 1 + r.below(2) };
        let mut runs = Vec::new();
        for _ in 0..count { runs.push(session(r, &mut Out::default(), if damage { 12 } else { 60 }, &schemas, false)?) }
        given(&asked, &runs, r, case, out, number, damage, 3)
    }

    pub fn journal_only(kinds: Vec<Vec<Kind>>, logs: &[bool]) -> Asked {
        let count = kinds.len();
        Asked { roles: logs.iter().map(|&log| if log { Role::Log } else { Role::State }).collect(), kinds, keeps_last: vec![false; count], freezes: vec![true; count], previous: vec![true; count], dropped: vec![true; count], indexed: vec![false; count] }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn given(asked: &Asked, runs: &[(i32, Vec<JournalHour>)], r: &mut Random, case: &mut Out, out: &mut Vec<u8>, number: u64, damage: bool, rows_in: u64) -> io::Result<()> {
        asked.put(case);
        let mut store = asked.store()?;
        let mut journal = asked.journal();
        let mut pinned = Vec::new();
        case.u32(runs.len());
        say(out, &format!("session {number}"));
        for (first, hours) in runs {
            case.i32(*first);
            store.begin_run(*first);
            pinned.clear();
            let mut unasked = true;
            case.u32(hours.len());
            let columns: Vec<usize> = asked.kinds.iter().map(Vec::len).collect();
            for (at, hour) in hours.iter().enumerate() {
                let broken = damage && at + 1 == hours.len();
                let said = one_hour(asked, &mut store, &mut journal, &mut pinned, hour, &columns, broken, std::mem::take(&mut unasked), case, r)?;
                if let Some(why) = said { say(out, &format!("refused: {why}")); return Ok(()) }
                let (rows, tidy, shed, reload, rebuilt) = (r.one_in(rows_in) || at + 1 == hours.len(), r.one_in(5), r.one_in(9), r.one_in(6), r.one_in(12));
                for flag in [rows, tidy, shed, reload, rebuilt] { case.u8(flag.into()) }
                dump(&mut store, rows, out);
                let state = journal.save();
                say(out, &format!("saved {}", bytes_text(&state)));
                if tidy { store.trim_tables() }
                if shed { journal.shed(&mut store) }
                if reload { journal = asked.journal(); journal.load(&state)?; }
                if rebuilt {
                    match again(asked, &mut store, &journal, &pinned) {
                        Err(error) => { say(out, &format!("refused: {error}")); return Ok(()) }
                        Ok(made) => { (store, journal) = made; unasked = true }
                    }
                }
            }
        }
        store.trim_tables();
        HELD.fetch_add(store.bytes().0.total(), std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    fn loose(bytes: &[u8], at: &mut usize) -> Option<u128> {
        let (mut value, mut shift) = (0_u128, 0);
        loop {
            let byte = *bytes.get(*at)?;
            *at += 1;
            if shift >= 128 { return None }
            value |= u128::from(byte & 0x7f) << shift;
            if byte < 0x80 { return Some(value) }
            shift += 7;
        }
    }

    fn harmless(bytes: &[u8], mut at: usize) -> bool {
        let Some(pieces) = loose(bytes, &mut at) else { return true };
        if pieces > bytes.len() as u128 { return true }
        for _ in 0..pieces {
            let numbers: Vec<Option<u128>> = (0..5).map(|_| loose(bytes, &mut at)).collect();
            let [_, _, Some(count), Some(raw), Some(length)] = numbers[..] else { return true };
            if count > 1 << 16 || raw > 1 << 20 { return false }
            if length > bytes.len() as u128 { return true }
            at += length as usize;
        }
        true
    }

    fn keys_at(bytes: &[u8]) -> Option<usize> {
        let mut at = 3;
        if loose(bytes, &mut at)? != 0 { at = at.checked_add(usize::try_from(loose(bytes, &mut at)?).ok()?)?; }
        let rows = loose(bytes, &mut at)?;
        if rows > bytes.len() as u128 { return None }
        for _ in 0..rows { if loose(bytes, &mut at)? != 0 { at += 16 } }
        Some(at)
    }

    fn hurt(bytes: &[u8], from: usize, r: &mut Random) -> Vec<u8> {
        let mut bytes = bytes.to_vec();
        if bytes.len() <= from { return bytes }
        let near = (bytes.len() - from).min(if r.one_in(2) { 60 } else { usize::MAX });
        let at = from + r.below(near as u64) as usize;
        match r.below(6) {
            0 => bytes.truncate(at),
            1 => bytes.insert(at, r.next() as u8),
            2 => { bytes.remove(at); }
            3 => bytes[at] ^= 1 << r.below(8),
            4 => bytes[at] = 0xff,
            _ => { let mut long = vec![0xff; if r.one_in(2) { 9 } else { 18 }]; long.push(r.below(8) as u8); bytes.splice(at..at, long); }
        }
        bytes
    }

    pub fn keys(r: &mut Random, case: &mut Out, out: &mut Vec<u8>, number: u64) -> io::Result<()> {
        say(out, &format!("round {number}"));
        let runs_text = |given: &Given| -> String {
            let runs = given.ranges();
            let bytes: Vec<u8> = runs.iter().flat_map(|(first, last)| [first.to_le_bytes(), last.to_le_bytes()].concat()).collect();
            format!("{} runs {}", runs.len(), bytes_text(&bytes))
        };
        let saved = |given: &Given| { let mut bytes = Vec::new(); given.encode(&mut bytes); bytes };
        let mut given = Given::default();
        let (gap, back, high) = (1 + r.below(4), 1 + r.below(400), r.below(3));
        let mut next = u128::from(r.wide()) << (32 * high);
        let steps = 1 + r.below(7);
        case.u32(steps as usize);
        for _ in 0..steps {
            let count = r.below(6_000);
            case.u32(count as usize);
            for _ in 0..count {
                next = next.wrapping_add(1 + u128::from(r.below(gap)));
                let key = if r.one_in(back) { next.wrapping_sub(u128::from(r.below(30_000))) } else if r.one_in(2_000) { u128::from(r.wide()) << 64 | u128::from(r.wide()) } else { next };
                case.key(key);
                given.add(key);
            }
            let asked = 60;
            case.u32(asked);
            let mut answers = String::new();
            for _ in 0..asked { let key = next.wrapping_sub(u128::from(r.below(40_000))); case.key(key); answers.push(if given.holds(key) { '1' } else { '0' }) }
            say(out, &format!("{} saved {} {answers}", runs_text(&given), bytes_text(&saved(&given))));
        }
        let whole = saved(&given);
        let mut hurts = vec![whole.clone()];
        for _ in 0..12 { let bytes = hurt(&whole, 0, r); if harmless(&bytes, 0) { hurts.push(bytes) } }
        case.u32(hurts.len());
        for bytes in hurts {
            case.bytes(&bytes);
            let mut at = 0;
            match Given::decode(&bytes, &mut at) {
                Ok(given) => say(out, &format!("read {at} {} saved {}", runs_text(&given), bytes_text(&saved(&given)))),
                Err(error) => say(out, &format!("refused: {error}")),
            }
        }
        let mut state = vec![0, 1, 0];
        if r.one_in(3) { let text = b"it changed"; varint(&mut state, u64::from(u32::MAX)); varint(&mut state, text.len() as u64); state.extend_from_slice(text) } else { state.push(0) }
        let rows = r.below(30);
        varint(&mut state, rows);
        for row in 0..rows { if r.one_in(3) { state.push(0) } else { varint(&mut state, row * 3 + 1); state.extend_from_slice(&u128::from(r.wide()).to_le_bytes()) } }
        if r.one_in(2) { given = Given::default(); for _ in 0..r.below(40) { given.add(u128::from(r.below(90))) } }
        given.encode(&mut state);
        varint(&mut state, r.below(3));
        let mut hurts = vec![state.clone()];
        for _ in 0..12 { let bytes = hurt(&state, 3, r); if keys_at(&bytes).is_none_or(|at| harmless(&bytes, at)) { hurts.push(bytes) } }
        case.u32(hurts.len());
        for bytes in hurts {
            case.bytes(&bytes);
            let mut journal = Journal::default();
            match journal.load(&bytes) { Ok(()) => say(out, &format!("state {}", bytes_text(&journal.save()))), Err(error) => say(out, &format!("refused: {error}")) }
        }
        Ok(())
    }

    fn varint(out: &mut Vec<u8>, mut value: u64) { while value >= 0x80 { out.push(value as u8 | 0x80); value >>= 7 } out.push(value as u8) }

    #[allow(clippy::too_many_arguments)]
    fn one_hour(asked: &Asked, store: &mut Store, journal: &mut Journal, pinned: &mut Vec<u32>, hour: &JournalHour, columns: &[usize], broken: bool, unasked: bool, case: &mut Out, r: &mut Random) -> io::Result<Option<String>> {
        let worst = if broken { r.below(hour.sections.len() as u64 + 1) as usize } else { usize::MAX };
        let manifest_bytes = if broken && worst == hour.sections.len() { damaged(&hour.manifest, false, r) } else { hour.manifest.clone() };
        case.bytes(&manifest_bytes);
        let manifest = match Manifest::read(&manifest_bytes, columns) { Ok(manifest) => manifest, Err(error) => { case.u32(0); return Ok(Some(error.to_string())) } };
        let partly = manifest.sections.iter().position(|entry| matches!(manifest.statuses[entry.table], Status::Truncated { .. }) && !store.logs()[entry.table]);
        let worst = match partly { Some(at) if worst < hour.sections.len() && r.one_in(2) => at, _ => worst };
        let mut sections = Vec::new();
        for (at, entry) in manifest.sections.iter().enumerate() {
            let mut bytes = hour.sections.get(at).map(|(_, bytes)| bytes.clone()).unwrap_or_default();
            if at == worst {
                let truncated = matches!(manifest.statuses[entry.table], Status::Truncated { .. });
                let made = if r.one_in(if truncated { 2 } else { 12 }) { wrong(store, entry.table, truncated, r)? } else { None };
                bytes = match made { Some(made) => made, None => damaged(&bytes, truncated, r) };
            }
            sections.push(bytes);
        }
        case.u32(sections.len());
        for (at, bytes) in sections.iter().enumerate() { case.u8((at == worst).into()); case.bytes(bytes) }
        if let Err(error) = journal.begin_hour(store, &manifest) { return Ok(Some(error.to_string())) }
        for (at, (entry, bytes)) in manifest.sections.iter().zip(&sections).enumerate() {
            let entry = if at == worst { &Section { bytes: bytes.len() as u64, ..entry.clone() } } else { entry };
            if let Err(error) = journal.section(store, entry, bytes) { return Ok(Some(error.to_string())) }
        }
        journal.applied(store);
        if unasked { asked.index(store) }
        match own_work(asked, store, manifest.hour, pinned, case, r).and_then(|()| store.end_hour(&mut Discard)) {
            Err(error) if broken => Ok(Some(error.to_string())),
            done => done.map(|()| None),
        }
    }
}

fn save(folder: &Path, name: &str, case: Out, rust: Out) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    println!("{name}: {} bytes asked, {} bytes answered, {} bytes held at the end", case.0.len(), rust.0.len(), HELD.swap(0, std::sync::atomic::Ordering::Relaxed));
    std::fs::write(folder.join(format!("{name}.case")), case.0)?;
    std::fs::write(folder.join(format!("{name}.rust")), rust.0)
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [command, from, count, folder] = args.as_slice() && matches!(command.as_str(), "grown" | "kept") { return kept::write(command, Path::new(from), count.parse().map_err(io::Error::other)?, Path::new(folder)) }
    let [command, seed, count, folder] = args.as_slice() else { return Err(io::Error::other("columnar writer|store|damage|records|branches SEED COUNT OUT, or grown|kept FROM HOURS OUT")) };
    let (seed, count): (u64, u64) = (seed.parse().map_err(io::Error::other)?, count.parse().map_err(io::Error::other)?);
    let folder = Path::new(folder);
    let mut r = Random(seed.wrapping_mul(0x1234_5677) ^ 0xABCD);
    let (mut case, mut rust) = (Out::default(), Out::default());
    match command.as_str() {
        "writer" => {
            case.u32(count as usize);
            for _ in 0..count {
                let schemas = schemas(&mut r);
                let large = r.one_in(12);
                let (_, hours) = session(&mut r, &mut case, if large { 12 } else { 40 }, &schemas, large)?;
                put_journal(&mut rust, &hours);
            }
        }
        "store" => {
            case.u32(count as usize);
            for at in 0..count { store::compare(&mut r, &mut case, &mut rust.0, at, false)? }
        }
        "damage" => {
            case.u32(count as usize);
            for at in 0..count { store::compare(&mut r, &mut case, &mut rust.0, at, true)? }
        }
        "records" => {
            case.u32(count as usize);
            for at in 0..count { records::compare(&mut r, &mut case, &mut rust.0, at)? }
        }
        "branches" => {
            case.u32(count as usize);
            for at in 0..count { records::follow(&mut r, &mut case, &mut rust.0, at)? }
        }
        "journals" => {
            case.u32(count as usize);
            for number in 0..count {
                let kinds: Vec<Vec<Kind>> = (0..r.below(6)).map(|_| schema(&mut r, false)).collect();
                case.u32(kinds.len());
                for kinds in &kinds { case.u32(kinds.len()); for &kind in kinds { case.u8(kind as u8) } }
                let campaign: Vec<u8> = (0..r.below(200)).map(|_| r.next() as u8).collect();
                let content: Vec<u8> = (0..r.below(20)).map(|_| r.next() as u8).collect();
                let mut bytes = envelope::Identity { schema: std::array::from_fn(|_| r.next() as u8), campaign, content, capture_mode: r.below(3) as u8 }.chain_bytes()?;
                if r.one_in(3) { let at = r.below(bytes.len() as u64) as usize; match r.below(4) { 0 => bytes.truncate(at), 1 => bytes.insert(at, 7), 2 if at > 0 => bytes[33] = r.next() as u8, _ => bytes[0] = r.next() as u8 } }
                case.bytes(&bytes);
                let hex = |bytes: &[u8]| -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() };
                let said = match envelope::Identity::read_capture(&bytes) {
                    Ok(identity) => format!("{} {} {} {} {}", hex(&identity.schema), hex(&identity.campaign), hex(&identity.content), identity.capture_mode, hex(&identity.chain_bytes()?)),
                    Err(error) => format!("refused: {error}"),
                };
                rust.0.extend_from_slice(format!("{number} {} {said}\n", hex(&envelope::schema_digest(&kinds))).as_bytes());
            }
        }
        "given" => {
            case.u32(count as usize);
            for at in 0..count { store::keys(&mut r, &mut case, &mut rust.0, at)? }
        }
        _ => return Err(io::Error::other(format!("no command {command}"))),
    }
    save(folder, &format!("{command}-{seed}"), case, rust)
}
