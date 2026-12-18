use super::test_rows::CountedRow;
use super::*;
use crate::kit::checkpoint::endpoint::{self, Edit};
use crate::kit::measurement::Table;
use proptest::prelude::*;
use std::panic::{AssertUnwindSafe, catch_unwind};

#[derive(Clone, Copy)]
struct Probe;

impl Table for Probe {
    fn position(self) -> usize {
        0
    }
    fn at(position: usize) -> Option<Self> {
        (position == 0).then_some(Probe)
    }
}

type Rows = Vec<(u32, Vec<u8>)>;

#[derive(Debug, PartialEq)]
struct Seen<T> {
    result: Result<Result<T, (io::ErrorKind, String)>, String>,
    counters: [u64; 3],
    validated: usize,
}

fn observe<T>(work: impl FnOnce() -> io::Result<T>) -> Seen<T> {
    VALIDATED_ROWS.with(|count| count.set(0));
    let (result, observation) = measurement::capture(|| {
        let _table = measurement::table(Probe);
        catch_unwind(AssertUnwindSafe(work))
    });
    let result = result
        .map(|result| result.map_err(|error| (error.kind(), error.to_string())))
        .map_err(|panic| {
            panic
                .downcast_ref::<&str>()
                .map(|text| text.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_default()
        });
    Seen {
        result,
        counters: [
            Counter::ShiftedRows,
            Counter::MergedRows,
            Counter::ValidatedRows,
        ]
        .map(|counter| observation.counter(Probe, counter)),
        validated: VALIDATED_ROWS.with(std::cell::Cell::get),
    }
}

fn plain(rows: &[CountedRow]) -> Rows {
    rows.iter().map(|row| (row.key, row.text.clone())).collect()
}

fn counted(rows: &Rows) -> Vec<CountedRow> {
    rows.iter()
        .map(|(key, text)| CountedRow {
            key: *key,
            text: text.clone(),
        })
        .collect()
}

fn text() -> impl Strategy<Value = Vec<u8>> {
    prop::option::weighted(0.9, any::<u8>()).prop_map(|byte| byte.into_iter().collect())
}

fn ordered<T: Clone + std::fmt::Debug + 'static>(
    items: impl Strategy<Value = Vec<T>>,
    key: fn(&T) -> u128,
) -> impl Strategy<Value = Vec<T>> {
    (items, 0u8..8).prop_map(move |(mut items, shape)| {
        if shape != 0 {
            items.sort_by_key(key);
        }
        if shape > 1 {
            items.dedup_by_key(|item| key(item));
        }
        items
    })
}

fn rows(keys: u32, count: usize) -> impl Strategy<Value = Rows> {
    ordered(prop::collection::vec((0..keys, text()), 0..count), |row| {
        u128::from(row.0)
    })
}

fn keys(keys: u32, count: usize) -> impl Strategy<Value = Vec<u128>> {
    ordered(
        prop::collection::vec((0..keys).prop_map(u128::from), 0..count),
        |key| *key,
    )
}

fn delta() -> impl Strategy<Value = DeltaRow> {
    (
        prop_oneof![8 => (0u32..48).prop_map(u128::from), 1 => Just(1u128 << 40)],
        0u8..12,
        any::<u8>(),
    )
        .prop_map(|(key, shape, byte)| {
            let mut delta = CountedRow {
                key: 0,
                text: vec![byte],
            }
            .delta(None)
            .unwrap()
            .unwrap();
            delta.key = key;
            match shape {
                0 => delta.mask = 0,
                1 => delta.mask = 3,
                2 => delta.values = vec![0xff; 3],
                3 => delta.recorded_fields = 2,
                4 => delta.values = vec![0],
                _ => {}
            }
            delta
        })
}

fn deltas() -> impl Strategy<Value = Vec<DeltaRow>> {
    ordered(prop::collection::vec(delta(), 0..10), |delta| delta.key)
}

