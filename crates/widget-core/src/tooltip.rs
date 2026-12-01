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

fn rational(exact: &str) -> bool {
    let unsigned = exact.trim_start_matches(['+', crate::format::MINUS]);
    let (top, rest) = unsigned.split_once('/').unwrap_or(("", ""));
    let bottom = rest.trim_end_matches(|c: char| !c.is_ascii_digit());
    !top.is_empty() && !bottom.is_empty() && top.bytes().all(|b| b.is_ascii_digit()) && bottom.bytes().all(|b| b.is_ascii_digit())
}

pub fn exact_of(formatted: &Formatted) -> Option<&str> {
    let figure = matches!(formatted.look, Look::Figure | Look::Zero | Look::Partial | Look::AtLeast);
    (figure && formatted.exact != formatted.drawn && !rational(&formatted.exact)).then_some(formatted.exact.as_str())
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        let reason = || formatted.reason.as_ref().map(|r| r.as_str().to_owned()).unwrap_or_default();
        let shown = || formatted.drawn.clone();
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
    pub exact: Option<String>,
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
        Self { label: label.into(), value, exact: None, swatch: None, art: None, tone: Tone::Default, hour: None, indent: false, divider: false, strong: false }
    }

    pub fn of(label: impl Into<String>, formatted: &Formatted) -> Self {
        Self { exact: exact_of(formatted).map(str::to_owned), ..Self::new(label, TipValue::of(formatted)) }
    }

    pub fn unit(self, unit: Option<&str>) -> Self {
        let suffix = unit.filter(|u| !u.is_empty()).map(|u| format!(" {u}")).unwrap_or_default();
        Self { value: self.value.unit(unit), exact: self.exact.map(|e| e + &suffix), ..self }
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

    pub fn lines(&self) -> Vec<TipRow> {
        self.rows
            .iter()
            .flat_map(|row| {
                let exact = row.exact.as_ref().map(|e| TipRow { indent: true, ..TipRow::new(EXACT_VALUE, TipValue::Figure(e.clone())) });
                std::iter::once(TipRow { exact: None, ..row.clone() }).chain(exact)
            })
            .collect()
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
    fn a_figure_prints_as_its_widget_does_and_keeps_an_exact_row_only_where_the_two_differ() {
        let share = |part: i128, whole: i128| Share::of(&Value::known(Fixed::integer(part)), &Value::known(Fixed::integer(whole)));
        let eighth = share(1, 8);
        let row = TipRow::of("Alpha", eighth.text());
        assert_eq!((row.value, row.exact.as_deref()), (TipValue::Figure(eighth.text().drawn.clone()), Some("12.5%")), "an eighth prints in the widget's digits and keeps 12.5% exactly");
        let third = share(1, 3);
        assert!(third.text().exact.contains('/'), "a third has no finite decimal: {}", third.text().exact);
        assert_eq!(TipRow::of("Beta", third.text()).exact, None, "so it has no exact row; speech and the copy keep the ratio");
        let precise = crate::fact::printed(&Value::known(Fixed::new(172_468, 4).unwrap()), &crate::Format::Decimal1);
        let row = TipRow::of("Gamma", &precise).unit(Some("PP"));
        assert_eq!((row.value, row.exact.as_deref()), (TipValue::Figure("17.2 PP".into()), Some("17.2468 PP")), "a rounded figure keeps every recorded digit in its exact row");
        let whole = crate::fact::printed(&Value::known(Fixed::integer(52)), &crate::Format::Integer);
        assert_eq!(TipRow::of("Delta", &whole).exact, None, "a figure printed exactly claims no exact row");
        let tip = Tooltip::new("t", None, vec![TipRow::of("Gamma", &precise), TipRow::of("Delta", &whole)], Rect::new(0.0, 0.0, 1.0, 1.0));
        let lines: Vec<(String, TipValue)> = tip.lines().into_iter().map(|r| (r.label, r.value)).collect();
        assert_eq!(lines, [("Gamma".to_owned(), TipValue::Figure("17.2".into())), (super::EXACT_VALUE.to_owned(), TipValue::Figure("17.2468".into())), ("Delta".to_owned(), TipValue::Figure("52".into()))], "the exact row sits under its own row");
    }

    #[test]
    fn a_row_names_its_own_hour_only_where_it_differs_from_the_heading() {
        let tip = Tooltip::new("Factories", Some(100), vec![TipRow::new("Ardenia", TipValue::Figure("133".into())).at(100), TipRow::new("Borvia", TipValue::Figure("92".into())).at(64), TipRow::new("Calder", TipValue::Figure("52".into()))], Rect::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(tip.rows.iter().map(|r| tip.row_hour(r)).collect::<Vec<_>>(), [None, Some(64), None]);
        let undated = Tooltip { hour: None, ..tip };
        assert_eq!(undated.rows.iter().map(|r| undated.row_hour(r)).collect::<Vec<_>>(), [Some(100), Some(64), None]);
    }
}
