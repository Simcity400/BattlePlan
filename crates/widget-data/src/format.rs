use std::fmt;
use std::sync::Arc;

use crate::fixed::{Fixed, Ratio};
use crate::missing::{BUSY, BLANK_VALUE};
use crate::value::{Reason, TextValue, Value};

pub(crate) const PENDING_SPOKEN: &str = "Loading";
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

    fn style(&self) -> Style<'_> {
        Style { decimals: usize::from(self.decimals), signed: self.signed, percent: self.percent != Percent::No, tier: None, unit: self.unit.as_deref() }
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

const MOST_DIGITS: usize = 39;

#[derive(Clone, Copy)]
struct Decimal {
    negative: bool,
    digits: [u8; MOST_DIGITS],
    first: usize,
    scale: i32,
}

#[derive(Clone, Copy)]
struct Digits<'a> {
    lead: usize,
    held: &'a [u8],
    trail: usize,
}

struct Cut<'a> {
    negative: bool,
    zero: bool,
    whole: Digits<'a>,
    fraction: Digits<'a>,
}

struct Rational {
    negative: bool,
    zero: bool,
    whole: String,
    fraction: String,
}

impl<'a> Digits<'a> {
    fn of(held: &'a [u8]) -> Self {
        Digits { lead: 0, held, trail: 0 }
    }

    fn len(self) -> usize {
        self.lead + self.held.len() + self.trail
    }

    fn is_empty(self) -> bool {
        self.len() == 0
    }

    fn first(self, most: usize) -> Self {
        let lead = self.lead.min(most);
        let held = &self.held[..self.held.len().min(most - lead)];
        Digits { lead, held, trail: self.trail.min(most - lead - held.len()) }
    }

    fn trimmed(self) -> Self {
        match self.held.iter().rposition(|&digit| digit != b'0') {
            Some(last) => Digits { lead: self.lead, held: &self.held[..=last], trail: 0 },
            None => Digits::of(&[]),
        }
    }

    fn last(self) -> Option<u8> {
        if self.trail > 0 { Some(b'0') } else { self.held.last().copied().or((self.lead > 0).then_some(b'0')) }
    }

    fn all_zero(self) -> bool {
        self.held.iter().all(|&digit| digit == b'0')
    }

    fn each(self) -> impl Iterator<Item = char> + 'a {
        let zeros = |n: usize| std::iter::repeat_n('0', n);
        zeros(self.lead).chain(self.held.iter().map(|&digit| char::from(digit))).chain(zeros(self.trail))
    }

    fn grouped(self, out: &mut String) {
        let len = self.len();
        for (at, digit) in self.each().enumerate() {
            if at > 0 && (len - at).is_multiple_of(3) {
                out.push(',');
            }
            out.push(digit);
        }
    }
}

impl Cut<'_> {
    fn under_a_step(&self) -> bool {
        self.whole.len() == 1 && self.whole.all_zero() && self.fraction.all_zero()
    }

    fn sign(&self, signed: bool, out: &mut String) {
        if self.negative {
            out.push(MINUS);
        } else if signed {
            out.push('+');
        }
    }
}

impl Rational {
    fn cut(&self) -> Cut<'_> {
        Cut { negative: self.negative, zero: self.zero, whole: Digits::of(self.whole.as_bytes()), fraction: Digits::of(self.fraction.as_bytes()) }
    }
}

impl Decimal {
    fn of(value: Fixed) -> Decimal {
        let mut digits = [b'0'; MOST_DIGITS];
        let mut first = MOST_DIGITS;
        let mut wide = value.units().unsigned_abs();
        let mut rest = loop {
            match u64::try_from(wide) {
                Ok(rest) => break rest,
                Err(_) => {
                    first -= 1;
                    digits[first] += (wide % 10) as u8;
                    wide /= 10;
                }
            }
        };
        while rest > 0 || first == MOST_DIGITS {
            first -= 1;
            digits[first] += (rest % 10) as u8;
            rest /= 10;
        }
        Decimal { negative: value.is_negative(), digits, first, scale: i32::from(value.scale()) }
    }

    fn held(&self) -> &[u8] {
        &self.digits[self.first..]
    }

    fn zero(&self) -> bool {
        self.held() == b"0"
    }

    fn shifted(mut self, by: i32) -> Decimal {
        if !self.zero() {
            self.scale -= by;
        }
        self
    }

    fn natural(&self) -> usize {
        self.scale.max(0) as usize
    }

    fn cut(&self, decimals: usize) -> Cut<'_> {
        let (held, zero, scale) = (self.held(), self.zero(), self.natural());
        let (whole, fraction) = if zero {
            (Digits::of(held), Digits::of(&[]))
        } else if held.len() > scale {
            let (whole, fraction) = held.split_at(held.len() - scale);
            (Digits { trail: self.scale.min(0).unsigned_abs() as usize, ..Digits::of(whole) }, Digits::of(fraction))
        } else {
            (Digits::of(b"0"), Digits { lead: scale - held.len(), ..Digits::of(held) })
        };
        Cut { negative: self.negative, zero, whole, fraction: fraction.first(decimals) }
    }

    fn whole_digits(&self) -> usize {
        if self.zero() { 0 } else { self.held().len().saturating_add_signed(-(self.scale as isize)) }
    }

    fn display_decimals(&self, requested: u8) -> usize {
        if self.whole_digits() > 3 { 0 } else { usize::from(requested.min(MAX_DISPLAY_DECIMALS)) }
    }
}

