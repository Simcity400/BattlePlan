pub mod commands;
mod feed;
pub mod shapes;

use std::collections::BTreeMap;
use std::sync::Arc;
use dataset::level::{LEVELS, RECORDED};
use dataset::stream::Decoder;
use dataset::stream_replay::{HistoryReplay, Run};
use dataset::testing::{Begin, Campaign, Coverage, HourPlan, Op, Plan, RunPlan, recording, snapshot};
use dataset::{Instance, Kind, Registration, State};
use replay_data::identity::{CaptureMode, Identity, Roster, SampleBoundary, Verification};
use replay_data::rows::{CountryLinkRow, TableId};
use timeline::Span;

pub use dataset::level::Held;
pub use dataset::stream::Dark;
pub use replay_data::identity::SessionStart;
pub use replay_recording::command_packet;
pub use replay_recording::control::ControlRecord;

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
        let entry = self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the fixture"));
        match &entry.dark {
            Some(dark) => Held::Dark(dark.clone()),
            None => entry.keys.get(&key).cloned().unwrap_or(Held::Absent),
        }
    }

    pub fn dark(&self, hour: i32) -> Option<&Dark> {
        self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the fixture")).dark.as_ref()
    }

    pub fn keys(&self, hour: i32) -> &BTreeMap<u64, Held> {
        &self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the fixture")).keys
    }

    pub fn hour(&self, hour: i32) -> Option<&SeriesHour> {
        self.hours.get(&hour)
    }
}

pub struct AtLoad {
    pub state: Option<State>,
    pub series: BTreeMap<u64, Held>,
}

pub fn across_a_load(campaign: &Campaign, registration: Registration, instance: &Instance, (parent, first): (u32, i32), (child, load, last): (u32, i32, i32), handed: i32) -> AtLoad {
    let mut parent_fold = feed::Folding::open(registration, instance, campaign);
    let mut holders = dataset::fold::Holders::default();
    let mut cursor = campaign.recording.cursor(parent, registration.inputs());
    for hour in first..=handed {
        let read = cursor.at(hour, hour == first);
        parent_fold.hour(&read, &mut holders, registration, &campaign.facts.identities, hour);
    }
    let mut records = Vec::new();
    assert!(parent_fold.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "{instance} hands its state over whole");
    let mut fold = feed::Folding::open(registration, instance, campaign);
    fold.import(&records).unwrap_or_else(|why| panic!("{instance} takes the hand-over: {why}"));
    fold.joined(dataset::fold::Seam { last: load, first: load, handed });
    let mut holders = dataset::fold::Holders::default();
    let mut cursor = campaign.recording.cursor(child, registration.inputs());
    for hour in load..=last {
        let read = cursor.at(hour, hour == load);
        fold.hour(&read, &mut holders, registration, &campaign.facts.identities, hour);
    }
    let bytes = fold.seeded();
    let mut decoder = Decoder::default();
    let mut population = dataset::level::Population::default();
    if let Some(bytes) = bytes {
        let records = decoder.hour(last, &bytes).unwrap_or_else(|error| panic!("{instance}'s series does not decode: {error}"));
        population.hour(last, &records);
    }
    AtLoad { state: fold.table(), series: population.state.into_iter().filter(|(key, held)| *key != RECORDED && *held != Held::Absent).collect() }
}

