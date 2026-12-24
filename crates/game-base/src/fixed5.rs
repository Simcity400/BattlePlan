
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

const EXPONENTIALS_FROM: i64 = 11;
const EXPONENTIALS: [i64; 44] = [
    2,
    5,
    12,
    34,
    91,
    248,
    674,
    1_832,
    4_979,
    13_534,
    36_788,
    100_000,
    271_828,
    738_906,
    2_008_554,
    5_459_815,
    14_841_316,
    40_342_879,
    109_663_316,
    298_095_799,
    810_308_393,
    2_202_646_579,
    5_987_414_172,
    16_275_479_142,
    44_241_339_219,
    120_260_428_418,
    326_944_668_009,
    888_611_052_051,
    2_415_495_275_360,
    6_565_996_913_740,
    17_848_230_096_300,
    48_516_519_541_100,
    131_881_573_448_000,
    358_491_284_613_000,
    974_480_344_625_000,
    2_648_912_212_980_000,
    7_200_489_933_740_000,
    19_572_960_942_880_000,
    53_204_824_060_180_000,
    144_625_706_429_150_000,
    393_133_429_714_400_000,
    1_068_647_458_152_450_000,
    2_904_884_966_524_740_000,
    7_896_296_018_268_070_000,
];

const fn scaled(value: i64, factor: i64) -> i64 {
    value.wrapping_mul(factor) / SCALE
}

fn log(value: i64) -> i64 {
    if value < 1 {
        return 0;
    }
    let mut reduced = if value < SCALE { SCALE * SCALE / value } else { value };
    let mut doublings = 0;
    for shift in [32, 16, 8, 4, 2, 1] {
        if reduced >= SCALE << shift {
            reduced >>= shift;
            doublings += shift * SCALE;
        }
    }
    for (root, part) in [(141_421, 50_000), (118_921, 25_000), (109_051, 12_500), (104_427, 6_250)] {
        if reduced >= root {
            reduced = reduced * SCALE / root;
            doublings += part;
        }
    }
    let excess = reduced - SCALE;
    let curve = scaled(scaled(excess, 33_333) - 50_000, scaled(excess, excess));
    let result = curve + excess + scaled(doublings, 69_315);
    if value < SCALE { -result } else { result }
}

fn exp(value: i64) -> i64 {
    let whole = value.div_euclid(SCALE) + EXPONENTIALS_FROM;
    if whole < 0 {
        return 0;
    }
    let Some(&power) = usize::try_from(whole).ok().and_then(|at| EXPONENTIALS.get(at)) else {
        return i64::MAX;
    };
    let mut rest = value.rem_euclid(SCALE);
    let mut product = SCALE;
    for (part, factor) in [(50_000, 164_872), (25_000, 128_403), (12_500, 113_315), (6_250, 106_449), (3_125, 103_174)] {
        if rest >= part {
            rest -= part;
            product = scaled(product, factor);
        }
    }
    let curve = scaled(scaled(rest, 16_666) + 50_000, scaled(rest, rest));
    let product = scaled(product, rest + SCALE + curve);
    i64::try_from(i128::from(product) * i128::from(power) / i128::from(SCALE)).unwrap_or(i64::MAX)
}

pub fn power(base: i64, exponent: i64) -> i64 {
    let value = exp(scaled(log(base.wrapping_abs()), exponent));
    if base < 0 && exponent & 1 != 0 { value.wrapping_neg() } else { value }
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
