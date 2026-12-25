use crate::Draws;
use collector_extended_support::outcomes::failed_capture;
use collector_projection::certified::Store;
use collector_projection::projection::{Projection, ProjectionScratch, ledger_table, ledger_table_masked, project_table, scalar_table};
use collector_projection::table_conversion::unavailable;
use engine_native_memory::walk::Outcome;
use replay_columnar::manifest::Status;
use replay_data::cadence::SKIPPED_REASON;
use replay_data::codec::Decoder;
use replay_data::rows::{RowCodec, TableId, TableRows, TableSchema, tables};
use replay_frame::frame::{BaselineRetention, FrameEncoder, FrameInput, Metrics, TableInput, TableView};
use replay_journal::native_frame::{FrameWriter, OneThread, RowFrame};
use std::{collections::BTreeMap, error::Error, fmt::Write as _, fs, path::Path};

const REFUSED: &str = "the reader found no world";
const ODD_ROW: &str = "the writer found a row that breaks its rule";

fn whole(table: TableId, count: usize, bytes: &[u8]) -> TableRows {
    let mut input = Decoder::new(bytes);
    let rows = table.decode_rows(count, &mut input).unwrap();
    input.finish().unwrap();
    rows
}

fn pool<S: TableSchema>(folder: &Path) -> BTreeMap<u128, Vec<S::Row>> {
    let file = fs::read(folder.join(format!("{:?}.rows", S::ID))).unwrap();
    let mut input = Decoder::new(&file);
    let mut pool: BTreeMap<u128, Vec<S::Row>> = BTreeMap::new();
    while input.remaining() != 0 {
        for _ in 0..2 {
            let count = input.u32().unwrap() as usize;
            let bytes = input.bytes().unwrap();
            for row in whole(S::ID, count, &bytes).rows::<S>().unwrap() {
                let known = pool.entry(row.key()).or_default();
                if known.len() < 6 && !known.contains(row) { known.push(row.clone()); }
            }
        }
        input.bytes().unwrap();
        input.bytes().unwrap();
    }
    pool
}

fn put(out: &mut Vec<u8>, words: &[u32]) { words.iter().for_each(|word| out.extend_from_slice(&word.to_le_bytes())); }
fn put_key(out: &mut Vec<u8>, key: u128) { out.extend_from_slice(&key.to_le_bytes()); }

fn sum(rows: &TableRows) -> String {
    let mut bytes = Vec::new();
    rows.encode_rows(&mut bytes).unwrap();
    format!("{} {:08x}", rows.len(), crc32fast::hash(&bytes))
}

fn told(input: &TableInput) -> String {
    match input {
        TableInput::ComparedEqual(_) => "same".into(),
        TableInput::ComparedChanges { rows, .. } => format!("changed {} gone 0", rows.len()),
        TableInput::SliceUpdate { update, .. } => format!("changed {} gone {}", update.rows().len(), update.keys.len().saturating_sub(update.rows().len())),
        TableInput::UniformOptionalI32 { .. } => "uniform".into(),
        TableInput::SharedComplete(rows) => format!("whole {}", rows.len()),
        TableInput::Sampled(TableView::Complete(rows)) => format!("whole {}", rows.len()),
        TableInput::Sampled(TableView::Truncated { rows, missing }) => format!("partial {} missing {missing}", sum(rows)),
        TableInput::Sampled(TableView::Unavailable { reason }) if reason == SKIPPED_REASON => "not read".into(),
        TableInput::Sampled(TableView::Unavailable { reason }) => format!("unavailable {reason}"),
        TableInput::Sampled(TableView::NotRecorded { .. }) => "not recorded".into(),
    }
}

struct Recording {
    encoder: FrameEncoder,
    writer: FrameWriter,
    branch: Option<u64>,
    /// The part that a table read now and then was told in. Until it is read again the collector tells that part anew in every hour (collector-spool,
    /// `try_apply_staggered_inputs`, `cached.input()`), also after an hour that could not record it because nothing stood before.
    part: Option<(TableRows, u32)>,
    retention: BaselineRetention,
}

