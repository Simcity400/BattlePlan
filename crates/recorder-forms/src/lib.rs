pub mod back;
pub mod cache;
pub mod carry;
pub mod cells;
pub mod chain;
pub mod decl;
mod drive;
pub mod engaged;
pub mod logs;
pub mod named;
pub mod rebuild;
mod save;
pub mod streams;
pub mod windows;

#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;

use dataset::{Descriptor, Facts, Identities, Instance, Kind, Names, Registration, Seed as FoldSeed};
use recording_format::{Carry, Class, ColumnKind, FormDecl, FormKind, Hour, Join, RecordingFile, Refresh, RunDir, RunId, Seed, Standing, TableId, TableSpec};
use recording_writer::{BatchTarget, FormTables, Forms, HourIn, RunBegin};
use replay_data::rows::TableId as RecordedTable;
use widget_data::model::{CodecError, Reader as WireReader, Writer as WireWriter};

use crate::back::{ReplayJob, Replayer};
use crate::carry::CarryWriter;
use crate::chain::ChainWriter;
use crate::decl::{Decl, Shape};
use crate::drive::{Driver, Folding, SpillStore};
use crate::logs::{CountsWriter, LogWriter};
use crate::rebuild::batch;
use crate::streams::{HistoryWriter, SeriesWriter};

pub const SERIES: &str = "#series";
pub const TABLE: &str = "#table";
pub const CHILDREN: &str = "#children";
pub const COUNTS: &str = "#counts";

const CORE: &[Registration] = &[Registration::Chain(&dataset::army::DATASET), Registration::Chain(&dataset::factories::DATASET)];

pub fn registration(name: &str) -> Option<Registration> {
    registrations().find(|registration| registration.name() == name)
}

pub fn input_tables() -> Vec<RecordedTable> {
    let mut tables: Vec<RecordedTable> = registrations().flat_map(|r| r.inputs().iter().map(|i| i.table)).collect();
    tables.sort_unstable();
    tables.dedup();
    tables
}

pub fn inline_input_tables() -> Vec<RecordedTable> {
    engagement_fold::fold::tables()
}

pub fn registrations() -> impl Iterator<Item = Registration> {
    [
        CORE,
        native_air::DATASETS,
        native_diplomacy::DATASETS,
        native_economy::DATASETS,
        native_intelligence::DATASETS,
        native_land::DATASETS,
        native_naval::DATASETS,
        native_players::DATASETS,
        native_politics::DATASETS,
        native_production::DATASETS,
        native_production::detail::QUERIES,
        native_research::DATASETS,
        native_wars::DATASETS,
        native_world::DATASETS,
    ]
    .into_iter()
    .flat_map(|datasets| datasets.iter().copied())
}

pub fn instances(descriptor: &'static Descriptor) -> Vec<Instance> {
    let mut chosen: Vec<Vec<(&'static str, &'static str)>> = vec![Vec::new()];
    for param in descriptor.params {
        let choices = if param.choices.is_empty() { std::slice::from_ref(&param.default) } else { param.choices };
        chosen = chosen.into_iter().flat_map(|given| choices.iter().map(move |&choice| given.iter().copied().chain([(param.name, choice)]).collect())).collect();
    }
    chosen.into_iter().filter_map(|given| descriptor.params(given).ok()).map(|params| descriptor.instance(params)).collect()
}

pub fn form_name(instance: &Instance) -> String {
    instance.to_string()
}

fn seed_of(registration: Registration) -> Seed {
    match registration.seed() {
        FoldSeed::BranchStart => Seed::Branch,
        FoldSeed::Hour | FoldSeed::RunStart | FoldSeed::HourBefore => Seed::Run,
    }
}

pub fn kind_of(decl: &Decl, registration: Registration) -> FormKind {
    match registration.streams().filter(|_| !registration.chain()) {
        Some(Kind::Log) => FormKind::Log,
        Some(Kind::History) => FormKind::Spans,
        Some(Kind::Series) => FormKind::Totals,
        None if decl.shape == Shape::Total => FormKind::Totals,
        None => FormKind::Points,
    }
}

pub(crate) enum Writer {
    Chain { chain: Box<ChainWriter>, series: Option<SeriesWriter> },
    Charted(SeriesWriter),
    Series(SeriesWriter),
    History(HistoryWriter),
    Log(LogWriter),
    Counts(CountsWriter),
    Frozen { raw_len: u32, blob: crate::drive::FrozenBlob, source: Option<Arc<dyn recording_format::ReadAt + Send + Sync>> },
    Withheld,
}

#[derive(Default)]
pub(crate) struct Prepared {
    skipped: bool,
    fault: Option<String>,
    changed: bool,
    reseeded: bool,
    rekeyed: Vec<widget_data::model::RowKey>,
    closed: Vec<(i32, u64)>,
    carry_delta: bool,
    carry_full: Option<Option<Vec<(u128, Vec<u8>)>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FreezeMode {
    Probe,
    KeepWarm,
    AlwaysFreeze,
}

const FREEZE_RAW_THRESHOLD: usize = 512 * 1024;
const TIGHT_FREEZE_RAW_THRESHOLD: usize = 256 * 1024;
const WRITER_FREEZE_THRESHOLD: usize = 256 * 1024;
const PRESSURE_MEMORY_BYTES: usize = 520 << 20;
const DEF_SHED_MEMORY_BYTES: usize = 560 << 20;
const WAVE_EMERGENCY_MEMORY_BYTES: usize = 640 << 20;
const FREEZE_REPROBE_BATCHES: u8 = 16;

pub(crate) struct Recorded {
    pub(crate) decl: &'static Decl,
    pub(crate) registration: Registration,
    pub(crate) instance: Instance,
    pub(crate) name: String,
    pub(crate) fold: Folding,
    pub(crate) writer: Writer,
    pub(crate) tables: Vec<(u32, bool)>,
    pub(crate) withheld: Option<String>,
    pub(crate) bytes: Vec<u8>,
    pub(crate) carry: Option<CarryWriter>,
    pub(crate) reseed: bool,
    pub(crate) at_load: Option<AtLoad>,
    pub(crate) idle_hours: u16,
    pub(crate) slept_hours: u16,
    pub(crate) freeze_after: u16,
    pub(crate) freeze_mode: FreezeMode,
    pub(crate) batches_since_probe: u8,
    pub(crate) prepared: Prepared,
}

impl Recorded {
    fn needs_segment_checkpoint(&self) -> bool {
        matches!(self.writer, Writer::Series(_) | Writer::Charted(_) | Writer::History(_) | Writer::Chain { series: Some(_), .. })
    }

    fn has_history_began_last(&self) -> bool {
        matches!(&self.writer, Writer::History(history) if history.has_began_last())
    }

    fn reset_hibernation(&mut self) {
        self.idle_hours = 0;
        self.slept_hours = 0;
        self.freeze_after = 2;
        self.freeze_mode = FreezeMode::Probe;
        self.batches_since_probe = 0;
    }

    fn freeze_writer(&mut self, spill: Option<&Arc<SpillStore>>) {
        if matches!(self.writer, Writer::Charted(_) | Writer::Withheld | Writer::Frozen { .. }) {
            return;
        }
        let mut w = WireWriter::default();
        match &self.writer {
            Writer::Chain { chain, series } => {
                chain.save(&mut w);
                if let Some(series) = series {
                    series.save(&mut w);
                }
            }
            Writer::Series(series) => series.save(&mut w),
            Writer::History(history) => history.save(&mut w),
            Writer::Log(log) => log.save(&mut w),
            Writer::Counts(counts) => counts.save(&mut w),
            Writer::Charted(_) | Writer::Frozen { .. } | Writer::Withheld => return,
        }
        if w.bytes.len() < WRITER_FREEZE_THRESHOLD {
            return;
        }
        let Ok(raw_len) = u32::try_from(w.bytes.len()) else {
            return;
        };
        let Some(compressed) = recording_format::codec::zstd_compress_fast(&w.bytes) else {
            return;
        };
        drop(w);
        let blob = crate::drive::FrozenBlob::store(compressed, spill);
        let source = match &self.writer {
            Writer::Log(log) => log.source(),
            _ => None,
        };
        self.writer = Writer::Frozen { raw_len, blob, source };
    }

    fn thaw_writer(&mut self, committed: Option<&RecordingFile>) -> Result<(), String> {
        let Writer::Frozen { raw_len, blob, source } = &self.writer else {
            return Ok(());
        };
        let raw = blob.decompress(*raw_len)?;
        let mut r = WireReader::new(&raw);
        let mut writer = RecordedForms::writer(self);
        match &mut writer {
            Writer::Chain { chain, series } => {
                chain.load(&mut r).map_err(|why| format!("frozen chain writer does not read: {why:?}"))?;
                if let Some(series) = series {
                    series.load(&mut r).map_err(|why| format!("frozen chain series writer does not read: {why:?}"))?;
                }
            }
            Writer::Series(series) => series.load(&mut r).map_err(|why| format!("frozen series writer does not read: {why:?}"))?,
            Writer::History(history) => history.load(&mut r).map_err(|why| format!("frozen history writer does not read: {why:?}"))?,
            Writer::Log(log) => {
                log.load(&mut r).map_err(|why| format!("frozen log writer does not read: {why:?}"))?;
                if let Some(file) = committed {
                    log.reopen(file)?;
                } else if let Some(source) = source {
                    log.attach(Arc::clone(source));
                }
            }
            Writer::Counts(counts) => counts.load(&mut r).map_err(|why| format!("frozen counts writer does not read: {why:?}"))?,
            Writer::Charted(_) | Writer::Frozen { .. } | Writer::Withheld => {}
        }
        self.writer = writer;
        Ok(())
    }
}

pub(crate) struct AtLoad {
    fold: Folding,
    parent: branch_links::Counters,
}

pub struct RecordedForms {
    facts: Facts,
    datasets: Vec<Recorded>,
    driver: Driver,
    engaged: engaged::EngagedForm,
    last: Option<Hour>,
    resumed: bool,
    current_run: Option<RunId>,
    last_ended: Option<(RunId, Hour)>,
    cached_reader: Option<recording::Reader>,
    spill: Option<Arc<SpillStore>>,
    finalizing: bool,
}

fn decl_form(tables: &mut FormTables<'_>, name: String, kind: FormKind, carry: Carry, seed: Seed, version: u32) -> recording_format::FormId {
    let carry_table = carry == Carry::None && seed == Seed::Branch;
    tables.form(FormDecl::derived(name, kind, carry, seed, carry_table, version))
}

pub fn carried(decl: &Decl, registration: Registration) -> bool {
    decl.not_live.is_none() && decl.carry == Carry::None && seed_of(registration) == Seed::Branch
}

fn state_spec(table: TableId, fields: &[(ColumnKind, Class)]) -> TableSpec {
    TableSpec::state(table, Refresh::Hourly, false, fields)
}

impl RecordedForms {
    pub fn new(facts: Facts) -> RecordedForms {
        RecordedForms::keeping(facts, |_, _| true)
    }

