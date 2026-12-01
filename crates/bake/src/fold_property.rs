use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use dataset::testing::{Begin, Campaign, Coverage, HourPlan, Op, Plan, RunPlan, plans};
use replay_data::rows::TableId;
use widget_core::model::{Cell, RowKey};
use widget_core::Value;
use dataset::level::LEVELS;
use dataset::{Dataset, Fold, Instance, Level, Registration, State, StateCodec};
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use timeline::{Cache, CacheKey, Quality, Span, ViewKey};

use crate::drive::{self, Feed, Finished, Folding, Lane, Readers};
use crate::stream_tests::{Seen, stream_hours, viewed};
use crate::streams::{self, StreamLane};
use crate::verify::describe;
use crate::{Cost, Done};

pub(crate) fn instances() -> Vec<(&'static Dataset, Instance)> {
    let army = &dataset::army::DATASET;
    let factories = &dataset::factories::DATASET;
    let host = army.descriptor.params([("count", "host")]).unwrap();
    vec![
        (army, army.descriptor.instance(army.descriptor.defaults())),
        (army, army.descriptor.instance(host)),
        (factories, factories.descriptor.instance(factories.descriptor.defaults())),
    ]
}

pub(crate) fn streamed() -> Vec<(Registration, Instance)> {
    let mut out: Vec<(Registration, Instance)> = instances().into_iter().filter(|(d, _)| d.series).map(|(d, i)| (Registration::Chain(d), i)).collect();
    for &registration in native_world::DATASETS.iter().chain(native_diplomacy::DATASETS) {
        let descriptor = registration.descriptor();
        out.push((registration, descriptor.instance(descriptor.defaults())));
    }
    out
}

fn stream_seeded(campaign: &Campaign, registration: Registration, instance: &Instance, hour: i32) -> Seen {
    let hours = stream_hours(campaign, registration, instance, Span::new(hour, hour).unwrap());
    viewed(registration, &hours).0.remove(0)
}

fn open(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Box<dyn Fold> {
    (dataset.open)(instance, &campaign.facts)
}

pub(crate) fn hourly(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<State> {
    let mut folds = vec![drive::Folding::Chain(open(campaign, dataset, instance))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset]);
    let mut costs = [Cost::default()];
    let mut bytes = Vec::new();
    campaign
        .hours()
        .map(|hour| {
            feed.hour(hour, &mut folds, &mut costs).unwrap();
            bytes.clear();
            folds[0].chain().take(&mut bytes);
            folds[0].chain().shown().clone()
        })
        .collect()
}

pub(crate) fn seeded(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance, hour: i32) -> State {
    let mut folds = vec![drive::Folding::Chain(open(campaign, dataset, instance))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset]);
    feed.hour(hour, &mut folds, &mut [Cost::default()]).unwrap();
    folds[0].chain().take(&mut Vec::new());
    folds[0].chain().shown().clone()
}

fn day_end(span: Span, hour: i32) -> bool {
    span.day_end(span.day_of(hour)) == hour
}

fn daily(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<(i32, State)> {
    let mut folds = vec![drive::Folding::Chain(open(campaign, dataset, instance))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset]);
    let mut costs = [Cost::default()];
    let mut out = Vec::new();
    let mut held: Option<std::sync::Arc<State>> = None;
    let mut bytes = Vec::new();
    for hour in campaign.hours() {
        feed.hour(hour, &mut folds, &mut costs).unwrap();
        folds[0].chain().take(&mut Vec::new());
        let first = hour == campaign.span.first();
        if first || day_end(campaign.span, hour) {
            bytes.clear();
            let changed = folds[0].chain().take_day(&mut bytes);
            let state = held.get_or_insert_with(|| folds[0].chain().state());
            if changed && !first {
                timeline::Codec::apply_delta(&mut StateCodec, state, &bytes).unwrap();
            }
        }
        if let (Some(state), true) = (&held, day_end(campaign.span, hour)) {
            out.push((hour, (**state).clone()));
        }
    }
    out
}

