use super::*;
use replay::campaign::recorded::is_not_saved;
use crate::{
    replay_io::{Destination, finalize_session_ahead},
    test_support::{
        ALLOCATION_CAMPAIGN, RELOAD, THIRD_LOAD, allocation_records, allocation_test_directory,
        load_segment_records, recorded_frames, write_campaign_journal, write_capture,
    },
};

const FIRST: [(u64, i32); 3] = [(9, 2), (9, 3), (9, 4)];
const BOTH: [(u64, i32); 5] = [(9, 2), (9, 3), (9, 4), (10, 5), (10, 6)];

fn campaign() -> &'static str {
    std::str::from_utf8(ALLOCATION_CAMPAIGN).unwrap()
}

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        Self(allocation_test_directory(name))
    }

    fn target(&self) -> PathBuf {
        self.0.join("recordings")
    }

    fn settings(&self) -> PathBuf {
        self.0.join("settings.json")
    }

    fn first_session(&self) -> PathBuf {
        let session = self.0.join("sessions").join("1");
        write_campaign_journal(&session, &allocation_records());
        session
    }

    fn later_session(&self, name: &str) -> PathBuf {
        let session = self.0.join("sessions").join(name);
        write_capture(
            &session.join(campaign()),
            0,
            &load_segment_records(10, 5..=6, RELOAD),
            true,
        );
        session
    }

    fn end(&self, session: &Path, destination: Destination) -> crate::replay_io::Finalized {
        self.end_with(session, Live::default(), destination)
    }

    fn end_with(&self, session: &Path, live: Live, destination: Destination) -> crate::replay_io::Finalized {
        let settings = self.settings();
        let naming = Naming {
            localisation: None,
            settings: &settings,
            report: None,
        };
        let ended = finalize_session_ahead(
            session,
            &self.target(),
            &|| Ok(()),
            live,
            naming,
            &|_| destination,
        )
        .unwrap();
        assert!(ended.errors.is_empty(), "{:?}", ended.errors);
        ended
    }

    fn saved_first(&self) -> (PathBuf, Vec<u8>) {
        let session = self.first_session();
        let ended = self.end(&session, Destination::Recording);
        let recording = ended.replays[0].clone();
        assert_eq!(recorded_frames(&recording), FIRST);
        let bytes = fs::read(&recording).unwrap();
        (recording, bytes)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn newest_frames(path: &Path) -> Vec<(u64, i32)> {
    let recorded = Recorded::open_newest(path).unwrap();
    recorded
        .index
        .iter()
        .flat_map(|span| (span.first_hour..=span.last_hour).map(move |hour| (span.branch, hour)))
        .collect()
}

#[test]
fn a_new_campaign_s_hours_wait_unseen_in_one_file_until_a_save_names_it() {
    let root = Root::new("session-unseen-until-saved");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = root.first_session();
    let mut live = Live::default();
    assert!(
        live.advance(&session, &target, &|_| false, naming, &|| false)
            .unwrap()
    );
    let waiting = publication::unsaved_path(&target, campaign());
    assert_eq!(locate(&target, campaign()).unwrap(), Some(waiting.clone()));
    assert_eq!(
        recording_files::recording_of(&target, ALLOCATION_CAMPAIGN).unwrap(),
        None
    );
    assert!(is_not_saved(
        &Recorded::open_path(&waiting)
            .err()
            .expect("no saved revision")
    ));
    assert_eq!(newest_frames(&waiting), FIRST);
    assert!(
        journal_campaigns(&session).unwrap().is_empty(),
        "the journal is retired once written"
    );
    let held = unsaved(&target, campaign()).unwrap().expect("hours wait");
    assert_eq!(
        (held.hours, held.first_hour, held.last_hour),
        (3, Some(2), Some(4))
    );
    assert_eq!(
        live.unsaved(campaign()).map(|unsaved| unsaved.hours),
        Some(3)
    );
    let length = fs::metadata(&waiting).unwrap().len();
    let offline = root.0.join("offline.battleplan");
    fs::rename(&waiting, &offline).unwrap();
    assert!(live.save(&session, &target, campaign(), naming).is_err());
    assert_eq!(live.unsaved(campaign()).unwrap().hours, 3);
    fs::rename(&offline, &waiting).unwrap();
    let saved = live
        .save(&session, &target, campaign(), naming)
        .unwrap()
        .expect("a recording");
    assert_eq!(saved.parent(), Some(target.as_path()));
    assert!(!waiting.exists());
    assert!(fs::metadata(&saved).unwrap().len() > length);
    assert_eq!(recorded_frames(&saved), FIRST);
    assert_eq!(unsaved(&target, campaign()).unwrap(), None);
    assert_eq!(live.unsaved(campaign()), None);
}

fn file_stem(path: &Path) -> String {
    path.file_stem().unwrap().to_str().unwrap().to_owned()
}

#[test]
fn recorder_oracle_saving_a_set_aside_campaign_drains_the_next_capture() {
    let root = Root::new("recorder-oracle-save-next-capture");
    let (target, settings) = (root.target(), root.settings());
    let session = root.0.join("sessions").join("1");
    let directory = session.join(campaign());
    write_capture(&directory, 0, &allocation_records(), false);
    let mut live = Live::default();
    live.advance(&session, &target, &|_| false, naming(&settings), &|| false).unwrap();
    assert!(live.recordings().contains_key(campaign()));
    assert_eq!(live.unsaved(campaign()).unwrap().hours, 3);
    write_capture(&directory, 1, &load_segment_records(10, 5..=6, RELOAD), true);

    let (tx, rx) = std::sync::mpsc::channel();
    let save = std::thread::spawn(move || {
        tx.send(live.save(&session, &target, campaign(), naming(&settings))).unwrap();
    });
    let saved = rx.recv_timeout(Duration::from_secs(30)).expect("saving must not wait on its own naming lock");
    save.join().unwrap();
    let path = saved.unwrap().expect("both captures were saved");
    assert_eq!(recording_files::recording_of(&root.target(), ALLOCATION_CAMPAIGN).unwrap(), Some(path.clone()));
    assert_eq!(recorded_frames(&path), BOTH);
    assert_eq!(unsaved(&root.target(), campaign()).unwrap(), None);
}

#[test]
fn a_live_recording_keeps_its_temporary_name_while_played_and_takes_its_final_name_when_the_game_saves() {
    let root = Root::new("session-named-at-game-save");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = root.first_session();
    let mut live = Live::default();
    let recording = || recording_files::recording_of(&target, ALLOCATION_CAMPAIGN).unwrap();
    live.advance(&session, &target, &|_| false, naming, &|| false).unwrap();
    let placed = live.save(&session, &target, campaign(), naming).unwrap().expect("a recording");
    assert_eq!(file_stem(&placed), "Campaign (Recording)");
    live.advance(&session, &target, &|_| false, naming, &|| false).unwrap();
    live.save(&session, &target, campaign(), naming).unwrap();
    assert_eq!(recording(), Some(placed.clone()), "saving the recording while playing keeps its name");
    live.game_saved(campaign(), 4);
    live.advance(&session, &target, &|_| false, naming, &|| false).unwrap();
    let named = recording().expect("still one recording");
    assert_eq!(file_stem(&named), "Campaign");
    assert!(!placed.exists());
    assert_eq!(recorded_frames(&named), FIRST);
    live.advance(&session, &target, &|_| false, naming, &|| false).unwrap();
    assert_eq!(recording(), Some(named), "one game save renames once");
}

#[test]
fn a_session_that_ends_before_any_game_save_leaves_no_temporary_name_behind() {
    use replay_capture_spool::spool::Record;
    use replay_data::rows::{PlayerRow, TableRows};
    use replay_frame::frame::TableUpdate;

    let root = Root::new("session-ends-before-game-save");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = root.0.join("sessions").join("1");
    let mut records = allocation_records();
    for record in &mut records {
        if let Record::Frame(frame) = record && frame.hour == 3 {
            frame.tables[TableId::Players.index()] = TableUpdate::Snapshot(TableRows::Players(vec![
                PlayerRow { id: 1, ..Default::default() },
                PlayerRow { id: 2, ordinal: 1.into(), ..Default::default() },
            ]));
        }
    }
    write_campaign_journal(&session, &records);
    let mut live = Live::default();
    live.advance(&session, &target, &|_| false, naming, &|| false).unwrap();
    let placed = live.save(&session, &target, campaign(), naming).unwrap().expect("a recording");
    assert_eq!(file_stem(&placed), "Campaign (Recording)");
    let recorded = Recorded::open_path(&placed).unwrap();
    let observed = &mut live.campaigns.get_mut(campaign()).unwrap().observed;
    assert_eq!(observed.complete_roster(&recorded), Some(true));
    observed.roster_lost = true;
    assert_eq!(observed.complete_roster(&recorded), None);
    observed.roster_lost = false;
    drop(recorded);
    let ended = root.end_with(&session, live, Destination::Recording);
    assert_eq!(ended.replays.iter().map(|path| file_stem(path)).collect::<Vec<_>>(), ["Campaign (Multiplayer)"]);
}

#[test]
fn recorder_oracle_a_partly_seen_roster_does_not_count_a_player_from_an_earlier_hour() {
    let players = TableId::Players.index();
    let mut store = Store::new(vec![vec![]; players + 1], vec![false; players + 1]);
    store.begin_run(2);
    store.begin_hour(2, &[]).unwrap();
    store.status(players, Status::Complete, true, Some(2), true).unwrap();
    store.table(players).unwrap().insert(1).unwrap();
    store.end_hour(&mut replay_columnar::unit::Discard).unwrap();
    store.begin_hour(3, &[]).unwrap();
    store.status(players, Status::Truncated { missing: 1 }, true, Some(3), true).unwrap();
    let mut changes = store.table(players).unwrap();
    changes.read_rows(&[]).unwrap();
    changes.insert(2).unwrap();
    changes.read_done();
    assert_eq!(store.view(players).live().count(), 2);
    assert_eq!(roster(&store), None);
}

#[test]
fn discarding_a_session_that_continued_a_saved_recording_cuts_it_back_to_what_it_held() {
    let root = Root::new("session-discard-continued");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let (recording, saved) = root.saved_first();
    let session = root.later_session("2");
    let mut live = Live::default();
    live.advance(&session, &target, &|_| false, naming, &|| false)
        .unwrap();
    assert_eq!(
        locate(&target, campaign()).unwrap(),
        Some(recording.clone())
    );
    assert!(fs::metadata(&recording).unwrap().len() > saved.len() as u64);
    assert_eq!(recorded_frames(&recording), FIRST);
    assert_eq!(newest_frames(&recording), BOTH);
    let held = unsaved(&target, campaign()).unwrap().expect("hours wait");
    assert_eq!(
        (held.hours, held.first_hour, held.last_hour),
        (2, Some(5), Some(6))
    );
    live.discard(&session, &target, campaign(), Discarded::Session)
        .unwrap();
    assert_eq!(
        fs::read(&recording).unwrap(),
        saved,
        "the recording is as it was before the session"
    );
    assert!(journal_campaigns(&session).unwrap().is_empty());
    assert!(!session.join(campaign()).join(WRITING_FILE).exists());
    assert_eq!(unsaved(&target, campaign()).unwrap(), None);
}

const CADENCE_HOURS: i32 = 2;
const CYCLE_HOURS: u64 = 6;
const LONG: std::ops::RangeInclusive<i32> = 5..=32;
const SHORT_FOLLOWUP: std::ops::RangeInclusive<i32> = 7..=18;

fn fast_live() -> Live {
    let mut live = Live::default();
    live.cadence(CADENCE_HOURS, 1 << 20);
    live.cycle_hours(CYCLE_HOURS);
    live
}

fn write_segmented_capture(
    directory: &Path,
    capture: u32,
    records: &[replay_capture_spool::spool::Record],
    split_at_hour: u32,
    finish: bool,
) {
    use replay_capture_spool::spool::{Record, encode_record};
    use replay_columnar::envelope;
    use replay_data::{format::FormatVersion, identity::IdentityCodec};
    use replay_frame::frame::{FrameDecoder, FrameInput, TableInput, TableView};
    use replay_journal::{
        columnar_journal::{JournalWriter, Witness},
        native_frame::FrameWriter,
    };
    use replay_recording::{capture::Capture, control::ControlRecord, schema::schema};
    let campaign_id = directory
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap()
        .as_bytes();
    let first = records
        .iter()
        .find_map(|record| match record {
            Record::SessionStart(session) => Some(session),
            _ => None,
        })
        .unwrap();
    let mut content = Vec::new();
    first.identity.encode(&mut content).unwrap();
    let identity = envelope::Identity {
        schema: envelope::schema_digest(&schema().unwrap()),
        campaign: campaign_id.to_vec(),
        content,
        capture_mode: first.capture_mode.byte(),
    };
    let mut session = Vec::new();
    first.encode(&mut session).unwrap();
    let begun = Capture {
        campaign_id: campaign_id.to_vec(),
        content: identity.content.clone(),
        capture_mode: identity.capture_mode,
        sessions: vec![session],
        run_sessions: Vec::new(),
        stop: None,
        format: FormatVersion::CURRENT.version(),
        journaled: 0,
        controls: Vec::new(),
    };
    fs::create_dir_all(directory).unwrap();
    let mut journal =
        JournalWriter::create(directory, capture, &identity.chain_bytes().unwrap(), &begun)
            .unwrap();
    let mut witnesses: BTreeMap<i32, std::collections::VecDeque<Witness>> = BTreeMap::new();
    for record in records {
        if let Record::Control(ControlRecord::ClockWitness {
            qpc,
            hour,
            load_signal,
            ..
        }) = record
        {
            witnesses.entry(*hour).or_default().push_back(Witness {
                qpc: *qpc,
                load_signal: *load_signal,
            });
        }
    }
    let mut decoder = FrameDecoder::new();
    let mut run: Option<(FrameWriter, u64, i32, u32)> = None;
    let mut controls = Vec::new();
    for record in records {
        let frame = match record {
            Record::SessionStart(_) => {
                decoder = FrameDecoder::new();
                continue;
            }
            Record::Control(ControlRecord::ClockWitness { .. }) => continue,
            Record::Frame(frame) => frame,
            _ => {
                if matches!(record, Record::BranchStart(_)) {
                    decoder = FrameDecoder::new();
                }
                controls.push(encode_record(record).unwrap());
                continue;
            }
        };
        journal.controls(&controls).unwrap();
        controls.clear();
        let decoded = decoder.advance(frame).unwrap().clone();
        let continues = run
            .as_ref()
            .is_some_and(|(_, branch, next, _)| *branch == decoded.branch && *next == decoded.hour);
        if !continues {
            let epoch = match &run {
                None => envelope::epoch::START,
                Some((_, branch, ..)) if *branch != decoded.branch => envelope::epoch::BRANCH,
                Some(_) => envelope::epoch::GAP,
            };
            let _ = journal.next_segment().unwrap();
            journal.run(decoded.branch, epoch, decoded.hour).unwrap();
            run = Some((FrameWriter::new().unwrap(), decoded.branch, decoded.hour, 0));
        }
        let (writer, _, next, ordinal) = run.as_mut().unwrap();
        let input = FrameInput {
            branch: decoded.branch,
            hour: decoded.hour,
            tables: std::array::from_fn(|index| match &*decoded.tables[index] {
                TableView::Complete(rows) => TableInput::SharedComplete(Arc::new(rows.clone())),
                view => TableInput::Sampled(view.clone()),
            }),
            metrics: decoded.metrics.stored(),
        };
        let hour = writer.hour(&input).unwrap();
        let sections: Vec<&[u8]> = hour.sections().map(|(_, bytes)| bytes).collect();
        let witness = witnesses
            .get_mut(&decoded.hour)
            .and_then(std::collections::VecDeque::pop_front);
        journal.hour(witness, &hour.manifest, &sections).unwrap();
        writer.commit(hour).unwrap();
        *next = decoded.hour + 1;
        *ordinal += 1;
        if *ordinal == split_at_hour {
            let _ = journal.next_segment().unwrap();
        }
    }
    journal.controls(&controls).unwrap();
    if finish {
        journal.finish(None).unwrap();
    }
}

fn recording_while_held(
    root: &Root,
    finished: bool,
    paused: Option<(&Path, u64)>,
) -> (PathBuf, Live) {
    let settings = root.settings();
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = root.0.join("sessions").join("2");
    write_segmented_capture(
        &session.join(campaign()),
        0,
        &load_segment_records(10, LONG, RELOAD),
        14,
        finished,
    );
    let campaign_dir = session.join(campaign());
    let in_newest = std::cell::Cell::new(false);
    let stop = || {
        let Some((recording, hours)) = paused else {
            return false;
        };
        let held = in_newest.get();
        in_newest.set(
            replay_journal::columnar_journal::segments(&campaign_dir).is_ok_and(|held| held.len() == 1),
        );
        held && Recorded::open_path(recording).is_ok_and(|saved| saved.hours() > hours)
    };
    let mut live = fast_live();
    live.advance(&session, &root.target(), &|_| true, naming, &stop)
        .unwrap();
    assert_eq!(
        journal_campaigns(&session).unwrap(),
        [campaign()],
        "the writer holds the journal"
    );
    (session, live)
}

fn assert_discarded(root: &Root, session: &Path, recording: &Path, before: &[u8]) {
    assert_eq!(
        fs::read(recording).unwrap(),
        before,
        "the recording is as it was before the session, to the byte"
    );
    assert!(journal_campaigns(session).unwrap().is_empty());
    assert!(!session.join(campaign()).join(WRITING_FILE).exists());
    assert!(!session.join(campaign()).join(STATE_FILE).exists());
    assert_eq!(unsaved(&root.target(), campaign()).unwrap(), None);
}

#[test]
fn stop_s_discard_after_the_collector_detached_leaves_the_recording_as_it_was() {
    let root = Root::new("session-discard-detached");
    let (recording, seed) = root.saved_first();
    let hours = Recorded::open_path(&recording).unwrap().hours();
    let (session, mut live) = recording_while_held(&root, true, Some((&recording, hours)));
    assert!(
        recorded_frames(&recording).contains(&(10, 5)),
        "Auto save saved the session's first block"
    );
    live.discard(&session, &root.target(), campaign(), Discarded::Session)
        .unwrap();
    assert_discarded(&root, &session, &recording, &seed);
}

#[test]
fn stop_s_discard_after_the_game_exited_leaves_the_recording_as_it_was() {
    let root = Root::new("session-discard-exited");
    let (recording, seed) = root.saved_first();
    let (session, mut live) = recording_while_held(&root, false, None);
    assert!(recorded_frames(&recording).contains(&(10, 5)));
    live.discard(&session, &root.target(), campaign(), Discarded::Session)
        .unwrap();
    assert_discarded(&root, &session, &recording, &seed);
}

#[test]
fn stop_s_discard_of_a_session_that_began_the_recording_leaves_no_file() {
    let root = Root::new("session-discard-began");
    let target = root.target();
    let (session, mut live) = recording_while_held(&root, false, None);
    let recording = locate(&target, campaign())
        .unwrap()
        .expect("the session's recording");
    assert!(
        !is_unsaved_recording(&recording),
        "Auto save saved and named it"
    );
    live.discard(&session, &target, campaign(), Discarded::Session)
        .unwrap();
    assert!(!recording.exists());
    assert!(!publication::unsaved_path(&target, campaign()).exists());
    assert_eq!(locate(&target, campaign()).unwrap(), None);
    assert!(journal_campaigns(&session).unwrap().is_empty());
    assert!(!session.join(campaign()).join(WRITING_FILE).exists());
}

#[test]
fn a_discard_whose_collector_never_detached_is_recorded_at_once_and_finished_when_taken_up() {
    let root = Root::new("session-discard-never-detached");
    let target = root.target();
    let (recording, seed) = root.saved_first();
    let (session, live) = recording_while_held(&root, false, None);
    assert!(recorded_frames(&recording).contains(&(10, 5)));
    drop(live);
    let campaign_dir = session.join(campaign());
    let (_, _, newest) = replay_journal::columnar_journal::segments(&campaign_dir)
        .unwrap()
        .pop()
        .unwrap();
    let collector = fs::File::open(&newest).unwrap();
    note_discard(&session, &target, campaign()).unwrap();
    reconcile_session(&session, &target).unwrap();
    assert_eq!(fs::read(&recording).unwrap(), seed, "cut back at once");
    assert_eq!(journal_campaigns(&session).unwrap(), [campaign()]);
    assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
    reconcile_session(&session, &target).unwrap();
    assert!(newest.exists());
    drop(collector);
    reconcile_session(&session, &target).unwrap();
    assert_discarded(&root, &session, &recording, &seed);
    assert!(noted_discards(&session).unwrap().is_empty());
}

fn recording_after_explicit_save(root: &Root, continued: bool) -> (PathBuf, Live, PathBuf, Vec<u8>) {
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = if continued {
        root.saved_first();
        root.later_session("2")
    } else {
        root.first_session()
    };
    let mut live = Live::default();
    live.advance(&session, &target, &|_| false, naming, &|| false)
        .unwrap();
    let saved = live
        .save(&session, &target, campaign(), naming)
        .unwrap()
        .expect("a recording");
    let kept = fs::read(&saved).unwrap();
    write_capture(
        &session.join(campaign()),
        1,
        &load_segment_records(11, 7..=8, THIRD_LOAD),
        true,
    );
    live.advance(&session, &target, &|_| false, naming, &|| false)
        .unwrap();
    assert_ne!(fs::read(&saved).unwrap(), kept);
    (session, live, saved, kept)
}

#[test]
fn stop_s_discard_keeps_what_the_user_s_save_made_of_the_recording_in_the_session() {
    let root = Root::new("session-discard-after-save");
    let (session, mut live, saved, kept) = recording_after_explicit_save(&root, true);
    live.discard(&session, &root.target(), campaign(), Discarded::Session)
        .unwrap();
    assert_eq!(fs::read(&saved).unwrap(), kept);
    assert_eq!(recorded_frames(&saved), BOTH);
}

#[test]
fn recorder_oracle_a_discard_without_a_checkpoint_only_removes_its_own_recording() {
    let root = Root::new("session-discard-replaced");
    let target = root.target();
    let (first, saved) = root.saved_first();
    let earlier = root.0.join("earlier.battleplan");
    fs::rename(&first, &earlier).unwrap();
    let (session, live) = recording_while_held(&root, false, None);
    drop(live);
    let path = locate(&target, campaign()).unwrap().unwrap();
    let own = root.0.join("own.battleplan");
    note_discard(&session, &target, campaign()).unwrap();
    fs::rename(&path, &own).unwrap();
    fs::rename(&earlier, &path).unwrap();
    let result = reconcile_session(&session, &target);
    assert!(fs::read(&path).is_ok_and(|bytes| bytes == saved), "a different session's file must survive");
    assert!(result.is_err());
    assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
    assert_eq!(journal_campaigns(&session).unwrap(), [campaign()]);
    fs::rename(&path, &earlier).unwrap();
    fs::rename(&own, &path).unwrap();
    let writer = fs::OpenOptions::new().write(true).open(&path).unwrap();
    #[cfg(target_os = "linux")]
    writer.try_lock().unwrap();
    assert!(reconcile_session(&session, &target).is_err());
    assert!(path.exists());
    assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
    drop(writer);
    reconcile_session(&session, &target).unwrap();
    assert!(!path.exists());
    assert!(noted_discards(&session).unwrap().is_empty());
    assert!(journal_campaigns(&session).unwrap().is_empty());
}

#[test]
fn recorder_oracle_a_discard_only_cuts_its_own_continuation_of_the_checkpoint() {
    for destination in [Destination::Recording, Destination::Unsaved] {
        let root = Root::new("session-discard-replaced-continuation");
        let target = root.target();
        let (path, saved) = root.saved_first();
        let (session, live) = recording_while_held(&root, false, None);
        drop(live);
        note_discard(&session, &target, campaign()).unwrap();
        let own = root.0.join("own.battleplan");
        fs::rename(&path, &own).unwrap();
        fs::write(&path, &saved).unwrap();
        root.end(&root.later_session("3"), destination);
        let replacement = fs::read(&path).unwrap();
        assert!(replacement.starts_with(&saved) && replacement.len() > saved.len());
        assert_eq!(newest_frames(&path), BOTH);
        let result = reconcile_session(&session, &target);
        assert!(fs::read(&path).unwrap() == replacement, "another continuation of the very same checkpoint must survive");
        assert!(result.is_err());
        assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
        assert_eq!(journal_campaigns(&session).unwrap(), [campaign()]);
        fs::rename(&path, root.0.join("replacement.battleplan")).unwrap();
        fs::rename(&own, &path).unwrap();
        reconcile_session(&session, &target).unwrap();
        assert_discarded(&root, &session, &path, &saved);
    }
}

#[test]
fn recorder_oracle_a_damaged_continuation_cannot_acknowledge_a_save_or_discard() {
    let root = Root::new("session-damaged-continuation");
    let target = root.target();
    let (path, saved) = root.saved_first();
    let previous = Recorded::open_newest(&path).unwrap().cursors.last().unwrap().clone();
    let session = root.later_session("2");
    note_discard(&session, &target, campaign()).unwrap();
    live::revise(&path, None, None, false).unwrap();
    let mut damaged = fs::read(&path).unwrap();
    let last_digest_byte = damaged.len() - b"H4COLEND".len() - 1;
    damaged[last_digest_byte] ^= 1;
    fs::write(&path, &damaged).unwrap();
    let newest = live::newest(&path).unwrap();
    assert_eq!(newest.damaged_roots, 1);
    assert_eq!(newest.saved, Some(newest.revision));
    let saved_waiting = save_waiting(&target, campaign(), naming(&root.settings()));
    let recovered = save_recovered(&root.0.join("sessions/1"), previous.session, &target, campaign());
    let pending = unsaved(&target, campaign());
    let discarded = discard_waiting(&target, campaign());
    let reconciled = reconcile_session(&session, &target);
    assert!(saved_waiting.is_err() && recovered.is_err(), "Save: {saved_waiting:?}, recovery: {recovered:?}");
    assert!(pending.is_err() && discarded.is_err() && reconciled.is_err(), "unsaved: {pending:?}, Discard: {discarded:?}, recovery: {reconciled:?}");
    assert!(fs::read(&path).unwrap() == damaged);
    assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
    assert_eq!(journal_campaigns(&session).unwrap(), [campaign()]);
    fs::write(&path, &saved).unwrap();
    reconcile_session(&session, &target).unwrap();
    assert_discarded(&root, &session, &path, &saved);
}

#[test]
fn recorder_oracle_discard_requires_the_exact_saved_checkpoint() {
    for continued in [true, false] {
        let root = Root::new("session-discard-mismatched-save");
        let (session, mut live, path, saved) = recording_after_explicit_save(&root, continued);
        let campaign_dir = session.join(campaign());
        let original = fs::read(&path).unwrap();
        let mut writing = read_writing(&campaign_dir).unwrap().unwrap();
        let checkpoint = writing.saved.unwrap();
        writing.saved.as_mut().unwrap().root[0] ^= 1;
        write_writing(&campaign_dir, writing).unwrap();
        let result = live.discard(&session, &root.target(), campaign(), Discarded::Session);
        assert!(fs::read(&path).is_ok_and(|bytes| bytes == original), "a missing checkpoint must leave every byte intact");
        assert!(result.is_err());
        assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
        assert!(reconcile_session(&session, &root.target()).is_err());
        assert!(fs::read(&path).unwrap() == original);
        let mut noted = read_writing(&campaign_dir).unwrap().unwrap();
        noted.saved = Some(checkpoint);
        write_writing(&campaign_dir, noted).unwrap();
        reconcile_session(&session, &root.target()).unwrap();
        assert_discarded(&root, &session, &path, &saved);
    }
}

#[cfg(windows)]
#[test]
fn recorder_oracle_discard_retries_a_failed_read_of_the_saved_checkpoint() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::LockFile;

    let root = Root::new("session-discard-unreadable-save");
    let (session, mut live, path, saved) = recording_after_explicit_save(&root, true);
    let original = fs::read(&path).unwrap();
    let checkpoint = read_writing(&session.join(campaign())).unwrap().unwrap().saved.unwrap();
    let locked = fs::File::open(&path).unwrap();
    let footer_byte = u32::try_from(checkpoint.length - 1).unwrap();
    // SAFETY: the handle stays open until after the byte-range lock is exercised.
    assert_ne!(unsafe { LockFile(locked.as_raw_handle(), footer_byte, 0, 1, 0) }, 0);
    live::newest(&path).expect("only the saved checkpoint should be unreadable");
    let read = live::holds_revision(&path, checkpoint);
    let result = live.discard(&session, &root.target(), campaign(), Discarded::Session);
    drop(locked);
    assert!(fs::read(&path).unwrap() == original, "a failed checkpoint read must leave every byte intact");
    assert!(read.is_err(), "propagate the read error");
    assert!(result.is_err());
    assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
    reconcile_session(&session, &root.target()).unwrap();
    assert_discarded(&root, &session, &path, &saved);
}