fn delta_rows(result: io::Result<Vec<CountedRow>>) -> io::Result<Rows> {
    result.map(|rows| plain(&rows))
}

fn edits(edits: &[(u128, u64, bool)]) -> Vec<Edit> {
    edits
        .iter()
        .map(|&(key, mask, replace)| Edit { key, mask, replace })
        .collect()
}

fn endpoint_edit() -> impl Strategy<Value = ((u128, u64, bool), (u32, Vec<u8>))> {
    (
        prop_oneof![8 => (0u32..48).prop_map(u128::from), 1 => Just(1u128 << 40)],
        prop_oneof![6 => Just(1u64), 1 => Just(0u64), 1 => Just(2u64)],
        prop::bool::weighted(0.3),
        prop_oneof![6 => Just(0u32), 1 => Just(1u32)],
        text(),
    )
        .prop_map(|(key, mask, replace, shift, text)| {
            (
                (key, mask, replace),
                ((key as u32).wrapping_add(shift), text),
            )
        })
}

fn clean_rows(rows: &mut Rows) {
    for (_, text) in rows.iter_mut() {
        if text.is_empty() {
            text.push(1);
        }
    }
}

fn clean_deltas(changed: &mut [DeltaRow]) {
    let valid = CountedRow {
        key: 0,
        text: vec![7],
    }
    .delta(None)
    .unwrap()
    .unwrap();
    for delta in changed {
        let key = delta.key % 48;
        *delta = DeltaRow {
            key,
            ..valid.clone()
        };
    }
}

fn held(previous: &Rows, deleted: &mut [u128]) {
    if !previous.is_empty() {
        for key in deleted.iter_mut() {
            *key = u128::from(previous[*key as usize % previous.len()].0);
        }
        deleted.sort_unstable();
    }
}

thread_local! {
    static DEFAULTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static REFUSE_AFTER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, PartialEq, Eq)]
pub struct SlotRow {
    pub slot: u32,
    pub text: Vec<u8>,
}

impl Default for SlotRow {
    fn default() -> Self {
        DEFAULTS.with(|count| count.set(count.get() + 1));
        Self {
            slot: 0,
            text: Vec::new(),
        }
    }
}

typed_codec!(SlotRow, 32, |row| row.slot as u128,
 |key| Self { slot: key as u32, ..Default::default() },
 { 0 => (slot): U32, 1 => (text): Bytes }, |row| {
    if row.text.is_empty() { return Err(invalid("slot text missing")); }
    Ok(())
});

fn slots(rows: &[(u32, &[u8])]) -> Vec<SlotRow> {
    rows.iter()
        .map(|&(slot, text)| SlotRow {
            slot,
            text: text.to_vec(),
        })
        .collect()
}

fn slot_rows(result: io::Result<Vec<SlotRow>>) -> io::Result<Rows> {
    result.map(|rows| {
        rows.iter()
            .map(|row| (row.slot, row.text.clone()))
            .collect()
    })
}

fn counted_rows(rows: &[(u32, &[u8])]) -> Vec<CountedRow> {
    rows.iter()
        .map(|&(key, text)| CountedRow {
            key,
            text: text.to_vec(),
        })
        .collect()
}

fn same<T: PartialEq + std::fmt::Debug>(
    new: impl FnOnce() -> io::Result<T>,
    old: impl FnOnce() -> io::Result<T>,
) -> Seen<T> {
    let defaults = |work: &mut dyn FnMut()| {
        DEFAULTS.with(|count| count.set(0));
        work();
        DEFAULTS.with(std::cell::Cell::get)
    };
    let (mut new, mut old) = (Some(new), Some(old));
    let (mut new_seen, mut old_seen) = (None, None);
    let new_defaults = defaults(&mut || new_seen = Some(observe(new.take().unwrap())));
    let old_defaults = defaults(&mut || old_seen = Some(observe(old.take().unwrap())));
    let (new_seen, old_seen) = (new_seen.unwrap(), old_seen.unwrap());
    assert_eq!(new_seen, old_seen);
    assert_eq!(new_defaults, old_defaults, "default rows constructed");
    new_seen
}