    fn keeping(facts: Facts, keep: impl Fn(&'static Decl, Registration) -> bool) -> RecordedForms {
        let facts = Facts { names: Arc::new(Names::default()), identities: Arc::new(Identities::default()), ..facts };
        let mut datasets = Vec::new();
        for decl in decl::written() {
            let Some(registration) = registration(decl.name).filter(|&registration| keep(decl, registration)) else { continue };
            for instance in instances(registration.descriptor()) {
                datasets.push(Recorded {
                    decl,
                    registration,
                    name: form_name(&instance),
                    instance,
                    fold: Folding::Off,
                    writer: Writer::Withheld,
                    tables: Vec::new(),
                    withheld: decl.not_live.map(str::to_owned),
                    bytes: Vec::new(),
                    carry: None,
                    reseed: false,
                    at_load: None,
                    idle_hours: 0,
                    slept_hours: 0,
                    freeze_after: 2,
                    freeze_mode: FreezeMode::Probe,
                    batches_since_probe: 0,
                    prepared: Prepared::default(),
                });
            }
        }
        let mut even = Vec::with_capacity(datasets.len().div_ceil(2));
        let mut odd = Vec::with_capacity(datasets.len() / 2);
        for (i, dataset) in datasets.into_iter().enumerate() {
            if i % 2 == 0 {
                even.push(dataset);
            } else {
                odd.push(dataset);
            }
        }
        even.extend(odd);
        let datasets = even;
        let registrations: Vec<Registration> = datasets.iter().map(|dataset| dataset.registration).collect();
        let driver = Driver::new(&registrations, &facts);
        RecordedForms {
            facts,
            datasets,
            driver,
            engaged: engaged::EngagedForm::default(),
            last: None,
            resumed: false,
            current_run: None,
            last_ended: None,
            cached_reader: None,
            spill: None,
            finalizing: false,
        }
    }

    pub fn keyed_tables(&self) -> Vec<RecordedTable> {
        self.driver.keyed().collect()
    }

    pub fn written(&self) -> impl Iterator<Item = &str> + '_ {
        self.datasets.iter().filter(|dataset| dataset.decl.not_live.is_none()).map(|dataset| dataset.name.as_str())
    }

    fn writer(dataset: &Recorded) -> Writer {
        let (decl, registration) = (dataset.decl, dataset.registration);
        let descriptor = registration.descriptor();
        let index = |at: usize| dataset.tables.get(at).map(|&(index, _)| index);
        if decl.not_live.is_some() {
            return Writer::Withheld;
        }
        if decl.shape == Shape::Counts {
            return index(0).map_or(Writer::Withheld, |table| Writer::Counts(CountsWriter::new(table, decl)));
        }
        if decl.shape == Shape::Series {
            return index(0).map_or(Writer::Withheld, |table| Writer::Charted(SeriesWriter::new(table)));
        }
        match (kind_of(decl, registration), index(0)) {
            (_, None) => Writer::Withheld,
            (kind @ (FormKind::Totals | FormKind::Points), Some(cells)) if registration.chain() => {
                let chain = Box::new(ChainWriter::new(cells, index(1).unwrap_or(cells), kind == FormKind::Totals, descriptor, decl));
                Writer::Chain { chain, series: index(2).map(SeriesWriter::new) }
            }
            (FormKind::Totals | FormKind::Points, Some(table)) => Writer::Series(SeriesWriter::new(table)),
            (FormKind::Spans, Some(table)) => Writer::History(HistoryWriter::new(table)),
            (FormKind::Log, Some(table)) => Writer::Log(LogWriter::new(table, index(1).unwrap_or(table), descriptor, decl).counted(index(2).filter(|_| logs::indexed(descriptor)))),
        }
    }

    pub(crate) fn declare(dataset: &mut Recorded, tables: &mut FormTables<'_>) {
        let (decl, registration, name) = (dataset.decl, dataset.registration, dataset.name.clone());
        let carry = decl.carry;
        let seed = seed_of(registration);
        let kind = kind_of(decl, registration);
        let descriptor = registration.descriptor();
        let version = descriptor.version;
        if decl.shape == Shape::Counts {
            let counts_form = decl_form(tables, format!("{name}{COUNTS}"), FormKind::Totals, Carry::Local, Seed::Run, version);
            dataset.tables = vec![(tables.declare(state_spec(TableId::Form(counts_form), &[(ColumnKind::Number, Class::Rare)])), false)];
            dataset.writer = Self::writer(dataset);
            dataset.carry = None;
            return;
        }
        if decl.shape == Shape::Series {
            let series_form = decl_form(tables, format!("{name}{SERIES}"), FormKind::Totals, carry, seed, version);
            dataset.tables = vec![(tables.declare(streams::series_spec(TableId::Form(series_form))), false)];
            dataset.writer = Self::writer(dataset);
            dataset.carry = None;
            return;
        }
        let form = decl_form(tables, name.clone(), kind, carry, seed, version);
        dataset.tables = if decl.not_live.is_some() {
            vec![(tables.declare(state_spec(TableId::Form(form), &[(ColumnKind::Bytes, Class::Rare)])), false)]
        } else {
            match kind {
                FormKind::Totals | FormKind::Points if registration.chain() => {
                    let cells = if kind == FormKind::Totals {
                        tables.declare(recording_format::forms::totals_spec(TableId::Form(form), &[Class::Hourly]))
                    } else {
                        tables.declare(state_spec(TableId::Form(form), &[(ColumnKind::Number, Class::Rare), (ColumnKind::Bytes, Class::Rare)]))
                    };
                    let attrs_form = decl_form(tables, format!("{name}{TABLE}"), FormKind::Points, carry, seed, version);
                    let attrs = tables.declare(state_spec(TableId::Form(attrs_form), &[(ColumnKind::Bytes, Class::Rare); 4]));
                    let mut held = vec![(cells, false), (attrs, false)];
                    if registration.streams().is_some() {
                        let series_form = decl_form(tables, format!("{name}{SERIES}"), FormKind::Totals, carry, seed, version);
                        held.push((tables.declare(streams::series_spec(TableId::Form(series_form))), false));
                    }
                    held
                }
                FormKind::Totals | FormKind::Points => vec![(tables.declare(streams::series_spec(TableId::Form(form))), false)],
                FormKind::Spans => vec![(tables.declare(recording_format::forms::spans_spec(TableId::Form(form), &[(ColumnKind::Number, Class::Rare); 3])), false)],
                FormKind::Log => {
                    let fields = logs::fields(descriptor, decl);
                    let index = tables.declare(TableSpec::log(TableId::Form(form), &logs::kinds(&fields, logs::keyed(decl))));
                    let children_form = decl_form(tables, format!("{name}{CHILDREN}"), FormKind::Log, carry, seed, version);
                    let children = tables.declare(TableSpec::log(TableId::Form(children_form), &logs::child_kinds(&logs::child_fields(descriptor, decl), logs::names_children(decl))));
                    let mut held = vec![(index, true), (children, true)];
                    if logs::indexed(descriptor) {
                        let counts_form = decl_form(tables, format!("{name}{COUNTS}"), FormKind::Totals, Carry::Local, Seed::Run, version);
                        held.push((tables.declare(state_spec(TableId::Form(counts_form), &[(ColumnKind::Number, Class::Rare)])), false));
                    }
                    held
                }
            }
        };
        dataset.writer = Self::writer(dataset);
        dataset.carry = carried(decl, registration).then(|| CarryWriter::new(tables.declare(state_spec(TableId::Carry(form), &[(ColumnKind::Bytes, Class::Rare)]))));
    }

    pub(crate) fn withhold(dataset: &mut Recorded, tables: &mut FormTables<'_>, why: &str) {
        let reason = tables.intern(why);
        for &(index, log) in &dataset.tables {
            if log {
                tables.log(index).standing(Standing::Withheld(reason));
            } else {
                tables.state(index).standing(Standing::Withheld(reason));
            }
        }
        dataset.fold = Folding::Off;
        dataset.writer = Writer::Withheld;
        dataset.withheld = Some(why.to_owned());
        dataset.reset_hibernation();
    }

    pub(crate) fn series_name(dataset: &Recorded) -> Option<String> {
        match &dataset.writer {
            Writer::Series(_) => Some(dataset.name.clone()),
            Writer::Chain { series: Some(_), .. } | Writer::Charted(_) => Some(format!("{}{SERIES}", dataset.name)),
            Writer::Chain { series: None, .. } | Writer::History(_) | Writer::Log(_) | Writer::Counts(_) | Writer::Frozen { .. } | Writer::Withheld => None,
        }
    }

    pub(crate) fn prepare_at_load(dataset: &Recorded, (file, parent): (&RecordingFile, &Replayer), first: Hour, read: Hour, facts: &Facts) -> Option<AtLoad> {
        let through = parent.dir().through;
        if through != first || read == first || !dataset.fold.takes_up_load_hour() {
            return None;
        }
        let counters = branch_links::run_counters(file, parent.dir(), first)?;
        let (handed, hour) = carry::parent_records_at(file, parent.dir(), &dataset.name, dataset.fold.reach(), first).ok()?;
        let mut fold = Folding::open(dataset.registration, &dataset.instance, facts);
        match handed {
            carry::Handed::Whole(records) => fold.import(&records).ok()?,
            carry::Handed::Kept(kept) => {
                fold.import_kept(&kept.records).ok()?;
                parent.replay_batch(facts, vec![ReplayJob { registration: dataset.registration, fold: &mut fold, from: kept.from, through: hour }]).ok()?;
            }
        }
        fold.joined(dataset::fold::Seam { last: through, first, handed: hour });
        Some(AtLoad { fold, parent: counters })
    }

    pub(crate) fn take_up_at_load(dataset: &mut Recorded, seen: Option<branch_links::Counters>) {
        if let Some(at) = dataset.at_load.take()
            && seen.is_some_and(|seen| branch_links::follows(&at.parent, &seen))
        {
            dataset.fold = at.fold;
        }
    }

    fn first_hour(&mut self, hour: &HourIn<'_>) {
        if hour.first {
            let seen = branch_links::store_counters(hour.store);
            for dataset in &mut self.datasets {
                Self::take_up_at_load(dataset, seen);
            }
        }
    }

    fn join_parent(dataset: &mut Recorded, (file, parent): (&RecordingFile, &Replayer), first: Hour, read: Hour, facts: &Facts, spill: Option<&Arc<SpillStore>>) {
        dataset.fold.joined(dataset::fold::Seam { last: parent.dir().through, first, handed: read });
        dataset.at_load = Self::prepare_at_load(dataset, (file, parent), first, read, facts);
        for hour in carry::gaps(read, first) {
            dataset.fold.gap(hour);
        }
        dataset.fold.force_freeze_into(spill);
    }

    fn inherit_log(dataset: &mut Recorded, tables: &mut FormTables<'_>, file: &RecordingFile, reader: &recording::Reader, join: &Join, read: Hour) -> Result<(), String> {
        let form = carry::parent_form(reader, &dataset.name)?;
        let (carry, seed) = (dataset.decl.carry, seed_of(dataset.registration));
        let amended = decl_form(tables, format!("{}{}", dataset.name, recording::AMENDED), FormKind::Log, carry, seed, dataset.registration.descriptor().version);
        let fields = logs::fields(dataset.registration.descriptor(), dataset.decl);
        let table = tables.declare(TableSpec::log(TableId::Form(amended), &logs::amended_kinds(&fields, logs::keyed(dataset.decl))));
        dataset.tables.push((table, true));
        if let Writer::Log(log) = &mut dataset.writer {
            log.inherit(file.read_at(), logs::Inherited { parent: join.parent, read, form, table });
        }
        Ok(())
    }

