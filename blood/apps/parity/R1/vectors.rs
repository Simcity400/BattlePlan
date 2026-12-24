//! What the Rust app's own code answers about tables, damaged rows, identities and witnesses, for `parity_r1 facts`.
//! blood/apps/parity/R1/reference.py builds and runs it.
use replay_data::cadence::{self, Cadence};
use replay_data::codec::Decoder;
use replay_data::rows::{self, DeltaRow, FuelDayRow, LOGS, TableId, TableRows, compatibility::*};
use replay_data::scope::{self, CaptureMode};
use replay_data::witness::{TerminalWitness, UncommittedRange};
use replay_identity::{Dlc, Identity, Loaded, Mod, Roster, Verification, layer_id_is_valid, mod_id_key, same_mod_id};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::{fs, path::Path};

struct Draws(u64);
impl Draws {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }
    fn below(&mut self, n: u64) -> u64 { self.next() % n }
}

fn tables() -> String {
    let mut out = String::new();
    for table in TableId::ALL {
        let slot = cadence::refresh_slot(table).map_or("-".into(), |slot| slot.to_string());
        let hours: String = (-30..30).map(|hour| if cadence::is_refresh(table, hour) { '1' } else { '0' }).collect();
        writeln!(
            out,
            "{} {table:?}\t{}\t{}\t{}\t{}\t{slot}\t{hours}\t{}{}{}{}{}{}{}{}{}{}\t{}",
            table as u16,
            table.words(),
            table.field_words("hit_points_raw"),
            table.key_bits(),
            cadence::refresh_text(table),
            u8::from(table.is_derived()),
            u8::from(LOGS.contains(&table)),
            u8::from(cadence::is_sliced(table)),
            u8::from(cadence::is_staggered(table)),
            u8::from(cadence::should_walk(table, 7, false)),
            u8::from(cadence::should_walk(table, 7, true)),
            u8::from(scope::records(CaptureMode::Full, table)),
            u8::from(scope::records(CaptureMode::Map, table)),
            u8::from(STORED_ONCE_TABLES.contains(&table)),
            u8::from(rows::PACKET_HOUR_HOSTS.contains(&table)),
            table.retired_refusal().unwrap_or_default(),
        )
        .unwrap();
    }
    for owner in [0, 1, 23, 24, 25, 1000, u32::MAX] {
        for hour in [-25, -1, 0, 1, 23, 24, 60_000_000] {
            writeln!(out, "slice {owner} {hour} {} {}", cadence::slice_of(owner), cadence::slice_active(owner, hour, false)).unwrap();
        }
    }
    for field in RETIRED_FIELDS { writeln!(out, "retired {:?} {} {}", field.table, field.index, field.name).unwrap(); }
    writeln!(out, "map omits {}", scope::omits(CaptureMode::Map).unwrap()).unwrap();
    let _ = Cadence::Static;
    out
}

fn sum(bytes: &[u8]) -> String { format!("{:08x} {}", crc32fast::hash(bytes), bytes.len()) }

fn written(rows: &TableRows) -> String {
    let mut bytes = Vec::new();
    match rows.encode_rows(&mut bytes) { Ok(()) => sum(&bytes), Err(_) => "unwritable".into() }
}

fn whole(table: TableId, count: usize, bytes: &[u8]) -> std::io::Result<TableRows> {
    let mut input = Decoder::new(bytes);
    let rows = table.decode_rows(count, &mut input)?;
    input.finish()?;
    Ok(rows)
}

fn changed(table: TableId, old: &TableRows, bytes: &[u8]) -> std::io::Result<TableRows> {
    let mut input = Decoder::new(bytes);
    let mut deltas: Vec<DeltaRow> = Vec::new();
    let mut key = 0;
    for _ in 0..input.u32()? {
        let delta = rows::decode_delta(table, key, &mut input)?;
        key = delta.key;
        deltas.push(delta);
    }
    let mut gone = Vec::new();
    key = 0;
    for _ in 0..input.u32()? {
        key = table.decode_key(key, &mut input)?;
        gone.push(key);
    }
    input.finish()?;
    old.try_clone()?.apply_delta_validated(&deltas, &gone)
}

