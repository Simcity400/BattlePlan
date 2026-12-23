use std::borrow::Cow;
use std::cell::OnceCell;
use std::sync::Arc;

use crate::fixed::{Fixed, Ratio};
use crate::format::{FormatOptions, Formatted, Look, format_share_value, format_value};
use crate::missing::BLANK_VALUE;
use crate::value::{Reason, Value};
use crate::Format;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Drawn {
    pub subject: Arc<str>,
    pub fact: String,
    pub shown: Shown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Shown {
    Exact,
    Missing,
    Withheld,
}

impl Shown {
    pub fn of(look: Look) -> Shown {
        match look {
            Look::Figure | Look::Zero => Shown::Exact,
            Look::NotApplicable => Shown::Withheld,
            Look::NotRecorded | Look::Pending => Shown::Missing,
        }
    }
}

pub(crate) const UNSHARED: &str = "This share cannot be worked out from the recorded figures.";

fn unprintable(error: impl std::fmt::Display) -> Formatted {
    crate::missing::met(&format!("This figure cannot be printed: {error}."), None, None);
    Formatted { look: Look::NotApplicable, drawn: BLANK_VALUE.to_owned(), unabbreviated: BLANK_VALUE.to_owned(), exact: BLANK_VALUE.to_owned(), spoken: BLANK_VALUE.to_owned() }
}

pub fn printed(value: &Value, format: &Format) -> Formatted {
    format_value(value, format, &FormatOptions::default()).unwrap_or_else(unprintable)
}

pub(crate) fn to_magnitude(value: &Value, format: &Format) -> Format {
    match (format, value.measured()) {
        (Format::Number(number), Some(v)) if number.decimals > 0 => {
            let small = v.trunc().unsigned_abs().checked_ilog10().is_none_or(|digits| digits == 0);
            Format::Number(crate::format::NumberFormat { decimals: if small { number.decimals.min(1) } else { 0 }, ..number.clone() })
        }
        _ => format.clone(),
    }
}

pub fn printed_to_magnitude(value: &Value, format: &Format) -> Formatted {
    printed(value, &to_magnitude(value, format))
}

pub struct Fact<'a> {
    pub label: &'a str,
    value: Cow<'a, Value>,
    format: &'a Format,
    scaled: bool,
    word: Option<&'a str>,
    text: OnceCell<Formatted>,
}

pub fn said_as(f: &Formatted, word: &str) -> Formatted {
    let _ = (f, word);
    Formatted { look: Look::NotApplicable, drawn: BLANK_VALUE.to_owned(), unabbreviated: BLANK_VALUE.to_owned(), exact: BLANK_VALUE.to_owned(), spoken: BLANK_VALUE.to_owned() }
}

impl<'a> Fact<'a> {
    pub fn new(label: &'a str, value: Cow<'a, Value>, format: &'a Format) -> Self {
        Fact { label, value, format, scaled: false, word: None, text: OnceCell::new() }
    }

    pub fn worded(self, word: Option<&'a str>) -> Self {
        Fact { word, text: OnceCell::new(), ..self }
    }

    pub fn scaled(self) -> Self {
        Fact { scaled: true, text: OnceCell::new(), ..self }
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn format(&self) -> &'a Format {
        self.format
    }

    pub fn text(&self) -> &Formatted {
        self.text.get_or_init(|| {
            let printed = if self.scaled { printed_to_magnitude(&self.value, self.format) } else { printed(&self.value, self.format) };
            match self.word.filter(|_| matches!(*self.value, Value::NotApplicable(_))) {
                Some(word) => said_as(&printed, word),
                None => printed,
            }
        })
    }

    pub fn amount(&self) -> Option<f64> {
        if self.text().look.is_missing() {
            return None;
        }
        self.value.measured().map(Fixed::approx_f64)
    }
}

pub struct Share {
    value: Value<Ratio>,
    text: OnceCell<Formatted>,
}

impl Share {
    pub fn of(part: &Value, whole: &Value) -> Self {
        let value = part.share(whole).unwrap_or_else(|_| Value::NotApplicable(Reason::new(UNSHARED).expect("a fixed reason")));
        Share::new(value)
    }

    pub fn new(value: Value<Ratio>) -> Self {
        Share { value, text: OnceCell::new() }
    }

    pub fn value(&self) -> &Value<Ratio> {
        &self.value
    }

    pub fn text(&self) -> &Formatted {
        self.text.get_or_init(|| format_share_value(&self.value, &FormatOptions::default()).unwrap_or_else(unprintable))
    }

    pub fn prints_whole(&self) -> bool {
        let text = self.text();
        !text.look.is_missing() && !matches!(self.value, Value::Partial { bound: crate::Bound::AtLeast, .. }) && self.value.measured().is_some_and(|r| crate::format::prints_whole_share(r.numerator(), r.denominator()))
    }

    pub fn fraction(&self) -> Option<f64> {
        if self.text().look.is_missing() {
            return None;
        }
        self.value.measured().map(|r| (r.numerator() as f64 / r.denominator() as f64).clamp(0.0, 1.0))
    }
}
