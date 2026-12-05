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

#[test]
fn a_single_country_view_follows_the_header_when_unset_keeps_a_pin_and_leaves_multi_country_options_alone() {
    use crate::layout::{BoundCountry, Catalogue, OptionEntry, OptionKind, OptionValue, PlacementId, ResolvedCountry, Size, TimeKind, ViewEntry, ViewRef, COUNTRY_OPTION};

    let card_view = ViewRef { kind: "card".into(), view: "summary".into() };
    let table_view = ViewRef { kind: "table".into(), view: "ranks".into() };
    let catalogue = Catalogue {
        views: vec![
            ViewEntry {
                view: card_view.clone(),
                title: "Summary".into(),
                category: "Overview".into(),
                min: Size { w: 2, h: 4 },
                size: Size { w: 4, h: 8 },
                options: vec![OptionEntry { name: COUNTRY_OPTION.into(), label: "Country".into(), kind: OptionKind::Country, single_country: true, when: None }],
                times: vec![TimeKind::Follow],
                map: false,
            },
            ViewEntry {
                view: table_view.clone(),
                title: "Ranks".into(),
                category: "Overview".into(),
                min: Size { w: 2, h: 4 },
                size: Size { w: 4, h: 8 },
                options: vec![
                    OptionEntry { name: "countries".into(), label: "Countries".into(), kind: OptionKind::Countries, single_country: false, when: None },
                    OptionEntry { name: "follow".into(), label: "Always show".into(), kind: OptionKind::Country, single_country: true, when: None },
                ],
                times: vec![TimeKind::Follow],
                map: false,
            },
        ],
        presets: Vec::new(),
        pages: Vec::new(),
    };

    let card = catalogue.placement(&card_view, PlacementId(1), None).expect("card placement");
    assert_eq!(
        catalogue.resolve_country(&card, Followed::Player, None),
        Some(ResolvedCountry { option: COUNTRY_OPTION.into(), bound: BoundCountry::Unset }),
    );
    assert_eq!(
        catalogue.resolve_country(&card, Followed::Player, Some("ZED")),
        Some(ResolvedCountry { option: COUNTRY_OPTION.into(), bound: BoundCountry::Following("ZED".into()) }),
    );
    assert_eq!(
        catalogue.resolve_country(&card, Followed::Country { tag: "ALP", slot: 2 }, Some("ZED")),
        Some(ResolvedCountry { option: COUNTRY_OPTION.into(), bound: BoundCountry::Following("ALP".into()) }),
    );
    assert_eq!(
        catalogue.resolve_country(&card, Followed::Gone { tag: "ALP" }, Some("ZED")),
        Some(ResolvedCountry { option: COUNTRY_OPTION.into(), bound: BoundCountry::Gone("ALP".into()) }),
    );
    assert_eq!(
        catalogue.effective_options(&card, Followed::Country { tag: "ALP", slot: 2 }, Some("ZED")).get(COUNTRY_OPTION),
        Some(&OptionValue::Country(Some("ALP".into()))),
    );
    assert_eq!(
        catalogue.effective_options(&card, Followed::Gone { tag: "ALP" }, Some("ZED")).get(COUNTRY_OPTION),
        Some(&OptionValue::Country(None)),
    );

    let mut pinned = card;
    pinned.options.insert(COUNTRY_OPTION.into(), OptionValue::Country(Some("BRV".into())));
    assert_eq!(
        catalogue.resolve_country(&pinned, Followed::Country { tag: "ALP", slot: 2 }, Some("ZED")),
        Some(ResolvedCountry { option: COUNTRY_OPTION.into(), bound: BoundCountry::Pinned("BRV".into()) }),
    );
    assert_eq!(
        catalogue.effective_options(&pinned, Followed::Country { tag: "ALP", slot: 2 }, Some("ZED")).get(COUNTRY_OPTION),
        Some(&OptionValue::Country(Some("BRV".into()))),
    );

    let table = catalogue.placement(&table_view, PlacementId(2), None).expect("table placement");
    assert_eq!(catalogue.resolve_country(&table, Followed::Country { tag: "ALP", slot: 2 }, Some("ZED")), None);
    let effective = catalogue.effective_options(&table, Followed::Country { tag: "ALP", slot: 2 }, Some("ZED"));
    assert_eq!(effective.get("countries"), Some(&OptionValue::Countries(Vec::new())));
    assert_eq!(effective.get("follow"), Some(&OptionValue::Country(None)));
}
