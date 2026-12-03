use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use recording::{Clock, Generation};
use replay_data::{Hour, rows::TableId};
use viewer_layer_core::layers::{Inputs, Layer, Settling, View};
use viewer_layer_core::playhead_host::at_hour::{Composer, HourTables, LayerAt, Unread};
use viewer_layer_core::playhead_host::mirror::Mirrors;
use viewer_layer_core::test_support::dual::{Campaign, Rng, Ticking, campaign};

use super::Weather;

const HOURS: u32 = 200;

fn today(campaign: &Campaign, hour: Hour) -> BTreeMap<u32, usize> {
    let mut weather = Weather::new();
    let mut inputs = Inputs::new(&campaign.kinds, "weather");
    weather.inputs(&View::default(), &mut inputs).expect("the weather layer declares its regions");
    let mut mirrors = Mirrors::default();
    for (index, read) in inputs.into_tables() {
        drop(mirrors.insert(Box::new(campaign.old_mirror(TableId::ALL[index], &read.columns, read.keyed, hour))));
    }
    weather.compose(&mirrors).expect("the weather layer composes from today's mirrors");
    weather.settle(&mirrors, Settling::Whole).expect("the weather layer settles");
    weather.kinds()
}

fn shown(composer: &Composer) -> BTreeMap<u32, usize> {
    composer.layers()[0].any().downcast_ref::<Weather>().expect("the weather layer").kinds()
}

#[test]
fn the_weather_layer_reads_its_regions_through_the_reader_at_any_hour_as_it_does_today() {
    let campaign = campaign(81, &[TableId::WeatherRegions], HOURS);
    let tables = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let mut composer = Composer::new(tables, 0, vec![Box::new(Weather::new())], View::default());
    assert_eq!(composer.tables().interest().len(), 6, "the regions' keys and their five flags, and nothing else");
    let generation = Generation::new(0);
    let mut rng = Rng::new(82);
    let mut hour: Hour = 0;
    for _ in 0..80 {
        hour = match rng.below(3) {
            0 => (hour + 1).min(HOURS as Hour - 1),
            1 => (hour - 1 - rng.below(12) as Hour).max(0),
            _ => rng.below(u64::from(HOURS)) as Hour,
        };
        composer.compose(hour, &generation, None).expect("an hour on the line is composed");
        assert!(composer.exact(hour));
        assert_eq!(composer.state(0), LayerAt::Shown(hour));
        assert_eq!(shown(&composer), today(&campaign, hour), "the weather of hour {hour}");
    }
}

#[test]
fn a_late_hour_leaves_the_weather_layer_not_ready_and_never_shows_its_last_picture_as_current() {
    let campaign = campaign(83, &[TableId::WeatherRegions], HOURS);
    let clock = Arc::new(Ticking::new(Duration::from_millis(1)));
    let (reader, line) = campaign.clocked(Arc::clone(&clock) as Arc<dyn Clock>);
    let mut composer = Composer::new(HourTables::new(reader, line, Arc::clone(&campaign.kinds), None), 0, vec![Box::new(Weather::new())], View::default());
    let generation = Generation::new(0);
    assert_eq!(composer.compose(150, &generation, Some(clock.after(0))), Err(Unread::NotReady));
    assert_eq!(composer.state(0), LayerAt::NotReady);
    assert!(!composer.exact(150));
    composer.compose(20, &generation, None).expect("hour 20 is composed with no deadline");
    assert_eq!(composer.state(0), LayerAt::Shown(20));
    let at_twenty = shown(&composer);
    assert_eq!(composer.compose(HOURS as Hour - 1, &generation, Some(clock.after(0))), Err(Unread::NotReady));
    assert_eq!(composer.state(0), LayerAt::NotReady, "the picture of hour 20 is not the late hour's");
    assert!(!composer.exact(HOURS as Hour - 1) && !composer.exact(20));
    assert_eq!(shown(&composer), at_twenty, "a late answer reaches no layer");
    composer.compose(HOURS as Hour - 1, &generation, None).expect("the late hour is composed once there is time");
    assert_eq!(composer.state(0), LayerAt::Shown(HOURS as Hour - 1));
    assert_eq!(shown(&composer), today(&campaign, HOURS as Hour - 1));
}

#[test]
fn the_weather_layer_moved_hour_by_hour_by_the_reader_s_changes_equals_a_rebuild_at_each_hour() {
    let campaign = campaign(85, &[TableId::WeatherRegions], HOURS);
    let tables = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let mut composer = Composer::new(tables, 0, vec![Box::new(Weather::new())], View::default());
    let generation = Generation::new(0);
    let mut rng = Rng::new(86);
    let (mut hour, mut stepped): (Hour, u32) = (0, 0);
    for _ in 0..300 {
        let before = composer.hour();
        hour = match rng.below(10) {
            0..=6 => (hour + 1).min(HOURS as Hour - 1),
            7 => hour,
            8 => (hour + 2 + rng.below(20) as Hour).min(HOURS as Hour - 1),
            _ => rng.below(u64::from(HOURS)) as Hour,
        };
        composer.compose(hour, &generation, None).expect("an hour on the line is composed");
        if before.is_some_and(|before| before + 1 == hour) && composer.tables().visited().held > 0 {
            stepped += 1;
        }
        assert_eq!(composer.state(0), LayerAt::Shown(hour));
        let mut rebuilt = Composer::new(HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None), 0, vec![Box::new(Weather::new())], View::default());
        rebuilt.compose(hour, &generation, None).expect("the hour is composed whole");
        assert_eq!(shown(&composer), shown(&rebuilt), "the weather of hour {hour}, moved from {before:?}");
        assert_eq!(shown(&composer), today(&campaign, hour), "the weather of hour {hour}");
    }
    assert!(stepped > 100, "the layer was moved by the reader's changes {stepped} times");
}