use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use recording::{Clock, Generation};
use replay_data::{Hour, rows::TableId};

use super::{HourTables, Unread};
use crate::layers::Read;
use crate::test_support::dual::{Campaign, Rng, Ticking, campaign, plain, sized, state_tables};

const HOURS: u32 = 120;

fn some_tables(rng: &mut Rng, count: usize) -> Vec<TableId> {
    let every = state_tables();
    let mut chosen: Vec<TableId> = Vec::with_capacity(count);
    while chosen.len() < count.min(every.len()) {
        let table = every[rng.below(every.len() as u64) as usize];
        if !chosen.contains(&table) {
            chosen.push(table);
        }
    }
    chosen
}

fn reads_of(campaign: &Campaign, rng: &mut Rng, every_column: bool, keyed: bool) -> BTreeMap<usize, Read> {
    let mut reads = BTreeMap::new();
    for _ in 0..12 {
        let table = campaign.tables[rng.below(campaign.tables.len() as u64) as usize];
        let width = campaign.kinds[table.index()].len();
        let columns: Vec<usize> = (0..width).filter(|_| every_column || rng.chance(50)).collect();
        reads.insert(table.index(), Read { columns, watched: Vec::new(), keyed, hourly: false });
    }
    reads
}

fn next_hour(rng: &mut Rng, hour: Hour) -> Hour {
    let last = HOURS as Hour - 1;
    match rng.below(4) {
        0 => (hour + 1).min(last),
        1 => (hour - 1 - rng.below(6) as Hour).max(0),
        2 => (hour + rng.below(30) as Hour).min(last),
        _ => rng.below(u64::from(HOURS)) as Hour,
    }
}

#[test]
fn any_recorded_table_read_through_the_reader_equals_today_s_mirror_at_random_hours_both_directions() {
    let mut rng = Rng::new(71);
    let tables = some_tables(&mut rng, 60);
    let campaign = campaign(72, &tables, HOURS);
    let mut source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let generation = Generation::new(0);
    let (mut hour, mut with_rows, mut without_rows) = (0, 0, 0);
    for round in 0..80 {
        hour = next_hour(&mut rng, hour);
        let reads = reads_of(&campaign, &mut rng, round % 3 == 0, true);
        source.declare(&reads);
        assert_eq!(source.interest().len(), reads.values().map(|read| read.columns.len() + 1).sum::<usize>(), "every declared column and each table's keys are the reader's interest");
        let mirrors = source.read(hour, &generation, None).expect("an hour on the line is read");
        for (&index, read) in &reads {
            let table = TableId::ALL[index];
            let old = campaign.old_mirror(table, &read.columns, true, hour);
            let new = mirrors.get(table).expect("a declared table has a mirror");
            assert_eq!(new.head(), Some(hour), "{table:?} is read at the hour asked");
            assert_eq!(new.differs_by_key(&old, &campaign.kinds[index]), None, "{table:?} at hour {hour}, columns {:?}", read.columns);
            if new.complete() { with_rows += 1 } else { without_rows += 1 }
        }
        assert_eq!(source.hour(), Some(hour));
    }
    assert!(with_rows > 100 && without_rows > 0, "the campaign compared rows and standings that hold none: {with_rows} and {without_rows}");
}

#[test]
fn a_table_declared_without_keys_holds_no_keys_and_the_same_rows() {
    let mut rng = Rng::new(73);
    let tables = some_tables(&mut rng, 20);
    let campaign = campaign(74, &tables, HOURS);
    let mut source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let generation = Generation::new(0);
    let mut hour = 0;
    for _ in 0..30 {
        hour = next_hour(&mut rng, hour);
        let reads = reads_of(&campaign, &mut rng, true, false);
        source.declare(&reads);
        let mirrors = source.read(hour, &generation, None).expect("an hour on the line is read");
        for (&index, read) in &reads {
            let table = TableId::ALL[index];
            let old = campaign.old_mirror(table, &read.columns, false, hour);
            let new = mirrors.get(table).expect("a declared table has a mirror");
            let standing = |mirror: &crate::playhead_host::mirror::Mirror| (mirror.status().map(|status| if let replay_columnar::manifest::Status::Unavailable { .. } = status { replay_columnar::manifest::Status::Unavailable { reason: 0 } } else { status }), mirror.reason().map(str::to_owned));
            assert_eq!(standing(new), standing(&old), "{table:?} at hour {hour}");
            assert!(new.rows().all(|slot| new.key(slot).is_none()), "{table:?} declared without keys holds none");
            if new.complete() {
                assert_eq!(new.rows().count(), old.rows().count(), "{table:?} at hour {hour}: one row per live key");
            }
        }
    }
}

#[test]
fn a_late_read_never_reaches_the_mirrors_as_a_reading() {
    let mut rng = Rng::new(75);
    let tables = some_tables(&mut rng, 12);
    let campaign = campaign(76, &tables, HOURS);
    let clock = Arc::new(Ticking::new(Duration::from_millis(1)));
    let (reader, line) = campaign.clocked(Arc::clone(&clock) as Arc<dyn Clock>);
    let mut source = HourTables::new(reader, line, Arc::clone(&campaign.kinds), None);
    let reads = reads_of(&campaign, &mut rng, true, true);
    source.declare(&reads);
    let generation = Generation::new(0);
    assert_eq!(source.read(100, &generation, Some(clock.after(0))).err(), Some(Unread::NotReady));
    assert_eq!(source.hour(), None, "no hour is held after a late read");
    assert!(source.mirrors().iter().all(|mirror| mirror.head().is_none()), "no mirror took a reading");
    source.read(5, &generation, None).expect("hour 5 is read with no deadline");
    let before: Vec<(TableId, Option<Hour>)> = source.mirrors().iter().map(|mirror| (mirror.table(), mirror.head())).collect();
    assert_eq!(source.read(HOURS as Hour - 1, &generation, Some(clock.after(0))).err(), Some(Unread::NotReady));
    assert_eq!(source.hour(), None, "the mirrors of hour 5 are not held as the late hour");
    let after: Vec<(TableId, Option<Hour>)> = source.mirrors().iter().map(|mirror| (mirror.table(), mirror.head())).collect();
    assert_eq!(after, before, "a late read leaves every mirror as it was");
    let mirrors = source.read(HOURS as Hour - 1, &generation, None).expect("the late hour is read once there is time");
    for (&index, read) in &reads {
        let table = TableId::ALL[index];
        let old = campaign.old_mirror(table, &read.columns, true, HOURS as Hour - 1);
        assert_eq!(mirrors.get(table).and_then(|new| new.differs_by_key(&old, &campaign.kinds[index])), None, "{table:?} once read in time");
    }
}

