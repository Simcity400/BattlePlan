use scene_marks::{Part, Rect, Unrecorded};

use crate::art::Art;
use crate::format::{Formatted, Look};
use crate::model::Paint;
use crate::value::{NO_VALUE, Reason};

pub fn more(count: usize) -> String {
    format!("+{count} More")
}

const TIMES: char = '\u{d7}';
const LISTED: &str = ", ";
const LIST_ITEM_WORDS: usize = 4;

fn identity(value: &str) -> bool {
    let chars: Vec<char> = value.trim().chars().collect();
    let joined = |i: usize| chars[i] == '_' || (chars[i] == '.' && i > 0 && i + 1 < chars.len() && (chars[i - 1].is_ascii_alphabetic() || chars[i + 1].is_ascii_alphabetic()));
    !chars.is_empty() && chars.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.')) && chars.iter().any(char::is_ascii_alphabetic) && (0..chars.len()).any(joined)
}

fn counted(items: impl IntoIterator<Item = String>) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for item in items {
        match out.iter_mut().find(|(seen, _)| *seen == item) {
            Some((_, n)) => *n += 1,
            None => out.push((item, 1)),
        }
    }
    out
}

fn times((item, n): &(String, usize)) -> String {
    if *n > 1 { format!("{item} {TIMES}{n}") } else { item.clone() }
}

fn listed_value(value: TipValue, most: usize) -> TipValue {
    let TipValue::Text(text) = &value else { return value };
    let items: Vec<&str> = text.split(LISTED).collect();
    if items.len() < 2 || items.iter().any(|item| item.trim().is_empty() || item.split_whitespace().count() > LIST_ITEM_WORDS) {
        return value;
    }
    let seen = counted(items.iter().map(|item| (*item).to_owned()));
    if seen.len() == items.len() && items.len() <= most {
        return value;
    }
    let mut shown: Vec<String> = seen.iter().take(most).map(times).collect();
    if seen.len() > most {
        shown.push(format!("+{}", seen.len() - most));
    }
    TipValue::Text(shown.join(LISTED))
}

fn folded(lines: Vec<TipRow>, most: usize) -> Vec<TipRow> {
    let mut out: Vec<TipRow> = Vec::with_capacity(lines.len());
    let mut run = 0;
    for (n, row) in lines.iter().enumerate() {
        let joins = n > 0 && {
            let last = &lines[n - 1];
            (row.indent && last.indent) || (!row.indent && !last.indent && !row.label.is_empty() && row.label == last.label)
        };
        run = if joins { run + 1 } else { 1 };
        if run <= most {
            out.push(row.clone());
            continue;
        }
        let left = lines[n..].iter().take_while(|next| (row.indent && next.indent) || (!row.indent && !next.indent && next.label == row.label)).count();
        if run == most + 1 && left > 1 {
            out.push(TipRow { indent: row.indent, ..TipRow::new("", TipValue::Text(more(left))) });
        } else if run == most + 1 {
            out.push(row.clone());
        }
    }
    out
}

pub const CLICK: &str = "Click";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Click {
    OverTime,
    Drill,
    Detail,
    Hide,
    Show,
    Columns,
}

impl Click {
    pub fn of(intent: &crate::family::Intent) -> Option<Click> {
        use crate::family::Intent;
        match intent {
            Intent::Drill(into) if into.view.as_ref().is_some_and(|sibling| sibling.hour.is_none()) => Some(Click::OverTime),
            Intent::Drill(_) => Some(Click::Drill),
            Intent::OpenDetail(_) => Some(Click::Detail),
            Intent::ChooseColumns => Some(Click::Columns),
            _ => None,
        }
    }

