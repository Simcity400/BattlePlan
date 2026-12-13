use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held};
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Registration, State};
use native_intelligence::raid_tally;
use native_intelligence::raids::{self, ABSENT, RAIDS, SINCE_BREAK};
use replay_data::rows::{RaidRow, TableId};
use timeline::Span;
use views::{Beside, Program, Side, Slice, Window};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};
use widget_models::time_chart::Answer;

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

struct Part(dataset_fixtures::SeriesHours, u32);

impl Part {
    fn at(&self, hour: i32, slot: u64) -> Held {
        self.0.at(hour, views::series::part_key(slot, self.1))
    }

    fn dark(&self, hour: i32) -> Option<&Dark> {
        self.0.dark(hour)
    }
}

fn read(part: u32) -> Part {
    let registration = Registration::Stream(&raids::DATASET);
    let instance = RAIDS.instance(RAIDS.defaults());
    Part(dataset_fixtures::series(&campaign(), registration, &instance), part)
}

fn at_least(read: &Part, hour: i32, key: u64) -> Option<i64> {
    match read.at(hour, key) {
        Held::AtLeast(count, why) if why.starts_with(SINCE_BREAK) && why.contains("not recorded") => Some(count),
        other => panic!("the count of {key} at hour {hour} is a lower bound naming the first break: {other:?}"),
    }
}

#[test]
fn a_held_country_that_never_raided_has_raided_zero_times_and_at_least_zero_after_a_break() {
    use dataset::testing::holder;
    use replay_data::rows::TagNameRow;
    let written = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }, TagNameRow { number: 3, tag: b"KQC".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 1, 0, 100), holder("KQB", 2, 1, 200), holder("KQC", 3, 2, 300)]);
        if hour != 8 {
            snapshot(synthetic, TableId::Raids, &raids_at(hour));
        }
    });
    let campaign = Campaign { facts: Facts::default(), recording: written, stretches: vec![(0, 0, 13)], span: Span::new(0, 13).unwrap(), witnessed: BTreeMap::new() };
    let series = |part: u32| Part(dataset_fixtures::series(&campaign, Registration::Stream(&raids::DATASET), &RAIDS.instance(RAIDS.defaults())), part);
    let (launched, succeeded) = (series(raids::LAUNCHED), series(raids::SUCCEEDED));
    assert_eq!((launched.at(0, 2), succeeded.at(0, 2)), (Held::Value(0), Held::Value(0)), "a held country with no raid counted raided zero times, never Not recorded");
    assert_eq!(launched.at(0, 0), Held::Value(0), "a raid still preparing is not launched: zero so far");
    assert_eq!(launched.at(2, 0), Held::Value(1));
    assert!(matches!(launched.at(9, 2), Held::AtLeast(0, why) if why.starts_with(SINCE_BREAK)), "after a break the zero is at least zero: {:?}", launched.at(9, 2));

    let written = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }, TagNameRow { number: 3, tag: b"KQC".to_vec() }]);
        let holders = [holder("KQA", 1, 0, 100), holder("KQB", 2, 1, 200), holder("KQC", 3, 2, 300)];
        if hour == 0 { dataset::testing::snapshot_in_part(synthetic, TableId::TagHolders, &holders) } else { snapshot(synthetic, TableId::TagHolders, &holders) }
        snapshot(synthetic, TableId::Raids, &raids_at(hour));
    });
    let campaign = Campaign { facts: Facts::default(), recording: written, stretches: vec![(0, 0, 3)], span: Span::new(0, 3).unwrap(), witnessed: BTreeMap::new() };
    let launched = Part(dataset_fixtures::series(&campaign, Registration::Stream(&raids::DATASET), &RAIDS.instance(RAIDS.defaults())), raids::LAUNCHED);
    assert_eq!(launched.at(0, 2), Held::Absent, "while who holds each tag is read in part, no held zero is placed");
    assert_eq!(launched.at(1, 2), Held::Value(0), "once who holds each tag is read whole again, unchanged, the held country reads zero");
}

