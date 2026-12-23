use crate::common::{self, recorder, recovery};

use std::cell::Cell;
use std::path::{Path, PathBuf};

use recorder_replay::replay_io::{Destination, Discarded, Live, Naming, finalize_session_ahead, save_waiting};
use replay::campaign::recorded::Recorded;

const HOURS: i32 = 48;
const STOPPED_AFTER: usize = 30;
const LEAST_VALUED: usize = 20;
const TRUNCATED: u64 = 3;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bp-lifecycle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("recordings")).unwrap();
        Folder(dir)
    }

    fn recordings(&self) -> PathBuf {
        self.0.join("recordings")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn the_one_published(output: &Path) -> PathBuf {
    let published = recovery::published(output);
    let [recording] = &published[..] else { panic!("the finished session publishes one recording in --out, not {published:?}") };
    recording.clone()
}

fn answers_as_never_interrupted(root: &Path, campaign: &recorder::Campaign, recovered: &Path) {
    let uninterrupted = root.join("uninterrupted").join("campaign.battleplan");
    std::fs::create_dir_all(uninterrupted.parent().unwrap()).unwrap();
    campaign.uninterrupted(&uninterrupted, 0..HOURS);
    let datasets = recovery::datasets(root);
    let expected = recovery::answers(root, &uninterrupted, &datasets, (0, HOURS - 1));
    let actual = recovery::answers(root, recovered, &datasets, (0, HOURS - 1));
    let valued = recovery::valued(&expected);
    assert!(valued >= LEAST_VALUED, "only {valued} of {} datasets hold a recorded value in the uninterrupted recording, too few for its answers to prove anything", datasets.len());
    let differ = recovery::differences(&expected, &actual, &root.join("answers"));
    assert!(differ.is_empty(), "the recording the recorder recovered does not answer as one written without interruption does. {differ}");
}

#[test]
fn a_recorder_stopped_mid_session_is_taken_up_by_dev_finalize_and_the_published_recording_answers_as_if_it_never_stopped() {
    app_shell::install();
    let root = Folder::new("stopped");
    let output = root.recordings();
    let campaign = recorder::Campaign::new(&root.0);
    let session = campaign.spool(&output, 0..HOURS, true);

    let settings = root.0.join("recorder-settings.json");
    let naming = recorder_replay::replay_io::Naming { localisation: None, settings: &settings, report: None };
    let mut live = recorder_replay::replay_io::Live::new(recorder_derive::writers);
    live.cadence(4, 1);
    let taken = Cell::new(0_usize);
    let stop = || {
        taken.set(taken.get() + 1);
        taken.get() > STOPPED_AFTER
    };
    live.advance(&session, &output, &|_: &str| false, naming, &stop).unwrap_or_else(|why| panic!("the recorder could not write the session's hours: {why}"));
    drop(live);

    let unsaved = recorder_replay::replay_io::locate(&output, recorder::CAMPAIGN).unwrap_or_else(|why| panic!("{why}")).expect("the stopped recorder left the hours it wrote in an unsaved recording");
    assert!(recorder_replay::replay_io::is_unsaved_recording(&unsaved), "a session that has not ended is not published: {}", unsaved.display());
    assert!(recovery::published(&output).is_empty(), "nothing is published while the session is unfinished");
    let span = {
        let _serial = common::recording_readers();
        Recorded::open_newest(&unsaved).expect("the unsaved recording opens at its newest revision").hour_span()
    };
    assert!(span.is_some_and(|(first, last)| first == 0 && last < HOURS - 1), "the recorder committed some hours, but not all, before it stopped: {span:?}");

    recovery::finalize(&root.0, &session, &output);
    let recovered = the_one_published(&output);
    let located = recorder_replay::replay_io::locate(&output, recorder::CAMPAIGN).unwrap_or_else(|why| panic!("{why}")).expect("the campaign's recording is found in --out");
    assert!(!recorder_replay::replay_io::is_unsaved_recording(&located), "the finished session's recording is published, not left unsaved: {}", located.display());
    assert_eq!(located.file_name(), recovered.file_name(), "the published recording is the campaign's one recording");
    let span = {
        let _serial = common::recording_readers();
        Recorded::open_path(&recovered).expect("the published recording opens at its saved revision").hour_span()
    };
    assert_eq!(span, Some((0, HOURS - 1)), "the published recording holds every hour of the session once");

    answers_as_never_interrupted(&root.0, &campaign, &recovered);
}

#[test]
fn a_session_whose_collector_counted_truncated_hours_says_how_many_and_in_which_tables_when_it_is_finalized() {
    app_shell::install();
    let root = Folder::new("truncated");
    let output = root.recordings();
    let campaign = recorder::Campaign::new(&root.0);
    let session = campaign.spool(&output, 0..HOURS, true);
    let read = |file: &Path| -> serde_json::Value { serde_json::from_slice(&std::fs::read(file).unwrap_or_else(|why| panic!("{} could not be read: {why}", file.display()))).unwrap_or_else(|why| panic!("{} is not JSON: {why}", file.display())) };
    let id = read(&session.join("bin").join("collector.json"))["session_id"].clone();
    std::fs::write(session.join("status.json"), serde_json::to_vec(&serde_json::json!({ "session": id, "hours": HOURS, "truncated_hours": TRUNCATED, "truncated_table_hours": { "Provinces": 1, "CountryLinks": TRUNCATED } })).unwrap()).unwrap();

    recovery::finalize(&root.0, &session, &output);
    let completed = read(&session.join("completed.json"));
    let said = format!("{TRUNCATED} of {HOURS} recorded hours have a table the collector could not read whole: CountryLinks in {TRUNCATED}, Provinces in 1;");
    let warnings: Vec<&str> = completed["warnings"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str).collect();
    assert!(warnings.iter().any(|warning| warning.contains(&said)), "the finished session does not say that {said}: {completed:#}");
    assert!(completed["partial"] == false, "truncated hours are a warning, and the recording is still whole: {completed:#}");
    the_one_published(&output);
}

#[test]
fn a_collector_that_died_mid_hour_leaves_a_torn_spool_that_dev_finalize_recovers_to_every_whole_hour_and_names_the_stop() {
    app_shell::install();
    let root = Folder::new("torn");
    let output = root.recordings();
    let campaign = recorder::Campaign::new(&root.0);
    let session = campaign.spool(&output, 0..HOURS + 1, false);
    let segment = recovery::journal_segment(&session, 1);
    let length = std::fs::metadata(&segment).unwrap_or_else(|why| panic!("the session's hours are in {}: {why}", segment.display())).len();
    std::fs::OpenOptions::new().write(true).open(&segment).unwrap().set_len(length - 1).unwrap();

    recovery::finalize(&root.0, &session, &output);
    let recovered = the_one_published(&output);
    let (span, stops, notes) = {
        let _serial = common::recording_readers();
        let recorded = Recorded::open_path(&recovered).expect("the recovered recording opens at its saved revision");
        (recorded.hour_span(), recorded.stops.clone(), recorded.recovery_notes)
    };
    assert_eq!(span, Some((0, HOURS - 1)), "every whole hour before the torn one is kept and the torn hour is not invented");
    let stop = stops.iter().find(|stop| stop.reason.contains("the collector ended before finishing")).unwrap_or_else(|| panic!("the recording says why its capture stopped: {stops:?}"));
    assert_eq!(stop.last_hour, Some(HOURS - 1), "the stop names the last whole hour: {stop:?}");
    assert!(notes.iter().any(|note| note.reason.contains("end before its journal does")), "the torn end of the journal is named: {notes:?}");

    answers_as_never_interrupted(&root.0, &campaign, &recovered);
}

struct Session {
    output: PathBuf,
    folder: PathBuf,
    settings: PathBuf,
    live: Live,
    auto_save: bool,
}

impl Session {
    fn begin(root: &Folder, campaign: &recorder::Campaign, name: &str) -> Self {
        let output = root.0.join(name);
        let folder = campaign.spool(&output, (0..60).chain(90..120), true);
        let mut session = Self::taken_up(output, folder, true);
        session.go_on(40);
        assert_eq!(run_starts(&session.now()).len(), 1, "the first run is under way");
        session
    }

    fn taken_up(output: PathBuf, folder: PathBuf, auto_save: bool) -> Self {
        let mut live = Live::new(recorder_derive::writers);
        live.cadence(4, 1);
        Self { settings: output.join("recorder-settings.json"), output, folder, live, auto_save }
    }

    fn go_on(&mut self, records: usize) {
        let taken = Cell::new(0_usize);
        let stop = || {
            taken.set(taken.get().saturating_add(1));
            taken.get() > records
        };
        let naming = Naming { localisation: None, settings: &self.settings, report: None };
        self.live.advance(&self.folder, &self.output, &|_: &str| self.auto_save, naming, &stop).unwrap_or_else(|why| panic!("the recorder could not write the session's hours: {why}"));
    }

    fn saved_at(&mut self, hour: i32, records: usize) {
        self.live.game_saved(recorder::CAMPAIGN, hour);
        self.go_on(records);
    }

    fn now(&self) -> PathBuf {
        self.live.recordings().remove(recorder::CAMPAIGN).expect("the recorder says where it writes")
    }

    fn moved_to(&self, folder: &str) -> PathBuf {
        let there = self.output.join(folder);
        std::fs::create_dir_all(&there).unwrap();
        let moved = there.join("moved.battleplan");
        std::fs::rename(self.now(), &moved).unwrap();
        moved
    }

    fn discard(&mut self, dropped: Discarded) {
        let own = self.live.discard(&self.folder, &self.output, recorder::CAMPAIGN, dropped).unwrap_or_else(|why| panic!("{why}"));
        assert!(own, "the session has a file of its own to discard");
    }

    fn older_copy(&self, of: &Path) -> (PathBuf, Vec<u8>) {
        let copy = self.output.join("older copy.battleplan");
        std::fs::copy(of, &copy).unwrap();
        (copy.clone(), std::fs::read(copy).unwrap())
    }

    fn end(self) -> PathBuf {
        let naming = Naming { localisation: None, settings: &self.settings, report: None };
        let ended = finalize_session_ahead(&self.folder, &self.output, &|| Ok(()), self.live, naming, &|_| Destination::Recording).unwrap_or_else(|why| panic!("the session could not be ended: {why}"));
        assert!(ended.errors.is_empty() && ended.replays.len() == 1, "the session ends with one recording: {:?} {:?}", ended.replays, ended.errors);
        ended.replays[0].clone()
    }
}

fn run_starts(path: &Path) -> Vec<recording_format::directory::RunStart> {
    let file = replay::campaign::file::open_reading(path).unwrap();
    file.runs().iter().map(|run| file.run_dir(run.run).unwrap().start).collect()
}

fn hours(path: &Path) -> Option<(i32, i32)> {
    Recorded::open_path(path).unwrap().hour_span()
}

fn named(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn a_recording_renamed_while_it_is_written_keeps_its_runs_linked_and_the_name_it_was_given() {
    use app_base::library_ops::{OTHER_CAMPAIGN, recording_of, rename};
    use app_details::native::campaign_held;

    app_shell::install();
    let root = Folder::new("renamed-while-written");
    let campaign = recorder::Campaign::new(&root.0);

    let mut left_alone = Session::begin(&root, &campaign, "left alone");
    left_alone.saved_at(119, usize::MAX);
    let (output, settings) = (left_alone.output.canonicalize().unwrap(), left_alone.settings.clone());
    let left_alone = left_alone.end();
    let expected = run_starts(&left_alone);
    assert!(expected.len() == 2 && expected[1].join.is_some(), "the second run goes on from the first: {expected:?}");
    let settings = replay_settings::recorder_settings::RecorderSettings::load_from(&settings).unwrap();
    assert!(!settings.name_chosen(&output, recorder::CAMPAIGN.as_bytes()), "a name the recorder gave is not a chosen one");
    let written_like_that = |ended: &Path, name: &str| {
        assert_eq!(named(ended), name, "the name holds when the recording ends");
        assert_eq!((run_starts(ended), hours(ended)), (expected.clone(), hours(&left_alone)), "and it is written like one left alone");
    };

    let mut by_the_app = Session::begin(&root, &campaign, "by the app");
    let now = by_the_app.now();
    assert_eq!(rename(&now, "by the app", &recording_of("another"), &by_the_app.settings, campaign_held), Err(OTHER_CAMPAIGN.to_owned()), "a file that holds another campaign than the row is not renamed");
    let (renamed, _) = rename(&now, "by the app", &recording_of(recorder::CAMPAIGN), &by_the_app.settings, campaign_held).expect("a campaign can be named while it is recorded");
    assert_eq!((named(&renamed), now.exists()), ("by the app.battleplan".to_owned(), false));
    by_the_app.go_on(40);
    assert_eq!(run_starts(&by_the_app.now()), expected, "the run that began after the rename is linked");
    by_the_app.saved_at(95, 4);
    assert_eq!(named(&by_the_app.now()), "by the app.battleplan", "the name holds when the game saves");
    by_the_app.go_on(usize::MAX);
    written_like_that(&by_the_app.end(), "by the app.battleplan");

    for (at, given) in [|_: &str| "in Explorer.battleplan".to_owned(), |now: &str| now.to_uppercase()].into_iter().enumerate() {
        let mut in_explorer = Session::begin(&root, &campaign, &format!("in Explorer {at}"));
        let now = in_explorer.now();
        let given = given(&named(&now)).replace(".BATTLEPLAN", ".battleplan");
        std::fs::rename(&now, now.with_file_name(&given)).unwrap();
        in_explorer.saved_at(50, 40);
        assert_eq!(in_explorer.now(), now.with_file_name(&given), "a name given outside the app is chosen too, and holds when the game saves");
        in_explorer.saved_at(119, usize::MAX);
        written_like_that(&in_explorer.end(), &given);
    }
}

#[test]
fn a_recording_moved_away_while_it_is_written_is_followed_and_an_older_copy_is_left_alone() {
    app_shell::install();
    let root = Folder::new("moved-while-written");
    let campaign = recorder::Campaign::new(&root.0);

    let mut session = Session::begin(&root, &campaign, "ended");
    let moved = session.moved_to("elsewhere");
    let (copy, copied) = session.older_copy(&moved);
    session.go_on(40);
    session.saved_at(119, usize::MAX);
    let (folder, output) = (session.folder.clone(), session.output.clone());
    let ended = session.end();
    assert_eq!(ended.canonicalize().unwrap().parent(), Some(output.join("elsewhere").canonicalize().unwrap().as_path()), "the recording ends where it was moved to");
    assert!(run_starts(&ended).get(1).is_some_and(|run| run.join.is_some()) && hours(&ended) == Some((0, 119)), "with all its hours and links");
    let whole = std::fs::read(&ended).unwrap();
    let again = recorder::command(&root.0).args(["dev", "finalize"]).arg(&folder).arg("--out").arg(&output).output().expect("the program starts");
    assert!(std::fs::read(&copy).unwrap() == copied && std::fs::read(&ended).unwrap() == whole, "neither the end nor another one changes the copy: {}", String::from_utf8_lossy(&again.stdout));
    assert_eq!(recovery::published(&output), [copy], "and nothing else turns up in the recordings folder");

    let mut session = Session::begin(&root, &campaign, "discarded");
    let moved = session.moved_to("elsewhere");
    let (copy, copied) = session.older_copy(&moved);
    session.go_on(40);
    session.discard(Discarded::Session);
    assert!(!moved.exists() && std::fs::read(copy).unwrap() == copied, "what is discarded is the file of this session, not the copy");

    let mut session = Session::begin(&root, &campaign, "put back");
    let old = session.now();
    let moved = session.moved_to("$Recycle.Bin");
    std::fs::copy(&moved, &old).unwrap();
    let copied = std::fs::read(&old).unwrap();
    session.saved_at(50, 40);
    assert!(moved.is_file() && std::fs::read(&old).is_ok_and(|now| now == copied), "a file put back under the old name keeps it when the game saves");
}

#[test]
fn discarding_what_is_unsaved_takes_along_what_already_waited_before_the_session() {
    app_shell::install();
    let root = Folder::new("waited-before");
    let campaign = recorder::Campaign::new(&root.0);
    let newest = |path: &Path| Recorded::open_newest(path).unwrap().hour_span();

    let mut earlier = Session::begin(&root, &campaign, "waiting");
    let recording = earlier.now();
    let saved = hours(&recording);
    earlier.auto_save = false;
    earlier.go_on(usize::MAX);
    assert_eq!((hours(&recording), newest(&recording)), (saved, Some((0, 119))), "the hours since the last save wait");

    let Session { output, .. } = earlier;
    let mut session = Session::taken_up(output.clone(), output.join("sessions").join("session-2"), false);
    campaign.go_on_in_another_journal(&session.folder, 120..150);
    session.go_on(usize::MAX);
    assert_eq!((hours(&recording), newest(&recording)), (saved, Some((0, 149))), "and the next session's hours wait with them");
    session.discard(Discarded::Unsaved);
    let naming = Naming { localisation: None, settings: &session.settings, report: None };
    let kept = save_waiting(&output, recorder::CAMPAIGN, naming).unwrap_or_else(|why| panic!("{why}")).expect("what was saved is still there");
    assert_eq!((hours(&kept), newest(&kept)), (saved, saved), "a later save brings nothing back");
}

#[test]
fn a_recording_that_is_opened_again_after_a_failed_journal_is_the_moved_one_but_not_a_deleted_one() {
    app_shell::install();
    let root = Folder::new("opened-again");
    let campaign = recorder::Campaign::new(&root.0);
    for (folder, followed) in [("elsewhere", true), ("$Recycle.Bin", false)] {
        let mut session = Session::begin(&root, &campaign, if followed { "moved" } else { "deleted" });
        let moved = session.moved_to(folder);
        campaign.go_on_in_another_journal(&session.folder, 120..150);
        session.go_on(usize::MAX);
        let output = session.output.clone();
        let ended = session.end();
        assert_eq!(recovery::published(&output).len(), usize::from(!followed), "{}", ended.display());
        if followed {
            assert_eq!((ended.parent().and_then(Path::file_name), hours(&ended)), (moved.parent().and_then(Path::file_name), Some((0, 149))), "there is one recording, with the hours of both journals");
        } else {
            assert!(moved.is_file(), "what lies in the recycle bin keeps its name");
            assert_eq!((hours(&moved), hours(&ended)), (Some((0, 119)), Some((120, 149))), "and the hours of the next journal do not go there");
        }
    }
}

#[test]
fn a_recording_tightened_after_play_answers_as_it_did_before() {
    use recorder_forms::recorded::{OpenControl, Refreshed};
    use replay::campaign::recorded::Threads;
    use replay::campaign::tighten::{Outcome, tighten};
    use std::sync::atomic::AtomicBool;

    app_shell::install();
    let root = Folder::new("tightened");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let datasets = recovery::datasets(&root.0);
    let expected = recovery::answers(&root.0, &recording, &datasets, (0, HOURS - 1));
    let bytes = std::fs::read(&recording).unwrap();

    let stopped = tighten(&recording, &AtomicBool::new(true)).expect_err("a game that starts stops the work");
    assert_eq!(stopped.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(std::fs::read(&recording).unwrap(), bytes, "stopping leaves the recording as it was");

    let mut groups = recorder_forms::cache::all_group_names().into_iter();
    let mut derive = |opened: Option<std::sync::Arc<Recorded>>| {
        let control = OpenControl { wanted_groups: Some(groups.by_ref().take(1).collect()), cache_root: Some(root.0.join("open-cache")), ..OpenControl::default() };
        match recorder_forms::recorded::refresh(&recording, Threads::Global, &control, || {}, opened).unwrap() {
            Refreshed::Updated { viewed, .. } => std::sync::Arc::new(viewed.recorded),
            Refreshed::Kept(views) => panic!("the open campaign's analytics were not derived: {views:?}"),
        }
    };
    let open = derive(None);
    assert_eq!(open.reader().overlay_files().len(), 1);
    let watch = || app_details::io::open_watched_immediate_in(&recording, &Default::default(), Some(&root.0.join("open-cache")), || Ok(())).unwrap().0.revision;
    let watched = watch();
    app_details::revision::follow(&recording, &watched).unwrap();

    let outcome = tighten(&recording, &AtomicBool::new(false)).unwrap_or_else(|why| panic!("the recording could not be tightened: {why}"));
    let Outcome::Done { before, after } = outcome else { panic!("a finished recording is tightened, not {outcome:?}") };
    assert_eq!(before, bytes.len() as u64);
    assert_eq!(after, std::fs::metadata(&recording).unwrap().len());
    assert!(after < before + 256, "a recording too short to shrink gains only its marks: {before} to {after} bytes");
    assert_eq!(tighten(&recording, &AtomicBool::new(false)).unwrap(), Outcome::Already);
    let beside: Vec<_> = std::fs::read_dir(root.recordings()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(beside.len(), 1, "nothing is left beside the recording: {beside:?}");

    app_details::revision::follow(&recording, &watched).expect("the desktop app still finds the campaign it has open");
    assert_eq!(watch(), watched);
    let reopened = open.reader().reopen_with(std::sync::Arc::new(std::fs::File::open(&recording).unwrap()), Threads::Global).unwrap();
    assert_eq!(reopened.overlay_files().len(), 1, "a campaign that was open keeps the analytics it had");
    assert_eq!(derive(Some(open)).reader().overlay_files().len(), 2, "and derives the rest from the tightened recording");

    let actual = recovery::answers(&root.0, &recording, &datasets, (0, HOURS - 1));
    assert!(recovery::valued(&expected) >= LEAST_VALUED);
    let differ = recovery::differences(&expected, &actual, &root.0.join("answers"));
    assert!(differ.is_empty(), "the tightened recording does not answer as it did before. {differ}");
}

fn derived(recording: &Path, cache: &Path, wanted: &str, closed_after_the_first: bool) -> (std::io::Result<recorder_forms::recorded::Refreshed>, Vec<Vec<String>>) {
    use recorder_forms::rebuild::Demand;
    use recorder_forms::recorded::OpenControl;
    use replay::campaign::recorded::Threads;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    let published = Arc::new(Mutex::new(Vec::new()));
    let closed = Arc::new(AtomicBool::new(false));
    let (sink, close) = (Arc::clone(&published), Arc::clone(&closed));
    let control = OpenControl {
        cancel: Some(closed),
        cache_root: Some(cache.to_owned()),
        demand: Arc::new(Demand::of([wanted.to_owned()].into())),
        on_shard_ready: Some(Arc::new(move |_, groups: Vec<String>| {
            sink.lock().unwrap().push(groups);
            close.fetch_or(closed_after_the_first, Ordering::AcqRel);
        })),
        ..OpenControl::default()
    };
    let refreshed = recorder_forms::recorded::refresh(recording, Threads::Global, &control, || {}, None);
    let published = published.lock().unwrap().clone();
    (refreshed, published)
}

#[test]
fn closing_a_campaign_while_it_is_derived_keeps_what_was_shown_and_a_cut_file_is_never_believed() {
    use recorder_forms::recorded::Refreshed;
    use std::collections::BTreeSet;

    app_shell::install();
    let root = Folder::new("closed-while-derived");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let cache = root.0.join("cache");
    let every = recorder_forms::cache::all_group_names();
    let kept = || recorder_forms::local_cache::cached_groups_on_disk_in(&cache, &replay::campaign::file::open_reading(&recording).unwrap(), &[]);

    let (stopped, shown) = derived(&recording, &cache, "wars.scoreboard", true);
    assert_eq!(stopped.err().map(|why| why.kind()), Some(std::io::ErrorKind::Interrupted));
    let shown: BTreeSet<String> = shown.into_iter().flatten().collect();
    assert!(!shown.is_empty() && shown.len() < every.len(), "the campaign was closed part way: {shown:?}");
    assert_eq!(kept(), shown, "everything that was shown is kept for the next open");

    let folder = std::fs::read_dir(&cache).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.is_dir()).unwrap();
    let file = std::fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.extension().is_some_and(|kind| kind == "form")).unwrap();
    let whole = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let without = kept();
    assert!(without.len() < shown.len());
    std::fs::write(file.with_extension("form.1.1.tmp"), &whole).unwrap();
    assert_eq!(kept(), without, "a file that never got its name is not believed, even when it is whole");
    let half = whole.len() / 2;
    let unwritten = [&whole[..half], &vec![0; whole.len() - half]].concat();
    for cut in [&whole[..half], &whole[..whole.len() - 1], &unwritten] {
        std::fs::write(&file, cut).unwrap();
        assert_eq!(kept(), without, "a file cut to {} of {} bytes is not believed", cut.len(), whole.len());
    }

    std::fs::write(&file, &unwritten).unwrap();
    let (finished, made) = derived(&recording, &cache, "wars.scoreboard", false);
    assert!(matches!(finished, Ok(Refreshed::Updated { .. })));
    assert_eq!(made.into_iter().flatten().collect::<BTreeSet<_>>(), every.difference(&without).cloned().collect(), "the next open makes only what is missing");
    assert_eq!(kept(), every);
}

#[test]
fn a_page_that_changes_takes_its_form_out_of_a_running_dataset_even_with_one_processor() {
    use recorder_forms::cache::{all_group_names, groups_for_dataset};
    use recorder_forms::rebuild::{Demand, RebuildProgress};
    use recorder_forms::recorded::{OpenControl, Refreshed};
    use replay::campaign::recorded::Threads;
    use std::collections::BTreeSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};

    app_shell::install();
    let root = Folder::new("taken-out");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let forms = all_group_names().iter().map(|name| groups_for_dataset(name.split('?').next().unwrap())).max_by_key(Vec::len).unwrap();
    assert!(forms.len() > 2);
    let wanted = forms[forms.len() / 2].clone();
    let shown = Arc::new((Mutex::new(Vec::<Vec<String>>::new()), Condvar::new()));
    let demand = Arc::new(Demand::of(BTreeSet::new()));
    let (page, one, seen, asked) = (Arc::clone(&demand), wanted.clone(), Arc::clone(&shown), AtomicBool::new(false));
    let told = Arc::clone(&shown);
    let control = OpenControl {
        wanted_groups: Some(forms.iter().cloned().collect()),
        cache_root: Some(root.0.join("cache")),
        lanes: std::num::NonZeroUsize::new(1),
        demand,
        progress: Some(Arc::new(move |update: RebuildProgress| {
            if update.hours_done == 0 || asked.swap(true, Ordering::AcqRel) {
                return;
            }
            page.set(BTreeSet::from([one.clone()]));
            let (shown, changed) = &*seen;
            let _ = changed.wait_timeout_while(shown.lock().unwrap(), std::time::Duration::from_secs(60), |shown| shown.is_empty()).unwrap();
        })),
        on_shard_ready: Some(Arc::new(move |_, groups: Vec<String>| {
            told.0.lock().unwrap().push(groups);
            told.1.notify_all();
        })),
        ..OpenControl::default()
    };
    let refreshed = recorder_forms::recorded::refresh(&recording, Threads::Global, &control, || {}, None);
    assert!(matches!(refreshed, Ok(Refreshed::Updated { .. })));
    let shown = shown.0.lock().unwrap().clone();
    assert_eq!(shown, [vec![wanted], forms], "the dataset is still at work when the page's form is shown");
}

#[test]
fn a_dataset_shown_before_its_file_has_a_name_reads_the_same_when_more_arrive_and_when_opened_again() {
    use dashboard_engine::live::{Ask, Generation};
    use recorder_forms::recorded::{OpenControl, Refreshed};
    use replay::campaign::recorded::Threads;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    type Read = Option<(Vec<String>, String)>;

    app_shell::install();
    let _readers = common::recording_readers();
    let root = Folder::new("shown-early");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let cache = root.0.join("cache");
    let instances: Arc<BTreeMap<String, dataset::Instance>> = Arc::new(recorder_forms::decl::written().flat_map(|(_, dataset)| recorder_forms::instances(dataset.descriptor())).map(|instance| (recorder_forms::form_name(&instance), instance)).collect());
    let open = || app_details::io::open_watched_immediate_in(&recording, &Default::default(), Some(&cache), || Ok(())).unwrap();
    let (opened, reader) = open();
    let branch = opened.branches[0].id;
    let read = move |reader: &app_details::io::Reader, name: &str| -> Read {
        let instance = instances.get(name)?.clone();
        let live = reader.native().live(branch).ok()?;
        let answer = live.answer(&[Ask { instance, at: live.at(HOURS - 1) }], &Generation::new(0)).remove(0).ok()?;
        let rows = answer.state.table.rows().iter().map(|row| format!("{} {:?}", row.key.as_str(), row.cells)).collect();
        Some((rows, format!("{:?} {:?}", answer.state.missing, answer.standing)))
    };
    let primary = reader.native().reader().primary_file().unwrap();
    let shown: Arc<Mutex<(app_details::io::Reader, BTreeMap<String, Read>)>> = Arc::new(Mutex::new((reader, BTreeMap::new())));
    let (show, read_early) = (Arc::clone(&shown), read.clone());
    let control = OpenControl {
        cache_root: Some(cache.clone()),
        on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| {
            assert_eq!(path.extension().and_then(|kind| kind.to_str()), Some("tmp"), "it is shown before it has its name");
            let (reader, early) = &mut *show.lock().unwrap();
            let shard = app_details::io::open_shard(&primary, &path, groups.clone()).unwrap();
            *reader = app_details::io::attach_shards(reader, &[shard]).unwrap();
            early.extend(groups.into_iter().map(|name| (name.clone(), read_early(reader, &name))));
        })),
        ..OpenControl::default()
    };
    assert!(matches!(recorder_forms::recorded::refresh(&recording, Threads::Global, &control, || {}, None), Ok(Refreshed::Updated { .. })));
    let (extended, early) = &*shown.lock().unwrap();
    let (_, reopened) = open();
    assert_eq!(early.keys().cloned().collect::<std::collections::BTreeSet<_>>(), recorder_forms::cache::all_group_names());
    for (name, first) in early {
        assert_eq!(&read(extended, name), first, "{name}, with the others beside it");
        assert_eq!(&read(&reopened, name), first, "{name}, opened again");
    }
    let valued = early.values().flatten().filter(|(rows, _)| !rows.is_empty()).count();
    assert!(valued >= LEAST_VALUED, "only {valued} forms hold rows");
}

