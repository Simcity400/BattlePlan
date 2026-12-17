use super::*;
use recording::{Candidate, Choices, Reader};

const SECOND: u64 = 8;

#[derive(Clone, Copy)]
enum Count {
    Unread,
    From(i32),
}

fn started(session: u64) -> Spooled {
    let Spooled::SessionStart(start) = super::session() else { unreachable!("a session's start") };
    Spooled::SessionStart(SessionStart { id: session, process_id: u32::try_from(session).unwrap(), process_start_time: session, ..start })
}

fn begun(id: BranchId, session: u64, reason: BranchReason, loaded: Option<Hour>, first_hour: Hour) -> Spooled {
    Spooled::BranchStart(BranchStart { id, session, loaded_hour: loaded, first_hour, parent: Parentage::Unknown, reason })
}

fn commanded(branch: BranchId, session: u64, start: Hour, hour: Hour) -> Spooled {
    use replay_recording::command_packet::{Actor, Batch, Category, Event, Kind, Origin, Packet, Span};
    let ordinal = u64::try_from(hour - start).unwrap();
    let from_qpc = u64::try_from(hour).unwrap() * 100;
    let to_qpc = from_qpc + 100;
    let first = ordinal == 0;
    let batch = Batch {
        kinds: if first { vec![Kind { id: 1, token: 1, name: "move".into(), category: Category::Army }] } else { Vec::new() },
        actors: if first { vec![Actor { id: 1, player: 1, country: 300, since_qpc: from_qpc, at_qpc: from_qpc, name: b"Player".to_vec(), tag: b"AAA".to_vec() }] } else { Vec::new() },
        departures: Vec::new(),
        events: (0..u64::try_from(hour.rem_euclid(3)).unwrap())
            .map(|at| Event { qpc: from_qpc + 10 + at, hour, actor: 1, player: 1, kind: 1, command_country: Some(300), origin: Origin::PlayerOrder, sequence: u32::try_from(at).unwrap(), paused: false })
            .collect(),
        spans: vec![Span { from_qpc, to_qpc: from_qpc + 60, complete: true, hour, paused: false, speed: Some(0) }, Span { from_qpc: from_qpc + 60, to_qpc, complete: true, hour, paused: true, speed: Some(0) }],
        clock: Vec::new(),
    };
    Spooled::Control(ControlRecord::PlayerCommands { session, packet: Box::new(Packet::pack(branch, 1, branch, ordinal, from_qpc, to_qpc, 0, &batch).unwrap()) })
}

fn played(branch: BranchId, session: u64, start: Hour, hours: std::ops::RangeInclusive<Hour>, count: Count) -> Vec<Spooled> {
    let load = i64::try_from(branch).unwrap();
    hours
        .flat_map(|hour| {
            let mut frame = frame(branch, hour, load);
            let unit = match count {
                Count::Unread => None,
                Count::From(base) => Some(base + hour),
            };
            frame.tables[TableId::Clock.index()] = TableUpdate::Snapshot(TableRows::Clock(vec![ClockRow { hour, play_session_started_at: load, unit, ..Default::default() }]));
            [Spooled::Control(ControlRecord::ClockWitness { session, qpc: 1_000 + hour as u64, hour, load_signal: Some(load) }), Spooled::Frame(frame), commanded(branch, session, start, hour)]
        })
        .collect()
}

fn lost(branch: BranchId, first_hour: Hour, last_hour: Hour) -> Spooled {
    Spooled::Gap(Gap { branch, first_hour, last_hour, reason: "synthetic loss".into() })
}

fn left(session: u64, last_hour: Hour) -> Spooled {
    Spooled::Control(ControlRecord::Detach { session, last_hour: Some(last_hour) })
}

struct Play {
    id: BranchId,
    session: u64,
    reason: BranchReason,
    loaded: Option<Hour>,
    hours: std::ops::RangeInclusive<Hour>,
    count: Count,
    gap_after: Option<(Hour, Hour)>,
    then: Option<std::ops::RangeInclusive<Hour>>,
}

fn load(id: BranchId, loaded: Hour, hours: std::ops::RangeInclusive<Hour>, count: Count) -> Play {
    Play { id, session: SESSION, reason: BranchReason::LoadSignal, loaded: Some(loaded), hours, count, gap_after: None, then: None }
}

