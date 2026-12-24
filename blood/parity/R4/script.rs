mod hours;

use std::io;
use std::sync::Arc;

use recording_format::writer::cycle::{self, Layout, Pending, chained_body};
use recording_format::{
    ALL_CHUNKS, Capture, Carry, Cell, Class, CloseRule, CloseRules, Codec, ColumnKind, ColumnSpec, EpochEntry, Field, FileWriter, FormDecl, FormId, FormKind, Order, OwnedCell, ReadAt, RecordingFile,
    Refresh, RunDir, RunId, RunStart, Seed, Shape, Standing, StartReason, StringId, TableId, TableSpec, Value,
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
struct Script(Vec<u8>);

impl Script {
    fn u8(&mut self, value: u8) -> &mut Self {
        self.0.push(value);
        self
    }
    fn num(&mut self, mut value: u64) -> &mut Self {
        while value >= 0x80 {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
        self
    }
    fn int(&mut self, value: i64) -> &mut Self {
        self.num(((value << 1) ^ (value >> 63)) as u64)
    }
    fn blob(&mut self, bytes: &[u8]) -> &mut Self {
        self.num(bytes.len() as u64);
        self.0.extend_from_slice(bytes);
        self
    }
    fn key(&mut self, key: u128) -> &mut Self {
        self.0.extend_from_slice(&key.to_le_bytes());
        self
    }
    fn cell(&mut self, cell: Cell<'_>) -> &mut Self {
        match cell {
            Cell::Value(Value::Number(number)) => self.u8(0).int(number),
            Cell::Value(Value::Bytes(bytes)) => self.u8(1).blob(bytes),
            Cell::Missing(reason) => self.u8(2).num(u64::from(reason.0)),
            Cell::Unrecorded => self.u8(3),
            Cell::Absent => self.u8(4),
        }
    }
    fn standing(&mut self, standing: Standing) -> &mut Self {
        match standing {
            Standing::Complete => self.u8(0).num(0),
            Standing::Truncated { missing } => self.u8(1).num(u64::from(missing)),
            Standing::Unavailable(text) => self.u8(2).num(u64::from(text.0)),
            Standing::NotRecorded(text) => self.u8(3).num(u64::from(text.0)),
            Standing::Withheld(text) => self.u8(4).num(u64::from(text.0)),
        }
    }
    fn begin(&mut self, run: RunId, start: &RunStart) {
        self.u8(1).num(u64::from(run.0)).int(i64::from(start.first)).num(start.branch.unwrap_or(0));
    }
    fn table(&mut self, spec: &TableSpec) {
        let (space, id) = match spec.table {
            TableId::Recorded(id) => (0, id),
            TableId::Form(form) => (1, form.0),
            TableId::Carry(form) => (2, form.0),
        };
        self.u8(2).u8(space).num(u64::from(id)).u8(u8::from(spec.shape == Shape::Log)).u8(u8::from(spec.order == Order::Spatial));
        match spec.refresh {
            Refresh::Hourly => self.u8(0).num(0),
            Refresh::Daily { slot } => self.u8(1).num(u64::from(slot)),
            Refresh::Sliced => self.u8(2).num(0),
            Refresh::Static => self.u8(3).num(0),
        };
        self.u8(u8::from(spec.truncatable)).u8(u8::from(spec.capture == Capture::Map)).num(spec.owner.map_or(0, |field| u64::from(field) + 1));
        self.num(spec.columns.len() as u64);
        for column in &spec.columns {
            match column.field {
                Field::Alive => self.num(0),
                Field::Read => self.num(1),
                Field::Slot => self.num(2),
                Field::Value(at) => self.num(3 + u64::from(at)),
            };
            self.u8(u8::from(column.kind == ColumnKind::Bytes)).u8(match column.class {
                Class::Hourly => 0,
                Class::Daily => 1,
                Class::Rare => 2,
            });
        }
    }
}

struct Read<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Read<'a> {
    fn u8(&mut self) -> u8 {
        self.at += 1;
        self.bytes[self.at - 1]
    }
    fn num(&mut self) -> u64 {
        let (mut value, mut shift) = (0u64, 0);
        loop {
            let byte = self.u8();
            value |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return value;
            }
            shift += 7;
        }
    }
    fn int(&mut self) -> i64 {
        let value = self.num();
        ((value >> 1) as i64) ^ -((value & 1) as i64)
    }
    fn raw(&mut self, count: usize) -> &'a [u8] {
        self.at += count;
        &self.bytes[self.at - count..self.at]
    }
    fn blob(&mut self) -> &'a [u8] {
        let count = self.num() as usize;
        self.raw(count)
    }
    fn text(&mut self) -> &'a str {
        std::str::from_utf8(self.blob()).expect("a text")
    }
    fn key(&mut self) -> u128 {
        u128::from_le_bytes(self.raw(16).try_into().expect("a key"))
    }
    fn cell(&mut self) -> Cell<'a> {
        match self.u8() {
            0 => Cell::number(self.int()),
            1 => Cell::bytes(self.blob()),
            2 => Cell::Missing(StringId(self.num() as u32)),
            3 => Cell::Unrecorded,
            _ => Cell::Absent,
        }
    }
    fn spec(&mut self) -> TableSpec {
        let space = self.u8();
        let id = self.num() as u16;
        let table = match space {
            0 => TableId::Recorded(id),
            1 => TableId::Form(FormId(id)),
            _ => TableId::Carry(FormId(id)),
        };
        let shape = if self.u8() == 1 { Shape::Log } else { Shape::State };
        let order = if self.u8() == 1 { Order::Spatial } else { Order::Birth };
        let refresh = self.u8();
        let slot = self.num() as u32;
        let refresh = match refresh {
            0 => Refresh::Hourly,
            1 => Refresh::Daily { slot },
            2 => Refresh::Sliced,
            _ => Refresh::Static,
        };
        let truncatable = self.u8() == 1;
        let capture = if self.u8() == 1 { Capture::Map } else { Capture::Full };
        let owner = match self.num() {
            0 => None,
            field => Some(field as u16 - 1),
        };
        let columns = (0..self.num())
            .map(|_| {
                let field = match self.num() {
                    0 => Field::Alive,
                    1 => Field::Read,
                    2 => Field::Slot,
                    at => Field::Value(at as u16 - 3),
                };
                let kind = if self.u8() == 1 { ColumnKind::Bytes } else { ColumnKind::Number };
                let class = match self.u8() {
                    0 => Class::Hourly,
                    1 => Class::Daily,
                    _ => Class::Rare,
                };
                ColumnSpec { field, kind, class }
            })
            .collect();
        TableSpec { table, shape, order, refresh, truncatable, capture, owner, columns }
    }
}

