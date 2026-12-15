use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use crate::body::Cause;
use crate::fixed::{Fixed, NumberError, Overflow, Ratio};

pub const NOT_READ: &str = "Not read yet";
pub const NO_VALUE: &str = "No value";
pub const NOT_RECORDED_AT_HOUR: &str = "Not recorded at this hour";
pub const NOT_IN_ANSWER: &str = "Not in the answer";
pub const NOTHING_TO_DIVIDE_BY: &str = "Nothing to divide by.";
pub const TOTAL_IS_ZERO: &str = "The total is zero.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueError {
    BlankReason,
    BlankText,
    Number(NumberError),
}

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlankReason => f.write_str("a non-empty reason is required"),
            Self::BlankText => f.write_str("blank text is not a value"),
            Self::Number(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ValueError {}

impl From<NumberError> for ValueError {
    fn from(error: NumberError) -> Self {
        Self::Number(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wording {
    Label,
    Explanation,
}

#[derive(PartialEq, Eq, Hash)]
struct ReasonInner {
    text: Arc<str>,
    wording: Wording,
    cause: Option<Cause>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Reason(Arc<ReasonInner>);

impl Reason {
    pub fn short(&self) -> Option<&str> {
        (self.0.wording == Wording::Label).then_some(&*self.0.text)
    }

    pub fn new(text: impl Into<Arc<str>>) -> Result<Reason, ValueError> {
        Reason::worded(text, Wording::Explanation)
    }

    pub fn label(text: impl Into<Arc<str>>) -> Result<Reason, ValueError> {
        Reason::worded(text, Wording::Label)
    }

    pub fn worded(text: impl Into<Arc<str>>, wording: Wording) -> Result<Reason, ValueError> {
        let text = text.into();
        if text.trim().is_empty() {
            return Err(ValueError::BlankReason);
        }
        Ok(Reason(Arc::new(ReasonInner { text, wording, cause: None })))
    }

    pub fn caused(text: impl Into<Arc<str>>, cause: Cause) -> Result<Reason, ValueError> {
        let text = text.into();
        if text.trim().is_empty() {
            return Err(ValueError::BlankReason);
        }
        Ok(Reason(Arc::new(ReasonInner { text, wording: Wording::Explanation, cause: Some(cause) })))
    }

    pub fn wording(&self) -> Wording {
        self.0.wording
    }

    pub fn as_str(&self) -> &str {
        &self.0.text
    }

    pub fn cause(&self) -> Option<&Cause> {
        self.0.cause.as_ref()
    }

    fn same_storage(&self, other: &Reason) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || (Arc::ptr_eq(&self.0.text, &other.0.text) && self.0.wording == other.0.wording && self.0.cause == other.0.cause)
    }
}

impl std::ops::Deref for Reason {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0.text
    }
}

impl From<&str> for Reason {
    fn from(text: &str) -> Reason {
        Reason::new(text).unwrap_or_else(|_| fixed_label(NO_VALUE))
    }
}

impl From<String> for Reason {
    fn from(text: String) -> Reason {
        Reason::new(text).unwrap_or_else(|_| fixed_label(NO_VALUE))
    }
}

impl PartialEq<str> for Reason {
    fn eq(&self, other: &str) -> bool {
        *self.0.text == *other
    }
}

impl PartialEq<&str> for Reason {
    fn eq(&self, other: &&str) -> bool {
        *self.0.text == **other
    }
}

impl PartialEq<Reason> for str {
    fn eq(&self, other: &Reason) -> bool {
        *self == *other.0.text
    }
}

impl PartialEq<Reason> for &str {
    fn eq(&self, other: &Reason) -> bool {
        **self == *other.0.text
    }
}

impl fmt::Debug for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0.text, f)
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.text)
    }
}

pub(crate) fn fixed_reason(text: &'static str) -> Reason {
    Reason(Arc::new(ReasonInner { text: Arc::from(text), wording: Wording::Explanation, cause: None }))
}

