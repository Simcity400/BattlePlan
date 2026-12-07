use replay_recording::schema::schema;
use replay_columnar::{
    manifest::Status,
    state::Kind,
    store::{Listed, TableState, Value as Held},
    unit,
};
use replay_data::rows::TableId;
use std::{
    fmt::Write as _,
    io::{self, Write as _},
};

const BLOCK: u32 = 720;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Unrecorded,
    Missing,
    Number(i128),
    Bytes(&'a [u8]),
    Text(Option<&'a [u8]>, u32),
}

fn put_value(out: &mut Vec<u8>, value: Value<'_>) {
    match value {
        Value::Unrecorded => out.push(0),
        Value::Missing => out.push(1),
        Value::Number(number) => {
            out.push(2);
            out.extend_from_slice(&number.to_le_bytes());
        }
        Value::Bytes(bytes) => {
            out.push(3);
            out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            out.extend_from_slice(bytes);
        }
        Value::Text(Some(text), _) => {
            out.push(4);
            out.extend_from_slice(&(text.len() as u64).to_le_bytes());
            out.extend_from_slice(text);
        }
        Value::Text(None, id) => {
            out.push(5);
            out.extend_from_slice(&id.to_le_bytes());
        }
    }
}

fn put_status<'t>(out: &mut Vec<u8>, status: Status, sampled: Option<i32>, text: &dyn Fn(u32) -> Option<&'t [u8]>) {
    match status {
        Status::NotRecorded => out.push(0),
        Status::Complete => out.push(1),
        Status::Truncated { missing } => {
            out.push(2);
            out.extend_from_slice(&missing.to_le_bytes());
        }
        Status::Unavailable { reason } => {
            out.push(3);
            put_value(out, Value::Text(text(reason), reason));
        }
    }
    match sampled {
        None => out.push(0),
        Some(hour) => {
            out.push(1);
            out.extend_from_slice(&hour.to_le_bytes());
        }
    }
}

trait Rows {
    fn columns(&self) -> usize;
    fn key(&self, slot: u32) -> Option<u128>;
    fn live(&self) -> Vec<u32>;
    fn value(&self, column: usize, slot: u32) -> Value<'_>;
}

#[derive(Default)]
struct HourChanges {
    read: Option<Vec<u32>>,
    deleted_keys: Vec<u128>,
    inserted: Vec<u32>,
    written: Vec<(u32, usize)>,
    touched: Vec<u32>,
    forgotten: Vec<u64>,
}

struct TableDigest {
    chain: blake3::Hasher,
    status: Option<(Status, Option<i32>)>,
    hours: u32,
    traced: bool,
}

fn shown(value: Value<'_>) -> String {
    match value {
        Value::Unrecorded => "unrecorded".into(),
        Value::Missing => "missing".into(),
        Value::Number(number) => number.to_string(),
        Value::Bytes(bytes) => hex(bytes),
        Value::Text(Some(text), _) => format!("{:?}", String::from_utf8_lossy(text)),
        Value::Text(None, id) => format!("text#{id}"),
    }
}

impl TableDigest {
    fn new() -> Self {
        Self {
            chain: blake3::Hasher::new(),
            status: None,
            hours: 0,
            traced: false,
        }
    }

    fn at_run_start(mut self) -> Self {
        self.status = Some((Status::NotRecorded, None));
        self
    }

    fn for_table(table: usize) -> Self {
        let traced = std::env::var("BATTLEPLAN_DIGEST_TRACE").or_else(|_| std::env::var("HOI4_DIGEST_TRACE")).is_ok_and(|name| name == format!("{:?}", TableId::ALL[table]));
        Self { traced, ..Self::new() }
    }

