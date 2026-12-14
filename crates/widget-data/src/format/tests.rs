use proptest::prelude::*;

use super::*;
use crate::fixed::MAX_SCALE;
use crate::value::Bound;

fn f(x: f64) -> Fixed {
    Fixed::from_f64(x).unwrap()
}

fn raw(units: i128, scale: u8) -> Fixed {
    Fixed::new(units, scale).unwrap()
}

fn scaled(x: f64, scale: u8) -> Fixed {
    raw(x.trunc() as i128, scale)
}

fn shown(value: Fixed, format: &Format) -> String {
    format_shown(value, format).unwrap()
}

fn number(decimals: u8) -> NumberFormat {
    NumberFormat::new(decimals)
}

fn reason(text: &str) -> Reason {
    Reason::new(text).unwrap()
}

fn state(value: &Value, format: &Format) -> Formatted {
    format_value(value, format, &FormatOptions::default()).unwrap()
}

fn spoken(value: &Value, format: &Format) -> String {
    state(value, format).spoken
}

#[test]
fn zero_prints_zero_and_absent_and_partial_values_carry_their_reasons() {
    let zero = state(&Value::Zero, &Format::Integer);
    assert_eq!((zero.look, zero.drawn.as_str()), (Look::Zero, "0"));
    let zero = state(&Value::Zero, &Format::Number(number(0)));
    assert_eq!((zero.look, zero.drawn.as_str()), (Look::Zero, "0"));
    let missing = state(&Value::NotRecorded(reason("Unrecorded")), &Format::Integer);
    assert_eq!(
        (missing.look, missing.drawn.as_str()),
        (Look::NotRecorded, "\u{2014}")
    );
    assert_eq!(missing.reason, Some(reason("Unrecorded")), "the reason is kept, typed, for the recording details");
    let not_applicable = state(
        &Value::NotApplicable(reason("Not at war")),
        &Format::Integer,
    );
    assert_eq!(
        (not_applicable.look, not_applicable.drawn.as_str(), not_applicable.reason.as_ref().map(Reason::as_str)),
        (Look::NotApplicable, "None", Some("Not at war")),
        "a reading that does not apply says a word in every family, never the dash that means not recorded"
    );
    let worded = crate::fact::Fact::new("", std::borrow::Cow::Owned(Value::NotApplicable(reason("Shares research, adds no figure"))), &Format::Integer).worded(Some("Sharing"));
    assert_eq!((worded.text().look, worded.text().drawn.as_str(), worded.text().spoken.as_str()), (Look::NotApplicable, "Sharing", "Sharing"), "and the view's own word where it gives one");
    let recorded = crate::fact::Fact::new("", std::borrow::Cow::Owned(Value::known(f(3.0))), &Format::Integer).worded(Some("Sharing"));
    assert_eq!(recorded.text().drawn, "3", "a word never stands in for a figure");

    let part = state(
        &Value::partial(f(120.0), reason("Gaps excluded"), Bound::Partial),
        &Format::Integer,
    );
    assert_eq!((part.look, part.drawn.as_str()), (Look::Figure, "120"), "a partial figure is a plain number");
    assert_eq!(part.reason, Some(reason("Gaps excluded")));
    let pending = state(&Value::Pending(reason("Name is loading")), &Format::Integer);
    assert_eq!(pending.look, Look::Pending);
    assert_eq!(pending.drawn, "\u{2026}");
    assert_eq!(pending.spoken, "Loading");
    assert_eq!(pending.reason, Some(reason("Name is loading")));

    assert_eq!(spoken(&Value::Zero, &Format::Integer), "0");
    assert_eq!(spoken(&Value::NotRecorded(reason("No sensor")), &Format::Integer), "Not recorded");
    assert_eq!(spoken(&Value::NotApplicable(reason("Peacetime")), &Format::Integer), "None", "an inapplicable reading speaks its word, never a bare dash or the missing-data words");
    assert_eq!(
        spoken(
            &Value::partial(f(15.0), reason("Gaps"), Bound::Partial),
            &Format::Integer
        ),
        "15"
    );
    let at_least = state(
        &Value::partial(f(15.0), reason("Gaps"), Bound::AtLeast),
        &Format::Integer,
    );
    assert_eq!(at_least.look, Look::Figure);
    assert_eq!(
        (
            at_least.drawn.as_str(),
            at_least.exact.as_str(),
            at_least.spoken.as_str()
        ),
        ("15", "15", "15")
    );
    assert_eq!(crate::tooltip::TipValue::of(&at_least), crate::tooltip::TipValue::Partial { figure: "At least 15".into(), reason: "Gaps".into(), bound: crate::Bound::AtLeast }, "a lower bound's hover says what is known in words, its reason beneath; the body draws the bare figure and its foot says Part Not Recorded");
    assert_eq!(crate::tooltip::TipValue::of(&at_least).unit(Some("PP")), crate::tooltip::TipValue::Partial { figure: "At least 15 PP".into(), reason: "Gaps".into(), bound: crate::Bound::AtLeast });
    assert_eq!(crate::tooltip::TipValue::of(&part), crate::tooltip::TipValue::Partial { figure: "120".into(), reason: "Gaps excluded".into(), bound: crate::Bound::Partial }, "a figure read in part is not a lower bound and keeps its plain figure");
    assert_eq!(crate::tooltip::TipValue::of(&missing), crate::tooltip::TipValue::NotRecorded("Unrecorded".into()));
}

#[test]
fn large_integers_keep_every_digit_in_every_format() {
    let big = Value::known(Fixed::integer((1 << 60) + 7));
    assert_eq!(spoken(&big, &Format::Decimal1), "1,152,921,504,606,846,983");
    assert_eq!(
        spoken(&big, &Format::Percent2),
        "1,152,921,504,606,846,983%"
    );
    assert_eq!(
        spoken(&big, &Format::Number(number(2))),
        "1,152,921,504,606,846,983"
    );
    let seconds = Value::known(Fixed::integer(3600 * 100_000_000_000_000_000 + 61));
    assert_eq!(
        spoken(&seconds, &Format::ClockSeconds),
        "100000000000000000:01:01"
    );

    let float = Value::known(f(1e21));
    let integer = Value::known(Fixed::integer(10_i128.pow(21)));
    for format in [Format::Integer, Format::Decimal1, Format::Percent2] {
        assert_eq!(spoken(&float, &format), spoken(&integer, &format));
    }
    assert_eq!(
        spoken(&float, &Format::Integer),
        "1,000,000,000,000,000,000,000"
    );
}