impl Recording {
    fn new(retention: BaselineRetention) -> Self {
        let mut encoder = FrameEncoder::new();
        encoder.set_unencoded_filter(Some(|_| true));
        Self { encoder, writer: FrameWriter::new().unwrap(), branch: None, part: None, retention }
    }
    fn hour(&mut self, table: TableId, branch: u64, hour: i32, mut input: TableInput) -> String {
        if self.branch != Some(branch) {
            self.writer = FrameWriter::new().unwrap();
            self.branch = Some(branch);
            self.part = None;
        }
        let read = !matches!(&input, TableInput::Sampled(TableView::Unavailable { reason }) if reason == SKIPPED_REASON);
        if replay_data::cadence::is_staggered(table) {
            if read {
                self.part = match &input {
                    TableInput::Sampled(TableView::Truncated { rows, missing }) => Some((rows.try_clone().unwrap(), *missing)),
                    _ => None,
                };
            } else if let Some((rows, missing)) = &self.part {
                input = TableInput::Sampled(TableView::Truncated { rows: rows.try_clone().unwrap(), missing: *missing });
            }
        }
        let mut frame = FrameInput { branch, hour, metrics: Metrics::default(), tables: std::array::from_fn(|_| unavailable("another table").into()) };
        frame.tables[table.index()] = input;
        frame.metrics.table_ns[table.index()] = u64::from(read);
        let mut none = std::array::from_fn(|_| None);
        let prepared = self.encoder.prepare_contained_keeping(frame, false, &mut none, |_| false, |_, error| Err(error)).unwrap();
        let row = RowFrame { baselines: Some(&self.encoder), keyframe: prepared.frame().keyframe(), changed: prepared.changed_rows() };
        let written = self.writer.hour_on(prepared.input(), &[], Some(row), &OneThread).unwrap();
        self.writer.commit(written).unwrap();
        let retention = self.retention;
        self.encoder.commit_retiring_mode(prepared, |id| if id == table { retention } else { BaselineRetention::Drop }).unwrap();
        let writer = &self.writer.tables()[table.index()];
        match writer.status() {
            Status::Complete => format!("holds {}", sum(&self.writer.materialize_complete(table).unwrap().unwrap())),
            Status::Truncated { missing } => format!("holds a part without {missing}"),
            Status::Unavailable { .. } => "holds nothing".into(),
            Status::NotRecorded => "not recorded".into(),
        }
    }
}

struct Hours { branch: u64, hour: i32, since: i32 }
impl Hours {
    fn next(&mut self, draws: &mut Draws) {
        match draws.below(20) {
            0 => {
                self.branch += 1;
                self.hour += draws.below(9) as i32 - 4;
                self.since = self.hour;
            }
            1 => {
                self.hour += 2 + draws.below(3) as i32;
                self.since = self.hour;
            }
            _ => self.hour += 1,
        }
    }
}

fn columns<S: TableSchema>(row: &S::Row) -> Vec<Vec<u8>> {
    let mut columns = Vec::new();
    row.visit_wire(&mut |_, field| {
        let mut bytes = Vec::new();
        field.encode(&mut bytes)?;
        columns.push(bytes);
        Ok(())
    })
    .unwrap();
    columns
}
fn without<S: TableSchema>(row: &S::Row, kept: u64) -> S::Row {
    let (columns, table) = (columns::<S>(row), S::ID);
    let mask = table.full_mask() & !kept;
    let rows = table.rows_from_wire_fields(&[row.key()], mask, &mut |_, at| table.schema()[at].decode(&mut Decoder::new(Box::leak(columns[at].clone().into_boxed_slice())))).unwrap();
    rows.rows::<S>().unwrap()[0].clone()
}
type Sums = [u32; 64];
fn sums<S: TableSchema>(row: &S::Row) -> Sums {
    let mut sums = [0; 64];
    for (sum, column) in sums.iter_mut().zip(columns::<S>(row)) { *sum = crc32fast::hash(&column); }
    sums
}

pub const PLAIN: u32 = 0;
pub const NOTED: u32 = 1;
pub const MASKED: u32 = 2;
pub const COVERED: u32 = 3;

