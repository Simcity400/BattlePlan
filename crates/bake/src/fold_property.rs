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
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset], &campaign.facts);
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
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset], &campaign.facts);
    feed.hour(hour, &mut folds, &mut [Cost::default()]).unwrap();
    folds[0].chain().take(&mut Vec::new());
    folds[0].chain().shown().clone()
}

fn day_end(span: Span, hour: i32) -> bool {
    span.day_end(span.day_of(hour)) == hour
}

fn daily(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<(i32, State)> {
    let mut folds = vec![drive::Folding::Chain(open(campaign, dataset, instance))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset], &campaign.facts);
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
    let mut feed = Killing { feed: Readers::new(&campaign.recording, &campaign.stretches, &registered, &campaign.facts), stop: kill.map(|at| (&stop, at)) };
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
            Finished::Done(Ok(Done::Skipped(crate::Skip::DayUnheld))) if chunk.first() == chunk.last() => {}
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
        let mut through = Vec::new();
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
            through.extend(stored[0].iter().cloned());
        }
        let (read, viewer) = viewed(registration, &through);
        for (hour, view) in campaign.hours().zip(&read) {
            let index = usize::try_from(hour - span.first()).unwrap();
            prop_assert_eq!(view, &seen[index], "(h) the stored chunks of {} read straight through, at hour {}, against continuous", instance, hour);
        }
        let (_, continuous) = viewed(registration, &stream_hours(campaign, registration, &instance, campaign.span));
        prop_assert_eq!(viewer.runs(), continuous.runs(), "(h) the stored chunks of {} read straight through keep every run, its end and whether it was seen to end", instance);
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
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[registration], &campaign.facts);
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
        if dataset.descriptor.name == dataset::army::ARMY.name {
            for (&hour, spelled) in &campaign.witnessed {
                let state = &states[usize::try_from(hour - campaign.span.first()).unwrap()];
                let spelling = |key: &str| key.strip_prefix("part:group:").or_else(|| key.strip_prefix("part:unknown:")).map(str::to_owned);
                let named = state.table.columns().iter().filter(|c| c.key.starts_with(dataset::army::PART) && !c.key.starts_with("part:unknown:Unresolved sub-unit token")).find(|c| spelling(&c.key).is_none_or(|s| !spelled.contains(s.as_str())));
                if let Some(named) = named {
                    return Err(TestCaseError::fail(format!("(e) {instance} at hour {hour} assigns battalions to {} while the token dictionary witnesses only {spelled:?}", named.key)));
                }
            }
        }
        all.push(states);
    }
    let mut seen = Vec::new();
    for (registration, instance) in streamed() {
        let (hours, continuous) = viewed(registration, &stream_hours(&campaign, registration, &instance, campaign.span));
        for (hour, view) in campaign.hours().zip(&hours) {
            prop_assert_eq!(view, &stream_seeded(&campaign, registration, &instance, hour), "(a) the stream of {} continuous against a fresh seed at hour {}", instance, hour);
        }
        let (again, through_seeds) = viewed(registration, &seeded_every_hour(&campaign, registration, &instance));
        for ((hour, view), seed) in campaign.hours().zip(&hours).zip(&again) {
            prop_assert_eq!(seed, view, "(g) the stream of {} read through a seed at every hour against its deltas at hour {}", instance, hour);
        }
        prop_assert_eq!(through_seeds.runs(), continuous.runs(), "(g) the stream of {} read through a seed at every hour keeps every run, its end and whether it was seen to end", instance);
        seen.push(hours);
    }
    chunked(&campaign, chunking, &all, &seen)
}