#[test]
fn an_hour_off_the_line_is_refused_and_never_read() {
    let mut rng = Rng::new(77);
    let tables = some_tables(&mut rng, 4);
    let campaign = campaign(78, &tables, HOURS);
    let mut source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    source.declare(&reads_of(&campaign, &mut rng, true, true));
    let generation = Generation::new(0);
    for hour in [HOURS as Hour + 5, -10] {
        let refused = source.read(hour, &generation, None).err();
        assert!(matches!(refused, Some(Unread::Outside { .. } | Unread::Beyond { .. })), "hour {hour}: {refused:?}");
        assert_eq!(source.hour(), None);
    }
}

fn frame_of(campaign: &Campaign, tables: &[TableId], hour: Hour) -> Vec<(TableId, replay_frame::frame::TableView)> {
    let mut order = Vec::new();
    tables
        .iter()
        .map(|&table| {
            let kinds = &campaign.kinds[table.index()];
            let columns: Vec<usize> = (0..kinds.len()).collect();
            let old = campaign.old_mirror(table, &columns, true, hour);
            (table, crate::playhead_host::views::view::make(table, &old, (kinds.as_slice(), u64::MAX), false, &mut order).0)
        })
        .collect()
}

#[test]
fn a_views_store_over_the_reader_publishes_the_frames_today_s_store_makes_from_its_mirrors() {
    use crate::playhead_host::views::Need;
    let tables: Vec<TableId> = state_tables().into_iter().filter(|&table| crate::test_support::dual::plain(table)).take(10).collect();
    assert!(!tables.is_empty());
    let campaign = crate::test_support::dual::plain_campaign(81, &tables, HOURS);
    let mut composer = super::Composer::new(HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None), 0, Vec::new(), crate::layers::View::default());
    let needs: Vec<Need> = tables.iter().map(|&table| Need::every(table)).collect();
    let reader = composer.views().reader("frames read at the hour", &needs);
    let generation = Generation::new(0);
    let mut rng = Rng::new(82);
    let mut hour = 0;
    for _ in 0..40 {
        hour = next_hour(&mut rng, hour);
        composer.compose(hour, &generation, None).expect("an hour on the line is composed");
        let frame = reader.frame().expect("the views store published the hour's frame");
        assert_eq!(frame.hour, hour);
        for (table, want) in frame_of(&campaign, &tables, hour) {
            assert_eq!(&*frame.tables[table.index()], &want, "{table:?} at hour {hour}");
        }
    }
}

#[test]
fn a_stepped_frame_over_the_reader_holds_today_s_tables_at_the_hour() {
    use crate::playhead_host::views::Stepped;
    let tables: Vec<TableId> = state_tables().into_iter().filter(|&table| crate::test_support::dual::plain(table)).take(6).collect();
    let campaign = crate::test_support::dual::plain_campaign(83, &tables, HOURS);
    let mut stepped = Stepped::reading(HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None), &tables);
    let mut rng = Rng::new(84);
    let mut hour = 0;
    for _ in 0..30 {
        hour = next_hour(&mut rng, hour);
        assert_eq!(stepped.take_through(hour, stepped.epoch()), Some(hour));
        assert!(stepped.frame(0, hour + 1).is_none(), "a frame is never given for an hour not read");
        let frame = stepped.frame(0, hour).expect("the hour read is a frame");
        for (table, want) in frame_of(&campaign, &tables, hour) {
            assert_eq!(&*frame.tables[table.index()], &want, "{table:?} at hour {hour}");
        }
    }
}

#[test]
fn a_table_not_recorded_or_unavailable_stands_in_with_its_last_rows_and_never_as_a_reading() {
    let mut rng = Rng::new(85);
    let tables = some_tables(&mut rng, 30);
    let campaign = campaign(86, &tables, HOURS);
    let mut source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let reads: BTreeMap<usize, Read> = tables.iter().map(|&table| (table.index(), Read { columns: (0..campaign.kinds[table.index()].len()).collect(), watched: Vec::new(), keyed: true, hourly: false })).collect();
    source.declare(&reads);
    let generation = Generation::new(0);
    let mut last: BTreeMap<TableId, (Hour, crate::playhead_host::mirror::Mirror)> = BTreeMap::new();
    let mut stood = 0;
    for hour in 0..HOURS as Hour {
        let mirrors = Arc::clone(source.read(hour, &generation, None).expect("every hour of the one session is read"));
        for &table in &tables {
            let mirror = mirrors.get(table).expect("a declared table");
            match mirror.status() {
                Some(replay_columnar::manifest::Status::Complete) => {
                    assert_eq!(mirror.standing_in(), None);
                    last.insert(table, (hour, mirror.clone()));
                }
                Some(replay_columnar::manifest::Status::NotRecorded | replay_columnar::manifest::Status::Unavailable { .. }) => {
                    let Some((from, held)) = last.get(&table) else {
                        assert_eq!(mirror.rows().count(), 0, "{table:?} at hour {hour}: no picture to stand in");
                        continue;
                    };
                    stood += 1;
                    assert_eq!(mirror.standing_in(), Some(*from), "{table:?} at hour {hour}");
                    assert!(source.standing_in().contains(&(table, *from)), "{table:?} at hour {hour} is noted standing in");
                    assert!(!mirror.complete(), "{table:?} at hour {hour}: a stood-in table is never complete");
                    let keys = |mirror: &crate::playhead_host::mirror::Mirror| mirror.rows().filter_map(|slot| mirror.key(slot)).collect::<std::collections::BTreeSet<_>>();
                    assert_eq!(keys(mirror), keys(held), "{table:?} at hour {hour}: the rows of hour {from}");
                    for key in keys(held) {
                        for column in 0..campaign.kinds[table.index()].len() {
                            assert_eq!(mirror.list_cell(column, mirror.slot(key).unwrap()), held.list_cell(column, held.slot(key).unwrap()));
                            assert_eq!(mirror.cell(column, mirror.slot(key).unwrap()), held.cell(column, held.slot(key).unwrap()));
                        }
                    }
                    let mut order = Vec::new();
                    let (view, _) = crate::playhead_host::views::view::make(table, mirror, (campaign.kinds[table.index()].as_slice(), u64::MAX), mirror.in_gap(), &mut order);
                    assert!(matches!(view, replay_frame::frame::TableView::NotRecorded { .. } | replay_frame::frame::TableView::Unavailable { .. }), "{table:?} at hour {hour}: a frame shows no stood-in row");
                }
                other => panic!("{table:?} at hour {hour}: the campaign wrote no {other:?}"),
            }
        }
    }
    assert!(stood > 0, "the campaign stood a table in");
}

