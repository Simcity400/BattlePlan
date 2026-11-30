use crate::check::{token, Explore};
use crate::document::{Persisted, Save, SaveEffect, SaveEvent, Stored, WriteStatus};
use crate::machine::{Ignored, Machine, Outcome};
use crate::session::{CampaignNotes, Faction, NoteEdit, RecordingId, Rgb};

fn notes(n: u32) -> CampaignNotes {
    CampaignNotes::default().edited(NoteEdit::Rename(RecordingId("a".into()), format!("Name {}", n % 4)))
}

pub fn unknown_version_is_refused_by_name<T: crate::document::Document>(value: T) {
    let text = serde_json::to_string(&Stored(value.clone())).unwrap();
    assert!(text.starts_with(&format!("{{\"version\":{},\"document\":", T::VERSION)), "{text}");
    assert_eq!(serde_json::from_str::<Stored<T>>(&text).unwrap(), Stored(value));
    let newer = text.replacen(&format!("\"version\":{}", T::VERSION), "\"version\":99", 1);
    let refused = serde_json::from_str::<Stored<T>>(&newer).unwrap_err().to_string();
    assert!(refused.starts_with(&format!("The {} file is version 99, which this BattlePlan cannot read", T::NAME)), "{refused}");
    let unversioned = serde_json::from_str::<Stored<T>>("{\"document\":{}}").unwrap_err().to_string();
    assert!(unversioned.contains("does not hold its version"), "{unversioned}");
}

#[test]
fn campaign_notes_round_trip_and_refuse_an_unknown_version() {
    let id = RecordingId("a".into());
    let value = notes(1)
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
        },
    }
    .run();
}

#[test]
fn a_failed_write_keeps_the_value_for_retry_and_a_newer_value_supersedes_it() {
    let mut slot = Persisted::loaded(notes(0));
    let [SaveEffect::Write { token: first, .. }] = slot.step(SaveEvent::Change(notes(1))).effects()[..] else { panic!() };
    assert_eq!(slot.step(SaveEvent::Change(notes(2))), Outcome::none());
    let rewrite = slot.step(SaveEvent::NotWritten(first, "full".into())).effects();
    let [SaveEffect::Write { token: second, ref document }] = rewrite[..] else { panic!("{rewrite:?}") };
    assert_eq!(document.0, notes(2));
    slot.step(SaveEvent::NotWritten(second, "full".into()));
    assert_eq!((slot.status(), slot.value()), (WriteStatus::Failed, &notes(2)));
    assert_eq!(slot.step(SaveEvent::Written(first)), Outcome::Ignored(Ignored::Stale));
    let [SaveEffect::Write { token: third, .. }] = slot.step(SaveEvent::Retry).effects()[..] else { panic!() };
    slot.step(SaveEvent::Written(third));
    assert_eq!(slot.status(), WriteStatus::Saved);
}
