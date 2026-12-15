use widget_data::format::{FormatOptions, MAX_DISPLAY_DECIMALS, RationalOptions, format_compact, format_rational_nearest, format_text};
use widget_data::{Bound, Format, Formatted, TextValue, Value};

pub const MISSING: &str = widget_data::missing::BLANK_VALUE;
pub const DETAILS: &str = "Details";
pub const TOTAL: &str = "Total";
pub const UNSUMMED: &str = "The figures left after hiding parts could not be summed.";
pub use widget_data::legend_toggle::{FEWER, MORE};
pub const SHARE_OF_TOTAL: &str = "Share Of Total";
pub const SHARE_OF: &str = "Share Of";
pub const TOO_MANY_FOR_RING: &str = "Too many small parts to show as a ring at this size.";
pub const TOO_MANY_FOR_MOSAIC: &str = "Too many small parts to show as a mosaic at this size.";

pub fn name_of(t: &TextValue) -> Formatted {
    let f = format_text(t, &FormatOptions { figure: Some("Name"), ..FormatOptions::default() });
    match t {
        TextValue::NotRecorded(_) | TextValue::NotApplicable(_) => Formatted { drawn: MISSING.to_owned(), unabbreviated: MISSING.to_owned(), ..f },
        _ => f,
    }
}

pub fn share_text(share: f64) -> String {
    widget_data::format::format_part_share(share)
}

pub fn ratio(value: &Value, total: &Value, unit: Option<&str>) -> Option<String> {
    if total.is_below_zero() {
        return None;
    }
    let ratio = value.ratio(total).ok()?.measured()?;
    let options = RationalOptions { max_decimals: MAX_DISPLAY_DECIMALS, unit, ..RationalOptions::default() };
    format_rational_nearest(ratio.numerator(), ratio.denominator(), options).ok()
}

pub fn figure(v: &Value, format: &Format, compact: bool) -> Formatted {
    let full = widget_data::fact::printed(v, format);
    if !compact || full.look.is_missing() {
        return full;
    }
    match v.measured().and_then(|f| format_compact(f, format).ok()) {
        Some(c) if c.compacted && at_least(v) => Formatted { drawn: format!("{}{}", c.text, widget_data::format::AT_LEAST), ..full },
        Some(c) if c.compacted => Formatted { drawn: c.text, ..full },
        _ => full,
    }
}

pub fn lower(v: &Value) -> Option<&str> {
    match v {
        Value::Partial { reason, .. } => Some(reason.as_str()),
        _ => None,
    }
}

pub fn at_least(v: &Value) -> bool {
    matches!(v, Value::Partial { bound: Bound::AtLeast, .. })
}

pub fn missing_reason(v: &Value) -> Option<&str> {
    match v {
        Value::NotRecorded(r) | Value::NotApplicable(r) | Value::Pending(r) => Some(r.as_str()),
        _ => None,
    }
}

pub fn measure_words(measure: Option<&str>, verb: &str) -> String {
    measure.map_or_else(|| verb.to_owned(), |m| format!("{m} {verb}"))
}

pub struct NameFigure {
    pub drawn: String,
    pub spoken: String,
}

#[cfg(test)]
mod tests {
    use widget_data::{Bound, Fixed, Format, Reason, Value};

    #[test]
    fn a_compact_lower_bound_keeps_its_plus_and_says_it_in_words() {
        let bounded = Value::partial(Fixed::integer(1_200), Reason::new("Two days unread").unwrap(), Bound::AtLeast);
        let f = super::figure(&bounded, &Format::Integer, true);
        assert_eq!((f.drawn.as_str(), f.spoken.as_str()), ("1.2K+", "1,200 or more"));
        let part = Value::partial(Fixed::integer(1_200), Reason::new("Two days unread").unwrap(), Bound::Partial);
        assert_eq!(super::figure(&part, &Format::Integer, true).drawn, "1.2K", "a figure read in part stays plain");
    }
}
