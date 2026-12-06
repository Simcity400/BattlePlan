use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dataset::{Fold, Hour, Shown, State};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Fixed, Reason, TextValue, Value};

use crate::Cost;
use crate::drive::Feed;

pub type Rows = fn(i32) -> Vec<(u32, Vec<Cell>)>;

pub struct Scripted {
    shown: Shown<u32>,
    rows: Rows,
}

impl Scripted {
    pub fn new(columns: &[&str], rows: Rows) -> Self {
        Self { shown: Shown::new(columns.iter().map(|c| Column::new(*c, *c)).collect()), rows }
    }
}

pub fn key(id: u32) -> RowKey {
    RowKey::new(format!("T{id}#{id}"))
}

impl Fold for Scripted {
    fn hour(&mut self, at: &Hour<'_>) {
        let rows = (self.rows)(at.hour);
        for id in self.shown.ids().collect::<Vec<_>>() {
            if !rows.iter().any(|(r, _)| *r == id) {
                self.shown.remove(id);
            }
        }
        for (id, cells) in rows {
            self.shown.set(id, key(id), cells);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

pub struct Mistaken {
    shown: Shown<u32>,
    at: i32,
    mistake: fn(&mut Shown<u32>),
}

impl Mistaken {
    pub fn new(at: i32, mistake: fn(&mut Shown<u32>)) -> Self {
        Self { shown: Shown::new(vec![Column::new("count", "count")]), at, mistake }
    }
}

impl Fold for Mistaken {
    fn hour(&mut self, at: &Hour<'_>) {
        if self.shown.has(1) {
            self.shown.set_cell(1, 0, number(i64::from(at.hour)));
        } else {
            self.shown.set(1, key(1), vec![number(i64::from(at.hour))]);
        }
        if at.hour == self.at {
            (self.mistake)(&mut self.shown);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

pub fn text(text: &str) -> Cell {
    Cell::Text(TextValue::from_option(Some(text), Reason::new("no name").expect("fixed reason")))
}

pub fn number(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

pub fn named(hour: i32) -> Vec<(u32, Vec<Cell>)> {
    vec![(1, vec![text(&format!("hour {hour}"))])]
}

pub fn state_of(columns: &[&str], rows: Rows, hour: i32) -> State {
    let mut fold = Scripted::new(columns, rows);
    fold.hour(&Hour::new(hour, true, &[], &[], &[]));
    fold.take(&mut Vec::new());
    fold.shown().clone()
}

pub struct Hours<'a> {
    pub stop: Option<(&'a AtomicBool, i32)>,
}

impl Feed for Hours<'_> {
    fn hour(&mut self, hour: i32, folds: &mut [crate::drive::Folding], _: &mut [Cost]) -> io::Result<()> {
        for fold in folds.iter_mut() {
            fold.hour(&Hour::new(hour, false, &[], &[], &[]));
        }
        if let Some((stop, at)) = self.stop
            && hour >= at
        {
            stop.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
}

pub struct TempDir(pub std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn temp_dir(name: &str) -> TempDir {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    TempDir(std::env::temp_dir().join(format!("bake-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
}

#[derive(Clone, Copy)]
pub enum Look {
    Touched,
    Holders,
    Number(replay_data::rows::TableId, &'static str),
    Text,
}

pub struct Touches {
    shown: Shown<u32>,
    look: Look,
}

impl Fold for Touches {
    fn hour(&mut self, at: &Hour<'_>) {
        let touched = match self.look {
            Look::Touched => at.input(0).touched().len(),
            Look::Holders => usize::from(at.holders().country(0).is_some()),
            Look::Number(table, name) => {
                let input = at.input(0);
                input.rows().into_iter().filter(|&(slot, _)| input.number(dataset::fold::column(table, name), slot).is_some()).count()
            }
            Look::Text => {
                let input = at.input(0);
                input.rows().into_iter().filter(|&(slot, _)| input.text(dataset::fold::column(replay_data::rows::TableId::TagHolders, "tag"), slot).is_some()).count()
            }
        };
        let count = number(i64::try_from(touched).unwrap_or(i64::MAX));
        if self.shown.has(1) {
            self.shown.set_cell(1, 0, count);
        } else {
            self.shown.set(1, key(1), vec![count]);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

fn looking(look: Look) -> Touches {
    Touches { shown: Shown::new(vec![Column::new("touched", "touched")]), look }
}

fn touches(look: Look) -> Box<dyn Fold> {
    Box::new(looking(look))
}

pub static MILITARY: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[dataset::fold::Input { table: replay_data::rows::TableId::CountryFactories, columns: &["military_total_raw"], keyed: false }],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::HourBefore,
    series: false,
    open: |_, _| touches(Look::Touched),
};

pub static NAVAL: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[dataset::fold::Input { table: replay_data::rows::TableId::CountryFactories, columns: &["naval_total_raw"], keyed: false }],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::HourBefore,
    series: false,
    open: |_, _| touches(Look::Touched),
};

pub static PEEKS: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[dataset::fold::Input { table: replay_data::rows::TableId::CountryFactories, columns: &["military_total_raw"], keyed: false }],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::HourBefore,
    series: false,
    open: |_, _| touches(Look::Holders),
};

pub static PARTIAL_HOLDERS: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[
        dataset::fold::Input { table: replay_data::rows::TableId::TagHolders, columns: &[], keyed: false },
        dataset::fold::Input { table: replay_data::rows::TableId::TagNames, columns: &[], keyed: true },
    ],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::HourBefore,
    series: false,
    open: |_, facts| dataset::fold::lent(looking(Look::Holders), facts, PARTIAL_HOLDERS.inputs),
};

pub static READS_NAVAL: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[dataset::fold::Input { table: replay_data::rows::TableId::CountryFactories, columns: &["military_total_raw"], keyed: false }],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::HourBefore,
    series: false,
    open: |_, _| touches(Look::Number(replay_data::rows::TableId::CountryFactories, "naval_total_raw")),
};

pub static READS_TAG: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[dataset::fold::Input { table: replay_data::rows::TableId::TagHolders, columns: &[], keyed: false }],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::HourBefore,
    series: false,
    open: |_, _| touches(Look::Text),
};

pub static RUN_START: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::RunStart,
    series: false,
    open: |_, _| touches(Look::Touched),
};

pub struct DayFault {
    shown: Shown<u32>,
    days: u32,
}

pub const DAY_FAULT: &str = "the second day could not be taken";

impl Fold for DayFault {
    fn hour(&mut self, at: &Hour<'_>) {
        if self.shown.has(1) {
            self.shown.set_cell(1, 0, number(i64::from(at.hour)));
        } else {
            self.shown.set(1, key(1), vec![number(i64::from(at.hour))]);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.days += 1;
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        (self.days >= 2).then_some(DAY_FAULT)
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

pub static FAULTS_AT_DAY: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::HourBefore,
    series: false,
    open: |_, _| Box::new(DayFault { shown: Shown::new(vec![Column::new("count", "count")]), days: 0 }),
};

pub struct Churning {
    pub shown: std::sync::Arc<std::sync::Mutex<Shown<u32>>>,
    pub days: std::sync::Arc<std::sync::atomic::AtomicU32>,
    out: dataset::stream_out::SeriesOut,
}

impl Churning {
    pub fn new() -> Self {
        Self { shown: std::sync::Arc::new(std::sync::Mutex::new(Shown::new(vec![Column::new("count", "count")]))), days: std::sync::Arc::default(), out: dataset::stream_out::SeriesOut::new("no row") }
    }
}

impl Fold for Churning {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        self.out.set(0, dataset::stream::Reading::Value(i64::from(at.hour)));
        let id = u32::try_from(at.hour).unwrap_or(0) + 10;
        let mut shown = self.shown.lock().unwrap();
        shown.set(id, key(id), vec![number(i64::from(at.hour))]);
        if shown.has(id - 1) {
            shown.remove(id - 1);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.lock().unwrap().refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.lock().unwrap().take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.days.fetch_add(1, Ordering::Relaxed);
        self.shown.lock().unwrap().take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        None
    }

    fn series(&mut self) -> Option<&mut dataset::stream_out::SeriesOut> {
        Some(&mut self.out)
    }

    fn shown(&self) -> &State {
        unreachable!("the churning fold's state is read through its shared handle")
    }

    fn state(&self) -> Arc<State> {
        self.shown.lock().unwrap().state()
    }
}

pub struct MistakenSeries {
    chain: Mistaken,
    out: dataset::stream_out::SeriesOut,
}

impl MistakenSeries {
    pub fn new(at: i32) -> Self {
        Self { chain: Mistaken::new(at, |s| s.set_cell(9, 0, number(1))), out: dataset::stream_out::SeriesOut::new("no row") }
    }
}

impl Fold for MistakenSeries {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        self.out.set(1, dataset::stream::Reading::Value(i64::from(at.hour)));
        self.chain.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.chain.gap(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.chain.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.chain.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.chain.fault()
    }

    fn series(&mut self) -> Option<&mut dataset::stream_out::SeriesOut> {
        Some(&mut self.out)
    }

    fn shown(&self) -> &State {
        self.chain.shown()
    }
}

pub struct Refusing {
    out: dataset::stream_out::SeriesOut,
    at: i32,
}

impl Refusing {
    pub fn new(at: i32) -> Self {
        Self { out: dataset::stream_out::SeriesOut::new("no row"), at }
    }
}

impl dataset::Stream for Refusing {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        self.out.set(1, dataset::stream::Reading::Value(1));
        if at.hour == self.at {
            self.out.set(dataset::level::RECORDED, dataset::stream::Reading::Value(9));
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(dataset::stream::Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

pub struct RefusingSeries {
    chain: Mistaken,
    out: dataset::stream_out::SeriesOut,
    at: i32,
}

impl RefusingSeries {
    pub fn new(at: i32) -> Self {
        Self { chain: Mistaken::new(i32::MAX, |_| {}), out: dataset::stream_out::SeriesOut::new("no row"), at }
    }
}

impl Fold for RefusingSeries {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        self.out.set(1, dataset::stream::Reading::Value(i64::from(at.hour)));
        if at.hour == self.at {
            self.out.set(dataset::level::RECORDED, dataset::stream::Reading::Value(9));
        }
        self.chain.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.chain.gap(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.chain.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.chain.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.chain.fault()
    }

    fn series(&mut self) -> Option<&mut dataset::stream_out::SeriesOut> {
        Some(&mut self.out)
    }

    fn shown(&self) -> &State {
        self.chain.shown()
    }
}

pub const FLICKER: &str = "the fold saw a bad reading once";

pub struct Flicker {
    chain: Mistaken,
    at: i32,
    now: i32,
    faulted: bool,
}

impl Flicker {
    pub fn new(at: i32) -> Self {
        Self { chain: Mistaken::new(i32::MAX, |_| {}), at, now: i32::MIN, faulted: false }
    }
}

impl Fold for Flicker {
    fn hour(&mut self, at: &Hour<'_>) {
        self.now = at.hour;
        self.faulted = false;
        self.chain.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.chain.gap(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.faulted |= self.now == self.at;
        self.chain.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.chain.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.faulted.then_some(FLICKER)
    }

    fn shown(&self) -> &State {
        self.chain.shown()
    }
}

pub struct Running {
    shown: Shown<u32>,
    sum: i64,
    hours: i64,
}

impl Fold for Running {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            (self.sum, self.hours) = (0, 0);
        }
        let input = at.input(0);
        if input.complete() {
            let military = dataset::fold::column(replay_data::rows::TableId::CountryFactories, "military_total_raw");
            self.sum += input.rows().into_iter().filter_map(|(slot, _)| input.number(military, slot)).sum::<i64>();
        }
        self.hours += 1;
        self.shown.refuse(None);
        self.shown.set(1, key(1), vec![number(self.sum), number(self.hours)]);
    }

    fn gap(&mut self, why: &str) {
        (self.sum, self.hours) = (0, 0);
        self.shown.clear();
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

pub static RUNNING: dataset::Dataset = dataset::Dataset {
    descriptor: &dataset::factories::FACTORIES,
    inputs: &[dataset::fold::Input { table: replay_data::rows::TableId::CountryFactories, columns: &["military_total_raw"], keyed: false }],
    stored: dataset::Stored::Chain,
    seed: dataset::Seed::RunStart,
    series: false,
    open: |_, _| Box::new(Running { shown: Shown::new(vec![Column::new("sum", "sum"), Column::new("hours", "hours")]), sum: 0, hours: 0 }),
};
