use proptest::prelude::*;

use super::*;

fn f(x: f64) -> Fixed {
    Fixed::from_f64(x).unwrap()
}

fn reason(text: &str) -> Reason {
    Reason::new(text).unwrap()
}

fn known(x: f64) -> Value {
    Value::known(f(x))
}

fn partial(x: f64, why: &str) -> Value {
    Value::partial(f(x), reason(why), Bound::Partial)
}

fn at_least(x: f64, why: &str) -> Value {
    Value::partial(f(x), reason(why), Bound::AtLeast)
}

#[test]
fn constructors_keep_zero_apart_and_refuse_blank_reasons_and_non_finite_numbers() {
    assert_eq!(known(42.0).kind(), ValueKind::Known);
    assert_eq!(known(0.0), Value::Zero);
    assert_eq!(Value::known(Fixed::integer(0)), Value::Zero);
    assert_eq!(Value::known(Ratio::ZERO), Value::<Ratio>::Zero);
    assert_eq!(
        Value::<Fixed>::NotRecorded(reason("Unrecorded")).kind(),
        ValueKind::NotRecorded
    );
    assert_eq!(
        Value::<Fixed>::NotApplicable(reason("Not at war")).kind(),
        ValueKind::NotApplicable
    );
    assert_eq!(partial(12.0, "Gaps excluded").kind(), ValueKind::Partial);
    assert_eq!(Nonzero::new(Fixed::ZERO), None);

    assert_eq!(Fixed::from_f64(f64::NAN), Err(NumberError::NotFinite));
    assert_eq!(Fixed::from_f64(f64::INFINITY), Err(NumberError::NotFinite));
    assert_eq!(Text::new(""), Err(ValueError::BlankText));
    assert_eq!(Text::new("   \t\n "), Err(ValueError::BlankText));
    assert_eq!(Reason::new(""), Err(ValueError::BlankReason));
    assert_eq!(Reason::new("   "), Err(ValueError::BlankReason));
}

#[test]
fn a_reason_is_shown_as_a_short_label_only_when_it_was_written_as_one() {
    let label = Reason::label("Before recording").unwrap();
    assert_eq!(label.short(), Some("Before recording"));
    assert_eq!(label.wording(), Wording::Label);
    assert_eq!(reason("Not at war").short(), None, "a reason written as an explanation is never taken for a label, however few its words");
    assert_eq!(Reason::label("Pas encore lu, faute de lecture complète").unwrap().short(), Some("Pas encore lu, faute de lecture complète"), "a label is shown as written, whatever its words");
    assert_ne!(label, reason("Before recording"), "a label and an explanation of the same words are different reasons");
    assert_eq!(Reason::label(" "), Err(ValueError::BlankReason));
}

#[test]
fn nullable_and_integer_text_readings_map_to_their_meaning() {
    let omitted = || Missing::NotRecorded(reason("Omitted"));
    assert_eq!(
        Value::<Fixed>::from_option(None, Missing::NotApplicable(reason("No garrison")), None),
        Value::NotApplicable(reason("No garrison"))
    );
    assert_eq!(
        Value::<Fixed>::from_option(None, omitted(), None),
        Value::NotRecorded(reason("Omitted"))
    );
    assert_eq!(
        Value::from_option(Some(f(0.0)), omitted(), None),
        Value::Zero
    );
    assert_eq!(
        Value::from_option(
            Some(f(5.0)),
            omitted(),
            Some((reason("Gaps"), Bound::Partial))
        ),
        partial(5.0, "Gaps")
    );
    let no_value = || Missing::NotRecorded(reason("No value"));
    assert_eq!(
        Value::from_integer_text(Some("0"), no_value(), None),
        Ok(Value::Zero)
    );
    assert_eq!(
        Value::from_integer_text(Some("9007199254740993123"), no_value(), None),
        Ok(Value::known(Fixed::integer(9_007_199_254_740_993_123)))
    );
    assert!(Value::from_integer_text(Some("not-a-bigint"), no_value(), None).is_err());
    assert!(Value::from_integer_text(Some("1.5"), no_value(), None).is_err());
    let big = (1_i128 << 60) + 7;
    assert_eq!(
        Value::known(Fixed::integer(big)).measured(),
        Some(Fixed::integer(big))
    );
    assert_eq!(known(12.5).measured(), Some(Fixed::new(125, 1).unwrap()));
}