#[test]
fn script_values_read_through_the_reader_answer_as_today_s_lane() {
    use super::super::script_values::ScriptValues;
    use replay_frame::frame::{KeyedNumber, KeyedNumbers};
    use replay_columnar::manifest::Status;
    let table = TableId::ScriptVariableValues;
    let campaign = campaign(87, &[table], HOURS);
    assert!(matches!(campaign.kinds[table.index()].first(), Some(replay_columnar::state::Kind::I64 | replay_columnar::state::Kind::U64)), "value_raw is a number");
    let values = ScriptValues::reading(HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None));
    assert_eq!(values.bytes(), 0, "reader script values hold no mirror copy");
    let mut rng = Rng::new(88);
    let mut hour = 0;
    let mut prev_hour = None;
    for _ in 0..40 {
        hour = next_hour(&mut rng, hour);
        let before_batches = values.reader_batches();
        let old = campaign.old_mirror(table, &[0], true, hour);
        let unrecorded = old.rows().any(|slot| old.cell(0, slot) == crate::playhead_host::mirror::Cell::Unrecorded);
        let mut queried = false;
        for slot in old.rows() {
            queried = true;
            let key = old.key(slot).expect("a keyed row");
            let got = values.read(hour, Some(key));
            match old.status() {
                Some(Status::Complete) if !unrecorded => match old.cell(0, slot) {
                    crate::playhead_host::mirror::Cell::Value(bits) => assert_eq!(got, KeyedNumber::Value(Some(bits as i64)), "key {key} at hour {hour}"),
                    _ => assert!(matches!(got, KeyedNumber::Unavailable(_)), "key {key} at hour {hour}: {got:?}"),
                },
                Some(Status::Complete) => assert!(matches!(got, KeyedNumber::Unavailable(_)), "key {key} at hour {hour}: {got:?}"),
                Some(Status::NotRecorded) => assert_eq!(got, KeyedNumber::NotRecorded),
                _ => assert!(matches!(got, KeyedNumber::Unavailable(_)), "key {key} at hour {hour}: {got:?}"),
            }
        }
        if old.status() == Some(Status::Complete) && !unrecorded {
            queried = true;
            assert_eq!(values.read(hour, Some(u128::MAX)), KeyedNumber::Value(None), "a key with no row has no value at hour {hour}");
        }
        if queried {
            let expected = u64::from(prev_hour != Some(hour));
            assert_eq!(values.reader_batches() - before_batches, expected, "hour {hour}: at most one batch per hour across all key lookups");
            prev_hour = Some(hour);
        }
    }
    values.release();
    assert_eq!(values.bytes(), 0, "release leaves zero mirror bytes");
}
fn standings(source: &HourTables) -> Vec<(TableId, Hour)> {
    let mut held = source.standing_in().to_vec();
    held.sort_unstable();
    held
}

fn same_as_read_at(moved: &HourTables, fresh: &mut HourTables, reads: &BTreeMap<usize, Read>, kinds: &[Vec<replay_columnar::state::Kind>], hour: Hour) {
    let generation = Generation::new(0);
    fresh.declare(reads);
    let read = Arc::clone(fresh.read(hour, &generation, None).expect("the hour is read whole"));
    for &index in reads.keys() {
        let table = TableId::ALL[index];
        let (mine, whole) = (moved.mirrors().get(table).expect("a declared table"), read.get(table).expect("a declared table"));
        assert_eq!(mine.head(), whole.head(), "{table:?} at hour {hour}: the head");
        assert_eq!(mine.in_gap(), whole.in_gap(), "{table:?} at hour {hour}: the gap");
        assert_eq!(mine.standing_in(), whole.standing_in(), "{table:?} at hour {hour}: the hour a stand-in is from");
        assert_eq!(mine.sampled(), whole.sampled(), "{table:?} at hour {hour}: the sampled hour");
        assert_eq!(mine.differs_by_key(whole, &kinds[index]), None, "{table:?} at hour {hour}");
        let keys = |mirror: &crate::playhead_host::mirror::Mirror| mirror.rows().filter_map(|slot| mirror.key(slot)).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(keys(mine), keys(whole), "{table:?} at hour {hour}: the live keys, standing in or not");
    }
    assert_eq!(standings(moved), standings(fresh), "the tables standing in at hour {hour}");
}

fn moved_reads(campaign_tables: &[TableId], kinds: &[Vec<replay_columnar::state::Kind>], rng: &mut Rng) -> BTreeMap<usize, Read> {
    let mut reads = BTreeMap::new();
    for _ in 0..12 {
        let table = campaign_tables[rng.below(campaign_tables.len() as u64) as usize];
        let width = kinds[table.index()].len();
        let columns: Vec<usize> = (0..width).filter(|_| rng.chance(60)).collect();
        reads.insert(table.index(), Read { columns, watched: Vec::new(), keyed: true, hourly: rng.chance(25) });
    }
    reads
}

fn seek_from(rng: &mut Rng, hour: Hour, hours: &[Hour]) -> Hour {
    let at = hours.iter().position(|&held| held >= hour).unwrap_or(0);
    let last = hours.len() - 1;
    let to = match rng.below(10) {
        0..=5 => (at + 1).min(last),
        6 => at,
        7 => (at + 2 + rng.below(30) as usize).min(last),
        8 => at.saturating_sub(1 + rng.below(6) as usize),
        _ => rng.below(hours.len() as u64) as usize,
    };
    hours[to]
}