fn slot_delta(slot: u32, text: &[u8], before: Option<&[u8]>) -> DeltaRow {
    let row = SlotRow {
        slot,
        text: text.to_vec(),
    };
    let before = before.map(|text| SlotRow {
        slot,
        text: text.to_vec(),
    });
    row.delta(before.as_ref()).unwrap().unwrap()
}

fn counted_delta(key: u32, text: &[u8]) -> DeltaRow {
    let mut delta = CountedRow {
        key: 0,
        text: vec![1],
    }
    .delta(None)
    .unwrap()
    .unwrap();
    delta.key = u128::from(key);
    delta.values = u32::try_from(text.len()).unwrap().to_le_bytes().to_vec();
    delta.values.extend_from_slice(text);
    if !text.is_empty() {
        let row = CountedRow {
            key,
            text: text.to_vec(),
        };
        assert_eq!(Some(&delta), row.delta(None).unwrap().as_ref());
    }
    delta
}

fn slot_edits(
    previous: &[(u32, &[u8])],
    fresh: &[(u32, &[u8])],
    changes: &[(u128, u64, bool)],
    deleted: &[u128],
) -> Seen<Rows> {
    same(
        || {
            slot_rows(endpoint::apply(
                slots(previous),
                slots(fresh),
                edits(changes),
                deleted,
            ))
        },
        || {
            slot_rows(reference::endpoint_apply(
                slots(previous),
                slots(fresh),
                edits(changes),
                deleted,
            ))
        },
    )
}

fn failure(seen: &Seen<Rows>) -> &str {
    match &seen.result {
        Ok(Err((_, message))) => message,
        other => panic!("expected an error, saw {other:?}"),
    }
}

#[test]
fn moved_rows_construct_no_default_rows_the_generic_drivers_did_not() {
    let seen = slot_edits(
        &[(1, b"a"), (2, b"b"), (3, b"c")],
        &[(2, b"x")],
        &[(2, 3, true)],
        &[3],
    );
    assert_eq!(
        seen.result,
        Ok(Ok(vec![(1, b"a".to_vec()), (2, b"x".to_vec())]))
    );
    let rows: &[(u32, &[u8])] = &[(1, b"a"), (3, b"c"), (5, b"e"), (7, b"g")];
    let changed: &[(u32, &[u8])] = &[(2, b"b"), (3, b"z"), (4, b"d"), (6, b"f"), (8, b"h")];
    for deleted in [&[][..], &[5][..]] {
        let seen = same(
            || slot_rows(apply_changes_typed(slots(rows), slots(changed), deleted)),
            || {
                slot_rows(reference::apply_changes_typed(
                    slots(rows),
                    slots(changed),
                    deleted,
                ))
            },
        );
        assert!(matches!(seen.result, Ok(Ok(_))));
    }
    let changed = [slot_delta(2, b"b", None)];
    for deleted in [&[][..], &[3][..]] {
        let seen = same(
            || {
                apply_typed_at(slots(rows), &changed, deleted)
                    .and_then(|(rows, at)| slot_rows(Ok(rows)).map(|rows| (rows, at)))
            },
            || {
                reference::apply_typed_at(slots(rows), &changed, deleted)
                    .and_then(|(rows, at)| slot_rows(Ok(rows)).map(|rows| (rows, at)))
            },
        );
        assert!(matches!(seen.result, Ok(Ok(_))));
    }
}

