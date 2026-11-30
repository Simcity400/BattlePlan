use crate::check::Explore;
use crate::document::WriteStatus;
use crate::layout::PageId;
use crate::leaving::{Leave, Leaving, LeavingEffect, LeavingEvent, Unsaved};
use crate::machine::{Ignored, Machine, Outcome};

fn unsaved(n: u32) -> Unsaved {
    Unsaved {
        pages: if n % 2 == 1 { vec![(PageId("overview".into()), "Overview".into())] } else { Vec::new() },
        theme: (n / 2 % 2 == 1).then(|| "Dusk".into()),
        writes: [WriteStatus::Saved, WriteStatus::Saving, WriteStatus::Failed][n as usize / 4 % 3],
        exporting: n / 12 % 2 == 1,
        filing: n / 24 % 2 == 1,
    }
}

#[test]
fn leaving_asks_finishes_and_goes_and_never_sticks() {
    Explore::<Leaving> {
        seed: 0x1ea7_1e00,
        cases: 1024,
        start: || Leaving::Staying,
        decode: |_, choice, pick| match choice % 7 {
            0 | 1 => LeavingEvent::Request { kind: if pick % 3 == 0 { Leave::Restart } else { Leave::Close }, unsaved: unsaved(pick / 3 % 48) },
            2 => LeavingEvent::Stay,
            3 => LeavingEvent::Discard,
            4 => LeavingEvent::Save,
            5 => LeavingEvent::Unsaved(unsaved(pick % 48)),
            _ => LeavingEvent::RestartFailed,
        },
        users: |_| vec![LeavingEvent::Stay],
        holds: |leaving| {
            if let Leaving::Asking { unsaved, .. } = leaving {
                assert!(!unsaved.is_empty(), "a prompt always has something to say");
            }
        },
    }
    .run();
}

#[test]
fn save_saves_everything_then_waits_and_asks_again_if_something_is_still_unsaved() {
    let mut leaving = Leaving::Staying;
    let pages = Unsaved { pages: vec![(PageId("air".into()), "Air".into()), (PageId("navy".into()), "Navy".into())], ..Unsaved::NONE };
    leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: pages.clone() });
    let prompt = pages.prompt(Leave::Close);
    assert_eq!((prompt.title, prompt.detail.as_str(), prompt.save), ("Close BattlePlan without saving?", "Layout changes on Air and Navy aren’t saved.", true));
    assert_eq!(leaving.step(LeavingEvent::Save).effects(), [LeavingEffect::SaveAll]);
    let saving = Unsaved { writes: WriteStatus::Saving, ..Unsaved::NONE };
    leaving.step(LeavingEvent::Unsaved(saving.clone()));
    assert_eq!((leaving.kind(), saving.finishing(Leave::Close).title), ("finishing", "Finishing before BattlePlan closes…"), "nothing exits while a write is in flight");
    leaving.step(LeavingEvent::Unsaved(Unsaved { writes: WriteStatus::Failed, ..Unsaved::NONE }));
    assert_eq!(leaving.kind(), "asking", "a write that failed is asked about again");
    leaving.step(LeavingEvent::Save);
    assert_eq!(leaving.step(LeavingEvent::Unsaved(Unsaved::NONE)).effects(), [LeavingEffect::Exit]);
}

#[test]
fn an_export_alone_asks_to_cancel_it_and_discarding_cancels_it_first() {
    let mut leaving = Leaving::Staying;
    let exporting = Unsaved { exporting: true, ..Unsaved::NONE };
    let prompt = exporting.prompt(Leave::Restart);
    assert_eq!((prompt.title, prompt.keep, prompt.save), ("Cancel video export and restart?", "Keep exporting", false));
    leaving.step(LeavingEvent::Request { kind: Leave::Restart, unsaved: exporting });
    assert_eq!(leaving.step(LeavingEvent::Save), Outcome::Ignored(Ignored::NotNow));
    assert_eq!(leaving.step(LeavingEvent::Discard).effects(), [LeavingEffect::CancelExport, LeavingEffect::Restart]);
    leaving.step(LeavingEvent::RestartFailed);
    assert_eq!(leaving, Leaving::Staying, "a restart that fails leaves the app open and usable");
}

#[test]
fn a_restart_once_asked_for_is_final_until_its_install_fails_and_discarded_work_is_not_asked_about_again() {
    let mut leaving = Leaving::Staying;
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Restart, unsaved: Unsaved::NONE }).effects(), [LeavingEffect::Restart]);
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: unsaved(1) }), Outcome::Ignored(Ignored::Unchanged));
    assert_eq!(leaving.step(LeavingEvent::Stay), Outcome::Ignored(Ignored::NotNow), "no Stay once the install is asked for");
    leaving.step(LeavingEvent::RestartFailed);
    let page = unsaved(1);
    leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: Unsaved { writes: WriteStatus::Saving, ..page.clone() } });
    assert_eq!(leaving.step(LeavingEvent::Discard).effects(), Vec::<LeavingEffect>::new(), "a write in flight is waited for");
    assert_eq!(leaving.step(LeavingEvent::Unsaved(page)).effects(), [LeavingEffect::Exit], "the discarded page is not asked about again");
    let theme = Unsaved { theme: Some("Dusk".into()), writes: WriteStatus::Failed, ..Unsaved::NONE };
    assert_eq!(theme.detail(), "The theme “Dusk” isn’t saved. A settings change isn’t saved.");
}
