use super::*;
use recorder_derive_framework::{
    forces::testing::store,
    framework::{Definitions, Writers},
};
use replay_columnar::{manifest::Status, store::Store};
use replay_data::temperature::{Content, Period, Province, Settings, TerrainModifier};
use std::sync::Arc;

fn content() -> Content {
    Content {
        provinces: vec![
            Province { active: false, neighbours: vec![], region: None, terrain: Ok(None) },
            Province { active: true, neighbours: vec![2], region: Some(7), terrain: Ok(Some(3)) },
            Province { active: true, neighbours: vec![1], region: Some(7), terrain: Err("terrain 9 is not in the recording's terrain list".to_owned()) },
        ],
        periods: [
            (7, Ok(vec![Period { start: 0, end: 1_130, minimum: -500_000, maximum: 1_200_000 }])),
            (8, Err("region 8 names no weather period".to_owned())),
        ]
        .into_iter()
        .collect(),
        settings: Settings { variation: 300_000, max_change: 100_000, smoothing: 50_000, change_smoothing: 20_000, provinces_per_update: 584, terrain: vec![TerrainModifier { terrain: 3, value: -200_000 }] },
    }
}

fn writers(definitions: Definitions) -> Writers {
    let mut writers = Writers::new(vec![Box::new(TemperatureContent)]);
    writers.define(definitions);
    writers.start_run();
    writers
}

fn run(store: &mut Store, writers: &mut Writers, hour: i32) {
    store.begin_hour(hour, if hour == 0 { &[b"x"] } else { &[] }).unwrap();
    store.settle();
    writers.hour(1, hour, hour == 0, store).unwrap();
}

#[test]
fn the_weather_content_is_recorded_as_plain_facts_that_give_back_the_same_content() {
    let (mut tables, mut derive) = (store(), writers(Definitions::read_none().with_temperature(Ok(Arc::new(content())))));
    run(&mut tables, &mut derive, 0);
    let view = tables.view(TableId::TemperatureContent.index());
    assert_eq!(view.status(), Status::Complete);
    let slots: Vec<u32> = view.rows().collect();
    assert_eq!(slots.len(), 1, "one row for the whole content");
    let bytes = view.list(0, slots[0]).expect("the content cell");
    let facts = <TemperatureFacts as replay_data::value::Value>::decode(&mut replay_data::codec::Decoder::new(bytes)).unwrap();
    assert_eq!(facts.content(), content(), "refusals and every province, period and setting survive the round trip");

    let (mut tables, mut derive) = (store(), writers(Definitions::read_none().with_temperature(Err("the weather files are unreadable".to_owned()))));
    run(&mut tables, &mut derive, 0);
    let Status::Unavailable { reason } = tables.view(TableId::TemperatureContent.index()).status() else { panic!("the table is withheld") };
    let reason = String::from_utf8_lossy(tables.view(TableId::TemperatureContent.index()).string(reason).unwrap()).into_owned();
    assert!(reason.contains("weather temperature content") && reason.contains("unreadable"), "{reason}");
}