#[test]
fn a_recording_that_carries_analytics_still_answers_across_a_reload_when_more_are_attached() {
    use dashboard_engine::live::{Ask, Generation};
    use recorder_forms::recorded::{OpenControl, Refreshed, rebuild_forms_file, refresh};
    use replay::campaign::recorded::Threads;
    use std::sync::{Arc, Mutex};

    app_shell::install();
    let _readers = common::recording_readers();
    let root = Folder::new("carries-analytics");
    let (plain, carrying) = (root.recordings().join("plain.battleplan"), root.recordings().join("carrying.battleplan"));
    dashboard_base::test_fixtures::fixture_loads_with(&plain, b"carries-analytics", &[(0..13, 0), (10..15, 1)], &|_, _| {});
    rebuild_forms_file(&plain, &carrying, &Default::default()).unwrap();
    let cache = root.0.join("cache");
    let open = |path: &Path| app_details::io::open_watched_immediate_in(path, &Default::default(), Some(&cache), || Ok(())).unwrap();
    let (opened, reader) = open(&carrying);
    let branch = opened.branches.iter().find(|branch| branch.main).unwrap().id;
    let primary = open(&plain).1.native().reader().primary_file().unwrap();
    let shards = Arc::new(Mutex::new(Vec::new()));
    let made = Arc::clone(&shards);
    let control = OpenControl {
        wanted_groups: Some(recorder_forms::cache::groups_for_dataset("world.factories").into_iter().collect()),
        cache_root: Some(cache.clone()),
        on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| made.lock().unwrap().push(app_details::io::open_shard(&primary, &path, groups).unwrap()))),
        ..OpenControl::default()
    };
    assert!(matches!(refresh(&plain, Threads::Global, &control, || {}, None), Ok(Refreshed::Updated { .. })));
    let instance = recorder_forms::instances(catalogue::dataset("world.factories").unwrap().descriptor()).into_iter().next().unwrap();
    let read = |reader: &app_details::io::Reader| {
        let live = reader.native().live(branch).unwrap();
        let answer = live.answer(&[Ask { instance: instance.clone(), at: live.at(14) }], &Generation::new(0)).remove(0);
        answer.map(|answer| answer.state.table.rows().iter().map(|row| format!("{} {:?}", row.key.as_str(), row.cells)).collect::<Vec<_>>())
    };
    let before = read(&reader).expect("the recording's own analytics answer");
    assert!(!before.is_empty());
    let attached = app_details::io::attach_shards(&reader, &shards.lock().unwrap()).unwrap();
    assert_eq!(read(&attached).expect("the branch is still known"), before);
}