#[test]
fn sorting_puts_absent_values_last_in_both_directions_and_breaks_ties_by_name_then_key() {
    let rows = [
        ("z", "Zulu", Value::NotRecorded(reason("Missing"))),
        ("b", "Bravo", known(10.0)),
        ("a", "Alpha", Value::Zero),
        ("c2", "Bravo", known(10.0)),
        ("c1", "Bravo", known(10.0)),
        ("na", "Aardvark", Value::NotApplicable(reason("N/A"))),
        ("p", "Partial", partial(25.0, "Gaps")),
        ("0", "", known(10.0)),
        ("0z", "", Value::Zero),
        ("zz", "Zulu", Value::Zero),
    ];
    let order = |direction| {
        let mut sorted: Vec<_> = rows.iter().collect();
        sorted.sort_by(|x, y| compare_rows((&x.2, x.1, &x.0), (&y.2, y.1, &y.0), direction));
        sorted.into_iter().map(|row| row.0).collect::<Vec<_>>()
    };
    assert_eq!(
        order(Direction::Descending),
        ["p", "b", "c1", "c2", "0", "a", "zz", "0z", "na", "z"],
        "a row whose name is not recorded never wins a tie"
    );
    assert_eq!(
        order(Direction::Ascending),
        ["a", "zz", "0z", "b", "c1", "c2", "0", "p", "na", "z"]
    );
    let values: Vec<&Value> = rows.iter().map(|row| &row.2).collect();
    assert!(!ranks_zero(Direction::Descending, values.iter().copied()), "with nothing below zero, a zero is not ranked into a top");
    assert!(ranks_zero(Direction::Ascending, values.iter().copied()));
    let below = known(-1.0);
    assert!(ranks_zero(Direction::Descending, values.iter().copied().chain([&below])), "a zero above a value below zero is a place");
    assert!(Value::<Fixed>::Zero.is_zero() && !known(0.5).is_zero() && !at_least(0.0, "Gaps").is_zero());
    assert!(at_least(0.0, "Gaps").is_nothing() && partial(0.0, "Gaps").is_nothing() && Value::<Fixed>::Zero.is_nothing(), "a lower bound of zero is not known to be anything");
    assert!(!known(0.5).is_nothing() && !at_least(0.5, "Gaps").is_nothing() && !Value::<Fixed>::NotRecorded(reason("Missing")).is_nothing());
    assert!(!holds_place([&Value::Zero, &at_least(0.0, "Gaps")]), "a row whose every drawn measure is nothing holds no place in a top");
    assert!(holds_place([&at_least(0.0, "Gaps"), &at_least(0.84, "Gaps")]), "a row ranked at nothing keeps its place while its other side holds something");
    assert!(holds_place([&Value::<Fixed>::NotRecorded(reason("Missing"))]), "an unread measure is not known to be nothing");
    let side = |ranked: f64, other: f64, name: &'static str| ([at_least(ranked, "Gaps"), at_least(other, "Gaps")], name, name);
    let mut paired = [side(0.0, 0.0, "Abkhazia"), side(0.0, 0.84, "United Kingdom"), side(0.84, 0.0, "Protektorat")];
    paired.sort_by(|a, b| compare_shown((&a.0, a.1, &a.2), (&b.0, b.1, &b.2), Direction::Descending));
    assert_eq!(paired.map(|row| row.1), ["Protektorat", "United Kingdom", "Abkhazia"], "rows tied on the ranked measure break on the other measure they draw before the name");
    let place = |row: &[Value; 2]| Place::of(row.iter());
    let kept = |rows: &[[Value; 2]], followed: usize| {
        let mut rows: Vec<(usize, [Value; 2])> = rows.iter().cloned().enumerate().collect();
        let empty = keep_places(&mut rows, crate::body::NOTHING_RANKED, |(i, _)| *i == followed, |(_, row)| place(row));
        (rows.into_iter().map(|(i, _)| i).collect::<Vec<_>>(), empty.map(|e| (e.label().to_owned(), e.why().map(ToString::to_string))))
    };
    let some = [known(2.0), Value::Zero];
    let zero = [Value::Zero, Value::Zero];
    let open = [at_least(0.0, "Bombing in hours the recording missed is not counted"), Value::Zero];
    assert_eq!(kept(&[some, zero.clone(), open.clone()], 1), (vec![0, 1], None), "the followed row is pinned while another row holds a place");
    assert_eq!(kept(&[zero.clone(), zero.clone()], 1), (vec![], Some(("No Country Above Zero".to_owned(), None))), "with no row holding a place, the followed one included, the top says so instead of listing a lone zero");
    assert_eq!(
        kept(&[zero, open], 0),
        (vec![], Some(("Nothing Seen".to_owned(), Some("Bombing in hours the recording missed is not counted".to_owned())))),
        "a lower bound of zero among them says what is known, with its reason, never that nothing happened"
    );
    assert_eq!(kept(&[], 0), (vec![], None), "a top with no candidates leaves its family's own empty reading");
    assert_eq!((crate::body::nothing("No Bombing Damage", [&Value::<Fixed>::Zero]).label(), crate::body::nothing("No Bombing Damage", [&partial(0.0, "Read in part")]).why().map(|why| why.as_str())), ("No Bombing Damage", Some("Read in part")));
    assert!(below.is_below_zero() && !Value::<Fixed>::Zero.is_below_zero());
    let huge = Value::known(Fixed::integer(1 << 80));
    let huger = Value::known(Fixed::integer((1 << 80) + 1));
    assert_eq!(
        huge.compare(&huger, Direction::Descending),
        Ordering::Greater
    );
}

