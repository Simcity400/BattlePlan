use std::sync::Arc;

use proptest::prelude::*;
use timeline::{Codec as _, Span};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Reason, TextValue, Value};

use crate::{ParamError, State, StateCodec, catalogue, chunk_of, chunks};

#[test]
fn every_core_dataset_reads_declared_columns_and_carries_the_identity_columns() {
    for dataset in [&crate::army::DATASET, &crate::factories::DATASET, &crate::countries::DATASET, &crate::holders::DATASET] {
        let descriptor = dataset.descriptor;
        assert!(descriptor.column("name").is_some() && descriptor.column("paint").is_some() && descriptor.column("tag").is_some());
        for input in dataset.inputs {
            for column in input.columns {
                crate::fold::column(input.table, column);
            }
        }
    }
}

#[test]
fn params_take_defaults_and_refuse_by_name() {
    let army = &catalogue::ARMY;
    assert_eq!(army.defaults().get("count"), Some("owner"));
    assert_eq!(army.params([("count", "host")]).unwrap().get("count"), Some("host"));
    assert!(matches!(army.params([("count", "both")]), Err(ParamError::Choice { name: "count", .. })));
    assert!(matches!(army.params([("country", "X")]), Err(ParamError::Unknown { .. })));
    assert_eq!(army.instance(army.defaults()).to_string(), "land.army?count=owner&parts=none");
    assert_eq!(catalogue::FACTORIES.instance(catalogue::FACTORIES.defaults()).to_string(), "world.factories");
    static OPEN: crate::Descriptor = crate::Descriptor {
        name: "test.open",
        version: 1,
        title: "Open",
        shape: crate::Shape::Table,
        key: "row key",
        columns: &[],
        cadence: crate::Cadence::Hourly,
        content: false,
        params: &[crate::ParamSpec { name: "regions", choices: &[], default: "", meaning: "A made-up set of ids" }],
        missing: "",
    };
    assert_eq!(OPEN.defaults().get("regions"), Some(""));
    assert_eq!(OPEN.params([("regions", "3,12")]).unwrap().get("regions"), Some("3,12"), "a parameter that declares no choices takes any value");
}

#[test]
fn a_part_column_matches_its_family_only() {
    let army = &catalogue::ARMY;
    assert!(army.column("part:infantry").is_some());
    assert!(army.column("part:").is_none());
    assert!(army.column("parts").is_none());
}

#[test]
fn chunks_cut_the_branch_at_fixed_absolute_hours() {
    let branch = Span::new(60_759_371, 60_846_733).unwrap();
    let cut = chunks(branch);
    assert_eq!(cut.first().unwrap().first(), branch.first());
    assert_eq!(cut.last().unwrap().last(), branch.last());
    for pair in cut.windows(2) {
        assert_eq!(pair[0].last() + 1, pair[1].first());
        assert_eq!(pair[1].first().rem_euclid(crate::CHUNK_HOURS), 0);
    }
    assert_eq!(chunk_of(&cut, branch.first()), Some(0));
    assert_eq!(chunk_of(&cut, cut[1].first()), Some(1));
    assert_eq!(chunk_of(&cut, branch.last() + 1), None);
}

fn other_part(key: &str) -> Option<String> {
    (key == "part:other").then(|| "Other".to_owned())
}

fn other_part_reworded(key: &str) -> Option<String> {
    (key == "part:other").then(|| "Everything Else".to_owned())
}

static WORDED: crate::Descriptor = crate::Descriptor {
    name: "test.worded",
    version: 1,
    title: "Worded",
    shape: crate::Shape::Table,
    key: "row key",
    columns: &[
        crate::NAME,
        crate::ColumnSpec::new("count", crate::CellKind::Value, "A count").label("Divisions").unit("Divisions"),
        crate::ColumnSpec::new("part:", crate::CellKind::Value, "One part").family().words(other_part),
    ],
    cadence: crate::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "",
};

static REWORDED: crate::Descriptor = crate::Descriptor {
    name: "test.worded",
    version: 1,
    title: "Worded",
    shape: crate::Shape::Table,
    key: "row key",
    columns: &[
        crate::NAME,
        crate::ColumnSpec::new("count", crate::CellKind::Value, "A count").label("Division Count").unit("Units"),
        crate::ColumnSpec::new("part:", crate::CellKind::Value, "One part").family().words(other_part_reworded),
    ],
    cadence: crate::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "",
};

