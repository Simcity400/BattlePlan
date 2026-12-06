use widget_core::format::{FormatOptions, format_compact, format_text};
use widget_core::{Bound, Format, Formatted, TextValue, Value};

pub const NOT_RECORDED: &str = "Not Recorded";
pub const NOT_RECORDED_HOUR: &str = "Not recorded at this hour.";
pub const DETAILS: &str = "Details";
pub const TOTAL: &str = "Total";
pub const MORE: &str = "More";
pub const CLICK: &str = "Click For Its Parts";
pub const SHARE_OF_TOTAL: &str = "Share Of Total";
pub const SHARE_OF: &str = "Share Of";

pub fn name_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

pub fn share_text(share: f64) -> String {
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

pub fn figure(v: &Value, format: &Format, compact: bool) -> Formatted {
    let full = widget_core::fact::printed(v, format);
    if !compact || full.look.is_missing() {
        return full;
    }
    match v.measured().and_then(|f| format_compact(f, format).ok()) {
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

pub fn partial_name(t: &TextValue) -> Option<&str> {
    match t {
        TextValue::Partial { reason, .. } => Some(reason.as_str()),
        _ => None,
    }
}

pub fn total_words(unit: Option<&str>, verb: &str, verbose: bool) -> String {
    match (unit, verbose) {
        (Some(u), true) => format!("{u} {verb}"),
        (Some(u), false) => u.to_owned(),
        (None, true) => verb.to_owned(),
        (None, false) => String::new(),
    }
}

pub struct NameFigure {
    pub drawn: String,
}