/// One set of a table's file: two sets of rows, and the changes that lead from the first to the second. The keys of the
/// rows that are gone follow once more by themselves.
#[derive(Clone)]
struct Set {
    old_count: usize,
    old: Vec<u8>,
    count: usize,
    new: Vec<u8>,
    changes: Vec<u8>,
}

fn sets_of(file: &[u8]) -> Vec<Set> {
    let mut input = Decoder::new(file);
    let mut sets = Vec::new();
    while input.remaining() != 0 {
        let old_count = input.u32().unwrap() as usize;
        let old = input.bytes().unwrap();
        let count = input.u32().unwrap() as usize;
        sets.push(Set { old_count, old, count, new: input.bytes().unwrap(), changes: input.bytes().unwrap() });
        input.bytes().unwrap();
    }
    sets
}

/// Blocks of the exported rows with one byte changed: which byte and how, and what is read from them. `w` is the second
/// set of rows, `c` the changes that lead to it. A file of several sets is damaged one set after the other.
fn damage(folder: &Path, rounds: usize) -> String {
    let mut out = String::new();
    for table in TableId::ALL {
        let Ok(file) = fs::read(folder.join(format!("{table:?}.rows"))) else { continue };
        let sets = sets_of(&file);
        let mut r = Draws(0x9e37_79b9_7f4a_7c15 ^ table as u64);
        write!(out, "{table:?}").unwrap();
        for round in 0..rounds {
            let mut set = sets[round % sets.len()].clone();
            let old = whole(table, set.old_count, &set.old).unwrap();
            for (name, block) in [("w", &mut set.new), ("c", &mut set.changes)] {
                let (place, by) = (r.below(block.len() as u64) as usize, r.below(255) as u8 + 1);
                block[place] ^= by;
                write!(out, "\t{name} {place} {by}").unwrap();
            }
            let read = whole(table, set.count, &set.new);
            write!(out, "\t{}", read.map_or("refused".into(), |rows| written(&rows))).unwrap();
            let read = std::panic::catch_unwind(|| changed(table, &old, &set.changes).map_or("refused".into(), |rows| written(&rows)));
            write!(out, "\t{}", read.unwrap_or_else(|_| "stopped".into())).unwrap();
        }
        out.push('\n');
    }
    out
}

fn varint(out: &mut Vec<u8>, mut value: u128) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// A row as its key and the stored bytes of each column.
#[derive(Clone)]
struct Stored {
    key: u128,
    columns: Vec<Vec<u8>>,
}

/// The rows of a block, each taken apart.
fn stored(rows: &TableRows) -> std::io::Result<Vec<Stored>> {
    let mut found = Vec::new();
    for row in rows {
        let mut columns = Vec::new();
        row.visit_wire(&mut |_, field| {
            let mut bytes = Vec::new();
            field.encode(&mut bytes)?;
            columns.push(bytes);
            Ok(())
        })?;
        found.push(Stored { key: row.key(), columns });
    }
    Ok(found)
}

fn joined<'a>(rows: impl IntoIterator<Item = &'a Stored>) -> Vec<u8> {
    let (mut out, mut before) = (Vec::new(), 0);
    for row in rows {
        varint(&mut out, row.key - before);
        before = row.key;
        for column in &row.columns { out.extend_from_slice(column); }
    }
    out
}

fn with_length(value: &[u8]) -> Vec<u8> { [&(value.len() as u32).to_le_bytes()[..], value].concat() }

