use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

const DECADES_BELOW_ONE: u8 = 4;
const DECADES_ABOVE_ONE: u32 = 18;
const TEN: i128 = 10;

pub fn decade_ends<V>(values: &BTreeMap<Fixed, V>) -> Vec<Fixed> {
    let mut edges: Vec<Fixed> = (1..=DECADES_BELOW_ONE)
        .filter_map(|k| Fixed::new(1, k).ok())
        .chain((0..=DECADES_ABOVE_ONE).map(|k| Fixed::integer(TEN.pow(k))))
        .flat_map(|e| [e.checked_neg().ok(), Some(e)])
        .flatten()
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let (Some(&lowest), Some(&highest)) = (edges.first(), edges.last()) else { return Vec::new() };
    std::iter::once(values.range(..lowest))
        .chain(edges.windows(2).map(|w| values.range(w[0]..w[1])))
        .chain(std::iter::once(values.range(highest..)))
        .flat_map(|mut band| [band.next().map(|(x, _)| *x), band.next_back().map(|(x, _)| *x)])
        .flatten()
        .collect()
}

pub const MAX_SCALE: u8 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberError {
    ScaleTooLarge,
    NotFinite,
    OutOfRange,
    TooPrecise,
    NotADecimal,
}

impl fmt::Display for NumberError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ScaleTooLarge => "more decimal places than a recorded figure can carry",
            Self::NotFinite => "a figure must be finite",
            Self::OutOfRange => "the figure is too large to hold exactly",
            Self::TooPrecise => "the figure has more decimal places than can be held exactly",
            Self::NotADecimal => "the text is not a plain decimal number",
        })
    }
}

impl std::error::Error for NumberError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Overflow;

impl fmt::Display for Overflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the result is too large to compute exactly")
    }
}

impl std::error::Error for Overflow {}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fixed {
    units: [u8; 16],
    scale: u8,
}

impl fmt::Debug for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fixed").field("units", &self.units()).field("scale", &self.scale).finish()
    }
}

const POWERS: usize = MAX_SCALE as usize + 1;

const TENS: [i128; POWERS] = {
    let mut tens = [1_i128; POWERS];
    let mut at = 1;
    while at < POWERS {
        tens[at] = tens[at - 1] * TEN;
        at += 1;
    }
    tens
};

const TENS_F64: [f64; POWERS] = {
    let mut tens = [1.0; POWERS];
    let mut at = 1;
    while at < POWERS {
        tens[at] = TENS[at] as f64;
        at += 1;
    }
    tens
};

const fn pow10(exp: u8) -> i128 {
    TENS[exp as usize]
}

