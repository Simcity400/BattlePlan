use std::io;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use dataset::level::{Held, LEVELS, Population, RECORDED};
use dataset::stream::Decoder;
use dataset::stream_replay::{HistoryReplay, Run};
use dataset::testing::{Campaign, Coverage, HourPlan, Op, Plan, RunPlan};
use dataset::{Instance, Kind, Registration};
use replay_data::rows::TableId;
use dataset::stream::{Dark, Reading};
use dataset::stream_out::SeriesOut;
use dataset::{Hour, Level, Stream};
use timeline::{Cache, CacheKey, Span, ViewKey};

use crate::drive::{self, Feed, Folding, Lane, Readers};
use crate::streams::{self, StreamLane};
use crate::test_fold::{Hours, Scripted, text};
use crate::{Cost, Done};

pub(crate) struct Ramp {
    out: SeriesOut,
}

impl Ramp {
    pub(crate) fn new() -> Self {
        Self { out: SeriesOut::new("no row") }
    }
}

impl Stream for Ramp {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        for key in 0..3u64 {
            if (i64::from(at.hour) + key as i64).rem_euclid(5) == 0 {
                self.out.set(key, Reading::Value(i64::from(at.hour) / 7 + key as i64));
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    Series(BTreeMap<u64, Held>),
    History(Option<Dark>, BTreeSet<(u64, u64, bool)>),
}

pub(crate) enum Viewer {
    Series(Population),
    History(HistoryReplay),
}

impl Viewer {
    pub(crate) fn new(registration: Registration) -> Self {
        match registration.streams() {
            Some(Kind::History) => Viewer::History(HistoryReplay::default()),
            _ => Viewer::Series(Population::default()),
        }
    }

    pub(crate) fn hour(&mut self, decoder: &mut Decoder, hour: i32, bytes: &[u8]) -> Seen {
        let records = decoder.hour(hour, bytes).unwrap();
        match self {
            Viewer::Series(population) => {
                population.hour(hour, &records);
                Seen::Series(population.state.iter().filter(|(_, held)| **held != Held::Absent).map(|(&key, held)| (key, held.clone())).collect())
            }
            Viewer::History(replay) => {
                replay.hour(hour, &records);
                Seen::History(replay.dark().cloned(), replay.shown(i32::MIN).open.iter().map(|run| (run.key, run.lane, !run.held_before && run.start == hour)).collect())
            }
        }
    }

    pub(crate) fn runs(&self) -> Vec<Run> {
        match self {
            Viewer::History(replay) => replay.shown(i32::MIN).runs,
            Viewer::Series(_) => Vec::new(),
        }
    }
}

pub(crate) fn stream_hours(campaign: &Campaign, registration: Registration, instance: &Instance, chunk: Span) -> Vec<(i32, Vec<u8>)> {
    let mut folds = vec![Folding::open(registration, instance, &campaign.facts)];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[registration], &campaign.facts);
    let mut costs = [Cost::default()];
    let mut scratch = Vec::new();
    (chunk.first()..=chunk.last())
        .map(|hour| {
            feed.hour(hour, &mut folds, &mut costs).unwrap();
            if registration.chain() {
                folds[0].chain().take(&mut Vec::new());
            }
            let mut bytes = Vec::new();
            if hour == chunk.first() {
                scratch.clear();
                folds[0].stream_take(&mut scratch);
                folds[0].stream_seed(&mut bytes);
            } else {
                folds[0].stream_take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect()
}

pub(crate) fn viewed(registration: Registration, hours: &[(i32, Vec<u8>)]) -> (Vec<Seen>, Viewer) {
    let mut viewer = Viewer::new(registration);
    let mut decoder = Decoder::default();
    let seen = hours.iter().map(|(hour, bytes)| viewer.hour(&mut decoder, *hour, bytes)).collect();
    (seen, viewer)
}

fn keys(name: &str, chunk: Span) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, CacheKey::new(b"recording".to_vec(), 1, ViewKey::new(name).param("chunk", chunk.first().to_string()).param("level", format!("{level:?}")), 1))).collect()
}

pub(crate) fn read_back(cache: &Cache, keys: &[(Level, CacheKey)], chunk: Span) -> Vec<Vec<(i32, Vec<u8>)>> {
    keys.iter()
        .map(|(level, key)| {
            let span = level.span(chunk);
            let mut cursor = cache.open_stream(key, span).unwrap().expect("a stored stream");
            assert_eq!(cursor.verify().unwrap(), None, "{level:?} verifies");
            let mut out = Vec::new();
            cursor.each_hour(span.first(), span.last(), |h, b| out.push((h, b.to_vec()))).unwrap();
            out
        })
        .collect()
}

fn rows(hour: i32) -> Vec<(u32, Vec<widget_core::model::Cell>)> {
    vec![(1, vec![text(&format!("hour {hour}"))])]
}

fn job(cache: &Cache, chunk: Span, kill: Option<i32>) -> Option<(Done, Done)> {
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("chain").param("chunk", chunk.first().to_string()), 1))];
    let mut stream = [StreamLane::new(1, keys("ramp", chunk), chunk)];
    let mut folds = [Folding::Chain(Box::new(Scripted::new(&["name"], rows))), Folding::Stream(Box::new(Ramp::new()))];
    let mut feed = Hours { stop: kill.map(|at| (&stop, at)) };
    drive::produce(cache, chunk, &mut lanes, &mut stream, &mut folds, &mut feed, &stop);
    if kill.is_some() {
        return None;
    }
    let chain = match drive::finish(cache, chunk, &mut lanes[0]) {
        drive::Finished::Done(done) => done.unwrap(),
        drive::Finished::Rebuild => panic!("the chain was found damaged"),
    };
    let stream = match streams::finish(cache, chunk, &mut stream[0]) {
        streams::Finished::Done(done) => done.unwrap(),
        streams::Finished::Rebuild => panic!("the stream was found damaged"),
    };
    Some((chain, stream))
}

