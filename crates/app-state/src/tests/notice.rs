use crate::check::Explore;
use crate::machine::Machine;
use crate::notice::{NoticeEvent, Notices, StartNotice, Unreadable};

#[test]
fn start_up_notices_are_shown_until_dismissed_and_never_stick() {
    Explore::<Notices> {
        seed: 0x7071_ce00,
        cases: 128,
        start: || {
            Notices::new(vec![
                StartNotice { document: "settings", problem: Unreadable::UnknownVersion(2) },
                StartNotice { document: "campaign notes", problem: Unreadable::Damaged("expected a map".into()) },
            ])
        },
        decode: |_, _, pick| NoticeEvent::Dismiss(["settings", "campaign notes", "pages and layouts"][pick as usize % 3]),
        users: |_| vec![NoticeEvent::Dismiss("settings"), NoticeEvent::Dismiss("campaign notes")],
        holds: |notices| assert_eq!(notices.kind() == "clear", notices.shown().is_empty()),
    }
    .run();
}
