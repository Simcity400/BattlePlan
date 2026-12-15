use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{states};
use dataset::art::{self, EquipmentIcon};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, Sprite, TokenOf};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Arg, Facts, Identities, Identity, NameSource, Names, Registration, State};
use native_air::aces::{self, ACES, AIRCRAFT, AIRCRAFT_ART, COUNTRY, COUNTRY_TAG, KILLED_AT, KILLER, SINCE, STATUS, WING};
use native_air::aces_view;
use replay_data::rows::{
    AceDeath, AirAcePortraitInputs, AirAcePresentation, AirAceRow, AirWingRow, CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, Recorded, TableId, TagNameRow, VariantDefinitionRow, WingEquipmentRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Program};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

const KRR_ID: u32 = 100;
const MNN_ID: u32 = 101;
const STRAY_ID: u32 = 999;

const WING_ONE: u64 = 501;
const VAR_ONE: u64 = 2001;
const VAR_TWO: u64 = 2002;

struct AceNames;

impl NameSource for AceNames {
    fn lookup(&self, key: &str) -> Result<Option<String>, String> {
        Ok(match key {
            "KRR_zq_plane" => Some("Korr Pattern Interceptor".to_owned()),
            "zq_plane" => Some("Zeqq Interceptor".to_owned()),
            "ACE_FULL_NAME" => Some("$SUR$, $NAME$".to_owned()),
            _ => None,
        })
    }

    fn format(&self, key: &str, args: &[(&str, Arg<'_>)]) -> Result<Option<String>, String> {
        let Some(mut text) = self.lookup(key)? else { return Ok(None) };
        for &(name, arg) in args {
            if let Arg::Text(value) = arg {
                text = text.replace(&format!("${name}$"), value);
            }
        }
        Ok(Some(text))
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"air-aces-names/v1");
    }
}

struct AceDefs;

impl DefinitionSource for AceDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

