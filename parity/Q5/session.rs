use recorder_replay::replay_io::{self as sessions, Admissions, Destination, Discarded, Live, Naming, Refusal};
use replay::campaign::{file, recorded::{Recorded, Span}};
use replay_data::{cadence, format::FormatVersion, rows::{TABLE_COUNT, TableId, TableRows}, scope::records};
use replay_frame::frame::{DecodedFrame, FrameInput, TableInput, TableView};
use replay_journal::{capture::{Capture, Stop}, columnar_journal::{JournalWriter, Witness, segments}, native_frame::FrameWriter, schema::schema};
use replay_columnar::envelope;
use replay_recording::{branches::{BranchReason, BranchStart, Parentage}, control::ControlRecord, identity::{IdentityCodec, SessionStart}};
use replay_capture_spool::spool::{Record, encode_record};
use std::{cell::Cell, collections::BTreeMap, fs, io, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}}};

#[global_allocator]
static ALLOCATOR: engine_heap::SegmentHeap = engine_heap::SegmentHeap;

fn option<'a>(options: &'a [String], name: &str) -> Option<&'a str> {
    options.iter().find_map(|word| word.strip_prefix(name)?.strip_prefix('='))
}

fn number(options: &[String], name: &str, otherwise: u64) -> u64 {
    option(options, name).map_or(otherwise, |word| word.parse().expect("a number"))
}

struct Making {
    folder: PathBuf,
    journal: JournalWriter,
    writer: FrameWriter,
    session: SessionStart,
    capture: u32,
    branch: Option<u64>,
    next: i32,
    ordinal: u32,
    hours: u64,
}

fn begin(folder: &Path, campaign: &[u8], session: &SessionStart, capture: u32) -> io::Result<JournalWriter> {
    let (mut content, mut encoded) = (Vec::new(), Vec::new());
    session.identity.encode(&mut content)?;
    session.encode(&mut encoded)?;
    let identity = envelope::Identity { schema: envelope::schema_digest(&schema()?), campaign: campaign.to_vec(), content: content.clone(), capture_mode: session.capture_mode.byte() };
    let told = Capture {
        campaign_id: campaign.to_vec(), content, capture_mode: session.capture_mode.byte(), sessions: vec![encoded], run_sessions: Vec::new(), stop: None,
        format: FormatVersion::CURRENT.version(), journaled: 0, controls: Vec::new(),
    };
    fs::create_dir_all(folder)?;
    JournalWriter::create(folder, capture, &identity.chain_bytes()?, &told)
}

/// An hour as a collector meets it.
struct Met {
    span: Span,
    hour: i32,
    start: BranchStart,
    /// The game's mark of the load that its branch follows, when that is made up.
    load: Option<i64>,
}

/// The hours of a recording one after the other. `loads=EVERY,BACK`: after so many hours the player loads the save of so many hours
/// ago and plays them again, on a branch of its own.
fn hours_met(recorded: &Recorded, options: &[String]) -> Vec<Met> {
    let (limit, from, per_run) = (number(options, "hours", u64::MAX) as usize, number(options, "from", 0) as usize, number(options, "each", u64::MAX));
    let (every, back) = option(options, "loads").and_then(|word| word.split_once(',')).map_or((usize::MAX, 0), |(every, back)| (every.parse().expect("hours"), back.parse().expect("hours")));
    let mut met = Vec::new();
    for span in recorded.index.iter().skip(from) {
        let recorded_start = recorded.branches.iter().find(|branch| branch.id == span.branch).expect("a run's branch").clone();
        let (mut start, mut load, mut hour, mut since) = (recorded_start.clone(), None, span.first_hour, 0);
        while hour <= span.last_hour && ((hour - span.first_hour) as u64) < per_run && met.len() < limit {
            if since == every {
                hour -= back;
                let number = met.len() as u64;
                load = Some(1_000_000 + number as i64);
                start = BranchStart { id: 1000 + number, session: recorded_start.session, loaded_hour: Some(hour - 1), first_hour: hour, parent: Parentage::Unknown, reason: BranchReason::LoadSignal };
                since = 0;
            }
            met.push(Met { span: *span, hour, start: start.clone(), load });
            (hour, since) = (hour + 1, since + 1);
        }
    }
    met
}

