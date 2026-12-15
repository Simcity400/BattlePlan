use std::collections::BTreeMap;
use std::sync::Arc;

use proptest::prelude::*;
use timeline::Codec as _;
use widget_data::model::{Cell, Column, RowKey, Table};
use widget_data::{Fixed, Value};

use crate::handover::{self, HISTORY, Kept, LOG, OWN, SERIES, SHOWN, Scalars};
use crate::log::{Birth, LogOut};
use crate::rows::Population;
use crate::stream::{Dark, Reading};
use crate::stream_out::{HistoryOut, SeriesOut};
use crate::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State, StateCodec};

type Records = BTreeMap<u128, Vec<u8>>;
type Changes = Vec<(u128, Option<Vec<u8>>)>;

fn exported(export: impl FnOnce(&mut dyn FnMut(u128, &[u8])) -> bool) -> Option<Records> {
    let mut records = Records::new();
    let kept = export(&mut |key: u128, bytes: &[u8]| {
        records.insert(key, bytes.to_vec());
    });
    kept.then_some(records)
}

fn told(changed: impl FnOnce(&mut dyn FnMut(u128, Option<&[u8]>)) -> bool) -> Option<Changes> {
    let mut out = Vec::new();
    let known = changed(&mut |key: u128, bytes: Option<&[u8]>| out.push((key, bytes.map(<[u8]>::to_vec))));
    known.then_some(out)
}

fn listed(records: &Records) -> Vec<(u128, Vec<u8>)> {
    records.iter().map(|(key, bytes)| (*key, bytes.clone())).collect()
}

fn follows(before: &Records, changes: &Changes, after: &Records, hour: i32) -> Result<(), TestCaseError> {
    let mut applied = before.clone();
    for (key, bytes) in changes {
        match bytes {
            Some(bytes) => {
                prop_assert!(before.get(key) != Some(bytes), "hour {}: record {:#x} is named as changed but holds the bytes it held", hour, key);
                applied.insert(*key, bytes.clone());
            }
            None => {
                prop_assert!(before.contains_key(key), "hour {}: record {:#x} is named as removed but was not held", hour, key);
                applied.remove(key);
            }
        }
    }
    prop_assert_eq!(&applied, after, "hour {}: the records the hour changed turn the export before it into the export after it", hour);
    Ok(())
}

#[derive(Clone, Debug)]
enum TableOp {
    Set(u8, i64, bool),
    Remove(u8),
    Cell(u8, i64),
    Refuse(Option<bool>),
    Populate(u32),
    Widen,
}

fn table_op() -> impl Strategy<Value = TableOp> {
    prop_oneof![
        4 => (0u8..10, -3i64..30, any::<bool>()).prop_map(|(n, v, rekey)| TableOp::Set(n, v, rekey)),
        2 => (0u8..10).prop_map(TableOp::Remove),
        2 => (0u8..10, -3i64..30).prop_map(|(n, v)| TableOp::Cell(n, v)),
        1 => proptest::option::of(any::<bool>()).prop_map(TableOp::Refuse),
        1 => (0u32..3).prop_map(TableOp::Populate),
        1 => Just(TableOp::Widen),
    ]
}

fn table_hours() -> impl Strategy<Value = (Vec<Vec<TableOp>>, usize)> {
    proptest::collection::vec(proptest::collection::vec(table_op(), 0..6), 1..60).prop_flat_map(|hours| {
        let len = hours.len();
        (Just(hours), 0..len)
    })
}

type Id = (u64, u32);

fn id(n: u8) -> Id {
    (u64::from(n) << 40, u32::from(n % 3))
}

fn columns(width: usize) -> Vec<Column> {
    (0..width).map(|at| Column::new(format!("c{at}"), format!("C{at}"))).collect()
}

fn number(value: i64) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::from(value))))
}

fn cells(width: usize, value: i64) -> Vec<Cell> {
    (0..width).map(|at| number(value + at as i64)).collect()
}

struct Lane {
    shown: Shown<Id>,
    width: usize,
    rows: BTreeMap<u8, (bool, i64)>,
    day: Arc<State>,
}

