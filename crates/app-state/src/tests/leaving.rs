use crate::check::Explore;
use crate::layout::PageId;
use crate::leaving::{Item, Leave, Leaving, LeavingEffect, LeavingEvent, Pending, Unsaved, FINISH_SECONDS};
use crate::machine::{Ignored, Machine, Outcome};

fn page(label: &str) -> Item {
    Item::Page { page: PageId(label.to_lowercase()), label: label.into() }
}

fn of(items: impl IntoIterator<Item = Item>) -> Unsaved {
    Unsaved { items: items.into_iter().collect() }
}

fn unsaved(n: u32) -> Unsaved {
    let pool = [
        page("Overview"),
        Item::Theme { name: "Dusk".into() },
        Item::Write { document: "settings", state: Pending::InFlight },
        Item::Write { document: "settings", state: Pending::Failed },
        Item::Write { document: "campaign notes", state: Pending::Failed },
        Item::File { job: "theme export", state: Pending::InFlight },
        Item::File { job: "theme export", state: Pending::Failed },
        Item::Export { failed: false },
        Item::Export { failed: true },
    ];
    of(pool.into_iter().enumerate().filter(|(at, _)| n >> at & 1 == 1).map(|(_, item)| item))
}

#[test]
fn leaving_asks_finishes_and_goes_and_never_sticks() {
    Explore::<Leaving> {
        seed: 0x1ea7_1e00,
        cases: 1536,
        start: || Leaving::Staying,
        decode: |_, choice, pick| match choice % 8 {
            7 => LeavingEvent::Tick([1.0, FINISH_SECONDS][pick as usize % 2]),
            0 | 1 => LeavingEvent::Request { kind: if pick % 3 == 0 { Leave::Restart } else { Leave::Close }, unsaved: unsaved(pick / 3 % 512 & (pick % 7)) },
            2 => LeavingEvent::Stay,
            3 => LeavingEvent::Discard,
            4 => LeavingEvent::Save,
            5 => LeavingEvent::Unsaved(unsaved(pick % 512 & (pick / 512 % 512))),
            _ => LeavingEvent::RestartFailed,
        },
        users: |_| vec![LeavingEvent::Stay],
        holds: |leaving| {
            if let Leaving::Asking { unsaved, .. } = leaving {
                assert!(unsaved.is_empty() || !unsaved.detail().is_empty(), "a prompt says what it lists: {leaving:?}");
            }
        },
    }
    .run();
}

#[test]
fn save_saves_everything_then_waits_and_asks_again_if_something_is_still_unsaved() {
    let mut leaving = Leaving::Staying;
    let pages = of([page("Air"), page("Navy")]);
    leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: pages.clone() });
    let prompt = pages.prompt(Leave::Close);
    assert_eq!((prompt.title, prompt.detail.as_str(), prompt.save), ("Close BattlePlan without saving?", "Layout changes on Air and Navy aren’t saved.", true));
    assert_eq!(leaving.step(LeavingEvent::Save).effects(), [LeavingEffect::SaveAll]);
    let saving = of([Item::Write { document: "pages and layouts", state: Pending::InFlight }]);
    leaving.step(LeavingEvent::Unsaved(saving.clone()));
    assert_eq!((leaving.kind(), saving.finishing(Leave::Close).title), ("finishing", "Finishing before BattlePlan closes…"), "nothing exits while a write is in flight");
    leaving.step(LeavingEvent::Unsaved(of([Item::Write { document: "pages and layouts", state: Pending::Failed }])));
    assert_eq!(leaving.kind(), "asking", "a write that failed is asked about again");
    leaving.step(LeavingEvent::Save);
    assert_eq!(leaving.step(LeavingEvent::Unsaved(Unsaved::NONE)).effects(), [LeavingEffect::Exit]);
}

#[test]
fn an_export_alone_asks_to_cancel_it_and_discarding_cancels_it_first() {
    let mut leaving = Leaving::Staying;
    let exporting = of([Item::Export { failed: false }]);
    let prompt = exporting.prompt(Leave::Restart);
    assert_eq!((prompt.title, prompt.keep, prompt.save), ("Cancel video export and restart?", "Keep Exporting", false));
    leaving.step(LeavingEvent::Request { kind: Leave::Restart, unsaved: exporting });
    assert_eq!(leaving.step(LeavingEvent::Save), Outcome::Ignored(Ignored::NotNow));
    assert_eq!(leaving.step(LeavingEvent::Discard).effects(), [LeavingEffect::CancelExport, LeavingEffect::Restart]);
    leaving.step(LeavingEvent::RestartFailed);
    assert_eq!(leaving, Leaving::Staying, "a restart that fails leaves the app open and usable");
}

#[test]
fn a_prompt_is_left_only_by_an_answer_and_an_accepted_item_is_accepted_only_in_its_state() {
    let mut leaving = Leaving::Staying;
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Restart, unsaved: Unsaved::NONE }), Outcome::none());
    assert_eq!(leaving.kind(), "asking", "a restart asks even with nothing unsaved");
    assert_eq!(leaving.step(LeavingEvent::Discard).effects(), [LeavingEffect::Restart]);
    assert_eq!(leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: unsaved(1) }), Outcome::Ignored(Ignored::Unchanged));
    assert_eq!(leaving.step(LeavingEvent::Stay), Outcome::Ignored(Ignored::NotNow), "no Stay once the install is asked for");
    leaving.step(LeavingEvent::RestartFailed);
    let notes = Item::Write { document: "campaign notes", state: Pending::Failed };
    leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: of([notes.clone(), Item::File { job: "image copy", state: Pending::InFlight }]) });
    assert_eq!(leaving.step(LeavingEvent::Unsaved(of([notes.clone()]))), Outcome::none());
    assert_eq!(leaving.kind(), "asking", "what the prompt lists changes, but only the user's answer leaves it");
    leaving.step(LeavingEvent::Request { kind: Leave::Close, unsaved: of([notes.clone(), Item::File { job: "image copy", state: Pending::InFlight }]) });
    assert_eq!(leaving.step(LeavingEvent::Discard).effects(), Vec::<LeavingEffect>::new(), "a file job in flight is waited for");
    let settings = Item::Write { document: "settings", state: Pending::Failed };
    leaving.step(LeavingEvent::Unsaved(of([notes, settings])));
    assert_eq!(leaving.kind(), "asking", "a settings failure is not the notes failure the user accepted");
    leaving.step(LeavingEvent::Discard);
    assert_eq!(leaving.kind(), "going");
    let theme = of([Item::Theme { name: "Dusk".into() }, Item::Write { document: "settings", state: Pending::Failed }]);
    assert_eq!(theme.detail(), "The theme “Dusk” isn’t saved. Your settings couldn’t be saved.");
}
