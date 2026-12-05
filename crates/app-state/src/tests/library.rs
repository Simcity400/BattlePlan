use std::path::PathBuf;

use crate::check::{token, Explore};
use crate::library::{Edits, EditsEffect, EditsEvent, Entry, Finished, Flags, Job, Library, LibraryEffect, LibraryEvent, Listing, Task, Then};
use crate::machine::{Ignored, Machine, Outcome};
use crate::session::RecordingId;

fn folder(n: u32) -> PathBuf {
    PathBuf::from(format!("recordings-{}", n % 2))
}

fn entries(n: u32) -> Vec<Entry> {
    (0..n % 3).map(|at| Entry { id: RecordingId(format!("r{at}")), path: PathBuf::from(format!("r{at}.battleplan")), name: format!("R{at}"), unread: None }).collect()
}

#[test]
fn the_library_keeps_its_invariants_and_never_sticks() {
    Explore::<Library> {
        seed: 0x11b2_a2e7,
        cases: 384,
        start: Library::default,
        decode: |library, choice, pick| match choice % 6 {
            0 if pick % 5 == 0 => LibraryEvent::Clear,
            0 => LibraryEvent::SetFolder(folder(pick)),
            1 => LibraryEvent::Refresh,
            2 => LibraryEvent::Retry,
            3 | 4 => LibraryEvent::Listed { token: token(&library.awaiting(), pick), entries: entries(pick) },
            _ => LibraryEvent::NotListed { token: token(&library.awaiting(), pick), why: "Access is denied.".into() },
        },
        users: |_| vec![LibraryEvent::Retry, LibraryEvent::Refresh],
        holds: |library| assert_eq!(library.awaiting().is_empty(), !matches!(library.state(), Listing::Reading { .. })),
    }
    .run();
}

#[test]
fn f9_a_refresh_during_a_read_is_queued_and_runs_when_the_read_ends() {
    let mut library = Library::default();
    let first = library.step(LibraryEvent::SetFolder(folder(0))).effects();
    let [LibraryEffect::List { token, .. }] = first[..] else { panic!("{first:?}") };
    assert_eq!(library.step(LibraryEvent::Refresh), Outcome::none());
    assert!(matches!(library.state(), Listing::Reading { then: Then::Again, .. }));
    assert_eq!(library.step(LibraryEvent::Refresh), Outcome::Ignored(Ignored::Unchanged));
    let again = library.step(LibraryEvent::Listed { token, entries: entries(2) }).effects();
    let [LibraryEffect::List { token: second, .. }] = again[..] else { panic!("the queued refresh did not run: {again:?}") };
    assert_ne!(second, token);
    assert_eq!(library.entries(), entries(2), "the listing stays shown while the queued read runs");
    library.step(LibraryEvent::NotListed { token: second, why: "gone".into() });
    assert!(matches!(library.state(), Listing::Failed { entries: e, .. } if *e == entries(2)));
}

#[test]
fn choosing_another_folder_mid_read_supersedes_the_old_read() {
    let mut library = Library::default();
    let first = library.step(LibraryEvent::SetFolder(folder(0))).effects();
    let [LibraryEffect::List { token: old, .. }] = first[..] else { panic!() };
    library.step(LibraryEvent::SetFolder(folder(1)));
    assert_eq!(library.step(LibraryEvent::Listed { token: old, entries: entries(1) }), Outcome::Ignored(Ignored::Stale));
    assert!(matches!(library.state(), Listing::Reading { folder: f, .. } if *f == folder(1)));
}

#[test]
fn a_file_that_cannot_be_read_is_listed_apart_by_name_and_never_hides_the_readable_ones() {
    let mut library = Library::default();
    let first = library.step(LibraryEvent::SetFolder(folder(0))).effects();
    let [LibraryEffect::List { token, .. }] = first[..] else { panic!("{first:?}") };
    let broken = Entry { id: RecordingId(String::new()), path: PathBuf::from("broken.battleplan"), name: "broken".into(), unread: Some("Not an H4COLUMN recording".into()) };
    let mut listed = entries(2);
    listed.insert(0, broken.clone());
    library.step(LibraryEvent::Listed { token, entries: listed });
    assert_eq!(library.entries(), entries(2), "every readable recording is listed");
    assert_eq!(library.unread(), std::slice::from_ref(&broken), "the unreadable file is named with its reason, apart from them");
    let [LibraryEffect::List { token, .. }] = library.step(LibraryEvent::Refresh).effects()[..] else { panic!() };
    library.step(LibraryEvent::Listed { token, entries: entries(2) });
    assert!(library.unread().is_empty(), "a scan that reads every file names none");
    let [LibraryEffect::List { token, .. }] = library.step(LibraryEvent::Refresh).effects()[..] else { panic!() };
    library.step(LibraryEvent::Listed { token, entries: vec![broken] });
    library.step(LibraryEvent::SetFolder(folder(1)));
    assert!(library.unread().is_empty(), "another folder names nothing of the last one");
}

