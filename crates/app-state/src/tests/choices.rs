use crate::layout::{Catalogue, Change, OptionEntry, OptionKind, OptionValue, PagesDocument, PlacementId, RowChoice, Share, Size, TimeKind, Unset, ViewEntry, ViewRef, COUNTRY_OPTION, UNOFFERED};

fn entry(view: &ViewRef, options: Vec<OptionEntry>) -> ViewEntry {
    ViewEntry { totals: None, view: view.clone(), title: view.kind.clone(), category: "Diplomacy".into(), least_rows: 4, size: Size { w: Share::new(4, 12), h: 8 }, options, times: vec![TimeKind::Follow], map: false }
}

fn option(name: &str, kind: OptionKind) -> OptionEntry {
    OptionEntry { name: name.into(), label: name.into(), kind, single_country: false, when: None }
}

#[test]
fn a_choice_from_the_recording_saves_its_rows_key_resolves_against_the_hours_rows_and_survives_a_restart_and_a_view_flip() {
    let goals = ViewRef { kind: "pact-goals".into(), view: "table".into() };
    let strength = ViewRef { kind: "pact-goals".into(), view: "lines".into() };
    let sides = ViewRef { kind: "war-sides".into(), view: "default".into() };
    let country = OptionEntry { name: COUNTRY_OPTION.into(), label: "Country".into(), kind: OptionKind::Country, single_country: true, when: None };
    let catalogue = Catalogue {
        views: vec![
            entry(&goals, vec![country.clone(), option("pact", OptionKind::Row { unset: Unset::Follow }), option("kinds", OptionKind::Rows { unset: Unset::Every })]),
            entry(&strength, vec![country, option("pact", OptionKind::Row { unset: Unset::Follow })]),
            entry(&sides, vec![option("war", OptionKind::Row { unset: Unset::Choose })]),
        ],
        presets: Vec::new(),
        pages: Vec::new(),
        widgets: Default::default(),
    };

    let placed = catalogue.placement(&goals, PlacementId(1), None).unwrap();
    assert_eq!(placed.options.get("pact"), Some(&OptionValue::Row(None)), "a single choice starts unset");
    assert_eq!(placed.options.get("kinds"), Some(&OptionValue::Rows(Vec::new())), "an any-of choice starts empty");
    assert_eq!(catalogue.row_choice(&placed, "pact", None), Some(RowChoice::Unset(Unset::Follow)), "unset, the view's own rule decides: follow");
    assert_eq!(catalogue.row_choice(&placed, "kinds", None), Some(RowChoice::Unset(Unset::Every)));
    let war = catalogue.placement(&sides, PlacementId(2), None).unwrap();
    assert_eq!(catalogue.row_choice(&war, "war", None), Some(RowChoice::Unset(Unset::Choose)), "or must choose");
    assert_eq!(catalogue.row_choice(&placed, COUNTRY_OPTION, None), None, "a country option is not a choice of rows");

    let pick = Change::Option("pact".into(), OptionValue::Row(Some("pact#2".into())));
    assert!(catalogue.single_choice(&placed, &pick), "choosing one row closes the chooser, as a single country does");
    let chosen = catalogue.changed(&placed, pick).unwrap();
    assert_eq!(chosen.options.get("pact"), Some(&OptionValue::Row(Some("pact#2".into()))), "the saved value is the row's key");
    let hour_ten = |key: &str| ["pact#1", "pact#2"].contains(&key);
    let hour_forty = |key: &str| key == "pact#1";
    assert_eq!(catalogue.row_choice(&chosen, "pact", Some(&hour_ten)), Some(RowChoice::Chosen { held: vec!["pact#2".into()], gone: Vec::new() }));
    assert_eq!(catalogue.row_choice(&chosen, "pact", Some(&hour_forty)), Some(RowChoice::Chosen { held: Vec::new(), gone: vec!["pact#2".into()] }), "a key the hour does not hold is named gone, never another row");
    assert_eq!(catalogue.row_choice(&chosen, "pact", None), Some(RowChoice::Chosen { held: vec!["pact#2".into()], gone: Vec::new() }), "rows not yet read judge nothing gone");

    let kinds = Change::Option("kinds".into(), OptionValue::Rows(vec!["kind#3".into(), "kind#9".into()]));
    assert!(!catalogue.single_choice(&chosen, &kinds), "an any-of choice keeps its chooser open");
    let both = catalogue.changed(&chosen, kinds).unwrap();
    assert_eq!(catalogue.row_choice(&both, "kinds", Some(&|key: &str| key == "kind#3")), Some(RowChoice::Chosen { held: vec!["kind#3".into()], gone: vec!["kind#9".into()] }));

    for refused in [OptionValue::Row(Some("  ".into())), OptionValue::Country(Some("ZZA".into())), OptionValue::Rows(vec!["pact#1".into()])] {
        assert_eq!(catalogue.changed(&both, Change::Option("pact".into(), refused.clone())).unwrap_err().0, UNOFFERED, "{refused:?} is refused");
    }
    assert_eq!(catalogue.changed(&both, Change::Option("pact".into(), OptionValue::Row(None))).unwrap().options.get("pact"), Some(&OptionValue::Row(None)), "clearing returns to the view's rule");

    let mut document: PagesDocument = catalogue.document();
    document.pages[0].layout_mut().placements = vec![both.clone()];
    let restarted: PagesDocument = serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
    assert_eq!(restarted.pages[0].layout().placements[0].options.get("pact"), Some(&OptionValue::Row(Some("pact#2".into()))), "a restart keeps the chosen key");
    assert_eq!(restarted, document);

    let flipped = catalogue.changed(&both, Change::View(strength)).unwrap();
    assert_eq!(flipped.options.get("pact"), Some(&OptionValue::Row(Some("pact#2".into()))), "a sibling view offering the same choice keeps the key");
    assert_eq!(flipped.aside.get("kinds"), Some(&OptionValue::Rows(vec!["kind#3".into(), "kind#9".into()])), "and sets aside the choice it does not offer");
    assert_eq!(catalogue.changed(&flipped, Change::View(goals)).unwrap().options.get("kinds"), Some(&OptionValue::Rows(vec!["kind#3".into(), "kind#9".into()])), "which comes back on the flip back");
}
