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
use recording_format::{Carry, Class, ColumnKind, FormDecl, FormKind, Hour, Join, RecordingFile, Refresh, Seed, Standing, TableId, TableSpec};
use recording_writer::{FormTables, Forms, HourIn, RunBegin};
use replay_data::rows::TableId as RecordedTable;
use widget_data::model::{CodecError, Reader as WireReader, Writer as WireWriter};

use crate::back::{ReplayJob, Replayer};
use crate::carry::CarryWriter;
use crate::chain::ChainWriter;
use crate::decl::{Decl, Shape};
use crate::drive::{Driver, Folding};
use crate::logs::{CountsWriter, LogWriter};
use crate::streams::{HistoryWriter, SeriesWriter};

pub const SERIES: &str = "#series";
pub const TABLE: &str = "#table";
pub const CHILDREN: &str = "#children";
pub const COUNTS: &str = "#counts";

const CORE: &[Registration] = &[Registration::Chain(&dataset::army::DATASET), Registration::Chain(&dataset::factories::DATASET)];

pub fn registration(name: &str) -> Option<Registration> {
    registrations().find(|registration| registration.name() == name)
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
    Withheld,
}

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
                });
            }
        }
        let registrations: Vec<Registration> = datasets.iter().map(|dataset| dataset.registration).collect();
        let driver = Driver::new(&registrations, &facts);
        RecordedForms { facts, datasets, driver, engaged: engaged::EngagedForm::default(), last: None, resumed: false }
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
        let reason = tables.lexicon().id(why);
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
    }

    pub(crate) fn series_name(dataset: &Recorded) -> Option<String> {
        match &dataset.writer {
            Writer::Series(_) => Some(dataset.name.clone()),
            Writer::Chain { series: Some(_), .. } | Writer::Charted(_) => Some(format!("{}{SERIES}", dataset.name)),
            Writer::Chain { series: None, .. } | Writer::History(_) | Writer::Log(_) | Writer::Counts(_) | Writer::Withheld => None,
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

    pub(crate) fn inherit_non_series(dataset: &mut Recorded, tables: &mut FormTables<'_>, (file, parent): (&RecordingFile, &Replayer), join: &Join, read: Hour, first: Hour) -> Result<(), String> {
        let gaps = carry::gaps(read, first);
        let (carry, seed) = (dataset.decl.carry, seed_of(dataset.registration));
        match &mut dataset.writer {
            Writer::History(history) => {
                if gaps.is_empty() {
                    history.carry_spans(carry::parent_spans(file, parent.dir(), &dataset.name, read)?);
                }
            }
            Writer::Log(_) => {
                let (reader, line) = parent.opened();
                let form = carry::parent_form(&reader, &dataset.name)?;
                let amended = decl_form(tables, format!("{}{}", dataset.name, recording::AMENDED), FormKind::Log, carry, seed, dataset.registration.descriptor().version);
                let fields = logs::fields(dataset.registration.descriptor(), dataset.decl);
                let table = tables.declare(TableSpec::log(TableId::Form(amended), &logs::amended_kinds(&fields, logs::keyed(dataset.decl))));
                dataset.tables.push((table, true));
                if let Writer::Log(log) = &mut dataset.writer {
                    log.inherit((reader, line), logs::Inherited { parent: join.parent, read, form, table });
                }
            }
            Writer::Series(_) | Writer::Chain { .. } | Writer::Charted(_) | Writer::Counts(_) | Writer::Withheld => {}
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
            Writer::Chain { series: None, .. } | Writer::History(_) | Writer::Log(_) | Writer::Counts(_) | Writer::Withheld => {}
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
                        chain.hour(tables, fold.shown(), keys, &labels, changed, first)?;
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
                    Writer::Chain { .. } | Writer::Charted(_) | Writer::Withheld => {}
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
        let facts = &self.facts;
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
            (Some(join), Some(file)) if join.carried => match Replayer::open(file, join.parent) {
                Err(why) => {
                    for idx in carried_indices {
                        if let Some(carry) = &self.datasets[idx].carry {
                            carry.seeded(tables, Err(why.clone()));
                        }
                    }
                }
                Ok(parent) => {
                    let asks: Vec<(usize, String, Option<u32>)> = carried_indices
                        .iter()
                        .map(|&idx| (idx, self.datasets[idx].name.clone(), self.datasets[idx].fold.reach()))
                        .collect();
                    let read_results: Vec<(usize, Result<(carry::Handed, Hour), String>)> = parent
                        .reader()
                        .spread(asks, |(idx, name, reach)| (idx, carry::parent_records(file, parent.dir(), join, &name, reach)));
                    let mut outcomes: Vec<Option<Result<Hour, String>>> = vec![None; self.datasets.len()];
                    let mut kept_spans: Vec<(usize, Hour, Hour)> = Vec::new();
                    for (idx, result) in read_results {
                        match result {
                            Err(why) => outcomes[idx] = Some(Err(why)),
                            Ok((carry::Handed::Whole(records), read)) => {
                                outcomes[idx] = Some(self.datasets[idx].fold.import(&records).map(|()| read));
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
                    if !kept_spans.is_empty() {
                        let span_map: std::collections::HashMap<usize, (Hour, Hour)> = kept_spans.iter().map(|&(idx, from, through)| (idx, (from, through))).collect();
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
                            for (idx, _, _) in kept_spans {
                                outcomes[idx] = Some(Err(why.clone()));
                            }
                        }
                    }
                    let mut series_asks: Vec<(usize, String, Hour)> = Vec::new();
                    for &idx in &carried_indices {
                        if let Some(Ok(read)) = outcomes[idx] {
                            let dataset = &mut self.datasets[idx];
                            dataset.fold.joined(dataset::fold::Seam { last: parent.dir().through, first: begin.start.first, handed: read });
                            dataset.at_load = Self::prepare_at_load(dataset, (file, &parent), begin.start.first, read, facts);
                            for hour in carry::gaps(read, begin.start.first) {
                                dataset.fold.gap(hour);
                            }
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
        if let Some(previous) = begin.committed.filter(|file| !file.runs().is_empty()) {
            let stale = cache::stale_forms(previous);
            if !stale.is_empty() {
                tables.retain_versions(|decl| stale.keep_form(decl));
            }
        }
        Ok(())
    }

    fn hour(&mut self, hour: &HourIn<'_>, tables: &mut FormTables<'_>) -> io::Result<()> {
        if hour.first {
            let seen = branch_links::store_counters(hour.store);
            for dataset in &mut self.datasets {
                Self::take_up_at_load(dataset, seen);
            }
        }
        let engaged = &mut self.engaged;
        let engaged_rows = {
            let mut folds: Vec<&mut Folding> = self.datasets.iter_mut().map(|dataset| &mut dataset.fold).collect();
            self.driver.hour_with(hour.hour, hour.first, hour.store, &mut folds, || engaged.compute(hour))?
        };
        for dataset in &mut self.datasets {
            Self::write(dataset, tables, hour.hour, hour.first)?;
            if let Some(carry) = &mut dataset.carry
                && !matches!(dataset.fold, Folding::Off)
            {
                let kept = carry.kept();
                let applied = !hour.first && !self.resumed && carry.apply_changed(tables, |put| if kept { dataset.fold.changed_kept_with(put) } else { dataset.fold.changed_with(put) });
                if !applied {
                    if hour.first || self.resumed {
                        let _ = if kept { dataset.fold.changed_kept_with(&mut |_, _| {}) } else { dataset.fold.changed_with(&mut |_, _| {}) };
                    }
                    carry.hour(tables, if kept { dataset.fold.kept() } else { dataset.fold.records() });
                }
            }
        }
        self.engaged.apply(hour.first, engaged_rows, tables);
        self.resumed = false;
        self.last = Some(hour.hour);
        Ok(())
    }

    fn end_run(&mut self, last: Hour, tables: &mut FormTables<'_>) -> io::Result<()> {
        for dataset in &mut self.datasets {
            Self::end(dataset, tables, last)?;
        }
        self.last = None;
        Ok(())
    }

    fn save(&self) -> io::Result<Vec<u8>> {
        if self.last.is_none() {
            return Ok(Vec::new());
        }
        let mut w = WireWriter::default();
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
                Writer::Withheld => {}
            }
            if dataset.carry.as_ref().is_some_and(|carry| !carry.is_blind()) && !matches!(dataset.fold, Folding::Off) {
                w.u8(2);
            } else {
                let records = dataset.fold.records();
                w.u8(u8::from(records.is_some()));
                if let Some(records) = records {
                    save::records(&mut w, &records);
                }
            }
        }
        self.engaged.save(&mut w);
        Ok(w.bytes)
    }

    fn load(&mut self, saved: &[u8], committed: &RecordingFile) -> io::Result<()> {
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
        let mut open_asks: Vec<(usize, u32, String, Option<u32>)> = Vec::new();
        for _ in 0..r.usize().map_err(save::codec)? {
            let name = r.str().map_err(save::codec)?;
            let idx = self.datasets.iter().position(|dataset| *dataset.name == *name).ok_or_else(|| save::invalid(format!("the derived forms saved {name}, which this build does not write")))?;
            let dataset = &mut self.datasets[idx];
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
                Writer::Withheld => {}
            }
            let mut fold = Folding::open(dataset.registration, &dataset.instance, facts);
            let reach = fold.reach();
            let stopped = |why: String| save::invalid(format!("{} cannot be continued after a stop: {why}", dataset.name));
            match r.u8().map_err(save::codec)? {
                0 => return Err(save::invalid(format!("{} cannot be continued after a stop: its fold keeps no state it can hand over", dataset.name))),
                1 => {
                    let records = save::records_of(&mut r).map_err(save::codec)?;
                    fold.import(&records).map_err(stopped)?;
                    dataset.fold = fold;
                    if let Some(carry) = &mut dataset.carry {
                        carry.reaches(reach);
                        carry.resume(Some(&records));
                        dataset.reseed = reach.is_some();
                    }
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
            let results: Vec<(usize, Option<u32>, Result<carry::Open, String>)> = replayer
                .reader()
                .spread(open_asks, |(idx, table, name, reach)| (idx, reach, carry::open_records_in(committed, dir, open_run, open_through, table, &name, reach)));
            let mut kept_spans: std::collections::HashMap<usize, (Hour, Hour)> = std::collections::HashMap::new();
            for (idx, reach, result) in results {
                let open = result.map_err(save::invalid)?;
                let dataset = &mut self.datasets[idx];
                let stopped = |why: String| save::invalid(format!("{} cannot be continued after a stop: {why}", dataset.name));
                match open.handed {
                    carry::Handed::Whole(records) => dataset.fold.import(&records).map_err(stopped)?,
                    carry::Handed::Kept(kept) => {
                        dataset.fold.import_kept(&kept.records).map_err(stopped)?;
                        kept_spans.insert(idx, (kept.from, open.through));
                    }
                }
                if let Some(carry) = &mut dataset.carry {
                    carry.reaches(reach);
                    carry.resume(Some(&open.written));
                    dataset.reseed = reach.is_some();
                }
            }
            if !kept_spans.is_empty() {
                let replay_jobs: Vec<ReplayJob<'_>> = self
                    .datasets
                    .iter_mut()
                    .enumerate()
                    .filter_map(|(idx, dataset)| {
                        let &(from, through) = kept_spans.get(&idx)?;
                        Some(ReplayJob { registration: dataset.registration, fold: &mut dataset.fold, from, through })
                    })
                    .collect();
                replayer.replay_batch(facts, replay_jobs).map_err(save::invalid)?;
            }
        }
        self.engaged.load(&mut r)?;
        self.last = last;
        self.resumed = true;
        Ok(())
    }
}