pub fn grouped(n: impl Into<u128>) -> String {
    let mut out = String::new();
    Digits::of(n.into().to_string().as_bytes()).grouped(&mut out);
    out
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

#[derive(Clone, Copy, Default)]
struct Style<'a> {
    decimals: usize,
    signed: bool,
    percent: bool,
    tier: Option<char>,
    unit: Option<&'a str>,
}

impl Style<'_> {
    fn close(&self, out: &mut String) {
        if self.percent {
            out.push_str(PERCENT_SIGN);
        }
        out.extend(self.tier);
        if let Some(unit) = self.unit {
            out.push(' ');
            out.push_str(unit);
        }
    }
}

const ROOM: usize = 16;

fn render(cut: &Cut<'_>, style: &Style<'_>) -> String {
    let mut out = String::with_capacity(ROOM);
    if cut.zero {
        out.push('0');
    } else {
        cut.sign(style.signed, &mut out);
        let fraction = cut.fraction.trimmed();
        if cut.under_a_step() {
            out.push('<');
            out.push_str(&smallest_step(style.decimals));
        } else {
            cut.whole.grouped(&mut out);
            if !fraction.is_empty() {
                out.push('.');
                out.extend(fraction.each());
            }
        }
    }
    style.close(&mut out);
    out
}

fn render_padded(cut: &Cut<'_>, style: &Style<'_>) -> String {
    if !cut.zero && cut.under_a_step() {
        return render(cut, style);
    }
    let mut out = String::with_capacity(ROOM);
    if !cut.zero {
        cut.sign(style.signed, &mut out);
    }
    cut.whole.grouped(&mut out);
    if style.decimals > 0 {
        out.push('.');
        out.extend(cut.fraction.each().chain(std::iter::repeat('0')).take(style.decimals));
    }
    style.close(&mut out);
    out
}

fn plain(decimal: &Decimal, requested: u8) -> String {
    let decimals = decimal.display_decimals(requested);
    render(&decimal.cut(decimals), &Style { decimals, ..Style::default() })
}

fn all_digits(decimal: &Decimal, style: Style<'_>) -> String {
    let decimals = decimal.natural();
    render(&decimal.cut(decimals), &Style { decimals, ..style })
}