fn expected(chunk: Span) -> Vec<(i32, Vec<u8>)> {
    let mut ramp = Ramp::new();
    let mut out = Vec::new();
    for hour in chunk.first()..=chunk.last() {
        ramp.hour(&Hour::new(hour, false, &[], &[], &[]));
        let mut bytes = Vec::new();
        if hour == chunk.first() {
            ramp.take(&mut Vec::new());
            ramp.seed(&mut bytes);
        } else {
            ramp.take(&mut bytes);
        }
        out.push((hour, bytes));
    }
    out
}

#[test]
fn one_pass_writes_a_chain_and_a_stream_with_its_levels_and_a_killed_run_resumes_to_the_same_bytes() {
    let chunk = Span::new(4_100, 5_300).unwrap();
    let whole = crate::test_fold::temp_dir("stream-one-pass");
    let cache = Cache::new(&whole.0, u64::MAX).unwrap();
    assert_eq!(job(&cache, chunk, None), Some((Done::Baked, Done::Baked)), "one pass bakes both units");
    let stored = read_back(&cache, &keys("ramp", chunk), chunk);
    let hours = expected(chunk);
    assert_eq!(stored[0], hours, "the hour file holds what the stream emitted, a seed first");
    let levels = dataset::level::build(chunk, &hours).unwrap();
    for (l, &shift) in LEVELS.iter().enumerate() {
        assert_eq!(stored[l + 1], levels[l], "the level of 2^{shift} hours is the hour stream's levels");
    }
    let killed = crate::test_fold::temp_dir("stream-killed");
    let cache2 = Cache::new(&killed.0, u64::MAX).unwrap();
    assert_eq!(job(&cache2, chunk, Some(chunk.first() + 700)), None);
    assert_eq!(job(&cache2, chunk, None), Some((Done::Baked, Done::Baked)), "the resumed run finishes both units");
    assert_eq!(read_back(&cache2, &keys("ramp", chunk), chunk), stored, "a killed and resumed run stores the same bytes as a straight one");
}

#[test]
fn a_stream_unit_is_whole_only_when_its_hour_file_and_every_level_are() {
    let chunk = Span::new(4_100, 5_300).unwrap();
    let root = crate::test_fold::temp_dir("stream-whole");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    job(&cache, chunk, None).unwrap();
    let keys = keys("ramp", chunk);
    assert_eq!(dataset::stream_frontier(&cache, &keys, chunk).unwrap(), Some(chunk.last()), "a whole unit shows through its last hour");
    std::fs::remove_file(cache.stream_path(&keys[3].1)).unwrap();
    assert_eq!(dataset::stream_frontier(&cache, &keys, chunk).unwrap(), None, "a unit missing one level is not whole");
    assert!(streams::discard(&cache, &keys).unwrap());
    assert!(keys.iter().all(|(_, k)| !cache.stream_path(k).exists()), "a discard removes every file of the unit");
}

#[test]
fn a_stream_unit_publishes_and_its_damage_takes_the_manifest_back() {
    let chunk = Span::new(0, 47).unwrap();
    let root = crate::test_fold::temp_dir("stream-publish");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let manifest = dataset::Manifest { recording: crate::open::recording(vec![7; 8], 1, &[(1, 0, 47)], None), span: chunk };
    let keys = keys("ramp", chunk);
    let publication = crate::Publication::default();
    publication.settle(&cache, &manifest, &[crate::Settled { key: &keys[0].1, chunk, done: Some(Done::Baked), damaged: false, stream: true }]).unwrap();
    publication.finish(&cache, &manifest).unwrap();
    assert!(dataset::read_manifests(&cache, &[7; 8]).unwrap().is_empty(), "nothing is published before the stream unit exists");
    job(&cache, chunk, None).unwrap();
    publication.settle(&cache, &manifest, &[crate::Settled { key: &keys[0].1, chunk, done: Some(Done::Baked), damaged: false, stream: true }]).unwrap();
    publication.finish(&cache, &manifest).unwrap();
    assert_eq!(dataset::read_manifests(&cache, &[7; 8]).unwrap(), std::slice::from_ref(&manifest), "a baked stream unit publishes the manifest");
    publication.settle(&cache, &manifest, &[crate::Settled { key: &keys[0].1, chunk, done: Some(Done::Skipped(crate::Skip::ReadersPresent)), damaged: true, stream: true }]).unwrap();
    assert!(dataset::read_manifests(&cache, &[7; 8]).unwrap().iter().all(|m| *m != manifest), "a damaged stream unit takes its manifest back");
}

fn seen_of(plan: &dataset::testing::Plan, registration: dataset::Registration, instance: &dataset::Instance) -> (Vec<BTreeMap<u64, Held>>, Vec<Run>) {
    let campaign = plan.write();
    let (seen, viewer) = viewed(registration, &stream_hours(&campaign, registration, instance, campaign.span));
    let series = seen
        .into_iter()
        .map(|view| match view {
            Seen::Series(lines) => lines,
            Seen::History(..) => BTreeMap::new(),
        })
        .collect();
    (series, viewer.runs())
}

fn defaults(registration: dataset::Registration) -> dataset::Instance {
    let descriptor = registration.descriptor();
    descriptor.instance(descriptor.defaults())
}

fn lit(lines: &[(u64, Held)]) -> BTreeMap<u64, Held> {
    lines.iter().cloned().chain([(RECORDED, Held::Value(1))]).collect()
}

fn dark(dark: Dark) -> BTreeMap<u64, Held> {
    [(RECORDED, Held::Dark(dark))].into_iter().collect()
}

fn missing(why: &str) -> Held {
    Held::Missing(Arc::from(why))
}

