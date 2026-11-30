use scene_marks::Rect;

use crate::format::{Formatted, Look};
use crate::model::Paint;

pub const EXACT_VALUE: &str = "Exact value";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tone {
    #[default]
    Default,
    Positive,
    Negative,
    Muted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TipValue {
    Exact(String),
    Partial { exact: String, reason: String },
    AtLeast { exact: String, reason: String },
    NotRecorded(String),
    NotApplicable(String),
    Pending(String),
    Text(String),
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        let reason = || formatted.reason.as_ref().map(|r| r.as_str().to_owned()).unwrap_or_default();
        match formatted.look {
            Look::Figure | Look::Zero => TipValue::Exact(formatted.exact.clone()),
            Look::Partial => TipValue::Partial { exact: formatted.exact.clone(), reason: reason() },
            Look::AtLeast => TipValue::AtLeast { exact: formatted.exact.clone(), reason: reason() },
            Look::NotRecorded | Look::GameWindowMissing => TipValue::NotRecorded(reason()),
            Look::NotApplicable => TipValue::NotApplicable(reason()),
            Look::Pending => TipValue::Pending(reason()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TipRow {
    pub label: String,
    pub value: TipValue,
    pub swatch: Option<Paint>,
    pub tone: Tone,
    pub hour: Option<i32>,
    pub indent: bool,
    pub divider: bool,
    pub strong: bool,
}

impl TipRow {
    pub fn new(label: impl Into<String>, value: TipValue) -> Self {
        Self { label: label.into(), value, swatch: None, tone: Tone::Default, hour: None, indent: false, divider: false, strong: false }
    }

    pub fn at(self, hour: i32) -> Self {
        Self { hour: Some(hour), ..self }
    }

    pub fn swatch(self, swatch: Paint) -> Self {
        Self { swatch: Some(swatch), ..self }
    }

    pub fn tone(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    pub title: String,
    pub hour: Option<i32>,
    pub rows: Vec<TipRow>,
    pub note: Option<String>,
    pub anchor: Rect,
}