fn same(what: &str, name: &Instance, hour: i32, a: &State, b: &State) -> Result<(), TestCaseError> {
    if a == b {
        return Ok(());
    }
    Err(TestCaseError::fail(format!("{what} at hour {hour} for {name}: {}", describe(a, b))))
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    Dir(std::env::temp_dir().join(format!("bake-property-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
}

struct Killing<'a> {
    feed: Readers<'a>,
    stop: Option<(&'a AtomicBool, i32)>,
}

impl Feed for Killing<'_> {
    fn hour(&mut self, hour: i32, folds: &mut [drive::Folding], costs: &mut [Cost]) -> io::Result<()> {
        self.feed.hour(hour, folds, costs)?;
        if let Some((stop, at)) = self.stop
            && hour >= at
        {
            stop.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
}

fn key(instance: &Instance, chunk: Span) -> CacheKey {
    level_key(instance, chunk, None)
}

fn level_key(instance: &Instance, chunk: Span, level: Option<Level>) -> CacheKey {
    let mut view = ViewKey::new(instance.name()).param("chunk", chunk.first().to_string());
    if let Some(level) = level {
        view = view.param("level", format!("{level:?}"));
    }
    for (name, value) in instance.params.iter() {
        view = view.param(name, value);
    }
    CacheKey::new(b"generated campaign".to_vec(), 1, view, instance.descriptor.version)
}

fn stream_keys(instance: &Instance, chunk: Span) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, level_key(instance, chunk, Some(level)))).collect()
}

pub(crate) struct Chunking<'a> {
    pub cuts: &'a [u8],
    pub order: &'a [u8],
    pub kill: (bool, u8, u8),
    pub commit: u8,
}

fn job(cache: &Cache, campaign: &Campaign, chunk: Span, kill: Option<i32>, commit: i32) -> Result<(), TestCaseError> {
    let units = instances();
    let mut registered: Vec<Registration> = units.iter().map(|(d, _)| Registration::Chain(d)).collect();
    let mut folds: Vec<Folding> = units.iter().map(|(d, i)| Folding::Chain(open(campaign, d, i))).collect();
    let mut streams: Vec<StreamLane> = Vec::new();
    for (registration, instance) in streamed() {
        let fold = match registration {
            Registration::Chain(_) => units.iter().position(|(_, i)| *i == instance).expect("a chain the property bakes"),
            Registration::Stream(_) => {
                registered.push(registration);
                folds.push(Folding::open(registration, &instance, &campaign.facts));
                folds.len() - 1
            }
        };
        let mut lane = StreamLane::new(fold, stream_keys(&instance, chunk), chunk);
        lane.commit = commit;
        streams.push(lane);
    }
    let mut lanes: Vec<Lane> = units
        .iter()
        .map(|(_, i)| {
            let mut lane = Lane::new(key(i, chunk));
            lane.commit = commit;
            lane
        })
        .collect();
    let stop = AtomicBool::new(false);
    let mut feed = Killing { feed: Readers::new(&campaign.recording, &campaign.stretches, &registered), stop: kill.map(|at| (&stop, at)) };
    drive::produce(cache, chunk, &mut lanes, &mut streams, &mut folds, &mut feed, &stop);
    if kill.is_some() {
        for lane in &mut lanes {
            drop(lane.writer.take());
        }
        return Ok(());
    }
    for (lane, (_, instance)) in lanes.iter_mut().zip(&units) {
        match drive::finish(cache, chunk, lane) {
            Finished::Done(Ok(Done::Baked)) => {}
            Finished::Done(other) => return Err(TestCaseError::fail(format!("{instance} {}..{} ended {other:?}", chunk.first(), chunk.last()))),
            Finished::Rebuild => return Err(TestCaseError::fail(format!("{instance} {}..{} was found damaged", chunk.first(), chunk.last()))),
        }
    }
    for (lane, (_, instance)) in streams.iter_mut().zip(streamed()) {
        match streams::finish(cache, chunk, lane) {
            streams::Finished::Done(Ok(Done::Baked)) => {}
            streams::Finished::Done(other) => return Err(TestCaseError::fail(format!("the stream of {instance} {}..{} ended {other:?}", chunk.first(), chunk.last()))),
            streams::Finished::Rebuild => return Err(TestCaseError::fail(format!("the stream of {instance} {}..{} was found damaged", chunk.first(), chunk.last()))),
        }
    }
    Ok(())
}