pub fn read_again_at_a_load(campaign: &Campaign, registration: Registration, instance: &Instance, (run, first): (u32, i32), load: i32, last: i32) {
    let mut unbroken = feed::Folding::open(registration, instance, campaign);
    let mut holders = dataset::fold::Holders::default();
    let mut cursor = campaign.recording.cursor(run, registration.inputs());
    let mut shown = Vec::new();
    let mut carried = false;
    for hour in first..=last {
        unbroken.hour(&cursor.at(hour, hour == first), &mut holders, registration, &campaign.facts.identities, hour);
        if hour >= load - 1 && hour <= load {
            shown.push(unbroken.table().expect("a fold that reads its totals again is a chain"));
        }
        if hour == load {
            carried = unbroken.export(&mut |_, _| {});
        }
    }
    assert!(shown[0] != shown[1], "{instance}: nothing changes in the hour of the load at {load}, so handing either hour proves nothing");
    if !carried {
        let mut fresh = feed::Folding::open(registration, instance, campaign);
        let mut holders = dataset::fold::Holders::default();
        let mut cursor = campaign.recording.cursor(run, registration.inputs());
        for hour in load..=last {
            fresh.hour(&cursor.at(hour, hour == load), &mut holders, registration, &campaign.facts.identities, hour);
        }
        assert_eq!(fresh.table(), unbroken.table(), "{instance} hands nothing over a load, so a run that starts at the load at {load} reads at {last} what an unbroken run holds");
        return;
    }
    let handed_before = across_a_load(campaign, registration, instance, (run, first), (run, load, last), load - 1).state;
    assert_eq!(handed_before, unbroken.table(), "{instance}: handed the hour before the load at {load}, the run's table at {last} is not what an unbroken run holds, so it loses the hour of the load");
}

pub fn folded(campaign: &Campaign, registration: Registration, instance: &Instance) -> shapes::Hours {
    shapes::fold(campaign, registration, instance, &campaign.stretches, campaign.hours())
}

pub fn stream_hours(campaign: &Campaign, registration: Registration, instance: &Instance) -> Vec<(i32, Vec<u8>)> {
    let mut hours = Vec::new();
    feed::feed(campaign, registration, instance, &campaign.stretches, campaign.hours(), |hour, fold| {
        hours.push((hour, fold.stream_bytes(hour == campaign.span.first())));
    });
    hours
}

pub fn states(campaign: &Campaign, registration: Registration, instance: &Instance) -> BTreeMap<i32, State> {
    let shapes::Hours::Chain(states) = folded(campaign, registration, instance) else { panic!("{instance} has no table") };
    campaign.hours().zip(states).collect()
}

pub type Named = BTreeMap<String, dataset::keyed::NameKey>;

fn named_rows(fold: &dyn dataset::Fold, state: &State) -> Named {
    let Some(keys) = fold.keys() else { return Named::new() };
    state.table.rows().iter().filter_map(|row| keys.get(&row.key).map(|key| (row.key.as_str().to_owned(), key))).collect()
}

pub fn keyed_states(campaign: &Campaign, registration: Registration, instance: &Instance) -> Vec<(i32, State, Named)> {
    let mut hours = Vec::new();
    feed::feed(campaign, registration, instance, &campaign.stretches, campaign.hours(), |hour, fold| {
        let fold = fold.chain();
        fold.settle();
        let state = fold.shown().clone();
        let named = named_rows(fold, &state);
        hours.push((hour, state, named));
    });
    hours
}

#[derive(Debug, PartialEq)]
enum Took {
    Table(State, Named),
    Bytes(Vec<u8>),
}

fn took(folding: &mut feed::Folding, seed: bool) -> Took {
    match folding {
        feed::Folding::Chain(fold) => {
            fold.settle();
            let state = fold.shown().clone();
            let named = named_rows(fold.as_ref(), &state);
            Took::Table(state, named)
        }
        feed::Folding::Stream(_) => Took::Bytes(folding.stream_bytes(seed)),
    }
}