fn at_stretch_starts(mut plan: Plan, mut cuts: Vec<u8>, boundary: bool, renew: bool) -> (Plan, Vec<u8>) {
    let renewals = [Op::SubjectRenew { overlord: 0, subject: 1, back: 5 }, Op::SubjectRenew { overlord: 0, subject: 0, back: 0 }];
    let segment = 1i32 << dataset::stream::SEGMENT_SHIFT;
    let first_hour = plan.first_hour();
    let mut offset = 0i32;
    for (index, run) in plan.runs.iter_mut().enumerate() {
        if index > 0 {
            if renew {
                run.after = 0;
            }
            offset += i32::from(run.after);
            if boundary && let Ok(cut) = u8::try_from(offset) {
                cuts.push(cut);
            }
            if renew && let Some(first) = run.hours.first_mut() {
                first.ops.splice(0..0, renewals);
            }
        }
        if renew {
            let start = first_hour + offset;
            let at = (start + segment - 1).div_euclid(segment) * segment - start;
            if let Some(hour) = usize::try_from(at).ok().and_then(|at| run.hours.get_mut(at)) {
                hour.ops.splice(0..0, renewals);
            }
        }
        offset += i32::try_from(run.hours.len()).unwrap_or(0);
    }
    (plan, cuts)
}

fn cases() -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(48)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(), failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn a_datasets_stored_state_is_a_function_of_the_recording(plan in plans(), cuts in proptest::collection::vec(any::<u8>(), 0..4), order in proptest::collection::vec(any::<u8>(), 0..5), kill in (any::<bool>(), any::<u8>(), any::<u8>()), commit in 1u8..12, boundary in any::<bool>(), renew in any::<bool>()) {
        let (plan, cuts) = at_stretch_starts(plan, cuts, boundary, renew);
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

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }

    fn small(&mut self, n: u64) -> u8 {
        u8::try_from(self.next(n)).unwrap()
    }
}

fn fixed_plan() -> Plan {
    let mut lcg = Lcg(0x9e37_79b9_7f4a_7c15);
    let coverages = [Coverage::Truncated, Coverage::Unavailable, Coverage::NotRecorded];
    let runs = (0..3)
        .map(|_| {
            let hours = (0..70)
                .map(|_| {
                    let ops = (0..lcg.next(4))
                        .map(|_| match lcg.next(9) {
                            0 => Op::Hold { slot: lcg.small(5), number: lcg.small(3) },
                            1 => Op::Release { slot: lcg.small(5), number: lcg.small(3) },
                            2 => Op::Unknown(lcg.next(2) == 0),
                            3 => Op::Unresolved { number: lcg.small(3), on: lcg.next(2) == 0 },
                            4 => Op::Factories { slot: lcg.small(5), military: (lcg.next(7) != 0).then(|| lcg.small(20)) },
                            5 => Op::Total { slot: lcg.small(5), battalions: (lcg.next(7) != 0).then(|| (lcg.next(5) != 0).then(|| lcg.small(20))) },
                            6 => Op::Mix { slot: lcg.small(5), token: lcg.small(2), battalions: (lcg.next(5) != 0).then(|| lcg.small(9)) },
                            7 => Op::Score { slot: lcg.small(5), total: (lcg.next(7) != 0).then(|| (lcg.next(5) != 0).then(|| lcg.small(20))) },
                            _ => Op::Subject { overlord: lcg.small(3), subject: lcg.small(5), on: lcg.next(2) == 0 },
                        })
                        .collect();
                    let planned = if lcg.next(25) == 0 { HourPlan::gap() } else { HourPlan::recorded(ops) };
                    if lcg.next(10) == 0 { planned.covered(dataset::testing::COVERED[lcg.next(6) as usize], coverages[lcg.next(3) as usize]) } else { planned }
                })
                .collect();
            RunPlan { after: lcg.small(3), tags: [lcg.small(5), lcg.small(5), lcg.small(5)], tokens: [lcg.small(3), lcg.small(3)], hours }
        })
        .collect::<Vec<RunPlan>>();
    let mut runs = runs;
    for (at, hour) in runs.iter_mut().flat_map(|run| run.hours.iter_mut()).enumerate() {
        if at % 17 == 3 {
            *hour = std::mem::replace(hour, HourPlan::gap()).covered(TableId::LexicalTokens, Coverage::Truncated);
        }
    }
    Plan { start: 5, begin: Begin::Held, content: Some(dataset::testing::Content { renamed: 40, unknown: Some(90) }), runs }
}