fn chunked(campaign: &Campaign, chunking: &Chunking<'_>, hourly: &[Vec<State>], seen: &[Vec<Seen>]) -> Result<(), TestCaseError> {
    let span = campaign.span;
    let mut firsts: Vec<i32> = chunking.cuts.iter().map(|&c| span.first() + i32::from(c)).filter(|&h| h > span.first() && h <= span.last()).collect();
    firsts.sort_unstable();
    firsts.dedup();
    firsts.insert(0, span.first());
    let chunks: Vec<Span> = firsts.iter().enumerate().map(|(i, &first)| Span::new(first, firsts.get(i + 1).map_or(span.last(), |next| next - 1)).unwrap()).collect();
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let (_, kill_chunk, kill_at) = chunking.kill;
    let kill_chunk = usize::from(kill_chunk) % chunks.len();
    let commit = i32::from(chunking.commit.max(1));
    let mut visits: Vec<usize> = (0..chunks.len()).collect();
    visits.sort_by_key(|&at| (chunking.order.get(at).copied().unwrap_or(0), at));
    for &at in &visits {
        let chunk = chunks[at];
        let killed = (at == kill_chunk).then(|| chunk.first() + i32::from(kill_at) % (chunk.last() - chunk.first() + 1));
        if killed.is_some() {
            job(&cache, campaign, chunk, killed, commit)?;
        }
        job(&cache, campaign, chunk, None, commit)?;
    }
    for ((_, instance), states) in instances().iter().zip(hourly) {
        for &chunk in &chunks {
            let mut cursor = cache.open(&key(instance, chunk), chunk, StateCodec).unwrap().ok_or_else(|| TestCaseError::fail(format!("{instance} {}..{} is not stored", chunk.first(), chunk.last())))?;
            cursor.verify_chain().map_err(|why| TestCaseError::fail(format!("{instance} {}..{}: the stored chain does not check: {why}", chunk.first(), chunk.last())))?;
            for hour in chunk.first()..=chunk.last() {
                let position = cursor.seek(hour).unwrap();
                prop_assert_eq!(position.quality, Quality::Exact, "{} hour {}", instance, hour);
                let index = usize::try_from(hour - span.first()).unwrap();
                same("(c) stored against continuous", instance, hour, cursor.state().unwrap(), &states[index])?;
            }
        }
    }
    for ((registration, instance), seen) in streamed().into_iter().zip(seen) {
        for &chunk in &chunks {
            let keys = stream_keys(&instance, chunk);
            let stored = crate::stream_tests::read_back(&cache, &keys, chunk);
            let straight = stream_hours(campaign, registration, &instance, chunk);
            prop_assert_eq!(&stored[0], &straight, "(d) the hour stream of {} {}..{} is what a straight bake writes", instance, chunk.first(), chunk.last());
            let levels = dataset::level::build(chunk, &straight).unwrap();
            for (l, &shift) in LEVELS.iter().enumerate() {
                prop_assert!(stored[l + 1] == levels[l], "(d) the level of 2^{} hours of {} {}..{} is what a straight bake writes", shift, instance, chunk.first(), chunk.last());
            }
            let (read, _) = viewed(registration, &stored[0]);
            for (hour, view) in (chunk.first()..).zip(&read) {
                let index = usize::try_from(hour - span.first()).unwrap();
                prop_assert_eq!(view, &seen[index], "(c) the stream of {} read back at hour {} against continuous", instance, hour);
            }
            levels_against_the_hours(&instance, chunk, &stored[0], &stored)?;
        }
        if registration.streams() == Some(dataset::Kind::Series) {
            edges_against_the_hours(&cache, campaign, &instance, &chunks, &stream_hours(campaign, registration, &instance, campaign.span))?;
        }
    }
    Ok(())
}

struct Stored {
    chunks: Vec<Span>,
    files: Vec<Vec<timeline::StreamCursor>>,
}

