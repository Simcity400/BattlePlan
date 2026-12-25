use recording_format::Revision;
use replay::campaign::{CampaignHistory, build_history, encode_session_facts, file::{self, ResumeState, Saved}, recorded::{Recorded, Which}, session_facts_for, tighten::Original, validate_records};
use replay_capture_spool::{commands::{Index, LinePiece, index, index_line, player_id}, spool::{Recovered, Recovery, Tail}};
use replay_data::format::FormatVersion;
use replay_recording::{branches::{BranchReason, BranchStart, BranchTracker, Parentage}, command_packet::{Actor, Batch, Category, ClockAction, Control, Event, Kind, Origin, Packet, Phase, Span}, control::ControlRecord, identity::{IdentityCodec, SessionStart}, records::Records};
use std::{fmt::Write, fs, io, path::Path};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetThreadTimes(thread: isize, created: *mut u64, exited: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

fn thread_ns() -> u64 {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetThreadTimes(GetCurrentThread(), &mut created, &mut exited, &mut kernel, &mut user) };
    (kernel + user) * 100
}

#[derive(Clone, Copy)]
struct Watch(u64, std::time::Instant);

impl Watch {
    fn start() -> Self {
        let thread = thread_ns();
        Self(thread, std::time::Instant::now())
    }
    fn stop(self, spent: &mut Spent) {
        let clock = self.1.elapsed().as_nanos() as u64;
        spent.0 += clock;
        spent.1 += thread_ns() - self.0;
    }
}

#[derive(Clone, Copy, Default)]
struct Spent(u64, u64);

impl std::fmt::Display for Spent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} us of the clock, {} of the thread", self.0 / 1000, self.1 / 1000)
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, most: u64) -> u64 {
        self.next() % most
    }
}

fn sum(bytes: &[u8]) -> String {
    format!("{:08x}", crc32fast::hash(bytes))
}

fn or_none<T: ToString>(value: Option<T>) -> String {
    value.map_or("-".to_owned(), |value| value.to_string())
}

fn place(revision: Revision) -> String {
    let root: String = revision.root.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{} {} {root}", revision.number, revision.length)
}

fn tell_history(history: &CampaignHistory, out: &mut String) -> io::Result<()> {
    writeln!(out, "history {} {} sessions", sum(&history.campaign_id), history.sessions.len()).unwrap();
    for branch in &history.branches {
        let mut start = Vec::new();
        branch.start.encode(&mut start)?;
        let hours: Vec<u8> = branch.hours.iter().flat_map(|hour| hour.to_le_bytes()).collect();
        writeln!(out, "branch {} {} {} {} {}", branch.start.id, sum(&start), branch.hours.len(), sum(&hours), or_none(branch.last_missing_hour)).unwrap();
    }
    let mut stranger = history.sessions[0].clone();
    stranger.id = 0xffff_ffff_0000;
    let mut other = history.sessions[0].clone();
    other.process_id ^= 1;
    for session in history.sessions.iter().chain([&stranger, &other]) {
        match history.session_tail(session.id) {
            Some(tail) => writeln!(out, "tail {} {} {} {} {}", session.id, tail.branch, tail.hour, or_none(tail.load_signal), tail.recorded).unwrap(),
            None => writeln!(out, "tail {} -", session.id).unwrap(),
        }
        match history.tracker_for(session) {
            Ok(tracker) => tell_tracker(&tracker, out),
            Err(error) => writeln!(out, "no tracker: {error}").unwrap(),
        }
    }
    Ok(())
}

fn tell_tracker(tracker: &BranchTracker, out: &mut String) {
    let last = tracker.last_observation().map_or("-".to_owned(), |(branch, hour)| format!("{branch} {hour}"));
    writeln!(out, "tracker {last} {} {} {}", or_none(tracker.last_load_signal()), or_none(tracker.first_recorded_hour()), tracker.branches().count()).unwrap();
}