    fn sprite(&self, name: &str) -> Result<Option<Sprite>, String> {
        Ok(match name {
            "GFX_KRR_ace_Trell_Vorr" => Some(Sprite { texture: Some("gfx/aces/trell.dds".to_owned()), frames: 1 }),
            "GFX_zz_west_ace_f_0" => Some(Sprite { texture: Some("gfx/aces/west_f_0.dds".to_owned()), frames: 1 }),
            "GFX_zz_west_ace_f_1" => Some(Sprite { texture: Some("gfx/aces/west_f_1.dds".to_owned()), frames: 1 }),
            _ => None,
        })
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"air-aces-defs/v1");
    }
}

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish")), (2, ("QRR", "Qorrland"))] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: None });
    }
    Facts {
        identities: Arc::new(identities),
        names: Arc::new(Names::with_source(Arc::new(AceNames))),
        definitions: Arc::new(Definitions::with_source(Arc::new(AceDefs))),
        ..Facts::default()
    }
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
        let links = [CountryLinkRow { id: KRR_ID, canonical_slot: 0 }, CountryLinkRow { id: MNN_ID, canonical_slot: 1 }];
        snapshot(synthetic, TableId::CountryLinks, &links[..if hour >= 12 { 1 } else { 2 }]);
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
                    presentation: Recorded::Value(Some(AirAcePresentation {
                        gender: 1,
                        pool_index: 3,
                        definition: None,
                        portrait: Some(AirAcePortraitInputs {
                            cached: None,
                            culture: Some(b"zz_west".to_vec()),
                            fallback: None,
                        }),
                    })),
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
    dataset_fixtures::read_again_at_a_load(&campaign, reg, &instance, (0, 0), 4, 9);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 0);
    assert_eq!(cell(h0, "ace#101", dataset::NAME.key), &Cell::Text(TextValue::Known(Text::new("Vorr, Trell").unwrap())));
    assert_eq!(cell(h0, "ace#101", dataset::ART.key), &Cell::Art(art::sprite("GFX_KRR_ace_Trell_Vorr", "KRR")));
    assert_eq!(cell(h0, "ace#102", dataset::ART.key), &Cell::Art(art::sprite("GFX_zz_west_ace_f_1", "MNN")));
    assert_eq!(cell(h0, "ace#101", COUNTRY.key), &Cell::Text(TextValue::Known(Text::new("Korrland").unwrap())));
    assert_eq!(cell(h0, "ace#101", COUNTRY_TAG.key), &Cell::Text(TextValue::Known(Text::new("KRR#0").unwrap())));
    assert_eq!(cell(h0, "ace#101", WING.key), &Cell::Text(TextValue::Known(Text::new("Zeqq First Wing").unwrap())));
    assert_eq!(cell(h0, "ace#101", AIRCRAFT.key), &Cell::List(["Korr Pattern Interceptor", "Bramm Striker"].map(|name| TextValue::Known(Text::new(name).unwrap())).into()), "each design is one item, in equipment order");
    assert_eq!(cell(h0, "ace#101", AIRCRAFT_ART.key), &Cell::Art(art::equipment(EquipmentIcon::Sprite("GFX_zq_plane"), "Korr Pattern Interceptor")));
    assert_eq!(cell(h0, "ace#101", SINCE.key), &Cell::Value(Value::known(Fixed::from(0))));
    assert_eq!(cell(h0, "ace#101", STATUS.key), &Cell::Text(TextValue::Known(Text::new("Alive").unwrap())));
    assert_eq!(cell(h0, "ace#101", KILLER.key), &Cell::Empty);
    assert_eq!(cell(h0, "ace#102", WING.key), &Cell::Text(TextValue::Known(Text::new("No Wing").unwrap())));
    assert_eq!(cell(h0, "ace#102", AIRCRAFT.key), &Cell::List(Arc::from([])), "an unassigned ace flies no aircraft");

    let h3 = &by_hour[&3];
    assert_eq!(h3.population.unplaced, 1);
    assert!(h3.population.refused.is_some());
    assert_eq!(cell(h3, "ace#103", SINCE.key), &Cell::Value(Value::known(Fixed::from(3))));
    assert!(matches!(cell(h3, "ace#103", dataset::NAME.key), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().contains("UTF-8")));
    assert!(matches!(cell(h3, "ace#103", COUNTRY.key), Cell::Text(TextValue::NotRecorded(_))));

    let h4 = &by_hour[&4];
    assert_eq!(cell(h4, "ace#102", STATUS.key), &Cell::Text(TextValue::Known(Text::new("Killed").unwrap())));
    assert_eq!(cell(h4, "ace#102", KILLER.key), &Cell::Text(TextValue::Known(Text::new("Vorr, Trell (Korrland)").unwrap())));
    assert_eq!(cell(h4, "ace#102", KILLED_AT.key), &Cell::Value(Value::known(Fixed::from(4))), "killed at the first read that saw it dead after one that saw it alive");
    assert_eq!(cell(h4, "ace#101", KILLED_AT.key), &Cell::Empty);

    let h5 = &by_hour[&5];
    assert_eq!(h5.missing, None);
    assert!(matches!(cell(h5, "ace#101", WING.key), Cell::Text(TextValue::NotRecorded(why)) if why.as_str().ends_with("at this hour")));
    assert!(matches!(cell(h5, "ace#101", AIRCRAFT.key), Cell::List(items) if matches!(&items[..], [TextValue::NotRecorded(_)])));

    let h6 = &by_hour[&6];
    assert_eq!(cell(h6, "ace#101", WING.key), &Cell::Text(TextValue::Known(Text::new("Zeqq First Wing").unwrap())));
    assert!(matches!(cell(h6, "ace#101", AIRCRAFT.key), Cell::List(items) if matches!(&items[..], [TextValue::NotRecorded(_)])));

    assert!(by_hour[&7].missing.as_deref().is_some_and(|why| why.contains("Aces are")));
    assert!(by_hour[&8].missing.as_deref().is_some_and(|why| why.contains("Countries are")));

    let h9 = &by_hour[&9];
    assert_eq!(h9.missing, None);
    assert_eq!(cell(h9, "ace#101", COUNTRY_TAG.key), &Cell::Text(TextValue::Known(Text::new("QRR#0").unwrap())));
    assert_eq!(cell(h9, "ace#101", SINCE.key), &Cell::Value(Value::known(Fixed::from(0))));
    assert_eq!(cell(h9, "ace#102", KILLER.key), &Cell::Text(TextValue::Known(Text::new("Vorr, Trell (Korrland)").unwrap())), "the killer country is the one that held its slot when the ace was killed, though Qorrland holds it now");
    assert_eq!(cell(h9, "ace#102", KILLED_AT.key), &Cell::Value(Value::known(Fixed::from(4))));

    assert!(by_hour[&10].missing.is_some());
    let h11 = &by_hour[&11];
    assert_eq!(cell(h11, "ace#101", SINCE.key), &Cell::Value(Value::known(Fixed::from(11))));
    assert!(matches!(cell(h11, "ace#102", KILLED_AT.key), Cell::Value(Value::NotRecorded(_))), "an ace first read already killed has no recorded hour of death");
    assert_eq!(cell(h11, "ace#102", KILLER.key), &Cell::Text(TextValue::Known(Text::new("Vorr, Trell (Qorrland)").unwrap())), "and its killer country is named at that first read");
    assert_eq!(cell(h11, "ace#102", COUNTRY_TAG.key), &Cell::Text(TextValue::Known(Text::new("MNN#1").unwrap())));
    assert_eq!(h11.population.unplaced, 1);

    let h12 = &by_hour[&12];
    assert_eq!(cell(h12, "ace#102", COUNTRY_TAG.key), &Cell::Empty, "an hour whose only change is the ace's country losing its link places the ace nowhere");
    assert!(matches!(cell(h12, "ace#102", COUNTRY.key), Cell::Text(TextValue::NotRecorded(_))));
    assert_eq!(h12.population.unplaced, 2);
}