impl Stored {
    fn open(cache: &Cache, instance: &Instance, chunks: &[Span]) -> Result<Self, TestCaseError> {
        let mut files = Vec::new();
        for &chunk in chunks {
            let mut each = Vec::new();
            for (level, key) in stream_keys(instance, chunk) {
                each.push(cache.open_stream(&key, level.span(chunk)).map_err(|e| TestCaseError::fail(e.to_string()))?.ok_or_else(|| TestCaseError::fail(format!("{instance} {level:?} {}..{} is not stored", chunk.first(), chunk.last())))?);
            }
            files.push(each);
        }
        Ok(Self { chunks: chunks.to_vec(), files })
    }
}

impl dataset::chart_read::Source for Stored {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        self.files[chunk][0].each_hour(from, through, |at, bytes| each(at, bytes)).map(|p| p.shows).map_err(|e| e.to_string())
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        self.files[chunk][level + 1].each_hour(from, through, |at, bytes| each(at, bytes)).map(|p| p.shows).map_err(|e| e.to_string())
    }
}

fn levels_against_the_hours(instance: &Instance, chunk: Span, hours: &[(i32, Vec<u8>)], stored: &[Vec<(i32, Vec<u8>)>]) -> Result<(), TestCaseError> {
    let states = dataset::testing::hour_states(hours).map_err(TestCaseError::fail)?;
    for (l, &shift) in LEVELS.iter().enumerate() {
        let got = dataset::testing::stored_buckets(&stored[l + 1]).map_err(TestCaseError::fail)?;
        let want = dataset::testing::bucketed(&states, shift);
        for bucket in want.keys().chain(got.keys()).copied().collect::<std::collections::BTreeSet<i64>>() {
            prop_assert_eq!(got.get(&bucket), want.get(&bucket), "(e) the level of 2^{} hours of {} {}..{}, bucket {}: summary, end state and first missing reason against the hours", shift, instance, chunk.first(), chunk.last(), bucket);
        }
    }
    Ok(())
}

fn edges_against_the_hours(cache: &Cache, campaign: &Campaign, instance: &Instance, chunks: &[Span], hours: &[(i32, Vec<u8>)]) -> Result<(), TestCaseError> {
    let mut source = Stored::open(cache, instance, chunks)?;
    let mut decoder = dataset::stream::Decoder::default();
    let mut population = dataset::level::Population::default();
    for (hour, bytes) in hours {
        population.hour(*hour, &decoder.hour(*hour, bytes).map_err(|e| TestCaseError::fail(e.to_string()))?);
        let lines: std::collections::BTreeMap<u64, dataset::level::Held> = population.state.iter().filter(|(_, h)| **h != dataset::level::Held::Absent).map(|(k, h)| (*k, h.clone())).collect();
        for shift in [4, 8] {
            let read = dataset::chart_read::read(&mut source, None, campaign.span.first(), *hour, shift).map_err(TestCaseError::fail)?;
            let edge: std::collections::BTreeMap<u64, dataset::level::Held> = read.edge.population.state.iter().filter(|(_, h)| **h != dataset::level::Held::Absent).map(|(k, h)| (*k, h.clone())).collect();
            prop_assert_eq!(&edge, &lines, "(f) {} at hour {}, shift {}: the edge read from the store holds the hour's lines", instance, hour, shift);
            prop_assert_eq!(read.edge.population.replay().dark(), population.replay().dark(), "(f) {} at hour {}, shift {}: the edge read from the store holds the hour's darkness and its kind", instance, hour, shift);
        }
    }
    Ok(())
}

fn seeded_every_hour(campaign: &Campaign, registration: Registration, instance: &Instance) -> Vec<(i32, Vec<u8>)> {
    let mut folds = vec![Folding::open(registration, instance, &campaign.facts)];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[registration]);
    let mut costs = [Cost::default()];
    let mut scratch = Vec::new();
    campaign
        .hours()
        .map(|hour| {
            feed.hour(hour, &mut folds, &mut costs).unwrap();
            if registration.chain() {
                folds[0].chain().take(&mut Vec::new());
            }
            scratch.clear();
            folds[0].stream_take(&mut scratch);
            let mut bytes = Vec::new();
            folds[0].stream_seed(&mut bytes);
            (hour, bytes)
        })
        .collect()
}

pub(crate) fn check(plan: &Plan, cuts: &[u8], kill: (bool, u8, u8)) -> Result<(), TestCaseError> {
    check_with(plan, &Chunking { cuts, order: &[], kill, commit: 5 })
}

