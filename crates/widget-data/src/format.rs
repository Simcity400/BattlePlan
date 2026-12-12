use std::fmt;
use std::sync::Arc;

use crate::fixed::{Fixed, Ratio};
use crate::missing::{BUSY, DASH, NOT_RECORDED};
use crate::value::{Reason, TextValue, Value};

pub const NOT_APPLICABLE_LABEL: &str = "None";
pub const LOADING_LABEL: &str = "Loading…";
pub const PENDING_SPOKEN: &str = "Loading";
pub const NOT_APPLICABLE_SPOKEN: &str = NOT_APPLICABLE_LABEL;
pub const AT_LEAST: &str = "At least";
pub const MINUS: char = '\u{2212}';
pub const DEFAULT_PERCENT_DECIMALS: u8 = 1;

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
    pub at_least: bool,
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
        let mut fraction: String = fraction.chars().take(decimals).collect();
        while fraction.len() < decimals {
            fraction.push('0');
        }
        Cut {
            negative: self.negative,
            zero,
            whole,
            fraction,
        }
    }

    fn whole_digits(&self) -> usize {
        let cut = self.cut(0);
        if cut.whole == "0" { 0 } else { cut.whole.len() }
    }
}

fn group(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, c) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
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
    fixed: bool,
    signed: bool,
    percent: bool,
    suffix: &'a str,
}

