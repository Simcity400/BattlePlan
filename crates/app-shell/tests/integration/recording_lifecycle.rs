use crate::common::{self, recorder, recovery};

use std::cell::Cell;
use std::path::{Path, PathBuf};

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
    let mut derive = |opened: Option<&Recorded>| {
        let control = OpenControl { wanted_groups: Some(groups.by_ref().take(1).collect()), cache_root: Some(root.0.join("open-cache")), ..OpenControl::default() };
        match recorder_forms::recorded::refresh(&recording, Threads::Global, &control, || {}, opened).unwrap() {
            Refreshed::Updated { viewed, .. } => viewed.recorded,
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
    assert_eq!(derive(Some(&open)).reader().overlay_files().len(), 2, "and derives the rest from the tightened recording");

    let actual = recovery::answers(&root.0, &recording, &datasets, (0, HOURS - 1));
    assert!(recovery::valued(&expected) >= LEAST_VALUED);
    let differ = recovery::differences(&expected, &actual, &root.0.join("answers"));
    assert!(differ.is_empty(), "the tightened recording does not answer as it did before. {differ}");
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
    assert_eq!(app_shell::io::list_cached(&root.recordings(), false, &lists).unwrap().len(), 1);
    assert!(!cut_off_list.exists(), "and so does the saved library list");
    assert_eq!(within(&lists).len(), 1, "which leaves nothing beside itself");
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