#[test]
fn shared_application_returns_the_first_invalid_baseline_row() {
    let previous = counted_rows(&[(1, b"a"), (2, b""), (3, b"c"), (4, b""), (9, b"i")]);
    let changed = [counted_delta(6, b"f")];
    for deleted in [&[][..], &[9][..]] {
        let seen = same(
            || delta_rows(apply_typed_shared(&previous, &changed, deleted)),
            || delta_rows(reference::apply_typed_shared(&previous, &changed, deleted)),
        );
        assert_eq!(
            seen.result,
            Ok(Err((
                io::ErrorKind::InvalidData,
                "synthetic missing text".into()
            )))
        );
        same(
            || delta_rows(apply_typed_shared_validated(&previous, &changed, deleted)),
            || {
                delta_rows(reference::apply_typed_shared_validated(
                    &previous, &changed, deleted,
                ))
            },
        );
    }
}

#[test]
fn endpoint_refusals_match_the_generic_driver() {
    let counted = |deleted: &[u128]| {
        same(
            || {
                delta_rows(endpoint::apply(
                    counted_rows(&[(1, b"a")]),
                    counted_rows(&[(1, b"b")]),
                    edits(&[(1, 1, false)]),
                    deleted,
                ))
            },
            || {
                delta_rows(reference::endpoint_apply(
                    counted_rows(&[(1, b"a")]),
                    counted_rows(&[(1, b"b")]),
                    edits(&[(1, 1, false)]),
                    deleted,
                ))
            },
        )
    };
    assert_eq!(
        failure(&counted(&[1 << 40])),
        "endpoint deleted key exceeds table width"
    );
    let previous: &[(u32, &[u8])] = &[(2, b"a"), (4, b"d")];
    assert_eq!(
        failure(&slot_edits(previous, &[(2, b"x")], &[(2, 2, true)], &[4])),
        "endpoint insertion requires every field"
    );
    assert_eq!(
        slot_edits(previous, &[(2, b"x")], &[(2, 2, false)], &[]).result,
        Ok(Ok(vec![(2, b"x".to_vec()), (4, b"d".to_vec())]))
    );
    for deleted in [&[][..], &[4][..]] {
        assert_eq!(
            failure(&slot_edits(
                previous,
                &[(2, b"")],
                &[(2, 2, false)],
                deleted
            )),
            "slot text missing"
        );
        assert_eq!(
            failure(&slot_edits(
                previous,
                &[(7, b"x")],
                &[(2, 1, false)],
                deleted
            )),
            "endpoint row key differs from edit key"
        );
    }
}

#[test]
fn delta_refusals_match_the_generic_drivers() {
    let validated = |result: io::Result<(Vec<CountedRow>, Option<Vec<usize>>)>| {
        result.and_then(|(rows, at)| {
            match at {
                Some(at) => validate_typed_at(&rows, &at)?,
                None => validate_typed(&rows)?,
            }
            Ok(plain(&rows))
        })
    };
    let previous: &[(u32, &[u8])] = &[(1, b"a"), (2, b"b"), (4, b"d")];
    let emptied = [counted_delta(2, b"")];
    let many = [
        counted_delta(2, b""),
        counted_delta(3, b"c"),
        counted_delta(5, b"e"),
    ];
    for changed in [&emptied[..], &many[..]] {
        for deleted in [&[][..], &[4][..], &[9][..]] {
            let seen = same(
                || validated(apply_typed_at(counted_rows(previous), changed, deleted)),
                || {
                    validated(reference::apply_typed_at(
                        counted_rows(previous),
                        changed,
                        deleted,
                    ))
                },
            );
            let expected = if deleted == [9] {
                "delta deletes an absent key"
            } else {
                "synthetic missing text"
            };
            assert_eq!(failure(&seen), expected);
            let previous = counted_rows(previous);
            let seen = same(
                || delta_rows(apply_typed_shared_validated(&previous, changed, deleted)),
                || {
                    delta_rows(reference::apply_typed_shared_validated(
                        &previous, changed, deleted,
                    ))
                },
            );
            assert_eq!(failure(&seen), expected);
        }
    }
    let previous: &[(u32, &[u8])] = &[(1, b"a"), (3, b"c")];
    let partial = slot_delta(5, b"z", Some(b"y"));
    assert_eq!(partial.mask, 2);
    let alone = [partial.clone()];
    let among = [
        slot_delta(2, b"b", None),
        partial,
        slot_delta(6, b"f", None),
    ];
    for changed in [&alone[..], &among[..]] {
        for deleted in [&[][..], &[3][..], &[8][..]] {
            let at = |result: io::Result<(Vec<SlotRow>, Option<Vec<usize>>)>| {
                result.and_then(|(rows, at)| slot_rows(Ok(rows)).map(|rows| (rows, at)))
            };
            let seen = same(
                || at(apply_typed_at(slots(previous), changed, deleted)),
                || at(reference::apply_typed_at(slots(previous), changed, deleted)),
            );
            assert!(matches!(seen.result, Ok(Err(_))));
            let previous = slots(previous);
            same(
                || slot_rows(apply_typed_shared(&previous, changed, deleted)),
                || slot_rows(reference::apply_typed_shared(&previous, changed, deleted)),
            );
            same(
                || slot_rows(apply_typed_shared_validated(&previous, changed, deleted)),
                || {
                    slot_rows(reference::apply_typed_shared_validated(
                        &previous, changed, deleted,
                    ))
                },
            );
        }
    }
}