#[test]
fn after_any_seeks_the_mirrors_moved_by_the_reader_s_changes_equal_a_read_at_the_hour() {
    let mut rng = Rng::new(91);
    let tables = some_tables(&mut rng, 40);
    let campaign = campaign(92, &tables, HOURS);
    let hours: Vec<Hour> = (0..HOURS as Hour).collect();
    let mut moved = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let mut fresh = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let generation = Generation::new(0);
    let mut reads = moved_reads(&campaign.tables, &campaign.kinds, &mut rng);
    moved.declare(&reads);
    let (mut hour, mut steps, mut wholes, mut sames) = (0, 0, 0, 0);
    let (mut visited, mut held) = (0u64, 0u64);
    let mut shown: Option<Hour> = None;
    for round in 0..400 {
        if round % 97 == 96 {
            reads = moved_reads(&campaign.tables, &campaign.kinds, &mut rng);
            moved.declare(&reads);
        }
        let before = shown;
        hour = seek_from(&mut rng, hour, &hours);
        match moved.advance(hour, &generation, None, &mut ()).expect("an hour on the line is read") {
            super::Moved::Whole { .. } => wholes += 1,
            super::Moved::Same => {
                assert_eq!(before, Some(hour), "only the hour shown is the same hour");
                sames += 1;
            }
            super::Moved::Step { step, reset, widened, .. } if before == Some(hour) => {
                assert!(step.tables().is_empty(), "a step at the hour shown steps no table");
                assert!(!reset.is_empty() || !widened.is_empty(), "a step at the hour shown reads only the tables declared since it was shown");
            }
            super::Moved::Step { step, reset, visited: seen, .. } => {
                let from = before.expect("a step moves from the hour shown");
                assert!(from < hour, "a step only moves forward: {from} to {hour}");
                assert_eq!((step.first(), step.last()), (from + 1, hour));
                assert!(step.tables().iter().all(|changes| !reset.contains(&changes.table())), "a table rebuilt at the hour is not also stepped");
                assert!(step.tables().len() + reset.len() <= reads.len(), "every stepped or rebuilt table is declared, and unchanged tables are skipped");
                if hour - from == 1 {
                    (visited, held) = (visited + seen.rows + seen.cells, held + seen.held * reads.values().map(|read| read.columns.len().max(1) as u64).max().unwrap_or(1));
                }
                steps += 1;
            }
        }
        assert_eq!(moved.hour(), Some(hour));
        shown = Some(hour);
        same_as_read_at(&moved, &mut fresh, &reads, &campaign.kinds, hour);
    }
    assert!(steps > 100 && wholes > 10 && sames > 10, "the seeks stepped {steps} times, rebuilt {wholes} times and stayed {sames} times");
    assert!(visited * 4 < held, "a frame that moves one hour visits what changed ({visited} rows and cells) and not what is held ({held})");
}

#[test]
fn across_a_gap_and_a_load_the_mirrors_moved_by_the_reader_s_changes_equal_a_read_at_the_hour() {
    let mut rng = Rng::new(93);
    let tables = some_tables(&mut rng, 20);
    for second in [HOURS as Hour + 9, HOURS as Hour / 2] {
        let runs = crate::test_support::dual::two_runs(94, &tables, HOURS, second);
        let mut moved = HourTables::new(runs.reader.clone(), runs.line.clone(), Arc::clone(&runs.kinds), None);
        let mut fresh = HourTables::new(runs.reader.clone(), runs.line.clone(), Arc::clone(&runs.kinds), None);
        let reads = moved_reads(&runs.tables, &runs.kinds, &mut rng);
        moved.declare(&reads);
        let generation = Generation::new(0);
        let first = *runs.hours.first().expect("hours on the line");
        let last = *runs.hours.last().expect("hours on the line");
        let mut crossed = 0;
        for hour in first..=last {
            let before = moved.hour();
            match moved.advance(hour, &generation, None, &mut ()).expect("every hour of the line is read, a gap as a gap") {
                super::Moved::Step { reset, .. } if hour == second || !runs.hours.contains(&hour) => {
                    assert_eq!(reset.len(), reads.len(), "hour {hour} after {before:?}: across a gap or a load every table is rebuilt");
                    crossed += 1;
                }
                super::Moved::Whole { .. } if hour == second || !runs.hours.contains(&hour) => crossed += 1,
                _ => {}
            }
            same_as_read_at(&moved, &mut fresh, &reads, &runs.kinds, hour);
        }
        assert!(crossed > 0, "the line crossed from one session to the other at hour {second}");
        for _ in 0..60 {
            let hour = seek_from(&mut rng, moved.hour().unwrap_or(first), &runs.hours);
            moved.advance(hour, &generation, None, &mut ()).expect("an hour on the line is read");
            same_as_read_at(&moved, &mut fresh, &reads, &runs.kinds, hour);
        }
    }
}

#[test]
fn a_views_store_stepped_by_the_reader_s_changes_publishes_the_frames_a_whole_make_gives() {
    use crate::playhead_host::views::Need;
    let tables: Vec<TableId> = state_tables().into_iter().filter(|&table| crate::test_support::dual::plain(table)).take(10).collect();
    let campaign = crate::test_support::dual::plain_campaign(95, &tables, HOURS);
    let mut composer = super::Composer::new(HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None), 0, Vec::new(), crate::layers::View::default());
    let needs: Vec<Need> = tables.iter().map(|&table| Need::every(table)).collect();
    let reader = composer.views().reader("frames moved hour by hour", &needs);
    let generation = Generation::new(0);
    let mut rng = Rng::new(96);
    let (mut hour, mut kept) = (0, 0);
    let hours: Vec<Hour> = (0..HOURS as Hour).collect();
    let mut last: Option<Arc<replay_frame::frame::DecodedFrame>> = None;
    for _ in 0..120 {
        hour = seek_from(&mut rng, hour, &hours);
        composer.compose(hour, &generation, None).expect("an hour on the line is composed");
        let frame = reader.frame().expect("the views store published the hour's frame");
        assert_eq!(frame.hour, hour);
        for (table, want) in frame_of(&campaign, &tables, hour) {
            assert_eq!(&*frame.tables[table.index()], &want, "{table:?} at hour {hour}");
            if let Some(last) = &last
                && replay_frame::frame::SharedView::ptr_eq(&last.tables[table.index()], &frame.tables[table.index()])
            {
                kept += 1;
            }
        }
        last = Some(frame);
    }
    assert!(kept > 0, "a table that did not change between two frames is handed on as the same view");
}