    fn hour<'t>(
        &mut self,
        hour: i32,
        status: (Status, Option<i32>),
        rows: &dyn Rows,
        changes: &HourChanges,
        text: &dyn Fn(u32) -> Option<&'t [u8]>,
        out: &mut Vec<u8>,
    ) {
        out.clear();
        out.extend_from_slice(&hour.to_le_bytes());
        let empty = out.len();
        if self.status != Some(status) {
            out.push(b'S');
            put_status(out, status.0, status.1, text);
            self.status = Some(status);
        }
        let keyed = |slots: &[u32]| {
            let mut keys: Vec<u128> = slots.iter().filter_map(|&slot| rows.key(slot)).collect();
            keys.sort_unstable();
            keys
        };
        if let Some(read) = &changes.read {
            out.push(b'R');
            for key in keyed(read) {
                out.extend_from_slice(&key.to_le_bytes());
            }
        }
        if !changes.deleted_keys.is_empty() {
            let mut keys = changes.deleted_keys.clone();
            keys.sort_unstable();
            out.push(b'D');
            out.extend_from_slice(&(keys.len() as u64).to_le_bytes());
            for key in keys {
                out.extend_from_slice(&key.to_le_bytes());
            }
        }
        if !changes.inserted.is_empty() {
            let mut rows_in: Vec<(u128, u32)> =
                changes.inserted.iter().map(|&slot| (rows.key(slot).unwrap_or(u128::MAX), slot)).collect();
            rows_in.sort_unstable();
            out.push(b'I');
            out.extend_from_slice(&(rows_in.len() as u64).to_le_bytes());
            for (key, slot) in rows_in {
                out.extend_from_slice(&key.to_le_bytes());
                for column in 0..rows.columns() {
                    put_value(out, rows.value(column, slot));
                }
            }
        }
        if !changes.forgotten.is_empty() {
            let mut ordinals = changes.forgotten.clone();
            ordinals.sort_unstable();
            out.push(b'F');
            out.extend_from_slice(&(ordinals.len() as u64).to_le_bytes());
            for ordinal in ordinals {
                out.extend_from_slice(&ordinal.to_le_bytes());
            }
        }
        if !changes.written.is_empty() {
            let mut cells: Vec<(u128, usize, u32)> = changes
                .written
                .iter()
                .filter(|(slot, _)| changes.inserted.binary_search(slot).is_err())
                .filter_map(|&(slot, column)| rows.key(slot).map(|key| (key, column, slot)))
                .collect();
            cells.sort_unstable();
            cells.dedup();
            if !cells.is_empty() {
                out.push(b'W');
                out.extend_from_slice(&(cells.len() as u64).to_le_bytes());
                for (key, column, slot) in cells {
                    out.extend_from_slice(&key.to_le_bytes());
                    out.extend_from_slice(&(column as u32).to_le_bytes());
                    put_value(out, rows.value(column, slot));
                }
            }
        }
        if !changes.touched.is_empty() {
            out.push(b'T');
            for key in keyed(&changes.touched) {
                out.extend_from_slice(&key.to_le_bytes());
            }
        }
        if self.traced && out.len() > empty {
            let mut cells: Vec<String> = changes
                .written
                .iter()
                .filter(|(slot, _)| changes.inserted.binary_search(slot).is_err())
                .filter_map(|&(slot, column)| rows.key(slot).map(|key| format!("{key:x}/{column}={}", shown(rows.value(column, slot)))))
                .collect();
            cells.sort();
            cells.dedup();
            let mut inserted: Vec<String> = changes
                .inserted
                .iter()
                .map(|&slot| format!("{:x}:{}", rows.key(slot).unwrap_or(0), (0..rows.columns()).map(|column| shown(rows.value(column, slot))).collect::<Vec<_>>().join(",")))
                .collect();
            inserted.sort();
            let mut deleted: Vec<String> = changes.deleted_keys.iter().map(|key| format!("{key:x}")).collect();
            deleted.sort();
            let read: Option<Vec<String>> = changes.read.as_ref().map(|read| keyed(read).iter().map(|key| format!("{key:x}")).collect());
            eprintln!("TRACE hour {hour} status {:?} record {} read {read:?} inserted {inserted:?} deleted {deleted:?} written {cells:?}", status, hex(&blake3::hash(out).as_bytes()[..6]));
        }
        if out.len() > empty {
            self.chain.update(&(out.len() as u64).to_le_bytes());
            self.chain.update(out);
        }
        self.hours += 1;
    }

    fn log_end<'t>(&mut self, count: u64, listed: &Listed, text: &dyn Fn(u32) -> Option<&'t [u8]>) -> (String, String, usize) {
        let chain = std::mem::replace(&mut self.chain, blake3::Hasher::new()).finalize();
        self.hours = 0;
        let mut out = Vec::new();
        if let Some((status, sampled)) = self.status {
            put_status(&mut out, status, sampled, text);
        }
        out.push(b'L');
        out.extend_from_slice(&count.to_le_bytes());
        let mut state = blake3::Hasher::new();
        state.update(&out);
        for ordinal in listed.ones() {
            state.update(&ordinal.to_le_bytes());
        }
        (hex(&chain.as_bytes()[..16]), hex(&state.finalize().as_bytes()[..16]), listed.len())
    }

    fn block_end<'t>(&mut self, rows: &dyn Rows, view: Option<Vec<u32>>, text: &dyn Fn(u32) -> Option<&'t [u8]>) -> (String, String, usize) {
        let chain = std::mem::replace(&mut self.chain, blake3::Hasher::new()).finalize();
        self.hours = 0;
        let mut state = blake3::Hasher::new();
        let mut out = Vec::new();
        if let Some((status, sampled)) = self.status {
            put_status(&mut out, status, sampled, text);
        }
        if let Some(view) = view {
            out.push(b'R');
            let mut keys: Vec<u128> = view.iter().filter_map(|&slot| rows.key(slot)).collect();
            keys.sort_unstable();
            keys.iter().for_each(|key| out.extend_from_slice(&key.to_le_bytes()));
        }
        state.update(&out);
        let mut live: Vec<(u128, u32)> = rows.live().into_iter().map(|slot| (rows.key(slot).unwrap_or(u128::MAX), slot)).collect();
        live.sort_unstable();
        for &(key, slot) in &live {
            out.clear();
            out.extend_from_slice(&key.to_le_bytes());
            for column in 0..rows.columns() {
                put_value(&mut out, rows.value(column, slot));
            }
            state.update(&out);
            if self.traced {
                eprintln!("DUMP {key:x} {}", (0..rows.columns()).map(|column| shown(rows.value(column, slot))).collect::<Vec<_>>().join(","));
            }
        }
        (hex(&chain.as_bytes()[..16]), hex(&state.finalize().as_bytes()[..16]), live.len())
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("journal") => journal_mode(&args[1..]),
        _ => Err(invalid(USAGE)),
    }
}