#[test]
fn text_from_a_product_that_is_blank_or_absent_is_not_recorded_with_the_reason() {
    let why = || reason("Name not localised");
    assert_eq!(
        TextValue::from_option(Some("  "), why()),
        TextValue::NotRecorded(why())
    );
    assert_eq!(
        TextValue::from_option(None, why()),
        TextValue::NotRecorded(why())
    );
    assert_eq!(
        TextValue::from_option(Some("Brest"), why()),
        TextValue::Known(Text::new("Brest").unwrap())
    );
    let names = ["Item 10", "item 9", "Item 9", "Alpha", "alpha"];
    let mut sorted = names.map(|name| TextValue::from_option(Some(name), why()));
    sorted.sort_by(|a, b| a.compare(b, Direction::Ascending));
    let sorted: Vec<&str> = sorted
        .iter()
        .map(|value| value.text().unwrap().as_str())
        .collect();
    assert_eq!(sorted, ["alpha", "Alpha", "item 9", "Item 9", "Item 10"]);
}

#[test]
fn sums_keep_missing_terms_visible_and_never_return_a_silent_zero() {
    let sum = |values: &[Value]| Value::sum(values).unwrap();
    assert_eq!(sum(&[known(1.5), known(2.5)]), known(4.0));
    assert_eq!(sum(&[known(2.0), known(-2.0)]), Value::Zero);
    assert_eq!(sum(&[]), Value::Zero);
    assert_eq!(
        sum(&[known(1.0), Value::NotRecorded(reason("Gap"))]),
        partial(1.0, "Gap"),
        "a missing term turns the total partial"
    );
    assert_eq!(
        sum(&[
            Value::NotRecorded(reason("Gap")),
            Value::NotRecorded(reason("Other"))
        ]),
        Value::NotRecorded(reason("Gap"))
    );
    assert_eq!(
        sum(&[known(3.0), Value::NotApplicable(reason("No navy"))]),
        known(3.0)
    );
    assert_eq!(
        sum(&[Value::NotApplicable(reason("No navy"))]),
        Value::NotApplicable(reason("No navy"))
    );
    assert_eq!(
        sum(&[known(3.0), at_least(2.0, "Lower")]),
        at_least(5.0, "Lower")
    );
    assert_eq!(
        sum(&[at_least(3.0, "Lower"), partial(2.0, "Gaps")]),
        partial(5.0, "Gaps")
    );
    assert_eq!(
        sum(&[at_least(3.0, "Lower"), Value::NotRecorded(reason("Gap"))]),
        partial(3.0, "Gap")
    );
    assert_eq!(
        sum(&[
            known(1.0),
            Value::NotRecorded(reason("Gap")),
            Value::Pending(reason("Reading"))
        ]),
        Value::Pending(reason("Reading"))
    );
    let max = Value::known(Fixed::new(i128::MAX, 0).unwrap());
    assert_eq!(Value::sum(&[max.clone(), max]), Err(Overflow));
}