fn listed<S: TableSchema>(way: u32, folder: &Path, first: u64, seeds: u64, hours: u32, cases: &mut Vec<u8>, out: &mut String) -> Result<(), Box<dyn Error>>
where S::Row: 'static {
    let pool = pool::<S>(folder);
    let keys: Vec<u128> = pool.keys().copied().collect();
    let mut flat: Vec<S::Row> = Vec::new();
    let mut places: BTreeMap<u128, Vec<u32>> = BTreeMap::new();
    put(cases, &[S::ID as u32, way, 6]);
    for nth in 0..6 {
        let block: Vec<S::Row> = pool.values().filter_map(|rows| rows.get(nth).cloned()).collect();
        for row in &block {
            places.entry(row.key()).or_default().push(flat.len() as u32);
            flat.push(row.clone());
        }
        let mut bytes = Vec::new();
        TableRows::from_rows::<S>(block.clone()).encode_rows(&mut bytes)?;
        put(cases, &[block.len() as u32, bytes.len() as u32]);
        cases.extend_from_slice(&bytes);
    }
    put(cases, &[first as u32, seeds as u32, hours]);
    for seed in first..first + seeds {
        writeln!(out, "seed {seed}")?;
        let mut draws = Draws(seed.wrapping_mul(0x9e37_79b9) ^ u64::from(S::ID as u16) << 20 ^ 77);
        let mut at = Hours { branch: 1, hour: 100, since: 100 };
        let retention = if way == MASKED || way == NOTED && seed % 2 == 0 { BaselineRetention::Meta } else { BaselineRetention::Full };
        let (mut recording, scratch) = (Recording::new(retention), ProjectionScratch::default());
        let most = draws.below(keys.len().min(40) as u64 + 1) as usize;
        let mut source: Vec<u32> = keys.iter().take(most).map(|key| places[key][0]).collect();
        if seed % 3 == 0 { source.reverse(); }
        for _ in 0..hours {
            at.next(&mut draws);
            for _ in 0..draws.below(4) {
                let place = draws.below(source.len().max(1) as u64) as usize;
                match draws.below(7) {
                    0 if !source.is_empty() => drop(source.remove(place)),
                    1 | 2 => {
                        let key = keys[draws.below(keys.len() as u64) as usize];
                        let new = places[&key][draws.below(places[&key].len() as u64) as usize];
                        if !source.iter().any(|&row| flat[row as usize].key() == key) { source.insert(place.min(source.len()), new); }
                    }
                    3 if source.len() > 1 => { let to = draws.below(source.len() as u64) as usize; source.swap(place, to); }
                    4 if draws.below(6) == 0 => source.sort_by_key(|&row| flat[row as usize].key()),
                    _ if !source.is_empty() => {
                        let other = &places[&flat[source[place] as usize].key()];
                        source[place] = other[draws.below(other.len() as u64) as usize];
                    }
                    _ => {}
                }
            }
            let mut given = source.clone();
            let kind = draws.below(30);
            if kind == 0 && !given.is_empty() {
                let twice = given[draws.below(given.len() as u64) as usize];
                given.insert(draws.below(given.len() as u64 + 1) as usize, twice);
            }
            let staggered = replay_data::cadence::is_staggered(S::ID);
            let (what, claimed, missing): (u32, u32, u32) = match kind {
                1 => (1, given.len() as u32, 1 + draws.below(9) as u32),
                2 => (1, (given.len() / 2) as u32, draws.below(2) as u32 * 5),
                3 => (2, 0, 0),
                4 => (0, given.len() as u32 + 1, 0),
                5 => (0, (given.len() / 2) as u32, 0),
                21 => (4, 0, 0),
                22 => (5, given.len() as u32, 0),
                6..=20 if staggered => (3, 0, 0),
                _ => (0, given.len() as u32, 0),
            };
            put(cases, &[at.branch as u32, at.hour as u32, at.since as u32, what, claimed, missing, given.len() as u32]);
            put(cases, &given);
            let unknown: Vec<bool> = given.iter().map(|_| draws.below(12) == 0).collect();
            cases.extend(unknown.iter().map(|&one| u8::from(one)));
            let rows: Vec<S::Row> = if what == 4 { Vec::new() } else { given.iter().map(|&row| flat[row as usize].clone()).collect() };
            let outcome = match what {
                0 | 5 => Outcome::Rows { len: claimed as usize },
                1 => Outcome::Truncated { len: claimed as usize, unread_rows: missing },
                2 => Outcome::Unavailable { reason: REFUSED },
                4 => failed_capture(S::ID, at.hour, false, REFUSED),
                _ => Outcome::Unavailable { reason: SKIPPED_REASON },
            };
            let mut input = {
                let mut projection = Projection::new(&recording.encoder, at.branch, at.hour, false, &scratch);
                let projection = Some(&mut projection);
                match way {
                    PLAIN if seed % 2 == 0 => scalar_table::<S, S::Row>(projection, outcome, &rows, |row| row.key(), Clone::clone),
                    PLAIN => project_table::<S, S::Row>(projection, outcome, &rows, |row| row.key(), |row, before| {
                        let mut row = row.clone();
                        row.round_to_display();
                        row == *before
                    }, Clone::clone),
                    NOTED => ledger_table::<S, S::Row, u64>(projection, outcome, &rows, |row| row.key(), |nth, row, note| {
                        if unknown[nth] { return None }
                        let columns = columns::<S>(row);
                        columns.iter().for_each(|column| note.bytes(Some(column)));
                        Some(columns.len() as u64)
                    }, Clone::clone),
                    _ => ledger_table_masked::<S, S::Row, Sums>(projection, outcome, &rows, |row| row.key(), |nth, row, note| {
                        if unknown[nth] { return None }
                        note.bytes(columns::<S>(row).last().map(|column| &column[..]));
                        let mut sums = sums::<S>(row);
                        sums[S::ID.schema().len() - 1] = 0;
                        Some(sums)
                    }, |before, now, same| {
                        let last = S::ID.schema().len() - 1;
                        (0..last).fold(u64::from(same) << last, |kept, at| kept | u64::from(before[at] == now[at]) << at)
                    }, without::<S>),
                }
            };
            if what == 5 {
                scratch.forget(S::ID);
                input = unavailable(ODD_ROW).into();
            }
            write!(out, "{} {} {}", at.branch, at.hour, told(&input))?;
            writeln!(out, " | {}", recording.hour(S::ID, at.branch, at.hour, input))?;
        }
    }
    Ok(())
}

