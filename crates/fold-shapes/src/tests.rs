use proptest::prelude::*;

use crate::log::{Amend, Entry, LogForm};
use crate::spans::{Open, SpanForm};
use crate::table::{Mode, Numeric, Table, TableForm};

#[derive(Clone, Debug, PartialEq)]
enum Cell {
    Number(i64, u8),
    Word(u8),
}

impl Numeric for Cell {
    type Rest = u8;

    fn split(&self) -> Option<(i64, u8)> {
        match self {
            Cell::Number(n, mark) => Some((*n, *mark)),
            Cell::Word(_) => None,
        }
    }

    fn join(number: i64, rest: &u8) -> Self {
        Cell::Number(number, *rest)
    }
}

fn cell() -> impl Strategy<Value = Cell> {
    prop_oneof![4 => (-50i64..50, 0u8..2).prop_map(|(n, m)| Cell::Number(n, m)), 1 => (0u8..3).prop_map(Cell::Word)]
}

fn hour_table() -> impl Strategy<Value = Table<u8, Cell, u8>> {
    (0u8..3, proptest::collection::btree_map(0u8..8, proptest::collection::vec(cell(), 2), 0..6)).prop_map(|(attrs, rows)| Table { attrs, rows: rows.into_iter().collect() })
}

proptest! {
    #[test]
    fn a_table_form_gives_back_every_hour_it_was_written_from(first in -30i32..30, hours in proptest::collection::vec(hour_table(), 1..60), slice in 1i32..20, totals in any::<bool>()) {
        let mode = if totals { Mode::Totals { slice } } else { Mode::Points };
        let written: Vec<(i32, Table<u8, Cell, u8>)> = (first..).zip(hours).collect();
        let form = TableForm::write(mode, written.clone());
        for (hour, table) in &written {
            prop_assert_eq!(form.at(*hour), Some(table.clone()));
        }
        prop_assert!(form.order_fixed());
        prop_assert_eq!(form.at(first - 1), None);
    }

    #[test]
    fn a_span_form_gives_back_every_open_set(first in -30i32..30, hours in proptest::collection::vec((0u8..2, proptest::collection::btree_map(0u8..6, (0u8..3, any::<bool>()), 0..5)), 1..60)) {
        let written: Vec<(i32, Open<u8, u8, u8>)> = (first..).zip(hours).map(|(hour, (light, open))| (hour, Open { light, open: open.into_iter().map(|(k, (v, b))| (k, v, b)).collect() })).collect();
        let form = SpanForm::write(written.clone());
        for (hour, state) in &written {
            prop_assert_eq!(form.at(*hour), Some(state.clone()));
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Row(Vec<u8>);

impl Amend<u8> for Row {
    fn amend(&mut self, _hour: i32, change: &u8) {
        self.0.push(*change);
    }
}

#[test]
fn a_log_form_keeps_birth_order_and_applies_only_the_amendments_made_by_the_hour() {
    let mut form: LogForm<Row, u8, bool> = LogForm::new();
    form.push(10, true, [Entry::Born { id: 1, birth: Row(vec![1]) }, Entry::Born { id: 2, birth: Row(vec![2]) }]);
    form.push(11, true, [Entry::Amend { born: 10, id: 2, change: 7 }]);
    form.push(12, false, [Entry::Born { id: 1, birth: Row(vec![3]) }, Entry::Amend { born: 10, id: 1, change: 8 }]);
    let at = |hour| form.at(hour).unwrap().occurrences.into_iter().map(|o| (o.born, o.id, o.state.0)).collect::<Vec<_>>();
    assert_eq!(at(10), vec![(10, 1, vec![1]), (10, 2, vec![2])]);
    assert_eq!(at(11), vec![(10, 1, vec![1]), (10, 2, vec![2, 7])]);
    assert_eq!(at(12), vec![(10, 1, vec![1, 8]), (10, 2, vec![2, 7]), (12, 1, vec![3])]);
    assert_eq!(form.entries_at(11).len(), 1);
    assert!(form.breach().is_none());
    form.push(13, false, [Entry::Amend { born: 5, id: 9, change: 1 }]);
    assert!(form.breach().is_some(), "an amendment of an occurrence the form never saw born is a stray");
}

#[derive(Clone, Debug)]
enum Step {
    Born(u64, u8),
    Amend(usize, u8),
}

fn steps() -> impl Strategy<Value = Vec<(bool, Vec<Step>)>> {
    let step = prop_oneof![(0u64..4, any::<u8>()).prop_map(|(id, v)| Step::Born(id, v)), (any::<usize>(), any::<u8>()).prop_map(|(at, v)| Step::Amend(at, v))];
    proptest::collection::vec((any::<bool>(), proptest::collection::vec(step, 0..4)), 1..50)
}

proptest! {
    #[test]
    fn a_log_form_keeps_birth_order_and_every_later_amendment_at_every_hour(first in -20i32..20, hours in steps()) {
        let mut form: LogForm<Row, u8, bool> = LogForm::new();
        let mut naive: Vec<(i32, u64, Vec<u8>)> = Vec::new();
        let mut seen: Vec<(i32, Vec<(i32, u64, Vec<u8>)>, bool)> = Vec::new();
        for (offset, (lit, list)) in hours.into_iter().enumerate() {
            let hour = first + offset as i32;
            let mut entries = Vec::new();
            for step in list {
                match step {
                    Step::Born(id, v) if !naive.iter().any(|(b, i, _)| *b == hour && *i == id) => {
                        naive.push((hour, id, vec![v]));
                        entries.push(Entry::Born { id, birth: Row(vec![v]) });
                    }
                    Step::Amend(at, v) if !naive.is_empty() => {
                        let at = at % naive.len();
                        naive[at].2.push(v);
                        entries.push(Entry::Amend { born: naive[at].0, id: naive[at].1, change: v });
                    }
                    _ => {}
                }
            }
            form.push(hour, lit, entries);
            seen.push((hour, naive.clone(), lit));
        }
        prop_assert!(form.breach().is_none());
        for (hour, want, lit) in seen {
            let got = form.at(hour).unwrap();
            prop_assert_eq!(got.light, lit);
            prop_assert_eq!(got.occurrences.into_iter().map(|o| (o.born, o.id, o.state.0)).collect::<Vec<_>>(), want);
        }
    }

    #[test]
    fn a_span_open_at_the_last_hour_has_no_end_and_holds_there(first in -20i32..20, hours in proptest::collection::vec(proptest::collection::btree_map(0u8..4, 0u8..2, 0..4), 1..40)) {
        let written: Vec<(i32, Open<u8, u8, bool>)> = (first..).zip(hours).map(|(hour, open)| (hour, Open { light: true, open: open.into_iter().map(|(k, v)| (k, v, false)).collect() })).collect();
        let form = SpanForm::write(written.clone());
        let (last, state) = written.last().unwrap();
        for (key, value, _) in &state.open {
            let span = form.holding(key, *last).unwrap();
            prop_assert_eq!(span.to, None);
            prop_assert_eq!(&span.value, value);
        }
        for (key, span) in form.spans() {
            if let Some(to) = span.to {
                prop_assert!(form.holding(key, to).is_none_or(|next| next.from == to));
            }
        }
    }

    #[test]
    fn a_carried_table_is_the_parent_at_the_join_merged_with_the_runs_own(parent in hour_table(), own in hour_table()) {
        let union = crate::carry::union(&parent, &own);
        let added = crate::carry::add(&parent, &own);
        let keys: std::collections::BTreeSet<u8> = parent.rows.iter().chain(&own.rows).map(|(k, _)| *k).collect();
        prop_assert_eq!(union.rows.iter().map(|(k, _)| *k).collect::<Vec<_>>(), keys.iter().copied().collect::<Vec<_>>());
        prop_assert_eq!(union.attrs, own.attrs);
        for (key, cells) in &union.rows {
            let want = own.rows.iter().chain(&parent.rows).find(|(k, _)| k == key).unwrap();
            prop_assert_eq!(cells, &want.1);
        }
        for (key, cells) in &added.rows {
            let mine = own.rows.iter().find(|(k, _)| k == key);
            let theirs = parent.rows.iter().find(|(k, _)| k == key);
            match (mine, theirs) {
                (Some(m), Some(t)) => for (at, cell) in cells.iter().enumerate() {
                    match (&t.1[at], &m.1[at]) {
                        (Cell::Number(a, _), Cell::Number(b, mark)) => prop_assert_eq!(cell, &Cell::Number(a + b, *mark)),
                        (_, other) => prop_assert_eq!(cell, other),
                    }
                },
                (Some(m), None) => prop_assert_eq!(cells, &m.1),
                (None, Some(t)) => prop_assert_eq!(cells, &t.1),
                (None, None) => prop_assert!(false),
            }
        }
    }
}