fn tell_recorded(recorded: Recorded, out: &mut String) -> io::Result<()> {
    writeln!(out, "revision {} saved {}", place(recorded.revision()), recorded.saved_revision().map_or("-".to_owned(), place)).unwrap();
    let mut identity = Vec::new();
    recorded.identity.encode(&mut identity)?;
    writeln!(out, "campaign {} {} {} {} {}", sum(&recorded.campaign_id), sum(&identity), recorded.capture_mode.byte(), recorded.damaged_parts, recorded.content_verified()).unwrap();
    let records = Records {
        sessions: recorded.sessions.clone(), branches: recorded.branches.clone(), gaps: recorded.gaps.clone(), controls: recorded.controls.to_vec(), notes: recorded.recovery_notes.clone(), cursors: recorded.cursors.clone(), stops: recorded.stops.clone(),
    };
    writeln!(out, "records {} {} {} {} {} {} {} {}", sum(&records.encode(FormatVersion::CURRENT)?), records.sessions.len(), records.branches.len(), records.gaps.len(), records.controls.len(), records.notes.len(), records.cursors.len(), records.stops.len()).unwrap();
    recorded.warnings.iter().for_each(|warning| writeln!(out, "warning {warning}").unwrap());
    recorded.index.iter().for_each(|span| writeln!(out, "span {} {} {} {} {}", span.branch, span.run.0, span.epoch, span.first_hour, span.last_hour).unwrap());
    for branch in &recorded.branches {
        let losses: Vec<String> = recorded.event_losses(branch.id).map(|(after, hour)| format!("{after}..{hour}")).collect();
        writeln!(out, "losses {} {}", branch.id, losses.join(" ")).unwrap();
    }
    writeln!(out, "partial {}", recorded.partial().is_some()).unwrap();
    for cursor in &recorded.cursors {
        let last = recorded.cursor(&cursor.source, cursor.capture).expect("it is there");
        writeln!(out, "cursor {} {} {} {}", cursor.capture, last.session, last.segments, last.finished).unwrap();
    }
    if let Some(saved) = recorded.saved_revision() {
        let mut wrong = saved;
        wrong.root[3] ^= 1;
        writeln!(out, "holds {} {}", recorded.contains_revision(saved).unwrap_or(false), recorded.contains_revision(wrong).unwrap_or(false)).unwrap();
    }
    match recorded.into_history() {
        Ok(history) => tell_history(&history, out)?,
        Err(error) => writeln!(out, "no history: {error}").unwrap(),
    }
    Ok(())
}

fn still(path: &Path) -> String {
    Original::open(path).map_or("-".to_owned(), |held| held.still_recording(path).map_or("refused".to_owned(), |still| still.to_string()))
}

fn shapes(out: &str) -> io::Result<()> {
    let (kinds, keeps, logs) = (replay_journal::schema::schema()?, replay_journal::schema::keeps_last(), replay_data::rows::logs());
    let names = replay_journal::schema::names();
    let mut text = String::new();
    for (table, kinds) in kinds.iter().enumerate() {
        let columns: Vec<String> = kinds.iter().enumerate().map(|(column, kind)| format!("{}:{kind:?}", (names.column)(table, column))).collect();
        writeln!(text, "{} log {} keeps {} {}", (names.table)(table), logs[table], keeps[table], columns.join(" ")).unwrap();
    }
    fs::write(out, text)
}

fn tell_file(path: &Path) -> io::Result<String> {
    let mut out = String::new();
    writeln!(out, "holds no revision {} still recorded {}", file::holds_no_revision(path), still(path)).unwrap();
    match file::newest(path) {
        Ok(newest) => writeln!(out, "newest {} saved {} campaign {} damaged {}", place(newest.revision), newest.saved.map_or("-".to_owned(), place), newest.campaign.map_or("-".to_owned(), |campaign| sum(&campaign)), newest.damaged_roots).unwrap(),
        Err(error) => writeln!(out, "no newest: {error}").unwrap(),
    }
    match file::intact_newest(path) {
        Ok(newest) => writeln!(out, "goes on from {}", place(newest.revision)).unwrap(),
        Err(error) => writeln!(out, "nobody goes on: {error}").unwrap(),
    }
    for which in [Which::Newest, Which::Saved] {
        match Recorded::open_as(path, which) {
            Ok(recorded) => tell_recorded(recorded, &mut out)?,
            Err(error) => writeln!(out, "not opened: {error}").unwrap(),
        }
    }
    Ok(out)
}

