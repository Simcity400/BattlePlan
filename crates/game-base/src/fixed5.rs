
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

pub fn square_root(mut input: i64) -> i64 {
    if input < 10_001 {
        return newton_root(input.wrapping_mul(100)).wrapping_mul(10_000) / 100_000;
    }
    let mut decades = 0;
    while input > 2_999_999_999 {
        input = input.wrapping_mul(1_000) / 100_000;
        decades += 1;
    }
    let mut root = newton_root(input);
    for _ in 0..decades {
        root = root.wrapping_mul(10);
    }
    root
}

fn newton_root(input: i64) -> i64 {
    if input < 2 {
        return 0;
    }
    let mut root = input.wrapping_mul(100_000) / 200_000;
    let tolerance = input.wrapping_mul(1_000) / 100_000;
    loop {
        let error = (root.wrapping_mul(root) / 100_000).wrapping_sub(input);
        let denominator = root.wrapping_mul(2);
        let step = if denominator == 0
            || (error as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc
        {
            0xffff_ffff
        } else {
            error.wrapping_mul(100_000) / denominator
        };
        root = root.wrapping_sub(step);
        if (-tolerance..=tolerance).contains(&error) || step == 0 {
            return root;
        }
    }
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