#[test]
fn no_format_spells_a_number_with_an_exponent() {
    let samples = [1e21, 1e-7, 9_007_199_254_740_993.0];
    for sample in samples {
        let cases = [
            (Format::Integer, f(sample)),
            (Format::WholePercent, scaled(sample, 5)),
            (Format::Amount, scaled(sample, 5)),
            (Format::Width, scaled(sample, 5)),
            (Format::ClockSeconds, f(sample)),
            (Format::Decimal1, f(sample)),
            (Format::Percent2, f(sample)),
            (Format::Number(number(2)), scaled(sample, 2)),
            (
                Format::Number(number(2).percent(Percent::Fraction)),
                scaled(sample, 2),
            ),
            (Format::Number(number(2)), f(sample)),
            (Format::Number(number(2).signed()), f(sample)),
        ];
        for (format, value) in cases {
            let text = shown(value, &format);
            assert!(
                !text.contains('e') && !text.contains('E'),
                "{format:?} on {sample} gave {text}"
            );
        }
    }
    assert_eq!(
        shown(scaled(1e21, 2), &Format::Number(number(2))),
        "10,000,000,000,000,000,000"
    );
    assert_eq!(
        shown(
            scaled(1e21, 2),
            &Format::Number(number(2).percent(Percent::Fraction))
        ),
        "1,000,000,000,000,000,000,000%"
    );
    assert_eq!(
        shown(f(1e21), &Format::Number(number(2))),
        "1,000,000,000,000,000,000,000"
    );
    assert_eq!(shown(scaled(1e-7, 2), &Format::Number(number(2))), "0");
    assert_eq!(shown(f(1e-7), &Format::Decimal1), "<0.1");
    let truncated: Vec<String> = [47_484_000, 40_950_000, 140_000, -149_999]
        .into_iter()
        .map(|units| shown(raw(units, 5), &Format::Number(number(0))))
        .collect();
    assert_eq!(truncated, ["474", "409", "1", "\u{2212}1"]);
    let amounts: Vec<String> = [420_000_000, 248_975_000, 400_000, 170_000]
        .into_iter()
        .map(|units| shown(raw(units, 5), &Format::Amount))
        .collect();
    assert_eq!(amounts, ["4,200", "2,489", "4", "1.7"]);
    assert_eq!(shown(f(1e-7), &Format::Percent2), "<0.01%");
    assert_eq!(shown(f(1e-7), &Format::Number(number(2))), "<0.01");
    assert_eq!(
        shown(f(9_007_199_254_740_993.0), &Format::Integer),
        "9,007,199,254,740,992"
    );
    assert_eq!(
        shown(
            scaled(9_007_199_254_740_993.0, 2),
            &Format::Number(number(2))
        ),
        "90,071,992,547,409"
    );
    assert_eq!(
        shown(f(1e21), &Format::ClockSeconds),
        "277777777777777777:46:40"
    );
}