    pub(crate) fn inherit_non_series(dataset: &mut Recorded, tables: &mut FormTables<'_>, (file, parent): (&RecordingFile, &Replayer), join: &Join, read: Hour, first: Hour) -> Result<(), String> {
        match &mut dataset.writer {
            Writer::History(history) => {
                if carry::gaps(read, first).is_empty() {
                    history.carry_spans(carry::parent_spans(file, parent.dir(), &dataset.name, read)?);
                }
            }
            Writer::Log(_) => Self::inherit_log(dataset, tables, file, &parent.opened().0, join, read)?,
            Writer::Series(_) | Writer::Chain { .. } | Writer::Charted(_) | Writer::Counts(_) | Writer::Frozen { .. } | Writer::Withheld => {}
        }
        Ok(())
    }

    pub(crate) fn inherit_series(
        dataset: &mut Recorded,
        tables: &mut FormTables<'_>,
        series_name: &str,
        read: Hour,
        first: Hour,
        lines: (std::collections::BTreeMap<u64, dataset::stream::Reading>, Option<dataset::stream::Dark>),
    ) {
        let gaps = carry::gaps(read, first);
        let (carry, seed) = (dataset.decl.carry, seed_of(dataset.registration));
        let gone = decl_form(tables, format!("{series_name}{}", recording::GONE), FormKind::Points, carry, seed, dataset.registration.descriptor().version);
        let table = tables.declare(state_spec(TableId::Form(gone), &[(ColumnKind::Number, Class::Rare)]));
        dataset.tables.push((table, false));
        let inherited = streams::Inherited { lines: lines.0, dark: lines.1, read, gap: (!gaps.is_empty()).then_some(gaps.start), gone: table };
        match &mut dataset.writer {
            Writer::Series(series) | Writer::Chain { series: Some(series), .. } | Writer::Charted(series) => series.inherit(inherited),
            Writer::Chain { series: None, .. } | Writer::History(_) | Writer::Log(_) | Writer::Counts(_) | Writer::Frozen { .. } | Writer::Withheld => {}
        }
    }

    pub(crate) fn inherit_history_in_memory(dataset: &mut Recorded, read: Hour, first: Hour, spans: std::collections::HashMap<u64, (Hour, u64, i64, bool)>) {
        if carry::gaps(read, first).is_empty()
            && let Writer::History(history) = &mut dataset.writer
        {
            history.carry_spans(spans);
        }
    }

    pub(crate) fn inherit_log_in_memory(dataset: &mut Recorded, tables: &mut FormTables<'_>, parent: recording_format::RunId, read: Hour, known: logs::KnownLogs) {
        if !matches!(dataset.writer, Writer::Log(_)) {
            return;
        }
        let (carry, seed) = (dataset.decl.carry, seed_of(dataset.registration));
        let amended = decl_form(tables, format!("{}{}", dataset.name, recording::AMENDED), FormKind::Log, carry, seed, dataset.registration.descriptor().version);
        let fields = logs::fields(dataset.registration.descriptor(), dataset.decl);
        let table = tables.declare(TableSpec::log(TableId::Form(amended), &logs::amended_kinds(&fields, logs::keyed(dataset.decl))));
        dataset.tables.push((table, true));
        if let Writer::Log(log) = &mut dataset.writer {
            log.inherit_known(parent, read, table, known);
        }
    }

    pub(crate) fn end(dataset: &mut Recorded, tables: &mut FormTables<'_>, last: Hour) -> io::Result<()> {
        if dataset.withheld.is_some() {
            return Ok(());
        }
        let Recorded { fold, writer, bytes, carry, .. } = &mut *dataset;
        let (Folding::Stream(stream), Writer::Log(log)) = (&mut *fold, writer) else { return Ok(()) };
        if !stream.ended(last) {
            return Ok(());
        }
        bytes.clear();
        stream.take(bytes);
        log.hour(tables, last, bytes, stream.keys_mut().map(|keys| &*keys))?;
        stream.closed(&mut |born: i32, id: u64| log.close(born, id));
        if let Some(carry) = carry {
            let kept = carry.kept();
            if !carry.apply_changed(tables, |put| if kept { fold.changed_kept_with(put) } else { fold.changed_with(put) }) {
                carry.hour(tables, if kept { fold.kept() } else { fold.records() });
            }
        }
        Ok(())
    }

    pub(crate) fn prepare_step(dataset: &mut Recorded, hour: Hour, first: bool, resumed: bool) {
        let Recorded { fold, writer, bytes, decl, reseed, carry, prepared, .. } = &mut *dataset;
        prepared.fault = None;
        prepared.changed = false;
        prepared.reseeded = false;
        prepared.rekeyed.clear();
        prepared.closed.clear();
        prepared.carry_delta = false;
        prepared.carry_full = None;
        match (&mut *fold, writer) {
            (Folding::Chain(chain_fold), Writer::Charted(_)) => {
                chain_fold.settle();
                if first || hour.rem_euclid(24) == 23 {
                    chain_fold.settle_day();
                }
                let fault = chain_fold.fault().map(str::to_owned);
                match (fault, chain_fold.series()) {
                    (Some(why), _) => prepared.fault = Some(format!("{} stopped at hour {hour}: {why}", decl.name)),
                    (None, Some(out)) => {
                        bytes.clear();
                        out.take(bytes);
                        if first || std::mem::take(reseed) {
                            bytes.clear();
                            out.seed(bytes);
                            prepared.reseeded = true;
                        }
                    }
                    (None, None) => prepared.fault = Some(format!("{} stopped at hour {hour}: its fold charts no series", decl.name)),
                }
            }
            (Folding::Chain(chain_fold), Writer::Chain { chain, series }) => {
                let reseeded = std::mem::take(reseed);
                prepared.reseeded = reseeded;
                prepared.changed = chain_fold.take_changed(chain.delta_buf());
                match chain_fold.fault() {
                    Some(why) => prepared.fault = Some(format!("{} stopped at hour {hour}: {why}", decl.name)),
                    None => {
                        if first || hour.rem_euclid(24) == 23 {
                            chain_fold.settle_day();
                        }
                        if let Some(keys) = chain_fold.keys_mut() {
                            prepared.rekeyed = keys.take_changed();
                        }
                        if series.is_some() && let Some(out) = chain_fold.series() {
                            bytes.clear();
                            out.take(bytes);
                            if first || reseeded {
                                bytes.clear();
                                out.seed(bytes);
                            }
                        }
                    }
                }
            }
            (Folding::Stream(stream), writer) => {
                bytes.clear();
                stream.take(bytes);
                let reseeded = std::mem::take(reseed);
                prepared.reseeded = reseeded;
                if first || reseeded {
                    bytes.clear();
                    stream.seed(bytes);
                }
                if matches!(writer, Writer::Log(_) | Writer::Counts(_)) {
                    stream.closed(&mut |born: i32, id: u64| prepared.closed.push((born, id)));
                }
            }
            _ => {}
        }
        if prepared.fault.is_none()
            && let Some(carry) = carry
            && !matches!(fold, Folding::Off)
        {
            let kept = carry.kept();
            let applied = !first && !resumed && carry.prepare_changed(|put| if kept { fold.changed_kept_with(put) } else { fold.changed_with(put) });
            if applied {
                prepared.carry_delta = true;
            } else {
                if first || resumed {
                    let _ = if kept { fold.changed_kept_with(&mut |_, _| {}) } else { fold.changed_with(&mut |_, _| {}) };
                }
                prepared.carry_full = Some(if kept { fold.kept() } else { fold.records() });
            }
        }
    }

    pub(crate) fn commit_prepared(dataset: &mut Recorded, tables: &mut FormTables<'_>, hour: Hour, first: bool) -> io::Result<()> {
        if dataset.prepared.skipped {
            return Ok(());
        }
        let Recorded { fold, writer, bytes, name, decl, prepared, carry, .. } = &mut *dataset;
        let mut fault = prepared.fault.take();
        if fault.is_none() {
            fault = match (&mut *fold, writer) {
                (Folding::Chain(_), Writer::Charted(series)) => {
                    if prepared.reseeded {
                        series.restart();
                    }
                    series.hour(tables, hour, bytes, name)?;
                    None
                }
                (Folding::Chain(chain_fold), Writer::Chain { chain, series }) => {
                    let keys = chain_fold.keys().map(|keyed| chain::Keys { keyed, changed: &prepared.rekeyed });
                    let labels = || chain_fold.labels();
                    chain.hour(tables, chain_fold.shown_view(), keys, &labels, prepared.changed, first)?;
                    if let Some(series) = series.as_mut() {
                        if prepared.reseeded {
                            series.restart();
                        }
                        series.hour(tables, hour, bytes, name)?;
                    }
                    chain.fault().map(|why| format!("{} stopped at hour {hour}: {why}", decl.name))
                }
                (Folding::Stream(stream), writer) => {
                    if let (true, Writer::Series(series)) = (prepared.reseeded, &mut *writer) {
                        series.restart();
                    }
                    match writer {
                        Writer::Series(series) => series.hour(tables, hour, bytes, name)?,
                        Writer::History(history) => history.hour(tables, hour, bytes, name)?,
                        Writer::Log(log) => {
                            log.hour(tables, hour, bytes, stream.keys_mut().map(|keys| &*keys))?;
                            for &(born, id) in &prepared.closed {
                                log.close(born, id);
                            }
                        }
                        Writer::Counts(counts) => {
                            counts.hour(tables, hour, bytes)?;
                            for &(born, id) in &prepared.closed {
                                counts.close(born, id);
                            }
                        }
                        Writer::Chain { .. } | Writer::Charted(_) | Writer::Frozen { .. } | Writer::Withheld => {}
                    }
                    None
                }
                _ => None,
            };
        }
        if let Some(why) = fault {
            Self::withhold(dataset, tables, &why);
            return Ok(());
        }
        if let Some(carry) = carry
            && !matches!(fold, Folding::Off)
        {
            if prepared.carry_delta {
                carry.commit_changed(tables);
            } else if let Some(records) = prepared.carry_full.take() {
                carry.hour(tables, records);
            }
        }
        Ok(())
    }