/// The row with another value in one column, as the app keeps it, or why it refuses it.
fn with_value(table: TableId, row: &Stored, column: usize, value: &[u8]) -> std::io::Result<Stored> {
    let mut other = row.clone();
    other.columns[column] = with_length(value);
    let rows = whole(table, 1, &joined([&other]))?;
    rows.encode_rows(&mut Vec::new())?;
    let mut kept = stored(&rows)?;
    let kept = kept.remove(0);
    if kept.key == row.key { Ok(kept) } else { Err(std::io::Error::other("another key")) }
}

fn drawn(r: &mut Draws) -> u8 {
    match r.below(16) {
        0 | 1 => 0,
        2..=4 => 1,
        5..=8 => r.below(8) as u8,
        9..=12 => r.below(0x80) as u8,
        _ => r.below(0x100) as u8,
    }
}

/// The row with nothing in its nested columns, texts and lists, and with its numbers or without. Some rules want a row that
/// holds one thing alone; the row itself may be one that the app refuses.
fn bare(table: TableId, row: &Stored, numbers: bool) -> Stored {
    let mut row = row.clone();
    for (column, kind) in row.columns.iter_mut().zip(table.schema()) {
        match format!("{kind:?}").as_str() {
            "Opaque" => *column = with_length(&[0]),
            "Bytes" | "U32List" | "U64List" => *column = vec![0; 4],
            "Bool" => column.fill(0),
            _ if !numbers => column.fill(0),
            _ => {}
        }
    }
    row
}

/// A value built byte by byte behind `start`: while the app only misses bytes, those before were right.
fn built(table: TableId, host: &Stored, column: usize, start: &[u8], r: &mut Draws) -> Option<Stored> {
    let mut value = start.to_vec();
    for _ in 0..LONGEST {
        match with_value(table, host, column, &value) {
            Ok(row) => return Some(row),
            Err(error) if ["truncated", "remaining payload"].iter().any(|why| error.to_string().contains(why)) => {}
            Err(_) => value.truncate(value.len().saturating_sub(if r.below(8) == 0 { 1 + r.below(6) as usize } else { 1 })),
        }
        value.push(drawn(r));
    }
    None
}

/// Values of one nested column, grown from those the exported rows hold: some bytes change, others follow, and what the app
/// reads stays. Where it says that bytes are left over, the value ends earlier.
fn grown(table: TableId, hosts: &[Stored], column: usize, r: &mut Draws) -> Vec<Vec<u8>> {
    let mut found: Vec<Vec<u8>> = Vec::new();
    for row in hosts {
        let value = row.columns[column][4..].to_vec();
        if !found.contains(&value) { found.push(value); }
    }
    let hosts: Vec<Stored> = hosts.iter().flat_map(|row| [row.clone(), row.clone(), bare(table, row, true), bare(table, row, false)]).collect();
    let mut known: BTreeSet<Vec<u8>> = found.iter().cloned().collect();
    for _ in 0..GROWTHS {
        if found.len() >= VALUES { break; }
        let host = &hosts[r.below(hosts.len() as u64) as usize];
        let mut value = found[r.below(found.len() as u64) as usize].clone();
        for _ in 0..=r.below(3) {
            let at = r.below(value.len() as u64 + 1) as usize;
            match r.below(6) {
                0 | 1 if at < value.len() => value[at] = drawn(r),
                2 if at < value.len() => value[at] ^= 1 << r.below(8),
                3 => { value.splice(at..at, (0..=r.below(4)).map(|_| drawn(r)).collect::<Vec<_>>()); }
                4 => { value.drain(at..(at + 1 + r.below(4) as usize).min(value.len())); }
                _ => value.truncate(at),
            }
        }
        if r.below(8) == 0 {
            value.truncate(r.below(value.len() as u64 + 1) as usize);
            let value = built(table, host, column, &value, r).map(|row| row.columns[column][4..].to_vec());
            if let Some(value) = value && value.len() <= LONGEST && known.insert(value.clone()) { found.push(value); }
            continue;
        }
        let sure = value.len();
        value.extend((0..r.below(4) * 24).map(|_| drawn(r)));
        let left_over = |error: &std::io::Error| error.to_string().contains("trailing bytes");
        let kept = match with_value(table, host, column, &value) {
            Ok(row) => Some(row),
            Err(error) if left_over(&error) => {
                let (mut short, mut long) = (0, value.len());
                let mut kept = None;
                while short < long {
                    let end = (short + long) / 2;
                    match with_value(table, host, column, &value[..end]) {
                        Ok(row) => { kept = Some(row); break; }
                        Err(error) if left_over(&error) => long = end,
                        Err(_) => short = end + 1,
                    }
                }
                kept
            }
            Err(_) => with_value(table, host, column, &value[..sure]).ok(),
        };
        if let Some(row) = kept {
            let value = row.columns[column][4..].to_vec();
            if value.len() <= LONGEST && known.insert(value.clone()) { found.push(value); }
        }
    }
    found
}