fn countries(count: u32, hours: u32) -> Campaign {
    use dataset::testing::{holder, recording, snapshot};
    use replay_data::rows::{ArmyMixRow, ArmyTotalRow, CountryFactoriesRow, LexicalTokenRow, Recorded, TagHolderRow, TagNameRow};
    let tags: Vec<String> = (0..count).map(|i| format!("T{i:03}")).collect();
    let recording = recording(hours.div_ceil(720), |synthetic, hour| {
        let tag = |i: u32| if i == 5 && hour >= 60 { 6 } else { i };
        let holders: Vec<TagHolderRow> = (0..count).filter(|&i| i != 3 || !(30..50).contains(&hour)).map(|i| holder(&tags[usize::try_from(tag(i)).unwrap()], tag(i), i, 1000 + i)).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        let names: Vec<TagNameRow> = (0..count).map(|i| TagNameRow { number: i, tag: tags[usize::try_from(i).unwrap()].as_bytes().to_vec() }).collect();
        snapshot(synthetic, TableId::TagNames, &names);
        let tokens: Vec<LexicalTokenRow> = ["infantry", "armour", "artillery"].iter().zip(0u32..).map(|(l, t)| LexicalTokenRow { token: t, literal: l.as_bytes().to_vec() }).collect();
        snapshot(synthetic, TableId::LexicalTokens, &tokens);
        let factories: Vec<CountryFactoriesRow> = (0..count).map(|i| CountryFactoriesRow { country: 1000 + i, military_total_raw: i64::from((hour + i * 7) / 48) * 100_000, civilian_total_raw: i64::from((hour + i * 3) / 96) * 100_000, ..Default::default() }).collect();
        snapshot(synthetic, TableId::CountryFactories, &factories);
        let n = |i: u32, step: u32| i64::from((hour + i * 11) / step);
        let totals: Vec<ArmyTotalRow> = (0..count).filter(|&i| i != 8 || hour % 40 < 30).map(|i| ArmyTotalRow { slot: i, owner_battalions: Recorded::Value(n(i, 24) * 3), host_battalions: Recorded::Value(n(i, 24) * 2), ..Default::default() }).collect();
        snapshot(synthetic, TableId::ArmyTotals, &totals);
        let mix: Vec<ArmyMixRow> = (0..count).flat_map(|i| (0..if hour > 70 { 3 } else { 2 }).map(move |t| ArmyMixRow { slot: i, attribution: 0, token: t, battalions: n(i, 24) })).collect();
        snapshot(synthetic, TableId::ArmyMix, &mix);
    });
    let last = i32::try_from(hours).unwrap() - 1;
    Campaign { facts: dataset::Facts::default(), recording, stretches: vec![(0, 0, last)], span: Span::new(0, last).unwrap(), witnessed: std::collections::BTreeMap::new() }
}

struct Hashing(std::rc::Rc<std::cell::RefCell<(blake3::Hasher, u64)>>);

impl Hashing {
    fn take(&self, kind: u8, bytes: &[u8]) {
        let mut held = self.0.borrow_mut();
        held.0.update(&[kind]);
        held.0.update(&(bytes.len() as u64).to_le_bytes());
        held.0.update(bytes);
        held.1 += bytes.len() as u64;
    }
}

impl timeline::Codec for Hashing {
    type State = std::sync::Arc<State>;

    fn encode_full(&mut self, state: &Self::State, out: &mut Vec<u8>) {
        StateCodec.encode_full(state, out);
    }

    fn decode_full(&mut self, bytes: &[u8]) -> Result<Self::State, timeline::CodecError> {
        self.take(0, bytes);
        StateCodec.decode_full(bytes)
    }