#[test]
fn the_game_score_series_says_why_a_total_is_missing_and_goes_dark_while_scores_are_not_complete() {
    let hours = vec![
        HourPlan::recorded(Vec::new()),
        HourPlan::recorded(vec![Op::Score { slot: 0, total: Some(None) }, Op::Score { slot: 2, total: Some(Some(7)) }]),
        HourPlan::recorded(vec![Op::Score { slot: 1, total: None }]),
        HourPlan::recorded(Vec::new()).covered(TableId::CountryGameScores, Coverage::Truncated),
        HourPlan::gap(),
        HourPlan::recorded(Vec::new()),
    ];
    let registration = native_world::DATASETS[0];
    let (seen, _) = seen_of(&Plan::new(vec![RunPlan::new(hours)]), registration, &defaults(registration));
    let not_recorded = missing("The total score was not recorded: CountryGameScoreInputs was not complete");
    assert_eq!(seen[0], lit(&[(0, Held::Value(20)), (1, Held::Value(21)), (2, Held::Value(22)), (3, Held::Value(23))]), "every country's total, keyed by the slot holding its id");
    assert_eq!(seen[1], lit(&[(0, not_recorded.clone()), (1, Held::Value(21)), (2, Held::Value(7)), (3, Held::Value(23))]), "a total not recorded says why, from the row's own reason");
    assert_eq!(seen[2], lit(&[(0, not_recorded.clone()), (2, Held::Value(7)), (3, Held::Value(23))]), "a country with no row is absent, not zero");
    assert_eq!(seen[3], dark(Dark::Blind(Arc::from("Country game scores read only in part at this hour (1 rows not read)"))), "a table read in part is dark for every key");
    assert_eq!(seen[4], dark(Dark::Gap(Arc::from(drive::GAP))), "an hour no session recorded is a gap");
    assert_eq!(seen[5], lit(&[(0, not_recorded), (2, Held::Value(7)), (3, Held::Value(23))]), "the next recorded hour lists every key again");
}

#[test]
fn a_score_seeded_after_a_blind_hour_lists_what_a_continuous_run_shows() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(Vec::new()).covered(TableId::CountryGameScores, Coverage::Truncated), HourPlan::recorded(Vec::new())];
    let campaign = Plan::new(vec![RunPlan::new(hours)]).write();
    let registration = Registration::Stream(&native_world::score::DATASET);
    let instance = defaults(registration);
    let (continuous, _) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
    let last = campaign.span.last();
    let (cold, _) = viewed(registration, &stream_hours(&campaign, registration, &instance, Span::new(last, last).unwrap()));
    assert_eq!(cold.last(), continuous.last(), "a stream started cold after a blind hour lists every row, as the continuous run does");
}

#[test]
fn a_score_whose_id_no_slot_holds_is_withheld_and_comes_back_with_its_holder() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Release { slot: 2, number: 2 }]), HourPlan::recorded(vec![Op::Hold { slot: 2, number: 2 }])];
    let registration = Registration::Stream(&native_world::score::DATASET);
    let (seen, _) = seen_of(&Plan::new(vec![RunPlan::new(hours)]), registration, &defaults(registration));
    assert_eq!(seen[1], lit(&[(0, Held::Value(20)), (1, Held::Value(21)), (3, Held::Value(23))]), "a country id no slot holds has no line");
    assert_eq!(seen[2], lit(&[(0, Held::Value(20)), (1, Held::Value(21)), (2, Held::Value(22)), (3, Held::Value(23))]), "it comes back keyed by the slot that holds it again");
}

static SLOTTED_DESCRIPTOR: dataset::Descriptor = dataset::Descriptor {
    name: "test.slotted",
    version: 1,
    title: "Battalions by slot",
    shape: dataset::Shape::Series,
    key: "The ArmyTotals slot",
    columns: &[dataset::ColumnSpec::new("battalions", dataset::CellKind::Value, "battalions")],
    cadence: dataset::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "not recorded",
};

const SLOTTED: dataset::country_series::CountrySeries = dataset::country_series::CountrySeries {
    descriptor: &SLOTTED_DESCRIPTOR,
    inputs: &[dataset::fold::Input { table: TableId::ArmyTotals, columns: &["owner_battalions"], keyed: false }],
    key: dataset::country_series::Key::Slot,
    value: "owner_battalions",
    reasons: None,
    missing: "Battalions were not recorded",
    absent: "ArmyTotals holds no row for this slot",
    skip: &[3],
};

static SLOTTED_DATASET: dataset::StreamDataset = SLOTTED.dataset(|_, _| SLOTTED.open());

#[test]
fn a_declared_series_keyed_by_slot_writes_each_row_by_its_slot_and_never_a_skipped_key() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Total { slot: 0, battalions: Some(None) }]), HourPlan::recorded(vec![Op::Total { slot: 1, battalions: None }])];
    let registration = Registration::Stream(&SLOTTED_DATASET);
    let (seen, _) = seen_of(&Plan::new(vec![RunPlan::new(hours)]), registration, &defaults(registration));
    assert_eq!(seen[0], lit(&[(0, Held::Value(10)), (1, Held::Value(11)), (2, Held::Value(12))]), "each row by its own slot; the skipped slot never appears");
    let missing_total = missing("Battalions were not recorded at this hour");
    assert_eq!(seen[1], lit(&[(0, missing_total.clone()), (1, Held::Value(11)), (2, Held::Value(12))]), "a value not recorded, with no reason column, says so");
    assert_eq!(seen[2], lit(&[(0, missing_total), (2, Held::Value(12))]), "a slot with no row is absent");
}