#[test]
fn a_discard_a_crash_interrupted_is_finished_before_the_recording_is_written_again() {
    let root = Root::new("session-discard-interrupted");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let (recording, saved) = root.saved_first();
    let session = root.later_session("2");
    let mut live = Live::default();
    live.advance(&session, &target, &|_| false, naming, &|| false)
        .unwrap();
    drop(live);
    let campaign_dir = session.join(campaign());
    let noted = read_writing(&campaign_dir)
        .unwrap()
        .expect("the session notes what it writes into");
    assert_eq!(
        noted.before.map(|before| before.length),
        Some(saved.len() as u64)
    );
    write_writing(
        &campaign_dir,
        Writing {
            discarding: true,
            ..noted
        },
    )
    .unwrap();
    assert_eq!(newest_frames(&recording), BOTH);
    let unavailable = recording.with_extension("unavailable");
    fs::rename(&recording, &unavailable).unwrap();
    assert!(reconcile_session(&session, &target).is_err());
    assert_eq!(noted_discards(&session).unwrap(), [campaign()]);
    fs::rename(&unavailable, &recording).unwrap();
    reconcile_session(&session, &target).unwrap();
    assert_eq!(fs::read(&recording).unwrap(), saved);
    assert!(!campaign_dir.join(WRITING_FILE).exists());
    let next = root.later_session("3");
    let ended = root.end(&next, Destination::Recording);
    assert_eq!(recorded_frames(&ended.replays[0]), BOTH);
}