fn render(cut: Cut, style: Style<'_>) -> String {
    let pct = if style.percent { "%" } else { "" };
    let suffix = style.suffix;
    if cut.zero {
        let zero = if style.fixed && style.decimals > 0 {
            format!("0.{}", "0".repeat(style.decimals))
        } else {
            "0".to_owned()
        };
        return format!("{zero}{pct}{suffix}");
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
    let fraction = if style.fixed {
        cut.fraction.as_str()
    } else {
        cut.fraction.trim_end_matches('0')
    };
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{sign}{}{point}{fraction}{pct}{suffix}", group(&cut.whole))
}

fn plain(decimal: &Decimal, decimals: usize) -> String {
    render(
        decimal.cut(decimals),
        Style {
            decimals,
            fixed: false,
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
            fixed: false,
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
    pub fixed: bool,
    pub signed: bool,
    pub percent: bool,
    pub unit: Option<&'a str>,
}

fn unit_suffix(unit: Option<&str>) -> String {
    unit.map(|unit| format!(" {unit}")).unwrap_or_default()
}

pub fn format_rational(
    numerator: i128,
    denominator: i128,
    options: RationalOptions<'_>,
) -> Result<String, FormatError> {
    let decimals = usize::from(options.max_decimals);
    let suffix = unit_suffix(options.unit);
    Ok(render(
        rational_cut(numerator, denominator, decimals)?,
        Style {
            decimals,
            fixed: options.fixed,
            signed: options.signed,
            percent: options.percent,
            suffix: &suffix,
        },
    ))
}

pub fn format_rational_nearest(numerator: i128, denominator: i128, options: RationalOptions<'_>) -> Result<String, FormatError> {
    if denominator <= 0 {
        return Err(FormatError::NonPositiveDenominator);
    }
    let step = 10_i128.checked_pow(u32::from(options.max_decimals)).ok_or(FormatError::Overflow)?;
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
        let pct = if percent { "%" } else { "" };
        return Ok(format!(
            "{sign}{}/{denominator}{pct}{}",
            raw.unsigned_abs(),
            unit_suffix(unit)
        ));
    }
    format_rational(
        raw,
        denominator,
        RationalOptions {
            max_decimals: twos.max(fives),
            fixed: false,
            signed,
            percent,
            unit,
        },
    )
}

pub fn format_scaled_percent(raw: i128, scale: i128, signed: bool) -> Result<String, FormatError> {
    let decimals = if scale > 1 {
        (scale - 1).to_string().len()
    } else {
        0
    };
    Ok(render(
        rational_cut(raw, scale, decimals)?,
        Style {
            decimals,
            fixed: false,
            signed,
            percent: true,
            suffix: "",
        },
    ))
}

pub fn format_share_ratio(numerator: i128, denominator: i128) -> Result<String, FormatError> {
    if denominator <= 0 {
        return Err(FormatError::NonPositiveDenominator);
    }
    if numerator < 0 || numerator > denominator {
        return Err(FormatError::ShareOutOfRange);
    }
    if numerator == 0 {
        return Ok("0%".to_owned());
    }
    if numerator == denominator {
        return Ok("100%".to_owned());
    }
    let scaled = |by: i128| numerator.checked_mul(by).ok_or(FormatError::Overflow);
    if scaled(1000)? < denominator {
        return Ok("<0.1%".to_owned());
    }
    if scaled(10)? >= denominator {
        let whole = scaled(100)? / denominator;
        return Ok(format!("{}%", whole.min(99)));
    }
    let tenths = (scaled(1000)? / denominator).clamp(1, 99);
    Ok(format!("{}.{}%", tenths / 10, tenths % 10))
}

const COMPACT_TIERS: [(i32, usize, char); 4] =
    [(12, 13, 'T'), (9, 10, 'B'), (6, 7, 'M'), (3, 4, 'K')];

fn compact_of(decimal: &Decimal, signed: bool, unit: &str) -> Option<String> {
    let digits = decimal.whole_digits();
    let (exp, _, letter) = COMPACT_TIERS
        .into_iter()
        .find(|(_, least, _)| digits >= *least)?;
    let in_tier = digits - exp as usize;
    let decimals = match in_tier {
        3.. => 0,
        2 => 1,
        _ => 2,
    };
    let suffix = format!("{letter}{unit}");
    Some(render(
        decimal.clone().shifted(-exp).cut(decimals),
        Style {
            decimals,
            fixed: false,
            signed,
            percent: false,
            suffix: &suffix,
        },
    ))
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
            fixed: false,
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
    if pct <= 0.0 {
        "0%".to_owned()
    } else if pct >= 99.995 {
        "100%".to_owned()
    } else if pct >= 99.5 {
        ">99%".to_owned()
    } else if pct >= 10.0 {
        format!("{}%", pct.round().min(99.0))
    } else if pct >= 1.0 {
        let tenths = (pct * 10.0).round() / 10.0;
        if tenths >= 10.0 { "10%".to_owned() } else { format!("{tenths:.1}%") }
    } else {
        "<1%".to_owned()
    }
}

pub fn format_whole_percent(fraction: f64) -> String {
    format!("{:.0}%", (fraction * 100.0).clamp(0.0, 999.0))
}

pub fn format_progress(fraction: Fixed) -> String {
    progress_points(&Decimal::of(fraction).shifted(2))
}

fn progress_points(points: &Decimal) -> String {
    if points.negative || points.digits == "0" {
        return "0%".to_owned();
    }
    format!("{}%", points.cut(0).whole)
}

pub fn format_recorded_percent(value: Fixed, decimals: u8, signed: bool) -> String {
    let decimal = Decimal::of(value);
    let decimals = usize::from(decimals);
    render(
        decimal.cut(decimals),
        Style {
            decimals,
            fixed: false,
            signed,
            percent: true,
            suffix: "",
        },
    )
}

pub fn format_shown(value: Fixed, format: &Format) -> Result<String, FormatError> {
    let decimal = Decimal::of(value);
    Ok(match format {
        Format::Integer => plain(&decimal, 0),
        Format::Decimal1 | Format::Width => plain(&decimal, 1),
        Format::Progress => progress_points(&decimal),
        Format::ClockSeconds => clock(value),
        Format::Date => day_of(value)?,
        Format::Share => format_share(value)?,
        Format::RecordedPercent(decimals) => format_recorded_percent(value, *decimals, false),
        Format::Percent2 => render(
            decimal.cut(2),
            Style {
                decimals: 2,
                fixed: !value.is_zero(),
                signed: false,
                percent: true,
                suffix: "",
            },
        ),
        Format::WholePercent => {
            if value.is_negative() || value.is_zero() {
                "0%".to_owned()
            } else if value >= Fixed::integer(100) {
                "100%".to_owned()
            } else {
                percent_cut(&decimal, 0, true)
            }
        }
        Format::Amount => plain(&decimal, 2),
        Format::Number(number) => {
            let decimal = if number.percent == Percent::Fraction {
                decimal.shifted(2)
            } else {
                decimal
            };
            let decimals = usize::from(number.decimals);
            render(
                decimal.cut(decimals),
                Style {
                    decimals,
                    fixed: number.fixed,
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

fn percent_cut(decimal: &Decimal, decimals: usize, percent: bool) -> String {
    render(
        decimal.cut(decimals),
        Style {
            decimals,
            fixed: false,
            signed: false,
            percent,
            suffix: "",
        },
    )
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

pub fn format_compact(value: Fixed, format: &Format) -> Result<Compact, FormatError> {
    let text = format_shown(value, format)?;
    let exact = format_exact(value, format)?;
    let (signed, unit) = match format {
        Format::Integer | Format::Decimal1 | Format::Amount | Format::Width => {
            (false, String::new())
        }
        Format::Number(number) if number.percent == Percent::No => (number.signed, number.suffix()),
        _ => {
            return Ok(Compact {
                text,
                exact,
                compacted: false,
            });
        }
    };
    Ok(match compact_of(&Decimal::of(value), signed, &unit) {
        Some(compact) => Compact {
            text: compact,
            exact,
            compacted: true,
        },
        None => Compact {
            text,
            exact,
            compacted: false,
        },
    })
}

pub fn shorter_forms(value: Fixed, format: &Format) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Format::Number(number) = format
        && number.percent == Percent::No
    {
        let decimal = Decimal::of(value);
        let suffix = number.suffix();
        for decimals in (0..usize::from(number.decimals)).rev() {
            candidates.push(render(decimal.cut(decimals), Style { decimals, fixed: number.fixed, signed: number.signed, percent: false, suffix: &suffix }));
        }
    }
    if let Ok(compact) = format_compact(value, format)
        && compact.compacted
    {
        candidates.push(compact.text);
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
    compact: Option<u8>,
}

impl Shared {
    pub fn compacted(&self) -> bool {
        self.compact.is_some()
    }

    pub fn fewer(&self) -> Option<Shared> {
        let decimals = self.decimals.filter(|d| *d > 0)?;
        Some(Shared { decimals: Some(decimals - 1), ..*self })
    }
}

struct Parts {
    decimal: Decimal,
    signed: bool,
    percent: bool,
    suffix: String,
    trims: bool,
    compacts: bool,
}

fn parts(value: Fixed, format: &Format) -> Option<Parts> {
    let decimal = Decimal::of(value);
    let plain = |trims: bool| Parts { decimal: decimal.clone(), signed: false, percent: false, suffix: String::new(), trims, compacts: true };
    Some(match format {
        Format::Integer => plain(false),
        Format::Decimal1 | Format::Width | Format::Amount => plain(true),
        Format::RecordedPercent(_) => Parts { percent: true, compacts: false, ..plain(true) },
        Format::Number(number) => Parts {
            decimal: if number.percent == Percent::Fraction { decimal.shifted(2) } else { decimal },
            signed: number.signed,
            percent: number.percent != Percent::No,
            suffix: number.suffix(),
            trims: !number.fixed,
            compacts: number.percent == Percent::No,
        },
        _ => return None,
    })
}

fn shown_decimals(value: Fixed, format: &Format) -> usize {
    format_shown(value, format).ok().and_then(|shown| shown.split_once('.').map(|(_, fraction)| fraction.chars().take_while(char::is_ascii_digit).count())).unwrap_or(0)
}

fn compacted(parts: &Parts) -> Option<(i32, char, usize)> {
    let digits = parts.decimal.whole_digits();
    let (exp, _, letter) = COMPACT_TIERS.into_iter().find(|(_, least, _)| parts.compacts && digits >= *least)?;
    let decimals = match digits - exp as usize {
        3.. => 0,
        2 => 1,
        _ => 2,
    };
    Some((exp, letter, decimals))
}

fn needed(decimal: &Decimal, decimals: usize) -> usize {
    decimal.cut(decimals).fraction.trim_end_matches('0').len()
}

pub fn shared_form(values: impl IntoIterator<Item = Fixed>, format: &Format, compact: bool) -> Shared {
    let mut decimals = 0;
    let mut compact_decimals: Option<usize> = None;
    for value in values {
        decimals = decimals.max(shown_decimals(value, format));
        if let Some(parts) = parts(value, format)
            && let Some((exp, _, most)) = compacted(&parts)
        {
            let need = needed(&parts.decimal.clone().shifted(-exp), most);
            compact_decimals = Some(compact_decimals.map_or(need, |held| held.max(need)));
        }
    }
    Shared { decimals: parts(Fixed::ZERO, format).filter(|p| p.trims).map(|_| decimals as u8), compact: compact_decimals.filter(|_| compact).map(|d| d as u8) }
}

pub fn format_shared(value: Fixed, format: &Format, shared: &Shared) -> Result<String, FormatError> {
    let Some(parts) = parts(value, format).filter(|_| !value.is_zero()) else { return format_shown(value, format) };
    let (decimal, decimals, suffix) = match shared.compact.zip(compacted(&parts)) {
        Some((wanted, (exp, letter, most))) => (parts.decimal.clone().shifted(-exp), usize::from(wanted).min(most), format!("{letter}{}", parts.suffix)),
        None => match shared.decimals.filter(|_| parts.trims) {
            Some(decimals) => (parts.decimal, usize::from(decimals), parts.suffix),
            None => return format_shown(value, format),
        },
    };
    Ok(render(decimal.cut(decimals), Style { decimals, fixed: true, signed: parts.signed, percent: parts.percent, suffix: &suffix }))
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

pub fn unpadded(shown: &str) -> String {
    let Some((whole, rest)) = shown.split_once('.') else { return shown.to_owned() };
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let (fraction, tail) = rest.split_at(digits);
    let fraction = fraction.trim_end_matches('0');
    let point = if fraction.is_empty() { "" } else { "." };
    format!("{whole}{point}{fraction}{tail}")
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
        at_least: false,
    }
}

fn not_recorded(reason: &Reason, options: &FormatOptions<'_>) -> Formatted {
    met(reason, options);
    missing(Look::NotRecorded, DASH, NOT_RECORDED, reason)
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
        at_least: false,
    }
}

pub fn format_value(
    value: &Value,
    format: &Format,
    options: &FormatOptions<'_>,
) -> Result<Formatted, FormatError> {
    let drawn = |value: Fixed| -> Result<(String, String), FormatError> {
        let shown = format_shown(value, format)?;
        let whole = match format {
            Format::RecordedPercent(_) => format_exact(value, format)?,
            Format::Number(number) if number.fixed => Some(format_exact(value, format)?).filter(|exact| exact.chars().count() > shown.chars().count()).unwrap_or_else(|| shown.clone()),
            _ => shown.clone(),
        };
        Ok(if options.compact { (format_compact(value, format)?.text, whole) } else { (shown, whole) })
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
        Value::Partial { value, reason, bound } => Formatted {
            at_least: *bound == crate::Bound::AtLeast && !matches!(format, Format::Date),
            ..figure(Look::Figure, drawn(*value)?, format_exact(*value, format)?, Some((reason, options)))
        },
        Value::NotRecorded(reason) => not_recorded(reason, options),
        Value::NotApplicable(reason) => not_applicable(reason),
        Value::Pending(reason) => pending(reason),
    })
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
        Value::Zero => figure(Look::Zero, ("0%".to_owned(), "0%".to_owned()), "0%".to_owned(), None),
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
        Some(t) if name.look == Look::NotRecorded => Formatted { look: Look::Figure, drawn: t.to_owned(), unabbreviated: t.to_owned(), exact: t.to_owned(), spoken: t.to_owned(), reason: name.reason, at_least: false },
        _ => name,
    }
}

pub fn share_samples() -> impl Iterator<Item = String> {
    [(1, 1), (99, 100), (99, 1000)].into_iter().filter_map(|(n, d)| format_share_ratio(n, d).ok())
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
            "100%".to_owned()
        }
        Format::Amount => "999.99".to_owned(),
        Format::Width => "99.9".to_owned(),
        Format::ClockSeconds => "99:59:59".to_owned(),
        Format::Date => crate::date::WIDEST_DAY.to_owned(),
        Format::Decimal1 => "999.9".to_owned(),
        Format::Percent2 => "100.00%".to_owned(),
        Format::Integer => "9,999,999".to_owned(),
        Format::Number(number) if number.percent != Percent::No => "100.00%".to_owned(),
        Format::Number(number) => {
            let fraction = if number.decimals > 0 {
                format!(".{}", "9".repeat(usize::from(number.decimals.min(2))))
            } else {
                String::new()
            };
            format!("9,999,999{fraction}{}", number.suffix())
        }
    }
}

pub fn clamp_decimals(chosen: Option<i64>, scale: u8) -> u8 {
    chosen.map_or(0, |chosen| chosen.clamp(0, i64::from(scale)) as u8)
}

#[cfg(test)]
mod tests;
