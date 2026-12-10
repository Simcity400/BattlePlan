use replay_data::identity::{CaptureMode, Identity, Roster, SampleBoundary, SessionStart, Verification};
use replay_recording::command_packet::{Actor, Batch, Category, ClockAction, Control, Event, Kind, Origin, Packet, Span};
use replay_recording::control::ControlRecord;

use super::{Plan, object};

pub const BRANCH: u64 = 1;
pub const FREQUENCY: u64 = 1_000;

#[derive(Clone, Debug, Default)]
pub struct Packets {
    pub sessions: Vec<SessionStart>,
    pub controls: Vec<ControlRecord>,
}

fn session(id: u64) -> SessionStart {
    SessionStart {
        id,
        process_id: u32::try_from(id).unwrap_or(1),
        process_start_time: id,
        qpc_frequency: FREQUENCY,
        sample_boundary: SampleBoundary::EndOfHour,
        capture_mode: CaptureMode::Full,
        identity: Identity {
            game_version: "generated".into(),
            exe_hash: [1; 32],
            exe_size: 1,
            vanilla_hash: [2; 32],
            dlc: Vec::new(),
            mods: Vec::new(),
            coverage_policy: 1,
            language: "generated".into(),
            recorder_version: "generated".into(),
            collector_hash: [3; 32],
            verification: Verification::Verified { launcher: Roster::default(), memory: Roster::default() },
        },
    }
}

fn session_of(run: usize) -> u64 {
    7 + u64::try_from(run % 2).unwrap_or(0)
}

fn kinds() -> Vec<Kind> {
    vec![Kind { id: 1, token: 1, name: "move".into(), category: Category::Army }, Kind { id: 2, token: 2, name: "unsorted".into(), category: Category::Other }, Kind { id: 3, token: 3, name: "build".into(), category: Category::Production }]
}

fn hour_batch(run: usize, at: usize, first: bool, hour: i32, from_qpc: u64, to_qpc: u64) -> Batch {
    let country = |offset: usize| object(u8::try_from((run + offset) % 4).unwrap_or(0));
    let mut actors = Vec::new();
    let since = 10 * FREQUENCY;
    if first {
        actors.push(Actor { id: 1, player: 1, country: country(0), since_qpc: since, at_qpc: from_qpc, user: b"alpha".to_vec(), name: b"Alpha".to_vec(), tag: b"AAA".to_vec() });
        actors.push(Actor { id: 2, player: 2, country: country(0), since_qpc: since, at_qpc: from_qpc, user: Vec::new(), name: Vec::new(), tag: b"AAA".to_vec() });
    }
    if at == 5 && !first {
        actors.push(Actor { id: 1, player: 1, country: country(1), since_qpc: since, at_qpc: from_qpc + 100, user: b"alpha".to_vec(), name: b"Alpha".to_vec(), tag: b"BBB".to_vec() });
    }
    let departed = at >= 9;
    let departures = if at == 9 && !first { vec![(2, from_qpc + 50)] } else { Vec::new() };
    let paused_hour = hour.rem_euclid(5) == 0;
    let split = from_qpc + (to_qpc - from_qpc) * 3 / 5;
    let spans = vec![Span { from_qpc, to_qpc: split, complete: hour.rem_euclid(11) != 0, hour, paused: false, speed: Some(0) }, Span { from_qpc: split, to_qpc, complete: true, hour, paused: true, speed: Some(0) }];
    let mut events = Vec::new();
    for count in 0..hour.rem_euclid(4) {
        let count = u32::try_from(count).unwrap_or(0);
        let paused = paused_hour && count == 0;
        let qpc = if paused { split + 10 + u64::from(count) } else { from_qpc + 200 + u64::from(count) };
        let kind = if hour.rem_euclid(9) == 0 && count == 1 { 2 } else if count == 2 { 3 } else { 1 };
        let origin = if hour.rem_euclid(7) == 0 { Origin::Unresolved } else { Origin::PlayerOrder };
        events.push(Event { qpc, hour, actor: 1, player: 1, kind, command_country: None, origin, sequence: count, paused });
    }
    if !departed && hour.rem_euclid(3) == 1 {
        events.push(Event { qpc: from_qpc + 300, hour, actor: 2, player: 2, kind: 1, command_country: None, origin: Origin::PlayerOrder, sequence: 9, paused: false });
    }
    events.sort_by_key(|event| event.qpc);
    let clock = if paused_hour { vec![ClockAction { qpc: split, control: Control::Pause, actor: 1, player: 1, kind: 1 }] } else { Vec::new() };
    Batch { kinds: if first { kinds() } else { Vec::new() }, actors, departures, events, spans, clock }
}

impl Plan {
    pub fn packets(&self) -> Packets {
        let mut out = Packets { sessions: vec![session(7), session(8)], controls: Vec::new() };
        let mut hour = self.first_hour();
        for (run, planned) in self.runs.iter().enumerate() {
            if run > 0 {
                hour += i32::from(planned.after);
            }
            let world = u64::try_from(run + 1).unwrap_or(1);
            let mut ordinal = 0u64;
            for (at, hour_plan) in planned.hours.iter().enumerate() {
                let current = hour + i32::try_from(at).unwrap_or(i32::MAX);
                if hour_plan.recorded {
                    let from_qpc = u64::try_from(at).unwrap_or(0) * 2 * FREQUENCY + 10 * FREQUENCY;
                    let to_qpc = from_qpc + 2 * FREQUENCY;
                    let batch = hour_batch(run, at, ordinal == 0, current, from_qpc, to_qpc);
                    let lost = u64::from(current.rem_euclid(13) == 0);
                    let packet = Packet::pack(BRANCH, 1, world, ordinal, from_qpc, to_qpc, lost, &batch).unwrap_or_else(|why| panic!("the generated packet of hour {current} packs: {why}"));
                    out.controls.push(ControlRecord::PlayerCommands { session: session_of(run), packet: Box::new(packet) });
                    ordinal += 1;
                }
            }
            hour += i32::try_from(planned.hours.len()).unwrap_or(i32::MAX);
        }
        out
    }
}