#[test]
fn hours_a_session_s_end_leaves_waiting_are_discarded_or_saved_later_in_the_same_file() {
    let root = Root::new("session-waiting-later");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let (recording, saved) = root.saved_first();
    let ended = root.end(&root.later_session("2"), Destination::Unsaved);
    assert_eq!(
        (ended.replays.as_slice(), ended.unsaved.as_slice()),
        (&[][..], &[recording.clone()][..])
    );
    assert_eq!(recorded_frames(&recording), FIRST);
    assert_eq!(
        unsaved(&target, campaign())
            .unwrap()
            .map(|unsaved| unsaved.hours),
        Some(2)
    );
    discard_waiting(&target, campaign()).unwrap();
    assert_eq!(fs::read(&recording).unwrap(), saved);
    root.end(&root.later_session("3"), Destination::Unsaved);
    assert_eq!(
        save_waiting(&target, campaign(), naming).unwrap(),
        Some(recording.clone())
    );
    assert_eq!(recorded_frames(&recording), BOTH);
    assert_eq!(unsaved(&target, campaign()).unwrap(), None);
}

const SECOND: &str = "8bb2e3e7-f322-45b0-9514-010098493828";

fn write_second_campaign(session: &Path) {
    write_second_capture(session, 5..=6, false);
}