fn worded_columns(descriptor: &'static crate::Descriptor) -> Vec<Column> {
    let count = descriptor.column("count").unwrap();
    let unit = widget_data::NumberFormat::new(0).unit(count.unit.unwrap());
    let other = descriptor.worded("part:other").unwrap();
    vec![
        Column::new("name", crate::NAME.label),
        Column::new("count", count.label).format(widget_data::Format::Number(unit)),
        Column::new("part:other", other.as_ref()),
        Column::new("part:panzer", "Panzer"),
    ]
}

fn worded_bytes(descriptor: &'static crate::Descriptor) -> (Vec<u8>, Vec<u8>, State) {
    let mut shown = crate::Shown::<u32>::new(Vec::new());
    shown.reset(worded_columns(descriptor));
    let known = |n: i128| Cell::Value(Value::known(Fixed::integer(n)));
    shown.set(1, RowKey::from("GER"), vec![Cell::Text(TextValue::from_option(Some("Germany"), Reason::new("no name").unwrap())), known(40), known(3), known(37)]);
    let mut out = Vec::new();
    assert!(shown.take(&mut out), "the first hour sets the columns and the row");
    let codec = StateCodec::of(descriptor);
    let reset = codec.settled(shown.shown(), &out).into_owned();
    let mut full = Vec::new();
    StateCodec::of(descriptor).encode_full(&Arc::new(shown.shown().clone()), &mut full);
    (reset, full, shown.shown().clone())
}

#[test]
fn rewording_a_label_or_unit_leaves_the_stored_bytes_unchanged() {
    let (reset, full, _) = worded_bytes(&WORDED);
    let (reset_again, full_again, reworded) = worded_bytes(&REWORDED);
    assert_eq!(reset, reset_again, "a fold's reset hour stores the same bytes whatever our labels and units say");
    assert_eq!(full, full_again, "a whole state stores the same bytes whatever our labels and units say");
    let mut codec = StateCodec::of(&REWORDED);
    let read = codec.decode_full(&full).unwrap();
    assert_eq!(*read, reworded, "the bytes stored under the old wording read back in the new wording");
    assert_eq!(read.table.columns(), worded_columns(&REWORDED).as_slice());
    assert_eq!(&*read.table.columns()[3].label, "Panzer", "a part named from the recording keeps its recorded name");
    let mut held = Arc::new(State::default());
    codec.apply_delta(&mut held, &reset).unwrap();
    assert_eq!(*held, reworded, "a reset hour reads back in the new wording too");
}

fn table(rows: &[(String, Option<i64>, u8)]) -> Table {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("battalions", "Battalions")]);
    for (key, value, paint) in rows {
        let value = value.map_or_else(|| Value::NotRecorded(Reason::new("not recorded").unwrap()), |v| Value::known(Fixed::integer(i128::from(v))));
        let name = TextValue::from_option(Some(key.as_str()), Reason::new("no name").unwrap());
        let _ = t.push(RowKey::from(key.as_str()), vec![Cell::Text(name), Cell::Paint(Paint::Series(*paint)), Cell::Value(value)]);
    }
    t
}

fn rows() -> impl Strategy<Value = Vec<(String, Option<i64>, u8)>> {
    proptest::collection::btree_map("[A-Z]{3}", (proptest::option::of(-5i64..5_000), 0u8..8), 0..40)
        .prop_map(|rows| rows.into_iter().map(|(k, (v, p))| (k, v, p)).collect())
}

proptest! {
    #[test]
    fn a_state_delta_rebuilds_the_next_state(a in rows(), b in rows(), refused in any::<bool>(), unplaced in 0u32..4, floor in any::<bool>(), same in any::<bool>()) {
        let base = Arc::new(State::new(table(&a)));
        let mut next = State::new(table(if same { &a } else { &b }));
        if refused { next.missing = Some(widget_data::missing::Missing::from("refused")); }
        next.population = crate::rows::Population { refused: floor.then(|| Reason::new("a holder is not known").unwrap()), unplaced, breakdown: None };
        let next = Arc::new(next);
        let mut codec = StateCodec::default();
        let mut bytes = Vec::new();
        codec.encode_delta(&base, &next, &mut bytes);
        let mut state = Arc::clone(&base);
        codec.apply_delta(&mut state, &bytes).unwrap();
        prop_assert_eq!(&state, &next, "a change of rows, refusal or population alone is a delta");
        let mut full = Vec::new();
        codec.encode_full(&next, &mut full);
        prop_assert_eq!(codec.decode_full(&full).unwrap(), next.clone());
    }
}

