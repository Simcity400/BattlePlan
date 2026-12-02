use std::path::PathBuf;

use crate::check::{token, Explore};
use crate::library::{Entry, Library, LibraryEffect, LibraryEvent, Listing, Then};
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