fn opening(hours: std::ops::RangeInclusive<Hour>, count: Count) -> Play {
    Play { id: 1, session: SESSION, reason: BranchReason::SessionStart, loaded: None, hours, count, gap_after: None, then: None }
}

fn captures(plays: &[Play]) -> Vec<Vec<Spooled>> {
    let mut out: Vec<Vec<Spooled>> = Vec::new();
    let mut session = None;
    for play in plays {
        if session != Some(play.session) {
            if let (Some(held), Some(records)) = (session, out.last_mut()) {
                let last = records.iter().rev().find_map(|record| if let Spooled::Frame(frame) = record { Some(frame.hour) } else { None }).unwrap();
                records.push(left(held, last));
            }
            out.push(vec![started(play.session)]);
            session = Some(play.session);
        }
        let records = out.last_mut().unwrap();
        records.push(begun(play.id, play.session, play.reason, play.loaded, *play.hours.start()));
        records.extend(played(play.id, play.session, *play.hours.start(), play.hours.clone(), play.count));
        if let Some((first, through)) = play.gap_after {
            records.push(lost(play.id, first, through));
        }
        if let Some(then) = &play.then {
            records.extend(played(play.id, play.session, *play.hours.start(), then.clone(), play.count));
        }
    }
    if let (Some(held), Some(records)) = (session, out.last_mut()) {
        let last = records.iter().rev().find_map(|record| if let Spooled::Frame(frame) = record { Some(frame.hour) } else { None }).unwrap();
        records.push(left(held, last));
    }
    out
}

fn recorded_new(name: &str, plays: &[Play]) -> (Folder, Reader) {
    let folder = Folder::new(name);
    for (capture, records) in captures(plays).iter().enumerate() {
        let capture = u32::try_from(capture).unwrap();
        fixtures::write_journal(&folder.journal(), capture, CAMPAIGN, std::slice::from_ref(records), true).unwrap();
        let (_, _, progress) = folder.write(capture, &mut Deciding::everything(true));
        assert_eq!(progress, Progress::Finished);
    }
    let reader = crate::campaign::recorded::Recorded::open_path(&folder.recording()).unwrap().reader().clone();
    (folder, reader)
}

type Stretches = Vec<(u32, Hour, Hour)>;

fn line(reader: &Reader, tip: u32, choices: &Choices) -> Stretches {
    reader.line(u64::from(tip), choices).unwrap().stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect()
}

fn parent(reader: &Reader, run: u32) -> Option<(u32, Hour, recording::Evidence, bool)> {
    let held = &reader.branches().runs[run as usize];
    held.parent.map(|parent| (parent.run.0, parent.hour, parent.evidence, held.carried))
}

fn candidates(reader: &Reader, run: u32) -> Vec<(u32, Hour, recording::Evidence)> {
    reader.branches().runs[run as usize].candidates.iter().map(|candidate| (candidate.run.0, candidate.hour, candidate.evidence)).collect()
}

fn choosing(reader: &Reader, child: u32, parent: u32) -> Choices {
    let candidate = reader.branches().runs[child as usize].candidates.iter().find(|candidate| candidate.run.0 == parent).copied().expect("the parent is one of the run's candidates");
    let mut choices = Choices::default();
    choices.parents.insert(RunId(child), Some(Candidate { evidence: recording::Evidence::Chosen, ..candidate }));
    choices
}

use recording::Evidence::{Counters as COUNTERS, Only as ONLY, Process as PROCESS, Unconfirmed as UNCONFIRMED, Unrecorded as UNRECORDED};

#[test]
fn a_rewind_with_one_earlier_session_and_no_shared_counter_joins_it_provisionally() {
    let (_folder, reader) = recorded_new("join-unconfirmed", &[opening(0..=60, Count::Unread), load(2, 29, 30..=50, Count::Unread)]);
    assert_eq!(parent(&reader, 1), Some((0, 30, UNCONFIRMED, false)), "the old default, provisional and not carried");
    assert_eq!(candidates(&reader, 1), [(0, 30, UNCONFIRMED)]);
    assert_eq!(line(&reader, 1, &Choices::default()), [(0, 0, 29), (1, 30, 50)]);
}