    pub(crate) fn write(dataset: &mut Recorded, tables: &mut FormTables<'_>, hour: Hour, first: bool) -> io::Result<()> {
        let Recorded { fold, writer, bytes, name, decl, reseed, .. } = &mut *dataset;
        let fault = match (fold, writer) {
            (Folding::Chain(fold), Writer::Charted(series)) => {
                fold.settle();
                if first || hour.rem_euclid(24) == 23 {
                    fold.settle_day();
                }
                let fault = fold.fault().map(str::to_owned);
                match (fault, fold.series()) {
                    (Some(why), _) => Some(format!("{} stopped at hour {hour}: {why}", decl.name)),
                    (None, Some(out)) => {
                        bytes.clear();
                        out.take(bytes);
                        if first || std::mem::take(reseed) {
                            bytes.clear();
                            out.seed(bytes);
                            series.restart();
                        }
                        series.hour(tables, hour, bytes, name)?;
                        None
                    }
                    (None, None) => Some(format!("{} stopped at hour {hour}: its fold charts no series", decl.name)),
                }
            }
            (Folding::Chain(fold), Writer::Chain { chain, series }) => {
                let reseeded = std::mem::take(reseed);
                let changed = fold.take_changed(chain.delta_buf());
                match fold.fault() {
                    Some(why) => Some(format!("{} stopped at hour {hour}: {why}", decl.name)),
                    None => {
                        if first || hour.rem_euclid(24) == 23 {
                            fold.settle_day();
                        }
                        let rekeyed = fold.keys_mut().map(dataset::keyed::Keyed::take_changed).unwrap_or_default();
                        let keys = fold.keys().map(|keyed| chain::Keys { keyed, changed: &rekeyed });
                        let labels = || fold.labels();
                        chain.hour(tables, fold.shown_view(), keys, &labels, changed, first)?;
                        if let (Some(series), Some(out)) = (series.as_mut(), fold.series()) {
                            bytes.clear();
                            out.take(bytes);
                            if first || reseeded {
                                bytes.clear();
                                out.seed(bytes);
                            }
                            if reseeded {
                                series.restart();
                            }
                            series.hour(tables, hour, bytes, name)?;
                        }
                        chain.fault().map(|why| format!("{} stopped at hour {hour}: {why}", decl.name))
                    }
                }
            }
            (Folding::Stream(stream), writer) => {
                bytes.clear();
                stream.take(bytes);
                let reseeded = std::mem::take(reseed);
                if first || reseeded {
                    bytes.clear();
                    stream.seed(bytes);
                }
                if let (true, Writer::Series(series)) = (reseeded, &mut *writer) {
                    series.restart();
                }
                match writer {
                    Writer::Series(series) => series.hour(tables, hour, bytes, name)?,
                    Writer::History(history) => history.hour(tables, hour, bytes, name)?,
                    Writer::Log(log) => {
                        log.hour(tables, hour, bytes, stream.keys_mut().map(|keys| &*keys))?;
                        stream.closed(&mut |born: i32, id: u64| log.close(born, id));
                    }
                    Writer::Counts(counts) => {
                        counts.hour(tables, hour, bytes)?;
                        stream.closed(&mut |born: i32, id: u64| counts.close(born, id));
                    }
                    Writer::Chain { .. } | Writer::Charted(_) | Writer::Frozen { .. } | Writer::Withheld => {}
                }
                None
            }
            _ => None,
        };
        if let Some(why) = fault {
            Self::withhold(dataset, tables, &why);
        }
        Ok(())
    }
}

impl Forms for RecordedForms {
    fn begin_run(&mut self, begin: &RunBegin<'_>, tables: &mut FormTables<'_>) -> io::Result<()> {
        self.driver.begin_run();
        self.last = None;
        self.current_run = Some(begin.run);
        let prev_ended = self.last_ended.take();
        let facts = &self.facts;
        let direct_parent = match (&begin.start.join, begin.committed) {
            (Some(join), Some(file)) if join.carried => prev_ended
                .filter(|&(prev, read)| prev == join.parent && read + 1 == join.hour)
                .map(|(_, read)| (join, file, read)),
            _ => None,
        };
        if let Some((join, file, read)) = direct_parent {
            let gaps = carry::gaps(read, begin.start.first);
            let mut log_opened: Option<Result<(recording::Reader, recording::Line), String>> = None;
            if self.spill.is_none() {
                self.spill = SpillStore::new().ok().map(Arc::new);
            }
            let spill = self.spill.clone();
            for dataset in &mut self.datasets {
                if let Some(why) = dataset.decl.not_live {
                    Self::declare(dataset, tables);
                    Self::withhold(dataset, tables, why);
                    continue;
                }
                let is_carried = carried(dataset.decl, dataset.registration);
                let was_blind = dataset.carry.as_ref().is_some_and(CarryWriter::is_blind);
                let keep_in_memory = is_carried
                    && dataset.withheld.is_none()
                    && !matches!(dataset.fold, Folding::Off)
                    && !was_blind;
                if keep_in_memory {
                    dataset.thaw_writer(Some(file)).map_err(save::invalid)?;
                }
                let series_snap = if keep_in_memory {
                    match &dataset.writer {
                        Writer::Series(series) | Writer::Chain { series: Some(series), .. } | Writer::Charted(series) => Some(series.snapshot_lines()),
                        _ => None,
                    }
                } else {
                    None
                };
                let history_snap = if keep_in_memory && gaps.is_empty() {
                    match &dataset.writer {
                        Writer::History(history) => Some(history.snapshot_spans()),
                        _ => None,
                    }
                } else {
                    None
                };
                Self::declare(dataset, tables);
                dataset.withheld = None;
                dataset.at_load = None;
                dataset.reset_hibernation();
                if keep_in_memory {
                    dataset.reseed = true;
                    let mut outcome = if dataset.fold.is_frozen() {
                        dataset.fold.thaw(dataset.registration, &dataset.instance, facts, None)
                    } else {
                        Ok(())
                    };
                    if outcome.is_ok() {
                        if let Some(carry) = dataset.carry.as_mut() {
                            carry.reaches(dataset.fold.reach());
                        }
                        dataset.fold.joined(dataset::fold::Seam { last: read, first: begin.start.first, handed: read });
                        for hour in gaps.clone() {
                            dataset.fold.gap(hour);
                        }
                    }
                    if outcome.is_ok()
                        && let (Some(series_name), Some(snap)) = (Self::series_name(dataset), series_snap)
                    {
                        Self::inherit_series(dataset, tables, &series_name, read, begin.start.first, snap);
                    } else if outcome.is_ok() {
                        match &mut dataset.writer {
                            Writer::History(history) => {
                                if let Some(spans) = history_snap {
                                    history.carry_spans(spans);
                                }
                            }
                            Writer::Log(_) => {
                                let opened = log_opened.get_or_insert_with(|| {
                                    let res = logs::opened_cached(self.cached_reader.as_ref(), file, join.parent);
                                    if let Ok((reader, _)) = &res {
                                        self.cached_reader = Some(reader.clone());
                                    }
                                    res
                                });
                                outcome = match opened {
                                    Ok((reader, _)) => Self::inherit_log(dataset, tables, file, reader, join, read),
                                    Err(why) => Err(why.clone()),
                                };
                            }
                            _ => {}
                        }
                    }
                    if outcome.is_err() {
                        dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                        dataset.reseed = false;
                    }
                    if let Some(carry) = &dataset.carry {
                        carry.seeded(tables, outcome);
                    }
                    dataset.fold.force_freeze_into(spill.as_ref());
                } else {
                    dataset.reseed = false;
                    dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                    if let Some(carry) = dataset.carry.as_mut() {
                        carry.reaches(dataset.fold.reach());
                        let outcome = if is_carried { Err(carry::NO_STATE.to_owned()) } else { Ok(()) };
                        carry.seeded(tables, outcome);
                    }
                }
            }
            if let Some(Ok((reader, _))) = log_opened.take() {
                reader.release_inactive_caches();
            }
            self.cached_reader = None;
            self.facts.definitions.shed_caches(true);
            self.engaged.begin_run(begin, tables);
            return Ok(());
        }
        let mut carried_indices: Vec<usize> = Vec::new();
        for (idx, dataset) in self.datasets.iter_mut().enumerate() {
            Self::declare(dataset, tables);
            if let Some(why) = dataset.decl.not_live {
                Self::withhold(dataset, tables, why);
                continue;
            }
            dataset.withheld = None;
            dataset.reseed = false;
            dataset.at_load = None;
            dataset.reset_hibernation();
            dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
            let Some(carry) = dataset.carry.as_mut() else { continue };
            carry.reaches(dataset.fold.reach());
            carried_indices.push(idx);
        }
        match (&begin.start.join, begin.committed) {
            (None, _) => {
                for idx in carried_indices {
                    if let Some(carry) = &self.datasets[idx].carry {
                        carry.seeded(tables, Ok(()));
                    }
                }
            }
            (Some(join), Some(file)) if join.carried => match Replayer::open_cached(self.cached_reader.as_ref(), file, join.parent) {
                Err(why) => {
                    for idx in carried_indices {
                        if let Some(carry) = &self.datasets[idx].carry {
                            carry.seeded(tables, Err(why.clone()));
                        }
                    }
                }
                Ok(parent) => {
                    let spill = SpillStore::new().ok().map(Arc::new);
                    let mut asks: Vec<(usize, String, Option<u32>)> = carried_indices
                        .iter()
                        .map(|&idx| (idx, self.datasets[idx].name.clone(), self.datasets[idx].fold.reach()))
                        .collect();
                    let mut outcomes: Vec<Option<Result<Hour, String>>> = vec![None; self.datasets.len()];
                    let mut kept_spans: Vec<(usize, Hour, Hour)> = Vec::new();
                    while !asks.is_empty() {
                        let take = asks.len().min(2);
                        let batch: Vec<_> = asks.drain(..take).collect();
                        let read_results: Vec<(usize, Result<(carry::Handed, Hour), String>)> = parent
                            .reader()
                            .spread(batch, |(idx, name, reach)| (idx, carry::parent_records(file, parent.dir(), join, &name, reach)));
                        for (idx, result) in read_results {
                            match result {
                                Err(why) => outcomes[idx] = Some(Err(why)),
                                Ok((carry::Handed::Whole(records), read)) => {
                                    let res = self.datasets[idx].fold.import(&records).map(|()| read);
                                    drop(records);
                                    if let Ok(read) = res {
                                        let dataset = &mut self.datasets[idx];
                                        Self::join_parent(dataset, (file, &parent), begin.start.first, read, facts, spill.as_ref());
                                    }
                                    outcomes[idx] = Some(res);
                                }
                                Ok((carry::Handed::Kept(kept), read)) => match self.datasets[idx].fold.import_kept(&kept.records) {
                                    Ok(()) => {
                                        outcomes[idx] = Some(Ok(read));
                                        kept_spans.push((idx, kept.from, read));
                                    }
                                    Err(why) => outcomes[idx] = Some(Err(why)),
                                },
                            }
                        }
                        engine_allocation::collect_now();
                    }
                    if !kept_spans.is_empty() {
                        kept_spans.sort_unstable_by_key(|&(idx, _, _)| idx);
                        for chunk in kept_spans.chunks(2) {
                            let span_map: std::collections::HashMap<usize, (Hour, Hour)> =
                                chunk.iter().map(|&(idx, from, through)| (idx, (from, through))).collect();
                            let replay_jobs: Vec<ReplayJob<'_>> = self
                                .datasets
                                .iter_mut()
                                .enumerate()
                                .filter_map(|(idx, dataset)| {
                                    let &(from, through) = span_map.get(&idx)?;
                                    Some(ReplayJob { registration: dataset.registration, fold: &mut dataset.fold, from, through })
                                })
                                .collect();
                            if let Err(why) = parent.replay_batch(facts, replay_jobs) {
                                for &(idx, _, _) in chunk {
                                    outcomes[idx] = Some(Err(why.clone()));
                                }
                            } else {
                                for &(idx, _, _) in chunk {
                                    if let Some(Ok(read)) = outcomes[idx] {
                                        let dataset = &mut self.datasets[idx];
                                        Self::join_parent(dataset, (file, &parent), begin.start.first, read, facts, spill.as_ref());
                                    }
                                }
                            }
                            engine_allocation::collect_now();
                        }
                    }
                    let mut series_asks: Vec<(usize, String, Hour)> = Vec::new();
                    for &idx in &carried_indices {
                        if let Some(Ok(read)) = outcomes[idx] {
                            let dataset = &mut self.datasets[idx];
                            if let Some(series_name) = Self::series_name(dataset) {
                                series_asks.push((idx, series_name, read));
                            } else if let Err(why) = Self::inherit_non_series(dataset, tables, (file, &parent), join, read, begin.start.first) {
                                outcomes[idx] = Some(Err(why));
                            }
                        }
                    }
                    if !series_asks.is_empty() {
                        let pairs: Vec<(&str, Hour)> = series_asks.iter().map(|(_, name, read)| (name.as_str(), *read)).collect();
                        let opened = parent.opened();
                        let answers = carry::parent_lines_batch(&opened, join.parent, &pairs);
                        for ((idx, series_name, read), answer) in series_asks.into_iter().zip(answers) {
                            match answer {
                                Ok(lines) => Self::inherit_series(&mut self.datasets[idx], tables, &series_name, read, begin.start.first, lines),
                                Err(why) => outcomes[idx] = Some(Err(why)),
                            }
                        }
                    }
                    for idx in carried_indices {
                        let outcome = match outcomes[idx].take() {
                            Some(Ok(_)) => Ok(()),
                            Some(Err(why)) => {
                                let dataset = &mut self.datasets[idx];
                                dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                                dataset.at_load = None;
                                Err(why)
                            }
                            None => Ok(()),
                        };
                        if let Some(carry) = &self.datasets[idx].carry {
                            carry.seeded(tables, outcome);
                        }
                    }
                    self.spill = spill;
                    parent.opened().0.release_inactive_caches();
                    drop(parent);
                    self.cached_reader = None;
                    self.facts.definitions.shed_caches(true);
                    engine_allocation::collect_now();
                }
            },
            (Some(_), _) => {
                for idx in carried_indices {
                    if let Some(carry) = &self.datasets[idx].carry {
                        carry.seeded(tables, Err(carry::NOT_CARRIED.to_owned()));
                    }
                }
            }
        }
        self.engaged.begin_run(begin, tables);
        Ok(())
    }

