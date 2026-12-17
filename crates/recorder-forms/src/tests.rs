use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::sync::Arc;

use dataset_fixtures::shapes::{HistoryState, Hours, LogState, OpenRun, Want};
use dataset::State;
use dataset::log::{Child, Occurrence};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::Light;
use dataset::testing::{Begin, Campaign, Content, Covering, EARLY, HourPlan, Op, Plan, RunPlan, plans};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use recording_format::forms::{total_number, total_status};
use recording_format::scan::{column_at, log_at, spans_at};
use recording_format::{Carry, Evidence, Field, FileWriter, FormId, Hour, Join, Key, Lexicon, OwnedCell, RecordingFile, RunDir, RunId, RunStart, Standing, StartReason, StringId, TableId};
use recording_writer::{FormTables, Forms, HourIn, Recorded as RecordedTable, RunBegin, Transposer};
use widget_data::model::{Cell, Column, RowKey, Table};

use crate::chain::{ATTR_COLUMNS, ATTR_IN_PART, ATTR_KEY, ATTR_LABELS, ATTR_MISSING, ATTR_POPULATION, NAME, ROW, column_id, column_of, row_of};
use crate::decl::kept;
use crate::drive::{Driver, Folding};
use dataset::{Facts, Instance, Registration};
use crate::{CHILDREN, COUNTS, RecordedForms, TABLE, Writer, cells, logs, registration, streams};

struct Stretch {
    run: RunId,
    campaign: u32,
    first: Hour,
    last: Hour,
}

struct Recorded {
    campaign: Arc<Campaign>,
    bytes: Vec<u8>,
    stretches: Vec<Stretch>,
    carried: Option<bool>,
}

fn start(first: Hour) -> RunStart {
    RunStart { first, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None }
}

fn tables<'w>(writer: &'w mut FileWriter<Vec<u8>>, run: RunId) -> FormTables<'w> {
    let (registry, run) = writer.run_with_forms(run).expect("the run is open");
    FormTables::new(registry, run)
}

fn finish(writer: &mut FileWriter<Vec<u8>>, forms: &mut RecordedForms, run: RunId, last: Hour) -> io::Result<()> {
    forms.end_run(last, &mut tables(writer, run))?;
    writer.finish_run(run).map(drop)
}

fn record(plan: &Plan, covering: &Covering, stop: Option<(usize, bool)>, carried: Option<bool>) -> Recorded {
    record_with(&Facts { groups: Arc::new(plan.groups()), ..Facts::default() }, plan, covering, stop, carried)
}

struct Writing<'p> {
    facts: &'p Facts,
    raw: &'p [RecordedTable],
    stop: Option<(usize, bool)>,
    carried: Option<bool>,
    forms: RecordedForms,
    writer: FileWriter<Vec<u8>>,
    transposer: Option<Transposer>,
    stretches: Vec<Stretch>,
    open: Option<(RunId, Hour, u32)>,
    hours: usize,
    failed: Option<io::Error>,
}

impl<'p> Writing<'p> {
    fn new(facts: &'p Facts, raw: &'p [RecordedTable], stop: Option<(usize, bool)>, (carried, forms): (Option<bool>, RecordedForms)) -> Writing<'p> {
        Writing::with_writer(facts, raw, stop, (carried, forms), FileWriter::create(Vec::new()).expect("a new recording"))
    }

    fn with_writer(facts: &'p Facts, raw: &'p [RecordedTable], stop: Option<(usize, bool)>, (carried, forms): (Option<bool>, RecordedForms), writer: FileWriter<Vec<u8>>) -> Writing<'p> {
        Writing { facts, raw, stop, carried, forms, writer, transposer: None, stretches: Vec::new(), open: None, hours: 0, failed: None }
    }

    fn fork_resumed(&mut self, store: &replay_columnar::store::Store) -> io::Result<Writing<'p>> {
        let saved = self.forms.save()?;
        self.writer.commit()?;
        let committed_bytes = self.writer.sink().clone();
        let committed = RecordingFile::open(Arc::new(committed_bytes.clone())).map_err(|why| io::Error::other(why.to_string()))?;
        let mut resumed = RecordedForms::new(self.facts.clone());
        resumed.load(&saved, &committed)?;
        let again = resumed.save()?;
        if again != saved {
            let byte = again.iter().zip(&saved).position(|(a, b)| a != b).unwrap_or(again.len().min(saved.len()));
            return Err(io::Error::other(format!("forms saved again before their next hour hold {} bytes against the {} loaded, first differing at byte {byte}", again.len(), saved.len())));
        }
        let mut writer = FileWriter::resume(committed_bytes, &committed, recording_format::Codec::Packed, recording_format::CloseRules::START)
            .map_err(|why| io::Error::other(why.to_string()))?;
        writer.set_parallel_compression(false);
        let transposer = match self.open {
            Some((id, _, _)) => {
                let (mut registry, run_writer) = writer.run_with_forms(id).expect("the run is open");
                Some(Transposer::resumed(&mut registry, run_writer, self.raw, store, Vec::new())?)
            }
            None => None,
        };
        Ok(Writing {
            facts: self.facts,
            raw: self.raw,
            stop: None,
            carried: self.carried,
            forms: resumed,
            writer,
            transposer,
            stretches: self.stretches.iter().map(|s| Stretch { run: s.run, campaign: s.campaign, first: s.first, last: s.last }).collect(),
            open: self.open,
            hours: self.hours,
            failed: None,
        })
    }

    fn seen(&mut self, store: &replay_columnar::store::Store, run: u32, hour: Hour, recorded: bool) {
        if self.failed.is_none()
            && let Err(error) = self.hour(store, run, hour, recorded)
        {
            self.failed = Some(error);
        }
    }

    fn hour(&mut self, store: &replay_columnar::store::Store, run: u32, hour: Hour, recorded: bool) -> io::Result<()> {
        let parent = self.stretches.last().map(|stretch| stretch.run);
        self.hour_from(store, run, hour, recorded, parent)
    }

    fn hour_from(&mut self, store: &replay_columnar::store::Store, run: u32, hour: Hour, recorded: bool, parent: Option<RunId>) -> io::Result<()> {
        let continues = matches!(self.open, Some((_, last, at)) if at == run && last + 1 == hour);
        if (!recorded || !continues)
            && let Some((id, last, _)) = self.open.take()
        {
            finish(&mut self.writer, &mut self.forms, id, last)?;
        }
        if !recorded {
            return Ok(());
        }
        let first = !continues;
        if first {
            let id = RunId(self.stretches.len() as u32);
            let mut begun = start(hour);
            begun.join = parent.zip(self.carried).map(|(parent, carried)| Join { parent, hour, evidence: Evidence::Only, carried });
            let committed = begun.join.is_some().then(|| RecordingFile::open(Arc::new(self.writer.sink().clone()))).transpose().map_err(|why| io::Error::other(why.to_string()))?;
            self.writer.begin_run(id, begun.clone())?;
            let (mut registry, run_writer) = self.writer.run_with_forms(id).expect("the run is open");
            self.transposer = Some(Transposer::declare(&mut registry, run_writer, self.raw)?);
            self.forms.begin_run(&RunBegin { run: id, branch: 1, start: &begun, committed: committed.as_ref() }, &mut FormTables::new(registry, run_writer))?;
            self.stretches.push(Stretch { run: id, campaign: run, first: hour, last: hour });
        }
        let stretch = self.stretches.last_mut().expect("a stretch is open");
        stretch.last = hour;
        let id = stretch.run;
        let (_, run_writer) = self.writer.run_with_forms(id).expect("the run is open");
        self.transposer.as_mut().expect("a run declares its raw tables").hour(store, run_writer, hour)?;
        self.forms.hour(&HourIn { run: id, branch: 1, hour, first, store }, &mut tables(&mut self.writer, id))?;
        self.writer.end_hour(id, hour)?;
        self.open = Some((id, hour, run));
        self.hours += 1;
        if let Some((at, load)) = self.stop
            && at == self.hours
        {
            let saved = self.forms.save()?;
            self.writer.commit()?;
            if load {
                let committed = RecordingFile::open(Arc::new(self.writer.sink().clone())).map_err(|why| io::Error::other(why.to_string()))?;
                let mut resumed = RecordedForms::new(self.facts.clone());
                resumed.load(&saved, &committed)?;
                let again = resumed.save()?;
                if again != saved {
                    let byte = again.iter().zip(&saved).position(|(a, b)| a != b).unwrap_or(again.len().min(saved.len()));
                    return Err(io::Error::other(format!("forms saved again before their next hour hold {} bytes against the {} loaded, first differing at byte {byte}", again.len(), saved.len())));
                }
                self.forms = resumed;
            }
        }
        Ok(())
    }

    fn finished(mut self, campaign: Arc<Campaign>) -> Recorded {
        let (stretches, carried) = (std::mem::take(&mut self.stretches), self.carried);
        Recorded { campaign, bytes: self.into_bytes(), stretches, carried }
    }

    fn into_bytes(mut self) -> Vec<u8> {
        if let Some(error) = self.failed {
            panic!("the forms were not written: {error}");
        }
        if let Some((id, last, _)) = self.open.take() {
            finish(&mut self.writer, &mut self.forms, id, last).expect("the last run finishes");
        }
        self.writer.into_sink()
    }
}

fn packed_writer() -> FileWriter<Vec<u8>> {
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording").with_codec(recording_format::Codec::Packed);
    writer.set_parallel_compression(false);
    writer
}

fn record_each_packed(facts: &Facts, plan: &Plan, covering: &Covering, raw: &[RecordedTable], stop: Option<(usize, bool)>, variants: Vec<(Option<bool>, RecordedForms)>) -> Vec<Recorded> {
    let mut writings: Vec<Writing<'_>> = variants.into_iter().map(|variant| Writing::with_writer(facts, raw, stop, variant, packed_writer())).collect();
    let campaign = Arc::new(plan.write_seen_covering(covering, &mut |store, run, hour, recorded| {
        for writing in &mut writings {
            writing.seen(store, run, hour, recorded);
        }
    }));
    writings.into_iter().map(|writing| writing.finished(Arc::clone(&campaign))).collect()
}

fn record_each(facts: &Facts, plan: &Plan, covering: &Covering, stop: Option<(usize, bool)>, variants: Vec<(Option<bool>, RecordedForms)>) -> Vec<Recorded> {
    let raw: Vec<RecordedTable> = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writings: Vec<Writing<'_>> = variants.into_iter().map(|variant| Writing::new(facts, &raw, stop, variant)).collect();
    let campaign = Arc::new(plan.write_seen_covering(covering, &mut |store, run, hour, recorded| {
        for writing in &mut writings {
            writing.seen(store, run, hour, recorded);
        }
    }));
    writings.into_iter().map(|writing| writing.finished(Arc::clone(&campaign))).collect()
}

fn record_with(facts: &Facts, plan: &Plan, covering: &Covering, stop: Option<(usize, bool)>, carried: Option<bool>) -> Recorded {
    record_each(facts, plan, covering, stop, vec![(carried, RecordedForms::new(facts.clone()))]).pop().expect("one recording")
}

fn table_of(file: &RecordingFile, dir: &RunDir, name: &str) -> Option<usize> {
    let form = file.root().forms.iter().position(|decl| decl.name == name)?;
    dir.tables.iter().position(|held| held.spec.table == TableId::Form(FormId(form as u16)))
}

fn field(dir: &RunDir, table: usize, field: u16) -> usize {
    dir.tables[table].spec.column(Field::Value(field)).expect("a declared field")
}

thread_local! {
    static SCANNED: std::cell::RefCell<HashMap<(usize, u64, recording_format::EpochEntry), Arc<recording_format::Epoch>>> = std::cell::RefCell::new(HashMap::new());
    static DIRS: std::cell::RefCell<HashMap<(usize, u64, RunId), Arc<RunDir>>> = std::cell::RefCell::new(HashMap::new());
}

fn run_dir(file: &RecordingFile, run: RunId) -> Arc<RunDir> {
    let key = (std::ptr::from_ref(file) as usize, file.revision().length, run);
    DIRS.with(|held| held.borrow().get(&key).cloned()).unwrap_or_else(|| {
        let dir = Arc::new(file.run_dir(run).expect("the run directory reads"));
        DIRS.with(|held| held.borrow_mut().insert(key, Arc::clone(&dir)));
        dir
    })
}

fn scanned(file: &RecordingFile, dir: &RunDir, table: usize, column: usize, hour: Hour) -> Vec<OwnedCell> {
    let Some(entry) = file.epoch_entry(dir, table, column, hour).expect("the column's epoch is found") else { return Vec::new() };
    let key = (std::ptr::from_ref(file) as usize, file.revision().length, entry);
    let epoch = SCANNED.with(|held| held.borrow().get(&key).cloned()).unwrap_or_else(|| {
        let epoch = Arc::new(file.epoch(&key.2, recording_format::ALL_CHUNKS).expect("the epoch reads"));
        SCANNED.with(|held| held.borrow_mut().insert(key.clone(), Arc::clone(&epoch)));
        epoch
    });
    let column = epoch.column_at(hour);
    (0..column.len() as u32).map(|ordinal| column.get(ordinal, &epoch).owned()).collect()
}

fn fields(file: &RecordingFile, dir: &RunDir, table: usize, hour: Hour) -> (Vec<OwnedCell>, Vec<Vec<OwnedCell>>) {
    let read = |column: usize| scanned(file, dir, table, column, hour);
    let alive = read(0);
    let values = (0..dir.tables[table].spec.fields() as u16).map(|at| read(field(dir, table, at))).collect();
    (alive, values)
}

fn text(lexicon: &Lexicon, id: StringId) -> Arc<str> {
    Arc::from(lexicon.get(id).expect("a lexicon string"))
}

fn light(lexicon: &Lexicon, standing: Option<Standing>) -> Light {
    match standing {
        None => Light::Never,
        Some(Standing::NotRecorded(id)) => Light::Dark(Dark::Gap(text(lexicon, id))),
        Some(Standing::Unavailable(id)) => Light::Dark(Dark::Blind(text(lexicon, id))),
        Some(_) => Light::Lit,
    }
}

fn bytes_of(cell: &OwnedCell) -> &[u8] {
    match cell {
        OwnedCell::Bytes(bytes) => bytes,
        other => panic!("a bytes cell, not {other:?}"),
    }
}

fn number_of(cell: &OwnedCell) -> Option<i64> {
    match cell {
        OwnedCell::Number(number) => Some(*number),
        _ => None,
    }
}

fn total_cell(values: &[Vec<OwnedCell>], ordinal: usize) -> Cell {
    let status = bytes_of(&values[total_status(0) as usize][ordinal]);
    cells::joined(number_of(&values[total_number(0) as usize][ordinal]), status).expect("a totals cell reads")
}

#[derive(Default)]
struct HeldRow {
    rank: u64,
    key: Option<RowKey>,
    cells: HashMap<u32, Cell>,
}

impl HeldRow {
    fn take(&mut self, column: u32, rank: impl FnOnce() -> u64, cell: impl FnOnce() -> Cell) {
        match column {
            ROW => self.rank = rank(),
            NAME => match cell() {
                Cell::Key(key) => self.key = Some(key),
                other => panic!("a row's name is its key, not {other:?}"),
            },
            column => _ = self.cells.insert(column, cell()),
        }
    }
}

fn assembled(columns: Vec<Column>, rows: impl IntoIterator<Item = HeldRow>) -> Table {
    let mut out = Table::new(columns.clone());
    for held in rows {
        let cells: Vec<_> = columns.iter().map(|column| held.cells.get(&column_id(&column.key)).cloned().unwrap_or(Cell::Empty)).collect();
        out.push(held.key.expect("every written row names its key"), cells).expect("a rebuilt row fits");
    }
    out
}

fn withheld_at(file: &RecordingFile, dir: &RunDir, lexicon: &Lexicon, name: &str, hour: Hour) -> Option<Arc<str>> {
    let attrs = table_of(file, dir, &format!("{name}{TABLE}")).expect("the table's attributes are declared");
    match dir.tables[attrs].standings.at(hour) {
        Some(Standing::Withheld(id)) => Some(text(lexicon, id)),
        _ => None,
    }
}

fn chain_at(file: &RecordingFile, dir: &RunDir, lexicon: &Lexicon, name: &str, totals: bool, hour: Hour) -> State {
    let attrs = table_of(file, dir, &format!("{name}{TABLE}")).expect("the table's attributes are declared");
    let (_, values) = fields(file, dir, attrs, hour);
    let at = file.keys(&dir.tables[attrs]).expect("keys read").ordinal(ATTR_KEY).expect("the attributes row") as usize;
    let columns: Vec<Column> = cells::columns_of(bytes_of(&values[ATTR_COLUMNS as usize][at])).expect("columns read");
    let base_name = name.split('?').next().unwrap_or(name);
    let reg = registration(base_name).expect("a registered dataset");
    let decl = crate::decl::written_of(base_name).expect("a declared dataset");
    let columns = crate::named::labelled(reg.name(), columns, bytes_of(&values[ATTR_LABELS as usize][at]), &Facts::default()).expect("column labels read");
    let in_part = values.get(ATTR_IN_PART as usize).is_some_and(|column| matches!(&column[at], OwnedCell::Number(1)));
    let missing = match &values[ATTR_MISSING as usize][at] {
        OwnedCell::Missing(id) if in_part => Some(widget_data::missing::Missing::part(text(lexicon, *id))),
        OwnedCell::Missing(id) => Some(widget_data::missing::Missing::whole(text(lexicon, *id))),
        _ => None,
    };
    let population = cells::population_of(bytes_of(&values[ATTR_POPULATION as usize][at])).expect("population reads");
    let table = table_of(file, dir, name).expect("the form is declared");
    let (alive, values) = fields(file, dir, table, hour);
    assert_eq!(values.len(), 2);
    if !totals {
        let kept_columns: Vec<usize> = columns
            .iter()
            .enumerate()
            .filter_map(|(at, column)| reg.descriptor().column(&column.key).is_none_or(|spec| kept(decl, spec)).then_some(at))
            .collect();
        let mut ordered: Vec<(u64, RowKey, Vec<Cell>)> = Vec::new();
        for (ordinal, living) in alive.iter().enumerate() {
            if !matches!(living, OwnedCell::Number(_)) {
                continue;
            }
            let rank = number_of(&values[usize::from(crate::chain::PACKED_RANK)][ordinal]).expect("a rank") as u64;
            let raw = bytes_of(&values[usize::from(crate::chain::PACKED_ROW)][ordinal]);
            let (key, row_cells, name_key) = crate::chain::unpack_row(raw, &kept_columns, columns.len()).expect("a packed row reads");
            let _ = name_key;
            ordered.push((rank, key, row_cells));
        }
        ordered.sort_by_key(|(rank, ..)| *rank);
        let mut out = Table::new(columns);
        for (_, key, row_cells) in ordered {
            out.push(key, row_cells).expect("a rebuilt row fits");
        }
        return State { table: out, missing: missing.map(widget_data::missing::Missing::from), population };
    }
    let keys = file.keys(&dir.tables[table]).expect("keys read");
    let name_key = crate::named::naming_of(base_name).and_then(crate::named::Naming::key).map(column_id);
    let mut rows: BTreeMap<Key, HeldRow> = BTreeMap::new();
    for (ordinal, living) in alive.iter().enumerate() {
        if !matches!(living, OwnedCell::Number(_)) {
            continue;
        }
        let key: Key = keys.key(ordinal as u32).expect("an assigned ordinal");
        if Some(column_of(key)) == name_key {
            dataset::keyed::NameKey::of(bytes_of(&values[total_status(0) as usize][ordinal])).expect("a kept name key reads");
            continue;
        }
        let rank = || number_of(&values[total_number(0) as usize][ordinal]).expect("a rank") as u64;
        let cell = || total_cell(&values, ordinal);
        rows.entry(row_of(key)).or_default().take(column_of(key), rank, cell);
    }
    let mut ordered: Vec<HeldRow> = rows.into_values().collect();
    ordered.sort_by_key(|held| held.rank);
    State { table: assembled(columns, ordered), missing: missing.map(widget_data::missing::Missing::from), population }
}

fn shown(name: &str, state: &State) -> State {
    let decl = crate::decl::written_of(name.split('?').next().unwrap_or(name)).expect("a declared dataset");
    let descriptor = registration(decl.name).expect("a registered dataset").descriptor();
    let columns: Vec<Column> = state.table.columns().to_vec();
    let dropped: Vec<bool> = columns.iter().map(|column| descriptor.column(&column.key).is_some_and(|spec| !kept(decl, spec))).collect();
    let mut out = Table::new(columns);
    for row in state.table.rows() {
        let cells: Vec<_> = row.cells.iter().zip(&dropped).map(|(cell, &dropped)| if dropped { Cell::Empty } else { cell.clone() }).collect();
        out.push(row.key.clone(), cells).expect("a row fits");
    }
    State { table: out, missing: state.missing.clone(), population: state.population.clone() }
}

fn series_at(file: &RecordingFile, dir: &RunDir, lexicon: &Lexicon, table: usize, hour: Hour) -> (Light, BTreeMap<u64, Reading>) {
    let (alive, values) = fields(file, dir, table, hour);
    let keys = file.keys(&dir.tables[table]).expect("keys read");
    let mut lines = BTreeMap::new();
    for (ordinal, living) in alive.iter().enumerate() {
        if !matches!(living, OwnedCell::Number(_)) {
            continue;
        }
        let number = match &values[usize::from(streams::NUMBER)][ordinal] {
            OwnedCell::Number(value) => streams::Held::Number(*value),
            OwnedCell::Missing(id) => streams::Held::Missing(*id),
            _ => streams::Held::Other,
        };
        let mark = match &values[usize::from(streams::MARK)][ordinal] {
            OwnedCell::Number(streams::EXACT) => streams::Mark::Exact,
            OwnedCell::Missing(id) => streams::Mark::AtLeast(*id),
            _ => streams::Mark::Other,
        };
        let reading = streams::reading_of(number, mark, &|id| lexicon.get(id).map(Arc::from)).expect("a line reads");
        lines.insert(keys.key(ordinal as u32).expect("an assigned ordinal") as u64, reading);
    }
    (light(lexicon, dir.tables[table].standings.at(hour)), lines)
}

fn dark_of(light: Light) -> Option<Dark> {
    match light {
        Light::Dark(dark) => Some(dark),
        Light::Never | Light::Lit => None,
    }
}

fn history_at(file: &RecordingFile, dir: &RunDir, lexicon: &Lexicon, table: usize, hour: Hour) -> HistoryState {
    let spans = spans_at(file, dir, table, hour).expect("the spans read").unwrap_or_default();
    let mut open: Vec<OpenRun> = spans
        .iter()
        .map(|span| {
            let value = |at: usize| number_of(&span.values[at]).expect("a span value");
            OpenRun { key: span.key as u64, lane: value(0) as u64, id: value(1), start: span.from, held_before: value(2) != 0 }
        })
        .collect();
    open.sort_unstable();
    HistoryState { dark: dark_of(light(lexicon, dir.tables[table].standings.at(hour))), open }
}

fn log_cells(descriptor: &dataset::Descriptor, fields: &[Option<u16>], held: &[OwnedCell]) -> Vec<Cell> {
    descriptor.columns.iter().zip(fields).map(|(_, field)| field.map_or(Cell::Empty, |at| cells::cell(bytes_of(&held[at as usize])).expect("a log cell reads"))).collect()
}

fn child_of(decl: &crate::decl::Decl, descriptor: &dataset::Descriptor, child_fields: &[Option<u16>], hour: i32, held: &[OwnedCell]) -> Child {
    let at = child_fields.iter().flatten().count();
    let named = logs::names_children(decl).then(|| bytes_of(&held[at])).filter(|bytes| !bytes.is_empty()).map(|bytes| dataset::keyed::NameKey::of(bytes).expect("a child's name key reads"));
    Child { hour, cells: log_cells(descriptor, child_fields, held), named }
}

fn log_at_hour(file: &RecordingFile, dir: &RunDir, lexicon: &Lexicon, name: &str, hour: Hour) -> LogState {
    let decl = crate::decl::written_of(name).expect("a declared dataset");
    let descriptor = registration(name).expect("a registered dataset").descriptor();
    let fields = logs::fields(descriptor, decl);
    let child_fields = logs::child_fields(descriptor, decl);
    let table = table_of(file, dir, name).expect("the log is declared");
    let children = table_of(file, dir, &format!("{name}{CHILDREN}")).expect("the log's children are declared");
    let mut grown: BTreeMap<u64, Vec<Child>> = BTreeMap::new();
    for row in log_at(file, dir, children, hour).expect("children read") {
        let parent = number_of(&row.cells[logs::CHILD_PARENT as usize]).expect("a parent") as u64;
        let at = number_of(&row.cells[logs::CHILD_HOUR as usize]).expect("an hour") as i32;
        grown.entry(parent).or_default().push(child_of(decl, descriptor, &child_fields, at, &row.cells[logs::CHILD_FIRST_CELL as usize..]));
    }
    let occurrences = log_at(file, dir, table, hour)
        .expect("the log reads")
        .into_iter()
        .map(|row| Occurrence {
            born: row.born,
            id: number_of(&row.cells[logs::ID as usize]).expect("an id") as u64,
            index: logs::index_of(bytes_of(&row.cells[logs::INDEX as usize])).expect("an index reads"),
            cells: log_cells(descriptor, &fields, &row.cells[logs::FIRST_CELL as usize..]),
            children: grown.remove(&row.row).unwrap_or_default(),
            amended: number_of(&row.cells[logs::AMENDED as usize]).map(|at| at as i32),
        })
        .collect();
    LogState { light: dark_of(light(lexicon, dir.tables[table].standings.at(hour))), occurrences }
}

type Counted = BTreeMap<(u8, u64), i64>;

fn counts_at(file: &RecordingFile, dir: &RunDir, name: &str, hour: Hour) -> Counted {
    let table = table_of(file, dir, &format!("{name}{COUNTS}")).expect("an indexed log keeps its counts");
    let (alive, values) = fields(file, dir, table, hour);
    let keys = file.keys(&dir.tables[table]).expect("keys read");
    let mut counted = Counted::new();
    for (ordinal, living) in alive.iter().enumerate() {
        if !matches!(living, OwnedCell::Number(_)) {
            continue;
        }
        let key: Key = keys.key(ordinal as u32).expect("an assigned ordinal");
        counted.insert(((key >> 64) as u8, key as u64), number_of(&values[usize::from(logs::COUNT)][ordinal]).expect("a count"));
    }
    counted
}

fn counted(occurrences: &[Occurrence]) -> Counted {
    let mut counted = Counted::new();
    for occurrence in occurrences {
        let mut pairs = occurrence.index.clone();
        pairs.sort_unstable();
        pairs.dedup();
        for pair in pairs {
            *counted.entry(pair).or_default() += 1;
        }
    }
    counted
}

fn counts_on_line(file: &RecordingFile, reader: &recording::Reader, at: &recording::At, name: &str) -> Counted {
    let held = carried(reader, at, crate::cache::stored(reader, name).current().expect("the log is declared"));
    let recording::Carried::Log { rows } = &held.body else { panic!("{name} is a log") };
    let mut counted = Counted::new();
    for (stretch, _) in rows {
        let dir = run_dir(file, stretch.run);
        for (pair, count) in counts_at(file, &dir, name, stretch.last.min(at.hour)) {
            *counted.entry(pair).or_default() += count;
        }
    }
    counted
}

fn blank_log(name: &str, state: &LogState) -> LogState {
    let decl = crate::decl::written_of(name).expect("a declared dataset");
    let descriptor = registration(name).expect("a registered dataset").descriptor();
    let fields = logs::fields(descriptor, decl);
    let child_fields = logs::child_fields(descriptor, decl);
    let blank = |cells: &[Cell], fields: &[Option<u16>]| cells.iter().zip(fields).map(|(cell, field)| if field.is_some() { cell.clone() } else { Cell::Empty }).collect::<Vec<Cell>>();
    let occurrences = state
        .occurrences
        .iter()
        .map(|occurrence| Occurrence {
            cells: blank(&occurrence.cells, &fields),
            children: occurrence
                .children
                .iter()
                .map(|child| {
                    let named = child.named.clone().filter(|_| logs::names_children(decl));
                    let unnamed = named.as_ref().and_then(|key| logs::child_named_at(descriptor, decl, key)).unwrap_or_default();
                    let cells = blank(&child.cells, &child_fields).into_iter().enumerate().map(|(at, cell)| if unnamed.contains(&at) { Cell::Empty } else { cell }).collect();
                    Child { hour: child.hour, cells, named }
                })
                .collect(),
            ..occurrence.clone()
        })
        .collect();
    LogState { light: state.light.clone(), occurrences }
}

