use replay_recording::control::ControlRecord;
use replay_recording::command_packet::{Actor, Category, ClockAction, Control, Origin, PlayerName, Span};
use replay_data::codec::invalid_static as invalid;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    io,
};

mod index;
pub use index::{
    ClockChange, ClockMeasurement, CountSeries, Counts, Index, Measurement, Timeline, clock_changes,
};

#[cfg(feature = "test-support")]
pub mod test_support;

pub fn player_id(timeline: &Timeline, actor: u64, history: &[Actor]) -> String {
    let name = &history[0].name;
    let shared = timeline
        .actors
        .iter()
        .any(|(&other, observations)| other != actor && observations.iter().any(|observation| observation.name == *name));
    let unnamed = std::str::from_utf8(name).map_or(name.is_empty(), |text| text.trim().is_empty());
    if unnamed || shared || history.iter().any(|observation| observation.name != *name) {
        return format!(
            "lifetime:{}:{}:{}:{actor}",
            timeline.session, timeline.capture, timeline.world
        );
    }
    let mut id = String::with_capacity(5 + 2 * name.len());
    id.push_str("name:");
    for byte in name {
        write!(id, "{byte:02x}").unwrap();
    }
    id
}


#[derive(Debug, Serialize)]
pub struct PlayerSummary {
    pub session: u64,
    pub capture: u64,
    pub world: u64,
    pub actor: Actor,
    pub commands: u64,
    pub unresolved_commands: u64,
    pub unclassified_commands: u64,
    pub coverage_complete: bool,
    pub confirmed_orders: u64,
    pub paused_orders: Option<u64>,
    pub paused_unresolved_commands: u64,
    pub categories: BTreeMap<Category, u64>,
    pub unresolved_kinds: BTreeMap<String, u64>,
    pub observed_minutes: Option<f64>,
    pub confirmed_orders_per_minute: Option<f64>,
    pub apm: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct ClockReport {
    pub session: u64,
    pub capture: u64,
    pub world: u64,
    pub hour: i32,
    pub seconds_into_session: f64,
    pub change: String,
    pub game_speed: Option<i32>,
    pub complete: bool,
    pub player_key: Option<i32>,
    pub player: Option<String>,
    pub country: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct HotjoinCommand {
    pub session: u64,
    pub capture: u64,
    pub world: u64,
    pub branch: u64,
    pub hour: i32,
    pub qpc: u64,
    pub paused: bool,
    pub command: String,
    pub player_key: i32,
    pub sequence: u32,
}

pub fn clock_word(control: Control, paused: bool, speed: Option<i32>) -> String {
    match (control, speed) {
        (Control::Pause, _) if paused => "Paused".to_owned(),
        (Control::Pause, _) => "Unpaused".to_owned(),
        (Control::Speed, Some(speed)) => format!("Speed {}", speed + 1),
        (Control::Speed, None) => "Speed changed".to_owned(),
    }
}

#[derive(Debug, Serialize)]
pub struct Analysis {
    pub recorded: bool,
    pub lost_observations: u64,
    pub unattributed_commands: u64,
    pub players: Vec<PlayerSummary>,
    pub clock: Vec<ClockReport>,
    pub hotjoin_commands: Vec<HotjoinCommand>,
}

pub fn analyze(
    sessions: &[replay_recording::identity::SessionStart],
    controls: &[ControlRecord],
    branch: u64,
) -> io::Result<Analysis> {
    Ok(index(sessions, controls, branch)?.analysis)
}

pub fn index(
    sessions: &[replay_recording::identity::SessionStart],
    controls: &[ControlRecord],
    branch: u64,
) -> io::Result<Index> {
    index_with(sessions, controls, branch, || Ok(()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinePiece {
    pub segment: u64,
    pub first_hour: i32,
    pub last_hour: i32,
    pub declared: i32,
    pub shares_first: bool,
    pub load_session: Option<u64>,
}

pub fn command_hours(pieces: &[LinePiece]) -> Vec<(i32, i32)> {
    pieces
        .iter()
        .enumerate()
        .map(|(at, piece)| {
            let last = pieces.get(at + 1).map_or(piece.last_hour, |next| {
                if next.shares_first {
                    piece.last_hour.min(next.first_hour)
                } else {
                    piece.last_hour.min(next.declared - 1)
                }
            });
            (piece.declared.min(piece.first_hour), last)
        })
        .collect()
}

fn load_from_qpc(before: &Timeline, after: &Timeline, session: u64) -> Option<u64> {
    if before.session != session
        || after.session != session
        || before.capture != after.capture
        || before.world >= after.world
        || before.last_packet_to? < after.first_packet_from?
    {
        return None;
    }
    let resumed = after.spans.first()?;
    if resumed.hour != after.hours.0 || before.spans.last()?.to_qpc > resumed.from_qpc {
        return None;
    }
    let kept = before.clock(before.hours.0, before.hours.1)?;
    let adjacent = resumed.hour == kept.last_hour || resumed.hour == kept.last_hour.saturating_add(1);
    (kept.last_hour == before.hours.1 && adjacent).then_some(kept.to_qpc)
}

pub fn index_line(
    sessions: &[replay_recording::identity::SessionStart],
    controls: &[ControlRecord],
    pieces: &[LinePiece],
    fallback_branch: u64,
    mut check: impl FnMut() -> io::Result<()>,
) -> io::Result<Index> {
    let mut index: Option<Index> = None;
    for (piece, (first, last)) in pieces.iter().zip(command_hours(pieces)) {
        let mut held = index_with(sessions, controls, piece.segment, &mut check)?;
        held.analysis.hotjoin_commands.retain(|command| (first..=last).contains(&command.hour));
        for timeline in &mut held.timelines {
            timeline.hours = (first, last);
            let kept = timeline.bounds(first, last);
            timeline.actors.retain(|_, history| {
                history.retain(|observation| kept.is_some_and(|(_, to)| observation.at_qpc <= to));
                !history.is_empty()
            });
        }
        match &mut index {
            None => index = Some(held),
            Some(index) => {
                if let Some(session) = piece.load_session
                    && let Some(before) = index.timelines.last()
                    && let Some(after) = held.timelines.first_mut()
                {
                    after.load_from_qpc = load_from_qpc(before, after, session);
                }
                index.analysis.recorded |= held.analysis.recorded;
                index.analysis.lost_observations += held.analysis.lost_observations;
                index.analysis.unattributed_commands += held.analysis.unattributed_commands;
                index.analysis.players.extend(held.analysis.players);
                index.analysis.hotjoin_commands.extend(held.analysis.hotjoin_commands);
                index.timelines.extend(held.timelines);
                index.scanned += held.scanned;
            }
        }
    }
    match index {
        Some(index) => Ok(index),
        None => index_with(sessions, controls, fallback_branch, check),
    }
}

pub fn index_with(
    sessions: &[replay_recording::identity::SessionStart],
    controls: &[ControlRecord],
    branch: u64,
    mut check: impl FnMut() -> io::Result<()>,
) -> io::Result<Index> {
    #[derive(Default)]
    struct Window {
        spans: Vec<Span>,
        intervals: Vec<(u64, u64)>,
        first_packet_from: Option<u64>,
        last_packet_to: Option<u64>,
        complete: bool,
        next: u64,
        to: Option<u64>,
        actors: BTreeMap<u64, Vec<Actor>>,
        clock: Vec<ClockAction>,
        counts: BTreeMap<(u64, usize), CountSeries>,
        unknown_hours: BTreeSet<i32>,
        paused_unknown_hours: BTreeSet<i32>,
        catalogued: bool,
        timing: index::Timing,
    }
    let mut limits: BTreeMap<(u64, u64, u64), u64> = BTreeMap::new();
    for control in controls {
        check()?;
        if let ControlRecord::PlayerCommands { session, packet } = control
            && packet.branch == branch
        {
            limits
                .entry((*session, packet.capture, packet.world))
                .and_modify(|last| *last = (*last).max(packet.ordinal))
                .or_insert(packet.ordinal);
        }
    }
    let mut kinds = BTreeMap::new();
    let mut summaries: BTreeMap<(u64, u64, u64, u64), PlayerSummary> = BTreeMap::new();
    let mut departures = BTreeMap::new();
    let mut windows: BTreeMap<(u64, u64, u64), Window> = BTreeMap::new();
    let mut packets = BTreeMap::new();
    let mut lost_observations = 0_u64;
    let mut unattributed_commands = 0_u64;
    let mut hotjoin_commands = Vec::new();
    for control in controls {
        let ControlRecord::PlayerCommands { session, packet } = control else {
            continue;
        };
        let key = (*session, packet.capture, packet.world);
        if !limits.get(&key).is_some_and(|last| packet.ordinal <= *last) {
            continue;
        }
        if let Some(previous) = packets.insert((key, packet.ordinal), packet) {
            if previous != packet {
                return Err(invalid("conflicting command packet identity"));
            }
        }
    }
    let scanned = packets.len();
    let mut unpacker = replay_recording::command_packet::Unpacker::new()?;
    for ((key, _), packet) in packets {
        check()?;
        let window = windows.entry(key).or_insert_with(|| Window {
            complete: true,
            ..Window::default()
        });
        let packet_complete = packet.ordinal == window.next
            && packet.lost == 0
            && window.to.is_none_or(|to| to == packet.from_qpc);
        window.complete &= packet_complete;
        window.to = Some(packet.to_qpc);
        window.next = packet
            .ordinal
            .checked_add(1)
            .ok_or_else(|| invalid("command packet ordinal overflow"))?;
        let batch = unpacker.unpack(packet)?;
        if packet.ordinal == 0 && batch.kinds.is_empty() {
            window.complete = false;
        }
        for kind in batch.kinds {
            window.catalogued = true;
            if kinds.insert((key, kind.id), kind).is_some() {
                return Err(invalid("repeated command kind definition"));
            }
        }
        for actor in batch.actors {
            let actor_key = (key.0, key.1, key.2, actor.id);
            if actor.id == 0 || actor.since_qpc > actor.at_qpc || actor.at_qpc > packet.to_qpc {
                return Err(invalid("invalid command actor identity"));
            }
            let history = window.actors.entry(actor.id).or_default();
            if history.last().is_none_or(|previous| previous != &actor) {
                if history
                    .last()
                    .is_some_and(|previous| previous.at_qpc > actor.at_qpc)
                {
                    return Err(invalid("command actor observations out of order"));
                }
                history.push(actor.clone());
            }
            if let Some(previous) = summaries.get_mut(&actor_key) {
                if previous.actor.player != actor.player
                    || previous.actor.since_qpc != actor.since_qpc
                {
                    return Err(invalid("command actor identity changed"));
                }
                previous.actor = actor;
            } else {
                summaries.insert(
                    actor_key,
                    PlayerSummary {
                        session: key.0,
                        capture: packet.capture,
                        world: packet.world,
                        actor,
                        commands: 0,
                        unresolved_commands: 0,
                        unclassified_commands: 0,
                        coverage_complete: false,
                        confirmed_orders: 0,
                        paused_orders: Some(0),
                        paused_unresolved_commands: 0,
                        categories: BTreeMap::new(),
                        unresolved_kinds: BTreeMap::new(),
                        observed_minutes: None,
                        confirmed_orders_per_minute: None,
                        apm: None,
                    },
                );
            }
        }
        for (actor, time) in batch.departures {
            if time < packet.from_qpc
                || time > packet.to_qpc
                || departures
                    .insert((key.0, key.1, key.2, actor), time)
                    .is_some()
            {
                return Err(invalid("invalid or repeated command player departure"));
            }
        }
        if packet.branch != branch {
            continue;
        }
        if window.spans.is_empty() {
            if !packet_complete {
                window.first_packet_from = None;
            } else if packet.ordinal == 0 {
                window.first_packet_from = Some(packet.from_qpc);
            }
        }
        if !batch.spans.is_empty() || window.last_packet_to.is_some() {
            window.last_packet_to = packet_complete.then_some(packet.to_qpc);
        }
        lost_observations = lost_observations
            .checked_add(packet.lost)
            .ok_or_else(|| invalid("command loss count overflow"))?;
        if let Some((_, to)) = window.intervals.last_mut()
            && *to == packet.from_qpc
        {
            *to = packet.to_qpc;
        } else {
            window.intervals.push((packet.from_qpc, packet.to_qpc));
        }
        for mut span in batch.spans {
            span.complete &= packet_complete && window.catalogued;
            if window
                .spans
                .last()
                .is_some_and(|previous| previous.to_qpc > span.from_qpc)
            {
                return Err(invalid("overlapping command coverage intervals"));
            }
            window.complete &= span.complete;
            window.spans.push(span);
        }
        for action in batch.clock {
            if action.qpc < packet.from_qpc || action.qpc > packet.to_qpc {
                return Err(invalid("clock action outside its command packet"));
            }
            window.clock.push(action);
        }
        for event in batch.events {
            let kind = kinds.get(&(key, event.kind));
            if let Some(marker) = kind.filter(|kind| kind.is_hotjoin()) {
                hotjoin_commands.push(HotjoinCommand {
                    session: key.0,
                    capture: packet.capture,
                    world: packet.world,
                    branch,
                    hour: event.hour,
                    qpc: event.qpc,
                    paused: event.paused,
                    command: marker.name.clone(),
                    player_key: event.player,
                    sequence: event.sequence,
                });
                continue;
            }
            if !window
                .spans
                .iter()
                .rev()
                .take_while(|span| span.to_qpc >= packet.from_qpc)
                .any(|span| {
                    span.from_qpc <= event.qpc
                        && event.qpc <= span.to_qpc
                        && span.paused == event.paused
                        && span.hour == event.hour
                })
            {
                window.complete = false;
                window.unknown_hours.insert(event.hour);
            }
            let actor_key = (key.0, key.1, key.2, event.actor);
            let Some(summary) = summaries.get_mut(&actor_key) else {
                unattributed_commands = unattributed_commands
                    .checked_add(1)
                    .ok_or_else(|| invalid("command count overflow"))?;
                if event.paused {
                    window.paused_unknown_hours.insert(event.hour);
                } else {
                    window.complete = false;
                    window.unknown_hours.insert(event.hour);
                }
                continue;
            };
            if summary.actor.player != event.player
                || event.qpc < summary.actor.since_qpc
                || departures
                    .get(&actor_key)
                    .is_some_and(|&end| event.qpc > end)
            {
                return Err(invalid("command actor outside its recorded lifetime"));
            }
            let Some(kind) = kind else {
                if event.paused {
                    window.paused_unknown_hours.insert(event.hour);
                } else {
                    window.complete = false;
                    window.unknown_hours.insert(event.hour);
                }
                continue;
            };
            if event.origin == Origin::AutonomousCountry {
                continue;
            }
            let history = &window.actors[&event.actor];
            let version = history
                .partition_point(|actor| actor.at_qpc <= event.qpc)
                .checked_sub(1)
                .ok_or_else(|| invalid("command precedes its player observation"))?;
            window
                .counts
                .entry((event.actor, version))
                .or_default()
                .observe(&event, kind.category)?;
            if event.paused {
                if kind.category == Category::Other {
                    summary.paused_unresolved_commands += 1;
                }
                if kind.category.counted() {
                    if event.origin == Origin::PlayerOrder {
                        *summary.paused_orders.as_mut().unwrap() += 1;
                    } else {
                        summary.paused_unresolved_commands += 1;
                    }
                }
                continue;
            }
            summary.unclassified_commands += u64::from(kind.category == Category::Other);
            if !kind.category.counted() {
                continue;
            }
            summary.commands += 1;
            if event.origin == Origin::PlayerOrder {
                summary.confirmed_orders += 1;
                *summary.categories.entry(kind.category).or_default() += 1;
            } else {
                summary.unresolved_commands += 1;
                *summary
                    .unresolved_kinds
                    .entry(kind.name.clone())
                    .or_default() += 1;
            }
        }
    }
    for window in windows.values_mut() {
        window.timing = index::Timing::new(&window.spans)?;
    }
    for ((session, capture, world, actor), summary) in &mut summaries {
        let frequency = sessions
            .iter()
            .find(|entry| entry.id == *session)
            .map(|entry| entry.qpc_frequency)
            .filter(|&value| value != 0)
            .ok_or_else(|| invalid("command session frequency missing"))?;
        let window = &windows[&(*session, *capture, *world)];
        let until = departures
            .get(&(*session, *capture, *world, *actor))
            .copied()
            .unwrap_or(u64::MAX);
        let mut ticks = 0_u64;
        let history = &window.actors[actor];
        for (version, observation) in history.iter().enumerate() {
            if observation.country == 0 {
                continue;
            }
            let end = history
                .get(version + 1)
                .map_or(until, |next| next.at_qpc.min(until));
            let duration = window
                .timing
                .between(&window.spans, observation.at_qpc, end);
            ticks = ticks
                .checked_add(
                    u64::try_from(duration).map_err(|_| invalid("command duration overflow"))?,
                )
                .ok_or_else(|| invalid("command duration overflow"))?;
        }
        let minutes = ticks as f64 / frequency as f64 / 60.0;
        summary.observed_minutes = window.complete.then_some(minutes);
        summary.coverage_complete = window.complete;
        if !window.complete
            || !window.paused_unknown_hours.is_empty()
            || summary.paused_unresolved_commands != 0
        {
            summary.paused_orders = None;
        }
        summary.confirmed_orders_per_minute =
            (window.complete && ticks != 0).then(|| summary.confirmed_orders as f64 / minutes);
        summary.apm = summary
            .confirmed_orders_per_minute
            .filter(|_| summary.unresolved_commands == 0 && summary.unclassified_commands == 0);
    }
    let mut clock = Vec::new();
    let mut changes = BTreeMap::new();
    for (&(session, capture, world), window) in &windows {
        let frequency = sessions
            .iter()
            .find(|entry| entry.id == session)
            .map(|entry| entry.qpc_frequency)
            .filter(|&value| value != 0)
            .ok_or_else(|| invalid("command session frequency missing"))?;
        let held = clock_changes(&window.spans, &window.clock)?;
        let start = window.spans.first().map_or(0, |span| span.from_qpc);
        for change in &held {
            let by = change.by.map(|action| {
                let observed = window.actors.get(&action.actor).and_then(|history| {
                    history[..history.partition_point(|actor| actor.at_qpc <= change.qpc)].last()
                });
                (action.player, observed)
            });
            clock.push(ClockReport {
                session,
                capture,
                world,
                hour: change.hour,
                seconds_into_session: (change.qpc - start) as f64 / frequency as f64,
                change: clock_word(change.control, change.paused, change.speed),
                game_speed: change.speed.map(|speed| speed + 1),
                complete: change.complete,
                player_key: by.map(|(player, _)| player),
                player: by.and_then(|(key, observed)| {
                    observed.map(|actor| PlayerName::of(&actor.name).label(key))
                }),
                country: by
                    .and_then(|(_, observed)| observed)
                    .and_then(|actor| std::str::from_utf8(&actor.tag).ok())
                    .filter(|tag| !tag.is_empty())
                    .map(str::to_owned),
            });
        }
        changes.insert((session, capture, world), held);
    }
    let analysis = Analysis {
        recorded: !limits.is_empty(),
        lost_observations,
        unattributed_commands,
        players: summaries
            .into_iter()
            .filter(|(key, summary)| {
                let until = departures.get(key).copied().unwrap_or(u64::MAX);
                windows[&(key.0, key.1, key.2)]
                    .intervals
                    .iter()
                    .any(|&(from, to)| summary.actor.since_qpc <= to && until >= from)
            })
            .map(|(_, summary)| summary)
            .collect(),
        clock,
        hotjoin_commands,
    };
    let mut timelines = engine_allocation::vec(windows.len())?;
    for ((session, capture, world), window) in windows {
        let frequency = sessions
            .iter()
            .find(|entry| entry.id == session)
            .map(|entry| entry.qpc_frequency)
            .filter(|&value| value != 0)
            .ok_or_else(|| invalid("command session frequency missing"))?;
        let actor_departures = departures
            .iter()
            .filter_map(|(&(s, c, w, actor), &time)| {
                ((s, c, w) == (session, capture, world)).then_some((actor, time))
            })
            .collect();
        let mut timeline = Timeline {
            hours: (i32::MIN, i32::MAX),
            load_from_qpc: None,
            first_packet_from: window.first_packet_from,
            last_packet_to: window.last_packet_to,
            session,
            capture,
            world,
            frequency,
            complete: window.complete,
            spans: window.spans,
            actors: window.actors,
            departures: actor_departures,
            counts: window.counts,
            unknown_hours: window.unknown_hours,
            paused_unknown_hours: window.paused_unknown_hours,
            clock: changes.remove(&(session, capture, world)).unwrap_or_default(),
            timing: window.timing,
        };
        timeline.prepare()?;
        timelines.push(timeline);
    }
    Ok(Index {
        analysis,
        timelines,
        scanned,
    })
}
