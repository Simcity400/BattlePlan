use widget_core::model::{CodecError, DeltaError, LogDelta, Refusal, TableDelta};

use super::*;

fn edited(m: &TableModel, row: usize, column: usize, cell: TableCell) -> TableModel {
    let mut m = m.clone();
    match &mut m.rows {
        Store::Keyed(t) => t.set(row, column, cell),
        Store::Tail(_) => unreachable!("the refused set edits keyed tables"),
    }
    m
}

fn named(refusal: &Refusal) -> (Option<&str>, Option<&str>) {
    (refusal.row.as_ref().map(RowKey::as_str), refusal.column.as_deref())
}

pub fn refused_bytes() -> Vec<(&'static str, Vec<u8>, (Option<&'static str>, Option<&'static str>))> {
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
    let counts = t.build().unwrap();
    let mut orphan = counts.clone();
    if let TableCell::Info(info) = orphan.rows().cell(0, 0).clone() {
        orphan = edited(&orphan, 0, 0, TableCell::Info(Box::new(RowInfo { parent: Some(RowKey::from("ghost")), ..*info })));
    }
    vec![
        ("a blank reading in a numeric column", edited(&s5, ger, 2, TableCell::Blank).to_bytes(), (Some("GER"), Some("factories"))),
        ("a cell of another kind", edited(&s5, ger, 2, TableCell::Text(tv("Many"), None)).to_bytes(), (Some("GER"), Some("factories"))),
        ("a row without its row information", edited(&s5, ger, 0, TableCell::Blank).to_bytes(), (Some("GER"), None)),
        ("a column declared not recorded that holds figures", declared.to_bytes(), (Some("GER"), Some("factories"))),
        ("a negative battle count", edited(&counts, 0, 1, TableCell::WinRate(Box::new(WinRate::new(Value::known(Fixed::integer(-1)), known(1))))).to_bytes(), (Some("r"), Some("w"))),
        ("a date between two hours", edited(&counts, 0, 2, TableCell::Hour(Value::known(Fixed::new(105, 1).unwrap()))).to_bytes(), (Some("r"), Some("d"))),
        ("a parent that is not in the table", orphan.to_bytes(), (Some("r"), None)),
    ]
}

pub fn refused_deltas() -> Vec<(&'static str, TableModel, TableModelDelta, (Option<&'static str>, Option<&'static str>))> {
    let base = 60_759_360;
    let log = event_feed(base + 5, &[("e1", base + 3, "GER", "War", false)]);
    let blank_info = rows_delta(StoreDelta::Tail(LogDelta { cells: vec![(RowKey::from("e1"), 0, TableCell::Blank)], ..Default::default() }));
    let s5 = five();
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
        t.build().unwrap()
    };
    let drop_parent = rows_delta(StoreDelta::Tail(LogDelta { dropped: 1, ..Default::default() }));
    let tree = tree();
    let row = tree.rows().position(&RowKey::from("arm")).unwrap();
    let info = RowInfo { total: true, ..tree.rows().info(row).clone() };
    let to_total = rows_delta(StoreDelta::Keyed(TableDelta { cells: vec![(RowKey::from("arm"), 0, TableCell::Info(Box::new(info)))], ..Default::default() }));
    vec![
        ("a delta that blanks a row's information", log, blank_info, (Some("e1"), None)),
        ("a spec that withholds a column whose cells hold figures", s5.clone(), withheld, (Some("GER"), Some("factories"))),
        ("a cell of another kind", s5, wrong, (Some("GER"), Some("factories"))),
        ("a front drop that orphans a child", parent, drop_parent, (Some("C"), None)),
        ("an open parent turned into a total", tree, to_total, (Some("arm"), None)),
    ]
}

#[test]
fn the_public_paths_refuse_by_name_what_breaks_the_tables_rules() {
    for (what, bytes, want) in refused_bytes() {
        match TableModel::read(&bytes) {
            Err(CodecError::Refused(r)) => assert_eq!(named(&r), want, "{what}: {r}"),
            other => panic!("{what}: decoding gave {other:?}, not a refusal by name"),
        }
    }
    for (what, model, delta, want) in refused_deltas() {
        let mut m = model.clone();
        let decoded = TableModelDelta::from_bytes(&delta.to_bytes()).expect("a refused delta still decodes");
        match m.apply(&decoded) {
            Err(DeltaError::Refused(r)) => assert_eq!(named(&r), want, "{what}: {r}"),
            other => panic!("{what}: applying gave {other:?}, not a refusal by name"),
        }
        assert_eq!(m, model, "{what}: a refused delta changes nothing");
    }
}