const GROWTHS: usize = 12_000;
const VALUES: usize = 400;
const LONGEST: usize = 600;

/// Rows of every table that has nested columns, with many values in them. The exporter knows only the few that the app's
/// own tests make. A line a table: its nested columns and how many values each got.
fn nested(exported: &Path, out: &Path) -> String {
    let mut listed = String::new();
    fs::create_dir_all(out).unwrap();
    for table in TableId::ALL {
        let columns: Vec<usize> = table.schema().iter().enumerate().filter(|(_, kind)| format!("{kind:?}") == "Opaque").map(|(at, _)| at).collect();
        if columns.is_empty() { continue; }
        let name = format!("{table:?}");
        let set = sets_of(&fs::read(exported.join(format!("{name}.rows"))).unwrap()).remove(0);
        let mut hosts = stored(&whole(table, set.count, &set.new).unwrap()).unwrap();
        assert_eq!(joined(&hosts), set.new, "{name} is stored in another form");
        for row in stored(&whole(table, set.old_count, &set.old).unwrap()).unwrap() {
            if hosts.iter().all(|host| host.key != row.key) { hosts.push(row); }
        }
        hosts.sort_by_key(|row| row.key);
        let mut r = Draws(0x51_7c_c1_b7_27_22_0a_95 ^ table as u64);
        let values: Vec<Vec<Vec<u8>>> = columns.iter().map(|&column| grown(table, &hosts, column, &mut r)).collect();
        writeln!(listed, "{name}\t{}", columns.iter().zip(&values).map(|(&at, values)| format!("{} {}", table.field_name(at).unwrap_or_default(), values.len())).collect::<Vec<_>>().join("\t")).unwrap();
        let most = values.iter().map(Vec::len).max().unwrap();
        let mut turn = 0;
        let mut dressed = |row: &Stored, only: Option<usize>| {
            turn += 1;
            if turn % 3 == 0 {
                let at = turn / 3 % columns.len();
                if let Ok(row) = with_value(table, &bare(table, row, turn % 2 == 0), columns[at], &values[at][turn / 3 / columns.len() % values[at].len()]) { return row; }
            }
            let mut row = row.clone();
            for (at, &column) in columns.iter().enumerate().filter(|(at, _)| only.is_none_or(|only| only == *at)) {
                if let Ok(other) = with_value(table, &row, column, &values[at][turn % values[at].len()]) { row = other; }
            }
            row
        };
        let mut file = Vec::new();
        for _ in 0..(3 * most / hosts.len()).max(1) {
            let old: Vec<Stored> = hosts.iter().map(|row| dressed(row, None)).collect();
            let mut new = Vec::new();
            for row in &old {
                match r.below(4) {
                    0 if old.len() > 1 => {}
                    1 => new.push(row.clone()),
                    2 => new.push(dressed(row, Some(r.below(columns.len() as u64) as usize))),
                    _ => new.push(dressed(row, None)),
                }
            }
            if new.is_empty() { new.push(old[0].clone()); }
            let old: Vec<Stored> = if old.len() > 1 { old.into_iter().filter(|_| r.below(6) != 0).collect() } else { old };
            let (old_rows, new_rows) = (whole(table, old.len(), &joined(&old)).unwrap(), whole(table, new.len(), &joined(&new)).unwrap());
            for (rows, count) in [(&old_rows, old.len()), (&new_rows, new.len())] {
                let mut bytes = Vec::new();
                rows.encode_rows(&mut bytes).unwrap();
                file.extend_from_slice(&(count as u32).to_le_bytes());
                file.extend(with_length(&bytes));
            }
            let (mut changes, mut deleted) = (Vec::new(), Vec::new());
            new_rows.encode_changes(&old_rows, &mut changes, &mut deleted, None).unwrap();
            file.extend(with_length(&changes));
            file.extend(with_length(&deleted));
        }
        fs::write(out.join(format!("{name}.rows")), file).unwrap();
        fs::copy(exported.join(format!("{name}.columns")), out.join(format!("{name}.columns"))).unwrap();
    }
    listed
}