fn write_second_capture(session: &Path, hours: std::ops::RangeInclusive<i32>, finished: bool) {
    let mut records = load_segment_records(12, hours, RELOAD);
    for record in &mut records {
        if let replay_capture_spool::spool::Record::Frame(frame) = record {
            frame.tables[TableId::Campaign.index()] = replay_frame::frame::TableUpdate::Snapshot(
                replay_data::rows::TableRows::Campaign(vec![replay_data::rows::CampaignRow {
                    id: SECOND.as_bytes().to_vec(),
                    start: Default::default(),
                }]),
            );
        }
    }
    write_capture(&session.join(SECOND), 0, &records, finished);
}

#[test]
fn two_campaigns_of_one_process_are_both_published_while_the_second_has_no_revision_yet() {
    let root = Root::new("session-two-campaigns");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = root.first_session();
    write_second_campaign(&session);
    let mut live = Live::default();
    live.advance(&session, &target, &|_| true, naming, &|| false)
        .unwrap();
    let second = publication::unsaved_path(&target, SECOND);
    assert!(no_revision(&second), "the second campaign's hours wait for its first block");
    let ended = finalize_session_ahead(
        &session,
        &target,
        &|| Ok(()),
        live,
        naming,
        &|_| Destination::Recording,
    )
    .unwrap();
    assert!(ended.errors.is_empty(), "{:?}", ended.errors);
    assert!(ended.failed_campaigns.is_empty());
    assert!(ended.unsaved.is_empty());
    assert_eq!(
        ended.saved_campaigns,
        BTreeSet::from([campaign().to_owned(), SECOND.to_owned()])
    );
    let [first, later] = ended.replays.as_slice() else {
        panic!("two recordings: {:?}", ended.replays);
    };
    assert_eq!(recorded_frames(first), FIRST);
    assert_eq!(recorded_frames(later), [(12, 5), (12, 6)]);
    for (path, id) in [(first, campaign()), (later, SECOND)] {
        assert_eq!(path.parent(), Some(target.as_path()));
        assert_eq!(unsaved(&target, id).unwrap(), None, "nothing of {id} waits");
        assert!(!session.join(id).join(WRITING_FILE).exists());
    }
    assert!(!second.exists());
}

