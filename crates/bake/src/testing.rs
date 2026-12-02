use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use dataset::level::{LEVELS, Population, RECORDED};
use dataset::stream::Decoder;
use dataset::log::{Entry as LogEntry, LogReplay};
use dataset::stream_replay::{HistoryReplay, Run};
use dataset::testing::{Begin, Campaign, Coverage, HourPlan, Op, Plan, RunPlan, holder, recording, snapshot};
use dataset::{Dataset, Fold, Instance, Kind, Level, Registration, State, StateCodec};
use replay_data::identity::{CaptureMode, Identity, Roster, SampleBoundary, Verification};
use replay_data::rows::{ArmyMixRow, ArmyTotalRow, CampaignRow, CountryFactoriesRow, CountryLinkRow, LexicalTokenRow, Recorded, TableId, TagHolderRow, TagNameRow};
use timeline::{Cache, CacheKey, Quality, Span, StreamCursor, ViewKey};

use crate::drive::{self, Feed, Finished, Folding, Lane, Readers};
use crate::streams::{self, StreamLane};
use crate::verify::describe;
use crate::{Cost, Done};

pub use crate::plan::instances_of;
pub use dashboard_players::products::campaign_clock::{CampaignClockParams, CampaignClockReply};
pub use dataset::level::Held;
pub use dataset::stream::Dark;
pub use replay_data::identity::SessionStart;
pub use replay_recording::command_packet;
pub use replay_recording::control::ControlRecord;

pub struct Chunking<'a> {
    pub cuts: &'a [i32],
    pub order: &'a [u8],
    pub kill: Option<(u8, u8)>,
    pub commit: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    Series(BTreeMap<u64, Held>),
    History(Option<Dark>, BTreeSet<(u64, u64, bool)>),
    Log(Option<Dark>, Vec<LogEntry>),
}

pub(crate) enum Viewer {
    Series(Population),
    History(HistoryReplay),
    Log(LogReplay),
}

impl Viewer {
    pub(crate) fn new(registration: Registration) -> Self {
        match registration.streams() {
            Some(Kind::History) => Viewer::History(HistoryReplay::default()),
            Some(Kind::Log) => Viewer::Log(LogReplay::default()),
            _ => Viewer::Series(Population::default()),
        }
    }

    pub(crate) fn hour(&mut self, decoder: &mut Decoder, hour: i32, bytes: &[u8]) -> Seen {
        if let Viewer::Log(replay) = self {
            let entries = dataset::log::decode(hour, bytes).unwrap();
            replay.hour(hour, &entries);
            return Seen::Log(replay.light.clone(), entries.into_iter().filter(|e| matches!(e, LogEntry::Born(_) | LogEntry::Amend(_))).collect());
        }
        let records = decoder.hour(hour, bytes).unwrap();
        match self {
            Viewer::Log(_) => unreachable!("a log was viewed above"),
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
            Viewer::Series(_) | Viewer::Log(_) => Vec::new(),
        }
    }

