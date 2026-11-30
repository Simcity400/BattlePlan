use proptest::prelude::*;
use scene_marks::Color;

use super::series::Line;
use super::*;
use crate::fixed::Fixed;
use crate::value::{Bound, Reason, Text, TextValue, Value};
use crate::{Art, Format};

fn value() -> impl Strategy<Value = Value> {
    prop_oneof![
        (-100_000i64..100_000, 0u8..3).prop_map(|(u, s)| Value::known(Fixed::new(i128::from(u), s).unwrap())),
        Just(Value::Zero),
        (0i64..1000).prop_map(|u| Value::partial(Fixed::integer(i128::from(u)), Reason::new("2 days unread").unwrap(), Bound::AtLeast)),
        Just(Value::NotRecorded(Reason::new("Not in this recording").unwrap())),
        Just(Value::NotApplicable(Reason::new("No navy").unwrap())),
    ]
}

fn cell() -> impl Strategy<Value = Cell> {
    prop_oneof![
        Just(Cell::Empty),
        value().prop_map(Cell::Value),
        "[a-z]{1,6}".prop_map(|s| Cell::Text(TextValue::Known(Text::new(s).unwrap()))),
        (0u32..u32::MAX).prop_map(|c| Cell::Paint(Paint::Recorded(Color(c)))),
        (0u8..20).prop_map(|s| Cell::Paint(Paint::Series(s))),
        Just(Cell::Art(Art::new("flag:GER", "GER"))),
        (-50i64..50).prop_map(Cell::Int),
    ]
}

const WIDTH: usize = 4;

fn columns() -> Vec<Column> {
    vec![
        Column::new("name", "Name"),
        Column::new("value", "Factories").format(Format::Integer),
        Column::new("paint", "Colour"),
        Column::new("rank", "Rank").format(Format::Decimal1),
    ]
}

fn table() -> impl Strategy<Value = Table> {
    prop::collection::vec((0u16..40, prop::collection::vec(cell(), WIDTH)), 0..30).prop_map(|rows| {
        let mut t = Table::new(columns());
        for (k, cells) in rows {
            let _ = t.push(RowKey::new(format!("K{k}")), cells);
        }
        t
    })
}

proptest! {
    #[test]
    fn table_delta_takes_a_to_b(a in table(), b in table()) {
        let d = a.diff(&b);
        let mut c = a.clone();
        c.apply(&d).unwrap();
        prop_assert_eq!(&c, &b);
        let back = TableDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut e = a;
        e.apply(&back).unwrap();
        prop_assert_eq!(&e, &b);
    }

    #[test]
    fn unchanged_table_gives_a_tiny_empty_delta(a in table()) {
        let d = a.diff(&a);
        prop_assert!(d.is_empty());
        prop_assert!(d.to_bytes().len() <= 5, "{} bytes", d.to_bytes().len());
    }

    #[test]
    fn table_round_trips(a in table()) {
        let back = Table::from_bytes(&a.to_bytes()).unwrap();
        prop_assert_eq!(&back, &a);
        prop_assert_eq!(back.position(&RowKey::new("K1")), a.position(&RowKey::new("K1")));
    }

    #[test]
    fn scalars_delta_takes_a_to_b(a in prop::collection::vec(("[a-c]", cell()), 0..6), b in prop::collection::vec(("[a-c]", cell()), 0..6)) {
        let build = |v: Vec<(String, Cell)>| {
            let mut s = Scalars::default();
            for (k, c) in v {
                s.set(k, c);
            }
            s
        };
        let (a, b) = (build(a), build(b));
        let d = a.diff(&b);
        let mut c = a.clone();
        c.apply(&d).unwrap();
        prop_assert_eq!(&c, &b);
        prop_assert_eq!(c.to_bytes(), b.to_bytes());
        prop_assert_eq!(ScalarsDelta::from_bytes(&d.to_bytes()).unwrap(), d);
        prop_assert!(a.diff(&a).set.is_empty());
    }

    #[test]
    fn series_delta_takes_a_to_b(a in prop::collection::vec((0u8..5, prop::collection::vec(value(), 0..8)), 0..5), extra in prop::collection::vec(value(), 0..4), reorder in any::<bool>()) {
        let mut seen = std::collections::HashSet::new();
        let lines: Vec<Line> = a
            .into_iter()
            .filter(|(k, _)| seen.insert(*k))
            .map(|(k, vs)| Line { key: RowKey::new(format!("S{k}")), points: vs.into_iter().enumerate().map(|(h, v)| (h as i32, v)).collect() })
            .collect();
        let old = Series { lines };
        let mut new = old.clone();
        if let Some(l) = new.lines.first_mut() {
            let start = l.points.len() as i32;
            l.points.extend(extra.into_iter().enumerate().map(|(h, v)| (start + h as i32, v)));
        }
        if reorder {
            new.lines.reverse();
        }
        let d = old.diff(&new);
        let mut c = old;
        c.apply(&d).unwrap();
        prop_assert_eq!(&c, &new);
        prop_assert!(d.replaced.is_empty());
        prop_assert_eq!(SeriesDelta::from_bytes(&d.to_bytes()).unwrap(), d);
        prop_assert_eq!(Series::from_bytes(&new.to_bytes()).unwrap(), new);
    }
}

