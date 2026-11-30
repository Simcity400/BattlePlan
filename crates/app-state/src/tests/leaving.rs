use crate::check::Explore;
use crate::document::WriteStatus;
use crate::layout::PageId;
use crate::leaving::{Leave, Leaving, LeavingEffect, LeavingEvent, SaveTarget, Unsaved};
use crate::machine::{Machine, Outcome};

fn unsaved(n: u32) -> Unsaved {
    Unsaved {
        pages: if n % 2 == 1 { vec![(PageId("overview".into()), "Overview".into())] } else { Vec::new() },
        theme: (n / 2 % 2 == 1).then(|| "Dusk".into()),
        writes: [WriteStatus::Saved, WriteStatus::Saving, WriteStatus::Failed][n as usize / 4 % 3],
        exporting: n / 12 % 2 == 1,
    }
}

#[test]
fn leaving_asks_routes_and_goes_and_never_sticks() {
    Explore::<Leaving> {
        seed: 0x1ea7_1e00,
        cases: 768,
        start: || Leaving::Staying,
        decode: |_, choice, pick| match choice % 7 {
            0 | 1 => LeavingEvent::Request { kind: if pick % 3 == 0 { Leave::Restart } else { Leave::Close }, unsaved: unsaved(pick / 3 % 24) },
            2 => LeavingEvent::Stay,
            3 => LeavingEvent::Discard,
            4 => LeavingEvent::Save,
            5 => LeavingEvent::Unsaved(unsaved(pick % 24)),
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
fn save_first_routes_to_the_unsaved_page_and_leaves_once_everything_is_saved() {
    let mut leaving = Leaving::Staying;
    let pages = Unsaved { pages: vec![(PageId("air".into()), "Air".into()), (PageId("navy".into()), "Navy".into())], ..Unsaved::NONE };
    leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: pages.clone() });
    let prompt = pages.prompt(Leave::Close);
    assert_eq!((prompt.title, prompt.detail.as_str(), prompt.save), ("Close BattlePlan without saving?", "Layout changes on Air and Navy aren’t saved.", true));
    assert_eq!(leaving.step(LeavingEvent::Save).effects(), [LeavingEffect::Save(SaveTarget::Page(PageId("air".into())))]);
    let saving = Unsaved { writes: WriteStatus::Saving, pages: pages.pages[1..].to_vec(), ..Unsaved::NONE };
    leaving.step(LeavingEvent::Unsaved(saving));
    assert_eq!(leaving.kind(), "asking", "with something still unsaved the question comes back");
    assert_eq!(leaving.step(LeavingEvent::Unsaved(Unsaved::NONE)).effects(), [LeavingEffect::Exit]);
}

#[test]
fn an_export_alone_asks_to_cancel_it_and_discarding_cancels_it_first() {
    let mut leaving = Leaving::Staying;
    let exporting = Unsaved { exporting: true, ..Unsaved::NONE };
    let prompt = exporting.prompt(Leave::Restart);
    assert_eq!((prompt.title, prompt.keep, prompt.save), ("Cancel video export and restart?", "Keep exporting", false));
    leaving.step(LeavingEvent::Request { kind: Leave::Restart, unsaved: exporting });
    assert_eq!(leaving.step(LeavingEvent::Save), Outcome::Ignored(crate::machine::Ignored::NotNow));
    assert_eq!(leaving.step(LeavingEvent::Discard).effects(), [LeavingEffect::CancelExport, LeavingEffect::Restart]);
    leaving.step(LeavingEvent::RestartFailed);
    assert_eq!(leaving, Leaving::Staying, "a restart that fails leaves the app open and usable");
}

#[test]
fn closing_while_a_restart_waits_asks_about_what_is_unsaved_now_and_nothing_unsaved_leaves_at_once() {
    let mut leaving = Leaving::Staying;
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Restart, unsaved: Unsaved::NONE }).effects(), [LeavingEffect::Restart]);
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: unsaved(1) }), Outcome::none());
    assert_eq!(leaving.kind(), "asking", "closing asks about what is unsaved now, even with a restart pending");
    leaving.step(LeavingEvent::Stay);
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Restart, unsaved: Unsaved::NONE }).effects(), [LeavingEffect::Restart]);
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: Unsaved::NONE }).effects(), [LeavingEffect::Exit]);
    let theme = Unsaved { theme: Some("Dusk".into()), writes: WriteStatus::Failed, ..Unsaved::NONE };
    assert_eq!(theme.detail(), "The theme “Dusk” isn’t saved. A settings change isn’t saved.");
}
