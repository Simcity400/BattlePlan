use super::test_rows::CountedRow;
use super::*;
use crate::checkpoint::endpoint::{self, Edit};
use crate::measurement::Table;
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