#[test]
fn missing_vocabulary_and_compact_suffixes_keep_the_exact_figure() {
    let named = format_value(
        &Value::NotRecorded(reason("Sensor offline")),
        &Format::Integer,
        &FormatOptions {
            figure: Some("Fuel"),
            ..FormatOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        (named.look, named.drawn.as_str(), named.spoken.as_str()),
        (Look::NotRecorded, "\u{2014}", "Not recorded"),
        "a named figure is a dash too; its name and reason go to the recording details"
    );

    assert_eq!(
        format_compact(f(1_250_000.0), &Format::Integer).unwrap(),
        Compact {
            text: "1.25M".into(),
            exact: "1,250,000".into(),
            compacted: true
        }
    );
    assert_eq!(
        format_compact(f(850.0), &Format::Integer).unwrap(),
        Compact {
            text: "850".into(),
            exact: "850".into(),
            compacted: false
        }
    );
    let compact = format_value(
        &Value::known(f(45_600.0)),
        &Format::Integer,
        &FormatOptions {
            compact: true,
            ..FormatOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        (
            compact.look,
            compact.drawn.as_str(),
            compact.exact.as_str(),
            compact.spoken.as_str()
        ),
        (Look::Figure, "45.6K", "45,600", "45,600")
    );
}

#[test]
fn display_precision_rules_for_units_signs_shares_progress_and_recorded_percent() {
    let resistance = state(&Value::known(raw(2_233_012, 5)), &Format::RecordedPercent(1));
    let tip = crate::tooltip::TipRow::of("Resistance", &resistance);
    assert_eq!(tip.value, crate::tooltip::TipValue::Figure("22.3%".into()), "a card gives the row's figure at the row's precision");
    assert_eq!(resistance.exact, "22.33012%");
    assert_eq!(shown(raw(813_076, 2), &Format::Number(number(2).fixed())), "8,130");
    assert_eq!(shown(raw(62_537, 4), &Format::Number(number(5).fixed())), "6.25");
    let celsius = |decimals| Format::Number(number(decimals).fixed().unit("°C"));
    assert_eq!(shown(f(0.0), &celsius(1)), "0 °C");
    assert_eq!(shown(f(-5.2), &celsius(1)), "\u{2212}5.2 °C");
    assert_eq!(shown(f(12.0), &celsius(1)), "12 °C");
    let signed_points = Format::Number(number(1).percent(Percent::Points).signed());
    assert_eq!(shown(f(15.5), &signed_points), "+15.5%");
    assert_eq!(shown(f(-10.2), &signed_points), "\u{2212}10.2%");
    assert_eq!(shown(f(0.0), &signed_points), "0%");
    let signed = Format::Number(number(0).signed());
    assert_eq!(shown(f(0.4), &signed), "+<1");
    assert_eq!(shown(f(-0.4), &signed), "\u{2212}<1");
    assert_eq!(shown(f(120.7), &signed), "+120");
    assert_eq!(shown(f(-120.7), &signed), "\u{2212}120");
    assert_eq!(shown(f(-5.0), &Format::Percent2), "\u{2212}5%");

    let shares = [
        (0.0, "0%"),
        (0.0001, "<1%"),
        (0.0099, "<1%"),
        (0.01, "1%"),
        (0.03, "3%"),
        (0.042, "4%"),
        (0.045, "5%"),
        (0.073, "7%"),
        (0.0999, "10%"),
        (0.15, "15%"),
        (0.334, "33%"),
        (0.415, "42%"),
        (0.6667, "67%"),
        (0.994, "99%"),
        (0.995, ">99%"),
        (0.9999, ">99%"),
        (1.0, "100%"),
    ];
    for (share, text) in shares {
        assert_eq!(format_share(f(share)).unwrap(), text, "share {share}");
        assert_eq!(format_part_share(share), text, "a breakdown part's share {share} reads as every other share");
    }
    assert!(Fixed::from_f64(f64::NAN).is_err());
    assert_eq!(format_share(f(-0.1)), Err(FormatError::ShareOutOfRange));
    assert_eq!(format_share(f(1.25)), Err(FormatError::ShareOutOfRange));
    assert_eq!(
        state(&Value::NotRecorded(reason("Missing share")), &Format::Share).look,
        Look::NotRecorded
    );
    let tiny = state(&Value::known(f(0.0004)), &Format::Share);
    assert_eq!((tiny.look, tiny.drawn.as_str()), (Look::Figure, "<1%"));

    let celsius_scaled = |units| shown(raw(units, 5), &celsius(1));
    assert_eq!(celsius_scaled(255_000), "2.5 °C");
    assert_eq!(celsius_scaled(260_000), "2.6 °C");
    assert_eq!(shown(raw(101_999, 5), &Format::Number(number(2))), "1.01");
    assert_eq!(shown(raw(4_000, 5), &Format::Number(number(1))), "<0.1");
    assert_eq!(celsius_scaled(-4_000), "\u{2212}<0.1 °C");
    assert_eq!(
        shown(raw(4_000, 5), &Format::Number(number(1).signed())),
        "+<0.1"
    );
    assert_eq!(shown(f(0.04), &Format::Decimal1), "<0.1");
    assert_eq!(
        shown(f(-0.04), &Format::Number(number(1).unit("°C"))),
        "\u{2212}<0.1 °C"
    );
    assert_eq!(shown(f(-1.5), &signed), "\u{2212}1");
    assert_eq!(
        shown(f(1000.0), &Format::Number(number(0).unit("days"))),
        "1,000 days"
    );
    assert_eq!(shown(f(1000.0), &Format::Percent2), "1,000%");
    let compact = |x: f64| format_compact(f(x), &Format::Integer).unwrap();
    assert_eq!(
        (compact(7_139.0).text, compact(7_139.0).exact),
        ("7.13K".into(), "7,139".into())
    );
    assert_eq!(compact(999_999.0).text, "999K");
    assert_eq!(compact(1_439.0).text, "1.43K");

    let progress = [
        (0.0, "0%"),
        (0.009, "0%"),
        (0.29, "29%"),
        (0.57, "57%"),
        (0.58, "58%"),
        (0.625, "62%"),
        (0.996, "99%"),
        (0.999999999, "99%"),
        (1.0, "100%"),
        (1.25, "125%"),
    ];
    for (fraction, text) in progress {
        assert_eq!(format_progress(f(fraction)), text, "progress {fraction}");
    }
    assert_eq!(shown(f(99.6), &Format::Progress), "99%");
    assert_eq!(shown(f(100.0), &Format::Progress), "100%");

    let recorded = [
        (0.0, 1, false, "0%"),
        (75.0, 1, false, "75%"),
        (75.3, 1, false, "75.3%"),
        (75.25, 1, false, "75.2%"),
        (0.14 * 100.0, 1, false, "14%"),
        (0.29 * 100.0, 1, false, "28.9%"),
        (65.335, 0, false, "65%"),
        (99.999, 0, false, "99%"),
        (45.20999, 2, false, "45.2%"),
        (45.219, 2, false, "45.21%"),
        (0.4, 0, false, "<1%"),
        (-5.2, 1, false, "\u{2212}5.2%"),
        (15.5, 1, true, "+15.5%"),
        (-10.29, 1, true, "\u{2212}10.2%"),
        (0.0, 1, true, "0%"),
    ];
    for (value, decimals, signed, text) in recorded {
        assert_eq!(
            format_recorded_percent(f(value), decimals, signed),
            text,
            "recorded {value} at {decimals} decimals"
        );
    }
    assert_eq!(shown(f(11.0 / 5975.0), &Format::Share), "<1%");
    assert_eq!(shown(f(0.0), &Format::Share), "0%");
    let figure = |value: f64, format: &Format| {
        let shown = state(&Value::known(f(value)), format);
        (shown.drawn, shown.exact, shown.spoken)
    };
    assert_eq!(
        figure(0.24, &Format::Share),
        ("24%".into(), "24%".into(), "24%".into())
    );
    assert_eq!(
        figure(99.6, &Format::Progress),
        ("99%".into(), "99.6%".into(), "99.6%".into())
    );
    assert_eq!(
        figure(0.145, &Format::Share),
        ("15%".into(), "14.5%".into(), "14.5%".into())
    );
    assert_eq!(figure(0.0004, &Format::Share).1, "0.04%");
    let percent = state(&Value::known(f(12.3456789)), &Format::RecordedPercent(1));
    assert_eq!(
        (percent.drawn.as_str(), percent.unabbreviated.as_str(), percent.exact.as_str(), percent.spoken.as_str()),
        ("12.3%", "12.3%", "12.3456789%", "12.3456789%"),
        "a percentage keeps its body precision on hover too, so a card never disagrees with its row, and speaks and exports the recording"
    );
    let two = Format::Number(NumberFormat::new(2).fixed());
    let cut = state(&Value::known(f(99.55902)), &two);
    let whole = state(&Value::known(Fixed::integer(8_000)), &two);
    assert_eq!(
        (cut.drawn.as_str(), cut.unabbreviated.as_str(), whole.drawn.as_str(), whole.unabbreviated.as_str()),
        ("99.55", "99.55", "8,000", "8,000"),
        "the hover gives the same meaningful decimals and large amounts are whole"
    );
    assert_eq!(
        state(&Value::known(Fixed::integer(0)), &Format::Share).exact,
        "0%"
    );
    assert_eq!(
        state(&Value::known(Fixed::integer(1)), &Format::Share).exact,
        "100%"
    );
    for out_of_range in [2, -1] {
        assert_eq!(
            format_value(
                &Value::known(Fixed::integer(out_of_range)),
                &Format::Share,
                &FormatOptions::default()
            ),
            Err(FormatError::ShareOutOfRange)
        );
    }

    let ratios = [
        (14_500, 100_000, "15%"),
        (14_499, 100_000, "14%"),
        (2_850, 100_000, "3%"),
        (0, 100_000, "0%"),
        (100_000, 100_000, "100%"),
        (1, 100_000, "<1%"),
        (99_499, 100_000, "99%"),
        (99_999, 100_000, ">99%"),
    ];
    for (numerator, denominator, text) in ratios {
        assert_eq!(format_share_ratio(numerator, denominator).unwrap(), text);
    }
    let two = RationalOptions {
        max_decimals: 2,
        ..RationalOptions::default()
    };
    assert_eq!(
        format_rational(327_680_000_000_327, 32_768, two).unwrap(),
        "10,000,000,000"
    );
    assert_eq!(format_rational(1, 32_768, two).unwrap(), "<0.01");
    let five = RationalOptions { max_decimals: 5, ..two };
    assert_eq!(format_rational(123_456, 1_000, five).unwrap(), "123.45");
    assert_eq!(format_rational_nearest(123_456, 1_000, five).unwrap(), "123.46");
    assert_eq!(format_rational_nearest(100_025, 100, five).unwrap(), "1,000");
    assert_eq!(
        format_compact_rational(
            597_999 * 32_768 + 20_000,
            32_768,
            RationalOptions::default()
        )
        .unwrap(),
        Compact {
            text: "597K".into(),
            exact: "597,999.6103515625".into(),
            compacted: true
        }
    );
    assert_eq!(
        format_compact_rational(3, 2, RationalOptions::default()).unwrap(),
        Compact {
            text: "1".into(),
            exact: "1.5".into(),
            compacted: false
        }
    );
    assert_eq!(
        format_rational(1, 0, RationalOptions::default()),
        Err(FormatError::NonPositiveDenominator)
    );
    assert_eq!(
        format_share_ratio(1, 0),
        Err(FormatError::NonPositiveDenominator)
    );
    assert_eq!(
        format_share_ratio(-1, 10),
        Err(FormatError::ShareOutOfRange)
    );
}

#[test]
fn speech_and_copy_carry_the_recorded_figure_when_a_value_is_shortened() {
    let trade_flow = Format::Number(number(1).signed());
    assert_eq!(shown(raw(16, 2), &trade_flow), "+0.1");
    assert_eq!(state(&Value::known(raw(16, 2)), &trade_flow).exact, "+0.16");
    assert_eq!(state(&Value::known(raw(32, 2)), &trade_flow).exact, "+0.32");
    let flow = state(&Value::known(raw(16, 2)), &trade_flow);
    assert_eq!(
        (flow.drawn.as_str(), flow.spoken.as_str()),
        ("+0.1", "+0.16")
    );
    assert_eq!(
        format_compact(raw(123_456, 2), &Format::Number(number(0))).unwrap(),
        Compact {
            text: "1.23K".into(),
            exact: "1,234.56".into(),
            compacted: true
        }
    );
    assert_eq!(
        format_compact(f(1234.6), &Format::Integer).unwrap().exact,
        "1,234.6"
    );
    assert_eq!(
        format_compact(f(7_136.0), &Format::Integer).unwrap().exact,
        "7,136"
    );
    let partial = state(
        &Value::partial(raw(16, 2), reason("One market not read"), Bound::Partial),
        &trade_flow,
    );
    assert_eq!(partial.drawn, "+0.1");
    assert_eq!(partial.spoken, "+0.16", "a partial figure is spoken as a plain number");
}

#[test]
fn a_number_is_cut_from_its_round_trip_spelling_never_rounded_first() {
    let one = Format::Number(number(1));
    assert_eq!(
        shown(f(9_007_199_254_740_991.0), &Format::Integer),
        "9,007,199,254,740,991"
    );
    assert_eq!(shown(f(0.09999999999999998), &one), "<0.1");
    assert_eq!(shown(f(0.09999999999999998), &Format::Decimal1), "<0.1");
    assert_eq!(shown(f(2.55), &one), "2.5");
    assert_eq!(shown(f(1.005), &Format::Number(number(2))), "1");
    assert_eq!(
        shown(f(1e-7), &Format::Number(number(7).fixed())),
        "<0.01"
    );
    assert_eq!(
        shown(f(1e21), &Format::Integer),
        "1,000,000,000,000,000,000,000"
    );
    assert_eq!(
        format_recorded_percent(f(0.09999999999999998), 1, false),
        "<0.1%"
    );
    assert_eq!(format_share(f(0.0009999999999999998)).unwrap(), "<1%");
}

#[test]
fn thousands_separators_and_the_decimal_mark_stay_fixed_on_every_machine() {
    assert_eq!(shown(f(1_234.5), &Format::Decimal1), "1,234");
    assert_eq!(shown(f(1_234.5), &Format::Amount), "1,234");
    assert_eq!(shown(f(-1_234.5), &Format::Amount), "\u{2212}1,234");
    assert_eq!(format_exact(f(1_234_567.25), &Format::Amount).unwrap(), "1,234,567.25");
    assert_eq!(format_compact(f(1_500.0), &Format::Amount).unwrap().text, "1.5K");
    assert_eq!((grouped(999_u32), grouped(1_000_u32), grouped(u128::MAX).len()), ("999".to_owned(), "1,000".to_owned(), 51));
    assert_eq!((grouped_signed(-1_234_567_i64), grouped_signed(i128::MIN).chars().next()), ("\u{2212}1,234,567".to_owned(), Some(MINUS)));
    assert_eq!((counted(1_usize, "Day", "Days"), counted(0_usize, "Day", "Days"), counted(1.5, "Day", "Days")), ("1 Day".to_owned(), "0 Days".to_owned(), "1.5 Days".to_owned()));
    let padded = format_shared(f(0.4), &Format::Amount, &set_forms(&[f(0.4), f(0.25)], &Format::Amount)[0]).unwrap();
    assert_eq!(padded, "0.40");
    assert!(same_figure(&padded, &shown(f(0.4), &Format::Amount)) && same_figure("40.0%", "40%") && same_figure("\u{2212}1,234.50", "\u{2212}1234.5"), "two figures this module printed for one value are the same figure: {padded}");
    assert!(!same_figure("73.6K", "73,653") && !same_figure("12%", "12") && !same_figure("1.5K", "1.5M") && !same_figure("+3", "3"), "a shortened figure, another unit or another sign is not");
    assert_eq!((format_padded(f(1.5), 2).unwrap(), format_padded(f(2.0), 2).unwrap()), ("1.50".to_owned(), "2.00".to_owned()), "a padded figure keeps every decimal it is asked for");
    assert_eq!((format_ratio_padded(3, 2, 2).unwrap(), format_ratio_padded(1, 1_000_000, 2).unwrap().chars().next()), ("1.50".to_owned(), Some('<')), "a ratio is padded unless it is below its smallest step");
    assert_eq!(format_points(f(12.5), &Format::RecordedPercent(1)).unwrap(), "12.5 pp", "a difference of percentages is in points");
    assert_eq!(format_points(f(12.5), &Format::Decimal1).unwrap(), shown(f(12.5), &Format::Decimal1), "and any other figure is printed as it is");
    assert!(prints_whole_share(1, 3) && prints_whole_share(0, 5) && prints_whole_share(5, 5) && !prints_whole_share(1, 1_000) && !prints_whole_share(999, 1_000), "a share prints whole unless it reads below 1% or above 99%");
    assert_eq!(whole_percents(&[1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0]), Some(vec![34, 33, 33]), "whole percents of a whole sum to 100, the largest remainder rounding up first");
    assert_eq!(whole_percents(&[0.5, 0.25]), None, "parts that are not the whole are not rounded to it");
}

#[test]
fn the_clock_truncates_seconds_and_progress_truncates_its_own_decimal() {
    assert_eq!(shown(f(3_661.0), &Format::ClockSeconds), "1:01:01");
    assert_eq!(shown(f(3_661.9), &Format::ClockSeconds), "1:01:01");
    assert_eq!(shown(f(-30.0), &Format::ClockSeconds), "0:00:00");
    let clock = |x: f64| state(&Value::known(f(x)), &Format::ClockSeconds);
    assert_eq!((clock(3_661.9).exact.as_str(), clock(3_661.9).spoken.as_str()), ("1:01:01.9", "1:01:01.9"));
    assert_eq!((clock(-30.0).exact.as_str(), clock(-30.0).spoken.as_str()), ("\u{2212}0:00:30", "\u{2212}0:00:30"));
    let debt = state(&Value::known(f(-12.5)), &Format::Amount);
    assert_eq!((debt.drawn.as_str(), debt.exact.as_str(), debt.spoken.as_str()), ("\u{2212}12.5", "\u{2212}12.5", "\u{2212}12.5"));
    let compact = |x: f64| format_compact(f(x), &Format::Amount).unwrap().text;
    assert_eq!((compact(-1_234.0), compact(1_234.0)), ("\u{2212}1.23K".to_owned(), "1.23K".to_owned()));
    assert_eq!(format_progress(f(0.009999999999999)), "0%");
    assert_eq!(format_progress(f(0.57)), "57%");
    assert_eq!(format_progress(f(0.29)), "29%");
    assert_eq!(format_progress(f(0.999999999999999)), "99%");
}

#[test]
fn exact_rationals_scaled_percents_texts_widest_samples_and_decimal_options() {
    assert_eq!(
        format_exact_rational(1, 3, false, false, None).unwrap(),
        "1/3"
    );
    assert_eq!(
        format_exact_rational(-2, 6, true, true, Some("div")).unwrap(),
        "\u{2212}1/3% div"
    );
    assert_eq!(
        format_exact_rational(3, 8, true, false, None).unwrap(),
        "+0.375"
    );
    assert_eq!(
        format_exact_rational(0, 7, false, false, None).unwrap(),
        "0"
    );
    assert_eq!(
        format_scaled_percent(12_345, 100_000, false).unwrap(),
        "0.12%"
    );
    assert_eq!(format_scaled_percent(5, 1, true).unwrap(), "+5%");

    let share = Value::known(Ratio::new(1, 3).unwrap());
    let third = format_share_value(&share, &FormatOptions::default()).unwrap();
    assert_eq!(
        (third.drawn.as_str(), third.exact.as_str(), third.spoken.as_str()),
        ("33%", "100/3%", "33%")
    );
    let armour = Value::known(Ratio::new(41, 2774).unwrap());
    assert_eq!(format_share_value(&armour, &FormatOptions::default()).unwrap().spoken, "1%");
    let half = Value::known(Ratio::new(1, 2).unwrap());
    let eighth = Value::known(Ratio::new(1, 8).unwrap());
    assert_eq!(
        [&half, &eighth].map(|share| format_share_value(share, &FormatOptions::default()).unwrap()).map(|f| (f.exact, f.spoken)),
        [("50%".to_owned(), "50%".to_owned()), ("12.5%".to_owned(), "12.5%".to_owned())]
    );

    let place = TextValue::from_option(Some("Brest"), reason("Name not localised"));
    let shown_place = format_text(&place, &FormatOptions::default());
    assert_eq!(
        (shown_place.look, shown_place.drawn.as_str()),
        (Look::Figure, "Brest")
    );

    assert_eq!(widest_sample(&Format::Integer), "9,999,999");
    assert_eq!(
        widest_sample(&Format::Number(number(3).unit("t"))),
        "9,999,999 t"
    );
    assert_eq!(
        widest_sample(&Format::Number(number(0).percent(Percent::Points))),
        "100.00%"
    );
    assert_eq!(widest_sample(&Format::ClockSeconds), "99:59:59");

    assert_eq!(clamp_decimals(None, 5), 0);
    assert_eq!(clamp_decimals(Some(3), 5), 2);
    assert_eq!(clamp_decimals(Some(9), 5), 2);
    assert_eq!(clamp_decimals(Some(-2), 5), 0);

    let glyphs: Vec<Glyph> = state(&Value::known(f(-1204.5)), &Format::Decimal1)
        .glyphs()
        .collect();
    assert_eq!(
        glyphs,
        [
            Glyph::Char(MINUS),
            Glyph::Digit(1),
            Glyph::Char(','),
            Glyph::Digit(2),
            Glyph::Digit(0),
            Glyph::Digit(4)
        ]
    );
}

fn any_fixed() -> impl Strategy<Value = Fixed> {
    (any::<i128>(), 0..=MAX_SCALE).prop_map(|(units, scale)| raw(units, scale))
}

fn modest_fixed() -> impl Strategy<Value = Fixed> {
    (any::<i64>(), 0_u8..=8).prop_map(|(units, scale)| raw(i128::from(units), scale))
}

fn any_number_format() -> impl Strategy<Value = NumberFormat> {
    (
        0_u8..=12,
        any::<bool>(),
        any::<bool>(),
        prop_oneof![
            Just(Percent::No),
            Just(Percent::Fraction),
            Just(Percent::Points)
        ],
        prop_oneof![Just(None), Just(Some("days")), Just(Some("°C"))],
    )
        .prop_map(|(decimals, fixed, signed, percent, unit)| NumberFormat {
            decimals,
            fixed,
            signed,
            percent,
            unit: unit.map(Arc::from),
        })
}

fn any_format() -> impl Strategy<Value = Format> {
    prop_oneof![
        Just(Format::Integer),
        Just(Format::Decimal1),
        Just(Format::Percent2),
        Just(Format::Progress),
        (0..=5u8).prop_map(Format::RecordedPercent),
        Just(Format::Share),
        Just(Format::WholePercent),
        Just(Format::Amount),
        Just(Format::Width),
        Just(Format::ClockSeconds),
        any_number_format().prop_map(Format::Number),
    ]
}

fn any_reason() -> impl Strategy<Value = Reason> {
    "[ -~]{0,12}[!-~][ -~]{0,12}".prop_map(|text| reason(&text))
}

fn any_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        any_fixed().prop_map(Value::known),
        (any_fixed(), any_reason(), any::<bool>()).prop_map(|(value, reason, at_least)| {
            Value::partial(
                value,
                reason,
                if at_least {
                    Bound::AtLeast
                } else {
                    Bound::Partial
                },
            )
        }),
        any_reason().prop_map(Value::NotRecorded),
        any_reason().prop_map(Value::NotApplicable),
        any_reason().prop_map(Value::Pending),
    ]
}

