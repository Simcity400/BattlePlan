use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use recording::{Clock, Generation};
use replay_data::{Hour, rows::TableId};

use super::{HourTables, Unread};
use crate::layers::Read;
use crate::test_support::dual::{Campaign, Rng, Ticking, campaign, state_tables};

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
    let mut rng = Rng::new(88);
    let mut hour = 0;
    for _ in 0..40 {
        hour = next_hour(&mut rng, hour);
        let old = campaign.old_mirror(table, &[0], true, hour);
        let unrecorded = old.rows().any(|slot| old.cell(0, slot) == crate::playhead_host::mirror::Cell::Unrecorded);
        for slot in old.rows() {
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
            assert_eq!(values.read(hour, Some(u128::MAX)), KeyedNumber::Value(None), "a key with no row has no value at hour {hour}");
        }
    }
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
    composer.compose(HOURS as Hour - 1, &generation, None).expect("the last hour is composed with no deadline");
    assert_eq!(composer.moved(0, &generation, Some(clock.after(0))).err(), Some(Unread::NotReady), "a late read moves no counter");
    assert_eq!(composer.compose(10, &generation, Some(clock.after(0))), Err(Unread::NotReady));
    assert_eq!(composer.moved(0, &generation, None).err(), Some(Unread::NotReady), "after a late hour no stale places are given");
    let province = composer.layers()[0].moving().expect("the mover's province column").province;
    composer.compose(HOURS as Hour - 1, &generation, None).expect("the last hour is composed again");
    let moved = composer.moved(HOURS as Hour - 13, &generation, None).expect("moves read in time");
    if let Some((want, _)) = stepped_by_the_hour(&campaign, province, HOURS as Hour - 13, HOURS as Hour - 1) {
        assert_eq!(moved.divisions, want);
    }
}