fn told(recording: &str, out: &str) -> io::Result<()> {
    let path = Path::new(recording);
    let mut text = tell_file(path)?;
    let held = file::open_reading(path)?;
    if let Some(caller) = recording_writer::caller_state(&held)? {
        let state = ResumeState::decode(&caller)?;
        assert_eq!(state.encode()?, caller);
        let saved = match state.saved { Saved::No => "no".to_owned(), Saved::This => "this".to_owned(), Saved::Earlier(revision) => place(revision) };
        let run = state.run.as_ref().map_or("-".to_owned(), |run| format!("{} {} {} {}", run.run.0, run.branch, run.epoch, run.first_hour));
        writeln!(text, "state {} {} {} {} {saved} {} {} {} {run} {} {} named {}", sum(&state.source), state.capture, state.at.segment, state.at.read, sum(&state.identity), sum(&state.campaign), sum(&state.records), sum(&state.adapter), sum(&state.writers), state.campaign_named()?.map_or("-".to_owned(), |campaign| sum(&campaign))).unwrap();
        fs::write(format!("{out}.state"), &caller)?;
    }
    if let Ok(recorded) = Recorded::open_newest(path) {
        let identity = recorded.identity.clone();
        let mut other = identity.clone();
        other.exe_hash[0] ^= 1;
        let facts = encode_session_facts(&identity, b"a pack of facts")?;
        writeln!(text, "facts {} {:?} {:?}", sum(&facts), session_facts_for(&facts, &identity).map(<[u8]>::len), session_facts_for(&facts, &other).map(<[u8]>::len)).unwrap();
    }
    fs::write(out, text)
}

fn facts(recording: &str, held: &str, out: &str) -> io::Result<()> {
    let identity = Recorded::open_newest(Path::new(recording))?.identity;
    let bytes = fs::read(held)?;
    let pack = session_facts_for(&bytes, &identity).map_or("-".to_owned(), |pack| format!("{} {}", pack.len(), sum(pack)));
    let mut file = fs::File::open(held)?;
    let place = replay::campaign::session_facts_place(&mut file, &identity)?.map_or("-".to_owned(), |(at, length)| format!("{at} {length}"));
    fs::write(out, format!("facts {pack} at {place}\n"))
}

fn recover(bytes: &[u8]) -> io::Result<Recovery<Recovered>> {
    let tail: Tail<Recovered> = Tail::default();
    Ok(tail.finish(&mut io::Cursor::new(bytes), bytes.len(), Recovered::keep, |_| Ok(()))?.expect("nothing was held before"))
}

fn spool(folder: &str, out: &str) -> io::Result<()> {
    let mut held = Vec::new();
    for entry in fs::read_dir(folder)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(number) = name.strip_prefix("spool.").and_then(|rest| rest.strip_suffix(".h4s")) {
            held.push((number.parse().map_err(io::Error::other)?, recover(&fs::read(Path::new(folder).join(&name))?)?));
        }
    }
    held.reverse();
    let mut text = String::new();
    match CampaignHistory::from_spool(b"a campaign", &held) {
        Ok(history) => tell_history(&history, &mut text)?,
        Err(error) => writeln!(text, "no history: {error}").unwrap(),
    }
    fs::write(out, text)
}

fn damaged(recording: &str, folder: &str, seed: u64, count: u64) -> io::Result<()> {
    let folder = Path::new(folder);
    fs::create_dir_all(folder)?;
    let whole = fs::read(recording)?;
    let r = &mut Random(seed);
    let (mut cases, mut text) = (String::new(), String::new());
    let work = folder.join("damaged.battleplan");
    for case in 0..count {
        let mut bytes = whole.clone();
        let most = if r.below(2) == 0 { 400 } else { whole.len() as u64 };
        let from_end = r.below(most).min(whole.len() as u64 - 1);
        let at = whole.len() as u64 - 1 - from_end;
        let by = if r.below(3) == 0 { 0 } else { 1 + r.below(255) as u8 };
        if by == 0 { bytes.truncate(at as usize) } else { bytes[at as usize] ^= by }
        writeln!(cases, "{at} {by}").unwrap();
        fs::write(&work, &bytes)?;
        writeln!(text, "case {case} {at} {by}").unwrap();
        text.push_str(&tell_file(&work)?);
    }
    fs::remove_file(&work)?;
    fs::write(folder.join("cases"), cases)?;
    fs::write(folder.join("damaged.rust"), text)
}

fn float(value: Option<f64>) -> String {
    value.map_or("-".to_owned(), |value| format!("{:016x}", value.to_bits()))
}