pub fn hands_over(campaign: &Campaign, registration: Registration, instance: &Instance) -> Result<(), String> {
    let seeds = |hour: i32| hour == campaign.span.first();
    let mut unbroken = Vec::new();
    feed::feed(campaign, registration, instance, &campaign.stretches, campaign.hours(), |hour, folding| unbroken.push(took(folding, seeds(hour))));
    for at in campaign.hours() {
        let mut fault = None;
        let mut index = 0;
        let mut ledger: Option<BTreeMap<u128, Vec<u8>>> = None;
        feed::feed(campaign, registration, instance, &campaign.stretches, campaign.hours(), |hour, folding| {
            if fault.is_some() {
                return;
            }
            let want = &unbroken[index];
            index += 1;
            if took(folding, seeds(hour)) != *want {
                fault = Some(format!("handed over at hour {at}, the fold differs at hour {hour}"));
                return;
            }
            let mut exported = BTreeMap::new();
            if !folding.export(&mut |key, bytes| {
                exported.insert(key, bytes.to_vec());
            }) {
                fault = Some(format!("hour {hour}: the fold keeps no state it can hand over"));
                return;
            }
            let mut changed = Vec::new();
            if let Some(held) = ledger.as_mut()
                && folding.changed(&mut |key, bytes| changed.push((key, bytes.map(<[u8]>::to_vec))))
            {
                for (key, bytes) in changed {
                    match bytes {
                        Some(bytes) => held.insert(key, bytes),
                        None => held.remove(&key),
                    };
                }
                if *held != exported {
                    fault = Some(format!("hour {hour}: the records the fold says changed do not carry its state forward"));
                    return;
                }
            } else {
                let _ = folding.changed(&mut |_, _| {});
            }
            ledger = Some(exported.clone());
            if hour == at {
                let records: Vec<(u128, Vec<u8>)> = exported.into_iter().collect();
                let mut fresh = feed::Folding::open(registration, instance, campaign);
                if let Err(why) = fresh.import(&records) {
                    fault = Some(format!("hour {hour}: {why}"));
                    return;
                }
                let _ = fresh.changed(&mut |_, _| {});
                ledger = Some(records.into_iter().collect());
                *folding = fresh;
            }
        });
        if let Some(fault) = fault {
            return Err(format!("{}: {fault}", registration.name()));
        }
    }
    Ok(())
}

fn fold_hours(campaign: &Campaign, registration: Registration, fold: &mut feed::Folding, run: u32, hours: std::ops::RangeInclusive<i32>, mut each: impl FnMut(i32, &mut feed::Folding) -> Result<(), String>) -> Result<(), String> {
    let mut holders = dataset::fold::Holders::default();
    let mut cursor = campaign.recording.cursor(run, registration.inputs());
    let from = *hours.start();
    for hour in hours {
        fold.hour(&cursor.at(hour, hour == from), &mut holders, registration, &campaign.facts.identities, hour);
        each(hour, fold)?;
    }
    Ok(())
}

pub fn carries_over_a_load(campaign: &Campaign, registration: Registration, instance: &Instance) -> Result<(), String> {
    let &[(parent, first, last), (child, load, end)] = campaign.stretches.as_slice() else {
        return Err(format!("{instance}: a load carries one parent stretch into one child stretch, not {:?}", campaign.stretches));
    };
    let joins = [load];
    let mut unbroken = BTreeMap::new();
    feed::feed_many(campaign, &[feed::Fed { registration, instance, joins: Some(&joins) }], &campaign.stretches, campaign.hours(), |_, hour, folding| {
        unbroken.insert(hour, took(folding, true));
    });
    let mut parent_fold = feed::Folding::open(registration, instance, campaign);
    fold_hours(campaign, registration, &mut parent_fold, parent, first..=last, |_, _| Ok(()))?;
    let mut records = Vec::new();
    let mut fold = feed::Folding::open(registration, instance, campaign);
    match parent_fold.reach() {
        Some(reach) => {
            if !parent_fold.export_kept(&mut |key, bytes| records.push((key, bytes.to_vec()))) {
                return Err(format!("{instance} keeps no state it can carry"));
            }
            fold.import_kept(&records).map_err(|why| format!("{instance} takes the carry: {why}"))?;
            let reached = last.saturating_sub(i32::try_from(reach).unwrap_or(i32::MAX)).saturating_add(1).max(first);
            fold_hours(campaign, registration, &mut fold, parent, reached..=last, |_, _| Ok(()))?;
        }
        None => {
            if !parent_fold.export(&mut |key, bytes| records.push((key, bytes.to_vec()))) {
                return Err(format!("{instance} keeps no state it can hand over"));
            }
            fold.import(&records).map_err(|why| format!("{instance} takes the hand-over: {why}"))?;
        }
    }
    fold.joined(dataset::fold::Seam { last, first: load, handed: last });
    fold_hours(campaign, registration, &mut fold, child, load..=end, |hour, fold| {
        if took(fold, true) == unbroken[&hour] { Ok(()) } else { Err(format!("{instance}: carried over the load at hour {load}, the fold differs from today's fold of the whole line at hour {hour}")) }
    })
}