#[test]
fn a_second_session_on_the_same_recording_with_missing_clocks_joins_the_first_provisionally() {
    let second = Play { id: 2, session: SECOND, reason: BranchReason::SessionStart, loaded: None, hours: 20..=35, count: Count::Unread, gap_after: None, then: None };
    let (_folder, reader) = recorded_new("join-second-session", &[opening(0..=40, Count::Unread), second]);
    assert_eq!(parent(&reader, 1), Some((0, 20, UNCONFIRMED, false)));
    assert_eq!(candidates(&reader, 1), [(0, 20, UNCONFIRMED)]);
    assert_eq!(line(&reader, 1, &Choices::default()), [(0, 0, 19), (1, 20, 35)]);
}

#[test]
fn a_load_outside_every_earlier_session_goes_on_from_the_play_recorded_before_it() {
    let plays = [
        opening(0..=20, Count::Unread),
        load(2, 39, 40..=50, Count::Unread),
        load(3, 38, 45..=55, Count::Unread),
    ];
    let (_folder, reader) = recorded_new("join-unrecorded", &plays);
    assert_eq!(parent(&reader, 1), Some((0, 40, UNRECORDED, false)));
    assert_eq!(candidates(&reader, 1), [(0, 40, UNRECORDED)]);
    assert_eq!(line(&reader, 1, &Choices::default()), [(0, 0, 20), (1, 40, 50)]);
    assert_eq!(parent(&reader, 2), Some((0, 39, UNRECORDED, false)), "the intervening session began after the loaded save");
    assert_eq!(candidates(&reader, 2), [(0, 39, UNRECORDED)]);
    assert_eq!(line(&reader, 2, &Choices::default()), [(0, 0, 20), (2, 45, 55)]);
}

#[test]
fn a_rewind_into_the_middle_of_a_gap_goes_on_from_the_session_before_the_gap() {
    let gapped = Play { gap_after: Some((21, 39)), then: Some(40..=60), ..opening(0..=20, Count::Unread) };
    let (_folder, reader) = recorded_new("join-into-gap", &[gapped, load(2, 29, 30..=45, Count::Unread)]);
    assert_eq!(parent(&reader, 1), Some((0, 21, PROCESS, true)), "the same branch goes on after its gap");
    assert_eq!(parent(&reader, 2), Some((0, 30, UNCONFIRMED, false)), "the run before the gap at the cut");
    assert_eq!(candidates(&reader, 2), [(0, 30, UNCONFIRMED)]);
    assert_eq!(line(&reader, 2, &Choices::default()), [(0, 0, 20), (2, 30, 45)]);
}

#[test]
fn the_same_hour_loaded_twice_begins_both_lines_on_the_original() {
    let (_folder, reader) = recorded_new("join-twice", &[opening(0..=60, Count::Unread), load(2, 29, 30..=40, Count::Unread), load(3, 29, 30..=35, Count::Unread)]);
    assert_eq!(parent(&reader, 1), Some((0, 30, UNCONFIRMED, false)));
    assert_eq!(parent(&reader, 2), Some((0, 30, UNCONFIRMED, false)));
    assert_eq!(line(&reader, 1, &Choices::default()), [(0, 0, 29), (1, 30, 40)]);
    assert_eq!(line(&reader, 2, &Choices::default()), [(0, 0, 29), (2, 30, 35)]);
}

#[test]
fn two_overlapping_earlier_sessions_both_viable_default_to_the_latest_and_offer_both() {
    let (_folder, reader) = recorded_new("join-two-viable", &[opening(0..=60, Count::Unread), load(2, 29, 30..=60, Count::Unread), load(3, 44, 45..=50, Count::Unread)]);
    assert_eq!(parent(&reader, 2), Some((1, 45, UNCONFIRMED, false)), "the latest viable history, as the old default");
    assert_eq!(candidates(&reader, 2), [(0, 45, UNCONFIRMED), (1, 45, UNCONFIRMED)]);
    assert_eq!(line(&reader, 2, &Choices::default()), [(0, 0, 29), (1, 30, 44), (2, 45, 50)]);
    let other = reader.line(2, &choosing(&reader, 2, 0)).unwrap();
    assert_eq!(other.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect::<Vec<_>>(), [(0, 0, 44), (2, 45, 50)]);
    assert!(other.joins.iter().all(|join| !join.carried), "a chosen parent carries nothing of its forms");
}