    fn encode_delta(&mut self, base: &Self::State, new: &Self::State, out: &mut Vec<u8>) {
        StateCodec.encode_delta(base, new, out);
    }

    fn apply_delta(&mut self, state: &mut Self::State, delta: &[u8]) -> Result<(), timeline::CodecError> {
        self.take(1, delta);
        StateCodec.apply_delta(state, delta)
    }
}

fn stored_digest(campaign: &Campaign, cuts: &[i32]) -> String {
    let span = campaign.span;
    let mut firsts: Vec<i32> = cuts.iter().map(|c| span.first() + c).collect();
    firsts.insert(0, span.first());
    let chunks: Vec<Span> = firsts.iter().enumerate().map(|(i, &first)| Span::new(first, firsts.get(i + 1).map_or(span.last(), |next| next - 1)).unwrap()).collect();
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    for &chunk in &chunks {
        job(&cache, campaign, chunk, None, 5).unwrap();
    }
    let held = std::rc::Rc::new(std::cell::RefCell::new((blake3::Hasher::new(), 0u64)));
    for &chunk in &chunks {
        for (_, instance) in instances() {
            let mut cursor = cache.open(&key(&instance, chunk), chunk, Hashing(std::rc::Rc::clone(&held))).unwrap().expect("a stored chain");
            cursor.verify_chain().unwrap();
        }
        for (_, instance) in streamed() {
            for level in crate::stream_tests::read_back(&cache, &stream_keys(&instance, chunk), chunk) {
                for (hour, bytes) in level {
                    Hashing(std::rc::Rc::clone(&held)).take(2, &hour.to_le_bytes());
                    Hashing(std::rc::Rc::clone(&held)).take(3, &bytes);
                }
            }
        }
    }
    let (hash, bytes) = &*held.borrow();
    format!("{bytes} bytes {}", hash.finalize().to_hex())
}

#[test]
fn a_fixed_campaign_stores_the_same_bytes() {
    let planned = fixed_plan().write();
    let wide = countries(40, 100);
    let found = [stored_digest(&planned, &[50, 120]), stored_digest(&wide, &[45])];
    assert_eq!(found, [stored_digest(&planned, &[50, 120]), stored_digest(&wide, &[45])], "a bake is a function of its campaign");
    assert_eq!(found, ["133556 bytes 137dfd785871114319feccdfffad8a5f44e315f8ee402c6f8acdac806e0e57d2", "91995 bytes e1d762d53d46e5b08f61c86f2fb3edc1ab6550efa83faba26ce39dfe8edf1f38"], "the stored bytes changed: raise the dataset's version when the change is that dataset's own, or dataset::BAKE_EPOCH when it comes from code every dataset shares (the record language, the level builder, the state codec, the driver's seed rule), then update these digests");
    let mut versions: Vec<(&str, u32)> = instances().iter().map(|(d, _)| (d.descriptor.name, d.descriptor.version)).chain(streamed().iter().map(|(r, _)| (r.name(), r.descriptor().version))).collect();
    versions.sort_unstable();
    versions.dedup();
    assert_eq!(versions, [("diplomacy.subjects", 4), ("land.army", 8), ("world.factories", 7), ("world.score", 2)], "stored bytes that change come with a raised version: the digest above and these versions move together");
}