#[test]
fn differences_ratios_and_shares_follow_the_honest_rules() {
    assert_eq!(known(5.0).difference(&known(2.0)).unwrap(), known(3.0));
    assert_eq!(known(2.0).difference(&known(2.0)).unwrap(), Value::Zero);
    assert_eq!(
        at_least(5.0, "Lower").difference(&known(2.0)).unwrap(),
        at_least(3.0, "Lower")
    );
    assert_eq!(
        known(5.0).difference(&at_least(2.0, "Lower")).unwrap(),
        partial(3.0, "Lower")
    );
    assert_eq!(
        known(5.0)
            .difference(&Value::NotRecorded(reason("Gap")))
            .unwrap(),
        Value::NotRecorded(reason("Gap"))
    );
    assert_eq!(
        Value::NotApplicable(reason("No navy"))
            .difference(&Value::Pending(reason("Reading")))
            .unwrap(),
        Value::Pending(reason("Reading"))
    );

    let third = known(1.0).ratio(&known(3.0)).unwrap();
    assert_eq!(third, Value::known(Ratio::new(1, 3).unwrap()));
    assert_eq!(
        known(1.0).ratio(&Value::Zero).unwrap(),
        Value::NotApplicable(reason(NOTHING_TO_DIVIDE_BY))
    );
    assert_eq!(
        known(1.0).share(&Value::Zero).unwrap(),
        Value::NotApplicable(reason(TOTAL_IS_ZERO))
    );
    assert_eq!(
        known(1.0).share(&partial(0.0, "Gaps")).unwrap(),
        Value::NotRecorded(reason("Gaps"))
    );
    assert_eq!(
        at_least(1.0, "Lower").share(&known(4.0)).unwrap(),
        Value::partial(Ratio::new(1, 4).unwrap(), reason("Lower"), Bound::AtLeast)
    );
    assert_eq!(
        known(1.0).share(&at_least(4.0, "Lower")).unwrap(),
        Value::partial(Ratio::new(1, 4).unwrap(), reason("Lower"), Bound::Partial)
    );
    assert_eq!(
        Value::Zero.share(&known(4.0)).unwrap(),
        Value::<Ratio>::Zero
    );
    assert_eq!(
        Value::NotRecorded(reason("Gap"))
            .share(&known(4.0))
            .unwrap(),
        Value::<Ratio>::NotRecorded(reason("Gap"))
    );
}

