use scene_marks::{Part, Rect, Unrecorded};

use crate::art::Art;
use crate::format::{Formatted, Look};
use crate::model::Paint;
use crate::value::{NO_VALUE, Reason};

pub const EXACT_VALUE: &str = "";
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
    Partial { figure: String, reason: Reason },
    NotRecorded(Reason),
    NotApplicable(Reason),
    Pending(Reason),
    Text(String),
}

pub fn exact_of(formatted: &Formatted) -> Option<&str> {
    let figure = matches!(formatted.look, Look::Figure | Look::Zero);
    (figure && formatted.unabbreviated != formatted.drawn).then_some(formatted.unabbreviated.as_str())
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        let reason = || formatted.reason.clone().unwrap_or_else(|| Reason::from(NO_VALUE));
        let shown = || formatted.drawn.clone();
        match (formatted.look, &formatted.reason) {
            (Look::Figure | Look::Zero, None) => TipValue::Figure(shown()),
            (Look::Figure | Look::Zero, Some(reason)) => TipValue::Partial { figure: if formatted.at_least { format!("{} {}", crate::format::AT_LEAST, shown()) } else { shown() }, reason: reason.clone() },
            (Look::NotRecorded, _) => TipValue::NotRecorded(reason()),
            (Look::NotApplicable, _) => TipValue::NotApplicable(reason()),
            (Look::Pending, _) => TipValue::Pending(reason()),
        }
    }

    pub fn unit(self, unit: Option<&str>) -> TipValue {
        let Some(unit) = unit.filter(|u| !u.is_empty()) else { return self };
        match self {
            TipValue::Figure(f) => TipValue::Figure(format!("{f} {unit}")),
            TipValue::Partial { figure, reason } => TipValue::Partial { figure: format!("{figure} {unit}"), reason },
            other => other,
        }
    }

    pub fn why(&self) -> Option<Why> {
        let (state, reason) = match self {
            TipValue::Figure(_) | TipValue::Text(_) => return None,
            TipValue::Partial { reason, .. } => (State::Partial, reason),
            TipValue::NotRecorded(reason) => (State::NotRecorded, reason),
            TipValue::NotApplicable(reason) => (State::NotApplicable, reason),
            TipValue::Pending(reason) => (State::Pending, reason),
        };
        Some(Why { state, reason: reason.clone() })
    }
}

pub const STATE_NOT_APPLICABLE: &str = "Not Applicable";
pub const STATE_PENDING: &str = "Pending";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    NotRecorded,
    Partial,
    NotApplicable,
    Pending,
}

impl State {
    pub fn words(self) -> &'static str {
        match self {
            State::NotRecorded => crate::body::STATE_NOT_RECORDED,
            State::Partial => crate::frame::PART_NOT_RECORDED,
            State::NotApplicable => STATE_NOT_APPLICABLE,
            State::Pending => STATE_PENDING,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Why {
    pub state: State,
    pub reason: Reason,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Row(TipRow),
    Why(Why),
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
    pub sub: Option<String>,
    pub keys: Option<String>,
    pub hour: Option<i32>,
    pub pinned: bool,
    pub rows: Vec<TipRow>,
    pub said_once: Vec<Why>,
    pub note: Option<String>,
    pub anchor: Rect,
}

impl Tooltip {
    pub fn new(title: impl Into<String>, hour: Option<i32>, rows: Vec<TipRow>, anchor: Rect) -> Self {
        Self { title: title.into(), art: None, sub: None, keys: None, hour, pinned: false, rows, said_once: Vec::new(), note: None, anchor }
    }

    pub fn said_once(self, said_once: Vec<Why>) -> Self {
        Self { said_once, ..self }
    }

    pub fn art(self, art: Option<Art>) -> Self {
        Self { art, ..self }
    }

    pub fn keys(self, keys: Option<String>) -> Self {
        Self { keys, ..self }
    }

    pub fn sub(self, sub: Option<String>) -> Self {
        Self { sub, ..self }
    }

    pub fn note(self, note: Option<String>) -> Self {
        Self { note, ..self }
    }

    pub fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut said: Vec<Why> = Vec::new();
        let mut say = |lines: &mut Vec<Line>, why: Why| {
            if !said.contains(&why) {
                said.push(why.clone());
                lines.push(Line::Why(why));
            }
        };
        for (at, row) in self.rows.iter().enumerate() {
            lines.push(Line::Row(TipRow { exact: None, ..row.clone() }));
            if let Some(e) = &row.exact {
                lines.push(Line::Row(TipRow { indent: true, ..TipRow::new(EXACT_VALUE, TipValue::Figure(e.clone())) }));
            }
            if let Some(why) = row.value.why()
                && self.rows.get(at + 1).and_then(|next| next.value.why()).as_ref() != Some(&why)
            {
                say(&mut lines, why);
            }
        }
        for why in &self.said_once {
            say(&mut lines, why.clone());
        }
        for kind in self.unrecorded() {
            let row = TipRow::new(kind.word(), TipValue::NotRecorded(Reason::from(crate::missing::unrecorded_part(kind))));
            let why = row.value.why();
            lines.push(Line::Row(row));
            if let Some(why) = why {
                say(&mut lines, why);
            }
        }
        lines
    }

    pub fn unrecorded(&self) -> Vec<Unrecorded> {
        let texts = self.rows.iter().flat_map(|row| {
            let value = match &row.value {
                TipValue::Figure(text) | TipValue::Text(text) | TipValue::Partial { figure: text, .. } => Some(text.as_str()),
                TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) => None,
            };
            std::iter::once(row.label.as_str()).chain(value)
        });
        let mut kinds = Vec::new();
        for text in std::iter::once(self.title.as_str()).chain(self.sub.as_deref()).chain(texts) {
            for part in scene_marks::parts(text) {
                if let Part::Unrecorded(kind) = part
                    && !kinds.contains(&kind)
                {
                    kinds.push(kind);
                }
            }
        }
        kinds
    }

