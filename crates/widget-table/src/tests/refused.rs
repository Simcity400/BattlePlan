use widget_core::model::{CodecError, DeltaError, LogDelta, TableDelta, Valid};
use widget_core::testing::{Names, Refused};

use super::*;

fn edited(m: &TableModel, row: usize, column: usize, cell: TableCell) -> TableModel {
    let mut m = m.clone();
    match &mut m.rows {
        Store::Keyed(t) => t.set(row, column, cell),
        Store::Tail(_) => unreachable!("the refused set edits keyed tables"),
    }
    m
}

fn names(row: Option<&'static str>, column: Option<&'static str>, rule: &'static str) -> Names {
    Names { row, column, rule }
}

pub fn refused() -> Vec<Refused<TableModel>> {
    let s5 = five();
    let ger = s5.rows().position(&RowKey::from("GER")).unwrap();
    let mut declared = s5.clone();
    let mut looks = declared.spec().looks.to_vec();
    looks[2].missing = Some(reason("Factories not read"));
    declared.spec.0.looks = looks.into();
    let mut t = TableBuilder::new(1);
    let w = t.win_rate("w", "Win rate").id();
    let d = t.date("d", "Date").id();
    let n = t.text("n", "Name").id();
    t.row("r").label(n, "R").win_rate(w, known(1), known(1)).date(d, known(10));
    let counts = t.build().unwrap().into_model();
    let mut orphan = counts.clone();
    if let TableCell::Info(info) = orphan.rows().cell(0, 0).clone() {
        orphan = edited(&orphan, 0, 0, TableCell::Info(Box::new(RowInfo { parent: Some(RowKey::from("ghost")), ..*info })));
    }
    let bytes = |m: TableModel, n: Names| Refused::Bytes { bytes: m.to_bytes(), names: n };
    let mut out = vec![
        bytes(edited(&s5, ger, 2, TableCell::Blank), names(Some("GER"), Some("factories"), "leaves the reading")),
        bytes(edited(&s5, ger, 2, TableCell::Text(tv("Many"), None)), names(Some("GER"), Some("factories"), "wrong kind")),
        bytes(edited(&s5, ger, 0, TableCell::Blank), names(Some("GER"), None, "row information")),
        bytes(declared, names(Some("GER"), Some("factories"), "declares withheld or partial")),
        bytes(edited(&counts, 0, 1, TableCell::WinRate(Box::new(WinRate::new(Value::known(Fixed::integer(-1)), known(1))))), names(Some("r"), Some("w"), "fewer than no battles")),
        bytes(edited(&counts, 0, 2, TableCell::Hour(Value::known(Fixed::new(105, 1).unwrap()))), names(Some("r"), Some("d"), "whole, representable hour")),
        bytes(orphan, names(Some("r"), None, "not in the table")),
    ];
    let base = 60_759_360;
    let log = event_feed(base + 5, &[("e1", base + 3, "GER", "War", false)]);
    let blank_info = rows_delta(StoreDelta::Tail(LogDelta { cells: vec![(RowKey::from("e1"), 0, TableCell::Blank)], ..Default::default() }));
    let mut spec = s5.spec().clone();
    let mut looks = spec.looks.to_vec();
    looks[2].missing = Some(reason("Factories not read"));
    spec.looks = looks.into();
    let withheld = TableModelDelta { spec: Some(spec), ..TableModelDelta::default() };
    let wrong = rows_delta(StoreDelta::Keyed(TableDelta { cells: vec![(RowKey::from("GER"), 2, TableCell::Text(tv("Many"), None))], ..Default::default() }));
    let parent = {
        let mut t = TableBuilder::log(10, None);
        let n = t.text("n", "Event").id();
        t.row("P").label(n, "Parent").reveal(20).open();
        t.row("C").label(n, "Child").parent("P");
        t.build().unwrap().into_model()
    };
    let drop_parent = rows_delta(StoreDelta::Tail(LogDelta { dropped: 1, ..Default::default() }));
    let tree = tree();
    let row = tree.rows().position(&RowKey::from("arm")).unwrap();
    let info = RowInfo { total: true, ..tree.rows().info(row).clone() };
    let to_total = rows_delta(StoreDelta::Keyed(TableDelta { cells: vec![(RowKey::from("arm"), 0, TableCell::Info(Box::new(info)))], ..Default::default() }));
    let delta = |m: TableModel, delta: TableModelDelta, n: Names| Refused::Delta { from: Valid::new(m).expect("a valid start"), delta, names: n };
    out.extend([
        delta(log, blank_info, names(Some("e1"), None, "row information")),
        delta(s5.clone(), withheld, names(Some("GER"), Some("factories"), "declares withheld or partial")),
        delta(s5, wrong, names(Some("GER"), Some("factories"), "wrong kind")),
        delta(parent, drop_parent, names(Some("C"), None, "not in the table")),
        delta(tree, to_total, names(Some("arm"), None, "takes part in a tree")),
    ]);
    out
}

#[test]
fn the_public_paths_refuse_by_name_what_breaks_the_tables_rules() {
    let named = |what: &str, r: &widget_core::model::Refusal, n: &Names| {
        assert_eq!((r.row.as_ref().map(RowKey::as_str), r.column.as_deref()), (n.row, n.column), "{what}: {r}");
        assert!(r.rule.contains(n.rule), "{what}: {r}");
    };
    for (i, r) in refused().into_iter().enumerate() {
        match r {
            Refused::Bytes { bytes, names } => {
                assert!(TableModel::from_bytes(&bytes).is_ok(), "bytes {i}: the table's own decode checks no rule; Valid::read does");
                match Valid::<TableModel>::read(&bytes) {
                    Err(CodecError::Refused(r)) => named(&format!("bytes {i}"), &r, &names),
                    other => panic!("bytes {i}: reading gave {other:?}, not a refusal by name"),
                }
            }
            Refused::Delta { from, delta, names } => {
                let mut m = from.clone();
                let sent = TableModelDelta::from_bytes(&delta.to_bytes()).expect("a refused delta still decodes");
                match from.admits(&sent) {
                    Err(r) => named(&format!("delta {i}, asked"), &r, &names),
                    Ok(()) => panic!("delta {i}: admits lets it through"),
                }
                match m.apply(&sent) {
                    Err(DeltaError::Refused(r)) => named(&format!("delta {i}"), &r, &names),
                    other => panic!("delta {i}: applying gave {other:?}, not a refusal by name"),
                }
                assert_eq!(m, from, "delta {i}: a refused delta changes nothing");
            }
        }
    }
}