/// The journals from which a recording was made, one folder for each of its sessions: ROOM/session-N/CAMPAIGN, and the game facts beside.
fn made(recording: &str, room: &str, options: &[String]) -> io::Result<()> {
    let recorded = Recorded::open_newest(Path::new(recording))?;
    let campaign = match option(options, "campaign") { Some(own) => own.to_owned(), None => String::from_utf8(recorded.campaign_id.clone()).map_err(io::Error::other)? };
    let per_capture = number(options, "capture", u64::MAX);
    let is_open = options.iter().any(|word| word == "open");
    let met = hours_met(&recorded, options);
    let (mut making, mut folders): (Option<Making>, u32) = (None, 0);
    let mut told = recorded.controls.iter().peekable();
    for block in met.chunks(24) {
        // What a reader keeps of earlier hours is never asked for again, and grows.
        let reader = Recorded::open_newest(Path::new(recording))?;
        for one in block {
            let frame = reader.frame(&one.span, one.hour, &TableId::ALL);
            let mut session = recorded.sessions.iter().find(|session| session.id == one.start.session).expect("a branch's session").clone();
            // The recordings from before the tables of today name another content than they hold.
            session.capture_mode = recorded.capture_mode;
            let is_other = making.as_ref().is_none_or(|own| own.session.id != session.id);
            if is_other || making.as_ref().is_some_and(|own| own.hours == per_capture) {
                let before = match making.take() {
                    Some(own) => {
                        own.journal.finish(None)?;
                        (!is_other).then_some((own.folder, own.capture + 1))
                    }
                    None => None,
                };
                let (folder, capture) = match before {
                    Some(place) => place,
                    None => {
                        folders += 1;
                        let own = Path::new(room).join(format!("session-{folders}"));
                        fs::create_dir_all(&own)?;
                        if let Some(pack) = recorded.facts() {
                            fs::write(own.join("facts.bin"), replay::campaign::encode_session_facts(&session.identity, pack)?)?;
                        }
                        if options.iter().any(|word| word == "whole") {
                            // What `dev finalize` asks for: whose session it is, and that its collector did not fail.
                            let mut start = Vec::new();
                            session.encode(&mut start)?;
                            fs::create_dir_all(own.join("bin"))?;
                            fs::write(own.join("bin/collector.json"), serde_json::json!({ "session_id": session.id, "session_start": start, "replay_dir": "REPLAYS", "done_event": "Local\\BattlePlan.Parity.Done", "detach_event": "Local\\BattlePlan.Parity.Detach" }).to_string())?;
                            fs::write(own.join(replay_data::witness::WITNESS_FILE_NAME), replay_data::witness::TerminalWitness::prepared(session.id, session.process_start_time))?;
                        }
                        (own.join(&campaign), 0)
                    }
                };
                making = Some(Making { journal: begin(&folder, campaign.as_bytes(), &session, capture)?, folder, writer: FrameWriter::new()?, session: session.clone(), capture, branch: None, next: 0, ordinal: 0, hours: 0 });
            }
            let own = making.as_mut().expect("a journal");
            write_hour(own, &recorded, one, frame?, &mut told, &campaign)?;
        }
    }
    if let Some(own) = making {
        if is_open {
            drop(own.journal);
        } else {
            own.journal.finish(Some(&Stop { branch: own.branch.expect("an hour"), last_hour: Some(own.next - 1), reason: "the end".to_owned() }))?;
        }
    }
    println!("{} hours in {folders} sessions of {campaign}", met.len());
    Ok(())
}