fn refuse_after(count: Option<usize>) {
    REFUSE_AFTER.with(|refuse| refuse.set(count));
}

fn refusing() -> bool {
    ATTEMPTS.with(|attempts| attempts.set(attempts.get() + 1));
    REFUSE_AFTER.with(|refuse| match refuse.get() {
        Some(0) => true,
        Some(left) => {
            refuse.set(Some(left - 1));
            false
        }
        None => false,
    })
}

#[derive(Clone, PartialEq, Eq)]
pub struct TraceRow {
    pub key: u32,
    pub text: Vec<u8>,
}

impl Default for TraceRow {
    fn default() -> Self {
        DEFAULTS.with(|count| count.set(count.get() + 1));
        Self {
            key: 0,
            text: Vec::new(),
        }
    }
}

typed_codec!(TraceRow, 32, |row| row.key as u128,
 |key| Self { key: key as u32, ..Default::default() },
 { 0 => (text): Bytes }, |row| {
    CHECKS.with(|count| count.set(count.get() + 1));
    if row.text.is_empty() { return Err(invalid("trace text missing")); }
    Ok(())
});

fn traces(rows: &[(u32, &[u8])]) -> Vec<TraceRow> {
    rows.iter()
        .map(|&(key, text)| TraceRow {
            key,
            text: text.to_vec(),
        })
        .collect()
}

fn trace_rows(result: io::Result<Vec<TraceRow>>) -> io::Result<Rows> {
    result.map(|rows| rows.iter().map(|row| (row.key, row.text.clone())).collect())
}

fn trace_delta(key: u32, text: &[u8], before: Option<&[u8]>) -> DeltaRow {
    let row = TraceRow {
        key,
        text: text.to_vec(),
    };
    let before = before.map(|text| TraceRow {
        key,
        text: text.to_vec(),
    });
    row.delta(before.as_ref()).unwrap().unwrap()
}

type Work<'a> = &'a mut dyn FnMut() -> io::Result<Rows>;

#[derive(Debug, PartialEq)]
struct Progress {
    seen: Seen<Rows>,
    checks: usize,
    defaults: usize,
    attempts: usize,
}

fn traced(work: Work<'_>, limit: Option<usize>) -> Progress {
    for counter in [&CHECKS, &DEFAULTS, &ATTEMPTS] {
        counter.with(|count| count.set(0));
    }
    refuse_after(limit);
    let seen = observe(work);
    refuse_after(None);
    Progress {
        seen,
        checks: CHECKS.with(std::cell::Cell::get),
        defaults: DEFAULTS.with(std::cell::Cell::get),
        attempts: ATTEMPTS.with(std::cell::Cell::get),
    }
}