fn parse_exact(text: &str, format: &Format) -> Fixed {
    let mut body = text.to_owned();
    if *format == Format::ClockSeconds {
        return parse_clock(text);
    }
    if let Format::Number(NumberFormat {
        unit: Some(unit), ..
    }) = format
    {
        body = body.strip_suffix(&format!(" {unit}")).unwrap().to_owned();
    }
    let percent = body.ends_with('%');
    let body = body
        .trim_end_matches('%')
        .replace(',', "")
        .replace(MINUS, "-")
        .replace('+', "");
    let value = Fixed::parse(&body).unwrap();
    let hundredths = matches!(format, Format::Share)
        || matches!(
            format,
            Format::Number(NumberFormat {
                percent: Percent::Fraction,
                ..
            })
        );
    if hundredths && percent {
        raw(value.units(), value.scale() + 2)
    } else {
        value
    }
}

fn parse_clock(text: &str) -> Fixed {
    let negative = text.starts_with(MINUS);
    let mut parts = text.trim_start_matches(MINUS).split(':');
    let mut whole = |by: i128| {
        let n: i128 = parts.next().unwrap().parse().unwrap();
        Fixed::integer(if negative { -(n * by) } else { n * by })
    };
    let (hours, minutes) = (whole(3600), whole(60));
    let seconds = Fixed::parse(&format!("{}{}", if negative { "-" } else { "" }, parts.next().unwrap())).unwrap();
    assert!(parts.next().is_none());
    hours.checked_add(minutes).unwrap().checked_add(seconds).unwrap()
}