#[test]
fn a_campaign_short_of_its_first_block_is_published_at_the_session_s_end() {
    let root = Root::new("session-short-campaign");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = root.0.join("sessions").join("1");
    write_second_campaign(&session);
    let mut live = Live::default();
    live.advance(&session, &target, &|_| true, naming, &|| false)
        .unwrap();
    assert!(no_revision(&publication::unsaved_path(&target, SECOND)));
    let ended = finalize_session_ahead(
        &session,
        &target,
        &|| Ok(()),
        live,
        naming,
        &|_| Destination::Recording,
    )
    .unwrap();
    assert!(ended.errors.is_empty(), "{:?}", ended.errors);
    let [published] = ended.replays.as_slice() else {
        panic!("one recording: {:?}", ended.replays);
    };
    assert_eq!(published.parent(), Some(target.as_path()));
    assert_eq!(recorded_frames(published), [(12, 5), (12, 6)]);
    assert_eq!(unsaved(&target, SECOND).unwrap(), None);
}

#[test]
fn a_campaign_whose_recorder_died_before_its_first_block_is_written_again_from_its_journal() {
    let root = Root::new("session-short-campaign-killed");
    let (target, settings) = (root.target(), root.settings());
    let naming = Naming {
        localisation: None,
        settings: &settings,
        report: None,
    };
    let session = root.0.join("sessions").join("1");
    write_second_campaign(&session);
    let mut live = Live::default();
    live.advance(&session, &target, &|_| true, naming, &|| false)
        .unwrap();
    drop(live);
    let left = publication::unsaved_path(&target, SECOND);
    assert!(no_revision(&left));
    assert_eq!(locate(&target, SECOND).unwrap(), Some(left.clone()));
    let ended = root.end(&session, Destination::Recording);
    let [published] = ended.replays.as_slice() else {
        panic!("one recording: {:?}", ended.replays);
    };
    assert_eq!(recorded_frames(published), [(12, 5), (12, 6)]);
    assert!(!left.exists());
}