    fn hour(&mut self, hour: &HourIn<'_>, tables: &mut FormTables<'_>) -> io::Result<()> {
        self.first_hour(hour);
        for dataset in &mut self.datasets {
            if matches!(dataset.writer, Writer::Frozen { .. }) {
                dataset.thaw_writer(None).map_err(save::invalid)?;
            }
        }
        let engaged = &mut self.engaged;
        let datasets = &mut self.datasets;
        let facts = &self.facts;
        let resumed_flag = self.resumed;
        let engaged_rows = if self.driver.ensure_live_pool() {
            self.driver.hour_two_lane(
                hour.hour,
                hour.first,
                hour.store,
                datasets,
                |dataset, at| {
                    let owner = engine_allocation::labels::owner(dataset.name.split('?').next().unwrap_or(&dataset.name));
                    let mut thawed = false;
                    if let Folding::Frozen { next_wake, .. } = dataset.fold {
                        let stream_ckpt = dataset.needs_segment_checkpoint() && dataset::stream::segment_starts(hour.hour);
                        let wake = hour.first
                            || resumed_flag
                            || stream_ckpt
                            || next_wake.is_some_and(|w| hour.hour >= w)
                            || !at.all_inputs_quiet();
                        if !wake {
                            dataset.slept_hours = dataset.slept_hours.saturating_add(1);
                            dataset.prepared.skipped = true;
                            return;
                        }
                        if dataset.slept_hours < 4 {
                            dataset.freeze_after = (dataset.freeze_after.saturating_mul(2)).min(24);
                        } else if dataset.slept_hours >= 8 {
                            dataset.freeze_after = 2;
                        }
                        dataset.slept_hours = 0;
                        dataset.idle_hours = 0;
                        let carry_kept = dataset.carry.as_ref().filter(|c| !c.is_blind()).map(CarryWriter::kept);
                        let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Operator);
                        if let Err(why) = dataset.fold.thaw(dataset.registration, &dataset.instance, facts, carry_kept) {
                            dataset.prepared.skipped = false;
                            dataset.prepared.fault = Some(why);
                            return;
                        }
                        thawed = true;
                    }
                    dataset.prepared.skipped = false;
                    {
                        let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Operator);
                        let at_resumed = (*at).resuming();
                        dataset.fold.hour(if thawed { &at_resumed } else { at });
                    }
                    {
                        let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Emit);
                        Self::prepare_step(dataset, hour.hour, hour.first, resumed_flag);
                    }
                    let unchanged = at.all_inputs_quiet()
                        && dataset.prepared.fault.is_none()
                        && !dataset.prepared.changed
                        && !dataset.prepared.reseeded
                        && dataset.prepared.rekeyed.is_empty()
                        && dataset.prepared.closed.is_empty()
                        && dataset.bytes.is_empty()
                        && !dataset.reseed
                        && dataset.prepared.carry_full.is_none()
                        && dataset.carry.as_ref().is_none_or(|c| !c.has_pending())
                        && !dataset.has_history_began_last()
                        && !(dataset.needs_segment_checkpoint() && dataset::stream::segment_starts(hour.hour));
                    if unchanged && dataset.fold.next_wake() != Some(i32::MIN) {
                        dataset.idle_hours = dataset.idle_hours.saturating_add(1);
                        if dataset.idle_hours >= dataset.freeze_after {
                            let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Operator);
                            if dataset.fold.try_freeze() {
                                dataset.idle_hours = 0;
                                dataset.slept_hours = 0;
                                dataset.prepared.skipped = true;
                                if dataset.bytes.capacity() > 4096 {
                                    dataset.bytes = Vec::new();
                                }
                                if let Some(carry) = dataset.carry.as_mut() {
                                    carry.shrink_scratch();
                                }
                                if dataset.prepared.rekeyed.capacity() > 64 {
                                    dataset.prepared.rekeyed = Vec::new();
                                }
                                if dataset.prepared.closed.capacity() > 64 {
                                    dataset.prepared.closed = Vec::new();
                                }
                            }
                        }
                    } else {
                        dataset.idle_hours = 0;
                    }
                },
                |dataset| {
                    let owner = engine_allocation::labels::owner(dataset.name.split('?').next().unwrap_or(&dataset.name));
                    let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Emit);
                    Self::commit_prepared(dataset, tables, hour.hour, hour.first)
                },
                || engaged.compute(hour),
            )?
        } else {
            self.driver.drive_serial(
                hour.hour,
                hour.first,
                hour.store,
                |idx, at| {
                    let dataset = &mut datasets[idx];
                    let owner = engine_allocation::labels::owner(dataset.name.split('?').next().unwrap_or(&dataset.name));
                    let mut thawed = false;
                    if let Folding::Frozen { next_wake, .. } = dataset.fold {
                        let stream_ckpt = dataset.needs_segment_checkpoint() && dataset::stream::segment_starts(hour.hour);
                        let wake = hour.first
                            || resumed_flag
                            || stream_ckpt
                            || next_wake.is_some_and(|w| hour.hour >= w)
                            || !at.all_inputs_quiet();
                        if !wake {
                            dataset.slept_hours = dataset.slept_hours.saturating_add(1);
                            return Ok(());
                        }
                        dataset.slept_hours = 0;
                        dataset.idle_hours = 0;
                        let carry_kept = dataset.carry.as_ref().filter(|c| !c.is_blind()).map(CarryWriter::kept);
                        let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Operator);
                        if let Err(why) = dataset.fold.thaw(dataset.registration, &dataset.instance, facts, carry_kept) {
                            Self::withhold(dataset, tables, &why);
                            return Ok(());
                        }
                        thawed = true;
                    }
                    {
                        let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Operator);
                        let at_resumed = (*at).resuming();
                        dataset.fold.hour(if thawed { &at_resumed } else { at });
                    }
                    {
                        let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Emit);
                        Self::write(dataset, tables, hour.hour, hour.first)?;
                    }
                    if let Some(carry) = &mut dataset.carry
                        && !matches!(dataset.fold, Folding::Off)
                    {
                        let _l = engine_allocation::labels::enter(owner, engine_allocation::labels::Kind::Publish);
                        let kept = carry.kept();
                        let applied = !hour.first && !resumed_flag && carry.apply_changed(tables, |put| if kept { dataset.fold.changed_kept_with(put) } else { dataset.fold.changed_with(put) });
                        if !applied {
                            if hour.first || resumed_flag {
                                let _ = if kept { dataset.fold.changed_kept_with(&mut |_, _| {}) } else { dataset.fold.changed_with(&mut |_, _| {}) };
                            }
                            carry.hour(tables, if kept { dataset.fold.kept() } else { dataset.fold.records() });
                        }
                    }
                    Ok(())
                },
                || engaged.compute(hour),
            )?
        };
        self.engaged.apply(hour.first, engaged_rows, tables);
        self.resumed = false;
        self.last = Some(hour.hour);
        Ok(())
    }

    fn end_run(&mut self, last: Hour, tables: &mut FormTables<'_>) -> io::Result<()> {
        for dataset in &mut self.datasets {
            if dataset.decl.shape == Shape::Log && dataset.withheld.is_none() {
                dataset.thaw_writer(None).map_err(save::invalid)?;
                let kept = dataset.carry.as_ref().filter(|carry| !carry.is_blind()).map(CarryWriter::kept);
                dataset.fold.thaw(dataset.registration, &dataset.instance, &self.facts, kept).map_err(save::invalid)?;
                Self::end(dataset, tables, last)?;
            }
        }
        self.last_ended = self.current_run.take().map(|run| (run, last));
        self.last = None;
        Ok(())
    }

    fn save(&self) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        self.save_into(&mut out)?;
        Ok(out)
    }

    fn save_into(&self, out: &mut Vec<u8>) -> io::Result<()> {
        if self.last.is_none() {
            return Ok(());
        }
        let mut w = WireWriter { bytes: std::mem::take(out) };
        w.u8(save::VERSION);
        w.opt(&self.last, |w, &hour| save::hour(w, hour));
        self.driver.save(&mut w);
        w.usize(self.datasets.len());
        for dataset in &self.datasets {
            w.str(&dataset.name);
            w.list(&dataset.tables, |w, &(index, log)| {
                w.u64(u64::from(index));
                w.u8(u8::from(log));
            });
            w.opt(&dataset.carry.as_ref().map(CarryWriter::table), |w, &table| w.u64(u64::from(table)));
            if let Some(why) = &dataset.withheld {
                w.u8(0);
                w.str(why);
                continue;
            }
            w.u8(1);
            match &dataset.writer {
                Writer::Chain { chain, series } => {
                    chain.save(&mut w);
                    if let Some(series) = series {
                        series.save(&mut w);
                    }
                }
                Writer::Series(series) => series.save(&mut w),
                Writer::Charted(series) => {
                    series.save(&mut w);
                    continue;
                }
                Writer::History(history) => history.save(&mut w),
                Writer::Log(log) => log.save(&mut w),
                Writer::Counts(counts) => counts.save(&mut w),
                Writer::Frozen { raw_len, blob, .. } => {
                    let raw = blob
                        .decompress(*raw_len)
                        .map_err(|why| save::invalid(format!("{} frozen writer does not decompress: {why}", dataset.name)))?;
                    w.bytes.extend_from_slice(&raw);
                }
                Writer::Withheld => {}
            }
            if dataset.carry.as_ref().is_some_and(|carry| !carry.is_blind()) && !matches!(dataset.fold, Folding::Off) {
                w.u8(2);
            } else if let Folding::Frozen { raw_len, blob, .. } = &dataset.fold {
                let raw = blob
                    .decompress(*raw_len)
                    .map_err(|why| save::invalid(format!("{} frozen state does not decompress: {why}", dataset.name)))?;
                w.u8(1);
                w.bytes.extend_from_slice(&raw);
            } else {
                let records = dataset.fold.records();
                w.u8(u8::from(records.is_some()));
                if let Some(records) = records {
                    save::records(&mut w, &records);
                }
            }
        }
        self.engaged.save(&mut w);
        *out = w.bytes;
        Ok(())
    }

    fn load(&mut self, saved: &[u8], committed: &RecordingFile) -> io::Result<()> {
        let _lr = engine_allocation::labels::enter(engine_allocation::labels::owner("resume_forms"), engine_allocation::labels::Kind::Operator);
        self.current_run = None;
        self.last_ended = None;
        self.cached_reader = None;
        if saved.is_empty() {
            return Ok(());
        }
        let mut r = WireReader::new(saved);
        let version = r.u8().map_err(save::codec)?;
        if version != save::VERSION {
            return Err(save::invalid(format!("the derived forms were saved in version {version} of their state, and this build reads version {}", save::VERSION)));
        }
        let last = r.opt(save::hour_of).map_err(save::codec)?;
        self.driver.resume(&mut r).map_err(save::codec)?;
        let facts = &self.facts;
        let spill = SpillStore::new().ok().map(Arc::new);
        let mut open_asks: Vec<(usize, u32, String, Option<u32>)> = Vec::new();
        for _ in 0..r.usize().map_err(save::codec)? {
            let name = r.str().map_err(save::codec)?;
            let idx = self.datasets.iter().position(|dataset| *dataset.name == *name).ok_or_else(|| save::invalid(format!("the derived forms saved {name}, which this build does not write")))?;
            let dataset = &mut self.datasets[idx];
            dataset.reset_hibernation();
            let ds_owner = engine_allocation::labels::owner(dataset.name.split('?').next().unwrap_or(&dataset.name));
            dataset.tables = r
                .list(|r| Ok((u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?, r.u8()? != 0)))
                .map_err(save::codec)?;
            let carry = r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)).map_err(save::codec)?;
            dataset.carry = carry.map(CarryWriter::new);
            if r.u8().map_err(save::codec)? == 0 {
                dataset.withheld = Some(r.str().map_err(save::codec)?.to_string());
                dataset.fold = Folding::Off;
                dataset.writer = Writer::Withheld;
                continue;
            }
            dataset.withheld = None;
            {
                let _l = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Emit);
                dataset.writer = Self::writer(dataset);
                match &mut dataset.writer {
                    Writer::Chain { chain, series } => {
                        chain.load(&mut r).map_err(save::codec)?;
                        if let Some(series) = series {
                            series.load(&mut r).map_err(save::codec)?;
                        }
                    }
                    Writer::Series(series) => series.load(&mut r).map_err(save::codec)?,
                    Writer::Charted(series) => {
                        series.load(&mut r).map_err(save::codec)?;
                        let _lo = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Operator);
                        dataset.fold = Folding::open(dataset.registration, &dataset.instance, facts);
                        dataset.reseed = true;
                        continue;
                    }
                    Writer::History(history) => history.load(&mut r).map_err(save::codec)?,
                    Writer::Log(log) => {
                        log.load(&mut r).map_err(save::codec)?;
                        log.reopen(committed).map_err(|why| save::invalid(format!("{} cannot be continued after a stop: {why}", dataset.name)))?;
                    }
                    Writer::Counts(counts) => counts.load(&mut r).map_err(save::codec)?,
                    Writer::Frozen { .. } | Writer::Withheld => {}
                }
                dataset.freeze_writer(spill.as_ref());
            }
            let _lo = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Operator);
            let mut fold = Folding::open(dataset.registration, &dataset.instance, facts);
            let reach = fold.reach();
            let stopped = |why: String| save::invalid(format!("{} cannot be continued after a stop: {why}", dataset.name));
            match r.u8().map_err(save::codec)? {
                0 => return Err(save::invalid(format!("{} cannot be continued after a stop: its fold keeps no state it can hand over", dataset.name))),
                1 => {
                    let records = save::records_of(&mut r).map_err(save::codec)?;
                    fold.import(&records).map_err(stopped)?;
                    if let Some(carry) = &mut dataset.carry {
                        let _lp = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Publish);
                        carry.reaches(reach);
                        carry.resume(Some(&records));
                        dataset.reseed = reach.is_some();
                    }
                    fold.force_freeze_into(spill.as_ref());
                    dataset.fold = fold;
                }
                2 => {
                    let table = carry.ok_or_else(|| save::invalid(format!("{}: saved state names a carry table that was not recorded", dataset.name)))?;
                    dataset.fold = fold;
                    open_asks.push((idx, table, dataset.name.clone(), reach));
                }
                tag => return Err(save::codec(CodecError::BadTag(tag))),
            }
        }
        if !open_asks.is_empty() {
            let open = committed.root().open.first().ok_or_else(|| save::invalid("no open run holds carried state".to_owned()))?;
            let replayer = Replayer::open(committed, open.run).map_err(save::invalid)?;
            let dir = replayer.dir();
            let (open_run, open_through) = (open.run, open.through);
            let mut kept_spans: std::collections::HashMap<usize, (Hour, Hour)> = std::collections::HashMap::new();
            let mut rest = open_asks;
            while !rest.is_empty() {
                let take = rest.len().min(2);
                let batch: Vec<_> = rest.drain(..take).collect();
                let results: Vec<(usize, Option<u32>, Result<carry::Open, String>)> = replayer
                    .reader()
                    .spread(batch, |(idx, table, name, reach)| (idx, reach, carry::open_records_in(committed, dir, open_run, open_through, table, &name, reach)));
                for (idx, reach, result) in results {
                    let open = result.map_err(save::invalid)?;
                    let dataset = &mut self.datasets[idx];
                    let ds_owner = engine_allocation::labels::owner(dataset.name.split('?').next().unwrap_or(&dataset.name));
                    let stopped = |why: String| save::invalid(format!("{} cannot be continued after a stop: {why}", dataset.name));
                    let whole_imported = matches!(open.handed, carry::Handed::Whole(_));
                    {
                        let _lo = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Operator);
                        match open.handed {
                            carry::Handed::Whole(records) => dataset.fold.import(&records).map_err(stopped)?,
                            carry::Handed::Kept(kept) => {
                                dataset.fold.import_kept(&kept.records).map_err(stopped)?;
                                kept_spans.insert(idx, (kept.from, open.through));
                            }
                        }
                    }
                    if let Some(carry) = &mut dataset.carry {
                        let _lp = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Publish);
                        carry.reaches(reach);
                        carry.resume(Some(&open.written));
                        dataset.reseed = reach.is_some();
                    }
                    drop(open.written);
                    if whole_imported {
                        let _lo = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Operator);
                        dataset.fold.force_freeze_into(spill.as_ref());
                    }
                }
            }
            if !kept_spans.is_empty() {
                let mut kept_list: Vec<(usize, Hour, Hour)> = kept_spans.into_iter().map(|(idx, (from, through))| (idx, from, through)).collect();
                kept_list.sort_unstable_by_key(|&(idx, _, _)| idx);
                for chunk in kept_list.chunks(2) {
                    let span_map: std::collections::HashMap<usize, (Hour, Hour)> = chunk.iter().map(|&(idx, f, t)| (idx, (f, t))).collect();
                    let replay_jobs: Vec<ReplayJob<'_>> = self
                        .datasets
                        .iter_mut()
                        .enumerate()
                        .filter_map(|(idx, dataset)| {
                            let &(from, through) = span_map.get(&idx)?;
                            Some(ReplayJob { registration: dataset.registration, fold: &mut dataset.fold, from, through })
                        })
                        .collect();
                    replayer.replay_batch(facts, replay_jobs).map_err(save::invalid)?;
                    for &(idx, _, _) in chunk {
                        self.datasets[idx].fold.force_freeze_into(spill.as_ref());
                    }
                    engine_allocation::collect_now();
                }
            }
            drop(replayer);
            engine_allocation::collect_now();
        }
        self.engaged.load(&mut r)?;
        self.spill = spill;
        self.facts.definitions.shed_caches(true);
        self.last = last;
        self.resumed = true;
        Ok(())
    }

    fn shed(&mut self, evict_idle: bool, collect: &(dyn Fn() + Sync)) {
        self.driver.shed_lanes(
            &mut self.datasets,
            |dataset| {
                if dataset.bytes.capacity() > 4096 {
                    dataset.bytes = Vec::new();
                }
                if let Some(carry) = dataset.carry.as_mut() {
                    carry.shrink_scratch();
                }
                if dataset.prepared.rekeyed.capacity() > 64 {
                    dataset.prepared.rekeyed = Vec::new();
                }
                if dataset.prepared.closed.capacity() > 64 {
                    dataset.prepared.closed = Vec::new();
                }
                dataset.fold.shed_caches();
                dataset.fold.shrink_keys();
            },
            collect,
        );
        let memory_pressure = engine_allocation::process_memory_bytes()
            .is_some_and(|(working, _)| working >= DEF_SHED_MEMORY_BYTES);
        self.facts.definitions.shed_caches(evict_idle || memory_pressure);
        self.cached_reader = None;
        collect();
    }

    fn set_finalizing(&mut self, finalizing: bool) {
        self.finalizing = finalizing;
    }

    fn supports_batch(&self) -> bool {
        true
    }

    fn inline_tables(&self) -> Vec<u32> {
        self.engaged.table().into_iter().collect()
    }

    fn hour_inline(&mut self, hour: &HourIn<'_>, tables: &mut FormTables<'_>) -> io::Result<()> {
        self.first_hour(hour);
        let rows = self.engaged.compute(hour);
        self.engaged.apply(hour.first, rows, tables);
        Ok(())
    }

    fn fold_batch(
        &mut self,
        run: RunId,
        _branch: replay_data::BranchId,
        from: Hour,
        through: Hour,
        run_first: Hour,
        recorded_dir: &RunDir,
        recorded_file: &RecordingFile,
        target: &mut dyn BatchTarget,
    ) -> io::Result<()> {
        let lexicon = recorded_file.lexicon(recorded_dir).map_err(io::Error::from)?;
        let facts = &self.facts;
        let jobs = batch_jobs(&self.datasets);
        let len = (through - from + 1).max(0) as usize;
        let was_resumed = self.resumed;

        let mut slots: Vec<Option<Recorded>> = self.datasets.drain(..).map(Some).collect();
        let shared_lex = target.begin_lanes(run)?;

        struct JobDone {
            active: Vec<Recorded>,
            lane: recording_format::TableLane,
            result: io::Result<()>,
        }

        let finalizing = self.finalizing || job_priority::is_packing_promoted();
        let next_spill = if finalizing { None } else { SpillStore::new().ok().map(Arc::new) };
        let run_job = |mut active: Vec<Recorded>,
                       mut lane: recording_format::TableLane,
                       job_keys: &batch::SparseKeyCache,
                       job_chunks: &batch::ChunkCache,
                       freeze_threshold: usize,
                       spill: Option<&Arc<SpillStore>>|
         -> JobDone {
            let _lw = engine_allocation::labels::enter(engine_allocation::labels::owner("fold_worker"), engine_allocation::labels::Kind::Operator);
            let result = (|| -> io::Result<()> {
                let regs: Vec<Registration> = active.iter().map(|ds| ds.registration).collect();
                let mut batch_driver = Driver::new_serial(&regs, facts);
                let mut bs = {
                    let _ls = engine_allocation::labels::enter(engine_allocation::labels::owner("fold_store"), engine_allocation::labels::Kind::Operator);
                    batch::BatchStore::new(batch_driver.tables(), if from > run_first { from - 1 } else { from })
                };
                let batch_chunks = {
                    let _le = engine_allocation::labels::enter(engine_allocation::labels::owner("fold_extract"), engine_allocation::labels::Kind::Operator);
                    batch::extract_batch_with_prev(
                        recorded_file,
                        recorded_dir,
                        batch_driver.tables(),
                        run_first,
                        from,
                        through,
                        job_keys,
                        job_chunks,
                        &lexicon,
                        &mut bs,
                    )?
                };
                let mut thawed_mask = vec![false; active.len()];
                for (local_idx, ds) in active.iter_mut().enumerate() {
                    if ds.withheld.is_some() {
                        continue;
                    }
                    let ds_owner = engine_allocation::labels::owner(ds.decl.name);
                    let _lo = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Operator);
                    if let Err(why) = ds.thaw_writer(Some(recorded_file)) {
                        let mut ft = FormTables::from_lane(&mut lane);
                        Self::withhold(ds, &mut ft, &why);
                        continue;
                    }
                    if matches!(ds.writer, Writer::Charted(_)) {
                        if matches!(ds.fold, Folding::Off) {
                            ds.fold = Folding::open(ds.registration, &ds.instance, facts);
                            if ds.registration.seed() != FoldSeed::HourBefore {
                                thawed_mask[local_idx] = true;
                            }
                        }
                    } else if ds.fold.is_frozen() {
                        let carry_kept = ds.carry.as_ref().filter(|c| !c.is_blind()).map(CarryWriter::kept);
                        if let Err(why) = ds.fold.thaw(ds.registration, &ds.instance, facts, carry_kept) {
                            let mut ft = FormTables::from_lane(&mut lane);
                            Self::withhold(ds, &mut ft, &why);
                        } else {
                            thawed_mask[local_idx] = true;
                        }
                    }
                }
                if from > run_first {
                    let prev = from - 1;
                    batch_driver.prime_prev(prev, &bs.store, |local_idx, at| {
                        let ds = &mut active[local_idx];
                        if ds.withheld.is_some() {
                            return;
                        }
                        if matches!(ds.writer, Writer::Charted(_)) && ds.registration.seed() == FoldSeed::HourBefore {
                            ds.fold.hour(at);
                            if let Folding::Chain(chain_fold) = &mut ds.fold {
                                chain_fold.settle();
                                if prev.rem_euclid(24) == 23 {
                                    chain_fold.settle_day();
                                }
                                if let Some(out) = chain_fold.series() {
                                    ds.bytes.clear();
                                    out.take(&mut ds.bytes);
                                }
                            }
                        }
                    })?;
                }
                let (mut cursors, needed_vc) = bs.start_chunk(&batch_chunks);
                let mut idle = vec![false; active.len()];
                for offset in 0..len {
                    let hour = from + offset as i32;
                    let first = hour == run_first;
                    let resumed_hour = offset == 0 && was_resumed;
                    {
                        let _ls = engine_allocation::labels::enter(engine_allocation::labels::owner("fold_store"), engine_allocation::labels::Kind::Operator);
                        bs.apply_hour(&batch_chunks, &mut cursors, &needed_vc, &lexicon, run_first, from, offset)?;
                    }
                    batch_driver.drive_batch_hour(
                        hour,
                        first,
                        resumed_hour,
                        &bs.store,
                        |local_idx, at| {
                            let ds = &mut active[local_idx];
                            if ds.withheld.is_some() || matches!(ds.fold, Folding::Off) {
                                ds.prepared.skipped = true;
                                return Ok(());
                            }
                            let ds_owner = engine_allocation::labels::owner(ds.decl.name);
                            let _lo = engine_allocation::labels::enter(ds_owner, engine_allocation::labels::Kind::Operator);
                            let thawed_now = offset == 0 && !first && thawed_mask[local_idx];
                            if offset > 0
                                && !first
                                && !resumed_hour
                                && !thawed_now
                                && idle[local_idx]
                                && at.all_inputs_quiet()
                                && !matches!(ds.writer, Writer::Charted(_))
                                && !ds.reseed
                                && !ds.has_history_began_last()
                                && !(ds.needs_segment_checkpoint() && dataset::stream::segment_starts(hour))
                                && ds.fold.next_wake().is_none_or(|w| hour < w)
                            {
                                ds.prepared.skipped = true;
                                return Ok(());
                            }
                            if thawed_now {
                                let at_resumed = (*at).resuming();
                                ds.fold.hour(&at_resumed);
                            } else {
                                ds.fold.hour(at);
                            }
                            ds.prepared.skipped = false;
                            Self::prepare_step(ds, hour, first, resumed_hour);
                            idle[local_idx] = at.all_inputs_quiet()
                                && ds.prepared.fault.is_none()
                                && !ds.prepared.changed
                                && !ds.prepared.reseeded
                                && ds.prepared.rekeyed.is_empty()
                                && ds.prepared.closed.is_empty()
                                && ds.bytes.is_empty()
                                && !ds.reseed
                                && ds.prepared.carry_full.is_none()
                                && ds.carry.as_ref().is_none_or(|c| !c.has_pending())
                                && !ds.has_history_began_last()
                                && !(ds.needs_segment_checkpoint() && dataset::stream::segment_starts(hour))
                                && ds.fold.next_wake() != Some(i32::MIN);
                            Ok(())
                        },
                    )?;
                    {
                        let _ll = engine_allocation::labels::enter(engine_allocation::labels::owner("fold_lane"), engine_allocation::labels::Kind::Seal);
                        let mut ft = FormTables::from_lane(&mut lane);
                        for ds in active.iter_mut() {
                            Self::commit_prepared(ds, &mut ft, hour, first)?;
                        }
                        lane.end_hour(hour);
                    }
                }
                {
                    let _ll = engine_allocation::labels::enter(engine_allocation::labels::owner("fold_lane"), engine_allocation::labels::Kind::Seal);
                    lane.finish_batch(through);
                }
                drop(bs);
                drop(batch_chunks);
                drop(batch_driver);
                if finalizing {
                    shrink_active_scratch(&mut active);
                } else {
                    freeze_active(&mut active, freeze_threshold, false, spill);
                }
                Ok(())
            })();
            JobDone { active, lane, result }
        };

        let mut first_err: Option<io::Error> = None;
        let mut table_refs: std::collections::HashMap<RecordedTable, usize> = std::collections::HashMap::new();
        for job in &jobs {
            for &t in &job.raw_tables {
                *table_refs.entry(t).or_insert(0) += 1;
            }
        }
        let shared_tables: std::collections::HashSet<RecordedTable> = table_refs
            .iter()
            .filter_map(|(&t, &count)| (count >= 2).then_some(t))
            .collect();
        let held_keys = batch::SparseKeyCache::default();
        let held_chunks = batch::ChunkCache::with_shared_tables(self.driver.tables(), &shared_tables);
        if (finalizing || job_priority::is_packing_foreground()) && job_priority::is_background_thread() {
            let _ = job_priority::worker(false);
        }
        let cpus = std::thread::available_parallelism().map_or(1, usize::from);
        let max_workers = if finalizing {
            (cpus / 2).clamp(1, 8)
        } else if job_priority::is_packing_foreground() {
            (cpus / 4).clamp(2, 4).min(cpus)
        } else if !job_priority::is_background_thread() {
            (cpus / 2).clamp(1, 8)
        } else {
            2.min(cpus)
        };

        let retire_job = |job_idx: usize,
                          done: JobDone,
                          slots: &mut [Option<Recorded>],
                          target: &mut dyn BatchTarget,
                          table_refs: &mut std::collections::HashMap<RecordedTable, usize>,
                          first_err: &mut Option<io::Error>| {
            let job = &jobs[job_idx];
            for (&idx, ds) in job.indices.iter().zip(done.active) {
                slots[idx] = Some(ds);
            }
            let chk_res = target.checkin_lane(run, through, done.lane);
            if first_err.is_none()
                && let Err(err) = done.result.and(chk_res)
            {
                *first_err = Some(err);
            }
            for &t in &job.raw_tables {
                if let Some(count) = table_refs.get_mut(&t) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        held_keys.remove_table(t);
                        held_chunks.remove_table(t);
                    }
                }
            }
        };

        let freeze_threshold = if !finalizing
            && engine_allocation::process_memory_bytes().is_some_and(|(working, _)| working >= PRESSURE_MEMORY_BYTES)
        {
            TIGHT_FREEZE_RAW_THRESHOLD
        } else {
            FREEZE_RAW_THRESHOLD
        };

        if max_workers <= 1 || jobs.len() <= 1 {
            for (job_idx, job) in jobs.iter().enumerate() {
                match target.checkout_lane(run, &job.tables, Arc::clone(&shared_lex)) {
                    Ok(lane) => {
                        let active: Vec<Recorded> = job.indices.iter().map(|&idx| slots[idx].take().expect("dataset slot")).collect();
                        let done = run_job(active, lane, &held_keys, &held_chunks, freeze_threshold, next_spill.as_ref());
                        retire_job(job_idx, done, &mut slots, target, &mut table_refs, &mut first_err);
                    }
                    Err(err) => {
                        first_err = Some(err);
                    }
                }
                if first_err.is_some() {
                    break;
                }
            }
        } else {
            let worker_count = max_workers.min(jobs.len());
            let ctx = job_priority::context();
            let keys_ref = &held_keys;
            let chunks_ref = &held_chunks;
            let spill_ref = next_spill.as_ref();
            let run_job_ref = &run_job;
            let queue = std::sync::Mutex::new((std::collections::VecDeque::<(usize, Vec<Recorded>, recording_format::TableLane)>::new(), false));
            let ready = std::sync::Condvar::new();
            let (done_tx, done_rx) = std::sync::mpsc::channel::<(usize, JobDone)>();
            let queue_ref = &queue;
            let ready_ref = &ready;
            std::thread::scope(|s| {
                for _ in 0..worker_count {
                    let tx = done_tx.clone();
                    s.spawn(move || {
                        job_priority::with_context(ctx, || loop {
                            let item = {
                                let mut g = queue_ref.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                                loop {
                                    if let Some(item) = g.0.pop_front() {
                                        break Some(item);
                                    }
                                    if g.1 {
                                        break None;
                                    }
                                    g = ready_ref.wait(g).unwrap_or_else(std::sync::PoisonError::into_inner);
                                }
                            };
                            let Some((job_idx, active, lane)) = item else { break };
                            if (finalizing || job_priority::is_packing_foreground()) && job_priority::is_background_thread() {
                                let _ = job_priority::worker(false);
                            }
                            let done = run_job_ref(active, lane, keys_ref, chunks_ref, freeze_threshold, spill_ref);
                            let _ = tx.send((job_idx, done));
                        });
                    });
                }
                drop(done_tx);

                let mut next_job = 0usize;
                let mut in_flight = 0usize;
                let dispatch_one = |next_job: &mut usize,
                                        in_flight: &mut usize,
                                        slots: &mut [Option<Recorded>],
                                        target: &mut dyn BatchTarget,
                                        first_err: &mut Option<io::Error>| {
                    if first_err.is_some() || *next_job >= jobs.len() {
                        return;
                    }
                    let job_idx = *next_job;
                    let job = &jobs[job_idx];
                    match target.checkout_lane(run, &job.tables, Arc::clone(&shared_lex)) {
                        Ok(lane) => {
                            let active: Vec<Recorded> = job.indices.iter().map(|&idx| slots[idx].take().expect("dataset slot")).collect();
                            *next_job += 1;
                            *in_flight += 1;
                            let mut g = queue_ref.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            g.0.push_back((job_idx, active, lane));
                            ready_ref.notify_one();
                        }
                        Err(err) => {
                            *first_err = Some(err);
                        }
                    }
                };

                while in_flight < worker_count && next_job < jobs.len() && first_err.is_none() {
                    dispatch_one(&mut next_job, &mut in_flight, &mut slots, target, &mut first_err);
                }

                let mut emergency_sheds = 0usize;
                while in_flight > 0 {
                    let Ok((job_idx, done)) = done_rx.recv() else { break };
                    in_flight -= 1;
                    retire_job(job_idx, done, &mut slots, target, &mut table_refs, &mut first_err);
                    if !finalizing
                        && emergency_sheds < 2
                        && engine_allocation::process_memory_bytes().is_some_and(|(working, _)| working >= WAVE_EMERGENCY_MEMORY_BYTES)
                    {
                        emergency_sheds += 1;
                        self.facts.definitions.shed_caches(true);
                        engine_allocation::collect_now();
                    }
                    dispatch_one(&mut next_job, &mut in_flight, &mut slots, target, &mut first_err);
                }

                {
                    let mut g = queue_ref.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    g.1 = true;
                    ready_ref.notify_all();
                }
            });
        }

        drop(held_chunks);
        drop(held_keys);
        let end_res = target.end_lanes(run, shared_lex);
        self.datasets = slots.into_iter().map(|s| s.expect("restored dataset")).collect();
        if first_err.is_none() {
            self.spill = next_spill;
        }
        if !finalizing {
            engine_allocation::collect_now();
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        end_res?;

        let (listings, statuses) = batch::build_driver_held(recorded_file, recorded_dir, self.driver.tables(), through, &lexicon)?;
        self.driver.set_held(listings, statuses);
        if !finalizing {
            engine_allocation::collect_now();
        }
        self.resumed = false;
        self.last = Some(through);
        Ok(())
    }
}

