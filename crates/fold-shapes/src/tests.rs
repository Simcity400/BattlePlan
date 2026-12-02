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
