use crate::check::{token, Explore};
use crate::country::{Followed, Header, HeaderEffect, HeaderEvent};
use crate::machine::{Ignored, Machine, Outcome};

#[test]
fn the_header_country_follows_its_slot_names_a_missing_country_and_never_sticks() {
    Explore::<Header> {
        seed: 0xc0a7_0001,
        cases: 1536,
        start: Header::default,
        decode: |header, choice, pick| match choice % 7 {
            0 => HeaderEvent::Choose { tag: ["GER", "ENG", " "][pick as usize % 3].into(), slot: pick % 2, branch: u64::from(pick % 2), hour: (pick % 50) as i32 },
            1 => HeaderEvent::Follow,
            2 => HeaderEvent::At { branch: u64::from(pick % 2), hour: (pick % 50) as i32 },
            3..=5 => HeaderEvent::Resolved { token: token(&header.awaiting(), pick), holder: [None, Some("GER".to_owned()), Some("DDR".to_owned())][pick as usize / 3 % 3].clone() },
            _ => HeaderEvent::Reset,
        },
        users: |_| vec![HeaderEvent::Follow],
        holds: |header| assert!(header.awaiting().len() <= 1),
    }
    .run();
}

#[test]
fn a_followed_country_that_no_longer_exists_is_named_never_swapped() {
    let mut header = Header::default();
    let [HeaderEffect::Resolve { token, .. }] = header.step(HeaderEvent::Choose { tag: "GER".into(), slot: 7, branch: 1, hour: 39 }).effects()[..] else { panic!() };
    header.step(HeaderEvent::Resolved { token, holder: Some("GER".into()) });

    let [HeaderEffect::Resolve { token: old, slot: 7, .. }] = header.step(HeaderEvent::At { branch: 1, hour: 40 }).effects()[..] else { panic!() };
    let [HeaderEffect::Resolve { token, .. }] = header.step(HeaderEvent::At { branch: 1, hour: 41 }).effects()[..] else { panic!() };
    assert_eq!(header.step(HeaderEvent::Resolved { token: old, holder: None }), Outcome::Ignored(Ignored::Stale), "an answer for an older hour is dropped");
    header.step(HeaderEvent::Resolved { token, holder: Some("DDR".into()) });
    assert_eq!(header.followed(), Followed::Country { tag: "DDR", slot: 7 }, "the slot is followed across a tag change");
    let [HeaderEffect::Resolve { token, .. }] = header.step(HeaderEvent::At { branch: 2, hour: 0 }).effects()[..] else { panic!() };
    header.step(HeaderEvent::Resolved { token, holder: None });
    assert_eq!(header.followed(), Followed::Gone { tag: "DDR" });
    assert_eq!(crate::country::gone("DDR"), "DDR doesn’t exist at this date. Choose another country, or follow the player’s country.");
    header.step(HeaderEvent::Follow);
    assert_eq!(header.followed(), Followed::Player);
}