#[test]
fn the_subjects_history_opens_and_closes_a_run_per_pair_and_a_gap_ends_runs_unseen() {
    let hours = vec![
        HourPlan::recorded(Vec::new()),
        HourPlan::recorded(vec![Op::Subject { overlord: 1, subject: 2, on: true }]),
        HourPlan::recorded(vec![Op::Subject { overlord: 0, subject: 1, on: false }]),
        HourPlan::gap(),
        HourPlan::recorded(Vec::new()),
    ];
    let registration = native_diplomacy::DATASETS[0];
    let (_, runs) = seen_of(&Plan::new(vec![RunPlan::new(hours)]), registration, &defaults(registration));
    let pair = |overlord: u64, subject: u64| (overlord << 32) | subject;
    let first = dataset::testing::FIRST_DAY * 24;
    assert_eq!(
        runs,
        vec![
            Run { key: pair(100, 101), lane: 100, start: first, id: 0, held_before: true, end: Some(first + 1), unseen: false },
            Run { key: pair(101, 102), lane: 101, start: first + 1, id: i64::from(first + 1), held_before: false, end: Some(first + 2), unseen: true },
            Run { key: pair(101, 102), lane: 101, start: first + 4, id: i64::from(first + 1), held_before: true, end: None, unseen: false },
        ],
        "a pair held when first seen began then or earlier, one that appears began that hour, and a gap ends what was open unseen"
    );
}

#[test]
fn the_two_state_datasets_emit_their_series_from_the_same_fold() {
    let hours = vec![
        HourPlan::recorded(Vec::new()),
        HourPlan::recorded(vec![Op::Total { slot: 0, battalions: Some(None) }, Op::Factories { slot: 1, military: Some(9) }]),
        HourPlan::recorded(vec![Op::Total { slot: 1, battalions: None }]).covered(TableId::CountryFactories, Coverage::NotRecorded),
    ];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let army = dataset::Registration::Chain(&dataset::army::DATASET);
    let (seen, _) = seen_of(&plan, army, &defaults(army));
    assert_eq!(seen[0], lit(&[(0, Held::Value(10)), (1, Held::Value(11)), (2, Held::Value(12)), (3, Held::Value(13))]), "army size per ArmyTotals slot");
    let no_total = missing("battalions was not recorded at this hour");
    assert_eq!(seen[1], lit(&[(0, no_total.clone()), (1, Held::Value(11)), (2, Held::Value(12)), (3, Held::Value(13))]), "a total not recorded is missing with its reason");
    assert_eq!(seen[2], lit(&[(0, no_total), (2, Held::Value(12)), (3, Held::Value(13))]), "a slot with no row is absent");
    let factories = dataset::Registration::Chain(&dataset::factories::DATASET);
    let (seen, _) = seen_of(&plan, factories, &defaults(factories));
    assert_eq!(seen[0], lit(&[(0, Held::Value(5)), (1, Held::Value(6)), (2, Held::Value(7)), (3, Held::Value(8))]), "the top-bar factory count per holder slot");
    assert_eq!(seen[1], lit(&[(0, Held::Value(5)), (1, Held::Value(9)), (2, Held::Value(7)), (3, Held::Value(8))]), "a changed count is set");
    assert_eq!(seen[2], dark(Dark::Blind(Arc::from("Country factories not recorded at this hour"))), "a table not recorded is dark");
}

struct Counted {
    shown: dataset::Shown<u32>,
    out: SeriesOut,
}

impl dataset::Fold for Counted {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        self.out.set(0, Reading::Value(i64::from(at.hour)));
        if self.shown.has(1) {
            self.shown.set_cell(1, 0, crate::test_fold::number(i64::from(at.hour)));
        } else {
            self.shown.set(1, crate::test_fold::key(1), vec![crate::test_fold::number(i64::from(at.hour))]);
        }
    }

    fn gap(&mut self, why: &str) {
        self.shown.refuse(Some(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn series(&mut self) -> Option<&mut SeriesOut> {
        Some(&mut self.out)
    }

    fn shown(&self) -> &dataset::State {
        self.shown.shown()
    }
}

fn counted() -> Counted {
    Counted { shown: dataset::Shown::new(vec![widget_core::model::Column::new("count", "count")]), out: SeriesOut::new("no row") }
}

#[test]
fn a_busy_stream_does_not_buffer_the_rest_of_another_lanes_pass() {
    let root = crate::test_fold::temp_dir("busy-stream");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let chunk = Span::new(0, 499).unwrap();
    let ramp = keys("ramp", chunk);
    let mut first = Vec::new();
    Ramp::new().seed(&mut first);
    let held = cache.stream_writer(&ramp[0].1, chunk, &first).unwrap();
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("chain").param("chunk", "0"), 1))];
    let mut stream = [StreamLane::new(1, ramp, chunk)];
    let mut folds = [Folding::Chain(Box::new(Scripted::new(&["name"], rows))), Folding::Stream(Box::new(Ramp::new()))];
    drive::produce(&cache, chunk, &mut lanes, &mut stream, &mut folds, &mut Hours { stop: None }, &stop);
    assert!(matches!(stream[0].done, Some(Ok(Done::Skipped(crate::Skip::WriterBusy)))), "the stream's writer was busy: {:?}", stream[0].done);
    assert!(lanes[0].done.as_ref().is_some_and(|done| done.is_ok()), "the chain lane ran its whole pass: {:?}", lanes[0].done);
    let mut buffered = Vec::new();
    folds[1].stream_take(&mut buffered);
    assert!(buffered.is_empty(), "the busy stream's fold held {} bytes at the end of the other lane's pass", buffered.len());
    drop(held);
}