const IDS: [&str; 16] = ["1", "001", "01", "0", "00", "2819901234", "02819901234", "Local mod.mod", "dlc_alpha", "a/b", "c:", "..", " ", "x\u{1}y", "é", "dlc_beta"];

fn roster(r: &mut Draws, dlc: &[String], mods: &[String]) -> Roster {
    let some = |r: &mut Draws, list: &[String]| list.iter().filter(|_| r.below(3) == 0).cloned().collect();
    Roster { dlc: some(r, dlc), mods: some(r, mods) }
}

fn shown(roster: &Roster) -> String { format!("{}|{}", roster.dlc.join(","), roster.mods.join(",")) }

/// One identity as a line of fields with tabs between them.
fn told(identity: &Identity) -> String {
    let none = Roster::default();
    let nothing = Loaded::default();
    let (kind, reason, launcher, memory, loaded) = match &identity.verification {
        Verification::Unchecked => ("unchecked", "", &none, &none, &nothing),
        Verification::Verified { launcher, memory } => ("verified", "", launcher, memory, &nothing),
        Verification::Unverified { reason, launcher, memory } => ("unverified", reason.as_str(), launcher, memory, &nothing),
        Verification::Partial { reason, launcher, memory, loaded } => ("partial", reason.as_str(), launcher, memory, loaded),
    };
    [
        identity.game_version.clone(),
        identity.exe_size.to_string(),
        shown(&identity.roster()),
        kind.into(),
        reason.into(),
        shown(launcher),
        shown(memory),
        shown(&loaded.unproven),
        shown(&loaded.absent),
        shown(&loaded.order),
        shown(&loaded.shadowed),
    ]
    .join("\t")
}