#[test]
fn a_counter_that_allows_the_only_earlier_session_confirms_and_carries_it() {
    let (_folder, reader) = recorded_new("join-only", &[opening(0..=60, Count::From(0)), load(2, 29, 30..=50, Count::From(100))]);
    assert_eq!(parent(&reader, 1), Some((0, 30, ONLY, true)));
    assert_eq!(candidates(&reader, 1), []);
    assert_eq!(line(&reader, 1, &Choices::default()), [(0, 0, 29), (1, 30, 50)]);
}

#[test]
fn counters_that_rule_out_every_other_earlier_session_confirm_the_one_left() {
    let (_folder, reader) = recorded_new("join-counters", &[opening(0..=60, Count::From(0)), load(2, 29, 30..=60, Count::From(1_000)), load(3, 44, 45..=50, Count::From(50))]);
    assert_eq!(parent(&reader, 1), Some((0, 30, ONLY, true)));
    assert_eq!(parent(&reader, 2), Some((0, 45, COUNTERS, true)));
    assert_eq!(candidates(&reader, 2), []);
    assert_eq!(line(&reader, 2, &Choices::default()), [(0, 0, 44), (2, 45, 50)]);
}

fn jump(id: BranchId, hours: std::ops::RangeInclusive<Hour>) -> Play {
    Play { id, session: SESSION, reason: BranchReason::HourDiscontinuity, loaded: Some(*hours.start()), hours, count: Count::Unread, gap_after: None, then: None }
}

#[test]
fn a_jump_forward_past_a_trailing_gap_goes_on_from_the_last_recorded_run_and_keeps_the_hours_between_a_gap() {
    let trailing = Play { gap_after: Some((11, 14)), ..opening(0..=10, Count::Unread) };
    let (folder, reader) = recorded_new("join-trailing-gap", &[trailing, jump(2, 20..=30)]);
    assert_eq!(parent(&reader, 1), Some((0, 15, PROCESS, true)), "the first hour past the branch's extent, seeded at its last recorded hour");
    assert_eq!(line(&reader, 1, &Choices::default()), [(0, 0, 10), (1, 20, 30)]);
    let recorded = crate::campaign::recorded::Recorded::open_path(&folder.recording()).unwrap();
    let mut standings = Vec::new();
    for overlay in recorded.reader().overlay_files() {
        let file = overlay.recording_file();
        let Ok(dir) = file.run_dir(RunId(1)) else { continue };
        for held in &dir.tables {
            if matches!(held.spec.table, recording_format::TableId::Carry(_)) {
                standings.push((held.spec.table, held.standings.at(20)));
            }
        }
    }
    assert!(standings.iter().any(|(_, standing)| *standing == Some(recording_format::Standing::Complete)), "{standings:?}");
    assert!(standings.iter().all(|(_, standing)| !matches!(standing, Some(recording_format::Standing::NotRecorded(_)))), "no carried form failed its seed from the parent's last recorded hour: {standings:?}");
}

#[test]
fn a_load_at_an_hour_before_the_first_sample_keeps_the_parent_only_through_the_loaded_hour() {
    let (_folder, reader) = recorded_new("join-loaded-cut", &[opening(0..=60, Count::From(0)), load(2, 50, 55..=70, Count::From(100))]);
    assert_eq!(parent(&reader, 1), Some((0, 51, ONLY, true)), "the parent's hours after the save was loaded were abandoned play");
    assert_eq!(line(&reader, 1, &Choices::default()), [(0, 0, 50), (1, 55, 70)]);
}

fn tips(reader: &Reader, choices: &Choices) -> Vec<u32> {
    reader.branches().tips(choices).iter().map(|branch| branch.tip.0).collect()
}

#[test]
fn a_session_loaded_from_inside_keeps_its_own_line_and_one_gone_on_from_its_end_gives_it_up() {
    let (_folder, reader) = recorded_new("join-fork-tip", &[opening(0..=60, Count::From(0)), load(2, 29, 30..=40, Count::From(100)), load(3, 29, 30..=45, Count::From(200)), jump(4, 70..=80)]);
    assert_eq!(parent(&reader, 3), Some((2, 46, PROCESS, true)));
    assert_eq!(tips(&reader, &Choices::default()), [0, 1, 3]);
    assert_eq!(line(&reader, 0, &Choices::default()), [(0, 0, 60)]);
    assert_eq!(line(&reader, 3, &Choices::default()), [(0, 0, 29), (2, 30, 45), (3, 70, 80)]);
}