#[test]
fn a_busy_chain_beside_its_own_series_does_not_buffer_its_cells() {
    let root = crate::test_fold::temp_dir("busy-chain");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let chunk = Span::new(0, 499).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("chain").param("chunk", "0"), 1);
    let held = drive::acquire(&cache, &key, chunk, || counted().shown.state()).unwrap().unwrap();
    let stop = AtomicBool::new(false);
    let mut lanes = [Lane::new(key)];
    let mut stream = [StreamLane::new(0, keys("counted", chunk), chunk)];
    let mut folds = [Folding::Chain(Box::new(counted()))];
    drive::produce(&cache, chunk, &mut lanes, &mut stream, &mut folds, &mut Hours { stop: None }, &stop);
    assert!(matches!(lanes[0].done, Some(Ok(Done::Skipped(crate::Skip::WriterBusy)))), "the chain's writer was busy: {:?}", lanes[0].done);
    assert!(stream[0].done.as_ref().is_some_and(|done| done.is_ok()), "the series lane ran its whole pass: {:?}", stream[0].done);
    assert!(!folds[0].chain().take(&mut Vec::new()), "the busy chain's cells were taken as the pass went, not held to its end");
    drop(held);
}

#[test]
fn a_subject_run_ends_at_its_recorded_expiry_even_when_the_row_stays() {
    let hours = vec![
        HourPlan::recorded(Vec::new()),
        HourPlan::recorded(vec![Op::SubjectEnds { overlord: 0, subject: 1, after: Some(3) }, Op::Subject { overlord: 1, subject: 2, on: true }]),
        HourPlan::recorded(vec![Op::Subject { overlord: 2, subject: 3, on: true }]),
        HourPlan::recorded(Vec::new()),
        HourPlan::recorded(vec![Op::SubjectEnds { overlord: 1, subject: 2, after: None }]),
        HourPlan::recorded(vec![Op::Subject { overlord: 2, subject: 3, on: true }]),
        HourPlan::recorded(Vec::new()),
    ];
    let registration = native_diplomacy::DATASETS[0];
    let (_, runs) = seen_of(&Plan::new(vec![RunPlan::new(hours)]), registration, &defaults(registration));
    let pair = |overlord: u64, subject: u64| (overlord << 32) | subject;
    let first = dataset::testing::FIRST_DAY * 24;
    assert_eq!(
        runs,
        vec![
            Run { key: pair(100, 101), lane: 100, start: first, id: 0, held_before: true, end: Some(first + 3), unseen: false },
            Run { key: pair(101, 102), lane: 101, start: first + 1, id: i64::from(first + 1), held_before: false, end: Some(first + 3), unseen: false },
            Run { key: pair(102, 103), lane: 102, start: first + 2, id: i64::from(first + 2), held_before: false, end: Some(first + 4), unseen: false },
            Run { key: pair(102, 103), lane: 102, start: first + 5, id: i64::from(first + 5), held_before: false, end: None, unseen: false },
        ],
        "a relation is open through the hour before its recorded end, closes when cancelled though its row stays, and a renewed relation is a run of its own"
    );
}

#[test]
fn a_recorded_score_has_the_same_game_units_in_a_bucket_and_at_the_edge() {
    let mut hours: Vec<HourPlan> = (0..16u8).map(|n| HourPlan::recorded(vec![Op::Score { slot: 0, total: Some(Some(n % 5 + 1)) }])).collect();
    hours.push(HourPlan::recorded(Vec::new()));
    let campaign = Plan { start: 8, ..Plan::new(vec![RunPlan::new(hours)]) }.write();
    let registration = native_world::DATASETS[0];
    let instance = defaults(registration);
    let decimals = native_world::score::SCORE.column("total").expect("the score's value column").decimals;
    assert_eq!(decimals, 5, "a recorded total is in hundred-thousandths of a game-score point");
    let chunk = campaign.span;
    let hours = stream_hours(&campaign, registration, &instance, chunk);
    let levels = dataset::level::build(chunk, &hours).unwrap();
    let mut reader = dataset::level::LevelReader::default();
    let mut buckets = BTreeMap::new();
    for (bucket, bytes) in &levels[0] {
        reader.entry(i64::from(*bucket), bytes, |at, b| {
            buckets.insert(at, b);
        }).unwrap();
    }
    reader.finish(|at, b| {
        buckets.insert(at, b);
    });
    let (seen, _) = viewed(registration, &hours);
    let bucket = dataset::level::bucket_of(chunk.first(), 4);
    let last = i32::try_from(dataset::level::bucket_start(bucket + 1, 4) - 1).unwrap();
    let Seen::Series(edge) = &seen[usize::try_from(last - chunk.first()).unwrap()] else { panic!("a series") };
    let summary = buckets[&bucket][&0].sum.summary_scaled(decimals);
    let at_edge = edge[&0].scaled(decimals).expect("a value").plotted();
    assert_eq!(summary.last, at_edge, "a bucket's last value and the hour's value are read in the same units");
    let Held::Value(raw) = edge[&0] else { panic!("a recorded total") };
    assert!((f64::from(at_edge) - raw as f64 * 1e-5).abs() < 1e-9, "the game's own scale: {raw} is {at_edge} points");
}

#[test]
fn extending_a_chunk_inside_its_last_bucket_rebuilds_that_bucket() {
    let registration = native_world::DATASETS[0];
    let instance = registration.descriptor().instance(registration.descriptor().defaults());
    let recording = crate::open::recording(vec![7; 8], 1, &[(1, 0, 4_319)], None);
    let (short, full) = (Span::new(0, 4_318).unwrap(), Span::new(0, 4_319).unwrap());
    let root = crate::test_fold::temp_dir("stream-extended");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    for chunk in [short, full] {
        let stop = AtomicBool::new(false);
        let mut stream = [StreamLane::new(0, streams::stream_keys(&recording, &instance, chunk), chunk)];
        let mut folds = [Folding::Stream(Box::new(Ramp::new()))];
        drive::produce(&cache, chunk, &mut Vec::<Lane>::new(), &mut stream, &mut folds, &mut Hours { stop: None }, &stop);
        assert!(matches!(streams::finish(&cache, chunk, &mut stream[0]), streams::Finished::Done(Ok(Done::Baked))), "hours {}..{} bake", chunk.first(), chunk.last());
    }
    let stored = read_back(&cache, &streams::stream_keys(&recording, &instance, full), full);
    let levels = dataset::level::build(full, &expected(full)).unwrap();
    for (l, &shift) in LEVELS.iter().enumerate() {
        assert_eq!(stored[l + 1], levels[l], "the level of 2^{shift} hours summarises the hours of the chunk it belongs to, not a shorter bake's");
    }
}