fn write_hour(own: &mut Making, recorded: &Recorded, one: &Met, frame: DecodedFrame, told: &mut std::iter::Peekable<std::slice::Iter<'_, ControlRecord>>, campaign: &str) -> io::Result<()> {
    let (branch, hour) = (one.start.id, one.hour);
    let mut controls = Vec::new();
    if own.branch != Some(branch) {
        controls.push(encode_record(&Record::BranchStart(one.start.clone()))?);
        for gap in recorded.gaps.iter().filter(|gap| gap.branch == branch) {
            controls.push(encode_record(&Record::Gap(gap.clone()))?);
        }
    }
    let is_here = |control: &ControlRecord| matches!(control, ControlRecord::ClockWitness { session, hour: at, .. } if *session == one.start.session && *at == hour);
    let mut witness = one.load.map(|load| Witness { qpc: own.hours + 5_000_000_000, load_signal: Some(load) });
    // What stands between two witnesses was told between these hours. Without a witness for this hour nothing is taken.
    if one.load.is_none() && recorded.controls.iter().any(is_here) {
        while let Some(control) = told.next_if(|control| !is_here(control)) {
            if control.session() == own.session.id && !matches!(control, ControlRecord::ClockWitness { .. } | ControlRecord::Detach { .. }) {
                controls.push(encode_record(&Record::Control(control.clone()))?);
            }
        }
        if let Some(ControlRecord::ClockWitness { qpc, load_signal, .. }) = told.next() {
            witness = Some(Witness { qpc: *qpc, load_signal: *load_signal });
        }
    }
    own.journal.controls(&controls)?;
    if own.branch != Some(branch) || own.next != hour {
        let why = match own.branch {
            None => envelope::epoch::START,
            Some(before) if before != branch => envelope::epoch::BRANCH,
            Some(_) => envelope::epoch::GAP,
        };
        let _ = own.journal.next_segment()?;
        own.journal.run(branch, why, hour)?;
        (own.writer, own.ordinal) = (FrameWriter::new()?, 0);
    }
    let mode = own.session.capture_mode;
    let tables: Vec<TableInput> = TableId::ALL.into_iter().map(|table| -> io::Result<TableInput> {
        if table.is_derived() {
            return Ok(TableView::Unavailable { reason: "table was not acquired".to_owned() }.into());
        }
        Ok(match &*frame.tables[table.index()] {
            TableView::Complete(TableRows::Campaign(rows)) => {
                let mut rows = rows.clone();
                rows.iter_mut().for_each(|row| row.id = campaign.as_bytes().to_vec());
                TableInput::SharedComplete(Arc::new(TableRows::Campaign(rows)))
            }
            TableView::Complete(TableRows::Clock(rows)) if one.load.is_some() => {
                let mut rows = rows.clone();
                rows.iter_mut().for_each(|row| row.play_session_started_at = one.load.expect("a load"));
                TableInput::SharedComplete(Arc::new(TableRows::Clock(rows)))
            }
            TableView::Complete(rows) if rows.iter().all(|row| row.not_recorded_fields() == 0) => {
                let mut rows = rows.try_clone()?;
                rows.round_to_display();
                TableInput::SharedComplete(Arc::new(rows))
            }
            TableView::Complete(_) => TableView::Unavailable { reason: "some columns are not recorded".to_owned() }.into(),
            TableView::Unavailable { reason } if reason == cadence::SKIPPED_REASON => TableView::Unavailable { reason: "not in this recording".to_owned() }.into(),
            TableView::NotRecorded { .. } if records(mode, table) && !table.retired() => TableView::Unavailable { reason: "not in this recording".to_owned() }.into(),
            view => view.clone().into(),
        })
    }).collect::<io::Result<_>>()?;
    let tables: Box<[TableInput; TABLE_COUNT]> = tables.into_boxed_slice().try_into().map_err(|_| io::Error::other("every table"))?;
    let mut input = FrameInput { branch, hour, tables: *tables, metrics: frame.metrics.stored() };
    input.scope_to(mode);
    let ready = own.writer.hour(&input)?;
    let sections: Vec<&[u8]> = ready.sections().map(|(_, bytes)| bytes).collect();
    own.journal.hour(witness, &ready.manifest, &sections)?;
    own.writer.commit(ready)?;
    own.ordinal += 1;
    if own.ordinal % envelope::UNIT_ORDINALS == 0 {
        let _ = own.journal.next_segment()?;
    }
    (own.branch, own.next) = (Some(branch), hour + 1);
    own.hours += 1;
    Ok(())
}

struct Held {
    promoted: AtomicBool,
}

impl replay_live::Pace for Held {
    fn promoted(&self) -> bool {
        self.promoted.load(Ordering::Acquire)
    }

    fn wait(&self, _: &AtomicBool) -> bool {
        true
    }
}

fn plain(value: &serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Array(items) if items.len() == 3 && items[0].is_u64() && items[1].is_u64() && items[2].is_string() => serde_json::json!(["revision", items[0]]),
        Value::Array(items) => Value::Array(items.iter().map(plain).collect()),
        Value::Object(fields) => Value::Object(fields.iter().map(|(name, held)| (name.clone(), if name == "target" { Value::String("-".to_owned()) } else { plain(held) })).collect()),
        other => other.clone(),
    }
}

fn number_or(value: Option<impl ToString>) -> String {
    value.map_or("-".to_owned(), |value| value.to_string())
}