fn tell_index(index: &Index, r: &mut Random, out: &mut String) {
    let held = &index.analysis;
    writeln!(out, "index {} {} {} {}", held.recorded, held.lost_observations, held.unattributed_commands, index.scanned).unwrap();
    for player in &held.players {
        let categories: Vec<String> = player.categories.iter().map(|(category, count)| format!("{}:{count}", *category as u8)).collect();
        let kinds: Vec<String> = player.unresolved_kinds.iter().map(|(name, count)| format!("{name}:{count}")).collect();
        writeln!(
            out, "player {} {} {} {} {} {} {} {} {} {} {} {} [{}] [{}] {} {} {}", player.session, player.capture, player.world, player.actor.id, player.actor.at_qpc, player.commands, player.unresolved_commands, player.unclassified_commands, player.coverage_complete,
            player.confirmed_orders, or_none(player.paused_orders), player.paused_unresolved_commands, categories.join(" "), kinds.join(" "), float(player.observed_minutes), float(player.confirmed_orders_per_minute), float(player.apm)
        ).unwrap();
    }
    for change in &held.clock {
        writeln!(
            out, "clock {} {} {} {} {} {} {} {} {} {} {}", change.session, change.capture, change.world, change.hour, float(Some(change.seconds_into_session)), change.change, or_none(change.game_speed), change.complete, or_none(change.player_key),
            change.player.as_deref().unwrap_or("-"), change.country.as_deref().unwrap_or("-")
        ).unwrap();
    }
    for command in &held.hotjoin_commands {
        writeln!(out, "hotjoin {} {} {} {} {} {} {} {} {} {}", command.session, command.capture, command.world, command.branch, command.hour, command.qpc, command.paused, command.command, command.player_key, command.sequence).unwrap();
    }
    for timeline in &index.timelines {
        writeln!(
            out, "timeline {} {} {} {} {} {} {} {} {} {:?} {:?}", timeline.session, timeline.capture, timeline.world, timeline.hours.0, timeline.hours.1, or_none(timeline.load_from_qpc), timeline.frequency, timeline.complete, timeline.spans.len(), timeline.unknown_hours, timeline.paused_unknown_hours
        ).unwrap();
        for change in &timeline.clock {
            writeln!(out, "  change {} {} {} {} {} {} {}", change.qpc, change.hour, change.control as u8, change.paused, or_none(change.speed), change.complete, change.by.map_or("-".to_owned(), |by| format!("{} {} {}", by.actor, by.player, by.kind))).unwrap();
        }
        let hours: Vec<i32> = timeline.spans.iter().map(|span| span.hour).collect();
        let (low, high) = (hours.first().copied().unwrap_or(0), hours.last().copied().unwrap_or(0));
        let ticks = (timeline.spans.first().map_or(0, |span| span.from_qpc), timeline.spans.last().map_or(1, |span| span.to_qpc));
        let mut questions = vec![(low, high)];
        for _ in 0..12 {
            let first = low - 1 + r.below((high - low + 3) as u64) as i32;
            questions.push((first, first - 1 + r.below((high - low + 3) as u64) as i32));
        }
        for (first, last) in questions {
            let from = (ticks.0 + r.below(ticks.1 - ticks.0 + 1)).saturating_sub(r.below(3));
            let to = from + r.below(ticks.1 - ticks.0 + 3);
            writeln!(out, "  hours {first} {last} clock {} bounds {}", timeline.clock(first, last).map_or("-".to_owned(), |m| format!("{} {} {} {} {} {} {} {}", m.recorded_ticks, or_none(m.playing_ticks), m.frequency, m.complete, m.first_hour, m.last_hour, m.from_qpc, m.to_qpc)), timeline.bounds(first, last).map_or("-".to_owned(), |(from, to)| format!("{from} {to}"))).unwrap();
            let measured = timeline.measure(first, last, from, to).map_or("-".to_owned(), |m| format!("{} {} {} {} {} {}", float(Some(m.minutes)), m.ticks, m.frequency, m.complete, m.first_hour, m.last_hour));
            writeln!(out, "  measure {first} {last} {from} {to} {measured}").unwrap();
        }
        for (&actor, history) in &timeline.actors {
            writeln!(out, "  actor {actor} {} {}", player_id(timeline, actor, history), or_none(timeline.departures.get(&actor))).unwrap();
            for (version, seen) in history.iter().enumerate() {
                let (first, last) = (low + r.below((high - low + 1) as u64) as i32, high - r.below((high - low + 1) as u64) as i32);
                let mut counted = |first: i32, last: i32| {
                    let (counts, unknown) = match timeline.counts.get(&(actor, version)) { Some(series) if first <= last => series.range(first, last), _ => Default::default() };
                    write!(out, " | {first} {last}: {} {} {} {} {} {unknown}", counts.orders, counts.paused_orders, counts.unresolved, counts.unclassified, counts.paused_unresolved).unwrap();
                };
                counted(low, high);
                counted(first, last);
                counted(first, first);
                writeln!(out, " seen {} {}", seen.at_qpc, seen.country).unwrap();
            }
        }
    }
}