#[test]
fn a_busy_chain_releases_daily_before_images_while_its_series_runs() {
    let root = crate::test_fold::temp_dir("busy-chain-day");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let chunk = Span::new(0, 499).unwrap();
    let key = CacheKey::new(b"recording".to_vec(), 1, ViewKey::new("churning").param("chunk", "0"), 1);
    let held = drive::acquire(&cache, &key, chunk, || std::sync::Arc::new(dataset::State::default())).unwrap().unwrap();
    let stop = AtomicBool::new(false);
    let churning = crate::test_fold::Churning::new();
    let shown = std::sync::Arc::clone(&churning.shown);
    let days = std::sync::Arc::clone(&churning.days);
    let mut lanes = [Lane::new(key)];
    let mut stream = [StreamLane::new(0, keys("churning", chunk), chunk)];
    let mut folds = [Folding::Chain(Box::new(churning))];
    drive::produce(&cache, chunk, &mut lanes, &mut stream, &mut folds, &mut Hours { stop: None }, &stop);
    assert!(matches!(lanes[0].done, Some(Ok(Done::Skipped(crate::Skip::WriterBusy)))), "the chain's writer was busy: {:?}", lanes[0].done);
    assert!(stream[0].done.as_ref().is_some_and(|done| done.is_ok()), "the series lane ran its whole pass: {:?}", stream[0].done);
    let records = shown.lock().unwrap().day_records();
    assert!(records <= 48, "a row came and went every hour for 500 hours and the dead chain's day still holds {records} records");
    let taken = days.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(taken, 22, "the dead chain's day is taken once at the first hour and at each of the chunk's 21 day ends, not every quiet hour");
    drop(held);
}

struct Careless {
    out: SeriesOut,
    lights: bool,
}

impl Stream for Careless {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if self.lights {
            self.out.lit();
            self.out.set(dataset::level::RECORDED, Reading::Value(9));
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

#[test]
fn a_level_refusal_reaches_the_bake_outcome_by_its_own_text() {
    let chunk = Span::new(0, 47).unwrap();
    for (lights, named) in [(true, "coverage"), (false, "neither lit nor dark")] {
        let root = crate::test_fold::temp_dir("stream-refused");
        let cache = Cache::new(&root.0, u64::MAX).unwrap();
        let stop = AtomicBool::new(false);
        let mut stream = [StreamLane::new(0, keys("careless", chunk), chunk)];
        let mut folds = [Folding::Stream(Box::new(Careless { out: SeriesOut::new("no row"), lights }))];
        drive::produce(&cache, chunk, &mut Vec::<Lane>::new(), &mut stream, &mut folds, &mut Hours { stop: None }, &stop);
        let outcome = match streams::finish(&cache, chunk, &mut stream[0]) {
            streams::Finished::Done(done) => done,
            streams::Finished::Rebuild => panic!("a refusal is not damage to rebuild"),
        };
        let why = outcome.expect_err("a refused unit does not bake").to_string();
        assert!(why.contains(named), "the bake says why, in the level builder's own words: {why}");
    }
}

#[test]
fn a_subject_renewal_at_an_adjacent_stretch_and_chunk_boundary_keeps_both_runs() {
    let first_run = RunPlan::new(vec![HourPlan::recorded(Vec::new()); 6]);
    let mut renewed = vec![HourPlan::recorded(vec![Op::Subject { overlord: 0, subject: 1, on: true }])];
    renewed.extend(vec![HourPlan::recorded(Vec::new()); 5]);
    let campaign = Plan::new(vec![first_run, RunPlan::new(renewed)]).write();
    let registration = native_diplomacy::DATASETS[0];
    let instance = defaults(registration);
    let boundary = campaign.span.first() + 6;
    let chunks = [Span::new(campaign.span.first(), boundary - 1).unwrap(), Span::new(boundary, campaign.span.last()).unwrap()];
    let (_, continuous) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
    let chunked: Vec<(i32, Vec<u8>)> = chunks.iter().flat_map(|&chunk| stream_hours(&campaign, registration, &instance, chunk)).collect();
    let (_, read_through) = viewed(registration, &chunked);
    let pair = (100u64 << 32) | 101;
    let runs = |viewer: &Viewer| viewer.runs().iter().filter(|r| r.key == pair).map(|r| (r.start, r.end, r.held_before)).collect::<Vec<_>>();
    assert_eq!(runs(&continuous), vec![(campaign.span.first(), Some(boundary - 1), true), (boundary, None, false)], "a continuous fold closes the renewed relation and opens its successor, whose recorded start is that hour");
    assert_eq!(runs(&read_through), runs(&continuous), "a chunk baked on its own from the renewal reads through to the same two runs");
}

#[test]
fn a_cold_subject_seed_keeps_the_end_dated_by_its_own_row() {
    let first_run = RunPlan::new(vec![HourPlan::recorded(Vec::new()); 6]);
    let mut ending = vec![HourPlan::recorded(vec![Op::SubjectEnds { overlord: 0, subject: 1, after: Some(0) }])];
    ending.extend(vec![HourPlan::recorded(Vec::new()); 5]);
    let campaign = Plan::new(vec![first_run, RunPlan::new(ending)]).write();
    let registration = native_diplomacy::DATASETS[0];
    let instance = defaults(registration);
    let boundary = campaign.span.first() + 6;
    let mut folds = vec![Folding::open(registration, &instance, &campaign.facts)];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[registration], &campaign.facts);
    let mut costs = [Cost::default()];
    for hour in campaign.span.first()..=boundary {
        feed.hour(hour, &mut folds, &mut costs).unwrap();
        folds[0].stream_take(&mut Vec::new());
    }
    let mut folded = Vec::new();
    folds[0].stream_seed(&mut folded);
    let cold = stream_hours(&campaign, registration, &instance, Span::new(boundary, campaign.span.last()).unwrap());
    assert_eq!(folded, cold[0].1, "the seed at the hour a relation's own row ends it is the same bytes from a fold since the start and from a chunk starting cold there");
}

struct Scaled {
    out: SeriesOut,
    factor: i64,
    refuse_at: Option<i32>,
}

impl Scaled {
    fn new(factor: i64, refuse_at: Option<i32>) -> Self {
        Self { out: SeriesOut::new("no row"), factor, refuse_at }
    }
}

impl Stream for Scaled {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.out.lit();
        self.out.set(1, Reading::Value(i64::from(at.hour) * self.factor));
        if self.refuse_at == Some(at.hour) {
            self.out.set(dataset::level::RECORDED, Reading::Value(9));
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

fn versioned(name: &str, chunk: Span, version: u32) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, CacheKey::new(b"recording".to_vec(), 1, ViewKey::new(name).param("chunk", chunk.first().to_string()).param("level", format!("{level:?}")), version))).collect()
}