#[test]
fn aces_view_projects_columns_sorts_by_since_warns_and_filters_by_country() {
    let campaign = synthetic_aces_campaign();
    let reg = Registration::Chain(&aces::DATASET);
    let instance = ACES.instance(ACES.defaults());
    let by_hour = states(&campaign, reg, &instance);
    let h4 = &by_hour[&4];

    let Program::Stamped(views::Stamped::Table(project)) = aces_view::DEFAULT.program else { panic!("expected table program") };
    let all_opts = aces_view::DEFAULT.options([]).unwrap();
    let model = project(&all_opts, h4, &h4.population, &Beside::NONE, 4).unwrap();
    assert_eq!(model.len(), 3);
    assert_eq!(model.spec().noun.as_ref().map(|(one, many)| (&**one, &**many)), Some(("Ace", "Aces")), "the foot counts aces, not the countries beside them");
    let wing_col = model.column("wing").unwrap();
    assert!((0..model.len()).all(|row| matches!(model.rows().cell(row, wing_col), widget_models::table::TableCell::Who(who) if who.note.is_none())), "the air wing is named alone; its aircraft are listed once, in the hover");
    assert!(!model.spec().warnings.is_empty());
    let since_idx = model.column("since").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(since_idx).unwrap(), widget_data::Direction::Descending)));

    let filtered_opts = aces_view::DEFAULT
        .options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR")]))])
        .unwrap();
    let filtered = project(&filtered_opts, h4, &h4.population, &Beside::NONE, 4).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered.rows().key(0).as_str(), "ace#101");
    let ace_col = filtered.column("ace").unwrap();
    assert!(matches!(filtered.rows().cell(0, ace_col), widget_models::table::TableCell::Who(who) if who.art.as_ref() == Some(&art::sprite("GFX_KRR_ace_Trell_Vorr", "KRR"))));

    for (key, shown) in [("ace", true), ("country", true), ("wing", true), ("since", true), ("aircraft", false), ("status", false), ("killer", false)] {
        assert_eq!(model.column(key).is_some(), shown, "the default columns are the ace, country, air wing and ace since; {key} is {}", if shown { "one" } else { "in the hover" });
    }
    let tips: Vec<&str> = filtered.rows().info(0).tips.iter().map(|line| &*line.label).collect();
    for label in ["Aircraft", "Status"] {
        assert!(tips.contains(&label), "the hover gives {label}: {tips:?}");
    }
    assert!(!tips.contains(&"Became an Ace"), "the date is the Ace Since column's, never repeated under another name: {tips:?}");
    let plane = |name: &str| TextValue::Known(widget_data::Text::new(name).unwrap());
    let listed = |planes: &[&str]| aces_view::aircraft_list(&planes.iter().map(|name| plane(name)).collect::<Vec<_>>()).text().map(|t| t.as_str().to_owned());
    assert_eq!(listed(&["Bf 109", "Bf 109", "Bf 109", "Ju 87"]), Some("Bf 109 \u{d7}3 \u{b7} Ju 87".to_owned()), "repeated aircraft are listed once with their count");
    assert_eq!(listed(&["A", "B", "C", "D", "E"]), Some("A \u{b7} B \u{b7} C \u{b7} +2 More".to_owned()), "and the list stops at three");
    assert_eq!(listed(&["Bf 109 \u{b7} Ju 87"]), Some("Bf 109 \u{b7} Ju 87".to_owned()), "a design's own name is one aircraft, whatever it contains");
    assert_eq!(listed(&[]), Some("None".to_owned()), "a wing with no aircraft says so");
    let unread = widget_data::Reason::new("Equipment names were not recorded at this hour").unwrap();
    let some = aces_view::aircraft_list(&[plane("Bf 109"), TextValue::NotRecorded(unread.clone())]);
    assert!(matches!(&some, TextValue::Partial { text, reason, .. } if text.as_str() == "Bf 109" && *reason == unread), "a design with no name leaves the list partial, with its reason: {some:?}");
    assert_eq!(aces_view::aircraft_list(&[TextValue::NotRecorded(unread.clone())]), TextValue::NotRecorded(unread), "and with no name at all the aircraft are not recorded");
    let mennish = aces_view::DEFAULT.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("MNN")]))]).unwrap();
    let killed = project(&mennish, h4, &h4.population, &Beside::NONE, 4).unwrap();
    let lines: Vec<(String, Option<String>)> = killed.rows().info(0).tips.iter().map(|line| (line.label.to_string(), match &line.figure { widget_models::table::TipFigure::Text(text) => text.text().map(|t| t.as_str().to_owned()), widget_models::table::TipFigure::Value(..) => None })).collect();
    let at = |label: &str| lines.iter().position(|(l, _)| l == label).unwrap_or_else(|| panic!("no {label} line: {lines:?}"));
    assert_eq!(lines[at("Killed")].1.as_deref(), Some(widget_data::date::format_day(4).as_str()), "the hover dates the death");
    assert_eq!(lines[at("Killed By")].1.as_deref(), Some("Vorr, Trell (Korrland)"));
    assert!(at("Status") < at("Killed") && at("Killed") < at("Killed By"));
}

#[test]
fn aces_dataset_is_a_function_of_the_recording_and_pinned() {
    let campaign = synthetic_aces_campaign();
    let reg = Registration::Chain(&aces::DATASET);
    let instance = ACES.instance(ACES.defaults());
    dataset_fixtures::shapes::property(&campaign, reg, &instance, 16).unwrap();
}
