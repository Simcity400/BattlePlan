use proptest::prelude::*;
use scene_marks::Color;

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
        prop::sample::select(scene_style::ColourRole::ALL.to_vec()).prop_map(|role| Cell::Paint(Paint::Role(role))),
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
        c.change(&d).unwrap();
        prop_assert_eq!(&c, &b);
        let back = TableDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut e = a;
        e.change(&back).unwrap();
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
        c.change(&d).unwrap();
        prop_assert_eq!(&c, &b);
        prop_assert_eq!(c.to_bytes(), b.to_bytes());
        prop_assert_eq!(ScalarsDelta::from_bytes(&d.to_bytes()).unwrap(), d);
        prop_assert!(a.diff(&a).set.is_empty());
    }
}

proptest! {
    #[test]
    fn same_storage_is_never_wrong_and_holds_for_a_shared_copy(a in cell(), b in cell()) {
        prop_assert!(a.same_storage(&a.clone()));
        if a.same_storage(&b) {
            prop_assert_eq!(&a, &b);
        }
    }
}

fn design_before(added: scene_style::ColourRole) -> Vec<scene_style::ColourRole> {
    scene_style::ColourRole::ALL.into_iter().filter(|role| *role != added).collect()
}

#[test]
fn a_stored_role_reads_as_the_same_role_after_a_role_is_added_before_it() {
    use scene_style::ColourRole;
    let older = design_before(ColourRole::FillControlSelected);
    for role in older.iter().copied() {
        let stored = Paint::Role(role).to_bytes();
        assert_eq!(Paint::decode_with(&mut Reader::new(&stored), &older), Ok(Paint::Role(role)), "{} stored by the newer design", role.name());
    }
}

#[test]
fn a_role_the_design_does_not_know_reads_as_a_named_unknown_role_drawn_as_missing() {
    use scene_style::ColourRole;
    let older = design_before(ColourRole::FillControlSelected);
    let stored = Paint::Role(ColourRole::FillControlSelected).to_bytes();
    let read = Paint::decode_with(&mut Reader::new(&stored), &older).unwrap();
    let Paint::UnknownRole(unknown) = read else { panic!("read as {read:?}") };
    assert_eq!(unknown.name(), "fill-control-selected");
    assert_eq!(read.to_bytes(), stored, "the unknown role is stored again under its own name");
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    assert_eq!(read.resolve(&tokens), Paint::Role(ColourRole::Missing).resolve(&tokens));
    let cell = Cell::Paint(Paint::UnknownRole(UnknownRole::named("a-role-from-a-newer-design")));
    assert_eq!(Cell::from_bytes(&cell.to_bytes()), Ok(cell));
    let long = "a-".repeat(UnknownRole::LONGEST);
    let mut w = Writer { bytes: vec![stored[0]] };
    w.str(&long);
    let read = Paint::from_bytes(&w.bytes).unwrap();
    let Paint::UnknownRole(cut) = read else { panic!("a long name read as {read:?}") };
    assert_eq!(cut.name(), &long[..UnknownRole::LONGEST]);
    for role in ColourRole::ALL {
        assert!(role.name().len() <= UnknownRole::LONGEST, "{}: an older design keeps a colour role's whole name only up to UnknownRole::LONGEST bytes", role.name());
    }
}

#[test]
fn an_equal_text_built_again_is_equal_but_not_the_same_storage() {
    let a = Cell::Text(TextValue::Known(Text::new("Kesprais Union").unwrap()));
    let b = Cell::Text(TextValue::Known(Text::new("Kesprais Union").unwrap()));
    assert_eq!(a, b);
    assert!(!a.same_storage(&b));
    assert!(Cell::Int(3).same_storage(&Cell::Int(3)));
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
    c.change(&d).unwrap();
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
    c.change(&d).unwrap();
    assert_eq!(c, later);
}