fn sweep(name: &str, expected: Option<io::ErrorKind>, new: Work<'_>, old: Work<'_>) {
    let free = traced(&mut *new, None);
    assert_eq!(free, traced(&mut *old, None), "{name}: unrestricted");
    match (&free.seen.result, expected) {
        (Ok(Ok(_)), None) => {}
        (Ok(Err((kind, _))), Some(expected)) if *kind == expected => {}
        (other, _) => panic!("{name}: unrestricted outcome {other:?}"),
    }
    let mut injected = false;
    for limit in 0..=free.attempts {
        let refused = traced(&mut *new, Some(limit));
        assert_eq!(
            refused,
            traced(&mut *old, Some(limit)),
            "{name}: refusing after {limit}"
        );
        injected |= matches!(
            refused.seen.result,
            Ok(Err((io::ErrorKind::OutOfMemory, _)))
        );
    }
    assert!(injected, "{name}: no allocation was refused");
}

impl crate::kit::rows::SharedRow for TraceRow {
    const KEY_ERROR: &'static str = "trace key exceeds its width";
}

type Owned =
    fn(Vec<TraceRow>, &[DeltaRow], &[u128]) -> io::Result<(Vec<TraceRow>, Option<Vec<usize>>)>;

fn owned(
    previous: &[(u32, &[u8])],
    changed: &[DeltaRow],
    deleted: &[u128],
    apply: Owned,
) -> io::Result<Rows> {
    trace_rows(apply(traces(previous), changed, deleted).map(|(rows, _)| rows))
}

fn shared_traces(rows: &[(u32, &[u8])]) -> Vec<std::sync::Arc<TraceRow>> {
    traces(rows).into_iter().map(std::sync::Arc::new).collect()
}

fn shared_trace_rows(result: io::Result<Vec<std::sync::Arc<TraceRow>>>) -> io::Result<Rows> {
    result.map(|rows| {
        rows.iter()
            .map(|row| (row.key, row.text.clone()))
            .collect()
    })
}