#[test]
fn a_stepped_frame_moved_by_the_reader_s_changes_holds_today_s_tables_at_the_hour() {
    use crate::playhead_host::views::Stepped;
    let tables: Vec<TableId> = state_tables().into_iter().filter(|&table| crate::test_support::dual::plain(table)).take(6).collect();
    let campaign = crate::test_support::dual::plain_campaign(97, &tables, HOURS);
    let mut stepped = Stepped::reading(HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None), &tables);
    let mut rng = Rng::new(98);
    let hours: Vec<Hour> = (0..HOURS as Hour).collect();
    let mut hour = 0;
    for _ in 0..120 {
        hour = seek_from(&mut rng, hour, &hours);
        assert_eq!(stepped.take_through(hour, stepped.epoch()), Some(hour));
        let frame = stepped.frame(0, hour).expect("the hour read is a frame");
        for (table, want) in frame_of(&campaign, &tables, hour) {
            assert_eq!(&*frame.tables[table.index()], &want, "{table:?} at hour {hour}");
        }
    }
}
#[test]
fn a_truncated_table_holds_only_the_rows_read_at_the_hour_where_today_s_map_keeps_the_unread_rows() {
    use crate::playhead_host::mirror::Mirror;
    use replay_columnar::{manifest::Status, state::Kind};
    use std::collections::BTreeSet;
    let mut rng = Rng::new(99);
    let tables = some_tables(&mut rng, 24);
    let campaign = crate::test_support::dual::truncating_campaign(100, &tables, HOURS);
    let mut source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let reads: BTreeMap<usize, Read> = tables.iter().map(|&table| (table.index(), Read { columns: (0..campaign.kinds[table.index()].len()).collect(), watched: Vec::new(), keyed: true, hourly: false })).collect();
    source.declare(&reads);
    source.declare_interest();
    let generation = Generation::new(0);
    let keys = |mirror: &Mirror| mirror.rows().filter_map(|slot| mirror.key(slot)).collect::<BTreeSet<u128>>();
    let (mut truncated, mut kept_unread) = (0, 0);
    let mut hours: Vec<Hour> = (0..HOURS as Hour).collect();
    hours.extend((0..60).map(|_| rng.below(u64::from(HOURS)) as Hour));
    for hour in hours {
        let mirrors = Arc::clone(source.read(hour, &generation, None).expect("an hour on the line is read"));
        for &table in &tables {
            let columns = &reads[&table.index()].columns;
            let kinds = &campaign.kinds[table.index()];
            let old = campaign.old_mirror(table, columns, true, hour);
            let new = mirrors.get(table).expect("a declared table");
            let Some(Status::Truncated { missing }) = new.status() else {
                assert_eq!(new.differs_by_key(&old, kinds), None, "{table:?} at hour {hour}");
                continue;
            };
            truncated += 1;
            let read = campaign.read.get(&(table, hour)).unwrap_or_else(|| panic!("{table:?} at hour {hour} was written truncated"));
            assert_eq!(old.status(), Some(Status::Truncated { missing }), "{table:?} at hour {hour}: both formats hold the same standing");
            assert_eq!(campaign.old_read(table, hour).as_ref(), Some(read), "{table:?} at hour {hour}: today's recording holds the rows read");
            assert_eq!(&keys(new), read, "{table:?} at hour {hour}: the reader's mirror holds exactly the rows read");
            let unread: BTreeSet<u128> = keys(&old).difference(read).copied().collect();
            assert!(keys(&old).is_superset(read), "{table:?} at hour {hour}: today's mirror holds every row read");
            if !unread.is_empty() {
                kept_unread += 1;
            }
            for &key in read {
                let (mine, theirs) = (new.slot(key).expect("a row read"), old.slot(key).expect("a row read"));
                for &column in columns {
                    let same = match kinds.get(column) {
                        Some(Kind::U32List | Kind::U64List | Kind::Opaque) => new.list_cell(column, mine) == old.list_cell(column, theirs),
                        Some(Kind::Bytes) => match (new.cell(column, mine), old.cell(column, theirs)) {
                            (crate::playhead_host::mirror::Cell::Value(a), crate::playhead_host::mirror::Cell::Value(b)) => new.string(a as u32) == old.string(b as u32),
                            (a, b) => a == b,
                        },
                        _ => new.cell(column, mine) == old.cell(column, theirs),
                    };
                    assert!(same, "{table:?} at hour {hour}: key {key} column {column} read at the hour");
                }
            }
        }
    }
    assert!(truncated > 20, "the campaign read {truncated} truncated tables");
    assert!(kept_unread > 0, "today's map keeps a truncated table's unread rows with their last values (the exception the reader corrects); seen {kept_unread} times");
    source.stop_following();
    assert_eq!(campaign.reader.memory().followed_own, 0, "pausing releases truncated tables' read masks too");
}

#[test]
fn a_log_table_read_through_the_reader_holds_today_s_listed_rows_at_any_hour() {
    let table = TableId::NuclearStrikes;
    let campaign = campaign(91, &[table], HOURS);
    let kinds = &campaign.kinds[table.index()];
    let columns: Vec<usize> = (0..kinds.len()).filter(|&column| crate::test_support::dual::logged_number(kinds[column])).collect();
    assert!(!columns.is_empty(), "the log has number columns to compare");
    let mut source = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    source.declare(&BTreeMap::from([(table.index(), Read { columns: columns.clone(), watched: Vec::new(), keyed: true, hourly: false })]));
    assert!(source.interest().is_empty(), "a log keeps no materialised column");
    let generation = Generation::new(0);
    let mut rng = Rng::new(92);
    let (mut hour, mut rows) = (0, 0);
    for _ in 0..60 {
        hour = next_hour(&mut rng, hour);
        let mirrors = source.read(hour, &generation, None).expect("an hour on the line is read");
        let new = mirrors.get(table).expect("the log has a mirror");
        let old = campaign.old_mirror(table, &columns, true, hour);
        assert_eq!(new.head(), Some(hour));
        assert!(new.complete(), "the log stands complete at hour {hour}");
        assert_eq!(new.differs_by_key(&old, kinds), None, "the log's rows at hour {hour}");
        assert_eq!(new.rows().count(), old.rows().count(), "one row per row born by hour {hour}");
        rows += new.rows().count();
    }
    assert!(rows > 100, "the log compared {rows} rows");
}

struct Mover {
    province: Option<usize>,
}

impl crate::layers::Layer for Mover {
    fn name(&self) -> &'static str {
        "mover"
    }

    fn inputs(&mut self, _view: &crate::layers::View, inputs: &mut crate::layers::Inputs<'_>) -> std::io::Result<()> {
        inputs.table(TableId::Divisions, true)?;
        let province: crate::layers::Num<u32> = inputs.number(TableId::Divisions, "province")?;
        self.province = Some(province.column);
        Ok(())
    }

    fn compose(&mut self, _mirrors: &crate::playhead_host::mirror::Mirrors) -> std::io::Result<()> {
        Ok(())
    }

    fn apply(&mut self, _step: &playhead::Step, _mirrors: &crate::playhead_host::mirror::Mirrors) {}

    fn settle(&mut self, _mirrors: &crate::playhead_host::mirror::Mirrors, _settling: crate::layers::Settling) -> std::io::Result<()> {
        Ok(())
    }

    fn moving(&self) -> Option<crate::layers::Moving> {
        Some(crate::layers::Moving { table: TableId::Divisions, province: self.province?, unit: viewer_runtime::unit_handle::Unit::Division })
    }

    fn carried(&self) -> crate::layers::Carried {
        crate::layers::Carried { entities: 0 }
    }

    fn held(&self) -> usize {
        0
    }

    fn any(&self) -> &dyn std::any::Any {
        self
    }
}