#[test]
fn item_r3_11_hours_at_the_ends_of_the_range_chunk_and_sort_without_overflow() {
    for (first, last) in [(i32::MAX - 1, i32::MAX), (i32::MIN, i32::MIN + 1), (i32::MAX - crate::CHUNK_HOURS - 5, i32::MAX)] {
        let branch = Span::new(first, last).unwrap();
        let cut = chunks(branch);
        assert_eq!((cut.first().unwrap().first(), cut.last().unwrap().last()), (first, last));
        assert!(cut.windows(2).all(|pair| i64::from(pair[0].last()) + 1 == i64::from(pair[1].first())));
    }
}

fn identity_named(name: &str) -> crate::Identity {
    crate::Identity { name: TextValue::from_option(Some(name), Reason::new("no name").unwrap()), paint: Paint::Series(1), art: None }
}

#[test]
fn item_r3_12_identity_is_never_carried_across_hours_where_it_was_unknown() {
    let mut identities = crate::Identities::default();
    identities.known(0, 9);
    identities.known(20, 29);
    identities.push("AAA", 0, identity_named("Alpha"));
    assert_eq!(identities.at("AAA", 5), identity_named("Alpha"));
    let unknown = identities.at("AAA", 12);
    assert!(matches!(&unknown.name, TextValue::Partial { text, .. } if text.as_str() == "AAA"), "an hour with unknown identity shows the tag with its reason: {:?}", unknown.name);
    assert_eq!((unknown.paint, unknown.art), (Paint::Role(scene_style::ColourRole::Missing), None), "no colour or flag is carried into the unknown hours");
    assert_eq!(identities.at("AAA", 25), identity_named("Alpha"));
    assert!(identities.changes_in(9, 10) && identities.changes_in(19, 20), "both edges of the unknown hours are changes");
    assert!(!identities.changes_in(10, 19));
    let mut late = crate::Identities::default();
    late.known(0, 99);
    late.push("BBB", 10, identity_named("Bravo"));
    late.push("BBB", 20, identity_named("Bravo the Second"));
    late.push("BBB", 0, identity_named("Bravo the Second"));
    assert_eq!(late.at("BBB", 5), identity_named("Bravo the Second"), "an earlier insertion equal to the last stored identity was dropped");
    assert_eq!(late.at("BBB", 15), identity_named("Bravo"));
}