pub(crate) fn fixed_label(text: &'static str) -> Reason {
    Reason(Arc::new(ReasonInner { text: Arc::from(text), wording: Wording::Label, cause: None }))
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Text(Arc<str>);

impl Text {
    pub fn new(text: impl Into<Arc<str>>) -> Result<Text, ValueError> {
        let text = text.into();
        if text.trim().is_empty() {
            return Err(ValueError::BlankText);
        }
        Ok(Text(text))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bound {
    Partial,
    AtLeast,
}

pub trait Scalar: Copy + Ord + fmt::Debug {
    const ZERO: Self;
    fn is_zero(&self) -> bool;
}

impl Scalar for Fixed {
    const ZERO: Self = Fixed::ZERO;
    fn is_zero(&self) -> bool {
        Fixed::is_zero(*self)
    }
}

impl Scalar for Ratio {
    const ZERO: Self = Ratio::ZERO;
    fn is_zero(&self) -> bool {
        Ratio::is_zero(*self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Nonzero<T>(T);

impl<T: Scalar> Nonzero<T> {
    pub fn new(value: T) -> Option<Nonzero<T>> {
        (!value.is_zero()).then_some(Nonzero(value))
    }

    pub fn get(self) -> T {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Value<T: Scalar = Fixed> {
    Known(Nonzero<T>),
    Zero,
    Partial {
        value: T,
        reason: Reason,
        bound: Bound,
    },
    NotRecorded(Reason),
    NotApplicable(Reason),
    Pending(Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ValueKind {
    Known,
    Zero,
    Partial,
    AtLeast,
    NotRecorded,
    NotApplicable,
    Pending,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Absent {
    Pending(Reason),
    NotRecorded(Reason),
    NotApplicable(Reason),
}

impl Absent {
    fn rank(&self) -> u8 {
        match self {
            Absent::Pending(_) => 0,
            Absent::NotRecorded(_) => 1,
            Absent::NotApplicable(_) => 2,
        }
    }

    pub fn worse(self, other: Absent) -> Absent {
        if other.rank() < self.rank() {
            other
        } else {
            self
        }
    }

    pub fn reason(&self) -> &Reason {
        match self {
            Absent::Pending(reason)
            | Absent::NotRecorded(reason)
            | Absent::NotApplicable(reason) => reason,
        }
    }
}

impl<T: Scalar> From<Absent> for Value<T> {
    fn from(absent: Absent) -> Self {
        match absent {
            Absent::Pending(reason) => Value::Pending(reason),
            Absent::NotRecorded(reason) => Value::NotRecorded(reason),
            Absent::NotApplicable(reason) => Value::NotApplicable(reason),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Missing {
    NotRecorded(Reason),
    NotApplicable(Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Ascending,
    Descending,
}

impl<T: Scalar> Value<T> {
    pub fn known(value: T) -> Value<T> {
        match Nonzero::new(value) {
            Some(value) => Value::Known(value),
            None => Value::Zero,
        }
    }

    pub fn partial(value: T, reason: Reason, bound: Bound) -> Value<T> {
        Value::Partial {
            value,
            reason,
            bound,
        }
    }

    pub fn from_option(
        raw: Option<T>,
        missing: Missing,
        partial: Option<(Reason, Bound)>,
    ) -> Value<T> {
        match (raw, partial) {
            (None, _) => missing.into(),
            (Some(value), Some((reason, bound))) => Value::partial(value, reason, bound),
            (Some(value), None) => Value::known(value),
        }
    }

    pub fn kind(&self) -> ValueKind {
        match self {
            Value::Known(_) => ValueKind::Known,
            Value::Zero => ValueKind::Zero,
            Value::Partial {
                bound: Bound::Partial,
                ..
            } => ValueKind::Partial,
            Value::Partial {
                bound: Bound::AtLeast,
                ..
            } => ValueKind::AtLeast,
            Value::NotRecorded(_) => ValueKind::NotRecorded,
            Value::NotApplicable(_) => ValueKind::NotApplicable,
            Value::Pending(_) => ValueKind::Pending,
        }
    }

    pub fn measured(&self) -> Option<T> {
        match self {
            Value::Known(value) => Some(value.get()),
            Value::Zero => Some(T::ZERO),
            Value::Partial { value, .. } => Some(*value),
            _ => None,
        }
    }

    pub fn exact(&self) -> Option<T> {
        match self {
            Value::Known(value) => Some(value.get()),
            Value::Zero => Some(T::ZERO),
            _ => None,
        }
    }

    pub fn is_absent(&self) -> bool {
        self.measured().is_none()
    }

    pub fn is_zero(&self) -> bool {
        self.exact().is_some_and(|value| value.is_zero())
    }

    pub fn is_nothing(&self) -> bool {
        self.measured().is_some_and(|value| value.is_zero())
    }

    pub fn is_below_zero(&self) -> bool {
        self.measured().is_some_and(|value| value < T::ZERO)
    }

    pub fn reason(&self) -> Option<&Reason> {
        match self {
            Value::Known(_) | Value::Zero => None,
            Value::Partial { reason, .. }
            | Value::NotRecorded(reason)
            | Value::NotApplicable(reason)
            | Value::Pending(reason) => Some(reason),
        }
    }

    pub fn reading(&self) -> Result<T, Absent> {
        match self {
            Value::Known(value) => Ok(value.get()),
            Value::Zero => Ok(T::ZERO),
            Value::Partial { value, .. } => Ok(*value),
            Value::Pending(reason) => Err(Absent::Pending(reason.clone())),
            Value::NotRecorded(reason) => Err(Absent::NotRecorded(reason.clone())),
            Value::NotApplicable(reason) => Err(Absent::NotApplicable(reason.clone())),
        }
    }

    fn bound_of(&self) -> Option<(Bound, &Reason)> {
        match self {
            Value::Partial { bound, reason, .. } => Some((*bound, reason)),
            _ => None,
        }
    }

    pub fn compare(&self, other: &Value<T>, direction: Direction) -> Ordering {
        match (self.measured(), other.measured()) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => directed(a.cmp(&b), direction),
        }
    }

    pub fn max_of<'a>(values: impl IntoIterator<Item = &'a Value<T>>) -> Option<Value<T>>
    where
        T: 'a,
    {
        extreme(values, Ordering::Greater)
    }

    pub fn min_of<'a>(values: impl IntoIterator<Item = &'a Value<T>>) -> Option<Value<T>>
    where
        T: 'a,
    {
        extreme(values, Ordering::Less)
    }
}

fn directed(order: Ordering, direction: Direction) -> Ordering {
    match direction {
        Direction::Ascending => order,
        Direction::Descending => order.reverse(),
    }
}

impl<T: Scalar> From<Missing> for Value<T> {
    fn from(missing: Missing) -> Self {
        match missing {
            Missing::NotRecorded(reason) => Value::NotRecorded(reason),
            Missing::NotApplicable(reason) => Value::NotApplicable(reason),
        }
    }
}

fn both<T: Scalar>(a: &Value<T>, b: &Value<T>) -> Result<(T, T), Absent> {
    match (a.reading(), b.reading()) {
        (Ok(x), Ok(y)) => Ok((x, y)),
        (Err(absent), Ok(_)) | (Ok(_), Err(absent)) => Err(absent),
        (Err(x), Err(y)) => Err(x.worse(y)),
    }
}

#[derive(Default)]
struct Gaps {
    missing: Option<Reason>,
    partial: Option<Reason>,
    at_least: Option<Reason>,
    absent: Option<Absent>,
}

impl Gaps {
    fn note<T: Scalar>(&mut self, value: &Value<T>) -> Result<T, Option<Reason>> {
        match value.reading() {
            Ok(measured) => {
                if let Value::Partial { bound, reason, .. } = value {
                    let slot = match bound {
                        Bound::Partial => &mut self.partial,
                        Bound::AtLeast => &mut self.at_least,
                    };
                    slot.get_or_insert_with(|| reason.clone());
                }
                Ok(measured)
            }
            Err(Absent::Pending(reason)) => Err(Some(reason)),
            Err(absent) => {
                if let Absent::NotRecorded(reason) = &absent {
                    self.missing.get_or_insert_with(|| reason.clone());
                }
                self.absent = Some(match self.absent.take() {
                    Some(first) => first.worse(absent),
                    None => absent,
                });
                Err(None)
            }
        }
    }

    fn finish<T: Scalar>(self, value: T, lower_bound_allowed: bool) -> Value<T> {
        match (self.missing.or(self.partial), self.at_least) {
            (None, None) => Value::known(value),
            (None, Some(reason)) if lower_bound_allowed => {
                Value::partial(value, reason, Bound::AtLeast)
            }
            (Some(reason), _) | (None, Some(reason)) => {
                Value::partial(value, reason, Bound::Partial)
            }
        }
    }
}

fn extreme<'a, T: Scalar + 'a>(
    values: impl IntoIterator<Item = &'a Value<T>>,
    wanted: Ordering,
) -> Option<Value<T>> {
    let mut gaps = Gaps::default();
    let mut best: Option<T> = None;
    let mut any = false;
    for value in values {
        any = true;
        match gaps.note(value) {
            Ok(measured) => {
                best = Some(match best {
                    Some(current) if current.cmp(&measured) != wanted.reverse() => current,
                    _ => measured,
                });
            }
            Err(Some(pending)) => return Some(Value::Pending(pending)),
            Err(None) => {}
        }
    }
    match best {
        Some(best) => Some(gaps.finish(best, wanted == Ordering::Greater)),
        None if any => gaps.absent.map(Value::from),
        None => None,
    }
}

impl Value<Fixed> {
    pub fn from_integer_text(
        raw: Option<&str>,
        missing: Missing,
        partial: Option<(Reason, Bound)>,
    ) -> Result<Value, ValueError> {
        let raw = match raw {
            Some(text) => {
                let digits = text.strip_prefix('-').unwrap_or(text);
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(ValueError::Number(NumberError::NotADecimal));
                }
                Some(Fixed::parse(text)?)
            }
            None => None,
        };
        Ok(Value::from_option(raw, missing, partial))
    }

    pub fn sum<'a>(values: impl IntoIterator<Item = &'a Value>) -> Result<Value, Overflow> {
        let mut gaps = Gaps::default();
        let mut total: Option<Fixed> = None;
        for value in values {
            match gaps.note(value) {
                Ok(addend) => total = Some(total.unwrap_or(Fixed::ZERO).checked_add(addend)?),
                Err(Some(pending)) => return Ok(Value::Pending(pending)),
                Err(None) => {}
            }
        }
        Ok(match total {
            Some(total) => gaps.finish(total, true),
            None => match gaps.absent {
                Some(absent) => absent.into(),
                None => Value::Zero,
            },
        })
    }

    pub fn difference(&self, other: &Value) -> Result<Value, Overflow> {
        let (a, b) = match both(self, other) {
            Ok(pair) => pair,
            Err(absent) => return Ok(absent.into()),
        };
        let value = a.checked_sub(b)?;
        Ok(match (self.bound_of(), other.bound_of()) {
            (None, None) => Value::known(value),
            (Some((Bound::AtLeast, reason)), None) => {
                Value::partial(value, reason.clone(), Bound::AtLeast)
            }
            (Some((_, reason)), _) | (None, Some((_, reason))) => {
                Value::partial(value, reason.clone(), Bound::Partial)
            }
        })
    }

    pub fn ratio(&self, denominator: &Value) -> Result<Value<Ratio>, Overflow> {
        divide(self, denominator, NOTHING_TO_DIVIDE_BY)
    }

    pub fn share(&self, whole: &Value) -> Result<Value<Ratio>, Overflow> {
        divide(self, whole, TOTAL_IS_ZERO)
    }

    pub fn largest_magnitude<'a>(
        values: impl IntoIterator<Item = &'a Value>,
    ) -> Result<Option<Fixed>, Overflow> {
        let mut largest: Option<Fixed> = None;
        for value in values {
            if let Some(measured) = value.measured() {
                let magnitude = measured.abs()?;
                largest = Some(largest.map_or(magnitude, |current| current.max(magnitude)));
            }
        }
        Ok(largest)
    }
}

fn divide(
    numerator: &Value,
    denominator: &Value,
    zero_reason: &'static str,
) -> Result<Value<Ratio>, Overflow> {
    let (top, bottom) = match both(numerator, denominator) {
        Ok(pair) => pair,
        Err(absent) => return Ok(absent.into()),
    };
    if bottom.is_zero() {
        return Ok(match denominator.bound_of() {
            Some((_, reason)) => Value::NotRecorded(reason.clone()),
            None => Value::NotApplicable(fixed_reason(zero_reason)),
        });
    }
    let Some(ratio) = Ratio::of(top, bottom)? else {
        return Ok(Value::NotApplicable(fixed_reason(zero_reason)));
    };
    Ok(match (numerator.bound_of(), denominator.bound_of()) {
        (None, None) => Value::known(ratio),
        (Some((Bound::AtLeast, reason)), None) if !bottom.is_negative() => {
            Value::partial(ratio, reason.clone(), Bound::AtLeast)
        }
        (Some((_, reason)), _) | (None, Some((_, reason))) => {
            Value::partial(ratio, reason.clone(), Bound::Partial)
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TextValue {
    Known(Text),
    Partial {
        text: Text,
        reason: Reason,
        bound: Bound,
    },
    NotRecorded(Reason),
    NotApplicable(Reason),
    Pending(Reason),
}

impl TextValue {
    pub fn relabelled(&self, shown: String) -> TextValue {
        let Ok(text) = Text::new(shown) else { return self.clone() };
        match self {
            TextValue::Known(_) => TextValue::Known(text),
            TextValue::Partial { reason, bound, .. } => TextValue::Partial { text, reason: reason.clone(), bound: *bound },
            other => other.clone(),
        }
    }

    pub fn same_storage(&self, other: &TextValue) -> bool {
        match (self, other) {
            (TextValue::Known(a), TextValue::Known(b)) => Arc::ptr_eq(&a.0, &b.0),
            (TextValue::Partial { text: a, reason: r, bound: x }, TextValue::Partial { text: b, reason: s, bound: y }) => {
                Arc::ptr_eq(&a.0, &b.0) && r.same_storage(s) && x == y
            }
            (TextValue::NotRecorded(a), TextValue::NotRecorded(b))
            | (TextValue::NotApplicable(a), TextValue::NotApplicable(b))
            | (TextValue::Pending(a), TextValue::Pending(b)) => a.same_storage(b),
            _ => false,
        }
    }

    pub fn from_option(raw: Option<&str>, reason: Reason) -> TextValue {
        match raw.and_then(|text| Text::new(text).ok()) {
            Some(text) => TextValue::Known(text),
            None => TextValue::NotRecorded(reason),
        }
    }

    pub fn text(&self) -> Option<&Text> {
        match self {
            TextValue::Known(text) | TextValue::Partial { text, .. } => Some(text),
            _ => None,
        }
    }

    pub fn compare(&self, other: &TextValue, direction: Direction) -> Ordering {
        match (self.text(), other.text()) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) if a == b => Ordering::Equal,
            (Some(a), Some(b)) => directed(natural_cmp(a.as_str(), b.as_str()), direction),
        }
    }
}

pub fn compare_tie<K: Ord>(name_a: &str, key_a: &K, name_b: &str, key_b: &K) -> Ordering {
    let by_name = match (name_a.is_empty(), name_b.is_empty()) {
        _ if name_a == name_b => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        _ => natural_cmp(name_a, name_b),
    };
    by_name.then_with(|| key_a.cmp(key_b))
}

pub fn ranks_zero<'a, T: Scalar + 'a>(direction: Direction, values: impl IntoIterator<Item = &'a Value<T>>) -> bool {
    direction != Direction::Descending || values.into_iter().any(|value| value.is_below_zero())
}

pub fn holds_place<'a, T: Scalar + 'a>(shown: impl IntoIterator<Item = &'a Value<T>>) -> bool {
    shown.into_iter().any(|value| !value.is_nothing())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place<T: Scalar = Fixed> {
    Holds,
    Nothing(Value<T>),
}

impl<T: Scalar> Place<T> {
    pub fn of<'a>(shown: impl IntoIterator<Item = &'a Value<T>>) -> Place<T>
    where
        T: 'a,
    {
        let mut said: Option<&Value<T>> = None;
        for value in shown {
            if !value.is_nothing() {
                return Place::Holds;
            }
            if said.is_none_or(|s| s.reason().is_none()) {
                said = Some(value);
            }
        }
        Place::Nothing(said.cloned().unwrap_or(Value::Zero))
    }
}

pub fn keep_places<P, T: Scalar>(rows: &mut Vec<P>, own: &str, followed: impl Fn(&P) -> bool, place: impl Fn(&P) -> Place<T>) -> Option<crate::body::Empty> {
    let mut dropped: Vec<Value<T>> = Vec::new();
    let mut held = false;
    rows.retain(|row| match place(row) {
        Place::Holds => {
            held = true;
            true
        }
        Place::Nothing(value) => {
            let keep = followed(row);
            dropped.push(value);
            keep
        }
    });
    if held || dropped.is_empty() {
        return None;
    }
    rows.clear();
    Some(crate::body::nothing(own, &dropped))
}

pub fn compare_rows<T: Scalar, K: Ord>(
    a: (&Value<T>, &str, &K),
    b: (&Value<T>, &str, &K),
    direction: Direction,
) -> Ordering {
    compare_shown((std::iter::once(a.0), a.1, a.2), (std::iter::once(b.0), b.1, b.2), direction)
}

pub fn compare_shown<'a, T: Scalar + 'a, K: Ord>(
    a: (impl IntoIterator<Item = &'a Value<T>>, &str, &K),
    b: (impl IntoIterator<Item = &'a Value<T>>, &str, &K),
    direction: Direction,
) -> Ordering {
    a.0.into_iter()
        .zip(b.0)
        .map(|(x, y)| x.compare(y, direction))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
        .then_with(|| compare_tie(a.1, a.2, b.1, b.2))
}

enum Run<'a> {
    Digits(&'a str),
    Text(&'a str),
}

fn runs(text: &str) -> impl Iterator<Item = Run<'_>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let digits = first.is_ascii_digit();
        let end = rest
            .char_indices()
            .find(|(_, c)| c.is_ascii_digit() != digits)
            .map_or(rest.len(), |(at, _)| at);
        let (run, tail) = rest.split_at(end);
        rest = tail;
        Some(if digits {
            Run::Digits(run)
        } else {
            Run::Text(run)
        })
    })
}

fn primary(a: &str, b: &str) -> Ordering {
    let mut left = runs(a);
    let mut right = runs(b);
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(Run::Digits(x)), Some(Run::Digits(y))) => {
                let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(Run::Digits(_)), Some(Run::Text(_))) => return Ordering::Less,
            (Some(Run::Text(_)), Some(Run::Digits(_))) => return Ordering::Greater,
            (Some(Run::Text(x)), Some(Run::Text(y))) => {
                let order = x
                    .chars()
                    .flat_map(char::to_lowercase)
                    .cmp(y.chars().flat_map(char::to_lowercase));
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    primary(a, b)
        .then_with(|| {
            a.chars()
                .map(|c| !c.is_lowercase())
                .cmp(b.chars().map(|c| !c.is_lowercase()))
        })
        .then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests;