    pub fn words(self) -> &'static str {
        match self {
            Click::OverTime => "Show Over Time",
            Click::Drill => "Break Down",
            Click::Detail => "Open Details",
            Click::Hide => "Hide Series",
            Click::Show => "Show Series",
            Click::Columns => "Choose Columns",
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
    Partial { figure: String, reason: Reason },
    NotRecorded(Reason),
    NotApplicable(Reason),
    Pending(Reason),
    Text(String),
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        let reason = || formatted.reason.clone().unwrap_or_else(|| Reason::from(NO_VALUE));
        let shown = || formatted.unabbreviated.clone();
        match (formatted.look, &formatted.reason) {
            (Look::Figure | Look::Zero, None) => TipValue::Figure(shown()),
            (Look::Figure | Look::Zero, Some(reason)) => TipValue::Partial { figure: if formatted.at_least { format!("{} {}", crate::format::AT_LEAST, shown()) } else { shown() }, reason: reason.clone() },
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
            TipValue::Partial { figure, .. } if figure.strip_prefix(crate::format::AT_LEAST).is_some_and(|rest| rest.starts_with(' ')) => self.short(),
            TipValue::NotApplicable(_) => Some(self.short().unwrap_or(crate::format::NOT_APPLICABLE_LABEL)),
            TipValue::Partial { .. } | TipValue::NotRecorded(_) | TipValue::Pending(_) => Some(self.short().unwrap_or_else(|| self.why().map_or("", |why| why.state.words()))),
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

    fn figure(&self) -> Option<&str> {
        match &self.value {
            TipValue::Figure(text) | TipValue::Text(text) | TipValue::Partial { figure: text, .. } => Some(text),
            TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) => None,
        }
    }

    fn unprefixed(self) -> Self {
        let label = self.label.trim();
        let begins = |value: &str| value.get(..label.len()).is_some_and(|head| head.eq_ignore_ascii_case(label)) && value[label.len()..].chars().next().is_none_or(char::is_whitespace);
        if !label.is_empty() && self.figure().is_some_and(begins) { Self { label: String::new(), ..self } } else { self }
    }

    fn repeats(&self, earlier: &TipRow) -> bool {
        self.label.trim().eq_ignore_ascii_case(earlier.label.trim()) && (&self.value, self.hour, self.swatch, &self.art, self.indent) == (&earlier.value, earlier.hour, earlier.swatch, &earlier.art, earlier.indent)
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
        self.listed(usize::MAX)
    }

    pub fn listed(&self, most: usize) -> Vec<TipRow> {
        let headed = |value: &str| std::iter::once(self.title.as_str()).chain(self.sub.as_deref()).any(|line| line.trim().eq_ignore_ascii_case(value.trim()));
        let mut lines: Vec<TipRow> = Vec::with_capacity(self.rows.len());
        let mut missing: Vec<String> = Vec::new();
        for row in &self.rows {
            let row = row.clone().unprefixed();
            if row.figure().is_some_and(|v| headed(v) || identity(v)) || lines.iter().any(|earlier| row.repeats(earlier)) {
                continue;
            }
            if !row.indent && !row.label.is_empty() && matches!(&row.value, TipValue::NotRecorded(reason) if reason.short().is_none()) {
                missing.push(row.label);
                continue;
            }
            lines.push(TipRow { value: listed_value(row.value, most), ..row });
        }
        for word in self.unrecorded().into_iter().map(|kind| kind.word().to_owned()) {
            if !missing.contains(&word) {
                missing.push(word);
            }
        }
        let lines = folded(lines, most);
        match missing.as_slice() {
            [] => lines,
            [one] => lines.into_iter().chain([TipRow::new(one.clone(), TipValue::Text(State::NotRecorded.words().to_owned()))]).collect(),
            many => lines.into_iter().chain([TipRow::new(State::NotRecorded.words(), TipValue::Text(many.join(", ")))]).collect(),
        }
    }

    pub fn summary(&self, most: usize) -> (Vec<TipRow>, usize) {
        self.summary_listed(most, usize::MAX)
    }

    pub fn summary_listed(&self, most: usize, listed: usize) -> (Vec<TipRow>, usize) {
        let lines = self.listed(listed);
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
        let partial = TipValue::Partial { figure: "40%".into(), reason: "Gaps".into() };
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
        use crate::value::Reason;
        let why = "Political power spending is not available at this hour";
        let partial = |label: &str, figure: &str| TipRow::new(label, TipValue::Partial { figure: figure.into(), reason: Reason::from(why) });
        let tip = Tooltip::new("Advisors", Some(100), vec![partial("PP Spent", "550"), TipRow::new("Share Of Total", TipValue::Figure("13%".into())), partial("Political Advisor", "450"), partial("Chief of Army", "100")], Rect::new(0.0, 0.0, 1.0, 1.0))
            .note(Some(format!("{why}\nLast Paid 14 Jan 1938\n{why}")));
        assert_eq!(tip.lines().len(), tip.rows.len(), "no reason paragraph is added under the rows, so the card keeps its height as the pointer moves");
        assert_eq!(TipValue::NotRecorded(Reason::from(why)).said(), Some(State::NotRecorded.words()), "a long reason is said as the state on the value's own line");
        assert_eq!(TipValue::NotRecorded(Reason::from("Before recording")).said(), Some("Before recording"), "a reason of a few words is said as it is");
        assert_eq!(TipValue::NotRecorded(Reason::from("fleet.ships[3]")).said(), Some(State::NotRecorded.words()), "a reason not written for a reader is said as the state");
        assert_eq!(TipValue::NotApplicable(Reason::from(why)).said(), Some(crate::format::NOT_APPLICABLE_LABEL), "a reading that does not apply says the word its row draws, never a second word for the same state");
        assert_eq!(TipValue::NotApplicable(Reason::from("Not at war")).said(), Some("Not at war"));
        assert_eq!(TipValue::Figure("5".into()).said(), None);
        assert_eq!(partial("PP Spent", "550").value.said(), Some(State::Partial.words()), "a figure known in part says so in the state's words");
        let bound = partial("PP Spent", "At least 550").value;
        assert_eq!(bound.printed().0, "At least 550", "a lower bound already conveys that the figure is incomplete");
        assert_eq!(bound.why().unwrap().reason.as_str(), why);
        assert_eq!(TipValue::Partial { figure: "300".into(), reason: Reason::from("2 days unread") }.said(), Some("2 days unread"));
        assert_eq!(tip.shown_note().as_deref(), Some("Last Paid 14 Jan 1938"), "the note keeps only the fact the card has not said, on its own line");
        let repeated = Tooltip { note: Some(why.to_owned()), ..tip.clone() };
        assert_eq!(repeated.shown_note(), None, "a note that only repeats a stated reason is left out");
        let own = Tooltip { note: Some("Counted at noon".to_owned()), ..tip };
        assert_eq!(own.shown_note().as_deref(), Some("Counted at noon"));
    }

    #[test]
    fn a_card_says_each_thing_once_and_never_names_a_value_by_its_own_first_word() {
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let row = |label: &str, value: &str| TipRow::new(label, TipValue::Figure(value.into()));
        let rows = vec![row("Artwork", "Laws"), row("Spent", "447"), row("Target", "Greater Italy"), row("Target", "Greater Italy"), row("Since", "Since 1 Jan 1936"), row("Stored", "0"), row("Need", "0"), row("Attacker", "German Reich"), row("Winner", "German Reich"), row("Signed", "Peace").at(10), row("Signed", "Peace").at(20)];
        let tip = Tooltip::new("Laws", Some(100), rows, at).sub(Some("Political Power".to_owned()));
        let lines: Vec<(String, String)> = tip.lines().into_iter().map(|row| (row.label, row.value.printed().0)).collect();
        let expected = [("Spent", "447"), ("Target", "Greater Italy"), ("", "Since 1 Jan 1936"), ("Stored", "0"), ("Need", "0"), ("Attacker", "German Reich"), ("Winner", "German Reich"), ("Signed", "Peace"), ("Signed", "Peace")].map(|(label, value)| (label.to_owned(), value.to_owned()));
        assert_eq!(lines, expected, "a value the title already says and a row met before are left out, a label the value begins with is dropped, and equal figures under different labels or hours are separate facts");
        let named = Tooltip::new("Hellenic State", None, vec![row("Country", "Political Power")], at).sub(Some("Political Power".to_owned()));
        assert!(named.lines().is_empty(), "a value the subtitle already says is left out");
        assert_eq!(Tooltip::new("t", None, vec![row("Since", "Sincerely")], at).lines()[0].label, "Since", "a label is dropped only before a whole word");
    }

    #[test]
    fn a_card_caps_each_list_folds_repeats_says_every_missing_field_on_one_line_and_shows_no_identities() {
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let text = |label: &str, value: &str| TipRow::new(label, TipValue::Text(value.into()));
        let missing = |label: &str| TipRow::new(label, TipValue::NotRecorded(crate::value::Reason::from("The game kept no record of this field at this hour")));
        let trait_row = |n: usize| TipRow { indent: true, ..text(&format!("Trait {n}"), "Gained") };
        let mut rows = vec![text("Aircraft", "Fighter I, Fighter I, Fighter I, Fighter I, Fighter II, Heavy Fighter I, Naval Bomber I"), text("Content Identity", "news.135"), text("Good", "SWE_trade_ball_bearings"), missing("Attack"), missing("Defence"), text("Traits", "")];
        rows.extend((0..17).map(trait_row));
        let tip = Tooltip::new("Grenfell", None, rows, at);
        let lines: Vec<(String, String)> = tip.listed(3).into_iter().map(|row| (row.label, row.value.printed().0)).collect();
        assert_eq!(lines[0], ("Aircraft".to_owned(), "Fighter I \u{d7}4, Fighter II, Heavy Fighter I, +1".to_owned()), "a list keeps three items, folds repeats and counts the rest");
        assert!(!lines.iter().any(|(_, value)| value.contains("news.135") || value.contains("SWE_trade")), "no identity reaches the card: {lines:?}");
        let traits: Vec<&(String, String)> = lines.iter().skip_while(|(label, _)| label != "Traits").skip(1).take_while(|(label, _)| label != "Not Recorded").collect();
        assert_eq!(traits.len(), 4, "a run of seventeen lines keeps three and counts the rest: {traits:?}");
        assert_eq!(traits[3].1, super::more(14));
        assert_eq!(lines.last(), Some(&("Not Recorded".to_owned(), "Attack, Defence".to_owned())), "every missing field is said on one line");
        assert_eq!(Tooltip::new("t", None, vec![text("Price", "3.5K"), text("Ratio", "1.25")], at).lines().len(), 2, "a figure is never taken for an identity");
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
    fn a_card_holding_a_part_not_recorded_says_its_kind_is_not_recorded_once_with_a_players_reason() {
        let tip = Tooltip::new("Eliminate \u{2039}name\u{203a} Guerrillas", Some(100), vec![TipRow::new("Chosen", TipValue::Text("Elect \u{2039}name\u{203a}".into())), TipRow::new("Cost", TipValue::Figure("50".into()))], Rect::new(0.0, 0.0, 1.0, 1.0));
        let lines: Vec<String> = tip.lines().into_iter().map(|row| format!("{}: {}", row.label, row.value.why().map_or_else(|| format!("{:?}", row.value), |why| why.state.words().to_owned()))).collect();
        assert_eq!(&lines[2..], ["Name: Text(\"Not Recorded\")"], "the kind says Not Recorded in words once, after the rows, and adds no paragraph: {lines:?}");
        let whole = Tooltip::new("Eliminate Guerrillas", None, Vec::new(), Rect::new(0.0, 0.0, 1.0, 1.0));
        assert!(whole.lines().is_empty(), "a card whose texts are whole says nothing of it");
    }
}
