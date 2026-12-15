use super::*;

#[test]
fn a_region_reads_the_equal_weight_mean_of_its_provinces_truncated() {
    let temperatures = [1_000_000, -250_000, 400_001, 7];
    assert_eq!(region_mean(&[0, 1, 2], &temperatures), Some(383_333), "(10 - 2.5 + 4.00001) / 3, truncated");
    assert_eq!(region_mean(&[1, 3], &temperatures), Some(-124_996), "truncated toward zero, as the old widget divided");
    assert_eq!(region_mean(&[], &temperatures), None, "a region with no province has no temperature");
    assert_eq!(region_mean(&[0, 9], &temperatures), None, "a member the recording does not hold withholds the mean");
}

mod folded {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
    use dataset::level::Held;
    use dataset::testing::{Campaign, recording, snapshot};
    use dataset::{Facts, Names, Registration};
    use replay_data::rows::{ProvinceTemperature, Recorded, TableId, TemperatureContentRow, TemperatureFacts, WeatherProvinceRow};
    use replay_data::temperature::{Content, Province};
    use timeline::Span;
    use widget_data::model::RowKey;
    use widget_data::{Fixed, Value};

    use super::super::*;

    struct Regions {
        packed_weather: bool,
    }

    impl DefinitionSource for Regions {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
            Ok(None)
        }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
            Ok(None)
        }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
            Ok(None)
        }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
            Ok(None)
        }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
            Ok(None)
        }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
            Ok(None)
        }
        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            Ok((id == 10 || id == 20).then(|| StrategicRegion { name_key: format!("STRAT_ZQ_{id}"), sea: Ok(false), naval_terrain: None }))
        }
        fn temperature_content(&self) -> Result<Arc<Content>, String> {
            if !self.packed_weather {
                return Err("the recording's game facts hold no weather files".to_owned());
            }
            Ok(Arc::new(content()))
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(if self.packed_weather { b"test-temperature-regions-v2-packed" } else { b"test-temperature-regions-v2-bare" });
        }
    }

    fn content() -> Content {
        let province = |region: Option<u32>| Province { active: true, neighbours: Vec::new(), region, terrain: Ok(None) };
        Content { provinces: vec![province(None), province(Some(10)), province(Some(10)), province(Some(20))], ..Content::default() }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Stored {
        Recorded,
        Absent,
        NotInSession,
        Withheld,
    }

    fn campaign(stored: Stored, packed_weather: bool) -> Campaign {
        let recording = recording(1, |synthetic, hour| {
            let row = |id: u32, temperature: i64| WeatherProvinceRow { id, temperature: ProvinceTemperature::historical(temperature), ..Default::default() };
            let warm = i64::from(hour) * 100_000;
            snapshot(synthetic, TableId::WeatherProvinces, &[row(0, 0), row(1, 1_000_000 + warm), row(2, -500_000), row(3, -2_000_000)]);
            match stored {
                Stored::Recorded => snapshot(synthetic, TableId::TemperatureContent, &[TemperatureContentRow { slot: 0, content: Recorded::Value(TemperatureFacts::of(&content())) }]),
                Stored::Absent => {}
                Stored::NotInSession => synthetic.unavailable_unwritten(&[TableId::TemperatureContent], format!("TemperatureContent {}", replay_data::scope::NOT_IN_SESSION).as_bytes()).unwrap(),
                Stored::Withheld => synthetic.unavailable_unwritten(&[TableId::TemperatureContent], b"TemperatureContent was not read this hour").unwrap(),
            }
        });
        let mut names = Names::default();
        names.insert("STRAT_ZQ_10", "Korval Highlands");
        let facts = Facts { names: Arc::new(names), definitions: Arc::new(Definitions::with_source(Arc::new(Regions { packed_weather }))), ..Facts::default() };
        Campaign { facts, recording, stretches: vec![(0, 0, 5)], span: Span::new(0, 5).unwrap(), witnessed: BTreeMap::new() }
    }

    #[test]
    fn each_region_reads_the_mean_of_its_provinces_at_every_hour() {
        let camp = campaign(Stored::Recorded, false);
        let (registration, instance) = (Registration::Chain(&DATASET), WEATHER_TEMPERATURE.instance(WEATHER_TEMPERATURE.defaults()));
        let states = dataset_fixtures::states(&camp, registration, &instance);
        let series = dataset_fixtures::series(&camp, registration, &instance);
        let at = &states[&3];
        assert_eq!(at.missing, None);
        let column = at.table.column(COL_TEMPERATURE).unwrap();
        let highlands = at.table.position(&RowKey::from("#10")).unwrap();
        assert_eq!(at.table.cell(highlands, column).value().and_then(Value::measured), Fixed::new(400_000, DECIMALS).ok(), "(10 + 3 - 5) / 2 degrees at hour 3");
        assert_eq!(series.at(0, 10), Held::Value(250_000));
        assert_eq!(series.at(5, 20), Held::Value(-2_000_000), "a one-province region reads its province");
        assert!(at.table.position(&RowKey::from("#0")).is_none(), "no region holds province 0");

        for absent in [Stored::Absent, Stored::NotInSession] {
            let older = dataset_fixtures::states(&campaign(absent, true), registration, &instance);
            let highlands = older[&3].table.position(&RowKey::from("#10")).unwrap();
            assert_eq!(older[&3].table.cell(highlands, column).value().and_then(Value::measured), Fixed::new(400_000, DECIMALS).ok(), "a recording made before the content was recorded reads it from the weather files of its game facts, absent or not in its session");
        }
        let unread = dataset_fixtures::states(&campaign(Stored::Withheld, true), registration, &instance);
        assert!(unread[&3].missing.is_some(), "an hour whose recorded content was not read is unavailable, even with weather files in its game facts");
        let bare = dataset_fixtures::states(&campaign(Stored::Absent, false), registration, &instance);
        assert!(bare[&3].missing.is_some(), "with neither, the region temperature is not recorded");
    }
}
