use std::fmt;
use std::sync::Arc;

use crate::fixed::{Fixed, Ratio};
use crate::missing::{BUSY, DASH};
use crate::value::{Reason, TextValue, Value};

pub const NOT_APPLICABLE_LABEL: &str = "None";
pub const LOADING_LABEL: &str = "Loading…";
pub const PENDING_SPOKEN: &str = "Loading";
pub const NOT_APPLICABLE_SPOKEN: &str = NOT_APPLICABLE_LABEL;
pub const AT_LEAST: &str = "+";
pub const MINUS: char = '\u{2212}';
pub const DEFAULT_PERCENT_DECIMALS: u8 = 1;
pub const MAX_DISPLAY_DECIMALS: u8 = 2;
pub const PERCENT_SIGN: &str = "%";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormatError {
    ShareOutOfRange,
    NonPositiveDenominator,
    DenominatorTooLarge,
    Overflow,
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ShareOutOfRange => "a share must lie between zero and one",
            Self::NonPositiveDenominator => "a ratio needs a positive denominator",
            Self::DenominatorTooLarge => "the denominator is too large to divide exactly",
            Self::Overflow => "the figure is too large to format exactly",
        })
    }
}

impl std::error::Error for FormatError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Percent {
    No,
    Fraction,
    Points,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NumberFormat {
    pub decimals: u8,
    pub fixed: bool,
    pub signed: bool,
    pub percent: Percent,
    pub unit: Option<Arc<str>>,
}

impl NumberFormat {
    pub fn new(decimals: u8) -> NumberFormat {
        NumberFormat {
            decimals,
            fixed: false,
            signed: false,
            percent: Percent::No,
            unit: None,
        }
    }

    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }

    pub fn signed(mut self) -> Self {
        self.signed = true;
        self
    }

    pub fn percent(mut self, percent: Percent) -> Self {
        self.percent = percent;
        self
    }