fn identity(r: &mut Draws) -> Identity {
    let mut layers = |from: usize, count: u64| -> Vec<String> { (from..from + r.below(count + 1) as usize).map(|at| IDS[at % IDS.len()].to_owned()).collect() };
    let dlc = layers(8, 1);
    let mods = layers(4, 4);
    let odd = r.below(12) == 0;
    let whole = Roster { dlc: dlc.clone(), mods: mods.clone() };
    let verification = match r.below(8) {
        0 => Verification::Unchecked,
        1 => Verification::Unverified { reason: ["", "why"][r.below(2) as usize].into(), launcher: whole.clone(), memory: roster(r, &dlc, &mods) },
        2 | 3 => Verification::Verified { launcher: whole.clone(), memory: if odd { roster(r, &dlc, &mods) } else { whole.clone() } },
        _ => {
            let absent = roster(r, &dlc, &mods);
            let without = |list: &[String], gone: &[String]| -> Vec<String> { list.iter().filter(|id| !gone.contains(id)).cloned().collect() };
            let left = Roster { dlc: without(&dlc, &absent.dlc), mods: without(&mods, &absent.mods) };
            let unproven = roster(r, &left.dlc, &left.mods);
            let shadowed = roster(r, &unproven.dlc, &unproven.mods);
            let mut order = if r.below(2) == 0 { Roster::default() } else { left.clone() };
            if r.below(2) == 0 { order.mods.reverse(); }
            let absent = if odd { roster(r, &dlc, &mods) } else { absent };
            Verification::Partial { reason: ["a mod was not found", "why", ""][r.below(5).min(2) as usize].into(), launcher: whole.clone(), memory: whole.clone(), loaded: Loaded { unproven, absent, order, shadowed } }
        }
    };
    Identity {
        game_version: if r.below(20) == 0 { " ".into() } else { "1.20.2".into() },
        exe_hash: [1; 32],
        exe_size: u64::from(r.below(20) != 0),
        vanilla_hash: [2; 32],
        dlc: dlc.into_iter().map(|id| Dlc { id, hash: [3; 32], declared_checksum: None }).collect(),
        mods: mods.into_iter().map(|id| Mod { display_name: format!("mod {id}"), id, declared_version: String::new(), hash: [4; 32] }).collect(),
        coverage_policy: 1,
        language: "l_english".into(),
        recorder_version: "0.1.0".into(),
        collector_hash: [5; 32],
        verification,
    }
}

fn identities() -> String {
    let mut out = String::new();
    for a in IDS {
        writeln!(out, "id\t{a}\n= {} {} {}", layer_id_is_valid(a), mod_id_key(a), IDS.iter().map(|b| if same_mod_id(a, b) { '1' } else { '0' }).collect::<String>()).unwrap();
    }
    let mut r = Draws(77);
    for _ in 0..3000 {
        let first = identity(&mut r);
        let valid = first.validate().map_or_else(|error| error.to_string(), |()| "valid".into());
        let sessions: Vec<Identity> = (0..r.below(3))
            .map(|_| {
                let mut session = identity(&mut r);
                if r.below(3) != 0 { session.dlc = first.dlc.clone(); session.mods = first.mods.clone(); }
                session
            })
            .collect();
        writeln!(out, "first\t{}", told(&first)).unwrap();
        for session in &sessions { writeln!(out, "session\t{}", told(session)).unwrap(); }
        writeln!(out, "= {valid}\n= {}\n= {}", told(&first.with_sessions_loaded(&sessions)), sessions.iter().map(|session| if first.same_content(session) { '1' } else { '0' }).collect::<String>()).unwrap();
    }
    out
}