#[test]
fn a_dataset_whose_file_cannot_be_kept_is_still_shown_and_costs_no_other() {
    use recorder_forms::rebuild::Demand;
    use recorder_forms::recorded::{OpenControl, Refreshed, Views};
    use replay::campaign::recorded::Threads;
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    app_shell::install();
    let root = Folder::new("not-kept");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let cache = root.0.join("cache");
    let every = recorder_forms::cache::all_group_names();
    let shown = Arc::new(Mutex::new(BTreeSet::new()));
    let told = Arc::clone(&shown);
    let control = OpenControl {
        cache_root: Some(cache.clone()),
        demand: Arc::new(Demand::of(BTreeSet::from(["wars.scoreboard".to_owned()]))),
        on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| {
            if groups == ["wars.scoreboard"] {
                let name = path.file_name().unwrap().to_str().unwrap().split(".form").next().unwrap();
                std::fs::create_dir_all(path.with_file_name(format!("{name}.form")).join("in the way")).unwrap();
            }
            told.lock().unwrap().extend(groups);
        })),
        ..OpenControl::default()
    };
    let refreshed = recorder_forms::recorded::refresh(&recording, Threads::Global, &control, || {}, None);
    assert!(matches!(refreshed, Ok(Refreshed::Kept(Views::NotUpdated(_)))), "that it could not be kept is said");
    assert_eq!(*shown.lock().unwrap(), every, "everything is shown");
    let kept = recorder_forms::local_cache::cached_groups_on_disk_in(&cache, &replay::campaign::file::open_reading(&recording).unwrap(), &[]);
    assert_eq!(every.difference(&kept).collect::<Vec<_>>(), ["wars.scoreboard"]);
    let left: Vec<PathBuf> = common::files_in(&cache).into_iter().filter(|path| path.extension().is_some_and(|kind| kind == "tmp")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn deriving_makes_what_the_page_wants_on_its_own_and_a_damaged_table_costs_only_what_reads_it() {
    use recorder_forms::recorded::{Refreshed, Views};
    use recording_format::{Extent, Field, TableId};
    use std::collections::{BTreeMap, BTreeSet};

    app_shell::install();
    let root = Folder::new("damaged-table");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let every = recorder_forms::cache::all_group_names();
    let wanted = every.iter().find(|name| recorder_forms::cache::groups_for_dataset(name.split('?').next().unwrap()).len() > 2).expect("a dataset with several forms");
    let (refreshed, published) = derived(&recording, &root.0.join("whole"), wanted, false);
    assert!(matches!(refreshed, Ok(Refreshed::Updated { .. })));
    assert_eq!(published.iter().flatten().cloned().collect::<BTreeSet<_>>(), every);
    assert!(published.contains(&vec![wanted.clone()]), "the form the page wants does not wait for its dataset's others: {published:?}");

    let (extent, at_risk) = {
        let file = replay::campaign::file::open_reading(&recording).unwrap();
        let run = file.run_dir(file.runs()[0].run).unwrap();
        let mut held: BTreeMap<u64, (Extent, BTreeSet<TableId>, bool)> = BTreeMap::new();
        for (index, table) in run.tables.iter().enumerate() {
            let mut keep = |extent: Extent, alive: bool| {
                let (_, tables, always_read) = held.entry(extent.offset).or_insert_with(|| (extent, BTreeSet::new(), false));
                tables.insert(table.spec.table);
                *always_read |= alive;
            };
            table.log_blocks.iter().for_each(|block| keep(block.extent, false));
            table.key_blocks.iter().for_each(|block| keep(block.extent, false));
            for column in 0..table.columns.len() {
                let epoch = file.epoch_entry(&run, index, column, 0).unwrap();
                epoch.iter().flat_map(|epoch| &epoch.parts).for_each(|part| keep(part.extent, table.spec.column(Field::Alive) == Some(column)));
            }
        }
        let readers = |tables: &BTreeSet<TableId>| -> BTreeSet<String> {
            let reads = |name: &&String| catalogue::dataset(name.split('?').next().unwrap()).is_none_or(|dataset| dataset.inputs().iter().any(|input| tables.contains(&input.table.into())));
            every.iter().filter(reads).cloned().collect()
        };
        let known = every.iter().filter(|name| catalogue::dataset(name.split('?').next().unwrap()).is_none()).count();
        held.into_values().filter(|(_, _, always_read)| *always_read).map(|(extent, tables, _)| (extent, readers(&tables))).filter(|(_, readers)| readers.len() > known).min_by_key(|(_, readers)| readers.len()).unwrap()
    };
    assert!(at_risk.len() < every.len() / 2, "the damaged part is read by few datasets: {at_risk:?}");
    let mut bytes = std::fs::read(&recording).unwrap();
    let at = extent.offset as usize;
    for byte in &mut bytes[at..at + extent.stored as usize] {
        *byte ^= 0xff;
    }
    std::fs::write(&recording, bytes).unwrap();
    let (refreshed, published) = derived(&recording, &root.0.join("damaged"), wanted, false);
    assert!(matches!(refreshed, Ok(Refreshed::Kept(Views::NotUpdated(_)))), "a damaged table is said");
    let made: BTreeSet<String> = published.into_iter().flatten().collect();
    let lost: BTreeSet<String> = every.difference(&made).cloned().collect();
    assert!(!lost.is_empty() && lost.is_subset(&at_risk), "only what reads the damaged table is lost: {lost:?} of {at_risk:?}");
}

#[test]
fn analytics_cut_off_when_a_program_ends_are_never_read_and_are_cleared_away() {
    use recorder_forms::local_cache;
    use recorder_forms::recorded::{OpenControl, Refreshed};
    use replay::campaign::recorded::Threads;

    app_shell::install();
    let root = Folder::new("cut-off");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let cache = root.0.join("cache");
    let mut groups = recorder_forms::cache::all_group_names().into_iter();
    let mut derived = || {
        let control = OpenControl { wanted_groups: Some(groups.by_ref().take(1).collect()), cache_root: Some(cache.clone()), ..OpenControl::default() };
        match recorder_forms::recorded::refresh(&recording, Threads::Global, &control, || {}, None).unwrap() {
            Refreshed::Updated { viewed, .. } => viewed.recorded.reader().overlay_files().len(),
            Refreshed::Kept(views) => panic!("the analytics were not derived: {views:?}"),
        }
    };
    assert_eq!(derived(), 1);
    let within = |folder: &Path| std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect::<Vec<_>>();
    let form = within(&cache).into_iter().filter(|path| path.is_dir()).flat_map(|folder| within(&folder)).find(|path| path.extension().is_some_and(|kind| kind == "form")).unwrap();
    let (folder, whole) = (form.parent().unwrap().to_owned(), std::fs::read(&form).unwrap());

    let mut other = std::process::Command::new(common::battleplan()).arg("--help").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    other.wait().unwrap();
    let half = folder.join(format!("{:032x}.form", 7));
    let of_an_ended_program = folder.join(format!("{:032x}.form.{}.0.tmp", 8, other.id()));
    let of_a_running_program = folder.join(format!("{:032x}.form.{}.999999.tmp", 9, std::process::id()));
    std::fs::write(&half, &whole[..whole.len() / 2]).unwrap();
    std::fs::write(&of_an_ended_program, &whole[..whole.len() / 2]).unwrap();
    std::fs::write(&of_a_running_program, &whole[..whole.len() / 2]).unwrap();
    assert_eq!(derived(), 2, "only whole files are read");
    assert!(!half.exists() && !of_an_ended_program.exists(), "what an ended program left half-written is cleared away");
    assert!(of_a_running_program.exists(), "a file another program may still be writing is left alone");

    local_cache::evict_lru(&cache, &[], 0);
    assert!(folder.exists(), "a folder that is being written to stays");
    std::fs::remove_file(&of_a_running_program).unwrap();
    std::fs::write(&of_an_ended_program, b"cut off").unwrap();
    local_cache::evict_lru(&cache, &[], 0);
    assert!(!folder.exists(), "a cut-off file does not keep an old campaign's analytics for ever");

    let content = root.0.join("content");
    std::fs::create_dir_all(&content).unwrap();
    let shard = content.join("shard.form");
    let (first, _) = local_cache::create_temp_for(&shard).unwrap();
    let number: u64 = first.to_string_lossy().rsplit('.').nth(1).unwrap().parse().unwrap();
    for next in number + 1..number + 4 {
        std::fs::write(content.join(format!("shard.form.{}.{next}.tmp", std::process::id())), b"left by an ended program with the same number").unwrap();
    }
    let (_, file) = local_cache::create_temp_for(&shard).expect("a temporary file that is in the way is passed over");
    assert_eq!(file.metadata().unwrap().len(), 0, "and never written into");
    let (of_an_ended_program, of_a_running_program) = (content.join(format!(".tmp.{}.3", other.id())), content.join(format!(".tmp.{}.999999", std::process::id())));
    std::fs::write(&of_an_ended_program, b"cut off").unwrap();
    std::fs::write(&of_a_running_program, b"being written").unwrap();
    let look_alikes = [format!(".tmp.{}", other.id()), format!(".tmp.{}.3.txt", other.id()), format!(".tmp.0{}.3", other.id()), format!(".tmp.{}.03", other.id()), format!(".tmp.+{}.3", other.id())].map(|name| content.join(name));
    for file in &look_alikes {
        std::fs::write(file, b"not ours").unwrap();
    }
    content_reader_layers::disk_cache::clear_after_ended_programs(platform::meter::ended);
    content_reader_layers::disk_cache::write_verified(&content.join("entry"), 1, content_reader_layers::disk_cache::Digest::of([7; 32]), b"whole").unwrap();
    assert!(!of_an_ended_program.exists(), "the map's cache clears away what an ended program left half-written");
    assert!(of_a_running_program.exists(), "and leaves what another program may still be writing");
    assert!(look_alikes.iter().all(|file| file.exists()), "only a name exactly as we write it is ours");

    let lists = root.0.join("lists");
    std::fs::create_dir_all(&lists).unwrap();
    let cut_off_list = lists.join(format!(".tmp.{}.3", other.id()));
    std::fs::write(&cut_off_list, b"cut off").unwrap();
    let mut listed = 0;
    let still = app_details::library::list(&root.recordings(), false, false, &Default::default(), &lists, &mut |told| {
        if let app_details::library::Told::Listed(all) = told {
            listed = all.unwrap().0.len();
        }
    });
    assert!(still.is_none(), "every file answered");
    assert_eq!(listed, 1);
    assert!(!cut_off_list.exists(), "and so does the saved library list");
    assert_eq!(within(&lists).len(), 1, "which leaves nothing beside itself");
}

#[test]
fn an_opening_shows_what_became_ready_meanwhile_and_finishes_what_an_ended_pass_left() {
    use dashboard_engine::live::{Ask, Generation};
    use recorder_forms::rebuild::Demand;
    use recorder_forms::recorded::{OpenControl, Refreshed, open_immediate, refresh};
    use replay::campaign::recorded::Threads;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::{Arc, Mutex};

    app_shell::install();
    let _readers = common::recording_readers();
    let root = Folder::new("meanwhile");
    let campaign = recorder::Campaign::new(&root.0);
    let recording = root.recordings().join("campaign.battleplan");
    campaign.uninterrupted(&recording, 0..HOURS);
    let (cache, whole) = (root.0.join("cache"), root.0.join("whole"));
    let every = recorder_forms::cache::all_group_names();
    let forms: Vec<String> = every.iter().filter(|name| !name.contains('?')).take(3).cloned().collect();
    let [ready, other, page] = &forms[..] else { panic!("there are three forms to work out: {forms:?}") };
    let derived = |cache: &Path, wanted: Option<&String>, opened: Option<Arc<Recorded>>| {
        let shown = Arc::new(Mutex::new(Vec::<(bool, Vec<String>)>::new()));
        let sink = Arc::clone(&shown);
        let control = OpenControl {
            wanted_groups: wanted.map(|name| [name.clone()].into()),
            cache_root: Some(cache.to_owned()),
            demand: Arc::new(Demand::of([page.clone()].into())),
            on_shard_ready: Some(Arc::new(move |path: PathBuf, groups: Vec<String>| sink.lock().unwrap().push((path.extension().is_some_and(|kind| kind == "form"), groups)))),
            ..OpenControl::default()
        };
        assert!(matches!(refresh(&recording, Threads::Global, &control, || {}, opened), Ok(Refreshed::Updated { .. })));
        let shown = shown.lock().unwrap().clone();
        shown
    };
    derived(&whole, None, None);

    let opened = Arc::new(open_immediate(&recording, Threads::Global, Some(&cache)).unwrap().recorded);
    derived(&cache, Some(ready), None);
    derived(&cache, Some(other), None);
    let made = common::files_in(&cache).into_iter().find(|path| path.extension().is_some_and(|kind| kind == "form")).unwrap();
    let mut ended = std::process::Command::new(common::battleplan()).arg("--help").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    ended.wait().unwrap();
    let bytes = std::fs::read(&made).unwrap();
    std::fs::write(made.with_file_name(format!("{:032x}.form.{}.0.tmp", 7, ended.id())), &bytes[..bytes.len() / 2]).unwrap();

    let shown = derived(&cache, None, Some(opened));
    let groups = |shown: &[(bool, Vec<String>)]| -> BTreeSet<String> { shown.iter().flat_map(|(_, groups)| groups).cloned().collect() };
    let kept = shown.iter().take_while(|(kept, _)| *kept).count();
    assert_eq!(groups(&shown[..kept]), BTreeSet::from([ready.clone(), other.clone()]), "what became ready after the campaign was opened is shown at once");
    assert_eq!(groups(&shown[kept..]), every.iter().filter(|name| *name != ready && *name != other).cloned().collect(), "and only the rest is made");
    assert!(common::files_in(&cache).iter().all(|path| path.extension().is_none_or(|kind| kind != "tmp")), "what the ended pass left half-written is cleared away");

    let answers = |cache: &Path| -> BTreeMap<String, String> {
        let (opened, reader) = app_details::io::open_watched_immediate_in(&recording, &Default::default(), Some(cache), || Ok(())).unwrap();
        let live = reader.native().live(opened.branches[0].id).unwrap();
        let instances = recorder_forms::decl::written().filter(|(decl, _)| decl.not_live.is_none()).flat_map(|(_, dataset)| recorder_forms::instances(dataset.descriptor()));
        instances
            .map(|instance| {
                let answer = live.answer(&[Ask { instance: instance.clone(), at: live.at(HOURS - 1) }], &Generation::new(0)).remove(0);
                let rows = answer.map(|answer| answer.state.table.rows().iter().map(|row| format!("{} {:?}", row.key.as_str(), row.cells)).collect::<Vec<_>>());
                (instance.to_string(), format!("{rows:?}"))
            })
            .collect()
    };
    let (expected, actual) = (answers(&whole), answers(&cache));
    let differ: Vec<_> = expected.iter().filter(|(name, rows)| actual.get(*name) != Some(rows)).map(|(name, _)| name).collect();
    assert!(expected.len() >= LEAST_VALUED && differ.is_empty(), "a campaign worked out in pieces answers as one worked out in one go, and these differ: {differ:?}");
}

struct PlayedCampaign {
    root: Folder,
    recording: PathBuf,
    forms: PathBuf,
    folder: PathBuf,
}

impl PlayedCampaign {
    fn new(name: &str) -> Self {
        app_shell::install();
        let root = Folder::new(name);
        let recording = root.recordings().join("campaign.battleplan");
        recorder::Campaign::new(&root.0).uninterrupted(&recording, 0..HOURS);
        let own = root.0.join("elsewhere");
        let forms = platform::Folders::under(&own, &own).cache().unwrap().join("viewer").join("form-cache");
        let folder = recorder_forms::local_cache::recording_dir_in(&forms, &replay::campaign::file::open_reading(&recording).unwrap(), None);
        Self { root, recording, forms, folder }
    }

    fn ahead(&self, version: &str) -> std::process::Command {
        let own = self.root.0.join("elsewhere");
        let mut command = recorder_platform::ahead::command(Path::new(&common::battleplan()), version, &self.recording);
        command.envs(platform::redirect(&own, &own));
        command
    }

    fn kept(&self) -> std::collections::BTreeSet<String> {
        recorder_forms::local_cache::cached_groups_on_disk_in(&self.forms, &replay::campaign::file::open_reading(&self.recording).unwrap(), &[])
    }

    fn hold_before_the_first_part(&self) -> std::fs::File {
        std::fs::create_dir_all(&self.folder).unwrap();
        let _ = std::fs::remove_file(self.folder.join(".bp-form-cache"));
        let held = std::fs::File::options().create(true).truncate(false).write(true).open(self.folder.join(".active")).unwrap();
        held.lock().unwrap();
        held
    }

    fn is_held(&self) -> bool {
        self.folder.join(".bp-form-cache").is_file()
    }
}

#[test]
fn working_ahead_gives_way_to_an_opening_and_leaves_an_unused_app_alone() {
    use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
    use replay::campaign::recorded::Threads;
    use std::sync::atomic::{AtomicBool, Ordering};

    let played = PlayedCampaign::new("ahead");
    let every = recorder_forms::cache::all_group_names();
    assert!(played.ahead(app_update::current_version()).status().unwrap().success());
    assert!(!played.forms.exists(), "an app that never opened a campaign here is not given one");
    std::fs::create_dir_all(&played.forms).unwrap();
    assert!(played.ahead("another version").status().unwrap().success());
    assert!(!played.folder.exists(), "another version than the recorder's does nothing");

    let held = played.hold_before_the_first_part();
    let mut working = Started(played.ahead(app_update::current_version()).spawn().unwrap());
    while !played.is_held() {
        assert!(working.0.try_wait().unwrap().is_none(), "the pass takes the campaign and comes to its first part");
        std::thread::yield_now();
    }
    let waited = AtomicBool::new(false);
    let opened = std::thread::scope(|scope| {
        let opening = scope.spawn(|| {
            let control = OpenControl { cache_root: Some(played.forms.clone()), ..OpenControl::default() };
            matches!(refresh(&played.recording, Threads::Global, &control, || waited.store(true, Ordering::Release), None), Ok(Refreshed::Updated { .. }))
        });
        assert!(working.0.wait().unwrap().success(), "the pass ends by itself for the opening, with everything still to do");
        assert!(played.kept().is_empty());
        drop(held);
        opening.join().unwrap()
    });
    assert!(waited.load(Ordering::Acquire) && opened, "the opening had to wait for the pass and then worked out the campaign itself");
    assert_eq!(played.kept(), every);

    std::fs::remove_dir_all(&played.folder).unwrap();
    assert!(played.ahead(app_update::current_version()).status().unwrap().success());
    assert_eq!(played.kept(), every, "left alone, the pass works out everything");
}

#[test]
fn a_game_that_starts_ends_the_work_ahead_and_the_next_opening_finishes_it() {
    use recorder_forms::recorded::{OpenControl, Refreshed, refresh};
    use recorder_platform::ahead::run_until;
    use replay::campaign::recorded::Threads;
    use std::collections::BTreeSet;

    let played = PlayedCampaign::new("ahead-ended");
    let first = BTreeSet::from(["wars.scoreboard".to_owned()]);
    let control = OpenControl { wanted_groups: Some(first.clone()), cache_root: Some(played.forms.clone()), ..OpenControl::default() };
    assert!(matches!(refresh(&played.recording, Threads::Global, &control, || {}, None), Ok(Refreshed::Updated { .. })));

    let held = played.hold_before_the_first_part();
    run_until(played.ahead(app_update::current_version()), &|| true).unwrap();
    assert!(!played.is_held(), "nothing begins while a game runs");
    run_until(played.ahead(app_update::current_version()), &|| played.is_held()).unwrap();
    assert!(played.is_held(), "the pass had come to its first part when the game started");
    assert!(!replay::campaign::refresh_lock::is_active(&played.recording), "the campaign can be opened at once");
    assert_eq!(played.kept(), first, "what was finished stays, and no more is made");
    drop(held);

    let (opened, made) = derived(&played.recording, &played.forms, "wars.scoreboard", false);
    assert!(matches!(opened, Ok(Refreshed::Updated { .. })));
    let every = recorder_forms::cache::all_group_names();
    assert_eq!(made.into_iter().flatten().collect::<BTreeSet<_>>(), every.difference(&first).cloned().collect(), "the next opening makes only the rest");
    assert_eq!(played.kept(), every);
}

#[test]
fn packed_log_blocks_from_one_table_keep_distinct_cached_rows() {
    use recording::{RecordingSource, source::Source};
    use recording_format::writer::{LOG_BLOCK_ROWS, cycle};
    use recording_format::{Cell, Codec, ColumnKind, FileWriter, RecordingFile, RunId, RunStart, StartReason, TableId, TableSpec};
    use std::sync::Arc;

    let run = RunId(1);
    let table = TableId::Recorded(replay_data::rows::TableId::EventFeedHistory as u16);
    let mut writer = FileWriter::create(Vec::new()).unwrap();
    let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None };
    let index = writer.begin_run(run, start).unwrap().declare(TableSpec::log(table, &[ColumnKind::Number]));
    for hour in 0..2 {
        let log = writer.run(run).unwrap().log(index).unwrap();
        for row in 0..LOG_BLOCK_ROWS {
            log.born((hour as usize * LOG_BLOCK_ROWS + row) as u128, &[Cell::number(i64::from(hour))]);
        }
        writer.end_hour(run, hour).unwrap();
    }
    writer.finish_run(run).unwrap();
    let input = RecordingFile::open(Arc::new(writer.sink().clone())).unwrap();
    let layout = cycle::Layout { codec: Codec::Zstd, budget: 8 << 20, threads: 1, chains: &[], pace: &|| true, spent: None };
    let image = cycle::layout_settled(&input, writer.settled().unwrap().from(true), &layout).unwrap();
    writer.install(image).unwrap();
    writer.settle(&[], 0).unwrap();

    let source = RecordingSource::open(Arc::new(writer.into_sink())).unwrap();
    let dir = source.recording_file().run_dir(run).unwrap();
    let blocks = &dir.table(table).unwrap().log_blocks;
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].extent, blocks[1].extent);
    assert_ne!(blocks[0].slot, blocks[1].slot);
    let boundary = LOG_BLOCK_ROWS as u64;
    for at in [boundary, boundary - 1, boundary] {
        let rows = source.log(run, table, at..at + 1).unwrap().rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].key, u128::from(at));
    }
}

