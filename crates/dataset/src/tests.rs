use std::sync::Arc;

use proptest::prelude::*;
use timeline::{Codec as _, Span};
use widget_core::model::{Cell, Column, Model, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue, Value};

use crate::{ParamError, State, StateCodec, catalogue, chunk_of, chunks, find};

#[test]
fn registration_enumerates_every_declared_dataset() {
    let names: Vec<&str> = crate::all().map(|d| d.name).collect();
    assert_eq!(names, ["land.army", "world.factories"]);
    for descriptor in crate::all() {
        assert!(std::ptr::eq(find(descriptor.name).unwrap(), descriptor));
        assert!(descriptor.column("name").is_some() && descriptor.column("paint").is_some());
    }
}

#[test]
fn params_take_defaults_and_refuse_by_name() {
    let army = &catalogue::ARMY;
    assert_eq!(army.defaults().get("count"), Some("owner"));
    assert_eq!(army.params([("count", "host")]).unwrap().get("count"), Some("host"));
    assert!(matches!(army.params([("count", "both")]), Err(ParamError::Choice { name: "count", .. })));
    assert!(matches!(army.params([("country", "X")]), Err(ParamError::Unknown { .. })));
    assert_eq!(army.instance(army.defaults()).to_string(), "land.army?count=owner");
    assert_eq!(catalogue::FACTORIES.instance(catalogue::FACTORIES.defaults()).to_string(), "world.factories");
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
    fn a_state_delta_rebuilds_the_next_state(a in rows(), b in rows(), refused in any::<bool>()) {
        let base = Arc::new(State::new(table(&a)));
        let mut next = State::new(table(&b));
        if refused { next.missing = Some(Arc::from("refused")); }
        let next = Arc::new(next);
        let mut codec = StateCodec;
        let mut bytes = Vec::new();
        codec.encode_delta(&base, &next, &mut bytes);
        let mut state = Arc::clone(&base);
        codec.apply_delta(&mut state, &bytes).unwrap();
        prop_assert_eq!(&state, &next);
        let mut full = Vec::new();
        codec.encode_full(&next, &mut full);
        prop_assert_eq!(codec.decode_full(&full).unwrap(), next.clone());
        let mut direct = (*base).clone();
        direct.apply(&base.diff(&next));
        prop_assert_eq!(&direct, &*next);
    }
}