fn alone(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<State> {
    use replay_recording::cells::TableReader;
    let mut fold = open(campaign, dataset, instance);
    let mut readers: Vec<TableReader> = dataset
        .inputs
        .iter()
        .map(|input| {
            let columns: Vec<usize> = input.columns.iter().map(|name| dataset::fold::column(input.table, name)).collect();
            let mut reader = TableReader::new(&campaign.recording, 0, input.table, Some(&columns)).unwrap();
            if input.keyed {
                reader.index_keys();
            }
            reader.seek(&campaign.recording, 0).unwrap();
            reader
        })
        .collect();
    let map: Vec<usize> = (0..readers.len()).collect();
    let mut before = vec![None; readers.len()];
    campaign
        .hours()
        .map(|hour| {
            if hour > campaign.span.first() {
                readers.iter_mut().for_each(|reader| assert!(reader.step(&campaign.recording).unwrap()));
            }
            fold.hour(&dataset::Hour::new(hour, hour == campaign.span.first(), &readers, &map, &before));
            fold.take(&mut Vec::new());
            before.iter_mut().zip(&readers).for_each(|(b, r)| *b = Some(r.status()));
            fold.shown().clone()
        })
        .collect()
}

#[test]
fn a_fold_alone_shows_what_it_shows_in_a_job() {
    let campaign = countries(12, 100);
    for (dataset, instance) in instances() {
        for ((hour, a), b) in campaign.hours().zip(alone(&campaign, dataset, &instance)).zip(hourly(&campaign, dataset, &instance)) {
            same("a fold holding its own holders against one lent the job's", &instance, hour, &a, &b).unwrap();
        }
    }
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

fn job_states(campaign: &Campaign, registered: &[&'static Dataset], hours: std::ops::RangeInclusive<i32>) -> Vec<State> {
    let mut folds: Vec<Folding> = registered.iter().map(|d| Folding::open(Registration::Chain(d), &d.descriptor.instance(d.descriptor.defaults()), &campaign.facts)).collect();
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, registered, &campaign.facts);
    let mut costs = vec![Cost::default(); folds.len()];
    hours
        .map(|hour| {
            feed.hour(hour, &mut folds, &mut costs).unwrap();
            for fold in &mut folds {
                fold.chain().take(&mut Vec::new());
            }
            folds[0].chain().shown().clone()
        })
        .collect()
}

fn factories_campaign(hours: u32) -> Campaign {
    use dataset::testing::{recording, snapshot};
    use replay_data::rows::CountryFactoriesRow;
    let recording = recording(1, |synthetic, hour| {
        let rows = [CountryFactoriesRow { country: 100, military_total_raw: 100_000, naval_total_raw: i64::from(hour + 1) * 100_000, ..Default::default() }];
        snapshot(synthetic, TableId::CountryFactories, &rows);
    });
    let last = i32::try_from(hours).unwrap() - 1;
    Campaign { facts: dataset::Facts::default(), recording, stretches: vec![(0, 0, last)], span: Span::new(0, last).unwrap(), witnessed: std::collections::BTreeMap::new() }
}

#[test]
fn a_fold_sees_the_same_touched_rows_beside_a_fold_reading_other_columns() {
    let campaign = factories_campaign(6);
    let alone = job_states(&campaign, &[&crate::test_fold::MILITARY], campaign.hours());
    let beside = job_states(&campaign, &[&crate::test_fold::MILITARY, &crate::test_fold::NAVAL], campaign.hours());
    for (hour, (a, b)) in campaign.hours().zip(alone.iter().zip(&beside)) {
        assert_eq!(cell(a, "T1#1", "touched"), cell(b, "T1#1", "touched"), "hour {hour}: a fold reading military sees the rows touched in its own column, beside a fold reading naval or alone");
    }
    assert_eq!(cell(&alone[3], "T1#1", "touched"), &Cell::Value(Value::Zero), "a naval-only write touches no military row");
}

fn refusal(job: impl FnOnce()) -> String {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).expect_err("an undeclared holder read is refused");
    caught.downcast_ref::<String>().cloned().or_else(|| caught.downcast_ref::<&str>().map(|s| (*s).to_owned())).unwrap_or_default()
}

#[test]
fn an_undeclared_holder_read_is_refused_in_every_job_composition() {
    let campaign = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 2])]).write();
    let alone = refusal(|| drop(job_states(&campaign, &[&crate::test_fold::PEEKS], campaign.hours())));
    let beside = refusal(|| drop(job_states(&campaign, &[&crate::test_fold::PEEKS, &dataset::army::DATASET], campaign.hours())));
    for (composition, why) in [("alone", &alone), ("beside army", &beside)] {
        assert!(why.contains("declares"), "{composition}: refused by name: {why}");
    }
    assert_eq!(alone, beside, "the same refusal in every composition");
}