fn log_of(limit: u32, keys: std::ops::Range<u32>) -> Log {
    let mut log = Log::bounded(vec![Column::new("state", "State")], std::num::NonZeroU32::new(limit).unwrap());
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
    let mut w = Writer::default();
    w.list(&[Column::new("state", "State")], |w, c| c.encode(w));
    w.opt(&Some(0u64), |w, l| w.u64(*l));
    w.u64(0);
    w.usize(0);
    assert!(Log::<Cell>::from_bytes(&w.bytes).is_err(), "a log bounded at zero is refused");
    let empty = log_of(3, 0..0);
    let far = 1_000_000_000_000_000u64;
    let mut later = log_of(3, 0..0).starting_at(far);
    later.append(RowKey::new("late"), vec![Cell::Int(1)]).unwrap();
    let d = empty.diff(&later);
    assert!(d.reset.is_some() && d.dropped == 0, "a jump past an empty window resets instead of naming every discarded row");
    let mut c = empty.clone();
    c.change(&d).unwrap();
    assert_eq!((c.total(), c.position(&RowKey::new("late"))), (far + 1, Some(0)));
    let mut c = empty;
    assert_eq!(c.change(&LogDelta { dropped: far, ..LogDelta::default() }), Err(DeltaError::Position), "an empty window refuses a drop at once");
    let mut last = Log::<Cell>::new(vec![Column::new("state", "State")]).starting_at(u64::MAX);
    assert_eq!(last.append(RowKey::new("one"), vec![Cell::Int(1)]), Err(AppendError::Overflow), "a log at the last position takes no row");
    let row = |k: &str| Row { key: RowKey::new(k), cells: vec![Cell::Int(1)].into() };
    let mut near = Log::<Cell>::new(vec![Column::new("state", "State")]).starting_at(u64::MAX - 1);
    let before = near.clone();
    assert_eq!(near.change(&LogDelta { appended: vec![row("a"), row("b")], ..LogDelta::default() }), Err(DeltaError::Overflow), "a delta past the last position is refused whole");
    assert_eq!(near, before, "and changes nothing");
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
        prop_assert_eq!(d.reset.is_some(), b.dropped() - a.dropped() > a.len() as u64, "only a tail that moved past every row held resets");
        prop_assert!(d.reset.is_some() || d.appended.len() <= grow.min(limit) as usize);
        prop_assert!(d.cells.len() <= edits.len());
        let back = LogDelta::from_bytes(&d.to_bytes()).unwrap();
        let mut c = a;
        c.change(&back).unwrap();
        prop_assert_eq!(&c, &b);
        for k in 0..start + grow {
            let key = RowKey::new(format!("E{k}"));
            prop_assert_eq!(c.position(&key), b.position(&key));
        }
    }
}