fn shrink_active_scratch(active: &mut [Recorded]) {
    for ds in active.iter_mut() {
        if matches!(ds.writer, Writer::Charted(_)) {
            ds.fold = Folding::Off;
            ds.reseed = true;
        }
        if ds.bytes.capacity() > 4096 {
            ds.bytes = Vec::new();
        }
        if let Some(carry) = ds.carry.as_mut() {
            carry.shrink_scratch();
        }
        if ds.prepared.rekeyed.capacity() > 64 {
            ds.prepared.rekeyed = Vec::new();
        }
        if ds.prepared.closed.capacity() > 64 {
            ds.prepared.closed = Vec::new();
        }
    }
}

fn freeze_active(active: &mut [Recorded], threshold: usize, force_reprobe: bool, spill: Option<&Arc<SpillStore>>) {
    for ds in active.iter_mut() {
        if matches!(ds.writer, Writer::Charted(_)) {
            ds.fold = Folding::Off;
            ds.reseed = true;
        } else if ds.withheld.is_none() {
            match ds.freeze_mode {
                FreezeMode::AlwaysFreeze => {
                    ds.fold.force_freeze_into(spill);
                }
                FreezeMode::Probe => {
                    if ds.fold.freeze_if_large(threshold, spill) {
                        if !force_reprobe {
                            ds.freeze_mode = FreezeMode::AlwaysFreeze;
                        }
                    } else {
                        ds.freeze_mode = FreezeMode::KeepWarm;
                        ds.batches_since_probe = 0;
                        ds.fold.shed_caches();
                        ds.fold.shrink_keys();
                    }
                }
                FreezeMode::KeepWarm => {
                    ds.batches_since_probe = ds.batches_since_probe.saturating_add(1);
                    if force_reprobe || ds.batches_since_probe >= FREEZE_REPROBE_BATCHES {
                        if ds.fold.freeze_if_large(threshold, spill) {
                            if !force_reprobe {
                                ds.freeze_mode = FreezeMode::AlwaysFreeze;
                            }
                        } else {
                            ds.batches_since_probe = 0;
                            ds.fold.shed_caches();
                            ds.fold.shrink_keys();
                        }
                    } else {
                        ds.fold.shed_caches();
                        ds.fold.shrink_keys();
                    }
                }
            }
            ds.freeze_writer(spill);
        }
        if ds.bytes.capacity() > 4096 {
            ds.bytes = Vec::new();
        }
        if let Some(carry) = ds.carry.as_mut() {
            carry.shrink_scratch();
        }
        if ds.prepared.rekeyed.capacity() > 64 {
            ds.prepared.rekeyed = Vec::new();
        }
        if ds.prepared.closed.capacity() > 64 {
            ds.prepared.closed = Vec::new();
        }
    }
}