#[test]
fn refused_allocations_leave_the_same_errors_counters_and_progress() {
    struct Unhook;
    impl Drop for Unhook {
        fn drop(&mut self) {
            refuse_after(None);
            engine_allocation::set_stop_hook(None);
        }
    }
    let _unhook = Unhook;
    engine_allocation::set_stop_hook(Some(refusing));
    let previous: &[(u32, &[u8])] = &[(1, b"a"), (3, b"c"), (5, b"e"), (7, b"g"), (9, b"i")];
    let changed = [
        trace_delta(2, b"b", None),
        trace_delta(3, b"z", Some(b"c")),
        trace_delta(4, b"d", None),
        trace_delta(8, b"h", None),
    ];
    let given: &[(u32, &[u8])] = &[(2, b"b"), (3, b"z"), (4, b"d"), (8, b"h")];
    let unsorted: &[(u32, &[u8])] = &[(4, b"d"), (2, b"b"), (8, b"h")];
    for (name, changed, deleted, expected) in [
        ("run merge", &changed[..], &[5, 7][..], None),
        ("small edit", &changed[..1], &[5][..], None),
        ("in place", &changed[1..2], &[][..], None),
        (
            "absent deletion",
            &changed[..],
            &[6][..],
            Some(io::ErrorKind::InvalidData),
        ),
    ] {
        sweep(
            &format!("owned {name}"),
            expected,
            &mut || owned(previous, changed, deleted, apply_typed_at),
            &mut || owned(previous, changed, deleted, reference::apply_typed_at),
        );
        let shared = traces(previous);
        sweep(
            &format!("shared {name}"),
            expected,
            &mut || trace_rows(apply_typed_shared(&shared, changed, deleted)),
            &mut || trace_rows(reference::apply_typed_shared(&shared, changed, deleted)),
        );
        sweep(
            &format!("validated shared {name}"),
            expected,
            &mut || trace_rows(apply_typed_shared_validated(&shared, changed, deleted)),
            &mut || {
                trace_rows(reference::apply_typed_shared_validated(
                    &shared, changed, deleted,
                ))
            },
        );
    }
    sweep(
        "owned absent deletion with details",
        Some(io::ErrorKind::InvalidData),
        &mut || crate::kit::codec::with_error_details(|| owned(previous, &[], &[2], apply_typed_at)),
        &mut || {
            crate::kit::codec::with_error_details(|| {
                owned(previous, &[], &[2], reference::apply_typed_at)
            })
        },
    );
    for (name, given, deleted, expected) in [
        ("in place", given, &[5, 9][..], None),
        ("merged", unsorted, &[5][..], None),
        (
            "merged absent deletion",
            unsorted,
            &[6][..],
            Some(io::ErrorKind::InvalidData),
        ),
    ] {
        sweep(
            &format!("row changes {name}"),
            expected,
            &mut || {
                crate::kit::codec::with_error_details(|| {
                    trace_rows(apply_changes_typed(
                        traces(previous),
                        traces(given),
                        deleted,
                    ))
                })
            },
            &mut || {
                crate::kit::codec::with_error_details(|| {
                    trace_rows(reference::apply_changes_typed(
                        traces(previous),
                        traces(given),
                        deleted,
                    ))
                })
            },
        );
    }
    let fresh: &[(u32, &[u8])] = &[(3, b"z"), (4, b"d")];
    let changes = [(3, 1, false), (4, 1, true)];
    for (name, deleted, expected) in [
        ("merged", &[7][..], None),
        (
            "absent deletion",
            &[6][..],
            Some(io::ErrorKind::InvalidData),
        ),
    ] {
        sweep(
            &format!("endpoint {name}"),
            expected,
            &mut || {
                crate::kit::codec::with_error_details(|| {
                    trace_rows(endpoint::apply(
                        traces(previous),
                        traces(fresh),
                        edits(&changes),
                        deleted,
                    ))
                })
            },
            &mut || {
                crate::kit::codec::with_error_details(|| {
                    trace_rows(reference::endpoint_apply(
                        traces(previous),
                        traces(fresh),
                        edits(&changes),
                        deleted,
                    ))
                })
            },
        );
    }
    let patched: &[(u32, &[u8])] = &[(3, b"z")];
    for (name, deleted) in [("patch", &[][..]), ("merged patch", &[7][..])] {
        for alias in [0, 1] {
            let apply = |apply: fn(
                Vec<std::sync::Arc<TraceRow>>,
                Vec<std::sync::Arc<TraceRow>>,
                Vec<Edit>,
                &[u128],
            ) -> io::Result<Vec<std::sync::Arc<TraceRow>>>| {
                let (previous, fresh) = (shared_traces(previous), shared_traces(patched));
                let held = std::sync::Arc::clone(if alias == 0 { &previous[1] } else { &fresh[0] });
                let result = apply(previous, fresh, edits(&[(3, 1, false)]), deleted);
                drop(held);
                shared_trace_rows(result)
            };
            sweep(
                &format!("aliased {name} {alias}"),
                None,
                &mut || apply(endpoint::apply),
                &mut || apply(reference::endpoint_apply),
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn owned_delta_application_matches_the_generic_drivers(
        previous in rows(48, 40),
        changed in deltas(),
        deleted in keys(48, 6),
        clean in prop::bool::weighted(0.7),
    ) {
        let (mut previous, mut changed, mut deleted) = (previous, changed, deleted);
        if clean {
            clean_rows(&mut previous);
            clean_deltas(&mut changed);
            held(&previous, &mut deleted);
            deleted.dedup();
        }
        let run = |apply: fn(Vec<CountedRow>, &[DeltaRow], &[u128]) -> io::Result<(Vec<CountedRow>, Option<Vec<usize>>)>| {
            observe(|| apply(counted(&previous), &changed, &deleted).map(|(rows, at)| (plain(&rows), at)))
        };
        prop_assert_eq!(run(apply_typed_at), run(reference::apply_typed_at));
    }

    #[test]
    fn shared_delta_application_matches_the_generic_drivers(
        previous in rows(48, 40),
        changed in deltas(),
        deleted in keys(48, 6),
        clean in prop::bool::weighted(0.7),
    ) {
        let (mut previous, mut changed, mut deleted) = (previous, changed, deleted);
        if clean {
            clean_rows(&mut previous);
            clean_deltas(&mut changed);
            held(&previous, &mut deleted);
            deleted.dedup();
        }
        let previous = counted(&previous);
        prop_assert_eq!(
            observe(|| delta_rows(apply_typed_shared(&previous, &changed, &deleted))),
            observe(|| delta_rows(reference::apply_typed_shared(&previous, &changed, &deleted))),
        );
        prop_assert_eq!(
            observe(|| delta_rows(apply_typed_shared_validated(&previous, &changed, &deleted))),
            observe(|| delta_rows(reference::apply_typed_shared_validated(&previous, &changed, &deleted))),
        );
    }

    #[test]
    fn row_changes_match_the_generic_drivers(
        rows in rows(48, 40),
        changed in rows(48, 12),
        deleted in keys(48, 8),
        clean in prop::bool::weighted(0.7),
    ) {
        let (mut rows, mut changed, mut deleted) = (rows, changed, deleted);
        if clean {
            clean_rows(&mut rows);
            clean_rows(&mut changed);
            held(&rows, &mut deleted);
            deleted.dedup();
        }
        type Apply = fn(Vec<CountedRow>, Vec<CountedRow>, &[u128]) -> io::Result<Vec<CountedRow>>;
        let run = |apply: Apply| observe(|| delta_rows(apply(counted(&rows), counted(&changed), &deleted)));
        prop_assert_eq!(run(apply_changes_typed), run(reference::apply_changes_typed));
        prop_assert_eq!(run(merge_changes), run(reference::merge_changes));
    }

    #[test]
    fn endpoint_application_matches_the_generic_driver(
        previous in rows(48, 40),
        changed in ordered(prop::collection::vec(endpoint_edit(), 0..10), |edit| edit.0.0),
        deleted in keys(48, 6),
        short in prop::bool::weighted(0.05),
        clean in prop::bool::weighted(0.7),
    ) {
        let (mut previous, mut deleted) = (previous, deleted);
        let (mut changes, mut fresh): (Vec<_>, Rows) = changed.into_iter().unzip();
        if clean {
            clean_rows(&mut previous);
            clean_rows(&mut fresh);
            let mut keys: Vec<u128> = changes.iter().map(|edit| edit.0 % 48).collect();
            held(&previous, &mut keys);
            for ((change, row), key) in changes.iter_mut().zip(fresh.iter_mut()).zip(keys) {
                *change = (key, 1, change.2);
                row.0 = key as u32;
            }
            changes.dedup_by_key(|edit| edit.0);
            fresh.dedup_by_key(|row| row.0);
            if deleted.len() % 2 == 0 {
                deleted.clear();
                changes.iter_mut().for_each(|edit| edit.2 = false);
            }
            deleted.retain(|key| changes.binary_search_by_key(key, |edit| edit.0).is_err());
            held(&previous, &mut deleted);
            deleted.dedup();
            deleted.retain(|key| changes.binary_search_by_key(key, |edit| edit.0).is_err());
        }
        if short {
            fresh.pop();
        }
        type Apply = fn(Vec<CountedRow>, Vec<CountedRow>, Vec<Edit>, &[u128]) -> io::Result<Vec<CountedRow>>;
        let run = |apply: Apply| {
            observe(|| delta_rows(apply(counted(&previous), counted(&fresh), edits(&changes), &deleted)))
        };
        prop_assert_eq!(run(endpoint::apply), run(reference::endpoint_apply));
    }
}