fn where_forms_differ(want: &[u8], got: &[u8]) -> String {
    let byte = want.iter().zip(got).position(|(a, b)| a != b).unwrap_or(want.len().min(got.len()));
    let at = format!("{} bytes against {}, first differing byte {byte}", want.len(), got.len());
    let (Ok(a), Ok(b)) = (RecordingFile::open(Arc::new(want.to_vec())), RecordingFile::open(Arc::new(got.to_vec()))) else { return format!("{at}; a file does not open") };
    let title = |table: &recording_format::TableDir| match table.spec.table {
        TableId::Form(form) | TableId::Carry(form) => format!("{:?} {}", table.spec.table, a.root().forms.get(usize::from(form.0)).map_or("?", |decl| decl.name.as_str())),
        table => format!("{table:?}"),
    };
    let blocks = |file: &RecordingFile, table: &recording_format::TableDir| -> [Vec<Vec<u8>>; 3] {
        let section = |extent: &recording_format::Extent| file.section(extent).expect("a section reads").to_vec();
        [table.key_blocks.iter().map(|block| section(&block.extent)).collect(), table.log_blocks.iter().map(|block| section(&block.extent)).collect(), table.amendments.iter().map(|block| section(&block.extent)).collect()]
    };
    type Epoch = ((Hour, Hour, bool, u32, u32), Vec<(Hour, Hour, u32, Vec<u8>)>);
    let stored = |file: &RecordingFile, column: &recording_format::ColumnDir| -> (Vec<Option<Vec<Epoch>>>, Vec<Epoch>) {
        let section = |extent: &recording_format::Extent| file.section(extent).expect("a section reads").to_vec();
        let epoch = |epoch: &recording_format::EpochEntry| ((epoch.first, epoch.last, epoch.closed, epoch.keys, epoch.changes), epoch.parts.iter().map(|part| (part.after, part.through, part.changes, section(&part.extent))).collect());
        let years = column.years.iter().map(|year| year.as_ref().map(|extent| file.year_page(extent).expect("a year page reads").epochs.iter().map(epoch).collect())).collect();
        (years, column.recent.iter().map(epoch).collect())
    };
    let named = |file: &RecordingFile| -> Vec<(String, Vec<u8>)> {
        let section = |extent: &recording_format::Extent| file.section(extent).expect("a section reads").to_vec();
        file.root().facts.iter().map(|fact| (format!("fact {} (format {})", fact.name, fact.format), section(&fact.extent))).chain(file.root().named.iter().map(|(name, extent)| (format!("named section {name}"), section(extent)))).collect()
    };
    if a.runs().len() != b.runs().len() {
        return format!("{at}: {} runs against {}", a.runs().len(), b.runs().len());
    }
    for (ra, rb) in a.runs().iter().zip(b.runs()) {
        let (da, db) = (a.run_dir(ra.run).expect("a run directory"), b.run_dir(rb.run).expect("a run directory"));
        let (la, lb) = (a.lexicon(&da).expect("a lexicon"), b.lexicon(&db).expect("a lexicon"));
        let run = ra.run.0;
        if da.tables.len() != db.tables.len() {
            let (sa, sb): (BTreeSet<String>, BTreeSet<String>) = (da.tables.iter().map(title).collect(), db.tables.iter().map(title).collect());
            return format!("{at}: run {run} holds {} tables against {}: only in the unbroken run {:?}, only in the resumed run {:?}", da.tables.len(), db.tables.len(), sa.difference(&sb).collect::<Vec<_>>(), sb.difference(&sa).collect::<Vec<_>>());
        }
        for (ta, tb) in da.tables.iter().zip(&db.tables) {
            let title = title(ta);
            if ta.spec != tb.spec {
                return format!("{at}: run {run}, {title}: declared as {:?} against {:?}", ta.spec, tb.spec);
            }
            if ta.standings != tb.standings {
                return format!("{at}: run {run}, {title}: standings {:?} against {:?}", ta.standings, tb.standings);
            }
            let (ka, kb) = (a.keys(ta).expect("keys"), b.keys(tb).expect("keys"));
            if ka.keys() != kb.keys() {
                let ordinal = ka.keys().iter().zip(kb.keys()).position(|(x, y)| x != y).unwrap_or(ka.keys().len().min(kb.keys().len()));
                let (sa, sb): (BTreeSet<Key>, BTreeSet<Key>) = (ka.keys().iter().copied().collect(), kb.keys().iter().copied().collect());
                let order = if sa == sb { "the same keys in another order" } else { "other keys" };
                return format!("{at}: run {run}, {title}: {order}, first differing at ordinal {ordinal}: {:x?} against {:x?}", ka.keys().get(ordinal..).map(|keys| &keys[..keys.len().min(4)]), kb.keys().get(ordinal..).map(|keys| &keys[..keys.len().min(4)]));
            }
            for hour in da.start.first..=da.through {
                for column in 0..ta.columns.len() {
                    let (x, y) = (column_at(&a, &da, ta_index(&da, ta), column, hour).expect("a column"), column_at(&b, &db, ta_index(&db, tb), column, hour).expect("a column"));
                    if x != y {
                        return format!("{at}: run {run}, {title}, column {column} at hour {hour}: {x:?} against {y:?}");
                    }
                }
            }
            if ta.log_blocks.iter().map(|entry| a.log_rows(entry).expect("log rows")).ne(tb.log_blocks.iter().map(|entry| b.log_rows(entry).expect("log rows"))) {
                return format!("{at}: run {run}, {title}: the log rows differ");
            }
            for (kind, (x, y)) in ["key", "log", "amendment"].into_iter().zip(blocks(&a, ta).into_iter().zip(blocks(&b, tb))) {
                if x != y {
                    let block = x.iter().zip(&y).position(|(x, y)| x != y).unwrap_or(x.len().min(y.len()));
                    return format!("{at}: run {run}, {title}: its stored {kind} blocks differ from block {block} ({} blocks against {})", x.len(), y.len());
                }
            }
            let apart = |ea: &[Epoch], eb: &[Epoch]| -> Option<String> {
                let epoch = ea.iter().zip(eb).position(|(x, y)| x != y).or_else(|| (ea.len() != eb.len()).then(|| ea.len().min(eb.len())))?;
                let layout = |epochs: &[Epoch]| epochs.get(epoch).map(|(head, parts)| (*head, parts.iter().map(|&(after, through, changes, ref bytes)| (after, through, changes, bytes.len())).collect::<Vec<_>>()));
                Some(format!("from epoch {epoch} of {} against {}: (first, last, closed, keys, changes) with parts (after, through, changes, bytes) {:?} against {:?}", ea.len(), eb.len(), layout(ea), layout(eb)))
            };
            for (column, (ca, cb)) in ta.columns.iter().zip(&tb.columns).enumerate() {
                let ((ya, ea), (yb, eb)) = (stored(&a, ca), stored(&b, cb));
                for (year, (x, y)) in ya.iter().zip(&yb).enumerate() {
                    if let Some(why) = match (x, y) {
                        (Some(x), Some(y)) => apart(x, y),
                        (x, y) => (x.is_some() != y.is_some()).then(|| format!("a year page held {} against {}", x.is_some(), y.is_some())),
                    } {
                        return format!("{at}: run {run}, {title}, column {column}: the same cells, stored otherwise in year page {year}, {why}");
                    }
                }
                if ya.len() != yb.len() {
                    return format!("{at}: run {run}, {title}, column {column}: the same cells, stored in {} year pages against {}", ya.len(), yb.len());
                }
                if let Some(why) = apart(&ea, &eb) {
                    return format!("{at}: run {run}, {title}, column {column}: the same cells, stored in other recent epochs {why}");
                }
            }
        }
        if la != lb {
            return format!("{at}: run {run}'s lexicon differs");
        }
        if (da.start.first, da.through, da.finished) != (db.start.first, db.through, db.finished) {
            return format!("{at}: run {run} spans {}..={} (finished {}) against {}..={} (finished {})", da.start.first, da.through, da.finished, db.start.first, db.through, db.finished);
        }
    }
    if a.root().forms != b.root().forms {
        let form = a.root().forms.iter().zip(&b.root().forms).position(|(x, y)| x != y).unwrap_or(a.root().forms.len().min(b.root().forms.len()));
        return format!("{at}: the forms are declared otherwise from form {form}: {:?} against {:?}", a.root().forms.get(form), b.root().forms.get(form));
    }
    let (na, nb) = (named(&a), named(&b));
    if let Some((x, y)) = na.iter().zip(&nb).find(|(x, y)| x != y) {
        return format!("{at}: the root's {} against its {} differ", x.0, y.0);
    }
    if na.len() != nb.len() {
        return format!("{at}: the root holds {} facts and named sections against {}", na.len(), nb.len());
    }
    format!("{at}: every table of every run, the form declarations, facts and named sections read and store alike, so the files differ only in how they are laid out")
}

fn ta_index(dir: &RunDir, table: &recording_format::TableDir) -> usize {
    dir.tables.iter().position(|held| std::ptr::eq(held, table)).expect("a table of its run")
}

fn live_input_tables() -> &'static [replay_data::rows::TableId] {
    static TABLES: std::sync::OnceLock<Vec<replay_data::rows::TableId>> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let forms = RecordedForms::new(Facts::default());
        let mut tables: Vec<_> = forms
            .datasets
            .iter()
            .filter(|dataset| dataset.decl.not_live.is_none())
            .flat_map(|dataset| dataset.registration.inputs().iter().map(|input| input.table))
            .collect();
        tables.sort_unstable();
        tables.dedup();
        tables
    })
}

fn kept_raw_tables() -> &'static [RecordedTable] {
    static TABLES: std::sync::OnceLock<Vec<RecordedTable>> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        let facts = Facts::default();
        let forms = RecordedForms::new(facts.clone());
        let needed: HashSet<usize> = forms
            .datasets
            .iter()
            .filter(|dataset| dataset.decl.not_live.is_none() && Folding::open(dataset.registration, &dataset.instance, &facts).reach().is_some())
            .flat_map(|dataset| dataset.registration.inputs().iter().map(|input| input.table.index()))
            .collect();
        recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full)
            .into_iter()
            .filter(|table| needed.contains(&table.store))
            .collect()
    })
}

fn covering(seed: u64) -> Covering {
    Covering::of(live_input_tables().iter().copied(), seed)
}

const CASES: u64 = 24;

fn cases_n<S: Strategy>(count: u64, strategy: S) -> impl Iterator<Item = (u64, S::Value)> {
    let mut runner = TestRunner::deterministic();
    (0..count).map(move |case| (case, strategy.new_tree(&mut runner).expect("a generated case").current()))
}

fn cases<S: Strategy>(strategy: S) -> impl Iterator<Item = (u64, S::Value)> {
    cases_n(CASES, strategy)
}

fn real_at(own: &Hours, at: usize) -> bool {
    match own {
        Hours::Chain(states) => states.get(at).is_some_and(|state| !state.table.rows().is_empty()),
        Hours::Series(lines) => lines.get(at).is_some_and(|(_, lines)| !lines.is_empty()),
        Hours::History(states) => states.get(at).is_some_and(|state| !state.open.is_empty()),
        Hours::Log(hours, _) => hours.get(at).is_some_and(|hour| !hour.2.occurrences.is_empty()),
    }
}

fn branched(recorded: &Recorded, dataset: &crate::Recorded) -> bool {
    recorded.carried == Some(true) && crate::carried(dataset.decl, dataset.registration)
}

fn todays_folds(recorded: &Recorded, live: &[&crate::Recorded], wanted: impl Fn(usize) -> bool) -> Vec<Vec<Option<Hours>>> {
    let joins: Vec<i32> = recorded.stretches.iter().skip(1).map(|held| held.first).collect();
    let mut owns: Vec<Vec<Option<Hours>>> = recorded.stretches.iter().map(|_| live.iter().map(|_| None).collect()).collect();
    for (index, stretch) in recorded.stretches.iter().enumerate() {
        for branch in [false, true] {
            let picked: Vec<usize> = (0..live.len()).filter(|&at| wanted(at) && branched(recorded, live[at]) == branch).collect();
            if picked.is_empty() {
                continue;
            }
            let from = if branch { recorded.stretches[0].first } else { stretch.first };
            let earlier: Vec<(u32, i32, i32)> = recorded.stretches.iter().filter(|held| held.first <= stretch.first && (branch || held.run == stretch.run)).map(|held| (held.campaign, held.first, held.last)).collect();
            let wants: Vec<Want<'_>> = picked
                .iter()
                .map(|&at| {
                    let charted = charted_over_time(&live[at].registration);
                    Want { registration: live[at].registration, instance: &live[at].instance, series: charted, joins: branch.then_some(joins.as_slice()) }
                })
                .collect();
            for (at, own) in picked.into_iter().zip(dataset_fixtures::shapes::folds(&recorded.campaign, &wants, &earlier, from..=stretch.last)) {
                owns[index][at] = Some(own);
            }
        }
    }
    owns
}

fn live_forms(forms: &RecordedForms) -> Vec<&crate::Recorded> {
    forms.datasets.iter().filter(|dataset| dataset.decl.not_live.is_none()).collect()
}

#[derive(Default)]
struct Coverage {
    seeded: BTreeSet<&'static str>,
    nonempty_series: BTreeSet<String>,
}

fn check(recorded: &Recorded) -> Result<Coverage, TestCaseError> {
    let forms = RecordedForms::new(Facts::default());
    let live = live_forms(&forms);
    let owns = todays_folds(recorded, &live, |_| true);
    check_with(recorded, &live, owns, |_| true)
}

fn check_with(recorded: &Recorded, live: &[&crate::Recorded], mut owns: Vec<Vec<Option<Hours>>>, wanted: impl Fn(&crate::Recorded) -> bool) -> Result<Coverage, TestCaseError> {
    let mut coverage = Coverage::default();
    let file = match RecordingFile::open(Arc::new(recorded.bytes.clone())) {
        Ok(file) => file,
        Err(recording_format::Refused::NoRevision) if recorded.stretches.is_empty() => return Ok(coverage),
        Err(why) => panic!("the recording opens: {why}"),
    };
    SCANNED.with(|held| held.borrow_mut().clear());
    DIRS.with(|held| held.borrow_mut().clear());
    let reader = opened(recorded);
    let prepared: Vec<(recording::Line, Arc<RunDir>, Lexicon)> = recorded
        .stretches
        .iter()
        .map(|stretch| {
            let dir = run_dir(&file, stretch.run);
            let lexicon = file.lexicon(&dir).expect("the lexicon reads");
            (reader.line(u64::from(stretch.run.0), &recording::Choices::default()).expect("the session's line"), dir, lexicon)
        })
        .collect();
    for (at, dataset) in live.iter().enumerate().filter(|(_, dataset)| wanted(dataset)) {
        let name = dataset.name.as_str();
        for (index, stretch) in recorded.stretches.iter().enumerate() {
            let (line, dir, lexicon) = &prepared[index];
            let dir: &RunDir = dir;
            let branch = branched(recorded, dataset);
            if crate::carried(dataset.decl, dataset.registration) {
                let form = file.root().forms.iter().position(|decl| decl.name == name).expect("the form is declared");
                let table = dir.tables.iter().position(|held| held.spec.table == TableId::Carry(FormId(form as u16))).expect("a carried dataset keeps its carry table");
                let joined = recorded.carried.is_some() && stretch.run != recorded.stretches[0].run;
                let standing = dir.tables[table].standings.at(stretch.first);
                let complete = standing == Some(Standing::Complete);
                if joined {
                    prop_assert_eq!(complete, branch, "{} at run {}: its carry table stands {:?} at the run's first hour", name, stretch.run.0, standing);
                } else {
                    prop_assert!(complete || matches!(standing, Some(Standing::Withheld(_))), "{} at run {}: its carry table stands {:?} at the first hour of a run with no join", name, stretch.run.0, standing);
                }
            }
            let from = if branch { recorded.stretches[0].first } else { stretch.first };
            let earlier: Vec<(u32, i32, i32)> = recorded.stretches.iter().filter(|held| held.first <= stretch.first && (branch || held.run == stretch.run)).map(|held| (held.campaign, held.first, held.last)).collect();
            let charted = charted_over_time(&dataset.registration);
            let own = owns[index][at].take().expect("today's fold of every live dataset in every stretch");
            let form = if charted { format!("{name}{}", crate::SERIES) } else { name.to_owned() };
            let table = table_of(&file, dir, &form);
            if charted {
                prop_assert!(table.is_some(), "{} is not written in run {}", form, stretch.run.0);
            }
            if branch && stretch.run != recorded.stretches[0].run && real_at(&own, (stretch.first - from) as usize) {
                coverage.seeded.insert(dataset.decl.name);
            }
            let mut faults: Option<Vec<Option<String>>> = None;
            for hour in stretch.first..=stretch.last {
                let at = (hour - from) as usize;
                match &own {
                    Hours::Chain(states) => match withheld_at(&file, &dir, &lexicon, name, hour) {
                        Some(why) => {
                            let faults = faults.get_or_insert_with(|| dataset_fixtures::shapes::chain_faults(&recorded.campaign, dataset.registration, &dataset.instance, &earlier, from..=stretch.last));
                            let fault = faults[at].as_deref();
                            prop_assert!(fault.is_some_and(|fault| why.ends_with(fault)), "{} at hour {}: the form is withheld ({}) where today's fold faults with {:?}", name, hour, why, fault);
                        }
                        None => {
                            let totals = crate::kind_of(dataset.decl, dataset.registration) == recording_format::FormKind::Totals;
                            let got = chain_at(&file, &dir, &lexicon, name, totals, hour);
                            prop_assert_eq!(&got, &shown(name, &states[at]), "{} at hour {}", name, hour);
                        }
                    },
                    Hours::Series(lines) => {
                        let table = table.expect("the series is declared");
                        let (light, got) = if branch { series_on_line(&reader, &reader_at(&reader, &line, hour), stretch.run, &form) } else { series_at(&file, &dir, &lexicon, table, hour) };
                        if charted && !got.is_empty() && !coverage.nonempty_series.contains(&form) {
                            coverage.nonempty_series.insert(form.clone());
                        }
                        let (want_light, want) = &lines[at];
                        prop_assert_eq!(&got, want, "{} at hour {}", name, hour);
                        prop_assert_eq!(dark_of(light), dark_of(want_light.0.clone()), "{} light at hour {}", name, hour);
                    }
                    Hours::History(states) => {
                        let table = table.expect("the history is declared");
                        prop_assert_eq!(history_at(&file, &dir, &lexicon, table, hour), states[at].clone(), "{} at hour {}, stretches (run, campaign run, first, last) {:?}", name, hour, recorded.stretches.iter().map(|held| (held.run.0, held.campaign, held.first, held.last)).collect::<Vec<_>>());
                    }
                    Hours::Log(hours, _) if dataset.decl.shape == crate::decl::Shape::Counts => {
                        prop_assert!(table.is_none(), "{} writes its counts and no log form", name);
                        prop_assert_eq!(counts_at(&file, &dir, name, hour), counted(&hours[at].2.occurrences), "{}{} at hour {}", name, COUNTS, hour);
                    }
                    Hours::Log(hours, _) => {
                        let got = if branch { log_on_line(&reader, &reader_at(&reader, &line, hour), &line, name) } else { log_at_hour(&file, &dir, &lexicon, name, hour) };
                        prop_assert_eq!(got, blank_log(name, &hours[at].2), "{} at hour {}", name, hour);
                        if logs::indexed(dataset.registration.descriptor()) {
                            let got = if branch { counts_on_line(&file, &reader, &reader_at(&reader, &line, hour), name) } else { counts_at(&file, &dir, name, hour) };
                            prop_assert_eq!(got, counted(&hours[at].2.occurrences), "{}{} at hour {}", name, COUNTS, hour);
                        }
                    }
                }
            }
        }
    }
    Ok(coverage)
}

fn short_plans() -> impl Strategy<Value = Plan> {
    plans().prop_map(|mut plan| {
        plan.runs.truncate(2);
        for run in &mut plan.runs {
            let keep = 1 + (run.hours.len() - 1) % 16;
            run.hours.truncate(keep);
        }
        plan
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 16, max_shrink_time: 60_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn every_form_read_back_equals_todays_fold_of_its_run_at_every_hour(plan in plans(), seed in any::<u64>()) {
        let recorded = record(&plan, &covering(seed), None, None);
        check(&recorded)?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 8, max_shrink_time: 60_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_stop_and_a_load_at_any_hour_continue_to_the_same_bytes(plan in short_plans(), seed in any::<u64>(), stop in 0usize..1000) {
        let recorded = plan.runs.iter().flat_map(|run| &run.hours).filter(|hour| hour.recorded).count();
        if recorded > 0 {
            stopped_and_loaded(&plan, seed, 1 + stop % recorded)?;
        }
    }
}

#[test]
fn every_chain_table_charted_over_time_writes_its_series_and_reads_it_back_as_the_bakes() {
    let charted: Vec<Registration> = crate::registrations().filter(charted_over_time).collect();
    let mut empty: BTreeSet<String> = charted.iter().flat_map(|registration| crate::instances(registration.descriptor())).map(|instance| format!("{}{}", crate::form_name(&instance), crate::SERIES)).collect();
    assert!(empty.len() >= charted.len(), "every chain table charted over time has an instance the recorder writes: {empty:?}");
    for (case, (plan, seed)) in cases((plans(), any::<u64>())) {
        let recorded = record(&plan, &covering(seed), None, None);
        let coverage = check(&recorded).unwrap_or_else(|why| panic!("case {case}: {why}"));
        for series in coverage.nonempty_series {
            empty.remove(&series);
        }
    }
    assert!(empty.is_empty(), "these series held no line at any hour of any case, so their read-back compared nothing: {empty:?}");
}

struct EveryKeyLocalised;

impl dataset::NameSource for EveryKeyLocalised {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(Some(format!("{key} as localised")))
    }

    fn format(&self, key: &str, args: &[(&str, dataset::Arg<'_>)]) -> Result<Option<String>, String> {
        Ok(Some(args.iter().fold(format!("{key} as localised"), |text, (name, arg)| format!("{text} {name}={arg:?}"))))
    }

    fn digest(&self, hash: &mut blake3::Hasher) {
        hash.update(b"every key localised");
    }
}

fn localised_facts(names: dataset::Names, name: impl Fn(&str) -> widget_data::TextValue) -> Facts {
    let mut identities = dataset::Identities::default();
    identities.known(i32::MIN / 4, i32::MAX / 4);
    for (number, tag) in (0u8..).zip(dataset::testing::TAGS) {
        identities.push(tag, i32::MIN / 4, dataset::Identity { name: name(tag), paint: widget_data::model::Paint::Series(number), art: None });
    }
    let mut groups = dataset::army::Groups::default();
    for (ordinal, literal) in (0u32..).zip(dataset::testing::LITERALS) {
        let key = format!("group:{literal}");
        let label = name(literal).text().map_or_else(String::new, |text| text.as_str().to_owned());
        groups.parts.insert(literal.to_owned(), dataset::army::Part { key: key.clone(), label, missing: None, support: Ok(false) });
        groups.order.insert(key, ordinal);
    }
    Facts { names: Arc::new(names), identities: Arc::new(identities), groups: Arc::new(groups), ..Facts::default() }
}

fn localisations() -> [(&'static str, Facts); 3] {
    let known = |text: String| widget_data::TextValue::Known(widget_data::Text::new(text.as_str()).expect("a made-up name"));
    let mut one = dataset::Names::default();
    one.insert("zz_only_entry", "Only Entry");
    [
        ("no localisation", localised_facts(dataset::Names::default(), |_| widget_data::TextValue::NotRecorded(widget_data::Reason::new("This recording holds no localisation").expect("a reason")))),
        ("one entry", localised_facts(one, |key| known(key.to_owned()))),
        ("every key localised", localised_facts(dataset::Names::with_source(Arc::new(EveryKeyLocalised)), |key| known(format!("{key} as localised")))),
    ]
}

fn stored_by_form(bytes: &[u8]) -> BTreeMap<String, blake3::Hash> {
    let mut stored: BTreeMap<String, blake3::Hasher> = BTreeMap::new();
    let Ok(file) = RecordingFile::open(Arc::new(bytes.to_vec())) else { return BTreeMap::new() };
    let section = |extent: &recording_format::Extent| file.section(extent).expect("a section reads");
    for run in file.runs() {
        let dir = file.run_dir(run.run).expect("a run directory");
        stored.entry(format!("the lexicon of run {}", run.run.0)).or_default().update(format!("{:?}", file.lexicon(&dir).expect("a lexicon")).as_bytes());
        for (at, table) in dir.tables.iter().enumerate() {
            let title = match table.spec.table {
                TableId::Form(form) => file.root().forms.get(usize::from(form.0)).map_or_else(|| format!("{form:?}"), |decl| decl.name.clone()),
                TableId::Carry(form) => format!("{} (carry)", file.root().forms.get(usize::from(form.0)).map_or("?", |decl| decl.name.as_str())),
                other => format!("{other:?}"),
            };
            let hash = stored.entry(title).or_default();
            hash.update(format!("{:?}{:?}", table.spec, table.standings).as_bytes());
            for block in &table.key_blocks {
                hash.update(&section(&block.extent));
            }
            for block in &table.log_blocks {
                hash.update(&section(&block.extent));
            }
            for block in &table.amendments {
                hash.update(&section(&block.extent));
            }
            for column in 0..table.columns.len() {
                for hour in dir.start.first..=dir.through {
                    hash.update(format!("{:?}", column_at(&file, &dir, at, column, hour).expect("a column reads")).as_bytes());
                }
            }
        }
    }
    stored.into_iter().map(|(title, hash)| (title, hash.finalize())).collect()
}

#[test]
fn a_recorded_forms_stored_bytes_do_not_depend_on_the_recordings_localisation() {
    const COUNT: u64 = 8;
    let mut apart: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
    let mut named = 0usize;
    for (case, (plan, seed)) in cases_n(COUNT, (short_plans(), any::<u64>())) {
        let covering = covering(seed);
        let locs = localisations();
        let mut writings: Vec<(&'static str, Writing<'_>)> = locs
            .iter()
            .map(|(which, facts)| (*which, Writing::with_writer(facts, &[], None, (None, RecordedForms::new(facts.clone())), packed_writer())))
            .collect();
        plan.visit_covering(&covering, &mut |store, run, hour, recorded| {
            for (_, writing) in &mut writings {
                writing.seen(store, run, hour, recorded);
            }
        });
        let written: Vec<(&'static str, Vec<u8>)> = writings.into_iter().map(|(which, writing)| (which, writing.into_bytes())).collect();
        let (_, first) = &written[0];
        let mut want: Option<BTreeMap<String, blake3::Hash>> = None;
        for (which, bytes) in &written[1..] {
            if bytes == first {
                continue;
            }
            named += 1;
            let want = want.get_or_insert_with(|| stored_by_form(first));
            let got = stored_by_form(bytes);
            let titles: BTreeSet<&String> = want.keys().chain(got.keys()).collect();
            let mut found = false;
            for title in titles {
                if want.get(title) != got.get(title) {
                    apart.entry(title.clone()).or_default().insert(which);
                    found = true;
                }
            }
            if !found {
                apart.entry(format!("somewhere outside the forms' tables in case {case}")).or_default().insert(which);
            }
        }
    }
    assert!(apart.is_empty(), "{} of {} recordings written with another localisation stored other bytes, in these forms (and the localisations that moved them, against no localisation): {apart:#?}", named, COUNT * 2);
}

fn named_again(decl: &crate::decl::Decl, spec: &dataset::ColumnSpec) -> bool {
    !kept(decl, spec) || crate::named::naming_of(decl.name).is_some_and(|naming| naming.resolves(spec.key) || naming.country_cell(spec.key))
}

fn localised_text(name: &str, decl: &crate::decl::Decl, registration: Registration, columns: &[&str], plain: &[Cell], localised: &[Cell], apart: &mut BTreeMap<String, BTreeSet<String>>) {
    for ((key, plain), localised) in columns.iter().zip(plain).zip(localised) {
        let Some(spec) = registration.descriptor().column(key) else { continue };
        if spec.kind == dataset::CellKind::Text && plain != localised && !named_again(decl, spec) {
            apart.entry(name.to_owned()).or_default().insert(format!("{key}: {plain:?} stored where the recording's localisation shows {localised:?}"));
        }
    }
}

#[test]
fn a_stored_text_column_holds_no_name_the_reader_does_not_name_again() {
    let mut apart: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let forms = RecordedForms::new(Facts::default());
    let live: Vec<_> = live_forms(&forms).into_iter().filter(|dataset| {
        dataset.decl.shape != crate::decl::Shape::Counts
            && dataset.registration.descriptor().columns.iter().any(|spec| spec.kind == dataset::CellKind::Text && !named_again(dataset.decl, spec))
    }).collect();
    let wants: Vec<_> = live.iter().map(|dataset| Want {
        registration: dataset.registration,
        instance: &dataset.instance,
        series: charted_over_time(&dataset.registration),
        joins: None,
    }).collect();
    let folds = |campaign: &Campaign| {
        campaign.stretches.iter().map(|stretch @ &(_, first, last)| {
            dataset_fixtures::shapes::folds(campaign, &wants, std::slice::from_ref(stretch), first..=last)
        }).collect::<Vec<_>>()
    };
    for (_, (plan, seed)) in cases((plans(), any::<u64>())) {
        let mut campaign = plan.write_seen_covering(&covering(seed), &mut |_, _, _, _| {});
        let plain = folds(&campaign);
        campaign.facts.names = Arc::new(dataset::Names::with_source(Arc::new(EveryKeyLocalised)));
        for (plain, localised) in plain.into_iter().zip(folds(&campaign)) {
            for ((dataset, plain), localised) in live.iter().zip(plain).zip(localised) {
                let (decl, registration) = (dataset.decl, dataset.registration);
                match (plain, localised) {
                    (Hours::Chain(plain), Hours::Chain(localised)) => {
                        for (plain, localised) in plain.iter().zip(&localised) {
                            let columns: Vec<&str> = plain.table.columns().iter().map(|column| &*column.key).collect();
                            let localised: HashMap<&str, &[Cell]> = localised.table.rows().iter().map(|row| (row.key.as_str(), row.cells.as_slice())).collect();
                            for plain in plain.table.rows() {
                                if let Some(localised) = localised.get(plain.key.as_str()) {
                                    localised_text(decl.name, decl, registration, &columns, &plain.cells, localised, &mut apart);
                                }
                            }
                        }
                    }
                    (Hours::Log(plain, _), Hours::Log(localised, _)) => {
                        let columns: Vec<&str> = registration.descriptor().columns.iter().map(|spec| spec.key).collect();
                        let born = |entries: &[dataset::log::Entry]| -> HashMap<u64, Vec<Cell>> {
                            entries.iter().filter_map(|entry| if let dataset::log::Entry::Born(birth) = entry { Some((birth.id, birth.cells.clone())) } else { None }).collect()
                        };
                        for ((_, plain, _), (_, localised, _)) in plain.iter().zip(&localised) {
                            let localised = born(localised);
                            for (id, plain) in born(plain) {
                                if let Some(localised) = localised.get(&id) {
                                    localised_text(decl.name, decl, registration, &columns, &plain, localised, &mut apart);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    assert!(apart.is_empty(), "these forms store a text column the recorder names with no localisation and the reader does not name again, so a reader shows the key where the recording's localisation holds the name: {apart:#?}");
}

fn stopped_and_loaded(plan: &Plan, seed: u64, stop: usize) -> Result<(), TestCaseError> {
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let raw = kept_raw_tables();
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording").with_codec(recording_format::Codec::Packed);
    writer.set_parallel_compression(false);
    let mut unbroken = Writing::with_writer(&facts, raw, None, (None, RecordedForms::new(facts.clone())), writer);
    let mut resumed: Option<Writing<'_>> = None;
    let mut fork_err: Option<io::Error> = None;
    plan.visit_covering(&covering(seed), &mut |store, run, hour, recorded| {
        if let Some(resumed) = resumed.as_mut() {
            unbroken.seen(store, run, hour, recorded);
            resumed.seen(store, run, hour, recorded);
            return;
        }
        unbroken.seen(store, run, hour, recorded);
        if unbroken.failed.is_none() && fork_err.is_none() && recorded && unbroken.hours == stop {
            match unbroken.fork_resumed(store) {
                Ok(forked) => resumed = Some(forked),
                Err(err) => fork_err = Some(err),
            }
        }
    });
    if let Some(error) = fork_err {
        panic!("the forms were not resumed: {error}");
    }
    let unbroken_bytes = unbroken.into_bytes();
    if let Some(resumed) = resumed {
        let resumed_bytes = resumed.into_bytes();
        prop_assert!(
            unbroken_bytes == resumed_bytes,
            "the forms written after a stop at hour {} differ from an unbroken run: {}",
            stop,
            where_forms_differ(&unbroken_bytes, &resumed_bytes)
        );
    }
    Ok(())
}

#[test]
fn a_stop_and_a_load_continue_to_the_same_bytes_in_the_cases_of_seed_5528884836220772488() {
    let config = ProptestConfig { cases: 16, failure_persistence: None, rng_seed: proptest::test_runner::RngSeed::Fixed(5_528_884_836_220_772_488), ..ProptestConfig::default() };
    TestRunner::new(config)
        .run(&(plans(), any::<u64>(), 1usize..60), |(plan, seed, stop)| stopped_and_loaded(&plan, seed, stop))
        .unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_campaign_start_that_moves_or_goes_unread_continues_after_a_stop_to_the_same_bytes_in_the_cases_ci_shrank() {
    use dataset::testing::Coverage::{Complete as C, NotRecorded as N, Truncated as T, Unavailable as U};
    let hour = |ops: Vec<Op>, coverage| HourPlan { recorded: true, ops, coverage };
    let cases: [(u8, u64, usize, Vec<HourPlan>); 3] = [
    (4, 14_166_055_916_488_150_989, 10, vec![
        hour(vec![Op::Unresolved { number: 0, on: true }], [C, C, C, N, C, C, C]),
        HourPlan { recorded: false, ops: vec![Op::Subject { overlord: 2, subject: 0, on: false }, Op::Hold { slot: 1, number: 2 }], coverage: [C, U, C, C, U, C, C] },
        hour(Vec::new(), [C, C, C, C, N, C, C]),
        hour(vec![Op::Twin { slot: 1, on: false }, Op::SubjectRenew { overlord: 0, subject: 1, back: 34 }], [N, C, C, C, C, C, C]),
        hour(Vec::new(), [C, C, T, C, U, C, C]),
        hour(Vec::new(), [C, C, N, C, C, C, C]),
        hour(vec![Op::Factories { slot: 0, military: Some(1) }], [C, C, C, C, U, N, N]),
        hour(Vec::new(), [C, C, C, C, C, N, C]),
        hour(vec![Op::Release { slot: 3, number: 2 }], [C, N, C, C, C, C, C]),
        hour(vec![Op::Factories { slot: 0, military: Some(8) }], [C, U, C, N, C, C, C]),
        hour(vec![Op::Twin { slot: 3, on: false }], [C; 7]),
        hour(vec![Op::Release { slot: 2, number: 0 }, Op::Twin { slot: 2, on: true }], [T, C, C, C, C, C, U]),
        hour(vec![Op::Twin { slot: 1, on: false }], [C, C, C, C, C, N, C]),
        hour(vec![Op::Factories { slot: 1, military: None }], [C, C, C, C, C, C, N]),
        hour(vec![Op::SubjectEnds { overlord: 2, subject: 1, after: Some(5) }, Op::Total { slot: 1, battalions: Some(Some(18)) }], [T, C, C, C, C, C, C]),
        HourPlan { recorded: false, ops: vec![Op::SubjectRenew { overlord: 1, subject: 2, back: 15 }], coverage: [C, U, C, C, C, C, C] },
    ]),
    (10, 3_019_088_243_073_888_248, 12, vec![
        hour(Vec::new(), [C, T, C, U, C, T, C]),
        hour(Vec::new(), [C, T, T, C, U, C, C]),
        hour(vec![Op::Hold { slot: 4, number: 2 }], [C; 7]),
        hour(Vec::new(), [C, C, C, C, C, C, T]),
        hour(vec![Op::Total { slot: 3, battalions: Some(None) }], [T, C, C, C, C, C, T]),
        hour(Vec::new(), [C, C, N, C, U, C, C]),
        hour(vec![Op::Release { slot: 1, number: 0 }], [T, C, C, C, U, U, C]),
        hour(vec![Op::Factories { slot: 3, military: Some(16) }, Op::Release { slot: 3, number: 0 }], [U, C, C, C, C, C, C]),
        hour(vec![Op::SubjectRenew { overlord: 2, subject: 3, back: 15 }], [N, C, C, C, T, C, C]),
        hour(vec![Op::SubjectEnds { overlord: 1, subject: 4, after: None }, Op::TwinFactories { slot: 0, military: Some(19) }], [C, N, C, C, C, C, C]),
        hour(Vec::new(), [U, N, C, C, C, C, C]),
        HourPlan { recorded: false, ops: vec![Op::Score { slot: 2, total: Some(Some(12)) }], coverage: [C, C, C, C, N, C, C] },
        hour(Vec::new(), [C, N, C, C, T, C, C]),
        hour(vec![Op::Mix { slot: 3, token: 0, battalions: Some(7) }, Op::Total { slot: 4, battalions: Some(Some(19)) }], [N, C, C, C, C, C, C]),
    ]),
    (0, 5_746_923_213_297_187_886, 7, vec![
        hour(vec![Op::TwinFactories { slot: 1, military: Some(10) }], [C, T, T, C, C, C, C]),
        hour(vec![Op::Hold { slot: 3, number: 0 }], [C, C, U, C, T, C, C]),
        hour(vec![Op::Score { slot: 3, total: None }, Op::Factories { slot: 4, military: Some(14) }], [C, C, U, C, N, C, C]),
        hour(Vec::new(), [N, C, C, T, C, C, C]),
        hour(vec![Op::Subject { overlord: 1, subject: 3, on: true }, Op::TwinFactories { slot: 2, military: Some(19) }], [C; 7]),
        hour(vec![Op::Factories { slot: 0, military: Some(15) }, Op::Unresolved { number: 0, on: true }], [C, C, C, C, T, C, C]),
        hour(Vec::new(), [C; 7]),
        hour(vec![Op::Subject { overlord: 2, subject: 2, on: false }, Op::Release { slot: 3, number: 1 }], [C; 7]),
        hour(Vec::new(), [C; 7]),
        hour(vec![Op::SubjectEnds { overlord: 1, subject: 1, after: Some(3) }, Op::SubjectRenew { overlord: 1, subject: 0, back: 26 }], [C; 7]),
    ]),
    ];
    for (start, seed, stop, hours) in cases {
        let plan = Plan { start, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours }] };
        stopped_and_loaded(&plan, seed, stop).unwrap_or_else(|why| panic!("{why}"));
    }
}

fn recorded_hours(count: usize) -> Vec<HourPlan> {
    (0..count).map(|_| HourPlan::recorded(Vec::new())).collect()
}

#[test]
fn a_tag_coming_to_be_held_by_no_slot_names_the_unplaced_losses_as_today_s_fold_names_them() {
    let mut second = recorded_hours(20);
    second[16] = HourPlan::recorded(vec![Op::Unresolved { number: 2, on: true }]);
    let runs = vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(12) }, RunPlan { after: 2, tags: [1, 2, 1], tokens: [0, 0], hours: second }];
    let plan = Plan { start: 12, begin: Begin::Held, content: Some(Content { renamed: 0, unknown: Some(234) }), runs };
    check(&record(&plan, &covering(1_992_684_002_742_551_502), None, None)).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn kept_entries_read_again_whole_after_a_stop_continue_to_the_same_bytes_in_the_case_of_coverage_seed_0() {
    let plan = Plan { start: 0, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(11) }] };
    stopped_and_loaded(&plan, 0, 1).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn equipment_produced_continues_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_4277784108468357414() {
    let mut hours = recorded_hours(26);
    hours[12] = HourPlan::gap();
    hours[15] = HourPlan::gap();
    let plan = Plan { start: 8, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours }] };
    stopped_and_loaded(&plan, 4_277_784_108_468_357_414, 21).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn produced_models_continue_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_8795822915891867365() {
    use dataset::testing::Coverage::{Complete, NotRecorded, Unavailable};
    let mut hours = recorded_hours(6);
    hours[4].coverage = [Complete, Complete, Complete, Complete, Unavailable, Complete, Complete];
    hours[5] = HourPlan { recorded: true, ops: vec![Op::Release { slot: 0, number: 0 }], coverage: [Complete, Unavailable, NotRecorded, Complete, Complete, Complete, Complete] };
    let plan = Plan { start: 2, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours }] };
    stopped_and_loaded(&plan, 8_795_822_915_891_867_365, 5).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn totals_continue_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_130150950248278341() {
    let mut second = recorded_hours(11);
    second[9].coverage[0] = dataset::testing::Coverage::Truncated;
    let runs = vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(6) }, RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: second }];
    let plan = Plan { start: 9, begin: Begin::Held, content: None, runs };
    stopped_and_loaded(&plan, 130_150_950_248_278_341, 16).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn recorder_oracle_totals_take_the_same_columns_after_a_stop_at_an_hour_whose_factories_were_truncated() {
    let mut first = recorded_hours(5);
    first[0].coverage[1] = dataset::testing::Coverage::Truncated;
    let runs = vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: first }, RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(1) }];
    let plan = Plan { start: 0, begin: Begin::Empty, content: None, runs };
    stopped_and_loaded(&plan, 10_130_963_371_893_437_186, 1).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn recorder_oracle_a_war_starting_while_casualties_are_unread_is_seen_after_recovery_with_or_without_a_stop() {
    let run = RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(23) };
    let plan = Plan { start: 23, begin: Begin::Held, content: None, runs: vec![run] };
    stopped_and_loaded(&plan, 11_316_382_057_126_684_578, 19).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn idea_names_continue_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_15637897445088246307() {
    use dataset::testing::Coverage::{Truncated, Unavailable};
    let mut third = recorded_hours(15);
    third[13].coverage[6] = Truncated;
    third[14].coverage[6] = Unavailable;
    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(26) },
        RunPlan { after: 0, tags: [3, 4, 2], tokens: [1, 0], hours: recorded_hours(1) },
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [2, 1], hours: third },
    ];
    let plan = Plan { start: 2, begin: Begin::Held, content: None, runs };
    stopped_and_loaded(&plan, 15_637_897_445_088_246_307, 41).unwrap_or_else(|why| panic!("{why}"));
}

fn hours_with_gaps(count: usize, gaps: &[usize]) -> Vec<HourPlan> {
    let mut hours = recorded_hours(count);
    for &at in gaps {
        hours[at] = HourPlan::gap();
    }
    hours
}

#[test]
fn an_ace_killed_the_hour_after_a_stop_is_dated_as_an_unbroken_run_dates_it_in_the_case_of_coverage_seed_897202032145711772() {
    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: hours_with_gaps(9, &[2, 5, 8]) },
        RunPlan { after: 1, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(4) },
    ];
    let plan = Plan { start: 11, begin: Begin::Held, content: None, runs };
    stopped_and_loaded(&plan, 897_202_032_145_711_772, 9).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn aces_continue_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_946072644669847370() {
    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: hours_with_gaps(24, &[7, 12, 18]) },
        RunPlan { after: 1, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(5) },
        RunPlan { after: 2, tags: [0, 0, 0], tokens: [0, 0], hours: hours_with_gaps(6, &[0]) },
    ];
    let plan = Plan { start: 23, begin: Begin::Held, content: None, runs };
    stopped_and_loaded(&plan, 946_072_644_669_847_370, 30).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn last_months_losses_are_handed_over_after_a_stop_as_an_unbroken_run_holds_them_in_the_case_of_coverage_seed_10195490907262754856() {
    let mut hours = hours_with_gaps(27, &[11, 13]);
    hours[26].coverage[0] = dataset::testing::Coverage::Truncated;
    let plan = Plan { start: 23, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours }] };
    stopped_and_loaded(&plan, 10_195_490_907_262_754_856, 23).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn an_ended_battle_still_listed_after_a_stop_numbers_no_place_again_in_the_case_of_coverage_seed_17142226645597476059() {
    let plan = Plan { start: 23, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(15) }] };
    stopped_and_loaded(&plan, 17_142_226_645_597_476_059, 4).unwrap_or_else(|why| panic!("{why}"));
}

