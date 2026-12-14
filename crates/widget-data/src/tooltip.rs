use scene_marks::{Part, Rect, Unrecorded};

use crate::art::Art;
use crate::format::{Formatted, Look};
use crate::model::Paint;
use crate::value::{Bound, NO_VALUE, Reason};

pub fn more(count: usize) -> String {
    format!("+{count} More")
}

pub const CLICK: &str = "Click";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Click {
    OverTime,
    Drill,
    Detail,
}

impl Click {
    pub fn of(intent: &crate::family::Intent) -> Option<Click> {
        use crate::family::Intent;
        match intent {
            Intent::Drill(into) if into.view.as_ref().is_some_and(|sibling| sibling.hour.is_none()) => Some(Click::OverTime),
            Intent::Drill(_) => Some(Click::Drill),
            Intent::OpenDetail(_) => Some(Click::Detail),
            _ => None,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Click::OverTime => "Show Over Time",
            Click::Drill => "Break Down",
            Click::Detail => "Open Details",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tone {
    #[default]
    Default,
    Positive,
    Negative,
    Muted,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TipValue {
    Figure(String),
    Partial { figure: String, reason: Reason, bound: Bound },
    NotRecorded(Reason),
    NotApplicable(Reason),
    Pending(Reason),
    Text(String),
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        let reason = || formatted.reason.clone().unwrap_or_else(|| Reason::label(NO_VALUE).expect("a fixed label"));
        let shown = || formatted.unabbreviated.clone();
        match (formatted.look, &formatted.reason) {
            (Look::Figure | Look::Zero, None) => TipValue::Figure(shown()),
            (Look::Figure | Look::Zero, Some(reason)) if formatted.at_least => TipValue::Partial { figure: format!("{} {}", crate::format::AT_LEAST, shown()), reason: reason.clone(), bound: Bound::AtLeast },
            (Look::Figure | Look::Zero, Some(reason)) => TipValue::Partial { figure: shown(), reason: reason.clone(), bound: Bound::Partial },
            (Look::NotRecorded, _) => TipValue::NotRecorded(reason()),
            (Look::NotApplicable, _) => TipValue::NotApplicable(reason()),
            (Look::Pending, _) => TipValue::Pending(reason()),
        }
    }

    pub fn unit(mut self, unit: Option<&str>) -> TipValue {
        let Some(unit) = unit.filter(|u| !u.is_empty()) else { return self };
        if let TipValue::Figure(figure) | TipValue::Partial { figure, .. } = &mut self
            && !figure.strip_suffix(unit).is_some_and(|before| unit == "%" || before.ends_with(char::is_whitespace))
        {
            figure.push(' ');
            figure.push_str(unit);
        }
        self
    }

    pub fn short(&self) -> Option<&str> {
        match self {
            TipValue::NotRecorded(reason) | TipValue::NotApplicable(reason) | TipValue::Pending(reason) | TipValue::Partial { reason, .. } => reason.short(),
            TipValue::Figure(_) | TipValue::Text(_) => None,
        }
    }

    pub fn said(&self) -> Option<&str> {
        match self {
            TipValue::Figure(_) | TipValue::Text(_) => None,
            TipValue::Partial { bound: Bound::AtLeast, .. } => self.short(),
            TipValue::Partial { .. } | TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) => Some(self.short().unwrap_or_else(|| self.why().map_or("", |why| why.state.words()))),
        }
    }

    pub fn printed(&self) -> (String, bool) {
        match self {
            TipValue::Figure(text) | TipValue::Text(text) => (text.clone(), false),
            TipValue::Partial { figure, .. } => (self.said().map_or_else(|| figure.clone(), |mark| format!("{figure} \u{b7} {mark}")), false),
            TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) => (self.said().unwrap_or_default().to_owned(), true),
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
pub const NOT_APPLICABLE_COMPACT: &str = "N/A";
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Pattern {
    #[default]
    Solid,
    Hatched,
    Striped,
    Outlined,
    Words,
    Stroke,
    Dashed,
    Missing,
    MissingCell,
    Dot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Swatch {
    Paint(Paint, Pattern),
    Legend(scene_marks::Color, Pattern),
}

impl From<Paint> for Swatch {
    fn from(paint: Paint) -> Self {
        Self::Paint(paint, Pattern::Solid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TipRow {
    pub label: String,
    pub value: TipValue,
    pub swatch: Option<Swatch>,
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

    pub fn of(label: impl Into<String>, formatted: &Formatted) -> Self {
        Self::new(label, TipValue::of(formatted))
    }

    pub fn unit(self, unit: Option<&str>) -> Self {
        Self { value: self.value.unit(unit), ..self }
    }

    pub fn at(self, hour: i32) -> Self {
        Self { hour: Some(hour), ..self }
    }

    pub fn swatch(self, swatch: impl Into<Swatch>) -> Self {
        Self { swatch: Some(swatch.into()), ..self }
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
    pub pair_art: Option<Art>,
    pub sub: Option<String>,
    pub keys: Option<String>,
    pub hour: Option<i32>,
    pub click: Option<Click>,
    pub rows: Vec<TipRow>,
    pub note: Option<String>,
    pub anchor: Rect,
}

impl Tooltip {
    pub fn new(title: impl Into<String>, hour: Option<i32>, rows: Vec<TipRow>, anchor: Rect) -> Self {
        Self { title: title.into(), art: None, pair_art: None, sub: None, keys: None, hour, click: None, rows, note: None, anchor }
    }

    pub fn art(self, art: Option<Art>) -> Self {
        Self { art, ..self }
    }

    pub fn pictures(self, art: Option<&Art>, pair: Option<&Art>) -> Self {
        Self { art: art.cloned(), pair_art: pair.cloned(), ..self }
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

    pub fn lines(&self) -> Vec<TipRow> {
        let mut lines = self.rows.clone();
        for kind in self.unrecorded() {
            lines.push(TipRow::new(kind.word(), TipValue::Text(State::NotRecorded.words().to_owned())));
        }
        lines
    }

    pub fn summary(&self, most: usize) -> (Vec<TipRow>, usize) {
        let lines = self.lines();
        let all = lines.iter().filter(|row| !row.indent).count();
        if all <= most + 1 {
            return (lines, 0);
        }
        let mut seen = 0;
        let cut = lines
            .iter()
            .position(|row| {
                seen += usize::from(!row.indent);
                seen > most
            })
            .unwrap_or(lines.len());
        (lines[..cut].to_vec(), all - most)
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
        let stated = |line: &str| self.rows.iter().filter_map(|row| row.value.why()).any(|why| why.reason.as_str() == line.trim());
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
    fn a_hover_gives_one_unabridged_value_per_reading() {
        let ic = Value::known(Fixed::new(63_206_882_317, 5).unwrap());
        let compact = crate::format::format_value(&ic, &crate::Format::Integer, &crate::format::FormatOptions { compact: true, ..Default::default() }).unwrap();
        assert_eq!(compact.drawn, "632K");
        let short = TipRow::of("Industry", &compact).unit(Some("IC")).unit(Some("IC"));
        let gap = TipRow::of("Gap", &crate::fact::printed(&Value::known(Fixed::new(172_468, 4).unwrap()), &crate::Format::Decimal1));
        let eighth = Share::of(&Value::known(Fixed::integer(1)), &Value::known(Fixed::integer(8)));
        let share = TipRow::of("Share", eighth.text());
        let percent = TipRow::of("Resistance", &crate::fact::printed(&Value::known(Fixed::new(2_233_012, 5).unwrap()), &crate::Format::RecordedPercent(1))).unit(Some("%"));
        let partial = TipValue::Partial { figure: "40%".into(), reason: "Gaps".into(), bound: crate::Bound::Partial };
        assert_eq!(partial.clone().unit(Some("%")), partial);
        let tip = Tooltip::new("t", None, vec![short, gap, share, percent], Rect::new(0.0, 0.0, 1.0, 1.0));
        let values: Vec<_> = tip.lines().into_iter().map(|row| row.value).collect();
        assert_eq!(values, ["632,068 IC", "17.2", "12%", "22.33%"].map(|s| TipValue::Figure(s.into())));
    }

    #[test]
    fn a_hover_card_keeps_its_first_rows_with_their_indented_lines_and_counts_the_rest() {
        let row = |n: usize| TipRow::new(format!("r{n}"), TipValue::Figure(n.to_string()));
        let under = |n: usize| TipRow { indent: true, ..row(n) };
        let labels = |lines: &[TipRow]| lines.iter().map(|row| row.label.clone()).collect::<Vec<_>>();
        let tip = Tooltip::new("t", None, vec![row(1), under(10), row(2), row(3), under(30), row(4), row(5)], Rect::new(0.0, 0.0, 1.0, 1.0));
        let (kept, folded) = tip.summary(2);
        assert_eq!((labels(&kept), folded), (vec!["r1".to_owned(), "r10".to_owned(), "r2".to_owned()], 3), "two rows stay with what sits under them, and three are counted");
        let (kept, folded) = tip.summary(4);
        assert_eq!((kept.len(), folded), (7, 0), "one row over the limit is shown, never counted alone");
        assert_eq!(super::more(3), "+3 More");
    }

    #[test]
    fn a_card_never_adds_a_reason_paragraph_and_says_a_missing_value_in_a_few_words_on_its_row() {
        use super::State;
        use crate::value::{Bound, Reason};
        let why = "Political power spending is not available at this hour";
        let partial = |label: &str, figure: &str| TipRow::new(label, TipValue::Partial { figure: figure.into(), reason: Reason::from(why), bound: Bound::Partial });
        let at_least = |figure: &str| TipValue::Partial { figure: figure.into(), reason: Reason::from(why), bound: Bound::AtLeast };
        let tip = Tooltip::new("Advisors", Some(100), vec![partial("PP Spent", "550"), TipRow::new("Share Of Total", TipValue::Figure("13%".into())), partial("Political Advisor", "450"), partial("Chief of Army", "100")], Rect::new(0.0, 0.0, 1.0, 1.0))
            .note(Some(format!("{why}\nLast Paid 14 Jan 1938\n{why}")));
        assert_eq!(tip.lines().len(), tip.rows.len(), "no reason paragraph is added under the rows, so the card keeps its height as the pointer moves");
        assert_eq!(TipValue::NotRecorded(Reason::from(why)).said(), Some(State::NotRecorded.words()), "a long reason is said as the state on the value's own line");
        assert_eq!(TipValue::NotRecorded(Reason::label("Before recording").unwrap()).said(), Some("Before recording"), "a reason written as a short label is said as it is");
        assert_eq!(TipValue::NotRecorded(Reason::from("Not at war")).said(), Some(State::NotRecorded.words()), "a reason written as an explanation is said as the state, however few its words");
        assert_eq!(TipValue::Figure("5".into()).said(), None);
        assert_eq!(partial("PP Spent", "550").value.said(), Some(State::Partial.words()), "a figure known in part says so in the state's words");
        let bound = at_least("At least 550");
        assert_eq!(bound.printed().0, "At least 550", "a lower bound already conveys that the figure is incomplete");
        for shown in ["Spain At least 40%", "30% \u{b7} At least 10", "\u{2265} 400"] {
            assert_eq!(at_least(shown).printed().0, shown, "a lower bound says it is one however its figure is worded");
        }
        assert_eq!(bound.why().unwrap().reason.as_str(), why);
        assert_eq!(TipValue::Partial { figure: "300".into(), reason: Reason::label("2 days unread").unwrap(), bound: Bound::Partial }.said(), Some("2 days unread"));
        assert_eq!(TipValue::Partial { figure: "At least 300".into(), reason: Reason::label("2 days unread").unwrap(), bound: Bound::AtLeast }.said(), Some("2 days unread"), "a lower bound still says a short reason");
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
        let tip = Tooltip::new("Eliminate \u{2039}name\u{203a} Guerrillas", Some(100), vec![TipRow::new("Chosen", TipValue::Text("Elect \u{2039}name\u{203a}".into())), TipRow::new("Cost", TipValue::Figure("50".into()))], Rect::new(0.0, 0.0, 1.0, 1.0));
        let lines: Vec<String> = tip.lines().into_iter().map(|row| format!("{}: {}", row.label, row.value.why().map_or_else(|| format!("{:?}", row.value), |why| why.state.words().to_owned()))).collect();
        assert_eq!(&lines[2..], ["Name: Text(\"Not Recorded\")"], "the kind says Not Recorded in words once, after the rows, and adds no paragraph: {lines:?}");
        let whole = Tooltip::new("Eliminate Guerrillas", None, Vec::new(), Rect::new(0.0, 0.0, 1.0, 1.0));
        assert!(whole.lines().is_empty(), "a card whose texts are whole says nothing of it");
    }
}