#[test]
fn partial_holder_declarations_and_undeclared_values_cannot_observe_a_neighbour() {
    let held = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 2])]).write();
    let factories = factories_campaign(6);
    let cases: [(&str, &Campaign, &'static Dataset, &'static Dataset); 3] = [
        ("the holder tables declared with no columns, beside army", &held, &crate::test_fold::PARTIAL_HOLDERS, &dataset::army::DATASET),
        ("military declared and naval read, beside a fold declaring naval", &factories, &crate::test_fold::READS_NAVAL, &crate::test_fold::NAVAL),
        ("a holder's tag read undeclared, beside army", &held, &crate::test_fold::READS_TAG, &dataset::army::DATASET),
    ];
    for (case, campaign, fold, neighbour) in cases {
        let alone = refusal(|| drop(job_states(campaign, &[fold], campaign.hours())));
        let beside = refusal(|| drop(job_states(campaign, &[fold, neighbour], campaign.hours())));
        assert!(alone.contains("declare"), "{case}: refused by name alone: {alone}");
        assert_eq!(alone, beside, "{case}: the same refusal beside a neighbour that declares what the fold did not");
    }
}

#[test]
fn run_start_warmup_drains_day_history_at_day_boundaries() {
    let campaign = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 300])]).write();
    let churning = crate::test_fold::Churning::new();
    let shown = std::sync::Arc::clone(&churning.shown);
    let mut folds = [Folding::Chain(Box::new(churning))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[&crate::test_fold::RUN_START], &campaign.facts);
    feed.hour(campaign.span.last(), &mut folds, &mut [Cost::default()]).unwrap();
    let records = shown.lock().unwrap().day_records();
    assert!(records <= 48, "a row came and went every hour of a 300-hour warm-up and the day still holds {records} records");
}

#[test]
fn the_fixed_campaign_rekeys_slot_five_in_both_continuous_and_seeded_reads() {
    let campaign = countries(40, 100);
    for (dataset, instance) in instances() {
        let states = hourly(&campaign, dataset, &instance);
        let index = usize::try_from(61 - campaign.span.first()).unwrap();
        same("continuous against seeded", &instance, 61, &states[index], &seeded(&campaign, dataset, &instance, 61)).unwrap();
        assert!(states[index].table.position(&RowKey::from("T006#5")).is_some(), "{instance}: slot 5 holds T006 from hour 60: {:?}", states[index].table.rows().iter().map(|r| r.key.as_str()).take(8).collect::<Vec<_>>());
    }
}