fn tell_all(sessions: &[SessionStart], controls: &[ControlRecord], pieces: &[LinePiece], branches: &[u64], r: &mut Random, out: &mut String) {
    for &branch in branches {
        writeln!(out, "branch {branch}").unwrap();
        match index(sessions, controls, branch) {
            Ok(index) => tell_index(&index, r, out),
            Err(error) => writeln!(out, "refused: {error}").unwrap(),
        }
    }
    for pieces in [pieces, &[]] {
        writeln!(out, "line of {}", pieces.len()).unwrap();
        match index_line(sessions, controls, pieces, branches[0], || Ok(())) {
            Ok(index) => tell_index(&index, r, out),
            Err(error) => writeln!(out, "refused: {error}").unwrap(),
        }
    }
}

fn put(given: &mut Vec<u8>, bytes: &[u8]) {
    given.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    given.extend_from_slice(bytes);
}

fn write_case(given: &mut Vec<u8>, sessions: &[SessionStart], controls: &[ControlRecord], pieces: &[LinePiece], branches: &[u64], seed: u64) -> io::Result<()> {
    let records = Records { sessions: sessions.to_vec(), controls: controls.to_vec(), ..Records::default() };
    given.push(1);
    given.extend_from_slice(&seed.to_le_bytes());
    put(given, &records.encode(FormatVersion::CURRENT)?);
    given.extend_from_slice(&(branches.len() as u32).to_le_bytes());
    branches.iter().for_each(|branch| given.extend_from_slice(&branch.to_le_bytes()));
    given.extend_from_slice(&(pieces.len() as u32).to_le_bytes());
    for piece in pieces {
        given.extend_from_slice(&piece.segment.to_le_bytes());
        [piece.first_hour, piece.last_hour, piece.declared].iter().for_each(|hour| given.extend_from_slice(&hour.to_le_bytes()));
        given.push(u8::from(piece.shares_first));
        given.push(u8::from(piece.load_session.is_some()));
        given.extend_from_slice(&piece.load_session.unwrap_or(0).to_le_bytes());
    }
    Ok(())
}

const NAMES: [&str; 5] = ["Ann", "Bert", "", "Zo\u{eb}", "Ann"];
const KINDS: [(&str, Category); 8] = [
    ("CMoveUnits", Category::Army), ("CPostHotJoinCommand", Category::Session), ("CUnknownThing", Category::Other), ("CSetSpeed", Category::System), ("CBuild", Category::Construction), ("CResearch", Category::Research), ("CSelect", Category::Selection),
    ("CPlan", Category::BattlePlans),
];

struct World {
    capture: u64,
    world: u64,
    ordinal: u64,
    qpc: u64,
    hour: i32,
    paused: bool,
    speed: i32,
    actors: Vec<Actor>,
    gone: Vec<u64>,
}