const fn pow5(exp: u8) -> i128 {
    let mut value = 1_i128;
    let mut at = 0;
    while at < exp {
        value *= 5;
        at += 1;
    }
    value
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scale {
    Decimal(u8),
    Binary(u8),
}

impl Default for Scale {
    fn default() -> Self {
        Self::ONE
    }
}

impl Scale {
    pub const ONE: Scale = Scale::Decimal(0);

    pub const fn decimal(decimals: u8) -> Scale {
        Scale::Decimal(decimals)
    }

    pub const fn binary(bits: u8) -> Scale {
        Scale::Binary(bits)
    }

    pub const fn decimals(self) -> u8 {
        match self {
            Scale::Decimal(d) | Scale::Binary(d) => d,
        }
    }

    pub const fn denominator(self) -> Option<i128> {
        match self {
            Scale::Decimal(d) if d <= MAX_SCALE => Some(pow10(d)),
            Scale::Binary(b) if b <= MAX_SCALE => Some(1_i128 << b),
            _ => None,
        }
    }

    pub fn fixed(self, raw: i64) -> Result<Fixed, NumberError> {
        match self {
            Scale::Decimal(d) => Fixed::from_i64(raw, d),
            Scale::Binary(b) => {
                if b > MAX_SCALE {
                    return Err(NumberError::ScaleTooLarge);
                }
                if raw == 0 {
                    return Ok(Fixed::ZERO);
                }
                let k = raw.trailing_zeros().min(u32::from(b));
                let shift = b - k as u8;
                let reduced = raw >> k;
                let units = i128::from(reduced).checked_mul(pow5(shift)).ok_or(NumberError::OutOfRange)?;
                Fixed::new(units, shift)
            }
        }
    }

    pub fn plotted(self, raw: i64) -> f32 {
        self.fixed(raw).map_or(f32::NAN, Fixed::plotted)
    }
}

impl Fixed {
    pub const ZERO: Fixed = Fixed { units: [0; 16], scale: 0 };

    #[inline]
    const fn pack(units: i128, scale: u8) -> Fixed {
        Fixed { units: units.to_le_bytes(), scale }
    }

    pub fn new(units: i128, scale: u8) -> Result<Fixed, NumberError> {
        if scale > MAX_SCALE {
            return Err(NumberError::ScaleTooLarge);
        }
        Ok(Self::normalised(units, scale))
    }

    pub fn integer(units: i128) -> Fixed {
        Self::pack(units, 0)
    }

    pub fn from_i64(units: i64, scale: u8) -> Result<Fixed, NumberError> {
        Self::new(i128::from(units), scale)
    }

    fn normalised(mut units: i128, mut scale: u8) -> Fixed {
        if units == 0 {
            return Fixed::ZERO;
        }
        while scale > 0 && units % 10 == 0 {
            units /= 10;
            scale -= 1;
        }
        Self::pack(units, scale)
    }

    pub fn from_f64(value: f64) -> Result<Fixed, NumberError> {
        if !value.is_finite() {
            return Err(NumberError::NotFinite);
        }
        if value == 0.0 {
            return Ok(Fixed::ZERO);
        }
        Self::parse(&value.to_string()).map_err(|error| match error {
            NumberError::ScaleTooLarge => NumberError::TooPrecise,
            other => other,
        })
    }

    pub fn from_ratio(numerator: i128, denominator: i128) -> Option<Fixed> {
        let reduced = Ratio::new(numerator, denominator)?;
        let (numerator, denominator) = (reduced.numerator(), reduced.denominator());
        let mut rest = denominator.unsigned_abs();
        let (mut twos, mut fives) = (0_u32, 0_u32);
        while rest % 2 == 0 {
            rest /= 2;
            twos += 1;
        }
        while rest % 5 == 0 {
            rest /= 5;
            fives += 1;
        }
        if rest != 1 {
            return None;
        }
        let scale = u8::try_from(twos.max(fives)).ok()?;
        if scale > MAX_SCALE {
            return None;
        }
        let lift = pow10(scale).checked_div(denominator)?;
        let units = numerator.checked_mul(lift)?;
        Some(Self::normalised(units, scale))
    }

    pub fn parse(text: &str) -> Result<Fixed, NumberError> {
        let (negative, body) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
        if whole.is_empty()
            || !whole.bytes().all(|b| b.is_ascii_digit())
            || !fraction.bytes().all(|b| b.is_ascii_digit())
            || (body.contains('.') && fraction.is_empty())
        {
            return Err(NumberError::NotADecimal);
        }
        let fraction = fraction.trim_end_matches('0');
        let scale = u8::try_from(fraction.len()).map_err(|_| NumberError::ScaleTooLarge)?;
        if scale > MAX_SCALE {
            return Err(NumberError::ScaleTooLarge);
        }
        let mut units: i128 = 0;
        for byte in whole.bytes().chain(fraction.bytes()) {
            units = units
                .checked_mul(10)
                .and_then(|value| value.checked_add(i128::from(byte - b'0')))
                .ok_or(NumberError::OutOfRange)?;
        }
        Ok(Self::normalised(
            if negative { -units } else { units },
            scale,
        ))
    }

    #[inline]
    pub fn units(self) -> i128 {
        i128::from_le_bytes(self.units)
    }

    pub fn scale(self) -> u8 {
        self.scale
    }

    pub fn is_zero(self) -> bool {
        self.units == [0; 16]
    }

    pub fn is_negative(self) -> bool {
        self.units() < 0
    }

    pub fn signum(self) -> i8 {
        self.units().signum() as i8
    }

    pub fn trunc(self) -> i128 {
        if self.scale == 0 { self.units() } else { self.units() / pow10(self.scale) }
    }

    pub fn abs(self) -> Result<Fixed, Overflow> {
        Ok(Self::pack(self.units().checked_abs().ok_or(Overflow)?, self.scale))
    }

    pub fn to_f64(self) -> f64 {
        self.to_string().parse().unwrap_or(f64::NAN)
    }

    pub fn approx_f64(self) -> f64 {
        let units = self.units();
        i64::try_from(units).map_or(units as f64, |units| units as f64) / TENS_F64[usize::from(self.scale)]
    }

    pub fn plotted(self) -> f32 {
        self.approx_f64() as f32
    }

    fn aligned(self, other: Fixed) -> Result<(i128, i128, u8), Overflow> {
        let scale = self.scale.max(other.scale);
        let lift = |value: Fixed| {
            value
                .units()
                .checked_mul(pow10(scale - value.scale))
                .ok_or(Overflow)
        };
        Ok((lift(self)?, lift(other)?, scale))
    }

    pub fn checked_add(self, other: Fixed) -> Result<Fixed, Overflow> {
        let (a, b, scale) = self.aligned(other)?;
        Ok(Self::normalised(a.checked_add(b).ok_or(Overflow)?, scale))
    }

    pub fn checked_sub(self, other: Fixed) -> Result<Fixed, Overflow> {
        let (a, b, scale) = self.aligned(other)?;
        Ok(Self::normalised(a.checked_sub(b).ok_or(Overflow)?, scale))
    }

    pub fn checked_neg(self) -> Result<Fixed, Overflow> {
        Ok(Self::pack(self.units().checked_neg().ok_or(Overflow)?, self.scale))
    }

    fn split(self) -> (i128, i128) {
        let unit = pow10(self.scale);
        let units = self.units();
        let fraction = (units % unit) * pow10(MAX_SCALE - self.scale);
        (units / unit, fraction)
    }
}

impl Ord for Fixed {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.scale == other.scale { self.units().cmp(&other.units()) } else { self.split().cmp(&other.split()) }
    }
}