type Places = BTreeMap<u64, Vec<(Hour, u32)>>;

fn stepped_by_the_hour(campaign: &Campaign, province: usize, from: Hour, to: Hour) -> Option<(Places, usize)> {
    let mut moved: Places = BTreeMap::new();
    let mut died = 0;
    let mut before = campaign.old_mirror(TableId::Divisions, &[province], true, from);
    for hour in from + 1..=to {
        let after = campaign.old_mirror(TableId::Divisions, &[province], true, hour);
        if after.status() != before.status() {
            return None;
        }
        for slot in before.rows() {
            let key = before.key(slot).expect("a keyed row");
            let Some(now) = after.slot(key) else {
                died += 1;
                continue;
            };
            if let crate::playhead_host::mirror::Cell::Value(bits) = after.cell(province, now)
                && after.cell(province, now) != before.cell(province, slot)
            {
                moved.entry(key as u64).or_default().push((hour, bits as u32));
            }
        }
        before = after;
    }
    Some((moved, died))
}

#[test]
fn the_hours_a_division_moved_between_two_hours_read_through_the_reader_equal_today_s_hourly_steps() {
    let campaign = campaign(93, &[TableId::Divisions], HOURS);
    let tables = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let mut composer = super::Composer::new(tables, 0, vec![Box::new(Mover { province: None })], crate::layers::View::default());
    let province = composer.layers()[0].moving().expect("the mover declared its province column").province;
    let generation = Generation::new(0);
    let mut rng = Rng::new(94);
    let (mut compared, mut places, mut deaths, mut across) = (0, 0, 0, 0);
    for _ in 0..80 {
        let from = rng.below(u64::from(HOURS) - 1) as Hour;
        let to = (from + 1 + rng.below(12) as Hour).min(HOURS as Hour - 1);
        composer.compose(to, &generation, None).expect("an hour on the line is composed");
        let moved = composer.moved(from, &generation, None).expect("the moves between two read hours");
        assert!(moved.task_forces.is_empty());
        let Some((want, died)) = stepped_by_the_hour(&campaign, province, from, to) else {
            across += 1;
            assert!(moved.divisions.is_empty(), "from {from} to {to}: a span whose standing changes notes no place");
            continue;
        };
        assert_eq!(moved.divisions, want, "the places divisions moved through from {from} to {to}");
        compared += 1;
        places += want.values().map(Vec::len).sum::<usize>();
        deaths += died;
    }
    assert!(compared > 40 && places > 100 && deaths > 0 && across > 0, "compared {compared} spans, {places} places, {deaths} deaths in a span, {across} spans across a standing change");
    assert!(composer.moved(HOURS as Hour, &generation, None).is_ok_and(|moved| moved.divisions.is_empty()), "no hour moved after the hour shown");
}

#[test]
fn a_late_moves_read_gives_no_place_and_never_a_partial_one() {
    let campaign = campaign(95, &[TableId::Divisions], HOURS);
    let clock = Arc::new(Ticking::new(Duration::from_millis(1)));
    let (reader, line) = campaign.clocked(Arc::clone(&clock) as Arc<dyn Clock>);
    let mut composer = super::Composer::new(HourTables::new(reader, line, Arc::clone(&campaign.kinds), None), 0, vec![Box::new(Mover { province: None })], crate::layers::View::default());
    let generation = Generation::new(0);
    assert_eq!(composer.moved(0, &generation, None).err(), Some(Unread::NotReady), "nothing composed, nothing moved");
    let statuses: Vec<_> = (0..HOURS as Hour).map(|hour| campaign.old_mirror(TableId::Divisions, &[], true, hour).status()).collect();
    let (mut quiet, mut start) = ((0, 0), 0);
    for hour in 1..statuses.len() {
        if statuses[hour] != statuses[hour - 1] || statuses[hour] != Some(replay_columnar::manifest::Status::Complete) {
            start = hour;
        }
        if hour - start > quiet.1 - quiet.0 {
            quiet = (start, hour);
        }
    }
    let (from, to) = (quiet.0 as Hour, quiet.1 as Hour);
    assert!(to - from >= 12, "the campaign holds a complete span of twelve hours with no standing change: {from} to {to}");
    composer.compose(to, &generation, None).expect("the span's last hour is composed with no deadline");
    assert_eq!(composer.moved(from, &generation, Some(clock.after(0))).err(), Some(Unread::NotReady), "a late read moves no counter");
    let far = if to < HOURS as Hour / 2 { HOURS as Hour - 1 } else { 0 };
    assert_eq!(composer.compose(far, &generation, Some(clock.after(0))), Err(Unread::NotReady));
    assert_eq!(composer.moved(0, &generation, None).err(), Some(Unread::NotReady), "after a late hour no stale places are given");
    let province = composer.layers()[0].moving().expect("the mover's province column").province;
    composer.compose(HOURS as Hour - 1, &generation, None).expect("the last hour is composed again");
    let moved = composer.moved(HOURS as Hour - 13, &generation, None).expect("moves read in time");
    if let Some((want, _)) = stepped_by_the_hour(&campaign, province, HOURS as Hour - 13, HOURS as Hour - 1) {
        assert_eq!(moved.divisions, want);
    }
}

#[test]
fn stepping_an_hour_does_work_bounded_by_that_hour_s_changes_whatever_the_campaign_s_size() {
    let table = state_tables().into_iter().find(|&table| plain(table)).expect("a plain table");
    let (changes, steps) = (8u32, 100);
    let mut work = Vec::new();
    for keys in [500, 20_000] {
        let (reader, line, kinds) = sized(table, keys, 120, changes);
        let mut tables = HourTables::new(reader.clone(), line, Arc::clone(&kinds), None);
        let columns = (0..kinds[table.index()].len()).collect();
        tables.declare(&BTreeMap::from([(table.index(), Read { columns, keyed: true, ..Read::default() })]));
        tables.declare_interest();
        let generation = Generation::new(0);
        assert!(tables.advance(10, &generation, None, &mut ()).is_ok(), "the first hour is read");
        let before = reader.lane_work();
        let mut visited = 0;
        for hour in 11..11 + steps {
            match tables.advance(hour, &generation, None, &mut ()).expect("an hour on the line is read") {
                super::Moved::Step { reset, visited: seen, behind, .. } => {
                    assert!(reset.is_empty() && behind.is_empty(), "{keys} keys, hour {hour}: a step rebuilds nothing and leaves nothing behind");
                    visited += seen.rows + seen.cells;
                }
                _ => panic!("{keys} keys, hour {hour}: one hour forward is a step"),
            }
        }
        let after = reader.lane_work();
        work.push((keys, visited, after.rebuilt - before.rebuilt, after.applied - before.applied));
    }
    let changed = u64::from(changes) * steps as u64;
    for &(keys, visited, rebuilt, applied) in &work {
        assert_eq!(rebuilt, 0, "{keys} keys: no plane is rebuilt from a snapshot while stepping");
        assert!(visited <= changed && applied <= changed, "{keys} keys: {visited} cells visited and {applied} changes applied for {changed} changes");
    }
    assert_eq!((work[0].1, work[0].3), (work[1].1, work[1].3), "the same changes cost the same work at 500 and at 20,000 keys: {work:?}");
}