#[test]
fn a_capture_its_collector_never_finished_prints_one_stop_line() {
    let root = Root::new("inspect-stop");
    let session = root.0.join("sessions").join("1");
    write_capture(&session.join(campaign()), 0, &allocation_records(), false);
    let ended = root.end(&session, Destination::Recording);
    let replay = Recorded::open_newest(&ended.replays[0]).unwrap();
    assert_eq!(
        crate::replay_io::stop_lines(&replay),
        ["stop spool=1 capture=0 branch=9 last_hour=Some(4): the collector ended before finishing this file"]
    );
    let finished = Root::new("inspect-no-stop");
    let ended = finished.end(&finished.first_session(), Destination::Recording);
    let replay = Recorded::open_newest(&ended.replays[0]).unwrap();
    assert!(crate::replay_io::stop_lines(&replay).is_empty());
}

fn compacted_through_its_hours(recording: &Path) -> bool {
    live::compacted_through_every_hour(recording).unwrap()
}

fn left_waiting_by_the_save_prompt(root: &Root) -> (PathBuf, PathBuf, Live) {
    let settings = root.settings();
    let (recording, _) = root.saved_first();
    assert!(compacted_through_its_hours(&recording), "the first session ended compacted through its hours");
    let hours = Recorded::open_path(&recording).unwrap().hours();
    let (session, mut live) = recording_while_held(root, true, Some((&recording, hours)));
    live.advance(&session, &root.target(), &|_| false, naming(&settings), &|| false)
        .unwrap();
    let newest = live::newest(&recording).unwrap();
    assert!(
        newest.saved.is_some_and(|saved| saved != newest.revision && saved.length < newest.revision.length),
        "the hours written under the save prompt are not saved"
    );
    assert!(live::holds_revision(&recording, newest.saved.unwrap()).unwrap(), "compaction never rewrites the saved revision a discard goes back to");
    assert!(session.join(campaign()).join(WRITING_FILE).exists(), "the session still names the revision it began at");
    (recording, session, live)
}