fn a_job(pick: u32) -> Job {
    match pick % 3 {
        0 => Job::Rename { recording: RecordingId("r0".into()), path: PathBuf::from("r0.battleplan"), name: format!("Name {}", pick % 4) },
        1 => Job::Flag { recording: RecordingId("r1".into()), tag: Some("GER".into()) },
        _ => Job::Flag { recording: RecordingId("r1".into()), tag: None },
    }
}

fn flags(pick: u32) -> Flags {
    (0..pick % 3).map(|at| (RecordingId(format!("r{at}")), "ENG".to_owned())).collect()
}

#[test]
fn library_edits_keep_one_job_at_a_time_and_never_stick() {
    Explore::<Edits> {
        seed: 0x3d17_e0a1,
        cases: 384,
        start: Edits::default,
        decode: |edits, choice, pick| match choice % 7 {
            0 | 1 => EditsEvent::Do(a_job(pick)),
            2 => EditsEvent::Done { token: token(&edits.awaiting(), pick), result: Ok(Finished { warning: None, flags: (pick % 2 == 0).then(|| flags(pick)) }) },
            3 if pick % 2 == 0 => EditsEvent::Done { token: token(&edits.awaiting(), pick), result: Ok(Finished { warning: Some("Windows didn’t confirm it was saved.".into()), flags: None }) },
            3 => EditsEvent::Done { token: token(&edits.awaiting(), pick), result: Err("Access is denied.".into()) },
            4 => EditsEvent::Retry,
            5 => EditsEvent::Dismiss,
            _ => EditsEvent::Loaded(flags(pick)),
        },
        users: |_| vec![EditsEvent::Dismiss],
        holds: |edits| assert_eq!(edits.awaiting().is_empty(), !edits.busy()),
    }
    .run();
}

#[test]
fn a_failed_rename_is_shown_and_retried_with_the_same_name() {
    let mut edits = Edits::default();
    let rename = Job::Rename { recording: RecordingId("r0".into()), path: PathBuf::from("r0.battleplan"), name: "Plan Z".into() };
    let [EditsEffect::Run { token, job }] = &edits.step(EditsEvent::Do(rename.clone())).effects()[..] else { panic!("a rename runs") };
    assert_eq!(*job, rename);
    assert_eq!(edits.step(EditsEvent::Do(a_job(1))), Outcome::Ignored(Ignored::NotNow), "one change at a time");
    let why = "BattlePlan Recorder is recording into this file. Rename it once the session is saved.";
    assert!(edits.step(EditsEvent::Done { token: *token, result: Err(why.into()) }).applied());
    assert_eq!(edits.task(), &Task::Failed { job: rename.clone(), why: why.into() }, "the failure is kept with the change that failed");
    assert_eq!(rename.failed(), "Couldn’t rename the recording.");
    let [EditsEffect::Run { token: again, job: retried }] = &edits.step(EditsEvent::Retry).effects()[..] else { panic!("Try again runs the change again") };
    assert_eq!(*retried, rename, "Try again repeats the same rename");
    assert_ne!(again, token);
    assert_eq!(edits.step(EditsEvent::Done { token: *token, result: Ok(Finished { warning: None, flags: None }) }), Outcome::Ignored(Ignored::Stale), "the first attempt's answer is stale");
    assert!(edits.step(EditsEvent::Done { token: *again, result: Ok(Finished { warning: None, flags: None }) }).applied());
    assert_eq!(edits.task(), &Task::Idle);
}