fn witnesses() -> String {
    let mut out = String::new();
    let mut r = Draws(5);
    let campaign = |r: &mut Draws| -> [u8; 36] { let mut id = *b"01234567-89ab-cdef-0123-456789abcdef"; id[r.below(8) as usize] = b'0' + r.below(10) as u8; id };
    let hex = |bytes: &[u8]| bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    writeln!(out, "{}", hex(&TerminalWitness::prepared(7, 9))).unwrap();
    for at in 0..400 {
        let mut some = |r: &mut Draws| r.below(2) == 0;
        let mut witness = TerminalWitness {
            session: r.next(),
            process_start_time: r.next(),
            campaign_id: some(&mut r).then(|| campaign(&mut r)),
            branch: some(&mut r).then(|| r.next()),
            load_signal: some(&mut r).then(|| r.next() as i64 - 1000),
            failed_hour: some(&mut r).then(|| r.next() as i32),
            committed_campaign_id: some(&mut r).then(|| campaign(&mut r)),
            committed_segment: some(&mut r).then(|| r.next() as u32),
            committed_bytes: r.next(),
            pending_campaign_id: some(&mut r).then(|| campaign(&mut r)),
            pending_segment: some(&mut r).then(|| r.next() as u32),
            pending_bytes: r.next(),
            uncommitted: some(&mut r).then(|| UncommittedRange { campaign_id: campaign(&mut r), branch: r.next(), load_signal: some(&mut r).then(|| r.next() as i64), first_hour: r.below(50) as i32, last_hour: r.below(50) as i32 }),
            phase: r.below(18) as u8,
            code: r.below(7) as u8,
            drain_complete: some(&mut r),
        };
        let mut bytes = [0; 256];
        let total = r.below(4) as u32;
        let mut index = r.below(4) as u32;
        if at % 5 != 0 {
            // Most of them as the collector writes them.
            witness.committed_campaign_id = witness.committed_segment.map(|_| campaign(&mut r));
            if witness.committed_segment.is_none() { witness.committed_bytes = 0; }
            if witness.pending_segment.is_none() { witness.pending_bytes = 0; } else { witness.pending_campaign_id = Some(campaign(&mut r)); }
            if let Some(range) = &mut witness.uncommitted { range.last_hour = range.first_hour + 3; }
            witness.phase = witness.phase % 16 + 1;
            witness.code = witness.code % 5 + 1;
            index = index.min(total.saturating_sub(1));
        }
        witness.encode_bundle_record(&mut bytes, index, total);
        if at % 4 == 0 {
            // Damage behind a right checksum.
            let place = r.below(252) as usize;
            bytes[place] = r.below(4) as u8;
            let check = crc32fast::hash(&bytes[..252]);
            bytes[252..].copy_from_slice(&check.to_le_bytes());
        }
        if at % 17 == 0 { bytes[r.below(256) as usize] ^= 1; }
        let read = TerminalWitness::decode(&bytes);
        let same = read.as_ref().is_ok_and(|read| *read == witness);
        let said = match &read { Ok(_) => format!("read {same}"), Err(error) => error.to_string() };
        let count = TerminalWitness::bundle_count(&bytes).map_or("-".into(), |count| count.to_string());
        let again = read.map_or("-".into(), |read| hex(&read.encode()));
        writeln!(out, "{}\t{said}\t{count}\t{again}\t{}", hex(&bytes), TerminalWitness::decode_prepared(&bytes).is_ok()).unwrap();
    }
    out
}

fn sums() -> String {
    let mut out = String::new();
    let mut r = Draws(9);
    let mut amount = |r: &mut Draws| -> Option<i64> { (r.below(6) != 0).then(|| { let wide = r.next() << 11 >> r.below(64); if r.below(2) == 0 { wide as i64 } else { (wide as i64).wrapping_neg() } }) };
    for _ in 0..2000 {
        let raw: [Option<i64>; 14] = std::array::from_fn(|_| amount(&mut r));
        let show = |list: &[Option<i64>]| list.iter().map(|value| value.map_or("-".into(), |value| value.to_string())).collect::<Vec<_>>().join(" ");
        writeln!(out, "{}\t{}", show(&raw), show(&FuelDayRow::measures(raw))).unwrap();
    }
    out
}

/// Sums over the exported rows of `CountryStabilityInputs`, with the command power of the row at the same place.
fn countries(folder: &Path) -> String {
    use replay_data::country_stability::{Terms, max_command_power, stability, war_support};
    use replay_data::rows::tables::{CountryCommandPower, CountryStabilityInputs};
    let read = |table: TableId| {
        let file = fs::read(folder.join(format!("{table:?}.rows"))).unwrap();
        let mut input = Decoder::new(&file);
        let count = input.u32().unwrap() as usize;
        whole(table, count, &input.bytes().unwrap()).unwrap()
    };
    let (inputs, powers) = (read(TableId::CountryStabilityInputs), read(TableId::CountryCommandPower));
    let powers = powers.rows::<CountryCommandPower>().unwrap();
    let show = |value: Option<i64>| value.map_or("-".into(), |value: i64| value.to_string());
    let said = |terms: Terms| terms.terms.iter().map(|(name, value)| format!("{name} {}", show(*value))).chain([show(terms.unclamped), show(terms.value)]).collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (at, row) in inputs.rows::<CountryStabilityInputs>().unwrap().iter().enumerate() {
        writeln!(out, "{at}\t{}\t{}\t{}", said(stability(row)), said(war_support(row)), said(max_command_power(row, powers.get(at)))).unwrap();
    }
    let mut r = Draws(3);
    for _ in 0..2000 {
        let wide = (r.next() << 11 >> r.below(64)) as i64;
        let value = if r.below(2) == 0 { wide } else { wide.wrapping_neg() };
        use replay_data::fixed_point::*;
        writeln!(out, "q15 {value} {} {} {}", q15_to_fixed5(value), fixed5_to_q15(value), q15_to_saved_fixed5(value)).unwrap();
    }
    out
}