/// What a recording says beside its cells, at its newest revision. How long it is and what its root hashes to is left out: ours has
/// one section more.
fn tell_recording(path: &Path) -> io::Result<()> {
    let newest = match file::newest(path) {
        Ok(newest) => newest,
        Err(error) => {
            println!("  {}", if replay::campaign::recorded::holds_nothing_yet(&error) { "holds nothing yet".to_owned() } else { format!("refused: {error}") });
            return Ok(());
        }
    };
    println!("  revision {} saved {} of {}", newest.revision.number, number_or(newest.saved.map(|saved| saved.number)), newest.campaign.map_or("-".to_owned(), |id| String::from_utf8_lossy(&id).into_owned()));
    let recorded = Recorded::open_newest(path)?;
    for span in &recorded.index {
        println!("  run {} branch {} why {} hours {} to {}", span.run.0, span.branch, span.epoch, span.first_hour, span.last_hour);
    }
    let reader = recording_format::RecordingFile::open(Arc::new(fs::File::open(path)?))?;
    let (held, _) = file::read_records(&reader)?;
    for session in &held.sessions {
        println!("  session {}", session.id);
    }
    for branch in &held.branches {
        println!("  branch {} of session {} loaded {} first {}", branch.id, branch.session, number_or(branch.loaded_hour), branch.first_hour);
    }
    for gap in &held.gaps {
        println!("  gap in branch {} from {} to {}: {}", gap.branch, gap.first_hour, gap.last_hour, gap.reason);
    }
    for note in &held.notes {
        println!("  note of session {} segment {} good {}: {}", number_or(note.session), note.segment, note.valid_bytes, note.reason);
    }
    for cursor in &held.cursors {
        println!("  cursor {} capture {} session {} segments {} {}", cursor.source, cursor.capture, cursor.session, cursor.segments, if cursor.finished { "finished" } else { "goes on" });
    }
    for stop in &held.stops {
        println!("  stop {} capture {} branch {} hour {}: {}", stop.spool, stop.capture, stop.branch, number_or(stop.last_hour), stop.reason);
    }
    let mut bytes = Vec::new();
    for control in &held.controls {
        bytes.extend_from_slice(&encode_record(&Record::Control(control.clone()))?);
    }
    println!("  {} controls {}", held.controls.len(), blake3::hash(&bytes).to_hex());
    println!("  facts {}", reader.facts().iter().map(|fact| fact.name.clone()).collect::<Vec<_>>().join(" "));
    Ok(())
}

fn walk(folder: &Path, name: &str, found: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    if !folder.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let own = format!("{name}/{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() { walk(&entry.path(), &own, found)? } else { found.push((own, entry.path())) }
    }
    Ok(())
}

/// Every file of a room, and what stands in it.
fn tell_room(room: &Path) -> io::Result<()> {
    let mut found = Vec::new();
    walk(room, "", &mut found)?;
    found.sort();
    for (name, path) in found {
        if name.ends_with(".battleplan") {
            println!("{name}");
            tell_recording(&path)?;
        } else if name.ends_with(".json") {
            println!("{name} {}", serde_json::from_slice(&fs::read(&path)?).map_or_else(|_| "unreadable".to_owned(), |value| plain(&value).to_string()));
        } else if name.ends_with(".h4j") || name.ends_with(".h4s") || name.ends_with("facts.bin") {
            println!("{name} {}", fs::metadata(&path)?.len());
        }
    }
    Ok(())
}

fn said<T>(what: &str, result: Result<T, String>, room: &Path, tell: impl FnOnce(T) -> String) {
    let shown = match result {
        Ok(value) => tell(value),
        Err(why) => format!("refused: {}", without_places(&why, room)),
    };
    println!("{what}: {shown}");
}

/// The words of a refusal without the folder in which this ran.
fn without_places(text: &str, room: &Path) -> String {
    text.replace('\\', "/").replace(&room.to_string_lossy().replace('\\', "/"), "ROOM")
}