fn bake_one(cache: &Cache, chunk: Span, version: u32, stream: Scaled, stop_at: Option<i32>) -> io::Result<Done> {
    let stop = AtomicBool::new(false);
    let mut lanes = [StreamLane::new(0, versioned("scaled", chunk, version), chunk)];
    lanes[0].commit = 4;
    let mut folds = [Folding::Stream(Box::new(stream))];
    drive::produce(cache, chunk, &mut Vec::<Lane>::new(), &mut lanes, &mut folds, &mut Hours { stop: stop_at.map(|at| (&stop, at)) }, &stop);
    match streams::finish(cache, chunk, &mut lanes[0]) {
        streams::Finished::Done(done) => done,
        streams::Finished::Rebuild => Err(io::Error::other("rebuild")),
    }
}

fn scaled_hours(chunk: Span, factor: i64) -> Vec<(i32, Vec<u8>)> {
    let mut fresh = Scaled::new(factor, None);
    (chunk.first()..=chunk.last())
        .map(|hour| {
            fresh.hour(&Hour::new(hour, false, &[], &[], &[]));
            let mut bytes = Vec::new();
            if hour == chunk.first() {
                fresh.take(&mut Vec::new());
                fresh.seed(&mut bytes);
            } else {
                fresh.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect()
}

fn holds_only(cache: &Cache, keys: &[(Level, CacheKey)], chunk: Span, hours: &[(i32, Vec<u8>)], what: &str) {
    let stored = read_back(cache, keys, chunk);
    assert_eq!(stored[0], hours, "{what}: the unit holds only the corrected fold's hours");
    let levels = dataset::level::build(chunk, hours).unwrap();
    for (l, &shift) in LEVELS.iter().enumerate() {
        assert_eq!(stored[l + 1], levels[l], "{what}: its level of 2^{shift} hours summarises them");
    }
}

#[test]
fn a_refused_stream_hour_cannot_survive_into_a_successful_resume() {
    let chunk = Span::new(0, 47).unwrap();
    let root = crate::test_fold::temp_dir("stream-refused-resume");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let refused = bake_one(&cache, chunk, 1, Scaled::new(2, Some(30)), None).expect_err("the refused unit does not bake").to_string();
    assert!(refused.contains("coverage"), "the unit ends with the refusal's own text: {refused}");
    assert!(versioned("scaled", chunk, 1).iter().all(|(level, key)| cache.open_stream(key, level.span(chunk)).map_or(true, |c| c.is_none())), "nothing of the refused unit can be read");
    assert_eq!(bake_one(&cache, chunk, 2, Scaled::new(3, None), None).unwrap(), Done::Baked, "the corrected fold, a new version of its dataset, bakes the unit");
    holds_only(&cache, &versioned("scaled", chunk, 2), chunk, &scaled_hours(chunk, 3), "the corrected version");
}

#[test]
fn a_held_hour_prefix_cannot_certify_levels_from_a_corrected_fold() {
    let chunk = Span::new(0, 47).unwrap();
    let root = crate::test_fold::temp_dir("stream-held-prefix");
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let old = versioned("scaled", chunk, 1);
    assert_eq!(bake_one(&cache, chunk, 1, Scaled::new(2, Some(30)), Some(20)).unwrap(), Done::Stopped, "a stopped bake leaves a committed prefix");
    let held = cache.open_stream(&old[0].1, chunk).unwrap().expect("the old hour prefix is stored");
    let refused = bake_one(&cache, chunk, 1, Scaled::new(2, Some(30)), None).expect_err("the resumed old fold is refused at hour 30").to_string();
    assert!(refused.contains("reader holds"), "a held prefix is said to be held, not removed: {refused}");
    assert_eq!(bake_one(&cache, chunk, 2, Scaled::new(3, None), None).unwrap(), Done::Baked, "the corrected fold bakes under its raised version");
    holds_only(&cache, &versioned("scaled", chunk, 2), chunk, &scaled_hours(chunk, 3), "the new key");
    assert_ne!(cache.stream_path(&old[0].1), cache.stream_path(&versioned("scaled", chunk, 2)[0].1), "the old and new versions are different files");
    drop(held);
}

#[test]
fn a_backdated_subject_renewal_survives_a_cold_stretch_boundary() {
    let first_run = RunPlan::new(vec![HourPlan::recorded(Vec::new()); 6]);
    let mut renewed = vec![HourPlan::recorded(vec![Op::SubjectRenew { overlord: 0, subject: 1, back: 3 }])];
    renewed.extend(vec![HourPlan::recorded(Vec::new()); 5]);
    let campaign = Plan::new(vec![first_run, RunPlan::new(renewed)]).write();
    let registration = native_diplomacy::DATASETS[0];
    let instance = defaults(registration);
    let boundary = campaign.span.first() + 6;
    let chunks = [Span::new(campaign.span.first(), boundary - 1).unwrap(), Span::new(boundary, campaign.span.last()).unwrap()];
    let (_, continuous) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
    let chunked: Vec<(i32, Vec<u8>)> = chunks.iter().flat_map(|&chunk| stream_hours(&campaign, registration, &instance, chunk)).collect();
    let (_, read_through) = viewed(registration, &chunked);
    let pair = (100u64 << 32) | 101;
    let runs = |viewer: &Viewer| viewer.runs().iter().filter(|r| r.key == pair).map(|r| (r.start, r.end, r.held_before)).collect::<Vec<_>>();
    assert_eq!(runs(&continuous), vec![(campaign.span.first(), Some(boundary - 1), true), (boundary, None, true)], "a continuous fold closes the relation renewed with an earlier start and lists its successor as held before");
    assert_eq!(runs(&read_through), runs(&continuous), "a chunk baked on its own from the boundary reads through to the same two runs");
}

fn runs_of(viewer: &Viewer) -> Vec<(u64, i32, Option<i32>, i64, bool)> {
    viewer.runs().iter().map(|r| (r.key, r.start, r.end, r.id, r.held_before)).collect()
}

fn through_chunks(campaign: &Campaign, registration: dataset::Registration, instance: &dataset::Instance, chunks: &[Span]) -> Viewer {
    let bytes: Vec<(i32, Vec<u8>)> = chunks.iter().flat_map(|&chunk| stream_hours(campaign, registration, instance, chunk)).collect();
    viewed(registration, &bytes).1
}

#[test]
fn a_subject_starting_at_its_first_listed_hour_has_a_known_start() {
    let first_run = RunPlan::new(vec![HourPlan::recorded(Vec::new()); 6]);
    let mut renewed = vec![HourPlan::recorded(vec![Op::Subject { overlord: 0, subject: 1, on: true }])];
    renewed.extend(vec![HourPlan::recorded(Vec::new()); 5]);
    let campaign = Plan::new(vec![first_run, RunPlan::new(renewed)]).write();
    let registration = native_diplomacy::DATASETS[0];
    let instance = defaults(registration);
    let boundary = campaign.span.first() + 6;
    let (_, continuous) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
    let successor = continuous.runs().into_iter().find(|r| r.start == boundary).expect("the renewed relation's run");
    assert!(!successor.held_before, "a relation whose recorded start is the hour it is first listed began then: {successor:?}");
    let read = through_chunks(&campaign, registration, &instance, &[Span::new(campaign.span.first(), boundary - 1).unwrap(), Span::new(boundary, campaign.span.last()).unwrap()]);
    assert_eq!(runs_of(&read), runs_of(&continuous), "and a chunk baked on its own from that hour says the same");
}

#[test]
fn simultaneous_subject_renewals_keep_their_order_across_a_chunk_cut() {
    let mut hours = vec![
        HourPlan::recorded(vec![Op::SubjectRenew { overlord: 2, subject: 1, back: 0 }]),
        HourPlan::recorded(vec![Op::SubjectRenew { overlord: 0, subject: 2, back: 0 }]),
        HourPlan::recorded(Vec::new()),
        HourPlan::recorded(Vec::new()),
        HourPlan::recorded(vec![Op::SubjectRenew { overlord: 2, subject: 1, back: 0 }, Op::SubjectRenew { overlord: 0, subject: 2, back: 0 }]),
    ];
    hours.extend(vec![HourPlan::recorded(Vec::new()); 3]);
    let campaign = Plan::new(vec![RunPlan::new(hours)]).write();
    let registration = native_diplomacy::DATASETS[0];
    let instance = defaults(registration);
    let cut = campaign.span.first() + 4;
    let (_, continuous) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
    let read = through_chunks(&campaign, registration, &instance, &[Span::new(campaign.span.first(), cut - 1).unwrap(), Span::new(cut, campaign.span.last()).unwrap()]);
    let renewed: Vec<u64> = continuous.runs().iter().filter(|r| r.start == cut).map(|r| r.key).collect();
    assert_eq!(renewed.len(), 2, "both relations renew at the cut");
    assert!(renewed.windows(2).all(|w| w[0] < w[1]), "runs opened in one hour come in key order: {renewed:?}");
    assert_eq!(runs_of(&read), runs_of(&continuous), "a chunk cut at the renewals gives the same runs in the same order");
}

#[test]
fn two_runs_opened_in_one_hour_keep_one_order_through_a_seed_at_every_hour() {
    let hours = vec![
        HourPlan::recorded(vec![Op::SubjectRenew { overlord: 2, subject: 1, back: 0 }]),
        HourPlan::recorded(vec![Op::SubjectRenew { overlord: 0, subject: 2, back: 0 }, Op::Subject { overlord: 2, subject: 1, on: true }]),
    ];
    let campaign = Plan::new(vec![RunPlan::new(hours)]).write();
    let registration = native_diplomacy::DATASETS[0];
    let instance = defaults(registration);
    let (_, continuous) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
    let every: Vec<Span> = campaign.hours().map(|h| Span::new(h, h).unwrap()).collect();
    let read = through_chunks(&campaign, registration, &instance, &every);
    assert_eq!(runs_of(&read), runs_of(&continuous), "the tenfold run's shrunk plan: a seed at every hour gives the deltas' runs in their order");
}
