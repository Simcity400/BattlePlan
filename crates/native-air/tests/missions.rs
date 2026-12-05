use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{assert_pin, check_dataset, states};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_air::missions::{self, MISSIONS, WINGS};
use native_air::missions_view;
use replay_data::rows::{AirMissionCountRow, Recorded, TableId, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Program};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Fixed, Text, TextValue, Value};

const KRR_ID: u32 = 100;
const MNN_ID: u32 = 101;

struct RegionDefs;

impl DefinitionSource for RegionDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

    fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
        Ok((id == 42).then(|| StrategicRegion {
            name_key: "ZZ_AIR_42".to_owned(),
            sea: Ok(false),
            naval_terrain: None,
        }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"air-missions-defs/v1");
    }
}

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish")), (2, ("QRR", "Qorrland"))] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: None });
    }
    let mut names = Names::default();
    names.insert("AIRWING_MISSION_TYPE_AIR_SUPERIORITY", "Sky Cover");
    names.insert("AIRWING_MISSION_TYPE_CAS", "Ground Strike");
    names.insert("ZZ_AIR_42", "High Ridge");
    Facts {
        identities: Arc::new(identities),
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(RegionDefs))),
        ..Facts::default()
    }
}

fn empty_mission_row(slot: u32, region: u32, wings: i64) -> AirMissionCountRow {
    AirMissionCountRow {
        slot,
        region,
        wings,
        mission_0: Recorded::NotRecorded,
        mission_1: Recorded::NotRecorded,
        mission_2: Recorded::NotRecorded,
        mission_3: Recorded::NotRecorded,
        mission_4: Recorded::NotRecorded,
        mission_5: Recorded::NotRecorded,
        mission_6: Recorded::NotRecorded,
        mission_7: Recorded::NotRecorded,
        mission_8: Recorded::NotRecorded,
        mission_9: Recorded::NotRecorded,
        mission_10: Recorded::NotRecorded,
        mission_11: Recorded::NotRecorded,
        mission_12: Recorded::NotRecorded,
        mission_13: Recorded::NotRecorded,
        mission_14: Recorded::NotRecorded,
        mission_15: Recorded::NotRecorded,
        mission_16: Recorded::NotRecorded,
        mission_17: Recorded::NotRecorded,
    }
}