    pub(crate) fn log(&self) -> Option<&LogReplay> {
        match self {
            Viewer::Log(replay) => Some(replay),
            Viewer::Series(_) | Viewer::History(_) => None,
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

fn stream_seeded(campaign: &Campaign, registration: Registration, instance: &Instance, hour: i32) -> Seen {
    let hours = stream_hours(campaign, registration, instance, Span::new(hour, hour).unwrap());
    viewed(registration, &hours).0.remove(0)
}

fn open(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Box<dyn Fold> {
    (dataset.open)(instance, &campaign.facts)
}

pub(crate) fn hourly(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<State> {
    let mut folds = vec![Folding::Chain(open(campaign, dataset, instance))];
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
    let mut folds = vec![Folding::Chain(open(campaign, dataset, instance))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset], &campaign.facts);
    feed.hour(hour, &mut folds, &mut [Cost::default()]).unwrap();
    folds[0].chain().take(&mut Vec::new());
    folds[0].chain().shown().clone()
}

fn day_end(span: Span, hour: i32) -> bool {
    span.day_end(span.day_of(hour)) == hour
}

fn daily(campaign: &Campaign, dataset: &'static Dataset, instance: &Instance) -> Vec<(i32, State)> {
    let mut folds = vec![Folding::Chain(open(campaign, dataset, instance))];
    let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &[dataset], &campaign.facts);
    let mut costs = [Cost::default()];
    let mut out = Vec::new();
    let mut held: Option<Arc<State>> = None;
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

pub(crate) fn same(what: &str, name: &Instance, hour: i32, a: &State, b: &State) -> Result<(), String> {
    if a == b {
        return Ok(());
    }
    Err(format!("{what} at hour {hour} for {name}: {}", describe(a, b)))
}

pub(crate) struct Dir(pub(crate) PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn dir() -> Dir {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    Dir(std::env::temp_dir().join(format!("bake-property-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))))
}

struct Killing<'a> {
    feed: Readers<'a>,
    stop: Option<(&'a AtomicBool, i32)>,
}

impl Feed for Killing<'_> {
    fn hour(&mut self, hour: i32, folds: &mut [Folding], costs: &mut [Cost]) -> io::Result<()> {
        self.feed.hour(hour, folds, costs)?;
        if let Some((stop, at)) = self.stop
            && hour >= at
        {
            stop.store(true, Ordering::Relaxed);
        }
        Ok(())
    }
}

pub(crate) fn key(instance: &Instance, chunk: Span) -> CacheKey {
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

pub(crate) fn stream_keys(instance: &Instance, chunk: Span) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, level_key(instance, chunk, Some(level)))).collect()
}

pub(crate) fn job_units(cache: &Cache, campaign: &Campaign, units: &[(Registration, Instance)], chunk: Span, kill: Option<i32>, commit: i32) -> Result<(), String> {
    let mut registered: Vec<Registration> = Vec::with_capacity(units.len());
    let mut folds: Vec<Folding> = Vec::with_capacity(units.len());
    let mut lanes: Vec<Lane> = Vec::new();
    let mut lane_instances: Vec<&Instance> = Vec::new();
    let mut streams: Vec<StreamLane> = Vec::new();
    let mut stream_instances: Vec<&Instance> = Vec::new();
    for (registration, instance) in units {
        let fold = folds.len();
        registered.push(*registration);
        folds.push(Folding::open(*registration, instance, &campaign.facts));
        if registration.chain() {
            let mut lane = Lane::new(key(instance, chunk));
            lane.fold = Some(fold);
            lane.commit = commit;
            lanes.push(lane);
            lane_instances.push(instance);
        }
        if registration.streams().is_some() {
            let mut lane = StreamLane::of(*registration, fold, stream_keys(instance, chunk), chunk);
            lane.commit = commit;
            streams.push(lane);
            stream_instances.push(instance);
        }
    }
    let stop = AtomicBool::new(false);
    let mut feed = Killing { feed: Readers::new(&campaign.recording, &campaign.stretches, &registered, &campaign.facts), stop: kill.map(|at| (&stop, at)) };
    drive::produce(cache, chunk, &mut lanes, &mut streams, &mut folds, &mut feed, &stop);
    if kill.is_some() {
        for lane in &mut lanes {
            drop(lane.writer.take());
        }
        return Ok(());
    }
    for (lane, instance) in lanes.iter_mut().zip(lane_instances) {
        match drive::finish(cache, chunk, lane) {
            Finished::Done(Ok(Done::Baked)) => {}
            Finished::Done(other) => return Err(format!("{instance} {}..{} ended {other:?}", chunk.first(), chunk.last())),
            Finished::Rebuild => return Err(format!("{instance} {}..{} was found damaged", chunk.first(), chunk.last())),
        }
    }
    for (lane, instance) in streams.iter_mut().zip(stream_instances) {
        match streams::finish(cache, chunk, lane) {
            streams::Finished::Done(Ok(Done::Baked)) => {}
            streams::Finished::Done(other) => return Err(format!("the stream of {instance} {}..{} ended {other:?}", chunk.first(), chunk.last())),
            streams::Finished::Rebuild => return Err(format!("the stream of {instance} {}..{} was found damaged", chunk.first(), chunk.last())),
        }
    }
    Ok(())
}

pub struct Baked {
    dir: Dir,
    pub cache: Cache,
    pub recording: dataset::Recording,
    pub span: Span,
}

impl Baked {
    pub fn path(&self) -> &std::path::Path {
        &self.dir.0
    }
}

pub fn bake_campaign(campaign: &Campaign, units: &[(Registration, Instance)]) -> Result<Baked, String> {
    let dir = dir();
    let cache = Cache::new(&dir.0, u64::MAX).map_err(|e| e.to_string())?;
    let recording = dataset::Recording { identity: b"identity campaign".to_vec(), branch: 1, segments: campaign.stretches.clone(), content: None };
    let registered: Vec<Registration> = units.iter().map(|(registration, _)| *registration).collect();
    for chunk in dataset::chunks(campaign.span) {
        let mut folds: Vec<Folding> = units.iter().map(|(registration, instance)| Folding::open(*registration, instance, &campaign.facts)).collect();
        let mut held: Vec<crate::UnitLanes> = units.iter().enumerate().map(|(fold, (registration, instance))| crate::unit_lanes(&recording, *registration, instance, chunk, fold)).collect();
        let mut lanes: Vec<Lane> = held.iter_mut().filter_map(|unit| unit.chain.take()).collect();
        let mut streams: Vec<StreamLane> = held.iter_mut().filter_map(|unit| unit.stream.take()).collect();
        let stop = AtomicBool::new(false);
        let mut feed = Readers::new(&campaign.recording, &campaign.stretches, &registered, &campaign.facts);
        drive::produce(&cache, chunk, &mut lanes, &mut streams, &mut folds, &mut feed, &stop);
        for lane in &mut lanes {
            match drive::finish(&cache, chunk, lane) {
                Finished::Done(Ok(Done::Baked)) => {}
                Finished::Done(other) => return Err(format!("a chain {}..{} ended {other:?}", chunk.first(), chunk.last())),
                Finished::Rebuild => return Err(format!("a chain {}..{} was found damaged", chunk.first(), chunk.last())),
            }
        }
        for lane in &mut streams {
            match streams::finish(&cache, chunk, lane) {
                streams::Finished::Done(Ok(Done::Baked)) => {}
                streams::Finished::Done(other) => return Err(format!("a stream {}..{} ended {other:?}", chunk.first(), chunk.last())),
                streams::Finished::Rebuild => return Err(format!("a stream {}..{} was found damaged", chunk.first(), chunk.last())),
            }
        }
    }
    Ok(Baked { dir, cache, recording, span: campaign.span })
}

struct Stored {
    chunks: Vec<Span>,
    files: Vec<Vec<StreamCursor>>,
}

impl Stored {
    fn open(cache: &Cache, instance: &Instance, chunks: &[Span]) -> Result<Self, String> {
        let mut files = Vec::new();
        for &chunk in chunks {
            let mut each = Vec::new();
            for (level, key) in stream_keys(instance, chunk) {
                each.push(cache.open_stream(&key, level.span(chunk)).map_err(|e| e.to_string())?.ok_or_else(|| format!("{instance} {level:?} {}..{} is not stored", chunk.first(), chunk.last()))?);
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

fn pages_against_the_hours(cache: &Cache, instance: &Instance, chunks: &[Span], hours: &[(i32, Vec<u8>)]) -> Result<(), String> {
    let mut source = Stored::open(cache, instance, chunks)?;
    let mut replay = LogReplay::default();
    for (hour, bytes) in hours {
        replay.hour(*hour, &dataset::log::decode(*hour, bytes).map_err(|e| e.to_string())?);
        if !replay.prior_mismatches.is_empty() {
            return Err(format!("(i) the log of {instance} at hour {hour} holds an index-adding amendment whose prior values do not match: {:?}", replay.prior_mismatches));
        }
        let ask = dataset::log_read::Ask { offset: 0, limit: 8, filter: None };
        let page = dataset::log_read::page(&mut source, *hour, ask)?;
        let want: Vec<_> = replay.occurrences.iter().rev().take(8).cloned().collect();
        let got: Vec<_> = page.rows.iter().map(|row| row.occurrence.clone()).collect();
        if page.total != replay.occurrences.len() as u64 || got != want {
            return Err(format!("(i) the log of {instance} read from the store at hour {hour}: {} occurrences, newest {got:?}; continuous holds {}, newest {want:?}", page.total, replay.occurrences.len()));
        }
        if page.light != replay.light || page.bounded != !replay.dark.is_empty() {
            return Err(format!("(i) the log of {instance} read from the store at hour {hour}: light {:?} bounded {}, continuous light {:?} with {} dark runs", page.light, page.bounded, replay.light, replay.dark.len()));
        }
        let mut by_col: BTreeMap<u8, BTreeSet<u64>> = BTreeMap::new();
        for occurrence in &replay.occurrences {
            for &(column, value) in &occurrence.index {
                by_col.entry(column).or_default().insert(value);
            }
        }
        for (column, values) in by_col {
            let mut picks: Vec<u64> = values.iter().copied().take(2).collect();
            if let Some(&last) = values.iter().next_back()
                && !picks.contains(&last)
            {
                picks.push(last);
            }
            for filter in [dataset::log::Filter::one(column, picks[0]), dataset::log::Filter::new(column, picks)] {
                let ask = dataset::log_read::Ask { offset: 0, limit: 8, filter: Some(filter.clone()) };
                let page = dataset::log_read::page(&mut source, *hour, ask)?;
                let matching: Vec<_> = replay.occurrences.iter().filter(|o| o.matches(Some(&filter))).collect();
                let want: Vec<_> = matching.iter().rev().take(8).map(|o| (*o).clone()).collect();
                let got: Vec<_> = page.rows.iter().map(|row| row.occurrence.clone()).collect();
                if page.total != matching.len() as u64 || got != want {
                    return Err(format!("(i) the filtered log of {instance} at hour {hour} ({filter:?}): {} occurrences, newest {got:?}; continuous holds {}, newest {want:?}", page.total, matching.len()));
                }
            }
        }
    }
    Ok(())
}

fn levels_against_the_hours(instance: &Instance, chunk: Span, hours: &[(i32, Vec<u8>)], stored: &[Vec<(i32, Vec<u8>)>]) -> Result<(), String> {
    let states = dataset::testing::hour_states(hours)?;
    for (l, &shift) in LEVELS.iter().enumerate() {
        let got = dataset::testing::stored_buckets(&stored[l + 1])?;
        let want = dataset::testing::bucketed(&states, shift);
        for bucket in want.keys().chain(got.keys()).copied().collect::<BTreeSet<i64>>() {
            if got.get(&bucket) != want.get(&bucket) {
                return Err(format!(
                    "(e) the level of 2^{shift} hours of {instance} {}..{}, bucket {bucket}: summary, end state and first missing reason against the hours: got {:?}, want {:?}",
                    chunk.first(),
                    chunk.last(),
                    got.get(&bucket),
                    want.get(&bucket)
                ));
            }
        }
    }
    Ok(())
}

fn edges_against_the_hours(cache: &Cache, campaign: &Campaign, instance: &Instance, chunks: &[Span], hours: &[(i32, Vec<u8>)]) -> Result<(), String> {
    let mut source = Stored::open(cache, instance, chunks)?;
    let mut decoder = Decoder::default();
    let mut population = Population::default();
    for (hour, bytes) in hours {
        population.hour(*hour, &decoder.hour(*hour, bytes).map_err(|e| e.to_string())?);
        let lines: BTreeMap<u64, Held> = population.state.iter().filter(|(_, h)| **h != Held::Absent).map(|(k, h)| (*k, h.clone())).collect();
        for shift in [4, 8] {
            let read = dataset::chart_read::read(&mut source, None, campaign.span.first(), *hour, shift)?;
            let edge: BTreeMap<u64, Held> = read.edge.population.state.iter().filter(|(_, h)| **h != Held::Absent).map(|(k, h)| (*k, h.clone())).collect();
            if edge != lines {
                return Err(format!("(f) {instance} at hour {hour}, shift {shift}: the edge read from the store holds the hour's lines: got {edge:?}, want {lines:?}"));
            }
            if read.edge.population.replay().dark() != population.replay().dark() {
                return Err(format!(
                    "(f) {instance} at hour {hour}, shift {shift}: the edge read from the store holds the hour's darkness and its kind: got {:?}, want {:?}",
                    read.edge.population.replay().dark(),
                    population.replay().dark()
                ));
            }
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

fn split_chunks(span: Span, cuts: &[i32]) -> Vec<Span> {
    let mut firsts: Vec<i32> = cuts.iter().map(|&c| span.first() + c).filter(|&h| h > span.first() && h <= span.last()).collect();
    firsts.sort_unstable();
    firsts.dedup();
    firsts.insert(0, span.first());
    firsts.iter().enumerate().map(|(i, &first)| Span::new(first, firsts.get(i + 1).map_or(span.last(), |next| next - 1)).unwrap()).collect()
}

pub fn check_dataset(campaign: &Campaign, registration: Registration, instance: &Instance, cuts: &[i32]) -> Result<(), String> {
    check_dataset_with(campaign, registration, instance, &Chunking { cuts, order: &[], kill: Some((0, 0)), commit: 5 })
}

pub fn check_dataset_with(campaign: &Campaign, registration: Registration, instance: &Instance, chunking: &Chunking<'_>) -> Result<(), String> {
    check_units(campaign, &[(registration, instance.clone())], chunking)
}

pub fn check_units(campaign: &Campaign, units: &[(Registration, Instance)], chunking: &Chunking<'_>) -> Result<(), String> {
    let chains: Vec<(&'static Dataset, &Instance)> = units
        .iter()
        .filter_map(|(registration, instance)| match registration {
            Registration::Chain(dataset) => Some((*dataset, instance)),
            Registration::Stream(_) => None,
        })
        .collect();
    let streams: Vec<(Registration, &Instance)> = units.iter().filter(|(registration, _)| registration.streams().is_some()).map(|(registration, instance)| (*registration, instance)).collect();
    let mut all = Vec::with_capacity(chains.len());
    for &(dataset, instance) in &chains {
        let states = hourly(campaign, dataset, instance);
        for (hour, state) in campaign.hours().zip(&states) {
            same("(a) continuous against seeded", instance, hour, state, &seeded(campaign, dataset, instance, hour))?;
        }
        for (hour, state) in daily(campaign, dataset, instance) {
            same("(b) daily against hourly", instance, hour, &state, &states[usize::try_from(hour - campaign.span.first()).unwrap()])?;
        }
        if dataset.descriptor.name == dataset::army::ARMY.name {
            for (&hour, spelled) in &campaign.witnessed {
                let state = &states[usize::try_from(hour - campaign.span.first()).unwrap()];
                let spelling = |key: &str| key.strip_prefix("part:group:").or_else(|| key.strip_prefix("part:unknown:")).map(str::to_owned);
                let named = state.table.columns().iter().filter(|c| c.key.starts_with(dataset::army::PART) && !c.key.starts_with("part:unknown:Unresolved sub-unit token")).find(|c| spelling(&c.key).is_none_or(|s| !spelled.contains(s.as_str())));
                if let Some(named) = named {
                    return Err(format!("(e) {instance} at hour {hour} assigns battalions to {} while the token dictionary witnesses only {spelled:?}", named.key));
                }
            }
        }
        all.push(states);
    }
    let mut seen = Vec::with_capacity(streams.len());
    for &(registration, instance) in &streams {
        let (hours, continuous) = viewed(registration, &stream_hours(campaign, registration, instance, campaign.span));
        for (hour, view) in campaign.hours().zip(&hours) {
            let expected = stream_seeded(campaign, registration, instance, hour);
            if *view != expected {
                return Err(format!("(a) the stream of {instance} continuous against a fresh seed at hour {hour}: got {view:?}, want {expected:?}"));
            }
        }
        let (again, through_seeds) = viewed(registration, &seeded_every_hour(campaign, registration, instance));
        for ((hour, view), seed) in campaign.hours().zip(&hours).zip(&again) {
            if seed != view {
                return Err(format!("(g) the stream of {instance} read through a seed at every hour against its deltas at hour {hour}: got {seed:?}, want {view:?}"));
            }
        }
        if through_seeds.runs() != continuous.runs() {
            return Err(format!("(g) the stream of {instance} read through a seed at every hour keeps every run, its end and whether it was seen to end"));
        }
        if through_seeds.log() != continuous.log() {
            return Err(format!("(g) the log of {instance} read through a seed at every hour holds every occurrence as amended, and every dark hour"));
        }
        seen.push(hours);
    }
    let span = campaign.span;
    let chunks = split_chunks(span, chunking.cuts);
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let commit = i32::from(chunking.commit.max(1));
    let mut visits: Vec<usize> = (0..chunks.len()).collect();
    visits.sort_by_key(|&at| (chunking.order.get(at).copied().unwrap_or(0), at));
    for &at in &visits {
        let chunk = chunks[at];
        if let Some((kill_chunk, kill_at)) = chunking.kill
            && at == usize::from(kill_chunk) % chunks.len()
        {
            let killed = chunk.first() + i32::from(kill_at) % (chunk.last() - chunk.first() + 1);
            job_units(&cache, campaign, units, chunk, Some(killed), commit)?;
        }
        job_units(&cache, campaign, units, chunk, None, commit)?;
    }
    for ((_, instance), states) in chains.iter().zip(&all) {
        for &chunk in &chunks {
            let mut cursor = cache.open(&key(instance, chunk), chunk, StateCodec).unwrap().ok_or_else(|| format!("{instance} {}..{} is not stored", chunk.first(), chunk.last()))?;
            cursor.verify_chain().map_err(|why| format!("{instance} {}..{}: the stored chain does not check: {why}", chunk.first(), chunk.last()))?;
            for hour in chunk.first()..=chunk.last() {
                let position = cursor.seek(hour).unwrap();
                if position.quality != Quality::Exact {
                    return Err(format!("{instance} hour {hour}: expected Exact quality, got {:?}", position.quality));
                }
                let index = usize::try_from(hour - span.first()).unwrap();
                same("(c) stored against continuous", instance, hour, cursor.state().unwrap(), &states[index])?;
            }
        }
    }
    for ((registration, instance), seen) in streams.iter().zip(&seen) {
        let mut through = Vec::new();
        for &chunk in &chunks {
            let keys = stream_keys(instance, chunk);
            let stored = read_back(&cache, &keys, chunk);
            let straight = stream_hours(campaign, *registration, instance, chunk);
            if stored[0] != straight {
                return Err(format!("(d) the hour stream of {instance} {}..{} is what a straight bake writes", chunk.first(), chunk.last()));
            }
            let levels = match registration.streams() {
                Some(Kind::Log) => dataset::log::build(chunk, &straight).map_err(|e| format!("(d) the log index of {instance} {}..{} does not build: {e}", chunk.first(), chunk.last()))?,
                _ => dataset::level::build(chunk, &straight).unwrap(),
            };
            for (l, &shift) in LEVELS.iter().enumerate() {
                if stored[l + 1] != levels[l] {
                    return Err(format!("(d) the level of 2^{shift} hours of {instance} {}..{} is what a straight bake writes", chunk.first(), chunk.last()));
                }
            }
            let (read, _) = viewed(*registration, &stored[0]);
            for (hour, view) in (chunk.first()..).zip(&read) {
                let index = usize::try_from(hour - span.first()).unwrap();
                if *view != seen[index] {
                    return Err(format!("(c) the stream of {instance} read back at hour {hour} against continuous: got {view:?}, want {:?}", seen[index]));
                }
            }
            if registration.streams() != Some(Kind::Log) {
                levels_against_the_hours(instance, chunk, &stored[0], &stored)?;
            }
            through.extend(stored[0].iter().cloned());
        }
        let (read, viewer) = viewed(*registration, &through);
        for (hour, view) in campaign.hours().zip(&read) {
            let index = usize::try_from(hour - span.first()).unwrap();
            if *view != seen[index] {
                return Err(format!("(h) the stored chunks of {instance} read straight through, at hour {hour}, against continuous: got {view:?}, want {:?}", seen[index]));
            }
        }
        let (_, continuous) = viewed(*registration, &stream_hours(campaign, *registration, instance, campaign.span));
        if viewer.runs() != continuous.runs() {
            return Err(format!("(h) the stored chunks of {instance} read straight through keep every run, its end and whether it was seen to end"));
        }
        if let Some(log) = continuous.log() {
            if viewer.log() != Some(log) {
                return Err(format!("(h) the stored chunks of {instance} read straight through hold every occurrence as amended, and every dark hour"));
            }
            pages_against_the_hours(&cache, instance, &chunks, &stream_hours(campaign, *registration, instance, campaign.span))?;
        }
        if registration.streams() == Some(Kind::Series) {
            edges_against_the_hours(&cache, campaign, instance, &chunks, &stream_hours(campaign, *registration, instance, campaign.span))?;
        }
    }
    Ok(())
}

struct Hashing(Rc<RefCell<(blake3::Hasher, u64)>>);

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
    type State = Arc<State>;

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

pub fn stored_digest(campaign: &Campaign, registration: Registration, instance: &Instance, cuts: &[i32]) -> String {
    let chunks = split_chunks(campaign.span, cuts);
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let unit = [(registration, instance.clone())];
    for &chunk in &chunks {
        job_units(&cache, campaign, &unit, chunk, None, 5).unwrap();
    }
    let held = Rc::new(RefCell::new((blake3::Hasher::new(), 0u64)));
    for &chunk in &chunks {
        if registration.chain() {
            let mut cursor = cache.open(&key(instance, chunk), chunk, Hashing(Rc::clone(&held))).unwrap().expect("a stored chain");
            cursor.verify_chain().unwrap();
        }
        if registration.streams().is_some() {
            for level in read_back(&cache, &stream_keys(instance, chunk), chunk) {
                for (hour, bytes) in level {
                    Hashing(Rc::clone(&held)).take(2, &hour.to_le_bytes());
                    Hashing(Rc::clone(&held)).take(3, &bytes);
                }
            }
        }
    }
    let (hash, bytes) = &*held.borrow();
    format!("{bytes} bytes {}", hash.finalize().to_hex())
}

pub fn assert_pin(campaign: &Campaign, registration: Registration, instance: &Instance, cuts: &[i32], version: u32, digest: &str) {
    let found = stored_digest(campaign, registration, instance, cuts);
    assert_eq!(found, stored_digest(campaign, registration, instance, cuts), "{instance}: a bake is a function of its campaign");
    assert_eq!(
        found, digest,
        "{instance}: the stored bytes changed: raise the dataset's version when the change is that dataset's own, or dataset::BAKE_EPOCH when it comes from code every dataset shares (the record language, the level builder, the state codec, the driver's seed rule), then update this pin"
    );
    assert_eq!(
        registration.descriptor().version,
        version,
        "{instance}: stored bytes that change come with a raised version: the digest above and this version move together"
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesHour {
    pub dark: Option<Dark>,
    pub keys: BTreeMap<u64, Held>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesHours {
    hours: BTreeMap<i32, SeriesHour>,
}

impl SeriesHours {
    pub fn at(&self, hour: i32, key: u64) -> Held {
        let entry = self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the baked span"));
        match &entry.dark {
            Some(dark) => Held::Dark(dark.clone()),
            None => entry.keys.get(&key).cloned().unwrap_or(Held::Absent),
        }
    }

    pub fn dark(&self, hour: i32) -> Option<&Dark> {
        self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the baked span")).dark.as_ref()
    }

    pub fn keys(&self, hour: i32) -> &BTreeMap<u64, Held> {
        &self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the baked span")).keys
    }

    pub fn hour(&self, hour: i32) -> Option<&SeriesHour> {
        self.hours.get(&hour)
    }
}

pub fn states(campaign: &Campaign, registration: Registration, instance: &Instance) -> BTreeMap<i32, State> {
    assert!(registration.chain(), "{instance}: states reads a stored table chain, but this dataset has none");
    let chunks = dataset::chunks(campaign.span);
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let unit = [(registration, instance.clone())];
    for &chunk in &chunks {
        job_units(&cache, campaign, &unit, chunk, None, 5).unwrap();
    }
    let mut out = BTreeMap::new();
    for &chunk in &chunks {
        let mut cursor = cache.open(&key(instance, chunk), chunk, StateCodec).unwrap().expect("a stored chain");
        cursor.verify_chain().unwrap();
        for hour in chunk.first()..=chunk.last() {
            let position = if hour == chunk.first() { cursor.seek(hour) } else { cursor.step_to(hour) }.unwrap();
            assert_eq!(position.quality, Quality::Exact, "{instance} hour {hour}: expected Exact quality");
            out.insert(hour, (**cursor.state().unwrap()).clone());
        }
    }
    out
}

pub fn series(campaign: &Campaign, registration: Registration, instance: &Instance) -> SeriesHours {
    assert_eq!(
        registration.streams(),
        Some(Kind::Series),
        "{instance}: series reads a stored series stream, but this dataset has {:?}",
        registration.streams()
    );
    let chunks = dataset::chunks(campaign.span);
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let unit = [(registration, instance.clone())];
    for &chunk in &chunks {
        job_units(&cache, campaign, &unit, chunk, None, 5).unwrap();
    }
    let mut source = Stored::open(&cache, instance, &chunks).unwrap();
    let read = dataset::chart_read::read(&mut source, None, campaign.span.first(), campaign.span.last(), 0).unwrap();
    let mut hours = BTreeMap::new();
    for (offset, buckets) in read.closed.into_iter().enumerate() {
        let hour = i32::try_from(read.first + offset as i64).unwrap();
        let dark = match buckets.get(&RECORDED).map(|b| &b.end) {
            Some(Held::Dark(dark)) => Some(dark.clone()),
            _ => None,
        };
        let keys = buckets
            .into_iter()
            .filter(|(k, b)| *k != RECORDED && b.end != Held::Absent)
            .map(|(k, b)| (k, b.end))
            .collect();
        hours.insert(hour, SeriesHour { dark, keys });
    }
    let last = campaign.span.last();
    let dark = read.edge.population.replay().dark().cloned();
    let keys = read
        .edge
        .population
        .state
        .into_iter()
        .filter(|(k, h)| *k != RECORDED && *h != Held::Absent)
        .collect();
    hours.insert(last, SeriesHour { dark, keys });
    SeriesHours { hours }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryHour {
    pub dark: Option<Dark>,
    pub open: Vec<Run>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryHours {
    hours: BTreeMap<i32, HistoryHour>,
    runs: Vec<Run>,
}

impl HistoryHours {
    pub fn at(&self, hour: i32) -> &HistoryHour {
        self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the baked span"))
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }
}

fn baked(campaign: &Campaign, registration: Registration, instance: &Instance) -> (Dir, Cache, Vec<Span>) {
    let chunks = dataset::chunks(campaign.span);
    let root = dir();
    let cache = Cache::new(&root.0, u64::MAX).unwrap();
    let unit = [(registration, instance.clone())];
    for &chunk in &chunks {
        job_units(&cache, campaign, &unit, chunk, None, 5).unwrap();
    }
    (root, cache, chunks)
}

pub fn history(campaign: &Campaign, registration: Registration, instance: &Instance) -> HistoryHours {
    assert_eq!(registration.streams(), Some(Kind::History), "{instance}: history reads a stored history stream, but this dataset has {:?}", registration.streams());
    let (_root, cache, chunks) = baked(campaign, registration, instance);
    let mut replay = HistoryReplay::default();
    let mut decoder = Decoder::default();
    let mut hours = BTreeMap::new();
    for &chunk in &chunks {
        let stored = read_back(&cache, &stream_keys(instance, chunk)[..1], chunk);
        for (hour, bytes) in &stored[0] {
            replay.hour(*hour, &decoder.hour(*hour, bytes).unwrap());
            hours.insert(*hour, HistoryHour { dark: replay.dark().cloned(), open: replay.shown(i32::MIN).open });
        }
    }
    HistoryHours { hours, runs: replay.shown(i32::MIN).runs }
}

pub struct LogBaked {
    source: Stored,
    _cache: Cache,
    _root: Dir,
}

impl LogBaked {
    pub fn page(&mut self, hour: i32, ask: dataset::log_read::Ask) -> dataset::log_read::Page {
        dataset::log_read::page(&mut self.source, hour, ask).unwrap_or_else(|why| panic!("the stored log does not read at hour {hour}: {why}"))
    }
}

pub fn log(campaign: &Campaign, registration: Registration, instance: &Instance) -> LogBaked {
    assert_eq!(registration.streams(), Some(Kind::Log), "{instance}: log reads a stored log, but this dataset has {:?}", registration.streams());
    let (root, cache, chunks) = baked(campaign, registration, instance);
    let source = Stored::open(&cache, instance, &chunks).unwrap();
    LogBaked { source, _cache: cache, _root: root }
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

fn fixed_campaign_plan() -> Plan {
    let mut lcg = Lcg(0x9e37_79b9_7f4a_7c15);
    let coverages = [Coverage::Truncated, Coverage::Unavailable, Coverage::NotRecorded];
    let mut runs: Vec<RunPlan> = (0..3)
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
        .collect();
    for (at, hour) in runs.iter_mut().flat_map(|run| run.hours.iter_mut()).enumerate() {
        if at % 17 == 3 {
            *hour = std::mem::replace(hour, HourPlan::gap()).covered(TableId::LexicalTokens, Coverage::Truncated);
        }
    }
    Plan { start: 5, begin: Begin::Held, content: Some(dataset::testing::Content { renamed: 40, unknown: Some(90) }), runs }
}

pub fn fixed_campaign() -> Campaign {
    fixed_campaign_plan().write()
}

pub fn fixed_campaign_with_derived(derived: &[(TableId, u32)]) -> Campaign {
    fixed_campaign_plan().write_with_derived(derived)
}

pub fn countries_campaign(count: u32, hours: u32) -> Campaign {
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
    Campaign { facts: dataset::Facts::default(), recording, stretches: vec![(0, 0, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

pub fn command_session(id: u64, frequency: u64) -> SessionStart {
    SessionStart {
        id,
        process_id: 1,
        process_start_time: 1,
        qpc_frequency: frequency,
        sample_boundary: SampleBoundary::EndOfHour,
        capture_mode: CaptureMode::Full,
        identity: Identity {
            game_version: "synthetic".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash: [2; 32],
            dlc: vec![],
            mods: vec![],
            coverage_policy: 1,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [3; 32],
            verification: Verification::Verified {
                launcher: Roster::default(),
                memory: Roster::default(),
            },
        },
    }
}

pub fn command_span(from_qpc: u64, to_qpc: u64, hour: i32, paused: bool) -> command_packet::Span {
    command_packet::Span { from_qpc, to_qpc, hour, paused, complete: true }
}

pub fn command_actor(id: u64, country: u32, tag: &str, name: &str, user: &[u8], at_qpc: u64) -> command_packet::Actor {
    command_packet::Actor {
        id,
        player: i32::try_from(id).unwrap_or(i32::MAX),
        country,
        since_qpc: at_qpc,
        at_qpc,
        user: user.to_vec(),
        name: name.as_bytes().to_vec(),
        tag: tag.as_bytes().to_vec(),
    }
}

pub fn command_packet(
    branch: u64,
    session: u64,
    capture: u64,
    world: u64,
    ordinal: u64,
    spans: Vec<command_packet::Span>,
    extra: impl FnOnce(&mut command_packet::Batch),
) -> ControlRecord {
    let mut batch = command_packet::Batch {
        kinds: vec![command_packet::Kind {
            id: 1,
            token: 1,
            name: "synthetic order".into(),
            category: command_packet::Category::Army,
        }],
        spans,
        ..Default::default()
    };
    extra(&mut batch);
    let from = batch.spans.first().map_or(0, |s| s.from_qpc);
    let to = batch.spans.last().map_or(0, |s| s.to_qpc);
    ControlRecord::PlayerCommands {
        session,
        packet: Box::new(command_packet::Packet::pack(branch, capture, world, ordinal, from, to, 0, &batch).unwrap()),
    }
}

pub fn with_commands(
    mut campaign: Campaign,
    sessions: &[SessionStart],
    controls: &[ControlRecord],
    branch: u64,
) -> Campaign {
    let index = replay::campaign::commands::index_pieces(sessions, controls, &[], branch, || Ok(())).unwrap();
    let commands = crate::commands::from_index(&campaign.recording, &campaign.stretches, &index);
    campaign.facts.commands = Arc::new(commands);
    campaign
}

pub fn with_command_pieces(
    mut campaign: Campaign,
    sessions: &[SessionStart],
    controls: &[ControlRecord],
    pieces: &[(u64, i32, i32)],
    branch: u64,
) -> Campaign {
    let pieces: Vec<replay::campaign::timelines::Piece> = pieces
        .iter()
        .map(|&(segment, first_hour, last_hour)| replay::campaign::timelines::Piece {
            segment,
            first_hour,
            last_hour,
            declared: first_hour,
        })
        .collect();
    let index = replay::campaign::commands::index_pieces(sessions, controls, &pieces, branch, || Ok(())).unwrap();
    let commands = crate::commands::from_index(&campaign.recording, &campaign.stretches, &index);
    campaign.facts.commands = Arc::new(commands);
    campaign
}

pub fn command_campaign(
    stretches: &[(i32, i32)],
    mut links: impl FnMut(i32) -> Option<Vec<(u32, u32)>>,
    sessions: &[SessionStart],
    controls: &[ControlRecord],
    branch: u64,
) -> Campaign {
    let first = stretches.iter().map(|s| s.0).min().expect("at least one stretch");
    let last = stretches.iter().map(|s| s.1).max().expect("at least one stretch");
    assert!(first >= 0 && first <= last, "synthetic stretches must be non-negative and ordered");
    let units = u32::try_from(last + 1).unwrap().div_ceil(720).max(1);
    let recorded = recording(units, |synthetic, ordinal| {
        let hour = i32::try_from(ordinal).unwrap();
        if let Some(rows) = links(hour) {
            let rows: Vec<CountryLinkRow> = rows.into_iter().map(|(id, canonical_slot)| CountryLinkRow { id, canonical_slot }).collect();
            snapshot(synthetic, TableId::CountryLinks, &rows);
        }
    });
    let stretches: Vec<(u32, i32, i32)> = stretches.iter().map(|&(a, b)| (0, a, b)).collect();
    let campaign = Campaign {
        facts: dataset::Facts::default(),
        recording: recorded,
        stretches,
        span: Span::new(first, last).unwrap(),
        witnessed: BTreeMap::new(),
    };
    with_commands(campaign, sessions, controls, branch)
}

pub fn campaign_clock_oracle(
    stretches: &[(i32, i32)],
    sessions: &[SessionStart],
    controls: &[ControlRecord],
    branch: u64,
    first_hour: i32,
    last_hour: i32,
) -> CampaignClockReply {
    use replay_data::identity::IdentityCodec;
    let max_hour = stretches.iter().map(|s| s.1).max().unwrap_or(0).max(last_hour).max(0);
    let units = u32::try_from(max_hour + 1).unwrap().div_ceil(720).max(1);
    let default_session = command_session(1, 1);
    let identity = sessions.first().map_or(&default_session.identity, |s| &s.identity);
    let mut content = Vec::new();
    identity.encode(&mut content).unwrap();
    let bytes = dataset::testing::recording_bytes(units, content, |synthetic, ordinal| {
        let hour = i32::try_from(ordinal).unwrap();
        if stretches.iter().any(|&(a, b)| a <= hour && hour <= b) {
            snapshot(synthetic, TableId::Campaign, &[CampaignRow { id: b"fold tests".to_vec() }]);
        }
    });
    let root = dir();
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("oracle.battleplan");
    std::fs::write(&path, &bytes).unwrap();
    let rec = replay_recording::columnar_frames::Recording::open_path(&path).unwrap();
    let kept_sessions = if sessions.is_empty() { vec![default_session] } else { sessions.to_vec() };
    let records = replay_recording::records::Records {
        sessions: kept_sessions,
        ..Default::default()
    };
    replay::campaign::writer::revise(
        &path,
        &rec,
        &replay::campaign::writer::Addition { records: Some(&records), facts: None },
        true,
        1,
    )
    .unwrap();
    drop(rec);
    let mut replay = replay::campaign::Replay::open_path(&path).unwrap();
    replay.controls = controls.to_vec();
    replay.index = (0..units)
        .map(|page| replay::campaign::BlockIndex {
            branch,
            first_hour: i32::try_from(page * 720).unwrap(),
            last_hour: i32::try_from((page + 1) * 720 - 1).unwrap(),
            run: 0,
            page,
        })
        .collect();
    let cancelled = AtomicBool::new(false);
    let source = dashboard_base::Source::from_replay(
        dashboard_base::SourceKey { source_id: "oracle".into(), revision: "1".into() },
        PathBuf::from("synthetic.battleplan"),
        Arc::new(replay),
        &cancelled,
    )
    .unwrap();
    let index = replay::campaign::commands::index_branch(source.replay_ref(), branch, || Ok(())).unwrap();
    let coverage = dashboard_players::products::campaign_clock::RecordedCoverage::for_branch(&source, branch, &cancelled).unwrap();
    dashboard_players::products::campaign_clock::query(
        &index,
        &coverage,
        &CampaignClockParams { branch_id: branch.to_string(), first_hour, last_hour },
        &cancelled,
    )
    .unwrap()
}

#[cfg(test)]
mod driver_tests {
    use std::collections::BTreeMap;

    use dataset::Registration;
    use dataset::testing::{Campaign, recording, snapshot};
    use replay_data::rows::{AirForceTotalRow, Recorded, TableId};
    use timeline::Span;

    use super::{Dark, Held, fixed_campaign, hourly, series, states};

    #[test]
    fn states_driver_decodes_every_baked_hour_of_a_chain_dataset() {
        let campaign = fixed_campaign();
        let registration = Registration::Chain(&dataset::factories::DATASET);
        let descriptor = registration.descriptor();
        let instance = descriptor.instance(descriptor.defaults());
        let decoded = states(&campaign, registration, &instance);
        let direct = hourly(&campaign, &dataset::factories::DATASET, &instance);
        assert_eq!(decoded.len(), direct.len());
        for (hour, expected) in campaign.hours().zip(&direct) {
            assert_eq!(&decoded[&hour], expected, "hour {hour} decoded from cache matches direct fold");
        }
        assert!(decoded.values().any(|state| state.missing.is_none() && !state.table.is_empty()), "campaign has lit hours");
        assert!(decoded.values().any(|state| state.missing.is_some()), "campaign has refused or gap hours");
    }

    #[test]
    fn series_driver_reports_value_missing_absent_blind_and_gap_per_hour() {
        let recorded = recording(1, |synthetic, hour| {
            if hour == 2 {
                return;
            }
            let mut rows = vec![AirForceTotalRow {
                slot: 3,
                roster_planes: if hour == 1 { Recorded::NotRecorded } else { Recorded::Value(17 + i64::from(hour)) },
                ..Default::default()
            }];
            if hour == 0 {
                rows.push(AirForceTotalRow { slot: 7, roster_planes: Recorded::Value(5), ..Default::default() });
            }
            snapshot(synthetic, TableId::AirForceTotals, &rows);
        });
        let campaign = Campaign {
            facts: dataset::Facts::default(),
            recording: recorded,
            stretches: vec![(0, 0, 2), (0, 4, 4)],
            span: Span::new(0, 4).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let registration = catalogue::dataset("air.force-size").expect("air.force-size is catalogued");
        let descriptor = registration.descriptor();
        let instance = descriptor.instance(descriptor.defaults());
        let read = series(&campaign, registration, &instance);

        assert_eq!(read.dark(0), None);
        assert_eq!(read.at(0, 3), Held::Value(17));
        assert_eq!(read.at(0, 7), Held::Value(5));
        assert_eq!(read.at(0, 9), Held::Absent);
        assert!(read.keys(0).contains_key(&3) && read.keys(0).contains_key(&7) && !read.keys(0).contains_key(&9));

        assert_eq!(read.dark(1), None);
        assert!(matches!(read.at(1, 3), Held::Missing(why) if why.contains("not recorded")), "hour 1 slot 3: {:?}", read.at(1, 3));
        assert_eq!(read.at(1, 7), Held::Absent);

        assert!(matches!(read.dark(2), Some(Dark::Blind(why)) if why.contains("not recorded")), "hour 2 dark: {:?}", read.dark(2));
        assert!(matches!(read.at(2, 3), Held::Dark(Dark::Blind(why)) if why.contains("not recorded")), "hour 2 slot 3: {:?}", read.at(2, 3));
        assert!(read.keys(2).is_empty(), "a dark hour holds no live keys");

        assert!(matches!(read.dark(3), Some(Dark::Gap(_))), "hour 3 dark: {:?}", read.dark(3));
        assert!(matches!(read.at(3, 3), Held::Dark(Dark::Gap(_))), "hour 3 slot 3: {:?}", read.at(3, 3));

        assert_eq!(read.dark(4), None);
        assert_eq!(read.at(4, 3), Held::Value(21));

        let single = Campaign {
            facts: dataset::Facts::default(),
            recording: recording(1, |synthetic, _| {
                snapshot(synthetic, TableId::AirForceTotals, &[AirForceTotalRow { slot: 2, roster_planes: Recorded::Value(9), ..Default::default() }]);
            }),
            stretches: vec![(0, 0, 0)],
            span: Span::new(0, 0).unwrap(),
            witnessed: BTreeMap::new(),
        };
        let one = series(&single, registration, &instance);
        assert_eq!(one.at(0, 2), Held::Value(9));
        assert_eq!(one.at(0, 4), Held::Absent);
    }

    #[test]
    fn commands_seam_drives_chain_states_and_series_folds() {
        use std::sync::Arc;

        use dataset::commands::{Commands, CountryKey};
        use dataset::stream::Reading;
        use dataset::stream_out::SeriesOut;
        use dataset::{Cadence, CellKind, ColumnSpec, Dataset, Descriptor, Facts, Fold, Hour, Instance, Kind, Seed, Shape, Shown, State, Stored, Stream, StreamDataset};
        use widget_core::model::{Cell, Column, RowKey};
        use widget_core::{Fixed, Format, Value};

        use super::{command_actor, command_campaign, command_packet, command_session, command_span, command_packet::{Event, Origin}};

        static CHAIN_DESC: Descriptor = Descriptor {
            name: "test.commands-chain",
            version: 1,
            title: "Test commands chain",
            shape: Shape::Table,
            key: "Holder slot",
            cadence: Cadence::Hourly,
            content: false,
            params: &[],
            columns: &[ColumnSpec::new("orders", CellKind::Value, "Orders in the hour").label("Orders")],
            missing: "Commands were not recorded",
        };

        struct ChainFold {
            commands: Arc<Commands>,
            shown: Shown<u32>,
        }

        impl Fold for ChainFold {
            fn hour(&mut self, at: &Hour<'_>) {
                self.shown.clear();
                if !self.commands.recorded() {
                    self.shown.refuse(Some(Arc::from("Commands were not recorded")));
                    return;
                }
                self.shown.refuse(None);
                for entry in self.commands.countries(at.hour) {
                    if let CountryKey::Placed { slot, .. } = entry.country {
                        self.shown.set(
                            slot,
                            RowKey::new(format!("slot#{slot}")),
                            vec![Cell::Value(Value::known(Fixed::from(i64::try_from(entry.counts.orders).unwrap_or(i64::MAX))))],
                        );
                    }
                }
            }

            fn gap(&mut self, reason: &str) {
                self.shown.clear();
                self.shown.refuse(Some(Arc::from(reason)));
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

            fn shown(&self) -> &State {
                self.shown.shown()
            }
        }

        fn open_chain(_: &Instance, facts: &Facts) -> Box<dyn Fold> {
            Box::new(ChainFold {
                commands: Arc::clone(&facts.commands),
                shown: Shown::new(vec![Column::new("orders", "Orders").format(Format::Integer)]),
            })
        }

        static CHAIN_DATASET: Dataset = Dataset {
            descriptor: &CHAIN_DESC,
            inputs: &[],
            stored: Stored::Chain,
            seed: Seed::HourBefore,
            series: false,
            open: open_chain,
        };

        static SERIES_DESC: Descriptor = Descriptor {
            name: "test.commands-series",
            version: 1,
            title: "Test commands series",
            shape: Shape::Series,
            key: "Holder slot",
            cadence: Cadence::Hourly,
            content: false,
            params: &[],
            columns: &[],
            missing: "Commands were not recorded",
        };

        struct SeriesFold {
            commands: Arc<Commands>,
            out: SeriesOut,
        }

        impl Stream for SeriesFold {
            fn hour(&mut self, at: &Hour<'_>) {
                self.out.begin(at.hour);
                if !self.commands.recorded() {
                    self.out.dark(Dark::Blind(Arc::from("Commands were not recorded")));
                    return;
                }
                self.out.lit();
                let mut present = Vec::new();
                for entry in self.commands.countries(at.hour) {
                    if let CountryKey::Placed { slot, .. } = entry.country {
                        let key = u64::from(slot);
                        present.push(key);
                        self.out.set(key, Reading::Value(i64::try_from(entry.counts.orders).unwrap_or(i64::MAX)));
                    }
                }
                let gone: Vec<u64> = self.out.keys().filter(|k| !present.contains(k)).collect();
                for key in gone {
                    self.out.gone(key);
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

        fn open_series(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
            Box::new(SeriesFold { commands: Arc::clone(&facts.commands), out: SeriesOut::new("absent") })
        }

        static SERIES_DATASET: StreamDataset = StreamDataset {
            descriptor: &SERIES_DESC,
            inputs: &[],
            seed: Seed::HourBefore,
            kind: Kind::Series,
            open: open_series,
        };

        let sessions = vec![command_session(7, 1)];
        let controls = vec![command_packet(
            4,
            7,
            1,
            1,
            0,
            vec![command_span(0, 60, 0, false), command_span(60, 120, 1, false)],
            |batch| {
                batch.actors = vec![
                    command_actor(1, 300, "KRR", "Vexil", b"vex", 0),
                    command_actor(2, 400, "MNN", "Miral", b"mir", 0),
                ];
                batch.events = vec![
                    Event { qpc: 10, hour: 0, actor: 1, player: 1, kind: 1, command_country: Some(300), origin: Origin::PlayerOrder, sequence: 1, paused: false },
                    Event { qpc: 20, hour: 0, actor: 1, player: 1, kind: 1, command_country: Some(300), origin: Origin::PlayerOrder, sequence: 2, paused: false },
                    Event { qpc: 80, hour: 1, actor: 1, player: 1, kind: 1, command_country: Some(300), origin: Origin::PlayerOrder, sequence: 3, paused: false },
                ];
            },
        )];
        let campaign = command_campaign(&[(0, 1)], |_| Some(vec![(300, 5)]), &sessions, &controls, 4);

        let chain_inst = CHAIN_DESC.instance(CHAIN_DESC.defaults());
        let decoded = states(&campaign, Registration::Chain(&CHAIN_DATASET), &chain_inst);
        let row0 = decoded[&0].table.position(&RowKey::from("slot#5")).expect("slot 5 placed at hour 0");
        assert_eq!(decoded[&0].table.cell(row0, 0), &Cell::Value(Value::known(Fixed::from(2))));
        let row1 = decoded[&1].table.position(&RowKey::from("slot#5")).expect("slot 5 placed at hour 1");
        assert_eq!(decoded[&1].table.cell(row1, 0), &Cell::Value(Value::known(Fixed::from(1))));

        let series_inst = SERIES_DESC.instance(SERIES_DESC.defaults());
        let stream = series(&campaign, Registration::Stream(&SERIES_DATASET), &series_inst);
        assert_eq!(stream.at(0, 5), Held::Value(2));
        assert_eq!(stream.at(1, 5), Held::Value(1));
        assert_eq!(stream.at(0, 400), Held::Absent);
    }
}