fn packet(r: &mut Random, world: &mut World, branch: u64, faulty: bool) -> Option<Packet> {
    let mut batch = Batch::default();
    let from = if faulty && r.below(30) == 0 { world.qpc + 3 } else { world.qpc };
    if world.ordinal == 0 && !(faulty && r.below(20) == 0) {
        batch.kinds = KINDS.iter().enumerate().map(|(id, &(name, category))| Kind { id: id as u32, token: 7, name: name.into(), category }).collect();
        world.actors = (1..=1 + r.below(4)).map(|id| Actor { id, player: id as i32 * 3, country: r.below(4) as u32, since_qpc: from, at_qpc: from, name: NAMES[r.below(5) as usize].into(), tag: b"GER".to_vec() }).collect();
        batch.actors = world.actors.clone();
    }
    let mut now = from;
    for _ in 0..r.below(6) {
        let until = now + r.below(500);
        batch.spans.push(Span { from_qpc: now, to_qpc: until, complete: !(faulty && r.below(15) == 0), hour: world.hour, paused: world.paused, speed: Some(world.speed) });
        for _ in 0..r.below(5) {
            let actor = &world.actors.get(r.below(world.actors.len().max(1) as u64) as usize);
            let (id, player) = match actor { Some(actor) if !(faulty && r.below(40) == 0) => (actor.id, actor.player), _ => (99, 5) };
            if world.gone.contains(&id) { continue }
            let origin = match r.below(5) { 0 => Origin::Unresolved, 1 => Origin::AutonomousCountry, _ => Origin::PlayerOrder };
            let kind = if faulty && r.below(40) == 0 { 77 } else { r.below(8) as u32 };
            let hour = if faulty && r.below(40) == 0 { world.hour + 1 } else { world.hour };
            let last = batch.events.last().map_or(now, |event| event.qpc.max(now));
            batch.events.push(Event { qpc: last + r.below(until - last + 1), hour, actor: id, player, kind, command_country: Some(3), origin, sequence: r.below(100) as u32, paused: world.paused });
        }
        now = until + if faulty && r.below(20) == 0 { 2 } else { 0 };
        match r.below(6) {
            0 => { world.paused = !world.paused; if r.below(3) != 0 { batch.clock.push(ClockAction { qpc: now, control: Control::Pause, actor: 1, player: 3, kind: 3 }) } }
            1 => { world.speed = r.below(5) as i32; if r.below(3) != 0 { batch.clock.push(ClockAction { qpc: now, control: Control::Speed, actor: 98, player: 4, kind: 3 }) } }
            _ => if !world.paused { world.hour += 1 + i32::from(faulty && r.below(25) == 0) }
        }
        if faulty && r.below(200) == 0 { world.hour -= 1 }
    }
    let to = now + r.below(20);
    if world.ordinal != 0 && r.below(4) == 0 && !world.actors.is_empty() {
        let at = r.below(world.actors.len() as u64) as usize;
        let actor = &mut world.actors[at];
        actor.at_qpc = to;
        actor.country = r.below(4) as u32;
        if r.below(4) == 0 { actor.name = NAMES[r.below(5) as usize].into() }
        batch.actors.push(actor.clone());
    }
    if r.below(12) == 0 && !world.actors.is_empty() {
        let id = world.actors[r.below(world.actors.len() as u64) as usize].id;
        if !world.gone.contains(&id) { world.gone.push(id); batch.departures.push((id, to)) }
    }
    let lost = if faulty && r.below(25) == 0 { 1 + r.below(4) } else { 0 };
    let packed = Packet::pack(branch, world.capture, world.world, world.ordinal, from, to, lost, &batch).ok();
    world.qpc = to;
    world.ordinal += 1 + u64::from(faulty && r.below(40) == 0);
    packed
}

fn commands(folder: &str, seed: u64, count: u64) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let (mut given, mut out) = (b"R6ORDERS".to_vec(), String::new());
    let mut refused = 0;
    for case in seed..seed + count {
        let r = &mut Random(case);
        let faulty = r.below(3) != 0;
        let mut session = replay_capture_spool::commands::test_support::session();
        session.qpc_frequency = 1 + r.below(1000);
        let sessions = if faulty && r.below(20) == 0 { Vec::new() } else { vec![session.clone()] };
        let mut controls = Vec::new();
        let (mut hour, mut qpc) = (60_000, 100);
        let mut pieces: Vec<LinePiece> = Vec::new();
        for branch in 1..=1 + r.below(3) {
            let mut world = World { capture: 1, world: branch, ordinal: 0, qpc, hour, paused: r.below(2) == 0, speed: 2, actors: Vec::new(), gone: Vec::new() };
            for _ in 0..1 + r.below(12) {
                let named = if r.below(15) == 0 { branch + 1 } else { branch };
                controls.extend(packet(r, &mut world, named, faulty).map(|packet| ControlRecord::PlayerCommands { session: session.id, packet: Box::new(packet) }));
            }
            pieces.push(LinePiece { segment: branch, first_hour: hour + r.below(2) as i32, last_hour: world.hour, declared: hour, shares_first: r.below(2) == 0, load_session: (r.below(4) != 0).then_some(session.id) });
            (hour, qpc) = (world.hour + r.below(2) as i32 - i32::from(r.below(5) == 0), world.qpc);
        }
        if r.below(3) == 0 && controls.len() > 1 { let at = r.below(controls.len() as u64 - 1) as usize; controls.swap(at, at + 1) }
        if faulty && r.below(8) == 0 && !controls.is_empty() { let again = controls[r.below(controls.len() as u64) as usize].clone(); controls.push(again) }
        let branches: Vec<u64> = (1..=pieces.len() as u64 + 1).collect();
        write_case(&mut given, &sessions, &controls, &pieces, &branches, case)?;
        writeln!(out, "case {case}").unwrap();
        tell_all(&sessions, &controls, &pieces, &branches, r_of(case), &mut out);
    }
    refused += out.lines().filter(|line| line.starts_with("refused")).count();
    given.push(0);
    fs::write(Path::new(folder).join("given"), given)?;
    fs::write(Path::new(folder).join("orders.rust"), &out)?;
    println!("{count} cases, {} lines, {refused} refused", out.lines().count());
    Ok(())
}

