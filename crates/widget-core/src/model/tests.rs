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
        c.apply(&d);
        prop_assert_eq!(&c, &b);
        let back = TableDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut e = a;
        e.apply(&back);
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
        c.apply(&d);
        for k in ["a", "b", "c"] {
            prop_assert_eq!(c.get(k), b.get(k));
        }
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
        c.apply(&d);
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
    c.apply(&d);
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
    assert_eq!((d.appended.len(), d.cells.len(), d.dropped), (1, 1, 0));
    let mut c = log.clone();
    c.apply(&d);
    assert_eq!(c, later);
}

fn log_of(limit: u32, keys: std::ops::Range<u32>) -> Log {
    let mut log = Log::bounded(vec![Column::new("state", "State")], limit);
    for k in keys {
        log.append(RowKey::new(format!("E{k}")), vec![Cell::Int(i64::from(k))]).unwrap();
    }
    log
}

#[test]
fn a_bounded_log_keeps_its_tail_and_counts_what_fell_off() {
    let log = log_of(3, 0..5);
    assert_eq!((log.len(), log.dropped(), log.total()), (3, 2, 5));
    assert_eq!(log.position(&RowKey::new("E2")), Some(0));
    assert_eq!(log.position(&RowKey::new("E1")), None);
    assert_eq!(Log::from_bytes(&log.to_bytes()).unwrap(), log);
}

proptest! {
    #[test]
    fn a_log_delta_carries_only_the_tail_change(limit in 1u32..12, start in 0u32..20, grow in 0u32..20, edits in prop::collection::vec((0u32..40, -9i64..9), 0..6)) {
        let a = log_of(limit, 0..start);
        let mut b = log_of(limit, 0..start + grow);
        for (k, v) in &edits {
            b.update(&RowKey::new(format!("E{k}")), 0, Cell::Int(*v));
        }
        let d = a.diff(&b);
        prop_assert!(d.reset.is_none());
        prop_assert!(d.appended.len() <= grow.min(limit) as usize);
        prop_assert!(d.cells.len() <= edits.len());
        let back = LogDelta::from_bytes(&d.to_bytes()).unwrap();
        let mut c = a;
        c.apply(&back);
        prop_assert_eq!(&c, &b);
        for k in 0..start + grow {
            let key = RowKey::new(format!("E{k}"));
            prop_assert_eq!(c.position(&key), b.position(&key));
        }
    }
}
