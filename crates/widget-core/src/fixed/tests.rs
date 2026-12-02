use proptest::prelude::*;

use super::*;

#[test]
fn decimals_are_held_exactly_and_compared_by_value() {
    assert_eq!(Fixed::new(1500, 3).unwrap(), Fixed::new(15, 1).unwrap());
    assert_eq!(Fixed::new(1500, 3).unwrap().scale(), 1);
    assert_eq!(
        Fixed::new(1, MAX_SCALE + 1),
        Err(NumberError::ScaleTooLarge)
    );
    assert_eq!(
        Fixed::from_f64(0.1 + 0.2).unwrap().to_string(),
        "0.30000000000000004"
    );
    assert_eq!(
        Fixed::from_f64(1e21).unwrap(),
        Fixed::integer(10_i128.pow(21))
    );
    assert_eq!(Fixed::from_f64(-0.0).unwrap(), Fixed::ZERO);
    assert_eq!(Fixed::from_f64(5e-324), Err(NumberError::TooPrecise));
    assert_eq!(Fixed::from_f64(f64::MAX), Err(NumberError::OutOfRange));
    assert_eq!(
        Fixed::parse("-12.340").unwrap(),
        Fixed::new(-1234, 2).unwrap()
    );
    for bad in ["", "-", "1.", ".5", "1e5", "+1", "1,000"] {
        assert_eq!(Fixed::parse(bad), Err(NumberError::NotADecimal), "{bad}");
    }
    let order = [
        "-12.5", "-12.34", "-1", "-0.5", "0", "0.3", "1", "1.5", "12",
    ];
    for pair in order.windows(2) {
        assert!(
            Fixed::parse(pair[0]).unwrap() < Fixed::parse(pair[1]).unwrap(),
            "{pair:?}"
        );
    }
    assert_eq!(
        Fixed::from_ratio(327_680_000_000_327, 32_768)
            .unwrap()
            .to_string(),
        "10000000000.009979248046875"
    );
    assert_eq!(Fixed::from_ratio(1, 3), None);
    assert_eq!(Fixed::from_ratio(1, 0), None);
    assert_eq!(Fixed::from_ratio(3, 6), Some(Fixed::new(5, 1).unwrap()));
    assert_eq!(Fixed::from_ratio(0, 3), Some(Fixed::ZERO));
    assert_eq!(Fixed::from_ratio(-3, -6), Some(Fixed::new(5, 1).unwrap()));
    assert_eq!(Fixed::new(-15, 1).unwrap().trunc(), -1);
    assert_eq!(
        Fixed::new(25, 1)
            .unwrap()
            .checked_sub(Fixed::integer(4))
            .unwrap(),
        Fixed::new(-15, 1).unwrap()
    );
    assert_eq!(
        Fixed::integer(i128::MAX).checked_add(Fixed::integer(1)),
        Err(Overflow)
    );
}

#[test]
fn ratios_reduce_and_compare_without_overflow() {
    assert_eq!(Ratio::new(2, -4).unwrap(), Ratio::new(-1, 2).unwrap());
    assert_eq!(Ratio::new(1, 0), None);
    let big = Ratio::new(i128::MAX, i128::MAX - 1).unwrap();
    let bigger = Ratio::new(i128::MAX - 1, i128::MAX - 2).unwrap();
    assert!(big < bigger);
    assert!(Ratio::new(-1, 3).unwrap() < Ratio::new(-1, 4).unwrap());
    assert_eq!(
        Ratio::of(Fixed::new(15, 1).unwrap(), Fixed::new(3, 0).unwrap()).unwrap(),
        Ratio::new(1, 2)
    );
    assert_eq!(Ratio::of(Fixed::integer(1), Fixed::ZERO), Ok(None));
}

#[test]
fn binary_and_decimal_scales_convert_every_i64_without_overflow() {
    let fuel = Scale::Binary(15);
    assert_eq!(fuel.decimals(), 15);
    assert_eq!(fuel.denominator(), Some(32_768));
    assert_eq!(Scale::Decimal(5).denominator(), Some(100_000));
    assert_eq!(Scale::Binary(MAX_SCALE + 1).fixed(1), Err(NumberError::ScaleTooLarge));
    for raw in [0, 1, -1, 16_384, 32_768, 302_231_455, 1_000_000 * 32_768 + 1, i64::MAX, i64::MIN, i64::MIN + 1] {
        assert_eq!(fuel.fixed(raw).unwrap(), Fixed::from_ratio(i128::from(raw), 32_768).unwrap(), "raw {raw}");
    }
    assert_eq!(fuel.fixed(1_000_000 * 32_768 + 1).unwrap().to_string(), "1000000.000030517578125");
}

proptest! {
    #[test]
    fn display_round_trips_and_order_matches_the_integers(a in any::<i64>(), b in any::<i64>(), scale in 0_u8..=MAX_SCALE) {
        let x = Fixed::new(i128::from(a), scale).unwrap();
        let y = Fixed::new(i128::from(b), scale).unwrap();
        prop_assert_eq!(Fixed::parse(&x.to_string()).unwrap(), x);
        prop_assert_eq!(x.cmp(&y), a.cmp(&b));
    }

    #[test]
    fn floats_convert_to_their_shortest_spelling(x in any::<f64>()) {
        if let Ok(fixed) = Fixed::from_f64(x) {
            prop_assert_eq!(fixed.to_f64(), x + 0.0);
        }
    }

    #[test]
    fn ratio_order_matches_cross_multiplication(a in -1000_i128..1000, b in 1_i128..1000, c in -1000_i128..1000, d in 1_i128..1000) {
        let x = Ratio::new(a, b).unwrap();
        let y = Ratio::new(c, d).unwrap();
        prop_assert_eq!(x.cmp(&y), (a * d).cmp(&(c * b)));
    }
}
