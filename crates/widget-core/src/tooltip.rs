use scene_marks::Rect;

use crate::art::Art;
use crate::format::{Formatted, Look};
use crate::model::Paint;

pub const EXACT_VALUE: &str = "Exact value";
pub const PINNED: &str = "Pinned";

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
    Figure(String),
    Partial { figure: String, reason: String },
    AtLeast { figure: String, reason: String },
    NotRecorded(String),
    NotApplicable(String),
    Pending(String),
    Text(String),
}

pub fn figure(formatted: &Formatted) -> &str {
    let unsigned = formatted.exact.trim_start_matches(['+', crate::format::MINUS]);
    let (top, rest) = unsigned.split_once('/').unwrap_or(("", ""));
    let bottom = rest.trim_end_matches(|c: char| !c.is_ascii_digit());
    let rational = !top.is_empty() && !bottom.is_empty() && top.bytes().all(|b| b.is_ascii_digit()) && bottom.bytes().all(|b| b.is_ascii_digit());
    if rational { &formatted.drawn } else { &formatted.exact }
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        let reason = || formatted.reason.as_ref().map(|r| r.as_str().to_owned()).unwrap_or_default();
        let shown = || figure(formatted).to_owned();
        match formatted.look {
            Look::Figure | Look::Zero => TipValue::Figure(shown()),
            Look::Partial => TipValue::Partial { figure: shown(), reason: reason() },
            Look::AtLeast => TipValue::AtLeast { figure: shown(), reason: reason() },
            Look::NotRecorded | Look::GameWindowMissing => TipValue::NotRecorded(reason()),
            Look::NotApplicable => TipValue::NotApplicable(reason()),
            Look::Pending => TipValue::Pending(reason()),
        }
    }

    pub fn unit(self, unit: Option<&str>) -> TipValue {
        let Some(unit) = unit.filter(|u| !u.is_empty()) else { return self };
        match self {
            TipValue::Figure(f) => TipValue::Figure(format!("{f} {unit}")),
            TipValue::Partial { figure, reason } => TipValue::Partial { figure: format!("{figure} {unit}"), reason },
            TipValue::AtLeast { figure, reason } => TipValue::AtLeast { figure: format!("{figure} {unit}"), reason },
            other => other,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TipRow {
    pub label: String,
    pub value: TipValue,
    pub swatch: Option<Paint>,
    pub art: Option<Art>,
    pub tone: Tone,
    pub hour: Option<i32>,
    pub indent: bool,
    pub divider: bool,
    pub strong: bool,
}

impl TipRow {
    pub fn new(label: impl Into<String>, value: TipValue) -> Self {
        Self { label: label.into(), value, swatch: None, art: None, tone: Tone::Default, hour: None, indent: false, divider: false, strong: false }
    }

    pub fn at(self, hour: i32) -> Self {
        Self { hour: Some(hour), ..self }
    }

    pub fn swatch(self, swatch: Paint) -> Self {
        Self { swatch: Some(swatch), ..self }
    }

    pub fn art(self, art: Option<Art>) -> Self {
        Self { art, ..self }
    }

    pub fn tone(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }

    pub fn strong(self) -> Self {
        Self { strong: true, ..self }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    pub title: String,
    pub art: Option<Art>,
    pub hour: Option<i32>,
    pub pinned: bool,
    pub rows: Vec<TipRow>,
    pub note: Option<String>,
    pub anchor: Rect,
}

impl Tooltip {
    pub fn new(title: impl Into<String>, hour: Option<i32>, rows: Vec<TipRow>, anchor: Rect) -> Self {
        Self { title: title.into(), art: None, hour, pinned: false, rows, note: None, anchor }
    }

    pub fn art(self, art: Option<Art>) -> Self {
        Self { art, ..self }
    }

    pub fn note(self, note: Option<String>) -> Self {
        Self { note, ..self }
    }

    pub fn row_hour(&self, row: &TipRow) -> Option<i32> {
        row.hour.filter(|&h| self.hour != Some(h))
    }
}

#[cfg(test)]
mod tests {
    use super::{TipRow, TipValue, Tooltip};
    use crate::fact::Share;
    use crate::fixed::Fixed;
    use crate::value::Value;
    use scene_marks::Rect;

    #[test]
    fn a_tooltip_figure_is_exact_and_a_share_without_a_finite_decimal_reads_as_the_widget_prints_it() {
        let share = |part: i128, whole: i128| TipValue::of(Share::of(&Value::known(Fixed::integer(part)), &Value::known(Fixed::integer(whole))).text());
        assert_eq!(share(1, 8), TipValue::Figure("12.5%".into()), "an eighth is exact");
        let third = Share::of(&Value::known(Fixed::integer(1)), &Value::known(Fixed::integer(3)));
        assert!(third.text().exact.contains('/'), "a third has no finite decimal: {}", third.text().exact);
        assert_eq!(share(1, 3), TipValue::Figure(third.text().drawn.clone()), "so the tooltip reads it as the widget does");
        let precise = crate::fact::printed(&Value::known(Fixed::new(172_468, 4).unwrap()), &crate::Format::Decimal1);
        assert_eq!(TipValue::of(&precise), TipValue::Figure("17.2468".into()), "a figure the widget rounds keeps every recorded digit");
    }

    #[test]
    fn a_row_names_its_own_hour_only_where_it_differs_from_the_heading() {
        let tip = Tooltip::new("Factories", Some(100), vec![TipRow::new("Ardenia", TipValue::Figure("133".into())).at(100), TipRow::new("Borvia", TipValue::Figure("92".into())).at(64), TipRow::new("Calder", TipValue::Figure("52".into()))], Rect::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(tip.rows.iter().map(|r| tip.row_hour(r)).collect::<Vec<_>>(), [None, Some(64), None]);
        let undated = Tooltip { hour: None, ..tip };
        assert_eq!(undated.rows.iter().map(|r| undated.row_hour(r)).collect::<Vec<_>>(), [Some(100), Some(64), None]);
    }
}