#[test]
fn a_delta_that_breaks_the_log_is_refused_and_leaves_it_unchanged() {
    let k = |key: &str| RowKey::new(key.to_owned());
    let row = |key: &str, width: usize| Row { key: k(key), cells: vec![Cell::Empty; width].into() };
    let a = log_of(3, 0..2);
    let bad = [
        LogDelta { appended: vec![row("E5", 2)], ..LogDelta::default() },
        LogDelta { appended: vec![row("E1", 1)], ..LogDelta::default() },
        LogDelta { appended: vec![row("E5", 1), row("E5", 1)], ..LogDelta::default() },
        LogDelta { appended: vec![row("E5", 1), row("E6", 1)], ..LogDelta::default() },
        LogDelta { cells: vec![(k("E9"), 0, Cell::Int(9))], ..LogDelta::default() },
        LogDelta { cells: vec![(k("E0"), 1, Cell::Int(9))], ..LogDelta::default() },
        LogDelta { dropped: 1, cells: vec![(k("E0"), 0, Cell::Int(9))], ..LogDelta::default() },
        LogDelta { dropped: 3, ..LogDelta::default() },
        LogDelta { dropped: u64::MAX, ..LogDelta::default() },
    ];
    let named = |rule: &str, key: &str| DeltaError::Refused(Refusal::new(rule).row(k(key)));
    let want = [
        named(table::WRONG_WIDTH, "E5"),
        named(table::DUPLICATE_KEY, "E1"),
        named(table::DUPLICATE_KEY, "E5"),
        DeltaError::Bound,
        named(table::UNKNOWN_ROW, "E9"),
        named(table::UNKNOWN_COLUMN, "E0"),
        named(table::UNKNOWN_ROW, "E0"),
        DeltaError::Position,
        DeltaError::Position,
    ];
    for (d, want) in bad.into_iter().zip(want) {
        let mut c = a.clone();
        assert_eq!(c.change(&d), Err(want), "{d:?}");
        assert_eq!(c, a, "{d:?}");
        assert_eq!((c.position(&k("E0")), c.position(&k("E1"))), (Some(0), Some(1)), "{d:?}");
    }
    let mut c = a;
    c.change(&LogDelta { dropped: 1, appended: vec![row("E0", 1), row("E2", 1)], cells: vec![(k("E2"), 0, Cell::Int(9))], ..LogDelta::default() }).unwrap();
    assert_eq!((c.len(), c.dropped(), c.position(&k("E0")), c.get(2, 0)), (3, 1, Some(1), Some(&Cell::Int(9))), "a key that fell off may come back");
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
    let row = |key: &str, width: usize| Row { key: k(key), cells: vec![Cell::Empty; width].into() };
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
        TableDelta { moves: vec![(k("K1"), 0), (k("K2"), 0)], ..TableDelta::default() },
        TableDelta { moves: vec![(k("K1"), 1), (k("K1"), 0)], ..TableDelta::default() },
    ];
    let named = |rule: &str, key: &str| DeltaError::Refused(Refusal::new(rule).row(k(key)));
    let want = [
        named(table::DUPLICATE_KEY, "K1"),
        named(table::DUPLICATE_KEY, "K3"),
        named(table::WRONG_WIDTH, "K3"),
        named(table::UNKNOWN_ROW, "K9"),
        named(table::UNKNOWN_COLUMN, "K1"),
        named(table::UNKNOWN_ROW, "K9"),
        named(table::UNKNOWN_ROW, "K1"),
        named(table::UNKNOWN_ROW, "K9"),
        DeltaError::Position,
        DeltaError::Position,
        named(table::TWICE, "K1"),
    ];
    for (d, want) in bad.into_iter().zip(want) {
        let mut c = a.clone();
        assert_eq!(c.change(&d), Err(want), "{d:?}");
        assert_eq!(c, a, "{d:?}");
        assert_eq!(c.position(&k("K1")), Some(0), "{d:?}");
    }
    let mut c = a.clone();
    c.change(&TableDelta { removed: vec![k("K1")], inserted: vec![row("K1", WIDTH)], ..TableDelta::default() }).unwrap();
    assert_eq!(c.row(&k("K1")).map(|r| r.cells.to_vec()), Some(vec![Cell::Empty; WIDTH]), "a removed key may come back");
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
    let held: Vec<(&str, &Cell)> = ba.entries().collect();
    assert_eq!(held, [("a", &Cell::Int(1)), ("b", &Cell::Int(2))], "every key is read back, in the canonical order");
    let mut w = Writer::default();
    w.usize(2);
    for _ in 0..2 {
        w.str("a");
        Cell::Int(1).encode(&mut w);
    }
    assert_eq!(Scalars::from_bytes(&w.bytes), Err(CodecError::BadNumber));
}

#[test]
fn a_decoded_table_or_log_holding_one_key_twice_is_refused_by_name() {
    let k = |key: &str| RowKey::new(key.to_owned());
    let twice = |bytes: Vec<u8>| {
        let at = bytes.windows(2).position(|w| w == b"K2").expect("the second key is in the bytes");
        let mut b = bytes;
        b[at + 1] = b'1';
        b
    };
    let mut t = Table::new(columns());
    t.push(k("K1"), vec![Cell::Int(1); WIDTH]).unwrap();
    t.push(k("K2"), vec![Cell::Int(2); WIDTH]).unwrap();
    let want = CodecError::Refused(Refusal::new(table::DUPLICATE_KEY).row(k("K1")));
    assert_eq!(Table::<Cell>::from_bytes(&twice(t.to_bytes())), Err(want.clone()));
    let mut log = Log::new(columns());
    log.append(k("K1"), vec![Cell::Int(1); WIDTH]).unwrap();
    log.append(k("K2"), vec![Cell::Int(2); WIDTH]).unwrap();
    assert_eq!(Log::<Cell>::from_bytes(&twice(log.to_bytes())), Err(want));
}

