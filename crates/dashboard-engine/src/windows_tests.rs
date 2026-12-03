use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::level::{Bucket, Held, RECORDED};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Instance, Registration};
use replay_data::rows::{AirForceTotalRow, Recorded as Cell, TableId};
use timeline::Span;
use views::{Base, Gain, Scope};
use widget_core::model::series::flag;

use crate::core::Request;
use crate::live::{Generation, Live, Recorded, Recording, Refusal, WindowAsk};

struct Held1(Campaign);

impl Recorded for Held1 {
    fn recording(&self) -> &Recording {
        &self.0.recording
    }

    fn branch(&self) -> u64 {
        1
    }

    fn stretches(&self) -> &[(u32, i32, i32)] {
        &self.0.stretches
    }

    fn span(&self) -> Span {
        self.0.span
    }

    fn facts(&self) -> &Facts {
        &self.0.facts
    }

    fn scoped(&self, work: &mut dyn FnMut()) {
        work();
    }
}

const HOURS: i32 = 1_440;
const DARK: std::ops::RangeInclusive<i32> = 400..=405;

fn air_forces() -> Campaign {
    let recorded = recording(2, |synthetic, ordinal| {
        let hour = i32::try_from(ordinal).unwrap();
        if DARK.contains(&hour) {
            return;
        }
        let mut rows = vec![
            AirForceTotalRow { slot: 0, roster_planes: Cell::Value(i64::from((hour * 7) % 50)), ..Default::default() },
            AirForceTotalRow { slot: 1, roster_planes: Cell::Value(i64::from(hour / 24)), ..Default::default() },
            AirForceTotalRow { slot: 3, roster_planes: if hour % 37 < 5 { Cell::NotRecorded } else { Cell::Value(i64::from(hour / 10)) }, ..Default::default() },
            AirForceTotalRow { slot: 4, roster_planes: Cell::Value(9), ..Default::default() },
        ];
        if (hour / 100) % 3 != 1 {
            rows.push(AirForceTotalRow { slot: 2, roster_planes: Cell::Value(i64::from(hour % 13)), ..Default::default() });
        }
        if hour >= 700 {
            rows.push(AirForceTotalRow { slot: 5, roster_planes: Cell::Value(i64::from(1_000 - hour / 3)), ..Default::default() });
        }
        snapshot(synthetic, TableId::AirForceTotals, &rows);
    });
    Campaign { facts: Facts::default(), recording: recorded, stretches: vec![(0, 0, 899), (0, 960, HOURS - 1)], span: Span::new(0, HOURS - 1).unwrap(), witnessed: BTreeMap::new() }
}

fn air_force() -> (Registration, Instance) {
    let registration = Registration::Stream(&native_world::air_force::DATASET);
    let descriptor = registration.descriptor();
    (registration, descriptor.instance(descriptor.defaults()))
}

fn shown(buckets: &BTreeMap<u64, Bucket>) -> BTreeMap<u64, Bucket> {
    buckets.iter().filter(|(_, bucket)| bucket.sum.flags & !(flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER) != 0).map(|(key, bucket)| (*key, bucket.clone())).collect()
}

fn scope(px: u32, trailing: Option<u32>, zoom: Option<(i32, i32)>) -> Scope {
    Scope { trailing, px, zoom, log: None }
}

#[test]
fn a_chart_window_from_the_pyramid_equals_the_window_from_levels() {
    let campaign = air_forces();
    let (registration, instance) = air_force();
    let span = campaign.span;
    let live = Live::new(Arc::new(Held1(campaign)), catalogue::dataset, catalogue::recorded_series);
    let asked = [
        (scope(100, None, None), HOURS - 1),
        (scope(100, None, None), 1_000),
        (scope(100, None, None), 930),
        (scope(100, None, None), 37),
        (scope(10, None, None), HOURS - 1),
        (scope(600, None, None), 1_200),
        (scope(1, None, None), HOURS - 1),
        (scope(50, Some(300), None), 1_200),
        (scope(40, None, Some((100, 700))), HOURS - 1),
    ];
    let campaign = air_forces();
    for (scope, hour) in asked {
        let (first, last, shift) = crate::windows::shape(span, &scope, hour);
        let baked = bake::testing::chart(&campaign, registration, &instance, first, last, shift);
        let ask = WindowAsk { instance: instance.clone(), at: live.at(hour), scope: scope.clone() };
        let answer = match live.windows(&[ask], &Generation::new(2)).remove(0) {
            Ok(answer) => answer,
            Err(refusal) => panic!("{scope:?} at hour {hour} is refused: {refusal:?}"),
        };
        assert_eq!((answer.first, answer.last, answer.shift, answer.generation), (first, last, shift, 2), "{scope:?} at hour {hour}: the window's shape");
        let Base::Series(read) = &answer.slice.window.base else { panic!("{scope:?} at hour {hour}: a chart window holds a series") };
        assert_eq!((read.shift, read.first, read.closed.len()), (baked.shift, baked.first, baked.closed.len()), "{scope:?} at hour {hour}: the same buckets");
        assert_eq!(answer.coverage.len(), read.closed.len(), "{scope:?} at hour {hour}: every closed bucket says what it covers");
        for (at, (pyramid, levels)) in read.closed.iter().zip(&baked.closed).enumerate() {
            assert_eq!(shown(pyramid), shown(levels), "{scope:?} at hour {hour}: bucket {} differs between the pyramid and the levels", baked.first + at as i64);
        }
        assert_eq!(read.entered, baked.entered, "{scope:?} at hour {hour}: what enters the open bucket");
        let gains = answer.slice.window.gains(None, last, |gains| gains.to_vec());
        let levels: Vec<(i32, Gain)> = baked.gains.iter().map(|gain| match gain {
            dataset::chart_read::Gain::Hour { hour, .. } => (*hour, Gain::Series(gain.clone())),
            dataset::chart_read::Gain::Closed { bucket } => panic!("the open bucket closes no bucket, yet bucket {bucket} closed"),
        }).collect();
        assert_eq!(gains, levels, "{scope:?} at hour {hour}: the open bucket's hours");
    }
}