pub fn series(campaign: &Campaign, registration: Registration, instance: &Instance) -> SeriesHours {
    let read = chart(campaign, registration, instance, campaign.span.first(), campaign.span.last(), 0);
    let mut hours = BTreeMap::new();
    for offset in 0..read.closed.len() {
        let buckets = read.closed.to_map(offset);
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

pub fn chart(campaign: &Campaign, registration: Registration, instance: &Instance, first: i32, last: i32, shift: u32) -> dataset::chart_read::Read {
    charts(campaign, registration, instance).read(first, last, shift)
}

type Entries = Vec<(i32, Vec<u8>)>;

struct Streams {
    chunks: Vec<Span>,
    hours: Vec<Entries>,
    levels: Vec<[Entries; LEVELS.len()]>,
}

impl Streams {
    fn new(campaign: &Campaign, registration: Registration, instance: &Instance, kind: Kind) -> Self {
        assert_eq!(registration.streams(), Some(kind));
        let chunks = dataset::chunks(campaign.span);
        let mut hours = vec![Vec::new(); chunks.len()];
        feed::feed(campaign, registration, instance, &campaign.stretches, campaign.hours(), |hour, fold| {
            let index = chunks.partition_point(|chunk| chunk.last() < hour);
            hours[index].push((hour, fold.stream_bytes(hour == chunks[index].first())));
        });
        let levels = chunks.iter().zip(&hours).map(|(&chunk, entries)| match kind {
            Kind::Series => dataset::level::build(chunk, entries).expect("fixture series"),
            Kind::Log => dataset::log::build(chunk, entries).expect("fixture log"),
            Kind::History => std::array::from_fn(|_| Vec::new()),
        }).collect();
        Self { chunks, hours, levels }
    }
}

fn visit(entries: &Entries, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
    let start = entries.partition_point(|(at, _)| *at < from);
    let mut last = from.saturating_sub(1);
    for (at, bytes) in entries[start..].iter().take_while(|(at, _)| *at <= through) {
        each(*at, bytes);
        last = *at;
    }
    Ok(last)
}

impl dataset::chart_read::Source for &Streams {
    fn chunks(&self) -> &[Span] { &self.chunks }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        visit(&self.hours[chunk], from, through, each)
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        visit(&self.levels[chunk][level], from, through, each)
    }
}

pub struct Charts(Streams);

pub fn charts(campaign: &Campaign, registration: Registration, instance: &Instance) -> Charts {
    Charts(Streams::new(campaign, registration, instance, Kind::Series))
}

impl Charts {
    pub fn read(&self, first: i32, last: i32, shift: u32) -> dataset::chart_read::Read {
        dataset::chart_read::read(&mut &self.0, None, first, last, shift).expect("fixture chart window")
    }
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
        self.hours.get(&hour).unwrap_or_else(|| panic!("hour {hour} is outside the fixture"))
    }

    pub fn runs(&self) -> &[Run] {
        &self.runs
    }
}