fn all_hours() -> Vec<(u64, i32)> {
    FIRST.into_iter().chain(LONG.map(|hour| (10, hour))).collect()
}

#[test]
fn a_session_the_save_prompt_left_waiting_is_saved_and_ends_compacted_through_its_hours() {
    let root = Root::new("session-prompt-saved-compacted");
    let (target, settings) = (root.target(), root.settings());
    let (recording, session, mut live) = left_waiting_by_the_save_prompt(&root);
    let saved = live.save(&session, &target, campaign(), naming(&settings)).unwrap();
    assert_eq!(saved, Some(recording.clone()));
    root.end_with(&session, live, Destination::Recording);
    assert!(!session.join(campaign()).join(WRITING_FILE).exists());
    assert_eq!(newest_frames(&recording), all_hours());
    let newest = live::newest(&recording).unwrap();
    assert_eq!(newest.saved, Some(newest.revision), "the recording is saved");
    assert!(compacted_through_its_hours(&recording), "every hour of the ended session was compacted");
}

#[test]
fn a_session_whose_unsaved_hours_are_discarded_keeps_its_saved_hours_compacted() {
    let root = Root::new("session-prompt-discarded-compacted");
    let (target, settings) = (root.target(), root.settings());
    let (recording, _) = root.saved_first();
    let session = root.0.join("sessions").join("2");
    let campaign_dir = session.join(campaign());
    write_capture(&campaign_dir, 0, &load_segment_records(10, LONG, RELOAD), true);
    let mut live = fast_live();
    live.advance(&session, &target, &|_| true, naming(&settings), &|| false)
        .unwrap();
    write_capture(&campaign_dir, 1, &load_segment_records(11, SHORT_FOLLOWUP, THIRD_LOAD), true);
    live.advance(&session, &target, &|_| false, naming(&settings), &|| false)
        .unwrap();
    let newest = live::newest(&recording).unwrap();
    assert!(newest.saved.is_some_and(|saved| saved != newest.revision), "the second capture's hours are not saved");
    live.discard(&session, &target, campaign(), Discarded::Unsaved)
        .unwrap();
    assert!(!campaign_dir.join(WRITING_FILE).exists(), "the discard ends the session's writing");
    assert_eq!(newest_frames(&recording), all_hours(), "the unsaved capture is discarded");
    assert!(compacted_through_its_hours(&recording), "the recording the discard leaves was compacted through its hours");
}

#[test]
fn a_recording_a_session_never_ended_is_taken_up_whole_by_the_next_session() {
    let root = Root::new("session-unclean-compacted-later");
    let (recording, _, live) = left_waiting_by_the_save_prompt(&root);
    drop(live);
    let later = root.0.join("sessions").join("3");
    write_capture(&later.join(campaign()), 0, &load_segment_records(11, 7..=8, THIRD_LOAD), true);
    root.end(&later, Destination::Recording);
    let mut hours = all_hours();
    hours.extend([(11, 7), (11, 8)]);
    assert_eq!(newest_frames(&recording), hours);
    assert!(compacted_through_its_hours(&recording), "the next session's end compacts through every hour");
}

struct Gate {
    open: std::sync::Mutex<bool>,
    changed: std::sync::Condvar,
    waited: std::sync::atomic::AtomicU64,
}