#[test]
fn a_flag_written_here_outlives_an_older_read_of_the_settings() {
    let mut edits = Edits::default();
    let recording = RecordingId("r1".into());
    assert!(edits.step(EditsEvent::Loaded(Flags::from([(recording.clone(), "ENG".to_owned())]))).applied());
    assert_eq!(edits.flag(&recording), Some("ENG"), "the flags read at start are shown");
    let [EditsEffect::Run { token, .. }] = &edits.step(EditsEvent::Do(Job::Flag { recording: recording.clone(), tag: Some("GER".into()) })).effects()[..] else { panic!() };
    let written = Flags::from([(recording.clone(), "GER".to_owned())]);
    edits.step(EditsEvent::Done { token: *token, result: Ok(Finished { warning: Some("Windows didn’t confirm it was saved.".into()), flags: Some(written) }) });
    assert_eq!(edits.flag(&recording), Some("GER"));
    assert!(matches!(edits.task(), Task::Warned { .. }), "a change made but not confirmed saved says so");
    assert_eq!(edits.step(EditsEvent::Loaded(Flags::new())), Outcome::Ignored(Ignored::Unchanged), "a read that began before the write cannot undo it");
    assert_eq!(edits.flag(&recording), Some("GER"));
}

#[test]
fn one_query_finds_open_campaigns_and_unopened_recordings_and_enter_takes_the_sole_match() {
    use crate::library::{find, Enter, FIRST_SHELF, MORE_SHELF};
    use crate::session::Role;
    let germany = PathBuf::from("games/Germany 1936.battleplan");
    let japan = PathBuf::from("games/Japan.battleplan");
    let italy = PathBuf::from("games/Italy.battleplan");
    let soviet = PathBuf::from("mods/Kaiserreich/Soviet.battleplan");
    let runs: Vec<PathBuf> = (0..12).map(|at| PathBuf::from(format!("runs/Run {at}.battleplan"))).collect();
    let open = [(Role(0), "Germany 1936", Some(germany.as_path())), (Role(1), "Japan", Some(japan.as_path()))];
    let mut library = vec![("Germany 1936", germany.as_path()), ("Italy", italy.as_path()), ("Soviet", soviet.as_path())];
    let names: Vec<String> = (0..12).map(|at| format!("Run {at}")).collect();
    library.extend(names.iter().map(String::as_str).zip(runs.iter().map(PathBuf::as_path)));

    let all = find("", &open, &library, true, FIRST_SHELF);
    assert!(!all.searching);
    assert_eq!(all.open, [Role(0), Role(1)], "with no query every open campaign is listed");
    assert_eq!(all.library, (1..=FIRST_SHELF).collect::<Vec<_>>(), "the library lists only recordings not open, the first ten first");
    assert!(all.more, "Show more is offered while recordings are left");
    assert_eq!(all.sole, None);
    let more = find("", &open, &library, true, FIRST_SHELF + MORE_SHELF);
    assert_eq!((more.library.len(), more.more), (library.len() - 1, false), "Show more lists the rest");

    let germ = find("  GERM ", &open, &library, true, FIRST_SHELF);
    assert!(germ.searching);
    assert_eq!((germ.open.as_slice(), germ.library.as_slice()), (&[Role(0)][..], &[][..]), "one query filters both lists, and an open recording is not listed twice");
    let sole = germ.sole.expect("one match across both lists");
    assert_eq!((sole.spoken(), sole.enter), ("Press Enter to show Germany 1936.".to_owned(), Enter::Show(Role(0))));

    let ital = find("ital", &open, &library, true, FIRST_SHELF);
    assert_eq!((ital.open.as_slice(), ital.library.as_slice()), (&[][..], &[1][..]));
    let sole = ital.sole.expect("one unopened match");
    assert_eq!((sole.spoken(), sole.enter), ("Press Enter to open Italy.".to_owned(), Enter::Open(PathBuf::from("games/Italy.battleplan"))));

    assert_eq!(find("kaiser", &open, &library, true, FIRST_SHELF).library, [2], "a recording is found by its folder too");
    let runs_found = find("run", &open, &library, true, 0);
    assert_eq!((runs_found.library.len(), runs_found.more, runs_found.sole), (12, false, None), "a search lists every match whatever the shelf, and several matches have no sole one");
    assert_eq!(find("ital", &open, &library, false, FIRST_SHELF).sole, None, "before the folder has been read once a sole match is not offered");
    let mut reading = Library::default();
    let [LibraryEffect::List { token, .. }] = &reading.step(LibraryEvent::SetFolder(folder(0))).effects()[..] else { panic!() };
    assert!(!reading.read_once(), "the first read has listed nothing yet");
    reading.step(LibraryEvent::Listed { token: *token, entries: entries(2) });
    reading.step(LibraryEvent::Refresh);
    assert!(reading.read_once(), "a read again keeps the listed recordings, so their sole match stays offered");
    let none = find("zzz", &open, &library, true, FIRST_SHELF);
    assert!(none.searching && none.open.is_empty() && none.library.is_empty() && none.sole.is_none());
}