pub fn history(campaign: &Campaign, registration: Registration, instance: &Instance) -> HistoryHours {
    assert_eq!(registration.streams(), Some(Kind::History));
    let mut replay = HistoryReplay::default();
    let mut decoder = Decoder::default();
    let mut hours = BTreeMap::new();
    feed::feed(campaign, registration, instance, &campaign.stretches, campaign.hours(), |hour, fold| {
        let bytes = fold.stream_bytes(hour == campaign.span.first());
        replay.hour(hour, &decoder.hour(hour, &bytes).expect("fixture history"));
        hours.insert(hour, HistoryHour { dark: replay.dark().cloned(), open: replay.shown(i32::MIN).open });
    });
    HistoryHours { hours, runs: replay.shown(i32::MIN).runs }
}

pub struct Log(Streams);

impl Log {
    pub fn page(&mut self, hour: i32, ask: dataset::log_read::Ask) -> dataset::log_read::Page {
        dataset::log_read::page(&mut &self.0, hour, ask).expect("fixture log page")
    }
}

pub fn log(campaign: &Campaign, registration: Registration, instance: &Instance) -> Log {
    Log(Streams::new(campaign, registration, instance, Kind::Log))
}

pub fn log_across_a_reread(campaign: &Campaign, registration: Registration, instance: &Instance, (parent, first): (u32, i32), (child, load, last): (u32, i32, i32)) -> Log {
    assert_eq!(registration.streams(), Some(Kind::Log));
    let chunks = dataset::chunks(campaign.span);
    let mut hours: Vec<Entries> = vec![Vec::new(); chunks.len()];
    let identities = &campaign.facts.identities;
    let fed = |fold: &mut feed::Folding, run: u32, from: i32, through: i32, hours: &mut Vec<Entries>| {
        let mut holders = dataset::fold::Holders::default();
        let mut cursor = campaign.recording.cursor(run, registration.inputs());
        for hour in from..=through {
            fold.fed(&cursor.at(hour, hour == from), &mut holders, registration, identities, hour);
            let index = chunks.partition_point(|chunk| chunk.last() < hour);
            let bytes = fold.stream_bytes(hour == chunks[index].first());
            if run == parent || hour != load {
                hours[index].push((hour, bytes));
            }
        }
    };
    let mut parent_fold = feed::Folding::open(registration, instance, campaign);
    fed(&mut parent_fold, parent, first, load, &mut hours);
    let mut records = Vec::new();
    assert!(parent_fold.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "{instance} hands its state over whole");
    let mut fold = feed::Folding::open(registration, instance, campaign);
    fold.import(&records).unwrap_or_else(|why| panic!("{instance} takes the hand-over: {why}"));
    fold.joined(dataset::fold::Seam { last: load, first: load, handed: load });
    fed(&mut fold, child, load, last, &mut hours);
    let levels = chunks.iter().zip(&hours).map(|(&chunk, entries)| dataset::log::build(chunk, entries).expect("fixture log")).collect();
    Log(Streams { chunks, hours, levels })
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
    command_packet::Span { from_qpc, to_qpc, hour, paused, speed: Some(0), complete: true }
}

pub fn command_actor(id: u64, country: u32, tag: &str, name: &str, at_qpc: u64) -> command_packet::Actor {
    command_packet::Actor {
        id,
        player: i32::try_from(id).unwrap_or(i32::MAX),
        country,
        since_qpc: at_qpc,
        at_qpc,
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
    let index = replay_capture_spool::commands::index_line(sessions, controls, &[], branch, || Ok(())).unwrap();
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
    let pieces: Vec<replay_capture_spool::commands::LinePiece> = pieces
        .iter()
        .map(|&(segment, first_hour, last_hour)| replay_capture_spool::commands::LinePiece {
            segment,
            first_hour,
            last_hour,
            declared: first_hour,
            shares_first: false,
        })
        .collect();
    let index = replay_capture_spool::commands::index_line(sessions, controls, &pieces, branch, || Ok(())).unwrap();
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