    pub fn shown_note(&self) -> Option<String> {
        let note = self.note.as_deref()?;
        let stated = |line: &str| self.rows.iter().filter_map(|row| row.value.why()).chain(self.said_once.iter().cloned()).any(|why| why.reason.as_str() == line.trim());
        let kept: Vec<&str> = note.lines().filter(|line| !line.trim().is_empty() && !stated(line)).collect();
        (!kept.is_empty()).then(|| kept.join("\n"))
    }

    pub fn heading(&self) -> (String, Option<String>, Option<String>) {
        let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
        let dated = self.hour.map(crate::date::format_date_time);
        let (title, dated) = match dated {
            Some(line) if line.starts_with(self.title.trim()) && !self.title.trim().is_empty() => (line, None),
            dated => (self.title.clone(), dated),
        };
        let sub = self.sub.clone().filter(|sub| !same(sub, &title) && dated.as_deref().is_none_or(|d| !same(sub, d)));
        (title, sub, dated)
    }

    pub fn row_hour(&self, row: &TipRow) -> Option<i32> {
        row.hour.filter(|&h| self.hour != Some(h))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowFit {
    pub label: f32,
    pub value: Vec<String>,
}

pub fn fit_row(label: f32, value: &str, room: f32, gap: f32, width: impl Fn(&str) -> f32) -> RowFit {
    let share = (room - gap).max(0.0);
    let whole = width(value);
    if label + whole <= share {
        return RowFit { label, value: vec![value.to_owned()] };
    }
    let label = label.min(f32::midpoint(0.0, share).max(share - whole));
    let room = share - label;
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in value.split_whitespace() {
        let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if !line.is_empty() && width(&candidate) > room {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    lines.push(line);
    let value = lines.into_iter().map(|line| shortened(line, room, &width)).collect();
    RowFit { label, value }
}

fn shortened(line: String, room: f32, width: &impl Fn(&str) -> f32) -> String {
    if width(&line) <= room {
        return line;
    }
    let ends: Vec<usize> = scene_marks::cuts(&line).into_iter().filter(|&at| at > 0).collect();
    let fits = ends.partition_point(|&end| width(&format!("{}\u{2026}", &line[..end])) <= room);
    fits.checked_sub(1).map_or_else(|| "\u{2026}".to_owned(), |n| format!("{}\u{2026}", &line[..ends[n]]))
}

#[cfg(test)]
mod tests {
    use super::{TipRow, TipValue, Tooltip};
    use crate::fact::Share;
    use crate::fixed::Fixed;
    use crate::value::Value;
    use scene_marks::Rect;

    #[test]
    fn an_abbreviated_figure_adds_its_full_figure_at_the_measures_precision_and_a_full_figure_adds_nothing() {
        let compact = |value: Fixed, format: &crate::Format| crate::format::format_value(&Value::known(value), format, &crate::format::FormatOptions { compact: true, ..Default::default() }).unwrap();
        let ic = Fixed::new(63_206_882_317, 5).unwrap();
        let short = TipRow::of("IC", &compact(ic, &crate::Format::Integer)).unit(Some("IC"));
        assert_eq!((short.value.clone(), short.exact.as_deref()), (TipValue::Figure("632K IC".into()), Some("632,068 IC")), "632K adds the full figure in whole IC, never the recorded decimals");
        let full = TipRow::of("IC", &crate::fact::printed(&Value::known(ic), &crate::Format::Integer)).unit(Some("IC"));
        assert_eq!((full.value.clone(), full.exact.clone()), (TipValue::Figure("632,068 IC".into()), None), "a figure printed in full adds nothing");
        let tenths = TipRow::of("Gap", &crate::fact::printed(&Value::known(Fixed::new(172_468, 4).unwrap()), &crate::Format::Decimal1));
        assert_eq!((tenths.value, tenths.exact), (TipValue::Figure("17.2".into()), None), "a figure at the measure's own decimals adds no further digits");
        let eighth = Share::of(&Value::known(Fixed::integer(1)), &Value::known(Fixed::integer(8)));
        assert_eq!(TipRow::of("Alpha", eighth.text()).exact, None, "nor does a share");
        let tip = Tooltip::new("t", None, vec![short, full], Rect::new(0.0, 0.0, 1.0, 1.0));
        let lines: Vec<(String, TipValue)> = tip
            .lines()
            .into_iter()
            .filter_map(|line| match line {
                super::Line::Row(r) => Some((r.label, r.value)),
                super::Line::Why(_) => None,
            })
            .collect();
        assert_eq!(lines, [("IC".to_owned(), TipValue::Figure("632K IC".into())), (super::EXACT_VALUE.to_owned(), TipValue::Figure("632,068 IC".into())), ("IC".to_owned(), TipValue::Figure("632,068 IC".into()))], "the full figure sits under its own row");
    }

    #[test]
    fn a_card_says_each_reason_once_and_its_note_keeps_only_what_the_card_has_not_said() {
        use super::{Line, State, Why};
        use crate::value::Reason;
        let why = "Political power spending is not available at this hour";
        let partial = |label: &str, figure: &str| TipRow::new(label, TipValue::Partial { figure: figure.into(), reason: Reason::from(why) });
        let tip = Tooltip::new("Advisors", Some(100), vec![partial("PP Spent", "550"), TipRow::new("Share Of Total", TipValue::Figure("13%".into())), partial("Political Advisor", "450"), partial("Chief of Army", "100")], Rect::new(0.0, 0.0, 1.0, 1.0))
            .said_once(vec![Why { state: State::Partial, reason: Reason::from(why) }])
            .note(Some(format!("{why}\nLast Paid 14 Jan 1938\n{why}")));
        let said: Vec<String> = tip.lines().into_iter().filter_map(|line| match line {
            Line::Why(w) => Some(w.reason.as_str().to_owned()),
            Line::Row(_) => None,
        }).collect();
        assert_eq!(said, [why], "the reason is said once, under the first figure it explains");
        assert_eq!(tip.shown_note().as_deref(), Some("Last Paid 14 Jan 1938"), "the note keeps only the fact the card has not said, on its own line");
        let repeated = Tooltip { note: Some(why.to_owned()), ..tip.clone() };
        assert_eq!(repeated.shown_note(), None, "a note that only repeats a stated reason is left out");
        let own = Tooltip { note: Some("Counted at noon".to_owned()), ..tip };
        assert_eq!(own.shown_note().as_deref(), Some("Counted at noon"));
    }

    #[test]
    fn a_cards_title_subtitle_and_hour_line_never_say_the_same_thing() {
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let hour = crate::date::HOUR_EPOCH + 24 * (365 * 1937 + 313);
        let dated = Tooltip::new(crate::date::format_day(hour), Some(hour), Vec::new(), at);
        assert_eq!(dated.heading(), (crate::date::format_date_time(hour), None, None), "a title that is the hour's own day takes the hour, and the hour line goes");
        let named = Tooltip::new("Northeastern Iberia", Some(hour), Vec::new(), at).sub(Some("Northeastern Iberia".to_owned()));
        assert_eq!(named.heading(), ("Northeastern Iberia".to_owned(), None, Some(crate::date::format_date_time(hour))), "a subtitle that repeats the title is dropped");
        let kept = Tooltip::new("Northeastern Iberia", None, Vec::new(), at).sub(Some("Air region".to_owned()));
        assert_eq!(kept.heading(), ("Northeastern Iberia".to_owned(), Some("Air region".to_owned()), None));
    }

    #[test]
    fn a_row_names_its_own_hour_only_where_it_differs_from_the_heading() {
        let tip = Tooltip::new("Factories", Some(100), vec![TipRow::new("Ardenia", TipValue::Figure("133".into())).at(100), TipRow::new("Borvia", TipValue::Figure("92".into())).at(64), TipRow::new("Calder", TipValue::Figure("52".into()))], Rect::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(tip.rows.iter().map(|r| tip.row_hour(r)).collect::<Vec<_>>(), [None, Some(64), None]);
        let undated = Tooltip { hour: None, ..tip };
        assert_eq!(undated.rows.iter().map(|r| undated.row_hour(r)).collect::<Vec<_>>(), [Some(100), Some(64), None]);
    }

    #[test]
    fn a_long_value_wraps_beside_its_label_and_never_pushes_it_out() {
        let width = |text: &str| 6.0 * text.chars().count() as f32;
        let defenders = "France, Spain, Regional Defense Council of Aragón";
        let short = super::fit_row(width("Attackers"), "Nationalist Spain", 300.0, 12.0, width);
        assert_eq!(short, super::RowFit { label: 54.0, value: vec!["Nationalist Spain".into()] }, "a value that fits keeps one line");
        let long = super::fit_row(width("Defenders"), defenders, 300.0, 12.0, width);
        assert_eq!(long.label, 54.0, "the label keeps its whole width");
        assert_eq!(long.value, ["France, Spain, Regional Defense Council", "of Aragón"], "the value wraps after whole words into the room beside it");
        assert!(long.value.iter().all(|line| long.label + 12.0 + width(line) <= 300.0));
        let named = super::fit_row(width("A label as long as the card is wide, or longer"), defenders, 300.0, 12.0, width);
        assert_eq!(named.label, 144.0, "a label too long for the line keeps half of it and shortens");
        assert!(named.value.iter().all(|line| width(line) <= 144.0), "{:?}", named.value);
        let word = super::fit_row(width("Name"), "Supercalifragilisticexpialidocious-and-more", 120.0, 12.0, width);
        assert_eq!(word.value, ["Supercalifrag\u{2026}"], "a word too long for its line shortens with an ellipsis");
        let pilled = super::fit_row(width("Decision"), "Eliminate\u{2039}adjective\u{203a}Guerrillas", 130.0, 12.0, width);
        assert_eq!(pilled.value, ["Eliminate\u{2026}"], "a cut never ends inside a part that was not recorded");
    }

    #[test]
    fn a_card_holding_a_part_not_recorded_says_its_kind_is_not_recorded_once_with_a_players_reason() {
        use super::Line;
        let tip = Tooltip::new("Eliminate \u{2039}name\u{203a} Guerrillas", Some(100), vec![TipRow::new("Chosen", TipValue::Text("Elect \u{2039}name\u{203a}".into())), TipRow::new("Cost", TipValue::Figure("50".into()))], Rect::new(0.0, 0.0, 1.0, 1.0));
        let lines: Vec<String> = tip.lines().into_iter().map(|line| match line {
            Line::Row(row) => format!("{}: {}", row.label, row.value.why().map_or_else(|| format!("{:?}", row.value), |why| why.state.words().to_owned())),
            Line::Why(why) => why.reason.as_str().to_owned(),
        }).collect();
        assert_eq!(&lines[2..], ["Name: Not Recorded", "This recording does not hold the name the game shows here"], "the kind is said once, after the rows, with its reason: {lines:?}");
        let whole = Tooltip::new("Eliminate Guerrillas", None, Vec::new(), Rect::new(0.0, 0.0, 1.0, 1.0));
        assert!(whole.lines().is_empty(), "a card whose texts are whole says nothing of it");
    }
}
