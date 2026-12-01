use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{assert_pin, check_dataset, states};
use dataset::art::{self, EquipmentIcon};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_air::aces::{self, ACE_FULL_NAME_WHY, ACES, AIRCRAFT, AIRCRAFT_ART, COUNTRY, COUNTRY_TAG, KILLER, SINCE, STATUS, WING};
use native_air::aces_view;
use replay_data::rows::{
    AceDeath, AirAceRow, AirWingRow, CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, Recorded, TableId, TagNameRow, VariantDefinitionRow, WingEquipmentRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Program};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

const KRR_ID: u32 = 100;
const MNN_ID: u32 = 101;
const STRAY_ID: u32 = 999;

const WING_ONE: u64 = 501;
const VAR_ONE: u64 = 2001;
const VAR_TWO: u64 = 2002;

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish")), (2, ("QRR", "Qorrland"))] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: None });
    }
    let mut names = Names::default();
    names.insert("KRR_zq_plane", "Korr Pattern Interceptor");
    names.insert("zq_plane", "Zeqq Interceptor");
    Facts { identities: Arc::new(identities), names: Arc::new(names), ..Facts::default() }
}

fn synthetic_aces_campaign() -> Campaign {
    let recorded = recording(1, |synthetic, hour| {
        if hour == 10 {
            return;
        }
        snapshot(
            synthetic,
            TableId::TagNames,
            &["KRR", "MNN", "QRR"]
                .iter()
                .zip(0..)
                .map(|(tag, number)| TagNameRow { number, tag: tag.as_bytes().to_vec() })
                .collect::<Vec<_>>(),
        );
        if hour != 8 {
            let krr_holder = if hour >= 9 { holder("QRR", 2, 0, KRR_ID) } else { holder("KRR", 0, 0, KRR_ID) };
            snapshot(synthetic, TableId::TagHolders, &[krr_holder, holder("MNN", 1, 1, MNN_ID)]);
        }
        snapshot(
            synthetic,
            TableId::CountryLinks,
            &[CountryLinkRow { id: KRR_ID, canonical_slot: 0 }, CountryLinkRow { id: MNN_ID, canonical_slot: 1 }],
        );
        snapshot(
            synthetic,
            TableId::CountryAppearance,
            &[CountryAppearanceRow { country: KRR_ID, ..Default::default() }, CountryAppearanceRow { country: MNN_ID, ..Default::default() }],
        );
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_plane".to_vec() }]);
        snapshot(
            synthetic,
            TableId::VariantDefinitions,
            &[
                VariantDefinitionRow {
                    id: VAR_ONE,
                    equipment_token: 7,
                    creator_link: KRR_ID,
                    icon_active: 1,
                    icon_kind: 0,
                    icon: b"GFX_zq_plane".to_vec(),
                    ..Default::default()
                },
                VariantDefinitionRow {
                    id: VAR_TWO,
                    equipment_token: 7,
                    creator_link: KRR_ID,
                    display_name: b"Bramm Striker".to_vec(),
                    icon_active: 1,
                    icon_kind: 1,
                    icon: b".".to_vec(),
                    ..Default::default()
                },
            ],
        );
        if hour != 5 {
            snapshot(
                synthetic,
                TableId::AirWings,
                &[AirWingRow { id: WING_ONE, owner: KRR_ID, name: Recorded::Value(Some(b"Zeqq First Wing".to_vec())), ..Default::default() }],
            );
        }
        if hour != 6 {
            snapshot(
                synthetic,
                TableId::WingEquipment,
                &[
                    WingEquipmentRow { wing: WING_ONE, ordinal: 0, variant: VAR_ONE, amount_raw: 100_000 },
                    WingEquipmentRow { wing: WING_ONE, ordinal: 1, variant: VAR_TWO, amount_raw: 100_000 },
                ],
            );
        }
        if hour != 7 {
            let mut rows = vec![
                AirAceRow {
                    id: 101,
                    country: KRR_ID,
                    assigned_wing: WING_ONE,
                    alive: 1,
                    name: b"Trell".to_vec(),
                    surname: b"Vorr".to_vec(),
                    callsign: b"Bramm".to_vec(),
                    ..Default::default()
                },
                AirAceRow {
                    id: 102,
                    country: MNN_ID,
                    assigned_wing: 0,
                    alive: u8::from(hour < 4),
                    death: (hour >= 4).then_some(AceDeath { killer_ace: 101, killer_country: KRR_ID }),
                    name: b"Holv".to_vec(),
                    surname: b"Nerr".to_vec(),
                    callsign: Vec::new(),
                    ..Default::default()
                },
            ];
            if hour >= 3 {
                rows.push(AirAceRow {
                    id: 103,
                    country: STRAY_ID,
                    assigned_wing: 0,
                    alive: 1,
                    name: vec![0xff],
                    surname: b"Kolv".to_vec(),
                    callsign: Vec::new(),
                    ..Default::default()
                });
            }
            snapshot(synthetic, TableId::AirAces, &rows);
        }
    });
    Campaign {
        facts: facts(),
        recording: recorded,
        stretches: vec![(0, 0, 9), (0, 11, 13)],
        span: Span::new(0, 13).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn cell<'s>(state: &'s State, key: &str, col: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    let col = state.table.column(col).unwrap_or_else(|| panic!("column {col} missing"));
    state.table.cell(row, col)
}

#[test]
fn aces_dataset_tracks_wings_designs_first_seen_deaths_refusals_rekey_and_gap() {
    let campaign = synthetic_aces_campaign();
    let reg = Registration::Chain(&aces::DATASET);
    let instance = ACES.instance(ACES.defaults());
    let by_hour = states(&campaign, reg, &instance);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 0);
    assert!(matches!(
        cell(h0, "ace#101", dataset::NAME.key),
        Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Trell Vorr" && reason.as_str() == ACE_FULL_NAME_WHY
    ));
    assert_eq!(cell(h0, "ace#101", COUNTRY.key), &Cell::Text(TextValue::Known(Text::new("Korrland").unwrap())));
    assert_eq!(cell(h0, "ace#101", COUNTRY_TAG.key), &Cell::Text(TextValue::Known(Text::new("KRR#0").unwrap())));
    assert_eq!(cell(h0, "ace#101", WING.key), &Cell::Text(TextValue::Known(Text::new("Zeqq First Wing").unwrap())));
    assert_eq!(cell(h0, "ace#101", AIRCRAFT.key), &Cell::Text(TextValue::Known(Text::new("Korr Pattern Interceptor · Bramm Striker").unwrap())));
    assert_eq!(cell(h0, "ace#101", AIRCRAFT_ART.key), &Cell::Art(art::equipment(EquipmentIcon::Sprite("GFX_zq_plane"), "Korr Pattern Interceptor")));
    assert_eq!(cell(h0, "ace#101", SINCE.key), &Cell::Value(Value::known(Fixed::from(0))));
    assert_eq!(cell(h0, "ace#101", STATUS.key), &Cell::Text(TextValue::Known(Text::new("Alive").unwrap())));
    assert_eq!(cell(h0, "ace#101", KILLER.key), &Cell::Empty);
    assert_eq!(cell(h0, "ace#102", WING.key), &Cell::Text(TextValue::Known(Text::new("No wing").unwrap())));
    assert_eq!(cell(h0, "ace#102", AIRCRAFT.key), &Cell::Text(TextValue::Known(Text::new("None").unwrap())));

    let h3 = &by_hour[&3];
    assert_eq!(h3.population.unplaced, 1);
    assert!(h3.population.refused.is_some());
    assert_eq!(cell(h3, "ace#103", SINCE.key), &Cell::Value(Value::known(Fixed::from(3))));
    assert!(matches!(cell(h3, "ace#103", dataset::NAME.key), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("UTF-8")));
    assert!(matches!(cell(h3, "ace#103", COUNTRY.key), Cell::Text(TextValue::NotRecorded(_))));

    let h4 = &by_hour[&4];
    assert_eq!(cell(h4, "ace#102", STATUS.key), &Cell::Text(TextValue::Known(Text::new("Killed").unwrap())));
    assert_eq!(cell(h4, "ace#102", KILLER.key), &Cell::Text(TextValue::Known(Text::new("Trell Vorr (Korrland)").unwrap())));

    let h5 = &by_hour[&5];
    assert_eq!(h5.missing, None);
    assert!(matches!(cell(h5, "ace#101", WING.key), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("Air wings")));
    assert!(matches!(cell(h5, "ace#101", AIRCRAFT.key), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("Air wings")));

    let h6 = &by_hour[&6];
    assert_eq!(cell(h6, "ace#101", WING.key), &Cell::Text(TextValue::Known(Text::new("Zeqq First Wing").unwrap())));
    assert!(matches!(cell(h6, "ace#101", AIRCRAFT.key), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("Wing equipment")));

    assert!(by_hour[&7].missing.as_deref().is_some_and(|why| why.contains("Air aces")));
    assert!(by_hour[&8].missing.as_deref().is_some_and(|why| why.contains("Who holds")));

    let h9 = &by_hour[&9];
    assert_eq!(h9.missing, None);
    assert_eq!(cell(h9, "ace#101", COUNTRY_TAG.key), &Cell::Text(TextValue::Known(Text::new("QRR#0").unwrap())));
    assert_eq!(cell(h9, "ace#101", SINCE.key), &Cell::Value(Value::known(Fixed::from(0))));

    assert!(by_hour[&10].missing.is_some());
    let h11 = &by_hour[&11];
    assert_eq!(cell(h11, "ace#101", SINCE.key), &Cell::Value(Value::known(Fixed::from(11))));
}