fn has_heavy_raw_input(ds: &Recorded) -> bool {
    ds.registration.inputs().iter().any(|inp| {
        matches!(
            inp.table,
            RecordedTable::Characters
                | RecordedTable::LexicalTokens
                | RecordedTable::Divisions
                | RecordedTable::DivisionStatus
                | RecordedTable::Provinces
                | RecordedTable::WeatherProvinces
                | RecordedTable::LandBattles
                | RecordedTable::LandCombatDivisions
                | RecordedTable::CountryCharacters
                | RecordedTable::CountryRetiredCharacters
                | RecordedTable::ActiveIdeas
                | RecordedTable::CountryAppearance
                | RecordedTable::ProductionLines
                | RecordedTable::ProductionLineOutput
        )
    })
}

fn primary_input(ds: &Recorded) -> usize {
    ds.registration
        .inputs()
        .iter()
        .map(|i| i.table)
        .find(|t| !matches!(t, RecordedTable::TagHolders | RecordedTable::TagNames))
        .map_or(usize::MAX, RecordedTable::index)
}

struct BatchJob {
    indices: Vec<usize>,
    tables: Vec<u32>,
    raw_tables: Vec<RecordedTable>,
}

fn make_batch_job(datasets: &[Recorded], indices: Vec<usize>) -> BatchJob {
    let mut tables: Vec<u32> = Vec::new();
    let mut raw_tables: Vec<RecordedTable> = Vec::new();
    for &idx in &indices {
        let ds = &datasets[idx];
        for &(tidx, _) in &ds.tables {
            tables.push(tidx);
        }
        if let Some(carry) = &ds.carry {
            tables.push(carry.table());
        }
        for inp in ds.registration.inputs() {
            raw_tables.push(inp.table);
        }
    }
    tables.sort_unstable();
    tables.dedup();
    raw_tables.sort_unstable();
    raw_tables.dedup();
    BatchJob { indices, tables, raw_tables }
}