#[test]
fn a_rank_swap_moves_one_row_not_all() {
    let mut a = Table::new(columns());
    for k in 0..20 {
        a.push(RowKey::new(format!("K{k}")), vec![Cell::Empty; WIDTH]).unwrap();
    }
    let mut b = a.clone();
    b.sort_by(|x, y| {
        let rank = |r: &Row| match r.key.as_str() {
            "K3" => 4,
            "K4" => 3,
            k => k[1..].parse::<i32>().unwrap(),
        };
        rank(x).cmp(&rank(y))
    });
    let d = a.diff(&b);
    assert_eq!(d.moves.len(), 1);
    let mut c = a.clone();
    c.apply(&d).unwrap();
    assert_eq!(c, b);
}

#[test]
fn a_log_appends_rows_and_changes_their_state() {
    let mut log = Log::new(vec![Column::new("state", "State")]);
    log.append(RowKey::new("battle-1"), vec![Cell::Int(0)]).unwrap();
    let mut later = log.clone();
    later.update(&RowKey::new("battle-1"), 0, Cell::Int(1));
    later.append(RowKey::new("battle-2"), vec![Cell::Int(0)]).unwrap();
    let d = log.diff(&later);
    assert_eq!((d.inserted.len(), d.cells.len(), d.moves.len()), (1, 1, 0));
    let mut c = log.clone();
    c.apply(&d).unwrap();
    assert_eq!(c, later);
}

#[test]
fn a_varint_whose_last_byte_overflows_128_bits_is_refused() {
    let mut damaged = vec![0x80; 18];
    damaged.push(0x04);
    assert_eq!(Reader::new(&damaged).uv(), Err(CodecError::BadNumber));
    let mut w = Writer::default();
    w.uv(u128::MAX);
    assert_eq!(Reader::new(&w.bytes).uv(), Ok(u128::MAX));
}

#[test]
fn a_delta_that_breaks_the_table_is_refused_and_leaves_it_unchanged() {
    let k = |key: &str| RowKey::new(key.to_owned());
    let row = |key: &str, width: usize| Row { key: k(key), cells: vec![Cell::Empty; width] };
    let mut a = Table::new(columns());
    a.push(k("K1"), vec![Cell::Int(1); WIDTH]).unwrap();
    a.push(k("K2"), vec![Cell::Int(2); WIDTH]).unwrap();
    let bad = [
        TableDelta { inserted: vec![row("K1", WIDTH)], ..TableDelta::default() },
        TableDelta { inserted: vec![row("K3", WIDTH), row("K3", WIDTH)], ..TableDelta::default() },
        TableDelta { inserted: vec![row("K3", WIDTH - 1)], ..TableDelta::default() },
        TableDelta { removed: vec![k("K9")], ..TableDelta::default() },
        TableDelta { cells: vec![(k("K1"), WIDTH as u32, Cell::Int(9))], ..TableDelta::default() },
        TableDelta { cells: vec![(k("K9"), 0, Cell::Int(9))], ..TableDelta::default() },
        TableDelta { removed: vec![k("K1")], cells: vec![(k("K1"), 0, Cell::Int(9))], ..TableDelta::default() },
        TableDelta { moves: vec![(k("K9"), 0)], ..TableDelta::default() },
        TableDelta { moves: vec![(k("K1"), 2)], ..TableDelta::default() },
    ];
    let want = [
        DeltaError::DuplicateKey,
        DeltaError::DuplicateKey,
        DeltaError::Width,
        DeltaError::UnknownKey,
        DeltaError::Column,
        DeltaError::UnknownKey,
        DeltaError::UnknownKey,
        DeltaError::UnknownKey,
        DeltaError::Position,
    ];
    for (d, want) in bad.into_iter().zip(want) {
        let mut c = a.clone();
        assert_eq!(c.apply(&d), Err(want), "{d:?}");
        assert_eq!(c, a, "{d:?}");
        assert_eq!(c.position(&k("K1")), Some(0), "{d:?}");
    }
    let mut c = a.clone();
    c.apply(&TableDelta { removed: vec![k("K1")], inserted: vec![row("K1", WIDTH)], ..TableDelta::default() }).unwrap();
    assert_eq!(c.row(&k("K1")).map(|r| r.cells.clone()), Some(vec![Cell::Empty; WIDTH]), "a removed key may come back");
}

#[test]
fn scalars_keep_one_canonical_key_order_and_refuse_duplicate_keys() {
    let mut ab = Scalars::default();
    ab.set("a", Cell::Int(1));
    ab.set("b", Cell::Int(2));
    let mut ba = Scalars::default();
    ba.set("b", Cell::Int(2));
    ba.set("a", Cell::Int(1));
    assert_eq!(ab, ba);
    assert_eq!(ab.to_bytes(), ba.to_bytes());
    let mut w = Writer::default();
    w.usize(2);
    for _ in 0..2 {
        w.str("a");
        Cell::Int(1).encode(&mut w);
    }
    assert_eq!(Scalars::from_bytes(&w.bytes), Err(CodecError::BadNumber));
}