fn unsaved_told(held: Option<sessions::Unsaved>) -> String {
    held.map_or("nothing".to_owned(), |held| format!("{} hours {} to {}{}", held.hours, number_or(held.first_hour), number_or(held.last_hour), if held.undecided { " undecided" } else { "" }))
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Does one thing after the other to a session, and ends without a word, as a program does that is killed.
fn run(room: &str, session: &str, steps: &[String]) -> io::Result<()> {
    let room = Path::new(room);
    let (session_dir, replays) = (room.join(session), room.join("recordings"));
    let settings = room.join("settings.json");
    fs::create_dir_all(&replays)?;
    let localisation = match option(steps, "texts") {
        Some(places) => Some(read_texts(places)?),
        None => None,
    };
    let mut naming = Naming { localisation: None, settings: &settings, report: None };
    let mut live = Live::new(recorder_derive::writers);
    let pace = Arc::new(Held { promoted: AtomicBool::new(false) });
    live.paced(pace.clone());
    live.cadence(168, 24 << 20);
    let mut admissions = Admissions::default();
    let packing = replay_settings::packing::Packing::new()?;
    packing.promote();
    let went = packing.run(|| -> io::Result<()> {
        for step in steps {
            let mut words = step.split(':');
            let (word, one, two) = (words.next().unwrap_or(""), words.next().unwrap_or(""), words.next().unwrap_or(""));
            let count = |word: &str| word.parse::<u64>().unwrap_or(0);
            let campaign = || -> String {
                option(steps, "campaign").map(str::to_owned).or_else(|| sessions::written_campaigns(&session_dir).ok()?.into_iter().next()).or_else(|| live.recordings().keys().next().cloned()).unwrap_or_default()
            };
            match word {
                _ if step.contains('=') => {}
                "begin" => said(step, sessions::begin_admissions(&session_dir, &replays, one == "1"), room, |()| "done".to_owned()),
                "rhythm" => {
                    let numbers: Vec<u64> = one.split(',').map(count).collect();
                    live.cadence(numbers[0] as i32, numbers[1]);
                    live.cycle_hours(numbers[2]);
                    live.defer_compactions(numbers[3] != 0);
                }
                "names-with-texts" => naming.localisation = localisation.as_ref(),
                "promote" => pace.promoted.store(true, Ordering::Release),
                "advance" => {
                    let (most, asked) = (count(one), Cell::new(0_u64));
                    let stop = || {
                        asked.set(asked.get() + 1);
                        most != 0 && asked.get() > most
                    };
                    let went = live.advance(&session_dir, &replays, &|_| two == "save", naming, &stop);
                    said(step, went, room, |grew| if grew { "grew".to_owned() } else { "nothing new".to_owned() });
                }
                "admit" | "refuse" => match live.undecided().first() {
                    None => println!("{step}: nobody asks"),
                    Some(load) => {
                        let shown = load.load;
                        let went = if word == "admit" { admissions.admit(&session_dir, &replays, &load.campaign, load.load) } else { admissions.refuse(&session_dir, &replays, &load.campaign, load.load, Refusal::parse(one).unwrap_or(Refusal::Off)) };
                        said(step, went, room, |()| format!("load {shown}"));
                    }
                },
                "told" => {
                    let named = live.recordings().into_iter().map(|(campaign, path)| format!("{campaign} in {}", name_of(&path))).collect::<Vec<_>>().join(", ");
                    println!("{step}: recordings [{named}] undecided {} more {} unsaved {} campaigns {:?}", live.undecided().len(), live.has_more_to_read(&campaign()), unsaved_told(live.unsaved(&campaign())), live.unsaved_campaigns());
                }
                "names" => {
                    let names = live.names(&replays, naming);
                    println!("{step}: {names:?}");
                }
                "gamesaved" => {
                    let own = campaign();
                    live.game_saved(&own, one.parse().unwrap_or(0));
                }
                "save" => {
                    let own = campaign();
                    said(step, live.save(&session_dir, &replays, &own, naming), room, |path| path.map_or("no recording".to_owned(), |path| name_of(&path)));
                }
                "forget" => {
                    let own = campaign();
                    live.forget_save(&own);
                }
                "discard" => {
                    let own = campaign();
                    let dropped = if one == "session" { Discarded::Session } else { Discarded::Unsaved };
                    said(step, live.discard(&session_dir, &replays, &own, dropped), room, |had| if had { "had a recording".to_owned() } else { "had none".to_owned() });
                }
                "finish" => {
                    pace.promoted.store(true, Ordering::Release);
                    let (most, asked) = (count(two), Cell::new(0_u64));
                    let progress = || {
                        asked.set(asked.get() + 1);
                        if most != 0 && asked.get() > most { Err(io::Error::other("ended")) } else { Ok(()) }
                    };
                    let to = match one { "unsaved" => Destination::Unsaved, "neither" => Destination::Neither, _ => Destination::Recording };
                    let own = std::mem::replace(&mut live, Live::new(recorder_derive::writers));
                    let ended = sessions::finalize_session_ahead(&session_dir, &replays, &progress, own, naming, &|_| to);
                    said(step, ended, room, |ended| {
                        let names = |paths: &[PathBuf]| paths.iter().map(|path| name_of(path)).collect::<Vec<_>>().join(", ");
                        let omitted = ended.omitted.iter().map(|omitted| omitted.to_json().to_string()).collect::<Vec<_>>().join(" ");
                        let errors = ended.errors.iter().chain(&ended.unrenamed).map(|why| without_places(why, room)).collect::<Vec<_>>().join("; ");
                        format!("saved [{}] {:?} waiting [{}] failed {:?} left out [{omitted}] errors [{errors}]", names(&ended.replays), ended.saved_campaigns, names(&ended.unsaved), ended.failed_campaigns)
                    });
                }
                "end" => said(step, sessions::write_session_end(&session_dir, &replays, if one == "waiting" { "waiting.json" } else { "completed.json" }, &serde_json::json!({ "ended": true })), room, |()| "written".to_owned()),
                "save-waiting" => said(step, sessions::save_waiting(&replays, &campaign(), naming), room, |path| path.map_or("no recording".to_owned(), |path| name_of(&path))),
                "discard-waiting" => said(step, sessions::discard_waiting(&replays, &campaign()), room, |()| "done".to_owned()),
                "waiting" => {
                    said(step, sessions::unsaved(&replays, &campaign()), room, unsaved_told);
                    println!("{step}: called {}", sessions::waiting_name(&replays, &campaign(), naming).unwrap_or_else(|| "nothing".to_owned()));
                }
                "note-discard" => said(step, sessions::note_discard(&session_dir, &replays, &campaign()), room, |()| "noted".to_owned()),
                "noted" => said(step, sessions::noted_discards(&session_dir), room, |names| format!("{names:?}")),
                "reconcile" => said(step, sessions::reconcile_session(&session_dir, &replays), room, |()| "done".to_owned()),
                "loads" => println!("{step}: first {} before {} asked {}", sessions::first_loaded_campaign(&session_dir).unwrap_or_else(|| "nothing".to_owned()), sessions::recorded_before_load(&session_dir, &campaign(), one.parse().unwrap_or(0)), sessions::first_asked_for(&session_dir)),
                "witness" => said(step, sessions::read_failure_witness(&session_dir), room, |witness| if witness.is_some() { "there".to_owned() } else { "none".to_owned() }),
                "room" => tell_room(room)?,
                _ => return Err(io::Error::other(format!("no step {step}"))),
            }
        }
        Ok(())
    });
    if let Err(error) = &went {
        println!("{error}");
    }
    // Nobody lets go of anything.
    std::process::exit(i32::from(went.is_err()))
}

/// GAME,USER,LANGUAGE,CACHE
fn read_texts(places: &str) -> io::Result<content_reader_localisation::localisation::Localisation> {
    let _ = places;
    Err(io::Error::other("texts are not read here"))
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["made", recording, room, ..] => made(recording, room, &args[3..]),
        ["run", room, session, ..] => run(room, session, &args[3..]),
        ["room", room] => tell_room(Path::new(room)),
        ["segments", folder] => {
            let held: BTreeMap<String, u64> = segments(Path::new(folder))?.into_iter().map(|(_, _, path)| (name_of(&path), fs::metadata(&path).map_or(0, |held| held.len()))).collect();
            println!("{held:?}");
            Ok(())
        }
        ["inspect", recording] => sessions::inspect(Path::new(recording)).map_err(io::Error::other),
        ["characters", recording, needle, hour, branch] => sessions::inspect_characters(Path::new(recording), needle, hour.parse().map_err(io::Error::other)?, branch.parse().map_err(io::Error::other)?).map_err(io::Error::other),
        _ => Err(io::Error::other("made RECORDING ROOM [hours=N] [each=N] [from=RUN] [capture=HOURS] [loads=EVERY,BACK] [campaign=ID] [open] [whole] | run ROOM SESSION STEP .. | room ROOM | segments FOLDER | inspect RECORDING | characters RECORDING NEEDLE HOUR BRANCH")),
    }
}
