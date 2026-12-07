
pub const SCALE: i64 = 100_000;

pub fn fraction(numerator: i64, denominator: i64) -> Result<i64, &'static str> {
    if denominator == 0
        || (numerator as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc
    {
        return Ok(0xffff_ffff);
    }
    numerator
        .wrapping_mul(SCALE)
        .checked_div(denominator)
        .ok_or("native fixed5 fraction traps")
}

pub fn log(mut value: i64) -> Result<i64, &'static str> {
    if value <= 0 || value == SCALE {
        return Ok(0);
    }
    let mut exponent = 0_i32;
    while value.wrapping_abs() >= 200_000 {
        value = fraction(value, 271_828)?;
        exponent = exponent.wrapping_add(1);
    }
    let reduced = value.wrapping_sub(SCALE);
    let mut power = reduced;
    let mut sum = reduced;
    let mut divisor = 1_i32;
    loop {
        divisor = divisor.wrapping_add(1);
        power = power.wrapping_mul(reduced) / -SCALE;
        let term = fraction(power, i64::from(divisor) * SCALE)?;
        sum = sum.wrapping_add(term);
        if term == 0 {
            return Ok((i64::from(exponent) * SCALE).wrapping_add(sum));
        }
    }
}

pub fn exp(value: i64) -> Result<i64, &'static str> {
    let mut term = SCALE;
    let mut sum = SCALE;
    let mut divisor = 1_i32;
    loop {
        let factor = fraction(value, i64::from(divisor) * SCALE)?;
        divisor = divisor.wrapping_add(1);
        term = factor.wrapping_mul(term) / SCALE;
        sum = sum.wrapping_add(term);
        if term == 0 {
            return Ok(sum);
        }
    }
}

pub fn power(base: i64, exponent: i64) -> Result<i64, &'static str> {
    let negate = base < 0 && exponent & 1 != 0;
    let logarithm = log(if base < 0 { base.wrapping_neg() } else { base })?;
    let value = exp(logarithm.wrapping_mul(exponent) / SCALE)?;
    Ok(if negate { value.wrapping_neg() } else { value })
}

pub fn format_fixed5(value: i64, trim: bool, precision: u8) -> String {
    let mut text = String::new();
    let mut magnitude = value;
    if magnitude < 0 {
        text.push('-');
        magnitude = magnitude.wrapping_neg();
    }
    text.push_str(&((magnitude / 100_000) as i32).to_string());
    let remainder = magnitude % 100_000;
    if precision != 0 && (remainder != 0 || !trim) {
        let mut decimals = ((remainder as i32) + 100_000).to_string().into_bytes();
        decimals[0] = b'.';
        decimals.truncate(usize::from(precision) + 1);
        if trim && precision <= 5 {
            while decimals.len() > 1 && decimals.last() == Some(&b'0') {
                decimals.pop();
            }
            if decimals.len() == 1 {
                decimals.clear();
            }
        }
        text.push_str(&String::from_utf8(decimals).expect("ASCII digits"));
    }
    text
}

pub fn fixed5_to_string(value: i64, precision: i32) -> String {
    if precision < 0 {
        format_fixed5(value, true, 5)
    } else {
        format_fixed5(value, false, precision.min(5) as u8)
    }
}

pub fn fixed5_percent(value: i64, precision: i32, times_hundred: bool) -> String {
    let value = if times_hundred {
        value.wrapping_mul(100)
    } else {
        value
    };
    let mut text = fixed5_to_string(value, precision);
    text.push('%');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed5_text_truncates_or_trims_fractional_digits() {
        assert_eq!(fixed5_to_string(12_345, 2), "0.12");
        assert_eq!(fixed5_to_string(-12_345, 2), "-0.12");
        assert_eq!(fixed5_to_string(-1, 2), "-0.00");
        assert_eq!(fixed5_to_string(100_000, 2), "1.00");
        assert_eq!(fixed5_to_string(150_000, 0), "1");
        assert_eq!(fixed5_to_string(150_000, -1), "1.5");
        assert_eq!(fixed5_to_string(100_000, -1), "1");
        assert_eq!(fixed5_to_string(1_234_567, -1), "12.34567");
        assert_eq!(fixed5_to_string(150_000, 9), "1.50000");
        assert_eq!(fixed5_to_string(i64::MIN, -1), "-702313053.4192");
    }

    #[test]
    fn format_fixed5_modes_one_and_two() {
        assert_eq!(format_fixed5(150_000, false, 3), "1.500");
        assert_eq!(format_fixed5(150_000, true, 3), "1.5");
        assert_eq!(format_fixed5(100_000, true, 3), "1");
        assert_eq!(format_fixed5(100_000, false, 0), "1");
        assert_eq!(format_fixed5(150_000, true, 6), "1.50000");
    }

    #[test]
    fn percent_text_scales_before_formatting() {
        assert_eq!(fixed5_percent(0, 0, true), "0%");
        assert_eq!(fixed5_percent(75_000, 0, true), "75%");
        assert_eq!(fixed5_percent(12_345, 1, false), "0.1%");
        assert_eq!(fixed5_percent(-500, 0, true), "-0%");
    }

    #[test]
    fn native_exponential_can_converge_after_sixty_five_thousand_terms() {
        assert_eq!(super::exp(6_553_600_000), Ok(46_758_153_478_750_530));
    }
}