#[test]
fn dictionary_backed_bytes_snapshots_keep_independent_rows_across_edits_and_seeks() {
    use recording::{At, Cell, Choices, ColumnId, Field, Generation, Keys, Limits, Reader, Scalar, TableId};
    use recording_format::{
        Cell as FormatCell, Class, ColumnKind, FileWriter, Refresh, RunId, RunStart,
        Standing, StartReason, TableId as FormatTableId, TableSpec, Value as FormatValue,
    };

    let mut writer = FileWriter::create(Vec::new()).unwrap();
    let raw_id = replay_data::rows::TableId::LexicalTokens as u16;
    let table_id = FormatTableId::Recorded(raw_id);
    let run = RunId(1);
    let tidx = writer
        .begin_run(
            run,
            RunStart {
                first: 0,
                reason: StartReason::Start,
                join: None,
                candidates: Vec::new(),
                branch: Some(1),
                loaded: None,
            },
        )
        .unwrap()
        .declare(TableSpec::state(table_id, Refresh::Hourly, false, &[(ColumnKind::Bytes, Class::Hourly)]));
    let mut ords = Vec::new();
    {
        let table = writer.run(run).unwrap().state(tidx).unwrap();
        let seed: &[u8] = b"aaaaaaaa";
        for k in 0..8u128 {
            let ord = table.born(k);
            ords.push(ord);
            table.set(ord, 0, FormatCell::Value(FormatValue::Bytes(seed)));
        }
        table.standing(Standing::Complete);
    }
    writer.end_hour(run, 0).unwrap();

    let edits: &[(i32, &[(usize, &[u8])])] = &[
        (1, &[(1, b"bbbbbbbb")]),
        (2, &[(1, b"ccc"), (2, b"")]),
        (3, &[(1, b"dddddddddd"), (0, b"eeeeaaaa")]),
        (4, &[(3, b"ffffffff"), (1, b"gggg")]),
    ];
    for &(hour, pairs) in edits {
        let table = writer.run(run).unwrap().state(tidx).unwrap();
        for &(idx, val) in pairs {
            table.set(ords[idx], 0, FormatCell::Value(FormatValue::Bytes(val)));
        }
        table.standing(Standing::Complete);
        writer.end_hour(run, hour).unwrap();
    }
    writer.finish_run(run).unwrap();

    let expected: [&[&[u8]]; 5] = [
        &[b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa"],
        &[b"aaaaaaaa", b"bbbbbbbb", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa"],
        &[b"aaaaaaaa", b"ccc", b"", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa"],
        &[b"eeeeaaaa", b"dddddddddd", b"", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa"],
        &[b"eeeeaaaa", b"gggg", b"", b"ffffffff", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa", b"aaaaaaaa"],
    ];

    let read_file: std::sync::Arc<dyn recording::ReadAt + Send + Sync> = std::sync::Arc::new(writer.into_sink());
    let reader = Reader::open(read_file, Limits::ASSIGNED).unwrap();
    let line = reader.line(1, &Choices::default()).unwrap();
    let col = ColumnId { table: TableId::Recorded(raw_id), field: Field::Value(0) };
    let gen_id = Generation::new(1);

    for &hour in &[0, 1, 2, 3, 4, 2, 0, 4, 1, 3, 0] {
        let at = At { revision: reader.revision(), line: line.id, hour };
        let mut batch = reader.batch(&gen_id);
        let slot = batch.column(&at, col, Keys::All);
        let mut answers = batch.run(None);
        let col_at = answers.take(slot).unwrap();
        for (ord, &want) in expected[hour as usize].iter().enumerate() {
            match col_at.values.at(ord as u32) {
                Cell::Value(Scalar::Bytes(got)) => assert_eq!(&*got, want, "hour {hour} ordinal {ord}"),
                other => panic!("hour {hour} ordinal {ord}: expected Bytes({want:?}), got {other:?}"),
            }
        }
    }
}

struct Started(std::process::Child);

impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Game {
    process: Started,
    _only_one: std::fs::File,
}

fn a_process_named_as_the_game(root: &Folder) -> Game {
    let only_one = std::fs::File::create(std::env::temp_dir().join("bp-lifecycle-only-one-game.lock")).unwrap();
    only_one.lock().unwrap();
    let game = root.0.join("game").join("hoi4.exe");
    let system = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows names its folder")).join("System32");
    std::fs::copy(system.join("PING.EXE"), &game).unwrap();
    let process = Started(std::process::Command::new(&game).args(["-n", "600", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap());
    Game { process, _only_one: only_one }
}

fn a_recorder_with_the_collector(root: &Folder, collector: &[u8]) -> (Started, Said) {
    let beside = root.0.join("recorder");
    std::fs::create_dir_all(&beside).unwrap();
    let built = std::env::var_os("BATTLEPLAN_RECORDER_DIR").filter(|folder| !folder.is_empty()).map_or_else(|| Path::new(&common::battleplan()).parent().unwrap().to_path_buf(), PathBuf::from);
    std::fs::copy(built.join("battleplan-recorder.exe"), beside.join("battleplan-recorder.exe")).unwrap();
    std::fs::write(beside.join("collector.dll"), collector).unwrap();
    let (said, says) = std::io::pipe().unwrap();
    let mut command = recorder::command(&root.0);
    command
        .args(["dev", "record", "--once", "--out"])
        .arg(root.recordings())
        .arg("--user-dir")
        .arg(root.0.join("game").join("user"))
        .env("BATTLEPLAN_RECORDER_DIR", &beside)
        .env("BATTLEPLAN_CACHE", root.0.join("cache"))
        .stdout(says.try_clone().unwrap())
        .stderr(says);
    (Started(command.spawn().unwrap()), Said::of(said))
}

enum Heard {
    Line(String),
    Ended,
    TooLong,
}

struct Said {
    all: String,
    heard: std::sync::mpsc::Receiver<Heard>,
    _goes_on: std::sync::mpsc::Sender<()>,
}

fn unless_done_in_time(late: impl FnOnce() + Send + 'static) -> std::sync::mpsc::Sender<()> {
    const TOO_LONG: std::time::Duration = std::time::Duration::from_secs(180);
    let (goes_on, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if ended.recv_timeout(TOO_LONG) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            late();
        }
    });
    goes_on
}

impl Said {
    fn of(says: std::io::PipeReader) -> Self {
        let (tell, heard) = std::sync::mpsc::channel();
        let late = tell.clone();
        let goes_on = unless_done_in_time(move || {
            let _ = late.send(Heard::TooLong);
        });
        std::thread::spawn(move || {
            let mut lines = std::io::BufReader::new(says);
            let mut line = String::new();
            while std::io::BufRead::read_line(&mut lines, &mut line).is_ok_and(|read| read > 0) {
                let _ = tell.send(Heard::Line(std::mem::take(&mut line)));
            }
            let _ = tell.send(Heard::Ended);
        });
        Self { all: String::new(), heard, _goes_on: goes_on }
    }

    fn next(&mut self) -> Option<String> {
        match self.heard.recv() {
            Ok(Heard::Line(line)) => {
                self.all.push_str(&line);
                Some(line)
            }
            Ok(Heard::TooLong) => panic!("the recorder took too long:\n{}", self.all),
            Ok(Heard::Ended) | Err(_) => None,
        }
    }

    fn until(&mut self, wanted: &str) -> String {
        while let Some(line) = self.next() {
            if line.contains(wanted) {
                return line;
            }
        }
        panic!("the recorder ended before it said {wanted:?}:\n{}", self.all)
    }

    fn to_the_end(&mut self) -> String {
        std::iter::from_fn(|| self.next()).collect()
    }
}

fn a_module_that_does_nothing() -> Vec<u8> {
    let system = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows names its folder")).join("System32");
    std::fs::read(system.join("version.dll")).unwrap()
}

struct PlayedCollector<'a> {
    game: &'a recorder_platform::windows::Process,
    session: PathBuf,
    config: serde_json::Value,
    start: replay_recording::identity::SessionStart,
}

impl<'a> PlayedCollector<'a> {
    fn loaded_next(output: &Path, known: &mut Vec<PathBuf>, game: &'a recorder_platform::windows::Process, said: &mut Said) -> Self {
        use replay_recording::identity::IdentityCodec;
        said.until("connecting now");
        let (session, config) = appears_in(output, || {
            let folders = std::fs::read_dir(output.join("sessions")).into_iter().flatten().map(|entry| entry.unwrap().path());
            folders.filter(|folder| !known.contains(folder)).find_map(|session| {
                let config = std::fs::read(session.join("bin").join("collector.json")).ok()?;
                Some((session, serde_json::from_slice::<serde_json::Value>(&config).ok()?))
            })
        });
        known.push(session.clone());
        let bytes: Vec<u8> = serde_json::from_value(config["session_start"].clone()).unwrap();
        let start = replay_recording::identity::SessionStart::decode(&mut replay_data::codec::Decoder::new(&bytes)).unwrap();
        let played = Self { game, session, config, start };
        played.says("recording");
        played.signals("ready_event");
        said.until("Recording process");
        played
    }

    fn says(&self, state: &str) {
        let status = serde_json::json!({ "session": self.start.id, "state": state, "drain_complete": state == "detached" });
        std::fs::write(self.session.join("status.json"), status.to_string()).unwrap();
    }

    fn signals(&self, event: &str) {
        recorder_platform::windows::Event::open(self.config[event].as_str().unwrap()).unwrap().set().unwrap();
    }

    fn refuses(self, campaign: &str) -> PathBuf {
        let refused = serde_json::json!({ "campaign": campaign, "reason": "its numbers are damaged", "new_file": true });
        std::fs::write(self.session.join(replay_data::witness::NOT_CONTINUED_FILE_NAME), refused.to_string()).unwrap();
        self.leaves()
    }

    fn leaves(self) -> PathBuf {
        use windows_sys::Win32::System::{
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Threading::CreateRemoteThread,
        };
        self.says("detached");
        let module = self.game.module_in_use("collector.dll", 0).unwrap();
        let kernel = recorder_platform::windows::wide("kernel32.dll".as_ref());
        let thread = unsafe {
            let free = GetProcAddress(GetModuleHandleW(kernel.as_ptr()), c"FreeLibrary".as_ptr().cast()).unwrap();
            let free = std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(*mut std::ffi::c_void) -> u32>(free);
            CreateRemoteThread(self.game.handle.0, std::ptr::null(), 0, Some(free), module as *const std::ffi::c_void, 0, std::ptr::null_mut())
        };
        assert_eq!(recorder_platform::windows::Handle::new(thread).unwrap().wait(10_000), Ok(true));
        assert_eq!(self.game.has_module(&self.session.join("bin").join("collector.dll")), Ok(false));
        self.signals("done_event");
        self.session
    }

    fn records_into(&self) -> PathBuf {
        PathBuf::from(self.config["replay_dir"].as_str().unwrap()).canonicalize().unwrap()
    }
}

fn cleared_away(session: &Path) -> bool {
    std::fs::read(session.join("completed.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|completed| completed["cleanup_pending"] != true)
}

fn appears_in<T>(folder: &Path, mut look: impl FnMut() -> Option<T>) -> T {
    use windows_sys::Win32::{
        Foundation::{INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
        Storage::FileSystem::{FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification},
        System::Threading::WaitForSingleObject,
    };
    let watched = recorder_platform::windows::wide(folder.as_os_str());
    let changes = unsafe { FindFirstChangeNotificationW(watched.as_ptr(), 1, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE) };
    assert_ne!(changes, INVALID_HANDLE_VALUE);
    let late = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _goes_on = unless_done_in_time({
        let late = std::sync::Arc::clone(&late);
        move || late.store(true, std::sync::atomic::Ordering::Release)
    });
    loop {
        if let Some(found) = look() {
            unsafe { FindCloseChangeNotification(changes) };
            return found;
        }
        assert!(!late.load(std::sync::atomic::Ordering::Acquire), "{} keeps changing, but what is looked for doesn't appear", folder.display());
        assert_eq!(unsafe { WaitForSingleObject(changes, 60_000) }, WAIT_OBJECT_0, "nothing changed in {} for a minute", folder.display());
        assert_ne!(unsafe { FindNextChangeNotification(changes) }, 0);
    }
}

#[test]
fn a_recording_that_cannot_start_saves_the_hours_of_an_earlier_try_keeps_trying_and_leaves_nothing_behind() {
    const COLLECTOR: usize = 8 << 20;
    app_shell::install();
    let root = Folder::new("keeps-trying");
    let output = root.recordings();
    let campaign = recorder::Campaign::new(&root.0);
    let mut game = a_process_named_as_the_game(&root);
    let process = recorder_platform::windows::Process::open(game.process.0.id(), false).unwrap();
    let this_game = Some((process.pid, process.start_time));
    let paused = campaign.spool_in(&output, "session-0", 0..0, false, this_game);
    std::fs::write(paused.join("bin").join("collector.dll"), vec![7; COLLECTOR]).unwrap();
    recorder_replay::replay_io::begin_admissions(&paused, &output, false).unwrap_or_else(|why| panic!("{why}"));
    let earlier = campaign.spool_in(&output, "session-1", 0..HOURS, true, this_game);
    std::fs::write(earlier.join("bin").join("collector.dll"), b"no longer in the game").unwrap();
    recorder_replay::replay_io::begin_admissions(&earlier, &output, false).unwrap_or_else(|why| panic!("{why}"));

    let (mut recorder, mut said) = a_recorder_with_the_collector(&root, &vec![7; COLLECTOR]);
    said.until("Verifying game");
    assert!(earlier.join("completed.json").is_file(), "the earlier try is ended before the next one goes on");
    assert!(paused.join("completed.json").is_file() && !paused.join("bin").exists(), "a try that failed while the game was paused holds no hour, so it bars nothing and leaves nothing");

    for (tried, wait) in ["in 5 s", "in 10 s", "in 20 s"].into_iter().enumerate() {
        let line = said.until("Trying again");
        assert!(line.contains(wait) && line.contains("collector module is absent"), "try {tried} failed after the collector was copied, and says when the next one comes: {line}");
        let tries: Vec<PathBuf> = std::fs::read_dir(output.join("sessions")).unwrap().map(|entry| entry.unwrap().path()).filter(|folder| *folder != earlier && *folder != paused).collect();
        assert_eq!(tries.len(), tried + 1, "each try had a session of its own: {tries:?}");
        let left: u64 = tries.iter().flat_map(|folder| common::files_in(folder)).map(|file| file.metadata().unwrap().len()).sum();
        assert!(left < COLLECTOR as u64 / 100, "{} failed tries left {left} bytes behind", tried + 1);
    }

    game.process.0.kill().unwrap();
    let rest = said.to_the_end();
    assert!(!recorder.0.wait().unwrap().success(), "a recorder that recorded nothing of its one game says so: {rest}");
    assert!(!rest.contains("Trying again"), "nothing is tried once the game has ended: {rest}");

    let saved = recorder_replay::replay_io::locate(&output, recorder::CAMPAIGN).unwrap_or_else(|why| panic!("{why}")).expect("the earlier try's hours are in a recording");
    let span = {
        let _serial = common::recording_readers();
        Recorded::open_newest(&saved).expect("the earlier try's recording opens").hour_span()
    };
    assert_eq!(span, Some((0, HOURS - 1)), "every hour of the earlier try is kept, though it failed before anyone decided on its campaign");
}

#[test]
fn hours_nobody_decided_on_stay_in_their_session_even_when_dev_finalize_is_asked_to_save_them() {
    use replay_settings::recorder_settings::{NextLoad, RecorderSettings};
    app_shell::install();
    let root = Folder::new("belong-elsewhere");
    let output = root.recordings();
    let campaign = recorder::Campaign::new(&root.0);
    let old = output.join("Zedland.battleplan");
    campaign.uninterrupted(&old, 0..HOURS);
    let elsewhere = root.0.join("elsewhere");
    let settings = RecorderSettings::path_in(&platform::Folders::under(&elsewhere, &elsewhere)).unwrap();
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    drop(RecorderSettings::update_at(&settings, |settings| settings.campaigns.entry(recorder::CAMPAIGN.to_owned()).or_default().next = NextLoad::NewFile).unwrap());

    let mut game = a_process_named_as_the_game(&root);
    let process = recorder_platform::windows::Process::open(game.process.0.id(), false).unwrap();
    let session = campaign.spool_in(&output, "session-1", HOURS..2 * HOURS, true, Some((process.pid, process.start_time)));
    std::fs::write(session.join("bin").join("collector.dll"), b"no longer in the game").unwrap();
    recorder_replay::replay_io::begin_admissions(&session, &output, false).unwrap_or_else(|why| panic!("{why}"));
    let held = |folder: &Path| -> Vec<(PathBuf, Vec<u8>)> { common::files_in(folder).into_iter().map(|file| (file.clone(), std::fs::read(file).unwrap())).collect() };
    let (journal, recording) = (held(&session.join(recorder::CAMPAIGN)), std::fs::read(&old).unwrap());
    let (_recorder, mut said) = a_recorder_with_the_collector(&root, &vec![7; 1 << 20]);
    said.until("Verifying game");

    assert!(said.all.contains("nothing is decided about this session"), "{}", said.all);
    game.process.0.kill().unwrap();
    said.to_the_end();

    let another = root.0.join("another");
    let begun = replay_settings::publication::unsaved_path(&another, recorder::CAMPAIGN);
    std::fs::create_dir_all(begun.parent().unwrap()).unwrap();
    std::fs::write(&begun, &recording[..recording_format::header::HEADER_BYTES]).unwrap();
    let finalize_refuses = |out: &Path, why: &str| {
        let ran = recorder::command(&root.0).args(["dev", "finalize"]).arg(&session).arg("--out").arg(out).output().unwrap();
        let reply = recorder::envelope(&ran);
        assert!(reply["ok"] == false && reply["error"].to_string().contains(why), "{reply}");
    };
    finalize_refuses(&another, "Use that folder as --out");
    finalize_refuses(&output, "nothing is decided about this session");
    assert_eq!(RecorderSettings::load_from(&settings).unwrap().campaigns[recorder::CAMPAIGN].next, NextLoad::NewFile, "New File is still asked for");
    drop(RecorderSettings::update_at(&settings, |settings| settings.campaigns.clear()).unwrap());
    finalize_refuses(&output, "Start BattlePlan Recorder");
    assert_eq!(std::fs::read(&begun).unwrap(), recording[..recording_format::header::HEADER_BYTES], "a recording that was begun elsewhere is left alone");
    assert_eq!(held(&session.join(recorder::CAMPAIGN)), journal, "the journal is the same byte for byte");
    assert!(!session.join("completed.json").exists());
    assert_eq!(std::fs::read(&old).unwrap(), recording);
    assert_eq!(recovery::published(&output), [old], "the hours go into no recording");
}

#[test]
fn a_second_copy_of_a_module_is_never_taken_for_the_one_in_use() {
    use windows_sys::Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{LOAD_LIBRARY_AS_IMAGE_RESOURCE, LoadLibraryExW, LoadLibraryW},
    };
    const NAME: &str = "bp-mapped-twice.dll";
    let root = Folder::new("loaded-twice");
    let system = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows names its folder")).join("System32");
    let copy = |folder: &str| {
        let folder = root.0.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(system.join("version.dll"), folder.join(NAME)).unwrap();
        folder.join(NAME).to_str().unwrap().encode_utf16().chain([0]).collect::<Vec<_>>()
    };
    let (used, resource, another) = (copy("used"), copy("resource"), copy("another"));
    let this = recorder_platform::windows::Process::open(std::process::id(), false).unwrap();
    let mapped = || this.images().unwrap().modules.iter().filter(|image| image.path.file_name().is_some_and(|name| name == NAME)).count();
    assert!(this.module_in_use(NAME, 0).is_err(), "nothing of that name is loaded yet");
    let resource = unsafe { LoadLibraryExW(resource.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_AS_IMAGE_RESOURCE) };
    assert!(!resource.is_null() && mapped() == 1);
    assert!(this.module_in_use(NAME, 0).is_err(), "a copy that is only mapped is not in use");
    let used = unsafe { LoadLibraryW(used.as_ptr()) };
    let here = used as usize;
    assert!(here != 0 && mapped() == 2);
    assert_eq!(this.module_in_use(NAME, 0), Ok(here), "the only one that is loaded is the one in use");
    let another = unsafe { LoadLibraryW(another.as_ptr()) };
    assert!(!another.is_null() && another != used && mapped() == 3);
    assert_eq!(this.module_in_use(NAME, here), Ok(here), "of two that are loaded, the one where it is known to be");
    assert!(this.module_in_use(NAME, 0).is_err(), "with two that are loaded and neither where it is known to be, none is taken");
    for module in [another, used, resource] {
        unsafe { FreeLibrary(module) };
    }
}

#[test]
fn a_campaign_refused_in_the_game_goes_on_by_itself_in_one_new_file_at_every_later_start_too() {
    app_shell::install();
    let root = Folder::new("refused-late");
    let output = root.recordings();
    let campaign = recorder::Campaign::new(&root.0);
    let old = output.join("Zedland.battleplan");
    campaign.uninterrupted(&old, 0..HOURS);
    let before = std::fs::read(&old).unwrap();
    let beside = |number: u32| output.join(format!("{} ({number})", recorder::CAMPAIGN));
    let mut known = Vec::new();
    for (start, hours) in [(1, HOURS..2 * HOURS), (2, 2 * HOURS..3 * HOURS)] {
        let last = hours.end - 1;
        let game = a_process_named_as_the_game(&root);
        let process = recorder_platform::windows::Process::open(game.process.0.id(), true).unwrap();
        let (mut recorder, mut said) = a_recorder_with_the_collector(&root, &a_module_that_does_nothing());
        let first = PlayedCollector::loaded_next(&output, &mut known, &process, &mut said);
        assert_eq!(first.records_into(), output.canonicalize().unwrap(), "no campaign is known yet, so the recorder starts in the root");
        let refused = first.refuses(recorder::CAMPAIGN);
        let second = PlayedCollector::loaded_next(&output, &mut known, &process, &mut said);
        assert!(!said.all.contains("Trying again"), "the refusal is no failed try: {}", said.all);
        assert_eq!(second.records_into(), beside(2).canonicalize().unwrap_or_default(), "start {start}: {}", said.all);
        assert!(cleared_away(&refused) && !refused.join("bin").exists(), "a session that recorded nothing leaves nothing but its record");
        campaign.journal(&second.session, start, hours, &second.start);
        second.leaves();
        said.to_the_end();
        assert!(recorder.0.wait().unwrap().success(), "{}", said.all);
        assert_eq!(said.all.matches("can't be continued").count(), usize::from(start == 1), "it is said once and never again: {}", said.all);
        let span = {
            let _serial = common::recording_readers();
            Recorded::open_path(&the_one_published(&beside(2))).expect("the new file opens at its saved revision").hour_span()
        };
        assert_eq!(span, Some((HOURS, last)), "every session of the campaign is in the one new file: {}", said.all);
        Session::taken_up(output.clone(), refused, true).saved_at(last, usize::MAX);
        assert_eq!(recovery::published(&output), std::slice::from_ref(&old), "a game save in the session that refused it doesn't rename the earlier recording");
    }
    let goes_on = root.0.join("goes on");
    std::fs::create_dir_all(&goes_on).unwrap();
    std::fs::copy(&old, goes_on.join(named(&old))).unwrap();
    let session = goes_on.join("sessions").join("session-2");
    campaign.go_on_in_another_journal(&session, HOURS..2 * HOURS);
    Session::taken_up(goes_on.clone(), session, true).saved_at(2 * HOURS - 1, usize::MAX);
    assert_ne!(named(&the_one_published(&goes_on)), named(&old), "the same save renames it in a session that goes on in it");
    assert!(!beside(3).exists(), "a healthy new file is not left for another one");
    assert_eq!(std::fs::read(&old).unwrap(), before, "the earlier recording is the same byte for byte");
    assert_eq!(recovery::published(&output), [old], "and it is where it was");
}

#[test]
fn after_a_refusal_auto_save_leaves_a_recording_alone_that_the_session_has_no_hours_of() {
    use ::recorder::controller;
    use recorder_platform::windows;
    const RECORDS: &str = "BATTLEPLAN_RECORDS_A_REFUSED_CAMPAIGN";
    app_shell::install();
    if let Some(root) = std::env::var_os(RECORDS).map(PathBuf::from) {
        let output = root.join("recordings");
        let controller::Discovery::One(game) = controller::choose_game(&windows::game_processes().unwrap()) else {
            panic!("the game runs once");
        };
        let game = controller::open_game(&game).unwrap().expect("the game still runs");
        let recording = controller::Recording {
            output: &output,
            target: &output,
            user: &root.join("game").join("user"),
            admit: &|_, _| Ok(()),
            first_asked_for: true,
            loaded: &|| Some((recorder::CAMPAIGN.to_owned(), 1)),
            opening: Some((recorder::CAMPAIGN, 1)),
            auto_save: &|| true,
            names_wanted: &|| false,
        };
        let unloads = |stage: controller::Stage<'_>| {
            if let controller::Stage::Unloading(observation) = stage {
                observation.finish().unwrap();
            }
        };
        let outcome = controller::record(game, &recording, &controller::Control::new(), &unloads).unwrap();
        assert!(outcome.not_continued.is_some_and(|refused| refused.new_file));
        assert_eq!(outcome.replays, Vec::<PathBuf>::new(), "the session recorded nothing, so it saves nothing");
        return;
    }
    let root = Folder::new("refused-auto-save");
    let output = root.recordings();
    let campaign = recorder::Campaign::new(&root.0);
    let mut known = vec![campaign.spool(&output, 0..HOURS, true)];
    let game = a_process_named_as_the_game(&root);
    let process = windows::Process::open(game.process.0.id(), true).unwrap();
    let beside = root.0.join("recorder");
    std::fs::create_dir_all(&beside).unwrap();
    std::fs::write(beside.join("collector.dll"), a_module_that_does_nothing()).unwrap();
    let (this, there) = (std::env::current_exe().unwrap(), beside.join("records.exe"));
    std::fs::hard_link(&this, &there).or_else(|_| std::fs::copy(&this, &there).map(|_| ())).unwrap();
    let mut command = std::process::Command::new(&there);
    recorder::apart(&mut command, &root.0);
    let name = std::thread::current().name().unwrap().to_owned();
    let (said, says) = std::io::pipe().unwrap();
    command.args(["--exact", &name, "--nocapture"]).env(RECORDS, &root.0).stdout(says.try_clone().unwrap()).stderr(says);
    let mut records = Started(command.spawn().unwrap());
    drop(command);

    let mut said = Said::of(said);
    let collector = PlayedCollector::loaded_next(&output, &mut known, &process, &mut said);
    let locate = || recorder_replay::replay_io::locate(&output, recorder::CAMPAIGN).unwrap_or_else(|why| panic!("{why}")).expect("the hours of the earlier session wait to be saved");
    let waiting = locate();
    let before = std::fs::read(&waiting).unwrap();
    collector.refuses("the campaign loaded before this one");
    said.to_the_end();
    assert!(records.0.wait().unwrap().success(), "{}", said.all);
    assert_eq!(locate(), waiting, "Auto Save neither moves nor names it");
    assert_eq!(std::fs::read(&waiting).unwrap(), before, "and adds nothing to it");
}

#[test]
fn the_recorder_finds_a_module_in_a_process_that_loads_and_frees_others_without_pause() {
    use recorder_platform::windows::Process;
    use windows_sys::Win32::{Foundation::FreeLibrary, System::LibraryLoader::LoadLibraryW};
    const STAND_IN: &str = "BATTLEPLAN_LOADS_AND_FREES_MODULES";
    if std::env::var_os(STAND_IN).is_some() {
        let names = ["winhttp.dll", "dbghelp.dll", "msi.dll", "wininet.dll"].map(|name| name.encode_utf16().chain([0]).collect::<Vec<_>>());
        println!("loading");
        loop {
            let loaded = names.each_ref().map(|name| unsafe { LoadLibraryW(name.as_ptr()) });
            for module in loaded {
                unsafe { FreeLibrary(module) };
            }
        }
    }
    let executable = std::env::current_exe().unwrap();
    let mut stand_in = Started(
        std::process::Command::new(&executable)
            .args(["--exact", "recording_lifecycle::the_recorder_finds_a_module_in_a_process_that_loads_and_frees_others_without_pause", "--nocapture"])
            .env(STAND_IN, "1")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut said = std::io::BufReader::new(stand_in.0.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("loading") {
        line.clear();
        assert_ne!(std::io::BufRead::read_line(&mut said, &mut line).unwrap(), 0, "the stand-in ended before it loaded anything");
    }
    let process = Process::open(stand_in.0.id(), false).unwrap();
    let base = process.image_base().unwrap();
    let folder = Folder::new("modules");
    let absent = folder.0.join("collector.dll");
    std::fs::write(&absent, b"never loaded").unwrap();
    let mut counts = std::collections::BTreeSet::new();
    for asked in 0..500 {
        assert_eq!(process.has_module(&executable), Ok(true), "after {asked} answers");
        assert_eq!(process.has_module(&absent), Ok(false), "after {asked} answers");
        let images = process.images().unwrap().modules;
        assert!(images.iter().any(|image| image.base == base && image.path.file_name() == executable.file_name()), "after {asked} answers");
        counts.insert(images.len());
    }
    assert!(counts.len() > 1, "the stand-in's modules never changed while they were read, which proves nothing");
}