fn covered<S: TableSchema>(how: u32, folder: &Path, first: u64, seeds: u64, hours: u32, cases: &mut Vec<u8>, out: &mut String) -> Result<(), Box<dyn Error>> {
    let pool = pool::<S>(folder);
    let owner = |key: u128| (key >> (S::ID.key_bits() - 32)) as u32;
    let mut owners: Vec<u32> = pool.keys().map(|&key| owner(key)).collect();
    owners.dedup();
    let mut flat: Vec<S::Row> = Vec::new();
    let mut places: BTreeMap<u128, Vec<u32>> = BTreeMap::new();
    put(cases, &[S::ID as u32, COVERED, 6]);
    for nth in 0..6 {
        let block: Vec<S::Row> = pool.values().filter_map(|rows| rows.get(nth).cloned()).collect();
        for row in &block {
            places.entry(row.key()).or_default().push(flat.len() as u32);
            flat.push(row.clone());
        }
        let mut bytes = Vec::new();
        TableRows::from_rows::<S>(block.clone()).encode_rows(&mut bytes)?;
        put(cases, &[block.len() as u32, bytes.len() as u32]);
        cases.extend_from_slice(&bytes);
    }
    put(cases, &[first as u32, seeds as u32, hours]);
    let keys: Vec<u128> = pool.keys().copied().collect();
    for seed in first..first + seeds {
        writeln!(out, "seed {seed}")?;
        let mut draws = Draws(seed.wrapping_mul(0x9e37_79b9) ^ u64::from(S::ID as u16) << 20 ^ 99);
        let (mut recording, scratch) = (Recording::new(BaselineRetention::Full), ProjectionScratch::default());
        let mut held: BTreeMap<u128, u32> = keys.iter().filter(|_| draws.below(3) != 0).map(|&key| (key, places[&key][0])).collect();
        let mut store: Store<S::Row> = Store::default();
        let mut at = Hours { branch: 1, hour: 100, since: 100 };
        let mut last: Option<(u64, i32)> = None;
        for _ in 0..hours {
            at.next(&mut draws);
            let mut ranges: Vec<(u128, u128)> = Vec::new();
            for _ in 0..draws.below(4) {
                let key = keys[draws.below(keys.len() as u64) as usize];
                let range = match how {
                    0 => {
                        let shift = S::ID.key_bits() - 32;
                        let first = u128::from(owner(key)) << shift;
                        (first, first | ((1_u128 << shift) - 1))
                    }
                    1 => (key, key),
                    _ => (key, keys[(keys.partition_point(|&one| one <= key) + draws.below(5) as usize).min(keys.len() - 1)]),
                };
                ranges.push(range);
                for &inside in keys.iter().filter(|&&one| range.0 <= one && one <= range.1) {
                    match draws.below(4) {
                        0 => { held.remove(&inside); }
                        1 | 2 => { held.insert(inside, places[&inside][draws.below(places[&inside].len() as u64) as usize]); }
                        _ => {}
                    }
                }
            }
            let what = match draws.below(25) { 0 => 4, 1 => 5, _ => 0 };
            let can_be_part = last == Some((at.branch, at.hour - 1));
            let is_part = can_be_part && draws.below(12) != 0;
            last = (what == 0).then_some((at.branch, at.hour));
            let inside = |key: u128| !is_part || ranges.iter().any(|range| range.0 <= key && key <= range.1);
            let given: Vec<u32> = held.iter().filter(|(key, _)| inside(**key)).map(|(_, &row)| row).collect();
            let shown: Vec<&(u128, u128)> = if is_part { ranges.iter().collect() } else { Vec::new() };
            put(cases, &[at.branch as u32, at.hour as u32, at.since as u32, what, u32::from(can_be_part), u32::from(is_part), shown.len() as u32]);
            for range in &shown { put_key(cases, range.0); put_key(cases, range.1); }
            put(cases, &[given.len() as u32]);
            put(cases, &given);
            let mut rows: Vec<S::Row> = given.iter().map(|&row| flat[row as usize].clone()).collect();
            rows.iter_mut().for_each(|row| row.round_to_display());
            let input = if what == 4 {
                let Outcome::Unavailable { reason } = failed_capture(S::ID, at.hour, false, REFUSED) else { unreachable!() };
                unavailable(reason).into()
            } else {
                let projection = Projection::new(&recording.encoder, at.branch, at.hour, false, &scratch);
                let input = match how {
                    0 | 1 => {
                        let fresh = TableRows::from_rows::<S>(rows);
                        if how == 0 {
                            let mut named: Vec<u32> = ranges.iter().map(|range| owner(range.0)).collect();
                            named.sort_unstable();
                            named.dedup();
                            projection.certified_owners(fresh, named, !is_part)
                        } else {
                            let mut named: Vec<u128> = ranges.iter().map(|range| range.0).collect();
                            named.sort_unstable();
                            named.dedup();
                            projection.certified_keys(fresh, named, !is_part)
                        }
                    }
                    _ => {
                        if is_part { for range in &ranges { store.remove_range(range.0..range.1 + 1)?; } } else { store.clear(); }
                        for row in rows { store.insert(row)?; }
                        projection.certified::<S>(&*store.finish()?)
                    }
                };
                if what == 5 {
                    scratch.forget(S::ID);
                    unavailable(ODD_ROW).into()
                } else { input }
            };
            write!(out, "{} {} {}", at.branch, at.hour, told(&input))?;
            writeln!(out, " | {}", recording.hour(S::ID, at.branch, at.hour, input))?;
        }
    }
    Ok(())
}