fn round_trips(format: &Format, value: Fixed) -> bool {
    match format {
        Format::Share => !value.is_negative() && value <= Fixed::integer(1),
        Format::Number(NumberFormat {
            percent: Percent::Fraction,
            ..
        }) => value.units().checked_mul(100).is_some(),
        _ => true,
    }
}

fn compact_magnitude(text: &str, unit: &str) -> (bool, Fixed) {
    let body = text.strip_suffix(unit).unwrap_or(text);
    let negative = body.starts_with(MINUS);
    let body = body.trim_start_matches([MINUS, '+']).replace(',', "");
    let (body, exp) = match body.chars().last() {
        Some('K') => (&body[..body.len() - 1], 3),
        Some('M') => (&body[..body.len() - 1], 6),
        Some('B') => (&body[..body.len() - 1], 9),
        Some('T') => (&body[..body.len() - 1], 12),
        _ => (body.as_str(), 0),
    };
    let magnitude = if body.starts_with('<') {
        Fixed::ZERO
    } else {
        let digits = Fixed::parse(body).unwrap();
        raw(digits.units() * 10_i128.pow(exp), digits.scale())
    };
    (
        negative,
        if negative {
            magnitude.checked_neg().unwrap()
        } else {
            magnitude
        },
    )
}

proptest! {
    #[test]
    fn formatting_never_panics(value in any_value(), format in any_format(), compact in any::<bool>()) {
        let options = FormatOptions { figure: Some("Fuel"), compact };
        let _ = format_value(&value, &format, &options);
        let _ = format_value(&value, &format, &FormatOptions::default());
    }

    #[test]
    fn exact_text_round_trips_to_the_same_value(value in any_fixed(), format in any_format()) {
        prop_assume!(round_trips(&format, value));
        let exact = format_exact(value, &format).unwrap();
        prop_assert_eq!(parse_exact(&exact, &format), value, "{} in {:?}", exact, format);
        let shown = format_value(&Value::known(value), &format, &FormatOptions::default()).unwrap();
        prop_assert_eq!(parse_exact(&shown.spoken, &format), value, "{} spoken in {:?}", shown.spoken, format);
        for text in [&shown.drawn, &shown.unabbreviated] {
            if let Some((whole, rest)) = text.split_once('.') {
                let fraction: String = rest.chars().take_while(char::is_ascii_digit).collect();
                prop_assert!(!whole.contains(','), "large amount with decimals: {} in {:?}", text, format);
                prop_assert!((1..=2).contains(&fraction.len()) && !fraction.ends_with('0'), "extra digits: {} in {:?}", text, format);
            }
        }
    }

    #[test]
    fn compact_text_is_monotone_in_the_value(a in modest_fixed(), b in modest_fixed(), format in prop_oneof![
        Just(Format::Integer),
        Just(Format::Decimal1),
        Just(Format::Width),
        Just(Format::Amount),
        (0_u8..=4, any::<bool>()).prop_map(|(decimals, signed)| {
            let number = NumberFormat::new(decimals).unit("t");
            Format::Number(if signed { number.signed() } else { number })
        }),
    ]) {
        let (low, high) = if a <= b { (a, b) } else { (b, a) };
        let unit = if matches!(format, Format::Number(_)) { " t" } else { "" };
        let low_text = format_compact(low, &format).unwrap().text;
        let high_text = format_compact(high, &format).unwrap().text;
        let (_, low_shown) = compact_magnitude(&low_text, unit);
        let (_, high_shown) = compact_magnitude(&high_text, unit);
        prop_assert!(low_shown <= high_shown, "{} ({}) then {} ({})", low_text, low, high_text, high);
    }

    #[test]
    fn a_missing_state_never_draws_digits(reason in any_reason(), format in any_format(), figure in "[A-Za-z ]{0,12}", which in 0_u8..3) {
        let value = match which {
            0 => Value::NotRecorded(reason),
            1 => Value::NotApplicable(reason),
            _ => Value::Pending(reason),
        };
        let options = FormatOptions { figure: Some(&figure), compact: false };
        let shown = format_value(&value, &format, &options).unwrap();
        prop_assert!(shown.look.is_missing());
        prop_assert!(!shown.drawn.chars().any(|c| c.is_ascii_digit()), "{}", shown.drawn);
        prop_assert!(!shown.drawn.is_empty());
    }
}