#[test]
fn raids_launched_are_counted_once_per_raid_and_carried_across_a_break_as_at_least() {
    let read = read(raids::LAUNCHED);
    assert_eq!(read.at(0, 0), Held::Absent, "a raid still preparing is not launched");
    assert_eq!(read.at(1, 1), Held::Value(1), "a raid travelling is launched");
    assert_eq!(read.at(1, 0), Held::Absent);
    assert_eq!(read.at(2, 0), Held::Value(1));
    assert_eq!(read.at(4, 0), Held::Value(1), "an ended raid is not counted twice");
    assert_eq!(read.at(5, 0), Held::Value(2));
    assert_eq!(read.at(7, 1), Held::Value(1));
    assert!(matches!(read.dark(8), Some(Dark::Blind(why)) if why.contains("not recorded")));
    assert_eq!(at_least(&read, 9, 0), Some(3), "after an hour Raids is not complete the count carries on, at least, never from nothing");
    assert_eq!(at_least(&read, 9, 1), Some(1), "a country that raided before the break keeps its count as at least");
    assert_eq!(at_least(&read, 10, 0), Some(3), "a raid whose phase goes back is a new raid, not yet launched");
    assert_eq!(at_least(&read, 11, 0), Some(4));
    assert_eq!(at_least(&read, 12, 1), Some(2), "a raid id taken by another raider is a new raid");
    assert_eq!(at_least(&read, 12, 0), Some(4));
    assert!(matches!(read.dark(14), Some(Dark::Gap(_))));
    assert_eq!(at_least(&read, 16, 1), Some(2), "a raid under way on both sides of a gap is counted once");
    assert_eq!(at_least(&read, 16, 0), Some(4), "the count carries across a gap");
    assert_eq!(at_least(&read, 29, 1), Some(2));
}

#[test]
fn raids_succeeded_count_success_and_critical_success_only() {
    let read = read(raids::SUCCEEDED);
    assert_eq!(read.at(2, 0), Held::Absent);
    assert_eq!(read.at(3, 0), Held::Value(1));
    assert_eq!(read.at(3, 1), Held::Absent, "a limited success is not a success");
    assert_eq!(read.at(6, 0), Held::Value(2));
    assert_eq!(at_least(&read, 9, 0), Some(2));
}

struct Hours {
    chunks: Vec<Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
}

impl dataset::chart_read::Source for Hours {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let shows = through.min(self.chunks[0].last());
        self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }

    fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let span = dataset::level::level_span(self.chunks[0], dataset::level::LEVELS[level]);
        let shows = through.min(span.last());
        self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }
}

fn countries() -> State {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    t.push(RowKey::from("KRR#0"), vec![text("Korrland"), Cell::Paint(Paint::Series(1)), Cell::Empty, text("KRR")]).unwrap();
    State::new(t)
}