#[test]
fn item_r3_13_every_holder_of_a_shared_tag_is_keyed_by_its_slot() {
    let identities = crate::Identities::unavailable("not loaded here");
    let keys = |holders: &[(&str, Option<u32>)]| {
        let mut rows = crate::rows::CountryRows::new(&catalogue::FACTORIES, &identities, 0);
        for &(tag, slot) in holders {
            rows.row(tag, slot);
        }
        rows.finish().rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(keys(&[("AAA", Some(7)), ("BBB", Some(1)), ("AAA", Some(3))]), ["AAA#3", "AAA#7", "BBB"], "both holders are qualified, not only the second");
    assert_eq!(keys(&[("AAA", Some(7))]), ["AAA"]);
    assert_eq!(keys(&[("AAA", None), ("AAA", None)]).len(), 2, "two holders without a slot stay two rows");
    let mut identities = crate::Identities::default();
    identities.known(0, 1);
    identities.push_slot("AAA", 3, 0, identity_named("South"));
    identities.push_slot("AAA", 7, 0, identity_named("North"));
    let mut rows = crate::rows::CountryRows::new(&catalogue::FACTORIES, &identities, 0);
    let name = rows.at("name");
    assert_eq!(rows.row("AAA", Some(7))[name], Cell::Text(identity_named("North").name));
    assert_eq!(rows.row("AAA", Some(3))[name], Cell::Text(identity_named("South").name));
}

#[test]
fn shown_set_sorted_matches_set_and_rejects_duplicate_keys_without_corrupting_state() {
    let cols = vec![Column::new("name", "Name"), Column::new("count", "Count")];
    let cell_n = |n: i128| Cell::Value(Value::known(Fixed::integer(n)));
    let cell_t = |s: &str| Cell::Text(TextValue::from_option(Some(s), Reason::new("no name").unwrap()));

    let mut via_sorted = crate::Shown::<u32>::new(cols.clone());
    let mut via_set = crate::Shown::<u32>::new(cols.clone());
    via_sorted.set_sorted(Vec::new());
    let mut exported = Vec::new();
    assert!(via_sorted.export(0, &mut |k, b| exported.push((k, b.to_vec()))));

    let rows = vec![
        (1u32, RowKey::from("AAA"), vec![cell_t("Alpha"), cell_n(10)]),
        (2u32, RowKey::from("BBB"), vec![cell_t("Bravo"), cell_n(20)]),
        (5u32, RowKey::from("CCC"), vec![cell_t("Charlie"), cell_n(30)]),
    ];
    via_sorted.set_sorted(rows.clone());
    assert!(via_sorted.has(2));
    assert!(!via_sorted.has(3));
    for (id, key, cells) in rows {
        via_set.set(id, key, cells);
    }
    let (mut out_sorted, mut out_set) = (Vec::new(), Vec::new());
    assert_eq!(via_sorted.take(&mut out_sorted), via_set.take(&mut out_set));
    assert_eq!(out_sorted, out_set);
    let snap = via_sorted.state();
    assert_eq!(*snap, *via_set.state());
    via_sorted.set_cell(2, 1, cell_n(99));
    via_set.set_cell(2, 1, cell_n(99));
    assert!(via_sorted.take(&mut out_sorted));
    assert!(via_set.take(&mut out_set));
    assert_eq!(out_sorted, out_set);
    assert_eq!(*via_sorted.state(), *via_set.state());
    assert_ne!(*snap, *via_sorted.state());

    let mut dup = crate::Shown::<u32>::new(cols);
    dup.set_sorted(vec![
        (1u32, RowKey::from("SAME"), vec![cell_t("One"), cell_n(1)]),
        (2u32, RowKey::from("SAME"), vec![cell_t("Two"), cell_n(2)]),
    ]);
    let mut dup_out = Vec::new();
    assert!(!dup.take(&mut dup_out));
    assert!(dup.fault().is_some());
    assert_eq!(dup.shown().table.len(), 0);
}

#[test]
fn shown_compact_matches_shown_new_across_mutations_and_export_import() {
    use crate::Shown;
    let cols = vec![Column::new("c0", "Col 0"), Column::new("c1", "Col 1")];
    let mut full: Shown<u64> = Shown::full(cols.clone());
    let mut compact: Shown<u64> = Shown::compact(cols.clone());

    let row_a = vec![Cell::Value(Value::known(Fixed::integer(10))), Cell::Value(Value::known(Fixed::integer(20)))];
    let row_b = vec![Cell::Value(Value::known(Fixed::integer(30))), Cell::Value(Value::Zero)];

    full.set(1, RowKey::new("A"), row_a.clone());
    full.set(2, RowKey::new("B"), row_b.clone());
    compact.set(1, RowKey::new("A"), row_a);
    compact.set(2, RowKey::new("B"), row_b);
    let (mut b_full, mut b_compact) = (Vec::new(), Vec::new());
    assert_eq!(full.take(&mut b_full), compact.take(&mut b_compact));
    assert_eq!(b_full, b_compact, "insert delta bytes must match");

    full.set_cell(1, 0, Cell::Value(Value::known(Fixed::integer(99))));
    full.remove(2);
    compact.set_cell(1, 0, Cell::Value(Value::known(Fixed::integer(99))));
    compact.remove(2);
    b_full.clear();
    b_compact.clear();
    assert_eq!(full.take(&mut b_full), compact.take(&mut b_compact));
    assert_eq!(b_full, b_compact, "cell update + remove delta bytes must match");

    let mut exported = Vec::new();
    assert!(compact.export(1, &mut |k, v| exported.push((k, v.to_vec()))));
    let mut reimported_full: Shown<u64> = Shown::full(cols.clone());
    let mut reimported_compact: Shown<u64> = Shown::compact(cols);
    reimported_full.import(1, &exported).expect("import into full");
    reimported_compact.import(1, &exported).expect("import into compact");
    assert_eq!(compact.state(), full.state());
    assert_eq!(reimported_compact.state(), full.state());
    assert_eq!(reimported_full.state(), full.state());
}