#[test]
fn a_dash_and_a_plain_partial_report_their_reason_once_per_data_to_the_entered_recording() {
    let recording = std::sync::Arc::new(unheld::Unheld::default());
    let gone = Value::NotRecorded(reason("spy table absent"));
    let some = Value::partial(Fixed::integer(137), reason("some hours were not read"), Bound::AtLeast);
    let options = FormatOptions { figure: Some("Casualties"), compact: false };
    format_value(&gone, &Format::Integer, &options).unwrap();
    assert!(recording.is_empty(), "nothing is reported while no recording is entered");
    {
        let _entered = recording.enter();
        let _within = crate::missing::within("Naval losses");
        for _ in 0..3 {
            let dash = format_value(&gone, &Format::Integer, &options).unwrap();
            assert_eq!(dash.drawn, crate::missing::DASH);
            let plain = format_value(&some, &Format::Integer, &options).unwrap();
            assert_eq!((plain.look, plain.drawn.as_str()), (Look::Figure, "137"));
        }
        format_text(&TextValue::NotRecorded(reason("spy table absent")), &FormatOptions::default());
        format_value(&Value::NotApplicable(reason("no navy")), &Format::Integer, &options).unwrap();
    }
    let mut met: Vec<(String, Vec<String>)> = recording.groups().into_iter().map(|g| (g.reason, g.data.into_iter().map(|(data, _)| data).collect())).collect();
    met.sort();
    let both = || vec!["Casualties".to_owned(), "Naval losses".to_owned()];
    assert_eq!(met, vec![("some hours were not read".to_owned(), both()), ("spy table absent".to_owned(), both())]);
    assert_eq!(recording.len(), 2);
}