/// Trees of modifiers and what of them is printed, and terrains asked for in lists that may be out of order.
fn trees() -> String {
    use replay_data::rows::{AttackTerrain, ModifierBreakdownNode, attack_terrain, printed_tree};
    fn grow(r: &mut Draws, depth: u32, nodes: &mut Vec<ModifierBreakdownNode>) {
        let children = if depth == 0 { 0 } else { r.below(4) as u32 };
        nodes.push(ModifierBreakdownNode { children, value: r.below(3) as i64 - 1, name: format!("n{}", nodes.len()).into_bytes() });
        for _ in 0..children { grow(r, depth - 1, nodes); }
    }
    let show = |nodes: &[ModifierBreakdownNode]| nodes.iter().map(|node| format!("{}:{}:{}", node.children, node.value, String::from_utf8_lossy(&node.name))).collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    let mut r = Draws(11);
    for _ in 0..1500 {
        let mut nodes = Vec::new();
        let depth = r.below(4) as u32;
        grow(&mut r, depth, &mut nodes);
        if r.below(10) == 0 { let at = r.below(nodes.len() as u64) as usize; nodes[at].children = r.below(3) as u32; }
        writeln!(out, "{}\t{}", show(&nodes), printed_tree(&nodes).map_or_else(|error| error.to_string(), |nodes| show(&nodes))).unwrap();
    }
    for _ in 0..500 {
        let mut terrains: Vec<i32> = (0..r.below(6)).map(|_| r.below(9) as i32 - 2).collect();
        if r.below(5) != 0 { terrains.sort_unstable(); terrains.dedup(); }
        let domain: Vec<AttackTerrain> = terrains.iter().map(|&terrain| AttackTerrain { terrain, attack: (terrain % 2 == 0).then_some(i64::from(terrain) * 10) }).collect();
        let asked = r.below(9) as i32 - 2;
        let said = match attack_terrain(&domain, asked) { Ok(Some(value)) => value.to_string(), Ok(None) => "-".into(), Err(why) => why };
        writeln!(out, "terrain {asked} {}\t{said}", terrains.iter().map(i32::to_string).collect::<Vec<_>>().join(",")).unwrap();
    }
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (exported, out) = (args.next().expect("the folder of `reference rows`"), args.next().expect("the folder to write into"));
    let (exported, out) = (Path::new(&exported), Path::new(&out));
    fs::create_dir_all(out).unwrap();
    std::panic::set_hook(Box::new(|_| ()));
    fs::write(out.join("tables.rust"), tables()).unwrap();
    fs::write(out.join("damage.rust"), damage(exported, 24)).unwrap();
    fs::write(out.join("nested.rust"), nested(exported, &out.join("nested"))).unwrap();
    fs::write(out.join("nested-damage.rust"), damage(&out.join("nested"), 160)).unwrap();
    fs::write(out.join("identities.rust"), identities()).unwrap();
    fs::write(out.join("witnesses.rust"), witnesses()).unwrap();
    fs::write(out.join("sums.rust"), sums()).unwrap();
    fs::write(out.join("countries.rust"), countries(exported)).unwrap();
    fs::write(out.join("trees.rust"), trees()).unwrap();
}