#[test]
fn two_hour_tables_on_one_reader_keep_each_others_columns_in_the_reader_s_interest() {
    let mut rng = Rng::new(97);
    let tables = some_tables(&mut rng, 2);
    let campaign = campaign(98, &tables, HOURS);
    let alive = |table: TableId| recording::ColumnId { table: recording::TableId::from(table), field: recording::Field::Alive };
    let declared = |table: TableId| {
        let mut held = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
        held.declare(&BTreeMap::from([(table.index(), Read { keyed: true, ..Read::default() })]));
        held.declare_interest();
        held
    };
    let map = declared(tables[0]);
    let other = declared(tables[1]);
    let held = campaign.reader.interest_held();
    assert!(held.contains(&alive(tables[0])) && held.contains(&alive(tables[1])), "a second reader of hours does not take the map's columns out of the interest: {held:?}");
    drop(other);
    let held = campaign.reader.interest_held();
    assert!(held.contains(&alive(tables[0])) && !held.contains(&alive(tables[1])), "a closed reader of hours withdraws only its own columns: {held:?}");
    drop(map);
}

#[test]
fn unchanged_empty_log_table_skips_log_reads_and_layer_resets() {
    let log = TableId::NuclearStrikes;
    let campaign = campaign(101, &[log], 40);
    let mut tables = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let columns = (0..campaign.kinds[log.index()].len()).collect();
    tables.declare(&BTreeMap::from([(log.index(), Read { columns, keyed: true, ..Read::default() })]));
    let generation = Generation::new(0);
    assert!(tables.advance(0, &generation, None, &mut ()).is_ok(), "initial log read");
    let after_first = tables.log_reads();
    let mut empty_steps = 0u64;
    let mut resets_on_empty = 0u64;
    let mut reads_on_empty = 0u64;
    for hour in 1..40 {
        let before_reads = tables.log_reads();
        let was_empty = tables.mirrors().get(log).is_some_and(|mirror| mirror.rows().next().is_none());
        let was_status = tables.mirrors().get(log).and_then(|mirror| mirror.status());
        let moved = tables.advance(hour, &generation, None, &mut ()).expect("log step");
        let now_empty = tables.mirrors().get(log).is_some_and(|mirror| mirror.rows().next().is_none());
        let now_status = tables.mirrors().get(log).and_then(|mirror| mirror.status());
        if was_empty && now_empty && was_status == now_status {
            empty_steps += 1;
            reads_on_empty += tables.log_reads() - before_reads;
            if let super::Moved::Step { reset, .. } = moved
                && reset.contains(&log.index())
            {
                resets_on_empty += 1;
            }
        }
    }
    assert!(after_first <= 1, "first hour reads log at most once: {after_first}");
    assert!(empty_steps == 0 || (reads_on_empty == 0 && resets_on_empty == 0), "empty unchanged log steps={empty_steps}, extra_reads={reads_on_empty}, resets={resets_on_empty}");
}

#[test]
fn multi_hour_hourly_step_and_moves_from_events_match_hour_by_hour_walk() {
    let table = TableId::Divisions;
    let campaign = campaign(103, &[table], HOURS);
    let width = campaign.kinds[table.index()].len();
    let columns: Vec<usize> = (0..width).collect();
    let province = campaign.kinds[table.index()].iter().position(|kind| matches!(kind, replay_columnar::state::Kind::U32)).unwrap_or(0);
    let moving = [crate::layers::Moving { table, province, unit: viewer_runtime::unit_handle::Unit::Division }];
    let mut fast = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    fast.declare(&BTreeMap::from([(table.index(), Read { columns: columns.clone(), keyed: true, hourly: true, ..Read::default() })]));
    fast.declare_interest();
    let mut fresh = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let reads = BTreeMap::from([(table.index(), Read { columns, keyed: true, hourly: true, ..Read::default() })]);
    let generation = Generation::new(0);
    let mut hour = 5;
    fast.advance_with(hour, &generation, None, &mut (), None, &moving, false).expect("start hour");
    for span in [1, 4, 12, 24, 30, 17, 24] {
        let next = (hour + span).min(HOURS as Hour - 1);
        let moved = fast.advance_with(next, &generation, None, &mut (), None, &moving, false).expect("multi-hour step");
        same_as_read_at(&fast, &mut fresh, &reads, &campaign.kinds, next);
        if let super::Moved::Step { moved: Some(got), .. } = moved
            && let Some((want, _)) = stepped_by_the_hour(&campaign, province, hour, next)
        {
            assert_eq!(got.divisions, want, "moved hours {hour}..={next}");
        }
        hour = next;
    }
}

#[test]
fn a_narrower_view_keeps_the_current_hour_and_releases_unused_columns_and_tables() {
    let tables: Vec<TableId> = state_tables().into_iter().filter(|t| t.schema().len() >= 3).take(3).collect();
    let campaign = campaign(91, &tables, 4);
    let generation = Generation::new(0);
    let (t0, t1, t2) = (tables[0], tables[1], tables[2]);

    let mut host = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let mut full = BTreeMap::new();
    for t in [t0, t1, t2] {
        let cols: Vec<usize> = (0..campaign.kinds[t.index()].len()).collect();
        full.insert(t.index(), Read { columns: cols, watched: Vec::new(), keyed: true, hourly: false });
    }
    host.declare(&full);
    host.declare_interest();
    host.advance(0, &generation, None, &mut ()).expect("prebuild hour 0");

    let mut wider = BTreeMap::new();
    wider.insert(t0.index(), Read { columns: vec![0, 1, 2], watched: Vec::new(), keyed: true, hourly: false });
    wider.insert(t1.index(), Read { columns: vec![0, 1], watched: Vec::new(), keyed: true, hourly: false });
    host.declare(&wider);
    host.declare_interest();

    let mirrors = host.mirrors();
    assert!(mirrors.get(t2).is_none(), "unused table must be dropped");
    assert_eq!(mirrors.get(t0).unwrap().held_columns().collect::<Vec<_>>(), vec![0, 1, 2]);
    assert_eq!(mirrors.get(t1).unwrap().held_columns().collect::<Vec<_>>(), vec![0, 1]);
    assert!(mirrors.get(t0).unwrap().keyed());

    let moved = host.advance(0, &generation, None, &mut ()).expect("advance hour 0");
    assert!(matches!(moved, super::Moved::Same), "narrowed tables must not re-read hour 0");
    host.stop_following();
    assert_eq!(campaign.reader.memory().followed_own, 0, "pausing releases the whole view even after a narrower declaration");
}