#[test]
fn raid_tally_lines_keep_a_count_after_a_break_at_least_with_its_reason_and_say_it_plain() {
    let why: Arc<str> = Arc::from(format!("{SINCE_BREAK}. The first break: No session of this branch was recorded at this hour"));
    let mut out = SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=20)
        .map(|hour| {
            out.begin(hour);
            match hour {
                8 | 9 => out.dark(dataset::stream::Dark::Gap(Arc::from("This hour was not recorded"))),
                _ => {
                    out.lit();
                    let count = if hour < 4 { 1 } else { 2 };
                    out.set(0, if hour < 8 { Reading::Value(count) } else { Reading::AtLeast(count + i64::from(hour >= 15), Arc::clone(&why)) });
                    if hour >= 2 {
                        out.set(views::series::part_key(0, raids::SUCCEEDED), if hour < 8 { Reading::Value(1) } else { Reading::AtLeast(1, Arc::clone(&why)) });
                    }
                }
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(0, 20).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    let mut source = Hours { chunks: vec![chunk], hours, levels };
    let view = &raid_tally::LINES;
    let Program::TimeChart(stepping) = view.program else { panic!("the raid tally is a time chart") };
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&countries(), 0)))];
    let beside = Beside::new(view.beside(), &sides);
    let options = view.options([("count".to_owned(), views::OptionValue::Choice("launched".into()))]).unwrap();
    let korr = RowKey::from("KRR");
    for shift in [0] {
        let mut read = dataset::chart_read::read(&mut source, None, 0, 20, shift).unwrap();
        let gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read.gains).into_iter().map(|g| (20, views::Gain::Series(g))).collect();
        let slice = Slice { window: Window::new(views::Base::Series(Box::new(read)), 0, 20, gains), through: 20 };
        let model = (stepping.project)(&options, &slice, &beside, 20).unwrap();
        assert!(matches!(model.answer(&korr, 5), Some(Answer::At { value: Value::Known(_), .. })), "shift {shift}: before the break the count is exact");
        match model.answer(&korr, 20) {
            Some(Answer::At { value: value @ Value::Partial { bound: Bound::AtLeast, .. }, .. }) => {
                assert_eq!(value.measured(), Some(Fixed::from(3)));
                assert_eq!(widget_data::fact::printed(&value, &Format::Integer).spoken, "3", "shift {shift}: said as its plain number, never at least or its reason");
                assert_eq!(value.reason().map(|r| r.as_str()), Some(&*why), "shift {shift}: the reading keeps the gap as its reason by type");
            }
            other => panic!("shift {shift}: the count after the gap is at least, never exact and never from nothing: {other:?}"),
        }
    }
    let mut read = dataset::chart_read::read(&mut source, None, 0, 20, 0).unwrap();
    let gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read.gains).into_iter().map(|g| (20, views::Gain::Series(g))).collect();
    let slice = Slice { window: Window::new(views::Base::Series(Box::new(read)), 0, 20, gains), through: 20 };
    let both = (stepping.project)(&view.options(Vec::new()).unwrap(), &slice, &beside, 20).unwrap();
    let looks: Vec<(String, Option<String>, widget_models::time_chart::Role)> = both.keys().map(|k| (k.as_str().to_owned(), both.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), both.role(k))).collect();
    assert_eq!(
        looks,
        [("KRR~part0".to_owned(), Some("Korrland · Launched".to_owned()), widget_models::time_chart::Role::Primary), ("KRR~part1".to_owned(), Some("Korrland · Succeeded".to_owned()), widget_models::time_chart::Role::Comparison)],
        "Both draws launches solid and successes as the country's comparison line, each named for what it counts"
    );
    for (line, count) in [("KRR~part0", 3), ("KRR~part1", 1)] {
        match both.answer(&RowKey::from(line), 20) {
            Some(Answer::At { value: value @ Value::Partial { bound: Bound::AtLeast, .. }, .. }) => assert_eq!(value.measured(), Some(Fixed::from(count)), "{line}"),
            other => panic!("{line}: each count keeps its own lower bound after the gap: {other:?}"),
        }
    }
    assert!(matches!(both.answer(&RowKey::from("KRR~part1"), 5), Some(Answer::At { value: Value::Known(_), .. })), "before the break the succeeded count is exact");
}

#[test]
fn raid_tally_lines_read_the_chosen_count() {
    let view = &raid_tally::LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("raid-tally", "lines", "Raid Tally", "Lines", "Intelligence"));
    assert!(view.reads[0].params.is_empty(), "one raids instance holds both counts");
    assert_eq!(view.options(Vec::new()).unwrap().choice("count"), "both", "the old default draws launches and successes together");
}

#[test]
fn raids_are_a_function_of_the_recording_and_pinned() {
    let campaign = campaign();
    let registration = Registration::Stream(&raids::DATASET);
    let instance = RAIDS.instance(RAIDS.defaults());
    dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
}