const CHAIN: &str = "recorder.records";
const RESUME: &str = "recorder.resume";

#[derive(Clone, Default)]
struct Shared {
    bytes: Arc<std::sync::RwLock<Vec<u8>>>,
    is_file: bool,
}

impl Shared {
    fn all(&self) -> Vec<u8> {
        self.bytes.read().expect("the bytes").clone()
    }
}

impl ReadAt for Shared {
    fn len(&self) -> io::Result<u64> {
        Ok(self.bytes.read().expect("the bytes").len() as u64)
    }
    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        out.copy_from_slice(self.bytes.read().expect("the bytes").get(at as usize..at as usize + out.len()).ok_or(io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }
}

impl recording_format::Sink for Shared {
    fn len(&self) -> u64 {
        self.bytes.read().expect("the bytes").len() as u64
    }
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.bytes.write().expect("the bytes").extend_from_slice(bytes);
        Ok(())
    }
    fn sync(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn read_at(&self, at: u64, out: &mut [u8]) -> io::Result<()> {
        ReadAt::read_at(self, at, out)
    }
    fn write_at(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.bytes.write().expect("the bytes")[at as usize..at as usize + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }
    fn set_len(&mut self, length: u64) -> io::Result<()> {
        self.bytes.write().expect("the bytes").resize(length as usize, 0);
        Ok(())
    }
    fn reader(&self) -> Option<Arc<dyn ReadAt + Send + Sync>> {
        self.is_file.then(|| Arc::new(self.clone()) as Arc<dyn ReadAt + Send + Sync>)
    }
}

fn empty() -> Shared {
    Shared { bytes: Arc::default(), is_file: std::env::var_os("R4_FILE").is_some() }
}

struct Play {
    writer: Option<FileWriter<Shared>>,
    rules: CloseRules,
    codec: Codec,
    floor: u64,
}

impl Play {
    fn writer(&mut self) -> &mut FileWriter<Shared> {
        self.writer.as_mut().expect("a writer")
    }

    fn open(&mut self, length: u64) -> Res<RecordingFile> {
        let bytes = self.writer().sink().all()[..length as usize].to_vec();
        Ok(RecordingFile::open(Arc::new(bytes) as Arc<dyn ReadAt + Send + Sync>)?)
    }

    fn laid(&mut self, length: u64, from: u64, settled: bool, budget: u64) -> Res<cycle::Image> {
        let input = self.open(length)?;
        let how = Layout { codec: self.codec, budget, threads: 1, chains: &[CHAIN], pace: &|| true, spent: None };
        Ok(if settled { cycle::layout_settled(&input, from, &how)? } else { cycle::layout(&input, from, &how)? })
    }
}

fn play(script: &[u8], trace: bool) -> Res<Vec<u8>> {
    let mut read = Read { bytes: script, at: 0 };
    let mut play = Play { writer: None, rules: CloseRules::LIVE, codec: Codec::Zstd, floor: 0 };
    let (mut run, mut hour) = (RunId(0), 0i32);
    let mut waiting: Option<(u64, u64)> = None;
    while read.at < script.len() {
        let op = read.u8();
        if op == 0x18 {
            let mut rule = || CloseRule { r: read.num() as u32, floor: read.num() as i32, ceiling: read.num() as i32 };
            play.rules = CloseRules { hourly: rule(), daily: rule(), rare: rule() };
            continue;
        }
        if play.writer.is_none() {
            let mut writer = FileWriter::create(empty())?.with_codec(play.codec).with_rules(play.rules);
            writer.set_parallel_compression(false);
            play.writer = Some(writer);
        }
        match op {
            1 => {
                run = RunId(read.num() as u32);
                hour = read.int() as i32;
                let branch = read.num();
                let start = RunStart { first: hour, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: (branch > 0).then_some(branch), loaded: None };
                play.writer().begin_run(run, start)?;
            }
            2 => {
                let spec = read.spec();
                play.writer().run(run).expect("a run").declare(spec);
            }
            3 => {
                let text = read.text();
                play.writer().run(run).expect("a run").lexicon().id(text);
            }
            4 => {
                let (table, key, fill) = (read.num() as u32, read.key(), read.u8() == 1);
                let table = play.writer().run(run).expect("a run").state(table).expect("a state table");
                if fill { table.born_for_fill(key) } else { table.born(key) };
            }
            5 => {
                let (table, row) = (read.num() as u32, read.num() as u32);
                play.writer().run(run).expect("a run").state(table).expect("a state table").died(row);
            }
            6 => {
                let (table, row, field) = (read.num() as u32, read.num() as u32, read.num() as u16);
                let cell = read.cell();
                play.writer().run(run).expect("a run").state(table).expect("a state table").set(row, field, cell);
            }
            7 => {
                let (table, row, was) = (read.num() as u32, read.num() as u32, read.u8() == 1);
                play.writer().run(run).expect("a run").state(table).expect("a state table").read(row, was);
            }
            8 => {
                let (table, row, slot) = (read.num() as u32, read.num() as u32, read.num() as u32);
                play.writer().run(run).expect("a run").state(table).expect("a state table").slot(row, slot);
            }
            9 => {
                let table = read.num() as u32;
                let (tag, number) = (read.u8(), read.num() as u32);
                let standing = match tag {
                    0 => Standing::Complete,
                    1 => Standing::Truncated { missing: number },
                    2 => Standing::Unavailable(StringId(number)),
                    3 => Standing::NotRecorded(StringId(number)),
                    _ => Standing::Withheld(StringId(number)),
                };
                let held = play.writer().run(run).expect("a run");
                if let Some(table) = held.state(table) {
                    table.standing(standing);
                } else {
                    held.log(table).expect("a log").standing(standing);
                }
            }
            10 => {
                let (table, key) = (read.num() as u32, read.key());
                let cells: Vec<Cell<'_>> = (0..read.num()).map(|_| read.cell()).collect();
                play.writer().run(run).expect("a run").log(table).expect("a log").born(key, &cells);
            }
            11 => {
                let (table, row, field) = (read.num() as u32, read.num(), read.num() as u16);
                let cell = read.cell();
                play.writer().run(run).expect("a run").log(table).expect("a log").amend(row, field, cell);
            }
            12 => {
                play.writer().end_hour(run, hour)?;
                hour += 1;
            }
            13 => {
                play.writer().commit()?;
                if trace {
                    println!("commit {} at {}: {} bytes", play.writer().revision(), hour - 1, play.writer().sink().all().len());
                    println!("memory {}", play.writer().memory_bytes().total());
                }
            }
            14 => {
                let drop: Vec<u32> = (0..read.num()).map(|_| read.num() as u32).collect();
                play.writer().finish_run_dropping(run, &drop)?;
            }
            15 => {
                let (name, format, bytes) = (read.text(), read.num() as u32, read.blob());
                play.writer().fact(name, format, bytes)?;
            }
            16 => {
                let (name, bytes) = (read.text(), read.blob());
                play.writer().named(name, bytes)?;
            }
            17 => {
                let name = read.text().to_owned();
                let kind = [FormKind::Totals, FormKind::Log, FormKind::Spans, FormKind::Points][usize::from(read.u8())];
                let carry = [Carry::None, Carry::Local, Carry::Union, Carry::Add, Carry::Concatenate, Carry::Continue][usize::from(read.u8())];
                let seed = if read.u8() == 1 { Seed::Branch } else { Seed::Run };
                let carry_table = read.u8() == 1;
                let version = read.num() as u32;
                let derived = read.u8() == 1;
                play.writer().form(FormDecl { name, kind, carry, seed, carry_table, version, derived });
            }
            18 => {
                let writer = play.writer.take().expect("a writer");
                let mut sink = writer.into_sink();
                let file = RecordingFile::open(Arc::new(sink.all()) as Arc<dyn ReadAt + Send + Sync>)?;
                recording_format::Sink::set_len(&mut sink, file.revision().length)?;
                let mut writer = FileWriter::resume(sink, &file, play.codec, play.rules)?;
                writer.set_parallel_compression(false);
                play.writer = Some(writer);
                if let Some(open) = file.root().open.first() {
                    hour = open.through + 1;
                }
            }
            19 => {
                let table = read.num() as u32;
                play.writer().settle_whole_table(run, table, hour)?;
            }
            20 => {
                let chunk = read.blob();
                let body = chained_body(play.writer().named_extent(CHAIN), chunk);
                play.writer().named(CHAIN, &body)?;
            }
            21 => {
                let length = play.writer().sink().all().len() as u64;
                let floor = play.floor;
                let from = play.writer().settled()?.from(false).max(floor);
                if from < length {
                    play.writer().lay(Pending { length, from })?;
                    waiting = Some((length, from));
                }
            }
            22 => {
                let budget = read.num();
                if let Some((length, from)) = waiting.take() {
                    let image = play.laid(length, from, false, budget)?;
                    let floor = play.floor;
                    if play.writer().install(image)?.is_some() {
                        play.writer().settle(&[CHAIN], floor)?;
                    } else {
                        play.writer().unlay();
                    }
                }
            }
            23 => {
                let floor = play.floor;
                let mut had_pending = waiting.take().is_some();
                if had_pending {
                    play.writer().unlay();
                }
                play.writer().settle(&[CHAIN], floor)?;
                for _ in 0..2 {
                    let settled = play.writer().settled()?;
                    if !had_pending && settled.moving.is_none() && settled.revision == play.writer().revision() && settled.hours == play.writer().hours() {
                        break;
                    }
                    let length = play.writer().sink().all().len() as u64;
                    let from = settled.from(true).max(floor);
                    if from >= length {
                        break;
                    }
                    had_pending = false;
                    let image = play.laid(length, from, true, 24 << 20)?;
                    if play.writer().install(image)?.is_some() {
                        play.writer().settle(&[CHAIN], floor)?;
                    } else {
                        play.writer().unlay();
                    }
                }
            }
            25 => play.floor = play.writer().facts_floor(),
            26 => {
                let file = RecordingFile::open(Arc::new(play.writer().sink().all()) as Arc<dyn ReadAt + Send + Sync>)?;
                let mut out = FileWriter::create(empty())?;
                out.set_parallel_compression(false);
                let mut go = || true;
                out.copy_facts(&file)?;
                copy_beside_runs(&file, &mut out)?;
                let mut tightener = recording_format::writer::tighten::Tightener::new(&mut go)?;
                for held in file.runs() {
                    out.append_tightened_run(&file, &file.run_dir(held.run)?, &mut tightener)?;
                }
                out.mark_tight(file.identity())?;
                out.finish_rebuilt()?;
                play.writer = Some(out);
            }
            other => return Err(format!("unknown op {other} at {}", read.at).into()),
        }
    }
    if trace {
        println!("memory {:?}", play.writer().memory_bytes());
    }
    Ok(play.writer.take().map(|writer| writer.into_sink().all()).unwrap_or_default())
}

fn copy_beside_runs(file: &RecordingFile, out: &mut FileWriter<Shared>) -> Res<()> {
    let mut chunks = Vec::new();
    let mut next = file.root().named.iter().find(|(name, _)| name == CHAIN).map(|(_, extent)| *extent);
    while let Some(extent) = next {
        let raw = file.section(&extent)?;
        let (previous, chunk) = cycle::chain_link(&raw[1..])?;
        chunks.push(chunk.to_vec());
        next = previous;
    }
    for chunk in chunks.iter().rev() {
        let body = cycle::chained_body(out.named_extent(CHAIN), chunk);
        out.named(CHAIN, &body)?;
    }
    if let Some(held) = file.named(RESUME)? {
        out.named(RESUME, &entry(own_state(&held)))?;
    }
    for (name, extent) in &file.root().named {
        if ![CHAIN, RESUME, cycle::SETTLED, cycle::PENDING, recording_format::writer::tighten::TIGHT].contains(&name.as_str()) {
            out.copy_named_raw(file, name, extent)?;
        }
    }
    Ok(())
}

fn entry(state: &[u8]) -> Vec<u8> {
    let mut body = 1u32.to_le_bytes().to_vec();
    body.extend_from_slice(&[0; 17]);
    body.extend_from_slice(&(state.len() as u64).to_le_bytes());
    body.extend_from_slice(state);
    body
}

fn own_state(entry: &[u8]) -> &[u8] {
    let mut at = if entry[4] == 1 { 17 } else { 5 };
    for _ in 0..2 {
        at += 8 + u64::from_le_bytes(entry[at..at + 8].try_into().unwrap_or_default()) as usize;
    }
    &entry[at + 8..]
}

struct Events {
    list: Vec<(i32, u32, OwnedCell)>,
    at: usize,
}

fn entries(file: &RecordingFile, dir: &RunDir, table: usize, column: usize) -> Res<Vec<EpochEntry>> {
    let held = &dir.tables[table].columns[column];
    let mut out = Vec::new();
    for extent in held.years.iter().flatten() {
        out.extend(file.year_page(extent)?.epochs);
    }
    out.extend(held.recent.iter().cloned());
    out.sort_by_key(|entry| entry.first);
    Ok(out)
}

fn events(file: &RecordingFile, dir: &RunDir, table: usize, column: usize, through: i32) -> Res<Events> {
    let mut list = Vec::new();
    for (at, entry) in entries(file, dir, table, column)?.iter().enumerate() {
        if entry.first > through {
            break;
        }
        let epoch = file.epoch(entry, ALL_CHUNKS)?;
        if at == 0 {
            for row in 0..epoch.snapshot.len() as u32 {
                let cell = epoch.snapshot_cell(row);
                if cell != Cell::Absent {
                    list.push((epoch.first, row, cell.owned()));
                }
            }
        }
        for change in 0..epoch.changes.len() {
            let (hour, row, cell) = epoch.change(change);
            list.push((hour, row, cell.owned()));
        }
    }
    list.sort_by_key(|&(hour, row, _)| (hour, row));
    Ok(Events { list, at: 0 })
}

fn dump(path: &str, hours: i32, cycles: bool) -> Res<Vec<u8>> {
    let file = RecordingFile::open(Arc::new(std::fs::read(path)?) as Arc<dyn ReadAt + Send + Sync>)?;
    let mut out = Script::default();
    for form in &file.root().forms {
        out.u8(17).blob(form.name.as_bytes()).u8(form.kind as u8).u8(match form.carry {
            Carry::None => 0,
            Carry::Local => 1,
            Carry::Union => 2,
            Carry::Add => 3,
            Carry::Concatenate => 4,
            Carry::Continue => 5,
        });
        out.u8(u8::from(form.seed == Seed::Branch)).u8(u8::from(form.carry_table)).num(u64::from(form.version)).u8(u8::from(form.derived));
    }
    for fact in file.facts() {
        let (format, bytes) = file.fact(&fact.name)?.expect("a fact");
        out.u8(15).blob(fact.name.as_bytes()).num(u64::from(format)).blob(&bytes);
    }
    out.u8(25);
    for held in file.runs() {
        let dir = file.run_dir(held.run)?;
        let first = dir.start.first;
        let last = dir.through.min(first + hours - 1);
        out.begin(held.run, &dir.start);
        let lexicon = file.lexicon(&dir)?;
        for at in 0..lexicon.len() as u32 {
            out.u8(3).blob(lexicon.get(StringId(at)).expect("a word").as_bytes());
        }
        let count = dir.tables.len();
        let (mut columns, mut keys, mut cells, mut made) = (Vec::new(), Vec::new(), Vec::new(), vec![0u32; count]);
        let (mut logs, mut amends) = (Vec::new(), Vec::new());
        for (at, table) in dir.tables.iter().enumerate() {
            out.table(&table.spec);
            if table.spec.shape == Shape::Log {
                columns.push(Vec::new());
                keys.push(Vec::new());
                cells.push(Vec::new());
                let mut rows = Vec::new();
                for block in &table.log_blocks {
                    let block = file.log_rows(block)?;
                    for row in 0..block.rows() {
                        let cells: Vec<OwnedCell> = (0..block.fields.len()).map(|field| block.cell(row, field).owned()).collect();
                        rows.push((block.born[row], block.keys[row], cells));
                    }
                }
                let kinds: Vec<ColumnKind> = table.spec.columns.iter().map(|column| column.kind).collect();
                let mut later = Vec::new();
                for block in &table.amendments {
                    let block = file.amendments(block, &kinds)?;
                    for i in 0..block.len() {
                        later.push((block.hours[i], block.rows[i], block.fields[i], block.cell(i).owned()));
                    }
                }
                logs.push((rows, 0usize));
                amends.push((later, 0usize));
                continue;
            }
            logs.push((Vec::new(), 0));
            amends.push((Vec::new(), 0));
            let held: Vec<Events> = (0..table.columns.len()).map(|column| events(&file, &dir, at, column, last)).collect::<Res<_>>()?;
            keys.push(file.keys(table)?.into_keys());
            cells.push(vec![vec![OwnedCell::Absent; table.keys as usize]; table.columns.len()]);
            columns.push(held);
        }
        let mut standings = vec![0usize; count];
        for hour in first..=last {
            for at in 0..count {
                let table = &dir.tables[at];
                while let Some(&(from, standing)) = table.standings.runs().get(standings[at]).filter(|&&(from, _)| from == hour) {
                    let _ = from;
                    out.u8(9).num(at as u64).standing(standing);
                    standings[at] += 1;
                }
                if table.spec.shape == Shape::Log {
                    let (rows, next) = &mut logs[at];
                    while let Some((_, key, cells)) = rows.get(*next).filter(|row| row.0 == hour) {
                        out.u8(10).num(at as u64).key(*key).num(cells.len() as u64);
                        for cell in cells {
                            out.cell(cell.as_cell());
                        }
                        *next += 1;
                    }
                    let (later, next) = &mut amends[at];
                    while let Some((_, row, field, cell)) = later.get(*next).filter(|change| change.0 == hour) {
                        out.u8(11).num(at as u64).num(*row).num(u64::from(*field)).cell(cell.as_cell());
                        *next += 1;
                    }
                    continue;
                }
                let mut replaced = Vec::new();
                let alive = &mut columns[at][0];
                while let Some((_, row, cell)) = alive.list.get(alive.at).filter(|event| event.0 == hour) {
                    let (row, was) = (*row, cells[at][0][*row as usize] != OwnedCell::Absent);
                    if was {
                        out.u8(5).num(at as u64).num(u64::from(row));
                    }
                    if *cell != OwnedCell::Absent {
                        while made[at] < row {
                            out.u8(4).num(at as u64).key(keys[at][made[at] as usize]).u8(1);
                            out.u8(5).num(at as u64).num(u64::from(made[at]));
                            made[at] += 1;
                        }
                        made[at] = made[at].max(row + 1);
                        out.u8(4).num(at as u64).key(keys[at][row as usize]).u8(1);
                        if was {
                            replaced.push(row);
                        }
                    }
                    cells[at][0][row as usize] = cell.clone();
                    alive.at += 1;
                }
                for column in 1..columns[at].len() {
                    let field = table.spec.columns[column].field;
                    let held = &mut columns[at][column];
                    let mut changed = Vec::new();
                    while let Some((_, row, cell)) = held.list.get(held.at).filter(|event| event.0 == hour) {
                        cells[at][column][*row as usize] = cell.clone();
                        changed.push(*row);
                        held.at += 1;
                    }
                    changed.extend(&replaced);
                    changed.sort_unstable();
                    changed.dedup();
                    for row in changed {
                        if cells[at][0][row as usize] == OwnedCell::Absent {
                            continue;
                        }
                        let cell = cells[at][column][row as usize].as_cell();
                        match (field, cell) {
                            (Field::Read, Cell::Value(Value::Number(was))) => out.u8(7).num(at as u64).num(u64::from(row)).u8(was as u8),
                            (Field::Slot, Cell::Value(Value::Number(slot))) => out.u8(8).num(at as u64).num(u64::from(row)).num(slot as u64),
                            (Field::Value(value), cell) => out.u8(6).num(at as u64).num(u64::from(row)).num(u64::from(value)).cell(cell),
                            _ => &mut out,
                        };
                    }
                }
                if hour == first {
                    out.u8(19).num(at as u64);
                }
            }
            out.u8(12);
            let past = hour - first;
            if cycles && past % 24 == 0 {
                out.u8(20).blob(format!("records of hour {hour}, {}", "record ".repeat((past % 7) as usize * 40)).as_bytes());
                out.u8(16).blob(RESUME.as_bytes()).blob(&entry(&vec![(past / 24) as u8; 300 + past as usize]));
            }
            if past % 24 == 23 {
                out.u8(13);
                if cycles && past % 168 == 167 {
                    out.u8(21);
                }
                if cycles && past % 168 == 23 {
                    out.u8(22).num(24 << 20);
                }
            }
        }
        out.u8(14).num(0);
        if cycles {
            out.u8(23);
        }
    }
    Ok(out.0)
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(0x1405_7b7e_f767_814f);
        let value = self.0;
        (value ^ (value >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd) >> 20
    }
    fn below(&mut self, count: u64) -> u64 {
        self.next() % count.max(1)
    }
    fn one_in(&mut self, count: u64) -> bool {
        self.below(count) == 0
    }
}

fn number(dice: &mut Dice, shape: u64, hour: i32, row: u64) -> i64 {
    match shape {
        0 => dice.below(3) as i64,
        1 => i64::from(hour) * 100_000 + row as i64 * 7,
        2 => dice.next() as i64 - (1 << 42),
        3 => [i64::MIN, i64::MAX, 0, -1, i64::MIN + 1][dice.below(5) as usize],
        4 => i64::from(hour) - dice.below(5) as i64,
        5 => (dice.below(1000) as i64 - 500) * 10_000,
        6 => 4_000_000_000 + dice.below(100_000) as i64,
        _ => (row as i64) << (dice.below(40)),
    }
}

fn bytes(dice: &mut Dice, shape: u64, held: &[u8]) -> Vec<u8> {
    let mut out = held.to_vec();
    match shape {
        0 => return format!("name {}", dice.below(12)).into_bytes(),
        1 => {
            out.resize(48, 0);
            for _ in 0..1 + dice.below(3) {
                let at = dice.below(48) as usize;
                out[at] = dice.next() as u8;
            }
        }
        2 => {
            out.clear();
            let mut item = dice.below(50_000) as u32;
            for _ in 0..dice.below(30) {
                item += dice.below(9) as u32;
                out.extend_from_slice(&item.to_le_bytes());
            }
        }
        3 => {
            if out.len() > 2_000 || dice.one_in(9) {
                out.truncate(dice.below(300) as usize);
            }
            let at = dice.below(out.len() as u64 + 1) as usize;
            let more: Vec<u8> = (0..dice.below(40)).map(|_| dice.next() as u8).collect();
            out.splice(at..at, more);
            if out.len() > 30 && dice.one_in(3) {
                let at = dice.below(out.len() as u64 - 20) as usize;
                out.drain(at..at + 9);
            }
        }
        4 => {
            out.clear();
            for _ in 0..dice.below(12) {
                out.extend_from_slice(&(dice.below(900) | (1 + dice.below(3)) << 32).to_le_bytes());
            }
        }
        5 => return Vec::new(),
        _ => {
            out.clear();
            for _ in 0..dice.below(200) {
                out.push(dice.next() as u8);
            }
        }
    }
    out
}

struct MadeTable {
    spec: TableSpec,
    keys: Vec<u128>,
    alive: Vec<bool>,
    held: Vec<Vec<Vec<u8>>>,
    shapes: Vec<u64>,
    busy: u64,
    rows: u64,
    logged: u64,
}

fn made(seed: u64, hours: i32) -> Vec<u8> {
    let dice = &mut Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..8 {
        dice.next();
    }
    let mut out = Script::default();
    if !dice.one_in(4) {
        out.u8(0x18);
        for _ in 0..3 {
            let floor = 1 + dice.below(60);
            out.num(1 + dice.below(4)).num(floor).num(floor + dice.below(400));
        }
    }
    out.u8(15).blob(b"session facts").num(1).blob(&vec![7; 100 + dice.below(400) as usize]);
    out.u8(15).blob(b"made up").num(3).blob(&vec![9; dice.below(3000) as usize]);
    if dice.one_in(2) {
        out.u8(25);
    }
    let forms = dice.below(4);
    for form in 0..forms {
        out.u8(17).blob(format!("form {form}").as_bytes()).u8((form % 4) as u8).u8((form % 6) as u8).u8(0).u8(1).num(form).u8(u8::from(form > 1));
    }
    let mut hour = 60_000_000 + dice.below(1000) as i32;
    for run in 0..1 + dice.below(3) {
        out.begin(RunId(run as u32), &RunStart { first: hour, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(run + 1), loaded: None });
        let mut tables = Vec::new();
        for at in 0..2 + dice.below(5) {
            let refresh = [Refresh::Hourly, Refresh::Daily { slot: at as u32 }, Refresh::Sliced, Refresh::Static][dice.below(4) as usize];
            let class = |dice: &mut Dice| [Class::Hourly, Class::Daily, Class::Rare][dice.below(3) as usize];
            let kind = |dice: &mut Dice| if dice.one_in(3) { ColumnKind::Bytes } else { ColumnKind::Number };
            let fields = 1 + dice.below(7);
            let table = if at < forms { TableId::Carry(FormId(at as u16)) } else { TableId::Recorded(at as u16 * 3) };
            let spec = if dice.one_in(4) {
                TableSpec::log(table, &(0..fields).map(|_| kind(dice)).collect::<Vec<_>>())
            } else {
                let columns: Vec<_> = (0..fields).map(|_| (kind(dice), class(dice))).collect();
                let spec = TableSpec::state(table, refresh, dice.one_in(2), &columns);
                if dice.one_in(2) { spec.slotted() } else { spec }
            };
            out.table(&spec);
            let shapes = (0..fields).map(|_| dice.next()).collect();
            let rows = [3, 40, 300, 1_500, 20_000][dice.below(5) as usize];
            tables.push(MadeTable { spec, keys: Vec::new(), alive: Vec::new(), held: vec![Vec::new(); fields as usize], shapes, busy: 1 + dice.below(30), rows, logged: 0 });
        }
        let mut words = 0u64;
        let first = hour;
        let long = 1 + dice.below(hours as u64) as i32;
        let commit_every = 1 + dice.below(80) as i32;
        let cycle_every = 2 + dice.below(5) as i32;
        let mut commits = 0;
        while hour < first + long {
            if dice.one_in(20) || hour == first {
                out.u8(3).blob(format!("why {}", dice.below(40)).as_bytes());
                words += 1;
            }
            for (at, table) in tables.iter_mut().enumerate() {
                if dice.one_in(40) || hour == first {
                    let standing = match dice.below(5) {
                        0 => Standing::Complete,
                        1 => Standing::Truncated { missing: dice.below(300) as u32 },
                        2 => Standing::Unavailable(StringId(0)),
                        3 => Standing::NotRecorded(StringId(0)),
                        _ => Standing::Withheld(StringId(0)),
                    };
                    out.u8(9).num(at as u64).standing(standing);
                }
                let kinds: Vec<ColumnKind> = table.spec.columns.iter().filter(|column| matches!(column.field, Field::Value(_))).map(|column| column.kind).collect();
                let quiet = !dice.one_in(table.busy) && hour != first;
                if quiet {
                    continue;
                }
                let any = |dice: &mut Dice, table: &mut MadeTable, field: usize, row: usize| -> OwnedCell {
                    if table.held[field].len() <= row {
                        table.held[field].resize(row + 1, Vec::new());
                    }
                    match dice.below(24) {
                        0 => OwnedCell::Missing(if dice.one_in(3) { StringId(u32::MAX) } else { StringId(dice.below(words + 1) as u32) }),
                        1 => OwnedCell::Unrecorded,
                        _ if kinds[field] == ColumnKind::Bytes => {
                            let value = bytes(dice, table.shapes[field] % 7, &table.held[field][row]);
                            table.held[field][row] = value.clone();
                            OwnedCell::Bytes(value)
                        }
                        _ => OwnedCell::Number(number(dice, table.shapes[field] % 8, hour, row as u64)),
                    }
                };
                if table.spec.shape == Shape::Log {
                    let many = if dice.one_in(60) { 700 } else { 5 };
                    for _ in 0..dice.below(many) {
                        out.u8(10).num(at as u64).key(u128::from(dice.below(1 << 40)) << dice.below(70)).num(kinds.len() as u64);
                        for field in 0..kinds.len() {
                            let cell = any(dice, table, field, 0);
                            out.cell(cell.as_cell());
                        }
                        table.logged += 1;
                    }
                    if table.logged > 0 {
                        let many = if dice.one_in(2_000) { 40_000 } else if dice.one_in(30) { 400 } else { 4 };
                        for _ in 0..dice.below(many) {
                            let field = dice.below(kinds.len() as u64) as usize;
                            let cell = any(dice, table, field, 1);
                            out.u8(11).num(at as u64).num(table.logged - 1 - dice.below(table.logged.min(500))).num(field as u64).cell(cell.as_cell());
                        }
                    }
                    continue;
                }
                let births = if hour == first { dice.below(table.rows) } else { dice.below(table.rows / 200 + 3) };
                for _ in 0..births {
                    let key = if !table.keys.is_empty() && dice.one_in(3) {
                        table.keys[dice.below(table.keys.len() as u64) as usize]
                    } else {
                        match table.shapes[0] % 3 {
                            0 => u128::from(dice.below(1 << 30)),
                            1 => u128::from(dice.next()) << 64 | u128::from(table.keys.len() as u64),
                            _ => u128::from(dice.below(1 << 20)) << 24,
                        }
                    };
                    let row = match table.keys.iter().position(|&held| held == key) {
                        Some(row) => row,
                        None => {
                            table.keys.push(key);
                            table.alive.push(false);
                            table.keys.len() - 1
                        }
                    };
                    let fill = dice.one_in(2);
                    out.u8(4).num(at as u64).key(key).u8(u8::from(fill));
                    if table.alive[row] {
                        continue;
                    }
                    table.alive[row] = true;
                    if table.spec.column(Field::Slot).is_some() {
                        out.u8(8).num(at as u64).num(row as u64).num(dice.below(5000));
                    }
                    for field in 0..kinds.len() {
                        if dice.one_in(9) {
                            continue;
                        }
                        let cell = any(dice, table, field, row);
                        out.u8(6).num(at as u64).num(row as u64).num(field as u64).cell(cell.as_cell());
                    }
                }
                if table.keys.is_empty() {
                    continue;
                }
                let changes = if dice.one_in(9) { table.rows } else { table.rows / 40 + 3 };
                for _ in 0..dice.below(changes.min(3000)) {
                    let row = dice.below(table.keys.len() as u64) as usize;
                    if !table.alive[row] {
                        continue;
                    }
                    match dice.below(40) {
                        0 => {
                            table.alive[row] = false;
                            out.u8(5).num(at as u64).num(row as u64);
                        }
                        1 if table.spec.column(Field::Read).is_some() => {
                            out.u8(7).num(at as u64).num(row as u64).u8(dice.below(2) as u8);
                        }
                        _ => {
                            let field = dice.below(kinds.len() as u64) as usize;
                            let cell = any(dice, table, field, row);
                            out.u8(6).num(at as u64).num(row as u64).num(field as u64).cell(cell.as_cell());
                        }
                    }
                }
            }
            out.u8(12);
            hour += 1;
            if (hour - first) % commit_every == 0 {
                if dice.one_in(2) {
                    out.u8(20).blob(&vec![3; dice.below(900) as usize]);
                }
                out.u8(16).blob(RESUME.as_bytes()).blob(&entry(&vec![5; dice.below(4000) as usize]));
                out.u8(13);
                commits += 1;
                match commits % cycle_every {
                    0 => {
                        out.u8(21);
                    }
                    1 => {
                        out.u8(22).num(if dice.one_in(2) { 24 << 20 } else { dice.below(200_000) });
                    }
                    _ => {}
                }
                if dice.one_in(12) && commits % cycle_every != 0 {
                    out.u8(18);
                }
            }
        }
        let drop: Vec<u32> = (0..tables.len() as u32).filter(|&at| matches!(tables[at as usize].spec.table, TableId::Carry(_)) && dice.one_in(3)).collect();
        out.u8(14).num(drop.len() as u64);
        for table in drop {
            out.num(u64::from(table));
        }
        out.u8(23);
        hour += dice.below(300) as i32;
    }
    if dice.one_in(2) {
        out.u8(26);
    }
    out.0
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize, other: i64| args.get(at).and_then(|text| text.parse::<i64>().ok()).unwrap_or(other);
    match args[0].as_str() {
        "dump" => std::fs::write(&args[2], dump(&args[1], number(3, i64::from(i32::MAX / 2)) as i32, args.iter().any(|arg| arg == "--cycles"))?)?,
        "made" => std::fs::write(&args[2], made(args[1].parse()?, number(3, 600) as i32))?,
        "play" => std::fs::write(&args[2], play(&std::fs::read(&args[1])?, args.iter().any(|arg| arg == "--trace"))?)?,
        "seeds" => {
            for seed in number(1, 0)..number(2, 10) {
                let script = made(seed as u64, number(4, 600) as i32);
                let out = play(&script, false).map_err(|error| io::Error::other(format!("seed {seed}: {error}")))?;
                std::fs::write(format!("{}{seed}.script", args[3]), &script)?;
                std::fs::write(format!("{}{seed}.rust", args[3]), &out)?;
            }
        }
        "hours" => hours::seeds(number(1, 0) as u64, number(2, 10) as u64, &args[3], number(4, 300) as i32)?,
        "take-up" => hours::take_up(&args[1], &args[2])?,
        other => return Err(format!("unknown command {other}").into()),
    }
    Ok(())
}
