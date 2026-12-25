//! Rust's recorder goes on in a finished recording:   r4_goes_on RECORDING INTO HOURS
//!
//! INTO becomes RECORDING with one run more, which the app's own `HourWriter` writes hour by hour with every table of today, with commits and with compactions while
//! it records and at the end, as the recorder does when a campaign that was recorded before is played on. What stood in RECORDING must be told as before.
use std::error::Error;
use std::io;
use std::sync::Arc;

use recording_format::{CloseRules, Codec, ReadAt, RecordingFile, RunId, RunStart, Shape, StartReason};
use recording_writer::cycle::Cycles;
use recording_writer::{Cadence, FormTables, Forms, HourIn, HourWriter, RunBegin, Settings};
use replay_columnar::manifest::Status;
use replay_columnar::state::{Cell, Kind};
use replay_columnar::store::Store;
use replay_columnar::unit::Discard;

struct Nothing;

impl Forms for Nothing {
    fn begin_run(&mut self, _begin: &RunBegin<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }
    fn hour(&mut self, _hour: &HourIn<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }
    fn end_run(&mut self, _last: i32, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }
    fn save(&self) -> io::Result<Vec<u8>> {
        Ok(Vec::new())
    }
    fn load(&mut self, _saved: &[u8], _committed: &RecordingFile) -> io::Result<()> {
        Ok(())
    }
    fn is_noop(&self) -> bool {
        true
    }
}

fn reader(sink: &Vec<u8>) -> io::Result<Arc<dyn ReadAt + Send + Sync>> {
    Ok(Arc::new(sink.clone()))
}

fn cell(kind: Kind, number: u64) -> Option<Cell<'static>> {
    Some(match kind {
        Kind::U8 => Cell::U8(number as u8),
        Kind::I8 => Cell::I8(number as i8),
        Kind::U16 => Cell::U16(number as u16),
        Kind::I16 => Cell::I16(number as i16),
        Kind::U32 => Cell::U32(number as u32),
        Kind::I32 => Cell::I32(number as i32),
        Kind::U64 => Cell::U64(number),
        Kind::I64 => Cell::I64(number as i64),
        Kind::Bool => Cell::Bool(number % 2 == 1),
        Kind::OptionalI32 => Cell::OptionalI32(Some(number as i32)),
        Kind::OptionalU32 => Cell::OptionalU32(Some(number as u32)),
        Kind::OptionalI64 => Cell::OptionalI64(Some(number as i64)),
        Kind::OptionalU64 => Cell::OptionalU64(Some(number)),
        _ => return None,
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, into, hours] = &args[..] else { return Err("r4_goes_on RECORDING INTO HOURS".into()) };
    let bytes = std::fs::read(path)?;
    let file = RecordingFile::open(Arc::new(bytes.clone()) as Arc<dyn ReadAt + Send + Sync>)?;
    let before = file.runs().len();
    let last = file.runs().iter().max_by_key(|held| held.run.0).ok_or("no run")?;
    let (run, mut hour) = (RunId(last.run.0 + 1), last.through + 1);
    let tables = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let kinds = recording_writer::spec::store_kinds();
    let logs: Vec<bool> = tables.iter().map(|table| table.spec.shape == Shape::Log).collect();
    let keeps: Vec<bool> = logs.iter().map(|log| !log).collect();
    let settings = Settings { codec: Codec::Zstd, rules: CloseRules::LIVE, cadence: Cadence::RECORDING, tables };
    let (mut writer, _) = HourWriter::resume(bytes, &file, settings, Box::new(Nothing))?;
    writer.set_parallel_compression(false);
    let mut store = Store::new(kinds.clone(), keeps.clone());
    store.declare_logs(&logs)?;
    let branch = 0x5a17_u64;
    writer.begin_run(run, branch, RunStart { first: hour, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(branch), loaded: None }, Some(&file))?;
    store.begin_run(hour);
    let mut cycles = Cycles::new(Codec::Zstd);
    // No saved revision of the game: the state names none, so that the earlier one stays the one to go back to.
    let caller = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    let mut commits = 0;
    let hours: i32 = hours.parse()?;
    for at in 0..hours {
        store.begin_hour(hour, &[])?;
        for table in (0..kinds.len()).filter(|&table| keeps[table]) {
            store.status(table, Status::Complete, true, Some(hour), false)?;
            let mut changes = store.table(table)?;
            for row in 0..20_u64 {
                let slot = if at == 0 { changes.insert(u128::from(row + 1))? } else { changes.slot(u128::from(row + 1)).ok_or("a row")? };
                for (column, &kind) in kinds[table].iter().enumerate() {
                    if at > 0 && (row + column as u64 + at as u64) % 7 != 0 {
                        continue;
                    }
                    match cell(kind, (at as u64 * 31 + row * 7 + column as u64) % 251) {
                        Some(cell) => changes.write(slot, column, cell)?,
                        None => changes.unrecord(slot, column)?,
                    }
                }
            }
        }
        for table in (0..kinds.len()).filter(|&table| keeps[table]) {
            store.after(table, true);
        }
        store.end_hour(&mut Discard)?;
        writer.hour(&store, hour)?;
        hour += 1;
        if writer.due() && at + 1 < hours {
            writer.commit(Some(&store), &caller)?;
            commits += 1;
            cycles.at_commit(&mut writer, &reader)?;
        }
    }
    writer.finish_run(&caller)?;
    cycles.end(&mut writer, &reader)?;
    let made = writer.into_sink();
    let after = RecordingFile::open(Arc::new(made.clone()) as Arc<dyn ReadAt + Send + Sync>)?;
    println!("{before} runs became {}, {} hours more to {}, {commits} commits, {} bytes became {}", after.runs().len(), hours, hour - 1, std::fs::metadata(path)?.len(), made.len());
    for outcome in cycles.take_outcomes() {
        println!("{outcome}");
    }
    std::fs::write(into, made)?;
    Ok(())
}