impl live::Pace for Gate {
    fn wait(&self, urgent: &AtomicBool) -> bool {
        self.waited.fetch_add(1, Ordering::Relaxed);
        let mut open = self.open.lock().unwrap();
        while !*open && !urgent.load(Ordering::Acquire) {
            open = self.changed.wait(open).unwrap();
        }
        true
    }

    fn wake(&self) {
        let _open = self.open.lock().unwrap();
        self.changed.notify_all();
    }
}

impl Gate {
    fn shut() -> Arc<Gate> {
        Arc::new(Gate { open: std::sync::Mutex::new(false), changed: std::sync::Condvar::new(), waited: std::sync::atomic::AtomicU64::new(0) })
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

fn naming(settings: &Path) -> Naming<'_> {
    Naming {
        localisation: None,
        settings,
        report: None,
    }
}

const WEEKS: std::ops::RangeInclusive<i32> = 5..=24;

const RECORDS_A_STEP: u32 = 4;

fn capture_under_way(root: &Root, live: &mut Live, name: &str) -> (PathBuf, PathBuf) {
    let settings = root.settings();
    let session = root.0.join("sessions").join("1");
    if name == SECOND {
        write_second_capture(&session, WEEKS, false);
    } else {
        write_capture(&session.join(name), 0, &load_segment_records(10, WEEKS, RELOAD), false);
    }
    for _ in 0..WEEKS.count() {
        let taken = std::cell::Cell::new(0);
        let stop = || {
            taken.set(taken.get() + 1);
            taken.get() > RECORDS_A_STEP
        };
        live.advance(&session, &root.target(), &|_| true, naming(&settings), &stop)
            .unwrap();
        if let Some(recording) = locate(&root.target(), name).unwrap()
            && waiting(live, name)
            && newest_frames(&recording).len() > CYCLE_HOURS as usize
        {
            return (session, recording);
        }
    }
    panic!("the capture under way never stopped while a compaction of its second week waited for the game");
}

fn waiting(live: &Live, name: &str) -> bool {
    live.campaigns.get(name).and_then(|held| held.writer.as_ref()).is_some_and(|(_, writer, _)| writer.compaction_running())
}

fn installed(live: &mut Live, name: &str) -> usize {
    let compactions = live.campaigns.get_mut(name).and_then(|held| held.writer.as_mut()).map(|(_, writer, _)| writer.compactions()).unwrap_or_default();
    compactions.iter().filter(|outcome| matches!(outcome, live::Compaction::Installed { .. })).count()
}

#[test]
fn another_campaign_s_hours_are_written_while_one_campaign_s_compaction_waits_for_the_game() {
    let root = Root::new("session-compaction-off-the-loop");
    let (target, settings) = (root.target(), root.settings());
    let gate = Gate::shut();
    let mut live = fast_live();
    live.paced(gate.clone());
    let (session, _) = capture_under_way(&root, &mut live, SECOND);
    assert!(waiting(&live, SECOND), "the capture under way has a compaction waiting for the game");
    installed(&mut live, SECOND);
    write_capture(&session.join(campaign()), 0, &load_segment_records(10, LONG, RELOAD), true);
    live.advance(&session, &target, &|_| true, naming(&settings), &|| false)
        .unwrap();
    let first = locate(&target, campaign()).unwrap().expect("the other campaign's recording");
    assert_eq!(newest_frames(&first).len(), LONG.count(), "the other campaign's hours are written while the first's compaction waits");
    assert!(installed(&mut live, SECOND) > 0, "the compaction the game never let through is installed at its campaign's next commit");
    gate.open();
    drop(live);
    assert!(gate.waited.load(Ordering::Acquire) > 0, "the compaction asked the game's gate");
}

#[test]
fn a_recorder_that_exits_while_a_compaction_waits_leaves_the_recording_at_its_last_revision() {
    let root = Root::new("session-compaction-exit");
    let gate = Gate::shut();
    let mut live = fast_live();
    live.paced(gate);
    let (_, recording) = capture_under_way(&root, &mut live, campaign());
    assert!(waiting(&live, campaign()), "a compaction waits for the game");
    let (written, frames) = (fs::read(&recording).unwrap(), newest_frames(&recording));
    assert!(frames.len() > CYCLE_HOURS as usize, "the recording committed more than a week before the exit");
    drop(live);
    assert!(fs::read(&recording).unwrap() == written, "the recording is as its last revision left it");
    assert_eq!(newest_frames(&recording), frames, "and reads every hour it committed");
}

#[test]
fn a_new_capture_of_a_recording_goes_on_after_it_and_its_end_compacts_through_every_hour() {
    let root = Root::new("session-compaction-new-capture");
    let (target, settings) = (root.target(), root.settings());
    let mut live = fast_live();
    let session = root.0.join("sessions").join("1");
    write_capture(&session.join(campaign()), 0, &load_segment_records(10, LONG, RELOAD), true);
    live.advance(&session, &target, &|_| true, naming(&settings), &|| false)
        .unwrap();
    let recording = locate(&target, campaign()).unwrap().expect("the capture's recording");
    assert!(compacted_through_its_hours(&recording), "the first capture's end compacted through its hours");
    write_capture(&session.join(campaign()), 1, &load_segment_records(11, SHORT_FOLLOWUP, THIRD_LOAD), true);
    live.advance(&session, &target, &|_| true, naming(&settings), &|| false)
        .unwrap();
    assert!(compacted_through_its_hours(&recording), "the new capture's end compacts through both captures' hours");
    let mut hours: Vec<(u64, i32)> = LONG.map(|hour| (10, hour)).collect();
    hours.extend(SHORT_FOLLOWUP.map(|hour| (11, hour)));
    assert_eq!(newest_frames(&recording), hours);
}
#[test]
fn a_discard_accepted_after_a_deferred_save_keeps_the_campaign_from_being_published() {
    let mut live = Live::default();
    live.campaigns.insert("a".into(), Box::new(Campaign { saving: true, ..Campaign::default() }));
    live.forget_save("a");
    assert!(!live.campaigns["a"].saving, "end_campaign no longer saves it on the deferred Save's word");
    live.forget_save("unknown");
}