impl Lane {
    fn new() -> Self {
        Lane { shown: Shown::new(columns(2)), width: 2, rows: BTreeMap::new(), day: Arc::new(State::new(Table::new(columns(2)))) }
    }

    fn set(&mut self, n: u8) {
        let (rekey, value) = self.rows[&n];
        let key = if rekey { format!("r{n}b") } else { format!("r{n}") };
        self.shown.set(id(n), RowKey::new(key), cells(self.width, value));
    }

    fn apply(&mut self, op: &TableOp) {
        match *op {
            TableOp::Set(n, value, rekey) => {
                self.rows.insert(n, (rekey, value));
                self.set(n);
            }
            TableOp::Remove(n) => {
                self.rows.remove(&n);
                self.shown.remove(id(n));
            }
            TableOp::Cell(n, value) => {
                if self.shown.has(id(n)) && let Some(row) = self.rows.get_mut(&n) {
                    row.1 = value;
                    self.shown.set_cell(id(n), 0, number(value));
                }
            }
            TableOp::Refuse(why) => self.shown.refuse(why.map(|first| widget_data::missing::Missing::from(if first { "refused one way" } else { "refused another way" }))),
            TableOp::Populate(unplaced) => self.shown.populate(Population { refused: None, unplaced, breakdown: None }),
            TableOp::Widen => {
                self.width = 5 - self.width;
                self.shown.reset(columns(self.width));
                self.shown.clear();
                let held: Vec<u8> = self.rows.keys().copied().collect();
                for n in held {
                    self.set(n);
                }
            }
        }
    }

    fn hour(&mut self, hour: i32, ops: &[TableOp]) -> Vec<u8> {
        for op in ops {
            self.apply(op);
        }
        let mut bytes = Vec::new();
        self.shown.take(&mut bytes);
        if hour == 0 || hour % 24 == 23 {
            let mut day = Vec::new();
            self.shown.take_day(&mut day);
            if !day.is_empty() {
                StateCodec::default().apply_delta(&mut self.day, &day).expect("a day's change applies to the day before");
            }
        }
        bytes
    }
}

#[derive(Clone, Debug)]
enum SeriesOp {
    Lit,
    Dark(bool),
    Set(u8, i8),
    Missing(u8, bool),
    Gone(u8),
}

fn series_op() -> impl Strategy<Value = SeriesOp> {
    prop_oneof![
        1 => Just(SeriesOp::Lit),
        1 => any::<bool>().prop_map(SeriesOp::Dark),
        4 => (0u8..8, any::<i8>()).prop_map(|(key, v)| SeriesOp::Set(key, v)),
        2 => (0u8..8, any::<bool>()).prop_map(|(key, first)| SeriesOp::Missing(key, first)),
        2 => (0u8..8).prop_map(SeriesOp::Gone),
    ]
}

fn stream_hours<T: std::fmt::Debug + Clone>(op: impl Strategy<Value = T>) -> impl Strategy<Value = (Vec<Vec<T>>, usize)> {
    proptest::collection::vec(proptest::collection::vec(op, 0..5), 1..40).prop_flat_map(|hours| {
        let len = hours.len();
        (Just(hours), 0..len)
    })
}

const FIRST: i32 = 240;
const ABSENT: &str = "no line at this hour";

fn why(first: bool) -> Arc<str> {
    Arc::from(if first { "inputs were not complete" } else { "the count was not read" })
}

fn series_hour(out: &mut SeriesOut, hour: i32, ops: &[SeriesOp]) -> Vec<u8> {
    out.begin(hour);
    for op in ops {
        match *op {
            SeriesOp::Lit => _ = out.lit(),
            SeriesOp::Dark(gap) => out.dark(if gap { Dark::Gap(why(true)) } else { Dark::Blind(why(false)) }),
            SeriesOp::Set(key, v) => out.set(u64::from(key), Reading::Value(i64::from(v))),
            SeriesOp::Missing(key, first) => out.set(u64::from(key), if first { Reading::Missing(why(first)) } else { Reading::AtLeast(1, why(first)) }),
            SeriesOp::Gone(key) => out.gone(u64::from(key)),
        }
    }
    let mut bytes = Vec::new();
    out.take(&mut bytes);
    bytes
}