#[test]
fn extremes_and_the_bar_scale_ignore_nothing_silently() {
    let values = [
        known(3.0),
        known(-7.0),
        Value::NotApplicable(reason("No navy")),
    ];
    assert_eq!(Value::max_of(&values), Some(known(3.0)));
    assert_eq!(Value::min_of(&values), Some(known(-7.0)));
    assert_eq!(Value::max_of(&[] as &[Value]), None);
    let with_gap = [known(3.0), Value::NotRecorded(reason("Gap"))];
    assert_eq!(Value::max_of(&with_gap), Some(partial(3.0, "Gap")));
    assert_eq!(Value::min_of(&with_gap), Some(partial(3.0, "Gap")));
    let lower = [known(3.0), at_least(2.0, "Lower")];
    assert_eq!(Value::max_of(&lower), Some(at_least(3.0, "Lower")));
    assert_eq!(Value::min_of(&lower), Some(partial(2.0, "Lower")));
    assert_eq!(
        Value::max_of(&[
            Value::<Fixed>::NotApplicable(reason("A")),
            Value::NotRecorded(reason("B"))
        ]),
        Some(Value::NotRecorded(reason("B")))
    );
    assert_eq!(
        Value::max_of(&[known(1.0), Value::Pending(reason("Reading"))]),
        Some(Value::Pending(reason("Reading")))
    );
    assert_eq!(
        Value::largest_magnitude(&[
            known(3.0),
            known(-7.5),
            partial(5.0, "Gaps"),
            Value::NotRecorded(reason("Gap"))
        ]),
        Ok(Some(f(7.5)))
    );
    assert_eq!(
        Value::largest_magnitude(&[Value::NotRecorded(reason("Gap"))]),
        Ok(None)
    );
    assert_eq!(
        Value::largest_magnitude(&[Value::Zero]),
        Ok(Some(Fixed::ZERO))
    );
}

fn any_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        (-50_i64..50).prop_map(|units| Value::known(Fixed::from(units))),
        (-50_i64..50).prop_map(|units| Value::partial(
            Fixed::from(units),
            reason("Gaps"),
            Bound::Partial
        )),
        Just(Value::NotRecorded(reason("Gap"))),
        Just(Value::NotApplicable(reason("No navy"))),
        Just(Value::Pending(reason("Reading"))),
    ]
}

proptest! {
    #[test]
    fn sorting_is_a_total_order_with_absent_values_last(values in proptest::collection::vec(any_value(), 0..40), descending in any::<bool>()) {
        let direction = if descending { Direction::Descending } else { Direction::Ascending };
        let mut sorted = values.clone();
        sorted.sort_by(|a, b| a.compare(b, direction));
        let first_absent = sorted.iter().position(Value::is_absent).unwrap_or(sorted.len());
        prop_assert!(sorted[first_absent..].iter().all(Value::is_absent));
        for pair in sorted[..first_absent].windows(2) {
            prop_assert_ne!(pair[0].compare(&pair[1], direction), Ordering::Greater);
        }
        for a in &values {
            for b in &values {
                prop_assert_eq!(a.compare(b, direction), b.compare(a, direction).reverse());
            }
        }
    }

    #[test]
    fn a_sum_is_exact_only_when_every_term_is(values in proptest::collection::vec(any_value(), 0..12)) {
        let total = Value::sum(&values).unwrap();
        let exact = values.iter().all(|value| value.exact().is_some() || matches!(value, Value::NotApplicable(_)));
        if !exact {
            prop_assert!(total.exact().is_none(), "{:?} summed to {:?}", values, total);
        }
    }
}

#[test]
fn a_relabelled_text_keeps_its_state_and_a_text_with_no_words_keeps_its_own() {
    let known = TextValue::Known(Text::new("Kestrel Union").unwrap());
    assert_eq!(known.relabelled("Kestrel Union (Exiles)".into()), TextValue::Known(Text::new("Kestrel Union (Exiles)").unwrap()));
    let partial = TextValue::Partial { text: Text::new("Kestrel").unwrap(), reason: reason("name read in part"), bound: Bound::Partial };
    assert_eq!(partial.relabelled("Kestrel Union".into()), TextValue::Partial { text: Text::new("Kestrel Union").unwrap(), reason: reason("name read in part"), bound: Bound::Partial }, "a partial name stays partial with its reason");
    let missing = TextValue::NotRecorded(reason("no name"));
    assert_eq!(missing.relabelled("Anything".into()), missing, "a name not recorded is never given one");
    assert_eq!(known.relabelled(String::new()), known, "words that make no text leave the label as it was");
}