#[test]
fn a_window_bucket_says_which_hours_were_recorded_dark_and_between_sessions() {
    let (_, instance) = air_force();
    let live = Live::new(Arc::new(Held1(air_forces())), catalogue::dataset, catalogue::recorded_series);
    let ask = WindowAsk { instance, at: live.at(HOURS - 1), scope: scope(10, None, None) };
    let answer = live.windows(&[ask], &Generation::default()).remove(0).expect("the whole campaign charts");
    let total = |pick: fn(&crate::live::Coverage) -> u32| answer.coverage.iter().map(pick).sum::<u32>();
    assert_eq!(total(|c| c.hours), total(|c| c.recorded) + total(|c| c.unrecorded) + total(|c| c.gap), "every hour of a closed bucket is recorded, unrecorded or between sessions");
    assert_eq!(total(|c| c.unrecorded), 6, "the six hours without the table are unrecorded, never zero");
    assert_eq!(total(|c| c.gap), 60, "the hours between the two sessions are a gap");
    let Base::Series(read) = &answer.slice.window.base else { panic!("a chart window holds a series") };
    let dark: Vec<&Bucket> = read.closed.iter().filter_map(|buckets| buckets.get(&RECORDED)).filter(|recorded| recorded.dark.is_some()).collect();
    assert!(!dark.is_empty() && dark.iter().all(|recorded| recorded.sum.flags & flag::MISSING != 0), "a bucket holding dark hours marks the recording's coverage missing there");
}

#[test]
fn a_series_hour_is_read_live_and_equals_the_baked_hour() {
    let campaign = air_forces();
    let (registration, instance) = air_force();
    let baked = bake::testing::series(&campaign, registration, &instance);
    let live = Live::new(Arc::new(Held1(air_forces())), catalogue::dataset, catalogue::recorded_series);
    for hour in [0, 1, 36, 37, 300, 400, 403, 406, 699, 700, 899, 960, 1_200, HOURS - 1] {
        let mut expected: BTreeMap<u64, Held> = baked.keys(hour).clone();
        expected.insert(RECORDED, baked.dark(hour).cloned().map_or(Held::Value(1), Held::Dark));
        let expected = views::series::state(instance.descriptor, &expected);
        match live.answer(&[crate::live::Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::default()).remove(0) {
            Ok(answer) => assert!(*answer.state == *expected, "{instance} at hour {hour}: the live hour differs from the baked hour"),
            Err(refusal) => panic!("{instance} at hour {hour}: {refusal:?}"),
        }
    }
    assert!(matches!(live.answer(&[crate::live::Ask { instance: instance.clone(), at: live.at(930), sort: None, rows: None }], &Generation::default()).remove(0), Err(Refusal::Gap(_))), "an hour between sessions is a named gap");
}

#[test]
fn only_recorded_columns_are_charted_live_and_logs_never_are() {
    let (_, air) = air_force();
    let window = |log: Option<views::LogAsk>| Request { source: 0, hour: 10, generation: 0, serial: 0, window: Some(Scope { trailing: None, px: 100, zoom: None, log }) };
    assert!(crate::live::serves(catalogue::dataset, catalogue::recorded_series, &air, &window(None)), "a slot-keyed series over a summarized column is charted live");
    assert!(!crate::live::serves(catalogue::dataset, catalogue::recorded_series, &air, &window(Some(views::LogAsk { offset: 0, limit: 10, filter: None }))), "a series is never read as a log");
    let power = catalogue::dataset("politics.political-power").expect("political power is registered").descriptor();
    assert!(!crate::live::serves(catalogue::dataset, catalogue::recorded_series, &power.instance(power.defaults()), &window(None)), "a series keyed through who holds each tag stays prepared");
    for name in ["air.force-size", "naval.navy-size", "world.territory"] {
        let registration = catalogue::dataset(name).unwrap_or_else(|| panic!("{name} is registered"));
        assert!(catalogue::read_live(registration), "{name} is read whole from the recording");
    }
}