const BATTLE_PLACES: [(u32, u32); 4] = [(10, 1), (20, 1), (30, 2), (40, 0)];
const BATTLES: [(u64, u32, i32); 5] = [(1, 10, 0), (2, 20, 1), (3, 30, 2), (4, 40, 3), (5, 10, 4)];

fn land_battles(units: u32) -> dataset::testing::Recording {
    use replay_data::rows::{CountryLinkRow, LandBattleEndRow, LandBattleRow, LandCombatProgressRow, LandCombatRow, LandCombatSideRow, ProvinceRow, StateRow, TableId, TagNameRow, VariantStatsRow};
    use dataset::testing::{holder, snapshot};
    dataset::testing::recording_runs(&[(0, units)], |synthetic, _, ordinal| {
    let hour = ordinal as i32;
    snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
    snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
    snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
    snapshot(synthetic, TableId::Provinces, &BATTLE_PLACES.map(|(id, state)| ProvinceRow { id, state, ..ProvinceRow::default() }));
    snapshot(synthetic, TableId::ProvinceNames, &[] as &[replay_data::rows::ProvinceNameRow]);
    snapshot(synthetic, TableId::States, &[StateRow { id: 1, ..StateRow::default() }, StateRow { id: 2, ..StateRow::default() }]);
    snapshot(synthetic, TableId::VariantStats, &[] as &[VariantStatsRow]);
    let live: Vec<_> = BATTLES.iter().filter(|&&(_, _, start)| (start..=start + 1).contains(&hour) || (start == 4 && hour >= start)).collect();
    snapshot(synthetic, TableId::LandBattles, &live.iter().map(|&&(combat, _, start_hour)| LandBattleRow { combat, start_hour, ..LandBattleRow::default() }).collect::<Vec<_>>());
    snapshot(synthetic, TableId::LandCombats, &live.iter().map(|&&(id, province, _)| LandCombatRow { id, province, attackers: vec![1], defenders: vec![2], ..LandCombatRow::default() }).collect::<Vec<_>>());
    snapshot(synthetic, TableId::LandCombatSides, &live.iter().map(|&&(combat, ..)| LandCombatSideRow { combat, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() }).collect::<Vec<_>>());
    snapshot(synthetic, TableId::LandCombatProgress, &[] as &[LandCombatProgressRow]);
    snapshot(synthetic, TableId::LandBattleEnds, &[] as &[LandBattleEndRow]);
    })
}

#[test]
fn a_land_battle_is_numbered_when_read_by_its_place_as_the_recordings_localisation_names_it() {
    let hours = 7u32;
    let recording = land_battles(hours);
    let mut names = dataset::Names::default();
    names.insert("VICTORY_POINTS_10", "Vorn Crossing");
    names.insert("VICTORY_POINTS_20", "Brel Ridge");
    names.insert("VICTORY_POINTS_30", "Vorn Crossing");
    let facts = Facts { names: Arc::new(names), ..Facts::default() };
    let raw: Vec<RecordedTable> = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writing = Writing::new(&facts, &raw, None, (None, RecordedForms::new(facts.clone())));
    let mut cursor = recording.cursor(0, &[]);
    for hour in 0..hours as i32 {
        cursor.at(hour, hour == 0);
        writing.seen(cursor.store(), 0, hour, true);
    }
    let reader = recording::Reader::open_with(Arc::new(writing.into_bytes()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("the reader opens the recording");
    let line = reader.line(0, &recording::Choices::default()).expect("the session's line");
    let name = native_land::battles_log::BATTLES_LOG.name;
    let registration = registration(name).expect("the land battles log is registered");
    let decl = crate::decl::written_of(name).expect("the land battles log is written");
    let instance = registration.descriptor().instance(registration.descriptor().defaults());
    let form = crate::windows::log_form(&reader, decl, registration, &instance, &facts).expect("the land battles log's form opens");
    let page = |limit: u32| crate::windows::page(&reader, &line, &recording::Generation::new(0), &form, hours as i32 - 1, &dataset::log_read::Ask { offset: 0, limit, filter: None, sift: Default::default() }).expect("the page reads");
    let shown = |page: &dataset::log_read::Page| -> Vec<(Option<String>, Cell)> {
        page.rows.iter().rev().map(|row| (row.occurrence.cells[native_land::battles_log::PLACE].text().and_then(widget_data::TextValue::text).map(|text| text.as_str().to_owned()), row.occurrence.cells[native_land::battles_log::NUMBER].clone())).collect()
    };
    let n = |n: i128| Cell::Value(widget_data::Value::known(widget_data::Fixed::integer(n)));
    let unnumbered = Cell::Value(widget_data::Value::NotRecorded(dataset::rows::reason(native_land::battles_log::NOT_NUMBERED)));
    let place = |text: &str| Some(text.to_owned());
    assert_eq!(
        shown(&page(10)),
        [(place("Vorn Crossing"), n(1)), (place("Brel Ridge"), n(1)), (place("Vorn Crossing"), n(2)), (place("Province 40"), unnumbered.clone()), (place("Vorn Crossing"), n(3))],
        "each battle is numbered among the battles before it whose place reads the same in the recording's localisation, and a place with no name numbers none"
    );
    assert_eq!(shown(&page(2)), [(place("Province 40"), unnumbered), (place("Vorn Crossing"), n(3))], "a page of the newest battles still counts the battles before it");
    let sift = dataset::log_read::Ask { offset: 0, limit: 10, filter: None, sift: dataset::log_sift::Sift { search: dataset::log_sift::Search::new("vorn"), ..Default::default() } };
    let generation = recording::Generation::new(0);
    let searched = crate::windows::page_with_cursor(&reader, &line, &generation, &form, hours as i32 - 1, &sift, None).expect("a searched page reads");
    assert_eq!(shown(&searched.page), [(place("Vorn Crossing"), n(1)), (place("Vorn Crossing"), n(2)), (place("Vorn Crossing"), n(3))], "a search keeps each battle's number among every battle before it");
    let next = dataset::log_read::Ask { offset: 1, limit: 1, ..sift };
    let paged = crate::windows::page_with_cursor(&reader, &line, &generation, &form, hours as i32 - 1, &next, Some(&searched)).expect("the next searched page reads from the cursor");
    assert_eq!(shown(&paged.page), [(place("Vorn Crossing"), n(2))], "a page read from an earlier searched cursor numbers its battles too");
}

#[test]
fn leader_commands_continue_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_15608454950881493505() {
    let plan = Plan { start: 8, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: hours_with_gaps(17, &[0]) }] };
    stopped_and_loaded(&plan, 15_608_454_950_881_493_505, 9).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_removal_read_while_a_division_is_listed_still_names_its_removal_after_a_stop_in_the_case_of_coverage_seed_15608454950881493505() {
    let plan = Plan { start: 7, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: hours_with_gaps(17, &[0]) }] };
    stopped_and_loaded(&plan, 15_608_454_950_881_493_505, 9).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn construction_counts_a_deleted_row_as_unplaced_no_longer_in_the_case_of_coverage_seed_8010378677236003201() {
    let plan = Plan { start: 12, begin: Begin::Unheld, content: Some(Content { renamed: 81, unknown: None }), runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(7) }] };
    stopped_and_loaded(&plan, 8_010_378_677_236_003_201, 6).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn the_engagement_history_continues_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_226() {
    let plan = Plan { start: 14, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 1, 2], tokens: [0, 1], hours: recorded_hours(3) }] };
    stopped_and_loaded(&plan, 226, 1).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_chain_withheld_for_its_fold_s_fault_reads_as_today_s_fold_faulting() {
    let plan = Plan { start: 14, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [2, 2], hours: recorded_hours(1) }] };
    check(&record(&plan, &covering(9_616_064_520_784_613_472), None, None)).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn monthly_equipment_losses_continue_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_503823564708616642() {
    use dataset::testing::Coverage::{NotRecorded, Truncated, Unavailable};
    let mut hours = recorded_hours(13);
    let at = |ops: Vec<Op>, odd: &[(usize, dataset::testing::Coverage)]| {
        let mut hour = HourPlan::recorded(ops);
        for &(source, coverage) in odd {
            hour.coverage[source] = coverage;
        }
        hour
    };
    hours[5] = at(vec![Op::SubjectRenew { overlord: 0, subject: 0, back: 32 }, Op::SubjectRenew { overlord: 2, subject: 4, back: 35 }], &[]);
    hours[6] = at(vec![], &[(1, Truncated), (4, Unavailable), (5, Truncated)]);
    hours[7] = at(vec![Op::SubjectEnds { overlord: 1, subject: 0, after: None }], &[(0, Truncated)]);
    hours[8] = at(vec![Op::Mix { slot: 0, token: 1, battalions: Some(2) }, Op::SubjectEnds { overlord: 0, subject: 3, after: Some(5) }], &[(2, Unavailable), (4, NotRecorded)]);
    hours[9] = at(vec![], &[(2, Unavailable), (3, Unavailable), (4, Unavailable), (6, Truncated)]);
    hours[10] = at(vec![Op::TwinFactories { slot: 2, military: Some(12) }], &[(0, NotRecorded), (4, Truncated), (5, Truncated)]);
    hours[11] = at(vec![Op::Mix { slot: 3, token: 1, battalions: Some(3) }, Op::TwinFactories { slot: 4, military: Some(14) }], &[(4, NotRecorded), (5, Unavailable)]);
    hours[12] = at(vec![Op::Handover { slot: 2, military: 5 }, Op::Handover { slot: 3, military: 6 }], &[(2, Unavailable), (4, Truncated)]);
    let plan = Plan { start: 8, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours }] };
    stopped_and_loaded(&plan, 503_823_564_708_616_642, 11).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn bombing_damage_continues_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_960366955423656003() {
    let mut hours = recorded_hours(10);
    hours[7].coverage[6] = dataset::testing::Coverage::Truncated;
    hours[8].coverage[0] = dataset::testing::Coverage::Unavailable;
    let plan = Plan { start: 19, begin: Begin::Held, content: None, runs: vec![RunPlan::new(hours)] };
    stopped_and_loaded(&plan, 960_366_955_423_656_003, 9).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_general_s_career_continues_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_2026324732282333667() {
    use dataset::testing::Coverage::{NotRecorded, Truncated, Unavailable};
    let mut hours = recorded_hours(10);
    hours[1].coverage[6] = Truncated;
    hours[3] = HourPlan::recorded(vec![Op::Total { slot: 1, battalions: Some(Some(14)) }]);
    hours[3].coverage[0] = Unavailable;
    hours[3].coverage[1] = Truncated;
    hours[4] = HourPlan::recorded(vec![Op::Factories { slot: 0, military: Some(1) }]);
    hours[4].coverage[5] = Truncated;
    hours[4].coverage[6] = Truncated;
    hours[5] = HourPlan::recorded(vec![Op::Subject { overlord: 2, subject: 1, on: false }]);
    hours[5].coverage[4] = Unavailable;
    hours[6] = HourPlan::recorded(vec![Op::SubjectRenew { overlord: 1, subject: 4, back: 24 }]);
    hours[6].coverage[1] = NotRecorded;
    hours[7] = HourPlan::recorded(vec![Op::Twin { slot: 0, on: true }]);
    hours[7].coverage[6] = Unavailable;
    hours[8].coverage[0] = Unavailable;
    hours[8].coverage[2] = Unavailable;
    hours[8].coverage[4] = Unavailable;
    hours[9].coverage[6] = NotRecorded;
    let plan = Plan { start: 14, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours }] };
    stopped_and_loaded(&plan, 2_026_324_732_282_333_667, 9).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn division_choices_continue_after_a_stop_to_the_same_bytes_in_the_case_of_coverage_seed_6960966364471975105() {
    use dataset::testing::Coverage::{Complete as C, NotRecorded as N, Truncated as T, Unavailable as U};
    let hour = |ops: Vec<Op>, coverage| HourPlan { recorded: true, ops, coverage };
    let first = vec![
        hour(vec![Op::Spell { token: 1, literal: 0 }, Op::Release { slot: 3, number: 0 }], [C, C, C, C, C, T, C]),
        hour(vec![Op::Factories { slot: 2, military: Some(3) }, Op::TwinFactories { slot: 1, military: Some(3) }], [C, C, C, C, C, U, N]),
        hour(vec![Op::Total { slot: 3, battalions: Some(Some(18)) }], [C, C, U, C, C, C, C]),
        HourPlan { recorded: false, ops: vec![Op::Factories { slot: 0, military: Some(7) }, Op::Total { slot: 2, battalions: Some(None) }], coverage: [N, C, C, C, C, C, C] },
        hour(vec![Op::Unresolved { number: 0, on: false }], [C; 7]),
        hour(vec![Op::Subject { overlord: 1, subject: 1, on: true }], [T, C, C, C, C, C, C]),
        hour(vec![], [C, C, C, U, N, T, C]),
        hour(vec![], [C; 7]),
        hour(vec![], [C, T, C, C, C, C, C]),
    ];
    let second = vec![
        hour(vec![Op::Handover { slot: 0, military: 15 }, Op::Factories { slot: 2, military: Some(0) }], [T, C, C, T, C, C, U]),
        hour(vec![Op::Total { slot: 1, battalions: Some(Some(16)) }, Op::Mix { slot: 4, token: 0, battalions: None }], [C, C, T, C, C, C, C]),
        HourPlan { recorded: false, ops: vec![Op::Twin { slot: 0, on: false }], coverage: [N, C, C, N, U, C, C] },
        hour(vec![Op::Twin { slot: 1, on: false }], [C, U, C, C, C, C, T]),
        hour(vec![], [C; 7]),
        hour(vec![], [C, C, N, C, C, C, C]),
        hour(vec![Op::Hold { slot: 0, number: 0 }], [N, C, T, C, C, N, C]),
        hour(vec![Op::Unresolved { number: 1, on: false }, Op::Handover { slot: 1, military: 15 }], [C, C, C, C, U, C, C]),
        hour(vec![Op::SubjectRenew { overlord: 2, subject: 0, back: 20 }], [T, C, C, C, C, C, C]),
        hour(vec![Op::Score { slot: 1, total: Some(Some(10)) }, Op::Mix { slot: 4, token: 1, battalions: None }], [C; 7]),
        hour(vec![Op::Factories { slot: 1, military: Some(13) }], [C, C, C, C, C, T, C]),
        hour(vec![Op::Total { slot: 0, battalions: Some(None) }], [C, N, C, C, U, C, C]),
        hour(vec![Op::Hold { slot: 1, number: 1 }], [N, C, N, C, C, C, N]),
        hour(vec![], [C, C, T, C, C, C, C]),
        hour(vec![Op::Factories { slot: 4, military: None }, Op::TwinFactories { slot: 4, military: Some(5) }], [N, C, C, C, T, T, T]),
        hour(vec![Op::SubjectEnds { overlord: 1, subject: 3, after: Some(0) }, Op::Subject { overlord: 1, subject: 3, on: true }], [C, N, C, C, C, T, C]),
        hour(vec![], [C, C, N, C, C, C, C]),
        hour(vec![], [N, C, C, C, C, C, C]),
    ];
    let runs = vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: first }, RunPlan { after: 1, tags: [1, 4, 3], tokens: [0, 0], hours: second }];
    let plan = Plan { start: 19, begin: Begin::Held, content: None, runs };
    stopped_and_loaded(&plan, 6_960_966_364_471_975_105, 21).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn an_advisor_name_read_again_after_a_stop_continues_to_the_same_bytes_in_the_case_of_coverage_seed_17723971077581659250() {
    let plan = Plan { start: 22, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: hours_with_gaps(21, &[0, 8, 10, 16]) }] };
    stopped_and_loaded(&plan, 17_723_971_077_581_659_250, 16).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn faction_rules_name_when_a_programme_began_as_today_s_fold_names_it_in_the_case_of_coverage_seed_8262026864292862574() {
    let plan = Plan { start: 7, begin: Begin::Held, content: Some(Content { renamed: 0, unknown: Some(32) }), runs: vec![RunPlan::new(recorded_hours(7))] };
    check(&record(&plan, &covering(8_262_026_864_292_862_574), None, None)).unwrap_or_else(|why| panic!("{why}"));
}

#[test]
fn a_carried_join_seeds_the_twelve_with_the_branch_and_an_uncarried_one_leaves_their_own_value() {
    let mut seeded: BTreeSet<&'static str> = BTreeSet::new();
    let forms = RecordedForms::new(Facts::default());
    let live = live_forms(&forms);
    let carried_inputs: Vec<replay_data::rows::TableId> = forms
        .datasets
        .iter()
        .filter(|dataset| dataset.decl.not_live.is_none() && crate::carried(dataset.decl, dataset.registration))
        .flat_map(|dataset| dataset.registration.inputs().iter().map(|input| input.table))
        .collect();
    let needed: HashSet<usize> = carried_inputs.iter().map(|table| table.index()).collect();
    let raw: Vec<RecordedTable> = kept_raw_tables().iter().filter(|table| needed.contains(&table.store)).cloned().collect();
    for (case, plan) in cases_n(10, short_plans().prop_filter("a join needs a second run", |plan| plan.runs.len() > 1)) {
        let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
        let carrying = |dataset: &crate::Recorded| crate::carried(dataset.decl, dataset.registration);
        let keep = |decl: &crate::decl::Decl, registration: Registration| decl.not_live.is_none() && crate::carried(decl, registration);
        let variants = vec![
            (Some(true), RecordedForms::keeping(facts.clone(), keep)),
            (Some(false), RecordedForms::keeping(facts.clone(), keep)),
        ];
        let recorded = record_each_packed(&facts, &plan, &Covering::of(carried_inputs.iter().copied(), case), &raw, None, variants);
        let carried_owns = todays_folds(&recorded[0], &live, |at| carrying(live[at]));
        let own_owns = todays_folds(&recorded[1], &live, |at| carrying(live[at]));
        for (recorded, owns) in recorded.iter().zip([carried_owns, own_owns]) {
            let carried = recorded.carried == Some(true);
            let coverage = check_with(recorded, &live, owns, carrying).unwrap_or_else(|why| panic!("case {case}, carried {carried}: {why}"));
            seeded.extend(coverage.seeded);
        }
    }
    let twelve: BTreeSet<&'static str> = forms.datasets.iter().filter(|dataset| crate::carried(dataset.decl, dataset.registration)).map(|dataset| dataset.decl.name).collect();
    let never: Vec<&&str> = twelve.difference(&seeded).collect();
    assert!(never.is_empty(), "in no generated case did these carried folds hold anything at the first hour of a seeded run, so their seeding was compared on empty state only: {never:?}");
}