pub(crate) fn check_with(plan: &Plan, chunking: &Chunking<'_>) -> Result<(), TestCaseError> {
    let campaign = plan.write();
    let mut all = Vec::new();
    for (dataset, instance) in instances() {
        let states = hourly(&campaign, dataset, &instance);
        for (hour, state) in campaign.hours().zip(&states) {
            same("(a) continuous against seeded", &instance, hour, state, &seeded(&campaign, dataset, &instance, hour))?;
        }
        for (hour, state) in daily(&campaign, dataset, &instance) {
            same("(b) daily against hourly", &instance, hour, &state, &states[usize::try_from(hour - campaign.span.first()).unwrap()])?;
        }
        all.push(states);
    }
    let mut seen = Vec::new();
    for (registration, instance) in streamed() {
        let (hours, _) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
        for (hour, view) in campaign.hours().zip(&hours) {
            prop_assert_eq!(view, &stream_seeded(&campaign, registration, &instance, hour), "(a) the stream of {} continuous against a fresh seed at hour {}", instance, hour);
        }
        let (again, _) = viewed(registration, &seeded_every_hour(&campaign, registration, &instance));
        for ((hour, view), seed) in campaign.hours().zip(&hours).zip(&again) {
            prop_assert_eq!(seed, view, "(g) the stream of {} read through a seed at every hour against its deltas at hour {}", instance, hour);
        }
        seen.push(hours);
    }
    chunked(&campaign, chunking, &all, &seen)
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(48)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn a_datasets_stored_state_is_a_function_of_the_recording(plan in plans(), cuts in proptest::collection::vec(any::<u8>(), 0..4), order in proptest::collection::vec(any::<u8>(), 0..5), kill in (any::<bool>(), any::<u8>(), any::<u8>()), commit in 1u8..12) {
        check_with(&plan, &Chunking { cuts: &cuts, order: &order, kill, commit })?;
    }
}

fn day(mut hours: Vec<HourPlan>) -> Vec<HourPlan> {
    hours.resize(24, HourPlan::recorded(Vec::new()));
    hours
}

fn states_of(plan: &Plan, name: &str) -> Vec<State> {
    let campaign = plan.write();
    let (dataset, instance) = instances().into_iter().find(|(_, i)| i.to_string() == name).expect("an instance the property bakes");
    hourly(&campaign, dataset, &instance)
}

fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no row {key} in {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    state.table.cell(row, state.table.column(column).unwrap_or_else(|| panic!("no column {column}")))
}

const FACTORIES: &str = "world.factories";
const ARMY: &str = "land.army?count=owner";

#[test]
fn gap_clears_pending_daily_rows() {
    let hours = day(vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Hold { slot: 0, number: 0 }, Op::Factories { slot: 0, military: Some(7) }]), HourPlan::gap(), HourPlan::recorded(vec![Op::Release { slot: 0, number: 0 }])]);
    check(&Plan { begin: Begin::Empty, ..Plan::new(vec![RunPlan::new(hours)]) }, &[], (false, 0, 0)).unwrap();
}

