use std::borrow::Cow;
use std::cell::OnceCell;
use std::sync::Arc;

use crate::fixed::{Fixed, Ratio};
use crate::format::{FormatOptions, Formatted, Look, NOT_APPLICABLE_LABEL, format_share_value, format_value};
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
    Partial,
    AtLeast,
    Missing,
    Withheld,
}

impl Shown {
    pub fn of(look: Look) -> Shown {
        match look {
            Look::Figure | Look::Zero => Shown::Exact,
            Look::Partial => Shown::Partial,
            Look::AtLeast => Shown::AtLeast,
            Look::NotApplicable => Shown::Withheld,
            Look::NotRecorded | Look::GameWindowMissing | Look::Pending => Shown::Missing,
        }
    }
}

pub const UNSHARED: &str = "This share cannot be worked out from the recorded figures.";

fn unprintable(error: impl std::fmt::Display) -> Formatted {
    let reason = Reason::new(format!("This figure cannot be printed: {error}.")).expect("a non-empty reason");
    Formatted { look: Look::NotApplicable, drawn: NOT_APPLICABLE_LABEL.to_owned(), exact: NOT_APPLICABLE_LABEL.to_owned(), spoken: reason.as_str().to_owned(), reason: Some(reason) }
}

pub fn printed(value: &Value, format: &Format) -> Formatted {
    format_value(value, format, &FormatOptions::default()).unwrap_or_else(unprintable)
}

pub struct Fact<'a> {
    pub label: &'a str,
    value: Cow<'a, Value>,
    format: &'a Format,
    text: OnceCell<Formatted>,
}

impl<'a> Fact<'a> {
    pub fn new(label: &'a str, value: Cow<'a, Value>, format: &'a Format) -> Self {
        Fact { label, value, format, text: OnceCell::new() }
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn format(&self) -> &'a Format {
        self.format
    }

    pub fn text(&self) -> &Formatted {
        self.text.get_or_init(|| printed(&self.value, self.format))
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
        assert_eq!(given.text().look, Look::Partial);
        assert_eq!(given.text().reason.as_ref().map(Reason::as_str), Some("Some battles unread"));
        assert!(given.fraction().is_some_and(|f| (f - 1.0 / 3.0).abs() < 1e-12));
        let worked = Share::of(&Value::known(Fixed::integer(1)), &Value::known(Fixed::integer(3)));
        assert_eq!(Share::new(worked.value.clone()).text(), worked.text());
        let withheld = Share::new(Value::NotApplicable(Reason::new(UNSHARED).unwrap()));
        assert_eq!((withheld.text().look, withheld.fraction()), (Look::NotApplicable, None));
    }
}
