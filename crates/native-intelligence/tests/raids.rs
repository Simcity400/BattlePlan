use std::collections::BTreeMap;

use bake::testing::{Dark, Held};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Registration};
use native_intelligence::raid_tally;
use native_intelligence::raids::{self, RAIDS};
use replay_data::rows::{RaidRow, TableId};
use timeline::Span;
use views::Param;

const PREPARING: i32 = 2;
const PREPARED: i32 = 3;
const UNDER_WAY: i32 = 4;
const ENDED: i32 = 5;

fn raid(id: u32, raider: u32, phase: i32, outcome: i32, travelled: Option<i64>) -> RaidRow {
    RaidRow { reference_type: 1, id, parent_slot: raider, phase, outcome, travelled, ..Default::default() }
}

fn raids_at(hour: u32) -> Vec<RaidRow> {
    let mut rows = Vec::new();
    match hour {
        0 => rows.push(raid(1, 0, PREPARING, 0, None)),
        1 => rows.extend([raid(1, 0, PREPARING, 0, None), raid(2, 1, PREPARED, 0, Some(5))]),
        2 => rows.extend([raid(1, 0, UNDER_WAY, 0, None), raid(2, 1, PREPARED, 0, Some(9))]),
        3 => rows.extend([raid(1, 0, ENDED, 3, Some(9)), raid(2, 1, ENDED, 2, Some(9))]),
        4 => rows.push(raid(2, 1, ENDED, 2, Some(9))),
        5 => rows.push(raid(3, 0, UNDER_WAY, 0, None)),
        6 | 7 => rows.push(raid(3, 0, ENDED, 4, Some(3))),
        9 => rows.push(raid(1, 0, UNDER_WAY, 0, None)),
        10 => rows.push(raid(1, 0, PREPARING, 0, None)),
        11 => rows.push(raid(1, 0, UNDER_WAY, 0, None)),
        12 | 13 | 16..=29 => rows.push(raid(1, 1, UNDER_WAY, 0, None)),
        _ => {}
    }
    rows.sort_by_key(|r| (u64::from(r.id) << 32) | u64::from(r.reference_type));
    rows
}

fn campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        if hour != 8 {
            snapshot(synthetic, TableId::Raids, &raids_at(hour));
        }
    });
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 13), (0, 16, 29)], span: Span::new(0, 29).unwrap(), witnessed: BTreeMap::new() }
}

fn read(count: &str) -> bake::testing::SeriesHours {
    let registration = Registration::Stream(&raids::DATASET);
    let instance = RAIDS.instance(RAIDS.params([("count", count)]).unwrap());
    bake::testing::series(&campaign(), registration, &instance)
}

#[test]
fn raids_launched_are_counted_once_per_raid_and_start_again_after_a_break() {
    let read = read("launched");
    assert_eq!(read.at(0, 0), Held::Absent, "a raid still preparing is not launched");
    assert_eq!(read.at(1, 1), Held::Value(1), "a raid travelling is launched");
    assert_eq!(read.at(1, 0), Held::Absent);
    assert_eq!(read.at(2, 0), Held::Value(1));
    assert_eq!(read.at(4, 0), Held::Value(1), "an ended raid is not counted twice");
    assert_eq!(read.at(5, 0), Held::Value(2));
    assert_eq!(read.at(7, 1), Held::Value(1));
    assert!(matches!(read.dark(8), Some(Dark::Blind(why)) if why.contains("not recorded")));
    assert_eq!(read.at(9, 0), Held::Value(1), "the count starts again after an hour Raids is not complete");
    assert_eq!(read.at(9, 1), Held::Absent);
    assert_eq!(read.at(10, 0), Held::Value(1), "a raid whose phase goes back is a new raid, not yet launched");
    assert_eq!(read.at(11, 0), Held::Value(2));
    assert_eq!(read.at(12, 1), Held::Value(1), "a raid id taken by another raider is a new raid");
    assert_eq!(read.at(12, 0), Held::Value(2));
    assert!(matches!(read.dark(14), Some(Dark::Gap(_))));
    assert_eq!(read.at(16, 1), Held::Value(1));
    assert_eq!(read.at(16, 0), Held::Absent, "the count starts again after a gap");
    assert_eq!(read.at(29, 1), Held::Value(1));
}

#[test]
fn raids_succeeded_count_success_and_critical_success_only() {
    let read = read("succeeded");
    assert_eq!(read.at(2, 0), Held::Absent);
    assert_eq!(read.at(3, 0), Held::Value(1));
    assert_eq!(read.at(3, 1), Held::Absent, "a limited success is not a success");
    assert_eq!(read.at(6, 0), Held::Value(2));
    assert_eq!(read.at(9, 0), Held::Absent);
}

#[test]
fn raid_tally_lines_read_the_chosen_count() {
    let view = &raid_tally::LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("raid-tally", "lines", "Raid tally", "Lines", "Intelligence"));
    assert_eq!(view.reads[0].params, &[("count", Param::Option("count"))]);
    let sources = view.sources(&view.options([("count".to_owned(), views::OptionValue::Choice("succeeded".into()))]).unwrap()).unwrap();
    assert_eq!(sources[0].params.get("count"), Some("succeeded"));
    assert_eq!(view.sources(&view.options(Vec::new()).unwrap()).unwrap()[0].params.get("count"), Some("launched"));
}

#[test]
fn raids_are_a_function_of_the_recording_and_pinned() {
    let campaign = campaign();
    let registration = Registration::Stream(&raids::DATASET);
    for (count, digest) in [("launched", "2328 bytes 615a5a49ff0b3ba58b5c28a9270c01fd388e0597d4dbab062826da5f53da9071"), ("succeeded", "2142 bytes b9e694b187cb647d422b9dfda2362b7e048cd36c518883c15d5630c97aad5594")] {
        let instance = RAIDS.instance(RAIDS.params([("count", count)]).unwrap());
        bake::testing::check_dataset(&campaign, registration, &instance, &[6, 11, 20]).unwrap();
        bake::carried::check_dataset(&campaign, registration, &instance, &[6, 11, 20]).unwrap();
        bake::testing::assert_pin(&campaign, registration, &instance, &[6, 11, 20], 1, digest);
    }
}