#[test]
fn aces_view_projects_columns_sorts_by_since_warns_and_filters_by_country() {
    let campaign = synthetic_aces_campaign();
    let reg = Registration::Chain(&aces::DATASET);
    let instance = ACES.instance(ACES.defaults());
    let by_hour = states(&campaign, reg, &instance);
    let h4 = &by_hour[&4];

    let Program::Table(project) = aces_view::DEFAULT.program else { panic!("expected table program") };
    let all_opts = aces_view::DEFAULT.options([]).unwrap();
    let model = project(&all_opts, h4, &h4.population, &Beside::NONE, 4).unwrap();
    assert_eq!(model.len(), 3);
    assert!(!model.spec().warnings.is_empty());
    let since_idx = model.column("since").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(since_idx).unwrap(), widget_core::Direction::Descending)));

    let filtered_opts = aces_view::DEFAULT
        .options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR")]))])
        .unwrap();
    let filtered = project(&filtered_opts, h4, &h4.population, &Beside::NONE, 4).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered.rows().key(0).as_str(), "ace#101");
}

#[test]
fn aces_dataset_is_a_function_of_the_recording_and_pinned() {
    let campaign = synthetic_aces_campaign();
    let reg = Registration::Chain(&aces::DATASET);
    let instance = ACES.instance(ACES.defaults());
    check_dataset(&campaign, reg, &instance, &[4, 9]).unwrap();
    bake::carried::check_dataset(&campaign, reg, &instance, &[4, 9]).unwrap();
    assert_pin(&campaign, reg, &instance, &[4, 9], 1, "6557 bytes 4f7d8f2fd7324b77b60245665a160a3c358dde3fbc75eac9d70eb3edca9648e9");
}