fn r_of(seed: u64) -> &'static mut Random {
    Box::leak(Box::new(Random(seed ^ 0x5555)))
}

fn time(recording: &str, rounds: u64) -> io::Result<()> {
    let recorded = Recorded::open_newest(Path::new(recording))?;
    let branches: Vec<u64> = recorded.branches.iter().map(|branch| branch.id).collect();
    for _ in 0..rounds {
        let mut spent = Spent::default();
        let watch = Watch::start();
        let mut spans = 0;
        for &branch in &branches {
            spans += index(&recorded.sessions, &recorded.controls, branch)?.timelines.iter().map(|timeline| timeline.spans.len()).sum::<usize>();
        }
        watch.stop(&mut spent);
        println!("time: commands of {} controls, {spans} spans, {spent}", recorded.controls.len());
    }
    Ok(())
}

fn orders(recording: &str, folder: &str) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let recorded = Recorded::open_newest(Path::new(recording))?;
    let (mut given, mut out) = (b"R6ORDERS".to_vec(), String::new());
    let branches: Vec<u64> = recorded.branches.iter().map(|branch| branch.id).collect();
    let pieces: Vec<LinePiece> = recorded.index.iter().map(|span| {
        let start = recorded.branches.iter().find(|start| start.id == span.branch).expect("a run's branch");
        LinePiece { segment: span.branch, first_hour: span.first_hour, last_hour: span.last_hour, declared: start.first_hour, shares_first: false, load_session: Some(start.session) }
    }).collect();
    write_case(&mut given, &recorded.sessions, &recorded.controls, &pieces, &branches, 1)?;
    writeln!(out, "case 1").unwrap();
    tell_all(&recorded.sessions, &recorded.controls, &pieces, &branches, r_of(1), &mut out);
    given.push(0);
    fs::write(Path::new(folder).join("given"), given)?;
    fs::write(Path::new(folder).join("orders.rust"), &out)?;
    println!("{} controls, {} lines", recorded.controls.len(), out.lines().count());
    Ok(())
}

fn history(folder: &str, seed: u64, count: u64) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let (mut given, mut out) = (b"R6HISTOR".to_vec(), String::new());
    for case in seed..seed + count {
        let r = &mut Random(case);
        let mut records = Records::default();
        let mut session = replay_capture_spool::commands::test_support::session();
        for id in 1..=1 + r.below(3) {
            session.id = id;
            records.sessions.push(session.clone());
        }
        let (mut hour, mut held) = (60_000, Vec::new());
        for id in 1..=1 + r.below(5) {
            let owner = 1 + r.below(records.sessions.len() as u64);
            let is_first = records.branches.iter().all(|start| start.session != owner);
            let start = BranchStart { id, session: owner, loaded_hour: None, first_hour: hour, parent: Parentage::Unknown, reason: if is_first { BranchReason::SessionStart } else { BranchReason::LoadSignal } };
            records.branches.push(start.clone());
            let signal = (r.below(3) != 0).then(|| r.below(4) as i64);
            let first = hour + r.below(3) as i32;
            let last = first + r.below(20) as i32;
            if r.below(8) != 0 { held.push((id, first, last, signal)) }
            if r.below(3) != 0 { records.controls.push(ControlRecord::ClockWitness { session: owner, qpc: 100 * u64::from(id as u32) + r.below(50), hour: last, load_signal: if r.below(3) == 0 { Some(5) } else { signal } }) }
            if r.below(6) == 0 { records.controls.push(ControlRecord::ClockWitness { session: owner, qpc: 100 * u64::from(id as u32) + r.below(50), hour: last - r.below(3) as i32, load_signal: signal }) }
            if r.below(3) == 0 { records.gaps.push(replay_recording::branches::Gap { branch: if r.below(20) == 0 { 40 } else { id }, first_hour: last + 1, last_hour: last + 1 + r.below(4) as i32, reason: "why".into() }) }
            if r.below(2) == 0 {
                let at = last + r.below(4) as i32;
                let mut packet = Packet::pack(id, 1, id, 0, 1, 2, 0, &Batch::default())?;
                let qpc = 1 + 100 * u64::from(id as u32) + r.below(80);
                packet.phase = Some(Phase { start: start.clone(), campaign: *b"0123abcd-0123-4567-89ab-0123456789ab", qpc, hour: at, load_signal: r.below(3) as i64 });
                records.controls.push(ControlRecord::PlayerCommands { session: owner, packet: Box::new(packet) });
            }
            hour = last + 1 - r.below(5) as i32;
        }
        match r.below(12) {
            0 => records.controls.push(ControlRecord::EventLoss { session: 1, branch: r.below(4), after_hour: 1, hour: 2 }),
            1 => records.controls.extend((0..2).map(|_| ControlRecord::Partial { session: 1, reason: "some part".into(), failed_hour: None })),
            2 => records.controls.push(ControlRecord::Detach { session: 9, last_hour: None }),
            3 => records.sessions.push(records.sessions[0].clone()),
            4 => records.branches.push(records.branches[0].clone()),
            _ => {}
        }
        let bytes = records.encode(FormatVersion::CURRENT)?;
        given.push(1);
        put(&mut given, &bytes);
        given.extend_from_slice(&(held.len() as u32).to_le_bytes());
        for &(branch, first, last, signal) in &held {
            given.extend_from_slice(&u64::to_le_bytes(branch));
            [first, last].iter().for_each(|hour| given.extend_from_slice(&hour.to_le_bytes()));
            given.push(u8::from(signal.is_some()));
            given.extend_from_slice(&signal.unwrap_or(0).to_le_bytes());
        }
        writeln!(out, "case {case}").unwrap();
        out.push_str(&history_of(&records, &held)?);
    }
    given.push(0);
    fs::write(Path::new(folder).join("given"), given)?;
    fs::write(Path::new(folder).join("history.rust"), &out)?;
    println!("{count} cases, {} lines, {} refused", out.lines().count(), out.lines().filter(|line| line.starts_with("no history")).count());
    Ok(())
}