    pub fn unit(mut self, unit: impl Into<Arc<str>>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    fn suffix(&self) -> String {
        self.unit
            .as_deref()
            .map(|unit| format!(" {unit}"))
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Format {
    #[default]
    Integer,
    Decimal1,
    Percent2,
    Progress,
    RecordedPercent(u8),
    Share,
    WholePercent,
    Amount,
    Width,
    ClockSeconds,
    Date,
    Number(NumberFormat),
}

pub const PERCENT_POINTS: f64 = 100.0;
const RATIO_PADDED_BELOW: i128 = 1_000;

impl Format {
    pub fn full(&self) -> Option<Fixed> {
        match self {
            Format::Share => Some(Fixed::integer(1)),
            Format::Progress | Format::RecordedPercent(_) | Format::WholePercent | Format::Percent2 => Some(Fixed::integer(100)),
            Format::Number(n) if n.percent == Percent::Fraction => Some(Fixed::integer(1)),
            Format::Number(n) if n.percent == Percent::Points => Some(Fixed::integer(100)),
            _ => None,
        }
    }

    pub fn is_percent(&self) -> bool {
        match self {
            Format::Percent2 | Format::Progress | Format::RecordedPercent(_) | Format::Share | Format::WholePercent => true,
            Format::Number(number) => number.percent != Percent::No,
            Format::Integer | Format::Decimal1 | Format::Amount | Format::Width | Format::ClockSeconds | Format::Date => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FormatOptions<'a> {
    pub figure: Option<&'a str>,
    pub compact: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    Figure,
    Zero,
    NotRecorded,
    NotApplicable,
    Pending,
}

impl Look {
    pub fn is_missing(self) -> bool {
        matches!(self, Look::NotRecorded | Look::NotApplicable | Look::Pending)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    Digit(u8),
    Char(char),
}

impl Glyph {
    pub fn of(c: char) -> Glyph {
        match c.to_digit(10) {
            Some(digit) if c.is_ascii_digit() => Glyph::Digit(digit as u8),
            _ => Glyph::Char(c),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Formatted {
    pub look: Look,
    pub drawn: String,
    pub unabbreviated: String,
    pub exact: String,
    pub spoken: String,
    pub reason: Option<Reason>,
}

impl Formatted {
    pub fn glyphs(&self) -> impl Iterator<Item = Glyph> + '_ {
        self.drawn.chars().map(Glyph::of)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compact {
    pub text: String,
    pub exact: String,
    pub compacted: bool,
}

#[derive(Clone, Debug)]
struct Decimal {
    negative: bool,
    digits: String,
    scale: i32,
}

struct Cut {
    negative: bool,
    zero: bool,
    whole: String,
    fraction: String,
}

impl Decimal {
    fn of(value: Fixed) -> Decimal {
        Decimal {
            negative: value.is_negative(),
            digits: value.magnitude_digits(),
            scale: i32::from(value.scale()),
        }
    }

    fn shifted(mut self, by: i32) -> Decimal {
        if self.digits != "0" {
            self.scale -= by;
        }
        self
    }

    fn natural(&self) -> usize {
        self.scale.max(0) as usize
    }

    fn cut(&self, decimals: usize) -> Cut {
        let zero = self.digits == "0";
        let (whole, fraction) = if zero {
            ("0".to_owned(), String::new())
        } else if self.scale <= 0 {
            (
                format!(
                    "{}{}",
                    self.digits,
                    "0".repeat(self.scale.unsigned_abs() as usize)
                ),
                String::new(),
            )
        } else {
            let scale = self.scale as usize;
            let padded = format!("{:0>width$}", self.digits, width = scale + 1);
            let (whole, fraction) = padded.split_at(padded.len() - scale);
            (whole.to_owned(), fraction.to_owned())
        };
        let fraction = fraction.chars().take(decimals).collect();
        Cut {
            negative: self.negative,
            zero,
            whole,
            fraction,
        }
    }

    fn whole_digits(&self) -> usize {
        if self.digits == "0" { 0 } else { self.digits.len().saturating_add_signed(-(self.scale as isize)) }
    }

    fn display_decimals(&self, requested: u8) -> usize {
        if self.whole_digits() > 3 { 0 } else { usize::from(requested.min(MAX_DISPLAY_DECIMALS)) }
    }
}

fn group_digits(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn grouped(n: impl Into<u128>) -> String {
    group_digits(&n.into().to_string())
}

pub fn grouped_signed(n: impl Into<i128>) -> String {
    let n = n.into();
    let digits = grouped(n.unsigned_abs());
    if n < 0 { format!("{MINUS}{digits}") } else { digits }
}

fn figure_key(text: &str) -> Option<String> {
    let text = text.trim();
    let digits = text.strip_prefix(['+', '-', MINUS]).unwrap_or(text);
    let sign = &text[..text.len() - digits.len()];
    let number = digits.find(|c: char| !(c.is_ascii_digit() || c == ',' || c == '.')).map_or(digits, |end| &digits[..end]);
    let unit = &digits[number.len()..];
    if !number.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let plain: String = number.chars().filter(|c| *c != ',').collect();
    let plain = if plain.contains('.') { plain.trim_end_matches('0').trim_end_matches('.') } else { &plain };
    Some(format!("{sign}{plain}{unit}"))
}

pub fn same_figure(a: &str, b: &str) -> bool {
    a == b || figure_key(a).is_some_and(|key| Some(key) == figure_key(b))
}

pub const POINTS: &str = "pp";

pub fn format_points(value: Fixed, format: &Format) -> Result<String, FormatError> {
    let shown = format_shown(value, format)?;
    Ok(match shown.strip_suffix(PERCENT_SIGN) {
        Some(points) => format!("{points} {POINTS}"),
        None => shown,
    })
}

pub fn percent_text(number: impl fmt::Display) -> String {
    format!("{number}{PERCENT_SIGN}")
}

pub fn plural<'a, N: PartialEq + From<u8>>(n: N, one: &'a str, many: &'a str) -> &'a str {
    if n == N::from(1) { one } else { many }
}

pub fn counted<N: Copy + PartialEq + From<u8> + fmt::Display>(n: N, one: &str, many: &str) -> String {
    format!("{n} {}", plural(n, one, many))
}

fn smallest_step(decimals: usize) -> String {
    if decimals == 0 {
        "1".to_owned()
    } else {
        format!("0.{}1", "0".repeat(decimals - 1))
    }
}

struct Style<'a> {
    decimals: usize,
    signed: bool,
    percent: bool,
    suffix: &'a str,
}

fn render(cut: Cut, style: Style<'_>) -> String {
    let pct = if style.percent { PERCENT_SIGN } else { "" };
    let suffix = style.suffix;
    if cut.zero {
        return format!("0{pct}{suffix}");
    }
    let sign = if cut.negative {
        MINUS.to_string()
    } else if style.signed {
        "+".to_owned()
    } else {
        String::new()
    };
    if cut.whole == "0" && cut.fraction.bytes().all(|b| b == b'0') {
        return format!("{sign}<{}{pct}{suffix}", smallest_step(style.decimals));
    }
    let fraction = cut.fraction.trim_end_matches('0');
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{sign}{}{point}{fraction}{pct}{suffix}", group_digits(&cut.whole))
}

fn plain(decimal: &Decimal, requested: u8) -> String {
    let decimals = decimal.display_decimals(requested);
    render(
        decimal.cut(decimals),
        Style {
            decimals,
            signed: false,
            percent: false,
            suffix: "",
        },
    )
}

fn all_digits(decimal: &Decimal, signed: bool, percent: bool, suffix: &str) -> String {
    let decimals = decimal.natural();
    render(
        decimal.cut(decimals),
        Style {
            decimals,
            signed,
            percent,
            suffix,
        },
    )
}

fn rational_cut(numerator: i128, denominator: i128, decimals: usize) -> Result<Cut, FormatError> {
    if denominator <= 0 {
        return Err(FormatError::NonPositiveDenominator);
    }
    let denominator = denominator.unsigned_abs();
    if denominator > u128::MAX / 10 {
        return Err(FormatError::DenominatorTooLarge);
    }
    let magnitude = numerator.unsigned_abs();
    let mut rest = magnitude % denominator;
    let mut fraction = String::with_capacity(decimals);
    for _ in 0..decimals {
        rest *= 10;
        fraction.push(char::from(b'0' + (rest / denominator) as u8));
        rest %= denominator;
    }
    Ok(Cut {
        negative: numerator < 0,
        zero: numerator == 0,
        whole: (magnitude / denominator).to_string(),
        fraction,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RationalOptions<'a> {
    pub max_decimals: u8,
    pub signed: bool,
    pub percent: bool,
    pub unit: Option<&'a str>,
}

fn unit_suffix(unit: Option<&str>) -> String {
    unit.map(|unit| format!(" {unit}")).unwrap_or_default()
}

fn rational_decimals(numerator: i128, denominator: i128, requested: u8) -> u8 {
    if numerator.unsigned_abs() >= denominator.unsigned_abs().saturating_mul(1_000) {
        0
    } else {
        requested.min(MAX_DISPLAY_DECIMALS)
    }
}

pub fn format_rational(
    numerator: i128,
    denominator: i128,
    options: RationalOptions<'_>,
) -> Result<String, FormatError> {
    let decimals = usize::from(rational_decimals(numerator, denominator, options.max_decimals));
    let suffix = unit_suffix(options.unit);
    Ok(render(
        rational_cut(numerator, denominator, decimals)?,
        Style {
            decimals,
            signed: options.signed,
            percent: options.percent,
            suffix: &suffix,
        },
    ))
}

pub fn format_ratio_padded(numerator: i128, denominator: i128, decimals: u8) -> Result<String, FormatError> {
    let text = format_rational_nearest(numerator, denominator, RationalOptions { max_decimals: decimals, ..RationalOptions::default() })?;
    if text.starts_with('<') || numerator >= denominator.saturating_mul(RATIO_PADDED_BELOW) {
        return Ok(text);
    }
    Ok(padded(text, decimals))
}

fn fraction_digits(text: &str) -> usize {
    text.rsplit_once('.').map_or(0, |(_, fraction)| fraction.chars().take_while(char::is_ascii_digit).count())
}

fn padded(text: String, decimals: u8) -> String {
    let held = fraction_digits(&text);
    match usize::from(decimals).saturating_sub(held) {
        0 => text,
        more => format!("{text}{}{}", if held == 0 { "." } else { "" }, "0".repeat(more)),
    }
}

pub fn format_padded(value: Fixed, decimals: u8) -> Result<String, FormatError> {
    format_shown(value, &Format::Number(NumberFormat::new(decimals))).map(|text| padded(text, decimals))
}

pub fn shown_decimals(value: Fixed, format: &Format) -> Option<usize> {
    format_shown(value, format).ok().map(|text| fraction_digits(&text))
}

pub fn shared_decimals(value: Fixed, format: &Format, shared: &Shared) -> Option<usize> {
    format_shared(value, format, shared).ok().map(|text| fraction_digits(&text))
}

pub fn format_rational_nearest(numerator: i128, denominator: i128, options: RationalOptions<'_>) -> Result<String, FormatError> {
    if denominator <= 0 {
        return Err(FormatError::NonPositiveDenominator);
    }
    let decimals = rational_decimals(numerator, denominator, options.max_decimals);
    let step = 10_i128.pow(u32::from(decimals));
    let scaled = numerator.checked_mul(step).ok_or(FormatError::Overflow)?;
    let rounded = scaled.checked_abs().and_then(|magnitude| magnitude.checked_add(denominator / 2)).ok_or(FormatError::Overflow)? / denominator * scaled.signum();
    if rounded == 0 && numerator != 0 { format_rational(numerator, denominator, options) } else { format_rational(rounded, step, options) }
}

pub fn format_exact_rational(
    raw: i128,
    denominator: i128,
    signed: bool,
    percent: bool,
    unit: Option<&str>,
) -> Result<String, FormatError> {
    if denominator <= 0 {
        return Err(FormatError::NonPositiveDenominator);
    }
    let reduced = Ratio::new(raw, denominator).ok_or(FormatError::Overflow)?;
    let (raw, denominator) = (reduced.numerator(), reduced.denominator());
    let mut rest = denominator;
    let (mut twos, mut fives) = (0_u8, 0_u8);
    while rest % 2 == 0 {
        rest /= 2;
        twos += 1;
    }
    while rest % 5 == 0 {
        rest /= 5;
        fives += 1;
    }
    if rest != 1 {
        let sign = if raw < 0 {
            MINUS.to_string()
        } else if signed && raw > 0 {
            "+".to_owned()
        } else {
            String::new()
        };
        let pct = if percent { PERCENT_SIGN } else { "" };
        return Ok(format!(
            "{sign}{}/{denominator}{pct}{}",
            raw.unsigned_abs(),
            unit_suffix(unit)
        ));
    }
    let decimals = usize::from(twos.max(fives));
    Ok(render(
        rational_cut(raw, denominator, decimals)?,
        Style { decimals, signed, percent, suffix: &unit_suffix(unit) },
    ))
}

pub fn format_scaled_percent(raw: i128, scale: i128, signed: bool) -> Result<String, FormatError> {
    let options = RationalOptions { max_decimals: MAX_DISPLAY_DECIMALS, signed, percent: true, unit: None };
    format_rational(raw, scale, options)
}

pub fn format_share_ratio(numerator: i128, denominator: i128) -> Result<String, FormatError> {
    if denominator <= 0 {
        return Err(FormatError::NonPositiveDenominator);
    }
    if numerator < 0 || numerator > denominator {
        return Err(FormatError::ShareOutOfRange);
    }
    if numerator == 0 {
        return Ok(percent_text(0));
    }
    if numerator == denominator {
        return Ok(percent_text(100));
    }
    let hundred = numerator.checked_mul(100).ok_or(FormatError::Overflow)?;
    let doubled = hundred.checked_mul(2).and_then(|h| h.checked_add(denominator)).ok_or(FormatError::Overflow)?;
    let doubled_whole = denominator.checked_mul(2).ok_or(FormatError::Overflow)?;
    Ok(whole_share(hundred < denominator, doubled / doubled_whole))
}

pub fn prints_whole_share(numerator: i128, denominator: i128) -> bool {
    match (numerator.checked_mul(100), denominator.checked_mul(2)) {
        _ if numerator == 0 || numerator == denominator => true,
        (Some(hundred), Some(doubled_whole)) if denominator > 0 && hundred >= denominator => hundred.checked_mul(2).and_then(|h| h.checked_add(denominator)).is_some_and(|doubled| doubled / doubled_whole < 100),
        _ => false,
    }
}

pub fn whole_percents(fractions: &[f64]) -> Option<Vec<u32>> {
    let raw: Vec<f64> = fractions.iter().map(|f| f * 100.0).collect();
    if (raw.iter().sum::<f64>() - 100.0).abs() > 1e-6 {
        return None;
    }
    let mut said: Vec<u32> = raw.iter().map(|r| r.floor() as u32).collect();
    let mut by_remainder: Vec<usize> = (0..raw.len()).collect();
    by_remainder.sort_by(|&a, &b| (raw[b] - raw[b].floor()).total_cmp(&(raw[a] - raw[a].floor())).then(a.cmp(&b)));
    for &k in by_remainder.iter().take(100usize.saturating_sub(said.iter().sum::<u32>() as usize)) {
        said[k] += 1;
    }
    Some(said)
}

fn whole_share(below_one: bool, rounded: i128) -> String {
    match rounded {
        _ if below_one => format!("<{}", percent_text(1)),
        100.. => format!(">{}", percent_text(99)),
        n => percent_text(n),
    }
}

const COMPACT_TIERS: [(i32, usize, char); 4] =
    [(12, 13, 'T'), (9, 10, 'B'), (6, 7, 'M'), (3, 4, 'K')];

fn compact_of(decimal: &Decimal, signed: bool, unit: &str, significant_digits: usize) -> Option<String> {
    let digits = decimal.whole_digits();
    let (exp, _, letter) = COMPACT_TIERS
        .into_iter()
        .find(|(_, least, _)| digits >= *least)?;
    let in_tier = digits - exp as usize;
    let decimals = significant_digits.saturating_sub(in_tier);
    let suffix = format!("{letter}{unit}");
    Some(render(
        decimal.clone().shifted(-exp).cut(decimals),
        Style {
            decimals,
            signed,
            percent: false,
            suffix: &suffix,
        },
    ))
}

pub fn narrow_count(value: Fixed) -> Option<String> {
    compact_of(&Decimal::of(value), false, "", 2)
}

pub fn format_compact_rational(
    numerator: i128,
    denominator: i128,
    options: RationalOptions<'_>,
) -> Result<Compact, FormatError> {
    let shown = format_rational(
        numerator,
        denominator,
        RationalOptions {
            percent: false,
            ..options
        },
    )?;
    let exact = format_exact_rational(numerator, denominator, options.signed, false, options.unit)?;
    let whole = numerator.unsigned_abs() / denominator.unsigned_abs();
    let digits = whole.to_string().len();
    let Some((exp, _, letter)) = COMPACT_TIERS
        .into_iter()
        .find(|(_, least, _)| whole >= 1000 && digits >= *least)
    else {
        return Ok(Compact {
            text: shown,
            exact,
            compacted: false,
        });
    };
    let in_tier = digits - exp as usize;
    let decimals = match in_tier {
        3.. => 0,
        2 => 1,
        _ => 2,
    };
    let tier = 10_i128.pow(exp as u32);
    let scaled = denominator.checked_mul(tier).ok_or(FormatError::Overflow)?;
    let suffix = format!("{letter}{}", unit_suffix(options.unit));
    let text = render(
        rational_cut(numerator, scaled, decimals)?,
        Style {
            decimals,
            signed: options.signed,
            percent: false,
            suffix: &suffix,
        },
    );
    Ok(Compact {
        text,
        exact,
        compacted: true,
    })
}

fn clock(value: Fixed) -> String {
    hours_minutes_seconds(value.trunc().max(0).unsigned_abs())
}

fn hours_minutes_seconds(seconds: u128) -> String {
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        (seconds / 60) % 60,
        seconds % 60
    )
}

fn exact_clock(value: Fixed) -> String {
    let decimal = Decimal::of(value);
    let cut = decimal.cut(decimal.natural());
    let fraction = cut.fraction.trim_end_matches('0');
    let sign = if value.is_negative() { MINUS.to_string() } else { String::new() };
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{sign}{}{point}{fraction}", hours_minutes_seconds(value.trunc().unsigned_abs()))
}

pub fn format_share(share: Fixed) -> Result<String, FormatError> {
    let denominator = 10_i128.pow(u32::from(share.scale()));
    format_share_ratio(share.units(), denominator)
}

pub fn format_part_share(share: f64) -> String {
    let pct = share * 100.0;
    if pct.is_nan() || pct <= 0.0 {
        percent_text(0)
    } else if pct >= 99.995 {
        percent_text(100)
    } else {
        whole_share(pct < 1.0, pct.round() as i128)
    }
}

pub fn format_whole_percent(fraction: f64) -> String {
    percent_text(format_args!("{:.0}", (fraction * 100.0).clamp(0.0, 999.0)))
}

pub fn format_progress(fraction: Fixed) -> String {
    progress_points(&Decimal::of(fraction).shifted(2))
}

fn progress_points(points: &Decimal) -> String {
    if points.negative || points.digits == "0" {
        return percent_text(0);
    }
    percent_text(points.cut(0).whole)
}

pub fn format_recorded_percent(value: Fixed, decimals: u8, signed: bool) -> String {
    percent_cut(&Decimal::of(value), decimals, signed)
}

fn percent_cut(decimal: &Decimal, requested: u8, signed: bool) -> String {
    let decimals = decimal.display_decimals(requested);
    render(
        decimal.cut(decimals),
        Style {
            decimals,
            signed,
            percent: true,
            suffix: "",
        },
    )
}

pub fn format_shown(value: Fixed, format: &Format) -> Result<String, FormatError> {
    shown_to(value, format, MAX_DISPLAY_DECIMALS)
}

fn shown_to(value: Fixed, format: &Format, limit: u8) -> Result<String, FormatError> {
    let decimal = Decimal::of(value);
    Ok(match format {
        Format::Integer => plain(&decimal, 0),
        Format::Decimal1 | Format::Width => plain(&decimal, limit.min(1)),
        Format::Progress => progress_points(&decimal),
        Format::ClockSeconds => clock(value),
        Format::Date => day_of(value)?,
        Format::Share => format_share(value)?,
        Format::RecordedPercent(decimals) => percent_cut(&decimal, limit.min(*decimals), false),
        Format::Percent2 => percent_cut(&decimal, MAX_DISPLAY_DECIMALS, false),
        Format::WholePercent => {
            if value.is_negative() || value.is_zero() {
                percent_text(0)
            } else if value >= Fixed::integer(100) {
                percent_text(100)
            } else {
                percent_cut(&decimal, 0, false)
            }
        }
        Format::Amount => plain(&decimal, limit),
        Format::Number(number) => {
            let decimal = if number.percent == Percent::Fraction {
                decimal.shifted(2)
            } else {
                decimal
            };
            let decimals = decimal.display_decimals(limit.min(number.decimals));
            render(
                decimal.cut(decimals),
                Style {
                    decimals,
                    signed: number.signed,
                    percent: number.percent != Percent::No,
                    suffix: &number.suffix(),
                },
            )
        }
    })
}

fn day_of(hour: Fixed) -> Result<String, FormatError> {
    let hour = i32::try_from(hour.trunc()).map_err(|_| FormatError::Overflow)?;
    Ok(crate::date::format_day(hour))
}

pub fn format_exact(value: Fixed, format: &Format) -> Result<String, FormatError> {
    let decimal = Decimal::of(value);
    Ok(match format {
        Format::ClockSeconds => exact_clock(value),
        Format::Date => day_of(value)?,
        Format::Share => {
            if value.is_negative() || value > Fixed::integer(1) {
                return Err(FormatError::ShareOutOfRange);
            }
            all_digits(&decimal.shifted(2), false, true, "")
        }
        Format::Progress | Format::RecordedPercent(_) | Format::WholePercent | Format::Percent2 => {
            all_digits(&decimal, false, true, "")
        }
        Format::Amount | Format::Width | Format::Integer | Format::Decimal1 => {
            all_digits(&decimal, false, false, "")
        }
        Format::Number(number) => {
            let decimal = if number.percent == Percent::Fraction {
                decimal.shifted(2)
            } else {
                decimal
            };
            all_digits(
                &decimal,
                number.signed,
                number.percent != Percent::No,
                &number.suffix(),
            )
        }
    })
}

fn compact_text(value: Fixed, format: &Format) -> Option<String> {
    if value.trunc().unsigned_abs() < 1_000 {
        return None;
    }
    match format {
        Format::Integer | Format::Decimal1 | Format::Amount | Format::Width => compact_of(&Decimal::of(value), false, "", 3),
        Format::Number(number) if number.percent == Percent::No => compact_of(&Decimal::of(value), number.signed, &number.suffix(), 3),
        _ => None,
    }
}

pub fn format_compact(value: Fixed, format: &Format) -> Result<Compact, FormatError> {
    let exact = format_exact(value, format)?;
    Ok(match compact_text(value, format) {
        Some(text) => Compact { text, exact, compacted: true },
        None => Compact { text: format_shown(value, format)?, exact, compacted: false },
    })
}

pub fn shorter_forms(value: Fixed, format: &Format) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Format::Number(number) = format
        && number.percent == Percent::No
    {
        let decimal = Decimal::of(value);
        let suffix = number.suffix();
        for decimals in (0..decimal.display_decimals(number.decimals)).rev() {
            candidates.push(render(decimal.cut(decimals), Style { decimals, signed: number.signed, percent: false, suffix: &suffix }));
        }
    }
    if let Some(text) = compact_text(value, format) {
        candidates.push(text);
    }
    let mut longest = format_shown(value, format).map_or(usize::MAX, |shown| shown.chars().count());
    candidates
        .into_iter()
        .filter(|form| {
            let length = form.chars().count();
            let shorter = length < longest;
            if shorter {
                longest = length;
            }
            shorter
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shared {
    decimals: Option<u8>,
    compact: bool,
    suffixed: Option<u8>,
    padded: bool,
}

impl Shared {
    pub fn compacted(&self) -> bool {
        self.compact
    }

    pub fn fewer(&self) -> Option<Shared> {
        match self.suffixed {
            Some(decimals) => Some(Shared { suffixed: Some(decimals.checked_sub(1)?), ..*self }),
            None => Some(Shared { decimals: Some(self.decimals?.checked_sub(1)?), ..*self }),
        }
    }
}

const SET_SIGNIFICANT: usize = 3;
const MOST_SIGNIFICANT: usize = 4;

pub fn set_forms(values: &[Fixed], format: &Format) -> Vec<Shared> {
    let declared = shared_form(format, false);
    let most = declared.decimals.map(|limit| values.iter().map(|v| decimal_of(*v, format).cut(usize::from(limit)).fraction.trim_end_matches('0').len()).max().unwrap_or(0));
    let first = Shared { decimals: most.map(|n| u8::try_from(n).unwrap_or(MAX_DISPLAY_DECIMALS)).or(declared.decimals), padded: most.is_some(), ..declared };
    let percent = matches!(format, Format::RecordedPercent(_) | Format::Percent2) || matches!(format, Format::Number(number) if number.percent != Percent::No);
    let full = std::iter::successors(Some(first), Shared::fewer).take(if percent { 1 } else { usize::MAX });
    let compact = set_compact(values, format).into_iter().flat_map(|first| std::iter::successors(Some(first), Shared::fewer));
    full.chain(compact).collect()
}

fn decimal_of(value: Fixed, format: &Format) -> Decimal {
    match format {
        Format::Number(number) if number.percent == Percent::Fraction => Decimal::of(value).shifted(2),
        _ => Decimal::of(value),
    }
}

fn at_decimals(value: Fixed, format: &Format, decimals: usize) -> Option<String> {
    let (signed, percent, suffix) = match format {
        Format::Decimal1 | Format::Width | Format::Amount => (false, false, String::new()),
        Format::RecordedPercent(_) | Format::Percent2 => (false, true, String::new()),
        Format::Number(number) => (number.signed, number.percent != Percent::No, number.suffix()),
        _ => return None,
    };
    let cut = decimal_of(value, format).cut(decimals);
    let pct = if percent { PERCENT_SIGN } else { "" };
    if !cut.zero && cut.whole == "0" && cut.fraction.bytes().all(|b| b == b'0') {
        return Some(render(cut, Style { decimals, signed, percent, suffix: &suffix }));
    }
    let sign = if cut.negative && !cut.zero { MINUS.to_string() } else if signed && !cut.zero { "+".to_owned() } else { String::new() };
    let point = if decimals == 0 { "" } else { "." };
    Some(format!("{sign}{}{point}{:0<decimals$}{pct}{suffix}", group_digits(&cut.whole), cut.fraction))
}

fn tier_of(digits: usize) -> Option<usize> {
    COMPACT_TIERS.iter().position(|&(_, least, _)| digits >= least)
}

fn set_compact(values: &[Fixed], format: &Format) -> Option<Shared> {
    let compactable = match format {
        Format::Integer | Format::Decimal1 | Format::Amount | Format::Width => true,
        Format::Number(number) => number.percent == Percent::No,
        _ => false,
    };
    if !compactable {
        return None;
    }
    let large: Vec<(i32, Decimal)> = values.iter().map(|v| Decimal::of(*v)).filter_map(|m| tier_of(m.whole_digits()).map(|at| (COMPACT_TIERS[at].0, m))).collect();
    let in_tier = |(exp, m): &(i32, Decimal)| m.whole_digits().saturating_sub(usize::try_from(*exp).unwrap_or(0));
    let widest = large.iter().map(in_tier).max()?;
    let wanted = large.iter().map(|m| SET_SIGNIFICANT.saturating_sub(in_tier(m))).max().unwrap_or(0).min(MOST_SIGNIFICANT.saturating_sub(widest)).min(usize::from(MAX_DISPLAY_DECIMALS));
    let needed = |decimals: usize| large.iter().any(|(exp, m)| m.clone().shifted(-exp).cut(decimals).fraction.ends_with(|c: char| c != '0'));
    let decimals = (0..=wanted).rev().find(|&d| d == 0 || needed(d)).unwrap_or(0);
    Some(Shared { compact: true, suffixed: Some(u8::try_from(decimals).unwrap_or(MAX_DISPLAY_DECIMALS)), ..shared_form(format, false) })
}

fn tiered(value: Fixed, format: &Format, (exp, letter): (i32, char), decimals: usize) -> String {
    let (signed, unit) = match format {
        Format::Number(number) => (number.signed, number.suffix()),
        _ => (false, String::new()),
    };
    if value.is_zero() {
        return format!("0{unit}");
    }
    let cut = Decimal::of(value).shifted(-exp).cut(decimals);
    let suffix = format!("{letter}{unit}");
    if cut.whole == "0" && cut.fraction.bytes().all(|b| b == b'0') {
        return render(cut, Style { decimals, signed, percent: false, suffix: &suffix });
    }
    let sign = if cut.negative { MINUS.to_string() } else if signed { "+".to_owned() } else { String::new() };
    let point = if decimals == 0 { "" } else { "." };
    format!("{sign}{}{point}{:0<decimals$}{suffix}", group_digits(&cut.whole), cut.fraction)
}

pub fn shared_form(format: &Format, compact: bool) -> Shared {
    let decimals = match format {
        Format::Decimal1 | Format::Width => Some(1),
        Format::Amount => Some(2),
        Format::RecordedPercent(n) => Some(*n),
        Format::Number(number) if !number.fixed => Some(number.decimals),
        _ => None,
    };
    Shared { decimals: decimals.map(|n| n.min(MAX_DISPLAY_DECIMALS)), compact, suffixed: None, padded: false }
}

pub fn format_shared(value: Fixed, format: &Format, shared: &Shared) -> Result<String, FormatError> {
    if let (true, Some(suffixed)) = (shared.compact, shared.suffixed) {
        let whole = Decimal::of(value).whole_digits();
        if let Some(at) = tier_of(whole) {
            let (exp, _, letter) = COMPACT_TIERS[at];
            return Ok(tiered(value, format, (exp, letter), usize::from(suffixed)));
        }
        return shown_to(value, format, shared.decimals.unwrap_or(MAX_DISPLAY_DECIMALS));
    }
    if shared.compact && let Some(text) = compact_text(value, format) {
        return Ok(text);
    }
    let decimals = shared.decimals.unwrap_or(MAX_DISPLAY_DECIMALS);
    match shared.padded.then(|| at_decimals(value, format, usize::from(decimals))).flatten() {
        Some(text) if text.contains('<') => format_shown(value, format),
        Some(text) => Ok(text),
        None => shown_to(value, format, decimals),
    }
}

pub fn listed(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(one.clone()),
        [first, second] => Some(format!("{first} and {second}")),
        [first, second, third] => Some(format!("{first}, {second} and {third}")),
        _ => None,
    }
}

fn met(reason: &Reason, options: &FormatOptions<'_>) {
    crate::missing::met_reason(reason, None);
    if let Some(figure) = options.figure {
        crate::missing::met_as(figure, reason.as_str(), reason.cause(), None);
    }
}

fn missing(look: Look, drawn: &str, spoken: &str, reason: &Reason) -> Formatted {
    Formatted {
        look,
        drawn: drawn.to_owned(),
        unabbreviated: drawn.to_owned(),
        exact: drawn.to_owned(),
        spoken: spoken.to_owned(),
        reason: Some(reason.clone()),
    }
}

fn not_recorded(reason: &Reason, options: &FormatOptions<'_>) -> Formatted {
    met(reason, options);
    missing(Look::NotRecorded, DASH, DASH, reason)
}

fn not_applicable(reason: &Reason) -> Formatted {
    missing(Look::NotApplicable, NOT_APPLICABLE_LABEL, NOT_APPLICABLE_SPOKEN, reason)
}

fn pending(reason: &Reason) -> Formatted {
    missing(Look::Pending, BUSY, PENDING_SPOKEN, reason)
}

fn figure(look: Look, (drawn, unabbreviated): (String, String), exact: String, partial: Option<(&Reason, &FormatOptions<'_>)>) -> Formatted {
    if let Some((reason, options)) = partial {
        met(reason, options);
    }
    Formatted {
        look,
        drawn,
        unabbreviated,
        spoken: exact.clone(),
        exact,
        reason: partial.map(|(reason, _)| reason.clone()),
    }
}

pub fn format_value(
    value: &Value,
    format: &Format,
    options: &FormatOptions<'_>,
) -> Result<Formatted, FormatError> {
    let drawn = |value: Fixed| -> Result<(String, String), FormatError> {
        let shown = format_shown(value, format)?;
        let drawn = if options.compact { compact_text(value, format).unwrap_or_else(|| shown.clone()) } else { shown.clone() };
        Ok((drawn, shown))
    };
    Ok(match value {
        Value::Known(known) => {
            let known = known.get();
            figure(
                Look::Figure,
                drawn(known)?,
                format_exact(known, format)?,
                None,
            )
        }
        Value::Zero => {
            let text = format_shown(Fixed::ZERO, format)?;
            figure(Look::Zero, (text.clone(), text.clone()), text, None)
        }
        Value::Partial { value, reason, bound } => {
            let formatted = figure(Look::Figure, drawn(*value)?, format_exact(*value, format)?, Some((reason, options)));
            match bound {
                crate::Bound::AtLeast if !matches!(format, Format::Date) => at_least(formatted),
                _ => formatted,
            }
        }
        Value::NotRecorded(reason) => not_recorded(reason, options),
        Value::NotApplicable(reason) => not_applicable(reason),
        Value::Pending(reason) => pending(reason),
    })
}

fn at_least(formatted: Formatted) -> Formatted {
    Formatted {
        drawn: format!("{}{AT_LEAST}", formatted.drawn),
        unabbreviated: format!("{}{AT_LEAST}", formatted.unabbreviated),
        exact: format!("{}{AT_LEAST}", formatted.exact),
        spoken: format!("{} or more", formatted.spoken),
        ..formatted
    }
}

fn said_share(formatted: Formatted) -> Formatted {
    match formatted.exact.contains('/') {
        true => Formatted { spoken: formatted.drawn.clone(), ..formatted },
        false => formatted,
    }
}

pub fn format_share_value(
    value: &Value<Ratio>,
    options: &FormatOptions<'_>,
) -> Result<Formatted, FormatError> {
    let texts = |ratio: Ratio| -> Result<(String, String), FormatError> {
        let drawn = format_share_ratio(ratio.numerator(), ratio.denominator())?;
        let hundred = ratio
            .numerator()
            .checked_mul(100)
            .ok_or(FormatError::Overflow)?;
        Ok((
            drawn,
            format_exact_rational(hundred, ratio.denominator(), false, true, None)?,
        ))
    };
    Ok(match value {
        Value::Known(known) => {
            let (drawn, exact) = texts(known.get())?;
            said_share(figure(Look::Figure, (drawn.clone(), drawn), exact, None))
        }
        Value::Zero => figure(Look::Zero, (percent_text(0), percent_text(0)), percent_text(0), None),
        Value::Partial { value, reason, .. } => {
            let (drawn, exact) = texts(*value)?;
            said_share(figure(Look::Figure, (drawn.clone(), drawn), exact, Some((reason, options))))
        }
        Value::NotRecorded(reason) => not_recorded(reason, options),
        Value::NotApplicable(reason) => not_applicable(reason),
        Value::Pending(reason) => pending(reason),
    })
}

pub fn format_text(value: &TextValue, options: &FormatOptions<'_>) -> Formatted {
    match value {
        TextValue::Known(text) => figure(
            Look::Figure,
            (text.as_str().to_owned(), text.as_str().to_owned()),
            text.as_str().to_owned(),
            None,
        ),
        TextValue::Partial { text, reason, .. } => figure(
            Look::Figure,
            (text.as_str().to_owned(), text.as_str().to_owned()),
            text.as_str().to_owned(),
            Some((reason, options)),
        ),
        TextValue::NotRecorded(reason) => not_recorded(reason, options),
        TextValue::NotApplicable(reason) => not_applicable(reason),
        TextValue::Pending(reason) => pending(reason),
    }
}

pub fn name_or_tag(name: Formatted, tag: Option<&str>) -> Formatted {
    match tag.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) if name.look == Look::NotRecorded => Formatted { look: Look::Figure, drawn: t.to_owned(), unabbreviated: t.to_owned(), exact: t.to_owned(), spoken: t.to_owned(), reason: name.reason },
        _ => name,
    }
}

pub fn share_samples() -> impl Iterator<Item = String> {
    [(1, 1), (99, 100), (995, 1000), (1, 1000)].into_iter().filter_map(|(n, d)| format_share_ratio(n, d).ok())
}

pub fn compact_samples(bound: f64) -> impl Iterator<Item = f64> {
    let sign = bound.signum();
    let most = bound.abs();
    let repunits = (0..24).map(|digits| (10f64.powi(digits) - 1.0) / 9.0 + 0.111_111).take_while(move |f| *f <= most);
    std::iter::once(most).chain(repunits).map(move |figure| sign * figure)
}

pub fn widest_sample(format: &Format) -> String {
    match format {
        Format::WholePercent | Format::Progress | Format::Share | Format::RecordedPercent(_) => {
            percent_text(100)
        }
        Format::Amount => "999.99".to_owned(),
        Format::Width => "99.9".to_owned(),
        Format::ClockSeconds => "99:59:59".to_owned(),
        Format::Date => crate::date::WIDEST_DAY.to_owned(),
        Format::Decimal1 => "999.9".to_owned(),
        Format::Percent2 => percent_text("100.00"),
        Format::Integer => grouped(9_999_999_u32),
        Format::Number(number) if number.percent != Percent::No => percent_text("100.00"),
        Format::Number(number) => format!("{}{}", grouped(9_999_999_u32), number.suffix()),
    }
}

pub fn clamp_decimals(chosen: Option<i64>, scale: u8) -> u8 {
    chosen.map_or(0, |chosen| chosen.clamp(0, i64::from(scale.min(MAX_DISPLAY_DECIMALS))) as u8)
}

#[cfg(test)]
mod tests;