fn synthetic_missions_campaign() -> Campaign {
    let recorded = recording(1, |synthetic, hour| {
        if hour == 7 {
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
        if hour != 5 {
            let krr_holder = if hour >= 6 { holder("QRR", 2, 0, KRR_ID) } else { holder("KRR", 0, 0, KRR_ID) };
            snapshot(synthetic, TableId::TagHolders, &[krr_holder, holder("MNN", 1, 1, MNN_ID)]);
        }
        if hour != 4 {
            let mut rows = vec![
                AirMissionCountRow {
                    mission_0: Recorded::Value(if hour >= 3 { 120 } else { 100 }),
                    mission_1: Recorded::Value(50),
                    ..empty_mission_row(0, 42, 3)
                },
                AirMissionCountRow {
                    mission_0: Recorded::Value(80),
                    ..empty_mission_row(1, 42, 2)
                },
                AirMissionCountRow {
                    mission_0: Recorded::Value(10),
                    ..empty_mission_row(9, 15, 1)
                },
            ];
            if hour < 3 {
                rows.push(AirMissionCountRow {
                    mission_0: Recorded::Value(40),
                    mission_4: Recorded::Value(25),
                    ..empty_mission_row(0, 77, 1)
                });
            }
            snapshot(synthetic, TableId::AirMissionCounts, &rows);
        }
    });
    Campaign {
        facts: facts(),
        recording: recorded,
        stretches: vec![(0, 0, 6), (0, 8, 9)],
        span: Span::new(0, 9).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn cell<'s>(state: &'s State, key: &str, col: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    let col = state.table.column(col).unwrap_or_else(|| panic!("column {col} missing"));
    state.table.cell(row, col)
}

#[test]
fn missions_dataset_records_regional_counts_localised_labels_unplaced_refusals_rekey_and_gap() {
    let campaign = synthetic_missions_campaign();
    let reg = Registration::Chain(&missions::DATASET);
    let instance = MISSIONS.instance(MISSIONS.defaults());
    let by_hour = states(&campaign, reg, &instance);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 1);
    assert!(h0.population.refused.is_some());
    assert_eq!(h0.table.columns()[h0.table.column("m0").unwrap()].label.as_ref(), "Sky Cover");
    assert_eq!(h0.table.columns()[h0.table.column("m1").unwrap()].label.as_ref(), "Ground Strike");
    assert_eq!(h0.table.columns()[h0.table.column("m4").unwrap()].label.as_ref(), "Air Mission 5");

    assert_eq!(cell(h0, "KRR#0/42", dataset::NAME.key), &Cell::Text(TextValue::Known(Text::new("High Ridge").unwrap())));
    assert!(matches!(
        cell(h0, "KRR#0/77", dataset::NAME.key),
        Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Region 77" && reason.as_str().contains("absent")
    ));
    assert_eq!(cell(h0, "KRR#0/42", WINGS.key), &Cell::Value(Value::known(Fixed::from(3))));
    assert_eq!(cell(h0, "KRR#0/42", "m0"), &Cell::Value(Value::known(Fixed::from(100))));
    assert_eq!(cell(h0, "KRR#0/42", "m1"), &Cell::Value(Value::known(Fixed::from(50))));
    assert_eq!(cell(h0, "KRR#0/42", "m4"), &Cell::Empty);
    assert_eq!(cell(h0, "KRR#0/77", "m4"), &Cell::Value(Value::known(Fixed::from(25))));

    let h3 = &by_hour[&3];
    assert_eq!(cell(h3, "KRR#0/42", "m0"), &Cell::Value(Value::known(Fixed::from(120))));
    assert!(h3.table.position(&RowKey::from("KRR#0/77")).is_none());

    assert!(by_hour[&4].missing.as_deref().is_some_and(|why| why.contains("Air mission counts")));
    assert!(by_hour[&5].missing.as_deref().is_some_and(|why| why.contains("Who holds")));

    let h6 = &by_hour[&6];
    assert_eq!(h6.missing, None);
    assert!(h6.table.position(&RowKey::from("QRR#0/42")).is_some());
    assert!(h6.table.position(&RowKey::from("KRR#0/42")).is_none());

    assert!(by_hour[&7].missing.is_some());
    assert_eq!(by_hour[&8].missing, None);
}

#[test]
fn missions_view_requires_country_shows_only_flown_missions_and_sorts_by_wings() {
    let campaign = synthetic_missions_campaign();
    let reg = Registration::Chain(&missions::DATASET);
    let instance = MISSIONS.instance(MISSIONS.defaults());
    let by_hour = states(&campaign, reg, &instance);
    let h0 = &by_hour[&0];

    let Program::Stamped(views::Stamped::Table(project)) = missions_view::DEFAULT.program else { panic!("expected table program") };
    let unbound = missions_view::DEFAULT.options([]).unwrap();
    assert!(project(&unbound, h0, &h0.population, &Beside::NONE, 0).is_err());

    let chosen = missions_view::DEFAULT
        .options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))])
        .unwrap();
    let model = project(&chosen, h0, &h0.population, &Beside::NONE, 0).unwrap();
    let col_keys: Vec<&str> = model.columns().iter().map(|c| c.key.as_ref()).collect();
    assert_eq!(&col_keys[1..], &["region", "m0", "m1", "m4", "wings"]);
    assert_eq!(model.len(), 2);
    let wings_idx = model.column("wings").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(wings_idx).unwrap(), widget_core::Direction::Descending)));
}

#[test]
fn missions_dataset_is_a_function_of_the_recording_and_pinned() {
    let campaign = synthetic_missions_campaign();
    let reg = Registration::Chain(&missions::DATASET);
    let instance = MISSIONS.instance(MISSIONS.defaults());
    check_dataset(&campaign, reg, &instance, &[3, 6]).unwrap();
    assert_pin(&campaign, reg, &instance, &[3, 6], 2, "2873 bytes 753cff63104de97b40d6ba662a99edb907ac5891f87f1ed0b76563b8467b4e6f");
}