fn history_of(records: &Records, held: &[(u64, i32, i32, Option<i64>)]) -> io::Result<String> {
    let mut out = String::new();
    let identity = records.sessions[0].identity.clone();
    let (mut gaps, mut controls, mut warnings, mut parts) = (records.gaps.clone(), records.controls.clone(), Vec::new(), 0);
    match validate_records(&identity, b"0123ABCD-0123-4567-89ab-0123456789ab", &records.sessions, &records.branches, &mut gaps, &mut controls, &mut warnings, &mut parts) {
        Ok(()) => writeln!(out, "checked {} {} {parts} {}", gaps.len(), controls.len(), warnings.join(" / ")).unwrap(),
        Err(error) => writeln!(out, "no records: {error}").unwrap(),
    }
    match build_history(b"a campaign".to_vec(), identity, records.sessions.clone(), &records.branches, &records.gaps, &records.controls, held) {
        Ok(history) => tell_history(&history, &mut out)?,
        Err(error) => writeln!(out, "no history: {error}").unwrap(),
    }
    Ok(out)
}

fn hold(path: &str, go: &str) -> io::Result<()> {
    let path = Path::new(path);
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true);
    let file = match file::open_for_writing(&options, path) {
        Ok(file) => file,
        Err(error) => return fs::write(format!("{go}.said"), if error.kind() == io::ErrorKind::ResourceBusy { "busy" } else { "refused" }),
    };
    fs::write(format!("{go}.said"), "held")?;
    while !Path::new(go).exists() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    fs::write(format!("{go}.place"), file::place_of(&file, path).map_or("-".to_owned(), |path| path.display().to_string()))
}

fn run() -> io::Result<()> {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let number = |word: &str| word.parse::<u64>().map_err(io::Error::other);
    match words.as_slice() {
        ["told", recording, out] => told(recording, out),
        ["facts", recording, held, out] => facts(recording, held, out),
        ["hold", path, go] => hold(path, go),
        ["still", path, out] => fs::write(out, still(Path::new(path))),
        ["shapes", out] => shapes(out),
        ["spool", folder, out] => spool(folder, out),
        ["damaged", recording, folder, seed, count] => damaged(recording, folder, number(seed)?, number(count)?),
        ["commands", folder, seed, count] => commands(folder, number(seed)?, number(count)?),
        ["time", recording, rounds] => time(recording, number(rounds)?),
        ["orders", recording, folder] => orders(recording, folder),
        ["history", folder, seed, count] => history(folder, number(seed)?, number(count)?),
        _ => Err(io::Error::other("told RECORDING OUT | spool FOLDER OUT | damaged RECORDING FOLDER SEED COUNT | commands FOLDER SEED COUNT | orders RECORDING FOLDER | history FOLDER SEED COUNT")),
    }
}

fn main() -> io::Result<()> {
    std::thread::Builder::new().stack_size(512 << 20).spawn(run)?.join().expect("the work ends")
}