#[test]
fn tables_read_per_playback_hour_and_per_scrub_stay_within_declared_budget() {
    let mut rng = Rng::new(1443);
    let all_tables = some_tables(&mut rng, 20);
    let declared_tables = &all_tables[..3];
    let campaign = campaign(1444, &all_tables, HOURS);
    let generation = Generation::new(0);

    let mut host = HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None);
    let reads: BTreeMap<usize, Read> = declared_tables
        .iter()
        .map(|&table| {
            let cols: Vec<usize> = (0..campaign.kinds[table.index()].len().min(2)).collect();
            (table.index(), Read { columns: cols, watched: Vec::new(), keyed: true, hourly: true })
        })
        .collect();
    host.declare(&reads);
    host.declare_interest();

    host.advance_with(5, &generation, None, &mut (), None, &[], false).expect("initial hour");
    let after_init = host.read_work();
    assert_eq!(after_init.batches, 1);
    assert_eq!(after_init.state_tables_read, 3, "reads only the 3 declared tables out of 20 in recording");

    let before_same = host.read_work();
    host.advance_with(5, &generation, None, &mut (), None, &[], false).expect("same hour");
    let after_same = host.read_work();
    assert_eq!(after_same.batches - before_same.batches, 0, "same hour runs zero batches");
    assert_eq!(after_same.state_tables_read - before_same.state_tables_read, 0, "same hour reads zero tables");

    for hour in 6..=15 {
        let before = host.read_work();
        host.advance_with(hour, &generation, None, &mut (), None, &[], false).expect("playback hour");
        let after = host.read_work();
        assert_eq!(after.batches - before.batches, 1, "playback hour {hour} runs 1 batch");
        assert_eq!(after.state_tables_read - before.state_tables_read, 3, "playback hour {hour} reads only the 3 declared tables");
    }

    for target in [100, 10, 115, 2] {
        let before = host.read_work();
        host.advance_with(target, &generation, None, &mut (), None, &[], true).expect("scrub jump");
        let after = host.read_work();
        assert_eq!(after.batches - before.batches, 1, "scrub to {target} runs 1 batch");
        assert_eq!(after.state_tables_read - before.state_tables_read, 3, "scrub to {target} reads only the 3 declared tables");
    }
}

#[test]
fn composer_export_preview_scrub_recomposes_only_reset_layers_and_dependents() {
    use crate::layers::{Carried, Inputs, Layer, Settling, Upstream, View};
    use crate::playhead_host::mirror::Mirrors;

    struct CountingLayer {
        name: &'static str,
        table: TableId,
        upstream: Option<&'static str>,
        wide: bool,
        dirty: bool,
    }

    impl Layer for CountingLayer {
        fn name(&self) -> &'static str {
            self.name
        }
        fn inputs(&mut self, _view: &View, inputs: &mut Inputs<'_>) -> std::io::Result<()> {
            inputs.table(self.table, true)?;
            inputs.index(self.table, 0)?;
            if self.wide && self.table.schema().len() > 1 {
                inputs.index(self.table, 1)?;
            }
            if let Some(up) = self.upstream {
                inputs.after(up);
            }
            Ok(())
        }
        fn inputs_changed(&self) -> bool {
            self.dirty
        }
        fn compose(&mut self, _mirrors: &Mirrors) -> std::io::Result<()> {
            Ok(())
        }
        fn compose_with(&mut self, _mirrors: &Mirrors, _upstream: &Upstream<'_>) -> std::io::Result<()> {
            Ok(())
        }
        fn apply(&mut self, _step: &playhead::Step, _mirrors: &Mirrors) {}
        fn settle(&mut self, _mirrors: &Mirrors, _settling: Settling) -> std::io::Result<()> {
            Ok(())
        }
        fn carried(&self) -> Carried {
            Carried { entities: 0 }
        }
        fn held(&self) -> usize {
            0
        }
        fn any(&self) -> &dyn std::any::Any {
            self
        }
    }

    let tables: Vec<TableId> = state_tables().into_iter().filter(|&t| plain(t) && t.schema().len() >= 2).take(4).collect();
    assert_eq!(tables.len(), 4);
    let campaign = crate::test_support::dual::complete_campaign(1445, &tables, 40);
    let generation = Generation::new(0);
    let layers: Vec<Box<dyn Layer>> = vec![
        Box::new(CountingLayer { name: "layer_a", table: tables[0], upstream: None, wide: false, dirty: false }),
        Box::new(CountingLayer { name: "layer_b", table: tables[1], upstream: None, wide: false, dirty: false }),
        Box::new(CountingLayer { name: "layer_c", table: tables[2], upstream: None, wide: false, dirty: false }),
        Box::new(CountingLayer { name: "layer_d", table: tables[3], upstream: None, wide: false, dirty: false }),
        Box::new(CountingLayer { name: "layer_a_child", table: tables[0], upstream: Some("layer_a"), wide: false, dirty: false }),
    ];
    let mut composer = super::Composer::new(HourTables::new(campaign.reader.clone(), campaign.line.clone(), Arc::clone(&campaign.kinds), None), 0, layers, View::default());

    composer.compose(5, &generation, None).expect("initial hour");
    assert_eq!(composer.layers_recomposed(), 5, "initial compose builds each layer once");

    let before_same = composer.layers_recomposed();
    composer.compose(5, &generation, None).expect("same hour");
    assert_eq!(composer.layers_recomposed() - before_same, 0, "same hour recomposes zero layers");

    for hour in [8, 12, 20, 30] {
        let before_re = composer.layers_recomposed();
        let before_ap = composer.layers_applied();
        composer.compose(hour, &generation, None).expect("forward scrub");
        assert_eq!(composer.layers_recomposed() - before_re, 0, "forward scrub to hour {hour} recomposes zero layers");
        assert_eq!(composer.layers_applied() - before_ap, 5, "forward scrub to hour {hour} applies deltas to all 5 layers");
    }
}