#[test]
fn recorder_oracle_continuing_an_unconfirmed_load_does_not_certify_its_totals() {
    let plan = Plan::new((0..3).map(|_| RunPlan::new(recorded_hours(1))).collect());
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let forms = RecordedForms::keeping(facts.clone(), crate::carried);
    let mut writing = Writing::new(&facts, &raw, None, (None, forms));
    plan.write_seen_covering(&covering(777), &mut |store, run, hour, recorded| {
        writing.carried = Some(writing.hours == 2);
        writing.seen(store, run, hour, recorded);
    });
    let file = RecordingFile::open(Arc::new(writing.into_bytes())).unwrap();
    let parent = file.run_dir(RunId(1)).unwrap();
    let child = file.run_dir(RunId(2)).unwrap();
    assert_eq!(child.start.first, parent.through + 1);
    let mut checked = 0;
    for table in &parent.tables {
        if matches!(table.spec.table, TableId::Carry(_)) && matches!(table.standings.at(parent.through), Some(Standing::NotRecorded(_))) {
            let inherited = child.tables.iter().find(|held| held.spec.table == table.spec.table).unwrap();
            assert!(matches!(inherited.standings.at(child.through), Some(Standing::NotRecorded(_))), "{:?}", table.spec.table);
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[test]
fn recorder_oracle_a_continuation_refuses_an_unreadable_series_baseline() {
    assert_baseline_refused(Plan::new(vec![RunPlan::new(recorded_hours(1)), RunPlan::new(recorded_hours(1))]));
}

#[test]
fn recorder_oracle_an_inline_hour_refuses_an_unreadable_series_baseline() {
    assert_baseline_refused(Plan::new(vec![RunPlan::new(recorded_hours(2))]));
}

fn assert_baseline_refused(plan: Plan) {
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let forms = RecordedForms::keeping(facts.clone(), crate::carried);
    let mut writing = Writing::new(&facts, &raw, None, (Some(true), forms));
    plan.write_seen_covering(&covering(777), &mut |store, run, hour, recorded| {
        if writing.hours == 1 {
            let dataset = writing.forms.datasets.iter_mut().find(|ds| {
                ds.withheld.is_none() && matches!(ds.writer, Writer::Series(_) | Writer::Chain { series: Some(_), .. })
            }).expect("a carried series");
            dataset.writer = Writer::Frozen {
                raw_len: 32,
                blob: crate::drive::FrozenBlob::Memory(Box::default()),
                inherited_reader: None,
            };
        }
        writing.seen(store, run, hour, recorded);
    });
    assert!(writing.failed.expect("the baseline failed to thaw").to_string().contains("decompress"));
}

#[test]
fn recorder_oracle_keyed_chain_resume_data_is_identified_before_decoding_the_rows() {
    let mut file = FileWriter::create(Vec::new()).unwrap();
    file.commit().unwrap();
    let committed = RecordingFile::open(Arc::new(file.into_sink())).unwrap();
    let mut forms = RecordedForms::new(Facts::default());
    for version in [1, 2] {
        let error = forms.load(&[version], &committed).unwrap_err();
        assert!(error.to_string().contains(&format!("saved in version {version}")), "{error}");
    }
}

#[test]
fn recorder_oracle_withholding_a_dataset_also_withholds_its_last_carry_records() {
    let mut forms = RecordedForms::keeping(Facts::default(), crate::carried);
    let ds = forms.datasets.first_mut().unwrap();
    let mut writer = FileWriter::create(Vec::new()).unwrap();
    let run = RunId(1);
    writer.begin_run(run, start(5)).unwrap();
    let mut ft = tables(&mut writer, run);
    RecordedForms::declare(ds, &mut ft);
    let carry = ds.carry.as_mut().unwrap();
    let index = carry.table() as usize;
    carry.seeded(&mut ft, Ok(()));
    let table = ft.state(carry.table());
    let row = table.born_for_fill(1);
    table.set(row, crate::carry::RECORD, recording_format::Cell::bytes(&[42]));
    writer.end_hour(run, 5).unwrap();
    RecordedForms::withhold(ds, &mut tables(&mut writer, run), "failed to thaw");
    assert!(!ds.carry.as_ref().unwrap().was_seeded());
    writer.end_hour(run, 6).unwrap();
    writer.finish_run(run).unwrap();
    let file = RecordingFile::open(Arc::new(writer.into_sink())).unwrap();
    let dir = file.run_dir(run).unwrap();
    let standings = &dir.tables[index].standings;
    assert!(matches!(standings.at(5), Some(Standing::Complete)));
    assert!(matches!(standings.at(6), Some(Standing::Withheld(_))));
}

#[test]
fn recorder_oracle_a_frozen_history_keeps_the_start_of_an_unchanged_command_across_a_continuation() {
    use dataset::stream::{Encoder, Record};
    let mut forms = RecordedForms::keeping(Facts::default(), crate::carried);
    let ds = forms.datasets.iter_mut().find(|ds| {
        crate::kind_of(ds.decl, ds.registration) == recording_format::FormKind::Spans
    }).unwrap();
    let mut writer = FileWriter::create(Vec::new()).unwrap();
    let seed = |count, known| {
        let mut bytes = widget_data::model::Writer::default();
        let mut encoder = Encoder::default();
        encoder.encode(&mut bytes, &Record::Seed { absent: Arc::from("") });
        encoder.encode(&mut bytes, &Record::Sight { absent: Arc::from("") });
        for key in 0..count {
            encoder.encode(&mut bytes, &Record::Open { key, lane: 7, id: 42, known });
        }
        bytes.bytes
    };
    let parent = RunId(1);
    writer.begin_run(parent, start(5)).unwrap();
    let mut ft = tables(&mut writer, parent);
    RecordedForms::declare(ds, &mut ft);
    let Writer::History(history) = &mut ds.writer else { unreachable!() };
    history.hour(&mut ft, 5, &seed(65_536, true), &ds.name).unwrap();
    writer.end_hour(parent, 5).unwrap();
    writer.finish_run(parent).unwrap();
    ds.freeze_writer(None);
    assert!(matches!(ds.writer, Writer::Frozen { .. }));
    ds.thaw_writer(None).unwrap();
    let Writer::History(history) = &ds.writer else { unreachable!() };
    let spans = history.snapshot_spans();
    let child = RunId(2);
    writer.begin_run(child, start(6)).unwrap();
    let mut ft = tables(&mut writer, child);
    RecordedForms::declare(ds, &mut ft);
    let Writer::History(history) = &mut ds.writer else { unreachable!() };
    history.carry_spans(spans);
    history.hour(&mut ft, 6, &seed(1, false), &ds.name).unwrap();
    assert_eq!(history.snapshot_spans().get(&0), Some(&(5, 7, 42, false)));
}

#[test]
fn recorder_oracle_separate_batch_drivers_do_not_share_an_hourly_design_observation() {
    let facts = Facts::default();
    let registration = registration("production.produced-models").unwrap();
    let plan = Plan::new(vec![RunPlan::new(recorded_hours(1)), RunPlan::new(recorded_hours(1))]);
    let mut ticks = Vec::new();
    plan.write_seen_covering(&covering(777), &mut |store, _, hour, _| {
        let mut driver = Driver::new_serial(&[registration], &facts);
        driver.drive_batch_hour(hour, true, false, store, |_, at| {
            ticks.push(at.tick);
            Ok(())
        }).unwrap();
    });
    assert_eq!(ticks.len(), 2);
    assert_ne!(ticks[0], ticks[1]);
}

const BANKING: [&str; 6] = [
    "production.produced",
    "production.produced-types",
    "production.produced-models",
    "production.spending",
    "production.losses",
    "wars.scoreboard",
];

fn banked_sizes(hours: usize) -> BTreeMap<&'static str, [u64; 2]> {
    let runs = (0..4).map(|_| RunPlan::new(recorded_hours(hours))).collect();
    let plan = Plan { start: 3, begin: Begin::Held, content: None, runs };
    let forms = RecordedForms::new(Facts::default());
    let inputs = forms.datasets.iter().filter(|dataset| dataset.decl.not_live.is_none()).flat_map(|dataset| dataset.registration.inputs().iter().map(|input| input.table));
    let events = [replay_data::rows::TableId::ShipLosses, replay_data::rows::TableId::EquipmentLossCoverage];
    let covering = Covering::of(inputs.filter(|table| !events.contains(table)), 7_310_221_904_118_337_502).quiet();
    let recorded = record(&plan, &covering, None, Some(true));
    let file = RecordingFile::open(Arc::new(recorded.bytes)).expect("the recording opens");
    let census = file.census().expect("the file's census");
    let mut sizes: BTreeMap<&'static str, [u64; 2]> = BTreeMap::new();
    for counted in &census.parts {
        let (form, carry) = match counted.place.table {
            Some(TableId::Form(form)) => (form, 0),
            Some(TableId::Carry(form)) => (form, 1),
            _ => continue,
        };
        let name = &file.root().forms[usize::from(form.0)].name;
        let dataset = name.split(['?', '#']).next().unwrap_or(name);
        if let Some(&banking) = BANKING.iter().find(|&&banking| banking == dataset) {
            sizes.entry(banking).or_default()[carry] += counted.bytes;
        }
    }
    sizes
}

#[test]
fn carrying_banked_totals_across_loads_costs_by_the_load_not_by_the_hour() {
    let (short, long) = (banked_sizes(120), banked_sizes(360));
    let grown = |dataset: &str| {
        let ([readings_short, carry_short], [readings_long, carry_long]) = (short.get(dataset).copied().unwrap_or_default(), long.get(dataset).copied().unwrap_or_default());
        (readings_long.saturating_sub(readings_short), carry_long.saturating_sub(carry_short))
    };
    let heavy: Vec<String> = BANKING
        .iter()
        .map(|&dataset| (dataset, grown(dataset)))
        .filter(|&(_, (readings, carry))| readings == 0 || carry >= readings)
        .map(|(dataset, (readings, carry))| format!("{dataset}: carry tables grew {carry} bytes while readings grew {readings} bytes"))
        .collect();
    assert!(heavy.is_empty(), "two hundred and forty more hours in each of four runs grew these carry tables at least as much as their readings:
{}", heavy.join("
"));
}

fn opened(recorded: &Recorded) -> recording::Reader {
    recording::Reader::open_with(Arc::new(recorded.bytes.clone()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("the reader opens the recording")
}

fn read_bytes(cell: &recording::Cell<'static>) -> Vec<u8> {
    match cell {
        recording::Cell::Value(recording::Scalar::Bytes(bytes)) => bytes.to_vec(),
        other => panic!("a bytes cell, not {other:?}"),
    }
}

fn carried(reader: &recording::Reader, at: &recording::At, form: FormId) -> recording::CarriedAt {
    let generation = recording::Generation::new(0);
    let mut batch = reader.batch(&generation);
    let slot = batch.carried(at, form);
    batch.run(None).take(slot).unwrap_or_else(|why| panic!("form {} at hour {} is answered: {why:?}", form.0, at.hour))
}

fn carried_state(reader: &recording::Reader, at: &recording::At, run: RunId, name: &str, form: FormId, attrs: FormId) -> State {
    let base_name = name.split('?').next().unwrap_or(name);
    let reg = registration(base_name).expect("a registered dataset");
    let decl = crate::decl::written_of(base_name).expect("a declared dataset");
    let held = carried(reader, at, attrs);
    let recording::Carried::Table { columns: width, keys, cells: values } = &held.body else { panic!("a chain table's attributes are a table") };
    let row = keys.iter().position(|&key| key == ATTR_KEY).expect("the attributes row");
    let row = &values[row * width..(row + 1) * width];
    let columns = cells::columns_of(&read_bytes(&row[ATTR_COLUMNS as usize])).expect("columns read");
    let columns = crate::named::labelled(reg.name(), columns, &read_bytes(&row[ATTR_LABELS as usize]), &Facts::default()).expect("column labels read");
    let missing = match &row[ATTR_MISSING as usize] {
        recording::Cell::Missing(id) => Some(crate::back::refusal(&reader.text(run, *id).expect("the refusal's text"), row.get(ATTR_IN_PART as usize))),
        _ => None,
    };
    let population = cells::population_of(&read_bytes(&row[ATTR_POPULATION as usize])).expect("population reads");
    let body = carried(reader, at, form);
    let recording::Carried::Table { columns: body_width, keys, cells: values } = &body.body else { panic!("a chain form is a table") };
    assert_eq!(*body_width, 2);
    let kept_columns: Vec<usize> = columns
        .iter()
        .enumerate()
        .filter_map(|(at, column)| reg.descriptor().column(&column.key).is_none_or(|spec| kept(decl, spec)).then_some(at))
        .collect();
    let mut ordered: Vec<(RowKey, Vec<Cell>)> = Vec::with_capacity(keys.len());
    for row_idx in 0..keys.len() {
        let row = &values[row_idx * body_width..(row_idx + 1) * body_width];
        let _rank = read_number(&row[usize::from(crate::chain::PACKED_RANK)]).expect("a rank") as u64;
        let raw = read_bytes(&row[usize::from(crate::chain::PACKED_ROW)]);
        let (key, row_cells, _) = crate::chain::unpack_row(&raw, &kept_columns, columns.len()).expect("a packed row reads");
        ordered.push((key, row_cells));
    }
    ordered.sort_by(|(a, _), (b, _)| a.as_str().cmp(b.as_str()));
    let mut out = Table::new(columns);
    for (key, row_cells) in ordered {
        out.push(key, row_cells).expect("a rebuilt row fits");
    }
    State { table: out, missing, population }
}

fn dark_of_standing(standing: &recording::Standing) -> Option<Dark> {
    match standing {
        recording::Standing::NotRecorded(why) => Some(Dark::Gap(Arc::clone(why))),
        recording::Standing::Unavailable(why) => Some(Dark::Blind(Arc::clone(why))),
        _ => None,
    }
}

fn read_number(cell: &recording::Cell<'static>) -> Option<i64> {
    match cell {
        recording::Cell::Value(recording::Scalar::Int(number)) => Some(*number),
        recording::Cell::Value(recording::Scalar::Uint(number)) => i64::try_from(*number).ok(),
        _ => None,
    }
}

fn series_on_line(reader: &recording::Reader, at: &recording::At, run: RunId, name: &str) -> (Light, BTreeMap<u64, Reading>) {
    let form = crate::cache::stored(reader, name).current().expect("the series is declared");
    let got = carried(reader, at, form);
    let recording::Carried::Table { columns, keys, cells } = &got.body else { panic!("{name} is a table of lines") };
    let mut lines = BTreeMap::new();
    for (index, &key) in keys.iter().enumerate() {
        let (number, mark) = streams::held(&cells[index * columns..(index + 1) * columns]);
        let reading = streams::reading_of(number, mark, &|id| reader.text(run, id).map(Arc::from)).expect("a line reads");
        lines.insert(key as u64, reading);
    }
    (dark_of_standing(&got.standing).map_or(Light::Lit, Light::Dark), lines)
}

fn line_pages(reader: &recording::Reader, at: &recording::At, line: &recording::Line, form: FormId) -> (recording::CarriedAt, Vec<(RunId, recording::LogAt)>) {
    let held = carried(reader, at, form);
    let recording::Carried::Log { rows } = &held.body else { panic!("form {} is a log", form.0) };
    let generation = recording::Generation::new(0);
    let mut batch = reader.batch(&generation);
    let slots: Vec<_> = rows
        .iter()
        .map(|(stretch, rows)| {
            let index = line.stretches.iter().position(|held| held == stretch).expect("a stretch of the line");
            (stretch.run, batch.line_log(at, TableId::Form(form), index, rows.clone()))
        })
        .collect();
    let mut answers = batch.run(None);
    let pages = slots.into_iter().map(|(run, slot)| (run, answers.take(slot).unwrap_or_else(|why| panic!("form {} at hour {} reads its line's page: {why:?}", form.0, at.hour)))).collect();
    (held, pages)
}

fn owned(cell: &recording::Cell<'static>) -> OwnedCell {
    match cell {
        recording::Cell::Value(recording::Scalar::Bytes(bytes)) => OwnedCell::Bytes(bytes.to_vec()),
        recording::Cell::Value(_) => OwnedCell::Number(read_number(cell).expect("a number")),
        recording::Cell::Missing(id) => OwnedCell::Missing(*id),
        recording::Cell::Unrecorded => OwnedCell::Unrecorded,
        recording::Cell::Absent => OwnedCell::Absent,
    }
}

fn page_cells(page: &recording::LogAt, index: usize) -> Vec<OwnedCell> {
    page.cells[index * page.columns..(index + 1) * page.columns].iter().map(owned).collect()
}

fn child_owner(run: RunId, key: Key) -> u32 {
    match (key >> 64) as u32 {
        0 => run.0,
        above => above - 1,
    }
}

fn log_on_line(reader: &recording::Reader, at: &recording::At, line: &recording::Line, name: &str) -> LogState {
    let decl = crate::decl::written_of(name).expect("a declared dataset");
    let descriptor = registration(name).expect("a registered dataset").descriptor();
    let fields = logs::fields(descriptor, decl);
    let child_fields = logs::child_fields(descriptor, decl);
    let form = crate::cache::stored(reader, name).current().expect("the log is declared");
    let children = crate::cache::stored(reader, &format!("{name}{CHILDREN}")).current().expect("the log's children are declared");
    let mut grown: BTreeMap<(u32, u64), Vec<Child>> = BTreeMap::new();
    for (run, page) in line_pages(reader, at, line, children).1 {
        for (index, row) in page.rows.iter().enumerate() {
            let held = page_cells(&page, index);
            let parent = number_of(&held[logs::CHILD_PARENT as usize]).expect("a parent") as u64;
            let hour = number_of(&held[logs::CHILD_HOUR as usize]).expect("an hour") as i32;
            grown.entry((child_owner(run, row.key), parent)).or_default().push(child_of(decl, descriptor, &child_fields, hour, &held[logs::CHILD_FIRST_CELL as usize..]));
        }
    }
    let (held, pages) = line_pages(reader, at, line, form);
    let mut occurrences = Vec::new();
    for (run, page) in pages {
        for (index, row) in page.rows.iter().enumerate() {
            let cells = page_cells(&page, index);
            occurrences.push(Occurrence {
                born: row.born,
                id: number_of(&cells[logs::ID as usize]).expect("an id") as u64,
                index: logs::index_of(bytes_of(&cells[logs::INDEX as usize])).expect("an index reads"),
                cells: log_cells(descriptor, &fields, &cells[logs::FIRST_CELL as usize..]),
                children: grown.remove(&(run.0, row.row)).unwrap_or_default(),
                amended: number_of(&cells[logs::AMENDED as usize]).map(|hour| hour as i32),
            });
        }
    }
    LogState { light: dark_of_standing(&held.standing), occurrences }
}

const SERVICE_RECORD: &str = "land.service-record";

struct Lab {
    writer: FileWriter<Vec<u8>>,
    forms: RecordedForms,
    clocked: bool,
}

impl Lab {
    fn new() -> Lab {
        Lab { writer: FileWriter::create(Vec::new()).expect("a new recording"), forms: RecordedForms::new(Facts::default()), clocked: false }
    }

    fn at(&self) -> usize {
        self.forms.datasets.iter().position(|dataset| dataset.decl.name == SERVICE_RECORD).expect("the service record is written")
    }

    fn cells(&self, value: i64) -> Vec<Cell> {
        vec![Cell::Int(value); self.forms.datasets[self.at()].registration.descriptor().columns.len()]
    }

    fn indexed(&self) -> u8 {
        self.forms.datasets[self.at()].registration.descriptor().columns.iter().position(|column| column.indexed).expect("an indexed column") as u8
    }

    fn run(&mut self, run: u32, hour: Hour, join: Option<Join>, hours: &[Vec<dataset::log::Entry>]) -> io::Result<()> {
        let id = RunId(run);
        let mut begun = start(hour);
        begun.join = join;
        let committed = RecordingFile::open(Arc::new(self.writer.sink().clone())).ok();
        let clock = replay_data::rows::TableId::Clock;
        let unit = (0..clock.schema().len()).find(|&column| clock.field_name(column) == Some("unit")).expect("the clock's unit counter") as u16;
        let started = self.writer.begin_run(id, begun)?;
        let clocked = self.clocked.then(|| started.declare(recording_format::TableSpec::state(TableId::from(clock), recording_format::Refresh::Hourly, false, &vec![(recording_format::ColumnKind::Number, recording_format::Class::Hourly); usize::from(unit) + 1])));
        let at = self.at();
        let mut opened = tables(&mut self.writer, id);
        let dataset = &mut self.forms.datasets[at];
        RecordedForms::declare(dataset, &mut opened);
        if let (Some(join), Some(file)) = (join.filter(|join| join.carried), committed.as_ref()) {
            let read = (join.hour - 1).min(file.run_dir(join.parent).expect("the parent").through);
            let parent = crate::back::Replayer::open(file, join.parent).map_err(io::Error::other)?;
            RecordedForms::inherit_non_series(dataset, &mut opened, (file, &parent), &join, read, hour).map_err(io::Error::other)?;
        }

        for (step, entries) in hours.iter().enumerate() {
            let now = hour + step as Hour;
            let dataset = &mut self.forms.datasets[at];
            if step > 0 {
                let Writer::Log(log) = &dataset.writer else { panic!("the service record is a log") };
                let mut saved = widget_data::model::Writer::default();
                log.save(&mut saved);
                self.writer.commit()?;
                let committed = RecordingFile::open(Arc::new(self.writer.sink().clone())).map_err(|why| io::Error::other(why.to_string()))?;
                let Writer::Log(mut taken) = RecordedForms::writer(dataset) else { panic!("the service record is a log") };
                taken.load(&mut widget_data::model::Reader::new(&saved.bytes), Some(committed.read_at())).map_err(crate::save::codec)?;
                dataset.writer = Writer::Log(taken);
                dataset.freeze_writer(None);
                dataset.thaw_writer(None).map_err(io::Error::other)?;
            }
            let Writer::Log(log) = &mut dataset.writer else { panic!("the service record is a log") };
            log.hour(&mut tables(&mut self.writer, id), now, &dataset::log::encoded(entries), None)?;
            if let Some(clocked) = clocked {
                let table = self.writer.run(id).expect("the run is open").state(clocked).expect("the clock");
                let row = if step == 0 { table.born(0) } else { table.ordinal(0).expect("the clock's row") };
                table.set(row, unit, recording_format::Cell::number(100 + i64::from(now)));
            }
            self.writer.end_hour(id, now)?;
        }
        self.writer.finish_run(id).map(drop)
    }
}

fn log_of(reader: &recording::Reader, run: u32, hour: Hour) -> LogState {
    let line = reader.line(u64::from(run), &recording::Choices::default()).expect("the session's line");
    log_on_line(reader, &reader_at(reader, &line, hour), &line, SERVICE_RECORD)
}

#[test]
fn a_later_session_amends_an_occurrence_born_in_the_hour_its_parent_read_again() {
    use dataset::log::{Amendment, Birth, Entry};
    let mut lab = Lab::new();
    lab.clocked = true;
    let (first, second) = (lab.cells(1), lab.cells(2));
    let born = |id| Entry::Born(Birth { id, index: Vec::new(), cells: first.clone(), children: Vec::new() });
    lab.run(0, 100, None, &[vec![Entry::Seed, Entry::Sight, born(7)], Vec::new()]).unwrap();
    let reread = Join { parent: RunId(0), hour: 101, evidence: Evidence::Only, carried: true };
    lab.run(1, 101, Some(reread), &[vec![Entry::Seed, Entry::Sight, born(8)], Vec::new(), Vec::new()]).unwrap();
    let amendment = Entry::Amend(Amendment { born: 101, id: 8, index: Vec::new(), cells: second, children: Vec::new() });
    let later = Join { parent: RunId(1), hour: 104, evidence: Evidence::Process, carried: true };
    lab.run(2, 104, Some(later), &[vec![Entry::Seed, Entry::Sight, amendment]]).expect("the occurrence the session logged in the hour it read again is found and amended");
    let reader = recording::Reader::open_with(Arc::new(lab.writer.into_sink()), recording::Limits::ASSIGNED, recording::Threads::Inline).unwrap();
    let line = reader.line(2, &recording::Choices::default()).unwrap();
    assert_eq!(line.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect::<Vec<_>>(), [(0, 100, 101), (1, 102, 103), (2, 104, 104)], "the first join is read again");
    let log = log_of(&reader, 2, 104);
    assert!(log.occurrences.iter().any(|event| event.id == 8 && event.amended == Some(104)), "{:?}", log.occurrences.iter().map(|event| (event.id, event.amended)).collect::<Vec<_>>());
}

#[test]
fn a_session_resumed_after_one_that_held_only_the_hour_it_read_again_amends_that_sessions_occurrence() {
    use dataset::log::{Amendment, Birth, Entry};
    let mut lab = Lab::new();
    lab.clocked = true;
    let (first, second) = (lab.cells(1), lab.cells(2));
    let born = |id| Entry::Born(Birth { id, index: Vec::new(), cells: first.clone(), children: Vec::new() });
    lab.run(0, 100, None, &[vec![Entry::Seed, Entry::Sight, born(7)], Vec::new()]).unwrap();
    let reread = Join { parent: RunId(0), hour: 101, evidence: Evidence::Only, carried: true };
    lab.run(1, 101, Some(reread), &[vec![Entry::Seed, Entry::Sight, born(8)]]).unwrap();
    let amendment = Entry::Amend(Amendment { born: 101, id: 8, index: Vec::new(), cells: second, children: Vec::new() });
    let resumed = Join { parent: RunId(1), hour: 102, evidence: Evidence::Process, carried: true };
    lab.run(2, 102, Some(resumed), &[vec![Entry::Seed, Entry::Sight, amendment]]).expect("the resumed session finds the occurrence the one-hour session logged");
    let reader = recording::Reader::open_with(Arc::new(lab.writer.into_sink()), recording::Limits::ASSIGNED, recording::Threads::Inline).unwrap();
    let log = log_of(&reader, 2, 102);
    assert!(log.occurrences.iter().any(|event| event.id == 8 && event.amended == Some(102)), "{:?}", log.occurrences.iter().map(|event| (event.id, event.amended)).collect::<Vec<_>>());
}

#[test]
fn a_large_resumed_log_can_make_its_first_amendment_to_a_parent_occurrence() {
    use dataset::log::{Amendment, Birth, Entry};
    let mut lab = Lab::new();
    let born = |id| Entry::Born(Birth { id, index: Vec::new(), cells: lab.cells(1), children: Vec::new() });
    let parent = vec![Entry::Seed, Entry::Sight, born(7)];
    let mut child = vec![Entry::Seed, Entry::Sight];
    child.extend((8..8_200).map(born));
    lab.run(0, 100, None, &[parent]).unwrap();
    let join = Join { parent: RunId(0), hour: 101, evidence: Evidence::Only, carried: true };
    let amendment = Entry::Amend(Amendment {
        born: 100, id: 7, index: Vec::new(), cells: lab.cells(2), children: Vec::new(),
    });
    lab.run(1, 101, Some(join), &[child, vec![amendment]]).unwrap();
    let reader = recording::Reader::open_with(
        Arc::new(lab.writer.into_sink()), recording::Limits::ASSIGNED, recording::Threads::Inline,
    ).unwrap();
    let log = log_of(&reader, 1, 102);
    assert!(log.occurrences.iter().any(|event| event.id == 7 && event.amended == Some(102)));
}

#[test]
fn a_seeded_log_amends_an_occurrence_born_before_the_load_on_its_own_line_only_and_an_uncarried_join_reads_none_of_it() {
    use dataset::log::{Amendment, Birth, Entry, IndexAdd};
    let mut lab = Lab::new();
    let indexed = lab.indexed();
    let born = Birth { id: 7, index: vec![(indexed, 3)], cells: lab.cells(1), children: vec![Child { hour: 100, cells: lab.cells(9), named: None }] };
    lab.run(0, 100, None, &[vec![Entry::Seed, Entry::Sight, Entry::Born(born)]]).expect("the parent records its occurrence");
    let join = |carried| Some(Join { parent: RunId(0), hour: 101, evidence: Evidence::Only, carried });
    let amendment = Amendment { born: 100, id: 7, index: vec![IndexAdd { column: indexed, prior: vec![3], added: vec![5] }], cells: lab.cells(2), children: vec![Child { hour: 101, cells: lab.cells(4), named: None }] };
    let again = Amendment { born: 100, id: 7, index: vec![IndexAdd { column: indexed, prior: vec![3, 5], added: vec![6] }], cells: lab.cells(3), children: vec![Child { hour: 102, cells: lab.cells(5), named: None }] };
    lab.run(1, 101, join(true), &[vec![Entry::Seed, Entry::Sight, Entry::Amend(amendment)], vec![Entry::Amend(again)]]).expect("a seeded log's hours amend an occurrence born before the load, before and after a stop");
    lab.run(2, 101, join(true), &[vec![Entry::Seed, Entry::Sight]]).expect("a second child of the same parent records its hour");
    let own = Birth { id: 8, index: Vec::new(), cells: lab.cells(6), children: Vec::new() };
    lab.run(3, 101, join(false), &[vec![Entry::Seed, Entry::Sight, Entry::Born(own)]]).expect("a child of an uncarried join records its hour");
    let bytes = Arc::new(lab.writer.into_sink());
    let reader = recording::Reader::open_with(Arc::new(bytes.to_vec()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("the reader opens the recording");
    let file = RecordingFile::open(bytes).expect("the recording opens");
    let counts_of = |run: u32, hour: Hour| {
        let line = reader.line(u64::from(run), &recording::Choices::default()).expect("the session's line");
        (counts_at(&file, &file.run_dir(RunId(run)).expect("the run directory reads"), SERVICE_RECORD, hour), counts_on_line(&file, &reader, &reader_at(&reader, &line, hour), SERVICE_RECORD))
    };
    assert_eq!(counts_of(0, 100), (Counted::from([((indexed, 3), 1)]), Counted::from([((indexed, 3), 1)])), "the parent counts its own birth");
    assert_eq!(counts_of(1, 102), (Counted::from([((indexed, 5), 1), ((indexed, 6), 1)]), Counted::from([((indexed, 3), 1), ((indexed, 5), 1), ((indexed, 6), 1)])), "the amending child counts the values it added, and its line adds the parent's");
    assert_eq!(counts_of(2, 101), (Counted::new(), Counted::from([((indexed, 3), 1)])), "the other child counts nothing of its own");
    assert_eq!(counts_of(3, 101), (Counted::new(), Counted::new()), "an uncarried join counts nothing of the parent's");
    let fired = Child { hour: 100, cells: child_cells(9), named: None };
    let parent = Occurrence { born: 100, id: 7, index: vec![(indexed, 3)], cells: blank_cells(1), children: vec![fired.clone()], amended: None };
    let amended = Occurrence { index: vec![(indexed, 3), (indexed, 5)], cells: blank_cells(2), children: vec![fired.clone(), Child { hour: 101, cells: child_cells(4), named: None }], amended: Some(101), ..parent };
    assert_eq!(log_of(&reader, 0, 100).occurrences, vec![parent.clone()], "the parent's own line");
    let later = Occurrence { index: vec![(indexed, 3), (indexed, 5), (indexed, 6)], cells: blank_cells(3), children: vec![fired, Child { hour: 101, cells: child_cells(4), named: None }, Child { hour: 102, cells: child_cells(5), named: None }], amended: Some(102), ..parent };
    assert_eq!(log_of(&reader, 1, 101).occurrences, vec![amended], "the amending child's line shows the parent's occurrence as amended, with the child rows the parent wrote");
    assert_eq!(log_of(&reader, 1, 102).occurrences, vec![later], "after a stop and a take-up, the child amends its own amendment row");
    assert_eq!(log_of(&reader, 2, 101).occurrences, vec![parent], "another child of the same parent does not see the first child's amendment");
    let uncarried = log_of(&reader, 3, 101).occurrences;
    assert_eq!(uncarried.iter().map(|occurrence| occurrence.id).collect::<Vec<_>>(), vec![8], "an uncarried join reads nothing of the parent's log");
}

#[test]
fn a_log_cursor_patches_amendments_in_place_and_matches_fresh_pages() {
    use dataset::log::{Amendment, Birth, Entry, Filter, IndexAdd};
    use dataset::log_read::Ask;
    let mut lab = Lab::new();
    let indexed = lab.indexed();
    let born1 = Birth { id: 1, index: vec![(indexed, 3)], cells: lab.cells(10), children: Vec::new() };
    let born2 = Birth { id: 2, index: vec![(indexed, 4)], cells: lab.cells(20), children: Vec::new() };
    let amend_same_index = Amendment { born: 100, id: 1, index: Vec::new(), cells: lab.cells(11), children: Vec::new() };
    let amend_new_index = Amendment { born: 100, id: 2, index: vec![IndexAdd { column: indexed, prior: vec![4], added: vec![3] }], cells: lab.cells(21), children: Vec::new() };
    let born3 = Birth { id: 3, index: vec![(indexed, 3)], cells: lab.cells(30), children: Vec::new() };
    lab.run(
        0,
        100,
        None,
        &[
            vec![Entry::Seed, Entry::Sight, Entry::Born(born1), Entry::Born(born2)],
            vec![Entry::Amend(amend_same_index)],
            vec![Entry::Amend(amend_new_index), Entry::Born(born3)],
        ],
    )
    .expect("the run records births and amendments");
    let reader = recording::Reader::open_with(Arc::new(lab.writer.into_sink()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("the reader opens");
    let line = reader.line(0, &recording::Choices::default()).expect("line 0");
    let registration = registration(SERVICE_RECORD).expect("registered");
    let decl = crate::decl::decl_of(SERVICE_RECORD).expect("declared");
    let instance = crate::instances(registration.descriptor()).remove(0);
    let form = crate::windows::log_form(&reader, decl, registration, &instance, &Facts::default()).expect("log form");
    let generation = recording::Generation::default();

    for filter in [None, Some(Filter::one(indexed, 3))] {
        let ask = Ask { filter, offset: 0, limit: 10, sift: Default::default() };
        let c100 = crate::windows::page_with_cursor_shallow(&reader, &line, &generation, &form, 100, &ask, None, true).expect("h100");
        let c101 = crate::windows::page_with_cursor_shallow(&reader, &line, &generation, &form, 101, &ask, Some(&c100), true).expect("h101");
        let c102 = crate::windows::page_with_cursor_shallow(&reader, &line, &generation, &form, 102, &ask, Some(&c101), true).expect("h102");
        let back = crate::windows::page_with_cursor_shallow(&reader, &line, &generation, &form, 100, &ask, Some(&c102), true).expect("back to h100");

        for (hour, page) in [(100, &c100.page), (101, &c101.page), (102, &c102.page), (100, &back.page)] {
            let fresh = crate::windows::page(&reader, &line, &generation, &form, hour, &ask).expect("fresh");
            assert_eq!(page.total, fresh.total, "total matches fresh at hour {hour}");
            assert_eq!(page.rows, fresh.rows, "rows match fresh at hour {hour}");
        }
    }
}

fn declared_again(bytes: &[u8], open: bool, change: impl Fn(&mut recording_format::FormDecl)) -> Vec<u8> {
    let file = RecordingFile::open(Arc::new(bytes.to_vec())).expect("the recording opens");
    let mut root = file.root().clone();
    root.forms.iter_mut().for_each(change);
    if open {
        root.open = file.runs().to_vec();
        root.finished = None;
    }
    root.revision += 1;
    let encoded = root.encode();
    let mut out = bytes.to_vec();
    let footer = recording_format::envelope::footer(out.len() as u64, encoded.len() as u64, &recording_format::envelope::root_digest(&encoded));
    out.extend_from_slice(&encoded);
    out.extend_from_slice(&footer);
    out
}

#[test]
fn a_stored_form_another_version_wrote_is_refused_as_not_up_to_date_and_never_read_as_this_versions_layout() {
    use dataset::log::{Birth, Entry};
    let mut lab = Lab::new();
    let born = Birth { id: 7, index: Vec::new(), cells: lab.cells(1), children: Vec::new() };
    lab.run(0, 100, None, &[vec![Entry::Seed, Entry::Sight, Entry::Born(born)]]).expect("the run records its occurrence");
    let bytes = lab.writer.into_sink();
    let registration = registration(SERVICE_RECORD).expect("a registered dataset");
    let decl = crate::decl::decl_of(SERVICE_RECORD).expect("a declared dataset");
    let instance = crate::instances(registration.descriptor()).remove(0);
    let version = registration.descriptor().version;
    assert_eq!(crate::version_of_dataset(registration), version, "a log form keeps its dataset's version");
    let chain = crate::decl::written().filter_map(|decl| crate::registration(decl.name)).find(|registration| registration.chain()).expect("a chain dataset");
    assert_eq!(crate::version_of_dataset(chain), chain.descriptor().version + crate::CHAIN_ATTRIBUTES, "a chain form, whose attributes say whether its refusal is in part, never reads as current from a build that did not write that");
    let part = |cell: Option<&recording::Cell>| crate::back::refusal("Factories are only partly recorded at this hour", cell).in_part();
    assert!(part(Some(&recording::Cell::Value(recording::Scalar::Int(1)))) && !part(Some(&recording::Cell::Value(recording::Scalar::Int(0)))) && !part(None), "a stored refusal is in part only when its attribute says so, whatever its words");
    let read = |bytes: Vec<u8>| {
        let reader = recording::Reader::open_with(Arc::new(bytes), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("the reader opens the recording");
        match crate::windows::log_form(&reader, decl, registration, &instance, &Facts::default()) {
            Ok(_) => Ok(()),
            Err(recording::Refusal::Refused { name, detail }) => Err((name, detail.to_string())),
            Err(other) => panic!("a stored form is refused by name, not {other:?}"),
        }
    };
    assert_eq!(read(bytes.clone()), Ok(()), "a form this version stored reads");
    let not_current = |reason: &str| Err((crate::back::NOT_CURRENT, reason.to_owned()));
    let stamped = |held: u32, form: String| move |decl: &mut recording_format::FormDecl| {
        if decl.name == form {
            decl.version = held;
        }
    };
    for held in [version + 1, version - 1] {
        assert_eq!(read(declared_again(&bytes, false, stamped(held, SERVICE_RECORD.to_owned()))), not_current(crate::back::NOT_UPDATED), "a log stored by version {held} is not read as version {version}'s layout");
        assert_eq!(read(declared_again(&bytes, false, stamped(held, format!("{SERVICE_RECORD}{CHILDREN}")))), not_current(crate::back::NOT_UPDATED), "nor are its occurrences' children");
    }
    assert_eq!(read(declared_again(&bytes, true, stamped(version + 1, SERVICE_RECORD.to_owned()))), not_current(crate::back::UPDATES_WHEN_FINISHED), "a recording still open for recording says its analytics update once the recorder has finished it");
    let undeclared = declared_again(&bytes, false, |decl| {
        if decl.name.starts_with(SERVICE_RECORD) {
            decl.name = format!("retired.{}", decl.name);
        }
    });
    assert_eq!(read(undeclared), not_current(crate::back::NOT_UPDATED), "a form a recording does not declare is not up to date, not missing from the recording");
}

fn blank_cells(value: i64) -> Vec<Cell> {
    let descriptor = registration(SERVICE_RECORD).expect("a registered dataset").descriptor();
    let decl = crate::decl::written_of(SERVICE_RECORD).expect("a declared dataset");
    logs::fields(descriptor, decl).iter().map(|field| if field.is_some() { Cell::Int(value) } else { Cell::Empty }).collect()
}

fn child_cells(value: i64) -> Vec<Cell> {
    let descriptor = registration(SERVICE_RECORD).expect("a registered dataset").descriptor();
    let decl = crate::decl::decl_of(SERVICE_RECORD).expect("a declared dataset");
    logs::child_fields(descriptor, decl).iter().map(|field| if field.is_some() { Cell::Int(value) } else { Cell::Empty }).collect()
}

fn reader_at(reader: &recording::Reader, line: &recording::Line, hour: Hour) -> recording::At {
    recording::At { revision: reader.revision(), line: line.id, hour }
}

#[test]
fn a_union_form_read_across_a_load_equals_todays_fold_of_the_whole_line_at_every_hour() {
    let forms = RecordedForms::new(Facts::default());
    let union: Vec<&crate::Recorded> = forms.datasets.iter().filter(|dataset| dataset.decl.not_live.is_none() && dataset.decl.carry == Carry::Union).collect();
    assert_eq!(union.iter().map(|dataset| dataset.decl.name).collect::<BTreeSet<_>>(), BTreeSet::from(["land.leader-command-names", "politics.idea-names", "production.type-names", "research.technologies"]));
    let mut from_earlier = 0usize;
    let keep = |decl: &crate::decl::Decl, _: Registration| decl.not_live.is_none() && decl.carry == Carry::Union;
    for (case, plan) in cases_n(8, plans().prop_filter("a join needs a second run", |plan| plan.runs.len() > 1)) {
        let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
        let variants = vec![
            (Some(true), RecordedForms::keeping(facts.clone(), keep)),
            (Some(false), RecordedForms::keeping(facts.clone(), keep)),
        ];
        let recorded = record_each_packed(&facts, &plan, &covering(case), &[], None, variants);
        let stretches = &recorded[0].stretches;
        if stretches.len() <= 1 {
            continue;
        }
        let folded_by_stretch: Vec<Vec<Vec<State>>> = stretches
            .iter()
            .map(|stretch| {
                let wants: Vec<Want<'_>> = union.iter().map(|dataset| Want { registration: dataset.registration, instance: &dataset.instance, series: false, joins: None }).collect();
                dataset_fixtures::shapes::folds(&recorded[0].campaign, &wants, &[(stretch.campaign, stretch.first, stretch.last)], stretch.first..=stretch.last)
                    .into_iter()
                    .map(|hours| match hours {
                        Hours::Chain(states) => states,
                        _ => panic!("a union form folds as a chain"),
                    })
                    .collect()
            })
            .collect();
        for (carried_join, recorded) in [true, false].into_iter().zip(&recorded) {
            let tip = recorded.stretches.last().expect("at least two stretches");
            let reader = opened(recorded);
            let line = reader.line(u64::from(tip.run.0), &recording::Choices::default()).expect("the tip's line");
            for (at, dataset) in union.iter().enumerate() {
                assert_eq!(crate::kind_of(dataset.decl, dataset.registration), recording_format::FormKind::Points, "{} is written as cell change points", dataset.name);
                let form = crate::cache::stored(&reader, &dataset.name).current().expect("the form is declared");
                let attrs = crate::cache::stored(&reader, &format!("{}{TABLE}", dataset.name)).current().expect("the form's attributes are declared");
                let mut prior: Option<dataset_fixtures::shapes::Rows> = None;
                for (stretch_at, stretch) in recorded.stretches.iter().enumerate() {
                    let states = &folded_by_stretch[stretch_at][at];
                    for hour in stretch.first..=stretch.last {
                        let local = dataset_fixtures::shapes::table_of(&states[(hour - stretch.first) as usize]);
                        let whole = match &prior {
                            Some(prior) => fold_shapes::carry::union(prior, &local),
                            None => fold_shapes::carry::by_key(&local),
                        };
                        let own: HashSet<&str> = local.rows.iter().map(|(key, _)| key.as_str()).collect();
                        if whole.rows.iter().any(|(key, _)| !own.contains(key.as_str())) {
                            from_earlier += 1;
                        }
                        let got = carried_state(&reader, &reader_at(&reader, &line, hour), stretch.run, &dataset.name, form, attrs);
                        assert_eq!(got, shown(&dataset.name, &dataset_fixtures::shapes::state_of(&whole)), "case {case}, carried {carried_join}: {} at hour {hour} of session {}", dataset.name, stretch.run.0);
                    }
                    let last = dataset_fixtures::shapes::table_of(states.last().expect("a recorded hour"));
                    prior = Some(match prior {
                        Some(prior) => fold_shapes::carry::union(&prior, &last),
                        None => last,
                    });
                }
            }
        }
    }
    assert!(from_earlier > 0, "in no generated case did a union hold a row only an earlier session had, so reading across the join was compared on a session's own rows only");
}

#[test]
fn a_chain_form_whose_fold_refused_an_hour_reads_not_recorded_there_with_its_reason() {
    let forms = RecordedForms::new(Facts::default());
    let chains: Vec<&crate::Recorded> = forms.datasets.iter().filter(|dataset| dataset.decl.not_live.is_none() && dataset.decl.shape != crate::decl::Shape::Series && dataset.registration.chain()).collect();
    let keep = |decl: &crate::decl::Decl, reg: Registration| decl.not_live.is_none() && decl.shape != crate::decl::Shape::Series && reg.chain();
    let mut refused = 0usize;
    for (case, plan) in cases_n(8, plans()) {
        let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
        let recorded = record_each_packed(&facts, &plan, &covering(case), &[], None, vec![(None, RecordedForms::keeping(facts.clone(), keep))]).pop().expect("one recording");
        if recorded.stretches.is_empty() {
            continue;
        }
        let reader = opened(&recorded);
        let form_ids: Vec<FormId> = chains.iter().map(|dataset| crate::cache::stored(&reader, &dataset.name).current().expect("the form is declared")).collect();
        let wants: Vec<Want<'_>> = chains.iter().map(|dataset| Want { registration: dataset.registration, instance: &dataset.instance, series: false, joins: None }).collect();
        for stretch in &recorded.stretches {
            let line = reader.line(u64::from(stretch.run.0), &recording::Choices::default()).expect("the session's line");
            let folded: Vec<Vec<State>> = dataset_fixtures::shapes::folds(&recorded.campaign, &wants, &[(stretch.campaign, stretch.first, stretch.last)], stretch.first..=stretch.last)
                .into_iter()
                .map(|hours| match hours {
                    Hours::Chain(states) => states,
                    _ => panic!("a chain form folds as a chain"),
                })
                .collect();
            for hour in stretch.first..=stretch.last {
                let at = reader_at(&reader, &line, hour);
                let generation = recording::Generation::new(0);
                let mut batch = reader.batch(&generation);
                let slots: Vec<_> = form_ids.iter().map(|&form| batch.carried(&at, form)).collect();
                let mut answers = batch.run(None);
                let idx = (hour - stretch.first) as usize;
                for ((dataset, states), slot) in chains.iter().zip(&folded).zip(slots) {
                    let state = &states[idx];
                    let want = match &state.missing {
                        Some(why) if state.table.rows().is_empty() => {
                            refused += 1;
                            recording::Standing::NotRecorded(Arc::from(why))
                        }
                        _ => recording::Standing::Complete,
                    };
                    let got = answers.take(slot).unwrap_or_else(|why| panic!("{} at hour {} is answered: {why:?}", dataset.name, hour));
                    assert_eq!(got.standing, want, "case {case}: {} at hour {hour} of session {}", dataset.name, stretch.run.0);
                    if want != recording::Standing::Complete {
                        assert!(matches!(&got.body, recording::Carried::Table { keys, .. } if keys.is_empty()), "case {case}: {} holds no row at hour {hour}, where its fold refused", dataset.name);
                    }
                }
            }
        }
    }
    assert!(refused > 0, "no generated hour refused a chain fold, so a refused hour's standing was never read");
}

fn packed_row(key: &str, name_key: Option<&dataset::keyed::NameKey>, cells: &[Cell]) -> Vec<u8> {
    use widget_data::Codec as _;
    let mut w = widget_data::model::Writer::default();
    w.str(key);
    w.opt(&name_key, |w, name_key| {
        let bytes = name_key.bytes();
        w.usize(bytes.len());
        w.bytes.extend_from_slice(&bytes);
    });
    for cell in cells {
        cell.encode(&mut w);
    }
    w.bytes
}

#[test]
fn a_chain_form_written_one_packed_row_to_a_key_reads_back_each_row_with_its_rank_cells_and_name_key() {
    let name = "air.aces";
    let decl = crate::decl::decl_of(name).expect("a declared dataset");
    let registration = registration(name).expect("a registered dataset");
    let specs = registration.descriptor().columns;
    let columns: Vec<Column> = specs.iter().map(|spec| Column::new(spec.key, spec.key)).collect();
    let kept_at: Vec<usize> = (0..specs.len()).filter(|&at| kept(decl, &specs[at])).collect();
    assert!(kept_at.len() < specs.len(), "{name} drops a column, so a packed row holds fewer cells than the table");
    let name_key = dataset::keyed::NameKey::List(vec![dataset::keyed::NameKey::Code(3), dataset::keyed::NameKey::Id(41)]);
    let rows = [("ENG:7", 5_i64, Some(&name_key)), ("GER:2", 2, None)];
    let mut keys = Vec::new();
    let mut held = Vec::new();
    for (key, rank, name_key) in rows {
        let cells: Vec<Cell> = kept_at.iter().map(|&at| Cell::Int(rank * 100 + at as i64)).collect();
        keys.push(crate::chain::row_id(key));
        held.push(recording::Cell::Value(recording::Scalar::Int(rank)));
        held.push(recording::Cell::Value(recording::Scalar::Bytes(packed_row(key, name_key, &cells).into())));
    }
    let visit = |row: &mut dyn FnMut(recording::Key, &[recording::Cell<'_>]) -> Result<(), recording::Refusal>| keys.iter().zip(held.chunks_exact(2)).try_for_each(|(&key, cells)| row(key, cells));
    let mut got = crate::back::form_rows(name, decl, registration, crate::named::naming_of(name), false, 2, visit, &columns).unwrap_or_else(|why| panic!("the packed form reads: {why:?}"));
    got.sort_by_key(|row| row.0);
    let want: Vec<_> = rows
        .iter()
        .rev()
        .map(|&(key, rank, name_key)| {
            let cells: Vec<Cell> = (0..specs.len()).map(|at| if kept_at.contains(&at) { Cell::Int(rank * 100 + at as i64) } else { Cell::Empty }).collect();
            (rank as u64, Some(RowKey::from(key)), cells, name_key.cloned())
        })
        .collect();
    assert_eq!(got, want);
}

fn charted_over_time(registration: &Registration) -> bool {
    registration.chain() && registration.streams() == Some(dataset::Kind::Series) && matches!(crate::back::route(*registration), crate::back::Route::Rows)
}

#[test]
fn every_form_is_declared_once_and_every_live_one_is_registered() {
    let names: Vec<&str> = crate::decl::DECLS.iter().map(|decl| decl.name).collect();
    assert_eq!(names.len(), 71);
    let mut unique = names.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 71);
    for decl in crate::decl::DECLS {
        assert!(registration(decl.name).is_some(), "{} is not registered by any native crate", decl.name);
    }
    assert_eq!(fold_shapes_names().len(), 67);
    for (name, _, _) in dataset_fixtures::shapes::SHAPES {
        assert!(names.contains(name), "{name} has a proven form but no declaration");
    }
    let streams: BTreeSet<&str> = crate::decl::STREAMS.iter().map(|decl| decl.name).collect();
    assert_eq!((crate::decl::STREAMS.len(), streams.len()), (18, 18), "the 18 streams are declared once each");
    for decl in crate::decl::STREAMS {
        let registration = registration(decl.name).unwrap_or_else(|| panic!("{} is not registered by any native crate", decl.name));
        assert!(!names.contains(&decl.name), "{} is declared among the forms and the streams", decl.name);
        assert_eq!(registration.seed(), dataset::Seed::HourBefore, "{} is a stream the app reads at an hour", decl.name);
        assert!(matches!(crate::back::route(registration), crate::back::Route::Rows), "{} is still answered from rows until the reader reads its form", decl.name);
    }
    let charted: Vec<&str> = crate::registrations().filter(charted_over_time).map(Registration::name).collect();
    assert!(charted.contains(&"land.army"), "the army is a chain table charted over time: {charted:?}");
    let unwritten: Vec<&&str> = charted.iter().filter(|name| crate::decl::written_of(name).is_none()).collect();
    assert!(unwritten.is_empty(), "these chain tables are charted over time and the recorder writes no series of them: {unwritten:?}");
    for decl in crate::decl::CHAIN_SERIES {
        assert!(charted.contains(&decl.name), "{} writes only its series, but is not a chain table the dashboard reads at an hour and charts over time", decl.name);
        assert!(!names.contains(&decl.name) && !streams.contains(decl.name), "{} is declared twice", decl.name);
    }
}

fn fold_shapes_names() -> Vec<&'static str> {
    dataset_fixtures::shapes::SHAPES.iter().map(|(name, ..)| *name).collect()
}

type Records = BTreeMap<u128, Vec<u8>>;

fn records_of(fold: &Folding) -> Option<Records> {
    fold.records().map(|records| records.into_iter().collect())
}

fn follows(before: &Records, changes: &[(u128, Option<Vec<u8>>)], after: &Records) -> Result<(), String> {
    let mut applied = before.clone();
    for (key, bytes) in changes {
        match bytes {
            Some(bytes) if before.get(key) == Some(bytes) => return Err(format!("record {key:#x} is named as changed but holds the bytes it held")),
            Some(bytes) => _ = applied.insert(*key, bytes.clone()),
            None if !before.contains_key(key) => return Err(format!("record {key:#x} is named as removed but was not held")),
            None => _ = applied.remove(key),
        }
    }
    if applied == *after { Ok(()) } else { Err("the records the hour changed do not turn the export before it into the export after it".to_owned()) }
}

#[derive(Debug, Default, PartialEq)]
struct Took {
    bytes: Vec<u8>,
    series: Vec<u8>,
    shown: Option<State>,
    fault: Option<String>,
    closed: Vec<(i32, u64)>,
}

struct Lane {
    driver: Driver,
    fold: Folding,
    before: Option<Records>,
}

impl Lane {
    fn new(registration: Registration, facts: &Facts) -> Lane {
        Lane { driver: Driver::new(&[registration], facts), fold: Folding::Off, before: None }
    }

    fn watch(&mut self) {
        let _ = self.fold.changed();
        self.before = records_of(&self.fold);
    }

    fn begin(&mut self, registration: Registration, instance: &Instance, facts: &Facts) {
        self.driver.begin_run();
        self.fold = Folding::open(registration, instance, facts);
        self.watch();
    }

    fn resume(&mut self, registration: Registration, instance: &Instance, facts: &Facts) -> Result<bool, String> {
        let records = self.fold.records().ok_or_else(|| "the fold hands over no state".to_owned())?;
        let real = records.iter().any(|(key, _)| dataset::handover::low(*key) != 0);
        let mut fresh = Folding::open(registration, instance, facts);
        fresh.import(&records)?;
        if records_of(&fresh) != Some(records.into_iter().collect()) {
            return Err("an imported fold hands over other records than it was given".to_owned());
        }
        let mut saved = widget_data::model::Writer::default();
        self.driver.save(&mut saved);
        let mut driver = Driver::new(&[registration], facts);
        driver.resume(&mut widget_data::model::Reader::new(&saved.bytes)).map_err(|why| format!("the driver's saved inputs do not read: {why}"))?;
        self.driver = driver;
        self.fold = fresh;
        self.watch();
        Ok(real)
    }

    fn hour(&mut self, hour: Hour, first: bool, store: &replay_columnar::store::Store) -> Result<Took, String> {
        self.driver.hour(hour, first, store, &mut [&mut self.fold]).map_err(|why| why.to_string())?;
        let mut took = Took::default();
        match &mut self.fold {
            Folding::Chain(fold) => {
                fold.take(&mut took.bytes);
                if first || hour.rem_euclid(24) == 23 {
                    fold.take_day(&mut Vec::new());
                }
                if let Some(series) = fold.series() {
                    series.take(&mut took.series);
                    if first {
                        took.series.clear();
                        series.seed(&mut took.series);
                    }
                }
                took.shown = Some(fold.shown().clone());
                took.fault = fold.fault().map(str::to_owned);
            }
            Folding::Stream(stream) => {
                stream.take(&mut took.bytes);
                if first {
                    took.bytes.clear();
                    stream.seed(&mut took.bytes);
                }
                stream.closed(&mut |born: i32, id: u64| took.closed.push((born, id)));
            }
            Folding::Off | Folding::Frozen { .. } => {}
        }
        let changes = self.fold.changed();
        let after = records_of(&self.fold).ok_or_else(|| "the fold hands over no state".to_owned())?;
        if !first {
            let changes = changes.ok_or_else(|| "the fold cannot say what the hour changed".to_owned())?;
            let before = self.before.take().ok_or_else(|| "the fold handed over no state before the hour".to_owned())?;
            follows(&before, &changes, &after)?;
        }
        self.before = Some(after);
        Ok(took)
    }
}

fn differs(want: &Took, got: &Took) -> &'static str {
    if want.bytes != got.bytes {
        "the hour's bytes"
    } else if want.series != got.series {
        "the series' bytes"
    } else if want.shown != got.shown {
        "the shown table"
    } else if want.fault != got.fault {
        "the fault"
    } else {
        "the closed occurrences"
    }
}

struct Proof {
    name: &'static str,
    registration: Registration,
    instance: Instance,
    unbroken: Lane,
    resumed: Lane,
    kept: Option<bool>,
    reached: bool,
    real: bool,
    continuing: bool,
    born_after: bool,
    failure: Option<String>,
}

const LIGHT_ONLY: [&str; 2] = ["diplomacy.peace-log", "land.division-log"];

fn handed_over(plan: &Plan, covering: &Covering, stop: usize) -> Vec<Proof> {
    let facts = Facts::default();
    let mut proofs = Vec::new();
    for decl in crate::decl::written().filter(|decl| decl.not_live.is_none() && decl.shape != crate::decl::Shape::Series) {
        let registration = registration(decl.name).unwrap_or_else(|| panic!("{} is not registered", decl.name));
        for instance in crate::instances(registration.descriptor()) {
            proofs.push(Proof { name: decl.name, registration, instance, unbroken: Lane::new(registration, &facts), resumed: Lane::new(registration, &facts), kept: None, reached: false, real: false, continuing: false, born_after: false, failure: None });
        }
    }
    let mut open: Option<(Hour, u32)> = None;
    let mut hours = 0usize;
    plan.write_seen_covering(covering, &mut |store, run, hour, recorded| {
        if !recorded {
            open = None;
            return;
        }
        let first = !matches!(open, Some((last, at)) if at == run && last + 1 == hour);
        open = Some((hour, run));
        hours += 1;
        for proof in &mut proofs {
            if proof.kept == Some(false) || proof.failure.is_some() {
                continue;
            }
            let mut step = || -> Result<(), String> {
                if first {
                    proof.continuing = false;
                    proof.unbroken.begin(proof.registration, &proof.instance, &facts);
                    proof.resumed.begin(proof.registration, &proof.instance, &facts);
                    let kept = *proof.kept.get_or_insert(proof.unbroken.before.is_some());
                    if !kept {
                        return Ok(());
                    }
                }
                let want = proof.unbroken.hour(hour, first, store).map_err(|why| format!("unbroken: {why}"))?;
                let got = proof.resumed.hour(hour, first, store).map_err(|why| format!("handed over: {why}"))?;
                if got != want {
                    return Err(format!("{} differs from the unbroken fold's", differs(&want, &got)));
                }
                proof.born_after |= proof.continuing && !got.closed.is_empty();
                if hours == stop {
                    proof.real = proof.resumed.resume(proof.registration, &proof.instance, &facts)?;
                    proof.reached = true;
                    proof.continuing = true;
                }
                Ok(())
            };
            if let Err(why) = step() {
                proof.failure = Some(format!("{} at hour {hour}, handed over after {stop} recorded hours: {why}", proof.instance));
            }
        }
    });
    proofs
}

#[derive(Default)]
struct Proven {
    ran: usize,
    reached: usize,
    real: usize,
    born_after: usize,
    failure: Option<String>,
}

#[test]
fn a_fold_handed_over_at_any_hour_continues_as_if_unbroken_and_names_what_each_hour_changed() {
    let mut proven: BTreeMap<&'static str, Proven> = BTreeMap::new();
    let mut silent: BTreeSet<&'static str> = BTreeSet::new();
    for (case, (plan, at)) in cases((plans(), 0.0f64..1.0)) {
        let recorded = plan.runs.iter().flat_map(|run| &run.hours).filter(|hour| hour.recorded).count();
        if recorded == 0 {
            continue;
        }
        let share = if case % 2 == 0 { (EARLY as usize - 1).min(recorded) as f64 } else { recorded as f64 };
        let stop = 1 + ((at * share) as usize).min(recorded - 1);
        for proof in handed_over(&plan, &covering(case), stop) {
            match proof.kept {
                Some(true) => {}
                Some(false) => {
                    silent.insert(proof.name);
                    continue;
                }
                None => continue,
            }
            let held = proven.entry(proof.name).or_default();
            held.ran += 1;
            match proof.failure {
                Some(why) => {
                    if held.failure.is_none() {
                        held.failure = Some(format!("case {case}, {why}"));
                    }
                }
                None => {
                    held.reached += usize::from(proof.reached);
                    held.real += usize::from(proof.real);
                    held.born_after += usize::from(proof.born_after);
                }
            }
        }
    }
    let stream = |name: &str| crate::decl::STREAMS.iter().any(|decl| decl.name == name);
    let mut reports = Vec::new();
    let mut failed = 0usize;
    for (streams, title, of) in [(false, "PROOF", "50 folds"), (true, "STREAM PROOF", "19 streams")] {
        let mut lines = Vec::new();
        let mut fails = 0usize;
        let mut held_by = 0usize;
        for (name, held) in proven.iter().filter(|(name, _)| stream(name) == streams) {
            held_by += 1;
            let line = match &held.failure {
                Some(why) => format!("FAIL {name}: {why}"),
                None if held.reached < held.ran => format!("FAIL {name}: never reached its stop in {} of {} cases", held.ran - held.reached, held.ran),
                None if LIGHT_ONLY.contains(name) && held.born_after == 0 => format!("FAIL {name}: its state is its light alone, and in none of {} cases was an occurrence born after the take-up", held.ran),
                None if LIGHT_ONLY.contains(name) => format!("PASS {name}: its state is its light alone; occurrences born after the take-up in {} of {} cases", held.born_after, held.ran),
                None if held.real == 0 => format!("FAIL {name}: handed over nothing but header records at every stop of {} cases", held.ran),
                None => format!("PASS {name}: real state handed over in {} of {} cases", held.real, held.ran),
            };
            fails += usize::from(line.starts_with("FAIL"));
            lines.push(line);
        }
        lines.extend(silent.iter().filter(|name| stream(name) == streams && !proven.contains_key(*name)).map(|name| format!("NOT HANDED OVER {name}: its fold keeps no state it can hand over")));
        failed += fails;
        reports.push(format!("{title}: {} of {of} hand over real state ({held_by} hand over state at all, {fails} fail)\n{}", held_by - fails, lines.join("\n")));
    }
    let report = reports.join("\n");
    println!("{report}");
    assert!(failed == 0, "{report}");
}

#[test]
fn every_live_fold_hands_over_its_state() {
    let facts = Facts::default();
    let mut silent = BTreeSet::new();
    for decl in crate::decl::written().filter(|decl| decl.not_live.is_none() && decl.shape != crate::decl::Shape::Series) {
        let registration = registration(decl.name).expect("a registered dataset");
        for instance in crate::instances(registration.descriptor()) {
            if Folding::open(registration, &instance, &facts).records().is_none() {
                silent.insert(decl.name);
            }
        }
    }
    assert!(silent.is_empty(), "{} live folds keep no state they can hand over: {silent:?}", silent.len());
}

#[test]
fn a_form_written_before_its_resolved_columns_existed_reads_with_them_after_its_stored_columns() {
    let categories = ["factory", "category", "category-art", "category-key"];
    for name in ["production.produced-models", "production.produced-types", "production.spending", "production.losses", "production.repairs"] {
        let registration = crate::registration(name).unwrap_or_else(|| panic!("{name} is registered"));
        let decl = crate::decl::decl_of(name).unwrap_or_else(|| panic!("{name} is a form"));
        let older: Vec<Column> = registration.descriptor().columns.iter().filter(|spec| !categories.contains(&spec.key)).map(|spec| Column::new(spec.key, spec.label)).collect();
        let read = crate::back::with_resolved_columns(older.clone(), decl, registration, crate::named::naming_of(name));
        let keys: Vec<&str> = read.iter().map(|column| &*column.key).collect();
        assert_eq!(keys[..older.len()], older.iter().map(|column| &*column.key).collect::<Vec<_>>()[..], "{name}: the stored columns keep their places, so stored cells land where they were written");
        assert_eq!(keys[older.len()..], categories, "{name}: the reader adds the columns it resolves that an older form lacks");
        let current: Vec<Column> = registration.descriptor().columns.iter().map(|spec| Column::new(spec.key, spec.label)).collect();
        assert_eq!(crate::back::with_resolved_columns(current.clone(), decl, registration, crate::named::naming_of(name)).len(), current.len(), "{name}: a form written with them gains none twice");
    }
    let name = "production.spending";
    let (registration, decl) = (crate::registration(name).unwrap(), crate::decl::decl_of(name).unwrap());
    let moves = ["reworks"];
    let older: Vec<Column> = registration.descriptor().columns.iter().filter(|spec| !categories.contains(&spec.key) && !moves.contains(&spec.key)).map(|spec| Column::new(spec.key, spec.label)).collect();
    let read = crate::back::with_resolved_columns(older.clone(), decl, registration, crate::named::naming_of(name));
    let added: Vec<&str> = read[older.len()..].iter().map(|column| &*column.key).collect();
    assert_eq!(added, categories.into_iter().chain(moves).collect::<Vec<_>>(), "a spending form written before types said whether they refit or convert reads with it, from the recorded content");
}

fn compare_form_tables(orig: &RecordingFile, rebuilt: &RecordingFile) {
    let orig_forms: HashMap<u16, &str> = orig.root().forms.iter().enumerate().map(|(i, f)| (i as u16, f.name.as_str())).collect();
    let rebuilt_forms: HashMap<u16, &str> = rebuilt.root().forms.iter().enumerate().map(|(i, f)| (i as u16, f.name.as_str())).collect();
    assert_eq!(orig.runs().len(), rebuilt.runs().len(), "same run count");
    for run_ref in orig.runs() {
        let od = orig.run_dir(run_ref.run).expect("orig run_dir");
        let rd = rebuilt.run_dir(run_ref.run).expect("rebuilt run_dir");
        let olex = orig.lexicon(&od).expect("orig lexicon");
        let rlex = rebuilt.lexicon(&rd).expect("rebuilt lexicon");
        let resolve_standing = |st: Option<Standing>, lex: &Lexicon| match st {
            None => "none".to_owned(),
            Some(Standing::Complete) => "complete".to_owned(),
            Some(Standing::Truncated { missing }) => format!("truncated:{missing}"),
            Some(Standing::NotRecorded(s)) => format!("nr:{}", lex.get(s).unwrap_or("")),
            Some(Standing::Unavailable(s)) => format!("unavail:{}", lex.get(s).unwrap_or("")),
            Some(Standing::Withheld(s)) => format!("withheld:{}", lex.get(s).unwrap_or("")),
        };
        let resolve_cell = |cell: &OwnedCell, lex: &Lexicon| match cell {
            OwnedCell::Number(n) => format!("n:{n}"),
            OwnedCell::Bytes(b) => format!("b:{b:?}"),
            OwnedCell::Missing(s) => format!("m:{}", lex.get(*s).unwrap_or("")),
            OwnedCell::Unrecorded => "u".to_owned(),
            OwnedCell::Absent => "a".to_owned(),
        };
        let mut orig_by_name: BTreeMap<(bool, String), usize> = BTreeMap::new();
        for (idx, t) in od.tables.iter().enumerate() {
            match t.spec.table {
                TableId::Form(id) => {
                    if let Some(&name) = orig_forms.get(&id.0) {
                        orig_by_name.insert((false, name.to_owned()), idx);
                    }
                }
                TableId::Carry(id) => {
                    if let Some(&name) = orig_forms.get(&id.0) {
                        orig_by_name.insert((true, name.to_owned()), idx);
                    }
                }
                TableId::Recorded(_) => {}
            }
        }
        let mut rebuilt_by_name: BTreeMap<(bool, String), usize> = BTreeMap::new();
        for (idx, t) in rd.tables.iter().enumerate() {
            match t.spec.table {
                TableId::Form(id) => {
                    if let Some(&name) = rebuilt_forms.get(&id.0) {
                        rebuilt_by_name.insert((false, name.to_owned()), idx);
                    }
                }
                TableId::Carry(id) => {
                    if let Some(&name) = rebuilt_forms.get(&id.0) {
                        rebuilt_by_name.insert((true, name.to_owned()), idx);
                    }
                }
                TableId::Recorded(_) => {}
            }
        }
        let orig_keys: Vec<_> = orig_by_name.keys().cloned().collect();
        let rebuilt_keys: Vec<_> = rebuilt_by_name.keys().cloned().collect();
        assert_eq!(orig_keys, rebuilt_keys, "run {}: identical set of form and carry tables", run_ref.run.0);

        for (key, oidx) in orig_by_name {
            let ridx = rebuilt_by_name[&key];
            let ot = &od.tables[oidx];
            let rt = &rd.tables[ridx];
            assert_eq!(ot.spec.shape, rt.spec.shape, "run {} {:?}: shape", run_ref.run.0, key);
            assert_eq!(ot.spec.columns.len(), rt.spec.columns.len(), "run {} {:?}: col count", run_ref.run.0, key);
            for hour in od.start.first..=od.through {
                assert_eq!(
                    resolve_standing(ot.standings.at(hour), &olex),
                    resolve_standing(rt.standings.at(hour), &rlex),
                    "run {} {:?} hour {hour}: standing",
                    run_ref.run.0,
                    key
                );
                if ot.spec.shape == recording_format::Shape::Log {
                    let orows = log_at(orig, &od, oidx, hour).expect("orig log");
                    let rrows = log_at(rebuilt, &rd, ridx, hour).expect("rebuilt log");
                    let norm = |rows: &[recording_format::scan::LoggedRow], lex: &Lexicon| -> Vec<(Hour, Key, Vec<String>)> {
                        rows.iter().map(|r| (r.born, r.key, r.cells.iter().map(|c| resolve_cell(c, lex)).collect())).collect()
                    };
                    assert_eq!(norm(&orows, &olex), norm(&rrows, &rlex), "run {} {:?} hour {hour}: log rows", run_ref.run.0, key);
                } else {
                    let okeys = orig.keys(ot).expect("orig keys").keys().to_vec();
                    let rkeys = rebuilt.keys(rt).expect("rebuilt keys").keys().to_vec();
                    assert_eq!(okeys, rkeys, "run {} {:?}: keys", run_ref.run.0, key);
                    for col in 0..ot.spec.columns.len() {
                        let ocells: Vec<String> = column_at(orig, &od, oidx, col, hour).expect("orig col").unwrap_or_default().iter().map(|c| resolve_cell(c, &olex)).collect();
                        let rcells: Vec<String> = column_at(rebuilt, &rd, ridx, col, hour).expect("rebuilt col").unwrap_or_default().iter().map(|c| resolve_cell(c, &rlex)).collect();
                        assert_eq!(ocells, rcells, "run {} {:?} hour {hour} col {col}: cells", run_ref.run.0, key);
                    }
                }
            }
        }
    }
}

#[test]
fn stale_forms_detects_current_forced_outdated_and_orphaned_forms() {
    let plan = Plan { start: 0, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(6) }] };
    let recorded = record(&plan, &covering(42), None, Some(true));
    let file = RecordingFile::open(Arc::new(recorded.bytes)).expect("recording opens");
    let stale = crate::cache::stale_forms(&file);
    assert!(stale.is_empty(), "freshly recorded file has no stale forms: {stale:?}");

    let forced: BTreeSet<String> = ["production.lines".to_owned()].into_iter().collect();
    let stale_one = crate::cache::stale_forms_with(&file, &forced);
    assert_eq!(stale_one.groups, forced);
    assert!(stale_one.orphans.is_empty());
    assert!(!stale_one.fresh_forms.contains("production.lines"));
    assert!(stale_one.fresh_forms.contains(engagement_fold::form::NAME));
}

#[test]
fn parallel_chunked_rebuild_matches_sequential_recorded_forms_across_loads_and_gaps() {
    let mut second = recorded_hours(12);
    second[5] = HourPlan::gap();
    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(10) },
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: second },
        RunPlan { after: 2, tags: [1, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
    ];
    let plan = Plan { start: 10, begin: Begin::Held, content: None, runs };
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let recorded = record_with(&facts, &plan, &covering(777), None, Some(true));
    let orig_bytes = recorded.bytes;
    let orig = RecordingFile::open(Arc::new(orig_bytes.clone())).expect("orig opens");

    let all_groups: BTreeSet<String> = crate::cache::expected_groups().into_iter().map(|g| g.name).collect();
    let opts = crate::rebuild::RebuildOptions { chunk_hours: 3, force_stale: all_groups.clone(), ..crate::rebuild::RebuildOptions::default() };
    let (rebuilt_bytes, report) = crate::rebuild::rebuild_to_memory(&orig, &facts, &opts).expect("parallel rebuild succeeds");
    assert_eq!(report.rebuilt_groups, all_groups.len());
    assert_eq!(report.fresh_groups, 0);
    let rebuilt = RecordingFile::open(Arc::new(rebuilt_bytes)).expect("rebuilt opens");
    assert!(crate::cache::stale_forms(&rebuilt).is_empty(), "rebuilt file has 0 stale forms");
    compare_form_tables(&orig, &rebuilt);

    let mut raw_writer = FileWriter::create(Vec::new()).expect("raw writer");
    raw_writer.copy_facts(&orig).expect("copy facts");
    for run_ref in orig.runs() {
        let dir = orig.run_dir(run_ref.run).expect("orig run_dir");
        raw_writer.append_rebuilt_run(&orig, &dir, |decl| !decl.derived, Vec::new(), None).expect("copy raw run");
    }
    raw_writer.finish_rebuilt().expect("finish raw");
    let raw_bytes = raw_writer.into_sink();
    let raw_file = RecordingFile::open(Arc::new(raw_bytes.clone())).expect("raw-only opens");

    let test_cache_root = std::env::temp_dir().join(format!("bp-form-cache-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&test_cache_root);
    let rec_dir = crate::local_cache::recording_dir_in(&test_cache_root, &raw_file);

    let priority: BTreeSet<String> = all_groups.iter().take(2).cloned().collect();
    let ready_shards = Arc::new(std::sync::Mutex::new(Vec::<std::path::PathBuf>::new()));
    let ready_shards_cb = Arc::clone(&ready_shards);
    let cache_opts = crate::rebuild::CacheBuildOptions {
        wanted_groups: all_groups.clone(),
        priority_groups: priority,
        on_shard_ready: Some(Arc::new(move |path, _groups| {
            ready_shards_cb.lock().unwrap().push(path);
        })),
        cache_root: Some(test_cache_root.clone()),
        ..Default::default()
    };
    let cache_report = crate::rebuild::build_groups_to_cache(&raw_file, &facts, &cache_opts).expect("cache build succeeds");
    assert_eq!(cache_report.built_groups, all_groups.len());
    assert!(!cache_report.shard_paths.is_empty());
    let ready_paths = ready_shards.lock().unwrap().clone();
    assert_eq!(ready_paths.len(), cache_report.shard_paths.len());

    let mut overlays = Vec::new();
    for path in &cache_report.shard_paths {
        let ov = crate::local_cache::open_valid_overlay(&raw_file, path).expect("valid overlay shard");
        assert!(crate::local_cache::open_valid_overlay(&orig, path).is_none(), "shard bound to raw_file must reject a different primary fingerprint");
        overlays.push(ov);
    }
    let primary_src = recording::Reader::open_source(Arc::new(raw_bytes)).expect("primary source");
    let overlay_reader = recording::Reader::open_with_overlays(primary_src, overlays, recording::Limits::ASSIGNED, recording::Threads::Global);
    assert!(crate::local_cache::missing_groups(&overlay_reader).is_empty(), "all groups present via overlays");

    let orig_reader = recording::Reader::open(Arc::new(orig_bytes), recording::Limits::ASSIGNED).expect("orig reader");
    let gen_orig = recording::Generation::new(0);
    let gen_ov = recording::Generation::new(0);
    for run_ref in orig.runs() {
        let od = orig.run_dir(run_ref.run).expect("orig run_dir");
        let alone = recording::Choices { parents: BTreeMap::from([(run_ref.run, None)]) };
        let orig_line = orig_reader.line(u64::from(run_ref.run.0), &alone).expect("orig line");
        let ov_line = overlay_reader.line(u64::from(run_ref.run.0), &alone).expect("ov line");
        for (idx, decl) in orig.root().forms.iter().enumerate() {
            if !decl.derived {
                continue;
            }
            let Some(orig_table_dir) = od.tables.iter().find(|t| t.spec.table == TableId::Form(FormId(idx as u16))) else {
                continue;
            };
            let orig_fid = orig_reader.form(&decl.name, decl.version).current().expect("orig form current");
            let ov_fid = overlay_reader.form(&decl.name, decl.version).current().expect("ov form current");
            if orig_table_dir.spec.shape != recording_format::Shape::State {
                continue;
            }
            for hour in [od.start.first, (od.start.first + od.through) / 2, od.through] {
                let o_at = recording::At { revision: orig_reader.revision(), line: orig_line.id, hour };
                let v_at = recording::At { revision: overlay_reader.revision(), line: ov_line.id, hour };
                for col_spec in &orig_table_dir.spec.columns {
                    let mut ob = orig_reader.batch(&gen_orig);
                    let mut vb = overlay_reader.batch(&gen_ov);
                    let os = ob.column(&o_at, recording::ColumnId { table: TableId::Form(orig_fid), field: col_spec.field }, recording::Keys::All);
                    let vs = vb.column(&v_at, recording::ColumnId { table: TableId::Form(ov_fid), field: col_spec.field }, recording::Keys::All);
                    let o_col = ob.run(None).take(os).expect("orig col");
                    let v_col = vb.run(None).take(vs).expect("ov col");
                    assert_eq!(o_col.standing, v_col.standing, "run {} {} hour {hour}: standing", run_ref.run.0, decl.name);
                    assert_eq!(o_col.values.ordinals(), v_col.values.ordinals(), "run {} {} hour {hour}: keys", run_ref.run.0, decl.name);
                    for ord in 0..o_col.values.ordinals() {
                        let key = o_col.values.key(ord as u32).expect("orig key");
                        assert_eq!(Some(key), v_col.values.key(ord as u32), "run {} {} hour {hour} ord {ord}: key", run_ref.run.0, decl.name);
                        match (o_col.values.get(key), v_col.values.get(key)) {
                            (recording::Cell::Missing(a), recording::Cell::Missing(b)) => {
                                let at = if a == recording::NONE_REASON { None } else { orig_reader.text(run_ref.run, a) };
                                let bt = if b == recording::NONE_REASON { None } else { overlay_reader.text(run_ref.run, b) };
                                assert_eq!(at, bt, "run {} {} hour {hour} key {key}: missing text", run_ref.run.0, decl.name);
                            }
                            (a, b) => assert_eq!(a, b, "run {} {} field {:?} hour {hour} key {key}: cell", run_ref.run.0, decl.name, col_spec.field),
                        }
                    }
                }
            }
        }
    }

    let lru_root = std::env::temp_dir().join(format!("bp-form-cache-lru-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&lru_root);
    let keep_fp = "11111111111111111111111111111111";
    let old_fp = "00000000000000000000000000000000";
    let active_fp = "22222222222222222222222222222222";
    let keep_dir = lru_root.join(keep_fp);
    let old_dir = lru_root.join(old_fp);
    let active_dir = lru_root.join(active_fp);
    let unrelated_dir = lru_root.join("unrelated-user-dir");
    let _keep_guard = crate::local_cache::mark_and_lock_dir(&keep_dir).unwrap();
    let old_guard = crate::local_cache::mark_and_lock_dir(&old_dir).unwrap();
    drop(old_guard);
    let _active_guard = crate::local_cache::mark_and_lock_dir(&active_dir).unwrap();
    std::fs::create_dir_all(&unrelated_dir).unwrap();
    std::fs::write(keep_dir.join("a.form"), vec![0u8; 2048]).unwrap();
    std::fs::write(old_dir.join("stale.form"), vec![0u8; 4096]).unwrap();
    std::fs::write(active_dir.join("busy.form"), vec![0u8; 4096]).unwrap();
    std::fs::write(unrelated_dir.join("keep.txt"), vec![0u8; 4096]).unwrap();
    crate::local_cache::evict_lru(&lru_root, keep_fp, 1);
    assert!(!old_dir.exists(), "LRU eviction removes unlocked cache-owned fingerprint directory");
    assert!(keep_dir.exists(), "LRU eviction keeps active keep_fingerprint directory");
    assert!(active_dir.exists(), "LRU eviction skips cache directory locked by an active build");
    assert!(unrelated_dir.exists(), "LRU eviction never deletes unrelated directories");
    drop(_keep_guard);
    drop(_active_guard);

    let corrupt_dest = rec_dir.join("corrupt-target.form");
    std::fs::write(&corrupt_dest, b"damaged").unwrap();
    let good_src = cache_report.shard_paths[0].clone();
    let staged = rec_dir.join("staged-replacement.tmp");
    std::fs::copy(&good_src, &staged).unwrap();
    let first_group: Vec<String> = crate::local_cache::open_valid_overlay(&raw_file, &good_src)
        .unwrap()
        .recording_file()
        .root()
        .forms
        .iter()
        .filter(|d| d.derived)
        .filter_map(|d| crate::cache::expected_groups().into_iter().find(|g| g.owns(&d.name)).map(|g| g.name))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    crate::local_cache::publish_shard(&staged, &corrupt_dest, &raw_file, &first_group).expect("publish replaces corrupt destination");
    assert!(crate::local_cache::open_valid_overlay_for_groups(&raw_file, &corrupt_dest, &first_group).is_some());

    let _ = std::fs::remove_dir_all(&lru_root);
    let _ = std::fs::remove_dir_all(&test_cache_root);
}

#[test]
fn a_form_added_on_resume_stays_stale_until_every_run_holds_it() {
    let run = RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(3) };
    let plan = Plan { start: 0, begin: Begin::Held, content: None, runs: vec![run.clone(), run.clone(), run] };
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let earlier = RecordedForms::keeping(facts.clone(), |decl, _| decl.name != "production.lines");
    let mut writing = Writing::with_writer(&facts, &raw, None, (Some(true), earlier), packed_writer());
    let mut current = Writing::with_writer(&facts, &raw, None, (Some(true), RecordedForms::new(facts.clone())), packed_writer());
    plan.write_seen_covering(&covering(1234), &mut |store, run, hour, recorded| {
        if writing.hours == 3 {
            let (id, last, _) = writing.open.take().unwrap();
            finish(&mut writing.writer, &mut writing.forms, id, last).unwrap();
            writing = writing.fork_resumed(store).unwrap();
        }
        writing.hour(store, run, hour, recorded).unwrap();
        current.hour(store, run, hour, recorded).unwrap();
    });
    let file = RecordingFile::open(Arc::new(writing.into_bytes())).unwrap();
    let first = file.run_dir(RunId(0)).unwrap();
    let second = file.run_dir(RunId(1)).unwrap();
    let amended = format!("{SERVICE_RECORD}{}", recording::AMENDED);
    assert!(table_of(&file, &first, &amended).is_none());
    assert!(table_of(&file, &second, &amended).is_some());
    let stale = crate::cache::stale_forms(&file);
    assert_eq!(stale.groups, BTreeSet::from(["production.lines".to_owned()]));
    let (bytes, report) = crate::rebuild::rebuild_to_memory(&file, &facts, &Default::default()).unwrap();
    assert_eq!(report.rebuilt_groups, 1);
    let rebuilt = RecordingFile::open(Arc::new(bytes)).unwrap();
    assert!(crate::cache::stale_forms(&rebuilt).is_empty());
    let current = RecordingFile::open(Arc::new(current.into_bytes())).unwrap();
    for run in current.runs() {
        let readings = |file: &RecordingFile| {
            let dir = file.run_dir(run.run).unwrap();
            let lexicon = file.lexicon(&dir).unwrap();
            let losses = table_of(file, &dir, "land.losses-months").unwrap();
            (run.first..=run.through)
                .map(|hour| {
                    let added = chain_at(file, &dir, &lexicon, "production.lines", false, hour);
                    let retained = series_at(file, &dir, &lexicon, losses, hour);
                    (added, retained)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(readings(&rebuilt), readings(&current), "rebuilt and retained readings in run {:?}", run.run);
    }
}

#[test]
fn partial_rebuild_rebuilds_only_stale_forms_and_preserves_fresh_forms() {
    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
    ];
    let plan = Plan { start: 0, begin: Begin::Held, content: None, runs };
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let recorded = record_with(&facts, &plan, &covering(1234), None, Some(true));
    let orig = RecordingFile::open(Arc::new(recorded.bytes)).expect("orig opens");

    let three: BTreeSet<String> = [
        "production.lines".to_owned(),
        "land.losses-month-totals?stack=source".to_owned(),
        engagement_fold::form::NAME.to_owned(),
    ]
    .into_iter()
    .collect();
    let opts = crate::rebuild::RebuildOptions { chunk_hours: 4, force_stale: three, ..crate::rebuild::RebuildOptions::default() };
    let (rebuilt_bytes, report) = crate::rebuild::rebuild_to_memory(&orig, &facts, &opts).expect("partial rebuild succeeds");
    assert_eq!(report.rebuilt_groups, 3);
    assert_eq!(report.fresh_groups, crate::cache::expected_groups().len() - 3);
    let rebuilt = RecordingFile::open(Arc::new(rebuilt_bytes)).expect("rebuilt opens");
    assert!(crate::cache::stale_forms(&rebuilt).is_empty(), "partially rebuilt file has 0 stale forms");
    compare_form_tables(&orig, &rebuilt);
}

#[test]
fn rebuild_reports_progress_through_channel_and_formats_title_case_quantity() {
    use std::sync::mpsc;
    use std::time::Duration;

    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
    ];
    let plan = Plan { start: 0, begin: Begin::Held, content: None, runs };
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let recorded = record_with(&facts, &plan, &covering(4242), None, Some(true));
    let orig = RecordingFile::open(Arc::new(recorded.bytes)).expect("orig opens");

    let two: BTreeSet<String> = ["production.lines".to_owned(), engagement_fold::form::NAME.to_owned()].into_iter().collect();
    let (tx, rx) = mpsc::channel();
    let opts = crate::rebuild::RebuildOptions {
        chunk_hours: 4,
        force_stale: two,
        progress: Some(Arc::new(move |update| {
            let _ = tx.send(update);
        })),
        ..crate::rebuild::RebuildOptions::default()
    };
    let (_, report) = crate::rebuild::rebuild_to_memory(&orig, &facts, &opts).expect("rebuild succeeds");
    assert_eq!(report.rebuilt_groups, 2);

    drop(opts);
    let updates: Vec<_> = rx.try_iter().collect();
    assert!(updates.len() >= 2, "expected multiple progress updates, got {}", updates.len());
    assert_eq!(updates[0].hours_done, 0);
    assert_eq!(updates[0].hours_total, 16);
    assert_eq!(updates[0].forms_total, 2);
    assert!(!updates[0].stale_names.is_empty());
    let hover = updates[0].hover_stale_names().expect("stale names on hover");
    assert!(hover.contains("production.lines"), "hover names stale form: {hover}");
    for pair in updates.windows(2) {
        assert!(pair[1].hours_done >= pair[0].hours_done, "hours_done monotonic: {pair:?}");
    }
    let last = updates.last().expect("final progress update");
    assert_eq!(last.hours_done, 16);
    assert_eq!(last.forms_done, 2);
    assert!(!last.quantity().ends_with('.'), "quantity has no trailing sentence punctuation: {}", last.quantity());

    let mid = crate::rebuild::RebuildProgress {
        forms_done: 1,
        forms_total: 4,
        hours_done: 12_345,
        hours_total: 65_107,
        elapsed: Duration::from_secs(10),
        stale_names: vec!["production.lines".to_owned()],
    };
    let qty = mid.quantity();
    assert!(qty.starts_with("12,345 Of 65,107 Hours · about "), "unexpected quantity format: {qty}");
    assert!(!qty.ends_with('.'), "quantity is not a sentence: {qty}");
}

#[test]
fn rebuild_to_path_cancel_aborts_cleans_destination_and_keeps_source_intact() {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);
    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
    ];
    let plan = Plan { start: 0, begin: Begin::Held, content: None, runs };
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let recorded = record_with(&facts, &plan, &covering(9090), None, Some(true));

    let tag = format!("battleplan-rebuild-cancel-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed));
    let dir = std::env::temp_dir().join(tag);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src_path = dir.join("source.battleplan");
    let dst_path = dir.join("rebuilt.tmp");
    std::fs::write(&src_path, &recorded.bytes).expect("write source");
    let before = std::fs::read(&src_path).expect("read source");

    let orig = RecordingFile::open(Arc::new(recorded.bytes)).expect("orig opens");
    let cancel = Arc::new(AtomicBool::new(false));
    let trigger = Arc::clone(&cancel);
    let all_groups: BTreeSet<String> = crate::cache::expected_groups().into_iter().map(|g| g.name).collect();
    let opts = crate::rebuild::RebuildOptions {
        chunk_hours: 2,
        force_stale: all_groups,
        cancel: Some(cancel),
        progress: Some(Arc::new(move |_| {
            trigger.store(true, Ordering::Release);
        })),
        ..crate::rebuild::RebuildOptions::default()
    };
    let occupied = dir.join("existing.tmp");
    std::fs::write(&occupied, b"existing output").unwrap();
    let err = crate::rebuild::rebuild_to_path(&orig, &occupied, &facts, &opts).expect_err("existing output must be preserved");
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&occupied).unwrap(), b"existing output");

    let err = crate::rebuild::rebuild_to_path(&orig, &dst_path, &facts, &opts).expect_err("cancelled rebuild fails");
    assert!(crate::rebuild::is_cancelled(&err), "expected cancellation error, got: {err}");
    assert!(!dst_path.exists(), "cancelled rebuild must remove partial destination file");
    assert_eq!(std::fs::read(&src_path).expect("read source after"), before, "source file must remain untouched");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn countries_same_identities_ignores_non_identity_columns_and_detects_identity_changes() {
    use widget_data::model::Paint;
    use widget_data::{Text, TextValue};
    let make = |name: &str, paint: Paint, extra: i64| {
        let mut table = Table::new(vec![
            Column::new("name", "Name"),
            Column::new("paint", "Paint"),
            Column::new("tag", "Tag"),
            Column::new("score", "Score"),
        ]);
        table
            .push(
                RowKey::from("GER#1"),
                vec![
                    Cell::Text(TextValue::Known(Text::new(name).unwrap())),
                    Cell::Paint(paint),
                    Cell::Text(TextValue::Known(Text::new("GER").unwrap())),
                    Cell::Int(extra),
                ],
            )
            .unwrap();
        State::new(table)
    };
    let a = make("German Reich", Paint::Series(1), 10);
    let b = make("German Reich", Paint::Series(1), 99);
    let c = make("Weimar Republic", Paint::Series(1), 10);
    let d = make("German Reich", Paint::Series(2), 10);
    assert!(crate::back::countries_same_identities(&a, &b));
    assert!(!crate::back::countries_same_identities(&a, &c));
    assert!(!crate::back::countries_same_identities(&a, &d));
}

fn taken_up_across_a_load(child_count: i32) -> dataset::testing::Recording {
    use dataset::testing::{holder, snapshot};
    use replay_data::rows::{AirLossEventRow, AirLossTotalRow, ClockRow, Recorded as Held, TableId as Raw, TagNameRow};
    dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        let ordinal = i32::try_from(ordinal).expect("a small ordinal");
        let hour = if run == 0 { ordinal } else { 4 + ordinal };
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
        let count = if run == 1 && ordinal == 0 { child_count } else { 10 * hour };
        snapshot(synthetic, Raw::Clock, &[ClockRow { hour, multiplayer_random_count: Some(count), ..ClockRow::default() }]);
        let lost = (i64::from(ordinal) + i64::from(run == 0)) * 100_000;
        let row = AirLossTotalRow { slot: 0, id: 100, region: 7, cause: 1, dealt_known: Held::Value(0), dealt_unknown: Held::Value(0), taken_known: Held::Value(lost), taken_unknown: Held::Value(0), late: 0 };
        snapshot(synthetic, Raw::AirLossTotals, &[row]);
        if run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[Raw::AirLossEvents], b"event ledger first/branch/recovery interval is partial").expect("the partial interval is written");
        } else {
            snapshot::<AirLossEventRow>(synthetic, Raw::AirLossEvents, &[]);
        }
    })
}

fn taken_up_facts() -> Facts {
    let mut identities = dataset::Identities::default();
    identities.known(0, 1_000);
    identities.push("KRR", 0, dataset::Identity { name: widget_data::TextValue::Known(widget_data::Text::new("Korrland").expect("a name")), paint: widget_data::model::Paint::Series(0), art: None });
    Facts { identities: Arc::new(identities), ..Facts::default() }
}

fn written_across_a_load<'p>(facts: &'p Facts, raw: &'p [RecordedTable], recording: &dataset::testing::Recording, stop: Option<usize>) -> (Writing<'p>, Option<Writing<'p>>) {
    let mut writer = FileWriter::create(Vec::new()).expect("a new recording").with_codec(recording_format::Codec::Packed);
    writer.set_parallel_compression(false);
    let mut unbroken = Writing::with_writer(facts, raw, None, (Some(true), RecordedForms::new(facts.clone())), writer);
    let mut resumed: Option<Writing<'p>> = None;
    for (run, first, count) in [(0u32, 0, 5), (1, 4, 6)] {
        let mut cursor = recording.cursor(run, &[]);
        for ordinal in 0..count {
            let hour = first + ordinal;
            cursor.at(hour, ordinal == 0);
            unbroken.seen(cursor.store(), run, hour, true);
            if let Some(resumed) = resumed.as_mut() {
                resumed.seen(cursor.store(), run, hour, true);
            } else if stop == Some(unbroken.hours) {
                resumed = Some(unbroken.fork_resumed(cursor.store()).expect("the forms are resumed"));
            }
        }
    }
    (unbroken, resumed)
}

fn air_losses_taken(writing: &Writing<'_>) -> Cell {
    let dataset = writing.forms.datasets.iter().find(|dataset| dataset.registration.descriptor().name == "air.losses").expect("air losses are written");
    let Folding::Chain(fold) = &dataset.fold else { panic!("air losses fold a chain") };
    let state = fold.shown();
    state.table.cell(state.table.position(&RowKey::from("KRR#0")).expect("the country's row"), state.table.column("taken").expect("the taken column")).clone()
}

#[test]
fn the_folds_that_take_up_the_hour_of_a_load_are_those_whose_ledgers_start_empty_at_a_load_and_the_carried_logs() {
    let facts = Facts::default();
    let taking: BTreeSet<&str> = crate::registrations()
        .filter(|registration| crate::instances(registration.descriptor()).iter().any(|instance| Folding::open(*registration, instance, &facts).takes_up_load_hour()))
        .map(|registration| registration.descriptor().name)
        .collect();
    let want = BTreeSet::from([
        "air.bombing",
        "air.bombing-totals",
        "air.losses",
        "economy.market-ledger",
        "intelligence.operations-log",
        "intelligence.raid-log",
        "land.leader-career",
        "land.leader-choices",
        "land.losses-months",
        "naval.losses",
        "naval.refit-history",
        "naval.sunk-classes",
        "politics.event-choices",
        "politics.power-spending",
        "production.construction",
        "production.construction-log",
        "production.conversions",
        "production.lines",
        "production.losses",
        "production.produced",
        "production.produced-models",
        "production.produced-types",
        "production.spending",
        "production.spending-month-totals",
        "production.spending-months",
        "wars.scoreboard",
    ]);
    assert_eq!(taking, want, "every fold summing a ledger the collector starts empty at a load takes up the parent's reading of the hour of the load, and so does the army losses' month so far, which carries the month's unplayed hours across it, and every carried log, whose rows born in that hour are on the line; no other fold that reads its ledger again does");
}

#[test]
fn rebuilding_sibling_loads_keeps_the_parent_hour_each_child_needs() {
    let facts = taken_up_facts();
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writing = Writing::with_writer(&facts, &raw, None, (Some(true), RecordedForms::new(facts.clone())), packed_writer());
    let follows = taken_up_across_a_load(40);
    let behind = taken_up_across_a_load(39);
    for (run, source, first) in [(0, &follows, 0), (1, &follows, 4), (2, &behind, 4)] {
        let mut cursor = source.cursor(u32::from(run != 0), &[]);
        for hour in first..=4 {
            cursor.at(hour, hour == first);
            writing.hour_from(cursor.store(), run, hour, true, (run != 0).then_some(RunId(0))).unwrap();
        }
    }
    let force_stale = writing.forms.written().filter(|name| name.starts_with("politics.power-spending")).map(str::to_owned).collect();
    let file = RecordingFile::open(Arc::new(writing.into_bytes())).unwrap();
    let opts = crate::rebuild::RebuildOptions { force_stale, ..Default::default() };
    let (bytes, report) = crate::rebuild::rebuild_to_memory(&file, &facts, &opts).unwrap();
    assert!(report.rebuilt_groups > 0);
    compare_form_tables(&file, &RecordingFile::open(Arc::new(bytes)).unwrap());
}

#[test]
fn a_run_that_starts_at_its_parents_last_hour_counts_what_the_parent_read_there_when_the_games_counters_follow() {
    let facts = taken_up_facts();
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let day = widget_data::date::format_day(4);
    let bound = |raw_units: i128, why: String| Cell::Value(widget_data::Value::partial(widget_data::Fixed::new(raw_units, 5).expect("a figure"), dataset::rows::reason(&why), widget_data::Bound::AtLeast));
    let exact = Cell::Value(widget_data::Value::known(widget_data::Fixed::new(1_000_000, 5).expect("a figure")));
    let follows = taken_up_across_a_load(40);
    let (written, _) = written_across_a_load(&facts, &raw, &follows, None);
    assert_eq!(
        air_losses_taken(&written),
        exact,
        "the save carries what the parent read in the hour of the load, so the run is handed that reading and counts every hour an unbroken run would; the game runs no hour while paused at the load, so the partial event interval there loses nothing"
    );
    let behind = taken_up_across_a_load(39);
    let (written, _) = written_across_a_load(&facts, &raw, &behind, None);
    assert_eq!(
        air_losses_taken(&written),
        bound(900_000, format!("Anything in the hour of the load on {day}, or done while the game was paused there, was not recorded")),
        "a counter the run reads behind the parent's shows the save was made before the parent read that hour, so the run takes the hour before and says it may miss the hour of the load"
    );
    for stop in 4..=7 {
        let (unbroken, resumed) = written_across_a_load(&facts, &raw, &follows, Some(stop));
        let (unbroken, resumed) = (unbroken.into_bytes(), resumed.expect("the forms were stopped").into_bytes());
        assert!(unbroken == resumed, "the forms written after a stop at hour {stop} differ from an unbroken run: {}", where_forms_differ(&unbroken, &resumed));
    }
}

#[test]
fn rebuilding_sibling_loads_keeps_the_previous_hour_for_the_child_whose_counters_fell_behind() {
    use dataset::testing::{recording_runs, snapshot};
    use replay_data::rows::{ClockRow, TableId as Raw};

    let runs = [(0, 2), (1, 1), (1, 1)];
    let source = recording_runs(&runs, |synthetic, run, ordinal| {
        let hour = runs[run as usize].0 + ordinal as i32;
        let count = if run == 2 { 9 } else { hour * 10 };
        snapshot(synthetic, Raw::Clock, &[ClockRow { hour, multiplayer_random_count: Some(count), ..ClockRow::default() }]);
    });
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writer = packed_writer();
    for (index, (first, hours)) in runs.into_iter().enumerate() {
        let id = RunId(index as u32);
        let mut begun = start(first);
        if index != 0 {
            begun.join = Some(Join { parent: RunId(0), hour: first, evidence: Evidence::Counters, carried: true });
        }
        writer.begin_run(id, begun).unwrap();
        let (mut registry, run) = writer.run_with_forms(id).unwrap();
        let mut transposer = Transposer::declare(&mut registry, run, &raw).unwrap();
        let mut cursor = source.cursor(id.0, &[]);
        for hour in first..first + hours as i32 {
            cursor.at(hour, hour == first);
            transposer.hour(cursor.store(), writer.run(id).unwrap(), hour).unwrap();
            writer.end_hour(id, hour).unwrap();
        }
        writer.finish_run(id).unwrap();
    }
    let original = RecordingFile::open(Arc::new(writer.into_sink())).unwrap();
    let (bytes, _) = crate::rebuild::rebuild_to_memory(&original, &Facts::default(), &Default::default()).unwrap();
    let rebuilt = RecordingFile::open(Arc::new(bytes)).unwrap();
    let spending = rebuilt.root().forms.iter().position(|decl| decl.name.starts_with("politics.power-spending")).unwrap();
    for child in [RunId(1), RunId(2)] {
        let dir = rebuilt.run_dir(child).unwrap();
        let carry = dir.tables.iter().find(|t| t.spec.table == TableId::Carry(FormId(spending as u16))).unwrap();
        assert_eq!(carry.standings.at(1), Some(Standing::Complete), "child {child:?}");
    }
}

#[test]
fn finishing_a_recording_persists_the_last_unanswered_choice_and_its_carry() {
    use dataset::testing::{holder, recording_runs, snapshot};
    use native_politics::feed_logs::{AWAITING, SCRIPT_EVENT, STOPPED, choice};
    use replay_data::event_feed_rows::{EventFeedCountry, EventFeedCounts, EventFeedCoverage, EventFeedEvent, EventFeedHistoryRow, EventFeedScript, EventFeedScriptChange, EventFeedSource};
    use replay_data::rows::{FeedEventRow, Recorded as Held, TableId as Raw, TagNameRow};

    let source = recording_runs(&[(0, 3)], |synthetic, _, ordinal| {
        let hour = ordinal as i32;
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
        let mut events = Vec::new();
        let mut feed = Vec::new();
        if hour == 1 {
            events.push(EventFeedEvent {
                sequence: 2, generation: 1, hour, source: EventFeedSource::ScriptState,
                actor: EventFeedCountry::default(), target: EventFeedCountry::default(), cause: Held::NotRecorded,
                script: Some(EventFeedScript {
                    instance: Some(70),
                    change: Some(EventFeedScriptChange::PendingStored { due_hour: 40 }),
                    ..Default::default()
                }),
            });
            feed.push(FeedEventRow {
                generation: 1, sequence: 1, hour, read_hour: hour, kind: SCRIPT_EVENT, instance: Some(70),
                actor_id: Held::Value(100), target_id: Held::Value(100), token: Held::Value(b"pending".to_vec()),
                ..Default::default()
            });
        }
        let count = events.len() as u64;
        snapshot(synthetic, Raw::EventFeedHistory, &[EventFeedHistoryRow {
            generation: 1, read_hour: hour, coverage: EventFeedCoverage::Complete,
            counts: Some(EventFeedCounts { acquired: count, settled: count, failed: 0, rejected: 0 }),
            outstanding: 0, failure: None, script_refusals: 0, events,
            script_tokens: Vec::new(), script_scopes: Vec::new(), windows: Default::default(),
        }]);
        snapshot(synthetic, Raw::FeedEvents, &feed);
    });
    let facts = taken_up_facts();
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let name = "politics.event-choices";
    let registration = registration(name).unwrap();
    let descriptor = registration.descriptor();
    let instance = descriptor.instance(descriptor.defaults());
    for (first, last) in [(1, 1), (0, 1), (0, 2)] {
        let mut writing = Writing::new(&facts, &raw, None, (None, RecordedForms::new(facts.clone())));
        let mut cursor = source.cursor(0, &[]);
        for hour in first..=last {
            cursor.at(hour, hour == first);
            writing.hour(cursor.store(), 0, hour, true).unwrap();
        }
        writing.writer.commit().unwrap();
        let before = RecordingFile::open(Arc::new(writing.writer.sink().clone())).unwrap();
        let resolution = |file: &RecordingFile, hour| {
            let dir = file.run_dir(RunId(0)).unwrap();
            let log = log_at_hour(file, &dir, &file.lexicon(&dir).unwrap(), name, hour);
            log.occurrences[0].cells[choice::RESOLVED].clone()
        };
        assert!(matches!(resolution(&before, last), Cell::Value(widget_data::Value::NotApplicable(reason)) if reason.as_str() == AWAITING));
        let live = RecordingFile::open(Arc::new(writing.into_bytes())).unwrap();
        let options = crate::rebuild::RebuildOptions { force_stale: BTreeSet::from([name.to_owned()]), ..Default::default() };
        let (bytes, _) = crate::rebuild::rebuild_to_memory(&live, &facts, &options).unwrap();
        let rebuilt = RecordingFile::open(Arc::new(bytes)).unwrap();
        for file in [&live, &rebuilt] {
            if last > 1 {
                assert_eq!(resolution(file, 1), resolution(&before, 1));
            }
            assert_eq!(resolution(file, last), Cell::Value(widget_data::Value::NotRecorded(dataset::rows::reason(STOPPED))));
            let dir = file.run_dir(RunId(0)).unwrap();
            let (crate::carry::Handed::Whole(records), _) = crate::carry::parent_records_at(file, &dir, name, None, last).unwrap() else { panic!("whole carry") };
            let Folding::Stream(mut log) = Folding::open(registration, &instance, &facts) else { panic!("event log") };
            log.import(&records).unwrap();
            assert!(!log.ended(last), "the carry already records the end of tracking");
        }
    }
}

#[test]
fn batched_hour_writer_matches_inline_across_runs_and_resume() {
    use recording_format::{CloseRules, Codec, FileSink};
    use recording_writer::{Cadence, HourTimings, HourWriter, Settings};

    let timings = |hour: Hour| HourTimings { callback_ns: 16_000_000 + hour as u64, ..HourTimings::default() };
    let mut second = recorded_hours(12);
    second[5] = HourPlan::gap();
    let runs = vec![
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: recorded_hours(10) },
        RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours: second },
        RunPlan { after: 2, tags: [1, 0, 0], tokens: [0, 0], hours: recorded_hours(8) },
    ];
    let plan = Plan { start: 10, begin: Begin::Held, content: None, runs };
    let facts = Facts { groups: Arc::new(plan.groups()), ..Facts::default() };
    let cov = covering(777);
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let make_settings = || Settings {
        codec: Codec::Zstd,
        rules: CloseRules::START,
        cadence: Cadence::RECORDING,
        tables: raw.clone(),
    };

    let mut inline_hw = HourWriter::create(Vec::new(), make_settings(), Box::new(RecordedForms::new(facts.clone()))).expect("create inline");
    let mut inline_open: Option<(RunId, Hour, u32)> = None;
    let mut inline_runs = 0u32;
    let mut inline_last: Option<RunId> = None;
    let mut inline_err: Option<io::Error> = None;
    let _ = plan.write_seen_covering(&cov, &mut |store, run, hour, recorded| {
        if inline_err.is_some() {
            return;
        }
        let step = (|| -> io::Result<()> {
            let continues = matches!(inline_open, Some((_, last, at)) if at == run && last + 1 == hour);
            if (!recorded || !continues)
                && let Some((id, _, _)) = inline_open.take()
            {
                inline_hw.finish_run(&[])?;
                inline_last = Some(id);
            }
            if !recorded {
                return Ok(());
            }
            if !continues {
                let id = RunId(inline_runs);
                inline_runs += 1;
                let mut begun = start(hour);
                begun.join = inline_last.map(|parent| Join { parent, hour, evidence: Evidence::Only, carried: true });
                let committed = begun
                    .join
                    .is_some()
                    .then(|| RecordingFile::open(Arc::new(inline_hw.sink().clone())))
                    .transpose()
                    .map_err(|why| io::Error::other(why.to_string()))?;
                inline_hw.begin_run(id, 1, begun, committed.as_ref())?;
                inline_open = Some((id, hour, run));
            }
            inline_hw.timed(timings(hour));
            inline_hw.hour(store, hour)?;
            if let Some((_, last, _)) = inline_open.as_mut() {
                *last = hour;
            }
            Ok(())
        })();
        if let Err(err) = step {
            inline_err = Some(err);
        }
    });
    if let Some(err) = inline_err {
        panic!("inline recording failed: {err}");
    }
    if inline_open.take().is_some() {
        inline_hw.finish_run(&[]).expect("finish inline");
    }
    let orig = RecordingFile::open(Arc::new(inline_hw.into_sink())).expect("orig opens");

    let dir = std::env::temp_dir().join(format!("battleplan-batch-parity-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("batched.battleplan");
    let file = std::fs::OpenOptions::new().create(true).truncate(true).read(true).write(true).open(&path).expect("open file");
    let mut hw_slot = Some(HourWriter::create(FileSink::new(file).expect("sink"), make_settings(), Box::new(RecordedForms::new(facts.clone()))).expect("create"));
    hw_slot.as_mut().unwrap().set_batch_hours(3);

    let mut open: Option<(RunId, Hour, u32)> = None;
    let mut run_count = 0u32;
    let mut last_run: Option<RunId> = None;
    let mut total_hours = 0usize;
    let mut failed: Option<io::Error> = None;

    let _ = plan.write_seen_covering(&cov, &mut |store, run, hour, recorded| {
        if failed.is_some() {
            return;
        }
        let step = (|| -> io::Result<()> {
            let hw = hw_slot.as_mut().expect("writer open");
            let continues = matches!(open, Some((_, last, at)) if at == run && last + 1 == hour);
            if (!recorded || !continues)
                && let Some((id, _, _)) = open.take()
            {
                hw.finish_run(&[])?;
                last_run = Some(id);
            }
            if !recorded {
                return Ok(());
            }
            if !continues {
                let id = RunId(run_count);
                run_count += 1;
                let mut begun = start(hour);
                begun.join = last_run.map(|parent| Join { parent, hour, evidence: Evidence::Only, carried: true });
                let committed = if begun.join.is_some() {
                    let f = std::fs::File::open(&path)?;
                    Some(RecordingFile::open(Arc::new(f)).map_err(|why| io::Error::other(why.to_string()))?)
                } else {
                    None
                };
                hw.begin_run(id, 1, begun, committed.as_ref())?;
                open = Some((id, hour, run));
            }
            hw.timed(timings(hour));
            hw.hour(store, hour)?;
            if let Some((_, last, _)) = open.as_mut() {
                *last = hour;
            }
            total_hours += 1;
            if total_hours == 5 {
                hw.commit(Some(store), b"caller")?;
                let inner = hw_slot.take().expect("writer open").into_sink().into_inner()?;
                let read_f = std::fs::File::open(&path)?;
                let committed = RecordingFile::open(Arc::new(read_f)).map_err(|why| io::Error::other(why.to_string()))?;
                let (mut resumed, caller) = HourWriter::resume(FileSink::new(inner)?, &committed, make_settings(), Box::new(RecordedForms::new(facts.clone())))?;
                assert_eq!(caller, b"caller");
                resumed.set_batch_hours(3);
                resumed.set_finalizing(true);
                let kinds = recording_writer::spec::store_kinds();
                let count = kinds.len();
                let mut rebuilt_store = replay_columnar::store::Store::new(kinds, vec![false; count]);
                rebuilt_store.declare_logs(&replay_data::rows::logs())?;
                resumed.rebuild(&committed, &mut rebuilt_store, &mut |_| Ok(()))?;
                hw_slot = Some(resumed);
            }
            Ok(())
        })();
        if let Err(err) = step {
            failed = Some(err);
        }
    });
    if let Some(err) = failed {
        panic!("batched recording failed: {err}");
    }
    if open.take().is_some() {
        hw_slot.as_mut().expect("writer open").finish_run_final(&[]).expect("finish last run");
    }
    drop(hw_slot);
    let batched_bytes = std::fs::read(&path).expect("read batched file");
    let _ = std::fs::remove_dir_all(&dir);

    let batched = RecordingFile::open(Arc::new(batched_bytes)).expect("batched opens");
    assert!(crate::cache::stale_forms(&batched).is_empty(), "batched file has 0 stale forms");
    compare_form_tables(&orig, &batched);
}

#[test]
fn frozen_writer_spill_round_trips_save_and_thaw() {
    let spill = Arc::new(crate::drive::SpillStore::new().expect("spill store"));
    let mut forms = RecordedForms::new(Facts::default());
    let idx = forms
        .datasets
        .iter()
        .position(|ds| ds.decl.not_live.is_none() && ds.decl.shape == crate::decl::Shape::Total && !ds.registration.chain())
        .expect("series dataset");
    let ds = &mut forms.datasets[idx];
    let mut seed = widget_data::model::Writer::default();
    let mut enc = dataset::stream::Encoder::default();
    enc.encode(&mut seed, &dataset::stream::Record::Seed { absent: Arc::from("") });
    enc.encode(&mut seed, &dataset::stream::Record::Sight { absent: Arc::from("") });
    for key in 0u64..32_768 {
        let wide = key | (1u64 << 48);
        enc.encode(&mut seed, &dataset::stream::Record::Set { key: wide, reading: dataset::stream::Reading::Value((key as i64 + 1) * 100_000) });
    }
    let mut writer = recording_format::FileWriter::create(Vec::<u8>::new()).expect("writer");
    let run = RunId(1);
    writer.begin_run(run, start(0)).expect("begin run");
    let (reg, run_w) = writer.run_with_forms(run).expect("run");
    let mut ft = recording_writer::forms::FormTables::new(reg, run_w);
    RecordedForms::declare(ds, &mut ft);
    if let crate::Writer::Series(series) = &mut ds.writer {
        series.hour(&mut ft, 0, &seed.bytes, &ds.name).expect("series hour");
    } else {
        panic!("expected SeriesWriter");
    }

    let mut before = widget_data::model::Writer::default();
    if let crate::Writer::Series(s) = &ds.writer {
        s.save(&mut before);
    }
    assert!(before.bytes.len() >= crate::WRITER_FREEZE_THRESHOLD, "writer exceeds freeze threshold");

    ds.freeze_writer(Some(&spill));
    assert!(matches!(ds.writer, crate::Writer::Frozen { .. }), "writer froze to spill");

    let frozen_raw = match &ds.writer {
        crate::Writer::Frozen { raw_len, blob, .. } => blob.decompress(*raw_len).expect("decompress frozen"),
        _ => unreachable!(),
    };
    assert_eq!(frozen_raw, before.bytes, "frozen writer bytes match serialized writer");

    ds.thaw_writer(None).expect("thaw frozen writer");
    let mut after = widget_data::model::Writer::default();
    if let crate::Writer::Series(s) = &ds.writer {
        s.save(&mut after);
    } else {
        panic!("expected thawed SeriesWriter");
    }
    assert_eq!(after.bytes, before.bytes, "thawed writer matches original");
}

#[test]
fn a_log_cursor_drops_rows_pushed_below_window_by_hidden_births_matching_fresh_pages() {
    use dataset::definitions::{self, DefinitionSource, Definitions, Hasher, TokenOf};
    use dataset::testing::{holder, recording_runs, snapshot};
    use native_politics::feed_logs::SCRIPT_EVENT;
    use replay_data::event_feed_rows::{EventFeedCounts, EventFeedCoverage, EventFeedHistoryRow};
    use replay_data::rows::{FeedEventRow, Recorded as Held, TableId as Raw, TagNameRow};

    struct HiddenDefs;
    impl DefinitionSource for HiddenDefs {
        fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<definitions::Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> { Ok(None) }
        fn event(&self, token: &str) -> Result<Option<definitions::Event>, String> {
            match token {
                "shown_ev" => Ok(Some(definitions::Event { title_key: Ok(None), description_key: Ok(None), picture: Ok(None), option_keys: Vec::new(), hidden: false })),
                "hidden_ev" => Ok(Some(definitions::Event { title_key: Ok(None), description_key: Ok(None), picture: Ok(None), option_keys: Vec::new(), hidden: true })),
                _ => Ok(None),
            }
        }
        fn digest(&self, hash: &mut Hasher) { hash.update(b"hidden-defs"); }
    }

    let source = recording_runs(&[(0, 4)], |synthetic, _, ordinal| {
        let hour = ordinal as i32;
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        let mut feed = Vec::new();
        let ev = |seq: u64, inst: u32, actor: u32, token: &[u8]| FeedEventRow {
            generation: 1,
            sequence: seq,
            hour,
            read_hour: hour,
            kind: SCRIPT_EVENT,
            instance: Some(inst),
            actor_id: Held::Value(actor),
            target_id: Held::Value(actor),
            token: Held::Value(token.to_vec()),
            ..Default::default()
        };
        match hour {
            0 => {
                feed.push(ev(1, 10, 100, b"shown_ev"));
                feed.push(ev(2, 11, 101, b"shown_ev"));
            }
            1 => {
                feed.push(ev(3, 12, 100, b"shown_ev"));
            }
            2 => {
                feed.push(ev(4, 13, 100, b"hidden_ev"));
                feed.push(ev(5, 14, 101, b"hidden_ev"));
            }
            3 => {
                feed.push(ev(6, 15, 100, b"hidden_ev"));
                feed.push(ev(7, 16, 100, b"shown_ev"));
            }
            _ => {}
        }
        snapshot(synthetic, Raw::EventFeedHistory, &[EventFeedHistoryRow {
            generation: 1,
            read_hour: hour,
            coverage: EventFeedCoverage::Complete,
            counts: Some(EventFeedCounts { acquired: 0, settled: 0, failed: 0, rejected: 0 }),
            outstanding: 0,
            failure: None,
            script_refusals: 0,
            events: Vec::new(),
            script_tokens: Vec::new(),
            script_scopes: Vec::new(),
            windows: Default::default(),
        }]);
        snapshot(synthetic, Raw::FeedEvents, &feed);
    });

    let mut facts = taken_up_facts();
    facts.definitions = Arc::new(Definitions::with_source(Arc::new(HiddenDefs)));
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writing = Writing::new(&facts, &raw, None, (None, RecordedForms::new(facts.clone())));
    let mut cursor = source.cursor(0, &[]);
    for hour in 0..4 {
        cursor.at(hour, hour == 0);
        writing.seen(cursor.store(), 0, hour, true);
    }
    let reader = recording::Reader::open_with(Arc::new(writing.into_bytes()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("reader opens");
    let line = reader.line(0, &recording::Choices::default()).expect("line");
    let name = "politics.event-choices";
    let reg = registration(name).expect("registered");
    let decl = crate::decl::written_of(name).expect("written");
    let instance = reg.descriptor().instance(reg.descriptor().defaults());
    let form = crate::windows::log_form(&reader, decl, reg, &instance, &facts).expect("log form");
    let generation = recording::Generation::new(0);
    let country_col = reg.descriptor().columns.iter().position(|c| c.key == "country").expect("country col") as u8;

    for filter in [None, Some(dataset::log::Filter::one(country_col, 0))] {
        let ask = dataset::log_read::Ask { offset: 0, limit: 2, filter: filter.clone(), sift: Default::default() };
        let next_ask = dataset::log_read::Ask { offset: 2, limit: 2, filter: filter.clone(), sift: Default::default() };
        let mut held: Option<crate::windows::LogCursor> = None;
        for hour in 0..4 {
            let next = crate::windows::page_with_cursor(&reader, &line, &generation, &form, hour, &ask, held.as_ref()).expect("cursor page");
            let fresh = crate::windows::page(&reader, &line, &generation, &form, hour, &ask).expect("fresh page");
            assert_eq!(next.page, fresh, "filter={filter:?} hour={hour}: cursor page must match fresh page");
            let page2 = crate::windows::page(&reader, &line, &generation, &form, hour, &next_ask).expect("page 2");
            let p1_pos: BTreeSet<u64> = next.page.rows.iter().map(|r| r.position).collect();
            let p2_pos: BTreeSet<u64> = page2.rows.iter().map(|r| r.position).collect();
            assert!(p1_pos.is_disjoint(&p2_pos), "filter={filter:?} hour={hour}: page 1 {p1_pos:?} and page 2 {p2_pos:?} must not repeat positions");
            held = Some(next);
        }
    }
}

#[test]
fn a_carried_log_amendment_invalidates_tally_and_never_numbers_zero() {
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{CountryLinkRow, LandBattleEndRow, LandBattleRow, LandCombatProgressRow, LandCombatRow, LandCombatSideRow, ProvinceRow, StateRow, TableId as Raw, TagNameRow, VariantStatsRow};

    let source = recording_runs(&[(0, 2), (2, 2)], |synthetic, run, _ordinal| {
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, Raw::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        if run == 0 {
            synthetic.unavailable_unwritten(&[Raw::Provinces], b"provinces unavailable").expect("unavailable");
        } else {
            snapshot(synthetic, Raw::Provinces, &[ProvinceRow { id: 10, state: 1, ..ProvinceRow::default() }]);
        }
        snapshot(synthetic, Raw::ProvinceNames, &[] as &[replay_data::rows::ProvinceNameRow]);
        snapshot(synthetic, Raw::States, &[StateRow { id: 1, ..StateRow::default() }]);
        snapshot(synthetic, Raw::VariantStats, &[] as &[VariantStatsRow]);
        snapshot(synthetic, Raw::LandBattles, &[LandBattleRow { combat: 1, start_hour: 0, ..LandBattleRow::default() }]);
        snapshot(synthetic, Raw::LandCombats, &[LandCombatRow { id: 1, province: 10, attackers: vec![1], defenders: vec![2], ..LandCombatRow::default() }]);
        snapshot(synthetic, Raw::LandCombatSides, &[LandCombatSideRow { combat: 1, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() }]);
        snapshot(synthetic, Raw::LandCombatProgress, &[] as &[LandCombatProgressRow]);
        snapshot(synthetic, Raw::LandBattleEnds, &[] as &[LandBattleEndRow]);
    });

    let mut names = dataset::Names::default();
    names.insert("VICTORY_POINTS_10", "Vorn Crossing");
    let facts = Facts { names: Arc::new(names), ..Facts::default() };
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writer = FileWriter::create(Vec::new()).expect("writer").with_codec(recording_format::Codec::Packed);
    writer.set_parallel_compression(false);
    let mut writing = Writing::with_writer(&facts, &raw, None, (Some(true), RecordedForms::new(facts.clone())), writer);
    for (run, first, count) in [(0u32, 0i32, 2i32), (1, 2, 2)] {
        let mut cursor = source.cursor(run, &[]);
        for ord in 0..count {
            let hour = first + ord;
            cursor.at(hour, ord == 0);
            writing.seen(cursor.store(), run, hour, true);
        }
    }
    let reader = recording::Reader::open_with(Arc::new(writing.into_bytes()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let line = reader.line(1, &recording::Choices::default()).expect("line");
    let name = native_land::battles_log::BATTLES_LOG.name;
    let reg = registration(name).expect("reg");
    let decl = crate::decl::written_of(name).expect("decl");
    let instance = reg.descriptor().instance(reg.descriptor().defaults());
    let form = crate::windows::log_form(&reader, decl, reg, &instance, &facts).expect("form");
    let generation = recording::Generation::new(0);
    let ask = dataset::log_read::Ask { offset: 0, limit: 10, filter: None, sift: Default::default() };

    let c1 = crate::windows::page_with_cursor(&reader, &line, &generation, &form, 1, &ask, None).expect("hour 1");
    let c2 = crate::windows::page_with_cursor(&reader, &line, &generation, &form, 2, &ask, Some(&c1)).expect("hour 2");
    let fresh2 = crate::windows::page(&reader, &line, &generation, &form, 2, &ask).expect("fresh hour 2");
    assert_eq!(c2.page, fresh2, "carried companion amendment at run boundary must match fresh page");
    assert_eq!(
        c2.page.rows[0].occurrence.cells[native_land::battles_log::NUMBER],
        Cell::Value(widget_data::Value::known(widget_data::Fixed::integer(1))),
        "carried battle whose place is amended in child run must be numbered 1, never 0"
    );
}

#[test]
fn scripted_active_idea_is_never_frozen_as_static_across_cache_rollover() {
    use dataset::definitions::{self, DefinitionSource, Definitions, Hasher, TokenOf};
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{ActiveIdeaRow, CharacterRow, CountryAppearanceRow, HiredAdvisorRow, LexicalTokenRow, TableId as Raw, TagNameRow};

    struct IdeaDefs;
    impl DefinitionSource for IdeaDefs {
        fn idea(&self, token: &str) -> Result<Option<definitions::Idea>, String> {
            if token == "idea_dyn" {
                Ok(Some(definitions::Idea {
                    name_key: Some("IDEA_DYN_NAME".to_owned()),
                    law: false,
                    slot: "laws".to_owned(),
                }))
            } else {
                Ok(None)
            }
        }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<definitions::Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> { Ok(None) }
        fn event(&self, _: &str) -> Result<Option<definitions::Event>, String> { Ok(None) }
        fn digest(&self, hash: &mut Hasher) { hash.update(b"idea-dyn"); }
    }

    struct HourScripted;
    impl dataset::ScriptedSource for HourScripted {
        fn expand(&self, _scope: dataset::Scope<'_>, hour: i32, _key: &str, text: &str) -> Result<String, String> {
            let rep = if hour == 0 { "Early Idea" } else { "Late Idea" };
            Ok(text.replace("[GetDyn]", rep))
        }
    }

    let source = recording_runs(&[(0, 2)], |synthetic, _, _ordinal| {
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, Raw::ActiveIdeas, &[ActiveIdeaRow { country: 100, ordinal: 0, token: b"idea_dyn".to_vec() }]);
        snapshot::<HiredAdvisorRow>(synthetic, Raw::HiredAdvisors, &[]);
        snapshot(synthetic, Raw::CountryAppearance, &[CountryAppearanceRow { country: 100, ..Default::default() }]);
        snapshot::<CharacterRow>(synthetic, Raw::Characters, &[]);
        snapshot::<LexicalTokenRow>(synthetic, Raw::LexicalTokens, &[]);
    });

    struct DynIdeaNames;
    impl dataset::NameSource for DynIdeaNames {
        fn lookup(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
            (key == "IDEA_DYN_NAME").then(|| "[GetDyn]".to_owned())
        }
        fn digest(&self, hash: &mut blake3::Hasher) { hash.update(b"dyn-idea-names"); }
    }

    let mut facts = taken_up_facts();
    facts.names = Arc::new(dataset::Names::with_source(Arc::new(DynIdeaNames)));
    facts.definitions = Arc::new(Definitions::with_source(Arc::new(IdeaDefs)));
    facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(HourScripted)));
    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writing = Writing::new(&facts, &raw, None, (None, RecordedForms::new(facts.clone())));
    let mut cursor = source.cursor(0, &[]);
    for hour in 0..2 {
        cursor.at(hour, hour == 0);
        writing.seen(cursor.store(), 0, hour, true);
    }

    let reader = recording::Reader::open_with(Arc::new(writing.into_bytes()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let line = reader.line(0, &recording::Choices::default()).expect("line");
    let name = "politics.active-ideas";
    let reg = registration(name).expect("reg");
    let decl = crate::decl::written_of(name).expect("decl");
    let instance = reg.descriptor().instance(reg.descriptor().defaults());
    let generation = recording::Generation::new(0);

    let read_form = |hour: i32| {
        let at = reader_at(&reader, &line, hour);
        let mut batch = reader.batch(&generation);
        let ask = crate::back::plan_form(&mut batch, &reader, &line, &at, decl, reg, &instance).expect("plan_form");
        let mut answers = batch.run(None);
        ask.take(&mut answers).expect("take")
    };

    let (state0, cache0, _) = read_form(0).assemble_with_cache(&reader, RunId(0), None, &facts).expect("hour 0");
    let name_col = state0.table.column("name").expect("name col");
    assert_eq!(state0.table.rows()[0].cells[name_col], Cell::Text(widget_data::TextValue::Known(widget_data::Text::new("Early Idea").unwrap())));

    for i in 0..8_200u64 {
        let _ = facts.resolved.cells(native_politics::ideas::ACTIVE_IDEAS_STATIC_CACHE, &dataset::keyed::NameKey::Id(i), || Some(Vec::new()));
    }
    let (state0_again, _, _) = read_form(0).assemble_with_cache(&reader, RunId(0), None, &facts).expect("hour 0 after rollover");
    assert_eq!(state0_again.table.rows()[0].cells[name_col], Cell::Text(widget_data::TextValue::Known(widget_data::Text::new("Early Idea").unwrap())));

    let (state1, _, _) = read_form(1).assemble_incremental(&state0, cache0, 0, &reader, RunId(0), None, &facts).expect("hour 1 inc");
    let (fresh1, _) = read_form(1).assemble(&reader, RunId(0), None, &facts).expect("hour 1 fresh");
    assert_eq!(state1.table.rows()[0].cells[name_col], Cell::Text(widget_data::TextValue::Known(widget_data::Text::new("Late Idea").unwrap())));
    assert_eq!(*state1, *fresh1, "incremental active-ideas assembly must match fresh read across hour change and bucket rollover");
}

#[test]
fn leader_career_sparse_experience_update_decodes_only_changed_leader_and_flag_change_rebuilds() {
    use dataset::Identity;
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{
        CharacterPortraitRow, CharacterRow, CountryAppearanceRow, CountryLinkRow, LeaderBattleTotalRow,
        LeaderTraitDateRow, LexicalTokenRow, TableId as Raw, TagNameRow, UnitLeaderRow,
        UnitLeaderTraitExperienceRow, UnitLeaderTraitRow,
    };

    const LEADERS: usize = 64;
    let source = recording_runs(&[(0, 3)], |synthetic, _, hour| {
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, Raw::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        snapshot(synthetic, Raw::CountryAppearance, &[CountryAppearanceRow { country: 100, ..Default::default() }]);
        let mut leaders = Vec::with_capacity(LEADERS);
        let mut traits = Vec::with_capacity(LEADERS * 2);
        let mut chars = Vec::with_capacity(LEADERS);
        for i in 0..LEADERS {
            let cid = 1_000 + i as u32;
            let lid = 10_000 + i as u32;
            let lref = (u64::from(lid) << 32) | 1;
            let exp = if i == 0 && hour >= 1 { 250_000 } else { 100_000 };
            leaders.push(UnitLeaderRow {
                reference_type: 1,
                id: lid,
                character_id: cid,
                owner: 100,
                kind: 1,
                category: 1,
                skill_valid: 1,
                skill_level: 3,
                components: [2, 2, 2, 2],
                experience: exp,
                ..Default::default()
            });
            traits.push(UnitLeaderTraitRow { leader_reference: lref, ordinal: 0, token_id: 1, token: b"trait_one".to_vec(), ..Default::default() });
            traits.push(UnitLeaderTraitRow { leader_reference: lref, ordinal: 1, token_id: 2, token: b"trait_two".to_vec(), ..Default::default() });
            chars.push(CharacterRow {
                id: cid,
                country: 100,
                token: format!("char_{i}").into_bytes(),
                name: format!("Commander {i}").into_bytes(),
                ..Default::default()
            });
        }
        snapshot(synthetic, Raw::UnitLeaders, &leaders);
        snapshot(synthetic, Raw::UnitLeaderTraits, &traits);
        snapshot::<LeaderTraitDateRow>(synthetic, Raw::LeaderTraitDates, &[]);
        snapshot::<UnitLeaderTraitExperienceRow>(synthetic, Raw::UnitLeaderTraitExperience, &[]);
        snapshot::<LeaderBattleTotalRow>(synthetic, Raw::LeaderBattleTotals, &[]);
        snapshot(synthetic, Raw::Characters, &chars);
        snapshot::<CharacterPortraitRow>(synthetic, Raw::CharacterPortraits, &[]);
        snapshot(
            synthetic,
            Raw::LexicalTokens,
            &[
                LexicalTokenRow { token: 1, literal: b"trait_one".to_vec() },
                LexicalTokenRow { token: 2, literal: b"trait_two".to_vec() },
            ],
        );
    });

    let mut facts = taken_up_facts();
    let mut ids = dataset::Identities::default();
    ids.known(0, 2);
    ids.push_slot(
        "KRR",
        0,
        0,
        Identity {
            name: widget_data::TextValue::Known(widget_data::Text::new("Karra Early").unwrap()),
            paint: widget_data::model::Paint::rgb([10, 20, 30]),
            art: Some(widget_data::Art::new("flag-chain/1/KRR_early", "KRR")),
        },
    );
    ids.push_slot(
        "KRR",
        0,
        2,
        Identity {
            name: widget_data::TextValue::Known(widget_data::Text::new("Karra Late").unwrap()),
            paint: widget_data::model::Paint::rgb([40, 50, 60]),
            art: Some(widget_data::Art::new("flag-chain/1/KRR_late", "KRR")),
        },
    );
    facts.identities = Arc::new(ids);

    let raw = recording_writer::recorded_tables(replay_data::scope::CaptureMode::Full);
    let mut writing = Writing::new(&facts, &raw, None, (None, RecordedForms::new(facts.clone())));
    let mut cursor = source.cursor(0, &[]);
    for hour in 0..3 {
        cursor.at(hour, hour == 0);
        writing.seen(cursor.store(), 0, hour, true);
    }

    let reader = recording::Reader::open_with(Arc::new(writing.into_bytes()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let line = reader.line(0, &recording::Choices::default()).expect("line");
    let name = "land.leader-career";
    let reg = registration(name).expect("reg");
    let decl = crate::decl::written_of(name).expect("decl");
    let instance = reg.descriptor().instance(reg.descriptor().defaults());
    let generation = recording::Generation::new(0);

    let read_form = |hour: i32| {
        let at = reader_at(&reader, &line, hour);
        let mut batch = reader.batch(&generation);
        let ask = crate::back::plan_form(&mut batch, &reader, &line, &at, decl, reg, &instance).expect("plan_form");
        let mut answers = batch.run(None);
        ask.take(&mut answers).expect("take")
    };

    let _ = crate::back::take_resolve_one_calls();
    let (state0, cache0, _) = read_form(0).assemble_with_cache(&reader, RunId(0), None, &facts).expect("hour 0");
    assert_eq!(state0.table.len(), LEADERS * 3);
    assert!(!cache0.has_varying(), "leader rows rely on identity-edge guard and must not be marked varying");

    let _ = crate::back::take_resolve_one_calls();
    let (state1, cache1, _) = read_form(1).assemble_incremental(&state0, cache0, 0, &reader, RunId(0), None, &facts).expect("hour 1 inc");
    let sparse_resolves = crate::back::take_resolve_one_calls();
    assert_eq!(sparse_resolves, 1, "single leader experience update must resolve only 1 row, not whole roster (got {sparse_resolves})");
    let (fresh1, _) = read_form(1).assemble(&reader, RunId(0), None, &facts).expect("hour 1 fresh");
    assert_eq!(*state1, *fresh1, "incremental sparse leader update must match cold read");

    let (state2, _, _) = read_form(2).assemble_incremental(&state1, cache1, 1, &reader, RunId(0), None, &facts).expect("hour 2 inc");
    let (fresh2, _) = read_form(2).assemble(&reader, RunId(0), None, &facts).expect("hour 2 fresh");
    assert_eq!(*state2, *fresh2, "flag identity change must rebuild and match cold read");
    let flag_col = state2.table.column("flag").expect("flag col");
    let kind_col = state2.table.column("row-kind").expect("kind col");
    let mut updated_flags = 0usize;
    for row in state2.table.rows() {
        if row.cells[kind_col] == Cell::Text(widget_data::TextValue::Known(widget_data::Text::new("leader").unwrap())) {
            match &row.cells[flag_col] {
                Cell::Art(art) => {
                    assert_eq!(&*art.handle, "flag-chain/1/KRR_late", "every leader row must get the updated flag");
                    updated_flags += 1;
                }
                other => panic!("expected flag art, got {other:?}"),
            }
        }
    }
    assert_eq!(updated_flags, LEADERS);
}

#[test]
fn incremental_form_assembly_refuses_missing_packed_rank_like_fresh_read() {
    use crate::chain::{PACKED_RANK, PACKED_ROW};

    let name = "production.type-names";
    let decl = crate::decl::written_of(name).expect("decl");
    let reg = registration(name).expect("reg");
    let instance = reg.descriptor().instance(reg.descriptor().defaults());
    let specs = reg.descriptor().columns;
    let kept_at: Vec<usize> = (0..specs.len()).filter(|&at| kept(decl, &specs[at])).collect();
    let stored_cols: Vec<Column> = kept_at.iter().map(|&at| Column::new(specs[at].key, specs[at].key)).collect();
    let cols_bytes = crate::cells::columns(&stored_cols);
    let pop_bytes = crate::cells::population(&dataset::rows::Population::default());

    let mut forms = RecordedForms::keeping(Facts::default(), |d, _| d.name == name);
    let ds = forms.datasets.first_mut().expect("type-names dataset");
    let mut writer = packed_writer();
    let run = RunId(0);
    writer.begin_run(run, start(0)).unwrap();
    let (t_form, t_attr) = {
        let (registry, run_w) = writer.run_with_forms(run).unwrap();
        let mut ft = recording_writer::forms::FormTables::new(registry, run_w);
        RecordedForms::declare(ds, &mut ft);
        (ds.tables[0].0, ds.tables[1].0)
    };

    let cells_a: Vec<Cell> = kept_at.iter().map(|_| Cell::Empty).collect();
    let p1 = packed_row("KRR:1", None, &cells_a);
    let p2 = packed_row("KRR:2", None, &cells_a);
    let k1 = crate::chain::row_id("KRR:1");
    let k2 = crate::chain::row_id("KRR:2");

    {
        let r = writer.run(run).unwrap();
        let a = r.state(t_attr).unwrap();
        a.standing(Standing::Complete);
        let ar = a.born(ATTR_KEY);
        a.set(ar, ATTR_COLUMNS, recording_format::Cell::bytes(&cols_bytes));
        a.set(ar, ATTR_MISSING, recording_format::Cell::Absent);
        a.set(ar, ATTR_POPULATION, recording_format::Cell::bytes(&pop_bytes));
        a.set(ar, ATTR_LABELS, recording_format::Cell::bytes(&crate::named::labels_bytes(&[])));

        let f = r.state(t_form).unwrap();
        f.standing(Standing::Complete);
        let r1 = f.born(k1);
        f.set(r1, PACKED_RANK, recording_format::Cell::number(1));
        f.set(r1, PACKED_ROW, recording_format::Cell::bytes(&p1));
        let r2 = f.born(k2);
        f.set(r2, PACKED_RANK, recording_format::Cell::number(2));
        f.set(r2, PACKED_ROW, recording_format::Cell::bytes(&p2));
    }
    writer.end_hour(run, 0).unwrap();

    {
        let r = writer.run(run).unwrap();
        r.state(t_attr).unwrap().standing(Standing::Complete);
        let f = r.state(t_form).unwrap();
        f.standing(Standing::Complete);
        let r1 = f.ordinal(k1).unwrap();
        f.set(r1, PACKED_RANK, recording_format::Cell::Absent);
        let r2 = f.ordinal(k2).unwrap();
        f.set(r2, PACKED_RANK, recording_format::Cell::number(3));
    }
    writer.end_hour(run, 1).unwrap();
    writer.finish_run(run).unwrap();

    let run1 = RunId(1);
    writer.begin_run(run1, RunStart {
        first: 1,
        reason: StartReason::Load,
        join: Some(Join { parent: run, hour: 0, evidence: Evidence::Only, carried: true }),
        candidates: Vec::new(),
        branch: Some(1),
        loaded: None,
    }).unwrap();
    let (t_form1, t_attr1) = {
        let (registry, run_w) = writer.run_with_forms(run1).unwrap();
        let mut ft = recording_writer::forms::FormTables::new(registry, run_w);
        RecordedForms::declare(ds, &mut ft);
        (ds.tables[0].0, ds.tables[1].0)
    };
    {
        let r = writer.run(run1).unwrap();
        let a = r.state(t_attr1).unwrap();
        a.standing(Standing::Complete);
        let ar = a.born(ATTR_KEY);
        a.set(ar, ATTR_COLUMNS, recording_format::Cell::bytes(&cols_bytes));
        a.set(ar, ATTR_MISSING, recording_format::Cell::Absent);
        a.set(ar, ATTR_POPULATION, recording_format::Cell::bytes(&pop_bytes));
        a.set(ar, ATTR_LABELS, recording_format::Cell::bytes(&crate::named::labels_bytes(&[])));
        let f = r.state(t_form1).unwrap();
        f.standing(Standing::Complete);
        let r1 = f.born(k1);
        f.set(r1, PACKED_RANK, recording_format::Cell::number(1));
        f.set(r1, PACKED_ROW, recording_format::Cell::bytes(&p1));
    }
    writer.end_hour(run1, 1).unwrap();
    {
        let r = writer.run(run1).unwrap();
        r.state(t_attr1).unwrap().standing(Standing::Complete);
        let f = r.state(t_form1).unwrap();
        f.standing(Standing::Complete);
        let r1 = f.ordinal(k1).unwrap();
        f.set(r1, PACKED_RANK, recording_format::Cell::Absent);
    }
    writer.end_hour(run1, 2).unwrap();
    writer.finish_run(run1).unwrap();

    let reader = recording::Reader::open_with(Arc::new(writer.into_sink()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let facts = taken_up_facts();
    let generation = recording::Generation::new(0);

    let line0 = reader.line(0, &recording::Choices::default()).expect("line0");
    let read_on = |line: &recording::Line, hour: i32| {
        let at = reader_at(&reader, line, hour);
        let mut batch = reader.batch(&generation);
        let ask = crate::back::plan_form(&mut batch, &reader, line, &at, decl, reg, &instance).expect("plan_form");
        let mut answers = batch.run(None);
        ask.take(&mut answers).expect("take")
    };
    let (state0, cache0, _) = read_on(&line0, 0).assemble_with_cache(&reader, run, None, &facts).expect("hour 0 valid");
    let fresh1 = read_on(&line0, 1).assemble(&reader, run, None, &facts);
    let inc1 = read_on(&line0, 1).assemble_incremental(&state0, cache0, 0, &reader, run, None, &facts);
    assert!(fresh1.is_err(), "fresh read must refuse missing packed rank");
    assert!(inc1.is_err(), "incremental read must also refuse missing packed rank instead of reusing old rank");

    let line1 = reader.line(1, &recording::Choices::default()).expect("line1");
    let (jstate1, jcache1, _) = read_on(&line1, 1).assemble_with_cache(&reader, run1, None, &facts).expect("joined hour 1 valid");
    let jfresh2 = read_on(&line1, 2).assemble(&reader, run1, None, &facts);
    let jinc2 = read_on(&line1, 2).assemble_incremental(&jstate1, jcache1, 1, &reader, run1, None, &facts);
    assert!(jfresh2.is_err(), "fresh joined read must refuse missing packed rank");
    assert!(jinc2.is_err(), "incremental joined (by_key) read must refuse missing packed rank instead of borrowing parent or skipping");

    {
        use dataset::definitions::{self, DefinitionSource, Definitions, Hasher, TokenOf};

        struct HiddenIdeaDefs;
        impl DefinitionSource for HiddenIdeaDefs {
            fn idea(&self, token: &str) -> Result<Option<definitions::Idea>, String> {
                match token {
                    "idea_vis" => Ok(Some(definitions::Idea { name_key: Some("Vis".to_owned()), law: false, slot: "visible_slot".to_owned() })),
                    "idea_hid" => Ok(Some(definitions::Idea { name_key: Some("Hid".to_owned()), law: false, slot: "hidden_slot".to_owned() })),
                    _ => Ok(None),
                }
            }
            fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
            fn idea_category_info(&self, slot: &str) -> Result<Option<definitions::IdeaCategory>, String> {
                Ok(Some(definitions::IdeaCategory {
                    token: slot.to_owned(),
                    kind: None,
                    hidden: slot == "hidden_slot",
                    politics_tab: true,
                    slots: Vec::new(),
                }))
            }
            fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> { Ok(None) }
            fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> { Ok(None) }
            fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
            fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<definitions::Goal>, String> { Ok(None) }
            fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> { Ok(None) }
            fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> { Ok(None) }
            fn event(&self, _: &str) -> Result<Option<definitions::Event>, String> { Ok(None) }
            fn digest(&self, hash: &mut Hasher) { hash.update(b"hidden-idea-rank"); }
        }

        let iname = "politics.active-ideas";
        let idecl = crate::decl::written_of(iname).expect("decl");
        let ireg = registration(iname).expect("reg");
        let iinst = ireg.descriptor().instance(ireg.descriptor().defaults());
        let ispecs = ireg.descriptor().columns;
        let ikept: Vec<usize> = (0..ispecs.len()).filter(|&at| kept(idecl, &ispecs[at])).collect();
        let icols: Vec<Column> = ikept.iter().map(|&at| Column::new(ispecs[at].key, ispecs[at].key)).collect();
        let icols_bytes = crate::cells::columns(&icols);
        let mut iforms = RecordedForms::keeping(Facts::default(), |d, _| d.name == iname);
        let ids = iforms.datasets.first_mut().expect("active-ideas dataset");
        let mut iwriter = packed_writer();
        iwriter.begin_run(RunId(0), start(0)).unwrap();
        let (tf, ta) = {
            let (registry, run_w) = iwriter.run_with_forms(RunId(0)).unwrap();
            let mut ft = recording_writer::forms::FormTables::new(registry, run_w);
            RecordedForms::declare(ids, &mut ft);
            (ids.tables[0].0, ids.tables[1].0)
        };
        let icells: Vec<Cell> = ikept.iter().map(|_| Cell::Empty).collect();
        let vis_nk = dataset::keyed::NameKey::List(vec![
            dataset::keyed::NameKey::Code(1),
            dataset::keyed::NameKey::Spelling(Arc::from("idea_vis")),
            dataset::keyed::NameKey::List(vec![dataset::keyed::NameKey::Spelling(Arc::from("visible_slot"))]),
            dataset::keyed::NameKey::Code(0),
            dataset::keyed::NameKey::Code(0),
        ]);
        let hid_nk = dataset::keyed::NameKey::List(vec![
            dataset::keyed::NameKey::Code(1),
            dataset::keyed::NameKey::Spelling(Arc::from("idea_hid")),
            dataset::keyed::NameKey::List(vec![dataset::keyed::NameKey::Spelling(Arc::from("hidden_slot"))]),
            dataset::keyed::NameKey::Code(0),
            dataset::keyed::NameKey::Code(0),
        ]);
        let pv = packed_row("KRR#0/idea_vis", Some(&vis_nk), &icells);
        let ph = packed_row("KRR#0/idea_hid", Some(&hid_nk), &icells);
        let kv = crate::chain::row_id("KRR#0/idea_vis");
        let kh = crate::chain::row_id("KRR#0/idea_hid");

        {
            let r = iwriter.run(RunId(0)).unwrap();
            let a = r.state(ta).unwrap();
            a.standing(Standing::Complete);
            let ar = a.born(ATTR_KEY);
            a.set(ar, ATTR_COLUMNS, recording_format::Cell::bytes(&icols_bytes));
            a.set(ar, ATTR_MISSING, recording_format::Cell::Absent);
            a.set(ar, ATTR_POPULATION, recording_format::Cell::bytes(&pop_bytes));
            a.set(ar, ATTR_LABELS, recording_format::Cell::bytes(&crate::named::labels_bytes(&[])));
            let f = r.state(tf).unwrap();
            f.standing(Standing::Complete);
            let rv = f.born(kv);
            f.set(rv, PACKED_RANK, recording_format::Cell::number(1));
            f.set(rv, PACKED_ROW, recording_format::Cell::bytes(&pv));
            let rh = f.born(kh);
            f.set(rh, PACKED_RANK, recording_format::Cell::number(2));
            f.set(rh, PACKED_ROW, recording_format::Cell::bytes(&ph));
        }
        iwriter.end_hour(RunId(0), 0).unwrap();
        {
            let r = iwriter.run(RunId(0)).unwrap();
            r.state(ta).unwrap().standing(Standing::Complete);
            let f = r.state(tf).unwrap();
            f.standing(Standing::Complete);
            let rh = f.ordinal(kh).unwrap();
            f.set(rh, PACKED_RANK, recording_format::Cell::Absent);
        }
        iwriter.end_hour(RunId(0), 1).unwrap();
        iwriter.finish_run(RunId(0)).unwrap();

        let ireader = recording::Reader::open_with(Arc::new(iwriter.into_sink()), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("ireader");
        let iline = ireader.line(0, &recording::Choices::default()).expect("iline");
        let mut ifacts = taken_up_facts();
        ifacts.definitions = Arc::new(Definitions::with_source(Arc::new(HiddenIdeaDefs)));
        let iread = |hour: i32| {
            let at = reader_at(&ireader, &iline, hour);
            let mut batch = ireader.batch(&generation);
            let ask = crate::back::plan_form(&mut batch, &ireader, &iline, &at, idecl, ireg, &iinst).expect("plan_form");
            let mut answers = batch.run(None);
            ask.take(&mut answers).expect("take")
        };
        let (is0, ic0, _) = iread(0).assemble_with_cache(&ireader, RunId(0), None, &ifacts).expect("hour 0 valid");
        assert_eq!(is0.table.len(), 1, "hidden idea is omitted from visible table");
        let ifresh1 = iread(1).assemble(&ireader, RunId(0), None, &ifacts);
        let iinc1 = iread(1).assemble_incremental(&is0, ic0, 0, &ireader, RunId(0), None, &ifacts);
        assert!(ifresh1.is_err(), "fresh read refuses missing rank on hidden live row");
        assert!(iinc1.is_err(), "incremental read must also refuse missing rank on hidden live row");
    }
}

#[test]
fn backward_seek_steps_hour_only_datasets_and_rebuilds_forward_only_datasets() {
    let plan = Plan::new(vec![RunPlan::new(recorded_hours(6))]);
    let recorded = record(&plan, &covering(11), None, None);
    let reader = recording::Reader::open_with(Arc::new(recorded.bytes), recording::Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let line = reader.line(u64::from(recorded.stretches[0].campaign), &recording::Choices::default()).expect("line");
    let first = recorded.stretches[0].first;
    let run = recorded.stretches[0].run;
    let facts = Facts::default();
    let generation = recording::Generation::new(1);

    let hour_only = Registration::Chain(&dataset::countries::DATASET);
    let hour_before = Registration::Chain(&dataset::holders::DATASET);
    let series_stream = registration("diplomacy.autonomy").expect("diplomacy.autonomy is registered");

    let read = |reg: Registration, kept: Option<crate::back::Followed>, hour: i32| -> (crate::back::Followed, crate::back::Work) {
        let instance = reg.descriptor().instance(reg.descriptor().defaults());
        let at = reader_at(&reader, &line, hour);
        let before = (hour > first).then(|| reader_at(&reader, &line, hour - 1));
        let mut pre = reader.batch(&generation);
        let mut batch = reader.batch(&generation);
        let mut rows = crate::back::Rows::plan(&mut pre, &mut batch, vec![crate::back::Asked { registration: reg, instance, kept }], &facts, run, before.as_ref(), &at);
        let mut work = crate::back::Work::default();
        if rows.has_seeds() {
            let mut pre_answers = pre.run(None);
            rows.seed(&mut pre_answers, &reader, &facts, &mut work).expect("seed");
        }
        let mut answers = batch.run(None);
        let followed = rows.assemble(&mut answers, &reader, &generation, None, &facts, &mut work).map_err(|(why, _)| why).expect("assemble").pop().expect("one followed");
        (followed, work)
    };

    let (kept, _) = read(hour_only, None, first + 3);
    let (kept, fwd) = read(hour_only, Some(kept), first + 4);
    assert_eq!((fwd.stepped, fwd.built), (1, 0), "Seed::Hour steps forward");
    let (_, back) = read(hour_only, Some(kept), first + 2);
    assert_eq!((back.stepped, back.built), (1, 0), "Seed::Hour steps backward without rebuilding");

    let (kept, _) = read(hour_before, None, first + 3);
    let (kept, fwd) = read(hour_before, Some(kept), first + 4);
    assert_eq!((fwd.stepped, fwd.built), (1, 0), "Seed::HourBefore steps forward");
    let (_, back) = read(hour_before, Some(kept), first + 2);
    assert_eq!((back.stepped, back.built), (0, 1), "Seed::HourBefore rebuilds fresh on a backward seek");

    let (kept, _) = read(series_stream, None, first + 3);
    let (kept, fwd) = read(series_stream, Some(kept), first + 4);
    assert_eq!((fwd.stepped, fwd.built), (1, 0), "Series stream steps forward");
    let (_, back) = read(series_stream, Some(kept), first + 2);
    assert_eq!((back.stepped, back.built), (0, 1), "Series stream rebuilds fresh on a backward seek");
}

#[test]
fn a_parent_only_column_keeps_the_decisions_child_layout_released_recordings_hold() {
    use native_politics::feed_logs::{DECISIONS, decision};
    let decl = crate::decl::written_of(DECISIONS.name).expect("the decisions log is written");
    let fields = crate::logs::child_fields(&DECISIONS, decl);
    assert_eq!(fields[decision::PRICE], None, "the price is a parent's display column, never stored on a child");
    assert_eq!((fields.iter().flatten().count(), crate::logs::key_field(&fields)), (14, 14), "a child keeps its fourteen stored cells and its name key after them, as released recordings wrote it");
}

#[test]
fn a_design_that_comes_into_view_after_a_stop_continues_to_the_same_bytes() {
    use dataset::testing::Coverage::{Complete as C, NotRecorded as N, Truncated as T, Unavailable as U};
    let hour = |ops: Vec<Op>, coverage| HourPlan { recorded: true, ops, coverage };
    let hours = vec![
        hour(Vec::new(), [C, C, C, N, C, C, C]),
        hour(vec![Op::Spell { token: 0, literal: 0 }, Op::Spell { token: 0, literal: 2 }], [C, C, C, C, C, C, U]),
        hour(Vec::new(), [C, C, C, C, C, N, C]),
        hour(vec![Op::Total { slot: 2, battalions: Some(Some(13)) }, Op::TwinFactories { slot: 0, military: Some(14) }], [C, N, C, U, C, C, C]),
        hour(vec![Op::Twin { slot: 3, on: true }], [C, C, C, U, C, C, C]),
        hour(Vec::new(), [C, C, N, C, C, T, N]),
        hour(Vec::new(), [C, C, N, T, C, N, C]),
        hour(vec![Op::Factories { slot: 4, military: Some(4) }, Op::SubjectEnds { overlord: 0, subject: 3, after: Some(1) }], [C, N, T, C, C, C, C]),
        hour(Vec::new(), [C, C, C, C, T, C, C]),
        hour(vec![Op::TwinFactories { slot: 0, military: None }], [C; 7]),
        hour(vec![Op::Hold { slot: 0, number: 1 }], [C, C, C, C, C, T, C]),
        hour(vec![Op::Factories { slot: 3, military: Some(19) }, Op::Twin { slot: 4, on: false }], [C; 7]),
    ];
    let plan = Plan { start: 6, begin: Begin::Held, content: None, runs: vec![RunPlan { after: 0, tags: [0, 0, 0], tokens: [0, 0], hours }] };
    stopped_and_loaded(&plan, 9_811_530_407_716_009_950, 8).unwrap_or_else(|why| panic!("{why}"));
}