const USAGE: &str = "change-digest journal <session directory> <capture> [--times=<factors>] [--start=<block> --start-file=<file>] [--hours=N]";

#[derive(Clone, Default)]
struct Archive(std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>);

impl replay_columnar::store::StringSource for Archive {
    fn text(&mut self, id: u32) -> io::Result<Option<Vec<u8>>> {
        Ok(self.0.lock().map_err(|_| invalid("The archive's lock is poisoned"))?.get(id as usize).cloned())
    }
}

fn journal_mode(args: &[String]) -> io::Result<()> {
    use replay_journal::{columnar_journal::{Record, Source}, multiplied::{Factors, Multiplied, Start}};
    use replay_columnar::{
        manifest::Manifest,
        store::{Store, journal::Journal as Adapter},
    };
    let [directory, capture, rest @ ..] = args else {
        return Err(invalid(USAGE));
    };
    let capture: u32 = capture.parse().map_err(|_| invalid(USAGE))?;
    let (mut block, mut file, mut limit, mut times) = (None, None, u64::MAX, None);
    for option in rest {
        if let Some(given) = option.strip_prefix("--start=") {
            block = Some(given.parse::<u32>().map_err(|_| invalid(USAGE))?);
        } else if let Some(given) = option.strip_prefix("--start-file=") {
            file = Some(std::path::PathBuf::from(given));
        } else if let Some(given) = option.strip_prefix("--hours=") {
            limit = given.parse().map_err(|_| invalid(USAGE))?;
        } else if let Some(given) = option.strip_prefix("--times=") {
            times = Some(Factors::read(std::path::Path::new(given))?);
        } else {
            return Err(invalid(USAGE));
        }
    }
    let start = match (block, file) {
        (None, None) => None,
        (Some(block), Some(file)) => Some(Start { block, file }),
        _ => return Err(invalid(USAGE)),
    };
    let first_block = start.as_ref().map_or(0, |start| start.block + 1);
    let tables = TableId::ALL.len();
    let factors = times.unwrap_or_else(|| Factors { factor: vec![1; tables], in_phase: vec![false; tables] });
    let mut source = Multiplied::open(std::path::Path::new(directory), capture, factors, start)?;
    let derived: Vec<_> = TableId::ALL.into_iter().filter(|table| table.is_derived()).map(TableId::index).collect();
    let kinds = schema()?;
    let columns: Vec<usize> = kinds.iter().map(Vec::len).collect();
    let digested: Vec<usize> = (0..kinds.len()).filter(|table| !derived.contains(table)).collect();
    let archive = Archive::default();
    let mut store = Store::new(kinds.clone(), replay_recording::schema::keeps_last().to_vec());
    store.declare_logs(&replay_data::rows::logs())?;
    store.read_strings_from(Box::new(archive.clone()));
    let mut adapter = Adapter::leaving(&derived, replay_recording::schema::names());
    let mut digests: Vec<TableDigest> = (0..kinds.len()).map(TableDigest::for_table).map(TableDigest::at_run_start).collect();
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut whole = blake3::Hasher::new();
    let (mut lines, mut ordinal, mut hours) = (0_u64, 0_u32, 0_u64);
    let mut run_seen = false;
    let started = std::time::Instant::now();
    let mut scratch = Vec::new();
    let mut emit = |store: &Store, digests: &mut [TableDigest], ordinal: u32, hours: u64, out: &mut io::BufWriter<_>| -> io::Result<()> {
        let block = first_block + ordinal / BLOCK;
        for &table in &digested {
            let held = store.table_state(table).expect("a schema table");
            let rows = Stored { table: held, kinds: store.kinds(table), store };
            let text = |id: u32| store.strings().get(id);
            let (chain, state, live) = match (held.count(), held.listed()) {
                (Some(count), Some(listed)) => digests[table].log_end(count, listed, &text),
                _ => digests[table].block_end(&rows, held.view().map(<[u32]>::to_vec), &text),
            };
            let line = format!("0 {block} {:?} {chain} {state} {live}", TableId::ALL[table]);
            whole.update(line.as_bytes());
            whole.update(b"\n");
            writeln!(out, "{line}")?;
            lines += 1;
        }
        eprintln!("{}", serde_json::json!({ "block": block, "hours": hours, "seconds": started.elapsed().as_secs_f64(), "store": store.bytes().0.total() }));
        Ok(())
    };
    loop {
        if hours >= limit {
            break;
        }
        let Some(record) = source.record()? else { break };
        match record {
            Record::Run { first_hour, .. } => {
                if std::mem::replace(&mut run_seen, true) {
                    return Err(invalid("change-digest journal digests a journal of one run, and this one holds another"));
                }
                store.begin_run(first_hour);
                ordinal = 0;
            }
            Record::Hour { manifest, mut sections, .. } => {
                let manifest = Manifest::read(manifest, &columns)?;
                archive.0.lock().map_err(|_| invalid("The archive's lock is poisoned"))?.extend(manifest.appends.iter().map(|text| text.to_vec()));
                adapter.begin_hour(&mut store, &manifest)?;
                for entry in &manifest.sections {
                    let bytes = sections.next(entry.bytes)?;
                    adapter.section(&mut store, entry, bytes)?;
                }
                adapter.applied(&mut store);
                for &table in &digested {
                    let held = store.table_state(table).expect("a schema table");
                    let log = &store.log().tables[table];
                    let mut changes = HourChanges::default();
                    if held.is_log() {
                        changes.inserted = (0..log.appended).collect();
                        changes.forgotten = log.forgotten.iter().flat_map(Clone::clone).collect();
                        let view = store.view(table);
                        let rows = Stored { table: view.state(), kinds: store.kinds(table), store: &store };
                        let text = |id: u32| store.strings().get(id);
                        digests[table].hour(manifest.hour, (held.status(), held.sampled_at()), &rows, &changes, &text, &mut scratch);
                        continue;
                    }
                    if log.whole {
                        changes.inserted = held.rows().collect();
                        changes.read = held.view().map(<[u32]>::to_vec);
                    } else if log.present {
                        changes.read = held.view().map(<[u32]>::to_vec);
                        changes.deleted_keys = log.deleted.iter().map(|&(_, key)| key).collect();
                        changes.inserted = log.inserted.clone();
                        changes.written = log
                            .written_columns()
                            .flat_map(|(column, slots)| slots.iter().map(move |&slot| (slot, usize::from(column))))
                            .collect();
                        changes.written.sort_unstable();
                        changes.touched = log.touched.clone();
                    }
                    let rows = Stored { table: held, kinds: store.kinds(table), store: &store };
                    let text = |id: u32| store.strings().get(id);
                    digests[table].hour(manifest.hour, (held.status(), held.sampled_at()), &rows, &changes, &text, &mut scratch);
                }
                store.end_hour(&mut unit::Discard)?;
                adapter.moved(&mut store);
                hours += 1;
                if ordinal % BLOCK == BLOCK - 1 {
                    emit(&store, &mut digests, ordinal, hours, &mut out)?;
                    store.end_block();
                    adapter.shed(&mut store);
                } else if ordinal == 0 {
                    adapter.shed(&mut store);
                }
                ordinal += 1;
            }
            Record::Finish { .. } => break,
            _ => {}
        }
        source.advance();
    }
    if ordinal % BLOCK != 0 {
        emit(&store, &mut digests, ordinal - 1, hours, &mut out)?;
    }
    writeln!(out, "lines {lines} digest {}", hex(&whole.finalize().as_bytes()[..16]))?;
    out.flush()?;
    eprintln!("{}", serde_json::json!({ "store_alone": true, "hours": hours, "seconds": started.elapsed().as_secs_f64(), "multiplier_s": source.spent.as_secs_f64() }));
    Ok(())
}

struct Stored<'a> {
    table: &'a TableState,
    kinds: &'a [Kind],
    store: &'a replay_columnar::store::Store,
}

impl Rows for Stored<'_> {
    fn columns(&self) -> usize {
        self.kinds.len()
    }

    fn key(&self, slot: u32) -> Option<u128> {
        self.table.key(slot)
    }

    fn live(&self) -> Vec<u32> {
        self.table.rows().collect()
    }

    fn value(&self, column: usize, slot: u32) -> Value<'_> {
        match self.table.value(column, slot) {
            Held::Unrecorded => Value::Unrecorded,
            Held::Missing => Value::Missing,
            Held::Number(bits) => {
                let signed = matches!(self.kinds[column], Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64 | Kind::OptionalI32 | Kind::OptionalI64);
                Value::Number(if signed { i128::from(bits as i64) } else { i128::from(bits) })
            }
            Held::Text(id) => Value::Text(self.store.strings().get(id), id),
            Held::List(bytes) => Value::Bytes(bytes),
        }
    }
}