#[test]
fn a_date_figure_prints_an_hour_as_the_app_draws_dates_and_every_older_format_keeps_its_byte() {
    use crate::model::Codec;
    let hour = 45_000;
    let day = crate::date::format_day(hour);
    assert_eq!(shown(Fixed::integer(i128::from(hour)), &Format::Date), day, "an hour is drawn as a day");
    let read = state(&Value::known(Fixed::integer(i128::from(hour))), &Format::Date);
    assert_eq!((read.drawn.as_str(), read.exact.as_str(), read.spoken.as_str()), (day.as_str(), day.as_str(), day.as_str()), "and said and given exactly as the same day");
    let compact = format_value(&Value::known(Fixed::integer(i128::from(hour))), &Format::Date, &FormatOptions { compact: true, ..FormatOptions::default() }).unwrap();
    assert_eq!(compact.drawn, day, "a date is never shortened to a count");
    assert_eq!(state(&Value::NotRecorded(reason("never read")), &Format::Date).drawn, "\u{2014}", "an hour not recorded is a dash");
    let late = state(&Value::partial(Fixed::integer(i128::from(hour)), reason("read late"), Bound::Partial), &Format::Date);
    assert_eq!((late.drawn.as_str(), late.reason.as_ref().map(Reason::as_str)), (day.as_str(), Some("read late")));
    assert_eq!(format_shown(Fixed::integer(i128::from(i64::MAX)), &Format::Date), Err(FormatError::Overflow), "an hour past the calendar is refused, never wrapped");
    assert_eq!(widest_sample(&Format::Date), crate::date::WIDEST_DAY);

    let older = [
        Format::Integer,
        Format::Decimal1,
        Format::Percent2,
        Format::Progress,
        Format::RecordedPercent(DEFAULT_PERCENT_DECIMALS),
        Format::Share,
        Format::WholePercent,
        Format::Amount,
        Format::Width,
        Format::ClockSeconds,
    ];
    for (tag, format) in older.iter().enumerate() {
        assert_eq!(format.to_bytes(), [u8::try_from(tag).unwrap()], "{format:?} keeps its byte");
    }
    assert_eq!(Format::Number(number(2)).to_bytes(), [10, 2, 0, 0, 0, 0], "a number keeps its tag and its fields");
    assert_eq!(Format::Date.to_bytes(), [11], "the date is coded after the number, so no other format moves");
    assert_eq!(Format::RecordedPercent(0).to_bytes(), [12, 0], "a recorded percent at other decimals is coded after the date, so a stored one-decimal percent keeps its byte");
    for format in older.into_iter().chain([Format::Number(number(3).signed().unit("days")), Format::Date, Format::RecordedPercent(0), Format::RecordedPercent(2)]) {
        assert_eq!(Format::from_bytes(&format.to_bytes()), Ok(format.clone()), "{format:?} round-trips");
    }
}

#[test]
fn a_set_of_figures_shown_together_shares_one_precision_and_one_compaction() {
    let print = |values: &[f64], format: &Format, compact: bool| -> Vec<String> {
        let values: Vec<Fixed> = values.iter().map(|x| f(*x)).collect();
        let shared = shared_form(format, compact);
        values.iter().map(|v| format_shared(*v, format, &shared).unwrap()).collect()
    };
    assert_eq!(print(&[24_659.6, 16_984.14, 8_000.0, 0.0], &Format::Amount, false), ["24,659", "16,984", "8,000", "0"], "large amounts stay whole and an exact zero stays 0");
    assert_eq!(print(&[24_659.0, 8_000.0], &Format::Amount, false), ["24,659", "8,000"], "no row needs a decimal, so none shows one");
    assert_eq!(print(&[60.37, 43.0], &Format::RecordedPercent(1), false), ["60.3%", "43%"], "a recorded percentage keeps its game precision for every row");
    assert_eq!(print(&[1_037_319.0, 842_674.0, 17_900.0, 8_000.0, 12.0], &Format::Integer, true), ["1.03M", "842K", "17.9K", "8K", "12"], "a compacted set gives every figure from a thousand up up to three significant digits, and leaves smaller ones whole");
    assert_eq!(print(&[13_023.75, 16_250.0], &Format::Amount, true), ["13K", "16.2K"], "no compact figure inherits another row's trailing zeros");
    assert_eq!(print(&[1_000.0, 2_000.0], &Format::Integer, true), ["1K", "2K"], "round figures need no decimals, so none is padded");
    assert_eq!(print(&[850.0, 12.5], &Format::Amount, true), ["850", "12.5"], "nothing reaches a thousand, so nothing is compacted");
    assert_eq!(print(&[1_500.0, -2_250.0], &Format::Number(number(0).signed()), true), ["+1.5K", "\u{2212}2.25K"], "signs survive a shared compaction");
    assert_eq!(print(&[0.5, 0.25], &Format::Percent2, false), ["0.5%", "0.25%"], "the fixed percentage drops trailing zeros");
    let shared = shared_form(&Format::Amount, false);
    assert_eq!(format_exact(f(1_234.5), &Format::Amount).unwrap(), "1,234.5", "the exact figure is untouched by the shared form");
    assert_eq!(format_shared(f(1_234.5), &Format::Amount, &shared).unwrap(), "1,234");
}