pub fn run(folder: &Path, to: &Path, first: u64, seeds: u64, hours: u32) -> Result<(), Box<dyn Error>> {
    macro_rules! listed { ($($way:expr => $($table:ident)*;)*) => { $($({
        let (mut cases, mut out) = (Vec::new(), String::new());
        listed::<tables::$table>($way, folder, first, seeds, hours, &mut cases, &mut out)?;
        fs::write(to.join(format!("{}-{}.case", stringify!($table), $way)), cases)?;
        fs::write(to.join(format!("{}-{}.rust", stringify!($table), $way)), out)?;
    })*)* } }
    macro_rules! covered { ($($how:expr => $($table:ident)*;)*) => { $($({
        let (mut cases, mut out) = (Vec::new(), String::new());
        covered::<tables::$table>($how, folder, first, seeds, hours, &mut cases, &mut out)?;
        fs::write(to.join(format!("{}-{}.case", stringify!($table), 3 + $how)), cases)?;
        fs::write(to.join(format!("{}-{}.rust", stringify!($table), 3 + $how)), out)?;
    })*)* } }
    listed! {
        PLAIN => AirWings ArmyOrderPlans StateBuildings Divisions FeedEvents FactionAccounts HumanControllers ProvinceSupply ScriptFlags States Politics ResearchSlots LexicalTokens StateAssignedManpower;
        NOTED => AirWings ArmyOrderPlans StateBuildings Divisions DivisionMovement StateResistance ResearchSlots LandTheatreGroups;
        MASKED => AirWings ArmyOrderPlans Divisions DivisionMovement StateResistance LandTheatreGroups ProductionLines;
    }
    covered! {
        0 => CountryMarket MarketContractTerms;
        1 => MarketContractTerms LendLeaseAgreements;
        2 => DivisionHistory;
    }
    Ok(())
}