#[test]
fn new_run_uses_its_own_names() {
    let first = RunPlan { tags: [0, 1, 2], tokens: [0, 1], ..RunPlan::new(vec![HourPlan::recorded(Vec::new()); 3]) };
    let second = RunPlan { tags: [1, 0, 2], tokens: [2, 2], ..RunPlan::new(vec![HourPlan::recorded(Vec::new()); 3]) };
    let plan = Plan::new(vec![first, second]);
    let army = states_of(&plan, ARMY);
    assert!(army[4].table.position(&RowKey::from("BBB#0")).is_some(), "in the second run tag number 0 is BBB");
    assert!(army[4].table.column("part:unknown:artillery").is_some() && army[4].table.column("part:unknown:infantry").is_none(), "in the second run token 0 is artillery");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn unavailable_holder_is_not_reused() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Factories { slot: 0, military: Some(9) }]).covered(TableId::TagHolders, Coverage::Unavailable)];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let factories = states_of(&plan, FACTORIES);
    assert!(factories[1].table.is_empty(), "no reading is attributed while who holds what is not recorded");
    assert!(factories[1].missing.as_deref().is_some_and(|why| why.contains(dataset::testing::WITHHELD)), "the rows say why: {:?}", factories[1].missing);
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn army_shape_tracks_coverage() {
    let hours = vec![
        HourPlan::recorded(vec![Op::Mix { slot: 0, token: 1, battalions: None }, Op::Mix { slot: 0, token: 0, battalions: Some(6) }, Op::Total { slot: 0, battalions: Some(Some(6)) }]).covered(TableId::ArmyMix, Coverage::Truncated),
        HourPlan::recorded(Vec::new()),
        HourPlan::gap(),
        HourPlan::recorded(Vec::new()),
    ];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let army = states_of(&plan, ARMY);
    assert_eq!(cell(&army[1], "AAA#0", "part:unknown:infantry"), &Cell::Value(Value::known(widget_core::Fixed::from(6))), "once the mix is complete the breakdown is recorded");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn unplaced_survives_recovery() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Factories { slot: 4, military: Some(3) }]).covered(TableId::CountryFactories, Coverage::Truncated), HourPlan::recorded(Vec::new())];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let factories = states_of(&plan, FACTORIES);
    assert_eq!(dataset::rows::population(&factories[2]).unplaced, 1, "the reading of a slot nobody holds is counted once the table is whole again");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn refused_hour_has_no_part_columns() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(Vec::new()).covered(TableId::TagHolders, Coverage::Truncated), HourPlan::recorded(Vec::new()).covered(TableId::TagHolders, Coverage::Truncated)];
    check(&Plan::new(vec![RunPlan::new(hours)]), &[], (false, 0, 0)).unwrap();
}

#[test]
fn unplaced_survives_empty_population() {
    let plan = Plan {
        begin: Begin::Unheld,
        ..Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Unknown(true)]), HourPlan::recorded(vec![Op::Unknown(false)]).covered(TableId::ArmyMix, Coverage::Unavailable)])])
    };
    for name in [ARMY, FACTORIES] {
        let states = states_of(&plan, name);
        assert!(states[0].table.is_empty(), "{name}: no reading has a holder");
        let (placed, unknown) = (dataset::rows::population(&states[0]), dataset::rows::population(&states[1]));
        assert_eq!((placed.unplaced, placed.refused.is_some()), (2, false), "{name}: an empty table still says two readings were not placed");
        assert_eq!((unknown.unplaced, unknown.refused.is_some()), (2, true), "{name}: and that the count is a floor while a holder is unknown");
    }
    let army = dataset::rows::population(&states_of(&plan, ARMY)[2]);
    assert_eq!(army.unplaced, 2);
    assert!(army.breakdown.as_ref().is_some_and(|why| why.as_str().contains(dataset::testing::WITHHELD)), "with no placed row, the mix table's own coverage says why the breakdown is missing: {:?}", army.breakdown);
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn a_killed_job_resumes_over_a_committed_prefix() {
    let hours = (0..30u8).map(|n| HourPlan::recorded(vec![Op::Factories { slot: 0, military: Some(n % 7) }])).collect();
    let campaign = Plan::new(vec![RunPlan::new(hours)]).write();
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let chunk = campaign.span;
    job(&cache, &campaign, chunk, Some(chunk.first() + 20), 4).unwrap();
    for (_, instance) in instances() {
        let cursor = cache.open(&key(&instance, chunk), chunk, StateCodec).unwrap().expect("the killed unit is stored");
        let through = cursor.frontier().fine_through;
        assert!(through >= chunk.first() + 4 && through < chunk.last(), "{instance}: the kill left a committed prefix to resume over, through {through}");
    }
    job(&cache, &campaign, chunk, None, 4).unwrap();
    for ((dataset, instance), hour) in instances().into_iter().flat_map(|unit| campaign.hours().map(move |hour| (unit.clone(), hour))) {
        let mut cursor = cache.open(&key(&instance, chunk), chunk, StateCodec).unwrap().unwrap();
        cursor.seek(hour).unwrap();
        assert_eq!(**cursor.state().unwrap(), seeded(&campaign, dataset, &instance, hour), "{instance} hour {hour}");
    }
}
