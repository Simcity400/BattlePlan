use crate::check::{token, Explore};
use crate::document::{Persisted, Save, SaveEffect, SaveEvent, Stored, WriteStatus};
use crate::machine::{Ignored, Machine, Outcome};
use crate::notice::{restored, Restored, Unreadable, Version};
use crate::session::{CampaignNotes, Faction, NoteEdit, RecordingId, Rgb};

fn notes(n: u32) -> CampaignNotes {
    CampaignNotes::default().edited(NoteEdit::Rename(RecordingId("a".into()), format!("Name {}", n % 4)))
}

pub fn unknown_version_is_refused_by_name<T: crate::document::Document>(value: T) {
    let text = serde_json::to_string(&Stored(value.clone())).unwrap();
    assert!(text.starts_with(&format!("{{\"version\":{},\"document\":", T::VERSION)), "{text}");
    assert_eq!(T::read(text.as_bytes()).unwrap(), Stored(value.clone()));
    let mut pretty = Vec::new();
    T::write(&Stored(value.clone()), &mut pretty).unwrap();
    assert_eq!(T::read(&pretty).unwrap(), Stored(value.clone()), "a written document reads back");
    assert_eq!(value.json().unwrap(), serde_json::from_str::<serde_json::Value>(&text).unwrap()["document"], "a document's own JSON is what its file holds");
    for version in [0, 1, 2, 3, 16, 99].into_iter().filter(|version| *version != T::VERSION && !T::CONVERTS.contains(version)) {
        let other = text.replacen(&format!("\"version\":{}", T::VERSION), &format!("\"version\":{version}"), 1);
        let refused = T::read(other.as_bytes()).unwrap_err().to_string();
        assert!(refused.starts_with(&format!("The {} file is version {version}, which this BattlePlan cannot read", T::NAME)), "a version the document neither writes nor converts is refused by name: {refused}");
        assert_eq!(restored::<T>(Ok(Version { version }), || unreachable!("an unknown version is never parsed")), Restored::Unreadable(Unreadable::UnknownVersion(version)));
    }
    let unversioned = T::read(b"{\"document\":{}}").unwrap_err().to_string();
    assert!(unversioned.contains("does not hold its version"), "{unversioned}");
}

#[test]
fn campaign_notes_round_trip_and_refuse_an_unknown_version() {
    let id = RecordingId("a".into());
    let value = notes(1)
        .edited(NoteEdit::Pin(id.clone(), "games/Spain.battleplan".into(), true))
        .edited(NoteEdit::Flag(id.clone(), Some("ENG".into())))
        .edited(NoteEdit::Faction(id, "allies".into(), Faction { colour: Some(Rgb(1, 2, 3)), name: Some("Free".into()) }));
    unknown_version_is_refused_by_name(value);
}

#[test]
fn a_persisted_document_keeps_the_newest_value_and_never_sticks() {
    Explore::<Persisted<CampaignNotes>> {
        seed: 0xd0c5_0001,
        cases: 384,
        start: || Persisted::loaded(notes(0)),
        decode: |slot, choice, pick| match choice % 5 {
            0 | 1 => SaveEvent::Change(notes(pick)),
            2 => SaveEvent::Retry,
            3 => SaveEvent::Written(token(&slot.awaiting(), pick)),
            _ => SaveEvent::NotWritten(token(&slot.awaiting(), pick), "The disk is full.".into()),
        },
        users: |_| vec![SaveEvent::Retry],
        holds: |slot| {
            if let Save::Saving { writing, newest, .. } = slot.state() {
                assert!(slot.value() == newest && (writing != newest || slot.awaiting().len() == 1));
            }
            if let Save::Failed { value, disk, .. } = slot.state() {
                assert_ne!(value, disk, "a failure that matches the disk is nothing failed: {slot:?}");
                assert!(slot.failures() > 0, "a failed document counts its failed writes: {slot:?}");
            }
            if let Save::Saved { .. } = slot.state() {
                assert_eq!(slot.failures(), 0, "a saved document has nothing failed to count: {slot:?}");
            }
        },
    }
    .run();
}

#[test]
fn a_failed_write_keeps_the_value_for_retry_and_a_newer_value_supersedes_it() {
    let mut slot = Persisted::loaded(notes(0));
    let [SaveEffect::Write { token: first, .. }] = slot.step(SaveEvent::Change(notes(1))).effects()[..] else { panic!() };
    assert_eq!(slot.step(SaveEvent::Change(notes(2))), Outcome::none());
    assert_eq!((slot.failures(), slot.retrying()), (0, false), "a first write is not a retry");
    let rewrite = slot.step(SaveEvent::NotWritten(first, "full".into())).effects();
    let [SaveEffect::Write { token: second, ref document }] = rewrite[..] else { panic!("{rewrite:?}") };
    assert_eq!(document.0, notes(2));
    assert_eq!((slot.failures(), slot.retrying()), (1, true), "the newer value written after a failure is writing again");
    slot.step(SaveEvent::NotWritten(second, "full".into()));
    assert_eq!((slot.status(), slot.value(), slot.failures()), (WriteStatus::Failed, &notes(2), 2));
    assert_eq!(slot.step(SaveEvent::Written(first)), Outcome::Ignored(Ignored::Stale));
    let [SaveEffect::Write { token: third, .. }] = slot.step(SaveEvent::Retry).effects()[..] else { panic!() };
    assert!(slot.retrying(), "a retry in flight shows as one");
    slot.step(SaveEvent::Written(third));
    assert_eq!((slot.status(), slot.failures(), slot.retrying()), (WriteStatus::Saved, 0, false), "a write that lands clears the count");
}

#[test]
fn a_failed_value_changed_again_is_a_retry_and_a_change_back_to_the_disk_is_nothing_failed() {
    let mut slot = Persisted::loaded(notes(0));
    let [SaveEffect::Write { token, .. }] = slot.step(SaveEvent::Change(notes(1))).effects()[..] else { panic!() };
    slot.step(SaveEvent::NotWritten(token, "full".into()));
    let again = slot.step(SaveEvent::Change(notes(1))).effects();
    let [SaveEffect::Write { token, ref document }] = again[..] else { panic!("the same value after a failure is a retry and writes: {again:?}") };
    assert_eq!(document.0, notes(1));
    slot.step(SaveEvent::NotWritten(token, "full".into()));
    assert_eq!(slot.disk(), &notes(0), "a failed write leaves the disk as it was");
    assert_eq!(slot.step(SaveEvent::Change(notes(0))), Outcome::none());
    assert_eq!((slot.status(), slot.value()), (WriteStatus::Saved, &notes(0)), "back to what is on disk, nothing is failed any more");
    assert_eq!(slot.step(SaveEvent::Retry), Outcome::Ignored(Ignored::NotNow), "and a retry has nothing to write");
}
