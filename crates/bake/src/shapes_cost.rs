use std::time::Instant;

use dataset::log::{Entry as LogEntry, Occurrence};
use dataset::stream::Decoder;
use dataset::stream_out::Light;
use dataset::stream_replay::{HistoryReplay, SeriesReplay};
use dataset::{Facts, Instance, Kind, Registration};
use fold_shapes::{Encode, Entry, LogForm, SpanWriter, TableWriter};
use replay_recording::columnar_frames::Recording;
use timeline::Span;

use crate::Cost;
use crate::drive::{Feed, Folding, Readers};
use crate::shapes::{Am, HistoryState, Lit, Occ, OpenRun, Shape, declared, mode, series_table, spans_of, table_of};

pub const LEVEL: i32 = 3;

#[derive(Clone, Debug, Default)]
pub struct Spent {
    pub name: &'static str,
    pub instance: String,
    pub form: &'static str,
    pub hours: u64,
    pub fold_ns: u64,
    pub form_ns: u64,
    pub raw: u64,
    pub compressed: u64,
    pub points: u64,
    pub max_points_hour: u64,
    pub changed_hours: u64,
    pub rows_max: u64,
    pub cells_max: u64,
    pub fixed_order: bool,
}

impl Spent {
    fn points(&mut self, n: usize) {
        self.points += n as u64;
        self.max_points_hour = self.max_points_hour.max(n as u64);
        self.changed_hours += u64::from(n > 0);
    }

    fn sized(&mut self, value: &impl Encode) {
        let mut raw = Vec::new();
        value.encode(&mut raw);
        self.raw = raw.len() as u64;
        self.compressed = zstd::bulk::compress(&raw, LEVEL).map_or(self.raw, |c| c.len() as u64);
    }
}

struct Driver<'a> {
    registration: Registration,
    first: i32,
    folds: Vec<Folding>,
    feed: Readers<'a>,
    costs: [Cost; 1],
    bytes: Vec<u8>,
}

impl Driver<'_> {
    fn step(&mut self, hour: i32, spent: &mut Spent) -> bool {
        let before = self.costs[0].fold_ns;
        self.feed.hour(hour, &mut self.folds, &mut self.costs).unwrap_or_else(|why| panic!("{} does not fold at hour {hour}: {why}", self.registration.name()));
        let started = Instant::now();
        self.bytes.clear();
        let changed = match self.registration.streams().filter(|_| !self.registration.chain()) {
            None => self.folds[0].chain().take(&mut self.bytes),
            Some(_) if hour == self.first => {
                self.folds[0].stream_take(&mut Vec::new());
                self.folds[0].stream_seed(&mut self.bytes);
                true
            }
            Some(_) => self.folds[0].stream_take(&mut self.bytes),
        };
        spent.fold_ns += self.costs[0].fold_ns - before + started.elapsed().as_nanos() as u64;
        spent.hours += 1;
        changed
    }
}