fn rational_cut(numerator: i128, denominator: i128, decimals: usize) -> Result<Rational, FormatError> {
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
    Ok(Rational {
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
    Ok(render(&rational_cut(numerator, denominator, decimals)?.cut(), &Style { decimals, signed: options.signed, percent: options.percent, tier: None, unit: options.unit }))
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

pub(crate) fn format_exact_rational(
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
    Ok(render(&rational_cut(raw, denominator, decimals)?.cut(), &Style { decimals, signed, percent, tier: None, unit }))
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

pub(crate) fn prints_whole_share(numerator: i128, denominator: i128) -> bool {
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

const LEAST_SHORTENED_DIGITS: usize = 5;
const COMPACT_TIERS: [(i32, usize, char); 4] =
    [(12, 13, 'T'), (9, 10, 'B'), (6, 7, 'M'), (3, 4, 'K')];

fn compact_of(decimal: &Decimal, signed: bool, unit: Option<&str>, significant_digits: usize) -> Option<String> {
    let digits = decimal.whole_digits();
    let (exp, _, letter) = COMPACT_TIERS
        .into_iter()
        .find(|(_, least, _)| digits >= *least)?;
    let in_tier = digits - exp as usize;
    let decimals = significant_digits.saturating_sub(in_tier);
    Some(render(&decimal.shifted(-exp).cut(decimals), &Style { decimals, signed, percent: false, tier: Some(letter), unit }))
}

pub fn narrow_count(value: Fixed) -> Option<String> {
    compact_of(&Decimal::of(value), false, None, 2)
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
    let fraction = decimal.cut(decimal.natural()).fraction.trimmed();
    let mut out = String::with_capacity(ROOM);
    if value.is_negative() {
        out.push(MINUS);
    }
    out.push_str(&hours_minutes_seconds(value.trunc().unsigned_abs()));
    if !fraction.is_empty() {
        out.push('.');
        out.extend(fraction.each());
    }
    out
}

pub(crate) fn format_share(share: Fixed) -> Result<String, FormatError> {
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

pub fn format_tenth_percent(fraction: f64) -> String {
    let percent = fraction * PERCENT_POINTS;
    if percent > 0.0 && percent < 0.1 {
        percent_text("<0.1")
    } else if percent > 99.9 && percent < PERCENT_POINTS {
        percent_text(">99.9")
    } else {
        percent_text(format_args!("{percent:.1}"))
    }
}


fn progress_points(points: &Decimal) -> String {
    if points.negative || points.zero() {
        return percent_text(0);
    }
    points.cut(0).whole.each().chain(PERCENT_SIGN.chars()).collect()
}


fn percent_cut(decimal: &Decimal, requested: u8, signed: bool) -> String {
    let decimals = decimal.display_decimals(requested);
    render(&decimal.cut(decimals), &Style { decimals, signed, percent: true, ..Style::default() })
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
            let decimal = decimal_of(value, format);
            let decimals = decimal.display_decimals(limit.min(number.decimals));
            render(&decimal.cut(decimals), &Style { decimals, ..number.style() })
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
            all_digits(&decimal.shifted(2), Style { percent: true, ..Style::default() })
        }
        Format::Progress | Format::RecordedPercent(_) | Format::WholePercent | Format::Percent2 => {
            all_digits(&decimal, Style { percent: true, ..Style::default() })
        }
        Format::Amount | Format::Width | Format::Integer | Format::Decimal1 => {
            all_digits(&decimal, Style::default())
        }
        Format::Number(number) => all_digits(&decimal_of(value, format), number.style()),
    })
}

fn compact_text(value: Fixed, format: &Format) -> Option<String> {
    tier_of(Decimal::of(value).whole_digits())?;
    match format {
        Format::Integer | Format::Decimal1 | Format::Amount | Format::Width => compact_of(&Decimal::of(value), false, None, 3),
        Format::Number(number) if number.percent == Percent::No => compact_of(&Decimal::of(value), number.signed, number.unit.as_deref(), 3),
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
        for decimals in (0..decimal.display_decimals(number.decimals)).rev() {
            candidates.push(render(&decimal.cut(decimals), &Style { decimals, ..number.style() }));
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
    let most = declared.decimals.map(|limit| {
        let mut most = 0;
        for value in values {
            if most == usize::from(limit) {
                break;
            }
            most = most.max(decimal_of(*value, format).cut(usize::from(limit)).fraction.trimmed().len());
        }
        most
    });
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
    let style = match format {
        Format::Decimal1 | Format::Width | Format::Amount => Style::default(),
        Format::RecordedPercent(_) | Format::Percent2 => Style { percent: true, ..Style::default() },
        Format::Number(number) => number.style(),
        _ => return None,
    };
    Some(render_padded(&decimal_of(value, format).cut(decimals), &Style { decimals, ..style }))
}

fn tier_of(digits: usize) -> Option<usize> {
    if digits < LEAST_SHORTENED_DIGITS {
        return None;
    }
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
    let needed = |decimals: usize| large.iter().any(|(exp, m)| m.shifted(-exp).cut(decimals).fraction.last().is_some_and(|digit| digit != b'0'));
    let decimals = (0..=wanted).rev().find(|&d| d == 0 || needed(d)).unwrap_or(0);
    Some(Shared { compact: true, suffixed: Some(u8::try_from(decimals).unwrap_or(MAX_DISPLAY_DECIMALS)), ..shared_form(format, false) })
}

fn tiered(decimal: &Decimal, format: &Format, (exp, letter): (i32, char), decimals: usize) -> String {
    let (signed, unit) = match format {
        Format::Number(number) => (number.signed, number.unit.as_deref()),
        _ => (false, None),
    };
    render_padded(&decimal.shifted(-exp).cut(decimals), &Style { decimals, signed, percent: false, tier: Some(letter), unit })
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
        let decimal = Decimal::of(value);
        if let Some(at) = tier_of(decimal.whole_digits()) {
            let (exp, _, letter) = COMPACT_TIERS[at];
            return Ok(tiered(&decimal, format, (exp, letter), usize::from(suffixed)));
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
        crate::missing::met_as(figure, reason.as_str(), None, None);
    }
}

fn missing(look: Look, drawn: &str, spoken: &str) -> Formatted {
    Formatted {
        look,
        drawn: drawn.to_owned(),
        unabbreviated: drawn.to_owned(),
        exact: drawn.to_owned(),
        spoken: spoken.to_owned(),
    }
}

fn not_recorded(reason: &Reason, options: &FormatOptions<'_>) -> Formatted {
    met(reason, options);
    missing(Look::NotRecorded, BLANK_VALUE, BLANK_VALUE)
}

fn not_applicable(_: &Reason) -> Formatted {
    missing(Look::NotApplicable, BLANK_VALUE, BLANK_VALUE)
}

fn pending() -> Formatted {
    missing(Look::Pending, BUSY, PENDING_SPOKEN)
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
        Value::Pending(_) => pending(),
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
        Value::Pending(_) => pending(),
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
        TextValue::Pending(_) => pending(),
    }
}

pub fn name_or_tag(name: Formatted, tag: Option<&str>) -> Formatted {
    match tag.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) if name.look == Look::NotRecorded => Formatted { look: Look::Figure, drawn: t.to_owned(), unabbreviated: t.to_owned(), exact: t.to_owned(), spoken: t.to_owned() },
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
        Format::Number(number) => format!("{}{}", grouped(9_999_999_u32), unit_suffix(number.unit.as_deref())),
    }
}