#[test]
fn switching_factory_readings_replaces_every_figure_in_the_slot() {
    let hours = vec![
        HourPlan::recorded(vec![Op::Twin { slot: 0, on: true }, Op::TwinFactories { slot: 0, military: Some(4) }]),
        HourPlan::recorded(vec![Op::Factories { slot: 0, military: None }, Op::TwinFactories { slot: 0, military: Some(5) }]),
        HourPlan::recorded(Vec::new()),
    ];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let factories = states_of(&plan, FACTORIES);
    let known = |n: i64| Cell::Value(Value::known(widget_core::Fixed::from(n)));
    assert_eq!(cell(&factories[1], "AAA#0", "military.built"), &known(5), "slot 0 now shows the second id's military count");
    assert_eq!(cell(&factories[1], "AAA#0", "civilian.built"), &known(dataset::testing::TWIN_CIVILIAN), "and its civilian count, not the first id's");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn a_rewritten_mix_token_moves_its_battalions_at_the_recorded_hour() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(vec![Op::Spell { token: 0, literal: 1 }]), HourPlan::recorded(Vec::new())];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let army = states_of(&plan, ARMY);
    assert!(army[0].table.column("part:unknown:infantry").is_some(), "token 0 is infantry at first");
    for at in [1, 2] {
        assert!(army[at].table.column("part:unknown:infantry").is_none(), "hour {at}: token 0 is spelled armour now, so no row is counted as infantry");
        assert_eq!(cell(&army[at], "AAA#0", "part:unknown:armour"), &Cell::Value(Value::known(widget_core::Fixed::from(3))), "hour {at}: slot 0's three battalions moved with the spelling");
    }
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn an_unavailable_dictionary_preserves_the_battalion_total_and_withholds_its_group() {
    let hours = vec![HourPlan::recorded(Vec::new()), HourPlan::recorded(Vec::new()).covered(TableId::LexicalTokens, Coverage::Unavailable), HourPlan::recorded(Vec::new())];
    let plan = Plan::new(vec![RunPlan::new(hours)]);
    let army = states_of(&plan, ARMY);
    let known = |n: i64| Cell::Value(Value::known(widget_core::Fixed::from(n)));
    assert_eq!(cell(&army[1], "AAA#0", "battalions"), &known(10), "the total stays known");
    assert!(army[1].table.column("part:unknown:infantry").is_none(), "no battalion is assigned to a group whose spelling is not witnessed");
    assert_eq!(cell(&army[1], "AAA#0", "part:unknown:Unresolved sub-unit token 0"), &known(3), "the raw token keeps its battalions, unresolved by name");
    assert!(army[2].table.column("part:unknown:infantry").is_some(), "the group comes back with the dictionary");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn truncated_dictionary_groups_only_the_tokens_witnessed_this_hour() {
    let truncated = || HourPlan::recorded(Vec::new()).covered(TableId::LexicalTokens, Coverage::Truncated);
    let plan = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()), truncated(), truncated(), HourPlan::recorded(Vec::new())])]);
    let army = states_of(&plan, ARMY);
    let known = |n: i64| Cell::Value(Value::known(widget_core::Fixed::from(n)));
    assert_eq!(cell(&army[1], "AAA#0", "battalions"), &known(10), "the total stays known");
    assert!(army[1].table.column("part:unknown:infantry").is_none(), "hour 1 witnesses only token 1, so token 0's battalions are named by no group");
    assert_eq!(cell(&army[1], "AAA#0", "part:unknown:Unresolved sub-unit token 0"), &known(3), "token 0 keeps its battalions, unresolved by name");
    assert_eq!(cell(&army[1], "BBB#1", "part:unknown:armour"), &known(3), "token 1 is witnessed at hour 1");
    assert!(army[2].table.column("part:unknown:armour").is_none(), "hour 2 is read only in part with the same count, but witnesses token 0 instead");
    assert_eq!(cell(&army[2], "BBB#1", "part:unknown:Unresolved sub-unit token 1"), &known(3), "token 1 is unresolved at hour 2");
    assert_eq!(cell(&army[2], "AAA#0", "part:unknown:infantry"), &known(3), "token 0 is witnessed at hour 2");
    assert!(army[3].table.column("part:unknown:infantry").is_some() && army[3].table.column("part:unknown:armour").is_some(), "both groups come back with the whole dictionary");
    check(&plan, &[], (false, 0, 0)).unwrap();
}

#[test]
fn army_part_columns_follow_the_recorded_content_order() {
    let plan = Plan { content: Some(dataset::testing::Content { renamed: 200, unknown: None }), ..Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new())])]) };
    let army = states_of(&plan, ARMY);
    let parts: Vec<(&str, Option<widget_core::model::Paint>)> = army[0].table.columns().iter().filter(|c| c.key.starts_with(dataset::army::PART)).map(|c| (&*c.key, c.paint)).collect();
    assert_eq!(
        parts,
        [("part:group:armour", Some(widget_core::model::Paint::Series(1))), ("part:group:infantry", Some(widget_core::model::Paint::Series(0)))],
        "parts are stored in key order, as the product has always shown them, and each is painted at its recorded content ordinal"
    );
}