pub fn measure(recording: &Recording, stretches: &[(u32, i32, i32)], span: Span, facts: &Facts, registration: Registration, instance: &Instance, slice: i32) -> Spent {
    let name = registration.name();
    let shape = declared(name).map_or(Shape::Points, |(shape, _)| shape);
    let mut spent = Spent { name, instance: instance.to_string(), ..Spent::default() };
    let mut driver = Driver {
        registration,
        first: span.first(),
        folds: vec![Folding::open(registration, instance, facts)],
        feed: Readers::new(recording, stretches, &[registration], facts),
        costs: [Cost::default()],
        bytes: Vec::new(),
    };
    match registration.streams().filter(|_| !registration.chain()) {
        None => {
            spent.form = "table";
            let mut writer = TableWriter::new(mode(shape, slice));
            for hour in span.first()..=span.last() {
                let changed = driver.step(hour, &mut spent);
                if changed || hour == span.first() || writer.slice_start(hour) {
                    let started = Instant::now();
                    let state = driver.folds[0].chain().shown();
                    spent.rows_max = spent.rows_max.max(state.table.len() as u64);
                    spent.cells_max = spent.cells_max.max((state.table.len() * state.table.columns().len()) as u64);
                    let n = writer.push(hour, &table_of(state));
                    spent.form_ns += started.elapsed().as_nanos() as u64;
                    spent.points(n);
                }
            }
            let started = Instant::now();
            let form = writer.finish();
            spent.form_ns += started.elapsed().as_nanos() as u64;
            spent.fixed_order = form.order_fixed();
            spent.sized(&form);
        }
        Some(Kind::Series) => {
            spent.form = "series";
            let mut writer = TableWriter::new(mode(shape, slice));
            let (mut decoder, mut replay) = (Decoder::default(), SeriesReplay::default());
            for hour in span.first()..=span.last() {
                let changed = driver.step(hour, &mut spent);
                let started = Instant::now();
                let records = decoder.hour(hour, &driver.bytes).expect("a series hour decodes");
                replay.hour(hour, &records, |_| {});
                if changed || hour == span.first() || writer.slice_start(hour) {
                    let light = Lit(match replay.dark() {
                        Some(dark) => Light::Dark(dark.clone()),
                        None if replay.is_lit() => Light::Lit,
                        None => Light::Never,
                    });
                    let lines = replay.lines.iter().map(|(&k, (r, _))| (k, r.clone())).collect();
                    spent.rows_max = spent.rows_max.max(replay.lines.len() as u64);
                    spent.cells_max = spent.rows_max;
                    let n = writer.push(hour, &series_table(&light, &lines));
                    spent.points(n);
                }
                spent.form_ns += started.elapsed().as_nanos() as u64;
            }
            let form = writer.finish();
            spent.fixed_order = form.order_fixed();
            spent.sized(&form);
        }
        Some(Kind::History) => {
            spent.form = "spans";
            let mut writer = SpanWriter::new();
            let (mut decoder, mut replay) = (Decoder::default(), HistoryReplay::default());
            for hour in span.first()..=span.last() {
                let changed = driver.step(hour, &mut spent);
                let started = Instant::now();
                replay.hour(hour, &decoder.hour(hour, &driver.bytes).expect("a history hour decodes"));
                if changed || hour == span.first() {
                    let shown = replay.shown(i32::MIN);
                    let open: Vec<OpenRun> = shown.open.iter().map(|r| OpenRun { key: r.key, lane: r.lane, id: r.id, start: r.start, held_before: r.held_before }).collect();
                    spent.rows_max = spent.rows_max.max(open.len() as u64);
                    spent.cells_max = spent.rows_max;
                    let n = writer.push(hour, &spans_of(hour, &HistoryState { dark: shown.dark, open }));
                    spent.points(n);
                }
                spent.form_ns += started.elapsed().as_nanos() as u64;
            }
            spent.sized(&writer.finish());
        }
        Some(Kind::Log) => {
            spent.form = "log";
            let mut form: LogForm<Occ, Am, Lit> = LogForm::new();
            let mut light = Light::Never;
            for hour in span.first()..=span.last() {
                let changed = driver.step(hour, &mut spent);
                let started = Instant::now();
                if changed || hour == span.first() {
                    let entries = dataset::log::decode(hour, &driver.bytes).expect("a log hour decodes");
                    let mut kept = Vec::new();
                    for entry in entries {
                        match entry {
                            LogEntry::Sight => light = Light::Lit,
                            LogEntry::Dark(dark) => light = Light::Dark(dark),
                            LogEntry::Born(birth) => kept.push(Entry::Born { id: birth.id, birth: Occ(Occurrence::of(hour, birth)) }),
                            LogEntry::Amend(amendment) => kept.push(Entry::Amend { born: amendment.born, id: amendment.id, change: Am(amendment) }),
                            LogEntry::Seed => {}
                        }
                    }
                    spent.points(kept.len());
                    form.push(hour, Lit(light.clone()), kept);
                }
                spent.form_ns += started.elapsed().as_nanos() as u64;
            }
            spent.rows_max = form.births() as u64;
            spent.sized(&form);
        }
    }
    spent
}

pub fn last_state(recording: &Recording, stretches: &[(u32, i32, i32)], span: Span, facts: &Facts, registration: Registration, instance: &Instance) -> dataset::State {
    let mut spent = Spent::default();
    let mut driver = Driver { registration, first: span.first(), folds: vec![Folding::open(registration, instance, facts)], feed: Readers::new(recording, stretches, &[registration], facts), costs: [Cost::default()], bytes: Vec::new() };
    for hour in span.first()..=span.last() {
        driver.step(hour, &mut spent);
    }
    driver.folds[0].chain().shown().clone()
}