#[derive(Clone, Debug)]
enum HistoryOp {
    Lit,
    Dark(bool),
    Present(u8, u8, bool),
    Absent(u8),
}

fn history_op() -> impl Strategy<Value = HistoryOp> {
    prop_oneof![
        1 => Just(HistoryOp::Lit),
        1 => any::<bool>().prop_map(HistoryOp::Dark),
        4 => (0u8..8, 0u8..3, any::<bool>()).prop_map(|(key, lane, began)| HistoryOp::Present(key, lane, began)),
        2 => (0u8..8).prop_map(HistoryOp::Absent),
    ]
}

fn history_hour(out: &mut HistoryOut, hour: i32, ops: &[HistoryOp]) -> Vec<u8> {
    out.begin(hour);
    for op in ops {
        match *op {
            HistoryOp::Lit => _ = out.lit(),
            HistoryOp::Dark(gap) => out.dark(if gap { Dark::Gap(why(true)) } else { Dark::Blind(why(false)) }),
            HistoryOp::Present(key, lane, began) => out.present(u64::from(key), u64::from(lane), i64::from(key) * 10, began),
            HistoryOp::Absent(key) => out.absent(u64::from(key)),
        }
    }
    let mut bytes = Vec::new();
    out.take(&mut bytes);
    bytes
}

static NOTES: Descriptor = Descriptor {
    name: "test.notes",
    version: 1,
    title: "Notes",
    shape: Shape::Log,
    key: "note",
    columns: &[ColumnSpec::new("what", CellKind::Value, "What happened")],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "",
};

#[derive(Clone, Debug)]
enum LogOp {
    Lit,
    Dark(bool),
    Born(u8, i8, bool),
    Close(u8),
}

fn log_op() -> impl Strategy<Value = LogOp> {
    prop_oneof![
        1 => Just(LogOp::Lit),
        1 => any::<bool>().prop_map(LogOp::Dark),
        4 => (0u8..8, any::<i8>(), any::<bool>()).prop_map(|(id, v, closed)| LogOp::Born(id, v, closed)),
        1 => (0u8..8).prop_map(LogOp::Close),
    ]
}

fn log_hour(out: &mut LogOut, hour: i32, ops: &[LogOp]) -> (Vec<u8>, Vec<(i32, u64)>) {
    out.begin(hour);
    for op in ops {
        match *op {
            LogOp::Lit => out.lit(),
            LogOp::Dark(gap) => out.dark(if gap { Dark::Gap(why(true)) } else { Dark::Blind(why(false)) }),
            LogOp::Born(id, v, closed) => {
                let birth = Birth { id: u64::from(id), index: Vec::new(), cells: vec![Cell::Int(i64::from(v))], children: Vec::new() };
                if closed {
                    out.born_closed(birth);
                } else {
                    out.born(birth);
                }
            }
            LogOp::Close(id) => out.close(hour - 1, u64::from(id)),
        }
    }
    let mut bytes = Vec::new();
    out.take(&mut bytes);
    let mut closed = Vec::new();
    out.closed(&mut |born: i32, id: u64| closed.push((born, id)));
    (bytes, closed)
}

#[derive(Clone, Debug)]
enum MapOp {
    Insert(u8, i64),
    Remove(u8),
    Bump(u8),
    Ensure(u8, i64),
    Retain(i64),
    Clear,
}

fn map_op() -> impl Strategy<Value = MapOp> {
    prop_oneof![
        4 => (0u8..12, -5i64..5).prop_map(|(n, v)| MapOp::Insert(n, v)),
        2 => (0u8..12).prop_map(MapOp::Remove),
        2 => (0u8..12).prop_map(MapOp::Bump),
        2 => (0u8..12, -5i64..5).prop_map(|(n, v)| MapOp::Ensure(n, v)),
        1 => (-5i64..5).prop_map(MapOp::Retain),
        1 => Just(MapOp::Clear),
    ]
}

fn wide(n: u8) -> u128 {
    (u128::from(n) << 120) | u128::from(n) * 7
}