#[test]
fn a_recorded_colour_resolves_through_the_mark_floor_of_its_scheme() {
    use scene_style::{Mode, Scale, Srgb8, Theme, Tokens};
    let grey = scene_marks::Color::rgba(0x3d, 0x3f, 0x40, 0xff);
    let pale = scene_marks::Color::rgba(0xf4, 0xe8, 0x9a, 0xff);
    for mode in [Mode::Dark, Mode::Light] {
        let tokens = Tokens::resolve(Theme::built_in(mode), Scale::ONE);
        for c in [grey, pale] {
            let drawn = Paint::Recorded(c).resolve(&tokens);
            let at = tokens.marks.contrast(Srgb8::new(drawn.r(), drawn.g(), drawn.b()));
            assert!(at >= scene_style::mark_floor(), "{mode:?}: {c:?} drawn as {drawn:?} clears only {at:.2}");
        }
    }
    let dark = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    assert_eq!(Paint::Recorded(pale).resolve(&dark), pale, "a colour already legible on its surface is drawn as recorded");
}

#[test]
fn a_widgets_series_keep_their_slots_colour_unless_one_already_shown_looks_like_it() {
    use crate::series::SeriesColours;
    use scene_style::{Mode, Scale, Theme, Tokens};
    for mode in [Mode::Dark, Mode::Light] {
        let tokens = Tokens::resolve(Theme::built_in(mode), Scale::ONE);
        let ramp = &tokens.series;
        let room = SeriesColours::room(&tokens);
        assert!((7..=ramp.len()).contains(&room), "{mode:?}: {room} colours apart");
        let mut book = SeriesColours::new(&tokens);
        let dealt = book.deal((0..40u8).map(|s| (s, Paint::Series(s))));
        let got: Vec<usize> = (0..40u8).filter_map(|s| dealt.get(&s).flatten()).map(usize::from).collect();
        assert_eq!(got.len(), room, "{mode:?}: as many series as colours apart, the rest fold into Other");
        for (n, &a) in got.iter().enumerate() {
            assert!(got[n + 1..].iter().all(|&b| ramp.apart(a, b)), "{mode:?}: {a} looks like another shown slot");
        }
        assert_eq!((dealt.get(&0), dealt.get(&7)), (Some(Some(0)), Some(Some(7))), "{mode:?}: a slot apart from the rest keeps its own colour");
        let mut two = SeriesColours::new(&tokens);
        let shared = two.deal([("laws", Paint::Series(0)), ("ideas", Paint::Series(0))]);
        assert_eq!(shared.get(&"ideas"), Some(Some(0)), "{mode:?}: of two series given one slot, the first by name keeps it");
        assert!(shared.get(&"laws").flatten().is_some_and(|s| s != 0 && ramp.apart(0, usize::from(s))), "{mode:?}: and the other takes a colour apart from it");
        assert_eq!(shared.paint(&"ideas", Paint::Series(0)), Some(Paint::Series(0)), "{mode:?}: a series is drawn in the slot it was dealt");
        assert_eq!(shared.paint(&"unseen", Paint::Series(3)), Some(Paint::Series(3)), "{mode:?}: a series the deal never saw keeps its slot");

        let country = Paint::Series(0).resolve(&tokens);
        let mut mixed = SeriesColours::new(&tokens);
        let met = mixed.deal([("GER", Paint::Recorded(country)), ("laws", Paint::Series(0)), ("ideas", Paint::Series(1))]);
        assert_eq!(met.paint(&"GER", Paint::Recorded(country)), Some(Paint::Recorded(country)), "{mode:?}: a country keeps the game's colour");
        let laws = met.paint(&"laws", Paint::Series(0)).map(|p| p.resolve(&tokens));
        assert!(laws.is_some_and(|c| c != country && ramp.colours().iter().position(|r| Color::from(*r) == c).is_some_and(|at| ramp.apart(0, at))), "{mode:?}: a category steps away from a shown country it looks like, as from a category");
        assert_eq!(met.paint(&"ideas", Paint::Series(1)), Some(Paint::Series(1)), "{mode:?}: a category apart from every shown country keeps its slot");

        let mut full = SeriesColours::new(&tokens);
        let folded = full.deal((0..40u8).map(|s| (s, Paint::Series(s))));
        assert!((0..40u8).any(|s| folded.paint(&s, Paint::Series(s)).is_none()), "{mode:?}: a series past the ramp is drawn as Other, not in a colour another holds");
    }
}
