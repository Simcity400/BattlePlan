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

pub const UNSHARED: &str = "This share cannot be worked out from the recorded figures.";

fn unprintable(error: impl std::fmt::Display) -> Formatted {
    let reason = Reason::new(format!("This figure cannot be printed: {error}.")).expect("a non-empty reason");
    Formatted { look: Look::NotApplicable, drawn: BLANK_VALUE.to_owned(), unabbreviated: BLANK_VALUE.to_owned(), exact: BLANK_VALUE.to_owned(), spoken: BLANK_VALUE.to_owned(), reason: Some(reason) }
}

pub fn printed(value: &Value, format: &Format) -> Formatted {
    format_value(value, format, &FormatOptions::default()).unwrap_or_else(unprintable)
}

pub fn to_magnitude(value: &Value, format: &Format) -> Format {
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
    let _ = word;
    Formatted { look: Look::NotApplicable, drawn: BLANK_VALUE.to_owned(), unabbreviated: BLANK_VALUE.to_owned(), exact: BLANK_VALUE.to_owned(), spoken: BLANK_VALUE.to_owned(), reason: f.reason.clone() }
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

#[cfg(test)]
mod tests {
    use super::{Share, UNSHARED};
    use crate::fixed::{Fixed, Ratio};
    use crate::format::Look;
    use crate::value::{Bound, Reason, Value};

    #[test]
    fn a_share_holds_a_ratio_given_to_it_with_its_state() {
        let third = Ratio::of(Fixed::integer(1), Fixed::integer(3)).unwrap().unwrap();
        let given = Share::new(Value::partial(third, Reason::new("Some battles unread").unwrap(), Bound::Partial));
        assert_eq!(given.text().look, Look::Figure);
        assert_eq!(given.text().reason.as_ref().map(Reason::as_str), Some("Some battles unread"));
        assert!(given.fraction().is_some_and(|f| (f - 1.0 / 3.0).abs() < 1e-12));
        let worked = Share::of(&Value::known(Fixed::integer(1)), &Value::known(Fixed::integer(3)));
        assert_eq!(Share::new(worked.value.clone()).text(), worked.text());
        let withheld = Share::new(Value::NotApplicable(Reason::new(UNSHARED).unwrap()));
        assert_eq!((withheld.text().look, withheld.fraction()), (Look::NotApplicable, None));
    }
}

#[cfg(test)]
mod magnitude_tests {
    use super::*;
    use crate::format::NumberFormat;

    #[test]
    fn a_decimal_figure_prints_whole_from_ten_and_to_one_decimal_below_never_its_recorded_digits() {
        let ic = Format::Number(NumberFormat::new(5).unit("IC"));
        let shown = |raw: i64| printed_to_magnitude(&Value::known(Fixed::from_i64(raw, 5).unwrap()), &ic).drawn;
        assert_eq!(shown(43_746_376), "437 IC", "437.46376 IC is whole IC");
        assert_eq!(shown(547_000), "5.4 IC", "5.47 IC keeps one decimal below ten, cut as the shared formatter cuts");
        assert_eq!(shown(1_617_817_400), "16,178 IC", "separators stay");
        assert_eq!((shown(999_999), shown(1_050_000)), ("9.9 IC".to_owned(), "10 IC".to_owned()), "one decimal up to the last figure below ten, whole from ten");
        let whole = Format::Number(NumberFormat::new(0));
        assert_eq!(to_magnitude(&Value::known(Fixed::from(7_i64)), &whole), whole, "a whole format is left as it is");
        assert_eq!(to_magnitude(&Value::NotRecorded(crate::value::Reason::new("unread").unwrap()), &ic), ic, "a missing figure keeps its format");
    }
}