#[test]
fn a_set_shown_together_is_whole_while_it_fits_else_each_figure_takes_its_own_suffix_with_shared_decimals() {
    let print = |values: &[f64], format: &Format, form: usize| -> Vec<String> {
        let values: Vec<Fixed> = values.iter().map(|x| f(*x)).collect();
        let forms = set_forms(&values, format);
        values.iter().map(|v| format_shared(*v, format, &forms[form]).unwrap()).collect()
    };
    let compact = |values: &[f64], format: &Format| -> Vec<String> {
        let fixed: Vec<Fixed> = values.iter().map(|x| f(*x)).collect();
        let forms = set_forms(&fixed, format);
        let first = forms.iter().position(Shared::compacted).expect("a compact form for figures from a thousand");
        print(values, format, first)
    };
    assert_eq!(print(&[3_700.0, 3_520.0], &Format::Integer, 0), ["3,700", "3,520"], "the first form is every figure in full");
    assert_eq!(print(&[629.1, 415.0, 0.0], &Format::Number(number(1)), 0), ["629.1", "415.0", "0.0"], "every figure, a whole one and zero too, takes the set's decimal");
    assert_eq!(print(&[0.4, 0.21, 12.0], &Format::Amount, 0), ["0.40", "0.21", "12.00"], "every figure in a set shows as many decimals as the set needs");
    assert_eq!(print(&[0.4, 0.21], &Format::Amount, 1), ["0.4", "0.2"], "a narrower form drops a decimal from every figure at once");
    assert_eq!(print(&[1_234.5, 12.3, -5.0], &Format::Decimal1, 0), ["1,234.5", "12.3", "\u{2212}5.0"], "a figure from a thousand takes the set's decimal too, so a column reads at one precision");
    assert_eq!(print(&[1_234.5, 12.3, -5.0], &Format::Decimal1, 1), ["1,234", "12", "\u{2212}5"], "and a narrower form drops it from every figure at once");
    assert_eq!(print(&[12.31, 0.84, 0.02, 0.0], &Format::Amount, 0), ["12.31", "0.84", "0.02", "0.00"], "zero reads at the set's precision among decimals");
    assert_eq!(print(&[12.0, 415.0], &Format::Amount, 0), ["12", "415"], "a set that needs no decimal shows none");
    assert_eq!(print(&[60.37, 43.0], &Format::RecordedPercent(1), 0), ["60.3%", "43.0%"], "a percentage column reads at one precision");
    assert_eq!(set_forms(&[f(64.32), f(61.5)], &Format::RecordedPercent(2)).len(), 1, "a percentage keeps the game's precision at every width, so no narrower form drops it (64.32% read 64% on a card)");
    assert_eq!(compact(&[3_700.0, 3_520.0], &Format::Integer), ["3.70K", "3.52K"], "compact figures share their decimals, trailing zeros kept");
    assert_eq!(compact(&[13_400.0, 181.0, 9_700.0], &Format::Integer), ["13.4K", "181", "9.7K"], "a figure under a thousand stays whole, and the compacted ones share as many decimals as one needs");
    assert_eq!(compact(&[1_963.0, 840.0], &Format::Integer), ["1.96K", "840"], "never 0.84K");
    assert_eq!(compact(&[3_830_000.0, 506_000.0], &Format::Integer), ["3.8M", "506.0K"], "each figure takes its own suffix, and the set one count of decimals");
    assert_eq!(compact(&[297_400.0, 17_300.0], &Format::Integer), ["297.4K", "17.3K"], "never 297K beside 17.3K");
    assert_eq!(compact(&[1_040_000.0, 916_000.0], &Format::Integer), ["1M", "916K"], "never 1.04M beside 916K");
    assert_eq!(compact(&[5_000.0, 2_000.0, 1_940.0, 372.0, 58.0, 3.0], &Format::Integer), ["5.00K", "2.00K", "1.94K", "372", "58", "3"], "no small figure is lost to <0.01M");
    assert_eq!(compact(&[54_887.0, 4_870.0], &Format::Integer), ["54.88K", "4.87K"], "never 54,887 beside 4.87K");
    assert_eq!(compact(&[1_000.0, 1_000.0, 2_500.0], &Format::Integer), ["1.0K", "1.0K", "2.5K"], "a compact set shows only the decimals some figure needs");
    assert_eq!(compact(&[1_000.0, 3_000.0], &Format::Integer), ["1K", "3K"], "and none when every figure is round");
    assert_eq!(compact(&[15_681.0, 11_677.0, 4_295.0, 840.0], &Format::Integer), ["15.68K", "11.67K", "4.29K", "840"], "each figure is cut toward zero from its own value at the set's decimals, never padded from a shorter form (15.60K)");
    assert_eq!(compact(&[1_500.0, -2_250.0, 0.0], &Format::Number(number(0).signed())), ["+1.50K", "\u{2212}2.25K", "0"], "signs survive and a zero stays 0");
    let fixed: Vec<Fixed> = [13_400.0, 181.0].iter().map(|x| f(*x)).collect();
    let forms = set_forms(&fixed, &Format::Integer);
    let fewer: Vec<String> = fixed.iter().map(|v| format_shared(*v, &Format::Integer, forms.last().unwrap()).unwrap()).collect();
    assert_eq!(fewer, ["13K", "181"], "a narrower form drops a decimal from every compacted figure at once and never touches a figure under a thousand");
    let mixed: Vec<Fixed> = [297_400.0, 17_300.0].iter().map(|x| f(*x)).collect();
    let forms = set_forms(&mixed, &Format::Integer);
    assert_eq!(mixed.iter().map(|v| format_shared(*v, &Format::Integer, forms.last().unwrap()).unwrap()).collect::<Vec<_>>(), ["297K", "17K"], "across suffixes too");
    let wide: Vec<Fixed> = [194_632.0, 2_733.0, 762.0].iter().map(|x| f(*x)).collect();
    let forms = set_forms(&wide, &Format::Integer);
    let first = forms.iter().find(|form| form.compacted()).unwrap();
    assert_eq!(wide.iter().map(|v| format_shared(*v, &Format::Integer, first).unwrap()).collect::<Vec<_>>(), ["194.6K", "2.7K", "762"], "the largest figure of a suffix keeps at most four significant digits, so the short form is shorter");
    assert!(set_forms(&[f(12.0), f(850.0)], &Format::Integer).iter().all(|form| !form.compacted()), "nothing reaches a thousand, so nothing is compacted");
}