fn batch_jobs(datasets: &[Recorded]) -> Vec<BatchJob> {
    const RAM_HEAVY_SINGLETON: &[&str] = &[
        "land.equipment-losses-months",
        "land.losses-month-totals",
        "land.leader-career",
        "land.service-record",
        "land.battle-details",
        "politics.power-spending",
        "production.losses",
    ];
    const MODERATE_SINGLETON: &[&str] = &[
        "air.bombing",
        "air.superiority",
        "air.superiority-sides",
        "economy.market-ledger",
        "economy.resource-series",
        "land.leader-choices",
        "naval.supremacy",
        "politics.power-balance",
        "wars.occupation-reserve",
        "wars.occupiers",
        "wars.territory-transfers",
    ];
    const MODERATE_PAIRED: &[&str] = &[
        "land.battle-links",
        "politics.idea-names",
        "production.spending",
        "production.spending-month-totals",
        "production.lines",
        "production.produced-models",
        "production.repairs",
        "wars.casualty-breakdown",
        "wars.casualty-pairs",
        "wars.casualty-totals",
    ];
    let mut ram_heavy: Vec<usize> = Vec::new();
    let mut mod_single: Vec<usize> = Vec::new();
    let mut mod_paired: Vec<usize> = Vec::new();
    let mut heavy: Vec<usize> = Vec::new();
    let mut medium: Vec<usize> = Vec::new();
    let mut light: Vec<usize> = Vec::new();
    for (idx, ds) in datasets.iter().enumerate() {
        if ds.withheld.is_some() {
            continue;
        }
        if RAM_HEAVY_SINGLETON.contains(&ds.decl.name) {
            ram_heavy.push(idx);
        } else if MODERATE_SINGLETON.contains(&ds.decl.name) {
            mod_single.push(idx);
        } else if MODERATE_PAIRED.contains(&ds.decl.name) {
            mod_paired.push(idx);
        } else if has_heavy_raw_input(ds) {
            heavy.push(idx);
        } else if batch::HEAVY_FAMILIES.contains(&ds.decl.name) {
            medium.push(idx);
        } else {
            light.push(idx);
        }
    }
    let sort_key = |&idx: &usize| {
        let ds = &datasets[idx];
        let area = ds.decl.name.split('.').next().unwrap_or("");
        (area, primary_input(ds), ds.decl.name, ds.registration.inputs().len(), ds.name.as_str())
    };
    ram_heavy.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    mod_single.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    mod_paired.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    heavy.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    medium.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));
    light.sort_by(|a, b| sort_key(a).cmp(&sort_key(b)));

    let mut jobs: Vec<BatchJob> = Vec::new();
    let mut r = 0;
    while r < ram_heavy.len() {
        let name = datasets[ram_heavy[r]].decl.name;
        let max_group = if matches!(name, "production.losses" | "land.equipment-losses-months") { 1 } else { 4 };
        let mut group = vec![ram_heavy[r]];
        r += 1;
        while r < ram_heavy.len() && group.len() < max_group && datasets[ram_heavy[r]].decl.name == name {
            group.push(ram_heavy[r]);
            r += 1;
        }
        jobs.push(make_batch_job(datasets, group));
    }
    let mut m = 0;
    while m < mod_single.len() {
        let key = primary_input(&datasets[mod_single[m]]);
        let mut group = vec![mod_single[m]];
        m += 1;
        if m < mod_single.len() && primary_input(&datasets[mod_single[m]]) == key {
            group.push(mod_single[m]);
            m += 1;
        }
        jobs.push(make_batch_job(datasets, group));
    }
    let mut i = 0;
    while i < mod_paired.len() {
        let name = datasets[mod_paired[i]].decl.name;
        let mut group = vec![mod_paired[i]];
        i += 1;
        let max_group = match name {
            "production.spending" => 4,
            _ => 2,
        };
        while i < mod_paired.len() && group.len() < max_group && datasets[mod_paired[i]].decl.name == name {
            group.push(mod_paired[i]);
            i += 1;
        }
        jobs.push(make_batch_job(datasets, group));
    }
    let mut j = 0;
    while j < heavy.len() {
        let key = primary_input(&datasets[heavy[j]]);
        let mut group = vec![heavy[j]];
        j += 1;
        while j < heavy.len() && group.len() < 4 && primary_input(&datasets[heavy[j]]) == key {
            group.push(heavy[j]);
            j += 1;
        }
        jobs.push(make_batch_job(datasets, group));
    }
    for chunk in medium.chunks(4) {
        jobs.push(make_batch_job(datasets, chunk.to_vec()));
    }
    for chunk in light.chunks(8) {
        jobs.push(make_batch_job(datasets, chunk.to_vec()));
    }
    jobs
}