fn put_number(value: &i64, w: &mut widget_data::model::Writer) {
    w.i64(*value);
}

fn number_of(r: &mut widget_data::model::Reader<'_>) -> Result<i64, widget_data::model::CodecError> {
    r.i64()
}

fn map_hour(map: &mut Kept<u128, i64>, ops: &[MapOp]) {
    for op in ops {
        match *op {
            MapOp::Insert(n, v) => _ = map.insert(wide(n), v),
            MapOp::Remove(n) => _ = map.remove(&wide(n)),
            MapOp::Bump(n) => {
                if let Some(held) = map.get_mut(&wide(n)) {
                    *held += 1;
                }
            }
            MapOp::Ensure(n, v) => _ = map.get_or_insert_with(wide(n), || v),
            MapOp::Retain(floor) => map.retain(|_, &value| value >= floor),
            MapOp::Clear => map.clear(),
        }
    }
    map.settle();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_kept_map_with_wide_keys_handed_over_at_any_hour_continues_as_if_unbroken_and_names_what_each_hour_changed((hours, stop) in stream_hours(map_op())) {
        let (mut unbroken, mut resumed) = (Kept::<u128, i64>::new(), Kept::<u128, i64>::new());
        prop_assert!(told(|out| unbroken.changed(OWN, out, put_number)).is_none());
        let mut before = exported(|out| unbroken.export(OWN, out, put_number)).expect("a settled map hands over its entries");
        for (at, ops) in hours.iter().enumerate() {
            let hour = at as i32;
            map_hour(&mut unbroken, ops);
            map_hour(&mut resumed, ops);
            let after = exported(|out| unbroken.export(OWN, out, put_number)).expect("a settled map hands over its entries");
            prop_assert_eq!(exported(|out| resumed.export(OWN, out, put_number)), Some(after.clone()), "hour {}: the handed-over map's records", hour);
            let changes = told(|out| unbroken.changed(OWN, out, put_number)).expect("a map asked before can say what changed");
            follows(&before, &changes, &after, hour)?;
            before = after;
            if at == stop {
                let records = exported(|out| resumed.export(OWN, out, put_number)).expect("a settled map hands over its entries");
                let mut fresh = Kept::<u128, i64>::new();
                fresh.import(OWN, &listed(&records), number_of).map_err(TestCaseError::fail)?;
                prop_assert_eq!(fresh.iter().collect::<Vec<_>>(), resumed.iter().collect::<Vec<_>>());
                resumed = fresh;
            }
        }
    }

    #[test]
    fn a_shown_table_handed_over_at_any_hour_continues_as_if_unbroken_and_names_what_each_hour_changed((hours, stop) in table_hours()) {
        let (mut unbroken, mut resumed) = (Lane::new(), Lane::new());
        prop_assert!(told(|out| unbroken.shown.changed(SHOWN, out)).is_none(), "the first call cannot say what changed before it");
        let mut before = exported(|out| unbroken.shown.export(SHOWN, out)).expect("a table between hours hands over its rows");
        for (at, ops) in hours.iter().enumerate() {
            let hour = at as i32;
            let want = unbroken.hour(hour, ops);
            let got = resumed.hour(hour, ops);
            prop_assert_eq!(&got, &want, "hour {}: the hour's change", hour);
            prop_assert_eq!(resumed.shown.shown(), unbroken.shown.shown(), "hour {}: the shown table", hour);
            prop_assert_eq!(resumed.shown.fault(), unbroken.shown.fault(), "hour {}: the fault", hour);
            prop_assert_eq!(&resumed.day, &unbroken.day, "hour {}: the day's table", hour);
            let changes = told(|out| unbroken.shown.changed(SHOWN, out)).expect("a table asked before can say what changed");
            let after = exported(|out| unbroken.shown.export(SHOWN, out)).expect("a table between hours hands over its rows");
            follows(&before, &changes, &after, hour)?;
            before = after;
            if at == stop {
                let records = exported(|out| resumed.shown.export(SHOWN, out)).expect("a table between hours hands over its rows");
                let mut fresh = Shown::new(columns(2));
                fresh.import(SHOWN, &listed(&records)).map_err(TestCaseError::fail)?;
                prop_assert_eq!(fresh.shown(), resumed.shown.shown(), "an imported table shows what was handed over");
                prop_assert_eq!(exported(|out| fresh.export(SHOWN, out)), Some(records), "an imported table hands over what it was given");
                resumed.shown = fresh;
            }
        }
    }

    #[test]
    fn a_series_handed_over_at_any_hour_writes_the_same_bytes_and_names_what_each_hour_changed((hours, stop) in stream_hours(series_op())) {
        let (mut unbroken, mut resumed) = (SeriesOut::new(ABSENT), SeriesOut::new(ABSENT));
        prop_assert!(told(|out| unbroken.changed(SERIES, out)).is_none());
        let mut before = exported(|out| unbroken.export(SERIES, out)).expect("a series between hours hands over its lines");
        for (at, ops) in hours.iter().enumerate() {
            let hour = FIRST + at as i32;
            let want = series_hour(&mut unbroken, hour, ops);
            prop_assert_eq!(series_hour(&mut resumed, hour, ops), want, "hour {}: the stream's bytes", hour);
            let changes = told(|out| unbroken.changed(SERIES, out)).expect("a series asked before can say what changed");
            let after = exported(|out| unbroken.export(SERIES, out)).expect("a series between hours hands over its lines");
            follows(&before, &changes, &after, hour)?;
            before = after;
            if at == stop {
                let records = exported(|out| resumed.export(SERIES, out)).expect("a series between hours hands over its lines");
                let mut fresh = SeriesOut::new(ABSENT);
                fresh.import(SERIES, &listed(&records)).map_err(TestCaseError::fail)?;
                prop_assert_eq!(exported(|out| fresh.export(SERIES, out)), Some(records));
                resumed = fresh;
            }
        }
    }

    #[test]
    fn a_history_handed_over_at_any_hour_writes_the_same_bytes_and_names_what_each_hour_changed((hours, stop) in stream_hours(history_op())) {
        let (mut unbroken, mut resumed) = (HistoryOut::new(), HistoryOut::new());
        prop_assert!(told(|out| unbroken.changed(HISTORY, out)).is_none());
        let mut before = exported(|out| unbroken.export(HISTORY, out)).expect("a history between hours hands over its open spans");
        for (at, ops) in hours.iter().enumerate() {
            let hour = FIRST + at as i32;
            let want = history_hour(&mut unbroken, hour, ops);
            prop_assert_eq!(history_hour(&mut resumed, hour, ops), want, "hour {}: the stream's bytes", hour);
            let changes = told(|out| unbroken.changed(HISTORY, out)).expect("a history asked before can say what changed");
            let after = exported(|out| unbroken.export(HISTORY, out)).expect("a history between hours hands over its open spans");
            follows(&before, &changes, &after, hour)?;
            before = after;
            if at == stop {
                let records = exported(|out| resumed.export(HISTORY, out)).expect("a history between hours hands over its open spans");
                let mut fresh = HistoryOut::new();
                fresh.import(HISTORY, &listed(&records)).map_err(TestCaseError::fail)?;
                prop_assert_eq!(exported(|out| fresh.export(HISTORY, out)), Some(records));
                resumed = fresh;
            }
        }
    }

    #[test]
    fn a_log_handed_over_at_any_hour_writes_the_same_bytes_closes_the_same_occurrences_and_names_what_each_hour_changed((hours, stop) in stream_hours(log_op())) {
        let (mut unbroken, mut resumed) = (LogOut::new(&NOTES), LogOut::new(&NOTES));
        prop_assert!(told(|out| unbroken.changed(LOG, out)).is_none());
        let mut before = exported(|out| unbroken.export(LOG, out)).expect("a log between hours hands over its light");
        for (at, ops) in hours.iter().enumerate() {
            let hour = FIRST + at as i32;
            let want = log_hour(&mut unbroken, hour, ops);
            prop_assert_eq!(log_hour(&mut resumed, hour, ops), want, "hour {}: the stream's bytes and its closed occurrences", hour);
            let changes = told(|out| unbroken.changed(LOG, out)).expect("a log asked before can say what changed");
            let after = exported(|out| unbroken.export(LOG, out)).expect("a log between hours hands over its light");
            follows(&before, &changes, &after, hour)?;
            before = after;
            if at == stop {
                let records = exported(|out| resumed.export(LOG, out)).expect("a log between hours hands over its light");
                let mut fresh = LogOut::new(&NOTES);
                fresh.import(LOG, &listed(&records)).map_err(TestCaseError::fail)?;
                prop_assert_eq!(exported(|out| fresh.export(LOG, out)), Some(records));
                resumed = fresh;
            }
        }
    }
}