impl PartialOrd for Fixed {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.units().unsigned_abs().to_string();
        let scale = usize::from(self.scale);
        if self.units() < 0 {
            f.write_str("-")?;
        }
        if scale == 0 {
            return f.write_str(&digits);
        }
        let padded = format!("{digits:0>width$}", width = scale + 1);
        let (whole, fraction) = padded.split_at(padded.len() - scale);
        write!(f, "{whole}.{fraction}")
    }
}

impl From<i64> for Fixed {
    fn from(value: i64) -> Self {
        Fixed::integer(i128::from(value))
    }
}

impl From<i32> for Fixed {
    fn from(value: i32) -> Self {
        Fixed::integer(i128::from(value))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ratio {
    numerator: i128,
    denominator: i128,
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn wide_mul(a: u128, b: u128) -> (u128, u128) {
    let mask = u128::from(u64::MAX);
    let (a_hi, a_lo) = (a >> 64, a & mask);
    let (b_hi, b_lo) = (b >> 64, b & mask);
    let low = a_lo * b_lo;
    let cross_a = a_hi * b_lo;
    let cross_b = a_lo * b_hi;
    let high = a_hi * b_hi;
    let middle = (low >> 64) + (cross_a & mask) + (cross_b & mask);
    let lo = (low & mask) | (middle << 64);
    let hi = high + (cross_a >> 64) + (cross_b >> 64) + (middle >> 64);
    (hi, lo)
}

impl Ratio {
    pub const ZERO: Ratio = Ratio {
        numerator: 0,
        denominator: 1,
    };

    pub fn new(numerator: i128, denominator: i128) -> Option<Ratio> {
        if denominator == 0 {
            return None;
        }
        let common = gcd(numerator.unsigned_abs(), denominator.unsigned_abs());
        let common = i128::try_from(common).ok()?;
        let (mut numerator, mut denominator) = (numerator / common, denominator / common);
        if denominator < 0 {
            numerator = numerator.checked_neg()?;
            denominator = denominator.checked_neg()?;
        }
        Some(Ratio {
            numerator,
            denominator,
        })
    }

    pub fn of(part: Fixed, whole: Fixed) -> Result<Option<Ratio>, Overflow> {
        if whole.is_zero() {
            return Ok(None);
        }
        let (numerator, denominator) = if part.scale >= whole.scale {
            let lift = pow10(part.scale - whole.scale);
            (part.units(), whole.units().checked_mul(lift).ok_or(Overflow)?)
        } else {
            let lift = pow10(whole.scale - part.scale);
            (part.units().checked_mul(lift).ok_or(Overflow)?, whole.units())
        };
        Ratio::new(numerator, denominator).map(Some).ok_or(Overflow)
    }

    pub fn numerator(self) -> i128 {
        self.numerator
    }

    pub fn denominator(self) -> i128 {
        self.denominator
    }

    pub fn is_zero(self) -> bool {
        self.numerator == 0
    }

    pub fn to_f64(self) -> f64 {
        self.numerator as f64 / self.denominator as f64
    }
}

impl Ord for Ratio {
    fn cmp(&self, other: &Self) -> Ordering {
        let sign = |value: i128| value.signum();
        match sign(self.numerator).cmp(&sign(other.numerator)) {
            Ordering::Equal => {}
            unequal => return unequal,
        }
        let left = wide_mul(
            self.numerator.unsigned_abs(),
            other.denominator.unsigned_abs(),
        );
        let right = wide_mul(
            other.numerator.unsigned_abs(),
            self.denominator.unsigned_abs(),
        );
        let magnitude = left.cmp(&right);
        if self.numerator < 0 {
            magnitude.reverse()
        } else {
            magnitude
        }
    }
}

impl PartialOrd for Ratio {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