#[test]
fn a_map_not_settled_since_its_last_change_hands_over_nothing() {
    let mut map = Kept::<u128, i64>::new();
    map.insert(wide(3), 1);
    assert!(exported(|out| map.export(OWN, out, put_number)).is_none(), "an entry without its handle cannot be handed over");
    map.settle();
    assert_eq!(exported(|out| map.export(OWN, out, put_number)).map(|records| records.len()), Some(2), "a header and one entry");
}

#[test]
fn a_key_removed_and_put_back_before_the_hour_settles_keeps_its_handle() {
    let (mut cleared, mut edited) = (Kept::<u128, i64>::new(), Kept::<u128, i64>::new());
    for map in [&mut cleared, &mut edited] {
        map.insert(wide(1), 10);
        map.insert(wide(2), 20);
        map.settle();
        assert!(told(|out| map.changed(OWN, out, put_number)).is_none());
    }
    cleared.clear();
    cleared.insert(wide(1), 10);
    cleared.insert(wide(2), 21);
    cleared.settle();
    *edited.get_mut(&wide(2)).expect("held") = 21;
    edited.settle();
    assert_eq!(
        exported(|out| cleared.export(OWN, out, put_number)),
        exported(|out| edited.export(OWN, out, put_number)),
        "a fold that reads a whole table again (as after a resume) puts back what one reading the hour's changes keeps: the same entries hand over under the same handles"
    );
    assert_eq!(told(|out| cleared.changed(OWN, out, put_number)), told(|out| edited.changed(OWN, out, put_number)), "and the hour names only the entry whose value changed");

    let put_first = |value: &(i64, u8), w: &mut widget_data::model::Writer| w.i64(value.0);
    let mut derived = Kept::<u128, (i64, u8)>::new();
    derived.insert(wide(1), (10, 0));
    derived.settle();
    assert!(told(|out| derived.changed(OWN, out, put_first)).is_none());
    derived.insert(wide(1), (10, 1));
    derived.settle();
    assert_eq!(told(|out| derived.changed(OWN, out, put_first)), Some(Vec::new()), "an entry whose encoded bytes did not change is not named as changed");
}

#[test]
fn scalars_name_their_record_only_when_its_bytes_change() {
    let mut scalars = Scalars::default();
    let key = handover::key(OWN, 0);
    assert!(told(|out| scalars.changed(key, vec![1], out)).is_none(), "the first call cannot say what changed before it");
    assert_eq!(told(|out| scalars.changed(key, vec![1], out)), Some(Vec::new()));
    assert_eq!(told(|out| scalars.changed(key, vec![2], out)), Some(vec![(key, Some(vec![2]))]));
    scalars.import();
    assert!(told(|out| scalars.changed(key, vec![2], out)).is_none(), "after an import the next call starts again");
}

#[test]
fn a_record_of_a_part_a_fold_does_not_keep_is_refused_by_name() {
    let records = vec![(handover::key(SHOWN, 0), Vec::new()), (handover::key(handover::OWN + 3, 7), Vec::new())];
    let refused = handover::claimed(&records, &[SHOWN, handover::OWN]).expect_err("an unclaimed part is refused");
    assert!(refused.contains(&format!("part {}", handover::OWN + 3)), "{refused}");
    assert_eq!(handover::of(&records, handover::OWN + 3).map(|(low, _)| low).collect::<Vec<_>>(), vec![7]);
}
